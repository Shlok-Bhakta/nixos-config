import QtQuick

// Two-cell switch: the lit cell sits on the right when on.
Item {
    id: root
    property bool on: false
    property color tint: Theme.mauve
    signal toggled

    implicitWidth: 34
    implicitHeight: 18

    Rectangle {
        anchors.fill: parent
        radius: 6
        color: Theme.a(Theme.text, 0.08)
    }
    Rectangle {
        x: root.on ? 18 : 2
        y: 2
        width: 14
        height: 14
        radius: 4
        color: root.on ? root.tint : Theme.overlay0
        Behavior on x { NumberAnimation { duration: 110; easing.type: Easing.OutCubic } }
        Behavior on color { ColorAnimation { duration: 110 } }
    }
    MouseArea {
        anchors.fill: parent
        anchors.margins: -6
        cursorShape: Qt.PointingHandCursor
        onClicked: root.toggled()
    }
}
