// SPDX-License-Identifier: MIT OR Apache-2.0
//! All drawing code, in the "entropy" style shared with play_killer and chat_killer: one dark
//! top bar, a side menu, square tiles, section bars, a status row and a key-hint line.
//! Every clickable region is recorded in `app.hits`.
use crate::app::icon_source;
use crate::app::{
    App, Confirmed, GhForm, GhStatus, Hit, InstallSource, Modal, OptItem, Screen, CATS,
};
use crate::flathub::{Sort, CATEGORIES};
use crate::graphics::{color_rgb, Images, Want, PAGE_PX, TILE_PX};
use crate::icons::pixels_to_lines;
use crate::jobs::Status;
use crate::model::{AppEntry, Kind};
use crate::system::{self, PERMS};
use crate::theme::{self, th, Theme};
use ratatui::layout::{Alignment, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph, Wrap};
use ratatui::Frame;
use ratatui_image::picker::Picker;
use ratatui_image::protocol::StatefulProtocol;
use ratatui_image::{FilterType, Resize, StatefulImage};
use unicode_width::UnicodeWidthStr;

/// The sharp-icon drawer for this frame, when sharp icons are in use.
macro_rules! sharp {
    ($app:expr) => {
        if sharp_ok($app) {
            $app.gfx.as_ref().map(|picker| Sharp {
                picker,
                images: &mut $app.images,
                rects: &mut $app.gfx_rects,
            })
        } else {
            None
        }
    };
}

mod nix;

const BOLD: Modifier = Modifier::BOLD;
const TILE_MIN_W: u16 = 28;
const TILE_H: u16 = 6;
const SIDE_W: u16 = 28;

type Hits = Vec<(Rect, Hit)>;

// ------------------------------------------------------------------ small helpers

fn trunc(s: &str, w: usize) -> String {
    if s.width() <= w {
        return s.to_string();
    }
    if w == 0 {
        return String::new();
    }
    let mut out = String::new();
    for c in s.chars() {
        if out.width() + c.to_string().width() + 1 > w {
            break;
        }
        out.push(c);
    }
    out.push('…');
    out
}

fn human(n: u64) -> String {
    match n {
        0..=999 => n.to_string(),
        1000..=9_999 => format!("{:.1}k", n as f64 / 1e3),
        10_000..=999_999 => format!("{}k", n / 1000),
        _ => format!("{:.1}M", n as f64 / 1e6),
    }
}

fn st(fg: Color) -> Style {
    Style::new().fg(fg)
}

fn fill(f: &mut Frame, r: Rect, style: Style) {
    f.render_widget(Clear, r);
    f.render_widget(Block::new().style(style), r);
}

fn line_at(f: &mut Frame, x: u16, y: u16, w: u16, line: Line<'static>) {
    if w > 0 {
        f.render_widget(Paragraph::new(line), Rect::new(x, y, w, 1));
    }
}

fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width.saturating_sub(2));
    let h = h.min(area.height.saturating_sub(2));
    Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    )
}

/// A full-width section header: bold label on the dark tint, a note on the right.
fn section(f: &mut Frame, r: Rect, label: &str, right: &str) {
    let t = th();
    fill(f, r, Style::new().bg(t.dark).fg(t.white));
    let rw = right.width() as u16;
    line_at(
        f,
        r.x + 1,
        r.y,
        r.width.saturating_sub(rw + 3),
        Line::styled(
            label.to_uppercase(),
            Style::new().bg(t.dark).fg(t.white).add_modifier(BOLD),
        ),
    );
    if rw > 0 && rw + 2 < r.width {
        line_at(
            f,
            r.right() - rw - 1,
            r.y,
            rw,
            Line::styled(right.to_string(), Style::new().bg(t.dark).fg(t.dim)),
        );
    }
}

/// A section header as a line inside scrolling text.
fn section_line(label: &str, width: u16) -> Line<'static> {
    let t = th();
    Line::styled(
        format!(
            " {:<w$}",
            label.to_uppercase(),
            w = width.saturating_sub(1) as usize
        ),
        Style::new().bg(t.dark).fg(t.white).add_modifier(BOLD),
    )
}

/// A square-bordered panel.
fn panel<'a>(title: &str, border: Color) -> Block<'a> {
    let t = th();
    let mut b = Block::bordered()
        .border_type(BorderType::Plain)
        .border_style(st(border))
        .style(Style::new().bg(t.bg).fg(t.fg));
    if !title.is_empty() {
        b = b.title(Span::styled(
            format!(" {} ", title.to_uppercase()),
            Style::new().bg(t.dark).fg(t.white).add_modifier(BOLD),
        ));
    }
    b
}

/// A bordered rectangular button with its label centred (play_killer's style): the main
/// action is filled with the accent, the others are outlined with coloured text.
#[allow(clippy::too_many_arguments)]
fn button(
    f: &mut Frame,
    r: Rect,
    label: &str,
    style: Style,
    focused: bool,
    hits: &mut Hits,
    hit: Hit,
) {
    let t = th();
    let border = if focused {
        Style::new().fg(t.white).add_modifier(BOLD)
    } else {
        st(t.border)
    };
    let block = Block::bordered()
        .border_type(if focused {
            BorderType::Thick
        } else {
            BorderType::Plain
        })
        .border_style(border)
        .style(style);
    let inner = block.inner(r);
    f.render_widget(Clear, r);
    f.render_widget(block, r);
    if inner.height > 0 {
        let y = inner.y + (inner.height - 1) / 2;
        f.render_widget(
            Paragraph::new(Span::styled(
                trunc(label, inner.width as usize),
                style.add_modifier(BOLD),
            ))
            .alignment(Alignment::Center),
            Rect::new(inner.x, y, inner.width, 1),
        );
    }
    hits.push((r, hit));
}

/// The accent-filled main action.
fn primary_style() -> Style {
    let t = th();
    Style::new().bg(t.accent).fg(t.accent_fg)
}

/// An outlined secondary action.
fn outline_style(fg: Color) -> Style {
    Style::new().bg(th().bg).fg(fg)
}

fn checkbox(on: bool) -> Span<'static> {
    let t = th();
    if on {
        Span::styled("[x] ", st(t.accent).add_modifier(BOLD))
    } else {
        Span::styled("[ ] ", st(t.dim))
    }
}

/// `▶ ` before the selected row, two spaces otherwise.
fn marker(sel: bool) -> Span<'static> {
    if sel {
        Span::styled("▶ ", st(th().accent).add_modifier(BOLD))
    } else {
        Span::raw("  ")
    }
}

/// A selectable row: the dark tint behind the selected one.
fn row(f: &mut Frame, r: Rect, sel: bool, line: Line<'static>, hits: &mut Hits, hit: Option<Hit>) {
    let t = th();
    let mut p = Paragraph::new(line);
    if sel {
        p = p.style(Style::new().bg(t.select_bg));
    }
    f.render_widget(p, r);
    if let Some(h) = hit {
        hits.push((r, h));
    }
}

/// A text bar: `████████░░░░  45%`.
fn bar(width: usize, pct: u8, color: Color) -> Line<'static> {
    let t = th();
    let w = width.saturating_sub(6).max(4);
    let full = (w * pct as usize) / 100;
    Line::from(vec![
        Span::styled("█".repeat(full), st(color)),
        Span::styled("░".repeat(w - full), st(t.line)),
        Span::styled(format!(" {pct:>3}%"), st(t.dim)),
    ])
}

/// The coloured-text label of a package type.
fn kind_span(k: Kind) -> Span<'static> {
    Span::styled(k.title(), st(th().dim))
}

/// play_killer's no-colour mode: strip colours, mark filled areas with reverse video.
fn no_color_pass(buf: &mut ratatui::buffer::Buffer, t: &Theme) {
    for cell in buf.content.iter_mut() {
        let mut m = cell.modifier;
        if cell.bg != Color::Reset {
            m |= Modifier::REVERSED;
        }
        if cell.fg == t.accent || cell.fg == t.bright || cell.fg == t.white || cell.fg == t.ok {
            m |= Modifier::BOLD;
        }
        if cell.fg == t.line {
            m |= Modifier::DIM;
        }
        cell.modifier = m;
        cell.fg = Color::Reset;
        cell.bg = Color::Reset;
    }
}

// ------------------------------------------------------------------ frame

pub fn draw(f: &mut Frame, app: &mut App) {
    theme::set(&app.cfg.theme);
    let t = th();
    let mut hits: Hits = Vec::new();
    let area = f.area();
    f.render_widget(Block::new().style(Style::new().bg(t.bg).fg(t.fg)), area);
    if area.height < 8 || area.width < 40 {
        f.render_widget(
            Paragraph::new("app_killer needs a terminal of at least 40×8.")
                .wrap(Wrap { trim: true }),
            area,
        );
        return;
    }
    match app.screen {
        Screen::Main => draw_main(f, area, app, &mut hits),
        Screen::Detail => draw_detail(f, area, app, &mut hits),
        Screen::HubDetail => draw_hub_detail(f, area, app, &mut hits),
        Screen::Options => draw_options(f, area, app, &mut hits),
        Screen::Flathub => draw_flathub(f, area, app, &mut hits),
        Screen::Downloads => draw_downloads(f, area, app, &mut hits),
        Screen::JobLog(id) => draw_joblog(f, area, app, id, &mut hits),
        Screen::Updates => draw_updates(f, area, app, &mut hits),
        Screen::Nix => nix::draw_nix(f, area, app, &mut hits),
    }
    if !matches!(app.modal, Modal::None) {
        hits.clear();
        draw_modal(f, area, app, &mut hits);
    }
    if t.name == "no-color" {
        no_color_pass(f.buffer_mut(), &t);
    }
    app.hits = hits;
}

/// The rows every screen shares: top bar, body, status row, hint line.
fn frame_rows(area: Rect) -> (Rect, Rect, Rect, Rect) {
    let top = Rect::new(area.x, area.y, area.width, 1);
    let body = Rect::new(
        area.x,
        area.y + 1,
        area.width,
        area.height.saturating_sub(3),
    );
    let status = Rect::new(area.x, area.bottom() - 2, area.width, 1);
    let hints = Rect::new(area.x, area.bottom() - 1, area.width, 1);
    (top, body, status, hints)
}

