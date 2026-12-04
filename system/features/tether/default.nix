# Tether: links the iPhone to this machine. Calls, messages and notifications
# come over Bluetooth; clipboard and files over Wi-Fi. dotshell's phone icon
# reads the daemon's socket. The phone side is the "Tether - Linux Companion"
# app; pair once with `tether --bt-setup`, then `tether-gtk`.
{ config, inputs, ... }:
{
  imports = [ inputs.tether.nixosModules.default ];

  programs.tether = {
    enable = true;
    bluetooth.enable = true;
    wifi.enable = true;
    # mDNS plus TCP 5134, so the phone can find and reach the daemon.
    wifi.openFirewall = true;
  };

  # The adapter's class resets whenever the adapter comes back (rfkill, a
  # resume, a USB re-enumeration), not only when bluetoothd restarts. Tie the
  # class unit to the adapter itself so it runs again each time hci0 appears.
  systemd.services."tether-btclass@hci0" = rec {
    bindsTo = [ "sys-subsystem-bluetooth-devices-hci0.device" ];
    after = bindsTo;
    wantedBy = bindsTo;
  };

  # The package ships the user unit; this starts it at login.
  systemd.packages = [ config.programs.tether.package ];
  systemd.user.services.tetherd.wantedBy = [ "default.target" ];
}
