#!/usr/bin/env bash
# battery-ab.sh [MINUTES] — how much battery does dotshell cost?
#
# Run on the laptop, unplugged, from a terminal inside the Hyprland session.
# It alternates "dotshell running" and "dotshell stopped" (A B A B), MINUTES
# each (default 5), reading the battery's power draw every 5 s. Alternating
# cancels the slow drift as the battery drains and the machine settles.
#
# While it runs: don't touch the laptop, leave brightness alone, close
# anything busy (browser tabs with video, builds). The screen stays on; the
# script holds an idle inhibitor so hypridle doesn't dim or lock mid-test.
set -euo pipefail
min=${1:-5}
bat=$(ls -d /sys/class/power_supply/BAT* | head -1)
[[ $(cat "$bat/status") == Discharging ]] || { echo "Unplug the charger first." >&2; exit 1; }

if [[ -z ${BATTERY_AB_INHIBITED:-} ]]; then
  exec env BATTERY_AB_INHIBITED=1 systemd-inhibit --what=idle:sleep --who=battery-ab \
    --why="Measuring power draw" "$0" "$@"
fi

watts() {
  if [[ -r $bat/power_now ]]; then
    awk '{printf "%.3f", $1/1e6}' "$bat/power_now"
  else
    awk -v i="$(cat "$bat/current_now")" '{printf "%.3f", $1*i/1e12}' "$bat/voltage_now"
  fi
}
shell_pid() { pgrep -f '(^|/)(qs|quickshell|\.quickshell-wrapped) -c dotshell$' | head -1 || true; }
start_shell() {
  [[ -n $(shell_pid) ]] && return
  QS_ICON_THEME=candy-icons setsid -f qs -c dotshell >/dev/null 2>&1 </dev/null
  sleep 15   # let it start and build its panels before counting
}
stop_shell() { pkill -f '(^|/)(qs|quickshell|\.quickshell-wrapped) -c dotshell$' || true; sleep 15; }

# On exit, always leave the shell running.
trap start_shell EXIT

phase() { # label
  local label=$1 n=$((min * 12)) sum=0 sq=0 w pid c0=0 c1=0
  pid=$(shell_pid)
  [[ -n $pid ]] && c0=$(awk '{print $14+$15+$16+$17}' /proc/$pid/stat)
  for ((i = 0; i < n; i++)); do
    w=$(watts)
    sum=$(awk -v a="$sum" -v b="$w" 'BEGIN{print a+b}')
    sq=$(awk -v a="$sq" -v b="$w" 'BEGIN{print a+b*b}')
    printf '\r  %-8s %3d/%d  %6.2f W' "$label" $((i + 1)) "$n" "$w"
    sleep 5
  done
  [[ -n $pid && -d /proc/$pid ]] && c1=$(awk '{print $14+$15+$16+$17}' /proc/$pid/stat)
  awk -v s="$sum" -v q="$sq" -v n="$n" -v l="$label" -v c=$((c1 - c0)) \
      -v hz="$(getconf CLK_TCK)" -v t=$((min * 60)) 'BEGIN{
    m = s / n; sd = sqrt(q / n - m * m)
    printf "\r  %-8s mean %6.2f W  (sd %.2f, %d samples)", l, m, sd, n
    if (c > 0) printf "  shell CPU %.2f%% of a core", 100 * c / hz / t
    printf "\n"
  }' | tee -a "$out"
}

out=$(mktemp --suffix=.battery-ab)
echo "Battery A/B, $min min per phase, $(cat /sys/class/backlight/*/brightness 2>/dev/null | head -1) brightness"
start_shell; phase "with-1"
stop_shell;  phase "without-1"
start_shell; phase "with-2"
stop_shell;  phase "without-2"
start_shell

awk '{ for (i = 1; i <= NF; i++) if ($i == "mean") v[$1] = $(i + 1) }
END {
  w = (v["with-1"] + v["with-2"]) / 2; o = (v["without-1"] + v["without-2"]) / 2
  noise = (v["with-1"] - v["with-2"]); if (noise < 0) noise = -noise
  n2 = (v["without-1"] - v["without-2"]); if (n2 < 0) n2 = -n2; if (n2 > noise) noise = n2
  printf "\n  with dotshell    %.2f W\n  without          %.2f W\n  dotshell costs   %+.2f W", w, o, w - o
  printf "  (phases of the same kind differ by up to %.2f W; a cost smaller than that is noise)\n", noise
}' "$out"
