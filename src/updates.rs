// SPDX-License-Identifier: MIT OR Apache-2.0
//! Checking for and applying software updates: Flatpak (any installation),
//! the system package manager (apt, dnf, zypper, pacman) and Snap.
use crate::model::Kind;
use crate::system::{shell_quote, which};
use ratatui::style::Color;
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// Extra environment variables for a command, e.g. FLATPAK_USER_DIR.
pub type Env = Vec<(String, String)>;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Source {
    Flatpak,
    Apt,
    Dnf,
    Zypper,
    Pacman,
    Snap,
    GitHub,
    /// The whole NixOS system (a newer nixpkgs release).
    NixOS,
    /// Packages installed just for the user with Nix.
    NixProfile,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Source::Flatpak => "FLATPAK",
            Source::Apt => "APT",
            Source::Dnf => "DNF",
            Source::Zypper => "ZYPPER",
            Source::Pacman => "PACMAN",
            Source::Snap => "SNAP",
            Source::GitHub => "GITHUB",
            Source::NixOS => "NIXOS",
            Source::NixProfile => "NIX",
        }
    }
    pub fn color(self) -> Color {
        match self {
            Source::Flatpak => Kind::Flatpak.color(),
            Source::Snap => Kind::Snap.color(),
            Source::GitHub => Kind::GitHub.color(),
            Source::NixOS | Source::NixProfile => Color::Rgb(82, 119, 195),
            _ => Kind::Native.color(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Update {
    pub source: Source,
    /// Package name / snap name / Flatpak ref (`app.id//branch`).
    pub id: String,
    pub name: String,
    pub current: String,
    pub new: String,
    /// Flatpak installation: "user" or "system".
    pub scope: String,
    /// Extra environment (FLATPAK_USER_DIR for custom installations).
    pub env: Vec<(String, String)>,
    pub selected: bool,
    /// For GitHub: the release file to download and install.
    pub gh: Option<Box<crate::github::Pending>>,
}

impl Update {
    /// The plain application id, without a Flatpak branch suffix.
    pub fn app_id(&self) -> &str {
        self.id.split("//").next().unwrap_or(&self.id)
    }
}

#[derive(Default)]
pub struct CheckResult {
    pub items: Vec<Update>,
    pub sources: Vec<String>,
    pub notes: Vec<String>,
}

/// Runs a command and returns (success, stdout, stderr).
fn run(argv: &[&str], env: &[(String, String)]) -> Option<(bool, String, String)> {
    which(argv[0])?;
    let o = Command::new(argv[0])
        .args(&argv[1..])
        .envs(env.iter().cloned())
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output()
        .ok()?;
    Some((
        o.status.success(),
        String::from_utf8_lossy(&o.stdout).into_owned(),
        String::from_utf8_lossy(&o.stderr).trim().to_string(),
    ))
}

fn first_line(s: &str) -> String {
    s.lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim()
        .to_string()
}

/// The system package manager in use, if any.
pub fn native_source() -> Option<Source> {
    if which("apt-get").is_some() && which("dpkg").is_some() {
        Some(Source::Apt)
    } else if which("dnf").is_some() {
        Some(Source::Dnf)
    } else if which("zypper").is_some() {
        Some(Source::Zypper)
    } else if which("pacman").is_some() {
        Some(Source::Pacman)
    } else {
        None
    }
}

pub fn check_all(
    extra_flatpak_dirs: &[PathBuf],
    gh: Option<crate::github::CheckInput>,
) -> CheckResult {
    let mut r = CheckResult::default();
    if which("flatpak").is_some() {
        let mut installs: Vec<(&str, Env, String)> = vec![
            ("user", vec![], "Flatpak (user)".into()),
            ("system", vec![], "Flatpak (system)".into()),
        ];
        for d in extra_flatpak_dirs {
            installs.push((
                "user",
                vec![("FLATPAK_USER_DIR".into(), d.display().to_string())],
                format!("Flatpak ({})", d.display()),
            ));
        }
        for (scope, env, label) in installs {
            check_flatpak(scope, &env, &label, &mut r);
        }
    }
    match native_source() {
        Some(Source::Apt) => check_apt(&mut r),
        Some(Source::Dnf) => check_dnf(&mut r),
        Some(Source::Zypper) => check_zypper(&mut r),
        Some(Source::Pacman) => check_pacman(&mut r),
        _ => {}
    }
    if which("snap").is_some() {
        check_snap(&mut r);
    }
    if let Some(s) = crate::nixos::detect() {
        check_nixos(&s, &mut r);
    }
    if let Some(input) = gh {
        r.sources.push("GitHub".into());
        let (found, notes) = crate::github::check(&input);
        r.notes.extend(notes);
        for f in found {
            r.items.push(Update {
                source: Source::GitHub,
                id: f.repo,
                name: f.name,
                current: f.current,
                new: f.pending.tag.clone(),
                scope: String::new(),
                env: vec![],
                selected: false,
                gh: Some(Box::new(f.pending)),
            });
        }
    }
    if r.sources.is_empty() {
        r.notes.push(
            "No supported package managers were found (flatpak, apt, dnf, zypper, pacman, snap, nix)."
                .into(),
        );
    }
    r
}

fn check_flatpak(scope: &str, env: &[(String, String)], label: &str, r: &mut CheckResult) {
    let flag = format!("--{scope}");
    let Some((_, list, _)) = run(
        &[
            "flatpak",
            "list",
            &flag,
            "--columns=application,branch,version",
        ],
        env,
    ) else {
        return;
    };
    let mut current: HashMap<(String, String), String> = HashMap::new();
    for l in list.lines() {
        let c: Vec<&str> = l.split('\t').collect();
        if c.len() >= 2 && !c[0].trim().is_empty() {
            current.insert(
                (c[0].trim().into(), c[1].trim().into()),
                c.get(2).unwrap_or(&"").trim().into(),
            );
        }
    }
    if current.is_empty() {
        return; // nothing installed here
    }
    r.sources.push(label.to_string());
    match run(
        &[
            "flatpak",
            "remote-ls",
            "--updates",
            &flag,
            "--columns=name,application,version,branch",
        ],
        env,
    ) {
        Some((true, out, _)) => {
            for l in out.lines() {
                let c: Vec<&str> = l.split('\t').map(str::trim).collect();
                if c.len() < 2 || c[1].is_empty() {
                    continue;
                }
                let (name, app, ver, branch) = (
                    c[0],
                    c[1],
                    c.get(2).copied().unwrap_or(""),
                    c.get(3).copied().unwrap_or(""),
                );
                let cur = current
                    .get(&(app.to_string(), branch.to_string()))
                    .cloned()
                    .unwrap_or_default();
                let new = if ver.is_empty() || ver == cur {
                    "new build".to_string()
                } else {
                    ver.to_string()
                };
                r.items.push(Update {
                    source: Source::Flatpak,
                    id: if branch.is_empty() {
                        app.to_string()
                    } else {
                        format!("{app}//{branch}")
                    },
                    name: if name.is_empty() {
                        app.to_string()
                    } else {
                        name.to_string()
                    },
                    current: cur,
                    new,
                    scope: scope.to_string(),
                    env: env.to_vec(),
                    selected: false,
                    gh: None,
                });
            }
        }
        Some((false, _, err)) => r.notes.push(format!("{label}: {}", first_line(&err))),
        None => {}
    }
}

fn native_item(source: Source, name: &str, current: &str, new: &str) -> Update {
    Update {
        source,
        id: name.to_string(),
        name: name.to_string(),
        current: current.to_string(),
        new: new.to_string(),
        scope: String::new(),
        env: vec![],
        selected: false,
        gh: None,
    }
}

fn check_apt(r: &mut CheckResult) {
    r.sources.push("apt".into());
    let Some((_, out, _)) = run(&["apt", "list", "--upgradable"], &[]) else {
        return;
    };
    // name/suite newver arch [upgradable from: oldver]
    for l in out.lines().filter(|l| l.contains("[upgradable from:")) {
        let t: Vec<&str> = l.split_whitespace().collect();
        if t.len() >= 6 {
            let name = t[0].split('/').next().unwrap_or(t[0]);
            r.items.push(native_item(
                Source::Apt,
                name,
                t[5].trim_end_matches(']'),
                t[1],
            ));
        }
    }
    r.notes
        .push("apt: list is based on the last package-list refresh (press R to refresh).".into());
}

fn check_dnf(r: &mut CheckResult) {
    r.sources.push("dnf".into());
    let Some((_, out, _)) = run(&["dnf", "check-update", "-q"], &[]) else {
        return;
    };
    for l in out.lines() {
        let t: Vec<&str> = l.split_whitespace().collect();
        if t.len() < 3 || !t[0].contains('.') || l.starts_with(' ') || t[0].ends_with(':') {
            continue;
        }
        let name = t[0].rsplit_once('.').map(|(n, _)| n).unwrap_or(t[0]);
        r.items.push(native_item(Source::Dnf, name, "", t[1]));
    }
}

fn check_zypper(r: &mut CheckResult) {
    r.sources.push("zypper".into());
    let Some((_, out, _)) = run(
        &["zypper", "--non-interactive", "--quiet", "list-updates"],
        &[],
    ) else {
        return;
    };
    for l in out.lines() {
        let c: Vec<&str> = l.split('|').map(str::trim).collect();
        if c.len() >= 5 && c[0] == "v" {
            r.items.push(native_item(Source::Zypper, c[2], c[3], c[4]));
        }
    }
}

fn check_pacman(r: &mut CheckResult) {
    r.sources.push("pacman".into());
    let out = if which("checkupdates").is_some() {
        run(&["checkupdates"], &[])
    } else {
        r.notes
            .push("pacman: install pacman-contrib (checkupdates) for an up-to-date list.".into());
        run(&["pacman", "-Qu"], &[])
    };
    let Some((_, out, _)) = out else { return };
    for l in out.lines() {
        let t: Vec<&str> = l.split_whitespace().collect();
        if t.len() >= 4 && t[2] == "->" {
            r.items.push(native_item(Source::Pacman, t[0], t[1], t[3]));
        }
    }
}

fn check_snap(r: &mut CheckResult) {
    r.sources.push("snap".into());
    let mut current = HashMap::new();
    if let Some((_, out, _)) = run(&["snap", "list"], &[]) {
        for l in out.lines().skip(1) {
            let t: Vec<&str> = l.split_whitespace().collect();
            if t.len() >= 2 {
                current.insert(t[0].to_string(), t[1].to_string());
            }
        }
    }
    let Some((_, out, _)) = run(&["snap", "refresh", "--list"], &[]) else {
        return;
    };
    for l in out.lines() {
        let t: Vec<&str> = l.split_whitespace().collect();
        if t.len() >= 2 && t[0] != "Name" {
            let cur = current.get(t[0]).cloned().unwrap_or_default();
            r.items.push(native_item(Source::Snap, t[0], &cur, t[1]));
        }
    }
}

fn check_nixos(s: &crate::nixos::Setup, r: &mut CheckResult) {
    r.sources.push(format!("NixOS ({})", s.channel));
    let c = crate::nixos::check_updates(s);
    r.notes.extend(c.notes);
    if let Some((cur, new)) = c.system {
        let mut u = native_item(Source::NixOS, "system", &cur, &new);
        u.name = format!("NixOS system ({})", s.channel);
        r.items.push(u);
    }
    if let Some((cur, new, n)) = c.profile {
        let mut u = native_item(Source::NixProfile, "profile", &cur, &new);
        u.name = format!("Your Nix packages ({n})");
        r.items.push(u);
    }
}

// ---------- applying ----------

pub struct FlatpakJob {
    pub title: String,
    pub argv: Vec<String>,
    pub env: Vec<(String, String)>,
    pub app_id: Option<String>,
}

#[derive(Default)]
pub struct UpdatePlan {
    /// Run in the background as tracked jobs.
    pub jobs: Vec<FlatpakJob>,
    /// Need root: run in the real terminal so sudo can prompt.
    pub shell: Vec<String>,
    pub notes: Vec<String>,
    /// GitHub releases to download, verify and install (background jobs).
    pub github: Vec<crate::github::Pending>,
}

fn is_root() -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata("/proc/self")
        .map(|m| m.uid() == 0)
        .unwrap_or(false)
}

fn sudo(cmd: &str) -> String {
    if is_root() {
        cmd.to_string()
    } else {
        format!("sudo {cmd}")
    }
}

/// Build the commands for the given updates. `all` updates everything from
/// each source that has updates instead of naming individual packages.
pub fn plan(items: &[&Update], all: bool) -> UpdatePlan {
    let mut p = UpdatePlan::default();
    // Flatpak: one job per installation, since flatpak locks each one.
    let mut groups: Vec<(String, Env, Vec<&Update>)> = Vec::new();
    for u in items.iter().filter(|u| u.source == Source::Flatpak) {
        match groups
            .iter_mut()
            .find(|(s, e, _)| *s == u.scope && *e == u.env)
        {
            Some(g) => g.2.push(u),
            None => groups.push((u.scope.clone(), u.env.clone(), vec![u])),
        }
    }
    for (scope, env, us) in groups {
        let mut argv: Vec<String> = vec![
            "flatpak".into(),
            "update".into(),
            "-y".into(),
            format!("--{scope}"),
        ];
        if !all {
            argv.extend(us.iter().map(|u| u.id.clone()));
        }
        let title = if us.len() == 1 && !all {
            format!("Update {}", us[0].name)
        } else if all {
            format!("Update all Flatpaks ({scope})")
        } else {
            format!("Update {} Flatpaks ({scope})", us.len())
        };
        let app_id = (us.len() == 1 && !all).then(|| us[0].app_id().to_string());
        p.jobs.push(FlatpakJob {
            title,
            argv,
            env,
            app_id,
        });
    }
    // GitHub: one job per repository.
    for u in items.iter().filter(|u| u.source == Source::GitHub) {
        if let Some(g) = &u.gh {
            p.github.push((**g).clone());
        }
    }
    // Native + Snap.
    let names = |s: Source| -> Vec<String> {
        items
            .iter()
            .filter(|u| u.source == s)
            .map(|u| shell_quote(&u.id))
            .collect()
    };
    // Nix: the user's own packages in the background, the system in the real terminal.
    if items.iter().any(|u| u.source == Source::NixProfile) {
        p.jobs.push(FlatpakJob {
            title: "Update your Nix packages".into(),
            argv: crate::nixos::user_upgrade_argv(),
            env: vec![],
            app_id: None,
        });
    }
    if items.iter().any(|u| u.source == Source::NixOS) {
        if let Some(s) = crate::nixos::detect() {
            p.shell
                .push(crate::nixos::system_update_commands(&s).join(" && "));
        }
    }
    for s in [
        Source::Apt,
        Source::Dnf,
        Source::Zypper,
        Source::Pacman,
        Source::Snap,
    ] {
        let n = names(s);
        if n.is_empty() {
            continue;
        }
        let pk = n.join(" ");
        let cmd = match (s, all) {
            (Source::Apt, true) => "apt-get upgrade".to_string(),
            (Source::Apt, false) => format!("apt-get install --only-upgrade {pk}"),
            (Source::Dnf, true) => "dnf upgrade".to_string(),
            (Source::Dnf, false) => format!("dnf upgrade {pk}"),
            (Source::Zypper, true) => "zypper update".to_string(),
            (Source::Zypper, false) => format!("zypper update {pk}"),
            (Source::Pacman, _) => {
                if !all {
                    p.notes.push("Arch doesn't support partial upgrades, so pacman will upgrade every package.".into());
                }
                "pacman -Syu".to_string()
            }
            (Source::Snap, true) => "snap refresh".to_string(),
            (Source::Snap, false) => format!("snap refresh {pk}"),
            (Source::Flatpak | Source::GitHub | Source::NixOS | Source::NixProfile, _) => {
                unreachable!()
            }
        };
        p.shell.push(sudo(&cmd));
    }
    p
}

/// Command that refreshes the system package lists, if one is needed.
pub fn refresh_command() -> Option<String> {
    match native_source()? {
        Source::Apt => Some(sudo("apt-get update")),
        Source::Dnf => Some(sudo("dnf makecache")),
        Source::Zypper => Some(sudo("zypper refresh")),
        _ => None, // checkupdates refreshes on its own; `pacman -Sy` alone is unsafe
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn up(source: Source, id: &str, scope: &str) -> Update {
        Update {
            source,
            id: id.into(),
            name: id.into(),
            current: "1".into(),
            new: "2".into(),
            scope: scope.into(),
            env: vec![],
            selected: false,
            gh: None,
        }
    }

    #[test]
    fn plan_groups_flatpaks_and_needs_root_for_native() {
        let a = up(Source::Flatpak, "org.a.A//stable", "user");
        let b = up(Source::Flatpak, "org.b.B//stable", "system");
        let c = up(Source::Apt, "vim", "");
        let p = plan(&[&a, &b, &c], false);
        assert_eq!(p.jobs.len(), 2);
        assert_eq!(
            p.jobs[0].argv,
            vec!["flatpak", "update", "-y", "--user", "org.a.A//stable"]
        );
        assert_eq!(p.jobs[0].app_id.as_deref(), Some("org.a.A"));
        assert_eq!(p.shell.len(), 1);
        assert!(p.shell[0].ends_with("apt-get install --only-upgrade vim"));
    }

    #[test]
    fn pacman_is_always_full_upgrade() {
        let a = up(Source::Pacman, "vim", "");
        let p = plan(&[&a], false);
        assert!(p.shell[0].ends_with("pacman -Syu"));
        assert!(!p.notes.is_empty());
    }
}
