import QtQuick
import QtQuick.Layouts
import "Sky.js" as Sky

// The date, a month calendar (scroll to change month, click the date to come
// back), today's hours, five days as thermal candles, a month of moons, and
// the year with its daylight underneath.
Panel {
    id: root
    // 53 week columns at an 8px pitch set the width; everything else fits it.
    panelWidth: 453

    property int offset: 0
    // Whole numbers of the date, so nothing below repaints every minute.
    readonly property int year: Sys.now.getFullYear()
    readonly property int month: Sys.now.getMonth()
    readonly property int date: Sys.now.getDate()
    readonly property int hour: Sys.now.getHours()
    readonly property date shown: new Date(year, month + offset, 1)
    readonly property int blanks: (shown.getDay() + 6) % 7
    readonly property int dayCount: new Date(shown.getFullYear(), shown.getMonth() + 1, 0).getDate()
    readonly property var dayNames: ["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT"]
    readonly property var monthNames: ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"]
    // Day of the year from 0, and how many days the year has.
    readonly property int dayOfYear: Math.round((new Date(year, month, date) - new Date(year, 0, 1)) / 86400000)
    readonly property int yearDays: new Date(year, 1, 29).getDate() === 29 ? 366 : 365

    // Each opening starts on this month.
    onShowingChanged: {
        if (!showing)
            return;
        offset = 0;
        Weather.refresh();
    }

    WheelHandler {
        // On the card itself, so the margins scroll too.
        parent: root
        acceptedDevices: PointerDevice.Mouse | PointerDevice.TouchPad
        // One month per wheel notch, however the device chops it up.
        property real turned: 0
        onWheel: event => {
            turned += event.angleDelta.y;
            while (Math.abs(turned) >= 120) {
                root.offset += turned > 0 ? -1 : 1;
                turned -= turned > 0 ? 120 : -120;
            }
        }
    }

    component Rule: Rectangle {
        Layout.fillWidth: true
        Layout.topMargin: 4
        Layout.bottomMargin: 4
        implicitHeight: 1
        color: Theme.a(Theme.text, 0.08)
    }

    // Today, or the month being browsed.
    Item {
        Layout.fillWidth: true
        implicitHeight: big.implicitHeight
        DotText {
            id: big
            text: root.offset === 0 ? root.dayNames[Sys.now.getDay()] + " " + root.date : root.monthNames[root.shown.getMonth()]
            color: root.offset === 0 ? Theme.text : Theme.mauve
            dot: 4
            gap: 2
        }
        DotText {
            x: big.implicitWidth + 16
            y: big.implicitHeight - implicitHeight
            text: (root.offset === 0 ? root.monthNames[root.month] + " " : "") + root.shown.getFullYear()
            color: root.offset === 0 ? Theme.overlay1 : Theme.mauve
        }
        MouseArea {
            anchors.fill: parent
            cursorShape: root.offset === 0 ? Qt.ArrowCursor : Qt.PointingHandCursor
            onClicked: root.offset = 0
        }
    }

    // Monday first, always six weeks so the panel never changes height. The
    // neighbouring months fill the ends, faintly.
    Grid {
        Layout.topMargin: 4
        columns: 7
        rowSpacing: 7
        Repeater {
            model: ["M", "T", "W", "T", "F", "S", "S"]
            Item {
                required property string modelData
                width: 60
                height: 23
                DotText { x: 23; text: parent.modelData; color: Theme.overlay0 }
            }
        }
        Repeater {
            model: 42
            Item {
                id: cell
                required property int index
                readonly property date day: new Date(root.shown.getFullYear(), root.shown.getMonth(), index - root.blanks + 1)
                readonly property bool inMonth: index >= root.blanks && index < root.blanks + root.dayCount
                readonly property bool isToday: day.getDate() === root.date && day.getMonth() === root.month && day.getFullYear() === root.year
                width: 60
                height: 23
                DotText {
                    x: Math.round((cell.width - implicitWidth) / 2)
                    text: cell.day.getDate()
                    color: cell.isToday ? Theme.mauve : !cell.inMonth ? Theme.a(Theme.text, 0.16) : cell.index % 7 >= 5 ? Theme.overlay0 : Theme.subtext1
                    glow: cell.isToday ? Theme.hot : !cell.inMonth ? 0 : Theme.glow
                    passes: cell.isToday ? 2 : 1
                }
            }
        }
    }

    Rule {}

    // Today hour by hour: a dot at each hour's temperature, rain hanging
    // under it in blue, longer the likelier. Hours stand two columns apart.
    RowLayout {
        Layout.fillWidth: true
        spacing: 12
        DotText { text: "TODAY" }
        Item { Layout.fillWidth: true }
        DotIcon {
            visible: Weather.ready
            rows: Weather.icon(Weather.nowCode)
            color: Weather.tint(Weather.nowCode)
            tints: ({ a: Weather.nowCode >= 95 ? Theme.yellow : Theme.blue })
        }
        DotText {
            visible: Weather.ready
            text: Weather.nowTemp + "°" + Weather.unit
        }
        DotText {
            text: Weather.ready ? Weather.word(Weather.nowCode) : Weather.status === "failed" ? "NO FORECAST" : "LOADING"
            color: Weather.ready ? Weather.tint(Weather.nowCode) : Weather.status === "failed" ? Theme.peach : Theme.overlay1
        }
    }
    DotGrid {
        cols: 47
        dot: 6
        gap: 3
        cells: {
            const cells = Array(470).fill(null);
            if (!Weather.ready)
                return cells;
            const temps = Weather.hours.filter(s => s).map(s => s.temp);
            const lo = Math.min(...temps), hi = Math.max(...temps);
            for (let h = 0; h < 24; h++) {
                const s = Weather.hours[h];
                if (!s)
                    continue;
                const fade = h < root.hour ? 0.4 : 1;
                // Seven levels for the temperature leave three rows for rain.
                const row = hi > lo ? Math.round((hi - s.temp) / (hi - lo) * 6) : 3;
                cells[row * 47 + h * 2] = h === root.hour ? Theme.mauve : Theme.a(Theme.yellow, fade);
                const drops = s.rain >= 75 ? 3 : s.rain >= 50 ? 2 : s.rain >= 30 ? 1 : 0;
                for (let d = 1; d <= drops; d++)
                    cells[(row + d) * 47 + h * 2] = Theme.a(Theme.blue, fade);
            }
            return cells;
        }
    }

    // Thermal candles: each day spans its low to its high on one shared
    // scale, every dot the colour of its own temperature.
    Row {
        id: candles
        Layout.topMargin: 6
        readonly property var days: Weather.ready ? Weather.days.filter(d => !isNaN(d.hi)) : []
        readonly property real lo: Math.min(...days.map(d => d.lo))
        readonly property real hi: Math.max(...days.map(d => d.hi))
        readonly property real step: Math.max(0.1, (hi - lo) / 9)
        Repeater {
            model: 5
            Item {
                id: candle
                required property int index
                readonly property var day: Weather.days[index]
                readonly property bool known: Weather.ready && !isNaN(day.hi)
                width: 84
                height: 99
                DotGrid {
                    cols: 3
                    dot: 5
                    gap: 2
                    cells: {
                        const cells = Array(30).fill(null);
                        if (!candle.known)
                            return cells;
                        const now = Math.max(candle.day.lo, Math.min(candle.day.hi, Weather.nowTemp));
                        for (let r = 0; r < 10; r++) {
                            const t = candles.hi - r * candles.step;
                            if (t < candle.day.lo - candles.step / 2 || t > candle.day.hi + candles.step / 2)
                                continue;
                            for (let c = 0; c < 3; c++)
                                cells[r * 3 + c] = Weather.heat(t);
                            // Today's candle carries the temperature right now.
                            if (candle.index === 0 && Math.abs(t - now) <= candles.step / 2)
                                cells[r * 3 + 1] = Theme.mauve;
                        }
                        return cells;
                    }
                }
                DotText { x: 28; text: candle.known ? candle.day.hi : "--" }
                DotText { x: 28; y: 45; text: candle.known ? candle.day.lo : "--"; color: Theme.overlay1 }
                DotText { y: 76; text: candle.day.day; color: candle.index === 0 ? Theme.text : Theme.overlay1 }
            }
        }
    }

    Rule {}

    // Moonth: the next thirty nights, tonight first.
    DotGrid {
        Layout.alignment: Qt.AlignHCenter
        cols: 103
        dot: 3
        gap: 1
        cells: {
            const cells = Array(103 * 12).fill("");
            for (let n = 0; n < 30; n++) {
                const phase = Sky.moonPhase(new Date(root.year, root.month, root.date + n, 21));
                // The terminator crosses the disc as the cosine of the phase.
                const k = Math.cos(2 * Math.PI * phase);
                for (let y = 0; y < 5; y++) {
                    for (let x = 0; x < 5; x++) {
                        if ((x === 0 || x === 4) && (y === 0 || y === 4))
                            continue;
                        const at = (x - 2) / Math.sqrt(6.6 - (y - 2) * (y - 2));
                        const lit = phase < 0.5 ? at > k : at < -k;
                        cells[(Math.floor(n / 15) * 7 + y) * 103 + n % 15 * 7 + x] = n === 0 ? Theme.a(Theme.mauve, lit ? 1 : 0.22) : lit ? Theme.a(Theme.text, 0.85) : null;
                    }
                }
            }
            return cells;
        }
    }

    Rule {}

    RowLayout {
        Layout.fillWidth: true
        spacing: 21
        DotText { text: root.year }
        Item { Layout.fillWidth: true }
        DotText { text: (root.dayOfYear + 1) + "/" + root.yearDays; color: Theme.overlay1 }
    }
    // The year, a dot a day in week-long columns, over the daylight lens: the
    // same 53 columns, 24 rows for the hours, lit from sunrise to sunset.
    Item {
        id: yearLens
        readonly property int week: Math.floor(root.dayOfYear / 7)
        readonly property real latitude: isNaN(Weather.latitude) ? 35 : Weather.latitude
        implicitWidth: grid.implicitWidth
        implicitHeight: grid.implicitHeight
        DotGrid {
            id: grid
            cols: 53
            dot: 5
            gap: 3
            cells: {
                const cells = [];
                for (let i = 0; i < 53 * 7; i++) {
                    const d = i % 53 * 7 + Math.floor(i / 53);
                    cells.push(d >= root.yearDays ? "" : d < root.dayOfYear ? Theme.a(Theme.text, 0.5) : null);
                }
                for (let x = 0; x < 53; x++)
                    cells.push("");
                for (let i = 0; i < 53 * 24; i++) {
                    const w = i % 53, past = w < yearLens.week;
                    const half = Sky.daylight(yearLens.latitude, Math.min(root.yearDays, w * 7 + 4)) / 2;
                    const off = Math.abs(Math.floor(i / 53) + 0.5 - 12);
                    // One dot of twilight beyond each end of the day.
                    cells.push(off < half ? (w === yearLens.week ? Theme.mauve : Theme.a(Theme.yellow, past ? 0.85 : 0.28)) : off < half + 1 ? Theme.a(Theme.peach, w <= yearLens.week ? 0.5 : 0.18) : null);
                }
                return cells;
            }
        }
        // Today, alone, so it can glow harder than the rest.
        DotGrid {
            x: yearLens.week * 8
            y: root.dayOfYear % 7 * 8
            dot: 5
            glow: Theme.hot
            cells: [Theme.mauve]
        }
    }
}
