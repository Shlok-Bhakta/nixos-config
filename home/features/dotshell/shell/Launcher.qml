import Quickshell
import Quickshell.Hyprland
import Quickshell.Io
import Quickshell.Wayland
import QtQuick
import "Icons.js" as Icons
import "Emoji.js" as Emoji

// The launcher: a floating sheet with a pane down its left side and a list
// on its right. Five lists share it: apps, a calculator, the clipboard
// history, emoji and the power menu. The left pane shows a dot picture, or
// whatever is chosen when there is more of it to see: a copied picture, a
// long clip, the emoji at size.
Scope {
    id: root

    property bool open: false
    property var screen: null
    readonly property var modes: ["APPS", "CALC", "CLIP", "EMOJI", "POWER"]
    property string mode: "APPS"

    // Sums worked out since the shell started, newest first.
    property var sums: []
    // Clipboard history as [{ id, text, image }], read when the list is shown.
    property var clips: []

    function show(as) {
        const monitor = Hyprland.focusedMonitor;
        screen = Quickshell.screens.find(s => monitor && s.name === monitor.name) || Quickshell.screens[0];
        Ui.close();
        mode = modes.find(m => m === String(as).toUpperCase()) || "APPS";
        open = true;
    }

    // `qs -c dotshell ipc call launcher toggle`, or `launcher mode clip` to
    // open straight into one list (a second press of the same key closes).
    IpcHandler {
        target: "launcher"
        function toggle(): void {
            if (root.open)
                root.open = false;
            else
                root.show("APPS");
        }
        function mode(name: string): void {
            if (root.open && root.mode === String(name).toUpperCase())
                root.open = false;
            else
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
                text: (at >= 0 ? last.slice(at + 3) : last).replace(/^"(.*)"$/, "$1").replace(/−/g, "-"),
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

    // ---- clipboard ------------------------------------------------------
    // Copied pictures are decoded once into the runtime directory, so the
    // list can show them; files for entries no longer in the history go.
    readonly property string thumbDir: (Quickshell.env("XDG_RUNTIME_DIR") || "/tmp") + "/dotshell-clips"
    // Ids whose picture is decoded and complete on disk; only these get a
    // URL, so an image never opens a file that is missing or half written.
    property var thumbsReady: ({})

    Process {
        id: history
        command: ["cliphist", "list"]
        stdout: StdioCollector {
            onStreamFinished: {
                root.clips = text.split("\n").filter(l => l !== "").slice(0, 300).map(l => {
                    const tab = l.indexOf("\t"), body = l.slice(tab + 1);
                    // "[[ binary data 170 KiB png 1920x1080 ]]"
                    const m = body.match(/^\[\[ binary data (\S+ \S+) (\S+)(?: (\d+)x(\d+))? \]\]$/);
                    return {
                        id: l.slice(0, tab),
                        text: body,
                        image: m ? { size: m[1], kind: m[2].toUpperCase(), w: Number(m[3] || 0), h: Number(m[4] || 0) } : null
                    };
                });
                const ids = root.clips.filter(c => c.image).slice(0, 80).map(c => c.id);
                thumbs.exec(["sh", "-c", 'dir=$1; shift; mkdir -p "$dir"; '
                    + 'for f in "$dir"/*.img; do [ -e "$f" ] || continue; id=${f##*/}; id=${id%.img}; '
                    + 'case " $* " in *" $id "*) ;; *) rm -f "$f" ;; esac; done; '
                    + 'for id in "$@"; do [ -s "$dir/$id.img" ] || { cliphist decode "$id" > "$dir/$id.tmp" 2>/dev/null </dev/null && mv -f "$dir/$id.tmp" "$dir/$id.img"; rm -f "$dir/$id.tmp"; }; '
                    + '[ -s "$dir/$id.img" ] && echo "$id"; done', "sh", root.thumbDir].concat(ids));
            }
        }
    }
    Process {
        id: thumbs
        stdout: StdioCollector {
            onStreamFinished: {
                const ready = {};
                for (const id of text.split("\n"))
                    if (id !== "")
                        ready[id] = true;
                root.thumbsReady = ready;
            }
        }
    }
    // The list only has the first hundred characters of each clip; the
    // chosen one is decoded whole for the left pane.
    property string peekWant: ""
    property string peekFor: ""
    property string peekText: ""
    function peek(id) {
        if (id === peekWant)
            return;
        peekWant = id;
        // The reply opens with the id it answers, so a late one is dropped.
        peeker.exec(["sh", "-c", 'printf "%s\\n" "$1"; exec cliphist decode "$1" </dev/null', "sh", id]);
    }
    Process {
        id: peeker
        stdout: StdioCollector {
            onStreamFinished: {
                const cut = text.indexOf("\n");
                if (cut < 0 || text.slice(0, cut) !== root.peekWant)
                    return;
                root.peekText = text.slice(cut + 1, cut + 1 + 6000);
                root.peekFor = root.peekWant;
            }
        }
    }
    function thumb(clip) {
        return clip.image && thumbsReady[clip.id] ? "file://" + thumbDir + "/" + clip.id + ".img" : "";
    }

    // ---- emoji ----------------------------------------------------------
    // char -> { n: picks, t: last pick (unix seconds) }; the most recent
    // lead the grid before any search.
    property var emojiUse: ({})
    FileView {
        id: emojiFile
        path: Quickshell.statePath("emoji.json")
        printErrors: false
        onLoaded: {
            try {
                root.emojiUse = JSON.parse(text());
            } catch (e) {}
        }
    }
    function emojiSearch(query) {
        const words = query.trim().toLowerCase().split(/\s+/).filter(w => w !== "");
        if (words.length === 0) {
            const recent = Object.keys(emojiUse).sort((a, b) => emojiUse[b].t - emojiUse[a].t).slice(0, 26);
            const known = new Set(recent);
            const byChar = {};
            for (const e of Emoji.list)
                byChar[e[0]] = e;
            return recent.filter(c => byChar[c]).map(c => byChar[c]).concat(Emoji.list.filter(e => !known.has(e[0])));
        }
        // Every word must match; a name that starts with the first word
        // beats one that only contains it, and keywords come last.
        const hits = [];
        for (const e of Emoji.list) {
            let score = 0;
            for (const w of words) {
                const at = e[1].indexOf(w);
                if (at === 0)
                    score += 0;
                else if (at > 0 && e[1][at - 1] === " ")
                    score += 1;
                else if (at > 0)
                    score += 2;
                else if (e[2].indexOf(w) >= 0)
                    score += 3;
                else {
                    score = -1;
                    break;
                }
            }
            if (score >= 0)
                hits.push([score, (emojiUse[e[0]] || { n: 0 }).n, e]);
        }
        hits.sort((a, b) => a[0] - b[0] || b[1] - a[1]);
        return hits.map(h => h[2]);
    }
    // Put it on the clipboard and type it into the window underneath once
    // the launcher has given focus back.
    function pickEmoji(e) {
        const use = Object.assign({}, emojiUse);
        use[e] = { n: (use[e] ? use[e].n : 0) + 1, t: Math.floor(Date.now() / 1000) };
        emojiUse = use;
        emojiFile.setText(JSON.stringify(use));
        Quickshell.execDetached(["sh", "-c", 'printf %s "$1" | wl-copy; sleep 0.2; command -v wtype >/dev/null && wtype -- "$1"', "sh", e]);
    }

    // ---- power ----------------------------------------------------------
    readonly property var powerRows: [
        { title: "Lock", note: "Super Ctrl Q", icon: Icons.lock, act: () => Quickshell.execDetached(["sh", "-c", "playerctl --all-players pause; dotshell-lock"]) },
        { title: "Suspend", note: "", icon: Icons.moon, act: () => Quickshell.execDetached(["systemctl", "suspend"]) },
        { title: "Log out", note: "Super Ctrl Shift E", icon: Icons.logout, act: () => Hyprland.dispatch("hl.dsp.exit()") },
        { title: "Restart", note: "", icon: Icons.reboot, act: () => Quickshell.execDetached(["systemctl", "reboot"]) },
        { title: "Shut down", note: "", icon: Icons.power, act: () => Quickshell.execDetached(["systemctl", "poweroff"]) },
        { title: "Hibernate", note: "", icon: Icons.snow, act: () => Quickshell.execDetached(["systemctl", "hibernate"]) }
    ]

    // A copy left waiting is dropped once the calculator is left.
    onModeChanged: {
        waiting = false;
        if (mode === "CLIP" && open)
            history.running = true;
    }
    onOpenChanged: {
        if (!open) {
            waiting = false;
            peekWant = peekFor = peekText = "";
        }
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

            readonly property bool grid: root.mode === "EMOJI"
            readonly property int shownRows: 10
            readonly property int calcRows: 8
            // The emoji grid.
            readonly property int gridCols: 13
            readonly property int gridRows: 8
            // How many entries fit on the sheet at once in this list.
            readonly property int room: grid ? gridCols * gridRows : root.mode === "CALC" ? calcRows : shownRows
            readonly property var answer: root.mode === "CALC" && root.asked !== "" && root.asked === input.text.trim() ? root.answer : null

            // Every list is rows of { title, note, lit, entry, image, glyph,
            // icon, act }.
            readonly property var rows: {
                const q = input.text;
                if (root.mode === "APPS")
                    return Apps.search(q, 60).map(r => ({
                        title: r.entry.name,
                        note: r.entry.genericName || r.entry.comment,
                        lit: r.lit,
                        entry: r.entry,
                        act: () => Apps.launch(r.entry)
                    }));
                if (root.mode === "CALC")
                    return root.sums.map(s => ({ title: s.ask, note: (s.approx ? "≈ " : "= ") + s.got, act: () => root.copy(s.got) }));
                if (root.mode === "EMOJI")
                    return root.emojiSearch(q).map(e => ({ title: e[1], note: e[2], glyph: e[0], act: () => root.pickEmoji(e[0]) }));
                if (root.mode === "POWER") {
                    const needle = q.trim().toLowerCase();
                    return root.powerRows.filter(r => r.title.toLowerCase().includes(needle));
                }
                const needle = q.trim().toLowerCase();
                return root.clips.filter(c => needle === "" || (c.image ? "image picture screenshot " + c.image.kind.toLowerCase() : c.text.toLowerCase()).includes(needle)).map(c => ({
                    title: c.image ? "Picture" : c.text.trim(),
                    clipId: c.image ? "" : c.id,
                    note: c.image ? [c.image.kind, c.image.w ? c.image.w + "×" + c.image.h : "", c.image.size].filter(s => s !== "").join("  ·  ") : "",
                    image: root.thumb(c),
                    act: () => Quickshell.execDetached(["sh", "-c", 'cliphist decode "$1" | wl-copy', "sh", c.id])
                }));
            }
            property int sel: 0
            readonly property int at: Math.min(sel, Math.max(0, rows.length - 1))
            // The first entry on show: keeps the chosen one in view. In the
            // grid it is always the start of a row.
            property int first: 0
            onAtChanged: keep()
            onRoomChanged: keep()
            function keep() {
                if (grid) {
                    const row = Math.floor(at / gridCols), top = Math.floor(first / gridCols);
                    first = Math.max(Math.min(top, row), row - gridRows + 1) * gridCols;
                } else {
                    first = Math.max(Math.min(first, at), at - room + 1);
                }
            }
            readonly property var hit: rows.length > 0 ? rows[at] : null
            // The chosen app's own colour, once its emblem has been drawn.
            property color tint: Theme.mauve
            readonly property color accent: ({ APPS: tint, CALC: Theme.green, CLIP: Theme.peach, EMOJI: Theme.yellow, POWER: Theme.red })[root.mode]

            function step(by) {
                if (rows.length > 0)
                    sel = grid ? Math.max(0, Math.min(rows.length - 1, at + by)) : (at + by + rows.length) % rows.length;
            }
            function turn(by) {
                const i = root.modes.indexOf(root.mode);
                pick(root.modes[(i + by + root.modes.length) % root.modes.length]);
            }
            function pick(mode) {
                if (root.mode === mode)
                    fresh();
                root.mode = mode;
            }
            // Any change of list (a tab, Tab, or a keybind while open), or a
            // click on the list's own tab, starts it with nothing typed.
            function fresh() {
                input.text = "";
                sel = 0;
                first = 0;
            }
            Connections {
                target: root
                function onModeChanged() {
                    win.fresh();
                }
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
                    run(hit);
                }
            }
            // Do what a row means, then close (the closures live in this
            // window, so they run before it goes).
            function run(item) {
                item.act();
                root.open = false;
            }
            onHitChanged: {
                if (root.mode === "CLIP" && hit && hit.clipId)
                    root.peek(hit.clipId);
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
                width: Math.min(1080, parent.width - 48)
                height: 576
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
                // streak and half a year of GitHub. Covered by a closer look
                // at the chosen entry when it has one.
                Item {
                    id: side
                    x: 1
                    y: 1
                    width: 320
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
                        visible: !look.visible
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
                            readonly property var weeks: Github.weeks.slice(-31)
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

                    // The closer look: a copied picture, a clip in full, or
                    // the emoji at size with its name.
                    Item {
                        id: look
                        readonly property var item: win.hit
                        readonly property string image: item && item.image ? item.image : ""
                        // A text clip in full, once decoded, when there is
                        // more of it than the row can show.
                        readonly property string full: item && item.clipId && item.clipId === root.peekFor && (root.peekText.length > 60 || root.peekText.trim().includes("\n")) ? root.peekText : ""
                        readonly property string glyph: item && item.glyph ? item.glyph : ""
                        anchors.fill: parent
                        visible: image !== "" || full !== "" || glyph !== ""

                        // The sheet's own colour, square on the right where
                        // the pane meets the list.
                        Rectangle {
                            anchors.fill: parent
                            radius: sheet.radius - 1
                            color: Theme.a(Theme.mantle, look.glyph !== "" ? 0.82 : 0.97)
                        }
                        Rectangle {
                            anchors.right: parent.right
                            width: sheet.radius
                            height: parent.height
                            color: Theme.a(Theme.mantle, look.glyph !== "" ? 0.82 : 0.97)
                        }

                        Image {
                            id: picture
                            visible: look.image !== ""
                            x: 16
                            y: 16
                            width: parent.width - 32
                            height: parent.height - 64
                            source: look.image
                            asynchronous: true
                            fillMode: Image.PreserveAspectFit
                            sourceSize.width: 2 * width
                            smooth: true
                            mipmap: true
                        }
                        Text {
                            visible: look.image !== ""
                            anchors.bottom: parent.bottom
                            anchors.bottomMargin: 20
                            x: 16
                            width: parent.width - 32
                            horizontalAlignment: Text.AlignHCenter
                            elide: Text.ElideRight
                            text: look.item && look.item.note ? look.item.note : ""
                            color: Theme.overlay1
                            font.family: Theme.font
                            font.pixelSize: 12
                        }

                        Text {
                            visible: look.full !== ""
                            x: 20
                            y: 20
                            width: parent.width - 40
                            height: parent.height - 40
                            text: look.full.slice(0, 4000)
                            textFormat: Text.PlainText
                            wrapMode: Text.WrapAnywhere
                            elide: Text.ElideRight
                            color: Theme.subtext1
                            font.family: Theme.font
                            font.pixelSize: 13
                            lineHeight: 1.15
                        }

                        Column {
                            visible: look.glyph !== ""
                            anchors.centerIn: parent
                            width: parent.width - 40
                            spacing: 14
                            Text {
                                anchors.horizontalCenter: parent.horizontalCenter
                                text: look.glyph
                                font.pixelSize: 112
                                renderType: Text.NativeRendering
                            }
                            Text {
                                width: parent.width
                                horizontalAlignment: Text.AlignHCenter
                                wrapMode: Text.Wrap
                                text: look.item ? look.item.title : ""
                                color: Theme.text
                                font.family: Theme.font
                                font.pixelSize: 16
                            }
                            Text {
                                width: parent.width
                                horizontalAlignment: Text.AlignHCenter
                                wrapMode: Text.Wrap
                                maximumLineCount: 3
                                elide: Text.ElideRight
                                text: look.item && look.item.note ? look.item.note : ""
                                color: Theme.overlay1
                                font.family: Theme.font
                                font.pixelSize: 12
                            }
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

                    // The wheel walks the list (a row of the grid at a time).
                    WheelHandler {
                        acceptedDevices: PointerDevice.Mouse | PointerDevice.TouchPad
                        property real turned: 0
                        onWheel: event => {
                            turned += event.angleDelta.y;
                            while (Math.abs(turned) >= 120) {
                                win.step((turned > 0 ? -1 : 1) * (win.grid ? win.gridCols : 1));
                                turned -= turned > 0 ? 120 : -120;
                            }
                        }
                    }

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
                        width: parent.width - x - 230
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
                            win.first = 0;
                            if (root.mode === "CALC")
                                root.ask(text);
                        }
                        Keys.onPressed: event => {
                            const ctrl = event.modifiers & Qt.ControlModifier;
                            const down = win.grid ? win.gridCols : 1;
                            event.accepted = true;
                            if (event.key === Qt.Key_Escape)
                                root.open = false;
                            else if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter)
                                win.enter();
                            else if (event.key === Qt.Key_Down || ctrl && event.key === Qt.Key_N || ctrl && event.key === Qt.Key_J)
                                win.step(down);
                            else if (event.key === Qt.Key_Up || ctrl && event.key === Qt.Key_P || ctrl && event.key === Qt.Key_K)
                                win.step(-down);
                            else if (win.grid && (event.key === Qt.Key_Right || ctrl && event.key === Qt.Key_L))
                                win.step(1);
                            else if (win.grid && (event.key === Qt.Key_Left || ctrl && event.key === Qt.Key_H))
                                win.step(-1);
                            else if (event.key === Qt.Key_PageDown)
                                win.step(win.room);
                            else if (event.key === Qt.Key_PageUp)
                                win.step(-win.room);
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
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: win.pick(tab.modelData)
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

                    // The calculator's answer, above its past sums. Enter
                    // copies it; a past sum copies its answer when chosen.
                    Item {
                        id: result
                        visible: root.mode === "CALC"
                        x: 28
                        y: 92
                        width: parent.width - 56
                        height: visible ? 86 : 0
                        readonly property string shown: win.answer === null ? "" : win.answer.text
                        // Plain text: answers can be long, and carry units
                        // and currencies a dot font has no glyphs for.
                        Text {
                            anchors.verticalCenter: parent.verticalCenter
                            width: parent.width - copyHint.width - 16
                            elide: Text.ElideRight
                            text: result.shown === "" ? "=" : (win.answer.approx ? "≈ " : "= ") + result.shown
                            color: result.shown === "" ? Theme.surface2 : Theme.green
                            font.family: Theme.font
                            font.pixelSize: 40
                        }
                        Text {
                            id: copyHint
                            visible: result.shown !== ""
                            anchors.right: parent.right
                            anchors.verticalCenter: parent.verticalCenter
                            text: "⏎ copy"
                            color: Theme.overlay1
                            font.family: Theme.font
                            font.pixelSize: 12
                        }
                    }

                    Column {
                        id: list
                        visible: !win.grid
                        x: 16
                        y: 88 + result.height
                        width: parent.width - 32
                        readonly property int rowHeight: 45

                        // Fixed slots, so typing repaints rows rather than
                        // rebuilding them.
                        Repeater {
                            model: win.shownRows
                            Rectangle {
                                id: row
                                required property int index
                                readonly property int rank: win.first + index
                                readonly property var item: !win.grid && index < win.room && win.rows[rank] ? win.rows[rank] : null
                                readonly property bool on: !!item && rank === win.at
                                readonly property bool counted: root.mode === "CALC" || root.mode === "CLIP"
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
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: {
                                        win.sel = row.rank;
                                        win.run(row.item);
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
                                // The calculator and clipboard count their
                                // rows, right-aligned in room for three digits.
                                DotText {
                                    visible: row.counted
                                    x: 16 + 56 - implicitWidth
                                    anchors.verticalCenter: parent.verticalCenter
                                    text: String(row.rank + 1).padStart(2, "0")
                                    color: row.on ? win.accent : Theme.overlay0
                                    glow: row.on ? Theme.glow : 0
                                }
                                // Power actions show what they do.
                                DotIcon {
                                    visible: root.mode === "POWER"
                                    x: 22
                                    anchors.verticalCenter: parent.verticalCenter
                                    rows: row.item && row.item.icon ? row.item.icon : []
                                    dot: 2
                                    color: row.on ? win.accent : Theme.overlay1
                                    glow: row.on ? Theme.glow : 0
                                }
                                // A copied picture, small.
                                Rectangle {
                                    id: thumb
                                    visible: !!row.item && !!row.item.image
                                    x: 88
                                    anchors.verticalCenter: parent.verticalCenter
                                    width: 56
                                    height: 34
                                    radius: 5
                                    color: Theme.surface0
                                    clip: true
                                    Image {
                                        anchors.fill: parent
                                        source: thumb.visible ? row.item.image : ""
                                        asynchronous: true
                                        fillMode: Image.PreserveAspectCrop
                                        sourceSize.height: 68
                                    }
                                }

                                Text {
                                    id: title
                                    x: root.mode === "APPS" ? 64 : row.counted ? (thumb.visible ? 156 : 88) : 56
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
                                        const name = row.item.title.replace(/\s+/g, " ").slice(0, 160), lit = new Set(row.item.lit || []);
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
                                    horizontalAlignment: root.mode === "POWER" ? Text.AlignRight : Text.AlignLeft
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
                                        if (!visible || !row.item || !row.item.entry)
                                            return [];
                                        const days = Apps.days(row.item.entry.id).slice(-14), most = Math.max(1, ...days);
                                        return days.map(n => n > 0 ? String(Theme.a(row.on ? win.accent : Theme.text, 0.3 + 0.7 * n / most)) : null);
                                    }
                                }
                            }
                        }
                    }

                    // Emoji, a grid of them; the chosen one shows at size on
                    // the left. Enter types it and copies it.
                    Grid {
                        id: emojiGrid
                        visible: win.grid
                        readonly property int cell: Math.floor((parent.width - 40) / win.gridCols)
                        x: Math.round((parent.width - columns * cell) / 2)
                        y: 92
                        columns: win.gridCols
                        Repeater {
                            model: win.gridCols * win.gridRows
                            Rectangle {
                                id: tile
                                required property int index
                                readonly property int rank: win.first + index
                                readonly property var item: win.grid && win.rows[rank] ? win.rows[rank] : null
                                readonly property bool on: !!item && rank === win.at
                                width: emojiGrid.cell
                                height: 54
                                radius: 10
                                color: on ? Theme.a(win.accent, 0.16) : tileHover.hovered && item ? Theme.a(Theme.text, 0.05) : "transparent"
                                border.width: on ? 1 : 0
                                border.color: Theme.a(win.accent, 0.5)
                                HoverHandler {
                                    id: tileHover
                                }
                                Text {
                                    anchors.centerIn: parent
                                    text: tile.item ? tile.item.glyph : ""
                                    font.pixelSize: 30
                                    renderType: Text.NativeRendering
                                }
                                MouseArea {
                                    anchors.fill: parent
                                    enabled: !!tile.item
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: {
                                        win.sel = tile.rank;
                                        win.run(tile.item);
                                    }
                                }
                            }
                        }
                    }

                    // How far down the list the entries on show are.
                    Rectangle {
                        readonly property int total: win.grid ? Math.ceil(win.rows.length / win.gridCols) : win.rows.length
                        readonly property int fits: win.grid ? win.gridRows : win.room
                        readonly property int shownFrom: win.grid ? win.first / win.gridCols : win.first
                        readonly property real span: win.grid ? win.gridRows * 54 : win.room * list.rowHeight
                        readonly property real origin: win.grid ? emojiGrid.y : list.y
                        visible: total > fits
                        anchors.right: parent.right
                        anchors.rightMargin: 6
                        width: 2
                        radius: 1
                        color: Theme.a(Theme.text, 0.22)
                        height: Math.max(18, span * fits / Math.max(1, total))
                        y: origin + (span - height) * shownFrom / Math.max(1, total - fits)
                    }
                }
            }
        }
    }
}
