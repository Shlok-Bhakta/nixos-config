import QtQuick
import QtQuick.Layouts

Panel {
    id: root

    // 380px between the margins: 32 dots of 8 + 4, or 63 of 4 + 2.
    readonly property bool hasBattery: Machine.battery >= 0
    readonly property bool hasBacklight: Machine.brightness >= 0
    readonly property var failed: Machine.units.filter(u => u.active === "failed")

    onShowingChanged: {
        Machine.watchers += showing ? 1 : -1;
        if (showing)
            Machine.refreshUnits();
    }
    Component.onDestruction: if (showing) Machine.watchers--

    function span(seconds) {
        const m = Math.floor(seconds / 60), h = Math.floor(m / 60), d = Math.floor(h / 24);
        return d > 0 ? d + "D " + h % 24 + "H" : h >= 10 ? h + "H" : h > 0 ? h + "H " + m % 60 + "M" : m + "M";
    }
    function gb(kb) {
        return kb / 1048576;
    }

    // Columns filled from the bottom, the top dot of each brighter. A
    // negative value leaves its column dark.
    function bars(values, cols, rows, tint) {
        const out = new Array(cols * rows).fill(null), body = Theme.a(tint, 0.45);
        const skip = cols - values.length;
        for (let c = Math.max(0, skip); c < cols; c++) {
            const v = values[c - skip];
            if (v < 0)
                continue;
            const h = Math.max(1, Math.min(rows, Math.round(v * rows)));
            for (let k = 1; k <= h; k++)
                out[(rows - k) * cols + c] = k === h ? tint : body;
        }
        return out;
    }

    component Label: Section {
        color: Theme.overlay1
        Layout.topMargin: 4
    }

    Section {
        title: "SYSTEM"
        DotText { text: "UP " + root.span(Machine.uptime); color: Theme.overlay1 }
    }

    Label {
        title: "CPU"
        DotText { visible: Machine.temp >= 0; text: Math.round(Machine.temp) + "°"; color: Theme.overlay1 }
        DotText { text: Math.round(Machine.load * 100) + "%"; color: Theme.mauve }
    }
    DotGrid {
        cols: Machine.span
        cells: root.bars(Machine.history, Machine.span, 7, Theme.mauve)
    }

    Label {
        title: "MEMORY"
        DotText { text: root.gb(Machine.mem.apps).toFixed(1) + " / " + Math.round(root.gb(Machine.mem.total)); color: Theme.subtext1 }
    }
    // The map: every dot is 1/192 of memory. Programs, then cache, then free;
    // swap in use gets a row of its own.
    DotGrid {
        cols: 32
        dot: 8
        gap: 4
        cells: {
            const m = Machine.mem, n = 192, out = [];
            const apps = m.total > 0 ? Math.round(m.apps / m.total * n) : 0;
            const held = m.total > 0 ? Math.round((m.apps + m.cache) / m.total * n) : 0;
            for (let i = 0; i < n; i++)
                out.push(i < apps ? Theme.mauve : i < held ? Theme.overlay0 : null);
            if (m.swapUsed > 0) {
                const swap = Math.max(1, Math.round(m.swapUsed / m.swapTotal * cols));
                for (let i = 0; i < cols; i++)
                    out.push(i < swap ? Theme.peach : null);
            }
            return out;
        }
    }

    Label {
        visible: root.hasBattery
        title: "BATTERY"
        DotText { visible: Machine.batteryTime > 0; text: root.span(Machine.batteryTime); color: Theme.overlay1 }
        DotText {
            text: Math.round(Machine.battery * 100) + "%"
            color: Machine.battery <= 0.2 && !Machine.charging ? Theme.red : Theme.green
        }
    }
    DotGrid {
        visible: root.hasBattery
        cols: 60
        // Read only while shown; the history changes every five minutes.
        cells: visible ? root.bars(Machine.batteryHistory.length ? Machine.batterySeries(cols) : [], cols, 5, Theme.green) : []
    }

    Label {
        visible: root.hasBacklight
        title: "BRIGHTNESS"
        DotText { text: Math.round(Machine.brightness * 100).toString(); color: Theme.yellow }
    }
    DotMeter {
        visible: root.hasBacklight
        level: Machine.brightness
        total: 32
        dot: 8
        gap: 4
        color: Theme.yellow
        interactive: true
        onMoved: value => Machine.setBrightness(value)
    }

    // The wall: one dot per systemd service, green while it runs, faint
    // when stopped or done (a one-shot that exited), yellow while starting,
    // red when it failed. Failed ones sit
    // on a second grid so only they bloom.
    Label {
        visible: Machine.units.length > 0
        title: "SERVICES"
        DotText {
            text: Machine.units.filter(u => u.sub === "running").length + " ON"
            color: Theme.overlay1
        }
    }
    DotGrid {
        id: wall
        visible: Machine.units.length > 0
        cols: 63
        glow: 0
        cells: Machine.units.map(u => u.sub === "running" ? Theme.a(Theme.green, 0.5)
            : u.active === "failed" ? ""
            : u.active === "inactive" || u.active === "active" ? null : Theme.yellow)
        DotGrid {
            cols: wall.cols
            glow: Theme.hot
            cells: Machine.units.map(u => u.active === "failed" ? Theme.red : "")
        }
    }
    Footer {
        visible: Machine.units.length > 0
        ColumnLayout {
            spacing: 6
            Repeater {
                // 18 characters fit on a line; a longer name gets its own.
                model: {
                    const names = root.failed.map(u => u.name.replace(/\.service$/, ""));
                    if (!names.length)
                        return ["NONE FAILED"];
                    const head = names.length + " FAILED:";
                    const lines = (head + " " + names[0]).length <= 18 ? [head + " " + names.shift()] : [head];
                    for (const name of names.slice(0, 3))
                        lines.push(name.slice(0, 18));
                    if (names.length > 3)
                        lines.push("+" + (names.length - 3) + " MORE");
                    return lines;
                }
                DotText {
                    required property string modelData
                    text: modelData
                    color: root.failed.length ? Theme.red : Theme.overlay1
                }
            }
        }
    }
}
