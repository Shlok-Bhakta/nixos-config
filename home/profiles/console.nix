# Home config for the TV console: a shell to administer it over SSH, nothing else.
{ lib, pkgs, ai-unstable, ... }:

{
  home.username = "shlok";
  home.homeDirectory = "/home/shlok";
  home.stateVersion = lib.mkDefault "25.11";

  imports = [
    ../features/btop
    ../features/git
    ../features/tmux
  ];

  programs.home-manager.enable = true;

  programs.zsh = {
    enable = true;
    enableCompletion = true;
    autosuggestion.enable = true;
    syntaxHighlighting.enable = true;
    shellAliases = {
      ll = "ls -l";
      # guac imports a local-only file from ~/.config/nixos-local, which pure
      # evaluation can't read. The only host that builds with --impure.
      nrs = "nh os switch -- --impure";
    };
  };

  home.packages = with pkgs; [
    ffmpeg
    pciutils
    wget
    unzip
    dust
    fastfetch

    # For AI agents working on the machine over SSH or through T3 Code.
    uv
    python3
    ai-unstable.claude-code
    ai-unstable.codex
  ];
}
