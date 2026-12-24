{ lib, ... }:
{
  hardware.bluetooth = {
    enable = true;
    powerOnBoot = true;
  };

  # (Off where dotshell does all of it: thinkpad.nix.)
  services.blueman.enable = lib.mkDefault true;
}
