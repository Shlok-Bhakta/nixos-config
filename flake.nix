{
  description = "My Main Flake";

  # Only applies to `nix` commands run against this flake. The same caches are
  # also set system-wide in system/features/nix so rebuilds always use them.
  nixConfig = {
    extra-substituters = [
      "https://nix-community.cachix.org"
      "https://hyprland.cachix.org"
      "https://cache.nixos-cuda.org"
      # dotshell and dotmirror, built by .github/workflows/cache.yml.
      "https://shlok-bhakta.github.io/nixos-config"
    ];
    extra-trusted-public-keys = [
      "nix-community.cachix.org-1:mB9FSh9qf2dCimDSUo8Zy7bkq5CX+/rkCWyvRCYg3Fs="
      "hyprland.cachix.org-1:a7pgxzMz7+chwVL3/pzj6jIBMioiJM7ypFP8PwtkuGc="
      "cache.nixos-cuda.org:74DUi4Ye579gUqzH4ziL9IyiJBlDpMRn9MBN8oNan9M="
      "nixos-config.cache-1:1Tce0OIGpXwWrVd3m3CljDAS2Lp87XZI0EbgHWizyy0="
    ];
  };

  inputs = {
    # Base system. Moves once per release.
    nixpkgs.url = "github:nixos/nixpkgs/nixos-26.11";
    # Fast-moving apps (`unstable.<pkg>`). Prebuilt by Hydra, so no local
    # compiles. Bump with `nix flake update UNSTABLE`.
    UNSTABLE.url = "github:nixos/nixpkgs?ref=nixos-unstable";
    # AI tools only (`ai-unstable.<pkg>`). Separate so they can be bumped daily
    # with `nix flake update ai-unstable` without touching anything else.
    ai-unstable.url = "github:nixos/nixpkgs?ref=nixos-unstable";

    home-manager = {
      url = "github:nix-community/home-manager/release-26.11";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    stylix = {
      url = "github:danth/stylix/release-26.11";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    # Hyprland keeps its own nixpkgs so hyprland.cachix.org hits.
    hyprland.url = "github:hyprwm/Hyprland";
    # The default browser: its official Linux build.
    ardia = {
      url = "github:ardia-browser/ardia";
      inputs.nixpkgs.follows = "UNSTABLE";
    };
    helium = {
      url = "github:schembriaiden/helium-browser-nix-flake";
      inputs.nixpkgs.follows = "UNSTABLE";
    };
    lazyvim.url = "github:pfassina/lazyvim-nix";
    # The TV console's home screen (guac). Keeps its own nixpkgs and Rust
    # toolchain; update with `nix flake update molcajete`.
    molcajete.url = "github:Shlok-Bhakta/molcajete";
    printer-cli.url = "github:Shlok-Bhakta/ESC-POS-Task-Api?dir=cli";
    # iPhone link (calls, messages, notifications, clipboard, files).
    tether = {
      url = "github:zackb/tether";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    # Source only; built by pkgs/dekit. Update with `nix flake update dekit`.
    dekit = {
      url = "github:pvolok/dekit";
      flake = false;
    };
    # Encrypted secrets for local-only machine config (sops-nix).
    # Only the input URL is tracked; encrypted secret files stay local.
    sops-nix = {
      url = "github:Mic92/sops-nix";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    # guac's local-only config (never committed; see hosts/guac). Taken in as
    # an input so guac builds without --impure. Only guac reads it, so other
    # machines never fetch it. The lock pins a copy: after editing anything
    # there, run `nix flake update guac-local` or the rebuild silently uses
    # the old copy.
    guac-local = {
      url = "path:/home/shlok/.config/nixos-local";
      flake = false;
    };
  };

  outputs =
    {
      self,
      nixpkgs,
      home-manager,
      stylix,
      ...
    }@inputs:
    let
      system = "x86_64-linux";
      unstable = import inputs.UNSTABLE {
        inherit system;
        config.allowUnfree = true;
      };
      ai-unstable = import inputs.ai-unstable {
        inherit system;
        config.allowUnfree = true;
      };
      specialArgs = {
        inherit
          inputs
          self
          unstable
          ai-unstable
          ;
      };

      # Every host is the same recipe: its configuration.nix + home.nix.
      mkHost =
        dir:
        nixpkgs.lib.nixosSystem {
          inherit specialArgs;
          modules = [
            ./hosts/${dir}/configuration.nix
            home-manager.nixosModules.home-manager
            {
              home-manager.useGlobalPkgs = true;
              home-manager.useUserPackages = true;
              home-manager.users.shlok = import ./hosts/${dir}/home.nix;
              home-manager.backupFileExtension = "old";
              home-manager.extraSpecialArgs = specialArgs;
              home-manager.sharedModules = [
                stylix.homeModules.stylix
                # Home Manager can't set nixpkgs.overlays under useGlobalPkgs.
                # Stylix's NixOS module turns these off itself; guac doesn't
                # load it.
                { stylix.overlays.enable = false; }
              ];
            }
          ];
        };
    in
    {
      nixosConfigurations = {
        ShlokPCNIX = mkHost "pc";
        guac = mkHost "guac";
        shlokthinkpad = mkHost "thinkpad";
      };

      # dotshell and dotmirror on their own, built with the hosts' nixpkgs pin
      # (the same derivations the home-manager module installs). CI builds
      # these into the binary cache (.github/workflows/cache.yml).
      packages.${system} =
        let
          pkgs = nixpkgs.legacyPackages.${system};
        in
        {
          dotshell = pkgs.callPackage ./home/features/dotshell/package.nix { };
          dotshell-debug = pkgs.callPackage ./home/features/dotshell/package.nix { debug = true; };
          dotmirror = pkgs.callPackage ./home/features/dotshell/mirror.nix { };
        };
    };
}
