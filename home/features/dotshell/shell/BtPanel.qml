import QtQuick
import QtQuick.Layouts

Panel {
    Section {
        title: "BLUETOOTH"
        Toggle { on: Bt.on; onToggled: Bt.toggle() }
    }
    Repeater {
        model: Bt.on ? Bt.devices : []
        ListRow {
            required property var modelData
            name: modelData.name
            on: modelData.connected
            onClicked: Bt.toggleDevice(modelData)
            DotText { visible: modelData.connected; text: "ON"; dot: 2; color: Theme.green }
            DotMeter { visible: modelData.battery >= 0; level: modelData.battery; total: 5; color: Theme.green }
        }
    }
    DotText {
        visible: !Bt.on || Bt.devices.length === 0
        Layout.topMargin: 10
        Layout.bottomMargin: 6
        Layout.alignment: Qt.AlignHCenter
        text: Bt.on ? "NO DEVICES" : "BLUETOOTH IS OFF"
        dot: 2
        color: Theme.overlay1
    }
    Footer {
        visible: Bt.on
        DotText { text: Bt.connected + " CONNECTED"; dot: 2; color: Theme.overlay1 }
        Item { Layout.fillWidth: true }
        DotText {
            text: Bt.scanning ? "SCANNING" : "SCAN"
            dot: 2
            color: Bt.scanning ? Theme.mauve : Theme.subtext0
            MouseArea {
                anchors.fill: parent
                anchors.margins: -8
                cursorShape: Qt.PointingHandCursor
                onClicked: Bt.toggleScan()
            }
        }
    }
}
