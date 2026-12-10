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

  # Google Calendar for dotshell's clock dropdown. crabcake exports each
  # calendar with gog (~/.local/bin/gcal-push, 15 min timer) and rsyncs the
  # ICS files here; no secret iCal links involved.
  xdg.configFile."dotshell/calendars".text =
    let
      dir = "/home/shlok/.local/share/dotshell/gcal";
    in
    ''
      ${dir}/tamu-spring.ics                Canvas    blue
      ${dir}/classes.ics                    Classes   sapphire
      ${dir}/career.ics                     Career    peach
      ${dir}/personal.ics                   Personal  mauve
      ${dir}/learning.ics                   Learning  yellow
      ${dir}/youtube.ics                    YouTube   red
      ${dir}/taskade.ics                    Taskade   teal
      ${dir}/tasks.ics                      Tasks     green
      ${dir}/downtime.ics                   Downtime  lavender
      ${dir}/holidays-in-united-states.ics  Holidays  flamingo
      ${dir}/fitness.ics                    Fitness   maroon
      ${dir}/routine.ics                    Routine   rosewater
    '';
}
