// SPDX-License-Identifier: MIT OR Apache-2.0
//! All drawing code. Every clickable region is recorded in `app.hits`.
use crate::app::{
    App, Confirmed, Hit, InstallSource, Modal, Screen, OPT_APPLY, OPT_AUTOUPDATE, OPT_PERM0,
    OPT_THEME,
};
use crate::flathub::{Sort, CATEGORIES};
use crate::icons::{fallback_lines, pixels_to_lines};
use crate::jobs::Status;
use crate::model::{AppEntry, Kind};
use crate::system::{self, PERMS};
use crate::theme::{self, th, THEMES};
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Gauge, Paragraph, Wrap};
use ratatui::Frame;
use unicode_width::UnicodeWidthStr;

const GREEN: Color = Color::Rgb(40, 150, 70);
const RED: Color = Color::Rgb(190, 50, 50);
const GREY: Color = Color::Rgb(85, 85, 95);
const CARD_W: u16 = 34;
const CARD_H: u16 = 6;

type Hits = Vec<(Rect, Hit)>;

fn trunc(s: &str, w: usize) -> String {
    if s.width() <= w {
        return s.to_string();
    }
    let mut out = String::new();
    for c in s.chars() {
        if out.width() + 2 > w {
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

fn badge(kind: Kind) -> Span<'static> {
    Span::styled(
        format!(" {} ", kind.label()),
        Style::new().bg(kind.color()).fg(Color::White).bold(),
    )
}

fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width.saturating_sub(2));
    let h = h.min(area.height.saturating_sub(2));
    Rect {
        x: area.x + (area.width - w) / 2,
        y: area.y + (area.height - h) / 2,
        width: w,
        height: h,
    }
}

fn button(
    f: &mut Frame,
    area: Rect,
    label: &str,
    bg: Color,
    focused: bool,
    hits: &mut Hits,
    hit: Hit,
) {
    let border = if focused {
        Style::new()
            .fg(Color::White)
            .bg(bg)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::new().fg(th().bg).bg(bg)
    };
    let block = Block::bordered()
        .border_type(if focused {
            BorderType::Thick
        } else {
            BorderType::Rounded
        })
        .border_style(border)
        .style(Style::new().bg(bg));
    let p = Paragraph::new(Line::from(label.to_string()).fg(Color::White).bold())
        .alignment(Alignment::Center)
        .block(block);
    f.render_widget(p, area);
    hits.push((area, hit));
}

/// Clear an area for a popup and paint it with the theme background.
fn clear(f: &mut Frame, r: Rect) {
    f.render_widget(Clear, r);
    f.render_widget(Block::new().style(Style::new().bg(th().bg).fg(th().fg)), r);
}

pub fn draw(f: &mut Frame, app: &mut App) {
    theme::set(theme::index_of(&app.cfg.theme));
    let mut hits: Hits = Vec::new();
    let area = f.area();
    f.render_widget(
        Block::new().style(Style::new().bg(th().bg).fg(th().fg)),
        area,
    );
    match app.screen {
        Screen::Main => draw_main(f, area, app, &mut hits),
        Screen::Detail => draw_detail(f, area, app, &mut hits),
        Screen::HubDetail => draw_hub_detail(f, area, app, &mut hits),
        Screen::Options => draw_options(f, area, app, &mut hits),
        Screen::Flathub => draw_flathub(f, area, app, &mut hits),
        Screen::Downloads => draw_downloads(f, area, app, &mut hits),
        Screen::JobLog(id) => draw_joblog(f, area, app, id),
        Screen::Updates => draw_updates(f, area, app, &mut hits),
    }
    if !matches!(app.modal, Modal::None) {
        hits.clear();
        draw_modal(f, area, app, &mut hits);
    }
    app.hits = hits;
}

fn footer(f: &mut Frame, area: Rect, app: &App, help: &str) {
    let line = match &app.toast {
        Some((t, _)) => Line::from(vec![
            Span::styled(" ● ", Style::new().fg(th().accent)),
            Span::raw(t.clone()).bold(),
        ]),
        None => Line::styled(format!(" {help}"), Style::new().fg(th().dim)),
    };
    f.render_widget(Paragraph::new(line), area);
}

fn top_bar(
    f: &mut Frame,
    area: Rect,
    app: &App,
    title: &str,
    subtitle: Line,
    active: Option<Hit>,
    hits: &mut Hits,
) {
    let btns = app.top_buttons();
    let labels: Vec<String> = btns
        .iter()
        .map(|b| match b {
            Hit::TopFlathub => " ⬇ Flathub ".to_string(),
            Hit::TopDownloads => {
                let n = app.jobs.running();
                if n > 0 {
                    format!(" ⇩ Downloads ({n}) ")
                } else {
                    " ⇩ Downloads ".to_string()
                }
            }
            Hit::TopUpdates => {
                let n = app.upd.items.len();
                if app.upd.checking && app.upd.checked_at.is_none() {
                    " ⬆ Updates … ".to_string()
                } else if n > 0 {
                    format!(" ⬆ Updates ({n}) ")
                } else {
                    " ⬆ Updates ".to_string()
                }
            }
            _ => " ⚙ Options ".to_string(),
        })
        .collect();
    let widths: Vec<u16> = labels.iter().map(|l| l.width() as u16 + 2).collect();
    let total: u16 = widths.iter().sum::<u16>() + widths.len() as u16;
    let [left, right] =
        Layout::horizontal([Constraint::Min(10), Constraint::Length(total)]).areas(area);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(th().dim));
    let title_line = Line::from(vec![
        Span::styled(" ◆ ", Style::new().fg(th().accent2).bold()),
        Span::styled(title.to_string(), Style::new().fg(Color::White).bold()),
        Span::raw("  "),
    ]);
    let mut spans = title_line.spans;
    spans.extend(subtitle.spans);
    f.render_widget(Paragraph::new(Line::from(spans)).block(block), left);
    let mut x = right.x;
    for (i, (b, l)) in btns.iter().zip(labels.iter()).enumerate() {
        let r = Rect {
            x,
            y: right.y,
            width: widths[i],
            height: 3.min(right.height),
        };
        let focused = app.top_focus == Some(i) || active == Some(*b);
        let bg = if *b == Hit::TopOptions {
            th().button
        } else {
            GREY
        };
        button(f, r, l, bg, focused, hits, *b);
        x += widths[i] + 1;
    }
}

// ---------------- grid ----------------