/// The top bar: the app badge, where you are, then the actions and the red Options button.
fn top_bar(
    f: &mut Frame,
    r: Rect,
    app: &App,
    crumbs: &[(&str, Option<Hit>)],
    info: &str,
    active: Option<Hit>,
    hits: &mut Hits,
) {
    let t = th();
    fill(f, r, Style::new().bg(t.dark).fg(t.fg));
    let mut x = r.x;
    let badge = " app_killer ";
    line_at(
        f,
        x,
        r.y,
        badge.len() as u16,
        Line::styled(
            badge,
            Style::new().bg(t.accent).fg(t.accent_fg).add_modifier(BOLD),
        ),
    );
    x += badge.len() as u16;
    for (c, hit) in crumbs {
        let label = format!(" {c} ");
        let w = label.width() as u16;
        let bg = if c.starts_with('◂') { t.mid } else { t.dark };
        line_at(
            f,
            x,
            r.y,
            w,
            Line::styled(label, Style::new().bg(bg).fg(t.white).add_modifier(BOLD)),
        );
        if let Some(h) = hit {
            hits.push((Rect::new(x, r.y, w, 1), *h));
        }
        x += w;
    }
    line_at(
        f,
        x,
        r.y,
        1,
        Line::styled("│", Style::new().bg(t.dark).fg(t.accent)),
    );
    x += 1;
    let info_x = x;

    // actions, full labels if they fit, else short ones
    let btns = app.top_buttons();
    let label = |b: &Hit, short: bool| -> (String, String) {
        match b {
            Hit::TopNix => ("❄".into(), if short { "".into() } else { "NixOS".into() }),
            Hit::MainSearch | Hit::HubSearch | Hit::NixSearch => {
                ("/".into(), if short { "".into() } else { "Search".into() })
            }
            Hit::TopFlathub => ("⬇".into(), if short { "".into() } else { "Flathub".into() }),
            Hit::TopDownloads => {
                let n = app.jobs.running();
                let l = if short {
                    String::new()
                } else {
                    "Downloads".into()
                };
                (
                    "⇩".into(),
                    if n > 0 {
                        format!("{l} {n}").trim().to_string()
                    } else {
                        l
                    },
                )
            }
            Hit::TopUpdates => {
                let n = app.upd.items.len();
                let l = if short {
                    String::new()
                } else {
                    "Updates".into()
                };
                let c = if app.upd.checking && app.upd.checked_at.is_none() {
                    "…".to_string()
                } else if n > 0 {
                    n.to_string()
                } else {
                    String::new()
                };
                ("⬆".into(), format!("{l} {c}").trim().to_string())
            }
            _ => ("⚙".into(), if short { "".into() } else { "Options".into() }),
        }
    };
    let width = |short: bool| -> u16 {
        btns.iter()
            .map(|b| {
                let (k, l) = label(b, short);
                (k.width() + l.width() + if l.is_empty() { 2 } else { 3 }) as u16 + 1
            })
            .sum()
    };
    let room = r.right().saturating_sub(info_x + 10);
    let short = width(false) > room;
    let mut ax = r.right().saturating_sub(width(short));
    let info_w = ax.saturating_sub(info_x + 1);
    line_at(
        f,
        info_x,
        r.y,
        info_w,
        Line::styled(
            format!(" {}", trunc(info, info_w.saturating_sub(1) as usize)),
            Style::new().bg(t.dark).fg(t.dim),
        ),
    );
    for (i, b) in btns.iter().enumerate() {
        let (k, l) = label(b, short);
        let text = if l.is_empty() {
            format!(" {k} ")
        } else {
            format!(" {k} {l} ")
        };
        let w = text.width() as u16;
        let focused = app.top_focus == Some(i);
        let on = active == Some(*b);
        let mut style = if *b == Hit::TopOptions {
            Style::new()
                .bg(theme::options_red())
                .fg(t.accent_fg)
                .add_modifier(BOLD)
        } else if on {
            Style::new().bg(t.dark).fg(t.bright).add_modifier(BOLD)
        } else {
            Style::new().bg(t.dark).fg(t.white)
        };
        if focused {
            style = style.add_modifier(Modifier::REVERSED);
        }
        line_at(f, ax, r.y, w, Line::styled(text, style));
        hits.push((Rect::new(ax, r.y, w, 1), *b));
        ax += w + 1;
    }
}

/// `[9 apps] [All apps 2/9]`, with any message on the right.
fn status_row(f: &mut Frame, r: Rect, app: &App, parts: &[(String, Option<String>)]) {
    let t = th();
    fill(f, r, Style::new().bg(t.dark).fg(t.fg));
    let mut spans = vec![Span::raw(" ")];
    for (label, extra) in parts {
        spans.push(Span::styled("[", st(t.accent)));
        spans.push(Span::styled(label.clone(), st(t.white).add_modifier(BOLD)));
        if let Some(e) = extra {
            spans.push(Span::styled(format!(" {e}"), st(t.dim)));
        }
        spans.push(Span::styled("] ", st(t.accent)));
    }
    let used: usize = spans.iter().map(|s| s.content.width()).sum();
    f.render_widget(
        Paragraph::new(Line::from(spans)).style(Style::new().bg(t.dark)),
        r,
    );
    if let Some((msg, _)) = &app.toast {
        let room = (r.width as usize).saturating_sub(used + 2);
        let text = format!("● {}", trunc(msg, room.saturating_sub(3)));
        let w = text.width() as u16;
        if room > 8 {
            line_at(
                f,
                r.right() - w - 1,
                r.y,
                w,
                Line::styled(
                    text,
                    Style::new().bg(t.dark).fg(t.bright).add_modifier(BOLD),
                ),
            );
        }
    }
}

/// `[library] ←↑↓→ Move · Enter Open · …`
fn hint_row(f: &mut Frame, r: Rect, mode: &str, hints: &[(&str, &str)]) {
    let t = th();
    let mut spans = vec![Span::styled(format!("[{mode}]"), st(t.accent))];
    for (i, (k, l)) in hints.iter().enumerate() {
        spans.push(Span::styled(if i == 0 { " " } else { " · " }, st(t.line)));
        spans.push(Span::styled(k.to_string(), st(t.white).add_modifier(BOLD)));
        spans.push(Span::styled(format!(" {l}"), st(t.dim)));
    }
    f.render_widget(Paragraph::new(Line::from(spans)), r);
}

// ------------------------------------------------------------------ tiles

fn placeholder(name: &str, bg: Color) -> Vec<Line<'static>> {
    let t = th();
    let init: String = name
        .split_whitespace()
        .filter_map(|w| w.chars().find(|c| c.is_alphanumeric()))
        .take(2)
        .collect::<String>()
        .to_uppercase();
    let init = match init.chars().count() {
        0 => "??".to_string(),
        1 => format!(
            "{init}{}",
            name.chars()
                .filter(|c| c.is_alphanumeric())
                .nth(1)
                .unwrap_or(' ')
                .to_ascii_uppercase()
        ),
        _ => init,
    };
    let frame = Style::new().bg(bg).fg(t.mid);
    vec![
        Line::styled("+------+", frame),
        Line::styled("|      |", frame),
        Line::from(vec![
            Span::styled("|  ", frame),
            Span::styled(init, Style::new().bg(bg).fg(t.bright).add_modifier(BOLD)),
            Span::styled("  |", frame),
        ]),
        Line::styled("+------+", frame),
    ]
}

/// The second line of a tile: package type and where it came from.
fn tile_kind(e: &AppEntry) -> Line<'static> {
    let t = th();
    if e.kind == Kind::Nixpkgs {
        let mut v = vec![match e.hub.state {
            Some(s) => Span::styled(
                if s == "for everyone" {
                    "✔ Everyone"
                } else {
                    "✔ Just you"
                },
                st(t.ok),
            ),
            None => Span::styled(e.id.clone(), st(Kind::Nixpkgs.color())),
        }];
        if !e.hub.version.is_empty() {
            v.push(Span::styled(format!(" · {}", e.hub.version), st(t.dim)));
        }
        if e.hub.unfree {
            v.push(Span::styled(" · unfree", st(t.bright)));
        }
        return Line::from(v);
    }
    if e.kind == Kind::Flathub {
        let mut v = vec![if e.hub.installed {
            Span::styled("Installed", st(t.ok))
        } else {
            Span::styled("Flathub", st(t.dim))
        }];
        v.push(Span::styled(
            format!(" · ⬇ {}", human(e.hub.downloads)),
            st(t.dim),
        ));
        if e.hub.rating > 0.0 {
            v.push(Span::styled(
                format!(" · ★ {}", human(e.hub.rating as u64)),
                st(t.dim),
            ));
        }
        return Line::from(v);
    }
    let mut v = vec![kind_span(e.kind)];
    if let Some(s) = &e.flatpak_scope {
        v.push(Span::styled(format!(" · {s}"), st(t.dim)));
    }
    if e.github.is_some() && e.kind != Kind::GitHub {
        v.push(Span::styled(" · GitHub", st(t.dim)));
    }
    Line::from(v)
}

fn wrap2(s: &str, w: usize) -> (String, String) {
    let mut a = String::new();
    let mut rest = String::new();
    for word in s.split_whitespace() {
        if rest.is_empty() && a.width() + word.width() + usize::from(!a.is_empty()) <= w {
            if !a.is_empty() {
                a.push(' ');
            }
            a.push_str(word);
        } else {
            if !rest.is_empty() {
                rest.push(' ');
            }
            rest.push_str(word);
        }
    }
    if a.is_empty() {
        return (trunc(s, w), String::new());
    }
    (a, trunc(&rest, w))
}

fn draw_tile(f: &mut Frame, r: Rect, e: &AppEntry, selected: bool, sharp: &mut Option<Sharp>) {
    let t = th();
    let bg = if selected { t.select_bg } else { t.bg };
    let block = Block::bordered()
        .border_type(if selected {
            BorderType::Thick
        } else {
            BorderType::Plain
        })
        .border_style(if selected {
            st(t.bright).add_modifier(BOLD)
        } else {
            st(t.border)
        })
        .style(Style::new().bg(bg));
    let inner = block.inner(r);
    f.render_widget(block, r);
    if inner.width < 12 || inner.height < 4 {
        return;
    }
    let icon_r = Rect::new(inner.x + 1, inner.y, 8, 4);
    // Apps without a usable icon keep their initials tile.
    let sharp_drawn = e.icon.is_some()
        && sharp
            .as_mut()
            .is_some_and(|sh| sh.draw(f, icon_r, e, TILE_PX, bg));
    if !sharp_drawn {
        let icon = match &e.icon {
            Some(px) => pixels_to_lines(px),
            None => placeholder(&e.name, bg),
        };
        f.render_widget(Paragraph::new(icon), icon_r);
    }
    let tw = inner.width.saturating_sub(11) as usize;
    let (a, b) = wrap2(&e.summary, tw);
    let lines = vec![
        Line::styled(trunc(&e.name, tw), st(t.white).add_modifier(BOLD)),
        tile_kind(e),
        Line::styled(a, st(t.dim)),
        Line::styled(b, st(t.dim)),
    ];
    f.render_widget(
        Paragraph::new(lines).style(Style::new().bg(bg)),
        Rect::new(inner.x + 10, inner.y, tw as u16, 4),
    );
}

/// A grid of tiles; returns the number of columns.
#[allow(clippy::too_many_arguments)]
fn draw_grid(
    f: &mut Frame,
    area: Rect,
    items: &[&AppEntry],
    sel: usize,
    scroll: &mut usize,
    hits: &mut Hits,
    mk: fn(usize) -> Hit,
    focused: bool,
    mut sharp: Option<Sharp>,
) -> usize {
    let t = th();
    let usable = area.width.saturating_sub(1);
    let cols = (usable / TILE_MIN_W).max(1) as usize;
    if items.is_empty() || area.height < TILE_H {
        return cols;
    }
    let tile_w = usable / cols as u16;
    let vis_rows = (area.height / TILE_H).max(1) as usize;
    let sel_row = sel / cols;
    if sel_row < *scroll {
        *scroll = sel_row;
    }
    if sel_row >= *scroll + vis_rows {
        *scroll = sel_row + 1 - vis_rows;
    }
    let total_rows = items.len().div_ceil(cols);
    *scroll = (*scroll).min(total_rows.saturating_sub(vis_rows));
    for (i, e) in items
        .iter()
        .enumerate()
        .skip(*scroll * cols)
        .take(vis_rows * cols)
    {
        let row = (i / cols - *scroll) as u16;
        let col = (i % cols) as u16;
        let r = Rect::new(
            area.x + col * tile_w,
            area.y + row * TILE_H,
            tile_w.saturating_sub(1),
            TILE_H,
        );
        draw_tile(f, r, e, focused && i == sel, &mut sharp);
        hits.push((r, mk(i)));
    }
    if total_rows > vis_rows {
        let h = area.height as usize;
        let pos = (*scroll * h) / total_rows;
        let len = ((vis_rows * h) / total_rows).max(1);
        for y in 0..h {
            let on = y >= pos && y < pos + len;
            line_at(
                f,
                area.right() - 1,
                area.y + y as u16,
                1,
                Line::styled(
                    if on { "┃" } else { "│" },
                    st(if on { t.accent } else { t.line }),
                ),
            );
        }
    }
    cols
}

