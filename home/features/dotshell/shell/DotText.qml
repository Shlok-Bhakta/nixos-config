import QtQuick
import "Glyphs.js" as Glyphs
import "Draw.js" as Draw

// Text as a dot matrix. Upper-case only; each glyph is 5 dots wide on a
// 7-column cell and 8 rows tall.
Item {
    id: root
    property string text: ""
    property real dot: 2
    property real gap: 1
    property color color: Theme.text
    property real glow: Theme.glow
    property int passes: 1

    readonly property real pitch: dot + gap
    readonly property string shown: text.toUpperCase()
    implicitWidth: shown.length > 0 ? (shown.length * 7 - 2) * pitch - gap : 0
    implicitHeight: 8 * pitch - gap

    onShownChanged: root.repaint()
    onColorChanged: root.repaint()
    onGlowChanged: root.repaint()
    onPassesChanged: root.repaint()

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
        readonly property int pad: Math.ceil(root.glow * 2) + 1
        x: -pad
        y: -pad
        width: Math.ceil(root.implicitWidth) + 2 * pad
        height: Math.ceil(root.implicitHeight) + 2 * pad
        onPaint: {
            var ctx = getContext("2d");
            ctx.reset();
            var cells = [];
            for (var i = 0; i < root.shown.length; i++) {
                // A character the font lacks shows as "?", not as a gap.
                var rows = Glyphs.glyphs[root.shown[i]] || Glyphs.glyphs["?"];
                for (var y = 0; y < 8; y++)
                    for (var x = 0; x < 7; x++)
                        if (rows[y] >> x & 1)
                            cells.push([pad + (i * 7 + x - 1) * root.pitch, pad + y * root.pitch]);
            }
            var groups = {};
            groups[root.color] = cells;
            Draw.paint(ctx, groups, root.dot, root.glow, root.passes);
        }
    }
}
