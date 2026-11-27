// SPDX-License-Identifier: MIT OR Apache-2.0
//! Icon lookup (freedesktop icon themes) and rendering icons as half-block pixel art.
use crate::model::Pixels;
use crate::scan::xdg_data_dirs;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub struct IconIndex {
    map: HashMap<String, Vec<PathBuf>>,
}

impl IconIndex {
    pub fn build() -> Self {
        let mut bases: Vec<PathBuf> = Vec::new();
        if let Some(d) = dirs::data_dir() {
            bases.push(d.join("icons"));
            bases.push(d.join("flatpak/exports/share/icons"));
        }
        if let Some(h) = dirs::home_dir() {
            bases.push(h.join(".icons"));
        }
        for d in xdg_data_dirs() {
            bases.push(d.join("icons"));
        }
        bases.push("/var/lib/flatpak/exports/share/icons".into());
        bases.push("/var/lib/snapd/desktop/icons".into());
        bases.push("/usr/share/pixmaps".into());
        bases.dedup();

        let mut map: HashMap<String, Vec<PathBuf>> = HashMap::new();
        for b in bases {
            walk(&b, 0, &mut map);
        }
        IconIndex { map }
    }

    pub fn find(&self, name: &str) -> Option<PathBuf> {
        if name.is_empty() {
            return None;
        }
        let p = Path::new(name);
        if p.is_absolute() {
            return p.exists().then(|| p.to_path_buf());
        }
        let cands = self.map.get(name)?;
        cands.iter().max_by_key(|p| score(p)).cloned()
    }
}

fn walk(dir: &Path, depth: usize, map: &mut HashMap<String, Vec<PathBuf>>) {
    if depth > 5 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() || (ft.is_symlink() && p.is_dir()) {
            walk(&p, depth + 1, map);
        } else if let (Some(stem), Some(ext)) = (p.file_stem(), p.extension()) {
            let ext = ext.to_string_lossy().to_lowercase();
            if matches!(ext.as_str(), "png" | "svg" | "svgz" | "jpg" | "jpeg") {
                map.entry(stem.to_string_lossy().into_owned())
                    .or_default()
                    .push(p);
            }
        }
    }
}

/// Higher is better: prefer ~64px rasters in hicolor, then scalable svgs.
fn score(p: &Path) -> i64 {
    let s = p.to_string_lossy();
    let mut sc = 0i64;
    if s.contains("/hicolor/") {
        sc += 50;
    }
    if s.contains("symbolic") {
        sc -= 400;
    }
    let ext = p
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let size = p.components().find_map(|c| {
        let c = c.as_os_str().to_string_lossy();
        let first = c.split(['x', '@']).next()?;
        if c.contains('x') {
            first.parse::<i64>().ok()
        } else {
            None
        }
    });
    sc += match (ext.as_str(), size) {
        ("svg" | "svgz", _) => 900,
        (_, Some(sz)) => 1000 - (sz - 64).abs().min(500),
        _ => 500,
    };
    sc
}

/// Load an icon into an aspect-fitted `w`x`h` RGBA grid.
pub fn load_pixels(path: &Path, w: u32, h: u32) -> Option<Pixels> {
    let ext = path.extension()?.to_string_lossy().to_lowercase();
    let img: image::RgbaImage = if ext == "svg" || ext == "svgz" {
        let data = std::fs::read(path).ok()?;
        let opt = resvg::usvg::Options::default();
        let tree = resvg::usvg::Tree::from_data(&data, &opt).ok()?;
        let size = tree.size();
        let r = 96u32;
        let mut pm = resvg::tiny_skia::Pixmap::new(r, r)?;
        let sc = (r as f32 / size.width()).min(r as f32 / size.height());
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::from_scale(sc, sc),
            &mut pm.as_mut(),
        );
        let mut buf = pm.take();
        for px in buf.chunks_mut(4) {
            let a = px[3] as u32;
            if a > 0 && a < 255 {
                for c in px.iter_mut().take(3) {
                    *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
                }
            }
        }
        image::RgbaImage::from_raw(r, r, buf)?
    } else {
        image::open(path).ok()?.to_rgba8()
    };
    from_image(&img, w, h)
}