// ------------------------------------------------------------------ main screen

fn side_menu(f: &mut Frame, r: Rect, app: &App, hits: &mut Hits) {
    let t = th();
    // search field
    let sr = Rect::new(r.x, r.y, r.width, 3);
    let block = Block::bordered()
        .border_type(if app.searching {
            BorderType::Thick
        } else {
            BorderType::Plain
        })
        .border_style(st(if app.searching { t.bright } else { t.border }));
    let inner = block.inner(sr);
    f.render_widget(block, sr);
    let w = inner.width.saturating_sub(3) as usize;
    let field = if app.searching {
        let chars: Vec<char> = app.filter.chars().collect();
        let skip = chars.len().saturating_sub(w.saturating_sub(1));
        Span::styled(
            format!("{}▏", chars[skip..].iter().collect::<String>()),
            st(t.white).add_modifier(BOLD),
        )
    } else if app.filter.is_empty() {
        Span::styled("Search apps…", st(t.dim))
    } else {
        Span::styled(trunc(&app.filter, w), st(t.white).add_modifier(BOLD))
    };
    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("/ ", st(t.bright).add_modifier(BOLD)),
            field,
        ])),
        Rect::new(inner.x + 1, inner.y, inner.width.saturating_sub(1), 1),
    );
    hits.push((sr, Hit::MainSearch));

    let mut y = r.y + 3;
    let item = |f: &mut Frame, hits: &mut Hits, y: u16, i: usize| {
        let sel = app.kind_tab == i;
        let rr = Rect::new(r.x, y, r.width, 1);
        let count = app.cat_count(i).to_string();
        // under the GITHUB heading, "GitHub" would read twice
        let label = if i == 5 { "Installed" } else { CATS[i] };
        let name = if sel {
            format!("▸ {}", label.to_uppercase())
        } else {
            format!("  {label}")
        };
        let name_w = (r.width as usize).saturating_sub(count.len() + 3);
        let line = Line::from(vec![
            Span::raw(" "),
            Span::styled(
                format!("{:<w$}", trunc(&name, name_w), w = name_w),
                if sel {
                    st(t.bright).add_modifier(BOLD)
                } else {
                    st(t.fg)
                },
            ),
            Span::styled(count, st(t.dim)),
        ]);
        row(f, rr, sel, line, hits, Some(Hit::KindTab(i)));
    };
    section(f, Rect::new(r.x, y, r.width, 1), "Library", "");
    y += 1;
    for i in 0..5 {
        if y >= r.bottom() {
            return;
        }
        item(f, hits, y, i);
        y += 1;
    }
    y += 1;
    if y >= r.bottom() {
        return;
    }
    section(
        f,
        Rect::new(r.x, y, r.width, 1),
        "GitHub",
        if app.cfg.github_enabled { "" } else { "off" },
    );
    y += 1;
    if app.cfg.github_enabled {
        if y < r.bottom() {
            item(f, hits, y, 5);
            y += 1;
        }
        if y < r.bottom() {
            let rr = Rect::new(r.x, y, r.width, 1);
            row(
                f,
                rr,
                false,
                Line::styled("   + Add from GitHub…", st(t.bright).add_modifier(BOLD)),
                hits,
                Some(Hit::AddGitHub),
            );
            y += 1;
        }
        if y < r.bottom() {
            let n = app.cfg.github_repos.len();
            line_at(
                f,
                r.x,
                y,
                r.width,
                Line::styled(
                    format!("   {n} repo{} tracked", if n == 1 { "" } else { "s" }),
                    st(t.dim),
                ),
            );
        }
    } else if y < r.bottom() {
        line_at(
            f,
            r.x,
            y,
            r.width,
            Line::styled("   Turn on in Options (o)", st(t.dim)),
        );
    }
}

fn draw_main(f: &mut Frame, area: Rect, app: &mut App, hits: &mut Hits) {
    let t = th();
    let (top, body, status, hints) = frame_rows(area);
    let filtered = app.filtered();
    // Narrow terminals hide the side menu so the grid keeps two columns; the search
    // field then lives in the top bar.
    let side = app.cfg.side_menu && body.width >= 96;
    let info = if !side && (app.searching || !app.filter.is_empty()) {
        format!(
            "/ {}{}  ({} match)",
            app.filter,
            if app.searching { "▏" } else { "" },
            filtered.len()
        )
    } else if app.scanning {
        "scanning installed software…".to_string()
    } else if !app.filter.is_empty() {
        format!(
            "{} of {} apps match",
            filtered.len(),
            app.cat_count(app.kind_tab)
        )
    } else {
        format!("{} apps · drop a .flatpak to install", app.apps.len())
    };
    top_bar(
        f,
        top,
        app,
        &[(CATS[app.kind_tab], None)],
        &info,
        None,
        hits,
    );

    let main = if side {
        let sr = Rect::new(body.x, body.y, SIDE_W, body.height);
        side_menu(f, sr, app, hits);
        for y in body.y..body.bottom() {
            line_at(f, body.x + SIDE_W, y, 1, Line::styled("│", st(t.mid)));
        }
        Rect::new(
            body.x + SIDE_W + 1,
            body.y,
            body.width - SIDE_W - 1,
            body.height,
        )
    } else {
        body
    };
    section(
        f,
        Rect::new(main.x, main.y, main.width, 1),
        CATS[app.kind_tab],
        &filtered.len().to_string(),
    );
    let grid = Rect::new(
        main.x + 1,
        main.y + 2,
        main.width.saturating_sub(1),
        main.height.saturating_sub(2),
    );
    let items: Vec<&AppEntry> = filtered.iter().map(|&i| &app.apps[i]).collect();
    if items.is_empty() {
        let msg = if app.scanning {
            "Scanning…"
        } else if !app.filter.is_empty() {
            "No apps match your search. Esc clears it."
        } else {
            "No apps here."
        };
        f.render_widget(
            Paragraph::new(msg)
                .style(st(t.dim))
                .alignment(Alignment::Center),
            centered(grid, 50, 1),
        );
    }
    app.sel = app.sel.min(items.len().saturating_sub(1));
    let sh = sharp!(app);
    app.cols = draw_grid(
        f,
        grid,
        &items,
        app.sel,
        &mut app.scroll,
        hits,
        Hit::Card,
        app.top_focus.is_none(),
        sh,
    );

    status_row(
        f,
        status,
        app,
        &[
            (format!("{} apps", app.apps.len()), None),
            (
                CATS[app.kind_tab].to_string(),
                Some(if items.is_empty() {
                    "0/0".into()
                } else {
                    format!("{}/{}", app.sel + 1, items.len())
                }),
            ),
        ],
    );
    let mut h = vec![
        ("←↑↓→", "Move"),
        ("Enter", "Open"),
        ("/", "Search"),
        ("[ ]", "Category"),
        ("F3", "Side menu"),
    ];
    if app.cfg.github_enabled {
        h.push(("a", "Add from GitHub"));
    }
    h.extend([
        ("i", "Install file"),
        ("u", "Updates"),
        ("d", "Downloads"),
        ("o", "Options"),
        ("q", "Quit"),
    ]);
    hint_row(f, hints, "library", &h);
}

// ------------------------------------------------------------------ app pages

fn kv(k: &str, v: impl Into<String>) -> Line<'static> {
    let t = th();
    Line::from(vec![
        Span::styled(format!("{k:<11}"), st(t.dim)),
        Span::styled(v.into(), st(t.fg)),
    ])
}

/// The grey "Installing… 35%" button that replaces Launch while a job runs.
fn busy_label(app: &App, id: &str) -> Option<String> {
    let j = app.jobs.active_for(id)?;
    let p = j.progress().map(|p| format!(" {p}%")).unwrap_or_default();
    let verb = match j.verb {
        "Install" => "INSTALLING",
        "Update" => "UPDATING",
        _ => "UNINSTALLING",
    };
    Some(format!("⟳  {verb}{p}"))
}

/// The page frame for an app: header with the big icon, a row of buttons, then text that
/// scrolls. Returns the rectangle for the scrolling text.
#[allow(clippy::too_many_arguments)]
fn app_page(
    f: &mut Frame,
    body: Rect,
    icon: Vec<Line<'static>>,
    head: Vec<Line<'static>>,
    buttons: &[(String, Style, u16, Hit)],
    focus: usize,
    hits: &mut Hits,
) -> (Rect, Rect) {
    let t = th();
    let w = body.width.min(120).saturating_sub(4);
    let px = body.x + (body.width - w) / 2;
    let pr = Rect::new(px, body.y + 1, w, body.height.saturating_sub(1));
    let block = panel("", t.border);
    let inner = block.inner(pr);
    f.render_widget(block, pr);
    let icon_r = Rect::new(inner.x + 2, inner.y + 1, 16, 8.min(inner.height));
    f.render_widget(Paragraph::new(icon), icon_r);
    f.render_widget(
        Paragraph::new(head).wrap(Wrap { trim: false }),
        Rect::new(
            inner.x + 21,
            inner.y + 1,
            inner.width.saturating_sub(23),
            8.min(inner.height.saturating_sub(1)),
        ),
    );
    let by = inner.y + 10;
    let mut x = inner.x + 2;
    if by + 3 <= inner.bottom() {
        for (i, (label, style, bw, hit)) in buttons.iter().enumerate() {
            if x + bw > inner.right() {
                break;
            }
            button(
                f,
                Rect::new(x, by, *bw, 3),
                label,
                *style,
                i == focus,
                hits,
                *hit,
            );
            x += bw + 2;
        }
    }
    let text_r = Rect::new(
        inner.x + 1,
        by + 4,
        inner.width.saturating_sub(2),
        inner.bottom().saturating_sub(by + 4),
    );
    (text_r, icon_r)
}

/// Draw an icon as a real image, centred in `r`. Returns where it went.
fn draw_sharp(f: &mut Frame, r: Rect, p: &mut StatefulProtocol) -> Option<Rect> {
    if r.width == 0 || r.height == 0 {
        return None;
    }
    let resize = Resize::Scale(Some(FilterType::CatmullRom));
    let sz = p.size_for(resize.clone(), r.as_size());
    let (w, h) = (sz.width.min(r.width), sz.height.min(r.height));
    let at = Rect::new(r.x + (r.width - w) / 2, r.y + (r.height - h) / 2, w, h);
    f.render_stateful_widget(StatefulImage::default().resize(resize), at, p);
    Some(at)
}

/// Sharp icons are drawn only with no dialog on top (Sixel images don't mix with text).
fn sharp_ok(app: &App) -> bool {
    app.gfx.is_some()
        && app.cfg.sharp_icons
        && matches!(app.modal, Modal::None)
        && th().name != "no-color"
}

/// What drawing sharp icons needs: the terminal's image protocol, the image cache, and the
/// list of where images went this frame.
struct Sharp<'a> {
    picker: &'a Picker,
    images: &'a mut Images,
    rects: &'a mut Vec<Rect>,
}

