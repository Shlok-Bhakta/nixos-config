# NixOS Configuration Agent Guidelines

## Build/Test Commands

- Build configuration: `nrs` do not worry about hostname all that is handled. This command should never be run. Ask the user to run it.
- Before handing off to the user, run the build so the cache is warm for when the user needs to switch.
- Builds are pure flake builds; never add `--impure`. `guac` reads its local-only `~/.config/nixos-local/guac.nix` through the `guac-local` path input (its `nrs` runs `nix flake update guac-local` first). Other machines never fetch it.
- `nix build .#dotshell` builds the shell on its own (`.#dotshell-debug` keeps symbols for perf). CI builds dotshell and dotmirror into the binary cache on push (`.github/workflows/cache.yml`). A push that changes only dotshell's code compiles only that: its dependencies are a derivation of their own (`home/features/dotshell/rust-deps.nix`), kept between runs. For the fast local loop see `home/features/dotshell/rs/README.md`.

## Layout

Each desktop machine is `shared` + one profile + a few host-only features. The MSI laptop (`guac`) is the TV console: `base` + `console`, no desktop.

| Host (dir)       | Hostname      | System profiles       | Home profiles     |
| ---------------- | ------------- | --------------------- | ----------------- |
| `hosts/pc`       | ShlokPCNIX    | shared + pc           | shared + pc       |
| `hosts/guac`     | guac          | base + console (+msi) | console           |
| `hosts/thinkpad` | shlokthinkpad | shared + thinkpad     | shared + thinkpad |

