# Limine in place of systemd-boot: the same generations menu, in Catppuccin
# Mocha over a dot wallpaper, so the boot reads as one piece with the splash
# and the shell. See README.md here for getting back to systemd-boot.
{ lib, ... }:
{
  boot.loader.systemd-boot.enable = lib.mkForce false;
  boot.loader.timeout = 3;
  boot.loader.limine = {
    enable = true;
    efiSupport = true;
    # The ESP is small; older generations stay in the Nix store and can be
    # booted from `nixos-rebuild` rollbacks.
    maxGenerations = 15;
    style = {
      wallpapers = [ ./wallpaper.png ];
      wallpaperStyle = "stretched";
      backdrop = "11111B";
      interface = {
        branding = "shlokthinkpad";
        brandingColor = "B4BEFE";
        helpColor = "6C7086";
        helpColorBright = "CBA6F7";
      };
      graphicalTerminal = {
        # Catppuccin Mocha: black, red, green, yellow, blue, magenta, cyan, white.
        palette = "1E1E2E;F38BA8;A6E3A1;F9E2AF;89B4FA;CBA6F7;94E2D5;BAC2DE";
        brightPalette = "585B70;F38BA8;A6E3A1;F9E2AF;89B4FA;CBA6F7;94E2D5;A6ADC8";
        foreground = "CDD6F4";
        brightForeground = "B4BEFE";
        # Crust, so the text sits on the wallpaper's own colour.
        background = "0011111B";
        brightBackground = "00313244";
        margin = 96;
        marginGradient = 0;
      };
    };
  };
}
