{ ai-unstable, pkgs, ... }:

let
  # Official GitHub release, not nixpkgs (which lags upstream by many
  # versions). Bump with pkgs/t3code-bin/update.sh (part of `bump-apps`).
  t3code = pkgs.callPackage ../../../pkgs/t3code-bin { };
in
{
  imports = [ ../opencode ];

  home.packages = [
    ai-unstable.claude-code
    ai-unstable.codex
    t3code
  ];
}
