{ lib, ... }:

{
  imports = [
    ./laptop.nix
    ../features/tabcomplete
    ../features/thinkpad-power
  ];

  home.stateVersion = "26.05";

  xdg.configFile."hypr/profile.lua".source = ../features/hyprland/profile-thinkpad.lua;

  programs.hyprlock.extraConfig = lib.mkAfter ''
    auth {
      fingerprint {
        enabled = true
        ready_message = Password or fingerprint
        present_message = Scanning fingerprint
      }
    }
  '';

  services.syncthing.enable = lib.mkForce false;

  programs.yazi = {
    enable = true;
    enableZshIntegration = true;
  };

  # The shared bookmarks point at PC folders (Programming, Sync, Obsidian)
  # that don't exist here. Nautilus lists Documents/Downloads/etc. by itself.
  gtk.gtk3.bookmarks = lib.mkForce [ "file:///home/shlok/Projects Projects" ];
}
