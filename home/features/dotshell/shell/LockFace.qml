import QtQuick
import QtQuick.Effects
import Quickshell
import Quickshell.Services.UPower
import "Icons.js" as Icons

// What one screen shows while locked: the wallpaper blurred to soft lights, a
// dot clock, and a row of dots for what's typed. No boxes, no words.
Item {
    id: face
    required property var lock
    // 1 at 1080p.
    readonly property real u: Math.max(0.75, height / 1080)
    readonly property int pip: Math.round(9 * u)

    focus: true
    Keys.onPressed: event => face.lock.key(event)
    Component.onCompleted: forceActiveFocus()

    SystemClock {
        id: clock
        precision: SystemClock.Minutes
    }

    MouseArea {
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.BlankCursor
    }

    Item {
        id: backdrop
        anchors.fill: parent
        opacity: 0

        Image {
            id: wall
            anchors.fill: parent
            source: "file://" + face.lock.wallpaper
            fillMode: Image.PreserveAspectCrop
            sourceSize.width: Math.ceil(face.width / 2)
            cache: false
            visible: false
        }
        MultiEffect {
            anchors.fill: wall
            source: wall
            blurEnabled: true
            blur: 1
            blurMax: 48
            saturation: -0.15
            brightness: -0.1
        }
        Rectangle {
            anchors.fill: parent
            gradient: Gradient {
                GradientStop { position: 0; color: Theme.a(Theme.crust, 0.6) }
                GradientStop { position: 0.45; color: Theme.a(Theme.crust, 0.4) }
                GradientStop { position: 1; color: Theme.a(Theme.crust, 0.75) }
            }
        }

        NumberAnimation on opacity { from: 0; to: 1; duration: 450; easing.type: Easing.OutCubic }
    }

    // Comes in once. `content` inside fades away when the lock opens.
    Item {
        id: intro
        anchors.fill: parent
        opacity: 0
        transform: Translate { id: rise }

        ParallelAnimation {
            running: true
            NumberAnimation { target: intro; property: "opacity"; from: 0; to: 1; duration: 380; easing.type: Easing.OutCubic }
            NumberAnimation { target: rise; property: "y"; from: 14 * face.u; to: 0; duration: 480; easing.type: Easing.OutCubic }
        }

        Item {
            id: content
            anchors.fill: parent
            opacity: face.lock.leaving ? 0 : 1
            scale: face.lock.leaving ? 1.03 : 1
            Behavior on opacity { NumberAnimation { duration: 180; easing.type: Easing.InCubic } }
            Behavior on scale { NumberAnimation { duration: 200; easing.type: Easing.InCubic } }

            Column {
                anchors.centerIn: parent
                anchors.verticalCenterOffset: -50 * face.u

                DotText {
                    anchors.horizontalCenter: parent.horizontalCenter
                    text: Theme.clock24 ? Qt.formatDateTime(clock.date, "H:mm") : Qt.formatDateTime(clock.date, "h:mm AP").split(" ")[0]
                    dot: Math.round(12 * face.u)
                    gap: Math.round(4 * face.u)
                    glow: Theme.hot * face.u
                    color: Theme.text
                }

                Item { width: 1; height: Math.round(30 * face.u) }

                DotText {
                    anchors.horizontalCenter: parent.horizontalCenter
                    text: Qt.formatDateTime(clock.date, "ddd d MMM")
                    dot: Math.round(3 * face.u)
                    gap: Math.max(1, Math.round(face.u))
                    glow: 2
                    color: Theme.subtext0
                }

                Item { width: 1; height: Math.round(72 * face.u) }

                // What's typed, one dot a key. Lavender and rippling while it's
                // checked, red and shaking when it's wrong.
                Item {
                    width: face.width
                    height: face.pip

                    Row {
                        id: dots
                        anchors.centerIn: parent
                        spacing: Math.round(7 * face.u)
                        transform: Translate { id: shake }
                        readonly property color tint: face.lock.wrong ? Theme.red : face.lock.checking ? Theme.lavender : Theme.text

                        layer.enabled: face.lock.typed.length > 0
                        layer.effect: MultiEffect {
                            shadowEnabled: true
                            shadowColor: dots.tint
                            shadowBlur: 0.5
                            shadowHorizontalOffset: 0
                            shadowVerticalOffset: 0
                        }

                        Repeater {
                            model: Math.min(face.lock.typed.length, 32)
                            Rectangle {
                                required property int index
                                width: face.pip
                                height: face.pip
                                radius: face.pip * 0.3
                                color: dots.tint
                                opacity: face.lock.checking ? 0.4 + 0.6 * (0.5 + 0.5 * Math.cos(2 * Math.PI * (ripple.phase - index / 8))) : 1
                                Behavior on color { ColorAnimation { duration: 120 } }

                                scale: 0.2
                                NumberAnimation on scale { to: 1; duration: 140; easing.type: Easing.OutBack }
                            }
                        }
                    }

                    QtObject {
                        id: ripple
                        property real phase: 0
                    }
                    NumberAnimation {
                        target: ripple
                        property: "phase"
                        from: 0
                        to: 1
                        duration: 900
                        loops: Animation.Infinite
                        running: face.lock.checking
                    }
                    Connections {
                        target: face.lock
                        function onMissesChanged() { nope.restart(); }
                    }
                    SequentialAnimation {
                        id: nope
                        NumberAnimation { target: shake; property: "x"; to: -14 * face.u; duration: 50; easing.type: Easing.OutQuad }
                        NumberAnimation { target: shake; property: "x"; to: 11 * face.u; duration: 70; easing.type: Easing.InOutQuad }
                        NumberAnimation { target: shake; property: "x"; to: -7 * face.u; duration: 60; easing.type: Easing.InOutQuad }
                        NumberAnimation { target: shake; property: "x"; to: 3 * face.u; duration: 50; easing.type: Easing.InOutQuad }
                        NumberAnimation { target: shake; property: "x"; to: 0; duration: 40 }
                    }
                }

                Item { width: 1; height: Math.round(30 * face.u) }

                // Lock (a check once it opens), fingerprint when there's a
                // reader, and a warning when Caps Lock is on.
                Row {
                    anchors.horizontalCenter: parent.horizontalCenter
                    spacing: Math.round(18 * face.u)

                    DotIcon {
                        anchors.verticalCenter: parent.verticalCenter
                        rows: face.lock.leaving ? Icons.check : Icons.lock
                        dot: Math.round(3 * face.u)
                        color: face.lock.leaving ? Theme.green : face.lock.wrong ? Theme.red : face.lock.checking ? Theme.lavender : Theme.overlay1
                    }
                    DotIcon {
                        id: fingerIcon
                        anchors.verticalCenter: parent.verticalCenter
                        visible: face.lock.hasFinger
                        rows: Icons.finger
                        dot: Math.round(2 * face.u)
                        gap: Math.max(1, Math.round(face.u))
                        color: ({ ready: Theme.teal, miss: Theme.red, done: Theme.green })[face.lock.finger] || Theme.overlay1
                        // Breathes while it listens.
                        SequentialAnimation on opacity {
                            running: face.lock.finger === "ready"
                            loops: Animation.Infinite
                            alwaysRunToEnd: true
                            NumberAnimation { to: 0.45; duration: 1100; easing.type: Easing.InOutSine }
                            NumberAnimation { to: 1; duration: 1100; easing.type: Easing.InOutSine }
                        }
                    }
                    DotIcon {
                        anchors.verticalCenter: parent.verticalCenter
                        visible: face.lock.caps
                        rows: Icons.caps
                        dot: Math.round(3 * face.u)
                        color: Theme.peach
                    }
                }
            }

            // Battery, on machines that have one.
            Row {
                readonly property var dev: UPower.displayDevice
                readonly property int level: dev ? Math.round(dev.percentage > 1 ? dev.percentage : dev.percentage * 100) : 0
                readonly property bool charging: dev !== null && (dev.state === UPowerDeviceState.Charging || dev.state === UPowerDeviceState.FullyCharged)
                readonly property color tint: charging ? Theme.green : level <= 15 ? Theme.red : Theme.overlay1
                visible: dev !== null && dev.isLaptopBattery
                anchors.left: parent.left
                anchors.bottom: parent.bottom
                anchors.margins: Math.round(36 * face.u)
                spacing: Math.round(8 * face.u)

                DotIcon {
                    anchors.verticalCenter: parent.verticalCenter
                    rows: parent.charging ? Icons.bolt : Icons.battery
                    dot: Math.round(2 * face.u)
                    color: parent.tint
                }
                DotText {
                    anchors.verticalCenter: parent.verticalCenter
                    text: String(parent.level)
                    dot: Math.round(2 * face.u)
                    gap: 1
                    glow: 1
                    color: parent.tint
                }
            }
        }
    }
}
