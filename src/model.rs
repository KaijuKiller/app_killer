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
    /// Installed by app_killer from a GitHub release (not an AppImage).
    GitHub,
    Flathub,
    /// A package in nixpkgs (the NixOS screen).
    Nixpkgs,
}

impl Kind {
    pub fn color(self) -> Color {
        match self {
            Kind::Native => Color::Rgb(46, 140, 67),
            Kind::Flatpak => Color::Rgb(58, 110, 210),
            Kind::AppImage => Color::Rgb(150, 80, 190),
            Kind::Snap => Color::Rgb(210, 105, 30),
            Kind::GitHub => Color::Rgb(110, 110, 120),
            Kind::Flathub => Color::Rgb(90, 90, 100),
            Kind::Nixpkgs => Color::Rgb(82, 119, 195),
        }
    }
    pub const LOCAL: [Kind; 4] = [Kind::Native, Kind::Flatpak, Kind::AppImage, Kind::Snap];

    /// How the kind reads in running text: "Flatpak", "AppImage".
    pub fn title(self) -> &'static str {
        match self {
            Kind::Native => "Native",
            Kind::Flatpak => "Flatpak",
            Kind::AppImage => "AppImage",
            Kind::Snap => "Snap",
            Kind::GitHub => "GitHub",
            Kind::Flathub => "Flathub",
            Kind::Nixpkgs => "nixpkgs",
        }
    }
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
    /// nixpkgs: the package's version, and who it's installed for.
    pub version: String,
    pub state: Option<&'static str>,
    pub unfree: bool,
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
    /// `owner/name` when app_killer installed it from a GitHub release.
    pub github: Option<String>,
    /// The desktop entry says it runs in a terminal.
    pub terminal: bool,
    pub hub: HubMeta,
    /// Where a NixOS app came from (see nixos.rs).
    pub nix: Option<crate::nixos::NixInfo>,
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
            github: None,
            terminal: false,
            hub: HubMeta::default(),
            nix: None,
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
