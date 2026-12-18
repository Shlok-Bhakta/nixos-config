# The core every machine needs to boot, log in and be reached: user, network,
# Tailscale + SSH, audio, graphics, nix. No desktop. Desktop machines get the
# rest from shared.nix; the TV console builds on this directly.
{ pkgs, ... }:

{
  imports = [
    ../features/bluetooth
    ../features/networking
    ../features/nix
  ];

  programs.zsh.enable = true;
  users.defaultUserShell = pkgs.zsh;

  networking.networkmanager.enable = true;
  networking.firewall.enable = true;

  time.timeZone = "America/Chicago";

  i18n.defaultLocale = "en_US.UTF-8";
  i18n.extraLocaleSettings = {
    LC_ADDRESS = "en_US.UTF-8";
    LC_IDENTIFICATION = "en_US.UTF-8";
    LC_MEASUREMENT = "en_US.UTF-8";
    LC_MONETARY = "en_US.UTF-8";
    LC_NAME = "en_US.UTF-8";
    LC_NUMERIC = "en_US.UTF-8";
    LC_PAPER = "en_US.UTF-8";
    LC_TELEPHONE = "en_US.UTF-8";
    LC_TIME = "en_US.UTF-8";
  };

  hardware.graphics = {
    enable = true;
    enable32Bit = true;
  };

  security.polkit.enable = true;
  security.sudo.enable = true;
  security.rtkit.enable = true;

  services.pulseaudio.enable = false;
  services.pipewire = {
    enable = true;
    alsa.enable = true;
    alsa.support32Bit = true;
    pulse.enable = true;
  };

  users.users.shlok = {
    isNormalUser = true;
    description = "Shlok Bhakta";
    extraGroups = [
      "networkmanager"
      "wheel"
      "video"
      "audio"
      "input"
      "dialout"
    ];
  };

  # resolvconf restarts nscd every time resolv.conf changes (NetworkManager,
  # Tailscale), which can happen more than 5 times in the first seconds of
  # boot. Past systemd's default limit nscd stays failed, and host/user
  # lookups through NSS modules stop working.
  systemd.services.nscd.startLimitBurst = 30;
}
