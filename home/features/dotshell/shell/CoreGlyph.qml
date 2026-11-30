import QtQuick

// The bar's processor glyph: one dot per thread in two rows, brighter with
// load, peach then red when a thread is pinned.
DotGrid {
    id: root
    readonly property var levels: Machine.coreLevels
    // Past 64 threads neighbours share a dot, showing the busiest.
    readonly property int share: Math.max(1, Math.ceil(levels.length / 64))
    readonly property int count: Math.ceil(levels.length / share)
    readonly property var tints: [null, Theme.a(Theme.mauve, 0.35), Theme.a(Theme.mauve, 0.6), Theme.mauve, Theme.peach, Theme.red]

    cols: Math.max(1, Math.min(16, Math.ceil(count / 2)))
    dot: 3
    gap: 1
    cells: {
        const out = [];
        for (let i = 0; i < count; i++)
            out.push(tints[Math.max(...levels.slice(i * share, (i + 1) * share))]);
        // An odd count leaves a hole, not a thread that is not there.
        while (out.length % cols)
            out.push("");
        return out;
    }
}
