# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses
[Semantic Versioning](https://semver.org/).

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

[0.4.0]: https://github.com/KaijuKiller/app_killer/releases/tag/v0.4.0
