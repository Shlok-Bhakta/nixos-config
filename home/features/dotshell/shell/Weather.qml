pragma Singleton
import Quickshell
import Quickshell.Io
import QtQuick
import "Icons.js" as Icons

// Five-day forecast. wttr.in places the machine from its IP address, then
// Open-Meteo gives the forecast for that spot.
Singleton {
    id: root

    // [{ day: "TUE", code, hi, lo }]
    property var days: []
    property int nowTemp: 0
    property int nowCode: 0
    property bool ready: days.length > 0
    property real fetchedAt: 0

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
    // Refetch when the forecast is missing or over half an hour old.
    function refresh() {
        if (Theme.demo || fetch.running || Date.now() - fetchedAt < 30 * 60 * 1000)
            return;
        fetch.running = true;
    }

    Process {
        id: fetch
        command: ["sh", "-c", "set -e; "
            + "loc=$(curl -fsS --max-time 10 'https://wttr.in/?format=j1' | jq -r '.nearest_area[0] | \"latitude=\\(.latitude)&longitude=\\(.longitude)\"'); "
            + "curl -fsS --max-time 10 \"https://api.open-meteo.com/v1/forecast?$loc&current=temperature_2m,weather_code&daily=weather_code,temperature_2m_max,temperature_2m_min&forecast_days=5&timezone=auto&temperature_unit="
            + (Theme.fahrenheit ? "fahrenheit" : "celsius") + "\""]
        stdout: StdioCollector {
            onStreamFinished: {
                try {
                    const j = JSON.parse(text);
                    const names = ["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT"];
                    root.nowTemp = Math.round(j.current.temperature_2m);
                    root.nowCode = j.current.weather_code;
                    root.days = j.daily.time.map((t, i) => ({
                        day: names[new Date(t + "T12:00:00").getDay()],
                        code: j.daily.weather_code[i],
                        hi: Math.round(j.daily.temperature_2m_max[i]),
                        lo: Math.round(j.daily.temperature_2m_min[i])
                    }));
                    root.fetchedAt = Date.now();
                } catch (e) {
                    console.warn("weather: could not read forecast:", e);
                }
            }
        }
    }

    Timer {
        interval: 60 * 60 * 1000
        running: !Theme.demo
        repeat: true
        triggeredOnStart: true
        onTriggered: root.refresh()
    }

    Component.onCompleted: {
        if (!Theme.demo)
            return;
        nowTemp = 64;
        nowCode = 3;
        days = [
            { day: "TUE", code: 3, hi: 64, lo: 48 }, { day: "WED", code: 61, hi: 57, lo: 46 }, { day: "THU", code: 63, hi: 55, lo: 45 },
            { day: "FRI", code: 0, hi: 66, lo: 46 }, { day: "SAT", code: 1, hi: 70, lo: 50 }
        ];
    }
}
