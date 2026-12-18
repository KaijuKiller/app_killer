// SPDX-License-Identifier: MIT OR Apache-2.0
//! The NixOS packages screen: search nixpkgs, install for everyone or just for you,
//! and remove what app_killer installed.
use super::{App, Bg, Confirmed, Hit, Modal, Screen, Suspend};
use crate::icons::{load_pixels, IconIndex};
use crate::model::{AppEntry, Kind, Pixels};
use crate::nixos::{self, Installed, Pkg};
use crate::scan::{ICON_H, ICON_W};
use crate::system::UninstallPlan;
use crossterm::event::{KeyCode, KeyEvent};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::OnceLock;

#[derive(Default)]
pub struct NixState {
    /// Text in the search box.
    pub search: String,
    pub searching: bool,
    /// The query whose results are shown; None shows what's installed.
    pub query: Option<String>,
    pub results: Vec<Pkg>,
    pub sel: usize,
    pub scroll: usize,
    pub loading: bool,
    pub error: Option<String>,
    pub note: Option<String>,
    pub req: u64,
    /// What's installed for everyone and just for you, loaded in the background.
    pub installed: Option<Installed>,
    /// Icons found in the icon theme, by attribute name.
    pub looks: HashMap<String, Look>,
    /// Columns of the grid in the last frame.
    pub cols: usize,
}

/// A package's icon from the icon theme.
#[derive(Clone)]
pub struct Look {
    pub path: PathBuf,
    pub icon: Option<Pixels>,
}

/// The icon theme index, built once (the first time it's needed, off the UI thread).
fn icon_index() -> &'static IconIndex {
    static INDEX: OnceLock<IconIndex> = OnceLock::new();
    INDEX.get_or_init(IconIndex::build)
}

/// Look up icons for packages: the menu entry's icon name, then the package name.
fn find_looks(pkgs: Vec<Pkg>) -> Vec<(String, Look)> {
    let idx = icon_index();
    pkgs.into_iter()
        .filter_map(|p| {
            let last = p.attr.rsplit('.').next().unwrap_or(&p.attr).to_string();
            let path = [&p.icon_name, &p.pname, &last]
                .iter()
                .filter(|n| !n.is_empty())
                .find_map(|n| idx.find(n))?;
            let icon = load_pixels(&path, ICON_W, ICON_H);
            Some((p.attr, Look { path, icon }))
        })
        .collect()
}

/// The install dialog. Rows: 0 for everyone, 1 just for me, 2 install, 3 cancel.
pub struct NixForm {
    pub pkg: Pkg,
    pub everyone: bool,
    pub row: usize,
    /// Installing for everyone is set up.
    pub system_ok: bool,
}
pub const NIX_FORM_ROWS: usize = 4;

impl NixState {
    /// The rows shown: search results, or the installed packages.
    pub fn rows(&self) -> Vec<Pkg> {
        if self.query.is_some() {
            return self.results.clone();
        }
        let Some(inst) = &self.installed else {
            return vec![];
        };
        let mut v: Vec<Pkg> = inst
            .list
            .packages
            .iter()
            .map(|l| Pkg {
                attr: l.attr.clone(),
                pname: l.pname.clone(),
                unfree: l.unfree,
                ..Default::default()
            })
            .collect();
        for e in &inst.profile {
            if e.attr.is_empty() && e.store_paths.is_empty() {
                continue;
            }
            let store = e
                .store_paths
                .first()
                .map(|p| nixos::store_name(std::path::Path::new(p)))
                .unwrap_or_default();
            v.push(Pkg {
                attr: if e.attr.is_empty() {
                    e.name.clone()
                } else {
                    e.attr.clone()
                },
                pname: e.name.clone(),
                version: store
                    .strip_prefix(&format!("{}-", e.name))
                    .unwrap_or("")
                    .to_string(),
                ..Default::default()
            });
        }
        v
    }

    /// "for everyone" / "just for you" / None.
    pub fn state_of(&self, p: &Pkg) -> Option<&'static str> {
        self.installed.as_ref().and_then(|i| i.state_of(p))
    }
}

