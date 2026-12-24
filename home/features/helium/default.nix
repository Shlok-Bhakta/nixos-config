# The browser before Ardia, kept for its data to be imported from (Ardia:
# Settings › General › Import) and for the apps installed in it.
# `helium --app=URL` gives a chromeless app window.
{ pkgs, inputs, ... }:

let
  helium-unwrapped = inputs.helium.packages.${pkgs.stdenv.hostPlatform.system}.default;

  # Carried over from Brave: stop WebRTC from auto-adjusting mic gain.
  helium = pkgs.symlinkJoin {
    name = "helium-wrapped";
    paths = [ helium-unwrapped ];
    nativeBuildInputs = [ pkgs.makeWrapper ];
    postBuild = ''
      wrapProgram $out/bin/helium \
        --add-flags "--disable-features=WebRtcAllowInputVolumeAdjustment"
    '';
    inherit (helium-unwrapped) meta;
  };
in
{
  home.packages = [ helium ];
}