impl Sharp<'_> {
    /// Draw an app's icon as an image in `r`, on background `bg`. Returns false when there's
    /// no image (yet), and the caller draws pixel art instead.
    fn draw(&mut self, f: &mut Frame, r: Rect, e: &AppEntry, px: u32, bg: Color) -> bool {
        let Some(src) = icon_source(e) else {
            return false;
        };
        let want = Want { src, px };
        let Some(p) = self.images.get(self.picker, want, color_rgb(bg)) else {
            return false;
        };
        if let Some(at) = draw_sharp(f, r, p) {
            self.rects.push(at);
        }
        true
    }
}

/// Draw the big icon of an app page as an image, if it's ready. Returns whether it was.
fn page_icon(f: &mut Frame, app: &mut App, r: Rect, e: &AppEntry, bg: Color) -> bool {
    match sharp!(app) {
        Some(mut sh) => sh.draw(f, r, e, PAGE_PX, bg),
        None => false,
    }
}

/// Whether an app page's icon can be drawn as an image right now (and start loading it
/// if not).
fn page_icon_ready(app: &mut App, e: &AppEntry) -> bool {
    let Some(src) = icon_source(e) else {
        return false;
    };
    match sharp!(app) {
        Some(sh) => sh
            .images
            .get(sh.picker, Want { src, px: PAGE_PX }, color_rgb(th().bg))
            .is_some(),
        None => false,
    }
}

fn scroll_text(f: &mut Frame, r: Rect, lines: Vec<Line<'static>>, scroll: &mut u16) {
    if r.height == 0 {
        return;
    }
    let p = Paragraph::new(lines).wrap(Wrap { trim: false });
    let total = p.line_count(r.width) as u16;
    *scroll = (*scroll).min(total.saturating_sub(r.height));
    f.render_widget(p.scroll((*scroll, 0)), r);
}

fn draw_detail(f: &mut Frame, area: Rect, app: &mut App, hits: &mut Hits) {
    let t = th();
    let (top, body, status, hints) = frame_rows(area);
    let Some(entry) = app.detail.as_ref().map(|d| d.entry.clone()) else {
        return;
    };
    let sharp = page_icon_ready(app, &entry);
    let Some(d) = app.detail.as_ref() else { return };
    let e = &d.entry;
    top_bar(
        f,
        top,
        app,
        &[("◂ Back", Some(Hit::Back)), ("App", None)],
        &e.name,
        None,
        hits,
    );
    let icon = match &d.big {
        _ if sharp => Vec::new(),
        Some(px) => pixels_to_lines(px),
        None => placeholder(&e.name, t.bg)
            .into_iter()
            .map(|l| l.centered())
            .collect(),
    };
    let mut meta = vec![Span::styled(
        match &e.nix {
            Some(n) => crate::nixos::origin_label(&n.origin),
            None => e.kind.title(),
        },
        st(t.dim),
    )];
    if let Some(s) = &e.flatpak_scope {
        meta.push(Span::styled(format!(" · {s}"), st(t.dim)));
    }
    meta.push(Span::styled(" · ", st(t.dim)));
    meta.push(Span::styled(
        e.github
            .clone()
            .map(|r| format!("github.com/{r}"))
            .unwrap_or(e.id.clone()),
        st(t.fg),
    ));
    let mut head = vec![
        Line::styled(e.name.clone(), st(t.bright).add_modifier(BOLD)),
        Line::from(meta),
        Line::raw(""),
        Line::styled(e.summary.clone(), st(t.fg)),
        Line::raw(""),
    ];
    if let Some(u) = app.upd.for_app(e) {
        let from = if u.current.is_empty() {
            String::new()
        } else {
            format!("{} → ", u.current)
        };
        head.push(Line::from(vec![
            Span::styled(format!("{:<11}", "Update"), st(t.dim)),
            Span::styled(
                format!("{from}{} available", u.new),
                st(t.ok).add_modifier(BOLD),
            ),
            Span::styled("  u opens Updates", st(t.dim)),
        ]));
    }
    if let Some(n) = &e.nix {
        head.push(kv("Package", n.store_name.clone()));
    }
    if let Some(p) = &e.appimage_path {
        head.push(kv("File", p.display().to_string()));
    } else if !e.exec.is_empty() {
        head.push(kv("Command", e.exec.clone()));
    }
    let job_id = e.github.clone().unwrap_or(e.id.clone());
    let (plabel, pstyle) = match busy_label(app, &job_id) {
        Some(l) => (l, Style::new().bg(t.line).fg(t.white)),
        None => ("▶  LAUNCH".to_string(), primary_style()),
    };
    let pw = (plabel.width() as u16 + 8).max(22);
    let buttons = [
        (plabel, pstyle, pw, Hit::BtnPrimary),
        ("✕".to_string(), outline_style(t.fg), 7, Hit::BtnClose),
        (
            "✖  Uninstall".to_string(),
            outline_style(t.danger),
            18,
            Hit::BtnUninstall,
        ),
    ];
    let (text_r, icon_r) = app_page(f, body, icon, head, &buttons, d.btn, hits);

    let w = text_r.width;
    let mut text = vec![section_line("Description", w)];
    text.extend(
        d.desc
            .lines()
            .map(|l| Line::styled(l.to_string(), st(t.fg))),
    );
    if let Some(perms) = &d.perms {
        text.push(Line::raw(""));
        text.push(section_line("Permissions", w));
        match perms {
            Ok(p) => {
                for (i, (label, _)) in PERMS.iter().enumerate() {
                    text.push(Line::from(vec![
                        checkbox(p[i]),
                        Span::styled(label.to_string(), st(if p[i] { t.white } else { t.dim })),
                    ]));
                }
                text.push(Line::styled("p changes these", st(t.dim)));
            }
            Err(err) => text.push(Line::styled(
                format!("Couldn't read permissions: {err}"),
                st(t.danger),
            )),
        }
    }
    text.push(Line::raw(""));
    text.push(section_line("Manual page", w));
    match &d.man {
        Some(m) => text.extend(m.lines().map(|l| Line::styled(l.to_string(), st(t.fg)))),
        None => text.push(Line::styled(
            "No man page available for this application.",
            st(t.dim),
        )),
    }
    let mut scroll = d.scroll;
    scroll_text(f, text_r, text, &mut scroll);
    if let Some(d) = app.detail.as_mut() {
        d.scroll = scroll;
    }
    if sharp {
        page_icon(f, app, icon_r, &entry, t.bg);
    }
    status_row(
        f,
        status,
        app,
        &[
            (format!("{} apps", app.apps.len()), None),
            (
                app.detail
                    .as_ref()
                    .map(|d| d.entry.name.clone())
                    .unwrap_or_default(),
                None,
            ),
        ],
    );
    hint_row(
        f,
        hints,
        "app",
        &[
            ("←→", "Button"),
            ("Enter", "Press"),
            ("↑↓", "Scroll"),
            ("p", "Permissions"),
            ("u", "Updates"),
            ("Esc", "Back"),
        ],
    );
}

fn draw_hub_detail(f: &mut Frame, area: Rect, app: &mut App, hits: &mut Hits) {
    let t = th();
    let (top, body, status, hints) = frame_rows(area);
    let hub_buttons = app.hub_buttons();
    let Some(entry) = app.hub_detail.as_ref().map(|d| d.entry.clone()) else {
        return;
    };
    let sharp = page_icon_ready(app, &entry);
    let Some(d) = app.hub_detail.as_ref() else {
        return;
    };
    let e = &d.entry;
    let installed = app.local_by_id(&e.id).is_some();
    top_bar(
        f,
        top,
        app,
        &[("◂ Back", Some(Hit::Back)), ("Flathub", None)],
        &e.name,
        Some(Hit::TopFlathub),
        hits,
    );
    let icon = match (&d.big, &e.icon) {
        _ if sharp => Vec::new(),
        (Some(px), _) => pixels_to_lines(px),
        (None, _) => placeholder(&e.name, t.bg),
    };
    let mut head = vec![
        Line::styled(e.name.clone(), st(t.bright).add_modifier(BOLD)),
        Line::from(vec![
            if installed {
                Span::styled("Installed", st(t.ok))
            } else {
                Span::styled("Flathub", st(t.dim))
            },
            Span::styled(format!(" · {}", e.id), st(t.dim)),
        ]),
        Line::raw(""),
        Line::styled(e.summary.clone(), st(t.fg)),
        Line::raw(""),
        kv("Installs", format!("{} last month", human(e.hub.downloads))),
    ];
    if let Some(Ok(info)) = &d.info {
        for (k, v) in [
            ("Developer", &info.developer),
            ("Version", &info.version),
            ("License", &info.license),
        ] {
            if !v.is_empty() {
                head.push(kv(k, v.clone()));
            }
        }
    }
    let (plabel, pstyle) = match busy_label(app, &e.id) {
        Some(l) => (l, Style::new().bg(t.line).fg(t.white)),
        None if installed => ("▶  LAUNCH".into(), primary_style()),
        None => ("⬇  INSTALL".into(), primary_style()),
    };
    let pw = (plabel.width() as u16 + 8).max(22);
    let buttons: Vec<(String, Style, u16, Hit)> = hub_buttons
        .iter()
        .map(|b| match b {
            Hit::BtnPrimary => (plabel.clone(), pstyle, pw, *b),
            Hit::BtnClose => ("✕".into(), outline_style(t.fg), 7, *b),
            Hit::BtnUninstall => ("✖  Uninstall".into(), outline_style(t.danger), 18, *b),
            _ => ("▣  Screenshots".into(), outline_style(t.fg), 19, *b),
        })
        .collect();
    let (text_r, icon_r) = app_page(
        f,
        body,
        icon,
        head,
        &buttons,
        d.btn.min(buttons.len().saturating_sub(1)),
        hits,
    );
    let w = text_r.width;
    let mut text = vec![section_line("Description", w)];
    let mut shots = Line::styled("Screenshot info couldn't be found.", st(t.dim));
    match &d.info {
        None => {
            text.push(Line::styled("Loading info from Flathub…", st(t.dim)));
            shots = Line::styled("Loading…", st(t.dim));
        }
        Some(Err(err)) => {
            text.push(Line::styled(
                "Info couldn't be found for this application.",
                st(t.danger),
            ));
            text.push(Line::styled(err.clone(), st(t.dim)));
        }
        Some(Ok(info)) => {
            if !info.summary.is_empty() {
                text.push(Line::styled(
                    info.summary.clone(),
                    st(t.white).add_modifier(BOLD),
                ));
                text.push(Line::raw(""));
            }
            text.extend(
                info.description
                    .lines()
                    .map(|l| Line::styled(l.to_string(), st(t.fg))),
            );
            if !info.homepage.is_empty() {
                text.push(Line::raw(""));
                text.push(kv("Website", info.homepage.clone()));
            }
            if !info.screenshots.is_empty() {
                shots = if system::which("imgcat").is_some() {
                    Line::from(vec![
                        Span::styled(
                            format!("{} screenshot(s): press ", info.screenshots.len()),
                            st(t.fg),
                        ),
                        Span::styled("s", st(t.white).add_modifier(BOLD)),
                        Span::styled(" or Screenshots to view them with imgcat.", st(t.fg)),
                    ])
                } else {
                    Line::styled(
                        "Screenshot info couldn't be found (imgcat is not installed).",
                        st(t.dim),
                    )
                };
            }
        }
    }
    text.push(Line::raw(""));
    text.push(section_line("Screenshots", w));
    text.push(shots);
    let mut scroll = d.scroll;
    scroll_text(f, text_r, text, &mut scroll);
    if let Some(d) = app.hub_detail.as_mut() {
        d.scroll = scroll;
    }
    if sharp {
        page_icon(f, app, icon_r, &entry, t.bg);
    }
    status_row(
        f,
        status,
        app,
        &[
            ("Flathub".into(), None),
            (
                app.hub_detail
                    .as_ref()
                    .map(|d| d.entry.name.clone())
                    .unwrap_or_default(),
                None,
            ),
        ],
    );
    hint_row(
        f,
        hints,
        "flathub",
        &[
            ("←→", "Button"),
            ("Enter", "Press"),
            ("s", "Screenshots"),
            ("↑↓", "Scroll"),
            ("d", "Downloads"),
            ("Esc", "Back"),
        ],
    );
}

