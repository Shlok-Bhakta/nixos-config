import QtQuick
import QtQuick.Layouts

// Dropdown chrome: a glass card with a column of content.
Rectangle {
    id: root
    default property alias content: column.data
    property int panelWidth: 412

    implicitWidth: panelWidth
    implicitHeight: column.implicitHeight + 32
    radius: 12
    color: Theme.a(Theme.base, 0.96)
    border.width: 1
    border.color: Theme.a(Theme.text, 0.14)

    ColumnLayout {
        id: column
        anchors.fill: parent
        anchors.margins: 16
        spacing: 10
        // Opening fades in and settles 6px down; a switch between panels
        // swaps in place while the card slides.
        transform: Translate { id: settle }
    }
    ParallelAnimation {
        running: Ui.fresh
        NumberAnimation { target: root; property: "opacity"; from: 0; to: 1; duration: 140; easing.type: Easing.OutCubic }
        NumberAnimation { target: settle; property: "y"; from: -6; to: 0; duration: 180; easing.type: Easing.OutCubic }
    }
}
