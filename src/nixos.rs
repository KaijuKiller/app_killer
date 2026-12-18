// SPDX-License-Identifier: MIT OR Apache-2.0
//! NixOS support: finding packages in nixpkgs, installing them for everyone (through
//! app_killer's NixOS module and a rebuild) or just for the current user (`nix profile`),
//! telling where an installed app came from, and checking for system updates.
//!
//! Installing for everyone never edits a .nix file. The NixOS module (nixos/module.nix)
//! reads a small JSON list of packages; app_killer writes that list with
//! `sudo app_killer --nixos-apply <file>` and then runs `nixos-rebuild switch`.
use crate::system::{shell_quote, which};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Set to a folder to treat it as the root of a NixOS system (for testing).
pub const ROOT_ENV: &str = "APP_KILLER_NIXOS_ROOT";
/// `nix` subcommands used here are still marked experimental.
const FEATURES: &str = "nix-command flakes";
/// Where the module tells app_killer how the system is set up.
const SETUP_JSON: &str = "etc/app_killer/nixos.json";
/// Releases are tagged `v<version>`; the channels setup imports the module from it.
const MODULE_URL: &str = concat!(
    "https://github.com/KaijuKiller/app_killer/archive/refs/tags/v",
    env!("CARGO_PKG_VERSION"),
    ".tar.gz"
);

fn root() -> PathBuf {
    std::env::var_os(ROOT_ENV)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// `/etc/nixos` and friends under the (possibly overridden) root.
fn at(rel: &str) -> PathBuf {
    root().join(rel.trim_start_matches('/'))
}

// ------------------------------------------------------------------ setup

/// How this NixOS system is configured.
#[derive(Clone, Debug, PartialEq)]
pub struct Setup {
    /// `nixos-version`, e.g. `26.11.2936.d33083e70a19`.
    pub version: String,
    /// The channel nixpkgs follows, e.g. `nixos-26.11` or `nixos-unstable`.
    pub channel: String,
    /// The configuration is a flake (/etc/nixos/flake.nix).
    pub flakes: bool,
    /// Where the module wants the package list written, if the module is installed.
    pub list_file: Option<PathBuf>,
    /// The configuration actually reads that list (with flakes it has to be told where).
    pub list_read: bool,
}

#[derive(Deserialize)]
struct ModuleInfo {
    #[serde(rename = "listFile")]
    list_file: String,
    #[serde(rename = "listRead", default)]
    list_read: bool,
}

impl Setup {
    /// Apps can be installed for everyone.
    pub fn system_ready(&self) -> bool {
        self.list_file.is_some() && self.list_read
    }
    /// The configuration folder (/etc/nixos).
    pub fn config_dir(&self) -> PathBuf {
        at("etc/nixos")
    }
    pub fn mode(&self) -> &'static str {
        if self.flakes {
            "flake"
        } else {
            "channels"
        }
    }
}

/// Is this NixOS? Cheap enough to call on every scan.
pub fn detect() -> Option<Setup> {
    let r = root();
    let is_nixos = r.join("etc/NIXOS").exists()
        || r.join("run/current-system/nixos-version").exists()
        || std::fs::read_to_string(r.join("etc/os-release"))
            .is_ok_and(|s| s.lines().any(|l| l.trim() == "ID=nixos"));
    if !is_nixos {
        return None;
    }
    let version = std::fs::read_to_string(r.join("run/current-system/nixos-version"))
        .ok()
        .and_then(|s| s.split_whitespace().next().map(str::to_string))
        .or_else(|| os_release_field(&r, "BUILD_ID"))
        .or_else(|| os_release_field(&r, "VERSION_ID"))
        .unwrap_or_default();
    let flakes = r.join("etc/nixos/flake.nix").exists();
    let module: Option<ModuleInfo> = std::fs::read_to_string(r.join(SETUP_JSON))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok());
    let channel = if flakes {
        lock_channel(&r.join("etc/nixos/flake.lock"))
    } else {
        legacy_channel(&r)
    }
    .unwrap_or_else(|| channel_from_version(&version, today()));
    Some(Setup {
        version,
        channel,
        flakes,
        list_file: module
            .as_ref()
            .map(|m| PathBuf::from(&m.list_file))
            .map(|p| r.join(p.strip_prefix("/").unwrap_or(&p))),
        list_read: module.is_some_and(|m| m.list_read),
    })
}

fn os_release_field(r: &Path, key: &str) -> Option<String> {
    let text = std::fs::read_to_string(r.join("etc/os-release")).ok()?;
    text.lines().find_map(|l| {
        let v = l.strip_prefix(key)?.strip_prefix('=')?;
        Some(v.trim_matches('"').to_string()).filter(|v| !v.is_empty())
    })
}

/// (year, month) right now, near enough.
fn today() -> (u32, u32) {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = secs / 86_400;
    // Civil-from-days (Howard Hinnant).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    (y as u32, m as u32)
}

/// A release like `26.11` that isn't out yet means the system follows unstable.
fn channel_from_version(version: &str, (year, month): (u32, u32)) -> String {
    let mut it = version.split('.');
    let (Some(Ok(y)), Some(Ok(m))) = (
        it.next().map(str::parse::<u32>),
        it.next().map(str::parse::<u32>),
    ) else {
        return "nixos-unstable".into();
    };
    if version.contains("pre") || (2000 + y, m) > (year, month) {
        "nixos-unstable".into()
    } else {
        format!("nixos-{y}.{m:02}")
    }
}

/// Root's channel list (readable when app_killer runs as root, or in tests).
fn legacy_channel(r: &Path) -> Option<String> {
    let text = std::fs::read_to_string(r.join("root/.nix-channels")).ok()?;
    text.lines()
        .find_map(|l| {
            let mut t = l.split_whitespace();
            let url = t.next()?;
            (t.next() == Some("nixos")).then(|| url.trim_end_matches('/').rsplit('/').next())?
        })
        .map(str::to_string)
}

/// The nixpkgs input of a flake.lock: (node name, node).
fn lock_nixpkgs(lock: &Value) -> Option<(String, &Value)> {
    let nodes = lock.get("nodes")?;
    let root = lock.get("root").and_then(Value::as_str).unwrap_or("root");
    let inputs = nodes.get(root)?.get("inputs")?;
    let name = match inputs.get("nixpkgs")? {
        Value::String(s) => s.clone(),
        // `follows` paths: take the last element.
        Value::Array(a) => a.last()?.as_str()?.to_string(),
        _ => return None,
    };
    let node = nodes.get(&name)?;
    Some((name, node))
}

fn lock_channel(path: &Path) -> Option<String> {
    let lock: Value = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
    let (_, node) = lock_nixpkgs(&lock)?;
    let orig = node.get("original")?;
    if let Some(r) = orig.get("ref").and_then(Value::as_str) {
        return Some(r.to_string());
    }
    let url = orig.get("url").and_then(Value::as_str)?;
    // https://channels.nixos.org/nixos-26.11/nixexprs.tar.xz
    url.split('/')
        .find(|p| p.starts_with("nixos-") || p.starts_with("nixpkgs-"))
        .map(str::to_string)
}

/// The nixpkgs revision this system was built from, or will be built from.
pub fn current_rev(s: &Setup) -> Option<String> {
    if s.flakes {
        let text = std::fs::read_to_string(at("etc/nixos/flake.lock")).ok()?;
        let lock: Value = serde_json::from_str(&text).ok()?;
        let (_, node) = lock_nixpkgs(&lock)?;
        let locked = node.get("locked")?;
        if let Some(r) = locked.get("rev").and_then(Value::as_str) {
            return Some(r.to_string());
        }
        return locked
            .get("url")
            .and_then(Value::as_str)
            .and_then(rev_of_url);
    }
    rev_of_release(&s.version)
}

