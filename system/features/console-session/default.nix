# The TV session: boot straight into one full-screen app, no desktop.
#
# greetd logs shlok in on boot and starts labwc, a small Wayland compositor
# with no panels or decorations. labwc starts `console-app` and restarts it if
# it exits. `console-app` is molcajete, the home screen
# (github.com/Shlok-Bhakta/molcajete). If molcajete cannot stay up, Steam Big
# Picture takes over so the TV is never left blank.
#
# Controllers do not go through the compositor: games and the console UI read
# them straight from the kernel (evdev/hidraw). The compositor only needs the
# udev rules below so a normal user can open the devices.
{ pkgs, inputs, unstable, ... }:

let
  molcajete = inputs.molcajete.packages.${pkgs.stdenv.hostPlatform.system}.default;

  # Runs the newest molcajete that works. In order of preference:
  #   1. a test build at ~/.local/bin/molcajete-dev, while that file exists
  #   2. the copy molcajete-update downloaded (~/.local/state/molcajete/profile)
  #   3. the copy built into this system
  #   4. Steam Big Picture, so the TV is never left blank
  # Three exits in a row within ten seconds of starting count as broken and
  # move down a step. A broken downloaded version is skipped until a newer
  # one arrives.
  consoleApp = pkgs.writeShellScriptBin "console-app" ''
    state=$HOME/.local/state/molcajete
    dev=$HOME/.local/bin/molcajete-dev
    skip_dev=0
    skip_version=
    fails=0
    while true; do
      if [ "$skip_dev" = 0 ] && [ -x "$dev" ]; then
        tier=dev bin=$dev version=
      elif [ -x "$state/profile/bin/molcajete" ] && [ "$(cat "$state/version" 2>/dev/null)" != "$skip_version" ]; then
        tier=downloaded bin=$state/profile/bin/molcajete version=$(cat "$state/version")
      else
        tier=built-in bin=${molcajete}/bin/molcajete version=${inputs.molcajete.rev or ""}
      fi
      echo "console-app: starting $tier molcajete $version"
      start=$(date +%s)
      # MOLCAJETE_DEBUG logs every controller move to the session log while this is new.
      MOLCAJETE_VERSION=$version MOLCAJETE_DEBUG=1 "$bin" "$@"
      if [ $(( $(date +%s) - start )) -lt 10 ]; then fails=$((fails + 1)); else fails=0; fi
      if [ "$fails" -ge 3 ]; then
        fails=0
        case $tier in
          dev) skip_dev=1 ;;
          downloaded)
            skip_version=$version
            printf '%s\n' state=failed "version=$version" 'message=It did not start, so the previous version is back' > "$state/update"
            ;;
          built-in) exec steam -gamepadui ;;
        esac
      fi
      # Straight back after a run that lasted (an update or a restart from
      # Settings): until the next copy draws, the TV shows whatever is
      # behind the home screen. Only a copy that exits within ten seconds
      # waits a moment first, so a crash loop does not spin.
      if [ "$fails" -gt 0 ]; then sleep 1; fi
    done
  '';

  # The HTML mock of the UI, full screen, to judge it on the real TV.
  # Expects the mock at ~/tv-console/ui/next.
  consoleMock = pkgs.writeShellScriptBin "console-mock" ''
    exec ${pkgs.google-chrome}/bin/google-chrome-stable --kiosk --no-first-run \
      --no-default-browser-check --ozone-platform=wayland --hide-scrollbars \
      --autoplay-policy=no-user-gesture-required --allow-file-access-from-files \
      --user-data-dir="$HOME/.local/state/console-mock" \
      "file://$HOME/tv-console/ui/next/index.html?''${1:-d=orbit}"
  '';

  # A cursor theme whose every pointer is a single see-through pixel. Nothing
  # on the TV is driven by a mouse, but the compositor still draws a pointer
  # (in the middle of the screen after a mode change, or wherever Steam's
  # controller-as-mouse moves it). Apps that later need a visible pointer
  # (the browser) can set XCURSOR_THEME for themselves.
  hiddenCursor = pkgs.runCommand "hidden-cursor-theme" { nativeBuildInputs = [ pkgs.xcursorgen pkgs.imagemagick ]; } ''
    dir=$out/share/icons/hidden/cursors
    mkdir -p $dir
    magick -size 1x1 xc:none blank.png
    echo "1 0 0 blank.png" > blank.cfg
    xcursorgen blank.cfg $dir/default
    for name in left_ptr arrow pointer hand1 hand2 text xterm ibeam wait watch progress       crosshair cross move fleur grab grabbing all-scroll not-allowed no-drop help       context-menu cell copy alias e-resize w-resize n-resize s-resize ne-resize nw-resize       se-resize sw-resize ew-resize ns-resize col-resize row-resize top_side bottom_side       left_side right_side top_left_corner top_right_corner bottom_left_corner       bottom_right_corner sb_h_double_arrow sb_v_double_arrow question_arrow X_cursor       dnd-move dnd-copy dnd-none vertical-text zoom-in zoom-out left_ptr_watch; do
      ln -s default $dir/$name
    done
    printf "[Icon Theme]
