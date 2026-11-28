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

    function toggle(name, screenName, atX) {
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
            root.toggle(name, monitor.name, name === "Clock" ? monitor.width / monitor.scale / 2 : 100000);
        }
        function close(): void {
            root.close();
        }
    }
}
