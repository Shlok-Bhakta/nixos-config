pragma Singleton
import Quickshell
import Quickshell.Io
import QtQuick

// Clock, backlight, battery and the keep-awake switch.
Singleton {
    id: root

    readonly property date now: clock.date
    readonly property string time: Qt.formatDateTime(now, Theme.clock24 ? "HH:mm" : "hh:mm AP").slice(0, 5)

    // -1 when the machine has none.
    property real brightness: Theme.demo ? 0.7 : -1
    property real battery: Theme.demo ? 0.81 : -1
    property bool charging: false

    // Keep-awake: holds an idle inhibitor, which hypridle honours.
    property bool awake: false

    function setBrightness(v) {
        v = Math.max(0.01, Math.min(1, v));
        brightness = v;
        Quickshell.execDetached(["brightnessctl", "--class", "backlight", "set", Math.round(v * 100) + "%"]);
    }

    SystemClock {
        id: clock
        precision: SystemClock.Minutes
    }

    Process {
        running: root.awake
        command: ["systemd-inhibit", "--what=idle", "--who=dotshell", "--why=Keep awake", "--mode=block", "sleep", "infinity"]
    }

    // One long-lived poller: "<backlight %>|<battery %>|<battery status>" per second.
    Process {
        running: !Theme.demo
        command: ["sh", "-c", "while :; do "
            + "bri=$(brightnessctl --class backlight -m 2>/dev/null | head -n1 | cut -d, -f4 | tr -d %); "
            + "cap=; st=; for b in /sys/class/power_supply/BAT*; do [ -r \"$b/capacity\" ] && { cap=$(cat \"$b/capacity\"); st=$(cat \"$b/status\"); break; }; done; "
            + "echo \"$bri|$cap|$st\"; sleep 1; done"]
        stdout: SplitParser {
            onRead: line => {
                const f = line.split("|");
                root.brightness = f[0] === "" ? -1 : Number(f[0]) / 100;
                root.battery = f[1] === "" ? -1 : Number(f[1]) / 100;
                root.charging = f[2] === "Charging" || f[2] === "Full";
            }
        }
    }
}
