# SPDX-License-Identifier: MIT OR Apache-2.0
# For systems without flakes: `nix-build` builds app_killer with your nixpkgs.
# On NixOS, import nixos/module.nix instead (see README.md, "NixOS").
{
  pkgs ? import <nixpkgs> { },
}:
pkgs.callPackage ./package.nix { }
