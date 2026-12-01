# Everything every desktop machine gets, on top of base.nix. Host profiles (pc,
# laptop, thinkpad) only add hardware-specific features on top of this.
{ pkgs, ... }:

let
  startHyprland = pkgs.writeShellScript "start-hyprland" ''
    legacy_config="$HOME/.config/hypr/hyprland.conf"

    if [ -f "$legacy_config" ] && ${pkgs.gnugrep}/bin/grep -q "This config is a STUB" "$legacy_config"; then
      rm "$legacy_config"
    fi

    exec /etc/profiles/per-user/shlok/bin/start-hyprland
  '';
in
{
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

  services.greetd = {
    enable = true;
    settings = {
      default_session = {
        command = "${pkgs.tuigreet}/bin/tuigreet --time --remember --asterisks --cmd ${startHyprland}";
        user = "greeter";
      };
    };
  };
}
