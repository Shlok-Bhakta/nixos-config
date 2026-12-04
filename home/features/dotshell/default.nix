# dotshell: dot-matrix bar, dropdowns, notifications and the lock screen,
# built on Quickshell. Takes the place of waybar, swaync and hyprlock's looks.
# The QML lives in ./shell; Hyprland starts it with `qs -c dotshell`, and
# `dotshell-lock` runs the lock screen (shell/lockscreen.qml) on its own.
{ pkgs, ... }:
let
  # hyprlock stays as the fallback if the lock screen can't start or dies.
  lock = pkgs.writeShellApplication {
    name = "dotshell-lock";
    runtimeInputs = with pkgs; [
      quickshell
      hyprlock
      util-linux # flock
      procps # pgrep
      coreutils
    ];
    text = builtins.readFile ./dotshell-lock.sh;
  };
in
{
  home.packages = with pkgs; [
    lock
    quickshell
    jq # weather: reads the forecast JSON
    libqalculate # launcher calculator: qalc
    wtype # launcher emoji: types the chosen one into the window
  ];

  xdg.configFile."quickshell/dotshell".source = ./shell;
}