fn draw_card(f: &mut Frame, r: Rect, e: &AppEntry, selected: bool) {
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(if selected {
            Style::new().fg(th().accent).bold()
        } else {
            Style::new().fg(th().border)
        })
        .style(if selected {
            Style::new().bg(th().sel_bg)
        } else {
            Style::new()
        });
    let inner = block.inner(r);
    f.render_widget(block, r);
    if inner.width < 12 || inner.height < 4 {
        return;
    }
    let icon_area = Rect {
        x: inner.x + 1,
        y: inner.y,
        width: 8,
        height: 4,
    };
    let icon = match &e.icon {
        Some(px) => pixels_to_lines(px),
        None => fallback_lines(&e.name, 8, 4),
    };
    f.render_widget(Paragraph::new(icon), icon_area);
    let tx = inner.x + 10;
    let tw = inner.width.saturating_sub(11) as usize;
    let text_area = Rect {
        x: tx,
        y: inner.y,
        width: tw as u16,
        height: 4,
    };
    let mut lines = vec![Line::styled(
        trunc(&e.name, tw),
        Style::new().fg(Color::White).bold(),
    )];
    if e.kind == Kind::Flathub {
        let mut l = vec![if e.hub.installed {
            Span::styled(
                " INSTALLED ",
                Style::new().bg(GREEN).fg(Color::White).bold(),
            )
        } else {
            badge(Kind::Flathub)
        }];
        l.push(Span::styled(
            format!(" ⬇{}", human(e.hub.downloads)),
            Style::new().fg(th().dim),
        ));
        if e.hub.rating > 0.0 {
            l.push(Span::styled(
                format!(" ★{}", human(e.hub.rating as u64)),
                Style::new().fg(Color::Yellow),
            ));
        }
        lines.push(Line::from(l));
    } else {
        lines.push(Line::from(badge(e.kind)));
    }
    let summary = trunc(&e.summary, tw * 2);
    let (a, b) = split_at_width(&summary, tw);
    lines.push(Line::styled(a, Style::new().fg(th().dim)));
    lines.push(Line::styled(b, Style::new().fg(th().dim)));
    f.render_widget(Paragraph::new(lines), text_area);
}

fn split_at_width(s: &str, w: usize) -> (String, String) {
    let mut a = String::new();
    let mut rest = s;
    for (i, c) in s.char_indices() {
        if a.width() + c.to_string().width() > w {
            rest = &s[i..];
            // try to break on a space
            if let Some(sp) = a.rfind(' ') {
                if sp > w / 2 {
                    let tail = a[sp + 1..].to_string();
                    a.truncate(sp);
                    return (a, trunc(&format!("{tail}{rest}"), w));
                }
            }
            return (a, trunc(rest.trim_start(), w));
        }
        a.push(c);
        rest = "";
    }
    (a, trunc(rest, w))
}

/// Returns number of columns used.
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
) -> usize {
    let cols = (area.width.saturating_sub(1) / CARD_W).max(1) as usize;
    if items.is_empty() {
        return cols;
    }
    let card_w = area.width.saturating_sub(1) / cols as u16;
    let vis_rows = (area.height / CARD_H).max(1) as usize;
    let sel_row = sel / cols;
    if sel_row < *scroll {
        *scroll = sel_row;
    }
    if sel_row >= *scroll + vis_rows {
        *scroll = sel_row + 1 - vis_rows;
    }
    let total_rows = items.len().div_ceil(cols);
    for (i, e) in items
        .iter()
        .enumerate()
        .skip(*scroll * cols)
        .take(vis_rows * cols)
    {
        let row = i / cols - *scroll;
        let col = i % cols;
        let r = Rect {
            x: area.x + col as u16 * card_w,
            y: area.y + row as u16 * CARD_H,
            width: card_w,
            height: CARD_H,
        };
        draw_card(f, r, e, focused && i == sel);
        hits.push((r, mk(i)));
    }
    if total_rows > vis_rows && area.width > 0 {
        let h = area.height as usize;
        let pos = (*scroll * h) / total_rows;
        let len = ((vis_rows * h) / total_rows).max(1);
        for y in 0..h {
            let ch = if y >= pos && y < pos + len {
                "┃"
            } else {
                "│"
            };
            let st = if y >= pos && y < pos + len {
                Style::new().fg(th().accent)
            } else {
                Style::new().fg(th().surface)
            };
            f.render_widget(
                Paragraph::new(Span::styled(ch, st)),
                Rect {
                    x: area.right() - 1,
                    y: area.y + y as u16,
                    width: 1,
                    height: 1,
                },
            );
        }
    }
    cols
}

/// A bordered search field. `hint` is an optional second line.
#[allow(clippy::too_many_arguments)]
fn search_box(
    f: &mut Frame,
    area: Rect,
    title: &str,
    text: &str,
    active: bool,
    placeholder: &str,
    hint: Option<Line<'static>>,
    hits: &mut Hits,
    hit: Hit,
) {
    let block = Block::bordered()
        .border_type(if active {
            BorderType::Thick
        } else {
            BorderType::Rounded
        })
        .border_style(Style::new().fg(if active || !text.is_empty() {
            th().accent
        } else {
            th().border
        }))
        .title(Span::styled(
            format!(" {title} "),
            Style::new().fg(if active { th().accent } else { th().dim }),
        ));
    let inner = block.inner(area);
    f.render_widget(block, area);
    let w = inner.width.saturating_sub(4) as usize;
    let field = if active {
        // keep the end of long input visible
        let shown: String = {
            let chars: Vec<char> = text.chars().collect();
            let skip = chars.len().saturating_sub(w.saturating_sub(1));
            chars[skip..].iter().collect()
        };
        Span::styled(format!("{shown}▏"), Style::new().fg(th().fg).bold())
    } else if text.is_empty() {
        Span::styled(placeholder.to_string(), Style::new().fg(th().dim).italic())
    } else {
        Span::styled(trunc(text, w), Style::new().fg(th().fg).bold())
    };
    let mut lines = vec![Line::from(vec![Span::raw("🔍 "), field])];
    if let Some(h) = hint {
        lines.push(h);
    }
    f.render_widget(Paragraph::new(lines), inner);
    hits.push((area, hit));
}

