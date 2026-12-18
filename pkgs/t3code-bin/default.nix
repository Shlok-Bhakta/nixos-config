# Official T3 Code release from GitHub instead of nixpkgs' source build.
#  - nixpkgs lags far behind upstream (0.1.8 when this was added, upstream
#    0.1.16), and a remote environment needs a client on a close version.
#  - Desktop app: the release AppImage in an FHS sandbox (appimageTools).
#  - `t3` CLI: the release's prebuilt CLI; it runs through nix-ld
#    (system/profiles/shared.nix).
# Bump with ./update.sh (rewrites source.json from the release checksums).
{
  lib,
  appimageTools,
  fetchurl,
  makeWrapper,
}:

let
  source = lib.importJSON ./source.json;
  inherit (source) version;
  pname = "t3code-desktop";
  release = "https://github.com/pingdotgg/t3code/releases/download/v${version}";

  src = fetchurl {
    url = "${release}/T3-Code-x86_64.AppImage";
    hash = source.appimage;
  };
  cli = fetchurl {
    url = "${release}/t3-${version}-linux-x64.tar.gz";
    hash = source.cli;
  };
  contents = appimageTools.extractType2 { inherit pname version src; };
in
appimageTools.wrapType2 {
  inherit pname version src;

  nativeBuildInputs = [ makeWrapper ];

  # Electron doesn't recognize Hyprland for automatic password-store
  # selection and falls back to basic_text, so safeStorage reports
  # encryption unavailable and T3 Code refuses to save remote
  # environments. Force libsecret.
  # Upstream: https://github.com/pingdotgg/t3code/issues/2880
  # Telemetry stays off by default, as in nixpkgs' package.
  extraInstallCommands = ''
    wrapProgram $out/bin/${pname} \
      --add-flags "--password-store=gnome-libsecret" \
      --set-default T3CODE_TELEMETRY_ENABLED false \
      --set T3CODE_DESKTOP_LAUNCHER_PATH $out/bin/${pname}

    # The launcher entry keeps nixpkgs' name. On every start the app writes
    # its own hidden link handler, ~/.local/share/applications/
    # com.t3tools.T3Code.desktop (NoDisplay=true), which would shadow an
    # entry of that name. T3CODE_DESKTOP_LAUNCHER_PATH points that handler
    # at this wrapper instead of the Electron binary inside the sandbox.
    install -Dm444 ${contents}/t3code.desktop $out/share/applications/t3code.desktop
    substituteInPlace $out/share/applications/t3code.desktop \
      --replace-fail "Exec=AppRun" "Exec=$out/bin/${pname}"
    cp -r ${contents}/usr/share/icons $out/share/

    mkdir -p $out/libexec
    tar xzf ${cli} -C $out/libexec
    ln -s $out/libexec/t3-${version}-linux-x64/t3 $out/bin/t3
  '';

  meta = {
    description = "Desktop app for coding agents (official upstream release)";
    homepage = "https://github.com/pingdotgg/t3code";
    license = lib.licenses.mit;
    mainProgram = pname;
    platforms = [ "x86_64-linux" ];
    sourceProvenance = [ lib.sourceTypes.binaryNativeCode ];
  };
}
