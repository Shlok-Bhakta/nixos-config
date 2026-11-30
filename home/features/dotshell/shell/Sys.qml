pragma Singleton
import Quickshell
import Quickshell.Io
import QtQuick

// Clock and the keep-awake switch, plus the readings the bar rings show.
Singleton {
    id: root

    readonly property date now: clock.date
    readonly property string time: Qt.formatDateTime(now, Theme.clock24 ? "HH:mm" : "hh:mm AP").slice(0, 5)

    // -1 when the machine has none. Machine reads them; these stay for the bar.
    readonly property real brightness: Machine.brightness
    readonly property real battery: Machine.battery
    readonly property bool charging: Machine.charging

    // Keep-awake: holds an idle inhibitor, which hypridle honours.
    property bool awake: false

    function setBrightness(v) {
        Machine.setBrightness(v);
    }

    SystemClock {
        id: clock
        precision: SystemClock.Minutes
    }

    // The cup must never claim more than is true: if the inhibitor is not
    // running, awake goes back to false.
    Process {
        id: inhibitor
        running: root.awake
        onRunningChanged: if (!running) root.awake = false
        command: ["systemd-inhibit", "--what=idle", "--who=dotshell", "--why=Keep awake", "--mode=block", "sleep", "infinity"]
    }
}
