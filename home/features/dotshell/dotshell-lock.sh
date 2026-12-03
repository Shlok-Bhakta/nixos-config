# dotshell-lock: lock the session with dotshell's lock screen (lockscreen.qml).
# If it hasn't taken the lock within a few seconds, or dies while holding it,
# hyprlock takes over, so the session is never left open. Hyprland keeps the
# screen locked in between (misc.allow_session_lock_restore lets hyprlock in).
runtime=${XDG_RUNTIME_DIR:-/tmp}
qml=${DOTSHELL_LOCK_QML:-${XDG_CONFIG_HOME:-$HOME/.config}/quickshell/dotshell/lockscreen.qml}
marker=$runtime/dotshell-locked

# One locker at a time. The lock is held until the lock screen exits.
exec 9>"$runtime/dotshell-lock.flock"
flock -n 9 || exit 0
if pgrep -x hyprlock >/dev/null; then exit 0; fi

rm -f "$marker"
qs -p "$qml" &
pid=$!

# lockscreen.qml touches the marker once the compositor confirms the lock.
for _ in $(seq 50); do
  [ -e "$marker" ] && break
  kill -0 "$pid" 2>/dev/null || break
  sleep 0.1
done

if [ -e "$marker" ] && wait "$pid"; then
  rm -f "$marker"
  exit 0
fi

rm -f "$marker"
kill "$pid" 2>/dev/null || true
exec hyprlock
