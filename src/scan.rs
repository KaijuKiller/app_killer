// SPDX-License-Identifier: MIT OR Apache-2.0
//! Discovery of installed software: .desktop entries (native, Flatpak, Snap,
//! integrated AppImages) plus loose AppImage files in common folders.
use crate::icons::{load_pixels, IconIndex};
use crate::model::{AppEntry, Kind};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub const ICON_W: u32 = 8;
pub const ICON_H: u32 = 8;

pub fn xdg_data_dirs() -> Vec<PathBuf> {
    let v = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
    let mut out: Vec<PathBuf> = v
        .split(':')
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .collect();
    if out.is_empty() {
        out = vec!["/usr/local/share".into(), "/usr/share".into()];
    }
    out
}

/// Application directories in priority order (earlier overrides later).
fn app_dirs(extra_flatpak: &[PathBuf]) -> Vec<(PathBuf, Option<PathBuf>)> {
    let mut v: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
    if let Some(d) = dirs::data_dir() {
        v.push((d.join("applications"), None));
        v.push((d.join("flatpak/exports/share/applications"), None));
    }
    for x in extra_flatpak {
        v.push((x.join("exports/share/applications"), Some(x.clone())));
    }
    v.push(("/var/lib/flatpak/exports/share/applications".into(), None));
    v.push(("/var/lib/snapd/desktop/applications".into(), None));
    for d in xdg_data_dirs() {
        v.push((d.join("applications"), None));
    }
    if crate::nixos::detect().is_some() {
        v.extend(crate::nixos::app_dirs().into_iter().map(|d| (d, None)));
    }
    let mut seen = HashSet::new();
    v.retain(|(p, _)| seen.insert(p.clone()));
    v
}

pub fn scan(extra_flatpak: &[PathBuf], icons: &IconIndex) -> Vec<AppEntry> {
    let mut out = Vec::new();
    let mut seen_ids = HashSet::new();
    for (dir, custom) in app_dirs(extra_flatpak) {
        let mut files = Vec::new();
        collect_desktop(&dir, &dir, 0, &mut files);
        for (id, path) in files {
            if !seen_ids.insert(id.clone()) {
                continue;
            }
            if let Some(e) = parse_desktop(&path, &id, custom.as_ref()) {
                out.push(e);
            }
        }
    }
    if let Some(nix) = crate::nixos::Installed::load() {
        for e in out.iter_mut().filter(|e| e.kind == Kind::Native) {
            e.nix = e.desktop_path.as_deref().and_then(|p| nix.info(p));
        }
    }
    let known: HashSet<PathBuf> = out.iter().filter_map(|e| e.appimage_path.clone()).collect();
    out.extend(scan_appimages(&known));

    for e in out.iter_mut() {
        e.icon_path = icons
            .find(&e.icon_name)
            .or_else(|| icons.find(&e.name.to_lowercase()));
        e.icon = e
            .icon_path
            .as_ref()
            .and_then(|p| load_pixels(p, ICON_W, ICON_H));
    }
    out.sort_by_key(|e| e.name.to_lowercase());
    out
}

fn collect_desktop(root: &Path, dir: &Path, depth: usize, out: &mut Vec<(String, PathBuf)>) {
    if depth > 3 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            collect_desktop(root, &p, depth + 1, out);
        } else if p.extension().is_some_and(|e| e == "desktop") {
            let rel = p
                .strip_prefix(root)
                .unwrap_or(&p)
                .to_string_lossy()
                .replace('/', "-");
            out.push((rel, p));
        }
    }
}

pub fn parse_ini_section(text: &str, section: &str) -> HashMap<String, String> {
    let mut kv = HashMap::new();
    let mut inside = false;
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            inside = l == section;
            continue;
        }
        if !inside || l.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = l.split_once('=') {
            kv.entry(k.trim().to_string())
                .or_insert_with(|| v.trim().to_string());
        }
    }
    kv
}

