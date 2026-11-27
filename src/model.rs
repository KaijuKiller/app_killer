// SPDX-License-Identifier: MIT OR Apache-2.0
//! Core data types shared by the scanner, the Flathub client and the UI.
use ratatui::style::Color;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Native,
    Flatpak,
    AppImage,
    Snap,
    Flathub,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Native => "NATIVE",
            Kind::Flatpak => "FLATPAK",
            Kind::AppImage => "APPIMAGE",
            Kind::Snap => "SNAP",
            Kind::Flathub => "FLATHUB",
        }
    }
    pub fn color(self) -> Color {
        match self {
            Kind::Native => Color::Rgb(46, 140, 67),
            Kind::Flatpak => Color::Rgb(58, 110, 210),
            Kind::AppImage => Color::Rgb(150, 80, 190),
            Kind::Snap => Color::Rgb(210, 105, 30),
            Kind::Flathub => Color::Rgb(90, 90, 100),
        }
    }
    pub const LOCAL: [Kind; 4] = [Kind::Native, Kind::Flatpak, Kind::AppImage, Kind::Snap];
}

/// RGBA pixel rows.
pub type Pixels = Vec<Vec<[u8; 4]>>;

/// Extra metadata only present for entries coming from Flathub.
#[derive(Clone, Debug, Default)]
pub struct HubMeta {
    pub downloads: u64,
    pub added: i64,
    pub rating: f64,
    pub icon_url: Option<String>,
    pub installed: bool,
}

#[derive(Clone, Debug)]
pub struct AppEntry {
    pub name: String,
    /// Desktop-file id, Flatpak application id, or file name for AppImages.
    pub id: String,
    pub summary: String,
    pub exec: String,
    pub icon_name: String,
    pub icon_path: Option<PathBuf>,
    pub icon: Option<Pixels>,
    pub desktop_path: Option<PathBuf>,
    pub appimage_path: Option<PathBuf>,
    pub kind: Kind,
    /// "user" or "system" for Flatpaks.
    pub flatpak_scope: Option<String>,
    /// Custom installation directory (FLATPAK_USER_DIR) if not a standard one.
    pub flatpak_dir: Option<PathBuf>,
    pub hub: HubMeta,
}

impl AppEntry {
    pub fn new(name: impl Into<String>, kind: Kind) -> Self {
        AppEntry {
            name: name.into(),
            id: String::new(),
            summary: String::new(),
            exec: String::new(),
            icon_name: String::new(),
            icon_path: None,
            icon: None,
            desktop_path: None,
            appimage_path: None,
            kind,
            flatpak_scope: None,
            flatpak_dir: None,
            hub: HubMeta::default(),
        }
    }

    /// Environment needed to talk to the Flatpak installation that owns this app.
    pub fn flatpak_env(&self) -> Vec<(String, String)> {
        match &self.flatpak_dir {
            Some(d) => vec![("FLATPAK_USER_DIR".into(), d.display().to_string())],
            None => vec![],
        }
    }

    pub fn flatpak_scope_flag(&self) -> String {
        format!("--{}", self.flatpak_scope.as_deref().unwrap_or("user"))
    }
}
