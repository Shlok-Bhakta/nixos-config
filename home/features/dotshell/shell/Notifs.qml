pragma Singleton
import Quickshell
import Quickshell.Services.Notifications
import QtQuick

// The notification daemon. Everything stays in the panel until dismissed;
// new arrivals also show as a toast unless Quiet is on (critical always does).
Singleton {
    id: root

    property bool quiet: false
    // Everything the server holds, toast-only (transient) ones included.
    readonly property var tracked: server.trackedNotifications.values
    // The panel's list: critical pinned first, then newest first.
    readonly property var list: tracked.filter(n => !n.transient).sort((a, b) => critical(b) - critical(a) || (arrived[b.id] || 0) - (arrived[a.id] || 0) || b.id - a.id)
    readonly property int count: list.length
    // Not yet seen in the panel, oldest first: the bar's bead string.
    readonly property var unreadList: list.filter(n => unread[n.id]).sort((a, b) => (arrived[a.id] || 0) - (arrived[b.id] || 0) || a.id - b.id)
    // Arrival times by notification id, for the "4M" age labels and the order.
    property var arrived: ({})
    property var unread: ({})
    // True while the panel is open: nothing that arrives then is unread.
    readonly property bool watching: Ui.open === "Notif"
    // Notifications currently shown as toasts, newest first.
    property var toasts: []
    // When each toast leaves, by id (ms since epoch); no entry = stays.
    property var due: ({})
    // Time a hovered toast had left when the pointer arrived.
    property var paused: ({})
    // True while a dropdown hides the toasts; their clocks stop meanwhile.
    property bool covered: false
    property real coveredAt: 0
    // Today's arrivals, for the day ribbon: [{ t, app, critical }].
    property var log: []
    // Ticks once a minute so ages redraw.
    property int tick: 0

    readonly property var palette: [Theme.peach, Theme.green, Theme.sky, Theme.blue, Theme.mauve, Theme.yellow, Theme.flamingo]

    function critical(n) {
        return n.urgency === NotificationUrgency.Critical ? 1 : 0;
    }
    // An app always gets the same colour: its name hashed onto the palette.
    function tint(app) {
        let h = 0;
        for (let i = 0; i < app.length; i++)
            h = (h * 31 + app.charCodeAt(i)) >>> 0;
        return palette[h % palette.length];
    }
    function age(n) {
        tick;
        const t = arrived[n.id];
        if (!t)
            return "";
        const m = Math.floor((Date.now() - t) / 60000);
        return m < 1 ? "NOW" : m < 60 ? m + "M" : m < 1440 ? Math.floor(m / 60) + "H" : Math.floor(m / 1440) + "D";
    }
    // Bodies may carry markup we said we do not support; show them as text.
    function plain(s) {
        return s.replace(/<br\s*\/?>/gi, "\n").replace(/<\/?[a-zA-Z][^>]*>/g, "").replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&quot;/g, "\"").replace(/&#39;|&apos;/g, "'").replace(/&amp;/g, "&").trim();
    }
    function clear() {
        for (const n of list.slice())
            n.dismiss();
    }
    function markRead() {
        unread = ({});
    }
    onWatchingChanged: {
        if (!watching)
            return;
        markRead();
        // The panel shows them all; only critical toasts come back after it.
        for (const n of toasts.filter(t => !critical(t)))
            dropToast(n);
    }

    // How long a toast shows, in ms; 0 = until dismissed. The sender's own
    // timeout wins (ms as sent; 0 = never, -1 = ours), critical always stays.
    function life(n) {
        if (critical(n))
            return 0;
        const t = n.expireTimeout;
        return t > 0 ? t : t === 0 ? 0 : 6000;
    }
    // Show n as a toast, in slot `at` when it replaces one already showing.
    function show(n, at) {
        if (quiet && !critical(n) || watching && !n.transient && !critical(n))
            return;
        const next = toasts.filter(t => t !== n);
        if (!critical(n) && next.length >= 4 && next.every(t => critical(t))) {
            Qt.callLater(sweep);
            return;
        }
        next.splice(at >= 0 ? Math.min(at, next.length) : 0, 0, n);
        // Four at most. The oldest ordinary ones make room; critical ones stay.
        for (let i = next.length - 1; i >= 0 && next.length > 4; i--)
            if (next[i] !== n && !critical(next[i]))
                next.splice(i, 1);
        toasts = next.slice(0, 4);
        const ms = life(n);
        if (ms > 0)
            due[n.id] = Date.now() + ms;
        else
            delete due[n.id];
        delete paused[n.id];
        schedule();
        Qt.callLater(sweep);
    }
    function dropToast(n) {
        toasts = toasts.filter(t => t !== n);
        schedule();
        Qt.callLater(sweep);
    }
    // Hovering a toast stops its clock; leaving gives back what was left.
    function hold(n, on) {
        if (on && due[n.id] !== undefined) {
            paused[n.id] = due[n.id] - Date.now();
            delete due[n.id];
        } else if (!on && paused[n.id] !== undefined) {
            due[n.id] = Date.now() + Math.max(1000, paused[n.id]);
            delete paused[n.id];
        }
        schedule();
    }
    // One timer for all toasts: it sleeps until the nearest deadline.
    function schedule() {
        // Only a toast on screen has a clock.
        const shown = {};
        for (const t of toasts)
            shown[t.id] = true;
        for (const id in paused)
            if (!shown[id])
                delete paused[id];
        let first = Infinity;
        for (const id in due) {
            if (!shown[id])
                delete due[id];
            else
                first = Math.min(first, due[id]);
        }
        if (covered || first === Infinity) {
            reaper.stop();
            return;
        }
        reaper.interval = Math.max(1, first - Date.now());
        reaper.restart();
    }
    onCoveredChanged: {
        if (covered) {
            coveredAt = Date.now();
        } else {
            for (const id in due)
                due[id] += Date.now() - coveredAt;
        }
        schedule();
    }
    // Transient notifications live only as long as their toast.
    function sweep() {
        for (const n of tracked.filter(n => n.transient && toasts.indexOf(n) < 0))
            n.expire();
    }
    // Closed, by us or by the sender: forget everything about it.
    function forget(n) {
        if (toasts.indexOf(n) >= 0)
            toasts = toasts.filter(t => t !== n);
        for (const map of [arrived, unread, due, paused])
            delete map[n.id];
        poke();
        schedule();
    }
    // The maps are edited in place; bindings only notice a new object.
    function poke() {
        arrived = Object.assign({}, arrived);
        unread = Object.assign({}, unread);
    }

    function record(n) {
        log = log.concat([{ t: Date.now(), app: n.appName || "", critical: critical(n) === 1 }]);
    }
    // An update in place (same id): several properties change at once, so
    // gather them into one refresh.
    property var touched: []
    function watch(n) {
        const mark = () => {
            if (touched.indexOf(n) < 0)
                touched.push(n);
            Qt.callLater(refresh);
        };
        n.closed.connect(() => forget(n));
        n.summaryChanged.connect(mark);
        n.bodyChanged.connect(mark);
        n.hintsChanged.connect(mark);
        n.urgencyChanged.connect(mark);
        n.expireTimeoutChanged.connect(mark);
    }
    function refresh() {
        const all = touched;
        touched = [];
        for (const n of all) {
            if (tracked.indexOf(n) < 0)
                continue;
            arrived[n.id] = Date.now();
            if (!watching && !n.transient)
                unread[n.id] = true;
            show(n, toasts.indexOf(n));
        }
        poke();
    }

    NotificationServer {
        id: server
        keepOnReload: true
        bodySupported: true
        bodyMarkupSupported: false
        actionsSupported: true
        imageSupported: false
        onNotification: n => {
            // Nothing to show and nothing to keep.
            if (n.transient && root.quiet && !root.critical(n))
                return;
            n.tracked = true;
            root.watch(n);
            // Kept across a reload: back in the list, quietly, as already read.
            // A toast-only one has had its moment.
            if (n.lastGeneration) {
                root.arrived[n.id] = Date.now();
                root.poke();
                Qt.callLater(root.sweep);
                return;
            }
            // Senders that restate one thing (volume, brightness) tag it; the
            // new one takes the old one's place.
            const key = "x-canonical-private-synchronous";
            const tag = n.hints[key];
            const old = tag ? root.tracked.find(o => o !== n && o.hints[key] === tag) : undefined;
            if (!old && !n.transient)
                root.record(n);
            root.arrived[n.id] = Date.now();
            if (!n.transient && !root.watching)
                root.unread[n.id] = true;
            root.poke();
            // In before the old one is out, so the toasts never blink away.
            root.show(n, old ? root.toasts.indexOf(old) : -1);
            if (old)
                old.expire();
        }
    }

    Timer {
        id: reaper
        onTriggered: {
            const now = Date.now();
            for (const n of root.toasts.filter(t => root.due[t.id] <= now))
                root.dropToast(n);
            root.schedule();
        }
    }
    Timer {
        interval: 60000
        running: true
        repeat: true
        onTriggered: {
            root.tick++;
            // The ribbon is today only.
            const midnight = new Date().setHours(0, 0, 0, 0);
            if (root.log.some(e => e.t < midnight))
                root.log = root.log.filter(e => e.t >= midnight);
        }
    }

    Component.onCompleted: {
        if (!Theme.demo)
            return;
        // A plausible day so far for the ribbon.
        const apps = ["Slack", "Mail", "Signal", "Calendar"];
        const start = new Date().setHours(0, 0, 0, 0);
        const sample = [];
        for (let s = 30; s * 900000 < Date.now() - start; s++) {
            const k = s * 37 % 100;
            if (k < (s >= 36 && s < 56 ? 70 : 30))
                sample.push({ t: start + s * 900000 + 1, app: apps[k % 4], critical: s === 45 });
        }
        log = sample;
    }
}
