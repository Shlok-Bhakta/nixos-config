#!/usr/bin/env bash
# build.sh REV [debug] — builds dotshell at REV (a branch, tag or commit of
# this repo's origin) with the system's own nixpkgs pin, in a scratch clone,
# and prints the store path. "debug" keeps symbols (for perf).
#   ssh laptop bash -s gpu-opt < tools/build.sh
set -eu
rev=${1:?rev}
dbg=false
[ "${2:-}" = debug ] && dbg=true
url=$(git -C ~/nixos-config remote get-url origin 2>/dev/null || echo https://github.com/Shlok-Bhakta/nixos-config.git)
d=${TMPDIR:-/tmp}/dotshell-build
[ -d "$d/.git" ] || git clone -q --filter=blob:none "$url" "$d"
git -C "$d" fetch -q origin "$rev"
git -C "$d" checkout -q --detach FETCH_HEAD
cd "$d"
nix build --no-link --print-out-paths --impure --expr "
  let f = builtins.getFlake \"git+file://$d?rev=$(git rev-parse HEAD)\";
  in f.inputs.nixpkgs.legacyPackages.x86_64-linux.callPackage $d/home/features/dotshell/package.nix { debug = $dbg; }"
