import Quickshell
import QtQuick
import QtQuick.Layouts
import "Icons.js" as Icons

Panel {
    id: root
    panelWidth: 460

    // Opening the panel is reading it.
    Component.onCompleted: Notifs.watching = true
    Component.onDestruction: Notifs.watching = false

    // Day ribbon: a column per hour of today, a row per quarter hour. A slot
    // takes the colour of the app that spoke most in it, red if any arrival
    // was critical; the slot we are in is mauve until something lands.
    readonly property int slot: Sys.now.getHours() * 4 + Math.floor(Sys.now.getMinutes() / 15)
    readonly property var ribbon: {
        const slots = [];
        for (const e of Notifs.log) {
            const d = new Date(e.t);
            const s = d.getHours() * 4 + Math.floor(d.getMinutes() / 15);
            const apps = slots[s] = slots[s] || { "": 0 };
            apps[e.app] = (apps[e.app] || 0) + 1;
            apps[""] += e.critical ? 1 : 0;
        }
        const cells = [];
        for (let i = 0; i < 96; i++) {
            const s = i % 24 * 4 + Math.floor(i / 24);
            const apps = slots[s];
            if (apps && apps[""] > 0) {
                cells.push(Theme.red);
            } else if (apps) {
                let top = "";
                for (const a in apps)
                    if (a !== "" && (top === "" || apps[a] > apps[top]))
                        top = a;
                cells.push(Notifs.tint(top));
            } else {
                cells.push(s === root.slot ? Theme.mauve : s < root.slot ? Theme.a(Theme.text, 0.16) : null);
            }
        }
        return cells;
    }

    Section {
        icon: Icons.bell
        DotIcon { rows: Icons.moon; color: Notifs.quiet ? Theme.lavender : Theme.overlay0; glow: Notifs.quiet ? Theme.glow : 0 }
        Toggle { on: Notifs.quiet; onToggled: Notifs.quiet = !Notifs.quiet }
    }
    DotGrid {
        Layout.topMargin: 4
        Layout.bottomMargin: 4
        Layout.alignment: Qt.AlignHCenter
        cols: 24
        dot: 12
        gap: 6
        cells: root.ribbon
    }
    Flickable {
        visible: Notifs.count > 0
        Layout.fillWidth: true
        implicitHeight: Math.min(520, cards.implicitHeight)
        contentHeight: cards.implicitHeight
        boundsBehavior: Flickable.StopAtBounds
        clip: true
        ColumnLayout {
            id: cards
            width: parent.width
            spacing: 10
            Repeater {
                model: ScriptModel {
                    values: Notifs.list
                }
                NotifCard {
                    required property var modelData
                    notif: modelData
                }
            }
        }
    }
    Footer {
        visible: Notifs.count > 0
        DotText { text: Notifs.count; color: Theme.overlay1 }
        Item { Layout.fillWidth: true }
        IconButton { rows: Icons.trash; color: Theme.subtext0; onPressed: Notifs.clear() }
    }
}
