# SPDX-License-Identifier: MIT OR Apache-2.0
# Evaluates a small NixOS system with the module and a sample package list, and checks
# what the module produces. Run with `nix flake check`.
{
  pkgs,
  nixos,
  module,
}:
let
  sys = nixos {
    system = pkgs.stdenv.hostPlatform.system;
    modules = [
      module
      {
        programs.app-killer.enable = true;
        programs.app-killer.packageList = ./check-packages.json;
        boot.loader.grub.enable = false;
        fileSystems."/" = {
          device = "none";
          fsType = "tmpfs";
        };
        system.stateVersion = "26.11";
      }
    ];
  };
  c = sys.config;
  names = map (p: p.pname or p.name) c.environment.systemPackages;
  setup = builtins.fromJSON c.environment.etc."app_killer/nixos.json".text;
  checks = {
    "app_killer itself is installed" = builtins.elem "app_killer" names;
    "listed packages are installed" = builtins.elem "hello" names;
    "nested attribute paths work" = builtins.any (n: builtins.match ".*requests.*" n != null) names;
    "unknown packages are skipped" = !(builtins.elem "no-such-package-xyz" names);
    "the setup file says the list is read" = setup.listRead;
    "the setup file has the list's location" = setup.listFile == "/etc/nixos/app_killer/packages.json";
    "chosen unfree packages are allowed" =
      let
        unrar = builtins.filter (p: (p.pname or "") == "unrar") c.environment.systemPackages;
      in
      unrar != [ ] && (builtins.tryEval (builtins.head unrar).drvPath).success;
    "other unfree packages stay blocked" =
      !(builtins.tryEval sys.pkgs.google-chrome.drvPath).success;
    "AppImages run" = c.programs.appimage.enable && c.programs.appimage.binfmt;
    "downloaded programs run" = c.programs.nix-ld.enable;
  };
  failed = builtins.attrNames (pkgs.lib.filterAttrs (_: ok: !ok) checks);
in
if failed == [ ] then
  pkgs.runCommand "app-killer-module-check" { } ''
    echo "${toString (builtins.length (builtins.attrNames checks))} checks passed" > $out
  ''
else
  throw "app_killer module check failed: ${pkgs.lib.concatStringsSep ", " failed}"
