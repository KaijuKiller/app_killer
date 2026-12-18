{
  description = "app_killer: a terminal app browser that installs NixOS packages, Flatpaks and apps from GitHub releases";

  # The official channel tarball (the same nixpkgs as github:NixOS/nixpkgs/nixos-unstable).
  inputs.nixpkgs.url = "https://channels.nixos.org/nixos-unstable/nixexprs.tar.xz";

  outputs =
    { self, nixpkgs }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAll = f: nixpkgs.lib.genAttrs systems (s: f nixpkgs.legacyPackages.${s});
    in
    {
      packages = forAll (pkgs: rec {
        app_killer = pkgs.callPackage ./package.nix { };
        default = app_killer;
      });

      overlays.default = final: _prev: {
        app_killer = final.callPackage ./package.nix { };
      };

      # Add this to your NixOS configuration, then set
      #   programs.app-killer.enable = true;
      #   programs.app-killer.packageList = ./app_killer/packages.json;
      nixosModules.default = ./nixos/module.nix;
      nixosModules.app_killer = ./nixos/module.nix;

      checks = forAll (pkgs: {
        package = self.packages.${pkgs.stdenv.hostPlatform.system}.default;
        module = import ./nixos/check.nix {
          inherit pkgs;
          nixos = nixpkgs.lib.nixosSystem;
          module = ./nixos/module.nix;
        };
      });

      formatter = forAll (pkgs: pkgs.nixfmt);
    };
}