fn draw_main(f: &mut Frame, area: Rect, app: &mut App, hits: &mut Hits) {
    let [top, nav, grid, foot] = Layout::vertical([
        Constraint::Length(3),
        Constraint::Length(3),
        Constraint::Min(3),
        Constraint::Length(1),
    ])
    .areas(area);
    let filtered = app.filtered();
    let sub = if app.scanning {
        Line::styled(
            "scanning installed software…",
            Style::new().fg(th().dim).italic(),
        )
    } else if !app.filter.is_empty() {
        Line::styled(
            format!(
                "{} of {} applications match",
                filtered.len(),
                app.apps.len()
            ),
            Style::new().fg(th().dim),
        )
    } else {
        Line::styled(
            format!(
                "{} applications · drop a .flatpak to install",
                app.apps.len()
            ),
            Style::new().fg(th().dim),
        )
    };
    top_bar(f, top, app, "app_killer", sub, None, hits);

    // nav bar: search on the left, package-type tabs to the right
    let search_w = (nav.width / 3).clamp(22, 34);
    let sarea = Rect {
        width: search_w.min(nav.width),
        ..nav
    };
    search_box(
        f,
        sarea,
        "Search",
        &app.filter,
        app.searching,
        "Search apps…  (/)",
        None,
        hits,
        Hit::MainSearch,
    );
    let mut x = nav.x + search_w + 1;
    let ty = nav.y + 1;
    // Use the most detailed tab labels that fit in the remaining width.
    let room = nav.right().saturating_sub(x) as usize;
    let tab_label = |t: usize, style: usize| -> String {
        let kind = app.kind_tab_kind(t);
        let name = kind.map(|k| k.label()).unwrap_or("ALL");
        let count = app
            .apps
            .iter()
            .filter(|a| kind.is_none_or(|k| a.kind == k))
            .count();
        match style {
            0 => format!(" {} {name} ({count}) ", t + 1),
            1 => format!(" {name} ({count}) "),
            _ => format!(" {name} "),
        }
    };
    let style = (0..3)
        .find(|&st| (0..5).map(|t| tab_label(t, st).width() + 1).sum::<usize>() <= room)
        .unwrap_or(2);
    for t in 0..5 {
        let kind = app.kind_tab_kind(t);
        let label = tab_label(t, style);
        let w = label.width() as u16;
        if x + w > nav.right() {
            break;
        }
        let style = if app.kind_tab == t {
            Style::new()
                .bg(kind.map(|k| k.color()).unwrap_or(th().accent))
                .fg(Color::Black)
                .bold()
        } else {
            Style::new().fg(th().dim)
        };
        let r = Rect {
            x,
            y: ty,
            width: w,
            height: 1,
        };
        f.render_widget(Paragraph::new(Span::styled(label, style)), r);
        hits.push((r, Hit::KindTab(t)));
        x += w + 1;
    }

    let items: Vec<&AppEntry> = filtered.iter().map(|&i| &app.apps[i]).collect();
    if items.is_empty() {
        let msg = if app.scanning {
            "Scanning…"
        } else if !app.filter.is_empty() {
            "No applications match your search."
        } else {
            "No applications found."
        };
        f.render_widget(
            Paragraph::new(msg)
                .fg(th().dim)
                .alignment(Alignment::Center),
            centered(grid, 40, 1),
        );
    }
    app.sel = app.sel.min(items.len().saturating_sub(1));
    app.cols = draw_grid(
        f,
        grid,
        &items,
        app.sel,
        &mut app.scroll,
        hits,
        Hit::Card,
        app.top_focus.is_none(),
    );
    footer(f, foot, app, "←↑↓→ move · Enter open · / search · 1-5 filter · Tab top buttons · d downloads · u updates · o options · i install file · r rescan · q quit");
}

// ---------------- detail pages ----------------

fn header(f: &mut Frame, area: Rect, icon: Vec<Line<'static>>, lines: Vec<Line<'static>>) {
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(th().dim));
    let inner = block.inner(area);
    f.render_widget(block, area);
    let [ic, _, txt] = Layout::horizontal([
        Constraint::Length(17),
        Constraint::Length(2),
        Constraint::Min(10),
    ])
    .areas(inner);
    f.render_widget(
        Paragraph::new(icon),
        Rect {
            x: ic.x + 1,
            height: ic.height.min(8),
            ..ic
        },
    );
    f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), txt);
}

fn kv(k: &str, v: impl Into<String>) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("{k:<10}"), Style::new().fg(th().dim)),
        Span::raw(v.into()),
    ])
}

fn primary_button(app: &App, id: &str) -> Option<(String, Color)> {
    let j = app.jobs.active_for(id)?;
    let p = j.progress().map(|p| format!(" {p}%")).unwrap_or_default();
    let verb = match j.verb {
        "Install" => "Installing",
        "Update" => "Updating",
        _ => "Uninstalling",
    };
    Some((format!("⟳ {verb}…{p}"), GREY))
}

fn buttons_row(
    f: &mut Frame,
    area: Rect,
    specs: &[(String, Color, u16, Hit)],
    focus: usize,
    hits: &mut Hits,
) {
    let mut x = area.x + 1;
    for (i, (label, bg, w, hit)) in specs.iter().enumerate() {
        if x + w > area.right() {
            break;
        }
        button(
            f,
            Rect {
                x,
                y: area.y,
                width: *w,
                height: 3,
            },
            label,
            *bg,
            i == focus,
            hits,
            *hit,
        );
        x += w + 2;
    }
}

fn body(f: &mut Frame, area: Rect, title: &str, lines: Vec<Line<'static>>, scroll: &mut u16) {
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(th().dim))
        .title(format!(" {title} "));
    let inner = block.inner(area);
    let p = Paragraph::new(lines).wrap(Wrap { trim: false });
    let total = p.line_count(inner.width) as u16;
    *scroll = (*scroll).min(total.saturating_sub(inner.height));
    f.render_widget(p.scroll((*scroll, 0)).block(block), area);
}

fn section(t: &str) -> Line<'static> {
    Line::styled(
        t.to_string(),
        Style::new().fg(th().accent).bold().underlined(),
    )
}

fn draw_detail(f: &mut Frame, area: Rect, app: &mut App, hits: &mut Hits) {
    let [head, btns, main, foot] = Layout::vertical([
        Constraint::Length(10),
        Constraint::Length(3),
        Constraint::Min(3),
        Constraint::Length(1),
    ])
    .areas(area);
    let Some(d) = app.detail.as_ref() else { return };
    let e = &d.entry;
    let icon = match &d.big {
        Some(px) => pixels_to_lines(px),
        None => fallback_lines(&e.name, 16, 8),
    };
    let mut lines = vec![
        Line::styled(e.name.clone(), Style::new().fg(Color::White).bold()),
        Line::from(vec![
            badge(e.kind),
            Span::raw("  "),
            Span::styled(e.summary.clone(), Style::new().fg(th().dim).italic()),
        ]),
        Line::raw(""),
        kv("ID", e.id.clone()),
    ];
    if let Some(u) = app.upd.for_app(e) {
        let from = if u.current.is_empty() {
            String::new()
        } else {
            format!("{} → ", u.current)
        };
        lines.push(Line::from(vec![
            Span::styled(format!("{:<10}", "Update"), Style::new().fg(th().dim)),
            Span::styled(
                format!("{from}{} available", u.new),
                Style::new().fg(Color::Green).bold(),
            ),
            Span::styled("  (u to open Updates)", Style::new().fg(th().dim)),
        ]));
    }
    if let Some(s) = &e.flatpak_scope {
        lines.push(kv("Scope", s.clone()));
    }
    if let Some(p) = &e.appimage_path {
        lines.push(kv("File", p.display().to_string()));
    }
    if !e.exec.is_empty() {
        lines.push(kv("Command", e.exec.clone()));
    }
    if let Some(p) = &e.desktop_path {
        lines.push(kv("Entry", p.display().to_string()));
    }
    header(f, head, icon, lines);

    let (plabel, pcolor) = primary_button(app, &e.id).unwrap_or(("▶  Launch".into(), GREEN));
    let pw = (plabel.width() as u16 + 6).max(16);
    let specs = vec![
        (plabel, pcolor, pw, Hit::BtnPrimary),
        ("✕".to_string(), th().button, 7, Hit::BtnClose),
        ("🗑  Uninstall".to_string(), RED, 17, Hit::BtnUninstall),
    ];
    buttons_row(f, btns, &specs, d.btn, hits);

    let mut text = vec![section("DESCRIPTION")];
    text.extend(d.desc.lines().map(|l| Line::raw(l.to_string())));
    text.push(Line::raw(""));
    text.push(section("MANUAL PAGE"));
    match &d.man {
        Some(m) => text.extend(m.lines().map(|l| Line::raw(l.to_string()))),
        None => text.push(Line::styled(
            "No man page available for this application.",
            Style::new().fg(th().dim).italic(),
        )),
    }
    let d = app.detail.as_mut().unwrap();
    body(f, main, "About", text, &mut d.scroll);
    footer(f, foot, app, "←→/Tab choose button · Enter press · ↑↓ PgUp/PgDn scroll · p permissions · u updates · Esc back");
}

