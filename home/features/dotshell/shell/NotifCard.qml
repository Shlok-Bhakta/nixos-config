import QtQuick
import QtQuick.Layouts
import Quickshell.Services.Notifications

// One notification: app in dots, age, then summary and body. A click runs
// the default action, if there is one, and dismisses.
Rectangle {
    id: root
    required property var notif
    readonly property bool critical: notif.urgency === NotificationUrgency.Critical
    // "default" is what a click on the card means, not a button.
    readonly property var buttons: notif.actions.filter(a => a.identifier !== "default")

    Layout.fillWidth: true
    implicitHeight: body.implicitHeight + 22
    radius: 9
    color: Theme.a(Theme.crust, 0.5)
    clip: true

    Rectangle {
        visible: root.critical
        width: 3
        height: parent.height
        color: Theme.red
    }
    MouseArea {
        anchors.fill: parent
        cursorShape: Qt.PointingHandCursor
        onClicked: {
            const n = root.notif;
            const act = n.actions.find(a => a.identifier === "default");
            // Invoking closes the notification itself unless it is resident.
            const stays = !act || n.resident;
            if (act)
                act.invoke();
            if (stays)
                n.dismiss();
        }
    }
    ColumnLayout {
        id: body
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.top: parent.top
        anchors.margins: 11
        anchors.leftMargin: 13
        spacing: 7
        RowLayout {
            Layout.fillWidth: true
            DotText {
                text: (root.notif.appName || "SYSTEM").slice(0, 14)
                color: root.critical ? Theme.red : Theme.subtext0
            }
            Item { Layout.fillWidth: true }
            DotText {
                text: Notifs.age(root.notif)
                color: Theme.overlay1
            }
        }
        Text {
            Layout.fillWidth: true
            text: root.notif.summary
            visible: text !== ""
            color: Theme.text
            font.family: Theme.font
            font.pixelSize: 14
            elide: Text.ElideRight
        }
        Text {
            Layout.fillWidth: true
            text: Notifs.plain(root.notif.body)
            visible: text !== ""
            textFormat: Text.PlainText
            color: Theme.subtext1
            font.family: Theme.font
            font.pixelSize: 13
            wrapMode: Text.Wrap
            maximumLineCount: 3
            elide: Text.ElideRight
        }
        RowLayout {
            visible: root.buttons.length > 0
            spacing: 14
            Repeater {
                model: root.buttons
                DotText {
                    required property var modelData
                    text: modelData.text.slice(0, 14)
                    color: Theme.mauve
                    MouseArea {
                        anchors.fill: parent
                        anchors.margins: -6
                        cursorShape: Qt.PointingHandCursor
                        onClicked: modelData.invoke()
                    }
                }
            }
        }
    }
}
