# Default browser (https://ardia.dev): Chromium with a sidebar, uBlock Origin
# and a command line (`ardia tabs`, `ardia --help`). The official Linux build,
# pinned by its flake; `bump-apps` moves the pin.
{ pkgs, inputs, ... }:

let
  ardia-unwrapped = inputs.ardia.packages.${pkgs.stdenv.hostPlatform.system}.default;

  # Carried over from Brave: stop WebRTC from auto-adjusting mic gain. (Not
  # for `ardia <command>`, which is its command line and takes no such flag.)
  launch = pkgs.writeShellScript "ardia" ''
    case "''${1-}" in
      "" | -* | *[!a-z0-9-]*) set -- --disable-features=WebRtcAllowInputVolumeAdjustment "$@" ;;
    esac
    exec ${ardia-unwrapped}/bin/ardia "$@"
  '';
  ardia = pkgs.symlinkJoin {
    name = "ardia-wrapped";
    paths = [ ardia-unwrapped ];
    postBuild = ''
      ln -sf ${launch} $out/bin/ardia
      for f in $out/share/applications/*.desktop; do
        sed --in-place=.old "s|${ardia-unwrapped}/bin/ardia |$out/bin/ardia |" "$f"
        rm "$f.old"
      done
    '';
    inherit (ardia-unwrapped) meta;
  };

  browserTypes = [
    "text/html"
    "application/xhtml+xml"
    "x-scheme-handler/http"
    "x-scheme-handler/https"
    "x-scheme-handler/about"
    "x-scheme-handler/unknown"
  ];
in
{
  home.packages = [ ardia ];

  xdg.mimeApps = {
    enable = true;
    defaultApplications = builtins.listToAttrs (
      map (type: {
        name = type;
        value = [ "ardia.desktop" ];
      }) browserTypes
    );
  };
}
