{ pkgs, ... }:

let
  # Fails when the drive or btrfs itself says something is wrong. dotshell says
  # so on the screen when this unit has failed (warn.rs).
  disk-health = pkgs.writeShellApplication {
    name = "disk-health";
    runtimeInputs = [
      pkgs.smartmontools
      pkgs.btrfs-progs
    ];
    text = ''
      bad=0
      for disk in /dev/nvme?n1 /dev/sd?; do
        [ -b "$disk" ] || continue
        # A card reader with no card in it is no disk.
        [ "$(cat "/sys/block/''${disk#/dev/}/size")" -gt 0 ] || continue
        [ "$(cat "/sys/block/''${disk#/dev/}/removable")" = 0 ] || continue
        code=0
        smartctl -H "$disk" || code=$?
        # Bits 3 and 4: failing, or an attribute under its threshold. The lower
        # ones mean that it could not be asked.
        if [ $((code & 24)) -ne 0 ]; then
          echo "$disk says that it is failing"
          bad=1
        fi
      done
      if ! btrfs device stats --check /; then
        echo "btrfs has met errors on this disk"
        bad=1
      fi
      exit "$bad"
    '';
  };
in
{
  systemd.services.disk-health = {
    description = "Ask the disk how it is";
    serviceConfig = {
      Type = "oneshot";
      ExecStart = "${disk-health}/bin/disk-health";
      Nice = 19;
      IOSchedulingClass = "idle";
    };
  };
  systemd.timers.disk-health = {
    wantedBy = [ "timers.target" ];
    timerConfig = {
      OnCalendar = "daily";
      Persistent = true;
      # Not among everything else that is due when the lid opens.
      RandomizedDelaySec = "20min";
    };
  };

  # Reads everything back once a month and compares it with its checksums.
  services.btrfs.autoScrub = {
    enable = true;
    interval = "monthly";
    fileSystems = [ "/" ];
  };
}