pub fn load_pixels_from_bytes(bytes: &[u8], w: u32, h: u32) -> Option<Pixels> {
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    from_image(&img, w, h)
}

fn from_image(img: &image::RgbaImage, w: u32, h: u32) -> Option<Pixels> {
    let (iw, ih) = img.dimensions();
    if iw == 0 || ih == 0 {
        return None;
    }
    let sc = (w as f32 / iw as f32).min(h as f32 / ih as f32);
    let nw = ((iw as f32 * sc).round() as u32).clamp(1, w);
    let nh = ((ih as f32 * sc).round() as u32).clamp(1, h);
    let small = image::imageops::resize(img, nw, nh, image::imageops::FilterType::Triangle);
    let (ox, oy) = ((w - nw) / 2, (h - nh) / 2);
    let mut out = vec![vec![[0u8; 4]; w as usize]; h as usize];
    for (x, y, p) in small.enumerate_pixels() {
        out[(y + oy) as usize][(x + ox) as usize] = p.0;
    }
    // Icons that render (almost) empty, e.g. text-only SVGs, use the fallback tile.
    let visible = out.iter().flatten().filter(|p| p[3] >= 90).count();
    (visible * 12 >= (w * h) as usize).then_some(out)
}

fn opaque(p: [u8; 4]) -> Option<Color> {
    if p[3] < 90 {
        return None;
    }
    let a = p[3] as u32;
    let bl = |c: u8| ((c as u32 * a + 28 * (255 - a)) / 255) as u8;
    Some(Color::Rgb(bl(p[0]), bl(p[1]), bl(p[2])))
}

/// Render pixels as lines of half-block characters (2 vertical pixels per cell).
pub fn pixels_to_lines(px: &Pixels) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let mut y = 0;
    while y < px.len() {
        let mut spans = Vec::new();
        for x in 0..px[y].len() {
            let top = opaque(px[y][x]);
            let bot = px.get(y + 1).and_then(|r| opaque(r[x]));
            spans.push(match (top, bot) {
                (None, None) => Span::raw(" "),
                (Some(t), None) => Span::styled("▀", Style::new().fg(t)),
                (None, Some(b)) => Span::styled("▄", Style::new().fg(b)),
                (Some(t), Some(b)) => Span::styled("▀", Style::new().fg(t).bg(b)),
            });
        }
        lines.push(Line::from(spans));
        y += 2;
    }
    lines
}

/// A coloured tile with the app's initials, used when no icon can be found.
pub fn fallback_lines(name: &str, cols: usize, rows: usize) -> Vec<Line<'static>> {
    let h = name
        .bytes()
        .fold(5381u32, |h, b| h.wrapping_mul(33) ^ b as u32);
    let palette = [
        (198, 70, 70),
        (70, 150, 198),
        (90, 170, 90),
        (190, 140, 50),
        (150, 90, 190),
        (60, 160, 150),
        (200, 90, 140),
    ];
    let (r, g, b) = palette[(h as usize) % palette.len()];
    let col = Color::Rgb(r, g, b);
    let initials: String = name
        .split_whitespace()
        .filter_map(|w| w.chars().find(|c| c.is_alphanumeric()))
        .take(2)
        .collect::<String>()
        .to_uppercase();
    let initials = if initials.is_empty() {
        "?".to_string()
    } else {
        initials
    };
    let mut lines = Vec::new();
    for row in 0..rows {
        if row == 0 {
            lines.push(Line::styled("▄".repeat(cols), Style::new().fg(col)));
        } else if row == rows - 1 {
            lines.push(Line::styled("▀".repeat(cols), Style::new().fg(col)));
        } else if row == (rows - 1) / 2 {
            let w = initials.chars().count();
            let left = cols.saturating_sub(w) / 2;
            let right = cols.saturating_sub(w + left);
            lines.push(Line::styled(
                format!("{}{}{}", " ".repeat(left), initials, " ".repeat(right)),
                Style::new()
                    .bg(col)
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            ));
        } else {
            lines.push(Line::styled(" ".repeat(cols), Style::new().bg(col)));
        }
    }
    lines
}
