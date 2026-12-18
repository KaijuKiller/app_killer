# SPDX-License-Identifier: MIT OR Apache-2.0
# NixOS module for app_killer.
#
# It installs app_killer and the packages app_killer manages: when you install an app
# "for everyone" in app_killer, it adds it to a small JSON list and rebuilds the system.
# This module reads that list into environment.systemPackages, so nobody has to edit a
# .nix file by hand.
#
# With flakes, set `programs.app-killer.packageList = ./app_killer/packages.json;` in
# the configuration that lives next to your flake.nix (pure evaluation can't read
# /etc/nixos directly). Without flakes, the default works as it is.
{
  config,
  lib,
  pkgs,
  ...
}:

let
  cfg = config.programs.app-killer;

  # The list is { "version": 1, "packages": [ { "attr": "firefox", "pname": "firefox" } ] }.
  listed =
    if cfg.packageList != null && builtins.pathExists cfg.packageList then
      (lib.importJSON cfg.packageList).packages or [ ]
    else
      [ ];

  # A package that left nixpkgs (renamed or removed) is skipped with a warning, so it
  # can't stop the system from rebuilding.
  resolve =
    entry:
    let
      path = lib.splitString "." entry.attr;
    in
    if lib.hasAttrByPath path pkgs then
      lib.getAttrFromPath path pkgs
    else
      lib.warn "app_killer: '${entry.attr}' isn't in nixpkgs any more, so it was left out. Remove it in app_killer." null;

  managed = lib.filter (p: p != null) (map resolve listed);

  # Packages whose license isn't free, which the user agreed to in app_killer.
  unfreeNames = map (e: e.pname) (lib.filter (e: (e.unfree or false) && (e.pname or "") != "") listed);

  # Pure (flake) evaluation has no currentSystem and can't read /etc/nixos.
  pure = !(builtins ? currentSystem);
in
{
  options.programs.app-killer = {
    enable = lib.mkEnableOption "app_killer, a terminal app browser that can install NixOS packages without editing files";

    package = lib.mkOption {
      type = lib.types.package;
      default = pkgs.callPackage ../package.nix { };
      defaultText = lib.literalExpression "pkgs.callPackage ./package.nix { }";
      description = "The app_killer package to use.";
    };

    listFile = lib.mkOption {
      type = lib.types.str;
      default = "/etc/nixos/app_killer/packages.json";
      description = ''
        Where app_killer writes its list of packages installed for everyone. This is the
        file on disk; `packageList` is how the configuration reads it.
      '';
    };

    packageList = lib.mkOption {
      type = lib.types.nullOr lib.types.path;
      default = if pure then null else /. + cfg.listFile;
      defaultText = lib.literalExpression ''/etc/nixos/app_killer/packages.json (null with flakes)'';
      example = lib.literalExpression "./app_killer/packages.json";
      description = ''
        The package list, as read by this configuration. With flakes, set it to the
        list's path relative to your configuration, for example
        `./app_killer/packages.json`. When null, app_killer can still install apps just
        for one user, but not for everyone.
      '';
    };

    allowUnfree = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = ''
        Allow the packages with non-free licenses that you chose to install in app_killer
        (it says so before installing). Other non-free packages stay blocked unless you
        allow them yourself.
      '';
    };

    runDownloadedApps = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = ''
        Let apps installed from GitHub releases run: AppImages start directly
        (programs.appimage with binfmt) and ordinary Linux programs find their libraries
        (programs.nix-ld).
      '';
    };
  };

  config = lib.mkIf cfg.enable {
    environment.systemPackages = [ cfg.package ] ++ managed;

    # Tells app_killer how this system is set up.
    environment.etc."app_killer/nixos.json".text = builtins.toJSON {
      version = 1;
      inherit (cfg) listFile;
      listRead = cfg.packageList != null;
    };

    nixpkgs.config.allowUnfreePredicate = lib.mkIf (cfg.allowUnfree && unfreeNames != [ ]) (
      lib.mkDefault (pkg: lib.elem (lib.getName pkg) unfreeNames)
    );

    programs.appimage = lib.mkIf cfg.runDownloadedApps {
      enable = lib.mkDefault true;
      binfmt = lib.mkDefault true;
    };
    programs.nix-ld.enable = lib.mkIf cfg.runDownloadedApps (lib.mkDefault true);
  };
}