// ------------------------------------------------------------------ Flathub browser

fn draw_flathub(f: &mut Frame, area: Rect, app: &mut App, hits: &mut Hits) {
    let t = th();
    let (top, body, status, hints) = frame_rows(area);
    let n = app.hub.items.len();
    let info = match (&app.hub.query, app.hub.loading) {
        (Some(q), true) => format!("searching Flathub for “{q}”…"),
        (None, true) => "loading from flathub.org…".into(),
        (Some(q), false) => format!("{n} result(s) for “{q}”"),
        (None, false) => format!("{n} apps in {}", CATEGORIES[app.hub.cat].0),
    };
    top_bar(
        f,
        top,
        app,
        &[("◂ Back", Some(Hit::Back)), ("Flathub", None)],
        &info,
        Some(Hit::TopFlathub),
        hits,
    );

    // Nav bar: the search field on the left, then categories, then sorting; wraps as needed.
    let search_w: u16 = (body.width / 4).clamp(18, 32);
    let mut items: Vec<(String, Option<usize>, bool)> = Vec::new();
    for (i, (name, _)) in CATEGORIES.iter().enumerate() {
        items.push((
            format!(" {name} "),
            Some(i),
            app.hub.query.is_none() && app.hub.cat == i,
        ));
    }
    items.push((" SORT".into(), None, false));
    for (j, s) in Sort::ALL.iter().enumerate() {
        let arrow = if app.hub.sort == *s {
            if app.hub.reverse {
                " ↑"
            } else {
                " ↓"
            }
        } else {
            ""
        };
        items.push((
            format!(" {}{} ", s.label(), arrow),
            Some(CATEGORIES.len() + j),
            app.hub.sort == *s,
        ));
    }
    let nav_x = body.x + search_w + 2;
    let nav_w = body.right().saturating_sub(nav_x + 1);
    let mut pos = Vec::new();
    let (mut x, mut y) = (0u16, 0u16);
    for (label, _, _) in &items {
        let w = label.width() as u16;
        if x > 0 && x + w > nav_w {
            x = 0;
            y += 1;
        }
        pos.push((x, y, w));
        x += w + 1;
    }
    let nav_h = (y + 1).clamp(2, 4);
    fill(
        f,
        Rect::new(body.x, body.y, body.width, nav_h),
        Style::new().bg(t.dark),
    );
    // search field
    let sr = Rect::new(body.x + 1, body.y, search_w, 1);
    let field = if app.hub.searching {
        Span::styled(
            format!("{}▏", app.hub.search),
            Style::new().bg(t.surface).fg(t.white).add_modifier(BOLD),
        )
    } else if app.hub.search.is_empty() {
        Span::styled(
            "Search all of Flathub…",
            Style::new().bg(t.surface).fg(t.dim),
        )
    } else {
        Span::styled(
            app.hub.search.clone(),
            Style::new().bg(t.surface).fg(t.white).add_modifier(BOLD),
        )
    };
    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(
                " / ",
                Style::new().bg(t.surface).fg(t.bright).add_modifier(BOLD),
            ),
            field,
        ]))
        .style(Style::new().bg(t.surface)),
        sr,
    );
    hits.push((sr, Hit::HubSearch));
    let note = if let Some(n) = &app.hub.note {
        n.clone()
    } else if app.hub.searching {
        "Enter search · Esc clear".into()
    } else if app.hub.query.is_some() {
        "Esc clears the search".into()
    } else {
        String::new()
    };
    if !note.is_empty() {
        line_at(
            f,
            body.x + 1,
            body.y + 1,
            search_w,
            Line::styled(
                trunc(&note, search_w as usize),
                Style::new().bg(t.dark).fg(t.dim),
            ),
        );
    }
    for ((label, idx, active), (x, y, w)) in items.iter().zip(pos) {
        if y >= nav_h {
            continue;
        }
        let r = Rect::new(nav_x + x, body.y + y, w.min(nav_w.saturating_sub(x)), 1);
        let Some(i) = idx else {
            line_at(
                f,
                r.x,
                r.y,
                r.width,
                Line::styled(label.clone(), Style::new().bg(t.dark).fg(t.dim)),
            );
            continue;
        };
        let mut style = if *active {
            Style::new().bg(t.accent).fg(t.accent_fg).add_modifier(BOLD)
        } else {
            Style::new().bg(t.dark).fg(t.fg)
        };
        if app.hub.nav_focus && app.hub.nav_idx == *i {
            style = style.add_modifier(Modifier::REVERSED);
        }
        line_at(f, r.x, r.y, r.width, Line::styled(label.clone(), style));
        hits.push((r, Hit::HubNav(*i)));
    }

    let main = Rect::new(
        body.x,
        body.y + nav_h + 1,
        body.width,
        body.height.saturating_sub(nav_h + 1),
    );
    let title = match &app.hub.query {
        Some(q) => format!("Results for “{q}”"),
        None => CATEGORIES[app.hub.cat].0.to_string(),
    };
    section(
        f,
        Rect::new(main.x, main.y, main.width, 1),
        &title,
        &n.to_string(),
    );
    let grid = Rect::new(
        main.x + 1,
        main.y + 2,
        main.width.saturating_sub(1),
        main.height.saturating_sub(2),
    );
    let msg: Option<Vec<Line>> = if app.hub.loading {
        Some(vec![Line::styled(
            if app.hub.query.is_some() {
                "Searching Flathub…"
            } else {
                "Loading applications from Flathub…"
            },
            st(t.dim),
        )])
    } else if let Some(e) = &app.hub.error {
        Some(vec![
            Line::styled("Couldn't reach Flathub.", st(t.danger).add_modifier(BOLD)),
            Line::styled(e.clone(), st(t.dim)),
            Line::raw(""),
            Line::styled("Press R to retry.", st(t.dim)),
        ])
    } else if n == 0 && app.hub.query.is_some() {
        Some(vec![Line::styled(
            "No Flathub apps match your search. Esc clears it.",
            st(t.dim),
        )])
    } else {
        None
    };
    if let Some(lines) = msg {
        let h = lines.len() as u16;
        f.render_widget(
            Paragraph::new(lines)
                .alignment(Alignment::Center)
                .wrap(Wrap { trim: true }),
            centered(grid, 70, h),
        );
    }
    let items: Vec<&AppEntry> = app.hub.items.iter().collect();
    app.hub.sel = app.hub.sel.min(items.len().saturating_sub(1));
    let sh = sharp!(app);
    app.hub.cols = draw_grid(
        f,
        grid,
        &items,
        app.hub.sel,
        &mut app.hub.scroll,
        hits,
        Hit::HubCard,
        !app.hub.nav_focus,
        sh,
    );
    status_row(
        f,
        status,
        app,
        &[
            ("Flathub".into(), None),
            (
                title.clone(),
                Some(if n == 0 {
                    "0/0".into()
                } else {
                    format!("{}/{}", app.hub.sel + 1, n)
                }),
            ),
        ],
    );
    hint_row(
        f,
        hints,
        "flathub",
        &[
            ("←↑↓→", "Move"),
            ("Enter", "Details"),
            ("/", "Search"),
            ("Tab", "Nav bar"),
            ("[ ]", "Category"),
            ("1-3", "Sort"),
            ("r", "Reverse"),
            ("R", "Reload"),
            ("Esc", "Back"),
        ],
    );
}

// ------------------------------------------------------------------ downloads

fn draw_downloads(f: &mut Frame, area: Rect, app: &mut App, hits: &mut Hits) {
    let t = th();
    let (top, body, status, hints) = frame_rows(area);
    let info = format!(
        "{} job(s), {} running",
        app.jobs.list.len(),
        app.jobs.running()
    );
    top_bar(
        f,
        top,
        app,
        &[("◂ Back", Some(Hit::Back)), ("Downloads", None)],
        &info,
        Some(Hit::TopDownloads),
        hits,
    );
    section(
        f,
        Rect::new(body.x, body.y, body.width, 1),
        "Downloads & installs",
        "",
    );
    let list = Rect::new(
        body.x + 1,
        body.y + 2,
        body.width.saturating_sub(2),
        body.height.saturating_sub(2),
    );
    if app.jobs.list.is_empty() {
        f.render_widget(
            Paragraph::new(
                "Nothing yet. Installs and updates show up here with their progress and logs.",
            )
            .style(st(t.dim))
            .alignment(Alignment::Center)
            .wrap(Wrap { trim: true }),
            centered(list, 60, 2),
        );
    }
    app.dl_sel = app.dl_sel.min(app.jobs.list.len().saturating_sub(1));
    let per = 4u16;
    let vis = (list.height / per).max(1) as usize;
    let start = app.dl_sel.saturating_sub(vis - 1);
    let tick = (std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        / 120) as usize;
    for (n, (i, j)) in app
        .jobs
        .list
        .iter()
        .enumerate()
        .skip(start)
        .take(vis)
        .enumerate()
    {
        let y = list.y + n as u16 * per;
        let sel = i == app.dl_sel;
        let st_ = j.status();
        let (icon, col, label) = match &st_ {
            Status::Running => (
                ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"][tick % 10],
                t.bright,
                "running",
            ),
            Status::Done => ("✔", t.ok, "done"),
            Status::Failed(_) => ("✘", t.danger, "failed"),
        };
        let sh = j.shared.lock().unwrap();
        let last = sh.log.last().cloned().unwrap_or_default();
        let pct = sh
            .progress
            .unwrap_or(if matches!(st_, Status::Done) { 100 } else { 0 });
        drop(sh);
        let rr = Rect::new(list.x, y, list.width, 3);
        if sel {
            fill(f, rr, Style::new().bg(t.select_bg));
        }
        let bg = if sel { t.select_bg } else { t.bg };
        line_at(
            f,
            list.x,
            y,
            list.width,
            Line::from(vec![
                marker(sel),
                Span::styled(format!("{icon} "), st(col).add_modifier(BOLD)),
                Span::styled(j.title.clone(), st(t.white).add_modifier(BOLD)),
                Span::styled(format!("  {label}"), st(col)),
            ]),
        );
        let bar_line = bar(
            list.width.saturating_sub(4) as usize,
            pct,
            match st_ {
                Status::Failed(_) => t.danger,
                Status::Done => t.ok,
                _ => t.accent,
            },
        );
        line_at(f, list.x + 4, y + 1, list.width.saturating_sub(4), bar_line);
        line_at(
            f,
            list.x + 4,
            y + 2,
            list.width.saturating_sub(4),
            Line::styled(
                trunc(&last, list.width.saturating_sub(4) as usize),
                Style::new().bg(bg).fg(t.dim),
            ),
        );
        hits.push((rr, Hit::DlRow(i)));
    }
    status_row(
        f,
        status,
        app,
        &[
            (format!("{} jobs", app.jobs.list.len()), None),
            (format!("{} running", app.jobs.running()), None),
        ],
    );
    hint_row(
        f,
        hints,
        "downloads",
        &[
            ("↑↓", "Select"),
            ("Enter", "Log"),
            ("c", "Clear finished"),
            ("u", "Updates"),
            ("Esc", "Back"),
        ],
    );
}

