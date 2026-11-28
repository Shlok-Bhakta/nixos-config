import QtQuick
import QtQuick.Layouts

// Dropdown heading: big dot title on the left, controls on the right.
RowLayout {
    id: root
    property string title: ""
    property color color: Theme.text
    property bool divider: false
    default property alias trailing: right.data

    Layout.fillWidth: true
    Layout.topMargin: divider ? 10 : 0
    spacing: 12
    DotText {
        text: root.title
        color: root.color
    }
    Item { Layout.fillWidth: true }
    RowLayout {
        id: right
        spacing: 12
    }
}
