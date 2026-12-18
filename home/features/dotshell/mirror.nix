# The iPhone's screen in a window (./mirror): separate so the shell never
# carries tokio or the device stack. winit loads Wayland and xkbcommon at
# run time; ffmpeg decodes the stream. Built on its own with
# `nix build .#dotmirror`, which is how CI puts it in the binary cache.
{ pkgs }:
pkgs.rustPlatform.buildRustPackage {
  pname = "dotmirror";
  version = "0.1.0";
  # The crate borrows dotshell's dot font (rs/src/art.rs) for its status line.
  src = pkgs.lib.fileset.toSource {
    root = ./.;
    fileset = pkgs.lib.fileset.unions [
      ./mirror
      ./rs/src/art.rs
    ];
  };
  sourceRoot = "source/mirror";
  cargoLock = {
    lockFile = ./mirror/Cargo.lock;
    allowBuiltinFetchGit = true;
  };
  nativeBuildInputs = with pkgs; [
    pkg-config
    makeWrapper
  ];
  # aws-lc-sys (under rustls) links the system AWS-LC; nixpkgs' Rust builds
  # set AWS_LC_SYS_USE_SYSTEM=1 since 26.11.
  buildInputs = [ pkgs.aws-lc ];
  doCheck = false;
  postFixup = ''
    wrapProgram $out/bin/dotmirror \
      --prefix LD_LIBRARY_PATH : ${
        pkgs.lib.makeLibraryPath [
          pkgs.wayland
          pkgs.libxkbcommon
        ]
      } \
      --prefix PATH : ${pkgs.lib.makeBinPath [ pkgs.ffmpeg pkgs.libnotify ]}
  '';
  meta.mainProgram = "dotmirror";
}
