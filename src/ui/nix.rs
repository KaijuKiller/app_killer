// SPDX-License-Identifier: MIT OR Apache-2.0
//! Drawing the NixOS packages screen and its install dialog.
use super::*;
use crate::app::NixForm;
use crate::nixos::Pkg;

const NIX_BLUE: Color = Color::Rgb(82, 119, 195);

pub(super) fn draw_nix(f: &mut Frame, area: Rect, app: &mut App, hits: &mut Hits) {
    let t = th();
    let (top, body, status, hints) = frame_rows(area);
    let rows = app.nix.rows();
    let n = rows.len();
    let setup = app.nixos.clone();
    let info = match (&app.nix.query, app.nix.loading) {
        (Some(q), true) => format!("searching nixpkgs for “{q}”…"),
        (Some(q), false) => format!("{n} package(s) for “{q}”"),
        (None, _) => "your installed packages".to_string(),
    };
    top_bar(
        f,
        top,
        app,
        &[("◂ Back", Some(Hit::Back)), ("NixOS packages", None)],
        &info,
        Some(Hit::TopNix),
        hits,
    );

    // Search field and setup state.
    fill(
        f,
        Rect::new(body.x, body.y, body.width, 1),
        Style::new().bg(t.dark),
    );
    let search_w = (body.width / 2).clamp(24, 56);
    let field = if app.nix.searching {
        Span::styled(
            format!("{}▏", app.nix.search),
            Style::new().bg(t.surface).fg(t.white).add_modifier(BOLD),
        )
    } else if app.nix.search.is_empty() {
        Span::styled(
            "Press / to search nixpkgs…",
            Style::new().bg(t.surface).fg(t.dim),
        )
    } else {
        Span::styled(
            app.nix.search.clone(),
            Style::new().bg(t.surface).fg(t.white).add_modifier(BOLD),
        )
    };
    let sr = Rect::new(body.x + 1, body.y, search_w, 1);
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
    hits.push((sr, Hit::NixSearch));
    let ready = setup.as_ref().is_some_and(|s| s.system_ready());
    let state = match &setup {
        Some(s) if ready => Span::styled(
            format!("✔ {} · {} config", s.channel, s.mode()),
            Style::new().bg(t.dark).fg(t.ok),
        ),
        Some(s) => Span::styled(
            format!("{} · for everyone needs setup (s)", s.channel),
            Style::new().bg(t.dark).fg(t.bright).add_modifier(BOLD),
        ),
        None => Span::raw(""),
    };
    let sw = state.content.width() as u16;
    if sr.right() + 2 + sw < body.right() {
        line_at(f, body.right() - sw - 1, body.y, sw, Line::from(state));
    }

    let label = if app.nix.query.is_some() {
        "Packages"
    } else {
        "Installed packages"
    };
    let source = if app.nix.query.is_some() {
        if app.cfg.nix_search_local {
            "from this computer (nix search)"
        } else {
            "from search.nixos.org"
        }
    } else {
        "for everyone by app_killer, and your own Nix profile"
    };
    section(
        f,
        Rect::new(body.x, body.y + 2, body.width, 1),
        label,
        source,
    );

    // The list, with the selected package's details under it.
    let detail_h: u16 = 5;
    let list = Rect::new(
        body.x + 1,
        body.y + 3,
        body.width.saturating_sub(2),
        body.height.saturating_sub(4 + detail_h),
    );
    let msg = if app.nix.loading {
        Some(if app.cfg.nix_search_local {
            "Searching with nix search… the first search on this computer can take a minute."
                .to_string()
        } else {
            "Searching search.nixos.org…".to_string()
        })
    } else if let Some(e) = &app.nix.error {
        Some(format!("Search failed: {e}"))
    } else if n == 0 && app.nix.query.is_some() {
        Some("No packages found.".into())
    } else if n == 0 && app.nix.installed.is_none() {
        Some("Loading…".into())
    } else if n == 0 {
        Some("Nothing installed yet. Press / to search nixpkgs, then Enter on a package to install it.".into())
    } else {
        None
    };
    if let Some(m) = msg {
        f.render_widget(
            Paragraph::new(m)
                .style(st(t.dim))
                .alignment(Alignment::Center)
                .wrap(Wrap { trim: true }),
            centered(list, 70, 2),
        );
    }
    let vis = list.height as usize;
    app.nix.sel = app.nix.sel.min(n.saturating_sub(1));
    if app.nix.sel < app.nix.scroll {
        app.nix.scroll = app.nix.sel;
    }
    if vis > 0 && app.nix.sel >= app.nix.scroll + vis {
        app.nix.scroll = app.nix.sel + 1 - vis;
    }
    let name_w = (list.width as usize / 3).clamp(14, 36);
    for (r, (i, p)) in rows
        .iter()
        .enumerate()
        .skip(app.nix.scroll)
        .take(vis)
        .enumerate()
    {
        let rr = Rect::new(list.x, list.y + r as u16, list.width, 1);
        let sel = i == app.nix.sel;
        let mut spans = vec![
            marker(sel),
            Span::styled(
                format!("{:<w$} ", trunc(&p.attr, name_w), w = name_w),
                st(t.white).add_modifier(BOLD),
            ),
            Span::styled(format!("{:<12} ", trunc(&p.version, 12)), st(t.dim)),
        ];
        let mut used = 2 + name_w + 1 + 13;
        if let Some(s) = app.nix.state_of(p) {
            let b = format!("[{s}] ");
            used += b.width();
            spans.push(Span::styled(b, st(NIX_BLUE).add_modifier(BOLD)));
        }
        if p.unfree {
            used += 9;
            spans.push(Span::styled("[unfree] ", st(t.bright)));
        }
        spans.push(Span::styled(
            trunc(&p.description, (list.width as usize).saturating_sub(used)),
            st(t.fg),
        ));
        row(f, rr, sel, Line::from(spans), hits, Some(Hit::NixRow(i)));
    }

    // Details of the selected package.
    let dy = list.bottom();
    let dr = Rect::new(body.x, dy, body.width, detail_h);
    fill(f, dr, Style::new().bg(t.bg));
    if let Some(p) = rows.get(app.nix.sel) {
        section(f, Rect::new(dr.x, dr.y, dr.width, 1), &p.attr, &p.license);
        let mut lines: Vec<Line> = Vec::new();
        let text = if p.long_description.is_empty() {
            p.description.clone()
        } else {
            p.long_description.replace('\n', " ")
        };
        if !text.is_empty() {
            lines.push(Line::styled(text, st(t.fg)));
        }
        let mut extra = vec![];
        if !p.homepage.is_empty() {
            extra.push(Span::styled(p.homepage.clone(), st(t.dim)));
        }
        if !p.programs.is_empty() {
            extra.push(Span::styled(
                format!(
                    "{}runs as: {}",
                    if extra.is_empty() { "" } else { "  ·  " },
                    p.programs
                        .iter()
                        .take(6)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(" ")
                ),
                st(t.dim),
            ));
        }
        let action = match app.nix.state_of(p) {
            Some(_) => "Enter: remove",
            None => "Enter: install",
        };
        extra.push(Span::styled(
            format!("{}{action}", if extra.is_empty() { "" } else { "  ·  " }),
            st(t.accent).add_modifier(BOLD),
        ));
        f.render_widget(
            Paragraph::new(lines).wrap(Wrap { trim: true }),
            Rect::new(dr.x + 1, dr.y + 1, dr.width.saturating_sub(2), 3),
        );
        line_at(
            f,
            dr.x + 1,
            dr.y + 4,
            dr.width.saturating_sub(2),
            Line::from(extra),
        );
    }
    if let Some(note) = &app.nix.note {
        line_at(
            f,
            list.x,
            list.bottom().saturating_sub(1),
            list.width,
            Line::styled(format!("ⓘ {note}"), st(t.dim)),
        );
    }

    let (everyone, mine) = app
        .nix
        .installed
        .as_ref()
        .map(|i| (i.list.packages.len(), i.profile.len()))
        .unwrap_or((0, 0));
    status_row(
        f,
        status,
        app,
        &[
            (format!("{everyone} for everyone"), None),
            (format!("{mine} just for you"), None),
            (
                "Search".into(),
                Some(
                    if app.cfg.nix_search_local {
                        "nix search"
                    } else {
                        "search.nixos.org"
                    }
                    .into(),
                ),
            ),
        ],
    );
    hint_row(
        f,
        hints,
        "nixos",
        &[
            ("/", "Search"),
            ("↑↓", "Move"),
            ("Enter", "Install / remove"),
            ("x", "Remove"),
            ("s", "Setup"),
            ("r", "Reload"),
            ("Esc", "Back"),
        ],
    );
}