impl App {
    pub(super) fn open_nix(&mut self) {
        if self.nixos.is_none() {
            self.toast("This isn't NixOS");
            return;
        }
        self.go(Screen::Nix);
        self.nix_load_installed();
    }

    /// Re-read the package list and the user's profile.
    pub(super) fn nix_load_installed(&mut self) {
        self.nixos = nixos::detect();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Bg::NixInstalled(Installed::load()));
        });
    }

    fn nix_search_submit(&mut self) {
        let q = self.nix.search.trim().to_string();
        self.nix.searching = false;
        if q.is_empty() {
            self.nix.query = None;
            self.nix.sel = 0;
            self.nix.scroll = 0;
            return;
        }
        self.nix.req += 1;
        self.nix.query = Some(q.clone());
        self.nix.loading = true;
        self.nix.error = None;
        self.nix.note = None;
        self.nix.results.clear();
        self.nix.sel = 0;
        self.nix.scroll = 0;
        let req = self.nix.req;
        let local = self.cfg.nix_search_local;
        let channel = self
            .nixos
            .as_ref()
            .map(|s| s.channel.clone())
            .unwrap_or_else(|| "nixos-unstable".into());
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let res = if local {
                nixos::search_local(&q)
            } else {
                nixos::search_online(&channel, &q)
            };
            let _ = tx.send(Bg::NixResults(req, res));
        });
    }

    pub(super) fn nix_results(
        &mut self,
        req: u64,
        res: Result<(Vec<Pkg>, Option<String>), String>,
    ) {
        if req != self.nix.req {
            return;
        }
        self.nix.loading = false;
        match res {
            Ok((items, note)) => {
                self.nix.results = items;
                self.nix.note = note;
                self.nix_spawn_looks(self.nix.results.clone());
            }
            Err(e) => self.nix.error = Some(e),
        }
    }

    /// Find icons for packages that don't have one yet, in the background.
    pub(super) fn nix_spawn_looks(&self, pkgs: Vec<Pkg>) {
        let todo: Vec<Pkg> = pkgs
            .into_iter()
            .filter(|p| !self.nix.looks.contains_key(&p.attr))
            .collect();
        if todo.is_empty() {
            return;
        }
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Bg::NixLooks(find_looks(todo)));
        });
    }

    /// The installed app (from the scan) that a package provides, if any.
    fn nix_app_for(&self, p: &Pkg) -> Option<&AppEntry> {
        self.apps.iter().find(|a| {
            a.nix.as_ref().is_some_and(|n| match &n.origin {
                nixos::Origin::Managed(attr) => *attr == p.attr,
                nixos::Origin::Profile(el, _) => {
                    (!el.attr.is_empty() && el.attr == p.attr) || el.name == p.attr
                }
                _ => false,
            })
        })
    }

    /// The packages shown, as tiles: the installed app's name and icon when there is one,
    /// else the name from the package's menu entry and an icon from the icon theme.
    pub fn nix_tiles(&self) -> Vec<AppEntry> {
        self.nix
            .rows()
            .iter()
            .map(|p| {
                let app = self.nix_app_for(p);
                let name = app
                    .map(|a| a.name.clone())
                    .or_else(|| (!p.app_name.is_empty()).then(|| p.app_name.clone()))
                    .unwrap_or_else(|| p.attr.clone());
                let mut e = AppEntry::new(name, Kind::Nixpkgs);
                e.id = p.attr.clone();
                e.summary = if p.description.is_empty() {
                    app.map(|a| a.summary.clone()).unwrap_or_default()
                } else {
                    p.description.clone()
                };
                match (
                    app.filter(|a| a.icon_path.is_some()),
                    self.nix.looks.get(&p.attr),
                ) {
                    (Some(a), _) => {
                        e.icon_path = a.icon_path.clone();
                        e.icon = a.icon.clone();
                    }
                    (None, Some(l)) => {
                        e.icon_path = Some(l.path.clone());
                        e.icon = l.icon.clone();
                    }
                    _ => {}
                }
                e.hub.version = p.version.clone();
                e.hub.state = self.nix.state_of(p);
                e.hub.installed = e.hub.state.is_some();
                e.hub.unfree = p.unfree;
                e
            })
            .collect()
    }

    fn nix_selected(&self) -> Option<Pkg> {
        self.nix.rows().get(self.nix.sel).cloned()
    }

    /// Enter on a package: install it, or offer to remove it when it's installed.
    pub(super) fn nix_activate(&mut self) {
        let Some(p) = self.nix_selected() else {
            return;
        };
        if self.nix.state_of(&p).is_some() {
            self.nix_ask_remove(p);
            return;
        }
        let system_ok = self.nixos.as_ref().is_some_and(|s| s.system_ready());
        self.modal = Modal::NixInstall(Box::new(NixForm {
            pkg: p,
            everyone: system_ok,
            row: if system_ok { 0 } else { 1 },
            system_ok,
        }));
    }

    fn nix_ask_remove(&mut self, p: Pkg) {
        let Some(inst) = &self.nix.installed else {
            return;
        };
        let mut e = AppEntry::new(p.attr.clone(), Kind::Native);
        e.id = p.attr.clone();
        let plan = if inst.list.has(&p.attr) {
            match self.nixos.as_ref().filter(|s| s.system_ready()) {
                Some(_) => UninstallPlan::NixSystem(inst.list.without(&p.attr)),
                None => UninstallPlan::Unsupported(
                    "app_killer's NixOS module isn't set up any more, so it can't change the package list.".into(),
                ),
            }
        } else if let Some(el) = inst
            .profile
            .iter()
            .find(|el| el.attr == p.attr || el.name == p.pname || el.name == p.attr)
        {
            if el.name == "nix" || el.name.starts_with("nix-2") {
                UninstallPlan::Unsupported(
                    "This is Nix itself. Removing it from your profile would break the nix command, so app_killer won't."
                        .into(),
                )
            } else {
                UninstallPlan::Job(nixos::user_remove_argv(el, inst.legacy), vec![])
            }
        } else {
            return;
        };
        self.ask_uninstall_plan(e, plan);
    }

    pub(super) fn nix_form_activate(&mut self) {
        let Modal::NixInstall(f) = &mut self.modal else {
            return;
        };
        match f.row {
            0 => {
                if f.system_ok {
                    f.everyone = true;
                } else {
                    self.nix_setup_help();
                }
            }
            1 => f.everyone = false,
            2 => {
                if let Modal::NixInstall(f) = std::mem::replace(&mut self.modal, Modal::None) {
                    self.nix_install(f.pkg, f.everyone);
                }
            }
            _ => self.modal = Modal::None,
        }
    }

    fn nix_install(&mut self, p: Pkg, everyone: bool) {
        if everyone {
            let list = self
                .nix
                .installed
                .as_ref()
                .map(|i| i.list.clone())
                .unwrap_or_default();
            match nixos::apply_command(&list.with(&p)) {
                Ok(cmd) => {
                    self.suspend = Some(Suspend::Shell {
                        cmd,
                        title: format!("Install {} for everyone (NixOS rebuild)", p.attr),
                    })
                }
                Err(e) => self.message("Can't install", e),
            }
        } else {
            let (argv, env) = nixos::user_install_argv(&p);
            self.jobs.spawn(
                format!("Install {} (just for you)", p.attr),
                Some(p.attr.clone()),
                "Install",
                move |ctx| ctx.run(&argv, &env),
            );
            self.toast(format!("Installing {} — progress in Downloads (d)", p.attr));
        }
    }

    /// Show how to set up installing for everyone, or offer to do it.
    pub(super) fn nix_setup_help(&mut self) {
        let Some(s) = self.nixos.clone() else { return };
        if s.system_ready() {
            self.message(
                "NixOS setup",
                format!(
                    "Installing for everyone is set up. app_killer keeps its list of packages in {} and rebuilds NixOS when it changes.",
                    s.list_file.map(|p| p.display().to_string()).unwrap_or_default()
                ),
            );
        } else if nixos::can_auto_setup(&s) {
            self.modal = Modal::Confirm {
                title: "Set up installing for everyone?".into(),
                body: format!(
                    "{}\n\nThis needs administrator rights. app_killer will pause and run:\n\n  {}",
                    nixos::setup_help(&s),
                    nixos::setup_command()
                ),
                yes: "✔  Set it up (y)".into(),
                action: Confirmed::NixSetup,
            };
        } else {
            self.message("Set up installing for everyone", nixos::setup_help(&s));
        }
    }

    pub(super) fn nix_do_setup(&mut self) {
        self.suspend = Some(Suspend::Shell {
            cmd: nixos::setup_command(),
            title: "Set up app_killer's NixOS module".into(),
        });
    }

    pub(super) fn nix_key(&mut self, k: KeyEvent) {
        if self.nix.searching {
            match k.code {
                KeyCode::Esc => {
                    self.nix.searching = false;
                    self.nix.search.clear();
                    self.nix.query = None;
                }
                KeyCode::Enter => self.nix_search_submit(),
                KeyCode::Down => self.nix.searching = false,
                KeyCode::Backspace => {
                    self.nix.search.pop();
                }
                KeyCode::Char(c) => self.nix.search.push(c),
                _ => {}
            }
            return;
        }
        let n = self.nix.rows().len();
        match k.code {
            KeyCode::Esc if self.nix.query.is_some() => {
                self.nix.query = None;
                self.nix.search.clear();
                self.nix.sel = 0;
                self.nix.scroll = 0;
            }
            KeyCode::Esc | KeyCode::Backspace | KeyCode::Char('q') => self.back(),
            KeyCode::Char('/') => self.nix.searching = true,
            KeyCode::Enter | KeyCode::Char('i') => self.nix_activate(),
            KeyCode::Char('x') | KeyCode::Delete => {
                if let Some(p) = self.nix_selected() {
                    if self.nix.state_of(&p).is_some() {
                        self.nix_ask_remove(p);
                    } else {
                        self.toast("That package isn't installed");
                    }
                }
            }
            KeyCode::Char('s') | KeyCode::Char('S') => self.nix_setup_help(),
            KeyCode::Char('r') => {
                self.nix_load_installed();
                if self.nix.query.is_some() {
                    self.nix_search_submit();
                }
            }
            KeyCode::Char('d') => self.go(Screen::Downloads),
            KeyCode::Char('u') => self.open_updates(),
            KeyCode::Char('o') => self.activate(Hit::TopOptions),
            code => {
                super::move_grid(&mut self.nix.sel, n, self.nix.cols.max(1), code);
            }
        }
    }

    pub(super) fn nix_form_key(&mut self, k: KeyEvent) {
        let Modal::NixInstall(f) = &mut self.modal else {
            return;
        };
        match k.code {
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('n') => self.modal = Modal::None,
            KeyCode::Up | KeyCode::Char('k') | KeyCode::BackTab => {
                f.row = (f.row + NIX_FORM_ROWS - 1) % NIX_FORM_ROWS
            }
            KeyCode::Down | KeyCode::Char('j') | KeyCode::Tab => {
                f.row = (f.row + 1) % NIX_FORM_ROWS
            }
            KeyCode::Left | KeyCode::Right if f.row >= 2 => f.row = if f.row == 2 { 3 } else { 2 },
            KeyCode::Char('e') => {
                f.row = 0;
                self.nix_form_activate();
            }
            KeyCode::Char('m') => {
                f.row = 1;
                self.nix_form_activate();
            }
            KeyCode::Char('i') | KeyCode::Char('y') => {
                f.row = 2;
                self.nix_form_activate();
            }
            KeyCode::Enter | KeyCode::Char(' ') => self.nix_form_activate(),
            _ => {}
        }
    }
}
