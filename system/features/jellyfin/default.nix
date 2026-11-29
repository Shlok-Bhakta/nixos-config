# Jellyfin media server. Web UI on port 8096, open on the LAN and the tailnet.
# Moved here from kiwi's linuxserver container on 2026-11-28, library and all.
{ pkgs, unstable, ... }:

{
  services.jellyfin = {
    enable = true;
    openFirewall = true;
    # The library database came from Jellyfin 12.4 on kiwi. An older server
    # can't open it, so this tracks unstable instead of the release channel.
    package = unstable.jellyfin;
    # Laid out like the container's /config (settings at the root, then data/,
    # cache/, log/) so kiwi's folder could be copied over as it was.
    configDir = "/var/lib/jellyfin";
    dataDir = "/var/lib/jellyfin/data";
    cacheDir = "/var/lib/jellyfin/cache";
    logDir = "/var/lib/jellyfin/log";
  };

  users.users.jellyfin.extraGroups = [
    "video"
    "render"
  ];

  # Quick Sync on the Intel iGPU, so the NVIDIA card stays free for games.
  # Still switched off in Jellyfin's own settings (Playback > Transcoding).
  hardware.graphics.extraPackages = [
    pkgs.intel-media-driver
    pkgs.vpl-gpu-rt
  ];

  # Media lives in /srv/media. The library remembers the container's paths
  # (/data/tvshows and so on), so the same paths exist here as bind mounts.
  systemd.tmpfiles.rules = [
    "d /srv/media 0775 shlok users -"
    "d /srv/media/shows 0775 shlok users -"
    "d /srv/media/movies 0775 shlok users -"
    "d /srv/media/anime 0775 shlok users -"
    "L+ /config - - - - /var/lib/jellyfin"
  ];
  fileSystems = {
    "/data/tvshows" = {
      device = "/srv/media/shows";
      fsType = "none";
      options = [ "bind" "nofail" ];
    };
    "/data/movies" = {
      device = "/srv/media/movies";
      fsType = "none";
      options = [ "bind" "nofail" ];
    };
    "/data/anime" = {
      device = "/srv/media/anime";
      fsType = "none";
      options = [ "bind" "nofail" ];
    };
  };
}
