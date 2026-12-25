// SPDX-License-Identifier: MIT OR Apache-2.0
//! Application state, navigation and input handling.
use crate::config::{Config, TrackedRepo};
use crate::flathub::{self, HubDetail, Sort, CATEGORIES};
use crate::github::{self, Pick, Release};
use crate::graphics;
use crate::icons::{load_pixels, IconIndex};
use crate::jobs::{Jobs, Status};
use crate::model::{AppEntry, Kind, Pixels};
use crate::nixos;
use crate::scan;
use crate::system::{self, UninstallPlan};
use crate::updates::{self, CheckResult, Update, UpdatePlan};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;
use ratatui_image::picker::Picker;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

mod flatpak;
pub use flatpak::installed as flatpak_installed;
mod nix;
pub use nix::{NixForm, NixState};

pub const BIG_ICON: u32 = 16;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Screen {
    Main,
    Detail,
    Options,
    Flathub,
    HubDetail,
    Downloads,
    JobLog(usize),
    Updates,
    /// NixOS packages (only on NixOS).
    Nix,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hit {
    Card(usize),
    HubCard(usize),
    TopFlathub,
    TopDownloads,
    TopOptions,
    KindTab(usize),
    BtnPrimary,
    BtnClose,
    BtnUninstall,
    BtnScreens,
    HubNav(usize),
    DlRow(usize),
    OptRow(usize),
    FormRow(usize),
    ModalYes,
    ModalNo,
    TopUpdates,
    MainSearch,
    Back,
    /// "+ Add from GitHub…" in the side menu.
    AddGitHub,
    GhRow(usize),
    HubSearch,
    UpdRow(usize),
    BtnUpdCheck,
    BtnUpdSelected,
    BtnUpdAll,
    BtnUpdRefresh,
    TopNix,
    NixSearch,
    NixRow(usize),
    NixFormRow(usize),
}

pub enum Suspend {
    Shell {
        cmd: String,
        title: String,
    },
    /// Run a terminal app in app_killer's terminal, then come back.
    Run {
        argv: Vec<String>,
        env: Vec<(String, String)>,
        title: String,
    },
    Screenshots {
        name: String,
        urls: Vec<String>,
    },
}

pub enum Bg {
    Scanned(Vec<AppEntry>),
    Updates(u64, CheckResult),
    HubList(u64, Result<Vec<AppEntry>, String>),
    HubIcon(u64, String, Pixels),
    HubDetail(String, Result<HubDetail, String>),
    BigIcon(String, Pixels),
    /// A full-size icon for sharp icons (see graphics.rs).
    Image(graphics::Want, Option<image::RgbaImage>),
    GhReleases(u64, String, Result<Vec<Release>, String>),
    NixInstalled(Option<nixos::Installed>),
    NixResults(u64, Result<(Vec<nixos::Pkg>, Option<String>), String>),
    NixLooks(Vec<(String, nix::Look)>),
}

pub enum InstallSource {
    Bundle(PathBuf),
    Ref(PathBuf, Option<String>),
    Flathub { id: String, name: String },
}

impl InstallSource {
    pub fn describe(&self) -> String {
        match self {
            InstallSource::Bundle(p) => format!("Bundle: {}", p.display()),
            InstallSource::Ref(p, _) => format!("Flatpakref: {}", p.display()),
            InstallSource::Flathub { id, name } => format!("Flathub: {name} ({id})"),
        }
    }
}

/// Rows: 0 user, 1 system, 2 custom path, 3..=6 permissions, 7 install, 8 cancel.
pub struct InstallForm {
    pub source: InstallSource,
    pub scope: usize,
    pub custom: String,
    pub editing: bool,
    pub perms: [Option<bool>; 4],
    pub row: usize,
}
pub const FORM_ROWS: usize = 9;

pub enum Modal {
    None,
    Install(Box<InstallForm>),
    Confirm {
        title: String,
        body: String,
        yes: String,
        action: Confirmed,
    },
    Message {
        title: String,
        body: String,
    },
    PathInput(String),
    GitHub(Box<GhForm>),
    NixInstall(Box<NixForm>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum GhStatus {
    Idle,
    Loading,
    Error(String),
    Ready,
}

/// The "Install from GitHub" dialog. Rows: 0 repository, 1 pre-releases, 2 show all
/// files, then one per release file, then Install and Cancel.
pub struct GhForm {
    pub input: String,
    pub editing: bool,
    pub prereleases: bool,
    /// Also list this system's packages (installed with sudo) and the files that can't
    /// be used here, with why.
    pub show_all: bool,
    pub status: GhStatus,
    pub repo: Option<String>,
    pub releases: Vec<Release>,
    pub release: Option<Release>,
    pub picks: Vec<Pick>,
    pub hidden: Vec<github::Hidden>,
    pub pick: usize,
    pub row: usize,
    req: u64,
}

impl GhForm {
    /// The first release-file row.
    pub const FIRST_PICK: usize = 3;
    pub fn install_row(&self) -> usize {
        Self::FIRST_PICK + self.picks.len()
    }
    /// The chosen file installs system-wide (through the package manager, with sudo).
    pub fn chosen_is_package(&self) -> bool {
        self.picks
            .get(self.pick)
            .is_some_and(|p| !github::USER_KINDS.contains(&p.kind))
    }
    pub fn rows(&self) -> usize {
        self.install_row() + 2
    }
}

/// What a confirmation dialog does when accepted.
pub enum Confirmed {
    Uninstall(Box<AppEntry>, UninstallPlan),
    Update(UpdatePlan),
    /// Add app_killer's NixOS module to configuration.nix and rebuild.
    NixSetup,
    /// Switch on Entropy_OS's Flatpak setting (app/flatpak.rs).
    FlatpakSetup,
    /// Switch it off again.
    FlatpakOff,
}

/// A row of the Options screen.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OptItem {
    Flathub,
    /// Flatpak itself: on, or set it up (app/flatpak.rs).
    Flatpak,
    Theme,
    AutoUpdate,
    SideMenu,
    SharpIcons,
    /// NixOS search: search.nixos.org or this computer.
    NixSearch,
    GitHub,
    /// A tracked repository (index into `cfg.github_repos`).
    Repo(usize),
    AddRepo,
    Perm(usize),
    Apply,
}

/// Side menu categories: All, Native, Flatpak, AppImage, Snap, GitHub.
pub const CATS: [&str; 6] = [
    "All apps", "Native", "Flatpak", "AppImage", "Snap", "GitHub",
];

#[derive(Default)]
pub struct UpdatesState {
    pub items: Vec<Update>,
    pub sources: Vec<String>,
    pub notes: Vec<String>,
    pub checking: bool,
    pub checked_at: Option<Instant>,
    pub sel: usize,
    pub scroll: usize,
    req: u64,
}

impl UpdatesState {
    pub fn for_app(&self, e: &AppEntry) -> Option<&Update> {
        self.items.iter().find(|u| match (u.source, e.kind) {
            (updates::Source::Flatpak, Kind::Flatpak) => u.app_id() == e.id,
            (updates::Source::Snap, Kind::Snap) => u.id == e.id,
            (updates::Source::GitHub, _) => e
                .github
                .as_deref()
                .is_some_and(|r| r.eq_ignore_ascii_case(&u.id)),
            _ => false,
        })
    }
}

pub struct DetailState {
    pub entry: AppEntry,
    pub big: Option<Pixels>,
    pub desc: String,
    pub man: Option<String>,
    pub scroll: u16,
    pub btn: usize,
    /// A Flatpak's sandbox permissions, read when the page opens.
    pub perms: Option<Result<[bool; 4], String>>,
}

pub struct HubDetailState {
    pub entry: AppEntry,
    pub info: Option<Result<HubDetail, String>>,
    pub btn: usize,
    pub scroll: u16,
    pub big: Option<Pixels>,
}

pub struct HubState {
    pub cat: usize,
    pub sort: Sort,
    pub reverse: bool,
    pub items: Vec<AppEntry>,
    pub sel: usize,
    pub scroll: usize,
    pub cols: usize,
    pub loading: bool,
    pub error: Option<String>,
    pub req: u64,
    pub nav_focus: bool,
    pub nav_idx: usize,
    /// Text in the Flathub search box.
    pub search: String,
    /// Typing goes into the search box.
    pub searching: bool,
    /// The query whose results are shown, if any.
    pub query: Option<String>,
    /// The last category listing, restored when a search is cleared.
    pub base: Vec<AppEntry>,
    pub note: Option<String>,
}
pub const HUB_NAV_LEN: usize = CATEGORIES.len() + 3;

pub struct OptionsState {
    pub row: usize,
    pub target: Option<AppEntry>,
    pub current: Option<Result<[bool; 4], String>>,
    pub desired: [bool; 4],
}

pub struct App {
    pub cfg: Config,
    /// The terminal's image protocol, when it has one (see graphics.rs).
    pub gfx: Option<Picker>,
    /// Where images were drawn in the last frame, so the screen can be cleared when they move.
    pub gfx_rects: Vec<Rect>,
    /// Icons loaded as full images for sharp icons.
    pub images: graphics::Images,
    /// Whether the terminal was asked about images at startup (only when sharp icons are on).
    pub gfx_checked: bool,
    pub apps: Vec<AppEntry>,
    pub scanning: bool,
    pub filter: String,
    pub searching: bool,
    pub kind_tab: usize,
    pub sel: usize,
    pub scroll: usize,
    pub cols: usize,
    pub top_focus: Option<usize>,
    pub screen: Screen,
    back_stack: Vec<Screen>,
    pub detail: Option<DetailState>,
    pub hub: HubState,
    pub hub_detail: Option<HubDetailState>,
    pub opts: OptionsState,
    pub jobs: Jobs,
    pub dl_sel: usize,
    pub log_scroll: Option<u16>,
    pub modal: Modal,
    pub hits: Vec<(Rect, Hit)>,
    tx: Sender<Bg>,
    rx: Receiver<Bg>,
    pub quit: bool,
    pub suspend: Option<Suspend>,
    last_click: Option<(Hit, Instant)>,
    pub toast: Option<(String, Instant)>,
    pub upd: UpdatesState,
    /// How NixOS is set up, when this is NixOS.
    pub nixos: Option<nixos::Setup>,
    pub nix: NixState,
}

fn cycle(v: Option<bool>) -> Option<bool> {
    match v {
        None => Some(true),
        Some(true) => Some(false),
        Some(false) => None,
    }
}

fn expand_tilde(p: &str) -> PathBuf {
    let p = p.trim();
    match (p.strip_prefix("~/"), dirs::home_dir()) {
        (Some(rest), Some(h)) => h.join(rest),
        _ => PathBuf::from(p),
    }
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Turn whatever a terminal pastes on file drop into a path.
pub fn parse_dropped(s: &str) -> Option<PathBuf> {
    let line = s.lines().map(str::trim).find(|l| !l.is_empty())?;
    let mut t = line.to_string();
    for q in ['\'', '"'] {
        if t.len() >= 2 && t.starts_with(q) && t.ends_with(q) {
            t = t[1..t.len() - 1].to_string();
        }
    }
    if let Some(rest) = t.strip_prefix("file://") {
        t = percent_decode(rest.trim_start_matches("localhost"));
    }
    t = t
        .replace("\\ ", " ")
        .replace("\\(", "(")
        .replace("\\)", ")")
        .replace("\\'", "'");
    Some(expand_tilde(&t))
}

fn move_grid(sel: &mut usize, len: usize, cols: usize, code: KeyCode) -> bool {
    if len == 0 {
        return false;
    }
    let cols = cols.max(1);
    let old = *sel;
    match code {
        KeyCode::Left | KeyCode::Char('h') => *sel = sel.saturating_sub(1),
        KeyCode::Right | KeyCode::Char('l') => *sel = (*sel + 1).min(len - 1),
        KeyCode::Up | KeyCode::Char('k') => {
            if *sel >= cols {
                *sel -= cols
            } else {
                return false;
            }
        }
        KeyCode::Down | KeyCode::Char('j') => *sel = (*sel + cols).min(len - 1),
        KeyCode::PageUp => *sel = sel.saturating_sub(cols * 4),
        KeyCode::PageDown => *sel = (*sel + cols * 4).min(len - 1),
        KeyCode::Home | KeyCode::Char('g') => *sel = 0,
        KeyCode::End | KeyCode::Char('G') => *sel = len - 1,
        _ => return false,
    }
    let _ = old;
    true
}

impl App {
    pub fn new() -> Self {
        let (tx, rx) = channel();
        App {
            cfg: Config::load(),
            gfx: None,
            gfx_rects: Vec::new(),
            images: graphics::Images::default(),
            gfx_checked: false,
            apps: Vec::new(),
            scanning: false,
            filter: String::new(),
            searching: false,
            kind_tab: 0,
            sel: 0,
            scroll: 0,
            cols: 1,
            top_focus: None,
            screen: Screen::Main,
            back_stack: Vec::new(),
            detail: None,
            hub: HubState {
                cat: 0,
                sort: Sort::Downloads,
                reverse: false,
                items: Vec::new(),
                sel: 0,
                scroll: 0,
                cols: 1,
                loading: false,
                error: None,
                req: 0,
                nav_focus: false,
                nav_idx: 0,
                search: String::new(),
                searching: false,
                query: None,
                base: Vec::new(),
                note: None,
            },
            hub_detail: None,
            opts: OptionsState {
                row: 0,
                target: None,
                current: None,
                desired: [false; 4],
            },
            jobs: Jobs::default(),
            dl_sel: 0,
            log_scroll: None,
            modal: Modal::None,
            hits: Vec::new(),
            tx,
            rx,
            quit: false,
            suspend: None,
            last_click: None,
            toast: None,
            upd: UpdatesState::default(),
            nixos: nixos::detect(),
            nix: NixState::default(),
        }
    }

    pub fn toast(&mut self, s: impl Into<String>) {
        self.toast = Some((s.into(), Instant::now()));
    }

    pub fn message(&mut self, title: &str, body: impl Into<String>) {
        self.modal = Modal::Message {
            title: title.into(),
            body: body.into(),
        };
    }

    /// Look for updates in the background. `force` asks GitHub again even if it was asked
    /// less than a day ago.
    pub fn check_updates(&mut self, force: bool) {
        self.upd.req += 1;
        self.upd.checking = true;
        let req = self.upd.req;
        let tx = self.tx.clone();
        let extra = self.cfg.extra_flatpak_dirs.clone();
        let gh = self.cfg.github_enabled.then(|| github::CheckInput {
            repos: self.cfg.github_repos.clone(),
            // Nix keeps app_killer up to date when Nix installed it.
            include_self: !crate::nixos::exe_in_store(),
            force,
        });
        std::thread::spawn(move || {
            let _ = tx.send(Bg::Updates(req, updates::check_all(&extra, gh)));
        });
    }

    /// Called after something outside app_killer may have changed the system
    /// (a sudo command run in the real terminal).
    pub fn after_external_change(&mut self) {
        self.rescan();
        if self.nixos.is_some() || self.screen == Screen::Nix {
            self.nix_load_installed();
        }
        if self.upd.checked_at.is_some() {
            self.check_updates(false);
        }
    }

    fn open_updates(&mut self) {
        self.go(Screen::Updates);
        if self.upd.checked_at.is_none() && !self.upd.checking {
            self.check_updates(false);
        }
    }

    pub fn rescan(&mut self) {
        self.scanning = true;
        let tx = self.tx.clone();
        let extra = self.cfg.extra_flatpak_dirs.clone();
        std::thread::spawn(move || {
            let idx = IconIndex::build();
            let _ = tx.send(Bg::Scanned(scan::scan(&extra, &idx)));
        });
    }

    // ---------- navigation ----------

    fn go(&mut self, s: Screen) {
        if s == Screen::Downloads {
            // the newest job is nearly always the one you came to see
            self.dl_sel = self.jobs.list.len().saturating_sub(1);
        }
        if self.screen != s {
            self.back_stack.push(self.screen);
            self.screen = s;
        }
    }

    pub fn back(&mut self) {
        self.screen = self.back_stack.pop().unwrap_or(Screen::Main);
        if self.screen == Screen::Main {
            self.back_stack.clear();
        }
    }

    /// The actions on the right of the top bar.
    pub fn top_buttons(&self) -> Vec<Hit> {
        let mut v = Vec::new();
        match self.screen {
            Screen::Main => v.push(Hit::MainSearch),
            Screen::Flathub => v.push(Hit::HubSearch),
            Screen::Nix => v.push(Hit::NixSearch),
            _ => {}
        }
        if self.nixos.is_some() {
            v.push(Hit::TopNix);
        }
        if self.cfg.flathub_enabled {
            v.push(Hit::TopFlathub);
        }
        v.push(Hit::TopDownloads);
        v.push(Hit::TopUpdates);
        v.push(Hit::TopOptions);
        v
    }

    /// Does `a` belong in side-menu category `tab`?
    pub fn in_cat(a: &AppEntry, tab: usize) -> bool {
        match tab {
            0 => true,
            5 => a.github.is_some() || a.kind == Kind::GitHub,
            t => Kind::LOCAL.get(t - 1).is_some_and(|k| a.kind == *k),
        }
    }

    pub fn cat_count(&self, tab: usize) -> usize {
        self.apps.iter().filter(|a| Self::in_cat(a, tab)).count()
    }

    pub fn filtered(&self) -> Vec<usize> {
        let f = self.filter.to_lowercase();
        let tab = self.kind_tab;
        self.apps
            .iter()
            .enumerate()
            .filter(|(_, a)| Self::in_cat(a, tab))
            .filter(|(_, a)| {
                f.is_empty()
                    || a.name.to_lowercase().contains(&f)
                    || a.summary.to_lowercase().contains(&f)
                    || a.id.to_lowercase().contains(&f)
            })
            .map(|(i, _)| i)
            .collect()
    }

    pub fn detail_buttons(&self) -> Vec<Hit> {
        vec![Hit::BtnPrimary, Hit::BtnClose, Hit::BtnUninstall]
    }

    pub fn hub_buttons(&self) -> Vec<Hit> {
        let mut v = vec![Hit::BtnPrimary, Hit::BtnClose];
        if self
            .hub_detail
            .as_ref()
            .is_some_and(|d| self.local_by_id(&d.entry.id).is_some())
        {
            v.push(Hit::BtnUninstall);
        }
        v.push(Hit::BtnScreens);
        v
    }

    pub fn local_by_id(&self, id: &str) -> Option<&AppEntry> {
        self.apps
            .iter()
            .find(|a| a.kind == Kind::Flatpak && a.id == id)
    }

    fn open_detail(&mut self, entry: AppEntry) {
        let big = entry
            .icon_path
            .as_ref()
            .and_then(|p| load_pixels(p, BIG_ICON, BIG_ICON));
        let desc = system::local_description(&entry);
        let man = system::man_page(&entry);
        let perms = (entry.kind == Kind::Flatpak).then(|| system::read_perms(&entry));
        self.detail = Some(DetailState {
            entry,
            big,
            desc,
            man,
            scroll: 0,
            btn: 0,
            perms,
        });
        self.go(Screen::Detail);
    }

    fn open_selected(&mut self) {
        let f = self.filtered();
        if let Some(&i) = f.get(self.sel) {
            let e = self.apps[i].clone();
            self.open_detail(e);
        }
    }

    fn open_flathub(&mut self) {
        if !self.cfg.flathub_enabled {
            self.toast("Flathub integration is disabled — enable it in Options (o)");
            return;
        }
        self.go(Screen::Flathub);
        // Browsing works without Flatpak, but nothing could be installed: ask now.
        self.flatpak_missing();
        if self.hub.items.is_empty() && !self.hub.loading {
            self.hub_reload();
        }
    }

    fn hub_reload(&mut self) {
        self.hub.req += 1;
        self.hub.loading = true;
        self.hub.error = None;
        self.hub.items.clear();
        self.hub.sel = 0;
        self.hub.scroll = 0;
        self.hub.note = None;
        let req = self.hub.req;
        let cat = CATEGORIES[self.hub.cat].1.to_string();
        let query = self.hub.query.clone();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let res = match query {
                Some(q) => flathub::search(&q),
                None => flathub::fetch_list(&cat),
            };
            let _ = tx.send(Bg::HubList(req, res));
        });
    }

    fn hub_search_submit(&mut self) {
        let q = self.hub.search.trim().to_string();
        if q.is_empty() {
            self.clear_hub_search();
            return;
        }
        self.hub.query = Some(q);
        self.hub_reload();
    }

    /// Drop the search and go back to the category listing.
    fn clear_hub_search(&mut self) {
        let had_query = self.hub.query.take().is_some();
        self.hub.search.clear();
        self.hub.searching = false;
        self.hub.note = None;
        if !had_query {
            return;
        }
        if self.hub.base.is_empty() {
            self.hub_reload();
        } else {
            self.hub.req += 1;
            self.hub.loading = false;
            self.hub.error = None;
            self.hub.items = self.hub.base.clone();
            self.hub.sel = 0;
            self.hub.scroll = 0;
            self.refresh_installed_flags();
            self.hub_sort();
            self.spawn_icon_fetchers(self.hub.req);
        }
    }

    fn hub_sort(&mut self) {
        let items = &mut self.hub.items;
        match self.hub.sort {
            Sort::Downloads => items.sort_by_key(|e| std::cmp::Reverse(e.hub.downloads)),
            Sort::Age => items.sort_by_key(|e| std::cmp::Reverse(e.hub.added)),
            Sort::Rating => items.sort_by(|a, b| b.hub.rating.total_cmp(&a.hub.rating)),
        }
        if self.hub.reverse {
            items.reverse();
        }
    }

    fn refresh_installed_flags(&mut self) {
        let ids: std::collections::HashSet<String> = self
            .apps
            .iter()
            .filter(|a| a.kind == Kind::Flatpak)
            .map(|a| a.id.clone())
            .collect();
        for e in self.hub.items.iter_mut() {
            e.hub.installed = ids.contains(&e.id);
        }
        if let Some(d) = self.hub_detail.as_mut() {
            d.entry.hub.installed = ids.contains(&d.entry.id);
        }
    }

    fn open_hub_detail(&mut self, entry: AppEntry) {
        let id = entry.id.clone();
        let tx = self.tx.clone();
        let tx2 = self.tx.clone();
        let icon_url = entry.hub.icon_url.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Bg::HubDetail(id.clone(), flathub::fetch_detail(&id)));
        });
        let id2 = entry.id.clone();
        if let Some(u) = icon_url {
            std::thread::spawn(move || {
                if let Some(px) = flathub::fetch_icon(&u, BIG_ICON, BIG_ICON) {
                    let _ = tx2.send(Bg::BigIcon(id2, px));
                }
            });
        }
        self.hub_detail = Some(HubDetailState {
            entry,
            info: None,
            btn: 0,
            scroll: 0,
            big: None,
        });
        self.go(Screen::HubDetail);
    }

    fn open_options(&mut self, target: Option<AppEntry>) {
        let current = target
            .as_ref()
            .filter(|t| t.kind == Kind::Flatpak)
            .map(system::read_perms);
        self.opts.desired = match &current {
            Some(Ok(p)) => *p,
            _ => [false; 4],
        };
        self.opts.current = current;
        self.opts.target = target;
        self.opts.row = 0;
        self.go(Screen::Options);
    }

    pub fn option_items(&self) -> Vec<OptItem> {
        let mut v = vec![
            OptItem::Flathub,
            OptItem::Flatpak,
            OptItem::Theme,
            OptItem::AutoUpdate,
            OptItem::SideMenu,
            OptItem::SharpIcons,
        ];
        if self.nixos.is_some() {
            v.push(OptItem::NixSearch);
        }
        v.push(OptItem::GitHub);
        if self.cfg.github_enabled {
            v.extend((0..self.cfg.github_repos.len()).map(OptItem::Repo));
            v.push(OptItem::AddRepo);
        }
        if matches!(self.opts.current, Some(Ok(_))) {
            v.extend((0..4).map(OptItem::Perm));
            v.push(OptItem::Apply);
        }
        v
    }

    // ---------- background + jobs ----------

    pub fn tick(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Bg::Scanned(apps) => {
                    self.apps = apps;
                    self.scanning = false;
                    let n = self.filtered().len();
                    self.sel = self.sel.min(n.saturating_sub(1));
                    self.refresh_installed_flags();
                    let mut gone = None;
                    if let Some(d) = self.detail.as_mut() {
                        match self
                            .apps
                            .iter()
                            .find(|a| a.id == d.entry.id && a.kind == d.entry.kind)
                        {
                            Some(a) => d.entry.nix = a.nix.clone(),
                            None => gone = Some(d.entry.name.clone()),
                        }
                    }
                    if let Some(name) = gone.filter(|_| self.screen == Screen::Detail) {
                        self.toast(format!("{name} is no longer installed"));
                        self.back();
                    }
                }
                Bg::Updates(req, res) if req == self.upd.req => {
                    let was: std::collections::HashSet<(String, String)> = self
                        .upd
                        .items
                        .iter()
                        .filter(|u| u.selected)
                        .map(|u| (u.id.clone(), u.scope.clone()))
                        .collect();
                    self.upd.items = res.items;
                    for u in self.upd.items.iter_mut() {
                        u.selected = was.contains(&(u.id.clone(), u.scope.clone()));
                    }
                    self.upd
                        .items
                        .sort_by_key(|u| (u.source.label(), u.name.to_lowercase()));
                    self.upd.sources = res.sources;
                    self.upd.notes = res.notes;
                    self.upd.checking = false;
                    self.upd.checked_at = Some(Instant::now());
                    self.upd.sel = self.upd.sel.min(self.upd.items.len().saturating_sub(1));
                }
                Bg::Updates(..) => {}
                Bg::HubList(req, res) if req == self.hub.req => {
                    self.hub.loading = false;
                    match res {
                        Ok(items) => {
                            if self.hub.query.is_none() {
                                self.hub.base = items.clone();
                            }
                            self.hub.items = items;
                            self.refresh_installed_flags();
                            self.hub_sort();
                            self.spawn_icon_fetchers(req);
                        }
                        Err(e) => match self.hub.query.clone() {
                            // Search service unreachable: filter what we already have.
                            Some(q) if !self.hub.base.is_empty() => {
                                let q = q.to_lowercase();
                                self.hub.items = self
                                    .hub
                                    .base
                                    .iter()
                                    .filter(|a| {
                                        a.name.to_lowercase().contains(&q)
                                            || a.summary.to_lowercase().contains(&q)
                                            || a.id.to_lowercase().contains(&q)
                                    })
                                    .cloned()
                                    .collect();
                                self.hub.note = Some("Offline: local matches".into());
                                self.refresh_installed_flags();
                                self.hub_sort();
                                self.spawn_icon_fetchers(req);
                            }
                            _ => self.hub.error = Some(e),
                        },
                    }
                }
                Bg::HubList(..) => {}
                Bg::HubIcon(req, id, px) if req == self.hub.req => {
                    if let Some(e) = self.hub.items.iter_mut().find(|e| e.id == id) {
                        e.icon = Some(px);
                    }
                }
                Bg::HubIcon(..) => {}
                Bg::HubDetail(id, res) => {
                    if let Some(d) = self.hub_detail.as_mut().filter(|d| d.entry.id == id) {
                        d.info = Some(res);
                    }
                }
                Bg::BigIcon(id, px) => {
                    if let Some(d) = self.hub_detail.as_mut().filter(|d| d.entry.id == id) {
                        d.big = Some(px);
                    }
                }
                Bg::Image(want, img) => self.images.loaded(want, img),
                Bg::GhReleases(req, repo, res) => self.gh_releases(req, repo, res),
                Bg::NixInstalled(i) => {
                    self.nix.installed = i;
                    let rows = self.nix.rows();
                    self.nix.sel = self.nix.sel.min(rows.len().saturating_sub(1));
                    self.nix_spawn_looks(rows);
                }
                Bg::NixLooks(found) => self.nix.looks.extend(found),
                Bg::NixResults(req, res) => self.nix_results(req, res),
            }
        }
        let mut rescan = false;
        let mut toasts = Vec::new();
        let mut followup = None;
        for j in self.jobs.list.iter_mut() {
            if j.notified {
                continue;
            }
            match j.status() {
                Status::Running => {}
                Status::Done => {
                    j.notified = true;
                    rescan = true;
                    toasts.push(format!("✔ {} finished", j.title));
                    if let Some((title, cmd)) = j.shared.lock().unwrap().followup.take() {
                        followup = Some(Suspend::Shell { cmd, title });
                    }
                }
                Status::Failed(_) => {
                    j.notified = true;
                    toasts.push(format!("✘ {} failed — see Downloads (d)", j.title));
                }
            }
        }
        if let Some(t) = toasts.pop() {
            self.toast(t);
        }
        if followup.is_some() && self.suspend.is_none() {
            self.suspend = followup;
        }
        if rescan {
            self.rescan();
            if self.nixos.is_some() {
                self.nix_load_installed();
            }
            if self.upd.checked_at.is_some() {
                self.check_updates(false);
            }
        }
        if self
            .toast
            .as_ref()
            .is_some_and(|(_, t)| t.elapsed() > Duration::from_secs(5))
        {
            self.toast = None;
        }
    }

    fn spawn_icon_fetchers(&self, req: u64) {
        let work: Vec<(String, String)> = self
            .hub
            .items
            .iter()
            .filter_map(|e| Some((e.id.clone(), e.hub.icon_url.clone()?)))
            .collect();
        let chunk = work.len().div_ceil(4).max(1);
        for part in work.chunks(chunk) {
            let part = part.to_vec();
            let tx = self.tx.clone();
            std::thread::spawn(move || {
                for (id, url) in part {
                    if let Some(px) = flathub::fetch_icon(&url, scan::ICON_W, scan::ICON_H) {
                        if tx.send(Bg::HubIcon(req, id, px)).is_err() {
                            return;
                        }
                    }
                }
            });
        }
    }

    // ---------- actions ----------

    fn launch(&mut self, e: &AppEntry) {
        if e.terminal {
            match system::launch_argv(e) {
                Ok((argv, env)) => {
                    self.suspend = Some(Suspend::Run {
                        argv,
                        env,
                        title: e.name.clone(),
                    })
                }
                Err(err) => self.message("Launch failed", err),
            }
            return;
        }
        match system::launch(e) {
            Ok(()) => self.toast(format!("▶ Launched {}", e.name)),
            Err(err) => self.message("Launch failed", err),
        }
    }

    fn ask_uninstall(&mut self, e: AppEntry) {
        let plan = match &e.github {
            Some(repo) => {
                let files = github::uninstall_files(repo);
                if files.is_empty() {
                    UninstallPlan::Unsupported(format!(
                        "app_killer has no record of installing github.com/{repo}, so it can't tell which files to remove."
                    ))
                } else {
                    UninstallPlan::DeleteFiles(files)
                }
            }
            None => system::uninstall_plan(&e),
        };
        self.ask_uninstall_plan(e, plan);
    }

    fn ask_uninstall_plan(&mut self, e: AppEntry, plan: UninstallPlan) {
        let body = match &plan {
            UninstallPlan::Unsupported(m) => {
                self.message("Can't uninstall", m.clone());
                return;
            }
            UninstallPlan::Job(argv, _) => {
                format!("This will run:\n\n  {}", system::argv_to_shell(argv))
            }
            UninstallPlan::Interactive(cmd) => {
                format!(
                    "This needs administrator rights. app_killer will pause and run:\n\n  {cmd}"
                )
            }
            UninstallPlan::NixSystem(_) => format!(
                "{} was installed for everyone. app_killer will take it off its NixOS package list and rebuild the system. This needs administrator rights, so app_killer will pause and ask for your password.",
                e.name
            ),
            UninstallPlan::DeleteFiles(files) => format!(
                "{}These files will be deleted:\n\n{}",
                e.github
                    .as_ref()
                    .map(|r| format!("github.com/{r} will no longer be tracked.\n"))
                    .unwrap_or_default(),
                files
                    .iter()
                    .map(|f| format!("  {}", f.display()))
                    .collect::<Vec<_>>()
                    .join("\n")
            ),
        };
        self.modal = Modal::Confirm {
            title: format!("Uninstall {}?", e.name),
            body,
            yes: "✖  Yes, uninstall (y)".into(),
            action: Confirmed::Uninstall(Box::new(e), plan),
        };
    }

    fn do_uninstall(&mut self, e: AppEntry, plan: UninstallPlan) {
        match plan {
            UninstallPlan::Job(argv, env) => {
                self.jobs.spawn(
                    format!("Uninstall {}", e.name),
                    Some(e.id.clone()),
                    "Uninstall",
                    move |ctx| ctx.run(&argv, &env),
                );
                self.toast(format!("Uninstalling {} — progress in Downloads", e.name));
            }
            UninstallPlan::Interactive(cmd) => {
                self.suspend = Some(Suspend::Shell {
                    cmd,
                    title: format!("Uninstall {}", e.name),
                });
            }
            UninstallPlan::NixSystem(list) => match nixos::apply_command(&list) {
                Ok(cmd) => {
                    self.suspend = Some(Suspend::Shell {
                        cmd,
                        title: format!("Uninstall {} (NixOS rebuild)", e.name),
                    })
                }
                Err(err) => self.message("Can't uninstall", err),
            },
            UninstallPlan::DeleteFiles(files) => {
                let errs: Vec<String> = files
                    .iter()
                    .filter_map(|f| {
                        // Folders only ever come from GitHub installs, inside app_killer's own.
                        let r = if f.is_dir() && github::owned_path(f) {
                            std::fs::remove_dir_all(f)
                        } else {
                            std::fs::remove_file(f)
                        };
                        r.err().map(|er| format!("{}: {er}", f.display()))
                    })
                    .collect();
                if let Some(repo) = &e.github {
                    github::forget(repo);
                    self.cfg
                        .github_repos
                        .retain(|t| !t.repo.eq_ignore_ascii_case(repo));
                    self.cfg.save();
                }
                if errs.is_empty() {
                    self.toast(format!("✖ Removed {}", e.name));
                } else {
                    self.message("Uninstall problems", errs.join("\n"));
                }
                self.rescan();
            }
            UninstallPlan::Unsupported(m) => self.message("Can't uninstall", m),
        }
    }

    /// Ask to update the selected rows (or the highlighted one), or everything.
    fn ask_update(&mut self, all: bool) {
        let mut chosen: Vec<&Update> = if all {
            self.upd.items.iter().collect()
        } else {
            self.upd.items.iter().filter(|u| u.selected).collect()
        };
        if chosen.is_empty() {
            if let Some(u) = self.upd.items.get(self.upd.sel) {
                chosen.push(u);
            }
        }
        if chosen.is_empty() {
            self.toast(if self.upd.checking {
                "Still checking for updates…"
            } else {
                "Everything is up to date"
            });
            return;
        }
        let n = chosen.len();
        let plan = updates::plan(&chosen, all);
        let mut body = String::new();
        if !plan.jobs.is_empty() {
            body.push_str("In the background (progress in Downloads):\n");
            for j in &plan.jobs {
                body.push_str(&format!("  {}\n", system::argv_to_shell(&j.argv)));
            }
            body.push('\n');
        }
        if !plan.github.is_empty() {
            body.push_str("Download from GitHub, check the checksum, then install:\n");
            for g in &plan.github {
                body.push_str(&format!("  {} → {} ({})\n", g.repo, g.tag, g.asset.name));
            }
            body.push('\n');
        }
        if !plan.shell.is_empty() {
            body.push_str("Needs administrator rights; app_killer will pause and run:\n");
            for c in &plan.shell {
                body.push_str(&format!("  {c}\n"));
            }
            body.push('\n');
        }
        for note in &plan.notes {
            body.push_str(&format!("Note: {note}\n"));
        }
        let title = if all {
            "Update everything?".to_string()
        } else {
            format!("Update {n} item(s)?")
        };
        self.modal = Modal::Confirm {
            title,
            body: body.trim_end().to_string(),
            yes: "⬆  Yes, update (y)".into(),
            action: Confirmed::Update(plan),
        };
    }

    fn do_update(&mut self, plan: UpdatePlan) {
        for g in plan.github {
            self.github_job(g, "Update");
        }
        for j in plan.jobs {
            let (argv, env) = (j.argv, j.env);
            self.jobs
                .spawn(j.title, j.app_id, "Update", move |ctx| ctx.run(&argv, &env));
        }
        if !plan.shell.is_empty() {
            self.suspend = Some(Suspend::Shell {
                cmd: plan.shell.join(" ; "),
                title: "Update system packages".into(),
            });
        } else {
            self.toast("⬆ Updating — track progress in Downloads (d)");
        }
        for u in self.upd.items.iter_mut() {
            u.selected = false;
        }
    }

    fn refresh_package_lists(&mut self) {
        match updates::refresh_command() {
            Some(cmd) => {
                self.suspend = Some(Suspend::Shell {
                    cmd,
                    title: "Refresh package lists".into(),
                })
            }
            None => self.toast("Nothing to refresh — updates are checked live"),
        }
    }

    // ---------- GitHub ----------

    /// Download, verify and install a GitHub release in the background.
    fn github_job(&mut self, p: github::Pending, verb: &'static str) {
        let title = format!("{verb} {} {}", p.name, p.tag);
        self.jobs
            .spawn(title, Some(p.repo.clone()), verb, move |ctx| {
                github::run_install(ctx, &p)
            });
    }

    /// Open the "Install from GitHub" dialog, optionally with a repository filled in.
    pub fn open_github(&mut self, input: &str) {
        if !self.cfg.github_enabled {
            self.toast("GitHub is off; turn it on in Options (o) first");
            return;
        }
        let mut f = GhForm {
            input: input.to_string(),
            editing: input.is_empty(),
            prereleases: false,
            show_all: false,
            status: GhStatus::Idle,
            repo: None,
            releases: vec![],
            release: None,
            picks: vec![],
            hidden: vec![],
            pick: 0,
            row: 0,
            req: 0,
        };
        if !input.is_empty() {
            self.gh_fetch(&mut f);
        }
        self.modal = Modal::GitHub(Box::new(f));
    }

    fn gh_fetch(&mut self, f: &mut GhForm) {
        let Some(repo) = github::parse_repo(&f.input) else {
            f.status = GhStatus::Error("Type owner/name or paste a github.com link.".into());
            return;
        };
        if github::self_repo().is_some_and(|r| r.eq_ignore_ascii_case(&repo)) {
            f.status = GhStatus::Error(
                "That's app_killer itself: it updates from the Updates screen once GitHub is on."
                    .into(),
            );
            return;
        }
        if let Some(t) = self.cfg.tracked(&repo) {
            f.prereleases = t.prereleases;
        }
        f.req = f.req.wrapping_add(1);
        f.status = GhStatus::Loading;
        f.repo = Some(repo.clone());
        f.editing = false;
        let (req, tx) = (f.req, self.tx.clone());
        std::thread::spawn(move || {
            let res = github::fetch_releases(&repo);
            let _ = tx.send(Bg::GhReleases(req, repo, res));
        });
    }

    fn gh_releases(&mut self, req: u64, repo: String, res: Result<Vec<Release>, String>) {
        let hint = self.cfg.tracked(&repo).and_then(|t| t.asset_hint.clone());
        let Modal::GitHub(f) = &mut self.modal else {
            return;
        };
        if f.req != req || f.repo.as_deref() != Some(&repo) {
            return;
        }
        match res {
            Ok(rels) => {
                f.releases = rels;
                Self::gh_choose(f, hint.as_deref());
            }
            Err(e) => f.status = GhStatus::Error(e),
        }
    }

    /// Pick the newest suitable release and its best file.
    fn gh_choose(f: &mut GhForm, hint: Option<&str>) {
        let Some(rel) = github::latest(&f.releases, f.prereleases).cloned() else {
            f.status = GhStatus::Error(if f.releases.is_empty() {
                "This repository has no releases.".into()
            } else {
                "Only pre-releases are published; tick \"Include pre-releases\" to see them.".into()
            });
            f.release = None;
            f.picks.clear();
            return;
        };
        let (picks, hidden) =
            github::candidates(&rel, github::arch(), &github::allowed_kinds(f.show_all));
        f.pick = hint
            .and_then(|h| github::pick_for(&rel, Some(h)))
            .and_then(|p| picks.iter().position(|x| *x == p))
            .unwrap_or(0);
        f.hidden = hidden;
        f.status = if picks.is_empty() {
            GhStatus::Error(format!(
                "Release {} has no file app_killer can install on this computer ({}). Tick Show all files to see every file and why it doesn't fit.",
                rel.tag,
                github::arch().label()
            ))
        } else {
            GhStatus::Ready
        };
        f.row = if github::ambiguous(&picks) {
            GhForm::FIRST_PICK + f.pick
        } else {
            GhForm::FIRST_PICK + picks.len()
        };
        f.picks = picks;
        f.release = Some(rel);
    }

    fn gh_install(&mut self) {
        let Modal::GitHub(f) = std::mem::replace(&mut self.modal, Modal::None) else {
            return;
        };
        let (Some(repo), Some(rel), Some(pick)) = (
            f.repo.clone(),
            f.release.clone(),
            f.picks.get(f.pick).cloned(),
        ) else {
            self.modal = Modal::GitHub(f);
            return;
        };
        let t = TrackedRepo {
            repo: repo.clone(),
            prereleases: f.prereleases,
            asset_hint: Some(github::hint_for(&pick.asset.name, &rel.tag)),
        };
        match self
            .cfg
            .github_repos
            .iter_mut()
            .find(|x| x.repo.eq_ignore_ascii_case(&repo))
        {
            Some(x) => *x = t,
            None => self.cfg.github_repos.push(t),
        }
        self.cfg.save();
        let name = repo.rsplit('/').next().unwrap_or(&repo).to_string();
        self.github_job(
            github::Pending {
                repo,
                name: name.clone(),
                tag: rel.tag.clone(),
                asset: pick.asset,
                kind: pick.kind,
                is_self: false,
                release: rel,
            },
            "Install",
        );
        self.toast(format!(
            "⬇ Installing {name} from GitHub — progress in Downloads (d)"
        ));
    }

    fn gh_key(&mut self, k: KeyEvent) {
        let Modal::GitHub(f) = &mut self.modal else {
            return;
        };
        if f.editing {
            match k.code {
                KeyCode::Enter => {
                    let mut f = match std::mem::replace(&mut self.modal, Modal::None) {
                        Modal::GitHub(f) => f,
                        _ => return,
                    };
                    self.gh_fetch(&mut f);
                    self.modal = Modal::GitHub(f);
                }
                KeyCode::Esc => self.modal = Modal::None,
                KeyCode::Down | KeyCode::Tab => {
                    f.editing = false;
                    f.row = 1;
                }
                KeyCode::Backspace => {
                    f.input.pop();
                }
                KeyCode::Char(c) => f.input.push(c),
                _ => {}
            }
            return;
        }
        let rows = f.rows();
        match k.code {
            KeyCode::Esc | KeyCode::Char('q') => self.modal = Modal::None,
            KeyCode::Up | KeyCode::Char('k') | KeyCode::BackTab => {
                f.row = (f.row + rows - 1) % rows
            }
            KeyCode::Down | KeyCode::Char('j') | KeyCode::Tab => f.row = (f.row + 1) % rows,
            KeyCode::Left | KeyCode::Right if f.row >= f.install_row() => {
                f.row = if f.row == f.install_row() {
                    f.row + 1
                } else {
                    f.install_row()
                }
            }
            KeyCode::Char('i') => {
                if f.status == GhStatus::Ready {
                    self.gh_install();
                }
            }
            KeyCode::Enter | KeyCode::Char(' ') => {
                let row = f.row;
                self.activate(Hit::GhRow(row));
            }
            _ => {}
        }
    }

    fn gh_row(&mut self, row: usize) {
        let hint = {
            let Modal::GitHub(f) = &self.modal else {
                return;
            };
            f.repo
                .as_deref()
                .and_then(|r| self.cfg.tracked(r))
                .and_then(|t| t.asset_hint.clone())
        };
        let Modal::GitHub(f) = &mut self.modal else {
            return;
        };
        f.row = row;
        match row {
            0 => f.editing = true,
            1 => {
                f.prereleases = !f.prereleases;
                if !f.releases.is_empty() {
                    Self::gh_choose(f, hint.as_deref());
                }
            }
            2 => {
                f.show_all = !f.show_all;
                if !f.releases.is_empty() {
                    Self::gh_choose(f, hint.as_deref());
                }
                f.row = 2;
            }
            r if r < f.install_row() => f.pick = r - GhForm::FIRST_PICK,
            r if r == f.install_row() => {
                if f.status == GhStatus::Ready {
                    self.gh_install();
                }
            }
            _ => self.modal = Modal::None,
        }
    }

    pub fn handle_drop(&mut self, text: &str) {
        let trimmed = text.trim();
        if trimmed.contains("github.com/") && !trimmed.contains('\n') {
            if let Some(repo) = github::parse_repo(trimmed) {
                self.open_github(&repo);
                return;
            }
        }
        let Some(path) = parse_dropped(text) else {
            return;
        };
        let lower = path.to_string_lossy().to_lowercase();
        let source = if lower.ends_with(".flatpak") {
            InstallSource::Bundle(path.clone())
        } else if lower.ends_with(".flatpakref") {
            let name = std::fs::read_to_string(&path).ok().and_then(|t| {
                scan::parse_ini_section(&t, "[Flatpak Ref]")
                    .get("Name")
                    .cloned()
            });
            InstallSource::Ref(path.clone(), name)
        } else {
            self.toast(format!("Not a Flatpak file: {}", path.display()));
            return;
        };
        if self.flatpak_missing() {
            return;
        }
        if !path.exists() {
            self.message(
                "File not found",
                format!("{} does not exist.", path.display()),
            );
            return;
        }
        self.open_install(source);
    }

    fn open_install(&mut self, source: InstallSource) {
        let custom = dirs::home_dir()
            .map(|h| h.join("flatpak-apps").display().to_string())
            .unwrap_or_default();
        self.modal = Modal::Install(Box::new(InstallForm {
            source,
            scope: 0,
            custom,
            editing: false,
            perms: [None; 4],
            row: 0,
        }));
    }

    fn start_install(&mut self, form: InstallForm) {
        let mut env: Vec<(String, String)> = Vec::new();
        let scope = if form.scope == 1 {
            "--system"
        } else {
            "--user"
        }
        .to_string();
        if form.scope == 2 {
            let dir = expand_tilde(&form.custom);
            if form.custom.trim().is_empty() {
                self.message("Install", "Please enter a custom installation path.");
                return;
            }
            if let Err(e) = std::fs::create_dir_all(&dir) {
                self.message("Install", format!("Can't create {}: {e}", dir.display()));
                return;
            }
            if !self.cfg.extra_flatpak_dirs.contains(&dir) {
                self.cfg.extra_flatpak_dirs.push(dir.clone());
                self.cfg.save();
            }
            env.push(("FLATPAK_USER_DIR".into(), dir.display().to_string()));
        }
        let perms = form.perms;
        let fp = |v: &[&str]| -> Vec<String> { v.iter().map(|s| s.to_string()).collect() };
        let overrides = move |ctx: &crate::jobs::Ctx,
                              id: &str,
                              env: &[(String, String)]|
              -> Result<(), String> {
            let args: Vec<String> = perms
                .iter()
                .enumerate()
                .filter_map(|(i, p)| p.map(|a| system::perm_override_arg(i, a)))
                .collect();
            if args.is_empty() {
                return Ok(());
            }
            ctx.log("Applying permission overrides…");
            let mut argv = fp(&["flatpak", "override", "--user"]);
            argv.extend(args);
            argv.push(id.to_string());
            ctx.run(&argv, env)
        };
        match form.source {
            InstallSource::Flathub { id, name } => {
                let id2 = id.clone();
                self.jobs
                    .spawn(format!("Install {name}"), Some(id), "Install", move |ctx| {
                        ctx.run(
                            &fp(&[
                                "flatpak",
                                "remote-add",
                                "--if-not-exists",
                                &scope,
                                "flathub",
                                flathub::REPO,
                            ]),
                            &env,
                        )?;
                        ctx.run(
                            &fp(&["flatpak", "install", "-y", &scope, "flathub", &id2]),
                            &env,
                        )?;
                        overrides(ctx, &id2, &env)
                    });
            }
            InstallSource::Bundle(path) => {
                let fname = path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string();
                self.jobs.spawn(format!("Install {fname}"), None, "Install", move |ctx| {
                    let before = system::list_flatpak_apps(&scope, &env);
                    let p = path.display().to_string();
                    ctx.run(&fp(&["flatpak", "install", "-y", &scope, "--bundle", &p]), &env)?;
                    let after = system::list_flatpak_apps(&scope, &env);
                    match after.iter().find(|a| !before.contains(a)) {
                        Some(id) => {
                            ctx.log(format!("Installed application: {id}"));
                            overrides(ctx, id, &env)
                        }
                        None => {
                            ctx.log("Couldn't detect a newly installed app id; permissions left unchanged.");
                            Ok(())
                        }
                    }
                });
            }
            InstallSource::Ref(path, name) => {
                let title = name.clone().unwrap_or_else(|| path.display().to_string());
                self.jobs.spawn(
                    format!("Install {title}"),
                    name.clone(),
                    "Install",
                    move |ctx| {
                        let p = path.display().to_string();
                        ctx.run(
                            &fp(&["flatpak", "install", "-y", &scope, "--from", &p]),
                            &env,
                        )?;
                        match name {
                            Some(id) => overrides(ctx, &id, &env),
                            None => Ok(()),
                        }
                    },
                );
            }
        }
        self.toast("⬇ Install started — track it in Downloads (d)");
    }

    fn show_screenshots(&mut self) {
        let Some(d) = &self.hub_detail else { return };
        let shots = match &d.info {
            Some(Ok(info)) => info.screenshots.clone(),
            None => {
                self.toast("Still loading app info…");
                return;
            }
            _ => vec![],
        };
        if shots.is_empty() {
            self.message(
                "Screenshots",
                "Screenshot info couldn't be found for this application.",
            );
        } else if system::which("imgcat").is_none() {
            self.message(
                "Screenshots",
                "imgcat isn't installed, so screenshot info couldn't be found/displayed.",
            );
        } else {
            self.suspend = Some(Suspend::Screenshots {
                name: d.entry.name.clone(),
                urls: shots,
            });
        }
    }

    fn activate(&mut self, hit: Hit) {
        match hit {
            Hit::TopFlathub => self.open_flathub(),
            Hit::TopNix => self.open_nix(),
            Hit::NixSearch => self.nix.searching = true,
            Hit::NixRow(i) => {
                self.nix.sel = i;
                self.nix_activate();
            }
            Hit::NixFormRow(i) => {
                if let Modal::NixInstall(f) = &mut self.modal {
                    f.row = i;
                }
                self.nix_form_activate();
            }
            Hit::TopDownloads => self.go(Screen::Downloads),
            Hit::TopOptions => {
                let t = match self.screen {
                    Screen::Detail => self.detail.as_ref().map(|d| d.entry.clone()),
                    Screen::Main => self.filtered().get(self.sel).map(|&i| self.apps[i].clone()),
                    _ => None,
                };
                self.open_options(t);
            }
            Hit::KindTab(i) => {
                self.kind_tab = i;
                self.sel = 0;
                self.scroll = 0;
            }
            Hit::Back => self.back(),
            Hit::AddGitHub => self.open_github(""),
            Hit::GhRow(r) => self.gh_row(r),
            Hit::Card(i) => {
                self.sel = i;
                self.top_focus = None;
                self.open_selected();
            }
            Hit::HubCard(i) => {
                self.hub.sel = i;
                if let Some(e) = self.hub.items.get(i).cloned() {
                    self.open_hub_detail(e);
                }
            }
            Hit::HubNav(i) => {
                self.hub.nav_idx = i;
                if i < CATEGORIES.len() {
                    if self.hub.cat != i || self.hub.error.is_some() || self.hub.query.is_some() {
                        self.hub.query = None;
                        self.hub.search.clear();
                        self.hub.searching = false;
                        self.hub.cat = i;
                        self.hub_reload();
                    }
                } else {
                    let s = Sort::ALL[i - CATEGORIES.len()];
                    if self.hub.sort == s {
                        self.hub.reverse = !self.hub.reverse;
                    } else {
                        self.hub.sort = s;
                        self.hub.reverse = false;
                    }
                    self.hub_sort();
                }
            }
            Hit::BtnPrimary | Hit::BtnClose | Hit::BtnUninstall | Hit::BtnScreens => {
                self.activate_button(hit)
            }
            Hit::DlRow(i) => {
                self.dl_sel = i;
                if let Some(j) = self.jobs.list.get(i) {
                    self.log_scroll = None;
                    self.go(Screen::JobLog(j.id));
                }
            }
            Hit::OptRow(i) => {
                self.opts.row = i;
                self.activate_option();
            }
            Hit::FormRow(i) => {
                if let Modal::Install(f) = &mut self.modal {
                    f.row = i;
                }
                self.activate_form();
            }
            Hit::ModalYes => self.modal_confirm(),
            Hit::TopUpdates => self.open_updates(),
            Hit::MainSearch => {
                self.searching = true;
                self.top_focus = None;
            }
            Hit::HubSearch => {
                self.hub.searching = true;
                self.hub.nav_focus = false;
            }
            Hit::UpdRow(i) => {
                self.upd.sel = i;
                if let Some(u) = self.upd.items.get_mut(i) {
                    u.selected = !u.selected;
                }
            }
            Hit::BtnUpdCheck => {
                if !self.upd.checking {
                    self.check_updates(true);
                }
            }
            Hit::BtnUpdSelected => self.ask_update(false),
            Hit::BtnUpdAll => self.ask_update(true),
            Hit::BtnUpdRefresh => self.refresh_package_lists(),
            Hit::ModalNo => self.modal = Modal::None,
        }
    }

    fn activate_button(&mut self, hit: Hit) {
        match self.screen {
            Screen::Detail => {
                let Some(d) = &self.detail else { return };
                let e = d.entry.clone();
                match hit {
                    Hit::BtnPrimary => match self
                        .jobs
                        .active_for(e.github.as_deref().unwrap_or(&e.id))
                        .map(|j| j.id)
                    {
                        Some(jid) => {
                            self.log_scroll = None;
                            self.go(Screen::JobLog(jid));
                        }
                        None => self.launch(&e),
                    },
                    Hit::BtnClose => self.back(),
                    Hit::BtnUninstall => self.ask_uninstall(e),
                    _ => {}
                }
            }
            Screen::HubDetail => {
                let Some(d) = &self.hub_detail else { return };
                let e = d.entry.clone();
                match hit {
                    Hit::BtnPrimary => {
                        if let Some(jid) = self.jobs.active_for(&e.id).map(|j| j.id) {
                            self.log_scroll = None;
                            self.go(Screen::JobLog(jid));
                        } else if let Some(local) = self.local_by_id(&e.id).cloned() {
                            self.launch(&local);
                        } else {
                            self.open_install(InstallSource::Flathub {
                                id: e.id.clone(),
                                name: e.name.clone(),
                            });
                        }
                    }
                    Hit::BtnClose => self.back(),
                    Hit::BtnUninstall => {
                        if let Some(local) = self.local_by_id(&e.id).cloned() {
                            self.ask_uninstall(local);
                        }
                    }
                    Hit::BtnScreens => self.show_screenshots(),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn cycle_theme(&mut self, d: isize) {
        let names = crate::theme::names();
        let n = names.len() as isize;
        let cur = crate::theme::index_of(&self.cfg.theme) as isize;
        let next = names[((cur + d) % n + n) as usize % n as usize];
        self.cfg.theme = next.to_string();
        self.cfg.save();
        self.toast(format!("Theme: {next}"));
    }

    fn activate_option(&mut self) {
        let items = self.option_items();
        let Some(&item) = items.get(self.opts.row) else {
            return;
        };
        match item {
            OptItem::Flathub => {
                self.cfg.flathub_enabled = !self.cfg.flathub_enabled;
                self.cfg.save();
                self.toast(if self.cfg.flathub_enabled {
                    "Flathub enabled"
                } else {
                    "Flathub disabled"
                });
            }
            OptItem::Flatpak => self.flatpak_option(),
            OptItem::Theme => self.cycle_theme(1),
            OptItem::NixSearch => {
                self.cfg.nix_search_local = !self.cfg.nix_search_local;
                self.cfg.save();
                self.toast(if self.cfg.nix_search_local {
                    "NixOS search: this computer (nix search)"
                } else {
                    "NixOS search: search.nixos.org"
                });
            }
            OptItem::AutoUpdate => {
                self.cfg.check_updates_on_startup = !self.cfg.check_updates_on_startup;
                self.cfg.save();
            }
            OptItem::SideMenu => {
                self.cfg.side_menu = !self.cfg.side_menu;
                self.cfg.save();
            }
            OptItem::SharpIcons => {
                self.cfg.sharp_icons = !self.cfg.sharp_icons;
                self.cfg.save();
                if self.cfg.sharp_icons && !self.gfx_checked {
                    self.toast(
                        "Sharp icons: restart app_killer to check this terminal for image support",
                    );
                }
            }
            OptItem::GitHub => {
                self.cfg.github_enabled = !self.cfg.github_enabled;
                self.cfg.save();
                if self.cfg.github_enabled {
                    self.toast(
                        "GitHub on: app_killer now checks its own releases and the repos you add",
                    );
                    self.check_updates(false);
                } else {
                    self.toast("GitHub off: app_killer no longer contacts GitHub");
                    self.upd
                        .items
                        .retain(|u| u.source != updates::Source::GitHub);
                }
            }
            OptItem::Repo(i) => {
                if let Some(t) = self.cfg.github_repos.get_mut(i) {
                    t.prereleases = !t.prereleases;
                    let msg = format!(
                        "{}: pre-releases {}",
                        t.repo,
                        if t.prereleases { "included" } else { "skipped" }
                    );
                    self.cfg.save();
                    self.toast(msg);
                }
            }
            OptItem::AddRepo => self.open_github(""),
            OptItem::Perm(i) => self.opts.desired[i] ^= true,
            OptItem::Apply => {
                let (Some(t), Some(Ok(cur))) = (&self.opts.target, &self.opts.current) else {
                    return;
                };
                let t = t.clone();
                match system::apply_perms(&t, *cur, self.opts.desired) {
                    Ok(0) => self.toast("No permission changes to apply"),
                    Ok(n) => {
                        self.toast(format!("Applied {n} permission change(s) to {}", t.name));
                        self.opts.current = Some(system::read_perms(&t));
                        if let Some(Ok(p)) = &self.opts.current {
                            self.opts.desired = *p;
                        }
                    }
                    Err(e) => self.message("Couldn't change permissions", e),
                }
            }
        }
    }

    /// Save the current theme as an editable theme file (same format as play_killer's).
    fn export_theme(&mut self) {
        let Some(dir) = Config::dir().map(|d| d.join("themes")) else {
            return;
        };
        let base = crate::theme::source(&self.cfg.theme);
        let stem = format!("my-{}", base.name);
        let name = (1..)
            .map(|i| {
                if i == 1 {
                    stem.clone()
                } else {
                    format!("{stem}-{i}")
                }
            })
            .find(|n| !dir.join(format!("{n}.theme")).exists() && !crate::theme::is_builtin(n))
            .unwrap_or(stem);
        let mut t = base;
        t.name = Box::leak(name.clone().into_boxed_str());
        let path = dir.join(format!("{name}.theme"));
        let res = std::fs::create_dir_all(&dir)
            .and_then(|_| std::fs::write(&path, crate::theme::serialize(&t)));
        match res {
            Ok(()) => {
                let errors = crate::theme::load(&dir);
                self.cfg.theme = name;
                self.cfg.save();
                if errors.is_empty() {
                    self.message(
                        "Theme saved",
                        format!("Saved as {}.\n\nEdit the colours in any text editor, then restart app_killer (or pick the theme again) to see them. The file also works in play_killer.", path.display()),
                    );
                } else {
                    self.message("Theme files", errors.join("\n"));
                }
            }
            Err(e) => self.message(
                "Couldn't save the theme",
                format!("{}: {e}", path.display()),
            ),
        }
    }

    /// Stop tracking the repository on the selected Options row (the app stays installed).
    fn untrack_selected(&mut self) {
        let items = self.option_items();
        if let Some(OptItem::Repo(i)) = items.get(self.opts.row) {
            let t = self.cfg.github_repos.remove(*i);
            self.cfg.save();
            self.upd.items.retain(|u| {
                !(u.source == updates::Source::GitHub && u.id.eq_ignore_ascii_case(&t.repo))
            });
            self.toast(format!(
                "Stopped tracking {} (anything installed stays installed)",
                t.repo
            ));
            self.opts.row = self.opts.row.min(self.option_items().len() - 1);
        }
    }

    fn activate_form(&mut self) {
        let Modal::Install(f) = &mut self.modal else {
            return;
        };
        match f.row {
            0 | 1 => f.scope = f.row,
            2 => {
                f.scope = 2;
                f.editing = !f.editing;
            }
            3..=6 => f.perms[f.row - 3] = cycle(f.perms[f.row - 3]),
            7 => {
                if let Modal::Install(form) = std::mem::replace(&mut self.modal, Modal::None) {
                    self.start_install(*form);
                }
            }
            _ => self.modal = Modal::None,
        }
    }

    fn modal_confirm(&mut self) {
        match std::mem::replace(&mut self.modal, Modal::None) {
            Modal::Confirm {
                action: Confirmed::Uninstall(entry, plan),
                ..
            } => self.do_uninstall(*entry, plan),
            Modal::Confirm {
                action: Confirmed::Update(plan),
                ..
            } => self.do_update(plan),
            Modal::Confirm {
                action: Confirmed::NixSetup,
                ..
            } => self.nix_do_setup(),
            Modal::Confirm {
                action: Confirmed::FlatpakSetup,
                ..
            } => self.flatpak_do_setup(true),
            Modal::Confirm {
                action: Confirmed::FlatpakOff,
                ..
            } => self.flatpak_do_setup(false),
            Modal::PathInput(s) => self.handle_drop(&s),
            Modal::Install(f) => self.modal = Modal::Install(f),
            _ => {}
        }
    }

    // ---------- input ----------

    pub fn on_paste(&mut self, s: &str) {
        match &mut self.modal {
            Modal::PathInput(buf) => buf.push_str(s.trim()),
            Modal::GitHub(f) if f.editing => f.input.push_str(s.trim()),
            Modal::Install(f) if f.editing => f.custom.push_str(s.trim()),
            _ if self.screen == Screen::Main && self.searching => self.filter.push_str(s.trim()),
            _ if self.screen == Screen::Nix && self.nix.searching => {
                self.nix.search.push_str(s.trim())
            }
            _ if self.screen == Screen::Flathub && self.hub.searching => {
                self.hub.search.push_str(s.trim())
            }
            _ => self.handle_drop(s),
        }
    }

    pub fn on_mouse(&mut self, m: MouseEvent) {
        let hit = self
            .hits
            .iter()
            .rev()
            .find(|(r, _)| {
                m.column >= r.x
                    && m.column < r.x + r.width
                    && m.row >= r.y
                    && m.row < r.y + r.height
            })
            .map(|(_, h)| *h);
        match m.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                let Some(h) = hit else { return };
                let double = self
                    .last_click
                    .is_some_and(|(lh, t)| lh == h && t.elapsed() < Duration::from_millis(450));
                self.last_click = Some((h, Instant::now()));
                match h {
                    // single click selects, double click (or click on selected) opens
                    Hit::Card(i) if !(double || self.sel == i) => {
                        self.sel = i;
                        self.top_focus = None;
                    }
                    Hit::HubCard(i) if !(double || self.hub.sel == i) => {
                        self.hub.sel = i;
                        self.hub.nav_focus = false;
                    }
                    Hit::DlRow(i) if !(double || self.dl_sel == i) => self.dl_sel = i,
                    Hit::NixRow(i) if !(double || self.nix.sel == i) => {
                        self.nix.sel = i;
                        self.nix.searching = false;
                    }
                    _ => self.activate(h),
                }
            }
            MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
                let down = matches!(m.kind, MouseEventKind::ScrollDown);
                let code = if down { KeyCode::Down } else { KeyCode::Up };
                if !matches!(self.modal, Modal::None) {
                    return;
                }
                match self.screen {
                    Screen::Main => {
                        let n = self.filtered().len();
                        move_grid(&mut self.sel, n, self.cols, code);
                    }
                    Screen::Flathub => {
                        move_grid(&mut self.hub.sel, self.hub.items.len(), self.hub.cols, code);
                    }
                    Screen::Nix => {
                        let n = self.nix.rows().len();
                        move_grid(&mut self.nix.sel, n, self.nix.cols.max(1), code);
                    }
                    Screen::Updates => {
                        let n = self.upd.items.len().saturating_sub(1);
                        self.upd.sel = if down {
                            (self.upd.sel + 1).min(n)
                        } else {
                            self.upd.sel.saturating_sub(1)
                        };
                    }
                    _ => self.scroll_screen(if down { 3 } else { -3 }),
                }
            }
            _ => {}
        }
    }

    fn scroll_screen(&mut self, d: i32) {
        let apply = |v: &mut u16| *v = (*v as i32 + d).max(0) as u16;
        match self.screen {
            Screen::Detail => {
                if let Some(s) = self.detail.as_mut() {
                    apply(&mut s.scroll)
                }
            }
            Screen::HubDetail => {
                if let Some(s) = self.hub_detail.as_mut() {
                    apply(&mut s.scroll)
                }
            }
            Screen::JobLog(id) => {
                let len = self
                    .jobs
                    .get(id)
                    .map(|j| j.shared.lock().unwrap().log.len())
                    .unwrap_or(0) as u16;
                let mut v = self.log_scroll.unwrap_or(len.saturating_sub(1));
                apply(&mut v);
                self.log_scroll = if v as usize + 1 >= len as usize {
                    None
                } else {
                    Some(v)
                };
            }
            _ => {}
        }
    }

    pub fn on_key(&mut self, k: KeyEvent) {
        if k.modifiers.contains(KeyModifiers::CONTROL) && k.code == KeyCode::Char('c') {
            self.quit = true;
            return;
        }
        if !matches!(self.modal, Modal::None) {
            self.modal_key(k);
            return;
        }
        match self.screen {
            Screen::Main => self.main_key(k),
            Screen::Detail | Screen::HubDetail => self.detail_key(k),
            Screen::Options => self.options_key(k),
            Screen::Flathub => self.hub_key(k),
            Screen::Downloads => self.downloads_key(k),
            Screen::Updates => self.updates_key(k),
            Screen::Nix => self.nix_key(k),
            Screen::JobLog(_) => match k.code {
                KeyCode::Esc | KeyCode::Char('q') | KeyCode::Backspace => self.back(),
                KeyCode::Up | KeyCode::Char('k') => self.scroll_screen(-1),
                KeyCode::Down | KeyCode::Char('j') => self.scroll_screen(1),
                KeyCode::PageUp => self.scroll_screen(-15),
                KeyCode::PageDown => self.scroll_screen(15),
                KeyCode::End | KeyCode::Char('G') => self.log_scroll = None,
                KeyCode::Home | KeyCode::Char('g') => self.log_scroll = Some(0),
                _ => {}
            },
        }
    }

    fn modal_key(&mut self, k: KeyEvent) {
        match &mut self.modal {
            Modal::Message { .. } => {
                if matches!(
                    k.code,
                    KeyCode::Enter | KeyCode::Esc | KeyCode::Char(' ') | KeyCode::Char('q')
                ) {
                    self.modal = Modal::None;
                }
            }
            Modal::Confirm { .. } => match k.code {
                KeyCode::Char('y') | KeyCode::Enter => self.modal_confirm(),
                KeyCode::Char('n') | KeyCode::Esc | KeyCode::Char('q') => self.modal = Modal::None,
                _ => {}
            },
            Modal::PathInput(buf) => match k.code {
                KeyCode::Enter => self.modal_confirm(),
                KeyCode::Esc => self.modal = Modal::None,
                KeyCode::Backspace => {
                    buf.pop();
                }
                KeyCode::Char(c) => buf.push(c),
                _ => {}
            },
            Modal::Install(f) => {
                if f.editing {
                    match k.code {
                        KeyCode::Enter | KeyCode::Esc | KeyCode::Tab => f.editing = false,
                        KeyCode::Backspace => {
                            f.custom.pop();
                        }
                        KeyCode::Char(c) => f.custom.push(c),
                        _ => {}
                    }
                    return;
                }
                match k.code {
                    KeyCode::Esc | KeyCode::Char('q') => self.modal = Modal::None,
                    KeyCode::Up | KeyCode::Char('k') | KeyCode::BackTab => {
                        f.row = (f.row + FORM_ROWS - 1) % FORM_ROWS
                    }
                    KeyCode::Down | KeyCode::Char('j') | KeyCode::Tab => {
                        f.row = (f.row + 1) % FORM_ROWS
                    }
                    KeyCode::Left | KeyCode::Right if f.row >= 7 => {
                        f.row = if f.row == 7 { 8 } else { 7 }
                    }
                    KeyCode::Char('i') => {
                        f.row = 7;
                        self.activate_form();
                    }
                    KeyCode::Enter | KeyCode::Char(' ') => self.activate_form(),
                    _ => {}
                }
            }
            Modal::GitHub(_) => self.gh_key(k),
            Modal::NixInstall(_) => self.nix_form_key(k),
            Modal::None => {}
        }
    }

    fn main_key(&mut self, k: KeyEvent) {
        if self.searching {
            match k.code {
                KeyCode::Esc => {
                    self.searching = false;
                    self.filter.clear();
                }
                KeyCode::Enter | KeyCode::Down => self.searching = false,
                KeyCode::Backspace => {
                    self.filter.pop();
                }
                KeyCode::Char(c) => {
                    self.filter.push(c);
                    self.sel = 0;
                }
                _ => {}
            }
            return;
        }
        if let Some(tf) = self.top_focus {
            let btns = self.top_buttons();
            match k.code {
                KeyCode::Left => self.top_focus = Some(tf.saturating_sub(1)),
                KeyCode::Right => self.top_focus = Some((tf + 1).min(btns.len() - 1)),
                KeyCode::Down | KeyCode::Tab | KeyCode::Esc => self.top_focus = None,
                KeyCode::Enter | KeyCode::Char(' ') => {
                    if let Some(&h) = btns.get(tf) {
                        self.top_focus = None;
                        self.activate(h);
                    }
                }
                KeyCode::Char('q') => self.quit = true,
                _ => {}
            }
            return;
        }
        let n = self.filtered().len();
        match k.code {
            KeyCode::Char('q') => self.quit = true,
            KeyCode::Esc if !self.filter.is_empty() => self.filter.clear(),
            KeyCode::Char('/') => self.searching = true,
            KeyCode::Enter => self.open_selected(),
            KeyCode::Tab => self.top_focus = Some(0),
            KeyCode::Char('o') => self.activate(Hit::TopOptions),
            KeyCode::Char('d') => self.go(Screen::Downloads),
            KeyCode::Char('u') => self.open_updates(),
            KeyCode::Char('f') => self.open_flathub(),
            KeyCode::Char('n') if self.nixos.is_some() => self.open_nix(),
            KeyCode::Char('i') => self.modal = Modal::PathInput(String::new()),
            KeyCode::Char('a') => self.open_github(""),
            KeyCode::F(3) => {
                self.cfg.side_menu = !self.cfg.side_menu;
                self.cfg.save();
            }
            KeyCode::Char('[') => {
                self.activate(Hit::KindTab((self.kind_tab + CATS.len() - 1) % CATS.len()))
            }
            KeyCode::Char(']') => self.activate(Hit::KindTab((self.kind_tab + 1) % CATS.len())),
            KeyCode::Char('r') => {
                self.rescan();
                self.toast("Rescanning installed software…");
            }
            KeyCode::Char(c @ '1'..='6') => self.activate(Hit::KindTab(c as usize - '1' as usize)),
            KeyCode::Up | KeyCode::Char('k') if self.sel < self.cols => self.top_focus = Some(0),
            code => {
                move_grid(&mut self.sel, n, self.cols, code);
            }
        }
    }

    fn detail_key(&mut self, k: KeyEvent) {
        let hub = self.screen == Screen::HubDetail;
        let btns = if hub {
            self.hub_buttons()
        } else {
            self.detail_buttons()
        };
        let cur = if hub {
            self.hub_detail.as_ref().map(|d| d.btn)
        } else {
            self.detail.as_ref().map(|d| d.btn)
        };
        let Some(cur) = cur else {
            self.back();
            return;
        };
        let cur = cur.min(btns.len() - 1);
        let set = |app: &mut App, v: usize| {
            if hub {
                if let Some(d) = app.hub_detail.as_mut() {
                    d.btn = v;
                }
            } else if let Some(d) = app.detail.as_mut() {
                d.btn = v;
            }
        };
        match k.code {
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Backspace => self.back(),
            KeyCode::Left | KeyCode::Char('h') | KeyCode::BackTab => {
                set(self, (cur + btns.len() - 1) % btns.len())
            }
            KeyCode::Right | KeyCode::Char('l') | KeyCode::Tab => set(self, (cur + 1) % btns.len()),
            KeyCode::Enter | KeyCode::Char(' ') => self.activate_button(btns[cur]),
            KeyCode::Up | KeyCode::Char('k') => self.scroll_screen(-1),
            KeyCode::Down | KeyCode::Char('j') => self.scroll_screen(1),
            KeyCode::PageUp => self.scroll_screen(-15),
            KeyCode::PageDown => self.scroll_screen(15),
            KeyCode::Char('s') if hub => self.show_screenshots(),
            KeyCode::Char('d') => self.go(Screen::Downloads),
            KeyCode::Char('u') => self.open_updates(),
            KeyCode::Char('p') | KeyCode::Char('o') => {
                let t = if hub {
                    self.hub_detail
                        .as_ref()
                        .and_then(|d| self.local_by_id(&d.entry.id).cloned())
                } else {
                    self.detail.as_ref().map(|d| d.entry.clone())
                };
                self.open_options(t);
            }
            _ => {}
        }
    }

    fn options_key(&mut self, k: KeyEvent) {
        let items = self.option_items();
        let rows = items.len();
        let cur = items.get(self.opts.row).copied();
        match k.code {
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Backspace => self.back(),
            KeyCode::Up | KeyCode::Char('k') | KeyCode::BackTab => {
                self.opts.row = (self.opts.row + rows - 1) % rows
            }
            KeyCode::Down | KeyCode::Char('j') | KeyCode::Tab => {
                self.opts.row = (self.opts.row + 1) % rows
            }
            KeyCode::Enter | KeyCode::Char(' ') => self.activate_option(),
            KeyCode::Left | KeyCode::Char('h') if cur == Some(OptItem::Theme) => {
                self.cycle_theme(-1)
            }
            KeyCode::Right | KeyCode::Char('l') if cur == Some(OptItem::Theme) => {
                self.cycle_theme(1)
            }
            KeyCode::Char('e') if cur == Some(OptItem::Theme) => self.export_theme(),
            KeyCode::Delete | KeyCode::Char('x') if matches!(cur, Some(OptItem::Repo(_))) => {
                self.untrack_selected()
            }
            KeyCode::Char('a') => {
                if let Some(i) = items.iter().position(|x| *x == OptItem::Apply) {
                    self.opts.row = i;
                    self.activate_option();
                }
            }
            _ => {}
        }
    }

    fn hub_key(&mut self, k: KeyEvent) {
        if self.hub.searching {
            match k.code {
                KeyCode::Enter => {
                    self.hub.searching = false;
                    self.hub_search_submit();
                }
                KeyCode::Esc => self.clear_hub_search(),
                KeyCode::Down | KeyCode::Tab => self.hub.searching = false,
                KeyCode::Backspace => {
                    self.hub.search.pop();
                }
                KeyCode::Char(c) => self.hub.search.push(c),
                _ => {}
            }
            return;
        }
        if k.code == KeyCode::Char('/') {
            self.hub.searching = true;
            self.hub.nav_focus = false;
            return;
        }
        if k.code == KeyCode::Esc && self.hub.query.is_some() {
            self.clear_hub_search();
            return;
        }
        if self.hub.nav_focus {
            match k.code {
                KeyCode::Left | KeyCode::Char('h') => {
                    self.hub.nav_idx = (self.hub.nav_idx + HUB_NAV_LEN - 1) % HUB_NAV_LEN
                }
                KeyCode::Right | KeyCode::Char('l') => {
                    self.hub.nav_idx = (self.hub.nav_idx + 1) % HUB_NAV_LEN
                }
                KeyCode::Enter | KeyCode::Char(' ') => self.activate(Hit::HubNav(self.hub.nav_idx)),
                KeyCode::Down | KeyCode::Tab | KeyCode::Char('j') => self.hub.nav_focus = false,
                KeyCode::Esc | KeyCode::Char('q') => self.back(),
                _ => {}
            }
            return;
        }
        match k.code {
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Backspace => self.back(),
            KeyCode::Tab => {
                self.hub.nav_focus = true;
                self.hub.nav_idx = self.hub.cat;
            }
            KeyCode::Up | KeyCode::Char('k') if self.hub.sel < self.hub.cols => {
                self.hub.nav_focus = true;
                self.hub.nav_idx = self.hub.cat;
            }
            KeyCode::Enter => self.activate(Hit::HubCard(self.hub.sel)),
            KeyCode::Char('[') => self.activate(Hit::HubNav(
                (self.hub.cat + CATEGORIES.len() - 1) % CATEGORIES.len(),
            )),
            KeyCode::Char(']') => self.activate(Hit::HubNav((self.hub.cat + 1) % CATEGORIES.len())),
            KeyCode::Char(c @ '1'..='3') => {
                self.activate(Hit::HubNav(CATEGORIES.len() + c as usize - '1' as usize))
            }
            KeyCode::Char('r') => {
                self.hub.reverse = !self.hub.reverse;
                self.hub_sort();
            }
            KeyCode::Char('R') | KeyCode::F(5) => self.hub_reload(),
            KeyCode::Char('d') => self.go(Screen::Downloads),
            KeyCode::Char('u') => self.open_updates(),
            code => {
                move_grid(&mut self.hub.sel, self.hub.items.len(), self.hub.cols, code);
            }
        }
    }

    fn updates_key(&mut self, k: KeyEvent) {
        let n = self.upd.items.len();
        let sel = &mut self.upd.sel;
        match k.code {
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Backspace => self.back(),
            KeyCode::Up | KeyCode::Char('k') => *sel = sel.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => *sel = (*sel + 1).min(n.saturating_sub(1)),
            KeyCode::PageUp => *sel = sel.saturating_sub(10),
            KeyCode::PageDown => *sel = (*sel + 10).min(n.saturating_sub(1)),
            KeyCode::Home | KeyCode::Char('g') => *sel = 0,
            KeyCode::End | KeyCode::Char('G') => *sel = n.saturating_sub(1),
            KeyCode::Char(' ') => {
                if let Some(u) = self.upd.items.get_mut(self.upd.sel) {
                    u.selected = !u.selected;
                }
            }
            KeyCode::Char('a') => {
                let all = self.upd.items.iter().all(|u| u.selected);
                for u in self.upd.items.iter_mut() {
                    u.selected = !all;
                }
            }
            KeyCode::Enter => self.ask_update(false),
            KeyCode::Char('U') => self.ask_update(true),
            KeyCode::Char('r') => self.activate(Hit::BtnUpdCheck),
            KeyCode::Char('R') => self.refresh_package_lists(),
            KeyCode::Char('d') => self.go(Screen::Downloads),
            KeyCode::Char('o') => self.open_options(None),
            _ => {}
        }
    }

    fn downloads_key(&mut self, k: KeyEvent) {
        let n = self.jobs.list.len();
        match k.code {
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Backspace => self.back(),
            KeyCode::Up | KeyCode::Char('k') => self.dl_sel = self.dl_sel.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => {
                self.dl_sel = (self.dl_sel + 1).min(n.saturating_sub(1))
            }
            KeyCode::Enter => self.activate(Hit::DlRow(self.dl_sel)),
            KeyCode::Char('u') => self.open_updates(),
            KeyCode::Char('c') => {
                self.jobs.clear_finished();
                self.dl_sel = 0;
            }
            _ => {}
        }
    }
}

