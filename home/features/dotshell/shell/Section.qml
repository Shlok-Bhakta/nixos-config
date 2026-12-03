import QtQuick
import QtQuick.Layouts

// Dropdown heading: a symbol (or a big dot title) on the left, controls on
// the right.
RowLayout {
    id: root
    property string title: ""
    property var icon: []
    property color color: Theme.text
    property bool divider: false
    default property alias trailing: right.data

    Layout.fillWidth: true
    Layout.topMargin: divider ? 10 : 0
    spacing: 12
    DotIcon {
        visible: root.icon.length > 0
        rows: root.icon
        dot: 3
        gap: 1
        color: root.color
    }
    DotText {
        visible: root.icon.length === 0
        text: root.title
        color: root.color
    }
    Item { Layout.fillWidth: true }
    RowLayout {
        id: right
        spacing: 12
    }
}
