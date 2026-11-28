import QtQuick
import QtQuick.Layouts
import "Icons.js" as Icons

Panel {
    component Slider: RowLayout {
        id: slider
        property real level: 0
        property color color: Theme.mauve
        signal moved(real value)
        Layout.fillWidth: true
        Layout.leftMargin: 2
        spacing: 12
        DotMeter {
            level: slider.level
            total: 22
            dot: 9
            gap: 3
            color: slider.color
            interactive: true
            onMoved: value => slider.moved(value)
        }
        Item { Layout.fillWidth: true }
        DotText { text: Math.round(slider.level * 100).toString() }
    }

    Section {
        title: "SOUND"
        Toggle { on: !Audio.muted; onToggled: Audio.toggleMute() }
    }
    Slider {
        level: Audio.muted ? 0 : Audio.volume
        onMoved: value => Audio.setVolume(value)
    }
    Repeater {
        model: Audio.sinkRows
        ListRow {
            required property var modelData
            name: modelData.name
            on: modelData.active
            onClicked: Audio.useSink(modelData.node)
            DotText { visible: modelData.active; text: "ON"; dot: 2; color: Theme.green }
        }
    }
    Rectangle {
        Layout.fillWidth: true
        Layout.topMargin: 4
        implicitHeight: 1
        color: Theme.a(Theme.text, 0.08)
    }
    Section {
        title: "MIC"
        DotText { visible: Audio.micInUse; text: "IN USE"; dot: 2; color: Theme.peach }
        Toggle { on: !Audio.micMuted; tint: Theme.peach; onToggled: Audio.toggleMicMute() }
    }
    Slider {
        level: Audio.micMuted ? 0 : Audio.micVolume
        color: Theme.peach
        onMoved: value => Audio.setMicVolume(value)
    }
    Repeater {
        model: Audio.sourceRows
        ListRow {
            required property var modelData
            name: modelData.name
            on: modelData.active
            onClicked: Audio.useSource(modelData.node)
            DotText { visible: modelData.active; text: "ON"; dot: 2; color: Theme.green }
        }
    }
    Footer {
        visible: Audio.micInUse
        DotIcon { rows: Icons.mic; dot: 2; color: Theme.peach }
        DotText { text: Audio.listenerName.slice(0, 8) + " LISTENING"; dot: 2; color: Theme.overlay1 }
    }
}
