# dotshell-keep: runs dotshell, and starts it again if it crashes. Told to end
# (by a signal, or because it wants to), it stays ended; so it does if it
# can't live: three times in a row for less than ten seconds, as when the
# compositor is gone.
short=0
while :; do
  since=$SECONDS
  code=0
  "${DOTSHELL_BIN:-dotshell}" "$@" || code=$?
  case $code in
    # Its own end; INT, TERM.
    0 | 130 | 143) exit 0 ;;
  esac
  if [ $((SECONDS - since)) -lt 10 ]; then
    short=$((short + 1))
    [ "$short" -ge 3 ] && exit "$code"
  else
    short=0
  fi
  echo "dotshell ended with $code: again" >&2
  sleep 1
done