/// `26.11.2936.d33083e70a19` → `d33083e70a19`.
fn rev_of_release(v: &str) -> Option<String> {
    let last = v.rsplit('.').next()?;
    (last.len() >= 7 && last.chars().all(|c| c.is_ascii_hexdigit())).then(|| last.to_string())
}

/// A locked flake URL's revision: `?rev=…`, `github:o/r/<rev>`, or a channel release name.
fn rev_of_url(url: &str) -> Option<String> {
    if let Some(q) = url.split_once('?').map(|x| x.1) {
        if let Some(r) = q.split('&').find_map(|kv| kv.strip_prefix("rev=")) {
            return Some(r.to_string());
        }
    }
    let path = url.split('?').next().unwrap_or(url);
    if let Some(rest) = path.strip_prefix("github:") {
        return rest.split('/').nth(2).map(str::to_string);
    }
    // …/nixpkgs-27.05pre1144026.1e69be93f906/nixexprs.tar.zst
    path.split('/')
        .filter(|p| p.starts_with("nixos-") || p.starts_with("nixpkgs-"))
        .find_map(rev_of_release)
}

/// Same commit? Either may be shortened.
pub fn same_rev(a: &str, b: &str) -> bool {
    let n = a.len().min(b.len());
    n >= 7 && a[..n].eq_ignore_ascii_case(&b[..n])
}

/// Is app_killer itself installed through Nix? Then Nix updates it, not GitHub.
pub fn exe_in_store() -> bool {
    std::env::current_exe().is_ok_and(|p| p.starts_with("/nix/store"))
}

// ------------------------------------------------------------------ the package list

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct List {
    #[serde(default = "one")]
    pub version: u32,
    #[serde(default)]
    pub packages: Vec<Listed>,
}

fn one() -> u32 {
    1
}

impl Default for List {
    fn default() -> Self {
        List {
            version: 1,
            packages: Vec::new(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Listed {
    /// Attribute path in nixpkgs: `firefox`, `python3Packages.requests`.
    pub attr: String,
    /// Package name, to recognise it among installed apps.
    #[serde(default)]
    pub pname: String,
    /// The user agreed to install it although its license isn't free.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unfree: bool,
}

impl List {
    pub fn has(&self, attr: &str) -> bool {
        self.packages.iter().any(|p| p.attr == attr)
    }
    pub fn with(&self, p: &Pkg) -> List {
        let mut l = self.clone();
        if !l.has(&p.attr) {
            l.packages.push(Listed {
                attr: p.attr.clone(),
                pname: p.pname.clone(),
                unfree: p.unfree,
            });
        }
        l.packages.sort_by(|a, b| a.attr.cmp(&b.attr));
        l
    }
    pub fn without(&self, attr: &str) -> List {
        let mut l = self.clone();
        l.packages.retain(|p| p.attr != attr);
        l
    }
    /// The entry an installed store path (`firefox-140.0`) belongs to.
    pub fn owner_of(&self, store_name: &str) -> Option<&Listed> {
        self.packages.iter().find(|p| {
            let name = if p.pname.is_empty() {
                p.attr.rsplit('.').next().unwrap_or(&p.attr)
            } else {
                &p.pname
            };
            name_matches(store_name, name)
        })
    }
    fn validate(&self) -> Result<(), String> {
        if self.version != 1 {
            return Err(format!("unknown list version {}", self.version));
        }
        if self.packages.len() > 5000 {
            return Err("too many packages".into());
        }
        for p in &self.packages {
            if !valid_attr(&p.attr) {
                return Err(format!("'{}' isn't a nixpkgs attribute name", p.attr));
            }
            if !p.pname.is_empty() && !valid_name(&p.pname) {
                return Err(format!("'{}' isn't a package name", p.pname));
            }
        }
        Ok(())
    }
}

/// `firefox-140.0` belongs to `firefox`; `firefox-esr-128` doesn't.
fn name_matches(store_name: &str, pname: &str) -> bool {
    store_name == pname
        || store_name
            .strip_prefix(pname)
            .and_then(|r| r.strip_prefix('-'))
            .is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()))
}

pub fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 200
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "_+-.".contains(c))
}

pub fn valid_attr(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 200
        && s.split('.').all(|part| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "_+-".contains(c))
        })
}

pub fn read_list(s: &Setup) -> List {
    s.list_file
        .as_ref()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn request_file() -> PathBuf {
    dirs::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("app_killer/nixos-request.json")
}

/// Write the wanted list where the root helper can read it and return the command that
/// installs it (run in the real terminal so sudo can ask for a password).
pub fn apply_command(list: &List) -> Result<String, String> {
    list.validate()?;
    let f = request_file();
    if let Some(d) = f.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let text = serde_json::to_string_pretty(list).map_err(|e| e.to_string())? + "\n";
    std::fs::write(&f, text).map_err(|e| format!("{}: {e}", f.display()))?;
    Ok(root_command(&["--nixos-apply", &f.display().to_string()]))
}

/// `sudo /path/to/app_killer <args>` (no sudo when already root).
fn root_command(args: &[&str]) -> String {
    let exe = std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| "app_killer".into());
    let mut v: Vec<String> = Vec::new();
    if !is_root() {
        v.push("sudo".into());
    }
    v.push(shell_quote(&exe));
    v.extend(args.iter().map(|a| shell_quote(a)));
    v.join(" ")
}

fn is_root() -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata("/proc/self").is_ok_and(|m| m.uid() == 0)
}

// ------------------------------------------------------------------ the root helper

fn say(s: &str) {
    println!("\x1b[1;36m==>\x1b[0m {s}");
}

/// `app_killer --nixos-apply <file>`: install a new package list and rebuild NixOS.
/// Runs as root. Only ever writes the list file named by the module (in /etc), never a
/// path taken from the command line.
pub fn apply_main(file: &str) -> i32 {
    match apply(file) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("\x1b[31mapp_killer: {e}\x1b[0m");
            1
        }
    }
}

fn check_root_helper() -> Result<Setup, String> {
    // Under sudo the environment is the caller's choice only if sudo was told to keep it;
    // never let it point the helper at another root.
    if std::env::var_os("SUDO_USER").is_some() {
        std::env::remove_var(ROOT_ENV);
    }
    if !is_root() && std::env::var_os(ROOT_ENV).is_none() {
        return Err("this needs to run as root (with sudo)".into());
    }
    detect().ok_or_else(|| "this isn't NixOS".to_string())
}

fn apply(file: &str) -> Result<(), String> {
    let setup = check_root_helper()?;
    let Some(target) = setup.list_file.clone().filter(|_| setup.list_read) else {
        return Err("app_killer's NixOS module isn't set up to read a package list yet".into());
    };
    let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
    let list: List = serde_json::from_str(&text).map_err(|e| format!("{file}: {e}"))?;
    list.validate()?;
    let old = std::fs::read_to_string(&target).ok();
    let before: List = old
        .as_deref()
        .and_then(|t| serde_json::from_str(t).ok())
        .unwrap_or_default();
    for p in &list.packages {
        if !before.has(&p.attr) {
            say(&format!("Adding {}", p.attr));
        }
    }
    for p in &before.packages {
        if !list.has(&p.attr) {
            say(&format!("Removing {}", p.attr));
        }
    }
    write_list(&target, &list)?;
    say(&format!("Saved {}", target.display()));
    track_in_git(&target);
    match rebuild(&setup, &[]) {
        Ok(()) => {
            let _ = std::fs::remove_file(file);
            Ok(())
        }
        Err(e) => {
            // Put the list back so the next rebuild doesn't pick up a half-made change.
            let back = old.unwrap_or_else(|| {
                serde_json::to_string_pretty(&List::default()).unwrap_or_default() + "\n"
            });
            let _ = std::fs::write(&target, back);
            say("The package list was put back as it was.");
            Err(e)
        }
    }
}

