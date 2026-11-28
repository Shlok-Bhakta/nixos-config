# dotshell: dot-matrix bar, dropdowns and notifications, built on Quickshell.
# Takes the place of waybar and swaync. The QML lives in ./shell; Hyprland
# starts it with `qs -c dotshell`.
{ pkgs, ... }:
{
  home.packages = with pkgs; [
    quickshell
    jq # weather: reads the forecast JSON
  ];

  xdg.configFile."quickshell/dotshell".source = ./shell;
}
