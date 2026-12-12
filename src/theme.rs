// SPDX-License-Identifier: MIT OR Apache-2.0
//! Colour themes, shared with play_killer and chat_killer (ported from play_killer, also by
//! KaijuKiller, MIT). The default, `entropy`, is red on a warm near-black. The accent themes share
//! the same near-black neutrals and swap the accent colours; `terminal` uses the terminal's own
//! palette, `contrast` is high-contrast, and `no-color` (also chosen by the `NO_COLOR`
//! environment variable) draws without colours, marking selections in reverse video.
//!
//! Custom themes are `<name>.theme` files in `~/.config/app_killer/themes/`, with one
//! `key = value` line per colour (see `Slot`); missing colours come from `base` (a built-in).
//! The format is the same as play_killer's, so a theme file works in both.
//!
//! Colours are 24-bit RGB. On terminals that don't announce 24-bit colour
//! (`COLORTERM=truecolor` or `24bit`), each theme uses hand-picked 256-colour values and the
//! neutrals their nearest 256-colour match. `APP_KILLER_COLORS=256` or `=truecolor` overrides
//! the detection.

use ratatui::style::Color;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::RwLock;

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub name: &'static str,
    /// Window background.
    pub bg: Color,
    /// Faintly raised areas: tiles, popups.
    pub surface: Color,
    /// Main text.
    pub fg: Color,
    /// Hints, labels, less important text.
    pub dim: Color,
    /// Emphasised text.
    pub white: Color,
    /// Faint lines and disabled text.
    pub line: Color,
    /// Main accent: markers, selections, the program badge.
    pub accent: Color,
    /// Bright accent: highlighted names, errors.
    pub bright: Color,
    /// Text on an `accent` fill.
    pub accent_fg: Color,
    /// Dark tint: top and status bars, section headers, the selected row.
    pub dark: Color,
    /// Medium tint: borders and separators.
    pub mid: Color,
    /// Background of the focused row / tile (the dark tint).
    pub select_bg: Color,
    /// Borders and dividers (the medium tint).
    pub border: Color,
    pub danger: Color,
    pub ok: Color,
}

/// Index of the nearest colour in the xterm 256-colour palette (16–255; the first 16 are left
/// out because terminals redefine them).
const fn nearest(hex: u32) -> u8 {
    let (r, g, b) = (
        (hex >> 16) as i32 & 255,
        (hex >> 8) as i32 & 255,
        hex as i32 & 255,
    );
    let mut best = 16u8;
    let mut best_d = i32::MAX;
    let mut i = 16;
    while i < 256 {
        let (cr, cg, cb) = xterm(i as u8);
        let d = (r - cr) * (r - cr) + (g - cg) * (g - cg) + (b - cb) * (b - cb);
        if d < best_d {
            best_d = d;
            best = i as u8;
        }
        i += 1;
    }
    best
}

/// RGB of an xterm palette entry from 16 to 255.
pub const fn xterm(i: u8) -> (i32, i32, i32) {
    if i >= 232 {
        let v = 8 + (i as i32 - 232) * 10;
        return (v, v, v);
    }
    let n = i as i32 - 16;
    const fn c(v: i32) -> i32 {
        if v == 0 {
            0
        } else {
            55 + v * 40
        }
    }
    (c(n / 36), c((n / 6) % 6), c(n % 6))
}

