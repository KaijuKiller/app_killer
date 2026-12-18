# SPDX-License-Identifier: MIT OR Apache-2.0
# The app_killer package for Nix. Used by flake.nix, default.nix and nixos/module.nix.
{
  lib,
  rustPlatform,
  makeWrapper,
  installShellFiles,
  curl,
}:

let
  cargo = lib.importTOML ./Cargo.toml;
in
rustPlatform.buildRustPackage {
  pname = "app_killer";
  inherit (cargo.package) version;

  src = lib.fileset.toSource {
    root = ./.;
    fileset = lib.fileset.unions [
      ./Cargo.toml
      ./Cargo.lock
      ./src
      ./packaging
      ./LICENSE-MIT
      ./LICENSE-APACHE
      ./THIRD-PARTY-LICENSES.md
      ./README.md
    ];
  };

  cargoLock.lockFile = ./Cargo.lock;

  nativeBuildInputs = [
    makeWrapper
    installShellFiles
  ];

  postInstall = ''
    installManPage packaging/app_killer.1
    install -Dm644 packaging/app_killer.desktop $out/share/applications/app_killer.desktop
    install -Dm644 packaging/app_killer.svg $out/share/icons/hicolor/scalable/apps/app_killer.svg
    install -Dm644 -t $out/share/doc/app_killer README.md THIRD-PARTY-LICENSES.md
    install -Dm644 -t $out/share/licenses/app_killer LICENSE-MIT LICENSE-APACHE
    # curl downloads Flathub data and GitHub releases; NixOS doesn't ship it by default.
    wrapProgram $out/bin/app_killer --suffix PATH : ${lib.makeBinPath [ curl ]}
  '';

  meta = {
    description = "Terminal app browser for NixOS packages, Flatpaks, AppImages and apps from GitHub releases";
    homepage = "https://github.com/KaijuKiller/app_killer";
    license = with lib.licenses; [
      mit
      asl20
    ];
    mainProgram = "app_killer";
    platforms = lib.platforms.linux;
  };
}