fn write_list(target: &Path, list: &List) -> Result<(), String> {
    if let Some(d) = target.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let text = serde_json::to_string_pretty(list).map_err(|e| e.to_string())? + "\n";
    let tmp = target.with_extension("json.new");
    std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o644));
    std::fs::rename(&tmp, target).map_err(|e| format!("{}: {e}", target.display()))
}

/// A flake in a git repository only sees files git knows about, so tell git about a new
/// list (without staging its contents). Runs git as the repository's owner, so a
/// user-owned repository can't run anything as root.
fn track_in_git(file: &Path) {
    let Some(repo) = file.ancestors().skip(1).find(|d| d.join(".git").exists()) else {
        return;
    };
    let Some(git) = which("git") else {
        say("Note: git isn't installed, so the new list couldn't be added to the flake's repository.");
        return;
    };
    use std::os::unix::fs::MetadataExt;
    use std::os::unix::process::CommandExt;
    let Ok(meta) = std::fs::metadata(repo.join(".git")) else {
        return;
    };
    let rel = file.strip_prefix(repo).unwrap_or(file);
    let git_cmd = |args: &[&str]| {
        let mut c = Command::new(&git);
        c.arg("-C")
            .arg(repo)
            .args(args)
            .arg("--")
            .arg(rel)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if is_root() && meta.uid() != 0 {
            c.uid(meta.uid()).gid(meta.gid());
        }
        c.status().is_ok_and(|s| s.success())
    };
    if git_cmd(&["ls-files", "--error-unmatch"]) {
        return;
    }
    if git_cmd(&["add", "--intent-to-add"]) {
        say(&format!(
            "Added {} to the git repository in {} (not committed)",
            rel.display(),
            repo.display()
        ));
    } else {
        say(&format!(
            "Note: couldn't add {} to git; run `git add -N {}` in {}",
            rel.display(),
            rel.display(),
            repo.display()
        ));
    }
}

fn rebuild(setup: &Setup, extra: &[&str]) -> Result<(), String> {
    let bin = which("nixos-rebuild")
        .or_else(|| {
            let p = at("run/current-system/sw/bin/nixos-rebuild");
            p.exists().then_some(p)
        })
        .ok_or("nixos-rebuild wasn't found")?;
    let mut args = vec!["switch"];
    args.extend_from_slice(extra);
    say(&format!(
        "Rebuilding NixOS ({} configuration): nixos-rebuild {}",
        setup.mode(),
        args.join(" ")
    ));
    let st = Command::new(bin)
        .args(&args)
        .status()
        .map_err(|e| format!("nixos-rebuild: {e}"))?;
    if st.success() {
        Ok(())
    } else {
        Err(format!("nixos-rebuild failed ({st})"))
    }
}

// ------------------------------------------------------------------ setting up the module

/// A configuration without flakes can be set up automatically: app_killer adds one line
/// to the imports of configuration.nix.
pub fn can_auto_setup(s: &Setup) -> bool {
    !s.flakes
        && std::fs::read_to_string(s.config_dir().join("configuration.nix"))
            .is_ok_and(|t| imports_insert_at(&t).is_some())
}

pub fn setup_command() -> String {
    root_command(&["--nixos-setup"])
}

/// The byte offset just after `imports = [`, if there's exactly one.
fn imports_insert_at(text: &str) -> Option<usize> {
    let mut found = None;
    let mut from = 0;
    while let Some(i) = text[from..].find("imports") {
        let start = from + i;
        from = start + "imports".len();
        let before = text[..start].chars().next_back();
        if before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.') {
            continue;
        }
        let rest = &text[from..];
        let t = rest.trim_start();
        let Some(t) = t.strip_prefix('=') else {
            continue;
        };
        let t2 = t.trim_start();
        // Skip comments between `=` and `[`, as in the generated configuration.nix.
        let Some(after) = t2.strip_prefix('[') else {
            continue;
        };
        if found.is_some() {
            return None;
        }
        found = Some(text.len() - after.len());
    }
    found
}

/// Add `line` as the first entry of the imports list, on a line of its own when the list
/// spans several lines (after any comment on the `[` line).
fn insert_import(text: &str, line: &str) -> Option<String> {
    let at = imports_insert_at(text)?;
    let eol = text[at..].find('\n').map(|i| at + i);
    let rest = &text[at..eol.unwrap_or(text.len())];
    let rest_t = rest.trim();
    match eol {
        Some(eol) if rest_t.is_empty() || rest_t.starts_with('#') => {
            let next = &text[eol + 1..];
            let indent: String = next
                .lines()
                .find(|l| !l.trim().is_empty())
                .map(|l| l.chars().take_while(|c| c.is_whitespace()).collect())
                .unwrap_or_else(|| "    ".into());
            Some(format!("{}{indent}{line}\n{}", &text[..eol + 1], next))
        }
        _ => Some(format!("{} {line}{}", &text[..at], &text[at..])),
    }
}

const SETUP_FILE: &str = "app_killer/setup.nix";

fn setup_nix() -> String {
    format!(
        r#"# Written by app_killer. It adds app_killer's NixOS module, which installs the apps
# you choose in app_killer for everyone. To undo it, remove ./{SETUP_FILE} from the
# imports in configuration.nix.
{{
  imports = [ "${{builtins.fetchTarball "{MODULE_URL}"}}/nixos/module.nix" ];
  programs.app-killer.enable = true;
}}
"#
    )
}

/// `app_killer --nixos-setup`: add the module to a configuration without flakes.
pub fn setup_main() -> i32 {
    match setup() {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("\x1b[31mapp_killer: {e}\x1b[0m");
            1
        }
    }
}

fn setup() -> Result<(), String> {
    let s = check_root_helper()?;
    if s.flakes {
        return Err("this system's configuration is a flake; see app_killer's setup help for the lines to add".into());
    }
    let cfg = s.config_dir().join("configuration.nix");
    let text = std::fs::read_to_string(&cfg).map_err(|e| format!("{}: {e}", cfg.display()))?;
    let line = format!("./{SETUP_FILE}");
    let new_text = if text.contains(&line) {
        text.clone()
    } else {
        insert_import(&text, &line).ok_or("couldn't find the imports list in configuration.nix")?
    };
    let module = s.config_dir().join(SETUP_FILE);
    if let Some(d) = module.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let old_module = std::fs::read_to_string(&module).ok();
    std::fs::write(&module, setup_nix()).map_err(|e| format!("{}: {e}", module.display()))?;
    say(&format!("Wrote {}", module.display()));
    if new_text != text {
        let backup = cfg.with_extension("nix.app_killer-backup");
        std::fs::write(&backup, &text).map_err(|e| format!("{}: {e}", backup.display()))?;
        std::fs::write(&cfg, &new_text).map_err(|e| format!("{}: {e}", cfg.display()))?;
        say(&format!(
            "Added {line} to the imports in {} (the old file is {})",
            cfg.display(),
            backup.display()
        ));
    }
    match rebuild(&s, &[]) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = std::fs::write(&cfg, &text);
            match old_module {
                Some(m) => {
                    let _ = std::fs::write(&module, m);
                }
                None => {
                    let _ = std::fs::remove_file(&module);
                }
            }
            say("configuration.nix was put back as it was.");
            Err(e)
        }
    }
}

