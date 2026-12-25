# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses
[Semantic Versioning](https://semver.org/).

## [0.8.0] - 2026-12-18

### Added
- **Setting up Flatpak.** If Flatpak isn't installed, opening Flathub or
  dropping a `.flatpak` file says so and offers to set it up. On Entropy_OS
  one button does it (admin password; the system rebuilds and adds Flathub
  for everyone); on other NixOS systems it shows the line for
  `configuration.nix`; elsewhere, the install command for the system's
  package manager. Options has a **Flatpak** line too: set it up, or on
  Entropy_OS turn it off again.
- **NixOS support.** Press `n` (or click **❄ NixOS**) to search nixpkgs and
  install packages without editing a `.nix` file.
  - **Same look:** packages appear as tiles in a grid, like the main screen
    and Flathub, with the app's name and icon from its menu entry and your
    icon theme (sharp icons included), or its initials when there's no icon.
  - **For everyone (default):** app_killer adds the package to a list that its
    NixOS module reads, then runs `sudo nixos-rebuild switch`. If the rebuild
    fails, the list is put back.
  - **Just for you:** `nix profile add`, in the background, no password.
  - **Removing:** from the NixOS screen, or **Uninstall** on an app page. App
    pages say where a NixOS app came from; apps from your system
    configuration explain where to remove them instead.
  - **Search:** search.nixos.org for your system's channel (default), or this
    computer's own nixpkgs with `nix search` (Options → NixOS search).
  - **Non-free packages** are marked, and only the ones you choose are
    allowed.
  - **Updates:** a newer release of your channel (flake or channels systems)
    and the packages in your own profile.
  - **Setup:** a flake input and two lines for flake configurations; without
    flakes, app_killer adds the module itself (`s` on the NixOS screen).
- **Nix packaging:** `flake.nix` (package, overlay, NixOS module, checks),
  `default.nix` and `nixos/module.nix`. `nix flake check` evaluates a NixOS
  system with the module.

### Changed
- When Nix installed app_killer, it no longer offers to update itself from
  GitHub; Nix updates it.

## [0.7.1] - 2026-12-16

### Changed
- **Sharp icons in the grid:** the app grid and the Flathub grid now draw icons
  as real images too, not only app pages. Icons load in the background, so the
  grid never waits; each tile shows its pixel-art icon until the image is
  ready.
- The Options row is now just **Sharp icons**.

## [0.7.0] - 2026-12-16

### Added
- **Sharp icons** on app pages (local and Flathub) in terminals that can show
  images: kitty, Ghostty, WezTerm, foot, iTerm2, Konsole, xterm with Sixel and
  others.
  - **Detection:** app_killer asks the terminal at startup which image protocol
    it speaks (kitty graphics, Sixel or iTerm2). Other terminals keep the
    pixel-art icons.
  - **Turning it off:** Options → Sharp icons, or `APP_KILLER_GRAPHICS=off`.
    `APP_KILLER_GRAPHICS=kitty`, `sixel` or `iterm2` forces a protocol.

- `--version` and `--help`.

### Changed
- ratatui 0.30 and crossterm 0.29. This also moves `lru` to 0.18, which fixes
  GHSA-rhfx-m35p-ff5j (low severity).

## [0.6.0] - 2026-12-12

### Added
- **Show all files** in the "Install from GitHub" dialog:
  - **Every file listed:** each release file appears, and the ones that can't
    be used on this computer are greyed out with the reason (another CPU or
    system, another distro's package, a checksum, source code).
  - **System packages:** your system's own package type becomes selectable:
    `.deb` on Debian, Ubuntu and Raspberry Pi OS, Arch packages with pacman,
    `.rpm` with dnf or zypper.
  - **How they install:** a package is downloaded and its checksum checked like
    any other file, then app_killer pauses and runs `sudo apt install` (or
    pacman, dnf or zypper) so you can type your password.
  - **Updates:** these come as the same kind of package. A package you remove
    with the package manager is no longer offered as an update.
  - **Defaults:** portable files stay the default choice.

## [0.5.0] - 2026-12-11

### Added
- Install and update apps from GitHub releases (off by default; Options →
  GitHub).
  - **Adding:** type `owner/name` or paste or drop a github.com link.
  - **Choosing a file:** app_killer picks the release file for your CPU (an
    AppImage, archive, single program or Flatpak bundle) and asks when two
    suit equally well.
  - **Verifying:** every download is checked against GitHub's checksum or the
    release's `SHA256SUMS`, and a mismatch installs nothing.
  - **Where:** apps install for your user only, with a launcher and a menu
    entry, and appear under GitHub in the side menu.
  - **Updating and removing:** tracked apps update from the Updates screen,
    pre-releases are optional per repository, and uninstalling removes
    everything that was installed.
- Self-update: with GitHub on, app_killer checks its own releases (at most once a
  day) and updates through apt or pacman, or by replacing the portable program.
- Terminal apps (desktop entries with `Terminal=true`) now run in app_killer's
  terminal and return to it when they exit, instead of starting with no
  terminal.
- Custom themes as `.theme` files in `~/.config/app_killer/themes/`, in the same
  format as play_killer. `e` on the Theme row saves the current theme as a file.
- The terminal, contrast and no-color themes, `NO_COLOR` support, and a
  256-colour fallback for terminals without 24-bit colour (`APP_KILLER_COLORS`
  overrides it).
- An app icon: a red bag with a download arrow, installed by every package.

### Changed
- New look, shared with play_killer and chat_killer:
  - **Top bar:** one bar with plain-text actions and a red ⚙ Options button.
  - **Side menu:** search and categories, with counts (F3 hides it).
  - **Tiles:** square tiles, with framed initials for apps without a logo.
  - **Section bars:** a status row and a key-hint line.
  - **App page buttons:** a red ▶ LAUNCH, and an outlined ✕ and ✖ Uninstall.
- Themes are now entropy, emerald, cobalt, amber, amethyst and mono. Saved
  choices carry over: Crimson becomes entropy, Ocean cobalt, Forest emerald and
  Violet amethyst.
- Downloads opens on the newest job.

## [0.4.0] - 2026-11-27

First public release.

### Added
- Search boxes on the left of the nav bar. On the main grid it filters installed
  apps as you type. On the Flathub screen it searches all of Flathub, falling
  back to the loaded list when offline.
- The Flathub category and sort bar wraps on narrow terminals.
- Dual MIT OR Apache-2.0 licensing, SPDX headers, and a generated
  `THIRD-PARTY-LICENSES.md` that ships in every release package.
- Unit tests, a CI workflow, and a manually triggered workflow that builds every
  release file.

## [0.3.0] - 2026-11-21 (unpublished)

### Added
- An Updates screen (button between Downloads and Options, key `u`) for Flatpak
  (user, system and custom installs), apt, dnf, zypper, pacman and Snap.
- A startup update check, which can be turned off in Options.
- x86_64 builds alongside the ARM ones in the release script.

## [0.2.0] - 2026-11-20 (unpublished)

### Added
- Colour themes (Crimson is the default, plus Ocean, Forest, Amber, Violet and Mono).
- Raspberry Pi / ARM builds: static arm64 and armhf binaries, .deb and Arch
  packages, portable tarballs with `install.sh`, an RPM spec and a PKGBUILD.

## [0.1.0] - 2026-11-16 (unpublished)

### Added
- Initial version: an app grid with logos and package-type badges, app pages
  with descriptions, man pages and Launch/Close/Uninstall buttons, drag-and-drop
  Flatpak installs with location and permission options, Flatpak permission
  editing, optional Flathub browsing with screenshots via imgcat, and a
  downloads manager with live logs.

[0.7.1]: https://github.com/KaijuKiller/app_killer/releases/tag/v0.7.1
[0.7.0]: https://github.com/KaijuKiller/app_killer/releases/tag/v0.7.0
[0.6.0]: https://github.com/KaijuKiller/app_killer/releases/tag/v0.6.0
[0.5.0]: https://github.com/KaijuKiller/app_killer/releases/tag/v0.5.0
[0.4.0]: https://github.com/KaijuKiller/app_killer/releases/tag/v0.4.0
