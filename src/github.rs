// SPDX-License-Identifier: MIT OR Apache-2.0
//! GitHub releases: tracking repositories, picking the right release file for this computer,
//! verified downloads, installs for the current user only (AppImage, archive, single program,
//! Flatpak bundle) and app_killer's own self-update.
//!
//! Everything goes through the system `curl`, without signing in (public repositories only,
//! 60 requests an hour). Nothing here runs unless GitHub is switched on in Options.

use crate::config::TrackedRepo;
use crate::jobs::Ctx;
use crate::system::shell_quote;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

pub const API: &str = "https://api.github.com";

/// The API address; `APP_KILLER_GITHUB_API` overrides it (for testing against a local server).
fn api() -> String {
    std::env::var("APP_KILLER_GITHUB_API")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| API.to_string())
}
/// The automatic check asks GitHub about a repository at most this often.
pub const CACHE_SECS: u64 = 24 * 60 * 60;
const UA: &str = concat!("app_killer/", env!("CARGO_PKG_VERSION"));

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

// ------------------------------------------------------------------ repos and versions

/// `owner/name` from `owner/name`, a github.com URL (any page of the repo) or a git remote.
pub fn parse_repo(input: &str) -> Option<String> {
    let s = input.trim().trim_end_matches('/');
    let is_url = s.contains("github.com");
    let rest = [
        "https://github.com/",
        "http://github.com/",
        "https://www.github.com/",
        "github.com/",
        "www.github.com/",
        "git@github.com:",
    ]
    .iter()
    .find_map(|p| s.strip_prefix(p))
    .unwrap_or(s);
    let mut parts = rest.split('/');
    let (o, n) = (parts.next()?, parts.next()?);
    let n = n.strip_suffix(".git").unwrap_or(n);
    if !is_url && parts.next().is_some() {
        return None;
    }
    let ok = |p: &str| {
        !p.is_empty()
            && p.len() <= 100
            && p != "."
            && p != ".."
            && p.chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    (ok(o) && ok(n)).then(|| format!("{o}/{n}"))
}

/// app_killer's own repository, from Cargo.toml.
pub fn self_repo() -> Option<String> {
    parse_repo(env!("CARGO_PKG_REPOSITORY"))
}

/// `v1.2.3`, `1.2`, `app-1.2.3-rc1` → (1, 2, 3).
pub fn parse_version(s: &str) -> Option<(u64, u64, u64)> {
    let start = s.find(|c: char| c.is_ascii_digit())?;
    let core = s[start..]
        .split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .next()?;
    let mut it = core
        .split('.')
        .filter(|p| !p.is_empty())
        .map(|p| p.parse::<u64>().ok());
    let a = it.next()??;
    let b = it.next().unwrap_or(Some(0))?;
    let c = it.next().unwrap_or(Some(0))?;
    Some((a, b, c))
}

/// Is `new` a newer release than `cur`? Tags that aren't version numbers count as newer
/// whenever they differ.
pub fn is_newer(new: &str, cur: &str) -> bool {
    match (parse_version(new), parse_version(cur)) {
        (Some(a), Some(b)) => a > b,
        _ => new.trim_start_matches('v') != cur.trim_start_matches('v'),
    }
}

/// The version part of a tag: `v1.2.3` → `1.2.3`.
fn tag_version(tag: &str) -> &str {
    tag.find(|c: char| c.is_ascii_digit())
        .map(|i| &tag[i..])
        .unwrap_or(tag)
}

// ------------------------------------------------------------------ releases

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Asset {
    pub name: String,
    pub size: u64,
    pub url: String,
    /// `sha256:…` when GitHub knows the file's checksum.
    pub digest: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Release {
    pub tag: String,
    pub name: String,
    pub prerelease: bool,
    pub published: String,
    pub page: String,
    pub assets: Vec<Asset>,
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string()
}

/// Downloads must be https. Only when testing against a local API
/// (`APP_KILLER_GITHUB_API`) may they come from this computer over plain http.
fn download_url_ok(url: &str) -> bool {
    url.starts_with("https://")
        || (std::env::var_os("APP_KILLER_GITHUB_API").is_some()
            && url.starts_with("http://127.0.0.1:"))
}

fn parse_releases(v: &Value) -> Vec<Release> {
    let Some(arr) = v.as_array() else {
        return vec![];
    };
    arr.iter()
        .filter(|r| !r["draft"].as_bool().unwrap_or(false))
        .filter_map(|r| {
            let tag = s(r, "tag_name");
            if tag.is_empty() {
                return None;
            }
            let assets = r["assets"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| {
                            let name = s(x, "name");
                            let url = s(x, "browser_download_url");
                            (!name.is_empty() && download_url_ok(&url)).then(|| Asset {
                                name,
                                size: x["size"].as_u64().unwrap_or(0),
                                url,
                                digest: x["digest"].as_str().map(str::to_string),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            Some(Release {
                name: s(r, "name"),
                prerelease: r["prerelease"].as_bool().unwrap_or(false),
                published: s(r, "published_at"),
                page: s(r, "html_url"),
                tag,
                assets,
            })
        })
        .collect()
}

/// The newest releases of a repository (drafts are never visible without signing in).
pub fn fetch_releases(repo: &str) -> Result<Vec<Release>, String> {
    let url = format!("{}/repos/{repo}/releases?per_page=15", api());
    let out = Command::new("curl")
        .args(["-sS", "-L", "--max-time", "25", "-A", UA])
        .args(["-H", "Accept: application/vnd.github+json"])
        .args(["-H", "X-GitHub-Api-Version: 2022-11-28"])
        .args(["-w", "\n%{http_code}", &url])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("curl: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let (body, code) = text.rsplit_once('\n').unwrap_or(("", text.as_ref()));
    match code.trim() {
        "200" => serde_json::from_str::<Value>(body)
            .map(|v| parse_releases(&v))
            .map_err(|e| format!("unexpected answer from GitHub: {e}")),
        "404" => Err("repository not found (it may be private, renamed or deleted)".into()),
        "403" | "429" => {
            let msg = serde_json::from_str::<Value>(body)
                .ok()
                .and_then(|v| v["message"].as_str().map(str::to_string))
                .unwrap_or_default();
            if code.trim() == "429" || msg.to_lowercase().contains("rate limit") {
                Err("GitHub's limit of 60 checks an hour without signing in was reached; try again later".into())
            } else if msg.is_empty() {
                Err("GitHub refused the request (HTTP 403)".into())
            } else {
                Err(format!(
                    "GitHub refused the request: {}",
                    msg.lines().next().unwrap_or("")
                ))
            }
        }
        "000" | "" => Err(String::from_utf8_lossy(&out.stderr).trim().to_string()),
        c => Err(format!("GitHub answered HTTP {c}")),
    }
}

/// The newest usable release: drafts are skipped, pre-releases only when wanted.
pub fn latest(releases: &[Release], prereleases: bool) -> Option<&Release> {
    let mut best: Option<&Release> = None;
    for r in releases.iter().filter(|r| prereleases || !r.prerelease) {
        best = match best {
            None => Some(r),
            Some(b) => match (parse_version(&r.tag), parse_version(&b.tag)) {
                (Some(x), Some(y)) if x > y => Some(r),
                _ => Some(b),
            },
        };
    }
    best
}

// ------------------------------------------------------------------ choosing a file

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Arch {
    X86_64,
    Aarch64,
    Arm,
    Other,
}

pub fn arch() -> Arch {
    match std::env::consts::ARCH {
        "x86_64" => Arch::X86_64,
        "aarch64" => Arch::Aarch64,
        "arm" => Arch::Arm,
        _ => Arch::Other,
    }
}

impl Arch {
    fn words(self) -> &'static [&'static str] {
        match self {
            Arch::X86_64 => &["x86_64", "x86-64", "amd64", "x64", "linux64"],
            Arch::Aarch64 => &["aarch64", "arm64", "armv8"],
            Arch::Arm => &[
                "armhf",
                "armv7",
                "armv6",
                "armel",
                "arm32",
                "gnueabihf",
                "musleabihf",
            ],
            Arch::Other => &[],
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Arch::X86_64 => "x86_64",
            Arch::Aarch64 => "arm64",
            Arch::Arm => "32-bit ARM",
            Arch::Other => std::env::consts::ARCH,
        }
    }
    fn deb(self) -> &'static str {
        match self {
            Arch::X86_64 => "amd64",
            Arch::Aarch64 => "arm64",
            _ => "armhf",
        }
    }
    fn pacman(self) -> &'static str {
        match self {
            Arch::X86_64 => "x86_64",
            Arch::Aarch64 => "aarch64",
            _ => "armv7h",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AssetKind {
    AppImage,
    Archive,
    Binary,
    Flatpak,
    Deb,
    Rpm,
    ArchPkg,
    Other,
}

impl AssetKind {
    pub fn label(self) -> &'static str {
        match self {
            AssetKind::AppImage => "AppImage",
            AssetKind::Archive => "archive",
            AssetKind::Binary => "program",
            AssetKind::Flatpak => "Flatpak bundle",
            AssetKind::Deb => ".deb package",
            AssetKind::Rpm => ".rpm package",
            AssetKind::ArchPkg => "Arch package",
            AssetKind::Other => "file",
        }
    }
    fn base_score(self) -> i32 {
        match self {
            AssetKind::AppImage => 40,
            // System packages are only offered when asked for, after everything else.
            AssetKind::Deb | AssetKind::Rpm | AssetKind::ArchPkg => 5,
            AssetKind::Archive => 30,
            AssetKind::Binary => 20,
            AssetKind::Flatpak => 15,
            AssetKind::Other => 0,
        }
    }
}

/// The package type this system's package manager installs: .deb on Debian-likes,
/// Arch packages with pacman, .rpm with dnf or zypper.
pub fn native_kind() -> Option<AssetKind> {
    use crate::updates::Source;
    match crate::updates::native_source()? {
        Source::Apt => Some(AssetKind::Deb),
        Source::Pacman => Some(AssetKind::ArchPkg),
        Source::Dnf | Source::Zypper => Some(AssetKind::Rpm),
        _ => None,
    }
}

/// What app_killer installs from GitHub by default: for the current user only, no `sudo`.
/// "Show all files" adds `native_kind()`.
pub const USER_KINDS: [AssetKind; 4] = [
    AssetKind::AppImage,
    AssetKind::Archive,
    AssetKind::Binary,
    AssetKind::Flatpak,
];

const ARCHIVE_EXTS: [&str; 10] = [
    ".tar.gz", ".tgz", ".tar.xz", ".txz", ".tar.bz2", ".tbz2", ".tbz", ".tar.zst", ".tzst", ".zip",
];

pub fn kind_of(name: &str) -> AssetKind {
    let n = name.to_lowercase();
    if n.ends_with(".appimage") {
        AssetKind::AppImage
    } else if n.ends_with(".flatpak") {
        AssetKind::Flatpak
    } else if n.ends_with(".deb") {
        AssetKind::Deb
    } else if n.ends_with(".rpm") {
        AssetKind::Rpm
    } else if n.contains(".pkg.tar.") {
        AssetKind::ArchPkg
    } else if ARCHIVE_EXTS.iter().any(|e| n.ends_with(e)) {
        if n.contains("source") || n.contains("-src") || n.contains("_src") {
            AssetKind::Other
        } else {
            AssetKind::Archive
        }
    } else {
        // A bare program has no file extension: "tool-1.2.3-linux-amd64" ends in
        // "3-linux-amd64", which isn't one.
        let ext = n.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
        let has_ext = !ext.is_empty()
            && ext.len() <= 6
            && ext.chars().all(|c| c.is_ascii_alphanumeric())
            && !ext.chars().all(|c| c.is_ascii_digit());
        let marked = n.contains("linux")
            || [Arch::X86_64, Arch::Aarch64, Arch::Arm]
                .iter()
                .any(|a| a.words().iter().any(|w| n.contains(w)));
        if !has_ext && marked {
            AssetKind::Binary
        } else {
            AssetKind::Other
        }
    }
}

fn other_os(n: &str) -> bool {
    const WORDS: [&str; 18] = [
        "windows", "win32", "win64", "-win.", "_win.", "darwin", "macos", "-mac.", "_mac.", "mac-",
        "osx", "apple", "freebsd", "openbsd", "netbsd", "android", "wasm", "solaris",
    ];
    WORDS.iter().any(|w| n.contains(w))
        || [".exe", ".msi", ".dmg", ".apk", ".ipa", ".nupkg"]
            .iter()
            .any(|e| n.ends_with(e))
}

/// Which CPUs a file name mentions, as (this computer's, another's).
fn arch_marks(n: &str, a: Arch) -> (bool, bool) {
    let tokens: Vec<&str> = n.split(['-', '_', '.']).collect();
    let mentions = |x: Arch| {
        x.words().iter().any(|w| n.contains(w)) || (x == Arch::Arm && tokens.contains(&"arm"))
    };
    let ours = a != Arch::Other && mentions(a);
    let x86_32 = !n.contains("x86_64")
        && !n.contains("x86-64")
        && tokens
            .iter()
            .any(|t| ["i386", "i686", "386", "x86", "ia32"].contains(t));
    let other = x86_32
        || [Arch::X86_64, Arch::Aarch64, Arch::Arm]
            .iter()
            .any(|&x| x != a && mentions(x));
    (ours, other)
}

/// A release file that would install on this computer, with how good a match it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Pick {
    pub asset: Asset,
    pub kind: AssetKind,
    pub score: i32,
}

/// A release file that won't install here, and why.
#[derive(Clone, Debug, PartialEq)]
pub struct Hidden {
    pub asset: Asset,
    pub reason: &'static str,
}

fn hide_reason(n: &str, kind: AssetKind, allowed: &[AssetKind]) -> Option<&'static str> {
    if other_os(n) {
        return Some("for another operating system");
    }
    if allowed.contains(&kind) {
        return None;
    }
    Some(match kind {
        AssetKind::Deb | AssetKind::Rpm | AssetKind::ArchPkg if Some(kind) == native_kind() => {
            "system package: tick Show all files"
        }
        AssetKind::Deb | AssetKind::Rpm | AssetKind::ArchPkg => "package for another distro",
        _ if n.contains("sha256")
            || n.contains("checksum")
            || n.ends_with(".sig")
            || n.ends_with(".asc")
            || n.ends_with(".sum") =>
        {
            "checksum or signature"
        }
        _ if n.contains("source") || n.contains("-src") || n.contains("_src") => "source code",
        _ => "not an installable file",
    })
}

/// The release's files that suit this computer, best first, and the others with why
/// they don't (other systems or CPUs, checksums, source code…).
pub fn candidates(rel: &Release, a: Arch, allowed: &[AssetKind]) -> (Vec<Pick>, Vec<Hidden>) {
    let mut picks = Vec::new();
    let mut hidden = Vec::new();
    for asset in &rel.assets {
        let n = asset.name.to_lowercase();
        let kind = kind_of(&asset.name);
        if let Some(reason) = hide_reason(&n, kind, allowed) {
            hidden.push(Hidden {
                asset: asset.clone(),
                reason,
            });
            continue;
        }
        let (ours, other) = arch_marks(&n, a);
        if other && !ours {
            hidden.push(Hidden {
                asset: asset.clone(),
                reason: "for another CPU",
            });
            continue;
        }
        let mut score = kind.base_score();
        if ours {
            score += 25;
        }
        // AppImages and Flatpak bundles are Linux-only, so they count as saying "linux".
        if n.contains("linux") || matches!(kind, AssetKind::AppImage | AssetKind::Flatpak) {
            score += 10;
        }
        if n.contains("musl") || n.contains("static") {
            score += 3;
        }
        picks.push(Pick {
            asset: asset.clone(),
            kind,
            score,
        });
    }
    // Equal scores: the smaller file first (a "full"/"offline" bundle is rarely what's wanted).
    picks.sort_by(|x, y| {
        y.score
            .cmp(&x.score)
            .then(x.asset.size.cmp(&y.asset.size))
            .then(x.asset.name.cmp(&y.asset.name))
    });
    (picks, hidden)
}

/// The kinds to offer: the user-only ones, plus this system's packages with `show_all`.
pub fn allowed_kinds(show_all: bool) -> Vec<AssetKind> {
    let mut v = USER_KINDS.to_vec();
    if show_all {
        v.extend(native_kind());
    }
    v
}

/// Ambiguity only counts among the default (user-only) kinds.
/// More than one file is equally good: ask which one.
pub fn ambiguous(picks: &[Pick]) -> bool {
    let user: Vec<&Pick> = picks
        .iter()
        .filter(|p| USER_KINDS.contains(&p.kind))
        .collect();
    user.len() >= 2 && user[0].score == user[1].score
}

/// Remember a chosen file across versions: its name with the version as `{version}`.
pub fn hint_for(asset_name: &str, tag: &str) -> String {
    let v = tag_version(tag);
    if v.is_empty() {
        asset_name.to_string()
    } else {
        asset_name.replace(v, "{version}")
    }
}

fn match_hint<'a>(hint: &str, rel: &'a Release) -> Option<&'a Asset> {
    let want = hint.replace("{version}", tag_version(&rel.tag));
    rel.assets.iter().find(|a| a.name == want)
}

/// The file to install for a tracked repository: the remembered one, else the best match.
/// A system package is only used when it was chosen before (the hint).
pub fn pick_for(rel: &Release, hint: Option<&str>) -> Option<Pick> {
    let (picks, _) = candidates(rel, arch(), &allowed_kinds(true));
    if let Some(a) = hint.and_then(|h| match_hint(h, rel)) {
        if let Some(p) = picks.iter().find(|p| p.asset == *a) {
            return Some(p.clone());
        }
    }
    picks.into_iter().find(|p| USER_KINDS.contains(&p.kind))
}

// ------------------------------------------------------------------ app_killer itself

#[derive(Clone, Debug, PartialEq)]
pub enum SelfMethod {
    Deb,
    ArchPkg,
    Rpm,
    Portable(PathBuf),
}

/// How this copy of app_killer was installed.
pub fn self_method() -> SelfMethod {
    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.canonicalize().ok())
        .unwrap_or_default();
    if exe.starts_with("/usr/") {
        match crate::system::owning_package(&exe) {
            Some(("dpkg", _)) => return SelfMethod::Deb,
            Some(("pacman", _)) => return SelfMethod::ArchPkg,
            Some(("rpm", _)) => return SelfMethod::Rpm,
            _ => {}
        }
    }
    SelfMethod::Portable(exe)
}

/// The file in an app_killer release that updates this copy the way it was installed.
pub fn self_pick(rel: &Release) -> Result<Pick, String> {
    let a = arch();
    let found = |kind: AssetKind, ok: &dyn Fn(&str) -> bool| {
        rel.assets.iter().find(|x| ok(&x.name)).map(|x| Pick {
            asset: x.clone(),
            kind,
            score: 100,
        })
    };
    let pick = match self_method() {
        SelfMethod::Deb => found(AssetKind::Deb, &|n| {
            n.starts_with("app-killer_") && n.ends_with(&format!("_{}.deb", a.deb()))
        }),
        SelfMethod::ArchPkg => found(AssetKind::ArchPkg, &|n| {
            n.starts_with("app_killer-") && n.contains(&format!("-{}.pkg.tar.", a.pacman()))
        }),
        SelfMethod::Rpm => {
            return Err(format!(
                "app_killer was installed from an RPM; build {} with rpmbuild -ta app_killer-{}-source.tar.gz",
                rel.tag,
                tag_version(&rel.tag)
            ))
        }
        SelfMethod::Portable(_) => found(AssetKind::Archive, &|n| {
            n.starts_with("app_killer-") && n.ends_with(&format!("-linux-{}.tar.gz", a.deb()))
        }),
    };
    pick.ok_or_else(|| {
        format!(
            "release {} has no file for this computer ({})",
            rel.tag,
            a.label()
        )
    })
}

// ------------------------------------------------------------------ what's installed

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum InstallKind {
    AppImage,
    Archive,
    Binary,
    Flatpak,
    /// A system package (.deb, Arch package, .rpm) installed through the package manager.
    Package,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Installed {
    pub repo: String,
    pub tag: String,
    pub asset: String,
    pub kind: InstallKind,
    /// Everything the install created (files, its folder, the launcher, the menu entry).
    pub files: Vec<PathBuf>,
    pub flatpak_id: Option<String>,
    /// The package's name, for `Package` installs.
    #[serde(default)]
    pub package: Option<String>,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Cached {
    pub checked: u64,
    pub releases: Vec<Release>,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct State {
    pub installed: Vec<Installed>,
    pub cache: HashMap<String, Cached>,
}

static STATE_LOCK: Mutex<()> = Mutex::new(());

fn state_path() -> Option<PathBuf> {
    dirs::data_dir().map(|d| d.join("app_killer").join("github.json"))
}

pub fn load_state() -> State {
    state_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_state(s: &State) {
    if let Some(p) = state_path() {
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Ok(text) = serde_json::to_string_pretty(s) {
            let tmp = p.with_extension("json.tmp");
            if std::fs::write(&tmp, text).is_ok() {
                let _ = std::fs::rename(tmp, p);
            }
        }
    }
}

fn update_state(f: impl FnOnce(&mut State)) {
    let _g = STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = load_state();
    f(&mut s);
    save_state(&s);
}

pub fn installed(repo: &str) -> Option<Installed> {
    load_state()
        .installed
        .into_iter()
        .find(|i| i.repo.eq_ignore_ascii_case(repo))
}

/// Stop tracking: drop the record and the cached releases (files are removed separately).
pub fn forget(repo: &str) {
    update_state(|s| {
        s.installed.retain(|i| !i.repo.eq_ignore_ascii_case(repo));
        s.cache.remove(&repo.to_lowercase());
    });
    // its (now empty) folder and any leftover downloads
    if let Some(r) = data_root() {
        let _ = std::fs::remove_dir(r.join(slug(repo)));
    }
    let _ = std::fs::remove_dir_all(cache_root().join(slug(repo)));
}

/// Files to delete when uninstalling an app installed from `repo`, limited to the places
/// app_killer installs into.
pub fn uninstall_files(repo: &str) -> Vec<PathBuf> {
    let Some(rec) = installed(repo) else {
        return vec![];
    };
    rec.files.into_iter().filter(|p| owned_path(p)).collect()
}

/// Paths app_killer may create or delete for GitHub installs.
pub fn owned_path(p: &Path) -> bool {
    let roots = [apps_dir(), bin_dir(), data_root(), menu_dir()];
    p.is_absolute()
        && !p.components().any(|c| c == std::path::Component::ParentDir)
        && roots.iter().flatten().any(|r| p.starts_with(r) && p != r)
}

fn apps_dir() -> Option<PathBuf> {
    dirs::home_dir().map(|h| h.join("Applications"))
}
fn bin_dir() -> Option<PathBuf> {
    dirs::home_dir().map(|h| h.join(".local").join("bin"))
}
fn data_root() -> Option<PathBuf> {
    dirs::data_dir().map(|d| d.join("app_killer").join("github"))
}
fn menu_dir() -> Option<PathBuf> {
    dirs::data_dir().map(|d| d.join("applications"))
}
fn cache_root() -> PathBuf {
    dirs::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("app_killer")
        .join("github")
}

fn slug(repo: &str) -> String {
    repo.replace('/', "__")
}

fn repo_name(repo: &str) -> &str {
    repo.rsplit('/').next().unwrap_or(repo)
}

// ------------------------------------------------------------------ checking

pub struct CheckInput {
    pub repos: Vec<TrackedRepo>,
    pub include_self: bool,
    /// Ask GitHub even if the cached answer is less than a day old.
    pub force: bool,
}

/// A tracked repository with a newer release.
#[derive(Clone, Debug)]
pub struct Found {
    pub repo: String,
    pub name: String,
    pub current: String,
    pub pending: Pending,
}

/// Something to download and install.
#[derive(Clone, Debug)]
pub struct Pending {
    pub repo: String,
    pub name: String,
    pub tag: String,
    pub asset: Asset,
    pub kind: AssetKind,
    pub is_self: bool,
    pub release: Release,
}

pub fn check(input: &CheckInput) -> (Vec<Found>, Vec<String>) {
    let mut list: Vec<(String, bool, Option<String>, bool)> = Vec::new();
    if input.include_self {
        if let Some(r) = self_repo() {
            list.push((r, false, None, true));
        }
    }
    for t in &input.repos {
        if !list.iter().any(|(r, ..)| r.eq_ignore_ascii_case(&t.repo)) {
            list.push((t.repo.clone(), t.prereleases, t.asset_hint.clone(), false));
        }
    }
    let state = load_state();
    let mut fresh: Vec<(String, Cached)> = Vec::new();
    let mut found = Vec::new();
    let mut notes = Vec::new();
    for (repo, pre, hint, is_self) in list {
        let key = repo.to_lowercase();
        let cached = state
            .cache
            .get(&key)
            .filter(|c| !input.force && now().saturating_sub(c.checked) < CACHE_SECS);
        let releases = match cached {
            Some(c) => c.releases.clone(),
            None => match fetch_releases(&repo) {
                Ok(r) => {
                    fresh.push((
                        key,
                        Cached {
                            checked: now(),
                            releases: r.clone(),
                        },
                    ));
                    r
                }
                Err(e) => {
                    notes.push(format!("github.com/{repo}: {e}"));
                    continue;
                }
            },
        };
        let Some(rel) = latest(&releases, pre) else {
            continue;
        };
        let current = if is_self {
            env!("CARGO_PKG_VERSION").to_string()
        } else {
            match installed(&repo) {
                // removed with the package manager since: nothing to update
                Some(i)
                    if i.kind == InstallKind::Package
                        && !i.package.as_deref().is_some_and(package_installed) =>
                {
                    continue
                }
                Some(i) => i.tag,
                None => String::new(),
            }
        };
        if !current.is_empty() && !is_newer(&rel.tag, &current) {
            continue;
        }
        let pick = if is_self {
            self_pick(rel)
        } else {
            pick_for(rel, hint.as_deref()).ok_or_else(|| {
                format!(
                    "release {} has no file app_killer can install on this computer",
                    rel.tag
                )
            })
        };
        match pick {
            Ok(p) => found.push(Found {
                repo: repo.clone(),
                name: if is_self {
                    "app_killer (this app)".into()
                } else {
                    repo_name(&repo).to_string()
                },
                current,
                pending: Pending {
                    repo: repo.clone(),
                    name: repo_name(&repo).to_string(),
                    tag: rel.tag.clone(),
                    asset: p.asset,
                    kind: p.kind,
                    is_self,
                    release: rel.clone(),
                },
            }),
            Err(e) => notes.push(format!("github.com/{repo}: {e}")),
        }
    }
    if !fresh.is_empty() {
        update_state(|s| s.cache.extend(fresh));
    }
    (found, notes)
}

// ------------------------------------------------------------------ installing

fn safe_file_name(name: &str) -> String {
    let n: String = name
        .chars()
        .map(|c| {
            if c == '/' || c == '\\' || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let n = n.trim_start_matches('.');
    if n.is_empty() {
        "download".into()
    } else {
        n.to_string()
    }
}

/// Download, verify and install. Runs inside a background job.
pub fn run_install(ctx: &Ctx, p: &Pending) -> Result<(), String> {
    ctx.log(format!(
        "{} {} from github.com/{}: {} ({})",
        if p.is_self {
            "Updating app_killer to"
        } else {
            "Installing"
        },
        p.tag,
        p.repo,
        p.asset.name,
        p.kind.label()
    ));
    let dir = cache_root()
        .join(slug(&p.repo))
        .join(safe_file_name(&p.tag));
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let file = dir.join(safe_file_name(&p.asset.name));
    let fs = file.display().to_string();
    ctx.run(
        &[
            "curl",
            "-L",
            "--fail",
            "--max-time",
            "3600",
            "-#",
            "-A",
            UA,
            "-o",
            &fs,
            &p.asset.url,
        ]
        .map(String::from),
        &[],
    )?;
    verify(ctx, p, &file)?;
    if p.is_self {
        return install_self(ctx, p, &file);
    }
    let rec = match p.kind {
        AssetKind::AppImage => install_appimage(ctx, p, &file)?,
        AssetKind::Archive => install_archive(ctx, p, &file)?,
        AssetKind::Binary => install_binary(ctx, p, &file)?,
        AssetKind::Flatpak => install_flatpak(ctx, p, &file)?,
        AssetKind::Deb | AssetKind::Rpm | AssetKind::ArchPkg => install_package(ctx, p, &file)?,
        k => {
            return Err(format!(
                "app_killer doesn't install {}s from GitHub",
                k.label()
            ))
        }
    };
    // Remove what the previous version left behind.
    if let Some(old) = installed(&p.repo) {
        for f in old
            .files
            .iter()
            .filter(|f| !rec.files.contains(f) && owned_path(f))
        {
            let _ = if f.is_dir() {
                std::fs::remove_dir_all(f)
            } else {
                std::fs::remove_file(f)
            };
        }
    }
    let package = rec.kind == InstallKind::Package;
    update_state(|s| {
        s.installed
            .retain(|i| !i.repo.eq_ignore_ascii_case(&p.repo));
        s.installed.push(rec);
    });
    if !package {
        // (a package's file is still needed: the package manager installs it next)
        let _ = std::fs::remove_file(&file);
        ctx.log(format!("{} {} is installed.", p.name, p.tag));
    }
    Ok(())
}

/// Checks the download against the checksum GitHub or the release publishes. A mismatch
/// deletes the file and stops the install.
fn verify(ctx: &Ctx, p: &Pending, file: &Path) -> Result<(), String> {
    let expected = expected_sha256(p);
    let Some((hex, from)) = expected else {
        ctx.log("⚠ This release publishes no checksum for the file, so it couldn't be verified.");
        return Ok(());
    };
    let got = sha256_file(file)?;
    if got.eq_ignore_ascii_case(&hex) {
        ctx.log(format!(
            "✔ Checksum verified ({from}): sha256 {}…",
            &got[..16.min(got.len())]
        ));
        Ok(())
    } else {
        let _ = std::fs::remove_file(file);
        Err(format!(
            "checksum mismatch ({from}): expected {hex}, got {got}. The download was deleted and nothing was installed."
        ))
    }
}

fn is_hex64(s: &str) -> bool {
    s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit())
}

/// The expected sha256 and where it came from: GitHub's own checksum for the file, else a
/// SHA256SUMS-style file in the release.
fn expected_sha256(p: &Pending) -> Option<(String, String)> {
    if let Some(d) = p
        .asset
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
    {
        if is_hex64(d) {
            return Some((d.to_lowercase(), "GitHub".into()));
        }
    }
    let own = format!("{}.sha256", p.asset.name.to_lowercase());
    for sums in p.release.assets.iter().filter(|a| {
        let n = a.name.to_lowercase();
        n == own
            || n == "sha256sums"
            || n == "sha256sums.txt"
            || n.ends_with("checksums.txt")
            || n.ends_with("checksums.sha256")
            || n == "sha256sum.txt"
    }) {
        if sums.size > 1_000_000 {
            continue;
        }
        let Ok(out) = Command::new("curl")
            .args(["-sSfL", "--max-time", "30", "-A", UA, &sums.url])
            .stdin(Stdio::null())
            .output()
        else {
            continue;
        };
        let text = String::from_utf8_lossy(&out.stdout);
        if let Some(h) = find_sum(&text, &p.asset.name, sums.name.to_lowercase() == own) {
            return Some((h, sums.name.clone()));
        }
    }
    None
}

/// The checksum for `name` in a SHA256SUMS-style file (`<hex>  name`, `<hex> *name`), or
/// the first checksum of a single-file `.sha256`.
fn find_sum(text: &str, name: &str, single: bool) -> Option<String> {
    for line in text.lines() {
        let mut it = line.split_whitespace();
        let (Some(h), rest) = (it.next(), it.next()) else {
            continue;
        };
        if !is_hex64(h) {
            continue;
        }
        let file = rest
            .unwrap_or("")
            .trim_start_matches('*')
            .trim_start_matches("./");
        if file == name || (single && (file.is_empty() || file.ends_with(name))) {
            return Some(h.to_lowercase());
        }
    }
    None
}

fn sha256_file(file: &Path) -> Result<String, String> {
    for (prog, args) in [("sha256sum", vec![]), ("shasum", vec!["-a", "256"])] {
        if crate::system::which(prog).is_none() {
            continue;
        }
        let out = Command::new(prog)
            .args(args)
            .arg(file)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| e.to_string())?;
        if let Some(h) = String::from_utf8_lossy(&out.stdout)
            .split_whitespace()
            .next()
        {
            if is_hex64(h) {
                return Ok(h.to_lowercase());
            }
        }
    }
    Err("sha256sum isn't installed, so the download can't be verified".into())
}

fn set_exec(p: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755))
        .map_err(|e| format!("{}: {e}", p.display()))
}

/// Copy into place through a temporary file, so a running program is never half-written.
fn place(from: &Path, to: &Path) -> Result<(), String> {
    if let Some(d) = to.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let tmp = to.with_file_name(format!(
        ".{}.new",
        to.file_name().unwrap_or_default().to_string_lossy()
    ));
    std::fs::copy(from, &tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
    set_exec(&tmp)?;
    std::fs::rename(&tmp, to).map_err(|e| format!("{}: {e}", to.display()))
}

/// Quote a path for a desktop entry's Exec line.
fn desktop_quote(p: &Path) -> String {
    let s = p.display().to_string();
    let mut out = String::from("\"");
    for c in s.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

fn desktop_file(repo: &str) -> Option<PathBuf> {
    let clean: String = slug(repo)
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    menu_dir().map(|d| d.join(format!("app_killer-gh-{clean}.desktop")))
}

struct Entry<'a> {
    name: String,
    comment: String,
    exec: String,
    terminal: bool,
    icon: Option<String>,
    categories: String,
    repo: &'a str,
}

fn write_desktop(e: &Entry) -> Result<PathBuf, String> {
    let path = desktop_file(e.repo).ok_or("no home folder")?;
    let clean = |s: &str| s.replace(['\n', '\r'], " ");
    let mut text = format!(
        "[Desktop Entry]\nType=Application\nName={}\nComment={}\nExec={}\nTerminal={}\nCategories={}\nX-AppKiller-Repo={}\n",
        clean(&e.name),
        clean(&e.comment),
        clean(&e.exec),
        e.terminal,
        clean(&e.categories),
        e.repo
    );
    if let Some(i) = &e.icon {
        text.push_str(&format!("Icon={}\n", clean(i)));
    }
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

/// A launcher in ~/.local/bin, unless something that isn't ours is already there.
fn link_launcher(ctx: &Ctx, target: &Path, name: &str) -> Option<PathBuf> {
    let link = bin_dir()?.join(name);
    if let Ok(meta) = std::fs::symlink_metadata(&link) {
        let ours = meta.file_type().is_symlink()
            && std::fs::read_link(&link)
                .is_ok_and(|t| data_root().is_some_and(|r| t.starts_with(r)));
        if !ours {
            ctx.log(format!(
                "⚠ {} already exists, so no launcher was made there; the menu entry uses the full path.",
                link.display()
            ));
            return None;
        }
        let _ = std::fs::remove_file(&link);
    }
    let _ = std::fs::create_dir_all(link.parent()?);
    match std::os::unix::fs::symlink(target, &link) {
        Ok(()) => {
            ctx.log(format!(
                "Launcher: {} → {}",
                link.display(),
                target.display()
            ));
            Some(link)
        }
        Err(e) => {
            ctx.log(format!("⚠ couldn't create {}: {e}", link.display()));
            None
        }
    }
}

fn install_appimage(ctx: &Ctx, p: &Pending, file: &Path) -> Result<Installed, String> {
    let dest = apps_dir()
        .ok_or("no home folder")?
        .join(safe_file_name(&p.asset.name));
    place(file, &dest)?;
    ctx.log(format!("AppImage saved to {}", dest.display()));
    let desktop = write_desktop(&Entry {
        name: p.name.clone(),
        comment: format!("Installed from github.com/{}", p.repo),
        exec: format!("{} %U", desktop_quote(&dest)),
        terminal: false,
        icon: None,
        categories: "Utility;".into(),
        repo: &p.repo,
    })?;
    Ok(Installed {
        repo: p.repo.clone(),
        tag: p.tag.clone(),
        asset: p.asset.name.clone(),
        kind: InstallKind::AppImage,
        files: vec![dest, desktop],
        flatpak_id: None,
        package: None,
    })
}

fn install_binary(ctx: &Ctx, p: &Pending, file: &Path) -> Result<Installed, String> {
    let dir = data_root().ok_or("no home folder")?.join(slug(&p.repo));
    let dest = dir.join(safe_file_name(repo_name(&p.repo)));
    place(file, &dest)?;
    let mut files = vec![dir];
    let link = link_launcher(ctx, &dest, &safe_file_name(repo_name(&p.repo)));
    files.extend(link);
    files.push(write_desktop(&Entry {
        name: p.name.clone(),
        comment: format!("Installed from github.com/{}", p.repo),
        exec: desktop_quote(&dest),
        terminal: true,
        icon: None,
        categories: "Utility;".into(),
        repo: &p.repo,
    })?);
    Ok(Installed {
        repo: p.repo.clone(),
        tag: p.tag.clone(),
        asset: p.asset.name.clone(),
        kind: InstallKind::Binary,
        files,
        flatpak_id: None,
        package: None,
    })
}

fn extract(ctx: &Ctx, file: &Path, dir: &Path) -> Result<(), String> {
    let f = file.display().to_string();
    let d = dir.display().to_string();
    if file.to_string_lossy().to_lowercase().ends_with(".zip") {
        ctx.run(&["unzip", "-q", "-o", &f, "-d", &d].map(String::from), &[])
    } else {
        ctx.run(
            &[
                "tar",
                "-xf",
                &f,
                "-C",
                &d,
                "--no-same-owner",
                "--no-same-permissions",
            ]
            .map(String::from),
            &[],
        )
    }
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 6 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            walk(&p, depth + 1, out);
        } else if ft.is_file() {
            out.push(p);
        }
    }
}

fn is_elf_exec(p: &Path) -> bool {
    use std::io::Read;
    use std::os::unix::fs::PermissionsExt;
    let exec = std::fs::metadata(p).is_ok_and(|m| m.permissions().mode() & 0o111 != 0);
    let mut magic = [0u8; 4];
    exec && std::fs::File::open(p)
        .and_then(|mut f| f.read_exact(&mut magic))
        .is_ok()
        && magic == *b"\x7fELF"
}

fn norm(s: &str) -> String {
    s.to_lowercase().replace(['-', '_', ' '], "")
}

fn install_archive(ctx: &Ctx, p: &Pending, file: &Path) -> Result<Installed, String> {
    let base = data_root().ok_or("no home folder")?.join(slug(&p.repo));
    let dir = base.join(safe_file_name(&p.tag));
    if dir.exists() {
        std::fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    extract(ctx, file, &dir)?;
    let mut all = Vec::new();
    walk(&dir, 0, &mut all);
    let execs: Vec<&PathBuf> = all.iter().filter(|f| is_elf_exec(f)).collect();
    let desktops: Vec<&PathBuf> = all
        .iter()
        .filter(|f| f.extension().is_some_and(|e| e == "desktop"))
        .collect();
    let icons: Vec<&PathBuf> = all
        .iter()
        .filter(|f| f.extension().is_some_and(|e| e == "png" || e == "svg"))
        .collect();
    let want = norm(repo_name(&p.repo));
    // The packaged menu entry, if any, tells us the program and its icon.
    let kv = desktops
        .first()
        .and_then(|d| std::fs::read_to_string(d).ok())
        .map(|t| crate::scan::parse_ini_section(&t, "[Desktop Entry]"))
        .unwrap_or_default();
    let exec_tokens = crate::scan::split_exec(kv.get("Exec").map(String::as_str).unwrap_or(""));
    let named = |stem: &str| {
        execs
            .iter()
            .find(|e| e.file_name().is_some_and(|n| n.to_string_lossy() == stem))
    };
    let exe = exec_tokens
        .first()
        .and_then(|t| {
            named(
                Path::new(t)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default()
                    .as_str(),
            )
        })
        .or_else(|| {
            execs.iter().find(|e| {
                e.file_stem()
                    .is_some_and(|s| norm(&s.to_string_lossy()) == want)
            })
        })
        .or_else(|| (execs.len() == 1).then(|| &execs[0]))
        .or_else(|| {
            execs
                .iter()
                .max_by_key(|e| std::fs::metadata(e).map(|m| m.len()).unwrap_or(0))
        })
        .map(|p| (*p).clone())
        .ok_or("the archive contains no Linux program")?;
    ctx.log(format!("Program: {}", exe.display()));
    let exe_name = exe
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();
    let mut files = vec![dir.clone()];
    files.extend(link_launcher(ctx, &exe, &exe_name));
    let icon = kv
        .get("Icon")
        .and_then(|i| {
            icons
                .iter()
                .find(|f| f.file_stem().is_some_and(|s| s.to_string_lossy() == *i))
        })
        .or_else(|| {
            icons.iter().find(|f| {
                f.file_stem()
                    .is_some_and(|s| norm(&s.to_string_lossy()) == want)
            })
        })
        .map(|f| f.display().to_string());
    let args: Vec<String> = exec_tokens.iter().skip(1).cloned().collect();
    let exec = std::iter::once(desktop_quote(&exe))
        .chain(args)
        .collect::<Vec<_>>()
        .join(" ");
    files.push(write_desktop(&Entry {
        name: kv.get("Name").cloned().unwrap_or_else(|| p.name.clone()),
        comment: kv
            .get("Comment")
            .cloned()
            .unwrap_or_else(|| format!("Installed from github.com/{}", p.repo)),
        exec,
        // A packaged entry knows; a bare program from an archive is usually a terminal tool.
        terminal: kv.get("Terminal").map(|t| t == "true").unwrap_or(true),
        icon,
        categories: kv
            .get("Categories")
            .cloned()
            .unwrap_or_else(|| "Utility;".into()),
        repo: &p.repo,
    })?);
    Ok(Installed {
        repo: p.repo.clone(),
        tag: p.tag.clone(),
        asset: p.asset.name.clone(),
        kind: InstallKind::Archive,
        files,
        flatpak_id: None,
        package: None,
    })
}

fn install_flatpak(ctx: &Ctx, p: &Pending, file: &Path) -> Result<Installed, String> {
    let before = crate::system::list_flatpak_apps("--user", &[]);
    let f = file.display().to_string();
    ctx.run(
        &[
            "flatpak",
            "install",
            "--user",
            "-y",
            "--reinstall",
            "--bundle",
            &f,
        ]
        .map(String::from),
        &[],
    )?;
    let after = crate::system::list_flatpak_apps("--user", &[]);
    let id = after
        .iter()
        .find(|a| !before.contains(a))
        .cloned()
        .or_else(|| installed(&p.repo).and_then(|i| i.flatpak_id));
    Ok(Installed {
        repo: p.repo.clone(),
        tag: p.tag.clone(),
        asset: p.asset.name.clone(),
        kind: InstallKind::Flatpak,
        files: vec![],
        flatpak_id: id,
        package: None,
    })
}

/// Is the system package `name` installed?
pub fn package_installed(name: &str) -> bool {
    let ok = |argv: &[&str]| {
        crate::system::which(argv[0]).is_some()
            && Command::new(argv[0])
                .args(&argv[1..])
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .output()
                .is_ok_and(|o| {
                    o.status.success()
                        && (argv[0] != "dpkg-query"
                            || String::from_utf8_lossy(&o.stdout).contains("install ok installed"))
                })
    };
    ok(&["dpkg-query", "-W", "-f=${Status}", name])
        || ok(&["pacman", "-Q", name])
        || ok(&["rpm", "-q", name])
}

fn read_out(argv: &[&str]) -> Option<String> {
    let o = Command::new(argv[0])
        .args(&argv[1..])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
    (o.status.success() && !s.is_empty()).then_some(s)
}

/// A system package: verified like everything else, then installed by the package manager
/// in the real terminal, where it can ask for your password.
fn install_package(ctx: &Ctx, p: &Pending, file: &Path) -> Result<Installed, String> {
    if native_kind() != Some(p.kind) {
        return Err(format!(
            "this computer's package manager doesn't install {}s",
            p.kind.label()
        ));
    }
    let f = file.display().to_string();
    let q = shell_quote(&f);
    let (name, cmd) = match p.kind {
        AssetKind::Deb => (
            read_out(&["dpkg-deb", "-f", &f, "Package"]),
            format!("apt install {q}"),
        ),
        AssetKind::ArchPkg => (read_out(&["pacman", "-Qpq", &f]), format!("pacman -U {q}")),
        _ => (
            read_out(&["rpm", "-qp", "--qf", "%{NAME}", &f]),
            if crate::system::which("dnf").is_some() {
                format!("dnf install {q}")
            } else if crate::system::which("zypper").is_some() {
                format!("zypper install {q}")
            } else {
                format!("rpm -U {q}")
            },
        ),
    };
    // the downloaded file goes once the package manager is done with it
    let cmd = format!("{} ; rm -f {q}", sudo(cmd));
    ctx.log(format!(
        "{} is a system-wide package, so it needs your password: app_killer will pause and run\n  {cmd}",
        p.asset.name
    ));
    ctx.set_followup(format!("Install {} {}", p.name, p.tag), cmd);
    Ok(Installed {
        repo: p.repo.clone(),
        tag: p.tag.clone(),
        asset: p.asset.name.clone(),
        kind: InstallKind::Package,
        files: vec![],
        flatpak_id: None,
        package: name,
    })
}

fn sudo(cmd: String) -> String {
    use std::os::unix::fs::MetadataExt;
    if std::fs::metadata("/proc/self").is_ok_and(|m| m.uid() == 0) {
        cmd
    } else {
        format!("sudo {cmd}")
    }
}

fn install_self(ctx: &Ctx, p: &Pending, file: &Path) -> Result<(), String> {
    let f = shell_quote(&file.display().to_string());
    match self_method() {
        SelfMethod::Deb => {
            ctx.log(
                "The new .deb needs your password to install; app_killer will pause and run apt.",
            );
            ctx.set_followup("Update app_killer", sudo(format!("apt install {f}")));
            Ok(())
        }
        SelfMethod::ArchPkg => {
            ctx.log("The new package needs your password to install; app_killer will pause and run pacman.");
            ctx.set_followup("Update app_killer", sudo(format!("pacman -U {f}")));
            Ok(())
        }
        SelfMethod::Rpm => {
            Err("app_killer was installed from an RPM; build the new version with rpmbuild".into())
        }
        SelfMethod::Portable(exe) => {
            let tmp = file.with_extension("unpacked");
            let _ = std::fs::remove_dir_all(&tmp);
            std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
            extract(ctx, file, &tmp)?;
            let mut all = Vec::new();
            walk(&tmp, 0, &mut all);
            let new = all
                .iter()
                .find(|f| f.file_name().is_some_and(|n| n == "app_killer") && is_elf_exec(f))
                .ok_or("the release archive has no app_killer program")?;
            place(new, &exe).map_err(|e| {
                format!("{e}. If app_killer was installed system-wide, run install.sh from the new release as root")
            })?;
            let _ = std::fs::remove_dir_all(&tmp);
            let _ = std::fs::remove_file(file);
            ctx.log(format!(
                "Replaced {} with {}. Restart app_killer to use it.",
                exe.display(),
                p.tag
            ));
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rel(names: &[&str]) -> Release {
        Release {
            tag: "v1.4.0".into(),
            name: String::new(),
            prerelease: false,
            published: String::new(),
            page: String::new(),
            assets: names
                .iter()
                .map(|n| Asset {
                    name: n.to_string(),
                    size: 1,
                    url: format!("https://x/{n}"),
                    digest: None,
                })
                .collect(),
        }
    }

    #[test]
    fn repos() {
        for (i, o) in [
            ("KaijuKiller/play_killer", Some("KaijuKiller/play_killer")),
            (
                "https://github.com/KaijuKiller/chat_killer",
                Some("KaijuKiller/chat_killer"),
            ),
            ("https://github.com/o/r/releases/tag/v1", Some("o/r")),
            ("github.com/o/r.git", Some("o/r")),
            ("git@github.com:o/r.git", Some("o/r")),
            ("o/r/extra", None),
            ("justone", None),
            ("../etc", None),
        ] {
            assert_eq!(parse_repo(i).as_deref(), o, "{i}");
        }
        assert_eq!(self_repo().as_deref(), Some("KaijuKiller/app_killer"));
    }

    #[test]
    fn versions() {
        assert_eq!(parse_version("v1.2.3"), Some((1, 2, 3)));
        assert_eq!(parse_version("app-0.11.7-rc1"), Some((0, 11, 7)));
        assert_eq!(parse_version("v2"), Some((2, 0, 0)));
        assert!(is_newer("v0.10.0", "0.9.9"));
        assert!(!is_newer("v0.4.0", "0.4.0"));
        assert!(is_newer("nightly-b", "nightly-a"));
        let mut a = rel(&[]);
        let mut b = rel(&[]);
        a.tag = "v1.9.0".into();
        b.tag = "v1.10.0".into();
        b.prerelease = true;
        assert_eq!(
            latest(&[a.clone(), b.clone()], false).unwrap().tag,
            "v1.9.0"
        );
        assert_eq!(latest(&[a, b], true).unwrap().tag, "v1.10.0");
    }

    #[test]
    fn picks_the_right_file() {
        let r = rel(&[
            "tool-1.4.0-x86_64.AppImage",
            "tool-1.4.0-aarch64.AppImage",
            "tool-1.4.0-linux-amd64.tar.gz",
            "tool-1.4.0-linux-arm64.tar.gz",
            "tool-1.4.0-linux-armhf.tar.gz",
            "tool-1.4.0-windows-x64.zip",
            "tool-1.4.0-macos-arm64.dmg",
            "tool-1.4.0-source.tar.gz",
            "SHA256SUMS",
            "tool_1.4.0_amd64.deb",
        ]);
        let (p, hidden) = candidates(&r, Arch::Aarch64, &USER_KINDS);
        assert_eq!(p[0].asset.name, "tool-1.4.0-aarch64.AppImage");
        assert_eq!(p[1].asset.name, "tool-1.4.0-linux-arm64.tar.gz");
        assert_eq!(p.len(), 2);
        assert_eq!(hidden.len(), 8);
        let why = |n: &str| hidden.iter().find(|h| h.asset.name == n).unwrap().reason;
        assert_eq!(
            why("tool-1.4.0-windows-x64.zip"),
            "for another operating system"
        );
        assert_eq!(why("tool-1.4.0-linux-amd64.tar.gz"), "for another CPU");
        assert_eq!(why("SHA256SUMS"), "checksum or signature");
        assert_eq!(why("tool-1.4.0-source.tar.gz"), "source code");
        // with the .deb allowed (Show all files on a Debian-like), it comes last for its CPU
        let (p, _) = candidates(
            &r,
            Arch::X86_64,
            &[USER_KINDS.as_slice(), &[AssetKind::Deb]].concat(),
        );
        assert_eq!(p.last().unwrap().asset.name, "tool_1.4.0_amd64.deb");
        assert_eq!(p[0].asset.name, "tool-1.4.0-x86_64.AppImage");
        let (p, _) = candidates(&r, Arch::Arm, &USER_KINDS);
        assert_eq!(p[0].asset.name, "tool-1.4.0-linux-armhf.tar.gz");
        let (p, _) = candidates(&r, Arch::X86_64, &USER_KINDS);
        assert_eq!(p[0].asset.name, "tool-1.4.0-x86_64.AppImage");
        // a remembered choice wins, and follows the version
        let hint = hint_for("tool-1.4.0-linux-amd64.tar.gz", "v1.4.0");
        assert_eq!(hint, "tool-{version}-linux-amd64.tar.gz");
        let mut r2 = r.clone();
        r2.tag = "v1.5.0".into();
        for a in r2.assets.iter_mut() {
            a.name = a.name.replace("1.4.0", "1.5.0");
        }
        if arch() == Arch::X86_64 {
            assert_eq!(
                pick_for(&r2, Some(&hint)).unwrap().asset.name,
                "tool-1.5.0-linux-amd64.tar.gz"
            );
        }
    }

    #[test]
    fn kinds() {
        assert_eq!(
            kind_of("rg-14.1.0-x86_64-unknown-linux-musl.tar.gz"),
            AssetKind::Archive
        );
        assert_eq!(kind_of("tool-1.2.3-linux-amd64"), AssetKind::Binary);
        assert_eq!(kind_of("tool_linux_arm64"), AssetKind::Binary);
        assert_eq!(kind_of("checksums.txt"), AssetKind::Other);
        assert_eq!(kind_of("tool.sha256"), AssetKind::Other);
        assert_eq!(kind_of("LICENSE"), AssetKind::Other);
        assert_eq!(
            kind_of("app_killer-0.4.0-1-aarch64.pkg.tar.xz"),
            AssetKind::ArchPkg
        );
        assert_eq!(kind_of("Foo.flatpak"), AssetKind::Flatpak);
    }

    #[test]
    fn checksums_files() {
        let h = "a".repeat(64);
        let text = format!("{h}  tool.tar.gz\n{}  other\n", "b".repeat(64));
        assert_eq!(find_sum(&text, "tool.tar.gz", false), Some(h.clone()));
        assert_eq!(
            find_sum(&format!("{h} *tool.tar.gz"), "tool.tar.gz", false),
            Some(h.clone())
        );
        assert_eq!(find_sum(&text, "missing", false), None);
        assert_eq!(find_sum(&h, "tool.tar.gz", true), Some(h));
    }

    #[test]
    fn our_own_releases() {
        // the files app_killer's release script produces
        let r = rel(&[
            "app-killer_1.4.0-1_amd64.deb",
            "app-killer_1.4.0-1_arm64.deb",
            "app-killer_1.4.0-1_armhf.deb",
            "app_killer-1.4.0-1-aarch64.pkg.tar.xz",
            "app_killer-1.4.0-linux-amd64.tar.gz",
            "app_killer-1.4.0-linux-arm64.tar.gz",
            "app_killer-1.4.0-linux-armhf.tar.gz",
            "app_killer-1.4.0-source.tar.gz",
            "SHA256SUMS",
        ]);
        // whatever the method here, the pick is one of ours for this CPU
        let p = self_pick(&r).unwrap();
        assert!(p.asset.name.contains(arch().deb()) || p.asset.name.contains(arch().pacman()));
    }

    #[test]
    fn only_our_folders() {
        let home = dirs::home_dir().unwrap();
        assert!(owned_path(&home.join("Applications/x.AppImage")));
        assert!(owned_path(&home.join(".local/bin/x")));
        assert!(!owned_path(&home.join(".local/bin")));
        assert!(!owned_path(&home.join("Documents/x")));
        assert!(!owned_path(&home.join("Applications/../x")));
        assert!(!owned_path(Path::new("relative")));
    }
}
