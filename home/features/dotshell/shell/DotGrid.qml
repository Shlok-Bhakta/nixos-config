import QtQuick
import "Draw.js" as Draw

// A grid of dots for data glyphs. `cells` is row by row, `cols` wide: a colour
// lights a dot, null leaves a faint ghost dot, "" leaves a hole.
Item {
    id: root
    property int cols: 1
    property var cells: []
    property real dot: 4
    property real gap: 2
    property real glow: Theme.glow
    property color ghost: Theme.a(Theme.text, 0.07)

    readonly property real pitch: dot + gap
    readonly property int rows: Math.ceil(cells.length / Math.max(1, cols))
    implicitWidth: cols * pitch - gap
    implicitHeight: Math.max(0, rows * pitch - gap)

    onCellsChanged: canvas.requestPaint()
    onColsChanged: canvas.requestPaint()
    onGhostChanged: canvas.requestPaint()

    Canvas {
        id: canvas
        readonly property int pad: Math.ceil(root.glow * 2) + 2
        x: -pad
        y: -pad
        width: Math.ceil(root.implicitWidth) + 2 * pad
        height: Math.ceil(root.implicitHeight) + 2 * pad
        onPaint: {
            var ctx = getContext("2d");
            ctx.reset();
            var lit = {}, faint = [];
            for (var i = 0; i < root.cells.length; i++) {
                var c = root.cells[i];
                if (c === "")
                    continue;
                var at = [pad + (i % root.cols) * root.pitch, pad + Math.floor(i / root.cols) * root.pitch];
                if (c === null || c === undefined)
                    faint.push(at);
                else
                    (lit[c] = lit[c] || []).push(at);
            }
            var g = {};
            g[root.ghost] = faint;
            Draw.paint(ctx, g, root.dot, 0, 1);
            Draw.paint(ctx, lit, root.dot, root.glow, 1);
        }
    }
}
