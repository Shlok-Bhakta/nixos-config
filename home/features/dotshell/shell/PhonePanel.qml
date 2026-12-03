import QtQuick
import QtQuick.Layouts
import "Icons.js" as Icons

// The iPhone: charge and signal, a call if there is one, then what it has
// been saying. Everything here comes from Phone.qml.
Panel {
    id: root

    component Label: Section {
        color: Theme.overlay1
        divider: true
    }

    Section {
        icon: Icons.phone
        DotText {
            visible: Phone.carrier !== ""
            text: Phone.carrier.slice(0, 8)
            color: Theme.overlay1
            glow: 0
        }
    }

    // Away: say so and stop.
    DotText {
        visible: !Phone.near && !Phone.wifi
        Layout.topMargin: 10
        Layout.alignment: Qt.AlignHCenter
        text: "OUT OF REACH"
        color: Theme.overlay1
    }
    Text {
        visible: !Phone.near && !Phone.wifi && Phone.reason !== ""
        Layout.fillWidth: true
        Layout.bottomMargin: 6
        horizontalAlignment: Text.AlignHCenter
        wrapMode: Text.WordWrap
        text: Phone.reason
        color: Theme.overlay1
        font.family: Theme.font
        font.pixelSize: 12
    }

    // Charge as a number and a row of dots; signal as five rising bars.
    RowLayout {
        visible: Phone.near
        spacing: 14
        DotText {
            text: Phone.battery < 0 ? "--" : Math.round(Phone.battery * 100)
            dot: 4
            gap: 2
            color: Phone.battery >= 0 && Phone.battery <= 0.2 ? Theme.red : Theme.green
        }
        DotMeter {
            Layout.alignment: Qt.AlignVCenter
            total: 20
            dot: 5
            gap: 3
            level: Math.max(0, Phone.battery)
            color: Phone.battery <= 0.2 ? Theme.red : Theme.green
        }
        Item { Layout.fillWidth: true }
        DotGrid {
            Layout.alignment: Qt.AlignBottom
            cols: 5
            dot: 4
            gap: 2
            cells: {
                const out = [];
                for (let r = 0; r < 5; r++)
                    for (let c = 0; c < 5; c++)
                        out.push(4 - r > c ? "" : c < Phone.signal ? String(Theme.sky) : null);
                return out;
            }
        }
    }

    // A call: who, and what to do about it. Ringing, the card breathes and
    // offers the handset; once talking, where the sound goes and the hang-up.
    Rectangle {
        id: card
        readonly property var call: Phone.call
        readonly property bool talking: call !== null && !!call.connected

        visible: call !== null
        Layout.fillWidth: true
        Layout.topMargin: 4
        implicitHeight: 64
        radius: 10
        color: Theme.a(Phone.ringing ? Theme.green : Theme.text, Phone.ringing ? 0.1 : 0.05)
        border.width: 1
        border.color: Theme.a(Phone.ringing ? Theme.green : Theme.text, 0.25)
        // The breath: a brighter edge over the card's own, fading in and out.
        Rectangle {
            anchors.fill: parent
            radius: parent.radius
            color: "transparent"
            border.width: 1
            border.color: Theme.green
            visible: Phone.ringing
            opacity: 0
            SequentialAnimation on opacity {
                running: Phone.ringing
                loops: Animation.Infinite
                NumberAnimation { to: 0.7; duration: 650; easing.type: Easing.InOutSine }
                NumberAnimation { to: 0; duration: 650; easing.type: Easing.InOutSine }
            }
        }

        RowLayout {
            anchors.fill: parent
            anchors.leftMargin: 14
            anchors.rightMargin: 16
            spacing: 18
            Text {
                Layout.fillWidth: true
                text: card.call ? card.call.name || card.call.number || "Unknown caller" : ""
                color: Theme.text
                font.family: Theme.font
                font.pixelSize: 17
                elide: Text.ElideRight
                // Dialling out and not yet answered: the name waits, dimmed.
                opacity: card.call && card.call.outgoing && !card.call.connected ? 0.6 : 1
            }
            IconButton { visible: Phone.ringing; rows: Icons.handset; dot: 3; gap: 1; color: Theme.green; onPressed: Phone.answer() }
            IconButton {
                visible: card.talking
                rows: Icons.laptop
                color: Theme.subtext0
                onPressed: Phone.hear(true)
            }
            IconButton {
                visible: card.talking
                rows: Icons.phone
                color: Theme.subtext0
                onPressed: Phone.hear(false)
            }
            IconButton { rows: Icons.hangup; dot: 3; gap: 1; color: Theme.red; onPressed: Phone.hangUp() }
        }
    }

    Label {
        visible: Phone.threads.length > 0
        icon: Icons.bubble
        DotText { visible: Phone.unread > 0; text: Phone.unread; color: Theme.blue }
    }
    Repeater {
        model: Phone.threads
        ListRow {
            required property var modelData
            name: modelData.name
            note: modelData.preview
            onClicked: Phone.openApp()
            // Unread: a blue bead, like the bell's.
            Rectangle {
                visible: !!modelData.unread
                implicitWidth: 6
                implicitHeight: 6
                radius: 2
                color: Theme.blue
            }
        }
    }

    Label {
        visible: Phone.alerts.length > 0
        icon: Icons.bell
    }
    Repeater {
        model: Phone.alerts
        ListRow {
            id: alert
            required property var modelData
            name: modelData.title
            note: modelData.body
            clickable: false
            IconButton {
                rows: Icons.close
                color: Theme.overlay1
                opacity: alert.hovered || hot ? 1 : 0
                Behavior on opacity { NumberAnimation { duration: 90 } }
                onPressed: Phone.dismiss(alert.modelData.uid)
            }
        }
    }

    Label {
        visible: Phone.files.length > 0
        icon: Icons.inbox
    }
    Repeater {
        model: Phone.files
        ListRow {
            required property var modelData
            name: modelData.filename
            onClicked: Phone.reveal(modelData)
        }
    }

    Footer {
        IconButton { visible: Phone.wifi; rows: Icons.share; color: Theme.subtext0; onPressed: Phone.shareClipboard() }
        Item { Layout.fillWidth: true }
        IconButton { rows: Icons.open; color: Theme.subtext0; onPressed: Phone.openApp() }
    }
}
