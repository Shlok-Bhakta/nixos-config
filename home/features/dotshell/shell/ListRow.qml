import QtQuick
import QtQuick.Layouts

// One line in a dropdown list: name, optional dim note, and whatever the
// caller puts on the right.
Rectangle {
    id: root
    property string name: ""
    property string note: ""
    property bool on: false
    default property alias trailing: right.data
    signal clicked

    Layout.fillWidth: true
    implicitHeight: 36
    radius: 8
    color: on ? Theme.a(Theme.mauve, 0.14) : hover.hovered ? Theme.a(Theme.text, 0.05) : "transparent"

    HoverHandler { id: hover }
    MouseArea {
        anchors.fill: parent
        cursorShape: Qt.PointingHandCursor
        onClicked: root.clicked()
    }
    RowLayout {
        anchors.fill: parent
        anchors.leftMargin: 11
        anchors.rightMargin: 11
        spacing: 10
        Text {
            text: root.name
            color: Theme.text
            font.family: Theme.font
            font.pixelSize: 14
            elide: Text.ElideRight
            Layout.maximumWidth: 190
        }
        Text {
            text: root.note
            visible: text !== ""
            color: Theme.overlay1
            font.family: Theme.font
            font.pixelSize: 12
            elide: Text.ElideRight
            Layout.fillWidth: true
        }
        Item { Layout.fillWidth: true; visible: root.note === "" }
        RowLayout {
            id: right
            spacing: 12
        }
    }
}
