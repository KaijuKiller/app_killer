// SPDX-License-Identifier: MIT OR Apache-2.0
//! app_killer — a terminal application browser for native packages,
//! AppImages, Snaps and Flatpaks, with optional Flathub integration.
mod app;
mod config;
mod flathub;
mod github;
mod graphics;
mod icons;
mod jobs;
mod model;
mod nixos;
mod scan;
mod system;
mod theme;
mod ui;
mod updates;

use app::{App, Suspend};
use crossterm::event::{
    self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    Event, KeyEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use ratatui_image::picker::ProtocolType;
use std::io::{self, BufRead, Stdout, Write};
use std::process::Command;
use std::time::Duration;

type Term = Terminal<CrosstermBackend<Stdout>>;

fn enter() -> io::Result<()> {
    enable_raw_mode()?;
    execute!(
        io::stdout(),
        EnterAlternateScreen,
        EnableMouseCapture,
        EnableBracketedPaste
    )
}

fn leave() -> io::Result<()> {
    disable_raw_mode()?;
    execute!(
        io::stdout(),
        DisableBracketedPaste,
        DisableMouseCapture,
        LeaveAlternateScreen,
        crossterm::cursor::Show
    )
}

fn wait_enter() {
    print!("\n\x1b[1mPress Enter to return to app_killer…\x1b[0m");
    let _ = io::stdout().flush();
    let _ = io::stdin().lock().read_line(&mut String::new());
}

/// Runs something that needs the real terminal (sudo prompts, imgcat).
fn run_suspended(s: Suspend) -> bool {
    match s {
        Suspend::Shell { cmd, title } => {
            println!("\n\x1b[1;36m== app_killer: {title} ==\x1b[0m\n$ {cmd}\n");
            match Command::new("sh").arg("-c").arg(&cmd).status() {
                Ok(st) if st.success() => println!("\n\x1b[32m✔ done\x1b[0m"),
                Ok(st) => println!("\n\x1b[31m✘ exited with {st}\x1b[0m"),
                Err(e) => println!("\n\x1b[31m✘ {e}\x1b[0m"),
            }
            wait_enter();
            true
        }
        Suspend::Run { argv, env, title } => {
            // A terminal app takes over the terminal until it exits.
            match Command::new(&argv[0]).args(&argv[1..]).envs(env).status() {
                Ok(st) if st.success() => {}
                Ok(st) => {
                    println!("\n\x1b[31m✘ {title} exited with {st}\x1b[0m");
                    wait_enter();
                }
                Err(e) => {
                    println!("\n\x1b[31m✘ couldn't start {title}: {e}\x1b[0m");
                    wait_enter();
                }
            }
            false
        }
        Suspend::Screenshots { name, urls } => {
            println!("\n\x1b[1;36m== Screenshots: {name} ==\x1b[0m\n");
            for (i, u) in urls.iter().take(8).enumerate() {
                println!("\x1b[1m[{}/{}]\x1b[0m {u}", i + 1, urls.len());
                match flathub::download_cached(u) {
                    Some(p) => {
                        let _ = Command::new("imgcat").arg(&p).status();
                    }
                    None => println!("  (screenshot couldn't be downloaded)"),
                }
                println!();
            }
            wait_enter();
            false
        }
    }
}

fn run(term: &mut Term, app: &mut App) -> io::Result<()> {
    loop {
        app.tick();
        let had_images = std::mem::take(&mut app.gfx_rects);
        term.draw(|f| ui::draw(f, app))?;
        // Sixel and iTerm2 images stay on screen until something paints over them, which
        // ratatui's diffing doesn't always do. Kitty-style images are tied to their cells.
        let sticky = app
            .gfx
            .as_ref()
            .is_some_and(|p| p.protocol_type() != ProtocolType::Kitty);
        if sticky && !had_images.is_empty() && had_images != app.gfx_rects {
            app.gfx_rects.clear();
            term.clear()?;
            term.draw(|f| ui::draw(f, app))?;
        }
        app.load_images();
        if event::poll(Duration::from_millis(100))? {
            match event::read()? {
                Event::Key(k) if k.kind == KeyEventKind::Press => app.on_key(k),
                Event::Mouse(m) => app.on_mouse(m),
                Event::Paste(s) => app.on_paste(&s),
                _ => {}
            }
        }
        if let Some(s) = app.suspend.take() {
            leave()?;
            let rescan = run_suspended(s);
            enter()?;
            term.clear()?;
            // Another program had the screen: send images again.
            app.images.resend();
            if rescan {
                app.after_external_change();
            }
        }
        if app.quit {
            return Ok(());
        }
    }
}

const HELP: &str = "\
app_killer — a terminal application browser for native packages, Flatpaks,
AppImages and Snaps.

Usage: app_killer [--help | --version]

Run it with no arguments to open the browser. See `man app_killer` for keys,
files and environment variables.";

fn main() -> io::Result<()> {
    if let Some(a) = std::env::args().nth(1) {
        match a.as_str() {
            "-V" | "--version" => println!("app_killer {}", env!("CARGO_PKG_VERSION")),
            "-h" | "--help" => println!("{HELP}"),
            // Run by app_killer itself with sudo (see nixos.rs).
            "--nixos-apply" => match std::env::args().nth(2) {
                Some(f) => std::process::exit(nixos::apply_main(&f)),
                None => std::process::exit(2),
            },
            "--nixos-setup" => std::process::exit(nixos::setup_main()),
            _ => {
                eprintln!("app_killer: unknown argument '{a}'\n\n{HELP}");
                std::process::exit(2);
            }
        }
        return Ok(());
    }
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = leave();
        hook(info);
    }));
    theme::detect();
    let theme_errors = config::Config::dir()
        .map(|d| theme::load(&d.join("themes")))
        .unwrap_or_default();
    let mut app = App::new();
    // Ask the terminal about image support before anything reads input.
    if app.cfg.sharp_icons {
        app.gfx = graphics::detect();
        app.gfx_checked = true;
    }
    enter()?;
    let mut term = Terminal::new(CrosstermBackend::new(io::stdout()))?;
    if !theme_errors.is_empty() {
        app.message("Theme files", theme_errors.join("\n"));
    }
    app.rescan();
    if app.cfg.check_updates_on_startup {
        app.check_updates(false);
    }
    let res = run(&mut term, &mut app);
    leave()?;
    res
}
