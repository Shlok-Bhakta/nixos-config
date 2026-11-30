import Quickshell
import QtQuick
import "Emblems.js" as Emblems

// An app's icon redrawn as an n x n grid of dots: dot size follows how solid
// and bright the icon is at that cell, colour is the cell's colour snapped to
// the palette. Apps without an icon get an identicon from their name.
Item {
    id: root
    property string icon: ""
    property string name: ""
    property int n: 26
    property int pitch: 8
    // Show a faint dot where the icon is transparent.
    property bool ghost: true
    // Nothing to show: ghost dots only.
    property bool blank: false
    property real glow: Theme.glow
    // The icon's main hue, known once it has been painted.
    property color tint: Theme.overlay1
    // Counts repaints, for anything drawn to match this emblem.
    property int painted: 0

    implicitWidth: n * pitch
    implicitHeight: n * pitch

    // The first ten are the hues an identicon may take.
    readonly property var palette: [Theme.mauve, Theme.lavender, Theme.pink, Theme.red, Theme.peach, Theme.yellow, Theme.green, Theme.teal, Theme.sky, Theme.blue, Theme.text, Theme.overlay1, Theme.surface2, Theme.rosewater]
    readonly property string key: icon + "|" + n
    readonly property string source: {
        if (icon === "" || blank)
            return "";
        return icon[0] === "/" ? "file://" + icon : Quickshell.iconPath(icon, true);
    }

    onKeyChanged: refresh()
    onSourceChanged: refresh()
    onNameChanged: canvas.requestPaint()
    onBlankChanged: refresh()
    Component.onCompleted: refresh()

    // Only load the image when its dots are not already known.
    function refresh() {
        if (source !== "" && !Emblems.cache[key] && !canvas.isImageLoaded(source) && !canvas.isImageError(source))
            canvas.loadImage(source);
        canvas.requestPaint();
    }

    Canvas {
        id: canvas
        readonly property int pad: Math.ceil(root.glow * 2) + 1
        onImageLoaded: requestPaint()
        x: -pad
        y: -pad
        width: root.implicitWidth + 2 * pad
        height: root.implicitHeight + 2 * pad

        function cells(ctx) {
            if (root.blank)
                return [];
            var hit = Emblems.cache[root.key];
            if (hit)
                return hit;
            if (root.source === "" || isImageError(root.source))
                return Emblems.identicon(root.name, root.n, 10);
            if (!isImageLoaded(root.source))
                return null;
            var image = ctx.createImageData(root.source);
            var rgb = root.palette.map(c => [c.r * 255, c.g * 255, c.b * 255]);
            return Emblems.cache[root.key] = Emblems.read(image.data, image.width, image.height, root.n, rgb, 12);
        }

        onPaint: {
            var ctx = getContext("2d");
            var cells = canvas.cells(ctx);
            // Still loading: leave the previous emblem up rather than flash.
            if (cells === null)
                return;
            ctx.reset();
            var groups = {}, faint = [], p = root.pitch, weight = {};
            for (var i = 0; i < root.n * root.n; i++) {
                var c = cells[i], x = pad + (i % root.n) * p, y = pad + Math.floor(i / root.n) * p;
                if (!c || c[1] < 0) {
                    if (root.ghost)
                        faint.push([x, y, Math.max(1, Math.round(p * 0.28))]);
                    continue;
                }
                var col = root.palette[c[1]];
                // Always leave a gap, or small emblems clot into blobs.
                (groups[col] = groups[col] || []).push([x, y, Math.max(1, Math.min(p - 1, Math.round(p * c[0])))]);
                if (c[1] < 10)
                    weight[c[1]] = (weight[c[1]] || 0) + c[0];
            }
            var top = -1;
            for (var w in weight)
                if (top < 0 || weight[w] > weight[top])
                    top = w;
            root.tint = top < 0 ? Theme.overlay1 : root.palette[top];
            root.painted++;
            // Whole pixels only: an odd leftover goes to the right and bottom.
            function path(list) {
                ctx.beginPath();
                for (var j = 0; j < list.length; j++) {
                    var s = list[j][2], o = Math.floor((p - s) / 2);
                    ctx.roundedRect(list[j][0] + o, list[j][1] + o, s, s, s * 0.3, s * 0.3);
                }
            }
            ctx.fillStyle = Theme.a(Theme.text, 0.07);
            path(faint);
            ctx.fill();
            // Bloom for every colour first, so no halo lands on a crisp dot.
            if (root.glow > 0) {
                ctx.shadowBlur = root.glow;
                for (var g in groups) {
                    ctx.fillStyle = ctx.shadowColor = g;
                    path(groups[g]);
                    ctx.fill();
                }
                ctx.shadowBlur = 0;
                ctx.shadowColor = "transparent";
            }
            for (var h in groups) {
                ctx.fillStyle = h;
                path(groups[h]);
                ctx.fill();
            }
        }
    }
}
