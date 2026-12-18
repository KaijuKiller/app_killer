// SPDX-License-Identifier: MIT OR Apache-2.0
//! Interaction with the host: launching, man pages, descriptions,
//! uninstall plans and Flatpak sandbox permissions.
use crate::model::{AppEntry, Kind};
use crate::scan::{split_exec, xdg_data_dirs};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub fn which(cmd: &str) -> Option<PathBuf> {
    if cmd.contains('/') {
        let p = PathBuf::from(cmd);
        return p.is_file().then_some(p);
    }
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|d| d.join(cmd))
            .find(|p| p.is_file())
    })
}

pub fn shell_quote(s: &str) -> String {
    if !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./=:@%+,".contains(c))
    {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

pub fn argv_to_shell(argv: &[String]) -> String {
    argv.iter()
        .map(|a| shell_quote(a))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Exec line with desktop-entry field codes removed.
pub fn clean_exec(exec: &str) -> Vec<String> {
    split_exec(exec)
        .into_iter()
        .filter(|t| !(t.len() == 2 && t.starts_with('%')) && !t.starts_with("@@"))
        .map(|t| t.replace("%%", "%"))
        .collect()
}

/// Environment variables to set for a command.
pub type Env = Vec<(String, String)>;

/// The command line (and environment) that starts `e`.
pub fn launch_argv(e: &AppEntry) -> Result<(Vec<String>, Env), String> {
    let (argv, env): (Vec<String>, Vec<(String, String)>) = match e.kind {
        Kind::Flatpak | Kind::Flathub => (
            vec!["flatpak".into(), "run".into(), e.id.clone()],
            e.flatpak_env(),
        ),
        Kind::AppImage if e.exec.is_empty() => {
            let p = e.appimage_path.clone().ok_or("AppImage path unknown")?;
            (vec![p.display().to_string()], vec![])
        }
        _ => (clean_exec(&e.exec), vec![]),
    };
    if argv.is_empty() {
        return Err("This entry has no command to run".into());
    }
    if which(&argv[0]).is_none() && !Path::new(&argv[0]).exists() {
        return Err(format!("Command not found: {}", argv[0]));
    }
    Ok((argv, env))
}

/// Start a graphical app in the background, detached from app_killer.
pub fn launch(e: &AppEntry) -> Result<(), String> {
    let (argv, env) = launch_argv(e)?;
    let envs: String = env
        .iter()
        .map(|(k, v)| format!("{}={} ", k, shell_quote(v)))
        .collect();
    // Double-fork through sh so the app is reparented to init and survives us.
    let script = format!(
        "{}{} >/dev/null 2>&1 </dev/null &",
        envs,
        argv_to_shell(&argv)
    );
    use std::os::unix::process::CommandExt;
    Command::new("sh")
        .arg("-c")
        .arg(script)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .status()
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Remove backspace overstrike sequences and ANSI escapes from man output.
fn clean_terminal_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\x08' => {
                out.pop();
            }
            '\x1b' => {
                if chars.peek() == Some(&'[') {
                    chars.next();
                    for n in chars.by_ref() {
                        if ('@'..='~').contains(&n) {
                            break;
                        }
                    }
                }
            }
            c => out.push(c),
        }
    }
    out
}

pub fn man_page(e: &AppEntry) -> Option<String> {
    which("man")?;
    let mut cands: Vec<String> = Vec::new();
    if e.kind != Kind::Flatpak {
        if let Some(first) = clean_exec(&e.exec).first() {
            let b = Path::new(first)
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            if !b.to_lowercase().ends_with(".appimage") && b != "env" && b != "sh" {
                cands.push(b);
            }
        }
    }
    cands.push(e.id.rsplit('.').next().unwrap_or(&e.id).to_lowercase());
    cands.push(e.name.to_lowercase().replace(' ', "-"));
    cands.dedup();
    for c in cands {
        if c.is_empty()
            || !c
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || "._+-".contains(ch))
        {
            continue;
        }
        let exists = Command::new("man")
            .args(["-w", &c])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
            .is_ok_and(|o| {
                o.status.success() && String::from_utf8_lossy(&o.stdout).trim().starts_with('/')
            });
        if !exists {
            continue;
        }
        let out = Command::new("man")
            .env("MANPAGER", "cat")
            .env("PAGER", "cat")
            .env("MANWIDTH", "100")
            .env("GROFF_NO_SGR", "1")
            .env_remove("MAN_KEEP_FORMATTING")
            .arg(&c)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        if out.status.success() && !out.stdout.is_empty() {
            return Some(clean_terminal_text(&String::from_utf8_lossy(&out.stdout)));
        }
    }
    None
}

