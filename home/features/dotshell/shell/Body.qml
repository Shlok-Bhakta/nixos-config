pragma Singleton
import Quickshell
import Quickshell.Io
import QtQuick
import "Emblems.js" as Emblems

// Food and steps, read from the machine that keeps them: the `food` and
// `health` commands there, reached over ssh. DOTSHELL_BODY_HOST names that
// machine ("local" when this is it); nothing shows until it has answered.
Singleton {
    id: root

    readonly property string host: Quickshell.env("DOTSHELL_BODY_HOST") || "crabcake"
    readonly property int stepGoal: 10000
    readonly property int span: 28

    property bool known: false
    property string plan: ""
    // Today: what has been eaten, what the day allows, and kcal by meal.
    property var eaten: ({})
    property var target: ({})
    property var meals: ({})
    // Steps in each hour of today, and today's total.
    property var hours: new Array(24).fill(0)
    readonly property int steps: hours.reduce((a, b) => a + b, 0)
    // The last `span` days, oldest first: { kcal, protein, logged, steps }.
    property var days: []
    property real fetchedAt: 0
    // Panels raise this while they are on show.
    property int watchers: 0
    onWatchersChanged: if (watchers > 0) refresh(60)

    function of(key) {
        return { have: eaten[key] || 0, want: target[key] || 0 };
    }
    function key(date) {
        return Qt.formatDate(date, "yyyy-MM-dd");
    }

    function _read(text) {
        const lines = text.split("\n");
        if (lines.length < 3)
            return;
        let today, report, samples;
        try {
            today = JSON.parse(lines[0]);
            report = JSON.parse(lines[1]);
            samples = JSON.parse(lines[2]);
        } catch (e) {
            return;
        }
        eaten = today.totals || {};
        target = today.targets || {};
        plan = today.goals ? today.goals.plan || "" : "";
        const by = {};
        for (const m in today.meals)
            by[m] = today.meals[m].totals.kcal || 0;
        meals = by;

        // Phone and watch both count steps: per hour, keep the larger.
        const hourly = {};
        for (const s of samples) {
            const k = s.d + " " + s.h;
            hourly[k] = Math.max(hourly[k] || 0, s.v);
        }
        const perDay = {}, now = key(new Date()), hrs = new Array(24).fill(0);
        for (const k in hourly) {
            const [d, h] = k.split(" ");
            perDay[d] = (perDay[d] || 0) + hourly[k];
            if (d === now)
                hrs[Number(h)] = Math.round(hourly[k]);
        }
        hours = hrs;
        days = (report.per_day || []).slice(-span).map(d => ({
            kcal: d.kcal || 0,
            protein: d.protein || 0,
            logged: d.entries > 0,
            steps: Math.round(perDay[d.day] || 0)
        }));
        known = true;
    }

    // Asks again unless the last answer is younger than `fresh` seconds.
    function refresh(fresh) {
        if (Theme.demo || fetch.running || Date.now() - fetchedAt < fresh * 1000)
            return;
        fetchedAt = Date.now();
        fetch.running = true;
    }
    readonly property string script: "food today --json | tr -d '\\n'; echo; food report --days " + span + " --json | tr -d '\\n'; echo; "
        + "health query \"select date(datetime(start_at, substr(coalesce(tz,'+0000'),1,3)||' hours')) d, "
        + "cast(strftime('%H', datetime(start_at, substr(coalesce(tz,'+0000'),1,3)||' hours')) as integer) h, source s, sum(value) v "
        + "from samples where type = 'HKQuantityTypeIdentifierStepCount' and start_at > datetime('now','-" + (span + 1) + " days') group by d,h,s\" | tr -d '\\n'; echo"
    Process {
        id: fetch
        command: root.host === "local" ? ["sh", "-c", root.script] : ["ssh", "-o", "BatchMode=yes", "-o", "ConnectTimeout=6", root.host, root.script]
        stdout: StdioCollector {
            onStreamFinished: root._read(text)
        }
    }
    Timer {
        interval: 600000
        running: !Theme.demo
        repeat: true
        triggeredOnStart: true
        onTriggered: root.refresh(300)
    }

    Component.onCompleted: {
        if (!Theme.demo)
            return;
        plan = "cut";
        target = { kcal: 1900, protein: 160, carbs: 173, fat: 63, fiber: 27 };
        eaten = { kcal: 1240, protein: 104, carbs: 118, fat: 38, fiber: 14 };
        meals = { breakfast: 380, lunch: 610, dinner: 0, snack: 250 };
        hours = [0, 0, 0, 0, 0, 0, 40, 310, 820, 260, 120, 90, 1180, 640, 150, 80, 210, 1460, 0, 0, 0, 0, 0, 0];
        const out = [];
        for (let i = 0; i < span; i++) {
            const r = Emblems.hash("body" + i);
            out.push({ kcal: 1500 + r % 800, protein: 110 + (r >>> 8) % 80, logged: r % 9 !== 0, steps: 3000 + (r >>> 4) % 10000 });
        }
        days = out;
        known = true;
    }
}
