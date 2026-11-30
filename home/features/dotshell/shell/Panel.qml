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
    color: Theme.a(Theme.base, 0.9)
    border.width: 1
    border.color: Theme.a(Theme.text, 0.14)

    ColumnLayout {
        id: column
        anchors.fill: parent
        anchors.margins: 16
        spacing: 10
    }
}
