# Keeps molcajete (the TV home screen) up to date on its own.
#
# Once a minute a timer asks GitHub for the newest commit on molcajete's main
# branch. When there is a new one and CI has published its build to the
# GitHub Pages cache, the build is downloaded into
# ~/.local/state/molcajete/profile. Nothing is compiled here and the system
# is not rebuilt. console-session runs that copy, and the home screen
# restarts into it once it is in front and idle.
#
# Progress goes to ~/.local/state/molcajete/update, which the home screen
# shows as a short notice. Logs: journalctl -u molcajete-update
{ pkgs, ... }:

let
  update = pkgs.writeShellApplication {
    name = "molcajete-update";
    runtimeInputs = with pkgs; [
      coreutils
      curl
      git
      jq
      nix
    ];
    text = ''
      repo=Shlok-Bhakta/molcajete
      cache=https://shlok-bhakta.github.io/molcajete
      dir=$HOME/.local/state/molcajete
      mkdir -p "$dir"

      status() {
        printf 'state=%s\nversion=%s\nmessage=%s\n' "$1" "$2" "$3" > "$dir/update.tmp"
        mv "$dir/update.tmp" "$dir/update"
      }

      head=$(git ls-remote "https://github.com/$repo" refs/heads/main | cut -f1)
      [ -n "$head" ] || exit 0
      [ "$head" = "$(cat "$dir/version" 2>/dev/null || true)" ] && exit 0
      # A version that failed is tried again after an hour (the cause may
      # have been fixed here), sooner if a newer commit arrives.
      if [ "$head" = "$(cat "$dir/failed" 2>/dev/null || true)" ] \
        && [ -n "$(find "$dir/failed" -mmin -60 2>/dev/null)" ]; then
        exit 0
      fi

      # Work out which store path that commit builds to, once per commit.
      if [ "$(cut -d' ' -f1 "$dir/pending" 2>/dev/null || true)" = "$head" ]; then
        out=$(cut -d' ' -f2 "$dir/pending")
      else
        out=$(nix eval --raw "github:$repo/$head#packages.x86_64-linux.default.outPath")
        echo "$head $out" > "$dir/pending"
      fi

      # CI publishes the build a few minutes after the push. Until then, wait
      # rather than compile it here.
      # Nix remembers a miss for an hour; asked before CI published, it would
      # keep saying no. Ask the cache fresh every time.
      if ! nix path-info --option narinfo-cache-negative-ttl 0 --store "$cache" "$out" > /dev/null 2>&1; then
        echo "$head is not in the cache yet"
        exit 0
      fi

      message=$(curl -fsS "https://api.github.com/repos/$repo/commits/$head" | jq -r '.commit.message' | head -n1 || true)
      echo "updating to $head: $message"
      status downloading "$head" "$message"
      if nix build --no-link --option narinfo-cache-negative-ttl 0 --profile "$dir/profile" "$out" 2> "$dir/last-error"; then
        echo "$head" > "$dir/version"
        status ready "$head" "$message"
        echo "installed $head"
        # Every build stays in the store while a profile generation points
        # at it: by 2026-12-13 there were 142 (7 GB), growing ~50 MB with
        # each merge. Keep the last five; nh's weekly clean frees the rest.
        # console-app never goes back to an older generation (it falls back
        # to the copy built into the system), so this loses nothing.
        nix-env --profile "$dir/profile" --delete-generations +5 || true
      else
        echo "$head" > "$dir/failed"
        status failed "$head" "$(tail -n1 "$dir/last-error")"
        cat "$dir/last-error" >&2
        exit 1
      fi
    '';
  };
in
{
  systemd.services.molcajete-update = {
    description = "Download a newer molcajete when CI has published one";
    after = [ "network-online.target" ];
    wants = [ "network-online.target" ];
    serviceConfig = {
      Type = "oneshot";
      User = "shlok";
      ExecStart = "${update}/bin/molcajete-update";
      Nice = 19;
      IOSchedulingClass = "idle";
    };
    environment.HOME = "/home/shlok";
  };

  systemd.timers.molcajete-update = {
    wantedBy = [ "timers.target" ];
    timerConfig = {
      OnBootSec = "30s";
      OnUnitInactiveSec = "60s";
    };
  };

  environment.systemPackages = [ update ];
}
