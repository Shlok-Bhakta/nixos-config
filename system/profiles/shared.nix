# Everything every desktop machine gets, on top of base.nix. Host profiles (pc,
# laptop, thinkpad) only add hardware-specific features on top of this.
{ pkgs, ... }:

let
  startHyprland = pkgs.writeShellScript "start-hyprland" ''
    legacy_config="$HOME/.config/hypr/hyprland.conf"

    if [ -f "$legacy_config" ] && ${pkgs.gnugrep}/bin/grep -q "This config is a STUB" "$legacy_config"; then
      rm "$legacy_config"
    fi

    # Hyprland's startup log goes to the journal, not over the boot splash.
    exec ${pkgs.systemd}/bin/systemd-cat -t hyprland /etc/profiles/per-user/shlok/bin/start-hyprland
  '';
in
{
  # graphical-desktop.nix turns on speech-dispatcher (text-to-speech, ~1.2 GB
  # with voices). Nothing here uses a screen reader.
  services.speechd.enable = false;

  imports = [
    ./base.nix
    ../features/fonts
    ../features/hyprland
    ../features/podman
    ../features/tether
  ];

  environment.systemPackages = with pkgs; [
    home-manager
    android-tools
    man-pages
    man-pages-posix
  ];

  documentation.dev.enable = true;

  services.gvfs.enable = true;
  services.udisks2.enable = true;
  services.upower.enable = true;
  services.printing.enable = true;
  services.avahi.nssmdns4 = true;

  # Run unpatched binaries (downloaded tools, language servers, AppImages).
  programs.nix-ld.enable = true;
  programs.nix-ld.libraries = with pkgs; [
    stdenv.cc.cc
    zlib
    openssl
    curl
    glib
    glibc
    libGL
    libGLU
    libx11
    libxcursor
    libxi
    libxrandr
    libxrender
    libxext
    libxfixes
    libxcb
    libxkbcommon
    freetype
    fontconfig
    cairo
    pango
    expat
    dbus
    nspr
    nss
    cups
    libdrm
    mesa
    alsa-lib
    at-spi2-atk
    gtk3
    fuse
    fuse3
    icu
  ];

  networking.firewall = {
    # LocalSend.
    allowedTCPPorts = [ 53317 ];
    allowedUDPPorts = [ 53317 ];
  };

  environment.sessionVariables = {
    NH_FLAKE = "/home/shlok/nixos-config";
    # Electron/Chromium apps run native Wayland.
    NIXOS_OZONE_WL = "1";
    XDG_SESSION_TYPE = "wayland";
  };

  # Boot logs straight into Hyprland, which locks at once (lock_on_start in the
  # Hyprland profile), so dotshell's lock screen is the one login page.
  # tuigreet is only what's left after logging out.
  services.greetd = {
    enable = true;
    settings = {
      initial_session = {
        command = "${startHyprland}";
        user = "shlok";
      };
      default_session = {
        command = "${pkgs.tuigreet}/bin/tuigreet --time --remember --asterisks --cmd ${startHyprland}";
        user = "greeter";
      };
    };
  };
}
