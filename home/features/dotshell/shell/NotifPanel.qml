import QtQuick
import QtQuick.Layouts

Panel {
    panelWidth: 460
    Section {
        title: "NOTIFICATIONS"
        DotText { text: "QUIET"; dot: 2; color: Theme.overlay1 }
        Toggle { on: Notifs.quiet; onToggled: Notifs.quiet = !Notifs.quiet }
    }
    Repeater {
        model: Notifs.list.slice(0, 6)
        NotifCard {
            required property var modelData
            notif: modelData
        }
    }
    DotText {
        visible: Notifs.count === 0
        Layout.topMargin: 14
        Layout.bottomMargin: 10
        Layout.alignment: Qt.AlignHCenter
        text: "NOTHING NEW"
        dot: 2
        color: Theme.overlay1
    }
    Footer {
        visible: Notifs.count > 0
        DotText { text: Notifs.count + " WAITING"; dot: 2; color: Theme.overlay1 }
        Item { Layout.fillWidth: true }
        DotText {
            text: "CLEAR ALL"
            dot: 2
            color: Theme.subtext0
            MouseArea {
                anchors.fill: parent
                anchors.margins: -8
                cursorShape: Qt.PointingHandCursor
                onClicked: Notifs.clear()
            }
        }
    }
}
