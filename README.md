# app_killer

[![CI](https://github.com/KaijuKiller/app_killer/actions/workflows/ci.yml/badge.svg)](https://github.com/KaijuKiller/app_killer/actions/workflows/ci.yml)
[![Latest release](https://img.shields.io/github/v/release/KaijuKiller/app_killer)](https://github.com/KaijuKiller/app_killer/releases/latest)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue)](#license)

A terminal application browser for Linux, built with Rust and
[ratatui](https://ratatui.rs). It shows everything installed on your machine
(native packages, Flatpaks, AppImages, Snaps and apps from GitHub releases) in a
grid of tiles with pixel-art logos. From there you can launch, update and
uninstall apps, install Flatpaks by dragging them into the window, install and
update apps straight from GitHub, and optionally browse Flathub. On NixOS it
searches nixpkgs and installs packages for everyone or just for you, without
editing any .nix file.

It shares its look with [play_killer](https://github.com/KaijuKiller/play_killer)
and [chat_killer](https://github.com/KaijuKiller/chat_killer): the same themes,
layout and theme-file format.

![app_killer main screen](docs/screenshot.png)

## Features

- **App grid** with logos drawn as half-block pixel art from your icon theme
  (PNG and SVG). Apps with no usable icon get a framed tile with their initials.
  The **side menu** (F3 hides it) has a search box at the top (click it or press
  `/`) and categories with counts: All apps, Native, Flatpak, AppImage, Snap and
  GitHub. Switch categories with `[` `]` or `1`–`6`.
- **App page** (`Enter`) shows the description (AppStream metainfo when there is
  one), a Flatpak's sandbox permissions, the man page if one exists, and three
  buttons: a red **▶ LAUNCH**, an outlined **✕** close, and an outlined
  **✖ Uninstall**.
  - **Sharp icons:** in terminals that can show images (kitty, Ghostty, WezTerm,
    foot, iTerm2, Konsole, xterm with Sixel turned on and others), icons in the
    grid, on Flathub and on app pages are drawn as real images. Other terminals
    show the pixel-art icons. app_killer asks the terminal what it supports when it starts. Turn this
    off in Options, or set `APP_KILLER_GRAPHICS=off`. `kitty`, `sixel` or
    `iterm2` forces a protocol when detection gets it wrong (in tmux, for
    example, which also needs `set -g allow-passthrough on`).
  - **Terminal apps** (such as play_killer and chat_killer) run right in
    app_killer's terminal, which comes back when they exit. Graphical apps start
    in the background.
  - **Uninstalling:** Flatpaks are removed in the background. Native packages
    (apt, dnf, zypper, pacman) and Snaps pause the UI and run `sudo`, so you can
    type your password. AppImages and GitHub installs are deleted after you
    confirm.
- **Drag-and-drop install.** Drop a `.flatpak` or `.flatpakref` file onto the
  terminal window, or press `i` and type its path. An install dialog opens where
  you pick the location (user, system, or a custom folder) and set network and
  file permissions (app default, allow or deny).
- **Apps from GitHub** (optional, **off by default**). Turn it on in Options, then
  press `a` (or **+ Add from GitHub…** in the side menu) and paste a repository
  such as `KaijuKiller/play_killer` or any github.com link. Dropping a GitHub link
  onto the window works too. See [GitHub releases](#github-releases) below.
- **Updates** (the **⬆ Updates** action in the top bar, or `u`). Checks Flatpaks
  (user, system and custom installations), system packages (apt, dnf, zypper or
  pacman), Snaps and, when GitHub is on, tracked GitHub apps and app_killer
  itself. Each shows its current and new version.
  - **Choosing:** select items with Space, or update everything with `U`.
  - **How they run:** Flatpak and GitHub updates run in the background with
    progress in Downloads. System packages and Snaps need `sudo`, so app_killer
    pauses and runs the command in your terminal. On Arch, pacman always
    upgrades everything, because partial upgrades aren't supported.
  - **Startup check:** on by default; turn it off in Options.
- **Themes:** entropy (red on near-black, the default), emerald, cobalt, amber,
  amethyst and mono, plus terminal (your terminal's own colours), contrast
  (high contrast) and no-color (also used when `NO_COLOR` is set).
  - **Switching:** pick one in Options with ←/→.
  - **Custom themes:** add your own as `.theme` files. They use the same format
    as play_killer, so one file works in both. Press `e` on the Theme row to save
    the current theme as a file to start from.
  - **Older terminals:** without 24-bit colour, hand-picked 256-colour versions
    are used. Set `APP_KILLER_COLORS=256` or `=truecolor` to override this.
- **Options** (`o`, or `p` on an app page): theme, side menu, startup update
  check, sharp icons, Flathub, GitHub and your tracked repositories, and a Flatpak's network,
  host filesystem, home folder and Downloads access. Permission changes are saved
  with `flatpak override --user`.
- **Flathub** (optional, **off by default**). Once enabled, **⬇ Flathub** appears
  in the top bar. It opens the same grid with a nav bar above it: a search box
  that searches all of Flathub, the categories, and sorting by downloads, age or
  rating. (Rating uses Flathub's favourites count, because Flathub has no star
  ratings.) App pages show the description, and `s` shows screenshots through
  `imgcat` if it's installed.
- **Downloads** (`d`) tracks several installs, updates and uninstalls at once,
  each with a progress bar and a live terminal log. While an app is installing,
  its page shows a grey **⟳ INSTALLING NN%** button instead of LAUNCH.

## GitHub releases

Turn on **Install and update apps from GitHub releases** in Options. Until you
do, app_killer never contacts GitHub.

- **Adding an app.** Press `a` and enter `owner/name` or a github.com link.
  app_killer shows the latest release and the files that suit your computer:
  - Your CPU: x86_64, arm64 or 32-bit ARM.
  - Linux files only. Windows, macOS, checksums and source code are hidden.
  - It prefers an AppImage, then an archive, then a single program, then a
    Flatpak bundle.
  - If two files suit equally well, it asks which one you want and remembers
    your choice for later updates.
  - **Show all files** lists everything else too, greyed out with the reason
    each file can't be used (another CPU or system, another distro's package, a
    checksum, source code). It also makes your system's own package type
    selectable (`.deb` on Debian, Ubuntu and Raspberry Pi OS, Arch packages with
    pacman, `.rpm` with dnf or zypper).
- **Where it installs.** By default everything goes into your home folder, so
  no `sudo` is needed:
  - **AppImages** go to `~/Applications`.
  - **Archives and single programs** go to `~/.local/share/app_killer/github/`,
    with a launcher in `~/.local/bin`.
  - **Flatpak bundles** are installed with `flatpak --user`.
  - Each app also gets a menu entry, so it appears in the grid under GitHub.
  - **System packages** (only when you pick one under Show all files) install
    system-wide. The file is downloaded and verified first, then app_killer
    pauses and runs `sudo apt install` (or pacman, dnf or zypper) so you can type
    your password. These apps show up as native apps, and their updates come as
    the same kind of package.
- **Verified downloads.** Every download is checked against the checksum GitHub
  publishes for the file, or against a `SHA256SUMS`-style file in the release.
  If the checksum doesn't match, the download is deleted and nothing is
  installed. If a release publishes no checksum at all, the log says so.
- **Updates.** Tracked apps appear in Updates when a newer release is out.
  Pre-releases are skipped unless you tick them for that repository in Options.
  Uninstalling an app from its page removes its files and stops tracking it.
  Stopping tracking in Options (`x`) leaves the app installed.
- **app_killer itself.** Once GitHub is on, app_killer checks its own releases
  and updates itself the way it was installed:
  - from a `.deb` or Arch package, through your package manager (asks for your
    password)
  - from the portable download, by replacing the program file. Restart it
    afterwards.
- **Limits.** Public repositories only, without signing in. GitHub allows 60
  checks an hour, and the automatic check asks about each repository at most
  once a day. **Check again** in Updates always asks.

## NixOS

On NixOS, press `n` (or click **❄ NixOS** in the top bar) to open the NixOS
packages screen. Packages show as tiles in the same grid as the main screen,
with the app's icon when your icon theme has one. Press `/` to search nixpkgs,
then Enter on a package to install it. You choose who gets it:

- **Everyone (system-wide, the default):** app_killer adds the package to its
  list in `/etc/nixos/app_killer/packages.json` and runs
  `sudo nixos-rebuild switch`. Its NixOS module reads that list, so you never
  edit a `.nix` file. If the rebuild fails, the list is put back as it was.
- **Just me:** `nix profile add nixpkgs#<package>`, in the background, no
  password needed.

Enter on an installed package (or `x`) removes it the same way. App pages say
where an app came from (installed by app_killer, your own profile, or the
system configuration), and **Uninstall** works for the first two.
Packages with a non-free license are marked, and allowed one by one when you
install them.

**Search** uses search.nixos.org for your system's channel. To search with
this computer's own nixpkgs instead (`nix search`), change **NixOS search** in
Options.

**Updates** shows a newer release of your system's channel. Updating runs
`nix flake update` and `nixos-rebuild switch` for a flake, or
`nixos-rebuild switch --upgrade` without flakes. Packages installed just for
you are updated with `nix profile upgrade --all`.

### Setting up the module

Installing for everyone needs app_killer's NixOS module, once.

**With a flake** (`/etc/nixos/flake.nix`):

```nix
{
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.11";
  inputs.app_killer.url = "github:KaijuKiller/app_killer";
  inputs.app_killer.inputs.nixpkgs.follows = "nixpkgs";

  outputs = { nixpkgs, app_killer, ... }: {
    nixosConfigurations.my-pc = nixpkgs.lib.nixosSystem {
      modules = [
        ./configuration.nix
        app_killer.nixosModules.default
        {
          programs.app-killer.enable = true;
          programs.app-killer.packageList = ./app_killer/packages.json;
        }
      ];
    };
  };
}
```

then `sudo nixos-rebuild switch`. If `/etc/nixos` is a git repository,
app_killer adds the list to git (without committing it) so the flake can see it.

**Without flakes**, press `s` on the NixOS screen: app_killer adds one line to
the imports in `/etc/nixos/configuration.nix` (keeping the old file as
`configuration.nix.app_killer-backup`) and rebuilds. To do it by hand instead:

```nix
imports = [ "${builtins.fetchTarball "https://github.com/KaijuKiller/app_killer/archive/refs/tags/v0.8.0.tar.gz"}/nixos/module.nix" ];
programs.app-killer.enable = true;
```

**Module options** (`programs.app-killer.*`): `enable`, `package`,
`packageList`, `listFile`, `allowUnfree` (allow the non-free packages you chose
in app_killer; default on) and `runDownloadedApps` (turns on
`programs.appimage` and `programs.nix-ld`, so apps from GitHub releases run;
default on).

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
sudo apt install ./app-killer_0.8.0-1_arm64.deb
```

**Arch Linux, Arch Linux ARM, Manjaro**

```bash
sudo pacman -U app_killer-0.8.0-1-aarch64.pkg.tar.xz
```

**Fedora, openSUSE** (builds an RPM from the source release)

```bash
rpmbuild -ta app_killer-0.8.0-source.tar.gz
```

**NixOS** (see [NixOS](#nixos) for the module, which also installs app_killer)

```bash
nix profile add github:KaijuKiller/app_killer
```

**Any distro, including Alpine, Void and Gentoo** (portable tarball)

```bash
tar -xzf app_killer-0.8.0-linux-arm64.tar.gz
cd app_killer-0.8.0-linux-arm64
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

With Nix, `nix build` builds the package and `nix flake check` also evaluates a
small NixOS system with the module. `nix-build` works without flakes.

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
| Grid | arrows/hjkl move · Enter open · `/` search · `[` `]` or `1-6` category · F3 side menu · Tab top bar · `a` add from GitHub · `n` NixOS packages · `i` install file · `u` updates · `d` downloads · `f` Flathub · `o` options · `r` rescan · `q` quit |
| App page | ←/→/Tab pick button · Enter press · ↑↓ PgUp/PgDn scroll · `p` permissions · `s` screenshots (Flathub) · Esc back |
| Updates | ↑↓ move · Space select · `a` select all · Enter update selected · `U` update all · `r` check again · `R` refresh package lists |
| Options | ↑↓ move · Space toggle · ←→ theme · `e` save theme as a file · `x` stop tracking a repository |
| NixOS | `/` search nixpkgs (Enter to run, Esc to clear) · arrows/hjkl move · Enter install or remove · `x` remove · `s` setup · `r` reload |
| Flathub | `/` search all of Flathub (Enter to run, Esc to clear) · Tab/↑ nav bar · `[` `]` category · `1-3` sort · `r` reverse · `R` reload |
| Downloads | ↑↓ · Enter log · `c` clear finished |

You can also use the mouse. Click a tile to select it and click again to open
it. Buttons, actions, menu items and rows are all clickable, and the wheel
scrolls.

## Configuration

- **Settings:** `~/.config/app_killer/config.json`.
- **Custom themes:** `~/.config/app_killer/themes/*.theme`.
- **GitHub installs:** what app_killer installed from GitHub is recorded in
  `~/.local/share/app_killer/github.json`. Don't delete this while GitHub apps
  are installed, or app_killer can't update or remove them.
- **Cache:** downloaded Flathub icons, screenshots and GitHub downloads go to
  `~/.cache/app_killer/`, which is safe to delete.

## Contributing

Bug reports and pull requests are welcome on the [issue tracker](https://github.com/KaijuKiller/app_killer/issues). Before submitting, please run:

```bash
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
```

To try the GitHub features against a local stand-in for GitHub's API, set
`APP_KILLER_GITHUB_API` to its address (for example `http://127.0.0.1:8765`).
While it's set, downloads may also come from `http://127.0.0.1`.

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
