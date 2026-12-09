{
  lib,
  pkgs,
  config,
  inputs,
  unstable,
  ...
}:
let
  skipStoreHelptags = ./skip-store-helptags.lua;

  lazyvimNvim = pkgs.writeShellApplication {
    name = "nvim";
    text = ''
      export NVIM_APPNAME=lazyvim
      exec ${lib.getExe config.programs.neovim.finalPackage} --cmd "luafile ${skipStoreHelptags}" "$@"
    '';
  };
in
{
  imports = [ inputs.lazyvim.homeManagerModules.default ];

  # LazyVim tracks current Neovim; prefer unstable over the system pin.
  programs.neovim.package = lib.mkForce unstable.neovim-unwrapped;

  programs.lazyvim = {
    enable = true;
    # Isolated from home-manager's generated ~/.config/nvim.
    appName = "lazyvim";
    configFiles = ./config;

    extras = {
      lang = {
        clangd.enable = true;
        docker.enable = true;
        go.enable = true;
        json.enable = true;
        markdown.enable = true;
        nix = {
          enable = true;
          installDependencies = true;
        };
        python = {
          enable = true;
          installDependencies = true;
        };
        rust.enable = true;
        tailwind.enable = true;
        typescript.enable = true;
        yaml.enable = true;
      };
      formatting.prettier.enable = true;
    };

    # Mason is off under Nix and the extras' installDependencies covers almost
    # nothing, so every server/formatter the enabled extras call is listed here.
    extraPackages = with pkgs; [
      # nix (the extra uses nil_ls)
      nil
      nixfmt
      statix
      # python
      pyright
      # c/c++
      clang-tools
      # go
      gopls
      gofumpt
      gotools
      golangci-lint
      # web: json, typescript, tailwind, yaml, prettier
      vscode-langservers-extracted
      vtsls
      tailwindcss-language-server
      yaml-language-server
      prettier
      # markdown
      marksman
      markdownlint-cli2
      # docker
      dockerfile-language-server
      docker-compose-language-service
      hadolint
      # lua (nvim config) and shell
      lua-language-server
      stylua
      shfmt
    ];
  };

  # programs.lazyvim only deploys configFiles' config/ and plugins/ dirs,
  # so ship the local tabcomplete_trajectory Lua module ourselves.
  xdg.configFile."lazyvim/lua/tabcomplete_trajectory".source = ./config/tabcomplete_trajectory;

  home.packages = [
    (lib.hiPrio lazyvimNvim)
    # Neovim with no assistance (see config/plugins/leetmode.lua).
    (pkgs.writeShellApplication {
      name = "leet";
      text = ''
        exec ${lib.getExe lazyvimNvim} --cmd "lua vim.g.leetmode = true" "$@"
      '';
    })
    (pkgs.writeShellApplication {
      name = "n";
      text = ''
        exec ${lib.getExe lazyvimNvim} "$@"
      '';
    })
  ];
}
