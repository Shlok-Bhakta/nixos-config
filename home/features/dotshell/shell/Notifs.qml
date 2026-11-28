pragma Singleton
import Quickshell
import Quickshell.Services.Notifications
import QtQuick

// The notification daemon. Everything stays in the panel until dismissed;
// new arrivals also show as a toast unless Quiet is on.
Singleton {
    id: root

    property bool quiet: false
    readonly property var list: server.trackedNotifications.values.slice().reverse()
    readonly property int count: list.length
    // Arrival times by notification id, for the "4M" age labels.
    property var arrived: ({})
    // Notifications currently shown as toasts.
    property var toasts: []
    // Ticks once a minute so ages redraw.
    property int tick: 0

    function age(n) {
        tick;
        const t = arrived[n.id];
        if (!t)
            return "";
        const m = Math.floor((Date.now() - t) / 60000);
        return m < 1 ? "NOW" : m < 60 ? m + "M" : m < 1440 ? Math.floor(m / 60) + "H" : Math.floor(m / 1440) + "D";
    }
    function clear() {
        for (const n of list)
            n.dismiss();
    }
    function dropToast(n) {
        toasts = toasts.filter(t => t !== n);
    }

    NotificationServer {
        id: server
        keepOnReload: true
        bodySupported: true
        bodyMarkupSupported: false
        actionsSupported: true
        imageSupported: false
        onNotification: n => {
            n.tracked = true;
            root.arrived[n.id] = Date.now();
            n.closed.connect(() => root.dropToast(n));
            if (!root.quiet)
                root.toasts = [n].concat(root.toasts).slice(0, 4);
        }
    }

    Timer {
        interval: 60000
        running: true
        repeat: true
        onTriggered: root.tick++
    }
}