const fn rgb(hex: u32) -> Color {
    Color::Rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

const fn idx(hex: u32) -> Color {
    Color::Indexed(nearest(hex))
}

// Neutrals every theme shares.
const BG: u32 = 0x0b0a0a;
const SURFACE: u32 = 0x141213;
const FG: u32 = 0xd8d0d0;
const DIM: u32 = 0x7a7072;
const WHITE: u32 = 0xece6e6;
const LINE: u32 = 0x3d3638;
const OK: u32 = 0x7fa36b;

macro_rules! themes {
    ($($name:literal: $a:literal $b:literal $d:literal $m:literal $o:literal
       | $ia:literal $ib:literal $id:literal $im:literal $io:literal;)*) => {
        const TRUE: &[Theme] = &[$(Theme {
            name: $name,
            bg: rgb(BG), surface: rgb(SURFACE), fg: rgb(FG), dim: rgb(DIM), white: rgb(WHITE),
            line: rgb(LINE), accent: rgb($a), bright: rgb($b), accent_fg: rgb($o), dark: rgb($d),
            mid: rgb($m), select_bg: rgb($d), border: rgb($m), danger: rgb($b), ok: rgb(OK),
        }),*];
        const FALLBACK: &[Theme] = &[$(Theme {
            name: $name,
            bg: idx(BG), surface: idx(SURFACE), fg: idx(FG), dim: idx(DIM), white: idx(WHITE),
            line: idx(LINE), accent: Color::Indexed($ia), bright: Color::Indexed($ib),
            accent_fg: Color::Indexed($io), dark: Color::Indexed($id), mid: Color::Indexed($im),
            select_bg: Color::Indexed($id), border: Color::Indexed($im),
            danger: Color::Indexed($ib), ok: idx(OK),
        }),*];
    };
}

// 24-bit colours, then the hand-picked 256-colour ones (nearest-match would turn the dark
// tints grey).
//          accent   bright   dark     mid      on accent  | 256 colours
themes! {
    "entropy":  0xd41f2f 0xff3d4f 0x3b0a10 0x8a1420 0xffffff | 160 196 52 88 231;
    "emerald":  0x3f9e4a 0x7fd88a 0x0e2a12 0x24642c 0xffffff | 34 46 22 28 231;
    "cobalt":   0x2f6fd4 0x6fa3ff 0x0a1a3b 0x1f468a 0xffffff | 33 39 17 25 231;
    "amber":    0xe0a43a 0xf2c063 0x3b2608 0x8a5a14 0x0b0a0a | 208 214 94 130 232;
    "amethyst": 0x9a4fd4 0xc48aff 0x260a3b 0x5a248a 0xffffff | 135 171 53 91 231;
    "mono":     0xb5abac 0xece6e6 0x1e1b1c 0x3d3638 0x0b0a0a | 250 255 236 240 232;
}

static TRUECOLOR: AtomicBool = AtomicBool::new(true);

/// Decide between 24-bit and 256 colours from the environment. Called once at start.
pub fn detect() {
    let forced = std::env::var("APP_KILLER_COLORS").unwrap_or_default();
    let colorterm = std::env::var("COLORTERM").unwrap_or_default();
    TRUECOLOR.store(truecolor(&forced, &colorterm), Ordering::Relaxed);
    NO_COLOR.store(
        std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty()),
        Ordering::Relaxed,
    );
}

fn truecolor(forced: &str, colorterm: &str) -> bool {
    match forced.trim().to_ascii_lowercase().as_str() {
        "256" => false,
        "truecolor" | "24bit" | "24-bit" => true,
        _ => matches!(colorterm.trim(), "truecolor" | "24bit"),
    }
}

static NO_COLOR: AtomicBool = AtomicBool::new(false);

/// `NO_COLOR` is set (to anything but an empty string): use the `no-color` theme.
pub fn no_color_env() -> bool {
    NO_COLOR.load(Ordering::Relaxed)
}

