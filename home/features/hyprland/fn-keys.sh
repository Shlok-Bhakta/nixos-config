#!/usr/bin/env bash
set -euo pipefail

# A word under the bar; a notification only when dotshell is not there.
notify() {
  dotshell msg say "$1" 2>/dev/null || notify-send --app-name="ThinkPad" --expire-time=2000 --transient "$1"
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

# Only under super caffeinate: otherwise the laptop is going to sleep anyway.
lid_shut() {
  grep -qx super "${XDG_RUNTIME_DIR:-/run/user/$UID}/dotshell-awake" 2>/dev/null || exit 0
  # Let the lock screen come up first; it needs the screen on for that.
  sleep 2
  grep -q closed /proc/acpi/button/lid/*/state || exit 0
  hyprctl dispatch 'hl.dsp.dpms({ action = "off" })' >/dev/null
}

case "${1:-}" in
  wifi) wifi ;;
  bluetooth) bluetooth ;;
  kbd-backlight) kbd_backlight ;;
  lid-shut) lid_shut ;;
  *)
    echo "usage: fn-keys.sh {wifi|bluetooth|kbd-backlight|lid-shut}" >&2
    exit 1
    ;;
esac
