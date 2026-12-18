// SPDX-License-Identifier: MIT OR Apache-2.0
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// A GitHub repository whose releases app_killer installs and keeps up to date.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct TrackedRepo {
    /// `owner/name`.
    pub repo: String,
    /// Offer pre-releases as updates too.
    pub prereleases: bool,
    /// The release file chosen last time, with its version written as `{version}`,
    /// so updates pick the same kind of file.
    pub asset_hint: Option<String>,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Config {
    /// Flathub integration is opt-in.
    pub flathub_enabled: bool,
    /// Custom Flatpak installation directories created via the install dialog.
    pub extra_flatpak_dirs: Vec<PathBuf>,
    /// Colour theme name (see theme.rs). Old names (Crimson, Ocean, …) map to the new ones.
    pub theme: String,
    /// Look for updates in the background when app_killer starts.
    pub check_updates_on_startup: bool,
    /// Show the side menu (F3).
    pub side_menu: bool,
    /// GitHub release tracking is opt-in: nothing contacts GitHub until it's on.
    pub github_enabled: bool,
    /// Repositories installed from GitHub releases.
    pub github_repos: Vec<TrackedRepo>,
    /// Draw icons as real images when the terminal supports it.
    pub sharp_icons: bool,
    /// NixOS: search with `nix search` on this computer instead of search.nixos.org.
    pub nix_search_local: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            flathub_enabled: false,
            extra_flatpak_dirs: Vec::new(),
            theme: "entropy".into(),
            check_updates_on_startup: true,
            side_menu: true,
            github_enabled: false,
            github_repos: Vec::new(),
            sharp_icons: true,
            nix_search_local: false,
        }
    }
}

impl Config {
    pub fn dir() -> Option<PathBuf> {
        dirs::config_dir().map(|d| d.join("app_killer"))
    }
    fn path() -> Option<PathBuf> {
        Self::dir().map(|d| d.join("config.json"))
    }
    pub fn load() -> Self {
        Self::path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }
    pub fn save(&self) {
        if let Some(p) = Self::path() {
            if let Some(d) = p.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            if let Ok(s) = serde_json::to_string_pretty(self) {
                let _ = std::fs::write(p, s);
            }
        }
    }
    pub fn tracked(&self, repo: &str) -> Option<&TrackedRepo> {
        self.github_repos
            .iter()
            .find(|r| r.repo.eq_ignore_ascii_case(repo))
    }
}