/// Built-in themes after the accent ones (the same in both colour depths).
fn extras() -> [Theme; 3] {
    use Color::*;
    let terminal = Theme {
        name: "terminal",
        bg: Reset,
        surface: Reset,
        fg: Reset,
        dim: Gray,
        white: White,
        line: DarkGray,
        accent: Red,
        bright: LightRed,
        accent_fg: White,
        dark: DarkGray,
        mid: Red,
        select_bg: DarkGray,
        border: DarkGray,
        danger: LightRed,
        ok: Green,
    };
    let c = |hex: u32| if truecolor_on() { rgb(hex) } else { idx(hex) };
    let contrast = Theme {
        name: "contrast",
        bg: c(0x000000),
        surface: c(0x000000),
        fg: c(0xffffff),
        dim: c(0xd0d0d0),
        white: c(0xffffff),
        line: c(0x9a9a9a),
        accent: c(0xffd700),
        bright: c(0xffff5f),
        accent_fg: c(0x000000),
        dark: c(0x1c3a8a),
        mid: c(0x3557c4),
        select_bg: c(0x1c3a8a),
        border: c(0xffffff),
        danger: c(0xff6b6b),
        ok: c(0x5fff87),
    };
    // Drawn with these markers, then turned into plain text, bold and reverse video
    // (`no_color_pass`).
    let no_color = Theme {
        name: "no-color",
        bg: Reset,
        surface: Reset,
        fg: Reset,
        dim: Reset,
        white: Indexed(15),
        line: Indexed(8),
        accent: Indexed(1),
        bright: Indexed(9),
        accent_fg: Reset,
        dark: Indexed(0),
        mid: Reset,
        select_bg: Indexed(0),
        border: Reset,
        danger: Indexed(9),
        ok: Indexed(2),
    };
    [terminal, contrast, no_color]
}

fn truecolor_on() -> bool {
    TRUECOLOR.load(Ordering::Relaxed)
}

/// Custom themes, as read from their files (24-bit colours).
static CUSTOM: RwLock<Vec<Theme>> = RwLock::new(Vec::new());

/// Every theme, in the colour depth this terminal supports: the built-ins, then custom ones.
pub fn all() -> Vec<Theme> {
    let mut v: Vec<Theme> = if truecolor_on() { TRUE } else { FALLBACK }.to_vec();
    v.extend(extras());
    if let Ok(c) = CUSTOM.read() {
        v.extend(
            c.iter()
                .map(|t| if truecolor_on() { *t } else { to_256(*t) }),
        );
    }
    v
}

/// The default theme (entropy).
pub fn default_theme() -> Theme {
    if truecolor_on() {
        TRUE[0]
    } else {
        FALLBACK[0]
    }
}

pub fn is_builtin(name: &str) -> bool {
    TRUE.iter().any(|t| t.name.eq_ignore_ascii_case(name))
        || extras().iter().any(|t| t.name.eq_ignore_ascii_case(name))
}

/// The Options button is always the entropy theme's red, whatever theme is active.
pub fn options_red() -> Color {
    default_theme().accent
}

/// Theme names from app_killer 0.4 and earlier.
fn canonical(name: &str) -> &str {
    let name = name.trim();
    match name.to_ascii_lowercase().as_str() {
        "" | "crimson" => "entropy",
        "ocean" => "cobalt",
        "forest" => "emerald",
        "violet" => "amethyst",
        _ => name,
    }
}

/// The active theme, set once per frame by the UI.
static CURRENT: RwLock<Option<Theme>> = RwLock::new(None);

/// Make the theme called `name` the active one.
pub fn set(name: &str) {
    let t = if no_color_env() {
        by_name("no-color")
    } else {
        by_name(name)
    };
    if let Ok(mut c) = CURRENT.write() {
        *c = Some(t);
    }
}

/// The active theme.
pub fn th() -> Theme {
    CURRENT
        .read()
        .ok()
        .and_then(|c| *c)
        .unwrap_or_else(default_theme)
}

/// Theme names in menu order.
pub fn names() -> Vec<&'static str> {
    all().iter().map(|t| t.name).collect()
}

pub fn index_of(name: &str) -> usize {
    let name = canonical(name);
    all()
        .iter()
        .position(|t| t.name.eq_ignore_ascii_case(name))
        .unwrap_or(0)
}

pub fn by_name(name: &str) -> Theme {
    all()[index_of(name)]
}

