{ pkgs, ... }:

# Native Excalidraw (pkgs/excalidraw-desktop): drawings are .excalidraw files
# in ~/Drawings, autosaved, and `excalidraw` is the CLI (`excalidraw FILE`,
# `cmd | excalidraw -`). The package ships the desktop entry, icon and the
# MIME types; Home Manager owns mimeapps.list, so the defaults live here.
let
  excalidraw = pkgs.callPackage ../../../pkgs/excalidraw-desktop { };
  desktopFile = "dev.shlok.excalidraw.desktop";
in
{
  home.packages = [ excalidraw ];

  xdg.mimeApps.defaultApplications = {
    "application/vnd.excalidraw+json" = [ desktopFile ];
    "application/vnd.excalidrawlib+json" = [ desktopFile ];
  };
}
