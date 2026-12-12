#!/usr/bin/env bash
# ab.sh [SECONDS] [A B] — two dotshells against each other, live. By default
# its CPU renderer against its GPU renderer; A and B can name any two runs as
# label=command, e.g. two builds:
#   ab.sh 15 old=/nix/store/...-dotshell-0.1.0/bin/dotshell new=/nix/store/...-dotshell-0.1.0/bin/dotshell
# (a command may start with environment settings: "cpu=DOTSHELL_RENDER=cpu dotshell").
#
# Run as the session user (over ssh is fine), with the sudo password on stdin
# (for RAPL, which only root may read):
#   printf '%s\n' "$pw" | ssh laptop bash /path/to/ab.sh
# No password (empty line or closed stdin) still runs; power reads "n/a".
#
# For each run it restarts dotshell through Hyprland, then for each scene
# (bar idle, the Settings, Power, Sound, Wifi and Notif panels, bar idle again)
# lets it settle 2 s and samples SECONDS (default 15): dotshell's CPU%,
# Hyprland's CPU%, dotshell's PSS, and package power. It ends by restarting
# the default dotshell (no DOTSHELL_RENDER) and printing one table.
set -u
secs=${1:-15}
settle=2
runA=${2:-cpu=DOTSHELL_RENDER=cpu dotshell}
runB=${3:-gpu=DOTSHELL_RENDER=gpu dotshell}
la=${runA%%=*}; ca=${runA#*=}
lb=${runB%%=*}; cb=${runB#*=}

read -r pw || true
pkg=/sys/class/powercap/intel-rapl:0
rapl() { # energy in uJ, or empty
  [ -n "$pw" ] || return 0
  printf '%s\n' "$pw" | sudo -S -p '' cat "$pkg/energy_uj" 2>/dev/null
}
range=$(printf '%s\n' "$pw" | sudo -S -p '' cat "$pkg/max_energy_range_uj" 2>/dev/null)
[ -n "$range" ] || { range=0; [ -n "$pw" ] && echo "ab: could not read RAPL (wrong password?); power is n/a" >&2; pw=; }

export XDG_RUNTIME_DIR=/run/user/$(id -u)
export WAYLAND_DISPLAY=wayland-1
if [ -z "${HYPRLAND_INSTANCE_SIGNATURE:-}" ]; then
  HYPRLAND_INSTANCE_SIGNATURE=$(ls -t "$XDG_RUNTIME_DIR/hypr" | head -1)
  export HYPRLAND_INSTANCE_SIGNATURE
fi
tck=$(getconf CLK_TCK 2>/dev/null || echo 100)

# A locked session is left alone (the lock screen is dotshell-lock or hyprlock).
if pgrep -x dotshell-lock >/dev/null || pgrep -x hyprlock >/dev/null; then
  echo "ab: the session is locked; not touching the shell" >&2
  exit 1
fi

# Can the GPU renderer present here at all? (Otherwise a gpu run is the CPU.)
for c in "$ca" "$cb"; do
  # shellcheck disable=SC2086 # the command's words, settings first
  env $c --gpu-probe >&2 || echo "ab: $c: the GPU renderer will fall back to the CPU here" >&2
done

# The shell itself only: `dotshell lock` renames itself dotshell-lock, and
# `dotshell msg` lives for a moment, so -x dotshell with the oldest pid.
shell_pid() { pgrep -o -x dotshell; }
hypr_pid() { pgrep -o -x Hyprland || pgrep -o -f '(^|/)\.?Hyprland(-wrapped)?( |$)'; }
ticks() { # utime+stime of a pid (fields after the ")" of comm)
  awk '{ sub(/.*\) /, ""); print $12 + $13 }' "/proc/$1/stat" 2>/dev/null
}
pss() { awk '/^Pss:/ { print $2 }' "/proc/$1/smaps_rollup" 2>/dev/null; }

stop() {
  pkill -x dotshell
  for _ in $(seq 50); do pgrep -x dotshell >/dev/null || return 0; sleep 0.1; done
  pkill -9 -x dotshell
  sleep 0.5
}
start() { # command, e.g. "DOTSHELL_RENDER=gpu dotshell"
  stop
  hyprctl dispatch "hl.dsp.exec_cmd(\"QS_ICON_THEME=candy-icons $1\")" >/dev/null
  for _ in $(seq 100); do shell_pid >/dev/null && break; sleep 0.1; done
  sleep 3 # first frames, fonts, the bar's readers
}

out=$(mktemp)
# However it ends (^C, a dropped ssh), the default dotshell comes back.
started=
trap 'rm -f "$out"; [ -n "$started" ] && start dotshell; [ -n "${inhibit:-}" ] && kill "$inhibit" 2>/dev/null' EXIT
trap 'exit 130' INT TERM HUP

sample() { # backend scene
  local p h t0 s0 h0 e0 t1 s1 h1 e1 rss gpu
  p=$(shell_pid); h=$(hypr_pid)
  if [ -z "$p" ]; then echo "$1 $2 dead - - - - -" >>"$out"; return; fi
  sleep "$settle"
  e0=$(rapl); t0=$(date +%s.%N); s0=$(ticks "$p"); h0=$(ticks "$h")
  sleep "$secs"
  e1=$(rapl); t1=$(date +%s.%N); s1=$(ticks "$p"); h1=$(ticks "$h")
  rss=$(pss "$p")
  # Did the GPU renderer really come up (or fall back to the CPU)?
  if grep -q 'libvulkan_\|libvulkan\.so' "/proc/$p/maps" 2>/dev/null; then gpu=vk
  elif grep -q 'libEGL_mesa' "/proc/$p/maps" 2>/dev/null; then gpu=gl
  else gpu=cpu; fi
  awk -v b="$1" -v sc="$2" -v t0="$t0" -v t1="$t1" -v s0="${s0:-0}" -v s1="${s1:-0}" \
      -v h0="${h0:-0}" -v h1="${h1:-0}" -v e0="${e0:-}" -v e1="${e1:-}" -v r="$range" \
      -v k="${rss:-0}" -v tck="$tck" -v g="$gpu" 'BEGIN {
    dt = t1 - t0
    w = "n/a"
    if (e0 != "" && e1 != "") { d = e1 - e0; if (d < 0) d += r; w = sprintf("%.2f", d / 1e6 / dt) }
    printf "%s %s %.1f %.1f %.1f %s %s\n", b, sc, 100 * (s1 - s0) / tck / dt, 100 * (h1 - h0) / tck / dt, k / 1024, w, g
  }' >>"$out"
}

scene() { # backend scene [panel]
  if [ -n "${3:-}" ]; then dotshell msg panel open "$3" >/dev/null; fi
  sample "$1" "$2"
  if [ -n "${3:-}" ]; then dotshell msg panel close >/dev/null; sleep 0.5; fi
  printf '  %-4s %-9s done\n' "$1" "$2" >&2
}

inhibit=
if command -v systemd-inhibit >/dev/null; then
  systemd-inhibit --what=idle:sleep --who=dotshell-ab --why=measuring sleep infinity &
  inhibit=$!
fi

for run in "$runA" "$runB"; do
  b=${run%%=*}
  echo "== $b: ${run#*=}" >&2
  started=1
  start "${run#*=}"
  scene "$b" bar-idle
  for p in Settings Power Sound Wifi Notif; do scene "$b" "$p" "$p"; done
  scene "$b" bar-idle2
done

[ -n "$inhibit" ] && kill "$inhibit" 2>/dev/null
inhibit=
# Back to the default dotshell.
start dotshell
started=
pw=

awk -v A="$la" -v B="$lb" '
  { k = $2; cpu[$1, k] = $3; hy[$1, k] = $4; mem[$1, k] = $5; w[$1, k] = $6; g[$1, k] = $7
    if (!(k in seen)) { seen[k] = 1; order[n++] = k } }
  END {
    printf "%-10s | %18s | %18s | %18s | %18s | %s\n", "scene", "dotshell CPU% a/b", "Hyprland CPU% a/b", "PSS MiB a/b", "package W a/b", "gpu a/b"
    printf "%s\n", "-----------+--------------------+--------------------+--------------------+--------------------+----"
    for (i = 0; i < n; i++) {
      k = order[i]
      printf "%-10s | %8s %9s | %8s %9s | %8s %9s | %8s %9s | %s/%s\n", k, cpu[A, k], cpu[B, k], hy[A, k], hy[B, k], mem[A, k], mem[B, k], w[A, k], w[B, k], g[A, k], g[B, k]
    }
  }' "$out"
echo "(a = $la: $ca; b = $lb: $cb)"
echo "(${secs}s per scene after ${settle}s settle; CPU% of one core; PSS at the end of each scene; gpu = what each run really used)"
