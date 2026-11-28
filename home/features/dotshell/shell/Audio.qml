pragma Singleton
import Quickshell
import Quickshell.Services.Pipewire
import QtQuick

// Output and input devices, and which apps are listening to the mic.
Singleton {
    id: root

    readonly property PwNode sink: Pipewire.defaultAudioSink
    readonly property PwNode source: Pipewire.defaultAudioSource
    readonly property var nodes: Pipewire.nodes.values
    readonly property var sinks: nodes.filter(n => n.audio && n.isSink && !n.isStream)
    readonly property var sources: nodes.filter(n => n.audio && !n.isSink && !n.isStream)
    readonly property var listeners: nodes.filter(n => n.audio && !n.isSink && n.isStream)

    readonly property real volume: Theme.demo ? 0.64 : (sink?.audio?.volume ?? 0)
    readonly property bool muted: sink?.audio?.muted ?? false
    readonly property real micVolume: Theme.demo ? 0.78 : (source?.audio?.volume ?? 0)
    readonly property bool micMuted: source?.audio?.muted ?? false
    readonly property bool micInUse: Theme.demo || listeners.length > 0
    readonly property string listenerName: Theme.demo ? "Firefox" : listeners.length ? label(listeners[0]) : ""

    // [{ name, active, node }] for the device lists.
    readonly property var sinkRows: Theme.demo ? [{ name: "Headphones", active: true, node: null }, { name: "Speakers", active: false, node: null }, { name: "HDMI", active: false, node: null }]
        : sinks.map(n => ({ name: label(n), active: n === sink, node: n }))
    readonly property var sourceRows: Theme.demo ? [{ name: "Built-in mic", active: true, node: null }, { name: "USB mic", active: false, node: null }]
        : sources.map(n => ({ name: label(n), active: n === source, node: n }))

    function label(node) {
        if (!node)
            return "";
        if (node.isStream)
            return node.properties?.["application.name"] || node.name;
        return node.description || node.nickname || node.name;
    }
    function setVolume(v) {
        if (sink?.audio) {
            sink.audio.muted = false;
            sink.audio.volume = Math.max(0, Math.min(1, v));
        }
    }
    function setMicVolume(v) {
        if (source?.audio)
            source.audio.volume = Math.max(0, Math.min(1, v));
    }
    function toggleMute() {
        if (sink?.audio)
            sink.audio.muted = !sink.audio.muted;
    }
    function toggleMicMute() {
        if (source?.audio)
            source.audio.muted = !source.audio.muted;
    }
    function useSink(node) {
        if (node)
            Pipewire.preferredDefaultAudioSink = node;
    }
    function useSource(node) {
        if (node)
            Pipewire.preferredDefaultAudioSource = node;
    }

    // Nodes only report volume while something is bound to them.
    PwObjectTracker {
        objects: root.sinks.concat(root.sources, root.listeners)
    }
}
