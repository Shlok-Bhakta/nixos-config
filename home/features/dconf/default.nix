{ lib, ... }:

{
  dconf.settings = {
    "org/gnome/desktop/interface" = {
      icon-theme = "candy-icons";
    };
    "org/gnome/nautilus/preferences" = {
      show-hidden-files = true;
    };
    # dotshell hosts no tray, so blueman's icon was never visible, yet its
    # blueman-tray process woke ten times a second (a 100 ms menu timer that
    # never stops). The applet stays for pairing prompts. ShowConnected would
    # load StatusIcon back as a dependency, so it goes too.
    "org/blueman/general" = {
      plugin-list = [
        "!StatusIcon"
        "!ShowConnected"
      ];
    };
    "org/gnome/calculator" = {
      show-thousands = true;
      base = 10;
      word-size = lib.hm.gvariant.mkUint32 64;
    };
  };
}
