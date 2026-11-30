import QtQuick
import "Emblems.js" as Emblems

// A disc of dots behind the launcher's chosen emblem: large and bright in
// the middle, thinning to nothing at the rim, in the emblem's colour. Shares
// the emblem's lattice and leaves out the cells the emblem itself fills.
Canvas {
    id: root
    property color tint: Theme.surface2
    // Cache key of the emblem in front, and how many cells in from the
    // middle it reaches on each axis (half its grid).
    property string mask: ""
    property int hole: 13
    property int pitch: 8
    // Cells from the middle to the rim.
    property int reach: 23
    // 0..1; the disc grows out from the middle as this rises.
    property real grown: 1

    width: 2 * reach * pitch
    height: 2 * reach * pitch

    // The colour eases; the mask swaps with the emblem.
    property color shown: tint
    Behavior on shown {
        ColorAnimation {
            duration: 180
        }
    }
    onShownChanged: requestPaint()
    onMaskChanged: requestPaint()
    onGrownChanged: requestPaint()
    NumberAnimation on grown {
        from: 0.35
        to: 1
        duration: 260
        easing.type: Easing.OutCubic
    }

    onPaint: {
        var ctx = getContext("2d");
        ctx.reset();
        var p = pitch, n = 2 * reach, cells = Emblems.cache[mask], side = 2 * hole;
        // A wash of the colour under the dots.
        var wash = ctx.createRadialGradient(width / 2, height / 2, 0, width / 2, height / 2, width / 2);
        wash.addColorStop(0, Theme.a(shown, 0.3 * grown));
        wash.addColorStop(1, Theme.a(shown, 0));
        ctx.fillStyle = wash;
        ctx.fillRect(0, 0, width, height);

        // Dots of one size and strength share a path.
        var groups = {};
        for (var cy = 0; cy < n; cy++)
            for (var cx = 0; cx < n; cx++) {
                var dx = cx - reach + 0.5, dy = cy - reach + 0.5;
                var e = Math.sqrt(dx * dx + dy * dy) / (reach * grown);
                if (e >= 1)
                    continue;
                var ex = cx - reach + hole, ey = cy - reach + hole;
                if (cells && ex >= 0 && ey >= 0 && ex < side && ey < side && cells[ey * side + ex][1] >= 0)
                    continue;
                var s = Math.max(1, Math.round(p * (0.12 + 0.48 * Math.pow(1 - e, 1.2))));
                var a = Math.round(8 * (0.2 + 0.7 * Math.pow(1 - e, 1.3))) / 8;
                var k = s + "|" + a;
                (groups[k] = groups[k] || []).push([cx * p + Math.floor((p - s) / 2), cy * p + Math.floor((p - s) / 2), s]);
            }
        for (var g in groups) {
            var list = groups[g];
            ctx.fillStyle = Theme.a(shown, Number(g.split("|")[1]));
            ctx.beginPath();
            for (var i = 0; i < list.length; i++)
                ctx.roundedRect(list[i][0], list[i][1], list[i][2], list[i][2], list[i][2] * 0.3, list[i][2] * 0.3);
            ctx.fill();
        }
    }
}
