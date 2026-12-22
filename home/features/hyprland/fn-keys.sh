#!/usr/bin/env bash
set -euo pipefail

notify() {
  notify-send --app-name="ThinkPad" --expire-time=2000 "$@"
}

wifi() {
  if [ "$(nmcli radio wifi)" = "enabled" ]; then
    nmcli radio wifi off
    notify "Wi-Fi off"
  else
    nmcli radio wifi on
    notify "Wi-Fi on"
  fi
}

bluetooth() {
  if rfkill list bluetooth | grep -q "Soft blocked: yes"; then
    rfkill unblock bluetooth
    bluetoothctl power on >/dev/null || true
    notify "Bluetooth on"
  else
    rfkill block bluetooth
    notify "Bluetooth off"
  fi
}

kbd_backlight() {
  local sysfs="" cand
  for cand in /sys/class/leds/*kbd_backlight; do
    if [ -e "$cand/brightness" ]; then
      sysfs="$cand"
      break
    fi
  done
  if [ -z "$sysfs" ]; then
    notify "No keyboard backlight"
    exit 0
  fi

  local cur max next
  cur="$(cat "$sysfs/brightness")"
  max="$(cat "$sysfs/max_brightness")"
  next="$(((cur + 1) % (max + 1)))"
  # Through UPower when it has the light: UPower announces the change, so
  # dotshell's OSD shows it. A direct sysfs write (brightnessctl) is silent.
  busctl --system call org.freedesktop.UPower /org/freedesktop/UPower/KbdBacklight \
    org.freedesktop.UPower.KbdBacklight SetBrightness i "$next" >/dev/null 2>&1 ||
    brightnessctl --device="$(basename "$sysfs")" set "$next" >/dev/null
}

case "${1:-}" in
  wifi) wifi ;;
  bluetooth) bluetooth ;;
  kbd-backlight) kbd_backlight ;;
  *)
    echo "usage: fn-keys.sh {wifi|bluetooth|kbd-backlight}" >&2
    exit 1
    ;;
esac
