# Boot splash: dotshell's dots instead of scrolling kernel text, from the
# moment the initrd starts until Hyprland. A Plymouth script theme; if the TPM
# can't unlock the disks it asks for the passphrase in the same style.
{ pkgs, ... }:
let
  theme = pkgs.runCommand "plymouth-dotshell" { } ''
    dir=$out/share/plymouth/themes/dotshell
    mkdir -p $dir
    cp ${./dotshell}/*.png ${./dotshell}/dotshell.script $dir/
    cat > $dir/dotshell.plymouth <<PLY
    [Plymouth Theme]
    Name=dotshell
    Description=Rippling dots, Catppuccin Mocha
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
  ];
}
