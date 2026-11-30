import Quickshell
import Quickshell.Hyprland
import Quickshell.Io
import Quickshell.Wayland
import QtQuick

// The app launcher: the best match as one big emblem, the runners-up as a
// row of small ones. The query is only ever shown as the lit letters of the
// match's name.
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
            property int sel: 0
            readonly property var hit: results.length > 0 ? results[Math.min(sel, results.length - 1)] : null
            readonly property var others: results.filter(r => r !== hit).slice(0, 8)

            function step(by) {
                if (results.length > 0)
                    sel = (sel + by + results.length) % results.length;
            }
            function launch(entry) {
                root.open = false;
                Apps.launch(entry);
            }

            // Scrim; a click anywhere off the sheet closes.
            Rectangle {
                anchors.fill: parent
                color: Theme.a(Theme.crust, 0.45)
                opacity: sheet.opacity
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
                    else if (event.key === Qt.Key_Tab || event.key === Qt.Key_Right || ctrl && event.key === Qt.Key_N)
                        win.step(1);
                    else if (event.key === Qt.Key_Backtab || event.key === Qt.Key_Left || ctrl && event.key === Qt.Key_P)
                        win.step(-1);
                    else
                        event.accepted = false;
                }
            }

            Rectangle {
                id: sheet
                x: Math.round((parent.width - width) / 2)
                y: Math.round(parent.height * 0.23)
                width: 860
                height: body.implicitHeight + 50
                radius: 12
                color: Theme.a(Theme.crust, 0.95)
                border.width: 1
                border.color: Theme.a(Theme.text, 0.12)
                transformOrigin: Item.Top

                NumberAnimation on opacity {
                    from: 0
                    to: 1
                    duration: 120
                }
                NumberAnimation on scale {
                    from: 0.97
                    to: 1
                    duration: 120
                    easing.type: Easing.OutCubic
                }

                // Clicks on the sheet are not clicks on the scrim.
                MouseArea {
                    anchors.fill: parent
                }

                Column {
                    id: body
                    x: 30
                    y: 26
                    width: parent.width - 60
                    spacing: 22

                    Item {
                        id: top
                        width: parent.width
                        height: hero.height

                        // A new hero fades in over the old one's last frame.
                        readonly property string shown: win.hit ? win.hit.entry.id : ""
                        onShownChanged: fade.restart()
                        NumberAnimation {
                            id: fade
                            target: top
                            property: "opacity"
                            from: 0.4
                            to: 1
                            duration: 90
                        }

                        Emblem {
                            id: hero
                            icon: win.hit ? win.hit.entry.icon : ""
                            name: win.hit ? win.hit.entry.name : ""
                            blank: !win.hit
                        }

                        Column {
                            id: info
                            x: hero.width + 34
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: 16
                            readonly property int room: top.width - x

                            // The name, sized to fit, cut into runs of
                            // matched and unmatched letters.
                            Row {
                                id: title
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
                                // One glyph's two blank columns, which
                                // DotText leaves off its ends.
                                spacing: 2 * (size[0] + size[1]) + size[1]

                                Repeater {
                                    model: title.runs
                                    DotText {
                                        required property var modelData
                                        text: modelData.text
                                        dot: title.size[0]
                                        gap: title.size[1]
                                        color: modelData.on ? Theme.mauve : Theme.text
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
                                readonly property string line: win.hit ? win.hit.entry.genericName || win.hit.entry.comment : ""
                                visible: line !== ""
                                text: line.slice(0, Math.floor(info.room / 21))
                                color: Theme.overlay1
                                glow: 0
                            }
                            DotGrid {
                                visible: !!win.hit
                                cols: Apps.window
                                dot: 5
                                gap: 3
                                cells: {
                                    if (!win.hit)
                                        return [];
                                    const days = Apps.days(win.hit.entry.id), most = Math.max(1, ...days);
                                    // Today is always marked, bright once
                                    // the app has been opened today.
                                    return days.map((n, i) => i === days.length - 1 ? String(Theme.a(Theme.mauve, n > 0 ? 1 : 0.35)) : n > 0 ? String(Theme.a(Theme.text, 0.25 + 0.65 * n / most)) : null);
                                }
                            }
                            DotText {
                                readonly property int n: win.hit ? Apps.count(win.hit.entry.id) : 0
                                visible: !!win.hit
                                text: n === 0 ? "NEVER OPENED" : "OPENED " + n + (n === 1 ? " TIME" : " TIMES")
                                color: Theme.overlay1
                                glow: 0
                            }
                        }
                    }

                    Rectangle {
                        visible: win.others.length > 0
                        width: parent.width
                        height: 1
                        color: Theme.a(Theme.text, 0.08)
                    }

                    // Fixed slots, so typing repaints emblems rather than
                    // rebuilding them.
                    Row {
                        visible: win.others.length > 0
                        spacing: 22
                        Repeater {
                            model: 8
                            Emblem {
                                id: small
                                required property int index
                                readonly property var app: win.others[index] ? win.others[index].entry : null
                                visible: !!app
                                icon: app ? app.icon : ""
                                name: app ? app.name : ""
                                blank: !app
                                n: 16
                                pitch: 5
                                ghost: false
                                glow: 2
                                opacity: 0.78
                                MouseArea {
                                    anchors.fill: parent
                                    onClicked: win.launch(small.app)
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
