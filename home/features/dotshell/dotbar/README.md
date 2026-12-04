# dotbar

dotshell's bar as one small native process, for comparison. Not wired into
the config; Hyprland still starts `qs -c dotshell`.

A layer surface per monitor drawn into shared memory with tiny-skia, only when
what it shows changes; each widget is cached as a small pre-blurred image.
Workspaces come from Hyprland's event socket, the clock wakes on the minute,
battery changes from kernel uevents. Clicking an icon still opens dotshell's
dropdown over `qs ipc`.

    cargo build --release --target x86_64-unknown-linux-musl
    ./target/x86_64-unknown-linux-musl/release/dotbar --bench   # one render, timed

Measured in the test container (60-120 s idle, CPU as a share of one core):

| | CPU | wakeups/s | memory (PSS) |
|---|---|---|---|
| dotbar | 0.09% | 1.2 | 2 MB |
| dotshell (whole shell) | 0.27% | 7.9 | 121 MB |
| an empty Quickshell window | 0% | 0 | 95 MB |
