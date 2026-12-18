#!/bin/sh
# Build release packages of app_killer for Raspberry Pi (ARM) and x86_64 Linux.
# Needs: rustup, cargo, dpkg-deb, python3, gzip, xz.  Output goes to dist/.
set -eu
cd "$(dirname "$0")/.."
toml() { sed -n "s/^$1 = \"\(.*\)\"/\1/p" Cargo.toml | head -1; }
VER=$(toml version)
REPO=$(toml repository)
AUTHOR=$(sed -n 's/^authors = \["\([^"]*\)".*/\1/p' Cargo.toml | head -1)
REL=1
OUT=dist
STAGE=target/release-stage
rm -rf "$OUT" "$STAGE"
mkdir -p "$OUT" "$STAGE"

# Regenerate the third-party notice so it always matches Cargo.lock.
python3 packaging/gen-third-party.py > "$STAGE/THIRD-PARTY-LICENSES.md"
if ! cmp -s "$STAGE/THIRD-PARTY-LICENSES.md" THIRD-PARTY-LICENSES.md; then
  echo "THIRD-PARTY-LICENSES.md is out of date; regenerate it with:" >&2
  echo "  python3 packaging/gen-third-party.py > THIRD-PARTY-LICENSES.md" >&2
  exit 1
fi
NOTICES="LICENSE-MIT LICENSE-APACHE THIRD-PARTY-LICENSES.md packaging/RUST-STD-LICENSES.html"

# rust target : debian arch : arch-linux arch
TARGETS="aarch64-unknown-linux-musl:arm64:aarch64 arm-unknown-linux-musleabihf:armhf:armv7h x86_64-unknown-linux-musl:amd64:x86_64"

for spec in $TARGETS; do
  T=${spec%%:*}; rest=${spec#*:}; DEB=${rest%%:*}; ARCH=${rest#*:}
  echo "==> building $T"
  rustup target add "$T" >/dev/null 2>&1 || true
  cargo build --release --locked --target "$T"
  BIN=target/$T/release/app_killer

  # ---- portable tarball ----
  P=$STAGE/app_killer-$VER-linux-$DEB
  mkdir -p "$P"
  cp "$BIN" packaging/install.sh packaging/app_killer.desktop packaging/app_killer.svg packaging/app_killer.1 README.md CHANGELOG.md $NOTICES "$P/"
  tar --owner=0 --group=0 --numeric-owner -C "$STAGE" -czf "$OUT/app_killer-$VER-linux-$DEB.tar.gz" "app_killer-$VER-linux-$DEB"

  # ---- shared install tree ----
  R=$STAGE/root-$DEB
  install -Dm755 "$BIN" "$R/usr/bin/app_killer"
  install -Dm644 packaging/app_killer.desktop "$R/usr/share/applications/app_killer.desktop"
  install -Dm644 packaging/app_killer.svg "$R/usr/share/icons/hicolor/scalable/apps/app_killer.svg"
  install -d "$R/usr/share/man/man1"
  gzip -9n < packaging/app_killer.1 > "$R/usr/share/man/man1/app_killer.1.gz"
  chmod 644 "$R/usr/share/man/man1/app_killer.1.gz"

  # ---- .deb (Raspberry Pi OS, Debian, Ubuntu, Mint, DietPi, ...) ----
  D=$STAGE/deb-$DEB
  cp -a "$R" "$D"
  DOC=$D/usr/share/doc/app-killer
  install -d "$DOC"
  install -m644 README.md "$DOC/README.md"
  gzip -9n < CHANGELOG.md > "$DOC/changelog.gz"
  gzip -9n < THIRD-PARTY-LICENSES.md > "$DOC/THIRD-PARTY-LICENSES.md.gz"
  gzip -9n < packaging/RUST-STD-LICENSES.html > "$DOC/RUST-STD-LICENSES.html.gz"
  python3 packaging/debian-copyright.py "$REPO" > "$DOC/copyright"
  chmod 644 "$DOC"/*
  mkdir -p "$D/DEBIAN"
  SIZE=$(du -sk "$D/usr" | cut -f1)
  {
    echo "Package: app-killer"
    echo "Version: $VER-$REL"
    echo "Architecture: $DEB"
    echo "Maintainer: $AUTHOR"
    echo "Installed-Size: $SIZE"
    echo "Section: utils"
    echo "Priority: optional"
    [ -n "$REPO" ] && echo "Homepage: $REPO"
    echo "Suggests: flatpak, man-db, curl, util-linux"
    echo "Description: terminal application browser for native packages, Flatpaks, AppImages and Snaps"
    echo " app_killer shows every installed application in a grid with logos and"
    echo " package-type badges. Launch, update, uninstall and install apps, drag and"
    echo " drop Flatpak bundles to install them, and optionally browse Flathub."
  } > "$D/DEBIAN/control"
  (cd "$D" && find usr -type f -exec md5sum {} + > DEBIAN/md5sums)
  dpkg-deb --root-owner-group -Zxz --build "$D" "$OUT/app-killer_${VER}-${REL}_$DEB.deb" >/dev/null

  # ---- Arch Linux ARM / Manjaro ARM / Arch package ----
  A=$STAGE/arch-$ARCH
  cp -a "$R" "$A"
  install -d "$A/usr/share/licenses/app_killer"
  for n in $NOTICES; do install -m644 "$n" "$A/usr/share/licenses/app_killer/"; done
  python3 packaging/mkarchpkg.py "$A" "$VER-$REL" "$ARCH" "$REPO" "$AUTHOR"
  (cd "$A" && tar --owner=0 --group=0 --numeric-owner -cJf "../../../$OUT/app_killer-$VER-$REL-$ARCH.pkg.tar.xz" .PKGINFO .MTREE usr)
done

# ---- source ----
tar --owner=0 --group=0 --numeric-owner --transform "s,^,app_killer-$VER/," \
    --transform "s,^app_killer-$VER/packaging/app_killer.spec$,app_killer-$VER/app_killer.spec," \
    -czf "$OUT/app_killer-$VER-source.tar.gz" \
    Cargo.toml Cargo.lock README.md CHANGELOG.md LICENSE-MIT LICENSE-APACHE THIRD-PARTY-LICENSES.md .cargo src packaging \
    flake.nix flake.lock default.nix package.nix nixos
(cd "$OUT" && sha256sum * > SHA256SUMS)
echo "==> done:"; ls -l "$OUT"