/// Convert AppStream/HTML-ish markup into plain text, skipping translated nodes.
pub fn markup_to_text(s: &str) -> String {
    let mut out = String::new();
    let mut skip = 0usize;
    let mut rest = s;
    while let Some(lt) = rest.find('<') {
        if skip == 0 {
            push_text(&mut out, &rest[..lt]);
        }
        let Some(gt) = rest[lt..].find('>') else {
            break;
        };
        let tag = &rest[lt + 1..lt + gt];
        rest = &rest[lt + gt + 1..];
        let closing = tag.starts_with('/');
        let self_closing = tag.ends_with('/');
        let name = tag
            .trim_start_matches('/')
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()
            .unwrap_or("")
            .to_lowercase();
        if skip > 0 {
            if closing {
                skip -= 1;
            } else if !self_closing {
                skip += 1;
            }
            continue;
        }
        if !closing && tag.contains("xml:lang") && !self_closing {
            skip = 1;
            continue;
        }
        match (name.as_str(), closing) {
            ("p", true) | ("ul", true) | ("ol", true) => out.push_str("\n\n"),
            ("li", false) => out.push_str("\n  • "),
            ("br", _) => out.push('\n'),
            _ => {}
        }
    }
    if skip == 0 {
        push_text(&mut out, rest);
    }
    let mut cleaned = String::new();
    let mut nl = 0;
    for line in out.lines() {
        let t = line.trim_end();
        if t.trim().is_empty() {
            nl += 1;
            if nl == 1 && !cleaned.is_empty() {
                cleaned.push('\n');
            }
        } else {
            nl = 0;
            let t = t.trim_start();
            if t.starts_with('•') {
                cleaned.push_str("  ");
            }
            cleaned.push_str(t);
            cleaned.push('\n');
        }
    }
    cleaned.trim().to_string()
}

fn push_text(out: &mut String, t: &str) {
    let t = t
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'");
    let mut last_space = out.ends_with([' ', '\n']);
    for c in t.chars() {
        if c.is_whitespace() {
            if !last_space {
                out.push(' ');
                last_space = true;
            }
        } else {
            out.push(c);
            last_space = false;
        }
    }
}

fn extract_description(xml: &str) -> Option<String> {
    let mut idx = 0;
    while let Some(pos) = xml[idx..].find("<description") {
        let start = idx + pos;
        let tag_end = start + xml[start..].find('>')?;
        let tag = &xml[start..tag_end];
        let end = tag_end + xml[tag_end..].find("</description>")?;
        if !tag.contains("xml:lang") {
            let t = markup_to_text(&xml[tag_end + 1..end]);
            return (!t.is_empty()).then_some(t);
        }
        idx = end;
    }
    None
}

fn flatpak_bases(e: &AppEntry) -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(d) = &e.flatpak_dir {
        v.push(d.clone());
    }
    if let Some(d) = dirs::data_dir() {
        v.push(d.join("flatpak"));
    }
    v.push("/var/lib/flatpak".into());
    v
}

pub fn local_description(e: &AppEntry) -> String {
    let mut files: Vec<PathBuf> = Vec::new();
    let stem = e
        .desktop_path
        .as_ref()
        .and_then(|p| p.file_stem())
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let mut ids = vec![e.id.clone()];
    if !stem.is_empty() && stem != e.id {
        ids.push(stem);
    }
    let mut share_dirs: Vec<PathBuf> = xdg_data_dirs();
    if let Some(d) = dirs::data_dir() {
        share_dirs.insert(0, d);
    }
    if e.kind == Kind::Flatpak {
        for b in flatpak_bases(e) {
            share_dirs.insert(
                0,
                b.join("app").join(&e.id).join("current/active/files/share"),
            );
        }
    }
    for d in &share_dirs {
        for id in &ids {
            for sub in ["metainfo", "appdata"] {
                for ext in ["metainfo.xml", "appdata.xml"] {
                    files.push(d.join(sub).join(format!("{id}.{ext}")));
                    files.push(d.join(sub).join(format!("{id}.desktop.{ext}")));
                }
            }
        }
    }
    let mut desc = String::new();
    if !e.summary.is_empty() {
        desc.push_str(&e.summary);
    }
    if let Some(long) = files.iter().find_map(|f| {
        std::fs::read_to_string(f)
            .ok()
            .and_then(|x| extract_description(&x))
    }) {
        if !desc.is_empty() {
            desc.push_str("\n\n");
        }
        desc.push_str(&long);
    }
    if desc.is_empty() {
        "No description available for this application.".into()
    } else {
        desc
    }
}

