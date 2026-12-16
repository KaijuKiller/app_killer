// SPDX-License-Identifier: MIT OR Apache-2.0
//! Sharp icons in terminals with an image protocol (kitty, Ghostty, WezTerm, foot, iTerm2…).
//!
//! At startup app_killer asks the terminal which image protocol it speaks. When it has one,
//! icons in the grid and on app pages are drawn as real images; in every other terminal
//! they stay half-block pixel art.
use image::{DynamicImage, Rgba, RgbaImage};
use ratatui_image::picker::cap_parser::QueryStdioOptions;
use ratatui_image::picker::{Capability, Picker, ProtocolType};
use ratatui_image::protocol::StatefulProtocol;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

/// Icon sizes in pixels: SVGs are rendered at this size, bigger raster icons are scaled
/// down to it.
pub const PAGE_PX: u32 = 256;
pub const TILE_PX: u32 = 128;

/// Where an icon comes from.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    File(PathBuf),
    /// A Flathub icon, downloaded into the cache.
    Url(String),
}

/// An icon to load, at a size.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Want {
    pub src: Source,
    pub px: u32,
}

/// An RGB background colour.
type Rgb = (u8, u8, u8);

enum Load {
    Loading,
    Ready(Arc<RgbaImage>),
    Failed,
}

/// Icons loaded as full images, and what the terminal needs to draw them.
///
/// Images are loaded in a background thread (see `App::tick`): asking for one that isn't
/// ready queues it and returns `None`, and the caller draws pixel art meanwhile.
#[derive(Default)]
pub struct Images {
    loads: HashMap<Want, Load>,
    /// Drawable images, per icon and per background colour (Sixel has no transparency, so
    /// a selected tile needs its own copy).
    protos: HashMap<(Want, Option<Rgb>), StatefulProtocol>,
    /// Icons asked for that the loader hasn't picked up yet.
    pub queued: Vec<Want>,
}

impl Images {
    /// The drawable image for an icon, or `None` while it loads (or when it can't be).
    pub fn get(
        &mut self,
        p: &Picker,
        want: Want,
        bg: Option<(u8, u8, u8)>,
    ) -> Option<&mut StatefulProtocol> {
        let img = match self.loads.get(&want) {
            None => {
                self.loads.insert(want.clone(), Load::Loading);
                self.queued.push(want);
                return None;
            }
            Some(Load::Loading | Load::Failed) => return None,
            Some(Load::Ready(img)) => img.clone(),
        };
        let bg = (p.protocol_type() == ProtocolType::Sixel)
            .then_some(bg)
            .flatten();
        let key = (want, bg);
        if !self.protos.contains_key(&key) {
            let proto = protocol(p, (*img).clone(), bg);
            self.protos.insert(key.clone(), proto);
        }
        self.protos.get_mut(&key)
    }

    /// The loader's result for an icon.
    pub fn loaded(&mut self, want: Want, img: Option<RgbaImage>) {
        let l = match img {
            Some(i) => Load::Ready(Arc::new(i)),
            None => Load::Failed,
        };
        self.loads.insert(want, l);
    }

    /// Forget what was sent to the terminal (after another program had the screen), so
    /// images are sent again. Loaded images are kept.
    pub fn resend(&mut self) {
        self.protos.clear();
    }
}

/// Load an icon at `px` (runs in a background thread).
pub fn load(want: &Want) -> Option<RgbaImage> {
    let img = match &want.src {
        Source::File(p) => crate::icons::load_rgba(p, want.px)?,
        Source::Url(u) => {
            let bytes = std::fs::read(crate::flathub::download_cached(u)?).ok()?;
            image::load_from_memory(&bytes).ok()?.to_rgba8()
        }
    };
    let (w, h) = img.dimensions();
    if w <= want.px && h <= want.px {
        return Some(img);
    }
    let sc = want.px as f32 / w.max(h) as f32;
    let (nw, nh) = (
        ((w as f32 * sc).round() as u32).max(1),
        ((h as f32 * sc).round() as u32).max(1),
    );
    Some(image::imageops::resize(
        &img,
        nw,
        nh,
        image::imageops::FilterType::Lanczos3,
    ))
}

/// What `APP_KILLER_GRAPHICS` asks for.
#[derive(Debug, PartialEq, Eq)]
enum Wish {
    Auto,
    Off,
    Force(ProtocolType),
}

fn wish(v: Option<&str>) -> Wish {
    match v.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("off" | "0" | "no" | "blocks" | "halfblocks") => Wish::Off,
        Some("kitty") => Wish::Force(ProtocolType::Kitty),
        Some("sixel") => Wish::Force(ProtocolType::Sixel),
        Some("iterm2" | "iterm") => Wish::Force(ProtocolType::Iterm2),
        _ => Wish::Auto,
    }
}

/// Ask the terminal what it can draw. Must run before app_killer reads any input.
/// Returns `None` when the terminal has no image protocol (or it was turned off).
pub fn detect() -> Option<Picker> {
    let w = wish(std::env::var("APP_KILLER_GRAPHICS").ok().as_deref());
    if w == Wish::Off {
        return None;
    }
    let opts = QueryStdioOptions {
        timeout_ms: 1000,
        terminal_background_color_osc: true,
        ..QueryStdioOptions::default()
    };
    let mut p = Picker::from_query_stdio_with_options(opts).ok()?;
    if let Wish::Force(t) = w {
        p.set_protocol_type(t);
    }
    (p.protocol_type() != ProtocolType::Halfblocks).then_some(p)
}

