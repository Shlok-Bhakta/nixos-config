import Quickshell
import QtQuick
import "Emblems.js" as Emblems

// A picture redrawn as a lattice of dots in its own colours, bright areas
// as larger dots, fading out towards the bottom. Without a picture it is a
// plain field of dots.
Item {
    id: root
    property string path: ""
    property int pitch: 4
    // Where along the picture's width the crop is centred, 0..1.
    property real aim: 0.5
    // The picture at full detail with a dot lattice cut into it and no
    // fade: a poster rather than a backdrop.
    property bool solid: false
    // Darken this much of the height from the top, easing out, so that
    // lit dots can be read over it.
    property real shade: 0
    // Round the left corners to sit inside a sheet.
    property real radius: 0

    readonly property int cols: Math.floor(width / pitch)
    readonly property int rows: Math.floor(height / pitch)
    readonly property string source: path === "" ? "" : path.includes("://") ? path : "file://" + path
    readonly property string key: "art|" + path + "|" + cols + "x" + rows + "|" + aim

    onKeyChanged: refresh()
    Component.onCompleted: refresh()
    function refresh() {
        if (source !== "" && !Emblems.cache[key] && !canvas.isImageLoaded(source) && !canvas.isImageError(source))
            canvas.loadImage(source);
        canvas.requestPaint();
    }

    Canvas {
        id: canvas
        anchors.fill: parent
        onImageLoaded: requestPaint()

        // Per cell [r, g, b, brightness 0..1], read once per picture.
        function cells(ctx) {
            var hit = Emblems.cache[root.key];
            if (hit)
                return hit;
            if (root.source === "" || isImageError(root.source) || !isImageLoaded(root.source))
                return null;
            var image = ctx.createImageData(root.source), px = image.data, w = image.width, h = image.height;
            // Cover the pane, keeping the picture's shape.
            var scale = Math.min(w / root.cols, h / root.rows);
            var left = Math.max(0, Math.min(w - root.cols * scale, w * root.aim - root.cols * scale / 2));
            var top = (h - root.rows * scale) / 2;
            var out = [];
            for (var cy = 0; cy < root.rows; cy++)
                for (var cx = 0; cx < root.cols; cx++) {
                    var r = 0, g = 0, b = 0;
                    // Four samples a cell is plenty at this size.
                    for (var k = 0; k < 4; k++) {
                        var x = Math.min(w - 1, Math.floor(left + (cx + 0.25 + 0.5 * (k % 2)) * scale));
                        var y = Math.min(h - 1, Math.floor(top + (cy + 0.25 + 0.5 * (k >> 1)) * scale));
                        var i = (y * w + x) * 4;
                        r += px[i];
                        g += px[i + 1];
                        b += px[i + 2];
                    }
                    out.push([r / 4, g / 4, b / 4, Math.max(r, g, b) / 1020]);
                }
            return Emblems.cache[root.key] = out;
        }

        onPaint: {
            var ctx = getContext("2d");
            var cells = canvas.cells(ctx);
            var image = cells && root.solid ? ctx.createImageData(root.source) : null;
            ctx.reset();
            if (root.radius > 0) {
                var q = root.radius;
                ctx.beginPath();
                ctx.moveTo(q, 0);
                ctx.lineTo(width, 0);
                ctx.lineTo(width, height);
                ctx.lineTo(q, height);
                ctx.arcTo(0, height, 0, height - q, q);
                ctx.lineTo(0, q);
                ctx.arcTo(0, 0, q, 0, q);
                ctx.closePath();
                ctx.clip();
            }
            var p = root.pitch;
            if (root.solid && cells) {
                // The picture itself, then the lattice cut out of it.
                var sw = Math.min(image.width / width, image.height / height);
                ctx.drawImage(root.source, (image.width - width * sw) * root.aim, (image.height - height * sw) / 2, width * sw, height * sw, 0, 0, width, height);
                ctx.fillStyle = Theme.a(Theme.crust, 0.5);
                for (var gx = p - 1; gx < width; gx += p)
                    ctx.fillRect(gx, 0, 1, height);
                for (var gy = p - 1; gy < height; gy += p)
                    ctx.fillRect(0, gy, width, 1);
                if (root.shade > 0) {
                    var dark = ctx.createLinearGradient(0, 0, 0, height * root.shade);
                    dark.addColorStop(0, Theme.a(Theme.crust, 0.92));
                    dark.addColorStop(0.7, Theme.a(Theme.crust, 0.8));
                    dark.addColorStop(1, Theme.a(Theme.crust, 0));
                    ctx.fillStyle = dark;
                    ctx.fillRect(0, 0, width, height * root.shade);
                }
                return;
            }
            for (var cy = 0; cy < root.rows; cy++) {
                // Full strength for half the height, then down to a trace.
                var t = cy / root.rows, fade = root.solid || t < 0.55 ? 1 : 1 - 0.8 * (t - 0.55) / 0.45;
                for (var cx = 0; cx < root.cols; cx++) {
                    var c = cells ? cells[cy * root.cols + cx] : null;
                    var lum = c ? c[3] : 0.1;
                    var s = root.solid || lum > 0.28 ? p - 1 : p - 2;
                    // Lift the colours: a wallpaper is painted to sit behind
                    // things, this is meant to be looked at.
                    var lift = !c || root.solid ? 1 : Math.min(2.2, 215 / Math.max(c[0], c[1], c[2], 1));
                    ctx.fillStyle = c ? Qt.rgba(c[0] * lift / 255, c[1] * lift / 255, c[2] * lift / 255, root.solid ? 1 : fade * (0.6 + 0.4 * lum)) : Theme.a(Theme.mauve, fade * 0.25);
                    var o = Math.floor((p - s) / 2);
                    ctx.fillRect(cx * p + o, cy * p + o, s, s);
                }
            }
        }
    }
}
