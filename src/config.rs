// SPDX-License-Identifier: MIT OR Apache-2.0
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Config {
    /// Flathub integration is opt-in.
    pub flathub_enabled: bool,
    /// Custom Flatpak installation directories created via the install dialog.
    pub extra_flatpak_dirs: Vec<PathBuf>,
    /// Colour theme name (see theme.rs); defaults to the red-and-black "Crimson".
    pub theme: String,
    /// Look for updates in the background when app_killer starts.
    pub check_updates_on_startup: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            flathub_enabled: false,
            extra_flatpak_dirs: Vec::new(),
            theme: "Crimson".into(),
            check_updates_on_startup: true,
        }
    }
}

impl Config {
    fn path() -> Option<PathBuf> {
        dirs::config_dir().map(|d| d.join("app_killer").join("config.json"))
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
}
