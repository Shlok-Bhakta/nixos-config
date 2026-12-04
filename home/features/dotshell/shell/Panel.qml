import QtQuick
import QtQuick.Layouts

// Dropdown chrome: a glass card with a column of content.
Rectangle {
    id: root
    default property alias content: column.data
    property int panelWidth: 412
    // On screen now. Panels are built once and kept, so opening and closing
    // is this flag, not the card being made or destroyed.
    property bool showing: false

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
        // Opening fades in and settles 6px down. A switch from another
        // panel swaps at once (a fade would blink through nothing) and
        // only settles 2px.
        transform: Translate { id: settle }
    }
    onShowingChanged: if (showing) intro.restart()
    ParallelAnimation {
        id: intro
        NumberAnimation { target: root; property: "opacity"; from: Ui.fresh ? 0 : 1; to: 1; duration: Ui.fresh ? 140 : 0; easing.type: Easing.OutCubic }
        NumberAnimation { target: settle; property: "y"; from: Ui.fresh ? -6 : -2; to: 0; duration: Ui.fresh ? 180 : 100; easing.type: Easing.OutCubic }
    }
}
