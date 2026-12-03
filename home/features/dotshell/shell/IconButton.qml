import QtQuick

// A dot symbol to press: brightens under the pointer, dips when pressed.
DotIcon {
    id: root
    signal pressed
    readonly property bool hot: area.containsMouse

    glow: hot ? Theme.glow + 2 : Theme.glow
    scale: area.pressed ? 0.88 : 1
    Behavior on scale { NumberAnimation { duration: 90; easing.type: Easing.OutCubic } }
    MouseArea {
        id: area
        anchors.fill: parent
        anchors.margins: -8
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onClicked: root.pressed()
    }
}
