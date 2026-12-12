# dotshell: dot-matrix bar, dropdowns, notifications, launcher and the lock
# screen, as one native Rust program (./rs). Takes the place of waybar,
# swaync, rofi and hyprlock's looks. Hyprland starts `dotshell`; keybinds talk
# to it with `dotshell msg ...`; `dotshell-lock` runs `dotshell lock`.
{ pkgs, ... }:
let
  dotshell = pkgs.rustPlatform.buildRustPackage {
    pname = "dotshell";
    version = "0.1.0";
    src = ./rs;
    cargoLock.lockFile = ./rs/Cargo.lock;
    # The unit tests draw offscreen and want the shell's fonts; the build
    # sandbox has none.
    doCheck = false;
    # The GPU renderer (wgpu) and the system libwayland-client are dlopened at
    # run time, so nothing links them; the binary's RUNPATH says where they
    # are. vulkan-loader reads the Mesa ICDs (anv, radv) from
    # /run/opengl-driver/share/vulkan/icd.d; addDriverRunpath adds
    # /run/opengl-driver/lib for the GL fallback's EGL vendor libraries.
    # RUNPATH rather than a wrapper's LD_LIBRARY_PATH, which every app the
    # launcher starts would inherit. postFixup runs after the rpath shrink.
    # DOTSHELL_RENDER=cpu (or no usable GPU) draws on the CPU as before.
    nativeBuildInputs = [ pkgs.addDriverRunpath ];
    postFixup = ''
      patchelf --add-rpath ${
        pkgs.lib.makeLibraryPath [
          pkgs.vulkan-loader
          pkgs.wayland
          pkgs.libGL
        ]
      } $out/bin/dotshell
      addDriverRunpath $out/bin/dotshell
    '';
    meta.mainProgram = "dotshell";
  };

  # The iPhone's screen in a window (./mirror): separate so the shell never
  # carries tokio or the device stack. winit loads Wayland and xkbcommon at
  # run time; ffmpeg decodes the stream.
  dotmirror = pkgs.rustPlatform.buildRustPackage {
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
      cmake # aws-lc-sys, under rustls
      perl
      makeWrapper
    ];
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
  };

  # hyprlock stays as the fallback if the lock screen can't start or dies.
  lock = pkgs.writeShellApplication {
    name = "dotshell-lock";
    runtimeInputs = with pkgs; [
      dotshell
      hyprlock
      util-linux # flock
      procps # pgrep
      coreutils
    ];
    text = builtins.readFile ./dotshell-lock.sh;
  };
in
{
  home.packages = with pkgs; [
    dotshell
    dotmirror
    lock
    wtype # launcher emoji: types the chosen one into the window
    wl-clipboard # launcher: copies results, emoji and clips
  ];

  # iMessage in a window (dotshell messages), from the launcher too.
  xdg.desktopEntries.dotshell-messages = {
    name = "Messages";
    genericName = "iMessage";
    exec = "dotshell messages";
    terminal = false;
    categories = [
      "Network"
      "InstantMessaging"
    ];
    icon = "org.gnome.Polari";
  };
}
