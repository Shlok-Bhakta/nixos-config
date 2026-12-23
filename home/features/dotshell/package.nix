# The dotshell package (./rs), on its own so it can be built outside the
# home-manager module: `nix build .#dotshell` (tools/build.sh builds a branch
# on the laptop the same way).
{ pkgs, debug ? false }:
let
  pname = "dotshell";
  version = "0.1.0";
  # The compiler as the Rust project ships it, which nixpkgs starts its own
  # from: that one is built without PGO, and takes a third longer.
  rustPlatform = pkgs.makeRustPlatform {
    inherit (pkgs.rust.packages.prebuilt) rustc cargo;
  };
  # debug: symbols kept (perf on the laptop).
  env = pkgs.lib.optionalAttrs debug {
    CARGO_PROFILE_RELEASE_DEBUG = "line-tables-only";
  };
  # The dependencies on their own, so that a change of the code compiles only
  # the code. CI keeps them between runs (.github/workflows/cache.yml).
  deps = pkgs.callPackage ./rust-deps.nix { inherit rustPlatform; } {
    inherit pname version env;
    src = pkgs.lib.fileset.toSource {
      root = ./rs;
      fileset = pkgs.lib.fileset.unions [
        ./rs/Cargo.toml
        ./rs/Cargo.lock
      ];
    };
    lockFile = ./rs/Cargo.lock;
  };
in
rustPlatform.buildRustPackage {
  inherit pname version env;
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
  inherit (deps) cargoDeps;
  nativeBuildInputs = [ pkgs.zstd ];
  preBuild = deps.unpack;
  postBuild = deps.check;
  # The laptop installs this and must never be asked for those.
  disallowedReferences = [
    deps.cargoDeps
    deps.target
  ];
  passthru = { inherit deps; };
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
  dontStrip = debug;
  meta.mainProgram = "dotshell";
}
