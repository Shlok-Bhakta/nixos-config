# The TV console: boots into one full-screen app, plays Steam games, serves
# Jellyfin, and never sleeps. Builds on base.nix; no desktop, no dev tools.
{ pkgs, unstable, ... }:

{
  imports = [
    ../features/console-session
    ../features/molcajete-update
    ../features/gaming
    ../features/jellyfin
  ];

  programs.steam.localNetworkGameTransfers.openFirewall = true;
  # Per-game HDR, scaling and frame limiting: `gamescope -- %command%`.
  programs.gamescope.enable = true;

  # It is also the media server, so it never suspends, lid closed or not.
  services.logind.settings.Login = {
    HandleLidSwitch = "ignore";
    HandleLidSwitchExternalPower = "ignore";
    HandleLidSwitchDocked = "ignore";
    IdleAction = "ignore";
  };
  systemd.sleep.settings.Sleep = {
    AllowSuspend = "no";
    AllowHibernation = "no";
    AllowHybridSleep = "no";
    AllowSuspendThenHibernate = "no";
  };

  # Lets downloaded binaries run (uv-managed Pythons, agent tools).
  programs.nix-ld.enable = true;

  # molcajete is prebuilt by its CI and published on GitHub Pages, so updating
  # it is a download instead of a four-minute compile.
  nix.settings = {
    extra-substituters = [ "https://shlok-bhakta.github.io/molcajete" ];
    extra-trusted-public-keys = [ "molcajete.cache-1:1yyQtkRb/7f3TQ2hummCEyAftpUseAOz55xvBeHbzIo=" ];
  };
  # Anything that does compile here waits for idle CPU and disk, so a game in
  # front never stutters because of a rebuild.
  nix.daemonCPUSchedPolicy = "idle";
  nix.daemonIOSchedClass = "idle";

  services.fstrim.enable = true;
  services.fwupd.enable = true;

  environment.sessionVariables.NH_FLAKE = "/home/shlok/nixos-config";

  environment.systemPackages = with pkgs; [
    home-manager
    git
    rsync
    # GitHub CLI, for opening molcajete PRs from here. Same build the desktops
    # get through home-manager.
    unstable.gh
  ];
}
