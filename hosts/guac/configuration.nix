{ config, lib, pkgs, ... }:

{
  imports = [
    ./hardware-configuration.nix
    ../../system/profiles/base.nix
    ../../system/profiles/console.nix
    ../../system/features/msi-power
    ../../system/features/nvidia
  ]
  # Local-only machine config (never committed): optional import so the public
  # repo reveals nothing about what runs here beyond the shared console base.
  # Reading it needs --impure (guac's `nrs` passes it); every other host
  # builds pure.
  ++ lib.optional (builtins.pathExists /home/shlok/.config/nixos-local/guac.nix)
    /home/shlok/.config/nixos-local/guac.nix;

  networking.hostName = "guac";

  # Drop file cache before swapping programs out. With the default (60) the
  # kernel swapped out Jellyfin, Steam and the home screen while keeping
  # gigabytes of cache, and the TV felt slow every time something woke up.
  boot.kernel.sysctl."vm.swappiness" = 10;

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

  # Sound goes to the TV over HDMI (the NVIDIA card's audio). The laptop's own
  # speaker and the Intel card's HDMI outputs (nothing is plugged into them)
  # are switched off, so the TV is the only output and always the default.
  services.pipewire.wireplumber.extraConfig."51-tv-only" = {
    "monitor.alsa.rules" = [
      {
        matches = [
          { "node.name" = "~alsa_output.pci-0000_00_1f.3-platform-skl_hda_dsp_generic.HiFi__Speaker__sink"; }
          { "node.name" = "~alsa_output.pci-0000_00_1f.3-platform-skl_hda_dsp_generic.HiFi__HDMI*"; }
        ];
        actions.update-props."node.disabled" = true;
      }
      {
        matches = [ { "node.name" = "~alsa_output.pci-0000_01_00.1.*"; } ];
        actions.update-props = {
          "priority.session" = 2000;
          "priority.driver" = 2000;
        };
      }
    ];
  };

  # T3 Code server (headless), so agents on crabcake and the Mac can work here.
  # Installed with T3's own installer into ~/.t3 and run as T3's own user
  # service (t3code.service), not from nixpkgs: nixpkgs' t3code bundles the
  # desktop app, and `t3 update` keeps the server on the same version as the
  # machines it pairs with. Lingering keeps it up without a login.
  #
  # Tailnet only, never the LAN: it binds guac's Tailscale address, and the
  # port is open on tailscale0 only. This drop-in adds to T3's own unit in
  # ~/.config/systemd/user and waits for that address at boot, so the bind
  # cannot fail before tailscaled is up.
  users.users.shlok.linger = true;
  networking.firewall.interfaces."tailscale0".allowedTCPPorts = [ 3773 ];
  systemd.user.services.t3code = {
    overrideStrategy = "asDropin";
    environment = {
      T3CODE_HOST = "100.78.121.16";
      # Keep the user session PATH (claude, codex); a NixOS unit would
      # otherwise get a bare coreutils PATH.
      PATH = lib.mkForce "/home/shlok/.local/bin:/run/wrappers/bin:/home/shlok/.nix-profile/bin:/etc/profiles/per-user/shlok/bin:/nix/var/nix/profiles/default/bin:/run/current-system/sw/bin";
    };
    serviceConfig = {
      TimeoutStartSec = "infinity";
      ExecStartPre = "${pkgs.writeShellScript "t3code-wait-tailnet" ''
        until ${pkgs.iproute2}/bin/ip -4 addr show dev tailscale0 2>/dev/null | ${pkgs.gnugrep}/bin/grep -q 'inet 100.78.121.16/'; do
          sleep 2
        done
      ''}";
    };
  };

  system.stateVersion = "25.11";
}
