# app_killer

[![CI](https://github.com/KaijuKiller/app_killer/actions/workflows/ci.yml/badge.svg)](https://github.com/KaijuKiller/app_killer/actions/workflows/ci.yml)
[![Latest release](https://img.shields.io/github/v/release/KaijuKiller/app_killer)](https://github.com/KaijuKiller/app_killer/releases/latest)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue)](#license)

A terminal application browser for Linux, built with Rust and
[ratatui](https://ratatui.rs). It shows everything installed on your machine
(native packages, Flatpaks, AppImages and Snaps) in a grid of cards. Each card
has a pixel-art logo, the app's name and a coloured badge for its package type.
From there you can launch, update and uninstall apps, install Flatpaks by
dragging them into the window, and optionally browse Flathub.

![app_killer main screen](docs/screenshot.png)

## Features

- **App grid** with logos drawn as half-block pixel art from your icon theme
  (PNG and SVG). Apps with no usable icon get a coloured tile with their initials.
  Filter by type with `1`–`5`. The search box on the left of the nav bar
  (click it or press `/`) filters by name, description or ID as you type.
- **App page** (`Enter`) shows the description (AppStream metainfo when there
  is one), the man page if one exists, and three buttons:
  - green **▶ Launch**
  - square **✕** close
  - red **🗑 Uninstall**. Flatpaks are removed in the background. Native
    packages (apt/dnf/zypper/pacman) and Snaps pause the UI and run `sudo`, so
    you can type your password. AppImages are deleted after you confirm.
- **Drag-and-drop install.** Drop a `.flatpak` or `.flatpakref` file onto the
  terminal window, or press `i` and type its path. An install dialog opens where
  you pick the location (user, system, or a custom folder) and set network and
  file permissions (app default, allow or deny).
- **Updates** (the **⬆ Updates** button between Downloads and Options, or `u`).
  Checks for updates to Flatpaks (user, system and custom installations), system
  packages (apt, dnf, zypper or pacman) and Snaps, and shows the current and new
  version of each. Select items with Space, or update everything with `U`.
  Flatpak updates run in the background with progress in Downloads. System
  packages and Snaps need `sudo`, so app_killer pauses and runs the command in
  your terminal. On Arch, pacman always upgrades everything, because partial
  upgrades aren't supported. App pages show when an update is available. A
  startup check (on by default) can be turned off in Options.
- **Colour themes.** Pick one in Options with ←/→: Crimson (red and black,
  the default), Ocean, Forest, Amber, Violet or Mono. The change shows
  immediately and is remembered.
- **Options** (`o`, or `p` on an app page). Choose a theme, turn Flathub and the startup update check on or off, and change a
  Flatpak's network, host filesystem, home folder and Downloads access. Changes
  are saved with `flatpak override --user`.
- **Flathub** (optional, **off by default**). Once enabled, a grey **⬇ Flathub**
  button appears at the top right. It opens the same grid with a nav bar above
  it for categories and for sorting by downloads, age or rating. On the left of
  the nav bar is a search box that searches all of Flathub. Rating uses
  Flathub's favourites count, because Flathub has no star ratings. App pages show
  the description, and `s` shows screenshots through `imgcat` if it is
  installed. If it isn't, a "couldn't be found" message appears instead.
- **Downloads** (the button next to Flathub, or `d`). Tracks several installs
  and uninstalls at once, each with a progress bar. While an app is installing,
  its page shows a grey **⟳ Installing… NN%** button instead of Launch. Press it
  to see the live terminal log.

## Install

Download a release for your machine from the [Releases page](https://github.com/KaijuKiller/app_killer/releases/latest).
Every build is a single static binary with no runtime dependencies, so the same
download works across distros.

Pick the build that matches your **operating system**, not your hardware.
Run `uname -m` if you're not sure:

| `uname -m` | Systems | Download |
|---|---|---|
| `x86_64` | Most PCs and laptops | `amd64` / `x86_64` |
| `aarch64` | 64-bit Raspberry Pi OS and other 64-bit ARM (Pi 3/4/5/400/500/Zero 2 W) | `arm64` / `aarch64` |
| `armv6l`, `armv7l` | 32-bit OS on any Raspberry Pi, including Pi 1 and Zero | `armhf` / `armv7h` |

**Debian, Ubuntu, Raspberry Pi OS, Mint, DietPi**

```bash
sudo apt install ./app-killer_0.4.0-1_arm64.deb
```

**Arch Linux, Arch Linux ARM, Manjaro**

```bash
sudo pacman -U app_killer-0.4.0-1-aarch64.pkg.tar.xz
```

**Fedora, openSUSE** (builds an RPM from the source release)

```bash
rpmbuild -ta app_killer-0.4.0-source.tar.gz
```

**Any distro, including Alpine, Void and Gentoo** (portable tarball)

```bash
tar -xzf app_killer-0.4.0-linux-arm64.tar.gz
cd app_killer-0.4.0-linux-arm64
./app_killer              # run it straight away, or:
./install.sh              # install (system-wide as root, else into ~/.local)
./install.sh --uninstall  # remove it again
```

Check a download against `SHA256SUMS` with `sha256sum -c --ignore-missing SHA256SUMS`.

### Optional runtime tools

- `flatpak`: to manage Flatpaks
- `man`: for man pages
- `curl`: for Flathub browsing
- `imgcat`: for Flathub screenshots
- `script` from util-linux: gives installers a terminal, so flatpak shows real progress bars

Drag-and-drop needs a terminal that pastes the file path when you drop a file.
Most do this, including GNOME Terminal, Konsole, kitty, WezTerm, Alacritty and
iTerm2.

## Build from source

You need a recent stable Rust toolchain (https://rustup.rs).

```bash
cargo build --release
./target/release/app_killer
```

`cargo test` runs the unit tests.

### Release packages

`packaging/build-release.sh` builds every release artifact into `dist/`:
static x86_64, arm64 and armhf binaries, plus .deb and Arch packages, portable
tarballs, a source tarball and checksums. It needs rustup, dpkg-deb, python3 and
xz, and no C cross-compiler, because the ARM builds link with Rust's bundled
`rust-lld`. Package metadata (version, license, homepage, maintainer) is read
from `Cargo.toml`.

## Keys

| Where | Keys |
|---|---|
| Grid | arrows/hjkl move · Enter open · `/` search · `1-5` type filter · Tab/↑ top buttons · `o` options · `d` downloads · `u` updates · `f` Flathub · `i` install file · `r` rescan · `q` quit |
| Updates | ↑↓ move · Space select · `a` select all · Enter update selected · `U` update all · `r` check again · `R` refresh package lists |
| App page | ←/→/Tab pick button · Enter press · ↑↓ PgUp/PgDn scroll · `p` permissions · `s` screenshots (Flathub) · Esc back |
| Flathub | `/` search all of Flathub (Enter to run, Esc to clear) · Tab/↑ nav bar · `[` `]` category · `1-3` sort · `r` reverse · `R` reload |
| Downloads | ↑↓ · Enter log · `c` clear finished |

You can also use the mouse. Click a card to select it and click again to open
it. Buttons, tabs and rows are all clickable, and the wheel scrolls.

## Configuration

Settings are stored in `~/.config/app_killer/config.json`, and downloaded
Flathub icons and screenshots are cached in `~/.cache/app_killer/`. Both are
safe to delete.

## Contributing

Bug reports and pull requests are welcome on the [issue tracker](https://github.com/KaijuKiller/app_killer/issues). Before submitting, please run:

```bash
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
```

If you change dependencies, regenerate the third-party notice and commit it.
The release script refuses to build if it is out of date.

```bash
python3 packaging/gen-third-party.py > THIRD-PARTY-LICENSES.md
```

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in this project by you, as defined in the Apache-2.0 license,
shall be dual licensed as below, without any additional terms or conditions.

## License

Copyright (c) 2026 kaiju_killer.

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or http://www.apache.org/licenses/LICENSE-2.0)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or http://opensource.org/licenses/MIT)

at your option.

Release binaries are statically linked with third-party Rust crates, the Rust
standard library and musl libc. Their licenses and notices are listed in
[THIRD-PARTY-LICENSES.md](THIRD-PARTY-LICENSES.md) and
[packaging/RUST-STD-LICENSES.html](packaging/RUST-STD-LICENSES.html), and ship
inside every release package.

app_killer is an independent project. It is not affiliated with or endorsed by
Flathub, the Flatpak project, Canonical (Snap) or the AppImage project. Those
names are used only to describe the software app_killer works with.