fn draw_joblog(f: &mut Frame, area: Rect, app: &mut App, id: usize, hits: &mut Hits) {
    let t = th();
    let (top, body, status, hints) = frame_rows(area);
    let Some(j) = app.jobs.get(id) else {
        f.render_widget(Paragraph::new("Job not found."), area);
        return;
    };
    let title = j.title.clone();
    top_bar(
        f,
        top,
        app,
        &[("◂ Back", Some(Hit::Back)), ("Log", None)],
        &title,
        Some(Hit::TopDownloads),
        hits,
    );
    let st_ = j.status();
    let sh = j.shared.lock().unwrap();
    let pct = sh
        .progress
        .unwrap_or(if matches!(st_, Status::Done) { 100 } else { 0 });
    let state = match &st_ {
        Status::Running => "running",
        Status::Done => "done",
        Status::Failed(_) => "failed",
    };
    section(
        f,
        Rect::new(body.x, body.y, body.width, 1),
        &format!("Log · {title}"),
        state,
    );
    line_at(
        f,
        body.x + 1,
        body.y + 1,
        body.width.saturating_sub(2),
        bar(
            body.width.saturating_sub(2) as usize,
            pct,
            if matches!(st_, Status::Failed(_)) {
                t.danger
            } else {
                t.ok
            },
        ),
    );
    let logr = Rect::new(
        body.x + 1,
        body.y + 3,
        body.width.saturating_sub(2),
        body.height.saturating_sub(3),
    );
    let h = logr.height as usize;
    let len = sh.log.len();
    let max_start = len.saturating_sub(h);
    let start = match app.log_scroll {
        None => max_start,
        Some(s) => (s as usize).min(max_start),
    };
    let lines: Vec<Line> = sh
        .log
        .iter()
        .skip(start)
        .take(h)
        .map(|l| {
            let style = if l.starts_with("$ ") {
                st(t.bright).add_modifier(BOLD)
            } else if l.starts_with('✘') || l.to_lowercase().starts_with("error") {
                st(t.danger)
            } else if l.starts_with('✔') {
                st(t.ok).add_modifier(BOLD)
            } else if l.starts_with('⚠') {
                st(t.bright)
            } else {
                st(t.fg)
            };
            Line::styled(l.clone(), style)
        })
        .collect();
    drop(sh);
    f.render_widget(Paragraph::new(lines), logr);
    let follow = if app.log_scroll.is_none() {
        "following"
    } else {
        "End follows"
    };
    status_row(
        f,
        status,
        app,
        &[(title, Some(state.into())), (format!("{pct}%"), None)],
    );
    hint_row(
        f,
        hints,
        "log",
        &[
            ("↑↓", "Scroll"),
            ("PgUp/PgDn", "Page"),
            ("End", follow),
            ("Esc", "Back"),
        ],
    );
}

// ------------------------------------------------------------------ updates

fn draw_updates(f: &mut Frame, area: Rect, app: &mut App, hits: &mut Hits) {
    let t = th();
    let (top, body, status, hints) = frame_rows(area);
    let n = app.upd.items.len();
    let picked = app.upd.items.iter().filter(|u| u.selected).count();
    let info = if app.upd.checking {
        "checking for updates…".to_string()
    } else if n == 0 && app.upd.checked_at.is_some() {
        "everything is up to date".into()
    } else {
        format!("{n} update(s) available · {picked} selected")
    };
    top_bar(
        f,
        top,
        app,
        &[("◂ Back", Some(Hit::Back)), ("Updates", None)],
        &info,
        Some(Hit::TopUpdates),
        hits,
    );
    let when = match app.upd.checked_at {
        Some(c) if c.elapsed().as_secs() < 60 => "checked just now".to_string(),
        Some(c) => format!("checked {} min ago", c.elapsed().as_secs() / 60),
        None => "not checked yet".to_string(),
    };
    section(
        f,
        Rect::new(body.x, body.y, body.width, 1),
        "Available updates",
        &when,
    );
    let notes_h = (app.upd.notes.len() as u16).min(3);
    let list = Rect::new(
        body.x + 1,
        body.y + 2,
        body.width.saturating_sub(2),
        body.height.saturating_sub(7 + notes_h),
    );
    if n == 0 {
        let msg = if app.upd.checking {
            "Checking Flatpak, system packages, Snaps and GitHub…"
        } else if app.upd.checked_at.is_some() {
            "No updates available. Press r to check again."
        } else {
            "Press r to check for updates."
        };
        f.render_widget(
            Paragraph::new(msg)
                .style(st(t.dim))
                .alignment(Alignment::Center),
            centered(list, 60, 1),
        );
    }
    let vis = list.height as usize;
    app.upd.sel = app.upd.sel.min(n.saturating_sub(1));
    if app.upd.sel < app.upd.scroll {
        app.upd.scroll = app.upd.sel;
    }
    if vis > 0 && app.upd.sel >= app.upd.scroll + vis {
        app.upd.scroll = app.upd.sel + 1 - vis;
    }
    let name_w = (list.width as usize).saturating_sub(58).clamp(14, 40);
    for (r, (i, u)) in app
        .upd
        .items
        .iter()
        .enumerate()
        .skip(app.upd.scroll)
        .take(vis)
        .enumerate()
    {
        let rr = Rect::new(list.x, list.y + r as u16, list.width, 1);
        let sel = i == app.upd.sel;
        let cur = if u.current.is_empty() {
            "?".to_string()
        } else {
            trunc(&u.current, 16)
        };
        let line = Line::from(vec![
            marker(sel),
            checkbox(u.selected),
            Span::styled(
                format!("{:<w$} ", trunc(&u.name, name_w), w = name_w),
                st(t.white).add_modifier(BOLD),
            ),
            Span::styled(
                format!("{:<8}", u.source.label()),
                st(u.source.color()).add_modifier(BOLD),
            ),
            Span::styled(format!("{cur:>16} → "), st(t.dim)),
            Span::styled(trunc(&u.new, 18), st(t.ok).add_modifier(BOLD)),
            Span::styled(
                if u.scope.is_empty() {
                    String::new()
                } else {
                    format!("  {}", u.scope)
                },
                st(t.dim),
            ),
        ]);
        row(f, rr, sel, line, hits, Some(Hit::UpdRow(i)));
    }
    let by = list.bottom() + 1;
    let sel_label = if picked > 0 {
        format!("⬆  UPDATE SELECTED ({picked})")
    } else {
        "⬆  UPDATE HIGHLIGHTED".to_string()
    };
    let mut btns: Vec<(String, Style, u16, Hit)> = vec![
        (
            sel_label.clone(),
            primary_style(),
            sel_label.width() as u16 + 6,
            Hit::BtnUpdSelected,
        ),
        (
            "⬆  Update all".into(),
            outline_style(t.fg),
            17,
            Hit::BtnUpdAll,
        ),
        (
            if app.upd.checking {
                "⟳  Checking…".into()
            } else {
                "⟳  Check again".into()
            },
            outline_style(t.fg),
            18,
            Hit::BtnUpdCheck,
        ),
    ];
    if crate::updates::refresh_command().is_some() {
        btns.push((
            "Refresh lists (sudo)".into(),
            outline_style(t.dim),
            24,
            Hit::BtnUpdRefresh,
        ));
    }
    let mut x = list.x;
    for (label, style, w, hit) in btns {
        if x + w > list.right() || by + 3 > body.bottom() {
            break;
        }
        button(f, Rect::new(x, by, w, 3), &label, style, false, hits, hit);
        x += w + 2;
    }
    for (k, note) in app.upd.notes.iter().take(3).enumerate() {
        line_at(
            f,
            list.x,
            by + 4 + k as u16,
            list.width,
            Line::styled(
                format!("ⓘ {}", trunc(note, list.width.saturating_sub(2) as usize)),
                st(t.dim),
            ),
        );
    }
    let srcs = if app.upd.sources.is_empty() {
        "—".to_string()
    } else {
        app.upd.sources.join(", ")
    };
    status_row(
        f,
        status,
        app,
        &[
            (format!("{n} updates"), None),
            ("Sources".into(), Some(srcs)),
        ],
    );
    hint_row(
        f,
        hints,
        "updates",
        &[
            ("↑↓", "Move"),
            ("Space", "Select"),
            ("a", "All"),
            ("Enter", "Update selected"),
            ("U", "Update all"),
            ("r", "Check again"),
            ("R", "Refresh lists"),
            ("Esc", "Back"),
        ],
    );
}

// ------------------------------------------------------------------ options

