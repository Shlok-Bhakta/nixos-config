# dotshell: dot-matrix bar, dropdowns, notifications, launcher and the lock
# screen, as one native Rust program (./rs). Takes the place of waybar,
# swaync, rofi and hyprlock's looks. Hyprland starts `dotshell-keep`; keybinds talk
# to it with `dotshell msg ...`; `dotshell-lock` runs `dotshell lock`.
{ pkgs, ... }:
let
  dotshell = pkgs.callPackage ./package.nix { };

  # The iPhone's screen in a window (./mirror).
  dotmirror = pkgs.callPackage ./mirror.nix { };

  # hyprlock stays as the fallback if the lock screen can't start or dies.
  lock = pkgs.writeShellApplication {
    name = "dotshell-lock";
    runtimeInputs = with pkgs; [
      dotshell
      hyprlock
      util-linux # flock
      procps # pgrep
      coreutils
    ];
    text = builtins.readFile ./dotshell-lock.sh;
  };

  # What Hyprland starts: a crash is not the end of the bar, the launcher and
  # the notifications until the next login.
  keep = pkgs.writeShellApplication {
    name = "dotshell-keep";
    runtimeInputs = [
      dotshell
      pkgs.coreutils
      pkgs.systemd # systemd-cat
    ];
    text = builtins.readFile ./dotshell-keep.sh;
  };
in
{
  home.packages = with pkgs; [
    dotshell
    dotmirror
    lock
    keep
    wtype # launcher emoji: types the chosen one into the window
    wl-clipboard # launcher: copies results, emoji and clips
    wl-screenrec # films the screen, on the GPU's encoder (src/take)
    wf-recorder # the same without one
    ffmpeg # makes what they leave an mp4
    # Reads the words in a screenshot (src/words). English alone: 39 MB more
    # for the system, where every language there is would be 1.1 GB.
    (tesseract.override { enableLanguages = [ "eng" ]; })
  ];

  # iMessage in a window (dotshell messages), from the launcher too.
  xdg.desktopEntries.dotshell-messages = {
    name = "Messages";
    genericName = "iMessage";
    exec = "dotshell messages";
    terminal = false;
    categories = [
      "Network"
      "InstantMessaging"
    ];
    icon = "org.gnome.Polari";
  };

  # The hourglass (dotshell timer).
  xdg.desktopEntries.dotshell-timer = {
    name = "Timer";
    genericName = "Pomodoro, focus, countdown";
    exec = "dotshell timer";
    terminal = false;
    categories = [
      "Utility"
      "Clock"
    ];
    icon = "org.gnome.clocks";
  };
}
