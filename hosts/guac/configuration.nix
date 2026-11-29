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

  # The HDMI port is wired to the NVIDIA card, so the TV session renders on it.
  # The Intel iGPU stays up for Jellyfin's Quick Sync transcodes and the
  # built-in screen.
  #
  # Keep the PRIME offload and fine-grained power settings even though the
  # session does not use offload: without them (NVreg_DynamicPowerManagement
  # left at its default) this laptop's NVIDIA card does not detect anything on
  # HDMI. Found the hard way on 2026-11-28.
  hardware.graphics.extraPackages = [ pkgs.intel-media-driver ];
  hardware.nvidia = {
    # Unchanged from before. Set true if the card is RTX 20xx or newer.
    open = false;
    powerManagement.finegrained = true;
    package = config.boot.kernelPackages.nvidiaPackages.latest;
    prime = {
      offload = {
        enable = true;
        enableOffloadCmd = true;
      };
      intelBusId = "PCI:0:2:0";
      nvidiaBusId = "PCI:1:0:0";
    };
  };

  # Stable names for the two cards; console-session points the compositor at
  # them. The NVIDIA card has the HDMI port, the Intel one the built-in screen.
  services.udev.extraRules = ''
    SUBSYSTEM=="drm", KERNEL=="card[0-9]", KERNELS=="0000:01:00.0", SYMLINK+="dri/console-gpu"
    SUBSYSTEM=="drm", KERNEL=="card[0-9]", KERNELS=="0000:00:02.0", SYMLINK+="dri/console-panel-gpu"
  '';

  system.stateVersion = "25.11";
}
