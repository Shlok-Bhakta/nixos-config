{
  lib,
  pkgs,
  inputs,
  unstable,
  ...
}:

let
  hyprlandPkg = inputs.hyprland.packages.${pkgs.stdenv.hostPlatform.system}.hyprland;
  awwwPkg = unstable.awww;

  wallpaperGif = "$HOME/.config/hypr/wallpaper.gif";
  wallpaperStatic = "$HOME/.config/hypr/wallpaper-static.png";

  onBattery = pkgs.writeShellScript "hypridle-on-battery" ''
    for supply in /sys/class/power_supply/*; do
      if [ -f "$supply/online" ] && [ "$(cat "$supply/online" 2>/dev/null)" = "1" ]; then
        exit 1
      fi
    done
    exit 0
  '';

  getAc = ''
    get_ac() {
      local online
      # A read builtin, not cat: the monitor asks every two seconds.
      for supply in /sys/class/power_supply/*; do
        if [ -f "$supply/online" ] && read -r online < "$supply/online" 2>/dev/null && [ "$online" = "1" ]; then
          echo 1
          return
        fi
      done

      # Battery is the safe default when adapters are absent or unreadable.
      echo 0
    }
  '';

  # Paints one hotplugged output. Copies whatever the other outputs show, so
  # a manual override for the session survives; otherwise uses the AC/battery
  # choice from thinkpad-power-monitor.
  wallpaper-output = pkgs.writeShellApplication {
    name = "thinkpad-wallpaper-output";
    runtimeInputs = [
      pkgs.coreutils
      pkgs.gnugrep
      pkgs.gnused
      awwwPkg
    ];
    text = ''
      output="''${1:?usage: thinkpad-wallpaper-output OUTPUT}"

      ${getAc}

      # awww-daemon picks up new outputs asynchronously.
      for _ in $(seq 1 30); do
        if awww query 2>/dev/null | grep -qF ": $output: "; then
          break
        fi
        sleep 0.5
      done

      image="$(awww query 2>/dev/null | grep -vF ": $output: " | sed -n 's/.*currently displaying: image: //p' | head -n 1 || true)"
      if [ -z "$image" ] || [ ! -f "$image" ]; then
        if [ "$(get_ac)" = "1" ]; then
          image="${wallpaperGif}"
        else
          image="${wallpaperStatic}"
        fi
      fi

      if [ -f "$image" ]; then
        awww img -o "$output" "$image"
      fi
    '';
  };

  power-monitor = pkgs.writeShellApplication {
    name = "thinkpad-power-monitor";
    runtimeInputs = [
      pkgs.brightnessctl
      pkgs.coreutils
      pkgs.systemd
      hyprlandPkg
      awwwPkg
    ];
    text = ''
      set -euo pipefail

      ${getAc}

      wait_for_hypr() {
        while true; do
          if hyprctl monitors >/dev/null 2>&1; then
            return 0
          fi
          sleep 1
        done
      }

      wait_for_awww() {
        while ! awww query >/dev/null 2>&1; do
          sleep 1
        done
      }

      apply_ac() {
        echo "Applying AC desktop settings"
        hyprctl eval 'hl.config({ decoration = { blur = { enabled = true }, shadow = { enabled = true } }, animations = { enabled = true } })'
        if [ -f "${wallpaperGif}" ]; then
          awww img "${wallpaperGif}"
        fi
        if [ "$1" = "set-brightness" ]; then
          brightnessctl --class backlight set 100%
        fi
      }

      apply_bat() {
        echo "Applying battery desktop settings"
        hyprctl eval 'hl.config({ decoration = { blur = { enabled = false }, shadow = { enabled = false } }, animations = { enabled = false } })'
        if [ -f "${wallpaperStatic}" ]; then
          awww img "${wallpaperStatic}"
        fi
        if [ "$1" = "set-brightness" ]; then
          brightnessctl --class backlight set 45%
        fi
      }

      # True when Hyprland and every awww output already match the profile.
      # Reloading the wallpaper unconditionally restarted the GIF (with a fade
      # of up to four seconds at 30 fps) or reloaded the PNG every minute.
      in_place() {
        local want image resolved opt query line key
        if [ "$1" = "1" ]; then
          want=true
          image="${wallpaperGif}"
        else
          want=false
          image="${wallpaperStatic}"
        fi
        for key in animations:enabled decoration:blur:enabled decoration:shadow:enabled; do
          opt="$(hyprctl getoption "$key" -j)" || return 1
          [[ "$opt" == *"\"bool\": $want"* ]] || return 1
        done
        [ -f "$image" ] || return 0
        resolved="$(readlink -f "$image")"
        query="$(awww query)" || return 1
        while IFS= read -r line; do
          [ -z "$line" ] || [[ "$line" == *"image: $resolved"* ]] || return 1
        done <<< "$query"
      }

      apply() {
        if [ "$(get_ac)" = "1" ]; then
          apply_ac "$1" || echo "Failed to fully apply AC desktop settings" >&2
        else
          apply_bat "$1" || echo "Failed to fully apply battery desktop settings" >&2
        fi
      }

      wait_for_hypr
      wait_for_awww
      apply set-brightness

      # Wait for power_supply uevents instead of polling. Each read of
      # AC/online is an embedded controller transaction (about two ACPI
      # interrupts), and reading it every two seconds was most of the idle
      # SCI rate. The minute timeout is a safety net and repairs a Hyprland
      # reload or awww restart.
      exec {events}< <(udevadm monitor --udev --subsystem-match=power_supply)
      prev="$(get_ac)"
      while true; do
        if read -r -t 60 _ <&"$events"; then
          # A plug sends a burst (AC, battery, USB-C ports). Let it settle.
          sleep 1
          while read -r -t 0.2 _ <&"$events"; do :; done
        elif [ "$?" -le 128 ]; then
          # Not a timeout: udevadm is gone. systemd restarts the service.
          exit 1
        fi
        current="$(get_ac)"
        if [ "$current" != "$prev" ]; then
          apply set-brightness
          prev="$current"
        elif ! in_place "$current"; then
          apply keep-brightness
        fi
      done
    '';
  };
in
{
  home.packages = [
    pkgs.brightnessctl
    wallpaper-output
  ];

  xdg.configFile."hypr/wallpaper-static.png".source = ../wallpapers/wallpaper.png;

  # Battery: lock 2m, screen off 2.5m, sleep 5m.
  # AC: lock 10m, screen off 12m, sleep 30m.
  services.hypridle.settings = {
    general = {
      after_sleep_cmd = "hyprctl dispatch 'hl.dsp.dpms({ action = \"on\" })'";
    };
    # Each lock gets five seconds' warning from dotshell (a dimmed screen and
    # a countdown; any input cancels). It skips the warning when already locked.
    listener = lib.mkForce [
      {
        timeout = 115;
        on-timeout = "${onBattery} && dotshell msg idle warn 5";
        on-resume = "dotshell msg idle cancel";
      }
      {
        timeout = 120;
        on-timeout = "${onBattery} && loginctl lock-session";
      }
      {
        timeout = 150;
        on-timeout = "${onBattery} && hyprctl dispatch 'hl.dsp.dpms({ action = \"off\" })'";
        on-resume = "hyprctl dispatch 'hl.dsp.dpms({ action = \"on\" })'";
      }
      {
        timeout = 300;
        on-timeout = "${onBattery} && systemctl suspend";
      }
      {
        timeout = 595;
        on-timeout = "dotshell msg idle warn 5";
        on-resume = "dotshell msg idle cancel";
      }
      {
        timeout = 600;
        on-timeout = "loginctl lock-session";
      }
      {
        timeout = 720;
        on-timeout = "hyprctl dispatch 'hl.dsp.dpms({ action = \"off\" })'";
        on-resume = "hyprctl dispatch 'hl.dsp.dpms({ action = \"on\" })'";
      }
      {
        timeout = 1800;
        on-timeout = "systemctl suspend";
      }
    ];
  };

  systemd.user.services.thinkpad-power-monitor = {
    Unit = {
      Description = "ThinkPad AC/battery compositor and display switching";
      After = [ "graphical-session.target" ];
      PartOf = [ "graphical-session.target" ];
    };

    Service = {
      Type = "simple";
      ExecStart = "${power-monitor}/bin/thinkpad-power-monitor";
      Restart = "always";
      RestartSec = 5;
    };

    Install = {
      WantedBy = [ "graphical-session.target" ];
    };
  };
}
