import Quickshell
import Quickshell.Hyprland
import Quickshell.Io
import Quickshell.Wayland
import QtQuick

// The app launcher: the best match as one big emblem on a halo of its own
// colour, the runners-up shrinking away to either side. The query is only
// ever shown as the lit letters of the match's name.
Scope {
    id: root

    property bool open: false
    property var screen: null

    function show() {
        const monitor = Hyprland.focusedMonitor;
        screen = Quickshell.screens.find(s => monitor && s.name === monitor.name) || Quickshell.screens[0];
        Ui.close();
        open = true;
    }

    // `qs -c dotshell ipc call launcher toggle` for a keybind.
    IpcHandler {
        target: "launcher"
        function toggle(): void {
            if (root.open)
                root.open = false;
            else
                root.show();
        }
        function close(): void {
            root.open = false;
        }
    }

    // The window only exists while the launcher is open.
    LazyLoader {
        active: root.open

        PanelWindow {
            id: win
            screen: root.screen
            anchors {
                top: true
                bottom: true
                left: true
                right: true
            }
            exclusionMode: ExclusionMode.Ignore
            color: "transparent"
            WlrLayershell.namespace: "dotshell-launcher"
            WlrLayershell.layer: WlrLayer.Overlay
            WlrLayershell.keyboardFocus: WlrKeyboardFocus.Exclusive

            readonly property var results: Apps.search(input.text, 9)
            // The chosen result, by rank.
            property int sel: 0
            readonly property var hit: results.length > 0 ? results[Math.min(sel, results.length - 1)] : null

            // Results sit on a row with the best in the middle and the rest
            // alternating outwards: 2nd to its right, 3rd to its left...
            function rankAt(place) {
                return place === 0 ? 0 : place > 0 ? 2 * place - 1 : -2 * place;
            }
            function placeOf(rank) {
                return rank === 0 ? 0 : rank % 2 ? (rank + 1) / 2 : -rank / 2;
            }
            readonly property int place: placeOf(hit ? Math.min(sel, results.length - 1) : 0)

            // Next or previous by rank.
            function step(by) {
                if (results.length > 0)
                    sel = (Math.min(sel, results.length - 1) + by + results.length) % results.length;
            }
            // Left or right along the row.
            function slide(by) {
                const rank = rankAt(place + by);
                if (rank < results.length)
                    sel = rank;
            }
            function launch(entry) {
                root.open = false;
                Apps.launch(entry);
            }

            // Scrim; a click anywhere off the sheet closes.
            Rectangle {
                anchors.fill: parent
                color: Theme.a(Theme.crust, 0.5)
                NumberAnimation on opacity {
                    from: 0
                    to: 1
                    duration: 140
                }
                MouseArea {
                    anchors.fill: parent
                    onClicked: root.open = false
                }
            }

            // Unseen, but holds the keyboard and the query.
            TextInput {
                id: input
                opacity: 0
                width: 0
                focus: true
                Component.onCompleted: forceActiveFocus()
                onTextChanged: win.sel = 0
                Keys.onPressed: event => {
                    const ctrl = event.modifiers & Qt.ControlModifier;
                    event.accepted = true;
                    if (event.key === Qt.Key_Escape)
                        root.open = false;
                    else if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter)
                        win.hit && win.launch(win.hit.entry);
                    else if (event.key === Qt.Key_Tab || event.key === Qt.Key_Down || ctrl && event.key === Qt.Key_N)
                        win.step(1);
                    else if (event.key === Qt.Key_Backtab || event.key === Qt.Key_Up || ctrl && event.key === Qt.Key_P)
                        win.step(-1);
                    else if (event.key === Qt.Key_Right)
                        win.slide(1);
                    else if (event.key === Qt.Key_Left)
                        win.slide(-1);
                    else
                        event.accepted = false;
                }
            }

            Item {
                id: stage
                // Even, so the middle emblem lands on whole pixels.
                x: 2 * Math.round((parent.width - width) / 4)
                y: Math.round((parent.height - height - 170) * 0.42)
                width: 1240
                height: 480

                // How far from the middle each step along the row sits, and
                // how big its emblem is drawn.
                readonly property var centres: [0, 250, 406, 528, 610]
                readonly property var pitches: [10, 5, 4, 3, 3]
                readonly property var fades: [1, 0.9, 0.6, 0.32, 0]
                // The chosen emblem's hue; the halo wears it.
                property color tint: Theme.surface2
                property string lead: ""

                NumberAnimation on opacity {
                    from: 0
                    to: 1
                    duration: 140
                }

                // Darkens the wallpaper behind the row and the name, fading
                // out with no edge.
                Canvas {
                    x: stage.width / 2 - width / 2
                    y: stage.height / 2 - height / 2 + 60
                    width: 1700
                    height: 1000
                    onPaint: {
                        var ctx = getContext("2d");
                        ctx.reset();
                        ctx.scale(1, height / width);
                        var shade = ctx.createRadialGradient(width / 2, width / 2, 0, width / 2, width / 2, width / 2);
                        shade.addColorStop(0, Theme.a(Theme.crust, 0.8));
                        shade.addColorStop(0.45, Theme.a(Theme.crust, 0.55));
                        shade.addColorStop(1, Theme.a(Theme.crust, 0));
                        ctx.fillStyle = shade;
                        ctx.fillRect(0, 0, width, width);
                    }
                }

                Halo {
                    id: halo
                    pitch: 10
                    reach: 24
                    x: stage.width / 2 - width / 2
                    y: stage.height / 2 - height / 2
                    tint: stage.tint
                    mask: stage.lead
                    hole: 13
                }

                // One slot per rank; choosing slides the whole row.
                Repeater {
                    model: 9
                    Item {
                        id: slot
                        required property int index
                        readonly property int rank: win.rankAt(index - 4)
                        readonly property var app: win.results[rank] ? win.results[rank].entry : null
                        readonly property int d: index - 4 - win.place
                        readonly property int far: Math.min(4, Math.abs(d))
                        readonly property bool lead: far === 0 && !!app

                        x: stage.width / 2 + Math.sign(d) * stage.centres[far]
                        y: stage.height / 2
                        z: 4 - far
                        opacity: app ? stage.fades[far] : 0
                        visible: opacity > 0
                        Behavior on x {
                            NumberAnimation {
                                duration: 170
                                easing.type: Easing.OutCubic
                            }
                        }
                        Behavior on opacity {
                            NumberAnimation {
                                duration: 120
                            }
                        }

                        Emblem {
                            id: emblem
                            x: -width / 2
                            y: -height / 2
                            icon: slot.app ? slot.app.icon : ""
                            name: slot.app ? slot.app.name : ""
                            blank: !slot.app
                            pitch: stage.pitches[slot.far]
                            ghost: false
                            glow: slot.far === 0 ? Theme.glow : 0
                            onPaintedChanged: slot.lead && halo.requestPaint()
                            MouseArea {
                                anchors.fill: parent
                                onClicked: slot.lead ? win.launch(slot.app) : win.sel = slot.rank
                            }
                        }
                        Binding {
                            when: slot.lead
                            target: stage
                            property: "tint"
                            value: emblem.tint
                        }
                        Binding {
                            when: slot.lead
                            target: stage
                            property: "lead"
                            value: emblem.key
                        }
                    }
                }

                Column {
                    id: info
                    y: stage.height - 4
                    width: parent.width
                    spacing: 18
                    readonly property int room: 960

                    // The name, sized to fit, cut into runs of matched and
                    // unmatched letters.
                    Row {
                        id: title
                        anchors.horizontalCenter: parent.horizontalCenter
                        readonly property string name: win.hit ? win.hit.entry.name : input.text
                        readonly property var size: name.length <= Math.floor(info.room / 42) ? [4, 2] : name.length <= Math.floor(info.room / 28) ? [3, 1] : [2, 1]
                        readonly property var runs: {
                            const lit = new Set(win.hit ? win.hit.lit : []);
                            const out = [];
                            [...name.slice(0, Math.floor(info.room / 21))].forEach((ch, i) => {
                                const on = lit.has(i);
                                if (out.length > 0 && out[out.length - 1].on === on)
                                    out[out.length - 1].text += ch;
                                else
                                    out.push({ text: ch, on: on });
                            });
                            return out;
                        }
                        // One glyph's two blank columns, which DotText
                        // leaves off its ends.
                        spacing: 2 * (size[0] + size[1]) + size[1]

                        Repeater {
                            model: title.runs
                            DotText {
                                required property var modelData
                                text: modelData.text
                                dot: title.size[0]
                                gap: title.size[1]
                                color: modelData.on ? stage.tint : Theme.text
                            }
                        }
                        // Nothing matches: the raw query and a caret.
                        DotGrid {
                            visible: !win.hit
                            cols: 3
                            cells: new Array(24).fill(String(Theme.mauve))
                            dot: title.size[0]
                            gap: title.size[1]
                        }
                    }

                    DotText {
                        anchors.horizontalCenter: parent.horizontalCenter
                        readonly property string line: win.hit ? win.hit.entry.genericName || win.hit.entry.comment : ""
                        opacity: line !== "" ? 1 : 0
                        text: line.slice(0, Math.floor(info.room / 12))
                        color: Theme.subtext0
                        glow: 0
                    }
                    // The last four weeks of launches; today at the right.
                    DotGrid {
                        anchors.horizontalCenter: parent.horizontalCenter
                        opacity: win.hit ? 1 : 0
                        cols: Apps.window
                        dot: 4
                        gap: 4
                        cells: {
                            if (!win.hit)
                                return [];
                            const days = Apps.days(win.hit.entry.id), most = Math.max(1, ...days);
                            return days.map((n, i) => i === days.length - 1 ? String(Theme.a(stage.tint, n > 0 ? 1 : 0.45)) : n > 0 ? String(Theme.a(Theme.text, 0.25 + 0.65 * n / most)) : null);
                        }
                    }
                }
            }
        }
    }
}
