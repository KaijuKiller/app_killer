#!/bin/sh
# app_killer installer for the portable tarball. Works on any Linux distro.
#   ./install.sh              install (system-wide if run as root, else for this user)
#   ./install.sh --user       install into ~/.local for this user only
#   ./install.sh --uninstall  remove (add --user to remove a per-user install)
set -e
HERE=$(cd "$(dirname "$0")" && pwd)
MODE=install
SCOPE=auto
for a in "$@"; do
  case "$a" in
    --uninstall) MODE=uninstall ;;
    --user) SCOPE=user ;;
    -h|--help) sed -n 2,5p "$0"; exit 0 ;;
    *) echo "Unknown option: $a" >&2; exit 2 ;;
  esac
done
if [ "$SCOPE" = auto ]; then
  if [ "$(id -u)" = 0 ]; then SCOPE=system; else SCOPE=user; fi
fi
if [ "$SCOPE" = system ]; then
  PREFIX=/usr/local
else
  PREFIX="$HOME/.local"
fi
BIN="$PREFIX/bin/app_killer"
DESKTOP="$PREFIX/share/applications/app_killer.desktop"
MAN="$PREFIX/share/man/man1/app_killer.1"
ICON="$PREFIX/share/icons/hicolor/scalable/apps/app_killer.svg"
DOCDIR="$PREFIX/share/doc/app_killer"

if [ "$MODE" = uninstall ]; then
  rm -f "$BIN" "$DESKTOP" "$MAN" "$ICON"
  rm -rf "$DOCDIR"
  echo "app_killer removed from $PREFIX"
  exit 0
fi

# Refuse to install a 64-bit build on a 32-bit system.
case "$(uname -m)" in
  armv6l|armv7l|armhf|arm)
    if command -v od >/dev/null 2>&1 && [ "$(od -An -tx1 -j4 -N1 "$HERE/app_killer" | tr -d ' ')" = 02 ]; then
      echo "This is the 64-bit (arm64) build, but this system is 32-bit." >&2
      echo "Download the armhf package instead." >&2
      exit 1
    fi ;;
esac

install -d "$PREFIX/bin" "$PREFIX/share/applications" "$PREFIX/share/man/man1" "$DOCDIR"
install -m 755 "$HERE/app_killer" "$BIN"
install -m 644 "$HERE/app_killer.desktop" "$DESKTOP"
install -m 644 "$HERE/app_killer.1" "$MAN"
install -d "$(dirname "$ICON")"
install -m 644 "$HERE/app_killer.svg" "$ICON"
for f in README.md CHANGELOG.md LICENSE-MIT LICENSE-APACHE THIRD-PARTY-LICENSES.md RUST-STD-LICENSES.html; do
  [ -f "$HERE/$f" ] && install -m 644 "$HERE/$f" "$DOCDIR/$f"
done
echo "app_killer installed to $BIN"
case ":$PATH:" in
  *":$PREFIX/bin:"*) ;;
  *) echo "Note: $PREFIX/bin is not on your PATH. Add it, or run $BIN directly." ;;
esac
