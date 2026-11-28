import QtQuick
import QtQuick.Layouts

// Date, a month calendar (scroll to change month) and the forecast.
Panel {
    id: root
    panelWidth: 460

    property int offset: 0
    readonly property date today: Sys.now
    readonly property date shown: new Date(today.getFullYear(), today.getMonth() + offset, 1)
    readonly property int blanks: (shown.getDay() + 6) % 7
    readonly property int dayCount: new Date(shown.getFullYear(), shown.getMonth() + 1, 0).getDate()
    readonly property var dayNames: ["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT"]
    readonly property var monthNames: ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"]

    Component.onCompleted: Weather.refresh()

    RowLayout {
        Layout.fillWidth: true
        Layout.bottomMargin: 6
        spacing: 14
        DotText {
            text: root.dayNames[root.today.getDay()] + " " + root.today.getDate()
            dot: 4
            gap: 0.8
        }
        DotText {
            Layout.alignment: Qt.AlignBottom
            text: root.monthNames[root.shown.getMonth()] + " " + root.shown.getFullYear()
            dot: 2
            color: root.offset === 0 ? Theme.overlay1 : Theme.mauve
        }
    }
    GridLayout {
        Layout.fillWidth: true
        columns: 7
        rowSpacing: 9
        columnSpacing: 0
        Repeater {
            model: ["M", "T", "W", "T", "F", "S", "S"]
            Item {
                required property string modelData
                Layout.fillWidth: true
                implicitHeight: 20
                DotText { anchors.centerIn: parent; text: parent.modelData; dot: 2; color: Theme.overlay1 }
            }
        }
        Repeater {
            model: root.blanks + root.dayCount
            Item {
                required property int index
                readonly property int day: index - root.blanks + 1
                readonly property bool isToday: root.offset === 0 && day === root.today.getDate()
                Layout.fillWidth: true
                implicitHeight: 20
                DotText {
                    anchors.centerIn: parent
                    visible: parent.day > 0
                    text: parent.day.toString()
                    dot: 2
                    color: parent.isToday ? Theme.mauve : parent.index % 7 >= 5 ? Theme.overlay1 : Theme.subtext1
                    glow: parent.isToday ? Theme.hot : Theme.glow
                }
            }
        }
        WheelHandler {
            onWheel: event => root.offset += event.angleDelta.y > 0 ? -1 : 1
        }
    }
    Rectangle {
        Layout.fillWidth: true
        Layout.topMargin: 4
        implicitHeight: 1
        color: Theme.a(Theme.text, 0.08)
    }
    RowLayout {
        Layout.fillWidth: true
        Layout.topMargin: 2
        uniformCellSizes: true
        spacing: 0
        Repeater {
            model: Weather.days
            // A plain Item so the cell can stretch; a layout would cap at its content.
            Item {
                id: cell
                required property var modelData
                required property int index
                Layout.fillWidth: true
                implicitWidth: stack.implicitWidth
                implicitHeight: stack.implicitHeight
                ColumnLayout {
                    id: stack
                    anchors.horizontalCenter: parent.horizontalCenter
                    spacing: 8
                    DotText {
                        Layout.alignment: Qt.AlignHCenter
                        text: cell.modelData.day
                        dot: 2
                        color: cell.index === 0 ? Theme.text : Theme.overlay1
                    }
                    Item {
                        Layout.alignment: Qt.AlignHCenter
                        implicitWidth: icon.implicitWidth
                        implicitHeight: 18
                        DotIcon {
                            id: icon
                            anchors.centerIn: parent
                            rows: Weather.icon(cell.modelData.code)
                            dot: 2
                            color: Weather.tint(cell.modelData.code)
                            tints: ({ a: cell.modelData.code >= 95 ? Theme.yellow : Theme.blue })
                        }
                    }
                    DotText { Layout.alignment: Qt.AlignHCenter; text: cell.modelData.hi + "°"; dot: 2 }
                    DotText { Layout.alignment: Qt.AlignHCenter; text: cell.modelData.lo + "°"; dot: 2; color: Theme.overlay1 }
                }
            }
        }
        DotText {
            visible: !Weather.ready
            Layout.alignment: Qt.AlignHCenter
            Layout.fillWidth: true
            text: "NO FORECAST YET"
            dot: 2
            color: Theme.overlay1
        }
    }
}
