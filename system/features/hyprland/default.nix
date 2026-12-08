{ inputs, pkgs, ... }:

let
  hyprlandPkgs = inputs.hyprland.packages.${pkgs.stdenv.hostPlatform.system};
in
{
  programs.hyprland = {
    enable = true;
    package = hyprlandPkgs.hyprland;
    # Portal must come from the same flake as the compositor.
    portalPackage = hyprlandPkgs.xdg-desktop-portal-hyprland;
    xwayland.enable = true;
  };

  # dotshell's lock screen checks passwords through its own service; hyprlock
  # is its fallback.
  security.pam.services.dotshell = { };
  # A password typed into hyprlock also unlocks the login keyring
  # (gnome-keyring, started by home-manager), as dotshell's lock does through
  # gnome-keyring's control socket. Its session/auto_start lines never run:
  # hyprlock only authenticates.
  security.pam.services.hyprlock.enableGnomeKeyring = true;
}