/// The theme as stored (24-bit colours) for editing: a custom theme as read, a built-in in
/// its 24-bit form.
pub fn source(name: &str) -> Theme {
    if let Some(t) = CUSTOM.read().ok().and_then(|c| {
        c.iter()
            .find(|t| t.name.eq_ignore_ascii_case(name))
            .copied()
    }) {
        return t;
    }
    TRUE.iter()
        .copied()
        .chain(extras())
        .find(|t| t.name.eq_ignore_ascii_case(canonical(name)))
        .unwrap_or(TRUE[0])
}

fn to_256(t: Theme) -> Theme {
    let m = |c: Color| match c {
        Color::Rgb(r, g, b) => {
            Color::Indexed(nearest(((r as u32) << 16) | ((g as u32) << 8) | b as u32))
        }
        c => c,
    };
    let mut o = t;
    for slot in Slot::ALL {
        let v = m(*slot.get(&t));
        *slot.get_mut(&mut o) = v;
    }
    o
}

// ------------------------------------------------------------------ theme files

/// One colour of a theme, as named in theme files and the editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Background,
    Surface,
    Text,
    Dim,
    Highlight,
    Line,
    Accent,
    Bright,
    OnAccent,
    Dark,
    Mid,
    Selection,
    Border,
    Danger,
    Ok,
}

impl Slot {
    pub const ALL: [Slot; 15] = [
        Slot::Background,
        Slot::Surface,
        Slot::Text,
        Slot::Dim,
        Slot::Highlight,
        Slot::Line,
        Slot::Accent,
        Slot::Bright,
        Slot::OnAccent,
        Slot::Dark,
        Slot::Mid,
        Slot::Selection,
        Slot::Border,
        Slot::Danger,
        Slot::Ok,
    ];

    /// The key in theme files.
    pub fn key(self) -> &'static str {
        match self {
            Slot::Background => "background",
            Slot::Surface => "surface",
            Slot::Text => "text",
            Slot::Dim => "dim",
            Slot::Highlight => "highlight",
            Slot::Line => "line",
            Slot::Accent => "accent",
            Slot::Bright => "bright",
            Slot::OnAccent => "on_accent",
            Slot::Dark => "dark",
            Slot::Mid => "mid",
            Slot::Selection => "selection",
            Slot::Border => "border",
            Slot::Danger => "danger",
            Slot::Ok => "ok",
        }
    }

    /// What it colours.
    pub fn about(self) -> &'static str {
        match self {
            Slot::Background => "window background",
            Slot::Surface => "tiles and popups",
            Slot::Text => "main text",
            Slot::Dim => "hints and labels",
            Slot::Highlight => "emphasised text",
            Slot::Line => "faint lines, disabled text",
            Slot::Accent => "markers, buttons, the selection marker",
            Slot::Bright => "highlighted names",
            Slot::OnAccent => "text on accent-coloured buttons",
            Slot::Dark => "top and status bars, section headers",
            Slot::Mid => "tints between dark and accent",
            Slot::Selection => "background of the selected row",
            Slot::Border => "borders and dividers",
            Slot::Danger => "errors and warnings",
            Slot::Ok => "success, running apps",
        }
    }

    pub fn get(self, t: &Theme) -> &Color {
        match self {
            Slot::Background => &t.bg,
            Slot::Surface => &t.surface,
            Slot::Text => &t.fg,
            Slot::Dim => &t.dim,
            Slot::Highlight => &t.white,
            Slot::Line => &t.line,
            Slot::Accent => &t.accent,
            Slot::Bright => &t.bright,
            Slot::OnAccent => &t.accent_fg,
            Slot::Dark => &t.dark,
            Slot::Mid => &t.mid,
            Slot::Selection => &t.select_bg,
            Slot::Border => &t.border,
            Slot::Danger => &t.danger,
            Slot::Ok => &t.ok,
        }
    }

    pub fn get_mut(self, t: &mut Theme) -> &mut Color {
        match self {
            Slot::Background => &mut t.bg,
            Slot::Surface => &mut t.surface,
            Slot::Text => &mut t.fg,
            Slot::Dim => &mut t.dim,
            Slot::Highlight => &mut t.white,
            Slot::Line => &mut t.line,
            Slot::Accent => &mut t.accent,
            Slot::Bright => &mut t.bright,
            Slot::OnAccent => &mut t.accent_fg,
            Slot::Dark => &mut t.dark,
            Slot::Mid => &mut t.mid,
            Slot::Selection => &mut t.select_bg,
            Slot::Border => &mut t.border,
            Slot::Danger => &mut t.danger,
            Slot::Ok => &mut t.ok,
        }
    }
}

