{ pkgs, ... }:
{
  programs.steam = {
    enable = true;
    remotePlay.openFirewall = true;
    dedicatedServer.openFirewall = true;
  };

  # Minecraft. Prism brings its own Java runtimes.
  environment.systemPackages = [ pkgs.prismlauncher ];
}