/// A short name for the Options screen.
pub fn name(p: &Picker) -> &'static str {
    match p.protocol_type() {
        ProtocolType::Kitty => "kitty graphics",
        ProtocolType::Sixel => "Sixel",
        ProtocolType::Iterm2 => "iTerm2 images",
        ProtocolType::Halfblocks => "half-blocks",
    }
}

/// Turn an icon into something the terminal can draw. `bg` is the colour behind it, used
/// for Sixel, which has no partial transparency.
pub fn protocol(p: &Picker, img: RgbaImage, bg: Option<(u8, u8, u8)>) -> StatefulProtocol {
    let img = if p.protocol_type() == ProtocolType::Sixel {
        let bg = bg.or_else(|| {
            p.capabilities().iter().find_map(|c| match c {
                Capability::Background(r, g, b) => Some((*r, *g, *b)),
                _ => None,
            })
        });
        flatten(img, bg.unwrap_or((0, 0, 0)))
    } else {
        img
    };
    p.new_resize_protocol(DynamicImage::ImageRgba8(img))
}

/// A colour as RGB, when it's a fixed one: 24-bit, or a 256-colour palette entry from 16 up
/// (0–15 and the default colour depend on the terminal's own palette).
pub fn color_rgb(c: ratatui::style::Color) -> Option<(u8, u8, u8)> {
    use ratatui::style::Color;
    match c {
        Color::Rgb(r, g, b) => Some((r, g, b)),
        Color::Indexed(i @ 16..=231) => {
            let i = i - 16;
            let lvl = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            Some((lvl(i / 36), lvl(i / 6 % 6), lvl(i % 6)))
        }
        Color::Indexed(i @ 232..=255) => {
            let v = 8 + (i - 232) * 10;
            Some((v, v, v))
        }
        _ => None,
    }
}

/// Blend an image onto a solid colour.
fn flatten(mut img: RgbaImage, (r, g, b): (u8, u8, u8)) -> RgbaImage {
    for px in img.pixels_mut() {
        let Rgba([pr, pg, pb, a]) = *px;
        let a = a as u32;
        let mix = |c: u8, base: u8| ((c as u32 * a + base as u32 * (255 - a) + 127) / 255) as u8;
        *px = Rgba([mix(pr, r), mix(pg, g), mix(pb, b), 255]);
    }
    img
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_wishes() {
        assert_eq!(wish(None), Wish::Auto);
        assert_eq!(wish(Some("auto")), Wish::Auto);
        assert_eq!(wish(Some("OFF")), Wish::Off);
        assert_eq!(wish(Some("blocks")), Wish::Off);
        assert_eq!(wish(Some(" kitty ")), Wish::Force(ProtocolType::Kitty));
        assert_eq!(wish(Some("sixel")), Wish::Force(ProtocolType::Sixel));
        assert_eq!(wish(Some("iterm2")), Wish::Force(ProtocolType::Iterm2));
    }

    #[test]
    fn palette_colours() {
        use ratatui::style::Color;
        assert_eq!(color_rgb(Color::Rgb(1, 2, 3)), Some((1, 2, 3)));
        assert_eq!(color_rgb(Color::Indexed(16)), Some((0, 0, 0)));
        assert_eq!(color_rgb(Color::Indexed(52)), Some((95, 0, 0)));
        assert_eq!(color_rgb(Color::Indexed(231)), Some((255, 255, 255)));
        assert_eq!(color_rgb(Color::Indexed(232)), Some((8, 8, 8)));
        assert_eq!(color_rgb(Color::Indexed(1)), None);
        assert_eq!(color_rgb(Color::Reset), None);
    }

    #[test]
    fn images_load_once_then_draw() {
        let p = Picker::halfblocks();
        let mut im = Images::default();
        let w = |n: &str| Want {
            src: Source::File(n.into()),
            px: TILE_PX,
        };
        // First ask queues a load; asking again doesn't queue it twice.
        assert!(im.get(&p, w("a.png"), None).is_none());
        assert!(im.get(&p, w("a.png"), None).is_none());
        assert_eq!(im.queued, vec![w("a.png")]);
        // A failed load stays pixel art and isn't retried.
        im.loaded(w("a.png"), None);
        assert!(im.get(&p, w("a.png"), None).is_none());
        assert_eq!(im.queued.len(), 1);
        // A loaded one is drawable; resend() keeps the image.
        im.get(&p, w("b.png"), None);
        im.loaded(w("b.png"), Some(RgbaImage::new(4, 4)));
        assert!(im.get(&p, w("b.png"), None).is_some());
        im.resend();
        assert!(im.get(&p, w("b.png"), None).is_some());
    }

    #[test]
    fn flatten_blends_alpha() {
        let mut img = RgbaImage::new(2, 1);
        img.put_pixel(0, 0, Rgba([255, 255, 255, 0]));
        img.put_pixel(1, 0, Rgba([200, 100, 0, 255]));
        let out = flatten(img, (10, 20, 30));
        assert_eq!(out.get_pixel(0, 0).0, [10, 20, 30, 255]);
        assert_eq!(out.get_pixel(1, 0).0, [200, 100, 0, 255]);
    }
}