fn pkg_title(p: &Pkg) -> String {
    if p.version.is_empty() {
        p.attr.clone()
    } else {
        format!("{} {}", p.attr, p.version)
    }
}

pub(super) fn draw_nix_form(f: &mut Frame, area: Rect, form: &NixForm, app: &App, hits: &mut Hits) {
    let t = th();
    let p = &form.pkg;
    let inner = popup(f, area, 78, 20, "Install from nixpkgs", t.border);
    let x = inner.x + 1;
    let w = inner.width.saturating_sub(2);
    let mut y = inner.y + 1;
    line_at(
        f,
        x,
        y,
        w,
        Line::styled(pkg_title(p), st(t.bright).add_modifier(BOLD)),
    );
    y += 1;
    line_at(
        f,
        x,
        y,
        w,
        Line::styled(trunc(&p.description, w as usize), st(t.fg)),
    );
    y += 1;
    if p.unfree {
        line_at(
            f,
            x,
            y,
            w,
            Line::styled(
                trunc(
                    &format!(
                        "Its license isn't free ({}). Installing it allows this one package.",
                        if p.license.is_empty() {
                            "unfree"
                        } else {
                            &p.license
                        }
                    ),
                    w as usize,
                ),
                st(t.bright),
            ),
        );
    } else if !p.license.is_empty() {
        line_at(
            f,
            x,
            y,
            w,
            Line::styled(
                trunc(&format!("License: {}", p.license), w as usize),
                st(t.dim),
            ),
        );
    }
    y += 2;
    section(f, Rect::new(x, y, w, 1), "Install for", "");
    y += 1;
    let channel = app
        .nixos
        .as_ref()
        .map(|s| s.channel.clone())
        .unwrap_or_default();
    for i in 0..2 {
        let on = (i == 0) == form.everyone;
        let radio = if on {
            Span::styled("(●) ", st(t.accent).add_modifier(BOLD))
        } else {
            Span::styled("( ) ", st(t.dim))
        };
        let mut spans = vec![marker(form.row == i), radio];
        if i == 0 {
            let style = if form.system_ok {
                st(t.white)
            } else {
                st(t.line)
            };
            spans.push(Span::styled("Everyone (system-wide)  ", style));
            spans.push(Span::styled(
                if form.system_ok {
                    "rebuilds NixOS; asks for your password".to_string()
                } else {
                    "needs a one-time setup — Enter for how".to_string()
                },
                st(t.dim),
            ));
        } else {
            spans.push(Span::styled("Just me                 ", st(t.white)));
            spans.push(Span::styled(
                "your Nix profile; no password needed",
                st(t.dim),
            ));
        }
        row(
            f,
            Rect::new(x, y, w, 1),
            form.row == i,
            Line::from(spans),
            hits,
            Some(Hit::NixFormRow(i)),
        );
        y += 1;
    }
    y += 1;
    let how = if form.everyone {
        format!(
            "app_killer adds {} to its package list in /etc/nixos and runs nixos-rebuild switch. Remove it here any time.",
            p.attr
        )
    } else {
        format!(
            "Runs nix profile add nixpkgs#{} in the background ({}). Remove it here any time.",
            p.attr,
            if channel.is_empty() {
                "nixpkgs".into()
            } else {
                format!("your nixpkgs; the system follows {channel}")
            }
        )
    };
    f.render_widget(
        Paragraph::new(how)
            .style(st(t.dim))
            .wrap(Wrap { trim: true }),
        Rect::new(x, y, w, 2),
    );
    let by = inner.bottom().saturating_sub(3);
    button(
        f,
        Rect::new(x, by, 22, 3),
        "⬇  INSTALL (i)",
        primary_style(),
        form.row == 2,
        hits,
        Hit::NixFormRow(2),
    );
    button(
        f,
        Rect::new(x + 24, by, 16, 3),
        "Cancel (n)",
        outline_style(t.fg),
        form.row == 3,
        hits,
        Hit::NixFormRow(3),
    );
}
