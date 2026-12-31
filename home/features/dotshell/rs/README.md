# dotshell (Rust)

The whole desktop shell as one native process: the bar, the clock's curtain
(a click on the clock turns the bar into today and hangs a curtain under it
that pulls down over the days, each from 5 AM to 5 AM: today with the two
before it, the week, and on through the months; the column at its right has
the chosen day in full, and a to-do left over from the last two days hangs
into today by a thread until it is ticked there; pulling the now line to the
right starts a timer that ends there), two
dropdowns (notifications, and settings, whose pages are Wifi (with
Bluetooth), Sound, Power, Sys, Phone and Body, under quick toggles and
what's playing), notifications and
toasts, the launcher (apps, calculator, clipboard, emoji, power), what comes
up for as long as a key is held, and, as `dotshell lock`, the lock screen. Ported from the Quickshell version; see
PORT.md for how it is put together.

Held keys (Hyprland's side of them is in ../../hyprland/hyprland.lua, which
says how each one ends):

- Super: the keyboard, with where your windows are on it (src/keybed)
- Alt+Tab, held: your windows as film; letting go takes you there (src/cut).
  The film itself is src/film.rs.

A workspace's number turns green when a long command in a terminal there has
ended, red if it failed (src/pilot.rs).

A screenshot lies in the corner for a while, to be dragged somewhere
(src/contact); its pencil opens it on a bench where it can be drawn on. A QR
code in it is framed there, with where it leads: a click opens that. With the
text tool (T) the words the pointer is pulled over are copied (src/words). A
recording (src/take) has scissors there instead: cutting, fades, how loud
each piece is, and other films beside it (src/bench/film). On the frozen
screen E goes there at once, and S has a recording hear what is played.
`?` has the keys of the page one is on; a sign says what it is once the
pointer rests on it, and so does the frozen screen once nothing has been done
for a moment (src/hints.rs). Super+/ on the launcher, a dropdown or the
clock's blind has the keys of that; again, and it is all of them.

Two parts of it are windows of their own: `dotshell messages`, the Mac's
conversations (src/messages, through BlueBubbles: src/imsg), and `dotshell
timer`, an hourglass for one length or for rounds of work and rest, which can
be a small one that floats (src/sand; what runs is the shell's, src/timer.rs).

The launcher finds what is in files too (`/`, with ripgrep), Obsidian's notes
(`note` adds a line to today's), and the browser's tabs, once Ardia was asked
for them there (src/launcher/seek.rs). Monitors are laid out by the display
key and remembered one by one (src/displays); the night light has its moon
beside the settings (src/night.rs); a stick shows in the bar until it can be
pulled out (src/sticks.rs). What is done and shows nowhere else is said under
the clock for a moment (src/tip.rs).

What the shell has to say is in the journal (`journalctl --user -t dotshell`;
dotshell-keep puts it there). A crash is told by where it was, never with
words that may be a clip's or a notification's, and leaves no core dump.

Layer surfaces are drawn only when what they show changes, by one of two
renderers: on the GPU (Vulkan, the default) or with tiny-skia into
shared memory (`DOTSHELL_RENDER=cpu`, and the automatic fallback when there is
no usable Vulkan device or swapchain). Both draw the same picture; see
src/gfx/mod.rs. Facts come straight from the services: Hyprland's sockets,
D-Bus (UPower, NetworkManager, BlueZ, MPRIS, logind, systemd, fprintd, and
our own org.freedesktop.Notifications), the PulseAudio protocol, kernel
uevents, /proc and /sys. With the GPU renderer it loads libwayland-client
and libvulkan at run time (the Nix package sets the RUNPATH); without it
(`--no-default-features`) it builds as a static pure-Rust binary.

    dotshell                      run the shell (Hyprland starts it)
    dotshell msg panel toggle Sound | panel toggle Settings | launcher mode emoji | phone answer ...
    dotshell msg idle warn 5 | idle cancel   the pre-lock countdown (hypridle)
    dotshell msg panel toggle Clock | calendar 2026-12-24   the clock's curtain where it was left, or open on a day
    dotshell msg shot             a screenshot you can pick up (src/contact); fails when it cannot, and the bind copies the whole screen with grim
    dotshell msg take             the same, but it films (src/take); again, and it ends. Runs wl-screenrec, or wf-recorder, and ffmpeg
    dotshell msg pick             the loupe: one pixel, and its colour copied; without a dotshell, hyprpicker
    dotshell msg pocket           the text that was copied, as a QR code for a phone (src/pocket.rs)
    dotshell msg mark | keep      the last screenshot: draw on it, or save it as it is
    dotshell msg displays         the map of the monitors
    dotshell msg night [on|off]   the night light; alone, the other way
    dotshell msg media toggle|next|previous|forward|back   the player used last
    dotshell msg eject            the stick that was plugged in
    dotshell msg say <words>      a note under the clock, for a moment
    dotshell messages | timer [small]   the two windows
    dotshell lock                 the lock screen (dotshell-lock wraps it)
    dotshell --capture            print who captures the mic, a camera, the screen
    dotshell --shot panel:Notif out.png   draw a surface offscreen from demo data
                                  (blind:<ruler|day|week|cal|pull>+cal: the clock's blind on a screen)
                                  (DOTSHELL_RENDER=gpu draws it with the GPU renderer;
                                  DOTSHELL_BENCH=200 times 200 animated frames)
    dotshell --gpu-probe          can the GPU renderer present on this display?
    tools/ab.sh                   live CPU-vs-GPU renderer comparison (CPU%, PSS, RAPL)

## Building it, fast

While working on it, in this folder:

    cargo check --profile fast          does it compile
    cargo build --profile fast          the program, to try it: target/fast/dotshell
    cargo test --profile fast cut::     the tests of what you are at (src/cut)
    cargo test --profile fast           all of them
    cargo build --profile fast --no-default-features --target x86_64-unknown-linux-musl   (CPU only, static)

Some of them press whatever there is, in no order, on every surface, while
things change under it (src/ape.rs). `DOTSHELL_APES=1-200` has more of that,
after a new surface or a change to what several share.

A changed line takes 7 seconds to the program and 5 to the tests; all the
tests run in 50, one module's in a few (8 cores, `-j4`). The first build takes
three to five minutes, and the tests compile the dependencies once more (they
unwind, the program aborts).

Stay with one profile and one set of flags: another RUSTFLAGS, feature or
target compiles the dependencies again. `--profile fast` is not what ships
(no LTO, many units): measure with `--release`.

CI (.github/workflows/cache.yml) builds what the hosts install and puts it in
the binary cache, on every push to dotshell or main. The dependencies are a
derivation of their own there (../rust-deps.nix), kept from run to run: they
are compiled again only when Cargo.toml, Cargo.lock or nixpkgs change. The
tests run beside it and hold nothing up.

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

