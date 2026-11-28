import QtQuick
import QtQuick.Layouts
import "Icons.js" as Icons

Panel {
    id: root
    panelWidth: 400
    // Both speeds in one unit, megabytes once either is past 100 KB/s.
    readonly property bool mega: Math.max(Net.down, Net.up) >= 1e5
    function rate(bytes) {
        return mega ? (bytes / 1e6).toFixed(bytes >= 1e7 ? 0 : 1) : Math.round(bytes / 1e3).toString();
    }

    Component.onCompleted: Net.rescan()

    Section {
        title: "WI-FI"
        Toggle { on: Net.wifiOn; onToggled: Net.toggleWifi() }
    }
    Repeater {
        model: Net.wifiOn ? Net.networks : []
        ListRow {
            required property var modelData
            name: modelData.ssid
            on: modelData.active
            onClicked: Net.connect(modelData)
            DotText { visible: modelData.active; text: "ON"; dot: 2; color: Theme.green }
            Item {
                implicitWidth: 10
                implicitHeight: 10
                DotIcon { visible: modelData.secure; rows: Icons.lock; dot: 1.6; gap: 0.4; color: Theme.overlay1; glow: 0 }
            }
            DotMeter { level: modelData.signal / 100; total: 5 }
        }
    }
    DotText {
        visible: !Net.wifiOn || Net.networks.length === 0
        Layout.topMargin: 10
        Layout.bottomMargin: 6
        Layout.alignment: Qt.AlignHCenter
        text: !Net.wifiOn ? "WI-FI IS OFF" : Net.wired ? "WIRED" : "NO NETWORKS"
        dot: 2
        color: Theme.overlay1
    }
    Rectangle {
        visible: Net.vpns.length > 0
        Layout.fillWidth: true
        Layout.topMargin: 4
        implicitHeight: 1
        color: Theme.a(Theme.text, 0.08)
    }
    Section {
        visible: Net.vpns.length > 0
        title: "VPN"
        color: Net.vpnOn ? Theme.green : Theme.text
    }
    Repeater {
        model: Net.vpns
        ListRow {
            required property var modelData
            name: modelData.name
            note: modelData.kind
            on: modelData.active
            onClicked: Net.toggleVpn(modelData)
            DotText { visible: modelData.active; text: "ON"; dot: 2; color: Theme.green }
        }
    }
    Footer {
        DotText { text: "DOWN"; dot: 2; color: Theme.overlay1 }
        DotText { text: root.rate(Net.down); color: Theme.sky }
        DotText { text: "UP"; dot: 2; color: Theme.overlay1 }
        DotText { text: root.rate(Net.up); color: Theme.peach }
        Item { Layout.fillWidth: true }
        DotText { text: root.mega ? "MB/S" : "KB/S"; dot: 2; color: Theme.overlay1 }
    }
}