fn draw_options(f: &mut Frame, area: Rect, app: &mut App, hits: &mut Hits) {
    let t = th();
    let (top, body, status, hints) = frame_rows(area);
    top_bar(
        f,
        top,
        app,
        &[("◂ Back", Some(Hit::Back)), ("Options", None)],
        "settings save automatically",
        Some(Hit::TopOptions),
        hits,
    );
    let items = app.option_items();
    let pr = centered(body, 84, body.height.saturating_sub(1));
    let block = panel("Options", t.border);
    let inner = block.inner(pr);
    f.render_widget(block, pr);
    let x = inner.x + 1;
    let w = inner.width.saturating_sub(2);
    let mut y = inner.y + 1;
    let put_section = |f: &mut Frame, y: &mut u16, label: &str, right: &str| {
        if *y < inner.bottom() {
            section(f, Rect::new(x, *y, w, 1), label, right);
        }
        *y += 1;
    };
    let put =
        |f: &mut Frame, hits: &mut Hits, y: &mut u16, idx: Option<usize>, line: Line<'static>| {
            if *y < inner.bottom() {
                let sel = idx.is_some_and(|i| i == app.opts.row);
                let mut spans = vec![marker(sel)];
                spans.extend(line.spans);
                row(
                    f,
                    Rect::new(x, *y, w, 1),
                    sel,
                    Line::from(spans),
                    hits,
                    idx.map(Hit::OptRow),
                );
            }
            *y += 1;
        };
    let idx_of = |it: OptItem| items.iter().position(|x| *x == it);
    put_section(f, &mut y, "General", "");
    put(
        f,
        hits,
        &mut y,
        idx_of(OptItem::Flathub),
        Line::from(vec![
            checkbox(app.cfg.flathub_enabled),
            Span::styled("Flathub browsing ", st(t.white)),
            Span::styled("(connects to flathub.org)", st(t.dim)),
        ]),
    );
    let fp = if crate::app::flatpak_installed() {
        vec![
            Span::styled("Flatpak    ", st(t.white)),
            Span::styled("on", st(t.bright).add_modifier(BOLD)),
            Span::styled("  (Enter: turn off or details)", st(t.dim)),
        ]
    } else {
        vec![
            Span::styled("Flatpak    ", st(t.white)),
            Span::styled("not installed", st(t.dim)),
            Span::styled("  Set up… ", st(t.bright).add_modifier(BOLD)),
            Span::styled("(Enter)", st(t.dim)),
        ]
    };
    put(f, hits, &mut y, idx_of(OptItem::Flatpak), Line::from(fp));
    let cur = theme::index_of(&app.cfg.theme);
    let all = theme::all();
    let mut tl = vec![
        Span::styled("Theme      ", st(t.white)),
        Span::styled("‹ ", st(t.dim)),
        Span::styled(
            format!("{:<10}", all[cur].name),
            st(t.bright).add_modifier(BOLD),
        ),
        Span::styled(" ›  ", st(t.dim)),
    ];
    for (i, th_) in all.iter().enumerate() {
        let mark = if i == cur { "◆" } else { "■" };
        tl.push(Span::styled(mark, Style::new().fg(th_.accent).bg(th_.bg)));
    }
    put(f, hits, &mut y, idx_of(OptItem::Theme), Line::from(tl));
    put(
        f,
        hits,
        &mut y,
        idx_of(OptItem::AutoUpdate),
        Line::from(vec![
            checkbox(app.cfg.check_updates_on_startup),
            Span::styled("Check for updates when app_killer starts", st(t.white)),
        ]),
    );
    put(
        f,
        hits,
        &mut y,
        idx_of(OptItem::SideMenu),
        Line::from(vec![
            checkbox(app.cfg.side_menu),
            Span::styled("Side menu ", st(t.white)),
            Span::styled("(F3)", st(t.dim)),
        ]),
    );
    let gfx_note = match (&app.gfx, app.gfx_checked) {
        (Some(p), _) => format!("(using {})", crate::graphics::name(p)),
        (None, true) => "(this terminal can't show images)".to_string(),
        (None, false) => "(checked when app_killer starts)".to_string(),
    };
    put(
        f,
        hits,
        &mut y,
        idx_of(OptItem::SharpIcons),
        Line::from(vec![
            checkbox(app.cfg.sharp_icons),
            Span::styled("Sharp icons ", st(t.white)),
            Span::styled(gfx_note, st(t.dim)),
        ]),
    );
    if let Some(s) = &app.nixos {
        put(
            f,
            hits,
            &mut y,
            idx_of(OptItem::NixSearch),
            Line::from(vec![
                Span::styled("NixOS search  ", st(t.white)),
                Span::styled("‹ ", st(t.dim)),
                Span::styled(
                    if app.cfg.nix_search_local {
                        "this computer (nix search)"
                    } else {
                        "search.nixos.org"
                    },
                    st(t.bright).add_modifier(BOLD),
                ),
                Span::styled(
                    format!(" ›  {} · {} config", s.channel, s.mode()),
                    st(t.dim),
                ),
            ]),
        );
    }
    y += 1;
    put_section(
        f,
        &mut y,
        "GitHub",
        if app.cfg.github_enabled { "on" } else { "off" },
    );
    put(
        f,
        hits,
        &mut y,
        idx_of(OptItem::GitHub),
        Line::from(vec![
            checkbox(app.cfg.github_enabled),
            Span::styled("Apps from GitHub releases ", st(t.white)),
            Span::styled("(connects to github.com)", st(t.dim)),
        ]),
    );
    if app.cfg.github_enabled {
        if let Some(r) = crate::github::self_repo() {
            put(
                f,
                hits,
                &mut y,
                None,
                Line::styled(
                    format!("    Also checks app_killer itself, at most once a day ({r})"),
                    st(t.dim),
                ),
            );
        }
        for (i, tr) in app.cfg.github_repos.iter().enumerate() {
            let inst = crate::github::installed(&tr.repo);
            let mut spans = vec![
                Span::raw("  "),
                Span::styled(format!("{:<34}", trunc(&tr.repo, 34)), st(t.white)),
                Span::styled(
                    inst.map(|i| format!("{:<12}", trunc(&i.tag, 12)))
                        .unwrap_or_else(|| format!("{:<12}", "—")),
                    st(t.dim),
                ),
            ];
            spans.push(checkbox(tr.prereleases));
            spans.push(Span::styled("pre-releases", st(t.dim)));
            put(f, hits, &mut y, idx_of(OptItem::Repo(i)), Line::from(spans));
        }
        put(
            f,
            hits,
            &mut y,
            idx_of(OptItem::AddRepo),
            Line::styled("  + Add a repository…", st(t.bright).add_modifier(BOLD)),
        );
    }
    y += 1;
    put_section(f, &mut y, "App permissions", "");
    match (&app.opts.target, &app.opts.current) {
        (None, _) => put(
            f,
            hits,
            &mut y,
            None,
            Line::styled(
                "No app selected: open Options from an app's page (p).",
                st(t.dim),
            ),
        ),
        (Some(tg), None) => {
            put(
                f,
                hits,
                &mut y,
                None,
                Line::from(vec![
                    Span::styled(format!("{}  ", tg.name), st(t.white).add_modifier(BOLD)),
                    kind_span(tg.kind),
                ]),
            );
            put(
                f,
                hits,
                &mut y,
                None,
                Line::styled(
                    format!(
                        "{} apps aren't sandboxed, so there are no permissions to change.",
                        tg.kind.title()
                    ),
                    st(t.dim),
                ),
            );
        }
        (Some(tg), Some(Err(e))) => {
            put(
                f,
                hits,
                &mut y,
                None,
                Line::from(vec![
                    Span::styled(format!("{}  ", tg.name), st(t.white).add_modifier(BOLD)),
                    kind_span(tg.kind),
                ]),
            );
            put(
                f,
                hits,
                &mut y,
                None,
                Line::styled(format!("Couldn't read permissions: {e}"), st(t.danger)),
            );
        }
        (Some(tg), Some(Ok(cur))) => {
            let cur = *cur;
            put(
                f,
                hits,
                &mut y,
                None,
                Line::from(vec![
                    Span::styled(format!("{} ", tg.name), st(t.white).add_modifier(BOLD)),
                    Span::styled(format!("({})", tg.id), st(t.dim)),
                ]),
            );
            for (i, (label, _)) in PERMS.iter().enumerate() {
                let on = app.opts.desired[i];
                put(
                    f,
                    hits,
                    &mut y,
                    idx_of(OptItem::Perm(i)),
                    Line::from(vec![
                        checkbox(on),
                        Span::styled(label.to_string(), st(if on { t.white } else { t.dim })),
                        Span::styled(if on != cur[i] { "  changed" } else { "" }, st(t.bright)),
                    ]),
                );
            }
            put(
                f,
                hits,
                &mut y,
                idx_of(OptItem::Apply),
                Line::styled(
                    "✔ Apply permission changes",
                    st(t.bright).add_modifier(BOLD),
                ),
            );
            put(
                f,
                hits,
                &mut y,
                None,
                Line::styled(
                    "Saved as user overrides (flatpak override --user).",
                    st(t.dim),
                ),
            );
        }
    }
    let theme_dir = crate::config::Config::dir()
        .map(|d| d.join("themes").display().to_string())
        .unwrap_or_default();
    status_row(
        f,
        status,
        app,
        &[
            ("Options".into(), None),
            ("Theme files".into(), Some(theme_dir)),
        ],
    );
    let cur_item = items.get(app.opts.row).copied();
    let mut h = vec![("↑↓", "Move"), ("Space", "Toggle")];
    if cur_item == Some(OptItem::Theme) {
        h.push(("←→", "Theme"));
        h.push(("e", "Save as theme file"));
    }
    if matches!(cur_item, Some(OptItem::Repo(_))) {
        h.push(("Space", "Pre-releases"));
        h.push(("x", "Stop tracking"));
    }
    h.push(("Esc", "Back"));
    hint_row(f, hints, "options", &h);
}

// ------------------------------------------------------------------ dialogs

fn popup(f: &mut Frame, area: Rect, w: u16, h: u16, title: &str, border: Color) -> Rect {
    let r = centered(area, w, h);
    fill(f, r, Style::new().bg(th().bg));
    let block = panel(title, border);
    let inner = block.inner(r);
    f.render_widget(block, r);
    inner
}

