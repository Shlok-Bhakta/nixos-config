{ ai-unstable, ... }:
{
  programs.opencode = {
    enable = true;

    package = ai-unstable.opencode;

    # OpenCode 2 reads cli.json (tui.json was OpenCode 1).
    cli.theme.name = "catppuccin";

    skills = ./skills;
  };
}
