# dotshell: dot-matrix bar, dropdowns, notifications, launcher and the lock
# screen, as one native Rust program (./rs). Takes the place of waybar,
# swaync, rofi and hyprlock's looks. Hyprland starts `dotshell`; keybinds talk
# to it with `dotshell msg ...`; `dotshell-lock` runs `dotshell lock`.
{ pkgs, ... }:
let
  dotshell = pkgs.rustPlatform.buildRustPackage {
    pname = "dotshell";
    version = "0.1.0";
    src = ./rs;
    cargoLock.lockFile = ./rs/Cargo.lock;
    # The unit tests draw offscreen and want the shell's fonts; the build
    # sandbox has none.
    doCheck = false;
    meta.mainProgram = "dotshell";
  };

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
in
{
  home.packages = with pkgs; [
    dotshell
    lock
    wtype # launcher emoji: types the chosen one into the window
    wl-clipboard # launcher: copies results, emoji and clips
  ];
}
