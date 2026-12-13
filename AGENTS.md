# NixOS Configuration Agent Guidelines

## Build/Test Commands
- Build configuration: `nrs` do not worry about hostname all that is handled. This command should never be run. Ask the user to run it.
- Builds are pure flake builds. Only `guac` needs `--impure` (its `nrs` passes it), to read its local-only `~/.config/nixos-local/guac.nix`. Never add `--impure` for any other host.
- `nix build .#dotshell` builds the shell on its own (`.#dotshell-debug` keeps symbols for perf).


## Layout
Each desktop machine is `shared` + one profile + a few host-only features. The MSI laptop (`guac`) is the TV console: `base` + `console`, no desktop.

| Host (dir)        | Hostname       | System profiles        | Home profiles          |
|-------------------|----------------|------------------------|------------------------|
| `hosts/pc`        | ShlokPCNIX     | shared + pc            | shared + pc            |
| `hosts/guac`      | guac           | base + console (+msi)  | console                |
| `hosts/thinkpad`  | shlokthinkpad  | shared + thinkpad      | shared + thinkpad      |

- `system/profiles/base.nix`: the core every machine needs (user, network, Tailscale + SSH, audio, graphics, nix).
- `system/profiles/shared.nix`, `home/profiles/shared.nix`: everything every desktop machine gets, on top of base. Default here.
- `console.nix`: the TV console. Boots into one full-screen app under labwc (`system/features/console-session`), Steam, Jellyfin, never sleeps.
- `pc.nix`: NVIDIA, gaming, Sunshine, Blender. `laptop.nix`: what every laptop shares. `thinkpad.nix` builds on `laptop.nix`.
- Host-only features are imported straight from `hosts/<dir>/configuration.nix` / `home.nix`.
- Hyprland: one `hyprland.lua`, per-host `profile-<dir>.lua` for monitors/autostart. Check with `Hyprland --verify-config -c <file>`.

## Staying current without compiling
- `unstable.<pkg>` / `ai-unstable.<pkg>`: nixos-unstable, prebuilt by Hydra. Bump with `bump-apps`.
- `pkgs/blender-bin`: official Blender binary (CUDA/OptiX bundled). `pkgs/blender-bin/update.sh` bumps it.
- Never set `cudaSupport` globally or put CUDA toolkits in system packages; that forces source builds.

## Code Style Guidelines
- Use 2-space indentation for Nix files
- Format with `nixfmt`
- Import statements at top of files
- Use `let...in` blocks for local variables
- Follow NixOS module conventions
- Package definitions in `pkgs/` directory
- Use descriptive variable names with kebab-case for files
- Enable `allowUnfree` in system configurations
- Use `inherit` for passing inputs between modules

## Creation Guidelines
- Make sure any new files are tracked by git so the nix commands can find them.
- Make sure your configuration is called in all the right places. You must make sure that desktop and laptop configurations maintain parity whislt also offering the ability to seperate some features.
- Follow the NixOS module conventions
- Use descriptive names and make sure to use kebab-case for files
- Use home-manager as much as possible
- For configurations, use a seperate file in the native config language. For example rofi uses .rasi files so use those instead of nix specific config.