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
        running: root.showing && Media.playing
        repeat: true
        onTriggered: Media.poll()
    }

    Section {
        title: Media.title.slice(0, 18) || "NOTHING PLAYING"
    }
    Text {
        Layout.fillWidth: true
        Layout.leftMargin: 2
        Layout.topMargin: -4
        visible: text !== ""
        text: [Media.title.length > 18 ? Media.title : "", Media.artist, Media.album].filter(s => s !== "").join(" · ")
        color: Theme.subtext0
        font.family: Theme.font
        font.pixelSize: 14
        elide: Text.ElideRight
    }
    RowLayout {
        Layout.fillWidth: true
        Layout.topMargin: 6
        spacing: 10
        DotText { text: root.clock(Media.position); color: Theme.overlay1 }
        // Room for two "12:34"s either side of it.
        Item {
            id: track
            Layout.fillWidth: true
            implicitHeight: seek.implicitHeight
            DotMeter {
                id: seek
                anchors.centerIn: parent
                level: Media.length > 0 ? Media.position / Media.length : 0
                total: Math.max(3, Math.min(19, Math.floor((track.width + gap) / pitch)))
                dot: 6
                gap: 3
                color: Theme.green
                interactive: true
                onMoved: value => Media.seek(value)
            }
        }
        DotText { text: root.clock(Media.length); color: Theme.overlay1 }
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
            dot: 3
            gap: 1
            color: Theme.text
            MouseArea { anchors.fill: parent; anchors.margins: -10; cursorShape: Qt.PointingHandCursor; onClicked: Media.toggle() }
        }
        DotIcon {
            rows: Icons.next
            MouseArea { anchors.fill: parent; anchors.margins: -10; cursorShape: Qt.PointingHandCursor; onClicked: Media.next() }
        }
    }
}