/// What to add by hand when the module isn't set up.
pub fn setup_help(s: &Setup) -> String {
    let mut t = String::new();
    if s.list_file.is_some() && !s.list_read {
        t.push_str("app_killer's NixOS module is installed, but your flake doesn't tell it where the package list is. Add this next to `programs.app-killer.enable = true;`:\n\n");
        t.push_str("    programs.app-killer.packageList = ./app_killer/packages.json;\n\n");
        t.push_str("then run `sudo nixos-rebuild switch` once. The path is relative to the file you put it in; it should point to /etc/nixos/app_killer/packages.json.");
        return t;
    }
    if s.flakes {
        t.push_str("Installing for everyone uses app_killer's NixOS module. Add it to /etc/nixos/flake.nix once:\n\n");
        t.push_str("    inputs.app_killer.url = \"github:KaijuKiller/app_killer\";\n");
        t.push_str("    inputs.app_killer.inputs.nixpkgs.follows = \"nixpkgs\";\n\n");
        t.push_str("and in your nixosSystem's modules:\n\n");
        t.push_str("    inputs.app_killer.nixosModules.default\n");
        t.push_str("    {\n");
        t.push_str("      programs.app-killer.enable = true;\n");
        t.push_str("      programs.app-killer.packageList = ./app_killer/packages.json;\n");
        t.push_str("    }\n\n");
        t.push_str("(add `app_killer` to the outputs function's arguments, or use `inputs` as shown), then run `sudo nixos-rebuild switch`. After that, app_killer installs apps without editing files.");
    } else {
        t.push_str("Installing for everyone uses app_killer's NixOS module. Press s and app_killer sets it up: it adds one line to the imports in /etc/nixos/configuration.nix and rebuilds.\n\nTo do it by hand instead, add this to configuration.nix:\n\n");
        t.push_str(&format!(
            "    imports = [ \"${{builtins.fetchTarball \"{MODULE_URL}\"}}/nixos/module.nix\" ];\n"
        ));
        t.push_str("    programs.app-killer.enable = true;\n\n");
        t.push_str("then run `sudo nixos-rebuild switch`.");
    }
    t.push_str("\n\nInstalling just for you works without it.");
    t
}

// ------------------------------------------------------------------ search

/// A package in nixpkgs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pkg {
    pub attr: String,
    pub pname: String,
    pub version: String,
    pub description: String,
    pub long_description: String,
    pub homepage: String,
    pub license: String,
    pub unfree: bool,
    pub programs: Vec<String>,
    /// The name and icon from the package's menu entry, when it has one.
    pub app_name: String,
    pub icon_name: String,
}

fn system() -> String {
    format!("{}-linux", std::env::consts::ARCH)
}

/// The search.nixos.org backend. Its public read-only login is part of that site.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct Backend {
    schema: u32,
    user: String,
    password: String,
}

impl Default for Backend {
    fn default() -> Self {
        Backend {
            schema: 53,
            user: "aWVSALXpZv".into(),
            password: "X8gPHnzL52wFEekuxsfQ9cSh".into(),
        }
    }
}

fn backend_cache() -> Option<PathBuf> {
    dirs::cache_dir().map(|d| d.join("app_killer/nixos-search.json"))
}

