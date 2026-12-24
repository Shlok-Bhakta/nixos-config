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
# asked first: the watchers are up already but for the first time.
dotshell msg launcher mode clip >/dev/null 2>&1 || true
watchers
