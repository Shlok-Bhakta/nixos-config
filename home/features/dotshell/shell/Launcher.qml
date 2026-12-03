import Quickshell
import Quickshell.Hyprland
import Quickshell.Io
import Quickshell.Wayland
import QtQuick
import "Icons.js" as Icons

// The launcher: a floating sheet with a dot picture down its left side and a
// list on its right. Three lists share it: apps, a calculator and the
// clipboard history.
Scope {
    id: root

    property bool open: false
    property var screen: null
    readonly property var modes: ["APPS", "CALC", "CLIP"]
    property string mode: "APPS"

    // Sums worked out since the shell started, newest first.
    property var sums: []
    // Clipboard history as [{ id, text }], read when the list is shown.
    property var clips: []

    function show(as) {
        const monitor = Hyprland.focusedMonitor;
        screen = Quickshell.screens.find(s => monitor && s.name === monitor.name) || Quickshell.screens[0];
        Ui.close();
        mode = modes.find(m => m === String(as).toUpperCase()) || "APPS";
        open = true;
    }

    // `qs -c dotshell ipc call launcher toggle`, or `launcher mode clip` to
    // open straight into one list.
    IpcHandler {
        target: "launcher"
        function toggle(): void {
            if (root.open)
                root.open = false;
            else
                root.show("APPS");
        }
        function mode(name: string): void {
            root.show(name);
        }
        function close(): void {
            root.open = false;
        }
    }

    // The calculator is libqalculate's qalc: units, currencies, dates and
    // bases as well as sums. Every keystroke asks afresh and kills the last
    // ask; the reply opens with the text it answers, so a late one is dropped.
    property string wanted: ""
    property string asked: ""
    // { text, approx }, or null when qalc could not make sense of it.
    property var answer: null
    // Enter pressed before the answer came: copy it when it does.
    property bool waiting: false
    property bool ratesFresh: false

    function ask(text) {
        wanted = text.trim();
        waiting = false;
        if (wanted === "") {
            qalc.running = false;
            asked = "";
            answer = null;
            return;
        }
        if (!ratesFresh) {
            ratesFresh = true;
            Quickshell.execDetached(["qalc", "-e", "0"]);
        }
        // The leading space keeps "-5+3" from reading as an option.
        qalc.exec(["sh", "-c", 'printf "%s\\n" "$1"; exec qalc -s "update exchange rates 0" " $1" </dev/null', "sh", wanted]);
    }
    function take(out) {
        const lines = out.split("\n");
        const tag = lines.shift();
        if (tag !== wanted)
            return;
        const said = lines.map(l => l.trim()).filter(l => l !== "" && !/exchange rates/.test(l));
        // Warnings mean qalc guessed ("hello" as hour × e × litre...); the
        // one about unknowns being real is just how equations read.
        const unsure = said.some(l => l.startsWith("error:") || l.startsWith("warning:") && !l.includes("assumed real"));
        const plain = said.filter(l => !l.startsWith("warning:"));
        let got = null;
        if (!unsure && plain.length > 0) {
            const last = plain[plain.length - 1];
            // One line is "expression = result"; qalc brackets any "=" typed
            // into the expression, so the split is the first one outside
            // brackets and quotes. More lines are a solution, shown whole.
            let at = -1;
            for (let i = 0, depth = 0, quoted = false; plain.length === 1 && i < last.length && at < 0; i++) {
                quoted = last[i] === '"' ? !quoted : quoted;
                depth += quoted ? 0 : last[i] === "(" ? 1 : last[i] === ")" ? -1 : 0;
                if (depth === 0 && !quoted && (last.startsWith(" = ", i) || last.startsWith(" ≈ ", i)))
                    at = i;
            }
            got = {
                text: (at >= 0 ? last.slice(at + 3) : last).replace(/^"(.*)"$/, "$1").replace(/\u2212/g, "-"),
                approx: at >= 0 && last[at + 1] === "≈"
            };
        }
        asked = tag;
        answer = got;
        if (waiting) {
            waiting = false;
            if (got)
                commit(tag, got);
        }
    }
    function commit(sum, got) {
        sums = [{ ask: sum, got: got.text, approx: got.approx }].concat(sums).slice(0, 30);
        copy(got.text);
        open = false;
    }
    Process {
        id: qalc
        stdout: StdioCollector {
            onStreamFinished: root.take(text)
        }
    }
    function copy(text) {
        Quickshell.execDetached(["wl-copy", "--", text]);
    }

    Process {
        id: history
        command: ["cliphist", "list"]
        stdout: StdioCollector {
            onStreamFinished: root.clips = text.split("\n").filter(l => l !== "").slice(0, 300).map(l => {
                const tab = l.indexOf("\t");
                return { id: l.slice(0, tab), text: l.slice(tab + 1) };
            })
        }
    }
    // A copy left waiting is dropped once the calculator is left.
    onModeChanged: {
        waiting = false;
        if (mode === "CLIP" && open)
            history.running = true;
    }
    onOpenChanged: {
        if (!open)
            waiting = false;
        if (mode === "CLIP" && open)
            history.running = true;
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

            readonly property int shownRows: 8
            readonly property var answer: root.mode === "CALC" && root.asked !== "" && root.asked === input.text.trim() ? root.answer : null

            // Every list is rows of { title, note, lit, entry, spark, act }.
            readonly property var rows: {
                const q = input.text;
                if (root.mode === "APPS")
                    return Apps.search(q, 40).map(r => ({
                        title: r.entry.name,
                        note: r.entry.genericName || r.entry.comment,
                        lit: r.lit,
                        entry: r.entry,
                        act: () => Apps.launch(r.entry)
                    }));
                if (root.mode === "CALC")
                    return root.sums.map(s => ({ title: s.ask, note: (s.approx ? "≈ " : "= ") + s.got, act: () => root.copy(s.got) }));
                const needle = q.trim().toLowerCase();
                return root.clips.filter(c => needle === "" || c.text.toLowerCase().includes(needle)).map(c => {
                    const image = c.text.match(/^\[\[ binary data (.*) \]\]$/);
                    return {
                        title: image ? "Image" : c.text.trim(),
                        note: image ? image[1] : "",
                        act: () => Quickshell.execDetached(["sh", "-c", 'cliphist decode "$1" | wl-copy', "sh", c.id])
                    };
                });
            }
            property int sel: 0
            readonly property int at: Math.min(sel, Math.max(0, rows.length - 1))
            // The first row on show: keeps the chosen one in view.
            property int first: 0
            onAtChanged: first = Math.max(Math.min(first, at), at - (root.mode === "CALC" ? calcRows : shownRows) + 1)
            readonly property int calcRows: 6
            readonly property var hit: rows.length > 0 ? rows[at] : null
            // The chosen app's own colour, once its emblem has been drawn.
            property color tint: Theme.mauve
            readonly property color accent: root.mode === "APPS" ? tint : root.mode === "CALC" ? Theme.green : Theme.peach

            function step(by) {
                if (rows.length > 0)
                    sel = (at + by + rows.length) % rows.length;
            }
            function turn(by) {
                const i = root.modes.indexOf(root.mode);
                root.mode = root.modes[(i + by + root.modes.length) % root.modes.length];
                input.text = "";
                sel = 0;
            }
            function enter() {
                if (root.mode === "CALC" && answer !== null) {
                    root.commit(input.text.trim(), answer);
                    return;
                } else if (root.mode === "CALC" && input.text.trim() !== "" && root.asked !== input.text.trim()) {
                    // Still working it out.
                    root.waiting = true;
                    return;
                } else if (hit) {
                    hit.act();
                } else {
                    return;
                }
                root.open = false;
            }

            // Scrim; a click anywhere off the sheet closes.
            Rectangle {
                anchors.fill: parent
                color: Theme.a(Theme.crust, 0.35)
                opacity: sheet.opacity
                MouseArea {
                    anchors.fill: parent
                    onClicked: root.open = false
                }
            }

            Rectangle {
                id: sheet
                x: Math.round((parent.width - width) / 2)
                y: Math.round((parent.height - height) * 0.4)
                width: 940
                height: 468
                radius: 16
                color: Theme.a(Theme.crust, 0.96)
                border.width: 1
                border.color: Theme.a(Theme.text, 0.1)
                transformOrigin: Item.Center

                NumberAnimation on opacity {
                    from: 0
                    to: 1
                    duration: 130
                }
                NumberAnimation on scale {
                    from: 0.97
                    to: 1
                    duration: 160
                    easing.type: Easing.OutCubic
                }
                // Clicks on the sheet are not clicks on the scrim.
                MouseArea {
                    anchors.fill: parent
                }

                // Left: a picture in dots; over its darkened top, the commit
                // streak and half a year of GitHub.
                Item {
                    id: side
                    x: 1
                    y: 1
                    width: 296
                    height: parent.height - 2

                    Art {
                        anchors.fill: parent
                        path: Quickshell.env("DOTSHELL_ART") || Qt.resolvedUrl("art/dragon.jpg").toString()
                        solid: true
                        shade: 0.5
                        radius: sheet.radius - 1
                    }
                    Column {
                        x: 16
                        y: 26
                        spacing: 14
                        // How many days running there has been a commit; the
                        // flame goes cold at none.
                        Row {
                            visible: Github.known
                            spacing: 14
                            DotIcon {
                                anchors.bottom: parent.bottom
                                rows: Icons.flame
                                dot: 3
                                gap: 2
                                color: Github.streak > 0 ? Theme.peach : Theme.overlay0
                                tints: ({ a: Github.streak > 0 ? Theme.yellow : Theme.overlay1 })
                                glow: Github.streak > 0 ? 6 : 0
                            }
                            DotText {
                                anchors.bottom: parent.bottom
                                text: Github.streak
                                dot: 4
                                gap: 2
                                color: Theme.text
                                glow: 6
                            }
                        }
                        // Half a year of GitHub contributions, a column a week.
                        DotGrid {
                            id: graph
                            readonly property var weeks: Github.weeks.slice(-29)
                            visible: Github.known
                            cols: weeks.length
                            dot: 6
                            gap: 3
                            glow: 2
                            ghost: Theme.a(Theme.text, 0.13)
                            cells: {
                                const out = [], strength = [0, 0.38, 0.58, 0.8, 1];
                                for (let d = 0; d < 7; d++)
                                    for (const week of graph.weeks) {
                                        const level = week[d];
                                        out.push(level === undefined ? "" : level === "0" ? null : String(Theme.a(Theme.green, strength[Number(level)])));
                                    }
                                return out;
                            }
                            Component.onCompleted: Github.refresh()
                        }
                    }
                    Rectangle {
                        anchors.right: parent.right
                        width: 1
                        height: parent.height
                        color: Theme.a(Theme.text, 0.08)
                    }
                }

                // Right: what is typed, which list, and the list.
                Item {
                    id: main
                    x: side.width + 1
                    width: parent.width - x
                    height: parent.height

                    DotIcon {
                        id: prompt
                        x: 28
                        y: 32
                        rows: ["#....", ".#...", "..#..", "...#.", "..#..", ".#...", "#...."]
                        color: win.accent
                    }
                    TextInput {
                        id: input
                        x: 56
                        // Centred on the prompt beside it.
                        y: Math.round(prompt.y + prompt.height / 2 - height / 2)
                        width: parent.width - x - 150
                        height: 36
                        clip: true
                        focus: true
                        verticalAlignment: TextInput.AlignVCenter
                        color: Theme.text
                        font.family: Theme.font
                        font.pixelSize: 20
                        selectionColor: Theme.a(Theme.mauve, 0.4)
                        cursorDelegate: Rectangle {
                            width: 2
                            radius: 1
                            color: win.accent
                        }
                        Component.onCompleted: forceActiveFocus()
                        onTextChanged: {
                            win.sel = 0;
                            if (root.mode === "CALC")
                                root.ask(text);
                        }
                        Keys.onPressed: event => {
                            const ctrl = event.modifiers & Qt.ControlModifier;
                            event.accepted = true;
                            if (event.key === Qt.Key_Escape)
                                root.open = false;
                            else if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter)
                                win.enter();
                            else if (event.key === Qt.Key_Down || ctrl && event.key === Qt.Key_N || ctrl && event.key === Qt.Key_J)
                                win.step(1);
                            else if (event.key === Qt.Key_Up || ctrl && event.key === Qt.Key_P || ctrl && event.key === Qt.Key_K)
                                win.step(-1);
                            else if (event.key === Qt.Key_Tab)
                                win.turn(1);
                            else if (event.key === Qt.Key_Backtab)
                                win.turn(-1);
                            else
                                event.accepted = false;
                        }
                    }
                    Row {
                        anchors.right: parent.right
                        anchors.rightMargin: 28
                        y: prompt.y
                        spacing: 22
                        Repeater {
                            model: root.modes
                            DotIcon {
                                id: tab
                                required property string modelData
                                readonly property bool on: modelData === root.mode
                                rows: Icons[modelData.toLowerCase()]
                                color: on ? win.accent : Theme.overlay0
                                glow: on ? Theme.glow : 0
                                MouseArea {
                                    anchors.fill: parent
                                    anchors.margins: -9
                                    onClicked: {
                                        root.mode = tab.modelData;
                                        input.text = "";
                                        win.sel = 0;
                                    }
                                }
                            }
                        }
                    }
                    Rectangle {
                        x: 28
                        y: 76
                        width: parent.width - 56
                        height: 1
                        color: Theme.a(Theme.text, 0.08)
                    }

                    // The calculator's answer, above its past sums.
                    Item {
                        id: result
                        visible: root.mode === "CALC"
                        x: 28
                        y: 92
                        width: parent.width - 56
                        height: visible ? 86 : 0
                        readonly property string shown: win.answer === null ? "" : win.answer.text
                        // Plain text: answers can be long, and may one day
                        // carry units a dot font has no glyphs for.
                        Text {
                            anchors.verticalCenter: parent.verticalCenter
                            width: parent.width
                            elide: Text.ElideRight
                            text: result.shown === "" ? "=" : (win.answer.approx ? "≈ " : "= ") + result.shown
                            color: result.shown === "" ? Theme.surface2 : Theme.green
                            font.family: Theme.font
                            font.pixelSize: 40
                        }
                    }

                    Column {
                        id: list
                        x: 16
                        y: 88 + result.height
                        width: parent.width - 32
                        readonly property int rowHeight: 45
                        readonly property int room: root.mode === "CALC" ? win.calcRows : win.shownRows

                        // Fixed slots, so typing repaints rows rather than
                        // rebuilding them.
                        Repeater {
                            model: win.shownRows
                            Rectangle {
                                id: row
                                required property int index
                                readonly property int rank: win.first + index
                                readonly property var item: index < list.room && win.rows[rank] ? win.rows[rank] : null
                                readonly property bool on: !!item && rank === win.at
                                visible: !!item
                                width: list.width
                                height: list.rowHeight
                                radius: 10
                                color: on ? Theme.a(win.accent, 0.13) : hover.hovered ? Theme.a(Theme.text, 0.04) : "transparent"

                                HoverHandler {
                                    id: hover
                                }
                                MouseArea {
                                    anchors.fill: parent
                                    onClicked: {
                                        win.sel = row.rank;
                                        row.item.act();
                                        root.open = false;
                                    }
                                }
                                // The chosen row's marker.
                                Rectangle {
                                    visible: row.on
                                    x: 0
                                    anchors.verticalCenter: parent.verticalCenter
                                    width: 3
                                    height: 26
                                    radius: 1.5
                                    color: win.accent
                                }

                                Emblem {
                                    id: emblem
                                    visible: root.mode === "APPS"
                                    x: 14
                                    anchors.verticalCenter: parent.verticalCenter
                                    readonly property var app: row.item && row.item.entry ? row.item.entry : null
                                    icon: app ? app.icon : ""
                                    name: app ? app.name : ""
                                    blank: !app
                                    n: 12
                                    pitch: 3
                                    ghost: false
                                    glow: row.on ? 3 : 0
                                    opacity: row.on ? 1 : 0.8
                                }
                                Binding {
                                    when: row.on && root.mode === "APPS"
                                    target: win
                                    property: "tint"
                                    value: emblem.tint
                                }
                                // Other lists count their rows instead.
                                DotText {
                                    visible: root.mode !== "APPS"
                                    x: 16
                                    anchors.verticalCenter: parent.verticalCenter
                                    text: String(row.rank + 1).padStart(2, "0")
                                    color: row.on ? win.accent : Theme.overlay0
                                    glow: row.on ? Theme.glow : 0
                                }

                                Text {
                                    id: title
                                    x: root.mode === "APPS" ? 64 : 60
                                    anchors.verticalCenter: parent.verticalCenter
                                    width: Math.min(implicitWidth, row.width - x - (spark.visible ? 190 : 24) - (note.visible ? 120 : 0))
                                    textFormat: Text.StyledText
                                    elide: Text.ElideRight
                                    maximumLineCount: 1
                                    color: row.on ? Theme.text : Theme.subtext0
                                    font.family: Theme.font
                                    font.pixelSize: 15
                                    // Matched letters take the accent.
                                    text: {
                                        if (!row.item)
                                            return "";
                                        const esc = s => s.replace(/&/g, "&amp;").replace(/</g, "&lt;");
                                        const name = row.item.title.replace(/\s+/g, " ").slice(0, 120), lit = new Set(row.item.lit || []);
                                        if (lit.size === 0)
                                            return esc(name);
                                        return [...name].map((ch, i) => lit.has(i) ? '<font color="' + win.accent + '"><b>' + esc(ch) + "</b></font>" : esc(ch)).join("");
                                    }
                                }
                                Text {
                                    id: note
                                    visible: text !== ""
                                    x: title.x + title.width + 14
                                    anchors.verticalCenter: parent.verticalCenter
                                    width: row.width - x - (spark.visible ? 190 : 24)
                                    elide: Text.ElideRight
                                    maximumLineCount: 1
                                    color: root.mode === "CALC" ? Theme.green : Theme.overlay1
                                    font.family: Theme.font
                                    font.pixelSize: root.mode === "CALC" ? 16 : 13
                                    text: row.item ? row.item.note || "" : ""
                                }
                                // Two weeks of launches; today at the right.
                                DotGrid {
                                    id: spark
                                    visible: root.mode === "APPS" && !!row.item
                                    anchors.right: parent.right
                                    anchors.rightMargin: 20
                                    anchors.verticalCenter: parent.verticalCenter
                                    cols: 14
                                    dot: 4
                                    gap: 3
                                    glow: row.on ? 3 : 0
                                    cells: {
                                        if (!visible || !row.item.entry)
                                            return [];
                                        const days = Apps.days(row.item.entry.id).slice(-14), most = Math.max(1, ...days);
                                        return days.map(n => n > 0 ? String(Theme.a(row.on ? win.accent : Theme.text, 0.3 + 0.7 * n / most)) : null);
                                    }
                                }
                            }
                        }
                    }

                    // How far down the list the rows on show are.
                    Rectangle {
                        visible: win.rows.length > list.room
                        anchors.right: parent.right
                        anchors.rightMargin: 6
                        width: 2
                        radius: 1
                        color: Theme.a(Theme.text, 0.22)
                        height: Math.max(18, list.room * list.rowHeight * list.room / win.rows.length)
                        y: list.y + (list.room * list.rowHeight - height) * win.first / Math.max(1, win.rows.length - list.room)
                    }
                }
            }
        }
    }
}