fn parse_desktop(path: &Path, id: &str, custom: Option<&PathBuf>) -> Option<AppEntry> {
    let text = std::fs::read_to_string(path).ok()?;
    let kv = parse_ini_section(&text, "[Desktop Entry]");
    let get = |k: &str| kv.get(k).cloned().unwrap_or_default();
    if get("Type") != "Application" || get("NoDisplay") == "true" || get("Hidden") == "true" {
        return None;
    }
    let name = get("Name");
    if name.is_empty() {
        return None;
    }
    let try_exec = get("TryExec");
    if !try_exec.is_empty()
        && crate::system::which(&try_exec).is_none()
        && !Path::new(&try_exec).exists()
    {
        return None;
    }
    let exec = get("Exec");
    let pstr = path.to_string_lossy();
    let stem = id.trim_end_matches(".desktop").to_string();
    let first = split_exec(&exec).into_iter().next().unwrap_or_default();

    let mut e = AppEntry::new(name, Kind::Native);
    e.summary = if !get("Comment").is_empty() {
        get("Comment")
    } else {
        get("GenericName")
    };
    e.icon_name = get("Icon");
    e.terminal = get("Terminal") == "true";
    e.exec = exec.clone();
    e.desktop_path = Some(path.to_path_buf());
    e.id = stem.clone();

    let home = dirs::home_dir().unwrap_or_default();
    if kv.contains_key("X-Flatpak") || pstr.contains("/flatpak/") || custom.is_some() {
        e.kind = Kind::Flatpak;
        e.id = kv.get("X-Flatpak").cloned().unwrap_or(stem);
        e.flatpak_dir = custom.cloned();
        e.flatpak_scope = Some(
            if custom.is_some() || path.starts_with(&home) {
                "user"
            } else {
                "system"
            }
            .into(),
        );
    } else if pstr.contains("/snapd/") || first.starts_with("/snap/") || exec.starts_with("snap ") {
        e.kind = Kind::Snap;
        e.id = stem.split('_').next().unwrap_or(&stem).to_string();
    } else if first.to_lowercase().ends_with(".appimage") || kv.contains_key("X-AppImage-Version") {
        e.kind = Kind::AppImage;
        if Path::new(&first).is_absolute() {
            e.appimage_path = Some(PathBuf::from(&first));
        }
    }
    if let Some(repo) = kv.get("X-AppKiller-Repo").filter(|r| r.contains('/')) {
        e.github = Some(repo.clone());
        if e.kind == Kind::Native {
            e.kind = Kind::GitHub;
        }
    }
    Some(e)
}

/// Minimal desktop-entry Exec tokenizer (handles double quotes and escapes).
pub fn split_exec(exec: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_q = false;
    let mut has = false;
    let mut chars = exec.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                if let Some(n) = chars.next() {
                    cur.push(n);
                    has = true;
                }
            }
            '"' => {
                in_q = !in_q;
                has = true;
            }
            c if c.is_whitespace() && !in_q => {
                if has {
                    out.push(std::mem::take(&mut cur));
                    has = false;
                }
            }
            c => {
                cur.push(c);
                has = true;
            }
        }
    }
    if has {
        out.push(cur);
    }
    out
}

fn scan_appimages(known: &HashSet<PathBuf>) -> Vec<AppEntry> {
    let mut dirs_: Vec<(PathBuf, usize)> = Vec::new();
    if let Some(h) = dirs::home_dir() {
        for d in [
            "Applications",
            "AppImages",
            "Apps",
            ".local/bin",
            "Downloads",
            "Desktop",
            "bin",
        ] {
            dirs_.push((h.join(d), 1));
        }
    }
    dirs_.push(("/opt".into(), 2));
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for (d, depth) in dirs_ {
        find_appimages(&d, depth, &mut |p| {
            if known.contains(&p) || !seen.insert(p.clone()) {
                return;
            }
            let fname = p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            let mut e = AppEntry::new(pretty_appimage_name(&fname), Kind::AppImage);
            e.id = fname.clone();
            e.summary = format!("AppImage at {}", p.display());
            e.icon_name = e.name.to_lowercase().replace(' ', "-");
            e.appimage_path = Some(p);
            out.push(e);
        });
    }
    out
}

fn find_appimages(dir: &Path, depth: usize, f: &mut dyn FnMut(PathBuf)) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if depth > 1 {
                find_appimages(&p, depth - 1, f);
            }
        } else if p
            .extension()
            .is_some_and(|x| x.to_string_lossy().eq_ignore_ascii_case("appimage"))
        {
            f(p);
        }
    }
}

fn pretty_appimage_name(fname: &str) -> String {
    let stem = fname.rsplit_once('.').map(|(a, _)| a).unwrap_or(fname);
    let mut parts = Vec::new();
    for part in stem.split(['-', '_']) {
        let p = part.trim_start_matches(['v', 'V']);
        if p.chars().next().is_some_and(|c| c.is_ascii_digit())
            || matches!(
                part,
                "x86" | "x86_64" | "amd64" | "aarch64" | "64" | "linux" | "Linux"
            )
        {
            break;
        }
        parts.push(part);
    }
    if parts.is_empty() {
        stem.to_string()
    } else {
        parts.join(" ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exec_tokens() {
        assert_eq!(
            split_exec(r#"env FOO=1 "/opt/My App/app" --x %U"#),
            vec!["env", "FOO=1", "/opt/My App/app", "--x", "%U"]
        );
    }

    #[test]
    fn appimage_names() {
        assert_eq!(pretty_appimage_name("Krita-5.2.1-x86_64.AppImage"), "Krita");
        assert_eq!(pretty_appimage_name("Obsidian-1.4.16.AppImage"), "Obsidian");
        assert_eq!(
            pretty_appimage_name("cool_tool-v2-linux.AppImage"),
            "cool tool"
        );
    }

    #[test]
    fn ini_sections() {
        let kv = parse_ini_section(
            "[Desktop Entry]\nName=A\nName=B\n[Other]\nName=C\n",
            "[Desktop Entry]",
        );
        assert_eq!(kv.get("Name").map(String::as_str), Some("A"));
    }
}
