import QtQuick
import QtQuick.Layouts
import Quickshell.Services.Notifications

// One notification: app in dots, age, then summary and body. A click runs
// the default action, if there is one, and dismisses: the card slides off to
// the right and folds away first.
Rectangle {
    id: root
    required property var notif
    readonly property bool critical: notif.urgency === NotificationUrgency.Critical
    // "default" is what a click on the card means, not a button.
    readonly property var buttons: notif.actions.filter(a => a.identifier !== "default")

    Layout.fillWidth: true
    // 1 normally; runs to 0 as the card folds away.
    property real fold: 1
    property bool leaving: false
    // How far it has slid off.
    property real shift: 0
    // Set when a holder (a toast) moves and fades the card's frame itself.
    property bool carried: false
    implicitHeight: (body.implicitHeight + 22) * fold
    opacity: carried ? 1 : fold

    // Slide off, fold up, then do what the click asked.
    function leave(then) {
        if (leaving)
            return;
        leaving = true;
        exit.then = then;
        exit.start();
    }
    transform: Translate { x: root.carried ? 0 : root.shift }
    SequentialAnimation {
        id: exit
        property var then: null
        NumberAnimation { target: root; property: "shift"; to: 48; duration: 140; easing.type: Easing.InCubic }
        NumberAnimation { target: root; property: "fold"; to: 0; duration: 150; easing.type: Easing.InOutCubic }
        ScriptAction { script: exit.then() }
    }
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
            root.leave(() => {
                if (act)
                    act.invoke();
                if (stays)
                    n.dismiss();
            });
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
        // The app's own buttons, in its own words: plain text, since a dot
        // font cut to fit makes "Don't show this again" unreadable.
        Flow {
            Layout.fillWidth: true
            Layout.topMargin: 2
            visible: root.buttons.length > 0
            spacing: 8
            Repeater {
                model: root.buttons
                Rectangle {
                    id: button
                    required property var modelData
                    width: Math.min(label.implicitWidth + 22, body.width)
                    height: 26
                    radius: 7
                    color: press.containsMouse ? Theme.a(Theme.mauve, 0.22) : Theme.a(Theme.mauve, 0.12)
                    Text {
                        id: label
                        anchors.centerIn: parent
                        width: Math.min(implicitWidth, button.width - 22)
                        text: button.modelData.text
                        textFormat: Text.PlainText
                        elide: Text.ElideRight
                        color: Theme.mauve
                        font.family: Theme.font
                        font.pixelSize: 12
                    }
                    MouseArea {
                        id: press
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        // Invoking closes the notification unless it is
                        // resident, which stays put after its buttons.
                        onClicked: {
                            const act = button.modelData;
                            if (root.notif.resident)
                                act.invoke();
                            else
                                root.leave(() => act.invoke());
                        }
                    }
                }
            }
        }
    }
}
