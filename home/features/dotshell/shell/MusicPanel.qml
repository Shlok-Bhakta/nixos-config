import QtQuick
import QtQuick.Layouts
import "Icons.js" as Icons

Panel {
    id: root
    panelWidth: 420

    function clock(seconds) {
        const s = Math.max(0, Math.floor(seconds));
        return Math.floor(s / 60) + ":" + (s % 60 < 10 ? "0" : "") + s % 60;
    }

    Timer {
        interval: 1000
        running: Media.playing
        repeat: true
        onTriggered: Media.poll()
    }

    Section {
        title: Media.title.slice(0, 13) || "NOTHING PLAYING"
        DotText { text: Media.app.slice(0, 7); dot: 2; color: Theme.green }
    }
    Text {
        Layout.fillWidth: true
        Layout.leftMargin: 2
        Layout.topMargin: -4
        visible: text !== ""
        text: [Media.title.length > 13 ? Media.title : "", Media.artist, Media.album].filter(s => s !== "").join(" · ")
        color: Theme.subtext0
        font.family: Theme.font
        font.pixelSize: 14
        elide: Text.ElideRight
    }
    RowLayout {
        Layout.fillWidth: true
        Layout.topMargin: 6
        spacing: 10
        DotText { text: root.clock(Media.position); dot: 2; color: Theme.overlay1 }
        Item { Layout.fillWidth: true }
        DotMeter {
            level: Media.length > 0 ? Media.position / Media.length : 0
            total: 25
            dot: 6
            gap: 2.4
            color: Theme.green
            interactive: true
            onMoved: value => Media.seek(value)
        }
        Item { Layout.fillWidth: true }
        DotText { text: root.clock(Media.length); dot: 2; color: Theme.overlay1 }
    }
    RowLayout {
        Layout.alignment: Qt.AlignHCenter
        Layout.topMargin: 8
        Layout.bottomMargin: 2
        spacing: 34
        DotIcon {
            rows: Icons.prev
            MouseArea { anchors.fill: parent; anchors.margins: -10; cursorShape: Qt.PointingHandCursor; onClicked: Media.previous() }
        }
        DotIcon {
            rows: Media.playing ? Icons.pause : Icons.play
            dot: 3.4
            gap: 0.6
            color: Theme.text
            MouseArea { anchors.fill: parent; anchors.margins: -10; cursorShape: Qt.PointingHandCursor; onClicked: Media.toggle() }
        }
        DotIcon {
            rows: Icons.next
            MouseArea { anchors.fill: parent; anchors.margins: -10; cursorShape: Qt.PointingHandCursor; onClicked: Media.next() }
        }
    }
}
