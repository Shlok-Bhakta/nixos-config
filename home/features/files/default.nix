# What a file opens with. Text: Neovim. PDFs: zathura. Pictures: imv. Both
# viewers are a window and the keyboard, as mpv is, and in both E is for
# writing on what is open: a picture goes to dotshell's own table, a PDF to
# Xournal++. P prints a PDF.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  # Files opened from outside a terminal share one Neovim: the first gets a
  # terminal for it, the next ones are opened there.
  edit = pkgs.writeShellApplication {
    name = "edit";
    text = ''
      sock=''${XDG_RUNTIME_DIR:?}/nvim-files.sock
      # (+12: at its 12th line. Ghostty takes a + for one of its own words, so
      # not as that.)
      line=()
      if [[ ''${1-} =~ ^\+[0-9]+$ ]]; then
        line=(-c "''${1#+}")
        shift
      fi
      files=()
      for f; do
        files+=("$(realpath -s -- "''${f#file://}")")
      done
      there=0
      timeout 2 nvim --server "$sock" --remote-expr 1 > /dev/null 2>&1 || there=$?
      if [ "$there" = 124 ]; then
        # (It is there but waits for an answer: beside it, then.)
        exec ghostty --title=Neovim -e nvim "''${line[@]}" "''${files[@]}"
      elif [ "$there" = 0 ]; then
        [ "''${#files[@]}" = 0 ] || nvim --server "$sock" --remote "''${files[@]}"
        [ "''${#line[@]}" = 0 ] || nvim --server "$sock" --remote-expr "execute('normal! ''${line[1]}Gzz')" > /dev/null
        hyprctl dispatch 'hl.dsp.focus({ window = "title:^Neovim$" })' > /dev/null
      else
        rm -f "$sock"
        exec ghostty --title=Neovim -e nvim --listen "$sock" "''${line[@]}" "''${files[@]}"
      fi
    '';
  };

  text = [
    "text/plain"
    "text/markdown"
    "text/csv"
    "text/css"
    "text/rust"
    "text/x-c"
    "text/x-c++"
    "text/x-c++src"
    "text/x-chdr"
    "text/x-csrc"
    "text/x-diff"
    "text/x-go"
    "text/x-java"
    "text/x-lua"
    "text/x-log"
    "text/x-makefile"
    "text/x-nix"
    "text/x-patch"
    "text/x-python"
    "text/x-python3"
    "text/x-readme"
    "text/x-tex"
    "text/javascript"
    "text/vnd.trolltech.linguist"
    "application/json"
    "application/javascript"
    "application/sql"
    "application/toml"
    "application/x-shellscript"
    "application/x-yaml"
    "application/yaml"
    "application/xml"
    "application/x-zerosize"
  ];
  pictures = [
    "image/png"
    "image/jpeg"
    "image/gif"
    "image/webp"
    "image/avif"
    "image/heif"
    "image/heic"
    "image/bmp"
    "image/tiff"
    "image/svg+xml"
    "image/x-portable-pixmap"
  ];
  papers = [
    "application/pdf"
    "application/epub+zip"
    "application/postscript"
    "image/vnd.djvu"
  ];
  open = with_: types: lib.genAttrs types (_: [ with_ ]);
in
{
  home.packages = [
    edit
    pkgs.xournalpp
  ];

  home.sessionVariables = {
    EDITOR = "nvim";
    VISUAL = "nvim";
  };

  programs.imv = {
    enable = true;
    settings = {
      options = {
        # (Only over the picture's own size if one asks for it.)
        scaling_mode = "shrink";
        overlay_position_bottom = true;
        title_text = "$(basename \"$imv_current_file\")";
      };
      binds = {
        e = "exec dotshell msg mark \"$(realpath \"$imv_current_file\")\"; quit";
        "<Ctrl+c>" = "exec wl-copy < \"$imv_current_file\"";
      };
    };
  };

  programs.zathura = {
    enable = true;
    options = {
      selection-clipboard = "clipboard";
      adjust-open = "best-fit";
      statusbar-home-tilde = true;
      window-title-basename = true;
      guioptions = "s";
      # (Paper is white unless Ctrl+R says otherwise.)
      recolor = false;
    };
    mappings = {
      p = "print";
      e = "exec \"xournalpp \\\"$FILE\\\"\"";
    };
  };

  xdg.desktopEntries = {
    edit = {
      name = "Neovim, for a file";
      exec = "edit %F";
      icon = "nvim";
      noDisplay = true;
      mimeType = text;
    };
    pictures = {
      name = "Pictures";
      # (The ones beside it are an arrow key away.)
      exec = "imv-dir %f";
      icon = "imv";
      noDisplay = true;
      mimeType = pictures;
    };
  };

  xdg.mimeApps.defaultApplications =
    open "edit.desktop" text
    // open "pictures.desktop" pictures
    // open "org.pwmt.zathura.desktop" papers
    // {
      "inode/directory" = [ "org.gnome.Nautilus.desktop" ];
    };
}
