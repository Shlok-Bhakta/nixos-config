# Tether: links the iPhone to this machine. Calls, messages and notifications
# come over Bluetooth; clipboard and files over Wi-Fi. The phone side is the
# "Tether - Linux Companion" app.
#
# Only the daemon runs here. dotshell is its face: the Phone dropdown shows the
# phone, picks the tailnet device to dial and pairs; questions come up as
# dotshell toasts. The GTK app and its pairing dialog are swapped for stand-ins
# that hand over to dotshell, so nothing GTK ever opens.
{
  config,
  inputs,
  pkgs,
  ...
}:
let
  # Run as the daemon's children: find dotshell in the user's profile.
  findDotshell = ''
    for d in /etc/profiles/per-user/"''${USER:-$(id -un)}"/bin "$HOME"/.nix-profile/bin; do
      [ -x "$d/dotshell" ] && dotshell="$d/dotshell" && break
    done
  '';
  # Clicking a phone notification opened tether-gtk; open the dropdown instead.
  gtk = pkgs.writeShellScript "tether-gtk" ''
    ${findDotshell}
    [ -n "''${dotshell:-}" ] && exec "$dotshell" msg panel open Phone
    exit 1
  '';
  # Same arguments and exit codes as tether-dialog; 3 (unanswered) without
  # dotshell leaves the request pending for the dropdown to accept.
  dialog = pkgs.writeShellScript "tether-dialog" ''
    ${findDotshell}
    [ -n "''${dotshell:-}" ] && exec "$dotshell" dialog "$@"
    exit 3
  '';
  # The daemon looks for tether-dialog beside its own binary first, so the
  # stand-ins replace the real ones inside the package.
  tether = inputs.tether.packages.${pkgs.stdenv.hostPlatform.system}.tether.overrideAttrs (old: {
    postFixup = (old.postFixup or "") + ''
      rm -f $out/bin/tether-gtk $out/bin/.tether-gtk-wrapped $out/bin/tether-dialog $out/bin/.tether-dialog-wrapped
      rm -f $out/share/applications/*.desktop
      cp ${gtk} $out/bin/tether-gtk
      cp ${dialog} $out/bin/tether-dialog
    '';
  });
in
{
  imports = [ inputs.tether.nixosModules.default ];

  programs.tether = {
    enable = true;
    package = tether;
    bluetooth.enable = true;
    # No car-kit class: iOS shares messages and contacts only with A/V
    # Hands-Free devices, but then treats the laptop as a headset and sends
    # every app's microphone (calls, dictation) to it, where nothing answers.
    # Messages and contacts come from the Mac (BlueBubbles) instead; the
    # Bluetooth link keeps notifications (ANCS), battery and the rest.
    bluetooth.adapters = [ ];
    wifi.enable = true;
    # mDNS plus TCP 5134, so the phone can find and reach the daemon.
    wifi.openFirewall = true;
  };

  # The package ships the user unit; this starts it at login.
  systemd.packages = [ config.programs.tether.package ];
  systemd.user.services.tetherd = {
    wantedBy = [ "default.target" ];
    # dotshell's Phone link switch: off leaves this marker, and the daemon
    # stays down (across logins too) until it's switched back on.
    unitConfig.ConditionPathExists = "!%h/.local/state/dotshell/phone-off";
  };

  # The laptop is never the iPhone's speaker or headset unless dotshell's
  # "Phone audio on laptop" switch (Phone > Link) says so. With the sink role
  # (a2dp_sink) the iPhone sends all its sound here; with the hands-free roles
  # (hfp_hf, hsp_hs) calls, Siri and dictation use the laptop's mic. The switch
  # writes a user drop-in that adds them back; without it the laptop only
  # offers the roles headphones need: sending audio (a2dp_source) and being
  # their gateway (hfp_ag, hsp_ag).
  services.pipewire.wireplumber.extraConfig."51-not-a-headset" = {
    "monitor.bluez.properties"."bluez5.roles" = [
      "a2dp_source"
      "hfp_ag"
      "hsp_ag"
    ];
  };

  # BlueZ 5.86's own hands-free plugin (hfp, profiles/audio/hfp-hf.c) makes
  # the laptop the phone's headset by itself, whatever WirePlumber's roles
  # say: it kept dialling the iPhone's gateway and took over its mic. The
  # switch's PipeWire hfp_hf role covers the times that's wanted.
  # LE Audio needs ISO channels, which this adapter (Intel 8265) lacks, yet
  # BlueZ still advertised Microphone Control, Audio Input Control and Volume
  # Control to the phone. Leave those plugins out so nothing reads as a mic.
  hardware.bluetooth.disabledPlugins = [ "hfp" "bap" "bass" "csip" "gmap" "micp" "tmap" "vcp" "mcp" "ccp" ];
}
