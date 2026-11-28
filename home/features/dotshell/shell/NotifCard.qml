import QtQuick
import QtQuick.Layouts
import Quickshell.Services.Notifications

// One notification: app in dots, age, then summary and body. Click dismisses.
Rectangle {
    id: root
    required property var notif
    readonly property bool critical: notif.urgency === NotificationUrgency.Critical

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
        onClicked: root.notif.dismiss()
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
                text: (root.notif.appName || "SYSTEM").slice(0, 18)
                dot: 2
                color: root.critical ? Theme.red : Theme.subtext0
            }
            Item { Layout.fillWidth: true }
            DotText {
                text: Notifs.age(root.notif)
                dot: 2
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
            text: root.notif.body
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
            visible: root.notif.actions.length > 0
            spacing: 14
            Repeater {
                model: root.notif.actions
                DotText {
                    required property var modelData
                    text: modelData.text.slice(0, 14)
                    dot: 2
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
