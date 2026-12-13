{ config, lib, pkgs, inputs, ... }:

{
  imports = [
    ./hardware-configuration.nix
    ../../system/profiles/base.nix
    ../../system/profiles/console.nix
    ../../system/features/msi-power
    ../../system/features/nvidia
    # Local-only machine config (never committed), so the public repo reveals
    # nothing about what runs here beyond the shared console base. It comes
    # from ~/.config/nixos-local through the guac-local flake input, so guac
    # rebuilds purely, without --impure.
    #
    # After editing anything in ~/.config/nixos-local, run
    #   nix flake update guac-local --flake /home/shlok/nixos-config
    # before rebuilding: the lock pins a copy, and the rebuild otherwise uses
    # the old one without saying so.
    "${inputs.guac-local}/guac.nix"
  ];

  networking.hostName = "guac";

  # Shown to phones as a loudspeaker, not a laptop: iPhones leave computers
  # out of their Bluetooth list, so a phone could not find this machine to
  # play through the TV (the home screen's Phone row). Only the major and
  # minor class bits count; BlueZ adds the service bits itself.
  hardware.bluetooth.settings.General.Class = "0x000414";
  # BlueZ's hostname plugin sets the class from the machine's chassis
  # (laptop) after startup, overriding the line above.
  hardware.bluetooth.disabledPlugins = [ "hostname" ];
  # Without that plugin the name would be "BlueZ <version>".
  hardware.bluetooth.settings.General.Name = "guac";

  # Drop file cache before swapping programs out. With the default (60) the
  # kernel swapped out Jellyfin, Steam and the home screen while keeping
  # gigabytes of cache, and the TV felt slow every time something woke up.
  boot.kernel.sysctl."vm.swappiness" = 10;

  boot.loader.systemd-boot.enable = true;
  # /boot is 511 MB and was 70% full on 2026-12-13 (three kernels tried that
  # night); each new kernel and initrd takes ~56 MB, and a rebuild that runs
  # out of room there fails half way. Keep the newest ten boot entries.
  boot.loader.systemd-boot.configurationLimit = 10;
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
  #
  # TAG systemd makes the name a device unit, so greetd can wait for it:
  # greetd starts ~2 s before the NVIDIA driver has made its card, and the
  # session only points labwc at it if /dev/dri/console-gpu exists when it
  # starts. It has won that race by ~4 s on every boot so far, through a
  # wait elsewhere in the login, not by design. If the card never comes,
  # greetd starts anyway after systemd's 90 s device timeout.
  services.udev.extraRules = ''
    SUBSYSTEM=="drm", KERNEL=="card[0-9]", KERNELS=="0000:01:00.0", SYMLINK+="dri/console-gpu", TAG+="systemd"
    SUBSYSTEM=="drm", KERNEL=="card[0-9]", KERNELS=="0000:00:02.0", SYMLINK+="dri/console-panel-gpu"
  '';
  systemd.services.greetd = {
    wants = [ "dev-dri-console\\x2dgpu.device" ];
    after = [ "dev-dri-console\\x2dgpu.device" ];
  };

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

  # A phone's call (and its dictation) takes the laptop's mic, not the
  # Bluetooth headset's: the Intel AX211 carries one call-quality (SCO) link
  # at a time, so with the phone's up, switching the headset to its mic
  # fails ("Synchronous Connection Limit to a Device Exceeded" in btmon,
  # 2026-12-13) and the phone hears nothing. The headset stays on full
  # quality sound meanwhile. A second Bluetooth adapter for the phone would
  # let the headset's mic go back to it.
  services.pipewire.wireplumber.extraConfig."52-phone-calls-laptop-mic" = {
    "monitor.bluez.rules" = [
      {
        matches = [
          {
            "node.name" = "~bluez_output.*";
            # The phone end of a call: what is sent to the phone. Its media.class
            # is set only after these rules are applied.
            "api.bluez5.profile" = "headset-audio-gateway";
          }
        ];
        actions.update-props."target.object" =
          "alsa_input.pci-0000_00_1f.3-platform-skl_hda_dsp_generic.HiFi__Mic1__source";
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
