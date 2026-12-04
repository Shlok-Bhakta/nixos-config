#!/usr/bin/env bash
# rapl-ab.sh MINUTES — processor power with dotshell, with nothing, with dotbar.
# Run as root (sudo) from anywhere; the shells are started as the session user.
# Reads Intel RAPL (package = cores + graphics + uncore), so it works plugged in.
set -u
min=${1:-4}
user=${SUDO_USER:-shlok}
uid=$(id -u "$user")
run=/run/user/$uid
sig=$(ls -t "$run/hypr" | head -1)
wl=$(cd "$run" && ls wayland-? | head -1)
as_user() {
  runuser -u "$user" -- env XDG_RUNTIME_DIR="$run" WAYLAND_DISPLAY="$wl" HYPRLAND_INSTANCE_SIGNATURE="$sig" \
    DBUS_SESSION_BUS_ADDRESS="unix:path=$run/bus" PATH="/etc/profiles/per-user/$user/bin:/run/current-system/sw/bin" "$@"
}
qs_pat='(^|/)(qs|quickshell|\.quickshell-wrapped) -c dotshell$'
stop() { pkill -f "$qs_pat"; pkill -x dotbar; sleep 10; }
# Started through Hyprland, so they get the session's full environment.
launch() { as_user hyprctl dispatch "hl.dsp.exec_cmd(\"$1\")" >/dev/null; }
shell() { stop; launch "QS_ICON_THEME=candy-icons qs -c dotshell"; sleep 20; }
bar() { stop; launch "/tmp/dotbar"; sleep 10; }
none() { stop; }

pkg=/sys/class/powercap/intel-rapl:0
range=$(cat $pkg/max_energy_range_uj)
phase() { # label
  local e0 e1 t0 t1
  e0=$(cat $pkg/energy_uj); t0=$(date +%s.%N)
  sleep $((min * 60))
  e1=$(cat $pkg/energy_uj); t1=$(date +%s.%N)
  awk -v a="$e0" -v b="$e1" -v r="$range" -v t0="$t0" -v t1="$t1" -v l="$1" 'BEGIN{
    d = b - a; if (d < 0) d += r
    printf "  %-10s %.3f W\n", l, d / 1e6 / (t1 - t0) }' | tee -a /tmp/rapl-ab.out
}

: > /tmp/rapl-ab.out
echo "RAPL package power, $min min per phase"
systemd-inhibit --what=idle:sleep --who=rapl-ab --why=measuring sleep infinity & inhibit=$!
for round in 1 2; do
  shell; phase "dotshell"
  none;  phase "nothing"
  bar;   phase "dotbar"
done
kill $inhibit
stop; shell
awk '{s[$1] += $2; n[$1]++} END {
  for (k in s) printf "  mean %-10s %.3f W\n", k, s[k] / n[k]
  printf "  dotshell costs %+.3f W, dotbar %+.3f W\n", s["dotshell"]/n["dotshell"] - s["nothing"]/n["nothing"], s["dotbar"]/n["dotbar"] - s["nothing"]/n["nothing"]
}' /tmp/rapl-ab.out