pub enum UninstallPlan {
    /// Run as a tracked background job.
    Job(Vec<String>, Vec<(String, String)>),
    /// Needs root: drop out of the TUI and run interactively (sudo prompt).
    Interactive(String),
    DeleteFiles(Vec<PathBuf>),
    /// NixOS: install this package list for everyone and rebuild (in the real terminal).
    NixSystem(crate::nixos::List),
    Unsupported(String),
}

pub fn uninstall_plan(e: &AppEntry) -> UninstallPlan {
    match e.kind {
        Kind::Flatpak | Kind::Flathub => UninstallPlan::Job(
            vec![
                "flatpak".into(),
                "uninstall".into(),
                "-y".into(),
                e.flatpak_scope_flag(),
                e.id.clone(),
            ],
            e.flatpak_env(),
        ),
        Kind::Nixpkgs => {
            UninstallPlan::Unsupported("Remove nixpkgs packages from the NixOS screen.".into())
        }
        Kind::GitHub => UninstallPlan::Unsupported(
            "app_killer has no record of installing this app from GitHub.".into(),
        ),
        Kind::Snap => {
            UninstallPlan::Interactive(format!("sudo snap remove {}", shell_quote(&e.id)))
        }
        Kind::AppImage => {
            let mut files: Vec<PathBuf> = e.appimage_path.iter().cloned().collect();
            if let (Some(d), Some(home)) = (&e.desktop_path, dirs::home_dir()) {
                if d.starts_with(home) {
                    files.push(d.clone());
                }
            }
            if files.is_empty() {
                UninstallPlan::Unsupported("Couldn't locate the AppImage file.".into())
            } else {
                UninstallPlan::DeleteFiles(files)
            }
        }
        Kind::Native if e.nix.is_some() => {
            use crate::nixos::{self, Origin};
            let info = e.nix.as_ref().expect("checked");
            if let Some(why) = nixos::cant_remove(info) {
                return UninstallPlan::Unsupported(why);
            }
            match &info.origin {
                Origin::Managed(attr) => match nixos::detect().filter(|s| s.system_ready()) {
                    Some(s) => UninstallPlan::NixSystem(nixos::read_list(&s).without(attr)),
                    None => UninstallPlan::Unsupported(
                        "app_killer's NixOS module isn't set up any more, so it can't change the package list.".into(),
                    ),
                },
                Origin::Profile(el, legacy) => {
                    UninstallPlan::Job(nixos::user_remove_argv(el, *legacy), vec![])
                }
                _ => UninstallPlan::Unsupported("Unknown NixOS origin.".into()),
            }
        }
        Kind::Native => {
            let Some(path) = &e.desktop_path else {
                return UninstallPlan::Unsupported(
                    "No desktop entry to trace back to a package.".into(),
                );
            };
            match owning_package(path) {
                Some((mgr, pkg)) => UninstallPlan::Interactive(match mgr {
                    "dpkg" => format!("sudo apt-get remove {}", shell_quote(&pkg)),
                    "rpm" if which("dnf").is_some() => {
                        format!("sudo dnf remove {}", shell_quote(&pkg))
                    }
                    "rpm" if which("zypper").is_some() => {
                        format!("sudo zypper remove {}", shell_quote(&pkg))
                    }
                    "rpm" => format!("sudo rpm -e {}", shell_quote(&pkg)),
                    _ => format!("sudo pacman -R {}", shell_quote(&pkg)),
                }),
                None if dirs::home_dir().is_some_and(|h| path.starts_with(h)) => {
                    UninstallPlan::DeleteFiles(vec![path.clone()])
                }
                None => UninstallPlan::Unsupported(
                    "Couldn't determine which package owns this application.".into(),
                ),
            }
        }
    }
}

