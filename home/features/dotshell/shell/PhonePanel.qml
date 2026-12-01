import QtQuick
import QtQuick.Layouts

// The iPhone: charge and signal, a call if there is one, then what it has
// been saying. Everything here comes from Phone.qml.
Panel {
    id: root

    component Label: Section {
        color: Theme.overlay1
        divider: true
    }
    // A word to press.
    component Press: DotText {
        id: press
        signal pressed
        MouseArea {
            anchors.fill: parent
            anchors.margins: -8
            cursorShape: Qt.PointingHandCursor
            onClicked: press.pressed()
        }
    }

    Section {
        title: "IPHONE"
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

    // A call: who, and what to do about it.
    Rectangle {
        visible: Phone.call !== null
        Layout.fillWidth: true
        Layout.topMargin: 4
        implicitHeight: 84
        radius: 10
        color: Theme.a(Phone.ringing ? Theme.green : Theme.text, Phone.ringing ? 0.12 : 0.05)
        border.width: 1
        border.color: Theme.a(Phone.ringing ? Theme.green : Theme.text, 0.25)

        ColumnLayout {
            anchors.fill: parent
            anchors.margins: 12
            spacing: 8
            RowLayout {
                spacing: 10
                Text {
                    text: Phone.call ? Phone.call.name || Phone.call.number || "Unknown caller" : ""
                    color: Theme.text
                    font.family: Theme.font
                    font.pixelSize: 17
                    elide: Text.ElideRight
                    Layout.fillWidth: true
                }
                DotText {
                    text: !Phone.call ? "" : Phone.call.ringing ? "RINGING" : Phone.call.outgoing && !Phone.call.connected ? "CALLING" : "ON CALL"
                    color: Theme.green
                    SequentialAnimation on opacity {
                        running: Phone.ringing
                        loops: Animation.Infinite
                        alwaysRunToEnd: true
                        NumberAnimation { to: 0.3; duration: 500 }
                        NumberAnimation { to: 1; duration: 500 }
                    }
                }
            }
            RowLayout {
                spacing: 18
                Press { visible: Phone.ringing; text: "ANSWER"; color: Theme.green; onPressed: Phone.answer() }
                // Once talking: which device carries the sound.
                Text {
                    visible: Phone.call !== null && Phone.call.connected
                    text: "Audio"
                    color: Theme.overlay1
                    font.family: Theme.font
                    font.pixelSize: 12
                }
                Press { visible: Phone.call !== null && Phone.call.connected; text: "HERE"; color: Theme.sky; onPressed: Phone.hear(true) }
                Press { visible: Phone.call !== null && Phone.call.connected; text: "PHONE"; color: Theme.subtext0; glow: 0; onPressed: Phone.hear(false) }
                Item { Layout.fillWidth: true }
                Press { text: Phone.ringing ? "DECLINE" : "END"; color: Theme.red; onPressed: Phone.hangUp() }
            }
        }
    }

    Label {
        visible: Phone.threads.length > 0
        title: "MESSAGES"
        DotText { visible: Phone.unread > 0; text: Phone.unread + " NEW"; color: Theme.blue }
    }
    Repeater {
        model: Phone.threads
        ListRow {
            required property var modelData
            name: modelData.name
            note: modelData.preview
            on: !!modelData.unread
            onClicked: Phone.openApp()
        }
    }

    Label {
        visible: Phone.alerts.length > 0
        title: "ALERTS"
    }
    Repeater {
        model: Phone.alerts
        ListRow {
            required property var modelData
            name: modelData.title
            note: modelData.body
            Press { text: "X"; color: Theme.overlay1; glow: 0; onPressed: Phone.dismiss(modelData.uid) }
        }
    }

    Label {
        visible: Phone.files.length > 0
        title: "RECEIVED"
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
        Press { visible: Phone.wifi; text: "SEND CLIP"; color: Theme.subtext0; onPressed: Phone.shareClipboard() }
        Item { Layout.fillWidth: true }
        Press { text: "OPEN"; color: Theme.subtext0; onPressed: Phone.openApp() }
    }
}
