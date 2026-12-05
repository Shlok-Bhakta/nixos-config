# Porting dotshell from Quickshell to Rust

The QML original is `/home/crabcake/Projects/hyprcustoms/artifacts/dotshell/` (and `home/features/dotshell/shell/` in git history before the switch).
Port behaviour and looks exactly: same geometry, colours, dots, timings, wording.
Read the QML file you port in full before writing it.

## Rules

- Pure Rust only. The binary is static musl: no crate that links a C library
  (no libpam, libpulse, libxkbcommon, openssl). Use rustls if you need TLS.
- No helper scripts where a native API exists: D-Bus (zbus 5, already a
  dependency) for system services, files in /proc and /sys, the PulseAudio
  protocol for sound, sockets for Hyprland. Spawning a program is acceptable
  only where there is no API (e.g. `cliphist`, `wtype`, `ssh` for Body).
- No polling where the service has change signals. Nothing may wake the
  process while idle that the QML did not.
- Keys: `Key::code` is already normalised from the keymap (`Kbd::canonical`:
  named keys and letters get their standard evdev codes, other characters
  0x10000 + char). Match it against `view::keys`; never look a code up in a
  keymap again. Text comes from `Key::ch`; pasted text through `View::paste`.
- D-Bus: use the shared connections in `src/bus.rs`, never open your own.
- Comments: short, plain, saying why (match the existing files' voice).
- Do not touch the laptop (no ssh to thinkpad), do not push, do not edit files
  outside your worktree. Do not use Gemini models or the opencode CLI.

## Build, look, compare

    cargo build -j 2 --profile fast --target x86_64-unknown-linux-musl
    DOTSHELL_FONT_DIRS=/home/crabcake/Projects/hyprcustoms/artifacts/fonts \
      ./target/x86_64-unknown-linux-musl/fast/dotshell --shot panel:Sound /tmp/x.png
    python3 /home/crabcake/Projects/hyprcustoms/artifacts/tools/compare.py \
      /home/crabcake/Projects/hyprcustoms/artifacts/refs/panel-Sound.png /tmp/x.png /tmp/cmp.png \
      1380 0 540 420 110 32

`--shot` draws one surface offscreen from `State::demo()` (no Wayland). Add
your surface's target to `src/shot.rs` and its demo data to `State::demo()` —
the same values the QML shows under `DOTSHELL_DEMO=1` (grep `Theme.demo`).
References (1920x1080, Quickshell in demo mode) are in
`/home/crabcake/Projects/hyprcustoms/artifacts/refs/`: bar, panel-<Name>,
launcher-<mode>, toasts, lock, lock-typed. Look at your comparison image with
the Read tool and iterate until it matches. Interactive behaviour (input,
animations, real services) is tested later on the laptop by the lead; make it
correct by reading the QML carefully.

## Architecture (read these files first)

- `src/view.rs` — `View` trait every surface implements, `Cx` (state, text,
  outputs), `Out` (what a view asks the App to do), `Pointer`, `Key`, easing.
- `src/app.rs` — the App: Wayland, surfaces (`Win`, `Kind`), input routing,
  key repeat, focus grab, `command()` for `dotshell msg ...`.
- `src/state.rs` — `State`: everything surfaces show. Add your fields here.
- `src/main.rs` — event loop; services report through `Msg` on a calloop
  channel and the handler writes `State`. Add a `Msg` variant per service.
- `src/panels/mod.rs` — dropdown frame (card, neck, fade/settle) and the
  `Panel` trait; `src/panels/sound.rs` is the reference port of a dropdown.
- `src/ui/` — `draw.rs` (dots with bloom), `dots.rs` (DotText/DotIcon/DotRing/
  DotGrid/DotMeter), `text.rs` (proportional text, emoji), `mod.rs` (shapes,
  images, and `Ui`: the column layout kit with Section/ListRow/Toggle/
  IconButton/Footer).
- `src/dbus.rs`, `src/audio.rs` — service threads (pattern to copy: a thread,
  facts sent back through a closure, asks received on a channel).
- `src/theme.rs`, `src/art.rs` (every Icons.js icon and the dot font).

Each service you add gets its own module (e.g. `src/net.rs`) with its own
thread and D-Bus connection, so ports do not collide in `dbus.rs`.
Registration points shared between ports (keep your edits there small):
`panels::make`, `State` fields, `State::demo`, `Msg` + its handler in
`main.rs`, `App::command`, `shot.rs` targets.

## Finishing

Build with zero errors (warnings in your files fixed), every surface you own
compared against its reference, then commit on your branch with a message
ending in `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
Report in under 150 words: what works, what differs from the QML, anything
left undone.