fn draw_hub_detail(f: &mut Frame, area: Rect, app: &mut App, hits: &mut Hits) {
    let [head, btns, main, foot] = Layout::vertical([
        Constraint::Length(10),
        Constraint::Length(3),
        Constraint::Min(3),
        Constraint::Length(1),
    ])
    .areas(area);
    let buttons = app.hub_buttons();
    let Some(d) = app.hub_detail.as_ref() else {
        return;
    };
    let e = &d.entry;
    let installed = app.local_by_id(&e.id).is_some();
    let icon = match &d.big {
        Some(px) => pixels_to_lines(px),
        None => match &e.icon {
            Some(px) => pixels_to_lines(px),
            None => fallback_lines(&e.name, 16, 8),
        },
    };
    let mut lines = vec![
        Line::styled(e.name.clone(), Style::new().fg(Color::White).bold()),
        Line::from(vec![
            if installed {
                Span::styled(
                    " INSTALLED ",
                    Style::new().bg(GREEN).fg(Color::White).bold(),
                )
            } else {
                badge(Kind::Flathub)
            },
            Span::raw("  "),
            Span::styled(e.summary.clone(), Style::new().fg(th().dim).italic()),
        ]),
        Line::raw(""),
        kv("ID", e.id.clone()),
        kv("Installs", format!("{} last month", human(e.hub.downloads))),
    ];
    if let Some(Ok(info)) = &d.info {
        if !info.developer.is_empty() {
            lines.push(kv("Developer", info.developer.clone()));
        }
        if !info.version.is_empty() {
            lines.push(kv("Version", info.version.clone()));
        }
        if !info.license.is_empty() {
            lines.push(kv("License", info.license.clone()));
        }
        if !info.homepage.is_empty() {
            lines.push(kv("Website", info.homepage.clone()));
        }
    }
    header(f, head, icon, lines);

    let (plabel, pcolor) = primary_button(app, &e.id).unwrap_or(if installed {
        ("▶  Launch".into(), GREEN)
    } else {
        ("⬇  Install".into(), GREEN)
    });
    let pw = (plabel.width() as u16 + 6).max(16);
    let specs: Vec<(String, Color, u16, Hit)> = buttons
        .iter()
        .map(|b| match b {
            Hit::BtnPrimary => (plabel.clone(), pcolor, pw, *b),
            Hit::BtnClose => ("✕".to_string(), th().button, 7, *b),
            Hit::BtnUninstall => ("🗑  Uninstall".to_string(), RED, 17, *b),
            _ => ("▣ Screenshots".to_string(), th().tab, 17, *b),
        })
        .collect();
    buttons_row(f, btns, &specs, d.btn.min(buttons.len() - 1), hits);

    let mut text = vec![section("DESCRIPTION")];
    let mut shots_line = Line::styled(
        "Screenshot info couldn't be found.",
        Style::new().fg(th().dim).italic(),
    );
    match &d.info {
        None => text.push(Line::styled(
            "Loading info from Flathub…",
            Style::new().fg(th().dim).italic(),
        )),
        Some(Err(err)) => {
            text.push(Line::styled(
                "Info couldn't be found for this application.",
                Style::new().fg(Color::Yellow),
            ));
            text.push(Line::styled(err.clone(), Style::new().fg(th().dim)));
            if !e.summary.is_empty() {
                text.push(Line::raw(""));
                text.push(Line::raw(e.summary.clone()));
            }
        }
        Some(Ok(info)) => {
            if !info.summary.is_empty() {
                text.push(Line::styled(info.summary.clone(), Style::new().bold()));
                text.push(Line::raw(""));
            }
            text.extend(info.description.lines().map(|l| Line::raw(l.to_string())));
            if !info.screenshots.is_empty() {
                shots_line = if system::which("imgcat").is_some() {
                    Line::from(vec![
                        Span::raw(format!(
                            "{} screenshot(s) available — press ",
                            info.screenshots.len()
                        )),
                        Span::styled("s", Style::new().fg(th().accent).bold()),
                        Span::raw(" or the Screenshots button to view them with imgcat."),
                    ])
                } else {
                    Line::styled(
                        "Screenshot info couldn't be found (imgcat is not installed).",
                        Style::new().fg(th().dim).italic(),
                    )
                };
            }
        }
    }
    if d.info.is_none() {
        shots_line = Line::styled("Loading…", Style::new().fg(th().dim).italic());
    }
    text.push(Line::raw(""));
    text.push(section("SCREENSHOTS"));
    text.push(shots_line);
    let d = app.hub_detail.as_mut().unwrap();
    body(f, main, "Flathub", text, &mut d.scroll);
    footer(
        f,
        foot,
        app,
        "←→/Tab choose button · Enter press · s screenshots · ↑↓ scroll · d downloads · Esc back",
    );
}

// ---------------- flathub browser ----------------