const NAMED: [(&str, Color); 17] = [
    ("default", Color::Reset),
    ("black", Color::Black),
    ("red", Color::Red),
    ("green", Color::Green),
    ("yellow", Color::Yellow),
    ("blue", Color::Blue),
    ("magenta", Color::Magenta),
    ("cyan", Color::Cyan),
    ("gray", Color::Gray),
    ("dark-gray", Color::DarkGray),
    ("bright-red", Color::LightRed),
    ("bright-green", Color::LightGreen),
    ("bright-yellow", Color::LightYellow),
    ("bright-blue", Color::LightBlue),
    ("bright-magenta", Color::LightMagenta),
    ("bright-cyan", Color::LightCyan),
    ("white", Color::White),
];

/// A colour in a theme file: `#rrggbb`, `#rgb`, a terminal colour name (`red`,
/// `bright-blue`, `default`…) or a 256-colour index (`0`–`255`).
pub fn parse_color(s: &str) -> Option<Color> {
    let s = s.trim().to_ascii_lowercase().replace('_', "-");
    if let Some(h) = s.strip_prefix('#') {
        let h = match h.len() {
            3 => h.chars().flat_map(|c| [c, c]).collect(),
            6 => h.to_string(),
            _ => return None,
        };
        let v = u32::from_str_radix(&h, 16).ok()?;
        return Some(rgb(v));
    }
    if let Ok(i) = s.parse::<u8>() {
        return Some(Color::Indexed(i));
    }
    let s = s.replace("light-", "bright-").replace("grey", "gray");
    NAMED.iter().find(|(n, _)| *n == s).map(|(_, c)| *c)
}

/// How a colour is written in a theme file.
pub fn format_color(c: Color) -> String {
    match c {
        Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
        Color::Indexed(i) => i.to_string(),
        c => NAMED
            .iter()
            .find(|(_, n)| *n == c)
            .map(|(n, _)| n.to_string())
            .unwrap_or_else(|| "default".into()),
    }
}

/// A theme name that works as a file name: letters, digits, `-` and `_`.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 32
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Reads a theme file. Unknown keys and bad colours are errors so typos don't go unnoticed.
pub fn parse(name: &str, text: &str) -> Result<Theme, String> {
    let mut base = None;
    let mut set: Vec<(Slot, Color)> = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            return Err(format!("line {}: expected key = value", n + 1));
        };
        // a comment after the value starts with " #" (a colour's own # follows "=")
        let v = v.trim();
        let v = v.split(" #").next().unwrap_or(v).trim();
        let k = k.trim().to_ascii_lowercase();
        if k == "base" {
            if !TRUE.iter().chain(extras().iter()).any(|t| t.name == v) {
                return Err(format!("line {}: unknown base theme \"{}\"", n + 1, v));
            }
            base = Some(v.to_string());
            continue;
        }
        let Some(slot) = Slot::ALL.iter().find(|s| s.key() == k) else {
            return Err(format!("line {}: unknown colour \"{}\"", n + 1, k));
        };
        let Some(c) = parse_color(v) else {
            return Err(format!("line {}: \"{}\" isn't a colour", n + 1, v));
        };
        set.push((*slot, c));
    }
    let mut t = source(base.as_deref().unwrap_or("entropy"));
    t.name = leak(name);
    for (slot, c) in set {
        *slot.get_mut(&mut t) = c;
    }
    Ok(t)
}

