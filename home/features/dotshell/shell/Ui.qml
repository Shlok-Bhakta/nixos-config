pragma Singleton
import Quickshell
import Quickshell.Hyprland
import Quickshell.Io
import QtQuick

// Which dropdown is open, and under which point of which screen's bar.
// One at a time across all monitors.
Singleton {
    id: root

    property string open: ""
    property string screen: ""
    property real x: 0

    readonly property var panels: ["Notif", "Wifi", "Sound", "Bt", "Clock", "Music", "Sys", "Body", "Phone"]

    function toggle(name, screenName, atX) {
        // Keybinds may say "clock" or "CLOCK".
        name = panels.find(p => p.toLowerCase() === String(name).toLowerCase()) || "";
        if (name === "")
            return;
        if (open === name && screen === screenName) {
            open = "";
            return;
        }
        screen = screenName;
        x = atX;
        open = name;
    }
    function close() {
        open = "";
    }

    // `qs -c dotshell ipc call panel toggle <name>` for keybinds. Opens on the
    // focused monitor: the clock in the middle, everything else at the right.
    IpcHandler {
        target: "panel"
        function toggle(name: string): void {
            const monitor = Hyprland.focusedMonitor;
            if (!monitor)
                return;
            const clock = String(name).toLowerCase() === "clock";
            root.toggle(name, monitor.name, clock ? monitor.width / monitor.scale / 2 : 100000);
        }
        function close(): void {
            root.close();
        }
    }
}