fn load_backend() -> Backend {
    backend_cache()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// Read the current backend settings from the site's own script (they change when the
/// site's index format changes).
fn discover_backend() -> Option<Backend> {
    let page = String::from_utf8(curl(&["https://search.nixos.org/packages"]).ok()?).ok()?;
    let script = page
        .split('"')
        .find(|s| s.starts_with("/static/js/index.") && s.ends_with(".js"))?;
    let js = String::from_utf8(curl(&[&format!("https://search.nixos.org{script}")]).ok()?).ok()?;
    let grab = |key: &str| -> Option<String> {
        let i = js.find(key)? + key.len();
        let rest = &js[i..];
        let rest = rest.strip_prefix("parseInt(").unwrap_or(rest);
        let rest = rest.strip_prefix('"')?;
        Some(rest[..rest.find('"')?].to_string())
    };
    let b = Backend {
        schema: grab("elasticsearchMappingSchemaVersion:")?.parse().ok()?,
        user: grab("elasticsearchUsername:")?,
        password: grab("elasticsearchPassword:")?,
    };
    if let Some(p) = backend_cache() {
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(p, serde_json::to_string(&b).unwrap_or_default());
    }
    Some(b)
}

fn curl(extra: &[&str]) -> Result<Vec<u8>, String> {
    let out = Command::new("curl")
        .args(["-sSL", "--max-time", "25", "-A", "app_killer"])
        .args(["-w", "\n%{http_code}"])
        .args(extra)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("curl: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    let mut body = out.stdout;
    let nl = body.iter().rposition(|&b| b == b'\n').unwrap_or(0);
    let code = String::from_utf8_lossy(&body[nl + 1..]).trim().to_string();
    body.truncate(nl);
    if code.starts_with('2') {
        Ok(body)
    } else {
        Err(format!("HTTP {code}"))
    }
}

fn query_body(q: &str, size: usize) -> Value {
    let wild = format!("*{}*", q.to_lowercase().replace(['*', '?'], ""));
    json!({
        "from": 0,
        "size": size,
        "sort": [{"_score": "desc"}, {"package_attr_name": "asc"}],
        "query": {"bool": {
            "filter": [{"term": {"type": "package"}}],
            "must": [{"dis_max": {"tie_breaker": 0.7, "queries": [
                {"multi_match": {"query": q, "type": "cross_fields", "analyzer": "whitespace",
                    "auto_generate_synonyms_phrase_query": false, "operator": "and",
                    "fields": ["package_attr_name^9", "package_attr_name.*^5.4",
                        "package_programs^9", "package_programs.*^5.4",
                        "package_pname^6", "package_pname.*^3.6",
                        "package_description^1.3", "package_description.*^0.78",
                        "package_longDescription^1", "package_longDescription.*^0.6"]}},
                {"wildcard": {"package_attr_name": {"value": wild, "case_insensitive": true}}}
            ]}}]
        }},
        "_source": ["package_attr_name", "package_pname", "package_pversion",
            "package_description", "package_longDescription", "package_homepage",
            "package_license", "package_license_set", "package_platforms", "package_programs",
            "package_desktop_entries"]
    })
}

/// Search nixpkgs on search.nixos.org for the given channel.
pub fn search_online(channel: &str, q: &str) -> Result<(Vec<Pkg>, Option<String>), String> {
    let mut backend = load_backend();
    let mut note = None;
    let mut chan = channel.to_string();
    let body = query_body(q, 60).to_string();
    let mut rediscovered = false;
    loop {
        let url = format!(
            "https://search.nixos.org/backend/latest-{}-{chan}/_search",
            backend.schema
        );
        let auth = format!("{}:{}", backend.user, backend.password);
        match curl(&[
            "-u",
            &auth,
            "-H",
            "Content-Type: application/json",
            "--data-binary",
            &body,
            &url,
        ]) {
            Ok(b) => {
                let v: Value = serde_json::from_slice(&b)
                    .map_err(|e| format!("bad answer from search.nixos.org: {e}"))?;
                return Ok((parse_hits(&v), note));
            }
            Err(e) if e.starts_with("HTTP 4") => {
                if !rediscovered {
                    rediscovered = true;
                    if let Some(b) = discover_backend().filter(|b| *b != backend) {
                        backend = b;
                        continue;
                    }
                }
                if chan != "nixos-unstable" {
                    note = Some(format!(
                        "search.nixos.org has no {chan} index, so these results are from nixos-unstable; versions may differ."
                    ));
                    chan = "nixos-unstable".into();
                    continue;
                }
                return Err(format!("search.nixos.org: {e}"));
            }
            Err(e) => return Err(e),
        }
    }
}

fn strs(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn parse_hits(v: &Value) -> Vec<Pkg> {
    let sys = system();
    let mut out: Vec<Pkg> = Vec::new();
    for h in v["hits"]["hits"].as_array().into_iter().flatten() {
        let s = &h["_source"];
        let get = |k: &str| s[k].as_str().unwrap_or("").to_string();
        let platforms = strs(&s["package_platforms"]);
        if !platforms.is_empty() && !platforms.contains(&sys) {
            continue;
        }
        let attr = get("package_attr_name");
        if attr.is_empty() || out.iter().any(|p| p.attr == attr) {
            continue;
        }
        let licenses: Vec<&Value> = s["package_license"]
            .as_array()
            .into_iter()
            .flatten()
            .collect();
        let unfree = licenses.iter().any(|l| {
            l["shortName"]
                .as_str()
                .is_some_and(|n| n.starts_with("unfree"))
                || l["free"].as_bool() == Some(false)
        }) || strs(&s["package_license_set"])
            .iter()
            .any(|n| n.to_lowercase().starts_with("unfree"));
        let license = licenses
            .iter()
            .filter_map(|l| l["fullName"].as_str().or(l["shortName"].as_str()))
            .collect::<Vec<_>>()
            .join(", ");
        // The first menu entry that's shown in menus: (name, icon).
        let entries: Vec<&Value> = s["package_desktop_entries"]
            .as_array()
            .into_iter()
            .flatten()
            .collect();
        let entry = entries
            .iter()
            .find(|d| d["noDisplay"].as_bool() != Some(true))
            .or(entries.first())
            .map(|d| {
                (
                    d["desktopName"].as_str().unwrap_or("").to_string(),
                    d["icon"].as_str().unwrap_or("").to_string(),
                )
            })
            .unwrap_or_default();
        out.push(Pkg {
            pname: get("package_pname"),
            version: get("package_pversion"),
            description: get("package_description"),
            long_description: crate::system::markup_to_text(&get("package_longDescription")),
            homepage: strs(&s["package_homepage"])
                .into_iter()
                .next()
                .unwrap_or_default(),
            license,
            unfree,
            programs: strs(&s["package_programs"]),
            app_name: entry.0,
            icon_name: entry.1,
            attr,
        });
    }
    out
}

/// Search with this computer's own nixpkgs (`nix search`). Slow the first time, since
/// it evaluates all of nixpkgs, and doesn't need the network when nixpkgs is pinned.
pub fn search_local(q: &str) -> Result<(Vec<Pkg>, Option<String>), String> {
    let words: Vec<&str> = q.split_whitespace().collect();
    if words.is_empty() {
        return Ok((vec![], None));
    }
    let mut cmd = Command::new("nix");
    cmd.args([
        "--extra-experimental-features",
        FEATURES,
        "search",
        "nixpkgs",
    ])
    .args(words.iter().map(|w| regex_escape(w)))
    .arg("--json")
    .stdin(Stdio::null());
    let out = cmd.output().map_err(|e| format!("nix: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(err
            .lines()
            .rev()
            .find(|l| l.contains("error"))
            .unwrap_or("nix search failed")
            .trim()
            .to_string());
    }
    let v: Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    let prefix = format!("legacyPackages.{}.", system());
    let mut pkgs: Vec<Pkg> = v
        .as_object()
        .into_iter()
        .flatten()
        .map(|(k, d)| Pkg {
            attr: k.strip_prefix(&prefix).unwrap_or(k).to_string(),
            pname: d["pname"].as_str().unwrap_or("").to_string(),
            version: d["version"].as_str().unwrap_or("").to_string(),
            description: d["description"].as_str().unwrap_or("").to_string(),
            ..Default::default()
        })
        .collect();
    let ql = q.to_lowercase();
    // Exact and prefix matches first, then shorter names.
    pkgs.sort_by_key(|p| {
        let a = p.attr.to_lowercase();
        (
            a != ql,
            !a.starts_with(&ql),
            a.matches('.').count(),
            a.len(),
            a,
        )
    });
    pkgs.truncate(200);
    Ok((pkgs, None))
}

fn regex_escape(s: &str) -> String {
    s.chars()
        .flat_map(|c| {
            if "\\.+*?()|[]{}^$".contains(c) {
                vec!['\\', c]
            } else {
                vec![c]
            }
        })
        .collect()
}

// ------------------------------------------------------------------ just for me

/// A package in the user's own profile.
#[derive(Clone, Debug, PartialEq)]
pub struct ProfileEl {
    /// The name `nix profile remove` takes (or the nix-env name).
    pub name: String,
    pub attr: String,
    pub store_paths: Vec<String>,
    /// Locked nixpkgs revision it came from, if known.
    pub rev: Option<String>,
}

/// The user's profile, if it's a `nix profile` (true) or an old nix-env one (false).
pub fn profile_kind() -> Option<bool> {
    let home = dirs::home_dir()?;
    for p in [".local/state/nix/profile", ".nix-profile"] {
        let d = home.join(p);
        if d.join("manifest.json").exists() {
            return Some(true);
        }
        if d.join("manifest.nix").exists() {
            return Some(false);
        }
    }
    None
}

pub fn profile_list() -> Vec<ProfileEl> {
    match profile_kind() {
        Some(true) => {
            let Ok(out) = Command::new("nix")
                .args([
                    "--extra-experimental-features",
                    FEATURES,
                    "profile",
                    "list",
                    "--json",
                ])
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .output()
            else {
                return vec![];
            };
            serde_json::from_slice::<Value>(&out.stdout)
                .map(|v| parse_profile(&v))
                .unwrap_or_default()
        }
        Some(false) => {
            let Ok(out) = Command::new("nix-env")
                .args(["-q", "--out-path"])
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .output()
            else {
                return vec![];
            };
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .filter_map(|l| {
                    let mut t = l.split_whitespace();
                    let name = t.next()?.to_string();
                    let paths = t
                        .next()
                        .map(|p| {
                            p.split(';')
                                .map(|x| x.rsplit('=').next().unwrap_or(x).to_string())
                                .collect()
                        })
                        .unwrap_or_default();
                    Some(ProfileEl {
                        attr: String::new(),
                        name,
                        store_paths: paths,
                        rev: None,
                    })
                })
                .collect()
        }
        None => vec![],
    }
}

fn parse_profile(v: &Value) -> Vec<ProfileEl> {
    let mut out = Vec::new();
    // Version 3: { "elements": { name: {...} } }; older versions use an array.
    let els: Vec<(String, &Value)> = match &v["elements"] {
        Value::Object(m) => m.iter().map(|(k, e)| (k.clone(), e)).collect(),
        Value::Array(a) => a
            .iter()
            .enumerate()
            .map(|(i, e)| (i.to_string(), e))
            .collect(),
        _ => vec![],
    };
    for (name, e) in els {
        let attr = e["attrPath"].as_str().unwrap_or("");
        let attr = attr
            .strip_prefix(&format!("legacyPackages.{}.", system()))
            .unwrap_or(attr)
            .to_string();
        out.push(ProfileEl {
            name,
            attr,
            store_paths: strs(&e["storePaths"]),
            rev: e["url"].as_str().and_then(rev_of_url),
        });
    }
    out
}

/// Install a package for the current user only. Background job command and environment.
pub fn user_install_argv(p: &Pkg) -> (Vec<String>, Vec<(String, String)>) {
    let mut env = vec![];
    let argv: Vec<String> = if profile_kind() == Some(false) {
        if p.unfree {
            env.push(("NIXPKGS_ALLOW_UNFREE".into(), "1".into()));
        }
        ["nix-env", "-f", "<nixpkgs>", "-iA", &p.attr]
            .iter()
            .map(|s| s.to_string())
            .collect()
    } else {
        let mut v: Vec<String> = [
            "nix",
            "--extra-experimental-features",
            FEATURES,
            "profile",
            "add",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        if p.unfree {
            env.push(("NIXPKGS_ALLOW_UNFREE".into(), "1".into()));
            v.push("--impure".into());
        }
        v.push(format!("nixpkgs#{}", p.attr));
        v
    };
    (argv, env)
}

pub fn user_remove_argv(el: &ProfileEl, legacy: bool) -> Vec<String> {
    if legacy {
        vec!["nix-env".into(), "-e".into(), el.name.clone()]
    } else {
        [
            "nix",
            "--extra-experimental-features",
            FEATURES,
            "profile",
            "remove",
            &el.name,
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()
    }
}

pub fn user_upgrade_argv() -> Vec<String> {
    if profile_kind() == Some(false) {
        vec!["nix-env".into(), "-u".into()]
    } else {
        [
            "nix",
            "--extra-experimental-features",
            FEATURES,
            "profile",
            "upgrade",
            "--all",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()
    }
}

// ------------------------------------------------------------------ installed apps

/// Where an installed app came from.
#[derive(Clone, Debug, PartialEq)]
pub enum Origin {
    /// Installed for everyone by app_killer (an entry in the package list).
    Managed(String),
    /// In the user's own profile (`nix profile` element or nix-env name).
    Profile(ProfileEl, bool),
    /// Part of the NixOS configuration.
    System,
    /// From the user's packages in the configuration (users.users.<name>.packages or
    /// Home Manager).
    UserConfig,
    /// In the default profile (installed by root with nix-env or nix profile).
    DefaultProfile,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NixInfo {
    /// The store path's name, e.g. `firefox-140.0`.
    pub store_name: String,
    pub origin: Origin,
}

/// What a scan needs to know to tell where apps came from. Built once per scan.
pub struct Installed {
    pub list: List,
    pub profile: Vec<ProfileEl>,
    pub legacy: bool,
}

impl Installed {
    pub fn load() -> Option<Installed> {
        let setup = detect()?;
        let list = read_list(&setup);
        Some(Installed {
            list,
            profile: profile_list(),
            legacy: profile_kind() == Some(false),
        })
    }

    pub fn info(&self, desktop: &Path) -> Option<NixInfo> {
        let real = std::fs::canonicalize(desktop).ok()?;
        let store_dir = store_root(&real)?;
        let store_name = store_name(&store_dir);
        let home = dirs::home_dir().unwrap_or_default();
        let user = std::env::var("USER").unwrap_or_default();
        let r = root();
        let origin = if desktop.starts_with(r.join("run/current-system")) {
            match self.list.owner_of(&store_name) {
                Some(l) => Origin::Managed(l.attr.clone()),
                None => Origin::System,
            }
        } else if desktop.starts_with(r.join("etc/profiles/per-user")) {
            Origin::UserConfig
        } else if desktop.starts_with(r.join("nix/var/nix/profiles/default")) {
            Origin::DefaultProfile
        } else if desktop.starts_with(home.join(".nix-profile"))
            || desktop.starts_with(home.join(".local/state/nix"))
            || (!user.is_empty()
                && desktop.starts_with(format!("/nix/var/nix/profiles/per-user/{user}")))
        {
            let el = self
                .profile
                .iter()
                .find(|e| {
                    e.store_paths
                        .iter()
                        .any(|p| Path::new(p) == store_dir_unrooted(&store_dir))
                })
                .cloned()?;
            Origin::Profile(el, self.legacy)
        } else {
            return None;
        };
        Some(NixInfo { store_name, origin })
    }

    /// Is this package installed, for everyone (by app_killer) or just for this user?
    pub fn state_of(&self, p: &Pkg) -> Option<&'static str> {
        if self.list.has(&p.attr) {
            Some("for everyone")
        } else if self.profile.iter().any(|e| {
            (!e.attr.is_empty() && e.attr == p.attr)
                || e.store_paths
                    .iter()
                    .any(|s| name_matches(&store_name(Path::new(s)), &p.pname))
        }) {
            Some("just for you")
        } else {
            None
        }
    }
}

/// `/nix/store/<hash>-name/share/…` → `/nix/store/<hash>-name` (under the test root too).
fn store_root(p: &Path) -> Option<PathBuf> {
    let s = p.to_str()?;
    let i = s.find("/nix/store/")?;
    let rest = &s[i + "/nix/store/".len()..];
    let name = rest.split('/').next()?;
    Some(PathBuf::from(&s[..i + "/nix/store/".len() + name.len()]))
}

fn store_dir_unrooted(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    match s.find("/nix/store/") {
        Some(i) => PathBuf::from(&s[i..]),
        None => p.to_path_buf(),
    }
}

/// `/nix/store/<32-char hash>-firefox-140.0` → `firefox-140.0`.
pub fn store_name(p: &Path) -> String {
    let n = p
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    match n.split_once('-') {
        Some((h, rest)) if h.len() == 32 => rest.to_string(),
        _ => n,
    }
}

/// Folders with .desktop files on NixOS, in case XDG_DATA_DIRS doesn't list them all.
pub fn app_dirs() -> Vec<PathBuf> {
    let r = root();
    let mut v = Vec::new();
    if let Some(h) = dirs::home_dir() {
        v.push(h.join(".nix-profile/share/applications"));
        v.push(h.join(".local/state/nix/profile/share/applications"));
    }
    if let Ok(u) = std::env::var("USER") {
        if !u.is_empty() && !u.contains('/') {
            v.push(r.join(format!("etc/profiles/per-user/{u}/share/applications")));
        }
    }
    v.push(r.join("nix/var/nix/profiles/default/share/applications"));
    v.push(r.join("run/current-system/sw/share/applications"));
    v
}

/// Why an app can't be removed from app_killer, for the origins it can't handle.
pub fn cant_remove(info: &NixInfo) -> Option<String> {
    match &info.origin {
        Origin::System => Some(format!(
            "{} is part of your NixOS configuration (in /etc/nixos), not something app_killer installed. Remove it from environment.systemPackages there, then run `sudo nixos-rebuild switch`.",
            info.store_name
        )),
        Origin::UserConfig => Some(format!(
            "{} comes from your user's packages in the NixOS configuration (users.users.<name>.packages) or from Home Manager. Remove it there and rebuild.",
            info.store_name
        )),
        Origin::DefaultProfile => Some(format!(
            "{} is in the system's default Nix profile. Remove it with `sudo nix profile remove` (or `sudo nix-env -e`).",
            info.store_name
        )),
        _ => None,
    }
}

pub fn origin_label(o: &Origin) -> &'static str {
    match o {
        Origin::Managed(_) => "NixOS · installed for everyone by app_killer",
        Origin::Profile(..) => "Nix · installed just for you",
        Origin::System => "NixOS · part of the system configuration",
        Origin::UserConfig => "NixOS · your packages in the configuration",
        Origin::DefaultProfile => "Nix · default profile",
    }
}

// ------------------------------------------------------------------ updates

pub struct UpdateCheck {
    /// (current, new) when the system's nixpkgs has a newer release.
    pub system: Option<(String, String)>,
    /// (current, new) revisions when the user's profile packages can be upgraded.
    pub profile: Option<(String, String, usize)>,
    pub notes: Vec<String>,
}

fn latest_release(channel: &str) -> Result<String, String> {
    let out = Command::new("curl")
        .args([
            "-sSIL",
            "--max-time",
            "20",
            "-o",
            "/dev/null",
            "-w",
            "%{url_effective}",
        ])
        .arg(format!("https://channels.nixos.org/{channel}"))
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("curl: {e}"))?;
    let url = String::from_utf8_lossy(&out.stdout).trim().to_string();
    // https://releases.nixos.org/nixos/26.11/nixos-26.11.2936.d33083e70a19
    let name = url.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    let ver = name.split_once('-').map(|x| x.1).unwrap_or("");
    if !out.status.success() || rev_of_release(ver).is_none() {
        return Err(format!("couldn't look up the latest {channel} release"));
    }
    Ok(ver.to_string())
}

pub fn check_updates(s: &Setup) -> UpdateCheck {
    let mut r = UpdateCheck {
        system: None,
        profile: None,
        notes: vec![],
    };
    let latest = latest_release(&s.channel);
    match (&latest, current_rev(s)) {
        (Ok(new), Some(cur)) => {
            let new_rev = rev_of_release(new).unwrap_or_default();
            if !same_rev(&cur, &new_rev) {
                let shown = if s.flakes || s.version.is_empty() {
                    cur.chars().take(12).collect()
                } else {
                    s.version.clone()
                };
                r.system = Some((shown, new.clone()));
            }
        }
        (Ok(_), None) => r
            .notes
            .push("NixOS: couldn't tell which nixpkgs this system was built from.".into()),
        (Err(e), _) => r.notes.push(format!("NixOS: {e}")),
    }
    // Packages installed just for you follow the `nixpkgs` the user's Nix resolves.
    let els: Vec<ProfileEl> = profile_list()
        .into_iter()
        .filter(|e| e.rev.is_some())
        .collect();
    if !els.is_empty() {
        if let Some(target) = registry_rev() {
            let old: Vec<&ProfileEl> = els
                .iter()
                .filter(|e| !same_rev(e.rev.as_deref().unwrap_or(""), &target))
                .collect();
            if let Some(first) = old.first() {
                r.profile = Some((
                    first
                        .rev
                        .clone()
                        .unwrap_or_default()
                        .chars()
                        .take(12)
                        .collect(),
                    target.chars().take(12).collect(),
                    old.len(),
                ));
            }
        }
    }
    r
}

fn registry_rev() -> Option<String> {
    let out = Command::new("nix")
        .args([
            "--extra-experimental-features",
            FEATURES,
            "flake",
            "metadata",
            "nixpkgs",
            "--json",
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let v: Value = serde_json::from_slice(&out.stdout).ok()?;
    v["revision"]
        .as_str()
        .or(v["locked"]["rev"].as_str())
        .map(str::to_string)
        .or_else(|| v["locked"]["url"].as_str().and_then(rev_of_url))
}

/// Commands that update the whole system (run in the real terminal).
pub fn system_update_commands(s: &Setup) -> Vec<String> {
    let sudo = |c: &str| {
        if is_root() {
            c.to_string()
        } else {
            format!("sudo {c}")
        }
    };
    if s.flakes {
        let dir = s.config_dir();
        let lock = dir.join("flake.lock");
        // Keep a user-owned flake.lock owned by its user.
        let writable = std::fs::OpenOptions::new().append(true).open(&lock).is_ok();
        let upd = format!(
            "nix --extra-experimental-features {} flake update --flake {}",
            shell_quote(FEATURES),
            shell_quote(&dir.display().to_string())
        );
        vec![
            if writable { upd } else { sudo(&upd) },
            sudo("nixos-rebuild switch"),
        ]
    } else {
        vec![sudo("nixos-rebuild switch --upgrade")]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channels_from_versions() {
        assert_eq!(
            channel_from_version("26.11.2936.d33083e70a19", (2026, 12)),
            "nixos-26.11"
        );
        assert_eq!(
            channel_from_version("27.05.20261201.23bf328", (2026, 12)),
            "nixos-unstable"
        );
        assert_eq!(
            channel_from_version("26.05.1.abcdef0", (2026, 12)),
            "nixos-26.05"
        );
        assert_eq!(channel_from_version("", (2026, 12)), "nixos-unstable");
        let (y, m) = today();
        assert!(y >= 2024 && (1..=12).contains(&m));
    }

    #[test]
    fn revisions() {
        assert_eq!(
            rev_of_release("26.11.2936.d33083e70a19").as_deref(),
            Some("d33083e70a19")
        );
        assert_eq!(
            rev_of_url("https://releases.nixos.org/nixpkgs/nixpkgs-27.05pre1144026.1e69be93f906/nixexprs.tar.zst?narHash=x").as_deref(),
            Some("1e69be93f906")
        );
        assert_eq!(
            rev_of_url("github:NixOS/nixpkgs/abc1234def?narHash=x").as_deref(),
            Some("abc1234def")
        );
        assert_eq!(
            rev_of_url("path:/nix/store/x-source?lastModified=1&rev=feedbeef12").as_deref(),
            Some("feedbeef12")
        );
        assert!(same_rev("d33083e70a19", "d33083e70a19ffffffff"));
        assert!(!same_rev("d33083e", "1e69be9"));
        assert!(!same_rev("", ""));
    }

    #[test]
    fn flake_lock_channel_and_rev() {
        let lock = json!({
            "root": "root",
            "nodes": {
                "root": {"inputs": {"nixpkgs": "nixpkgs_2"}},
                "nixpkgs_2": {
                    "locked": {"rev": "0123456789abcdef", "type": "github"},
                    "original": {"owner": "NixOS", "ref": "nixos-26.11", "repo": "nixpkgs", "type": "github"}
                }
            }
        });
        let (name, node) = lock_nixpkgs(&lock).unwrap();
        assert_eq!(name, "nixpkgs_2");
        assert_eq!(node["locked"]["rev"], "0123456789abcdef");
        let dir = std::env::temp_dir().join(format!("ak-lock-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("flake.lock");
        std::fs::write(&f, lock.to_string()).unwrap();
        assert_eq!(lock_channel(&f).as_deref(), Some("nixos-26.11"));
        let tarball = json!({"root":"root","nodes":{"root":{"inputs":{"nixpkgs":"nixpkgs"}},
            "nixpkgs":{"locked":{"type":"tarball"},"original":{"type":"tarball","url":"https://channels.nixos.org/nixos-unstable/nixexprs.tar.xz"}}}});
        std::fs::write(&f, tarball.to_string()).unwrap();
        assert_eq!(lock_channel(&f).as_deref(), Some("nixos-unstable"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn list_edits_and_matching() {
        let p = Pkg {
            attr: "firefox".into(),
            pname: "firefox".into(),
            ..Default::default()
        };
        let l = List::default().with(&p);
        assert!(l.has("firefox"));
        assert_eq!(l.with(&p).packages.len(), 1);
        assert!(l.without("firefox").packages.is_empty());
        assert_eq!(
            l.owner_of("firefox-140.0").map(|x| x.attr.as_str()),
            Some("firefox")
        );
        assert!(l.owner_of("firefox-esr-128.1").is_none());
        assert!(l.owner_of("firefox").is_some());
        let json = serde_json::to_string(&l).unwrap();
        assert!(
            !json.contains("unfree"),
            "free packages don't carry the flag"
        );
    }

    #[test]
    fn validation() {
        assert!(valid_attr("python3Packages.requests"));
        assert!(valid_attr("_1password-gui"));
        assert!(valid_attr("0ad"));
        assert!(!valid_attr("a..b"));
        assert!(!valid_attr("a b"));
        assert!(!valid_attr("x\"; rm -rf /"));
        assert!(!valid_attr("it's"));
        let mut l = List::default();
        l.packages.push(Listed {
            attr: "$(boom)".into(),
            pname: String::new(),
            unfree: false,
        });
        assert!(l.validate().is_err());
    }

    #[test]
    fn store_names() {
        assert_eq!(
            store_name(Path::new(
                "/nix/store/s8pga4pj15p7yhx2ksgcy12rif9xqbrc-hello-2.12.3"
            )),
            "hello-2.12.3"
        );
        assert_eq!(
            store_root(Path::new("/x/nix/store/s8pga4pj15p7yhx2ksgcy12rif9xqbrc-hello-2.12.3/share/applications/a.desktop")),
            Some(PathBuf::from("/x/nix/store/s8pga4pj15p7yhx2ksgcy12rif9xqbrc-hello-2.12.3"))
        );
    }

    #[test]
    fn imports_insertion() {
        let generated = "{ config, pkgs, ... }:\n\n{\n  imports =\n    [ # Include the results of the hardware scan.\n      ./hardware-configuration.nix\n    ];\n\n  boot.loader.systemd-boot.enable = true;\n}\n";
        let out = insert_import(generated, "./app_killer/setup.nix").unwrap();
        assert!(out.contains(
            "[ # Include the results of the hardware scan.\n      ./app_killer/setup.nix\n      ./hardware-configuration.nix"
        ));
        assert_eq!(
            insert_import("{ imports = [ ./a.nix ]; }", "./b.nix").unwrap(),
            "{ imports = [ ./b.nix ./a.nix ]; }"
        );
        assert!(imports_insert_at("{ imports = [ ./a.nix ]; x.imports = [ ]; }").is_some());
        assert!(imports_insert_at("{ imports = [ ./a.nix ]; }\n{ imports = [ ]; }").is_none());
        assert!(imports_insert_at("{ boot.x = 1; }").is_none());
    }

    #[test]
    fn search_hits() {
        let v = json!({"hits":{"hits":[
            {"_source":{"package_attr_name":"google-chrome","package_pname":"google-chrome","package_pversion":"159",
              "package_platforms":[system()],"package_license":[{"fullName":"Unfree","shortName":"unfree"}],
              "package_homepage":["https://x"],"package_description":"Browser",
              "package_desktop_entries":[{"desktopName":"Hidden","icon":"h","noDisplay":true},{"desktopName":"Google Chrome","icon":"google-chrome","noDisplay":false}]}},
            {"_source":{"package_attr_name":"google-chrome","package_platforms":[system()]}},
            {"_source":{"package_attr_name":"mac-only","package_platforms":["aarch64-darwin"]}},
            {"_source":{"package_attr_name":"hello","package_platforms":[],"package_license":[{"fullName":"GNU GPL v3"}]}}
        ]}});
        let p = parse_hits(&v);
        assert_eq!(p.len(), 2);
        assert!(p[0].unfree && p[0].homepage == "https://x");
        assert_eq!(
            (p[0].app_name.as_str(), p[0].icon_name.as_str()),
            ("Google Chrome", "google-chrome")
        );
        assert!(p[1].app_name.is_empty());
        assert!(!p[1].unfree && p[1].license == "GNU GPL v3");
    }

    #[test]
    fn profile_json() {
        let v = json!({"version":3,"elements":{"hello":{"attrPath":format!("legacyPackages.{}.hello", system()),
            "storePaths":["/nix/store/s8pga4pj15p7yhx2ksgcy12rif9xqbrc-hello-2.12.3"],
            "url":"github:NixOS/nixpkgs/1e69be93f90631933f1b6cb823bc985c152d2575?narHash=x"}}});
        let els = parse_profile(&v);
        assert_eq!(els[0].name, "hello");
        assert_eq!(els[0].attr, "hello");
        assert_eq!(
            els[0].rev.as_deref(),
            Some("1e69be93f90631933f1b6cb823bc985c152d2575")
        );
    }
}

#[cfg(test)]
mod root_tests {
    use super::*;

    /// Everything that reads APP_KILLER_NIXOS_ROOT, in one test so it can't race.
    #[test]
    fn simulated_root() {
        let r = std::env::temp_dir().join(format!("ak-nixroot-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&r);
        std::fs::create_dir_all(r.join("etc/nixos")).unwrap();
        std::fs::create_dir_all(r.join("run/current-system")).unwrap();
        std::env::set_var(ROOT_ENV, &r);
        assert!(detect().is_none(), "not NixOS yet");
        std::fs::write(r.join("etc/NIXOS"), "").unwrap();
        std::fs::write(
            r.join("run/current-system/nixos-version"),
            "26.11.2900.abcdef012345 (X)\n",
        )
        .unwrap();
        let s = detect().unwrap();
        assert_eq!(s.version, "26.11.2900.abcdef012345");
        assert!(!s.flakes && !s.system_ready());
        assert_eq!(current_rev(&s).as_deref(), Some("abcdef012345"));
        let cmds = system_update_commands(&s);
        assert_eq!(cmds.len(), 1);
        assert!(cmds[0].ends_with("nixos-rebuild switch --upgrade"));

        std::fs::create_dir_all(r.join("etc/app_killer")).unwrap();
        std::fs::write(
            r.join(SETUP_JSON),
            r#"{"listFile":"/etc/nixos/app_killer/packages.json","listRead":true,"version":1}"#,
        )
        .unwrap();
        std::fs::write(r.join("etc/nixos/flake.nix"), "{}").unwrap();
        std::fs::write(
            r.join("etc/nixos/flake.lock"),
            r#"{"root":"root","version":7,"nodes":{"root":{"inputs":{"nixpkgs":"nixpkgs"}},
              "nixpkgs":{"locked":{"rev":"feedface0123456789"},"original":{"ref":"nixos-26.05","type":"github"}}}}"#,
        )
        .unwrap();
        let s = detect().unwrap();
        assert!(s.flakes && s.system_ready());
        assert_eq!(s.channel, "nixos-26.05");
        assert_eq!(
            s.list_file,
            Some(r.join("etc/nixos/app_killer/packages.json"))
        );
        assert_eq!(current_rev(&s).as_deref(), Some("feedface0123456789"));
        let cmds = system_update_commands(&s);
        assert!(cmds[0].contains("flake update --flake"));
        assert!(cmds[1].ends_with("nixos-rebuild switch"));
        assert!(!can_auto_setup(&s), "flakes are set up by hand");
        std::env::remove_var(ROOT_ENV);
        let _ = std::fs::remove_dir_all(r);
    }
}

#[cfg(test)]
mod live {
    #[test]
    #[ignore]
    fn live_search_and_updates() {
        let (p, note) = super::search_online("nixos-26.11", "firefox").unwrap();
        eprintln!("note {note:?}");
        for x in p.iter().take(5) {
            eprintln!(
                "{} {} {} unfree={} {}",
                x.attr, x.pname, x.version, x.unfree, x.license
            );
        }
        let (p, note) = super::search_online("nixos-24.11", "chrome").unwrap();
        eprintln!(
            "note {note:?} first {:?}",
            p.first().map(|x| (&x.attr, x.unfree))
        );
        eprintln!("latest {:?}", super::latest_release("nixos-26.11"));
        eprintln!("latest {:?}", super::latest_release("nixos-unstable"));
    }
}