fn draw_flathub(f: &mut Frame, area: Rect, app: &mut App, hits: &mut Hits) {
    // Lay out the category + sort buttons first so the nav bar can grow to fit them.
    let search_w: u16 = 32.min(area.width / 3).max(20);
    let inner_w = area.width.saturating_sub(search_w + 1 + 2);
    let mut nav_items: Vec<(String, Option<usize>, bool)> = Vec::new();
    for (i, (name, _)) in CATEGORIES.iter().enumerate() {
        nav_items.push((
            format!(" {name} "),
            Some(i),
            app.hub.query.is_none() && app.hub.cat == i,
        ));
    }
    nav_items.push(("  Sort:".to_string(), None, false));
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
        nav_items.push((
            format!(" {}{} ", s.label(), arrow),
            Some(CATEGORIES.len() + j),
            app.hub.sort == *s,
        ));
    }
    let mut pos: Vec<(u16, u16, u16)> = Vec::new();
    let (mut x, mut y) = (0u16, 0u16);
    for (label, _, _) in &nav_items {
        let w = label.width() as u16;
        if x > 0 && x + w > inner_w {
            x = 0;
            y += 1;
        }
        pos.push((x, y, w));
        x += w + 1;
    }
    let nav_h = (y + 1 + 2).clamp(4, 6);

    let [top, nav, grid, foot] = Layout::vertical([
        Constraint::Length(3),
        Constraint::Length(nav_h),
        Constraint::Min(3),
        Constraint::Length(1),
    ])
    .areas(area);
    let n = app.hub.items.len();
    let sub = match (&app.hub.query, app.hub.loading) {
        (Some(q), true) => Line::styled(
            format!("searching Flathub for “{q}”…"),
            Style::new().fg(th().dim).italic(),
        ),
        (None, true) => Line::styled(
            "loading from flathub.org…",
            Style::new().fg(th().dim).italic(),
        ),
        (Some(q), false) => Line::styled(
            format!("{n} result(s) for “{q}”"),
            Style::new().fg(th().dim),
        ),
        (None, false) => Line::styled(
            format!("{n} apps in {}", CATEGORIES[app.hub.cat].0),
            Style::new().fg(th().dim),
        ),
    };
    top_bar(
        f,
        top,
        app,
        "app_killer · Flathub",
        sub,
        Some(Hit::TopFlathub),
        hits,
    );

    let [sarea, _, carea] = Layout::horizontal([
        Constraint::Length(search_w),
        Constraint::Length(1),
        Constraint::Min(10),
    ])
    .areas(nav);
    let hint = if let Some(note) = &app.hub.note {
        Line::styled(
            trunc(note, search_w as usize - 2),
            Style::new().fg(Color::Yellow),
        )
    } else if app.hub.searching {
        Line::styled("Enter search · Esc clear", Style::new().fg(th().dim))
    } else if app.hub.query.is_some() {
        Line::styled("Esc clears the search", Style::new().fg(th().dim))
    } else {
        Line::styled("searches all of Flathub", Style::new().fg(th().dim))
    };
    search_box(
        f,
        sarea,
        "Search Flathub",
        &app.hub.search,
        app.hub.searching,
        "Search Flathub…  (/)",
        Some(hint),
        hits,
        Hit::HubSearch,
    );

    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(if app.hub.nav_focus {
            th().accent
        } else {
            th().border
        }))
        .title(Span::styled(" Category ", Style::new().fg(th().dim)));
    let inner = block.inner(carea);
    f.render_widget(block, carea);
    for ((label, idx, active), (x, y, w)) in nav_items.iter().zip(pos) {
        if y >= inner.height {
            continue;
        }
        let r = Rect {
            x: inner.x + x,
            y: inner.y + y,
            width: w.min(inner.width.saturating_sub(x)),
            height: 1,
        };
        let Some(i) = idx else {
            f.render_widget(
                Paragraph::new(Span::styled(label.clone(), Style::new().fg(th().dim))),
                r,
            );
            continue;
        };
        let focused = app.hub.nav_focus && app.hub.nav_idx == *i;
        let mut st = if *active {
            Style::new().bg(th().tab).fg(Color::White).bold()
        } else {
            Style::new().fg(Color::Gray)
        };
        if focused {
            st = st.add_modifier(Modifier::REVERSED | Modifier::UNDERLINED);
        }
        f.render_widget(Paragraph::new(Span::styled(label.clone(), st)), r);
        hits.push((r, Hit::HubNav(*i)));
    }

    if app.hub.loading {
        let msg = if app.hub.query.is_some() {
            "Searching Flathub…"
        } else {
            "Loading applications from Flathub…"
        };
        f.render_widget(
            Paragraph::new(msg)
                .fg(th().dim)
                .alignment(Alignment::Center),
            centered(grid, 50, 1),
        );
    } else if app.hub.error.is_none() && app.hub.items.is_empty() && app.hub.query.is_some() {
        f.render_widget(
            Paragraph::new("No Flathub apps match your search. Press Esc to clear it.")
                .fg(th().dim)
                .alignment(Alignment::Center),
            centered(grid, 60, 1),
        );
    } else if let Some(e) = &app.hub.error {
        let p = Paragraph::new(vec![
            Line::styled(
                "Couldn't reach Flathub.",
                Style::new().fg(Color::Yellow).bold(),
            ),
            Line::styled(e.clone(), Style::new().fg(th().dim)),
            Line::raw(""),
            Line::styled("Press R to retry.", Style::new().fg(th().dim)),
        ])
        .alignment(Alignment::Center)
        .wrap(Wrap { trim: true });
        f.render_widget(p, centered(grid, 70, 5));
    }
    let items: Vec<&AppEntry> = app.hub.items.iter().collect();
    app.hub.sel = app.hub.sel.min(items.len().saturating_sub(1));
    app.hub.cols = draw_grid(
        f,
        grid,
        &items,
        app.hub.sel,
        &mut app.hub.scroll,
        hits,
        Hit::HubCard,
        !app.hub.nav_focus,
    );
    footer(f, foot, app, "←↑↓→ move · Enter details · / search · Tab/↑ nav bar · [ ] category · 1-3 sort · r reverse · R reload · Esc back");
}

// ---------------- downloads ----------------

