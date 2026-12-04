# dotshell (Rust)

The port of dotshell from Quickshell to one native process. Not wired into
the config yet; Hyprland still starts `qs -c dotshell`.

Done: the bar. A layer surface per monitor drawn with tiny-skia into shared
memory, only when something changes; each widget cached as a pre-blurred
image. Facts come straight from the services:

- workspaces: Hyprland's event socket
- battery: UPower, network: NetworkManager, Bluetooth: BlueZ, media: MPRIS,
  keep-awake: logind's inhibitor (all D-Bus, one thread)
- volume: the PulseAudio protocol (PipeWire serves it), events not polling
- backlight: kernel uevents, written straight to sysfs
- clock: wakes on the minute; processor glyph: /proc/stat every 2 s

Still dotshell's (Quickshell): the dropdowns, notifications and toasts, the
launcher and the lock screen. Clicking a bar icon opens the dropdown over
`qs ipc`.

    cargo build --release --target x86_64-unknown-linux-musl
    ./target/x86_64-unknown-linux-musl/release/dotshell --bench   # one render, timed

## Measured on the ThinkPad (i7-8650U), RAPL package power

`../rapl-ab.sh` alternates the setups, two rounds each.

| | plugged in (performance, GIF wallpaper, blur) | battery settings (powersave, still wallpaper) |
|---|---|---|
| no shell | 6.765 W | 1.268 W |
| Rust bar | +0.074 W | +0.007 W |
| Quickshell dotshell | +0.153 W | +0.013 W |

Memory: Rust bar 4 MB with D-Bus and audio connected; Quickshell 121 MB.
