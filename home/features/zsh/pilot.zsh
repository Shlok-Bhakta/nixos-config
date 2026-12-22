# Pilot Lights (dotshell, src/pilot.rs): tells the bar when a command starts
# and how it ended, so that a long one shows on its workspace's number.
# It says this shell's process id, never what the command is, and says it
# straight to dotshell's socket: no process is started, and nothing happens
# if dotshell is not there. Commands you sit in front of are left out.
#
# A program that waits for you (peach) says so with `dotshell msg job waiting`,
# which finds the shell in $DOTSHELL_JOB.
zmodload zsh/net/socket zsh/zselect 2>/dev/null && () {
  autoload -Uz add-zsh-hook
  export DOTSHELL_JOB=$$
  typeset -gi _pilot_on=0 _pilot_ahead=0

  _pilot_say() {
    local REPLY sock=$XDG_RUNTIME_DIR/dotshell-$WAYLAND_DISPLAY.sock
    # (A tmux server may be older than the session.)
    [[ -S $sock ]] || sock=($XDG_RUNTIME_DIR/dotshell-wayland-*.sock(N=[1]))
    [[ -S $sock ]] && zsocket $sock 2>/dev/null || return 1
    print -u $REPLY -r -- job "$@" 2>/dev/null
    exec {REPLY}>&-
  }

  # What the line runs: `long` gets lights, `quiet` only ever waits for an
  # answer, `none` is something you sit in front of.
  _pilot_kind() {
    emulate -L zsh -o extended_glob
    local -a words cmd
    local w
    typeset -g REPLY=long
    words=(${(z)1} ';')
    for w in $words; do
      if [[ $w != (\||\|\||\|\&|\&\&|\;|\&|\&\||\&\!|$'\n') ]]; then
        cmd+=($w)
        continue
      fi
      # Past what only runs another command.
      while (( $#cmd )); do
        case $cmd[1] in
          [[:IDENT:]]##=*|command|builtin|noglob|nocorrect|exec|time|env|nohup|setsid|\!|\{|\() shift cmd ;;
          sudo|doas|nice|ionice)
            shift cmd
            while [[ $cmd[1] == -* ]]; do
              [[ $cmd[1] == -[ugnc] ]] && shift cmd
              (( $#cmd )) && shift cmd
            done ;;
          *) break ;;
        esac
      done
      case ${cmd[1]:t} in
        vi|vim|nvim|view|nano|hx|helix|emacs|emacsclient|micro|sudoedit|visudo|vimdiff) REPLY=none ;;
        less|more|most|bat|batman|man|info|tldr|journalctl|delta) REPLY=none ;;
        ssh|mosh|telnet|sftp|et|tmux|screen|zellij|abduco|dtach) REPLY=none ;;
        top|htop|btop|btm|nvtop|powertop|iotop|watch|lazygit|gitui|tig|yazi|ranger|lf|nnn|ncdu|fzf|mpv|cava) REPLY=none ;;
        zsh|bash|sh|fish|nu|su|login|fg|bg|nix-shell|psql|sqlite3|gdb|bluetoothctl|wpa_cli)
          # (With something to run it is a command like any other.)
          (( ${cmd[(I)[^-]*]} > 1 || ${cmd[(I)-c|--run]} )) && [[ ${cmd[1]:t} != (fg|bg|psql|sqlite3|gdb) ]] || REPLY=none ;;
        python|python3|ipython|node|deno|bun|ghci|irb|lua|julia|R|bc)
          (( $#cmd > 1 )) || REPLY=none ;;
        nix)
          [[ $cmd[2] == repl || $cmd[2] == (develop|shell) && ${cmd[(I)-c|--command]} -eq 0 ]] && REPLY=none ;;
        git)
          [[ $cmd[2] == (log|diff|show|blame|reflog) ]] && REPLY=none ;;
        docker|podman|kubectl)
          (( ${cmd[(I)-it|-ti|-i|--interactive]} )) && REPLY=none ;;
        claude) (( ${cmd[(I)-p|--print]} )) || REPLY=quiet ;;
        codex) [[ $cmd[2] == (exec|e) ]] || REPLY=quiet ;;
        opencode|gemini|aider) REPLY=quiet ;;
      esac
      [[ $REPLY == none ]] && return
      cmd=()
    done
  }

  _pilot_preexec() {
    local REPLY
    _pilot_kind "$3"
    [[ $REPLY == none ]] && return
    local -a how
    [[ $REPLY == quiet ]] && how+=(quiet)
    (( _pilot_ahead )) && how+=(ahead)
    [[ -n $TMUX ]] && how+=(tmux)
    _pilot_say start $$ $how && _pilot_on=1
  }

  _pilot_precmd() {
    local code=$? all="$pipestatus" c
    if (( _pilot_on )); then
      _pilot_on=0
      # Any part of a pipeline that failed: `nh os switch | lolcat` ends with
      # what lolcat says. (141: its reader had enough.)
      if (( ! code )); then
        for c in ${=all}; do
          (( c && c != 141 )) && code=$c
        done
      fi
      _pilot_say end $$ $code
    fi
    # A whole line is there already: Enter was pressed while the last command
    # ran, maybe in a window that no longer has the focus.
    zselect -t 0 -r 0 2>/dev/null
    _pilot_ahead=$(( $? == 0 ))
  }

  add-zsh-hook preexec _pilot_preexec
  # (First, for the command's own exit code.)
  precmd_functions=(_pilot_precmd $precmd_functions)
}
