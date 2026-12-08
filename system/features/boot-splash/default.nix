# Boot splash: dotshell's dots instead of scrolling kernel text, from the
# moment the initrd starts until Hyprland. A Plymouth script theme; if the TPM
# can't unlock the disks it asks for the passphrase in the same style.
#
# The handoff: instead of quitting before greetd (which flips the screen back
# to the text console until Hyprland draws), Plymouth only lets go of the
# display and leaves its last frame up. Hyprland takes the screen straight
# from it, and Plymouth quits a little later without clearing anything.
{ config, pkgs, ... }:
let
  plymouth = config.boot.plymouth.package;
  quitLate = pkgs.writeShellScript "plymouth-quit-late" ''
    # Hyprland has the screen: leave the splash frame under it. If the session
    # never came up, quit properly so the text greeter on tty1 can be seen.
    if ${pkgs.procps}/bin/pgrep -x Hyprland >/dev/null; then
      exec ${plymouth}/bin/plymouth quit --retain-splash
    fi
    exec ${plymouth}/bin/plymouth quit
  '';
  theme = pkgs.runCommand "plymouth-dotshell" { } ''
    dir=$out/share/plymouth/themes/dotshell
    mkdir -p $dir
    cp ${./dotshell}/*.png ${./dotshell}/dotshell.script $dir/
    cat > $dir/dotshell.plymouth <<PLY
    [Plymouth Theme]
    Name=dotshell
    Description=The NixOS snowflake in pulsing dots, Catppuccin Mocha
    ModuleName=script

    [script]
    ImageDir=$dir
    ScriptFile=$dir/dotshell.script
    PLY
  '';
in
{
  boot.plymouth = {
    enable = true;
    theme = "dotshell";
    themePackages = [ theme ];
  };

  systemd.services.plymouth-quit.serviceConfig.ExecStart = [
    ""
    "-${plymouth}/bin/plymouth deactivate"
    "${pkgs.systemd}/bin/systemd-run --no-block --on-active=10 --unit=plymouth-quit-late ${quitLate}"
  ];
  # Nothing should wait for Plymouth to exit any more: greetd starts as soon as
  # Plymouth has let go of the display.
  systemd.services.plymouth-quit-wait.serviceConfig.ExecStart = [ "" "${pkgs.coreutils}/bin/true" ];
  services.greetd.greeterManagesPlymouth = true;
  systemd.services.greetd.after = [ "plymouth-quit.service" ];

  # Quiet boot: no kernel or systemd chatter over the splash. Messages that
  # matter (fsck, a passphrase) still come through Plymouth.
  boot.consoleLogLevel = 3;
  boot.initrd.verbose = false;
  boot.kernelParams = [
    "quiet"
    "splash"
    "udev.log_level=3"
    "rd.udev.log_level=3"
    "systemd.show_status=auto"
    # No blinking console cursor in the moments the console is on screen.
    "vt.global_cursor_default=0"
  ];
}
