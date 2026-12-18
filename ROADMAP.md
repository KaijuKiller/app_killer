# Roadmap

Planned work for upcoming releases. Items move to [CHANGELOG.md](CHANGELOG.md)
once they're released.

## Next release

### Show installed files on an app page

Add an option on an app's page to show the paths of everything that was
installed for it, so you can see exactly what's on your system and where.

- **Where:** a toggle or button on the app page (for example "Show files"),
  with the list in the scrolling text below the buttons.
- **What to list, by kind of app:**
  - **Native packages:** the package's files (`dpkg -L`, `rpm -ql`,
    `pacman -Ql`).
  - **Flatpaks:** the install location and the exported files (menu entry,
    icons), from `flatpak info --show-location`.
  - **Snaps:** the snap's folder under `/snap` and its data folders.
  - **NixOS packages:** the package's folder in `/nix/store` and its files.
  - **AppImages:** the AppImage file and any menu entry and icon made for it.
  - **Apps from GitHub releases:** everything app_killer put down for them:
    the AppImage or the unpacked files, the launcher in `~/.local/bin`, the
    menu entry and the icon (`~/.local/share/app_killer/github.json` records
    these).
- **Nice to have:** the total size, and folders that stay behind after an
  uninstall (settings, caches), marked as such.
