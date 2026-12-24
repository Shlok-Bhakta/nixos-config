# dotshell-lock: lock the session with dotshell's lock screen (`dotshell lock`).
# If it hasn't taken the lock within a few seconds, or dies while holding it,
# hyprlock takes over, so the session is never left open. Hyprland keeps the
# screen locked in between (misc.allow_session_lock_restore lets hyprlock in).
runtime=${XDG_RUNTIME_DIR:-/tmp}
dotshell=${DOTSHELL_BIN:-dotshell}
marker=$runtime/dotshell-locked

# Run in a scope of our own. Started by hypridle, the lock would live in
# hypridle's cgroup, and restarting hypridle (a home-manager switch does)
# would kill it and leave Hyprland's "lock screen died" screen. If the scope
# can't be made, lock from here anyway.
if [ -z "${DOTSHELL_LOCK_SCOPED:-}" ] && command -v systemd-run >/dev/null; then
  export DOTSHELL_LOCK_SCOPED=1
  if systemd-run --user --scope --quiet --collect --unit="dotshell-lock-$$" -- "$0" "$@"; then
    exit 0
  fi
fi

# One locker at a time. The lock is held until the lock screen exits.
exec 9>"$runtime/dotshell-lock.flock"
flock -n 9 || exit 0
if pgrep -x hyprlock >/dev/null; then exit 0; fi

# What is typed at a lock screen is in its memory: if one crashes (hyprlock
# too), no picture of that goes to the disk.
ulimit -S -c 0

rm -f "$marker"
"$dotshell" lock &
pid=$!

# `dotshell lock` touches the marker once the compositor confirms the lock.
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
