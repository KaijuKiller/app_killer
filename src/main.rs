// SPDX-License-Identifier: MIT OR Apache-2.0
//! app_killer — a terminal application browser for native packages,
//! AppImages, Snaps and Flatpaks, with optional Flathub integration.
mod app;
mod config;
mod flathub;
mod icons;
mod jobs;
mod model;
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
        term.draw(|f| ui::draw(f, app))?;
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
            if rescan {
                app.after_external_change();
            }
        }
        if app.quit {
            return Ok(());
        }
    }
}

fn main() -> io::Result<()> {
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = leave();
        hook(info);
    }));
    enter()?;
    let mut term = Terminal::new(CrosstermBackend::new(io::stdout()))?;
    let mut app = App::new();
    app.rescan();
    if app.cfg.check_updates_on_startup {
        app.check_updates();
    }
    let res = run(&mut term, &mut app);
    leave()?;
    res
}
