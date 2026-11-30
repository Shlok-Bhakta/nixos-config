pragma Singleton
import Quickshell
import Quickshell.Io
import QtQuick
import "Icons.js" as Icons

// Hourly forecast for the next five days. wttr.in places the machine from its
// IP address, then Open-Meteo gives the forecast for that spot. Days and
// their highs and lows are cut from the hours by this machine's clock, so
// "today" moves on at midnight without a new fetch.
Singleton {
    id: root

    // "loading" until the first answer, then "ok" or "failed".
    property string status: "loading"
    // [{ t: ms, temp, rain: % }], an hour apart.
    property var hourly: []
    property int fetchedTemp: 0
    property int nowCode: 0
    property real fetchedAt: 0
    // Degrees north; NaN until a forecast has said where we are.
    property real latitude: NaN
    property string api: "https://api.open-meteo.com/v1/forecast"

    readonly property string unit: Theme.fahrenheit ? "F" : "C"
    readonly property string dayKey: Qt.formatDate(Sys.now, "yyyy-MM-dd")
    readonly property int hour: Sys.now.getHours()
    // Five days from today, each 24 slots of { temp, rain } or null.
    readonly property var week: {
        const start = new Date(dayKey + "T00:00:00");
        const out = [];
        for (let i = 0; i < 5; i++)
            out.push(Array(24).fill(null));
        for (const s of hourly) {
            const d = new Date(s.t);
            const i = Math.round((new Date(d.getFullYear(), d.getMonth(), d.getDate()) - start) / 86400000);
            if (i >= 0 && i < 5)
                out[i][d.getHours()] = s;
        }
        return out;
    }
    readonly property var hours: week[0]
    // [{ day: "TUE", hi, lo }], null for a day the forecast does not reach.
    readonly property var days: week.map((slots, i) => {
        const temps = slots.filter(s => s).map(s => s.temp);
        const d = new Date(dayKey + "T12:00:00");
        d.setDate(d.getDate() + i);
        return {
            day: ["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT"][d.getDay()],
            hi: temps.length ? Math.round(Math.max(...temps)) : NaN,
            lo: temps.length ? Math.round(Math.min(...temps)) : NaN
        };
    })
    // A forecast that still covers this hour. Once fetches keep failing, an
    // old one stops counting after three hours.
    readonly property bool ready: hours[hour] !== null && (status !== "failed" || Sys.now.getTime() - fetchedAt < 3 * 3600 * 1000)
    // The measured temperature while it is fresh, else this hour's forecast.
    readonly property int nowTemp: !ready ? 0 : Sys.now.getTime() - fetchedAt < 3600 * 1000 ? fetchedTemp : Math.round(hours[hour].temp)

    function icon(code) {
        if (code <= 1)
            return Icons.wxSun;
        if (code <= 48)
            return Icons.wxCloud;
        if (code >= 71 && code <= 77 || code === 85 || code === 86)
            return Icons.wxSnow;
        if (code >= 95)
            return Icons.wxStorm;
        return Icons.wxRain;
    }
    function tint(code) {
        if (code <= 1)
            return Theme.yellow;
        if (code <= 48)
            return Theme.sky;
        return Theme.blue;
    }
    // WMO weather code as one word.
    function word(code) {
        if (code <= 1)
            return "CLEAR";
        if (code <= 3)
            return "CLOUDY";
        if (code <= 48)
            return "FOG";
        if (code <= 57)
            return "DRIZZLE";
        if (code >= 71 && code <= 77 || code === 85 || code === 86)
            return "SNOW";
        if (code >= 95)
            return "STORM";
        return code >= 80 ? "SHOWERS" : "RAIN";
    }
    // A temperature as a colour, cold to hot.
    function heat(t) {
        const c = Theme.fahrenheit ? (t - 32) / 1.8 : t;
        return c < 0 ? Theme.blue : c < 8 ? Theme.sky : c < 16 ? Theme.green : c < 24 ? Theme.yellow : c < 30 ? Theme.peach : Theme.red;
    }
    // Refetch when the forecast is missing, failed or over half an hour old.
    function refresh() {
        if (Theme.demo || fetch.running || status === "ok" && Date.now() - fetchedAt < 30 * 60 * 1000)
            return;
        if (!ready)
            status = "loading";
        fetch.running = true;
    }

    Process {
        id: fetch
        // A day either side of the five, in case the forecast's timezone is
        // not this machine's.
        command: ["sh", "-c", "set -e; "
            + "loc=$(curl -fsS --max-time 10 'https://wttr.in/?format=j1' | jq -r '.nearest_area[0] | \"latitude=\\(.latitude)&longitude=\\(.longitude)\"'); "
            + "curl -fsS --max-time 10 \"" + root.api + "?$loc&current=temperature_2m,weather_code&hourly=temperature_2m,precipitation_probability"
            + "&past_days=1&forecast_days=6&timezone=auto&timeformat=unixtime&temperature_unit=" + (Theme.fahrenheit ? "fahrenheit" : "celsius") + "\""]
        stdout: StdioCollector {
            onStreamFinished: {
                try {
                    const j = JSON.parse(text);
                    root.hourly = j.hourly.time.map((t, i) => ({
                        t: t * 1000,
                        temp: j.hourly.temperature_2m[i],
                        rain: j.hourly.precipitation_probability[i] || 0
                    })).filter(s => s.temp !== null);
                    root.fetchedTemp = Math.round(j.current.temperature_2m);
                    root.nowCode = j.current.weather_code;
                    root.latitude = j.latitude;
                    root.fetchedAt = Date.now();
                    root.status = "ok";
                } catch (e) {
                    // curl failing leaves nothing to parse; either way, no forecast.
                    root.status = "failed";
                }
            }
        }
    }

    // Half-hourly; a failure is retried after a minute.
    Timer {
        interval: root.status === "failed" ? 60 * 1000 : 30 * 60 * 1000
        running: !Theme.demo
        repeat: true
        onTriggered: root.refresh()
    }

    Component.onCompleted: {
        if (!Theme.demo)
            return;
        // Six days of a mild week: cool nights, warm afternoons, rain midweek.
        const mid = [56, 51, 50, 56, 60, 58], swing = [8, 6, 5, 10, 10, 9];
        const start = new Date().setHours(0, 0, 0, 0);
        const sample = [];
        for (let i = 0; i < 144; i++) {
            const d = Math.floor(i / 24), h = i % 24;
            sample.push({
                t: start + i * 3600 * 1000,
                temp: mid[d] + swing[d] * Math.cos((h - 15) / 12 * Math.PI),
                rain: d === 0 && h >= 15 && h <= 19 ? [35, 60, 85, 70, 40][h - 15] : d === 1 || d === 2 ? 65 : 5
            });
        }
        hourly = sample;
        fetchedTemp = Math.round(sample[new Date().getHours()].temp);
        nowCode = 3;
        fetchedAt = Date.now();
        latitude = 35;
        status = "ok";
    }
}
