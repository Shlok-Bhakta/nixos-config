# The dotshell package (./rs), on its own so it can be built outside the
# home-manager module: `nix build .#dotshell` (tools/build.sh builds a branch
# on the laptop the same way).
{ pkgs, debug ? false }:
pkgs.rustPlatform.buildRustPackage ({
  pname = "dotshell";
  version = "0.1.0";
  # Only what the build reads, so the dev scripts and docs beside it (tools/,
  # scripts/, *.md) never change the derivation and cost a rebuild.
  src = pkgs.lib.fileset.toSource {
    root = ./rs;
    fileset = pkgs.lib.fileset.unions [
      ./rs/Cargo.toml
      ./rs/Cargo.lock
      ./rs/build.rs
      ./rs/src
      ./rs/assets
      ./rs/protocols
    ];
  };
  cargoLock.lockFile = ./rs/Cargo.lock;
  # The unit tests draw offscreen and want the shell's fonts; the build
  # sandbox has none.
  doCheck = false;
  # The GPU renderer's libvulkan and the system libwayland-client are
  # dlopened at run time, so nothing links them; the binary's RUNPATH says
  # where they are. vulkan-loader reads the Mesa ICDs (anv, radv) from
  # /run/opengl-driver/share/vulkan/icd.d. RUNPATH rather than a wrapper's
  # LD_LIBRARY_PATH, which every app the launcher starts would inherit.
  # postFixup runs after the rpath shrink. DOTSHELL_RENDER=cpu (or no usable
  # GPU) draws on the CPU as before.
  postFixup = ''
    patchelf --add-rpath ${
      pkgs.lib.makeLibraryPath [
        pkgs.vulkan-loader
        pkgs.wayland
      ]
    } $out/bin/dotshell
  '';
  meta.mainProgram = "dotshell";
}
# debug: symbols kept (perf on the laptop). Off, the derivation is the one
# the module always built.
// pkgs.lib.optionalAttrs debug {
  CARGO_PROFILE_RELEASE_STRIP = "false";
  CARGO_PROFILE_RELEASE_DEBUG = "line-tables-only";
  dontStrip = true;
})