impl App {
    /// Load the icons the last frame asked for as full images, in a background thread.
    pub fn load_images(&mut self) {
        let wants = std::mem::take(&mut self.images.queued);
        if wants.is_empty() {
            return;
        }
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            for w in wants {
                let img = graphics::load(&w);
                if tx.send(Bg::Image(w, img)).is_err() {
                    return;
                }
            }
        });
    }
}

/// Where an app's icon comes from, for sharp icons: its icon file, or its Flathub icon.
pub fn icon_source(e: &AppEntry) -> Option<graphics::Source> {
    match (&e.icon_path, &e.hub.icon_url) {
        (Some(p), _) => Some(graphics::Source::File(p.clone())),
        (None, Some(u)) => Some(graphics::Source::Url(u.clone())),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropped_paths() {
        assert_eq!(
            parse_dropped("'/tmp/a b.flatpak'\n").unwrap(),
            PathBuf::from("/tmp/a b.flatpak")
        );
        assert_eq!(
            parse_dropped("file:///tmp/a%20b.flatpak").unwrap(),
            PathBuf::from("/tmp/a b.flatpak")
        );
        assert_eq!(
            parse_dropped("/tmp/a\\ b.flatpak").unwrap(),
            PathBuf::from("/tmp/a b.flatpak")
        );
        assert!(parse_dropped("   \n").is_none());
    }

    #[test]
    fn grid_movement() {
        let mut sel = 0;
        move_grid(&mut sel, 10, 3, KeyCode::Down);
        assert_eq!(sel, 3);
        move_grid(&mut sel, 10, 3, KeyCode::End);
        assert_eq!(sel, 9);
        move_grid(&mut sel, 10, 3, KeyCode::Right);
        assert_eq!(sel, 9);
    }
}
