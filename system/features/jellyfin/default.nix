# Jellyfin media server. Web UI on port 8096, open on the LAN and the tailnet.
# Transcodes on the Intel iGPU (Quick Sync) so the NVIDIA card stays free for
# games. Media lives in /srv/media/{movies,shows,anime}.
{ pkgs, ... }:

{
  services.jellyfin = {
    enable = true;
    openFirewall = true;
  };

  users.users.jellyfin.extraGroups = [
    "video"
    "render"
  ];

  hardware.graphics.extraPackages = [
    pkgs.intel-media-driver
    pkgs.vpl-gpu-rt
  ];

  systemd.tmpfiles.rules = [
    "d /srv/media 0775 shlok users -"
  ];
}