fn draw_downloads(f: &mut Frame, area: Rect, app: &mut App, hits: &mut Hits) {
    let [top, list, foot] = Layout::vertical([
        Constraint::Length(3),
        Constraint::Min(3),
        Constraint::Length(1),
    ])
    .areas(area);
    let sub = Line::styled(
        format!(
            "{} job(s), {} running",
            app.jobs.list.len(),
            app.jobs.running()
        ),
        Style::new().fg(th().dim),
    );
    top_bar(
        f,
        top,
        app,
        "app_killer · Downloads",
        sub,
        Some(Hit::TopDownloads),
        hits,
    );
    if app.jobs.list.is_empty() {
        f.render_widget(
            Paragraph::new("No downloads or installs yet. Drop a .flatpak file or install something from Flathub.")
                .fg(th().dim)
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
        let r = Rect {
            x: list.x,
            y: list.y + n as u16 * per,
            width: list.width,
            height: per,
        };
        let st = j.status();
        let (icon, col, label) = match &st {
            Status::Running => (
                ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"][tick % 10],
                Color::Yellow,
                "running",
            ),
            Status::Done => ("✔", Color::Green, "done"),
            Status::Failed(_) => ("✘", Color::Red, "failed"),
        };
        let sel = i == app.dl_sel;
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(if sel {
                Style::new().fg(th().accent).bold()
            } else {
                Style::new().fg(th().dim)
            })
            .title(Line::from(vec![
                Span::styled(format!(" {icon} "), Style::new().fg(col).bold()),
                Span::styled(
                    format!("{} ", j.title),
                    Style::new().fg(Color::White).bold(),
                ),
                Span::styled(format!("[{label}] "), Style::new().fg(col)),
            ]));
        let inner = block.inner(r);
        f.render_widget(block, r);
        let sh = j.shared.lock().unwrap();
        let last = sh.log.last().cloned().unwrap_or_default();
        let pct = sh.progress.unwrap_or(0);
        drop(sh);
        let [g, l] = Layout::vertical([Constraint::Length(1), Constraint::Length(1)]).areas(inner);
        let gauge = Gauge::default()
            .gauge_style(
                Style::new()
                    .fg(match st {
                        Status::Failed(_) => RED,
                        Status::Done => GREEN,
                        _ => th().accent,
                    })
                    .bg(th().surface),
            )
            .percent(pct as u16)
            .label(format!("{pct}%"));
        f.render_widget(gauge, g);
        f.render_widget(
            Paragraph::new(Span::styled(
                trunc(&last, l.width as usize),
                Style::new().fg(th().dim),
            )),
            l,
        );
        hits.push((r, Hit::DlRow(i)));
    }
    footer(
        f,
        foot,
        app,
        "↑↓ select · Enter open terminal log · c clear finished · u updates · Esc back",
    );
}

fn draw_joblog(f: &mut Frame, area: Rect, app: &mut App, id: usize) {
    let [head, logr, foot] = Layout::vertical([
        Constraint::Length(3),
        Constraint::Min(3),
        Constraint::Length(1),
    ])
    .areas(area);
    let Some(j) = app.jobs.get(id) else {
        f.render_widget(Paragraph::new("Job not found."), area);
        return;
    };
    let st = j.status();
    let sh = j.shared.lock().unwrap();
    let pct = sh.progress.unwrap_or(0);
    let gauge = Gauge::default()
        .block(
            Block::bordered()
                .border_type(BorderType::Rounded)
                .title(format!(
                    " {} — {} ",
                    j.title,
                    match &st {
                        Status::Running => "running",
                        Status::Done => "done",
                        Status::Failed(_) => "failed",
                    }
                )),
        )
        .gauge_style(
            Style::new()
                .fg(if matches!(st, Status::Failed(_)) {
                    RED
                } else {
                    GREEN
                })
                .bg(th().surface),
        )
        .percent(pct as u16)
        .label(format!("{pct}%"));
    f.render_widget(gauge, head);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .title(" Terminal log ")
        .style(Style::new().bg(th().log_bg).fg(th().log_fg));
    let inner_h = logr.height.saturating_sub(2) as usize;
    let len = sh.log.len();
    let max_start = len.saturating_sub(inner_h);
    let start = match app.log_scroll {
        None => max_start,
        Some(s) => (s as usize).min(max_start),
    };
    let lines: Vec<Line> = sh
        .log
        .iter()
        .skip(start)
        .take(inner_h)
        .map(|l| {
            if l.starts_with("$ ") {
                Line::styled(l.clone(), Style::new().fg(Color::Cyan).bold())
            } else if l.starts_with('✘') || l.to_lowercase().starts_with("error") {
                Line::styled(l.clone(), Style::new().fg(Color::Red))
            } else if l.starts_with('✔') {
                Line::styled(l.clone(), Style::new().fg(Color::Green).bold())
            } else {
                Line::raw(l.clone())
            }
        })
        .collect();
    drop(sh);
    f.render_widget(Paragraph::new(lines).block(block), logr);
    let follow = if app.log_scroll.is_none() {
        "following"
    } else {
        "End to follow"
    };
    footer(
        f,
        foot,
        app,
        &format!("↑↓ PgUp/PgDn scroll · {follow} · Esc back"),
    );
}

// ---------------- updates ----------------

fn draw_updates(f: &mut Frame, area: Rect, app: &mut App, hits: &mut Hits) {
    let notes_h = (app.upd.notes.len() as u16).min(3);
    let [top, status, list, btns, notes, foot] = Layout::vertical([
        Constraint::Length(3),
        Constraint::Length(1),
        Constraint::Min(3),
        Constraint::Length(3),
        Constraint::Length(notes_h),
        Constraint::Length(1),
    ])
    .areas(area);
    let n = app.upd.items.len();
    let picked = app.upd.items.iter().filter(|u| u.selected).count();
    let sub = if app.upd.checking {
        Line::styled("checking for updates…", Style::new().fg(th().dim).italic())
    } else if n == 0 && app.upd.checked_at.is_some() {
        Line::styled("everything is up to date ✔", Style::new().fg(Color::Green))
    } else {
        Line::styled(
            format!("{n} update(s) available · {picked} selected"),
            Style::new().fg(th().dim),
        )
    };
    top_bar(
        f,
        top,
        app,
        "app_killer · Updates",
        sub,
        Some(Hit::TopUpdates),
        hits,
    );

    let when = match app.upd.checked_at {
        Some(t) if t.elapsed().as_secs() < 60 => "just now".to_string(),
        Some(t) => format!("{} min ago", t.elapsed().as_secs() / 60),
        None => "never".to_string(),
    };
    let srcs = if app.upd.sources.is_empty() {
        "—".to_string()
    } else {
        app.upd.sources.join(", ")
    };
    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(" Checked: ", Style::new().fg(th().dim)),
            Span::raw(when),
            Span::styled("   Sources: ", Style::new().fg(th().dim)),
            Span::raw(trunc(&srcs, status.width.saturating_sub(40) as usize)),
        ])),
        status,
    );

    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(th().border))
        .title(" Available updates ");
    let inner = block.inner(list);
    f.render_widget(block, list);
    if n == 0 {
        let msg = if app.upd.checking {
            "Checking Flatpak, system packages and Snaps…"
        } else if app.upd.checked_at.is_some() {
            "No updates available. Press r to check again."
        } else {
            "Press r to check for updates."
        };
        f.render_widget(
            Paragraph::new(msg)
                .fg(th().dim)
                .alignment(Alignment::Center),
            centered(inner, 60, 1),
        );
    }
    let vis = inner.height as usize;
    app.upd.sel = app.upd.sel.min(n.saturating_sub(1));
    if app.upd.sel < app.upd.scroll {
        app.upd.scroll = app.upd.sel;
    }
    if vis > 0 && app.upd.sel >= app.upd.scroll + vis {
        app.upd.scroll = app.upd.sel + 1 - vis;
    }
    let name_w = (inner.width as usize).saturating_sub(60).clamp(16, 40);
    for (row, (i, u)) in app
        .upd
        .items
        .iter()
        .enumerate()
        .skip(app.upd.scroll)
        .take(vis)
        .enumerate()
    {
        let r = Rect {
            x: inner.x,
            y: inner.y + row as u16,
            width: inner.width,
            height: 1,
        };
        let check = if u.selected {
            Span::styled(" [✔] ", Style::new().fg(Color::Green).bold())
        } else {
            Span::raw(" [ ] ")
        };
        let src = format!(" {:<7} ", u.source.label());
        let cur = if u.current.is_empty() {
            "?".to_string()
        } else {
            trunc(&u.current, 18)
        };
        let mut line = Line::from(vec![
            check,
            Span::styled(
                format!("{:<w$} ", trunc(&u.name, name_w), w = name_w),
                Style::new().fg(Color::White).bold(),
            ),
            Span::styled(
                src,
                Style::new().bg(u.source.color()).fg(Color::White).bold(),
            ),
            Span::styled(format!("  {cur:>18} → "), Style::new().fg(th().dim)),
            Span::styled(trunc(&u.new, 18), Style::new().fg(Color::Green).bold()),
            Span::styled(
                if u.scope.is_empty() {
                    String::new()
                } else {
                    format!("  ({})", u.scope)
                },
                Style::new().fg(th().dim),
            ),
        ]);
        if i == app.upd.sel {
            line = line.style(Style::new().bg(th().sel_bg));
        }
        f.render_widget(
            Paragraph::new(line).style(if i == app.upd.sel {
                Style::new().bg(th().sel_bg)
            } else {
                Style::new()
            }),
            r,
        );
        hits.push((r, Hit::UpdRow(i)));
    }

    let check_label = if app.upd.checking {
        "⟳ Checking…"
    } else {
        "⟳ Check again"
    };
    let sel_label = if picked > 0 {
        format!("⬆ Update selected ({picked})")
    } else {
        "⬆ Update highlighted".to_string()
    };
    let mut specs: Vec<(String, Color, u16, Hit)> = vec![
        (check_label.to_string(), th().button, 17, Hit::BtnUpdCheck),
        (
            sel_label.clone(),
            GREEN,
            sel_label.width() as u16 + 6,
            Hit::BtnUpdSelected,
        ),
        ("⬆ Update all".to_string(), GREEN, 16, Hit::BtnUpdAll),
    ];
    if crate::updates::refresh_command().is_some() {
        specs.push((
            "Refresh lists (sudo)".to_string(),
            th().button,
            24,
            Hit::BtnUpdRefresh,
        ));
    }
    buttons_row(f, btns, &specs, usize::MAX, hits);
    let note_lines: Vec<Line> = app
        .upd
        .notes
        .iter()
        .take(3)
        .map(|n| Line::styled(format!(" ⓘ {n}"), Style::new().fg(th().dim)))
        .collect();
    f.render_widget(Paragraph::new(note_lines), notes);
    footer(f, foot, app, "↑↓ move · Space select · a select all · Enter update selected · U update all · r check again · R refresh lists · Esc back");
}

