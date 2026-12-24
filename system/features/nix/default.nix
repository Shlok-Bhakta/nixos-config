{ ... }:
{
  nixpkgs.config.allowUnfree = true;

  nix.settings = {
    experimental-features = [
      "nix-command"
      "flakes"
    ];
    trusted-users = [
      "root"
      "shlok"
    ];
    accept-flake-config = true;
    auto-optimise-store = true;
    # What a cache didn't have a minute ago it may have now (Nix waits an hour):
    # rebuilding right after CI finishes must not mean compiling dotshell here.
    narinfo-cache-negative-ttl = 60;

    # Prebuilt binaries first. cache.nixos.org is always on by default.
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

  # nh handles cleanup on every host (keeps 5 generations / 14 days).
  programs.nh = {
    enable = true;
    flake = "/home/shlok/nixos-config";
    clean = {
      enable = true;
      dates = "weekly";
      extraArgs = "--keep 5 --keep-since 14d";
    };
  };
}
