{ ... }:

{
  imports = [
    ./hardware-configuration.nix
    ../../system/profiles/shared.nix
    ../../system/profiles/thinkpad.nix
    ../../system/features/limine
    ../../system/features/quick-boot
  ];

  networking.hostName = "shlokthinkpad";

  # Limine (system/features/limine) forces this off; dropping that import
  # brings systemd-boot back.
  boot.loader.systemd-boot.enable = true;
  boot.loader.efi.canTouchEfiVariables = true;
  # The graphics driver in the initrd, so the boot splash is on screen from the
  # start instead of appearing only once the disks are unlocked.
  boot.initrd.kernelModules = [ "i915" ];

  # TPM unseals these the way BitLocker does. Passphrase remains a fallback slot.
  boot.initrd.luks.devices = {
    "luks-e6828f57-55f3-43b4-a7ad-99541f6a2fa4".crypttabExtraOpts = [
      "tpm2-device=auto"
    ];
    "luks-8831e440-bd59-4465-b1fe-af738d91cab2" = {
      device = "/dev/disk/by-uuid/8831e440-bd59-4465-b1fe-af738d91cab2";
      crypttabExtraOpts = [ "tpm2-device=auto" ];
    };
  };

  # Hibernation writes to the swap partition above (25.5 GB for 24 GB of RAM).
  # systemd leaves a note in the firmware about where it is; this says it too,
  # for when the firmware forgets.
  boot.resumeDevice = "/dev/mapper/luks-8831e440-bd59-4465-b1fe-af738d91cab2";
  # At 2 %: everything is kept and nothing more is used. (Hybrid sleep would
  # go on using the last of it.)
  services.upower.criticalPowerAction = "Hibernate";

  system.stateVersion = "26.05";
}
