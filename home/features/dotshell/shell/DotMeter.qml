import QtQuick
import "Draw.js" as Draw

// A row of dots, `lit` of `total` on. With `interactive`, click or drag sets
// the level and scroll nudges it.
Item {
    id: root
    property real level: 0
    property int total: 5
    property real dot: 5
    property real gap: 2
    property color color: Theme.mauve
    property bool interactive: false
    signal moved(real value)

    // What is drawn eases after `level`; wheel steps add to the real value.
    property real shown: level
    Behavior on shown {
        enabled: !drag.pressed
        NumberAnimation { duration: 160; easing.type: Easing.OutCubic }
    }

    readonly property real pitch: dot + gap
    implicitWidth: total * pitch - gap
    implicitHeight: dot

    onShownChanged: root.repaint()
    onColorChanged: root.repaint()
    onTotalChanged: root.repaint()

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
        width: Math.ceil(root.implicitWidth) + 2 * pad
        height: Math.ceil(root.implicitHeight) + 2 * pad
        onPaint: {
            var ctx = getContext("2d");
            ctx.reset();
            var lit = Math.round(Math.max(0, Math.min(1, root.shown)) * root.total);
            var on = [], off = [];
            for (var i = 0; i < root.total; i++)
                (i < lit ? on : off).push([pad + i * root.pitch, pad]);
            var dim = {};
            dim[Qt.rgba(0.8, 0.84, 0.96, 0.14)] = off;
            Draw.paint(ctx, dim, root.dot, 0, 0);
            var bright = {};
            bright[root.color] = on;
            Draw.paint(ctx, bright, root.dot, Theme.glow, 1);
        }
    }

    MouseArea {
        id: drag
        anchors.fill: parent
        anchors.margins: -8
        enabled: root.interactive
        cursorShape: Qt.PointingHandCursor
        function at(mouse) {
            root.moved(Math.max(0, Math.min(1, (mouse.x - 8 + root.gap) / root.width)));
        }
        onPressed: mouse => at(mouse)
        onPositionChanged: mouse => { if (pressed) at(mouse); }
        onWheel: wheel => root.moved(Math.max(0, Math.min(1, root.level + (wheel.angleDelta.y > 0 ? 0.05 : -0.05))))
    }
}
