import Quickshell
import Quickshell.Wayland
import Quickshell.Hyprland
import QtQuick
import QtQuick.Layouts

// New notifications drop in under the top-right corner of the focused monitor
// for a few seconds. Critical ones stay until clicked. Notifs owns the clocks.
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
    // A dropdown on this screen's right side would sit under the toasts. Ask
    // for exactly that, so a panel left open on a monitor that is gone, or the
    // centred clock, hides nothing.
    readonly property bool covered: Ui.open !== "" && Ui.open !== "Clock" && Ui.screen === screen?.name
    Binding {
        target: Notifs
        property: "covered"
        value: root.covered
    }
    visible: Notifs.toasts.length > 0 && !covered
    color: "transparent"
    implicitWidth: 400
    implicitHeight: Math.max(1, column.implicitHeight)

    ColumnLayout {
        id: column
        width: parent.width
        spacing: 8
        Repeater {
            // Diffed, so a toast keeps its item (and its hover) as others come and go.
            model: ScriptModel {
                values: Notifs.toasts
            }
            Rectangle {
                id: toast
                required property var modelData
                Layout.fillWidth: true
                implicitHeight: card.implicitHeight
                // Fades up on arrival, and away with the card when clicked.
                property real appear: 0
                opacity: appear * card.fold
                radius: 10
                color: Theme.a(Theme.base, 0.96)
                border.width: 1
                border.color: Theme.a(Theme.text, 0.14)
                NotifCard {
                    id: card
                    width: parent.width
                    notif: toast.modelData
                    color: "transparent"
                    carried: true
                }
                HoverHandler {
                    onHoveredChanged: Notifs.hold(toast.modelData, hovered)
                }
                // Arriving: slides in from the screen edge as it fades up.
                transform: [
                    Translate { id: slide },
                    Translate { x: card.shift }
                ]
                ParallelAnimation {
                    running: true
                    NumberAnimation { target: toast; property: "appear"; from: 0; to: 1; duration: 160; easing.type: Easing.OutCubic }
                    NumberAnimation { target: slide; property: "x"; from: 24; to: 0; duration: 200; easing.type: Easing.OutCubic }
                }
            }
        }
    }
}
