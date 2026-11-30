pragma Singleton
import Quickshell
import Quickshell.Io
import QtQuick

// Wi-Fi, wired and VPN state, read from NetworkManager through nmcli.
Singleton {
    id: root

    property bool wifiOn: true
    // [{ ssid, signal (0-100), secure, active, known }]
    property var networks: []
    // [{ name, kind, active }] for vpn and wireguard connections
    property var vpns: []
    property bool wired: false
    // Bytes per second across all real interfaces.
    property real down: 0
    property real up: 0

    readonly property var current: networks.find(n => n.active) ?? null
    readonly property bool vpnOn: vpns.some(v => v.active)
    readonly property bool online: wired || current !== null

    function toggleWifi() {
        Quickshell.execDetached(["nmcli", "radio", "wifi", wifiOn ? "off" : "on"]);
        wifiOn = !wifiOn;
        settle.restart();
    }
    function rescan() {
        Quickshell.execDetached(["nmcli", "device", "wifi", "rescan"]);
    }
    function connect(net) {
        if (net.active)
            return;
        if (net.known)
            Quickshell.execDetached(["nmcli", "connection", "up", "id", net.ssid]);
        else if (!net.secure)
            Quickshell.execDetached(["nmcli", "device", "wifi", "connect", net.ssid]);
        else
            // New secured network: nmtui asks for the password.
            Quickshell.execDetached(["ghostty", "-e", "nmtui-connect", net.ssid]);
    }
    function toggleVpn(vpn) {
        Quickshell.execDetached(["nmcli", "connection", vpn.active ? "down" : "up", "id", vpn.name]);
    }

    // The Wi-Fi panel is the only place that shows rates and the full list.
    readonly property bool watched: Ui.open === "Wifi"

    function _parse(lines) {
        const nets = {}, vpnList = [], known = {};
        let wiredUp = false;
        for (const line of lines) {
            const kind = line[0], body = line.slice(2);
            if (kind === "R") {
                root.wifiOn = body === "enabled";
            } else if (kind === "C") {
                // ACTIVE:TYPE:NAME
                const f = body.split(":"), name = f.slice(2).join(":"), active = f[0] === "yes";
                if (f[1] === "vpn" || f[1] === "wireguard")
                    vpnList.push({ name: name, kind: f[1], active: active });
                else if (f[1] === "802-11-wireless")
                    known[name] = true;
                else if (f[1] === "802-3-ethernet" && active)
                    wiredUp = true;
            } else if (kind === "W") {
                // ACTIVE:SIGNAL:SECURITY:SSID
                const f = body.split(":"), ssid = f.slice(3).join(":");
                if (ssid === "")
                    continue;
                const net = { ssid: ssid, signal: Number(f[1]), secure: f[2] !== "" && f[2] !== "--", active: f[0] === "yes", known: false };
                // One row per SSID: the active access point, else the strongest.
                const old = nets[ssid];
                if (!old || net.active || (!old.active && net.signal > old.signal))
                    nets[ssid] = net;
            }
        }
        const list = Object.values(nets);
        for (const n of list)
            n.known = known[n.ssid] === true;
        list.sort((a, b) => (b.active - a.active) || (b.signal - a.signal));
        root.networks = list.slice(0, 6);
        root.vpns = vpnList;
        root.wired = wiredUp;
    }

    // Traffic counters, summed over real interfaces.
    property var _last: null
    function _traffic(text) {
        let rx = 0, tx = 0;
        for (const line of text.split("\n").slice(2)) {
            const f = line.trim().split(/[:\s]+/);
            if (f.length < 10 || /^(lo|tailscale|docker|podman|veth|br-|virbr)/.test(f[0]))
                continue;
            rx += Number(f[1]);
            tx += Number(f[9]);
        }
        const t = Date.now();
        if (root._last) {
            const dt = (t - root._last.t) / 1000;
            if (dt > 0) {
                root.down = Math.max(0, (rx - root._last.rx) / dt);
                root.up = Math.max(0, (tx - root._last.tx) / dt);
            }
        }
        root._last = { t: t, rx: rx, tx: tx };
    }
    onWatchedChanged: {
        if (!watched)
            return;
        _last = null;
        down = 0;
        up = 0;
        dev.reload();
        refresh();
    }
    FileView {
        id: dev
        path: "/proc/net/dev"
        onLoaded: root._traffic(text())
    }
    Timer {
        interval: 2000
        running: root.watched && !Theme.demo
        repeat: true
        onTriggered: dev.reload()
    }

    // One read of everything. Asked for when NetworkManager says something
    // changed, plus a slow tick because signal strength changes silently.
    property bool _again: false
    function refresh() {
        if (Theme.demo)
            return;
        if (reader.running)
            _again = true;
        else
            reader.running = true;
    }
    property var _buffer: []
    Process {
        id: reader
        command: ["sh", "-c", "echo \"R $(nmcli -t radio wifi 2>/dev/null)\"; "
            + "nmcli -t -e no -f ACTIVE,TYPE,NAME connection show 2>/dev/null | while IFS= read -r l; do echo \"C $l\"; done; "
            + "nmcli -t -e no -f ACTIVE,SIGNAL,SECURITY,SSID device wifi list --rescan no 2>/dev/null | while IFS= read -r l; do echo \"W $l\"; done"]
        stdout: SplitParser {
            onRead: line => root._buffer.push(line)
        }
        onExited: {
            root._parse(root._buffer);
            root._buffer = [];
            if (root._again) {
                root._again = false;
                settle.restart();
            }
        }
    }
    // `nmcli monitor` prints a line per change and nothing otherwise.
    Process {
        id: monitor
        running: !Theme.demo
        command: ["nmcli", "monitor"]
        stdout: SplitParser {
            onRead: settle.restart()
        }
        // NetworkManager restarting ends the monitor.
        onExited: revive.start()
    }
    Timer {
        id: revive
        interval: 10000
        onTriggered: monitor.running = !Theme.demo
    }
    // A reconnect prints a burst of lines; read once when it goes quiet.
    Timer {
        id: settle
        interval: 500
        onTriggered: root.refresh()
    }
    Timer {
        interval: root.watched ? 5000 : 60000
        running: !Theme.demo
        repeat: true
        triggeredOnStart: true
        onTriggered: root.refresh()
    }

    Component.onCompleted: {
        if (!Theme.demo)
            return;
        networks = [
            { ssid: "Lanternhouse 5G", signal: 92, secure: true, active: true, known: true },
            { ssid: "Lanternhouse", signal: 74, secure: true, active: false, known: true },
            { ssid: "riverside-guest", signal: 55, secure: false, active: false, known: false },
            { ssid: "eduroam", signal: 31, secure: true, active: false, known: true }
        ];
        vpns = [{ name: "home", kind: "wireguard", active: true }, { name: "work", kind: "vpn", active: false }];
        down = 51.5e6;  // bytes per second
        up = 4.75e6;
    }
}
