import Quickshell
import Quickshell.Wayland
import Quickshell.Hyprland
import Quickshell.Services.Notifications
import QtQuick
import QtQuick.Layouts

// New notifications drop in under the top-right corner of the focused monitor
// for a few seconds. Critical ones stay until clicked.
PanelWindow {
    id: root

    screen: Quickshell.screens.find(s => s.name === Hyprland.focusedMonitor?.name) ?? Quickshell.screens[0]
    anchors {
        top: true
        right: true
    }
    margins {
        top: 6
        right: 8
    }
    exclusionMode: ExclusionMode.Normal
    exclusiveZone: 0
    WlrLayershell.layer: WlrLayer.Overlay
    WlrLayershell.namespace: "dotshell-toasts"
    visible: Notifs.toasts.length > 0 && Ui.open === ""
    color: "transparent"
    implicitWidth: 400
    implicitHeight: Math.max(1, column.implicitHeight)

    ColumnLayout {
        id: column
        width: parent.width
        spacing: 8
        Repeater {
            model: Notifs.toasts
            Rectangle {
                id: toast
                required property var modelData
                Layout.fillWidth: true
                implicitHeight: card.implicitHeight
                radius: 10
                color: Theme.a(Theme.base, 0.9)
                border.width: 1
                border.color: Theme.a(Theme.text, 0.14)
                NotifCard {
                    id: card
                    width: parent.width
                    notif: toast.modelData
                    color: "transparent"
                }
                Timer {
                    interval: 6000
                    running: toast.modelData.urgency !== NotificationUrgency.Critical
                    onTriggered: Notifs.dropToast(toast.modelData)
                }
            }
        }
    }
}
