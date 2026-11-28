import QtQuick
import QtQuick.Layouts

// Bottom line of a dropdown, under a hairline.
ColumnLayout {
    default property alias content: row.data
    Layout.fillWidth: true
    spacing: 10
    Rectangle {
        Layout.fillWidth: true
        Layout.topMargin: 4
        implicitHeight: 1
        color: Theme.a(Theme.text, 0.08)
    }
    RowLayout {
        id: row
        Layout.fillWidth: true
        Layout.leftMargin: 4
        Layout.rightMargin: 4
        spacing: 10
    }
}
