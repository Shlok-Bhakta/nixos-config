import QtQuick
import "Draw.js" as Draw

// An icon from Icons.js. `tints` recolours the lettered slots, e.g.
// { a: Theme.green }; anything not listed uses `color`.
Item {
    id: root
    property var rows: []
    property real dot: 2
    property real gap: 1
    property color color: Theme.subtext1
    property var tints: ({})
    property var glows: ({})
    property real glow: Theme.glow

    readonly property real pitch: dot + gap
    implicitWidth: rows.length ? rows[0].length * pitch - gap : 0
    implicitHeight: rows.length * pitch - gap

    onRowsChanged: root.repaint()
    onColorChanged: root.repaint()
    onTintsChanged: root.repaint()
    onGlowChanged: root.repaint()

    // In a closed panel a change waits until the dots are seen again: a
    // hidden panel in a shown window would otherwise still repaint.
    property bool _stale: false
    function repaint() {
        if (visible)
            canvas.requestPaint();
        else
            _stale = true;
    }
    onVisibleChanged: if (visible && _stale) {
        _stale = false;
        canvas.requestPaint();
    }

    Canvas {
        id: canvas
        readonly property int pad: Math.ceil(root.glow * 2) + 4
        x: -pad
        y: -pad
        width: Math.ceil(root.implicitWidth) + 2 * pad
        height: Math.ceil(root.implicitHeight) + 2 * pad
        onPaint: {
            var ctx = getContext("2d");
            ctx.reset();
            var slots = {};
            for (var y = 0; y < root.rows.length; y++)
                for (var x = 0; x < root.rows[y].length; x++) {
                    var k = root.rows[y][x];
                    if (k === ".")
                        continue;
                    (slots[k] = slots[k] || []).push([pad + x * root.pitch, pad + y * root.pitch]);
                }
            for (var s in slots) {
                var group = {};
                group[root.tints[s] !== undefined ? root.tints[s] : root.color] = slots[s];
                Draw.paint(ctx, group, root.dot, root.glows[s] !== undefined ? root.glows[s] : root.glow, 1);
            }
        }
    }
}
