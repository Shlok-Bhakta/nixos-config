{ config, pkgs, ... }:

{
  imports = [
    ./hardware-configuration.nix
    ../../system/profiles/base.nix
    ../../system/profiles/console.nix
    ../../system/features/msi-power
    ../../system/features/nvidia
  ];

  networking.hostName = "guac";

  boot.loader.systemd-boot.enable = true;
  boot.loader.efi.canTouchEfiVariables = true;

  # The HDMI port is wired to the NVIDIA card, so the TV session runs on it
  # directly (no PRIME offload). The Intel iGPU stays up for Jellyfin's
  # Quick Sync transcodes and the internal panel.
  hardware.graphics.extraPackages = [ pkgs.intel-media-driver ];
  hardware.nvidia = {
    # Unchanged from before. Set true if the card is RTX 20xx or newer.
    open = false;
    package = config.boot.kernelPackages.nvidiaPackages.latest;
  };

  # Stable name for the NVIDIA card; console-session points the compositor at it.
  services.udev.extraRules = ''
    SUBSYSTEM=="drm", KERNEL=="card[0-9]", KERNELS=="0000:01:00.0", SYMLINK+="dri/console-gpu"
  '';

  system.stateVersion = "25.11";
}