/// Custom theme names live as long as the program (there are only ever a few).
fn leak(name: &str) -> &'static str {
    if let Some(t) = CUSTOM
        .read()
        .ok()
        .and_then(|c| c.iter().find(|t| t.name == name).copied())
    {
        return t.name;
    }
    Box::leak(name.to_string().into_boxed_str())
}

/// The text of a theme file.
pub fn serialize(t: &Theme) -> String {
    let mut s = format!(
        "# app_killer theme \"{}\" (the same format as play_killer). Colours: #rrggbb, a terminal\n# colour name (red, bright-blue, default…) or a 256-colour index.\n",
        t.name
    );
    for slot in Slot::ALL {
        s.push_str(&format!(
            "{:<11}= {:<9} # {}\n",
            slot.key(),
            format_color(*slot.get(t)),
            slot.about()
        ));
    }
    s
}

/// Reads every `*.theme` file in `dir`, replacing the custom themes. Returns the files that
/// couldn't be read, with why.
pub fn load(dir: &Path) -> Vec<String> {
    let mut themes: Vec<Theme> = Vec::new();
    let mut errors = Vec::new();
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .map(|r| r.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    files.sort();
    for f in files {
        if f.extension().and_then(|e| e.to_str()) != Some("theme") {
            continue;
        }
        let Some(name) = f.file_stem().and_then(|n| n.to_str()) else {
            continue;
        };
        if !valid_name(name) || is_builtin(name) {
            errors.push(format!(
                "{}: use another name (letters, digits, - and _; not a built-in theme's)",
                f.display()
            ));
            continue;
        }
        match std::fs::read_to_string(&f)
            .map_err(|e| e.to_string())
            .and_then(|text| parse(name, &text))
        {
            Ok(t) => themes.push(t),
            Err(e) => errors.push(format!("{}: {}", f.display(), e)),
        }
    }
    if let Ok(mut c) = CUSTOM.write() {
        *c = themes;
    }
    errors
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_old_names() {
        assert_eq!(TRUE.len(), FALLBACK.len());
        assert_eq!(by_name("terminal").name, "terminal");
        assert!(is_builtin("no-color") && !is_builtin("mine"));
        for (old, new) in [
            ("Crimson", "entropy"),
            ("Ocean", "cobalt"),
            ("Forest", "emerald"),
            ("Violet", "amethyst"),
            ("Amber", "amber"),
            ("Mono", "mono"),
            ("", "entropy"),
            ("nope", "entropy"),
        ] {
            assert_eq!(by_name(old).name, new, "{old}");
        }
    }

    #[test]
    fn fallback_picks_the_nearest_256_colour() {
        assert_eq!(nearest(0x000000), 16);
        assert_eq!(nearest(0xffffff), 231);
        let (r, g, b) = xterm(nearest(0xd41f2f));
        assert!(r > 150 && g < 60 && b < 80, "{r},{g},{b}");
    }

    #[test]
    fn theme_files_match_play_killer() {
        assert_eq!(parse_color("#f00"), Some(Color::Rgb(255, 0, 0)));
        assert_eq!(parse_color("Light_Blue"), Some(Color::LightBlue));
        let t = parse(
            "sunset",
            "base = cobalt\naccent=#e0603a  # orange\nselection = black\n",
        )
        .unwrap();
        assert_eq!(t.accent, Color::Rgb(0xe0, 0x60, 0x3a));
        assert_eq!(t.select_bg, Color::Black);
        assert_eq!(t.dark, source("cobalt").dark);
        assert!(parse("x", "colour = red").is_err());
        // a file written by serialize reads back the same
        let back = parse("sunset", &serialize(&t)).unwrap();
        assert_eq!(back.accent, t.accent);
    }

    #[test]
    fn truecolor_detection() {
        assert!(truecolor("", "truecolor"));
        assert!(!truecolor("", ""));
        assert!(!truecolor("256", "truecolor"));
    }
}
