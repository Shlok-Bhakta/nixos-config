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
      nrs = "nh os switch";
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