// ---------------- options ----------------

fn draw_options(f: &mut Frame, area: Rect, app: &mut App, hits: &mut Hits) {
    let [main, foot] = Layout::vertical([Constraint::Min(3), Constraint::Length(1)]).areas(area);
    let r = centered(main, 74, 21);
    clear(f, r);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .title(" ⚙ Options ")
        .border_style(Style::new().fg(th().accent));
    let inner = block.inner(r);
    f.render_widget(block, r);
    let mut y = inner.y;
    let row =
        |f: &mut Frame, hits: &mut Hits, idx: Option<usize>, line: Line<'static>, y: &mut u16| {
            let rr = Rect {
                x: inner.x + 1,
                y: *y,
                width: inner.width.saturating_sub(2),
                height: 1,
            };
            let mut p = Paragraph::new(line);
            if let Some(i) = idx {
                if app.opts.row == i {
                    p = p.style(Style::new().bg(th().sel_bg));
                }
                hits.push((rr, Hit::OptRow(i)));
            }
            f.render_widget(p, rr);
            *y += 1;
        };
    let cb = |on: bool| {
        if on {
            Span::styled("[✔] ", Style::new().fg(Color::Green).bold())
        } else {
            Span::raw("[ ] ")
        }
    };
    row(f, hits, None, section("GENERAL"), &mut y);
    row(
        f,
        hits,
        Some(0),
        Line::from(vec![
            cb(app.cfg.flathub_enabled),
            Span::raw("Enable Flathub integration "),
            Span::styled("(connects to flathub.org)", Style::new().fg(th().dim)),
        ]),
        &mut y,
    );
    let cur = theme::index_of(&app.cfg.theme);
    let mut tl = vec![
        Span::raw("    Color theme   "),
        Span::styled("‹ ", Style::new().fg(th().dim)),
    ];
    tl.push(Span::styled(
        format!(" {:<8}", THEMES[cur].name),
        Style::new().fg(th().accent).bold(),
    ));
    tl.push(Span::styled(" ›  ", Style::new().fg(th().dim)));
    for (i, th) in THEMES.iter().enumerate() {
        let mark = if i == cur { "◆" } else { "■" };
        tl.push(Span::styled(
            format!("{mark}{mark}"),
            Style::new().fg(th.accent).bg(th.bg),
        ));
        tl.push(Span::raw(" "));
    }
    row(f, hits, Some(OPT_THEME), Line::from(tl), &mut y);
    row(
        f,
        hits,
        Some(OPT_AUTOUPDATE),
        Line::from(vec![
            cb(app.cfg.check_updates_on_startup),
            Span::raw("Check for updates when app_killer starts"),
        ]),
        &mut y,
    );
    y += 1;
    row(f, hits, None, section("APP PERMISSIONS"), &mut y);
    match (&app.opts.target, &app.opts.current) {
        (None, _) => row(
            f,
            hits,
            None,
            Line::styled(
                "No app selected — open Options from an app to manage it.",
                Style::new().fg(th().dim),
            ),
            &mut y,
        ),
        (Some(t), None) => {
            row(
                f,
                hits,
                None,
                Line::from(vec![Span::raw(format!("{}  ", t.name)), badge(t.kind)]),
                &mut y,
            );
            row(
                f,
                hits,
                None,
                Line::styled(
                    format!(
                        "{} apps aren't sandboxed, so file/network access can't be adjusted.",
                        t.kind.label().to_lowercase()
                    ),
                    Style::new().fg(th().dim),
                ),
                &mut y,
            );
        }
        (Some(t), Some(Err(e))) => {
            row(
                f,
                hits,
                None,
                Line::from(vec![Span::raw(format!("{}  ", t.name)), badge(t.kind)]),
                &mut y,
            );
            row(
                f,
                hits,
                None,
                Line::styled(
                    format!("Couldn't read permissions: {e}"),
                    Style::new().fg(Color::Yellow),
                ),
                &mut y,
            );
        }
        (Some(t), Some(Ok(cur))) => {
            let cur = *cur;
            row(
                f,
                hits,
                None,
                Line::from(vec![
                    Span::raw(format!("{} ({})  ", t.name, t.id)),
                    badge(t.kind),
                ]),
                &mut y,
            );
            for (i, (label, _)) in PERMS.iter().enumerate() {
                let on = app.opts.desired[i];
                let changed = on != cur[i];
                row(
                    f,
                    hits,
                    Some(i + OPT_PERM0),
                    Line::from(vec![
                        Span::raw("  "),
                        cb(on),
                        Span::raw(label.to_string()),
                        Span::styled(
                            if changed { "  (changed)" } else { "" },
                            Style::new().fg(Color::Yellow),
                        ),
                    ]),
                    &mut y,
                );
            }
            y += 1;
            let btn_st = if app.opts.row == OPT_APPLY {
                Style::new().bg(GREEN).fg(Color::White).bold()
            } else {
                Style::new().bg(th().sel_bg).fg(Color::White)
            };
            row(
                f,
                hits,
                Some(OPT_APPLY),
                Line::from(vec![
                    Span::raw("  "),
                    Span::styled("  ✔ Apply permission changes  ", btn_st),
                ]),
                &mut y,
            );
            row(
                f,
                hits,
                None,
                Line::styled(
                    "  Changes are stored as user overrides (flatpak override --user).",
                    Style::new().fg(th().dim),
                ),
                &mut y,
            );
        }
    }
    footer(f, foot, app, "↑↓ select · Space/Enter toggle · ←→ change theme · a apply · Esc back (settings save automatically)");
}

// ---------------- modals ----------------