Name=hidden
" > $out/share/icons/hidden/index.theme
  '';

  consoleSession = pkgs.writeShellScriptBin "console-session" ''
    export XDG_CURRENT_DESKTOP=labwc XDG_SESSION_TYPE=wayland
    export XCURSOR_PATH=${hiddenCursor}/share/icons XCURSOR_THEME=hidden XCURSOR_SIZE=24
    # Render on the GPU the TV's HDMI port is wired to, and also drive the
    # built-in screen's GPU if the host names one (both set per host).
    if [ -e /dev/dri/console-gpu ]; then
      devices=/dev/dri/console-gpu
      [ -e /dev/dri/console-panel-gpu ] && devices=$devices:/dev/dri/console-panel-gpu
      export WLR_DRM_DEVICES=$devices
      export __NV_PRIME_RENDER_OFFLOAD=1 __GLX_VENDOR_LIBRARY_NAME=nvidia __VK_LAYER_NV_optimus=NVIDIA_only
    fi
    exec ${pkgs.labwc}/bin/labwc -C /etc/labwc > "$HOME/.local/state/console-session.log" 2>&1
  '';
in
{
  services.greetd = {
    enable = true;
    settings = {
      # Always straight into the TV session, as shlok, with no greeter: at
      # boot, and again whenever the session ends (a crash, or greetd being
      # restarted). A login prompt on a TV with no keyboard is a dead end;
      # SSH is the way in for anything else. (greetd runs initial_session
      # only once per boot, so it is not enough on its own.)
      default_session = {
        command = "${consoleSession}/bin/console-session";
        user = "shlok";
      };
    };
  };

  environment.etc."labwc/rc.xml".text = ''
    <?xml version="1.0"?>
    <labwc_config>
      <core><decoration>client</decoration><adaptiveSync>fullscreen</adaptiveSync></core>
      <theme><name></name></theme>
      <windowRules>
        <windowRule identifier="*" serverDecoration="no"/>
        <!-- Steam's own windows stay out of sight when a game starts. Big
             Picture has a different title, so it still shows when asked for. -->
        <windowRule identifier="steamwebhelper" title="Steam"><action name="Iconify"/></windowRule>
        <windowRule identifier="steamwebhelper" title="Launching..."><action name="Iconify"/></windowRule>
        <windowRule identifier="steamwebhelper" title="Special Offers"><action name="Iconify"/></windowRule>
      </windowRules>
      <keyboard>
        <default/>
        <!-- Escape hatches for a plugged-in keyboard. -->
        <keybind key="W-Return"><action name="Execute" command="foot"/></keybind>
        <keybind key="W-m"><action name="Execute" command="console-mock"/></keybind>
        <keybind key="W-s"><action name="Execute" command="steam -gamepadui"/></keybind>
        <keybind key="W-q"><action name="Close"/></keybind>
      </keyboard>
    </labwc_config>
  '';

  # The TV when it is connected, the built-in screen only when it is not.
  environment.etc."labwc/kanshi".text = ''
    profile tv {
      # 4K at 120 Hz, laid out like 1080p (scale 2) so Steam's and Chrome's
      # own windows are readable from the sofa. The TV only offers this with
      # "Input Signal Plus" on for its HDMI port; without it, 4K is 30 Hz and
      # everything feels late, so fall back to 1920x1080@119.879Hz scale 1.
      output HDMI-A-1 enable mode 3840x2160@119.880Hz scale 2
      output eDP-1 disable
    }
    profile panel {
      output eDP-1 enable
    }
  '';

  # Casting from a phone: molcajete answers the YouTube app's search for TVs
  # on the same network (DIAL), so guac shows up in the phone's cast menu.
  # SSDP's search arrives on UDP 1900; the description and the launch come
  # to molcajete's own HTTP port.
  networking.firewall.allowedUDPPorts = [ 1900 ];
  networking.firewall.allowedTCPPorts = [ 56790 ];

  environment.etc."labwc/autostart".text = ''
    ${pkgs.kanshi}/bin/kanshi -c /etc/labwc/kanshi &
    # Steam waits in the background with no window, so starting a game from
    # the home screen does not bring the whole Steam client up first.
    (sleep 2; steam -silent) &
    # Keep the one app alive, for as long as this compositor runs. Without
    # the check the loop outlives a crashed or restarted session and starts
    # a second home screen on the next one.
    (while kill -0 "$LABWC_PID" 2>/dev/null; do console-app; sleep 2; done) &
  '';

  environment.systemPackages = [
    consoleApp
    consoleMock
    consoleSession
    molcajete
    pkgs.labwc
    pkgs.foot
    pkgs.wlr-randr
    pkgs.wlrctl
    # Chrome, not Chromium: DRM video sites only play in Chrome on Linux.
    pkgs.google-chrome
    pkgs.mpv
    # Jellyfin's own TV client: controller navigation, playback through mpv.
    unstable.jellyfin-desktop
  ];

  # A session started while the TV is off never gets the TV's real modes.
  # The NVIDIA driver cannot read the EDID from a TV in standby, so the
  # port offers only its no-EDID fallback (1024x768 and below). When the TV
  # is switched on the port may stay "connected" the whole time, and
  # wlroots only re-reads modes on a disconnect and connect, so the session
  # would stay at 1024x768. While the port shows only the fallback modes,
  # this asks the kernel to read the EDID again every 15 s. Once the TV
  # answers and the session still lacks its preferred mode, it restarts the
  # session, which comes straight back (greetd logs in again) at full
  # resolution. A session that already has the TV's modes is never touched.
  systemd.services.console-display-watch = {
    description = "Restart the TV session once a TV that was off offers its real modes";
    wantedBy = [ "multi-user.target" ];
    after = [ "greetd.service" ];
    path = [
      pkgs.coreutils
      pkgs.gnugrep
      pkgs.gnused
      pkgs.gawk
      pkgs.procps
      pkgs.util-linux
      pkgs.wlr-randr
      pkgs.systemd
    ];
    serviceConfig.Restart = "always";
    script = ''
      # The driver's list when it has no EDID: 1024x768 and smaller only.
      fallback() { head -1 "$1/modes" | grep -qx 1024x768; }
      # The modes the running session shows, through its own Wayland socket.
      session_modes() {
        local pid
        pid=$(pgrep -u shlok -f /etc/labwc/autostart | tail -1)
        [ -n "$pid" ] || return 1
        env $(tr '\0' '\n' < "/proc/$pid/environ" | grep -E '^(WAYLAND_DISPLAY|XDG_RUNTIME_DIR)=') \
          runuser -u shlok -- wlr-randr 2>/dev/null
      }
      while sleep 15; do
        for port in /sys/class/drm/card*-HDMI-A-*; do
          [ "$(cat "$port/status")" = connected ] || continue
          if fallback "$port"; then
            # Read the EDID again; this fails quietly while the TV is off.
            echo detect > "$port/status"
            continue
          fi
          name=$(basename "$port" | sed 's/^card[0-9]*-//')
          preferred=$(head -1 "$port/modes")
          shown=$(session_modes) || continue
          modes=$(echo "$shown" | awk -v name="$name" '$1 == name { inside = 1; next } /^[^ ]/ { inside = 0 } inside')
          if [ -n "$modes" ] && ! echo "$modes" | grep -q " $preferred px"; then
            echo "$name now offers $preferred but the session does not; restarting the session"
            systemctl restart greetd
            sleep 60
          fi
        done
      done
    '';
  };

  # Controllers, plus /dev/uinput for the on-screen keyboard and phone pads.
  services.udev.packages = [ pkgs.game-devices-udev-rules ];
  hardware.uinput.enable = true;
  users.users.shlok.extraGroups = [ "uinput" ];
}