fn run_out(argv: &[&str]) -> Option<String> {
    let out = Command::new(argv[0])
        .args(&argv[1..])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
}

pub fn owning_package(path: &Path) -> Option<(&'static str, String)> {
    let p = path.to_str()?;
    if which("dpkg-query").is_some() {
        if let Some(o) = run_out(&["dpkg-query", "-S", p]) {
            return Some(("dpkg", o.split(':').next()?.trim().to_string()));
        }
    }
    if which("rpm").is_some() {
        if let Some(o) = run_out(&["rpm", "-qf", "--qf", "%{NAME}", p]) {
            return Some(("rpm", o));
        }
    }
    if which("pacman").is_some() {
        if let Some(o) = run_out(&["pacman", "-Qqo", p]) {
            return Some(("pacman", o));
        }
    }
    None
}

// ---------- Flatpak sandbox permissions ----------

pub const PERMS: [(&str, &str); 4] = [
    ("Network access", "network"),
    ("Entire filesystem (host)", "host"),
    ("Home folder", "home"),
    ("Downloads folder", "xdg-download"),
];

pub fn read_perms(e: &AppEntry) -> Result<[bool; 4], String> {
    if which("flatpak").is_none() {
        return Err("flatpak is not installed".into());
    }
    let out = Command::new("flatpak")
        .envs(e.flatpak_env())
        .args(["info", "--show-permissions", &e.id])
        .stdin(Stdio::null())
        .output()
        .map_err(|x| x.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let ctx = crate::scan::parse_ini_section(&text, "[Context]");
    let list = |k: &str| -> Vec<String> {
        ctx.get(k)
            .map(|v| {
                v.split(';')
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string())
                    .collect()
            })
            .unwrap_or_default()
    };
    let shared = list("shared");
    let fs = list("filesystems");
    let has_fs = |name: &str| {
        fs.iter().any(|f| {
            f == name || f.starts_with(&format!("{name}:")) || f.starts_with(&format!("{name}/"))
        })
    };
    Ok([
        shared.iter().any(|s| s == "network"),
        has_fs("host"),
        has_fs("home"),
        has_fs("xdg-download"),
    ])
}

pub fn perm_override_arg(idx: usize, allow: bool) -> String {
    let key = PERMS[idx].1;
    match (idx, allow) {
        (0, true) => "--share=network".into(),
        (0, false) => "--unshare=network".into(),
        (_, true) => format!("--filesystem={key}"),
        (_, false) => format!("--nofilesystem={key}"),
    }
}

pub fn apply_perms(e: &AppEntry, current: [bool; 4], desired: [bool; 4]) -> Result<usize, String> {
    let args: Vec<String> = (0..4)
        .filter(|&i| current[i] != desired[i])
        .map(|i| perm_override_arg(i, desired[i]))
        .collect();
    if args.is_empty() {
        return Ok(0);
    }
    let out = Command::new("flatpak")
        .envs(e.flatpak_env())
        .arg("override")
        .arg("--user")
        .args(&args)
        .arg(&e.id)
        .stdin(Stdio::null())
        .output()
        .map_err(|x| x.to_string())?;
    if out.status.success() {
        Ok(args.len())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

pub fn list_flatpak_apps(scope_flag: &str, env: &[(String, String)]) -> Vec<String> {
    Command::new("flatpak")
        .envs(env.iter().cloned())
        .args(["list", "--app", "--columns=application", scope_flag])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exec_field_codes_removed() {
        assert_eq!(
            clean_exec("/usr/bin/flatpak run org.x.Y @@u %U @@"),
            vec!["/usr/bin/flatpak", "run", "org.x.Y"]
        );
        assert_eq!(clean_exec("app --pct=50%%"), vec!["app", "--pct=50%"]);
    }

    #[test]
    fn markup() {
        let t = markup_to_text("<p>Hello &amp; welcome</p><p xml:lang=\"de\">Hallo</p><ul><li>One</li><li>Two</li></ul>");
        assert!(t.starts_with("Hello & welcome"));
        assert!(!t.contains("Hallo"));
        assert!(t.contains("• One") && t.contains("• Two"));
    }

    #[test]
    fn quoting() {
        assert_eq!(shell_quote("plain-arg"), "plain-arg");
        assert_eq!(shell_quote("it's"), "'it'\\''s'");
    }
}