fn draw_modal(f: &mut Frame, area: Rect, app: &mut App, hits: &mut Hits) {
    match &app.modal {
        Modal::None => {}
        Modal::Message { title, body } => {
            let h = Paragraph::new(body.clone())
                .wrap(Wrap { trim: false })
                .line_count(62) as u16
                + 6;
            let r = centered(area, 64, h);
            clear(f, r);
            let block = Block::bordered()
                .border_type(BorderType::Rounded)
                .title(format!(" {title} "))
                .border_style(Style::new().fg(Color::Yellow));
            let inner = block.inner(r);
            f.render_widget(block, r);
            f.render_widget(
                Paragraph::new(body.clone()).wrap(Wrap { trim: false }),
                Rect {
                    height: inner.height.saturating_sub(3),
                    ..inner
                },
            );
            let b = Rect {
                x: inner.x + inner.width.saturating_sub(10) / 2,
                y: inner.bottom().saturating_sub(3),
                width: 10,
                height: 3,
            };
            button(f, b, "OK", GREY, true, hits, Hit::ModalNo);
        }
        Modal::Confirm {
            title,
            body,
            yes,
            action,
        } => {
            let yes_bg = if matches!(action, Confirmed::Update(_)) {
                GREEN
            } else {
                RED
            };
            let h = Paragraph::new(body.clone())
                .wrap(Wrap { trim: false })
                .line_count(70) as u16
                + 7;
            let r = centered(area, 72, h);
            clear(f, r);
            let block = Block::bordered()
                .border_type(BorderType::Rounded)
                .title(format!(" {title} "))
                .border_style(Style::new().fg(yes_bg));
            let inner = block.inner(r);
            f.render_widget(block, r);
            f.render_widget(
                Paragraph::new(body.clone()).wrap(Wrap { trim: false }),
                Rect {
                    height: inner.height.saturating_sub(3),
                    ..inner
                },
            );
            let y = inner.bottom().saturating_sub(3);
            button(
                f,
                Rect {
                    x: inner.x + 2,
                    y,
                    width: 26,
                    height: 3,
                },
                yes,
                yes_bg,
                true,
                hits,
                Hit::ModalYes,
            );
            button(
                f,
                Rect {
                    x: inner.x + 30,
                    y,
                    width: 16,
                    height: 3,
                },
                "Cancel (n)",
                GREY,
                false,
                hits,
                Hit::ModalNo,
            );
        }
        Modal::PathInput(buf) => {
            let r = centered(area, 72, 8);
            clear(f, r);
            let block = Block::bordered()
                .border_type(BorderType::Rounded)
                .title(" Install a Flatpak file ")
                .border_style(Style::new().fg(th().accent));
            let inner = block.inner(r);
            f.render_widget(block, r);
            let lines = vec![
                Line::raw("Drag a .flatpak / .flatpakref file onto this window, or type its path:"),
                Line::raw(""),
                Line::from(vec![
                    Span::styled(" › ", Style::new().fg(th().accent)),
                    Span::styled(format!("{buf}▏"), Style::new().fg(Color::Yellow)),
                ]),
                Line::raw(""),
                Line::styled("Enter continue · Esc cancel", Style::new().fg(th().dim)),
            ];
            f.render_widget(Paragraph::new(lines), inner);
        }
        Modal::Install(form) => {
            let r = centered(area, 78, 22);
            clear(f, r);
            let block = Block::bordered()
                .border_type(BorderType::Rounded)
                .title(" ⬇ Install Flatpak ")
                .border_style(Style::new().fg(th().accent));
            let inner = block.inner(r);
            f.render_widget(block, r);
            let mut y = inner.y;
            let w = inner.width.saturating_sub(2);
            let put = |f: &mut Frame, y: &mut u16, line: Line<'static>, hl: bool| -> Rect {
                let rr = Rect {
                    x: inner.x + 1,
                    y: *y,
                    width: w,
                    height: 1,
                };
                let mut p = Paragraph::new(line);
                if hl {
                    p = p.style(Style::new().bg(th().sel_bg));
                }
                f.render_widget(p, rr);
                *y += 1;
                rr
            };
            put(
                f,
                &mut y,
                Line::styled(
                    trunc(&form.source.describe(), w as usize),
                    Style::new().fg(Color::White).bold(),
                ),
                false,
            );
            if matches!(form.source, InstallSource::Bundle(_)) {
                put(
                    f,
                    &mut y,
                    Line::styled(
                        "Bundles may pull their runtime from Flathub automatically.",
                        Style::new().fg(th().dim),
                    ),
                    false,
                );
            } else {
                y += 1;
            }
            y += 1;
            put(f, &mut y, section("INSTALL LOCATION"), false);
            let home_fp = dirs::data_dir()
                .map(|d| d.join("flatpak").display().to_string())
                .unwrap_or_default();
            let opts = [
                format!("User      {home_fp}"),
                "System    /var/lib/flatpak  (may ask for admin password)".to_string(),
                String::new(),
            ];
            for (i, o) in opts.iter().enumerate() {
                let radio = if form.scope == i {
                    Span::styled("(●) ", Style::new().fg(Color::Green).bold())
                } else {
                    Span::raw("( ) ")
                };
                let line = if i == 2 {
                    let field = if form.editing {
                        format!("{}▏", form.custom)
                    } else {
                        form.custom.clone()
                    };
                    Line::from(vec![
                        radio,
                        Span::raw("Custom    "),
                        Span::styled(
                            format!(" {} ", trunc(&field, (w as usize).saturating_sub(36))),
                            Style::new().bg(th().surface).fg(Color::Yellow),
                        ),
                        Span::styled(
                            if form.editing {
                                "  (Enter to finish)"
                            } else {
                                "  (Enter to edit)"
                            },
                            Style::new().fg(th().dim),
                        ),
                    ])
                } else {
                    Line::from(vec![radio, Span::raw(o.clone())])
                };
                let rr = put(f, &mut y, line, form.row == i);
                hits.push((rr, Hit::FormRow(i)));
            }
            y += 1;
            put(f, &mut y, section("PERMISSIONS"), false);
            for (i, (label, _)) in PERMS.iter().enumerate() {
                let v = form.perms[i];
                let state = match v {
                    None => Span::styled(" app default ", Style::new().fg(th().dim)),
                    Some(true) => Span::styled(
                        "   allow     ",
                        Style::new().fg(Color::Black).bg(Color::Green).bold(),
                    ),
                    Some(false) => Span::styled(
                        "   deny      ",
                        Style::new().fg(Color::White).bg(RED).bold(),
                    ),
                };
                let line = Line::from(vec![
                    Span::raw(format!("    {label:<28}")),
                    Span::raw("‹"),
                    state,
                    Span::raw("›"),
                ]);
                let rr = put(f, &mut y, line, form.row == i + 3);
                hits.push((rr, Hit::FormRow(i + 3)));
            }
            y += 1;
            let by = y.min(inner.bottom().saturating_sub(3));
            button(
                f,
                Rect {
                    x: inner.x + 2,
                    y: by,
                    width: 16,
                    height: 3,
                },
                "⬇  Install",
                GREEN,
                form.row == 7,
                hits,
                Hit::FormRow(7),
            );
            button(
                f,
                Rect {
                    x: inner.x + 20,
                    y: by,
                    width: 12,
                    height: 3,
                },
                "Cancel",
                GREY,
                form.row == 8,
                hits,
                Hit::FormRow(8),
            );
            let hint = Rect {
                x: inner.x + 34,
                y: by + 1,
                width: inner.width.saturating_sub(35),
                height: 1,
            };
            f.render_widget(
                Paragraph::new(Span::styled(
                    "↑↓ move · Space toggle · i install",
                    Style::new().fg(th().dim),
                )),
                hint,
            );
        }
    }
    let _ = Borders::ALL;
}
