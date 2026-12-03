import QtQuick
import QtQuick.Layouts
import "Icons.js" as Icons

Panel {
    Section {
        icon: Icons.bt
        Toggle { on: Bt.on; onToggled: Bt.toggle() }
    }
    Repeater {
        model: Bt.on ? Bt.devices : []
        ListRow {
            required property var modelData
            name: modelData.name
            on: modelData.connected
            onClicked: Bt.toggleDevice(modelData)
            DotIcon { visible: modelData.connected; rows: Icons.check; color: Theme.green }
            DotMeter { visible: modelData.battery >= 0; level: modelData.battery; total: 5; color: Theme.green }
        }
    }
    DotText {
        visible: Bt.on && Bt.devices.length === 0
        Layout.topMargin: 10
        Layout.bottomMargin: 6
        Layout.alignment: Qt.AlignHCenter
        text: "NO DEVICES"
        color: Theme.overlay1
    }
    Footer {
        visible: Bt.on
        Item { Layout.fillWidth: true }
        // Looking for devices: the glass breathes while it looks.
        IconButton {
            rows: Icons.search
            color: Bt.scanning ? Theme.mauve : Theme.subtext0
            onPressed: Bt.toggleScan()
            SequentialAnimation on opacity {
                running: Bt.scanning
                loops: Animation.Infinite
                alwaysRunToEnd: true
                NumberAnimation { to: 0.45; duration: 600; easing.type: Easing.InOutSine }
                NumberAnimation { to: 1; duration: 600; easing.type: Easing.InOutSine }
            }
        }
    }
}
