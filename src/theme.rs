// SPDX-License-Identifier: MIT OR Apache-2.0
//! Simple colour themes. The active theme is a process-wide index so drawing
//! code can read it without passing it through every function.
use ratatui::style::Color;
use std::sync::atomic::{AtomicUsize, Ordering};

pub struct Theme {
    pub name: &'static str,
    /// Window background.
    pub bg: Color,
    /// Main text.
    pub fg: Color,
    /// Highlights: selected borders, headings, focused widgets.
    pub accent: Color,
    /// Secondary highlight (logo mark, swatches).
    pub accent2: Color,
    /// Secondary / help text.
    pub dim: Color,
    /// Unselected borders.
    pub border: Color,
    /// Background of selected cards and rows.
    pub sel_bg: Color,
    /// Inputs, gauge tracks, scrollbar track.
    pub surface: Color,
    pub log_bg: Color,
    pub log_fg: Color,
    /// Neutral buttons (Options, close).
    pub button: Color,
    /// Active tab in the Flathub nav bar.
    pub tab: Color,
}

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::Rgb(r, g, b)
}

pub const THEMES: [Theme; 6] = [
    Theme {
        name: "Crimson",
        bg: rgb(10, 6, 6),
        fg: rgb(240, 228, 228),
        accent: rgb(225, 35, 45),
        accent2: rgb(255, 95, 95),
        dim: rgb(155, 110, 110),
        border: rgb(95, 28, 32),
        sel_bg: rgb(52, 10, 14),
        surface: rgb(36, 18, 20),
        log_bg: rgb(4, 2, 2),
        log_fg: rgb(240, 200, 200),
        button: rgb(75, 28, 32),
        tab: rgb(175, 22, 32),
    },
    Theme {
        name: "Ocean",
        bg: rgb(8, 14, 24),
        fg: rgb(225, 235, 245),
        accent: rgb(90, 200, 250),
        accent2: rgb(120, 230, 220),
        dim: rgb(120, 135, 155),
        border: rgb(50, 70, 100),
        sel_bg: rgb(20, 36, 58),
        surface: rgb(25, 32, 45),
        log_bg: rgb(4, 9, 16),
        log_fg: rgb(200, 222, 240),
        button: rgb(45, 60, 85),
        tab: rgb(58, 110, 210),
    },
    Theme {
        name: "Forest",
        bg: rgb(7, 15, 9),
        fg: rgb(225, 240, 225),
        accent: rgb(90, 205, 110),
        accent2: rgb(200, 230, 120),
        dim: rgb(120, 148, 120),
        border: rgb(38, 82, 48),
        sel_bg: rgb(16, 44, 24),
        surface: rgb(20, 34, 24),
        log_bg: rgb(3, 9, 4),
        log_fg: rgb(190, 240, 190),
        button: rgb(38, 70, 46),
        tab: rgb(36, 130, 60),
    },
    Theme {
        name: "Amber",
        bg: rgb(16, 11, 4),
        fg: rgb(250, 238, 215),
        accent: rgb(255, 170, 40),
        accent2: rgb(255, 212, 120),
        dim: rgb(165, 138, 100),
        border: rgb(100, 70, 25),
        sel_bg: rgb(55, 36, 8),
        surface: rgb(40, 28, 12),
        log_bg: rgb(9, 6, 2),
        log_fg: rgb(255, 205, 130),
        button: rgb(85, 60, 25),
        tab: rgb(185, 115, 15),
    },
    Theme {
        name: "Violet",
        bg: rgb(13, 8, 20),
        fg: rgb(238, 228, 250),
        accent: rgb(180, 115, 250),
        accent2: rgb(250, 125, 205),
        dim: rgb(142, 122, 162),
        border: rgb(70, 45, 102),
        sel_bg: rgb(40, 22, 62),
        surface: rgb(30, 20, 42),
        log_bg: rgb(7, 4, 12),
        log_fg: rgb(225, 205, 250),
        button: rgb(65, 45, 92),
        tab: rgb(120, 70, 192),
    },
    Theme {
        name: "Mono",
        bg: rgb(0, 0, 0),
        fg: rgb(230, 230, 230),
        accent: rgb(235, 235, 235),
        accent2: rgb(255, 255, 255),
        dim: rgb(130, 130, 130),
        border: rgb(75, 75, 75),
        sel_bg: rgb(42, 42, 42),
        surface: rgb(28, 28, 28),
        log_bg: rgb(0, 0, 0),
        log_fg: rgb(210, 210, 210),
        button: rgb(70, 70, 70),
        tab: rgb(105, 105, 105),
    },
];

static CURRENT: AtomicUsize = AtomicUsize::new(0);

/// Index of a theme by name (case-insensitive); unknown names fall back to the default.
pub fn index_of(name: &str) -> usize {
    THEMES
        .iter()
        .position(|t| t.name.eq_ignore_ascii_case(name))
        .unwrap_or(0)
}

pub fn set(idx: usize) {
    CURRENT.store(idx % THEMES.len(), Ordering::Relaxed);
}

pub fn th() -> &'static Theme {
    &THEMES[CURRENT.load(Ordering::Relaxed) % THEMES.len()]
}
