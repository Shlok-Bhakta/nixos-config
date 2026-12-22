#!/usr/bin/env bash
set -u

# (SUPER may be let go of after the screen has locked: hyprland.lua.)
[ -e "${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/dotshell-locked" ] && exit 0

watchers() {
  # greetd launches Hyprland directly, so graphical-session.target never
  # becomes active. Import compositor env into systemd, then start the
  # wl-paste watchers that actually fill cliphist.
  if [ -n "${WAYLAND_DISPLAY:-}" ]; then
    systemctl --user import-environment \
      WAYLAND_DISPLAY DISPLAY XDG_CURRENT_DESKTOP XDG_SESSION_TYPE \
      HYPRLAND_INSTANCE_SIGNATURE >/dev/null 2>&1 || true
  fi
  systemctl --user start cliphist.service cliphist-images.service >/dev/null 2>&1 || true
}

# dotshell's launcher has the clipboard list (with picture previews). It is
# asked first: the watchers are up already but for the first time. rofi below
# is only the fallback for when the shell is not running.
if dotshell msg launcher mode clip >/dev/null 2>&1; then
  watchers
  exit 0
fi
watchers

# Read the history once. (Piping it into `grep -q` used to kill cliphist
# with SIGPIPE on big histories; with pipefail that looked like "empty".)
history="$(cliphist list 2>/dev/null || true)"
if [ -z "$history" ]; then
  notify-send --app-name="Clipboard" "Clipboard history is empty" "Copy something, then Super+V again."
  exit 0
fi

# -sync waits for input before drawing (rofi 2 dmenu can flash empty).
# One-column, no icons — the drun theme is a 2-column icon grid.
selection="$(
  printf '%s\n' "$history" | rofi -dmenu -i -sync -p Clipboard \
    -no-show-icons \
    -theme-str 'listview { columns: 1; }' \
    -theme-str 'element { children: [element-text]; }'
)" || exit 0

[ -n "${selection:-}" ] || exit 0
printf '%s' "$selection" | cliphist decode | wl-copy
