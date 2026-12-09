# dotshell (Rust)

The whole desktop shell as one native process: the bar, three dropdowns
(the clock, notifications, and settings, whose pages are Wifi (with
Bluetooth), Sound, Power, Sys, Phone and Body, under quick toggles and
what's playing), notifications and
toasts, the launcher (apps, calculator, clipboard, emoji, power) and, as
`dotshell lock`, the lock screen. Ported from the Quickshell version; see
PORT.md for how it is put together.

Layer surfaces are drawn with tiny-skia into shared memory, only when what
they show changes. Facts come straight from the services: Hyprland's sockets,
D-Bus (UPower, NetworkManager, BlueZ, MPRIS, logind, systemd, fprintd, and
our own org.freedesktop.Notifications), the PulseAudio protocol, kernel
uevents, /proc and /sys. It builds as a static pure-Rust binary.

    dotshell                      run the shell (Hyprland starts it)
    dotshell msg panel toggle Sound | panel toggle Settings | launcher mode emoji | phone answer ...
    dotshell msg idle warn 5 | idle cancel   the pre-lock countdown (hypridle)
    dotshell lock                 the lock screen (dotshell-lock wraps it)
    dotshell --capture            print who captures the mic, a camera, the screen
    dotshell --shot panel:Clock out.png   draw a surface offscreen from demo data

    cargo build --profile fast --target x86_64-unknown-linux-musl

## Measured on the ThinkPad (i7-8650U), RAPL package power

`../rapl-ab.sh` alternates the setups, two rounds each.

| | plugged in (performance, GIF wallpaper, blur) | battery settings (powersave, still wallpaper) |
|---|---|---|
| no shell | 6.765 W | 1.268 W |
| Rust bar | +0.074 W | +0.007 W |
| Quickshell dotshell | +0.153 W | +0.013 W |

Memory: Rust bar 4 MB with D-Bus and audio connected; Quickshell 121 MB.

The whole Rust shell, installed and idle on the ThinkPad after opening every
surface once: 0.02% of a core, about 3 wakeups a second, 17 MB, 15 threads
(Quickshell dotshell: 0.27%, 8 wakeups a second, 121 MB).

