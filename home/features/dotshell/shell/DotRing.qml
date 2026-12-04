import QtQuick
import "Draw.js" as Draw

// A ring of dots that fills clockwise from the top, with a small icon inside.
Item {
    id: root
    property real level: 0
    property color color: Theme.mauve
    property var rows: []
    property color iconColor: Theme.text
    property int count: 20
    property real dot: 2

    property real shown: level
    Behavior on shown { NumberAnimation { duration: 160; easing.type: Easing.OutCubic } }

    implicitWidth: 24
    implicitHeight: 24

    onShownChanged: root.repaint()
    onColorChanged: root.repaint()
    onRowsChanged: root.repaint()
    onIconColorChanged: root.repaint()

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
        readonly property int pad: 8
        x: -pad
        y: -pad
        width: root.width + 2 * pad
        height: root.height + 2 * pad
        onPaint: {
            var ctx = getContext("2d");
            ctx.reset();
            var d = root.width, p = root.dot, r = d / 2 - p / 2;
            var lit = Math.round(Math.max(0, Math.min(1, root.shown)) * root.count);
            for (var pass = 0; pass < 2; pass++) {
                // pass 0: unlit dots, pass 1: lit dots with bloom
                ctx.fillStyle = pass ? root.color : Qt.rgba(0.8, 0.84, 0.96, 0.24);
                ctx.shadowColor = pass ? root.color : "transparent";
                ctx.shadowBlur = pass ? Theme.glow : 0;
                for (var k = 0; k < root.count; k++) {
                    if ((k < lit) !== (pass === 1))
                        continue;
                    var a = 2 * Math.PI * k / root.count;
                    // Whole-pixel positions keep every dot sharp.
                    ctx.beginPath();
                    ctx.roundedRect(pad + Math.round(d / 2 + r * Math.sin(a) - p / 2), pad + Math.round(d / 2 - r * Math.cos(a) - p / 2), p, p, p * 0.3, p * 0.3);
                    ctx.fill();
                }
            }
            if (!root.rows.length)
                return;
            // The middle is too small for separate dots: a solid 2px-per-cell icon.
            var ip = 2, ig = 0, pitch = ip + ig;
            var w = root.rows[0].length * pitch - ig, h = root.rows.length * pitch - ig;
            var cells = [];
            for (var y = 0; y < root.rows.length; y++)
                for (var x = 0; x < root.rows[y].length; x++)
                    if (root.rows[y][x] !== ".")
                        cells.push([pad + Math.round((d - w) / 2) + x * pitch, pad + Math.round((d - h) / 2) + y * pitch]);
            var group = {};
            group[root.iconColor] = cells;
            ctx.fillStyle = root.iconColor;
            for (var i = 0; i < cells.length; i++)
                ctx.fillRect(cells[i][0], cells[i][1], ip, ip);
        }
    }
}