fn draw_modal(f: &mut Frame, area: Rect, app: &mut App, hits: &mut Hits) {
    let t = th();
    match &app.modal {
        Modal::None => {}
        Modal::NixInstall(form) => nix::draw_nix_form(f, area, form, app, hits),
        Modal::Message { title, body } => {
            let h = Paragraph::new(body.clone())
                .wrap(Wrap { trim: false })
                .line_count(62) as u16
                + 7;
            let inner = popup(f, area, 66, h, title, t.border);
            f.render_widget(
                Paragraph::new(body.clone())
                    .style(st(t.fg))
                    .wrap(Wrap { trim: false }),
                Rect::new(
                    inner.x + 1,
                    inner.y + 1,
                    inner.width.saturating_sub(2),
                    inner.height.saturating_sub(5),
                ),
            );
            let b = Rect::new(
                inner.x + inner.width.saturating_sub(12) / 2,
                inner.bottom().saturating_sub(3),
                12,
                3,
            );
            button(f, b, "OK", primary_style(), true, hits, Hit::ModalNo);
        }
        Modal::Confirm {
            title,
            body,
            yes,
            action,
        } => {
            let yes_style = match action {
                Confirmed::Update(_) | Confirmed::NixSetup | Confirmed::FlatpakSetup => {
                    primary_style()
                }
                Confirmed::Uninstall(..) | Confirmed::FlatpakOff => {
                    Style::new().bg(t.danger).fg(t.accent_fg)
                }
            };
            let h = Paragraph::new(body.clone())
                .wrap(Wrap { trim: false })
                .line_count(72) as u16
                + 7;
            let inner = popup(f, area, 76, h, title, t.border);
            f.render_widget(
                Paragraph::new(body.clone())
                    .style(st(t.fg))
                    .wrap(Wrap { trim: false }),
                Rect::new(
                    inner.x + 1,
                    inner.y + 1,
                    inner.width.saturating_sub(2),
                    inner.height.saturating_sub(5),
                ),
            );
            let y = inner.bottom().saturating_sub(3);
            let yw = yes.width() as u16 + 6;
            button(
                f,
                Rect::new(inner.x + 1, y, yw, 3),
                yes,
                yes_style,
                true,
                hits,
                Hit::ModalYes,
            );
            button(
                f,
                Rect::new(inner.x + yw + 3, y, 16, 3),
                "Cancel (n)",
                outline_style(t.fg),
                false,
                hits,
                Hit::ModalNo,
            );
        }
        Modal::PathInput(buf) => {
            let inner = popup(f, area, 76, 8, "Install a Flatpak file", t.border);
            let lines = vec![
                Line::styled(
                    "Drag a .flatpak or .flatpakref file onto this window, or type its path:",
                    st(t.fg),
                ),
                Line::raw(""),
                Line::from(vec![
                    Span::styled(" › ", st(t.bright).add_modifier(BOLD)),
                    Span::styled(format!("{buf}▏"), st(t.white).add_modifier(BOLD)),
                ]),
                Line::raw(""),
                Line::styled("Enter continue · Esc cancel", st(t.dim)),
            ];
            f.render_widget(
                Paragraph::new(lines),
                Rect::new(
                    inner.x + 1,
                    inner.y + 1,
                    inner.width.saturating_sub(2),
                    inner.height.saturating_sub(1),
                ),
            );
        }
        Modal::Install(form) => {
            let inner = popup(f, area, 80, 24, "Install Flatpak", t.border);
            let x = inner.x + 1;
            let w = inner.width.saturating_sub(2);
            let mut y = inner.y + 1;
            line_at(
                f,
                x,
                y,
                w,
                Line::styled(
                    trunc(&form.source.describe(), w as usize),
                    st(t.bright).add_modifier(BOLD),
                ),
            );
            y += 1;
            if matches!(form.source, InstallSource::Bundle(_)) {
                line_at(
                    f,
                    x,
                    y,
                    w,
                    Line::styled(
                        "Bundles may pull their runtime from Flathub automatically.",
                        st(t.dim),
                    ),
                );
            }
            y += 2;
            section(f, Rect::new(x, y, w, 1), "Install location", "");
            y += 1;
            let home_fp = dirs::data_dir()
                .map(|d| d.join("flatpak").display().to_string())
                .unwrap_or_default();
            for i in 0..3 {
                let radio = if form.scope == i {
                    Span::styled("(●) ", st(t.accent).add_modifier(BOLD))
                } else {
                    Span::styled("( ) ", st(t.dim))
                };
                let mut spans = vec![marker(form.row == i), radio];
                match i {
                    0 => spans.push(Span::styled(format!("User     {home_fp}"), st(t.white))),
                    1 => {
                        spans.push(Span::styled("System   /var/lib/flatpak", st(t.white)));
                        spans.push(Span::styled("  (may ask for a password)", st(t.dim)));
                    }
                    _ => {
                        let field = if form.editing {
                            format!("{}▏", form.custom)
                        } else {
                            form.custom.clone()
                        };
                        spans.push(Span::styled("Custom   ", st(t.white)));
                        spans.push(Span::styled(
                            format!(" {} ", trunc(&field, (w as usize).saturating_sub(36))),
                            Style::new().bg(t.surface).fg(t.white),
                        ));
                        spans.push(Span::styled(
                            if form.editing {
                                "  Enter to finish"
                            } else {
                                "  Enter to edit"
                            },
                            st(t.dim),
                        ));
                    }
                }
                row(
                    f,
                    Rect::new(x, y, w, 1),
                    form.row == i,
                    Line::from(spans),
                    hits,
                    Some(Hit::FormRow(i)),
                );
                y += 1;
            }
            y += 1;
            section(f, Rect::new(x, y, w, 1), "Permissions", "");
            y += 1;
            for (i, (label, _)) in PERMS.iter().enumerate() {
                let state = match form.perms[i] {
                    None => Span::styled(" app default ", st(t.dim)),
                    Some(true) => Span::styled(
                        "    allow    ",
                        Style::new().bg(t.ok).fg(t.bg).add_modifier(BOLD),
                    ),
                    Some(false) => Span::styled(
                        "    deny     ",
                        Style::new().bg(t.danger).fg(t.accent_fg).add_modifier(BOLD),
                    ),
                };
                let line = Line::from(vec![
                    marker(form.row == i + 3),
                    Span::styled(format!("{label:<28}"), st(t.white)),
                    Span::styled("‹", st(t.dim)),
                    state,
                    Span::styled("›", st(t.dim)),
                ]);
                row(
                    f,
                    Rect::new(x, y, w, 1),
                    form.row == i + 3,
                    line,
                    hits,
                    Some(Hit::FormRow(i + 3)),
                );
                y += 1;
            }
            let by = (y + 1).min(inner.bottom().saturating_sub(3));
            button(
                f,
                Rect::new(x, by, 18, 3),
                "⬇  INSTALL",
                primary_style(),
                form.row == 7,
                hits,
                Hit::FormRow(7),
            );
            button(
                f,
                Rect::new(x + 20, by, 12, 3),
                "Cancel",
                outline_style(t.fg),
                form.row == 8,
                hits,
                Hit::FormRow(8),
            );
            line_at(
                f,
                x + 34,
                by + 1,
                w.saturating_sub(34),
                Line::styled("↑↓ move · Space toggle · i install", st(t.dim)),
            );
        }
        Modal::GitHub(form) => {
            let extra = if form.show_all {
                form.hidden.len() as u16 + 1
            } else {
                0
            };
            let h = (18 + form.picks.len() as u16 + extra).min(area.height.saturating_sub(2));
            let inner = popup(f, area, 92, h, "Install from GitHub", t.border);
            let x = inner.x + 1;
            let w = inner.width.saturating_sub(2);
            let bottom = inner.bottom().saturating_sub(5);
            let mut y = inner.y + 1;
            let field = if form.editing {
                Span::styled(
                    format!("{}▏", form.input),
                    Style::new().bg(t.surface).fg(t.white).add_modifier(BOLD),
                )
            } else if form.input.is_empty() {
                Span::styled(
                    "owner/name or a github.com link",
                    Style::new().bg(t.surface).fg(t.dim),
                )
            } else {
                Span::styled(
                    form.input.clone(),
                    Style::new().bg(t.surface).fg(t.white).add_modifier(BOLD),
                )
            };
            row(
                f,
                Rect::new(x, y, w, 1),
                form.row == 0 && !form.editing,
                Line::from(vec![
                    marker(form.row == 0),
                    Span::styled("Repository  ", st(t.white)),
                    field,
                ]),
                hits,
                Some(Hit::GhRow(0)),
            );
            y += 1;
            row(
                f,
                Rect::new(x, y, w, 1),
                form.row == 1,
                Line::from(vec![
                    marker(form.row == 1),
                    checkbox(form.prereleases),
                    Span::styled("Include pre-releases", st(t.white)),
                ]),
                hits,
                Some(Hit::GhRow(1)),
            );
            y += 1;
            let pkg = crate::github::native_kind()
                .map(|k| k.label())
                .unwrap_or("system package");
            row(
                f,
                Rect::new(x, y, w, 1),
                form.row == 2,
                Line::from(vec![
                    marker(form.row == 2),
                    checkbox(form.show_all),
                    Span::styled("Show all files ", st(t.white)),
                    Span::styled(
                        format!("(adds {pkg}s, installed system-wide with sudo)"),
                        st(t.dim),
                    ),
                ]),
                hits,
                Some(Hit::GhRow(2)),
            );
            y += 2;
            match &form.status {
                GhStatus::Idle => {
                    line_at(
                        f,
                        x,
                        y,
                        w,
                        Line::styled(
                            "Type a repository and press Enter to see its latest release.",
                            st(t.dim),
                        ),
                    );
                    y += 1;
                    line_at(
                        f,
                        x,
                        y,
                        w,
                        Line::styled(
                            "By default, installs go to your home folder only (no sudo).",
                            st(t.dim),
                        ),
                    );
                }
                GhStatus::Loading => line_at(
                    f,
                    x,
                    y,
                    w,
                    Line::styled("Asking GitHub for releases…", st(t.dim)),
                ),
                GhStatus::Error(e) => {
                    f.render_widget(
                        Paragraph::new(Line::styled(e.clone(), st(t.danger)))
                            .wrap(Wrap { trim: true }),
                        Rect::new(x, y, w, 3),
                    );
                    y += 3;
                }
                GhStatus::Ready => {
                    if let Some(rel) = &form.release {
                        let date = rel.published.get(..10).unwrap_or("");
                        section(
                            f,
                            Rect::new(x, y, w, 1),
                            &format!(
                                "Release {}{}",
                                rel.tag,
                                if rel.prerelease { " (pre-release)" } else { "" }
                            ),
                            date,
                        );
                        y += 1;
                        let both = crate::github::ambiguous(&form.picks);
                        line_at(
                            f,
                            x,
                            y,
                            w,
                            Line::styled(
                                if both {
                                    "Two files suit this computer equally well; pick one:"
                                        .to_string()
                                } else {
                                    format!(
                                        "Files for this computer ({}):",
                                        crate::github::arch().label()
                                    )
                                },
                                st(if both { t.bright } else { t.dim }),
                            ),
                        );
                        y += 1;
                        for (i, p) in form.picks.iter().enumerate() {
                            if y >= bottom {
                                break;
                            }
                            let chosen = form.pick == i;
                            let radio = if chosen {
                                Span::styled("(●) ", st(t.accent).add_modifier(BOLD))
                            } else {
                                Span::styled("( ) ", st(t.dim))
                            };
                            let size = if p.asset.size >= 1_000_000 {
                                format!("{:.1} MB", p.asset.size as f64 / 1e6)
                            } else {
                                format!("{} kB", p.asset.size / 1000)
                            };
                            let system = !crate::github::USER_KINDS.contains(&p.kind);
                            let note = if system {
                                "system-wide · sudo"
                            } else if p.asset.digest.is_some() {
                                "checksum"
                            } else {
                                ""
                            };
                            let nw = (w as usize).saturating_sub(52);
                            let r = GhForm::FIRST_PICK + i;
                            row(
                                f,
                                Rect::new(x, y, w, 1),
                                form.row == r,
                                Line::from(vec![
                                    marker(form.row == r),
                                    radio,
                                    Span::styled(
                                        format!("{:<nw$} ", trunc(&p.asset.name, nw)),
                                        st(if chosen { t.white } else { t.fg }),
                                    ),
                                    Span::styled(
                                        format!("{:<15}{:>9}  ", p.kind.label(), size),
                                        st(t.dim),
                                    ),
                                    Span::styled(note, st(if system { t.bright } else { t.dim })),
                                ]),
                                hits,
                                Some(Hit::GhRow(r)),
                            );
                            y += 1;
                        }
                        if form.show_all {
                            if !form.hidden.is_empty() && y < bottom {
                                line_at(
                                    f,
                                    x,
                                    y,
                                    w,
                                    Line::styled("Can't be used on this computer:", st(t.dim)),
                                );
                                y += 1;
                            }
                            let nw = (w as usize).saturating_sub(40);
                            for hd in &form.hidden {
                                if y >= bottom {
                                    break;
                                }
                                line_at(
                                    f,
                                    x,
                                    y,
                                    w,
                                    Line::from(vec![
                                        Span::styled(
                                            format!("      {:<nw$} ", trunc(&hd.asset.name, nw)),
                                            st(t.line),
                                        ),
                                        Span::styled(hd.reason, st(t.dim)),
                                    ]),
                                );
                                y += 1;
                            }
                        } else if !form.hidden.is_empty() && y < bottom {
                            line_at(f, x, y, w, Line::styled(
                                format!("    {} other file(s) hidden: tick Show all files to see them and why.", form.hidden.len()),
                                st(t.dim),
                            ));
                        }
                    }
                }
            }
            let _ = y;
            let by = inner.bottom().saturating_sub(4);
            if form.status == GhStatus::Ready && form.chosen_is_package() {
                line_at(f, x, by.saturating_sub(1), w, Line::styled(
                    "This installs system-wide: app_killer will pause and ask for your password.",
                    st(t.bright),
                ));
            }
            let ir = form.install_row();
            let ready = form.status == GhStatus::Ready;
            button(
                f,
                Rect::new(x, by, 24, 3),
                "⬇  INSTALL & TRACK",
                if ready {
                    primary_style()
                } else {
                    Style::new().bg(t.line).fg(t.dim)
                },
                form.row == ir,
                hits,
                Hit::GhRow(ir),
            );
            button(
                f,
                Rect::new(x + 26, by, 12, 3),
                "Cancel",
                outline_style(t.fg),
                form.row == ir + 1,
                hits,
                Hit::GhRow(ir + 1),
            );
            line_at(
                f,
                x + 40,
                by + 1,
                w.saturating_sub(40),
                Line::styled("Enter fetch/choose · i install · Esc close", st(t.dim)),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncation_and_wrapping() {
        assert_eq!(trunc("hello", 10), "hello");
        assert_eq!(trunc("hello world", 6), "hello…");
        let (a, b) = wrap2("Perform arithmetic and scientific calculations", 18);
        assert_eq!(a, "Perform arithmetic");
        assert!(b.starts_with("and scientific"));
        assert!(b.width() <= 18);
    }
}
