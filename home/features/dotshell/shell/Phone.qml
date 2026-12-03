pragma Singleton
import Quickshell
import Quickshell.Hyprland
import Quickshell.Io
import QtQuick

// The iPhone, by way of Tether (github.com/zackb/tether). Its daemon keeps
// the Bluetooth and Wi-Fi links and speaks newline-delimited JSON on a local
// socket; this listens there. Nothing shows until that socket answers.
Singleton {
    id: root

    readonly property string path: (Quickshell.env("XDG_RUNTIME_DIR") || "/run/user/1000") + "/tether/tetherd.sock"

    // The daemon is there; the phone is within reach of it.
    property bool present: false
    property bool near: false
    property bool wifi: false
    // 0..1, or -1 while the phone has not said.
    property real battery: -1
    // 0..5 bars, and who provides them.
    property int signal: 0
    property string carrier: ""
    // What the daemon says about the link, written for display.
    property string reason: ""

    // [{ path, name, number, ringing, outgoing, connected }]
    property var calls: []
    // The call on show and acted on: one ringing in, ahead of one in progress.
    readonly property var call: calls.find(c => c.ringing) || (calls.length > 0 ? calls[0] : null)
    readonly property bool ringing: call !== null && !!call.ringing
    // [{ uid, app, title, body }], newest first.
    property var alerts: []
    // [{ thread, name, preview, unread }], newest first.
    property var threads: []
    readonly property int unread: threads.filter(t => t.unread).length
    // [{ filename, path }], newest first.
    property var files: []

    function send(message) {
        if (!link.connected)
            return;
        link.write(JSON.stringify(message) + "\n");
        link.flush();
    }
    function answer() {
        if (call && Theme.demo)
            _demoAct("answer");
        else if (call)
            send({ command: "bt_call_action", action: "answer", path: call.path });
    }
    function hangUp() {
        if (call && Theme.demo)
            _demoAct("hangup");
        else if (call)
            send({ command: "bt_call_action", action: "hangup", path: call.path });
    }
    // Where the call is heard: this computer's speakers and mic, or the phone.
    function hear(here) {
        if (call)
            send({ command: "bt_call_action", action: here ? "audio_here" : "audio_phone", path: call.path });
    }
    function dismiss(uid) {
        send({ command: "bt_notification_action", uid: uid, action: "negative" });
        alerts = alerts.filter(a => a.uid !== uid);
    }
    function shareClipboard() {
        send({ command: "clipboard_send" });
    }
    function openApp() {
        Quickshell.execDetached(["tether-gtk"]);
    }
    function reveal(file) {
        Quickshell.execDetached(["xdg-open", file.path.slice(0, file.path.lastIndexOf("/"))]);
    }

    function _alert(n) {
        return { uid: n.uid, app: n.app_name || "", title: n.title || n.app_name || "", body: [n.subtitle, n.body].filter(Boolean).join(" · ") };
    }
    function _take(m) {
        switch (m.command) {
        case "state_snapshot":
            wifi = (m.connected_clients || []).some(c => c.paired);
            files = (m.recent_received_files || []).slice(0, 3);
            break;
        case "client_connected":
        case "client_disconnected":
        case "pair_accepted":
            send({ command: "state_snapshot" });
            break;
        case "bt_connection_changed":
            near = !!(m.classic_connected || m.le_connected);
            battery = typeof m.battery === "number" ? m.battery / 100 : -1;
            signal = m.calls && m.calls.available ? m.calls.signal || 0 : 0;
            carrier = m.calls ? m.calls.operator || "" : "";
            reason = m.link_reason || "";
            break;
        case "bt_calls":
            calls = m.calls || [];
            break;
        case "bt_notifications":
            // Messages arrive as threads; listing them twice is noise.
            alerts = (m.notifications || []).filter(n => n.app_id !== "com.apple.MobileSMS").map(_alert).reverse().slice(0, 4);
            break;
        case "bt_notification":
        case "bt_notification_removed":
            relist.restart();
            break;
        case "bt_threads":
            threads = (m.threads || []).slice(0, 4);
            break;
        case "bt_message":
        case "bt_message_read":
            send({ command: "bt_list_threads" });
            break;
        case "file_received":
            files = [{ filename: m.filename, path: m.path }].concat(files).slice(0, 3);
            break;
        }
    }

    // A call coming in drops the panel open by itself, on the screen in use.
    onRingingChanged: {
        const monitor = Hyprland.focusedMonitor;
        if (ringing && Ui.open !== "Phone" && monitor)
            Ui.toggle("Phone", monitor.name, 100000);
    }

    // `qs -c dotshell ipc call phone answer|hangUp` for keybinds.
    IpcHandler {
        target: "phone"
        function answer(): void {
            root.answer();
        }
        function hangUp(): void {
            root.hangUp();
        }
    }

    Socket {
        id: link
        path: root.path
        connected: !Theme.demo
        parser: SplitParser {
            onRead: line => {
                // The daemon also answers a bare "OK" to some commands.
                if (line[0] !== "{")
                    return;
                try {
                    root._take(JSON.parse(line));
                } catch (e) {}
            }
        }
        onConnectionStateChanged: {
            root.present = connected;
            if (!connected) {
                root.near = false;
                root.wifi = false;
                root.calls = [];
                return;
            }
            // Subscribing answers with the snapshot and the link state.
            for (const command of ["subscribe", "bt_list_calls", "bt_list_notifications", "bt_list_threads"])
                root.send({ command: command });
        }
    }
    // No daemon yet, or it went away: knock again every so often.
    Timer {
        interval: 5000
        repeat: true
        running: !Theme.demo && !link.connected
        onTriggered: link.connected = true
    }
    Timer {
        id: demoRing
        onTriggered: root.calls = [{ path: "/demo", name: "Mom", number: "+1 512 555 0142", ringing: true, outgoing: false, connected: false }]
    }
    // In demo mode, answering and hanging up act on the pretend call.
    function _demoAct(action) {
        if (action === "answer")
            calls = calls.map(c => c === call ? Object.assign({}, c, { ringing: false, connected: true }) : c);
        else if (action === "hangup")
            calls = calls.filter(c => c !== call);
    }
    Timer {
        id: relist
        interval: 300
        onTriggered: root.send({ command: "bt_list_notifications" })
    }

    Component.onCompleted: {
        if (!Theme.demo)
            return;
        present = near = wifi = true;
        battery = 0.64;
        signal = 4;
        carrier = "T-Mobile";
        // DOTSHELL_DEMO_CALL=N rings N seconds after start, for recordings.
        const ringIn = Number(Quickshell.env("DOTSHELL_DEMO_CALL") || 0);
        if (ringIn > 0)
            demoRing.interval = ringIn * 1000, demoRing.start();
        alerts = [
            { uid: 1, app: "Duolingo", title: "Duolingo", body: "Your streak is waiting. Five minutes is all it takes." },
            { uid: 2, app: "Chase", title: "Chase", body: "You made a $12.48 purchase at H-E-B." },
            { uid: 3, app: "Calendar", title: "Dentist", body: "Tomorrow at 9:30 AM" }
        ];
        threads = [
            { thread: "a", name: "Mom", preview: "Call me when you land", unread: true },
            { thread: "b", name: "Arjun", preview: "bro the build finally passed", unread: true },
            { thread: "c", name: "+1 844 555 0110", preview: "Your code is 481 220", unread: false }
        ];
        files = [{ filename: "IMG_4471.HEIC", path: "/home/shlok/Downloads/IMG_4471.HEIC" }];
    }
}
