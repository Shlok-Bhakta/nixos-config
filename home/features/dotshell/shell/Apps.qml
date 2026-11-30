pragma Singleton
import Quickshell
import Quickshell.Io
import QtQuick
import "Emblems.js" as Emblems

// The installed applications, how to rank them against a query, and how
// often each has been launched.
Singleton {
    id: root

    readonly property var list: DesktopEntries.applications.values.filter(e => !e.noDisplay)

    // id -> { n: launches ever, t: [unix seconds of launches in the window] }
    property var history: ({})
    readonly property int window: 28

    // Terminal=true entries need one; DesktopEntry.execute() does not wrap.
    readonly property string terminal: Quickshell.env("TERMINAL") || "ghostty"

    FileView {
        id: file
        path: Quickshell.statePath("launcher.json")
        // Missing until the first launch.
        printErrors: false
        onLoaded: {
            try {
                root.history = JSON.parse(text());
            } catch (e) {}
        }
    }

    function count(id) {
        const h = history[id];
        return (h ? h.n : 0) + (Theme.demo ? Emblems.hash(id) % 240 : 0);
    }

    // Launches per day, oldest first; the last entry is today.
    function days(id) {
        const out = new Array(window).fill(0), h = history[id];
        const end = new Date();
        end.setHours(24, 0, 0, 0);
        for (const t of h ? h.t : []) {
            const ago = Math.floor((end.getTime() / 1000 - t) / 86400);
            if (ago >= 0 && ago < window)
                out[window - 1 - ago]++;
        }
        if (Theme.demo && count(id) > 0)
            for (let i = 0; i < window; i++) {
                const r = Emblems.hash(id + i);
                if (r % 10 < 7)
                    out[i] += 1 + (r >>> 8) % 6;
            }
        return out;
    }

    function launch(entry) {
        const now = Math.floor(Date.now() / 1000);
        const h = history[entry.id] || { n: 0, t: [] };
        const next = Object.assign({}, history);
        next[entry.id] = { n: h.n + 1, t: h.t.filter(t => t > now - window * 86400).concat(now) };
        history = next;
        file.setText(JSON.stringify(next));

        if (entry.runInTerminal)
            Quickshell.execDetached({ command: [terminal, "-e"].concat(entry.command), workingDirectory: entry.workingDirectory });
        else
            entry.execute();
    }

    // Where `q` matches `name`, best kind first: 0 prefix, 1 start of a later
    // word, 2 anywhere, 3 letters in order. Returns [kind, matched indexes]
    // or null.
    function match(name, q) {
        const run = at => [...q].map((_, i) => at + i);
        if (name.startsWith(q))
            return [0, run(0)];
        for (let at = name.indexOf(q); at >= 0; at = name.indexOf(q, at + 1))
            if (" -_.".includes(name[at - 1]))
                return [1, run(at)];
        if (name.includes(q))
            return [2, run(name.indexOf(q))];
        // Prefer letters that begin at a word ("stu c" is STUdio Code, not
        // viSual sTUdio Code); failing that, the first that fit.
        const walk = from => {
            const at = [];
            for (let i = from; i < name.length && at.length < q.length; i++)
                if (name[i] === q[at.length])
                    at.push(i);
            return at.length === q.length ? at : null;
        };
        for (let from = 0; from >= 0; from = name.indexOf(" ", from) + 1 || -1) {
            const at = walk(from);
            if (at && at[0] === from)
                return [3, at];
        }
        const at = walk(0);
        return at ? [3, at] : null;
    }

    // Up to `limit` of { entry, lit } best first; lit holds the indexes of
    // the name's characters that the query matched. An empty query lists the
    // most used.
    function search(query, limit) {
        const q = query.trim().toLowerCase();
        const hits = [];
        for (const entry of list) {
            const m = q === "" ? [0, []] : match(entry.name.toLowerCase(), q);
            if (m)
                hits.push({ entry: entry, kind: m[0], lit: m[1], n: count(entry.id) });
        }
        hits.sort((a, b) => a.kind - b.kind || b.n - a.n || a.entry.name.localeCompare(b.entry.name));
        return hits.slice(0, limit);
    }
}
