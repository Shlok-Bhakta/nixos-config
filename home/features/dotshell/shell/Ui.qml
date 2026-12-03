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
    // Opened from nothing, rather than switched from another panel.
    property bool fresh: true

    readonly property var panels: ["Notif", "Wifi", "Sound", "Bt", "Clock", "Music", "Sys", "Body", "Phone"]
    // Compiled once up front, so switching panels never waits on the parser.
    readonly property var parts: {
        const out = {};
        for (const p of panels)
            out[p] = Qt.createComponent(p + "Panel.qml");
        return out;
    }

    function toggle(name, screenName, atX) {
        // Keybinds may say "clock" or "CLOCK".
        name = panels.find(p => p.toLowerCase() === String(name).toLowerCase()) || "";
        if (name === "")
            return;
        if (open === name && screen === screenName) {
            open = "";
            return;
        }
        fresh = open === "" || screen !== screenName;
        screen = screenName;
        x = atX;
        open = name;
    }
    function close() {
        open = "";
    }

    // `qs -c dotshell ipc call panel toggle <name>` for keybinds. Opens on the
    // focused monitor, under the panel's own icon (x < 0 asks the bar for it).
    IpcHandler {
        target: "panel"
        function toggle(name: string): void {
            const monitor = Hyprland.focusedMonitor;
            if (!monitor)
                return;
            root.toggle(name, monitor.name, -1);
        }
        function close(): void {
            root.close();
        }
    }
}
