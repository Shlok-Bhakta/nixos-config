# Excalidraw as a native app: Tauri 2 (WebKitGTK) around the pinned
# @excalidraw/excalidraw npm package, bundled locally with esbuild. No network:
# a CSP allows only the app's own files, and fonts ship in the bundle.
#
# Bump: edit package.json (and Cargo.toml), regenerate package-lock.json /
# Cargo.lock, then update npmDepsHash / cargoHash from the build errors.
{
  lib,
  stdenv,
  rustPlatform,
  fetchNpmDeps,
  npmHooks,
  nodejs,
  esbuild,
  cargo-tauri,
  pkg-config,
  librsvg,
  wrapGAppsHook3,
  webkitgtk_4_1,
  glib-networking,
  openssl,
  wl-clipboard,
}:

rustPlatform.buildRustPackage (finalAttrs: {
  pname = "excalidraw-desktop";
  version = "0.1.0";

  src = lib.fileset.toSource {
    root = ./.;
    fileset = lib.fileset.unions [
      ./package.json
      ./package-lock.json
      ./build.sh
      ./index.html
      ./src
      ./data
      ./src-tauri/Cargo.toml
      ./src-tauri/Cargo.lock
      ./src-tauri/build.rs
      ./src-tauri/tauri.conf.json
      ./src-tauri/capabilities
      ./src-tauri/src
    ];
  };

  cargoRoot = "src-tauri";
  buildAndTestSubdir = "src-tauri";
  cargoHash = "sha256-Nj5jDXzlTj9q2Vvvk0t/iJCGqvG08NxlUP34g2wCUnI=";

  npmDeps = fetchNpmDeps {
    name = "${finalAttrs.pname}-${finalAttrs.version}-npm-deps";
    inherit (finalAttrs) src;
    hash = "sha256-02HsmfHMQDLn5zkDC0AJha7EfEtDe98h0NoVBnZHcqI=";
  };

  nativeBuildInputs = [
    cargo-tauri.hook
    nodejs
    npmHooks.npmConfigHook
    esbuild
    librsvg
    pkg-config
    wrapGAppsHook3
  ];

  buildInputs = [
    webkitgtk_4_1
    glib-networking
    openssl
  ];

  # Clipboard images go through wl-copy / wl-paste.
  preFixup = ''
    gappsWrapperArgs+=(--suffix PATH : ${lib.makeBinPath [ wl-clipboard ]})
  '';

  installPhase = ''
    runHook preInstall
    install -Dm755 target/${stdenv.hostPlatform.rust.cargoShortTarget}/$cargoBuildType/excalidraw $out/bin/excalidraw
    install -Dm644 data/dev.shlok.excalidraw.desktop -t $out/share/applications
    install -Dm644 data/excalidraw-mime.xml $out/share/mime/packages/excalidraw.xml
    install -Dm644 data/icon.svg $out/share/icons/hicolor/scalable/apps/dev.shlok.excalidraw.svg
    for size in 32 128 256 512; do
      mkdir -p $out/share/icons/hicolor/''${size}x''${size}/apps
      rsvg-convert -w $size -h $size data/icon.svg \
        -o $out/share/icons/hicolor/''${size}x''${size}/apps/dev.shlok.excalidraw.png
    done
    runHook postInstall
  '';

  doCheck = false;

  meta = {
    description = "Excalidraw as a native desktop app with drawings in ~/Drawings";
    license = lib.licenses.mit;
    mainProgram = "excalidraw";
    platforms = lib.platforms.linux;
  };
})
