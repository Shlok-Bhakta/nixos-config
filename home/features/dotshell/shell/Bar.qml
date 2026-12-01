import Quickshell
import Quickshell.Wayland
import Quickshell.Hyprland
import QtQuick
import QtQuick.Layouts
import "Icons.js" as Icons

// One bar per monitor: workspaces on the left, the clock in the middle,
// status icons on the right. Icons open dropdowns; rings take the scroll wheel.
PanelWindow {
    id: bar

    required property var modelData
    screen: modelData

    anchors {
        top: true
        left: true
        right: true
    }
    // Taller than the strip so bloom can spill below it; the extra is
    // click-through and reserves no space.
    implicitHeight: Theme.barHeight + 14
    exclusiveZone: Theme.barHeight
    color: "transparent"
    WlrLayershell.namespace: "dotshell-bar"
    mask: Region { item: strip }

    readonly property var monitor: Hyprland.monitorFor(bar.screen)
    readonly property bool focused: Hyprland.focusedMonitor === monitor
    // This monitor's workspaces: numbers in order, then letters.
    readonly property var spaces: Hyprland.workspaces.values.filter(w => w.monitor === monitor && !w.name.startsWith("special")).sort((a, b) => {
        if (a.id > 0 && b.id > 0)
            return a.id - b.id;
        if (a.id > 0 || b.id > 0)
            return a.id > 0 ? -1 : 1;
        return a.name.localeCompare(b.name);
    })

    function focusSpace(w) {
        Hyprland.dispatch("hl.dsp.focus({ workspace = " + (w.id > 0 ? w.id : '"name:' + w.name + '"') + " })");
    }
    function open(name, item) {
        Ui.toggle(name, bar.screen.name, item.mapToItem(strip, item.width / 2, 0).x);
    }

    component Hit: MouseArea {
        default property alias kids: box.data
        implicitWidth: Math.ceil(box.width)
        implicitHeight: Theme.barHeight
        acceptedButtons: Qt.LeftButton | Qt.MiddleButton
        // One step per wheel notch, however the device chops it up.
        property real turned: 0
        signal notch(int dir)
        onWheel: wheel => {
            turned += wheel.angleDelta.y;
            while (Math.abs(turned) >= 120) {
                notch(turned > 0 ? 1 : -1);
                turned -= turned > 0 ? 120 : -120;
            }
        }
        cursorShape: Qt.PointingHandCursor
        Item {
            id: box
            x: Math.round((parent.width - width) / 2)
            y: Math.round((parent.height - height) / 2)
            width: childrenRect.width
            height: childrenRect.height
        }
    }

    // Leaving the workspace, or pressing Escape, closes the dropdown.
    Connections {
        target: Hyprland
        function onFocusedWorkspaceChanged() {
            Ui.close();
        }
    }
    WlrLayershell.keyboardFocus: popup.visible ? WlrKeyboardFocus.OnDemand : WlrKeyboardFocus.None

    Rectangle {
        id: strip
        anchors.top: parent.top
        anchors.left: parent.left
        anchors.right: parent.right
        height: Theme.barHeight
        color: Theme.a(Theme.crust, 0.62)

        focus: true
        Keys.onEscapePressed: Ui.close()

        Rectangle {
            anchors.bottom: parent.bottom
            width: parent.width
            height: 1
            color: Theme.a(Theme.text, 0.08)
        }
        // A click on empty bar closes whatever is open.
        MouseArea {
            anchors.fill: parent
            onClicked: Ui.close()
        }

        Row {
            id: left
            anchors.left: parent.left
            anchors.leftMargin: 8
            height: parent.height
            spacing: 1
            Repeater {
                model: bar.spaces
                Hit {
                    id: cell
                    required property var modelData
                    readonly property bool current: modelData.active
                    implicitWidth: label.implicitWidth + 12
                    onClicked: bar.focusSpace(modelData)
                    // Scroll walks the row as drawn: numbers, then letters.
                    onNotch: dir => {
                        const i = bar.spaces.findIndex(w => w.active) - dir;
                        if (i >= 0 && i < bar.spaces.length)
                            bar.focusSpace(bar.spaces[i]);
                    }
                    DotText {
                        id: label
                        // Workspace 10 is the 0 key.
                        text: cell.modelData.id === 10 ? "0" : cell.modelData.name.slice(0, 4)
                        color: cell.modelData.urgent ? Theme.red : cell.current ? Theme.mauve : Theme.overlay1
                        glow: cell.current && bar.focused ? Theme.hot : Theme.glow
                        passes: cell.current && bar.focused ? 2 : 1
                    }
                }
            }
        }

        Hit {
            id: clock
            anchors.centerIn: parent
            onClicked: bar.open("Clock", clock)
            DotText { text: Sys.time }
        }

        Row {
            anchors.right: parent.right
            anchors.rightMargin: 8
            height: parent.height
            spacing: 12

            Hit {
                id: music
                visible: Media.has
                onClicked: mouse => mouse.button === Qt.MiddleButton ? Media.toggle() : bar.open("Music", music)
                onNotch: dir => dir > 0 ? Media.previous() : Media.next()
                DotIcon { rows: Icons.note; color: Media.playing ? Theme.green : Theme.overlay1 }
            }
            Hit {
                onClicked: Sys.awake = !Sys.awake
                DotIcon { rows: Icons.cup; color: Sys.awake ? Theme.flamingo : Theme.a(Theme.text, 0.22); glow: Sys.awake ? Theme.glow : 0 }
            }
            Hit {
                id: bluetooth
                visible: Bt.present
                onClicked: bar.open("Bt", bluetooth)
                DotIcon { rows: Icons.bt; color: !Bt.on ? Theme.a(Theme.text, 0.22) : Bt.connected > 0 ? Theme.blue : Theme.subtext1 }
            }
            Hit {
                id: network
                readonly property int signal: Net.current ? Net.current.signal : 0
                readonly property color lit: Theme.subtext1
                readonly property color dim: Theme.a(Theme.text, 0.22)
                onClicked: bar.open("Wifi", network)
                DotIcon {
                    visible: Net.current !== null
                    rows: Icons.wifi
                    color: network.lit
                    // VPN up: the outer arc turns green, like a shield over the rest.
                    tints: ({
                            a: Net.vpnOn ? Theme.green : network.signal >= 66 ? network.lit : network.dim,
                            b: network.signal >= 33 ? network.lit : network.dim,
                            c: network.lit
                        })
                    glows: ({ a: Net.vpnOn ? 5 : Theme.glow })
                }
                DotIcon {
                    visible: Net.current === null
                    rows: Net.wired ? Icons.wired : Icons.offline
                    color: !Net.wired ? network.dim : Net.vpnOn ? Theme.green : network.lit
                }
            }
            // The iPhone: its charge around the ring; green when it rings,
            // blue with unread messages, dim when it is out of reach.
            Hit {
                id: phone
                visible: Phone.present
                onClicked: bar.open("Phone", phone)
                DotRing {
                    level: Math.max(0, Phone.battery)
                    color: Phone.battery <= 0.2 ? Theme.red : Theme.green
                    rows: Icons.phone
                    iconColor: Phone.ringing ? Theme.green : !(Phone.near || Phone.wifi) ? Theme.a(Theme.text, 0.3) : Phone.unread > 0 ? Theme.blue : Theme.text
                }
            }
            // Eaten against the day's calories, walked against the step goal.
            Hit {
                id: plate
                visible: Body.known
                onClicked: bar.open("Body", plate)
                DotRing {
                    readonly property var kcal: Body.of("kcal")
                    level: kcal.want > 0 ? kcal.have / kcal.want : 0
                    color: kcal.have > kcal.want ? Theme.red : Theme.peach
                    rows: Icons.fork
                }
            }
            Hit {
                id: walk
                visible: Body.known
                onClicked: bar.open("Body", walk)
                DotRing { level: Body.steps / Body.stepGoal; color: Theme.teal; rows: Icons.foot }
            }
            Hit {
                id: cores
                visible: Machine.coreLevels.length > 0
                onClicked: bar.open("Sys", cores)
                CoreGlyph {}
            }
            Hit {
                id: sun
                visible: Sys.brightness >= 0
                onClicked: bar.open("Sys", sun)
                onNotch: dir => Sys.setBrightness(Sys.brightness + dir * 0.05)
                DotRing { level: Sys.brightness; color: Theme.yellow; rows: Icons.sun }
            }
            Hit {
                id: sound
                onClicked: mouse => mouse.button === Qt.MiddleButton ? Audio.toggleMute() : bar.open("Sound", sound)
                onNotch: dir => Audio.setVolume((Audio.muted ? 0 : Audio.volume) + dir * 0.05)
                DotRing {
                    level: Audio.muted ? 0 : Audio.volume
                    color: Theme.mauve
                    rows: Icons.speaker
                    iconColor: Audio.muted ? Theme.red : Audio.micInUse ? Theme.peach : Theme.text
                }
            }
            Hit {
                id: battery
                visible: Sys.battery >= 0
                onClicked: bar.open("Sys", battery)
                DotRing {
                    level: Sys.battery
                    color: Sys.battery <= 0.2 && !Sys.charging ? Theme.red : Theme.green
                    rows: Sys.charging ? Icons.bolt : Icons.battery
                }
            }
            Hit {
                id: bell
                onClicked: mouse => {
                    if (mouse.button === Qt.MiddleButton)
                        Notifs.quiet = !Notifs.quiet;
                    else
                        bar.open("Notif", bell);
                }
                // Bead string: one bead per unread notification, newest by the
                // bell. The six slots are always reserved so nothing shifts.
                readonly property var beads: {
                    const fresh = Notifs.unreadList.slice(-6);
                    return Array(6 - fresh.length).fill(null).concat(fresh);
                }
                DotGrid {
                    y: 9
                    cols: 6
                    dot: 3
                    gap: 2
                    cells: bell.beads.map(n => n && !Notifs.critical(n) ? Notifs.tint(n.appName) : "")
                }
                DotGrid {
                    y: 9
                    cols: 6
                    dot: 3
                    gap: 2
                    glow: 6
                    cells: bell.beads.map(n => n && Notifs.critical(n) ? Theme.red : "")
                }
                DotIcon { x: 33; rows: Icons.bell; color: Notifs.quiet ? Theme.a(Theme.text, 0.22) : Theme.subtext1 }
            }
        }
    }

    PopupWindow {
        id: popup
        readonly property bool wanted: Ui.open !== "" && Ui.screen === bar.screen.name
        anchor.window: bar
        anchor.rect.x: Math.round(Math.max(8, Math.min(bar.width - implicitWidth - 8, Ui.x - implicitWidth / 2)))
        anchor.rect.y: Theme.barHeight + 6
        implicitWidth: Math.max(1, loader.implicitWidth)
        implicitHeight: Math.max(1, loader.implicitHeight)
        visible: wanted
        color: "transparent"

        Loader {
            id: loader
            focus: true
            Keys.onEscapePressed: Ui.close()
            source: popup.wanted ? Ui.open + "Panel.qml" : ""
        }
    }

    // Clicking anywhere else closes the dropdown. The grab starts a beat after
    // the popup maps, or the popup itself would not be on its whitelist.
    HyprlandFocusGrab {
        id: grab
        windows: [bar, popup]
        onCleared: Ui.close()
    }
    Timer {
        id: arm
        interval: 60
        onTriggered: grab.active = popup.visible
    }
    Connections {
        target: popup
        function onVisibleChanged() {
            if (popup.visible)
                arm.restart();
            else
                grab.active = false;
        }
    }
}
