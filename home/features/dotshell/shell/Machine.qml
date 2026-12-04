pragma Singleton
import Quickshell
import Quickshell.Io
import Quickshell.Services.UPower
import QtQuick

// The machine's vitals: processor, memory, battery, backlight, systemd units.
// Everything is read in-process from /proc and /sys; nothing here forks on a
// timer. The only processes are one path probe at startup and one unit
// listing each time the dropdown opens.
Singleton {
    id: root

    // The dropdown counts itself in while open; the slow readings (memory,
    // temperature, uptime) only run then.
    property int watchers: 0

    // One step per thread: 0 idle, 1-3 rising load, 4 above 80%, 5 above 95%.
    // Only reassigned when a step changes, so the bar glyph repaints only then.
    property var coreLevels: []
    property real load: 0
    // Total load, 0-1, newest last.
    property var history: []
    readonly property int span: 60
    // Degrees Celsius, -1 when no sensor is readable.
    property real temp: -1

    // Kilobytes. apps is what programs hold; cache is what the kernel would give back.
    property var mem: ({ total: 0, apps: 0, cache: 0, free: 0, swapTotal: 0, swapUsed: 0 })
    property real uptime: 0

    // -1 when the machine has none.
    property real brightness: Theme.demo ? 0.7 : -1
    readonly property real battery: Theme.demo ? 0.81 : dev !== null ? fraction(dev.percentage) : sysBattery
    readonly property bool charging: dev !== null ? dev.state === UPowerDeviceState.Charging || dev.state === UPowerDeviceState.FullyCharged : sysCharging
    // Seconds until empty (or full while charging) and watts; 0 when unknown.
    readonly property real batteryTime: Theme.demo ? 11520 : dev === null ? 0 : charging ? dev.timeToFull : dev.timeToEmpty
    readonly property real batteryRate: dev !== null ? Math.abs(dev.changeRate) : 0
    // [minutes since the epoch, percent], one every five minutes for a day.
    property var batteryHistory: []

    // [{ name, active, sub }], system services then the user's.
    property var units: []

    // UPower when its daemon answers, else the kernel's own files.
    readonly property var dev: !Theme.demo && UPower.displayDevice.ready && UPower.displayDevice.isLaptopBattery && UPower.displayDevice.isPresent ? UPower.displayDevice : null
    property real sysBattery: -1
    property bool sysCharging: false

    // DOTSHELL_SYSFS points the probe at a stand-in tree for testing.
    readonly property string sysfs: Quickshell.env("DOTSHELL_SYSFS") || "/sys"
    property string backlightDir: ""
    property string batteryDir: ""
    property string tempFile: ""

    function fraction(percent) {
        // UPower has reported both 0-1 and 0-100 across versions.
        return Math.max(0, Math.min(1, percent > 1 ? percent / 100 : percent));
    }

    function setBrightness(v) {
        v = Math.max(0.01, Math.min(1, v));
        brightness = v;
        Quickshell.execDetached(["brightnessctl", "--class", "backlight", "set", Math.round(v * 100) + "%"]);
    }

    function refreshUnits() {
        if (Theme.demo)
            return;
        lister.running = true;
    }

    // Average charge in each of `cols` equal slices of the last day, -1
    // where nothing was recorded.
    function batterySeries(cols) {
        const now = Date.now() / 60000, slice = 1440 / cols;
        const sum = new Array(cols).fill(0), n = new Array(cols).fill(0);
        for (const s of batteryHistory) {
            const i = cols - 1 - Math.max(0, Math.floor((now - s[0]) / slice));
            if (i >= 0 && i < cols) {
                sum[i] += s[1];
                n[i]++;
            }
        }
        return sum.map((v, i) => n[i] ? v / n[i] / 100 : -1);
    }

    // ---- processor -------------------------------------------------------

    property var _ticks: []
    function _cpu(text) {
        const lines = text.split("\n");
        const ticks = [], levels = [];
        let total = 0;
        for (const line of lines) {
            if (!line.startsWith("cpu"))
                break;
            const f = line.split(/\s+/);
            let all = 0;
            for (let k = 1; k <= 8; k++)
                all += Number(f[k]);
            const idle = Number(f[4]) + Number(f[5]);
            const i = ticks.length, was = _ticks[i];
            ticks.push([all, idle]);
            if (!was || all <= was[0])
                continue;
            const p = 1 - (idle - was[1]) / (all - was[0]);
            if (i === 0)
                total = p;
            else
                levels.push(p < 0.08 ? 0 : p < 0.3 ? 1 : p < 0.55 ? 2 : p < 0.8 ? 3 : p < 0.95 ? 4 : 5);
        }
        const first = _ticks.length === 0;
        _ticks = ticks;
        if (first)
            return;
        load = total;
        history = history.slice(-(span - 1)).concat([total]);
        if (levels.join() !== coreLevels.join())
            coreLevels = levels;
    }

    function _mem(text) {
        const kb = {};
        for (const line of text.split("\n")) {
            const m = line.match(/^(\w+):\s+(\d+)/);
            if (m)
                kb[m[1]] = Number(m[2]);
        }
        const total = kb.MemTotal || 0, free = kb.MemFree || 0;
        const available = kb.MemAvailable !== undefined ? kb.MemAvailable : free;
        mem = {
            total: total,
            apps: total - available,
            cache: available - free,
            free: free,
            swapTotal: kb.SwapTotal || 0,
            swapUsed: (kb.SwapTotal || 0) - (kb.SwapFree || 0)
        };
    }

    function _slow() {
        meminfo.reload();
        up.reload();
        if (tempFile !== "")
            heat.reload();
    }
    onWatchersChanged: if (watchers > 0) _slow()

    FileView {
        id: stat
        path: "/proc/stat"
        onLoaded: root._cpu(text())
    }
    FileView {
        id: meminfo
        path: "/proc/meminfo"
        onLoaded: root._mem(text())
    }
    FileView {
        id: up
        path: "/proc/uptime"
        onLoaded: root.uptime = parseFloat(text())
    }
    FileView {
        id: heat
        path: root.tempFile
        printErrors: false
        onLoaded: root.temp = Number(text()) / 1000
        onLoadFailed: root.temp = -1
    }
    Timer {
        interval: 2000
        running: true
        repeat: true
        onTriggered: {
            stat.reload();
            if (root.watchers > 0)
                root._slow();
        }
    }

    // ---- backlight -------------------------------------------------------

    function _backlight() {
        const max = Number(maxFile.text());
        if (max > 0 && briFile.loaded)
            brightness = Math.max(0, Math.min(1, Number(briFile.text()) / max));
    }
    FileView {
        id: maxFile
        path: root.backlightDir === "" ? "" : root.backlightDir + "/max_brightness"
        printErrors: false
        onLoaded: root._backlight()
    }
    // Our own writes show up as file changes; the keyboard's brightness keys
    // may not, hence the slow timer.
    FileView {
        id: briFile
        path: root.backlightDir === "" ? "" : root.backlightDir + "/brightness"
        printErrors: false
        watchChanges: true
        onFileChanged: reload()
        onLoaded: root._backlight()
    }
    Timer {
        interval: 5000
        running: root.backlightDir !== ""
        repeat: true
        onTriggered: briFile.reload()
    }

    // ---- battery ---------------------------------------------------------

    FileView {
        id: capacity
        path: root.batteryDir === "" ? "" : root.batteryDir + "/capacity"
        printErrors: false
        onLoaded: root.sysBattery = Number(text()) / 100
    }
    FileView {
        id: status
        path: root.batteryDir === "" ? "" : root.batteryDir + "/status"
        printErrors: false
        onLoaded: root.sysCharging = /^(Charging|Full)/.test(text())
    }
    Timer {
        interval: 30000
        running: root.batteryDir !== "" && root.dev === null
        repeat: true
        onTriggered: {
            capacity.reload();
            status.reload();
        }
    }

    // The day of history lives in the state directory so a restart keeps it.
    FileView {
        id: store
        path: Quickshell.statePath("battery.json")
        printErrors: false
        blockLoading: true
    }
    function _record() {
        const now = Math.round(Date.now() / 60000);
        const kept = batteryHistory.filter(s => now - s[0] < 1440);
        if (kept.length && now - kept[kept.length - 1][0] < 5)
            return;
        kept.push([now, Math.round(battery * 100)]);
        batteryHistory = kept;
        store.setText(JSON.stringify(kept));
    }
    Timer {
        interval: 300000
        running: root.battery >= 0 && !Theme.demo
        repeat: true
        triggeredOnStart: true
        onTriggered: root._record()
    }

    // ---- paths and units -------------------------------------------------

    // Sensor and device directories are numbered differently on every
    // machine; look once. Shell builtins only, so this is a single process.
    Process {
        running: true
        command: ["sh", "-c", "s=$1; "
            + "for h in $s/class/hwmon/hwmon*; do n=; read -r n 2>/dev/null <$h/name; case $n in k10temp|coretemp|zenpower|cpu_thermal) echo T $h/temp1_input;; esac; done; "
            + "for z in $s/class/thermal/thermal_zone*; do n=; read -r n 2>/dev/null <$z/type; case $n in x86_pkg_temp|acpitz|cpu-thermal|cpu_thermal) echo T $z/temp;; esac; done; "
            + "for b in $s/class/backlight/*; do [ -r $b/max_brightness ] && echo L $b; done; "
            + "for b in $s/class/power_supply/BAT*; do [ -r $b/capacity ] && echo B $b; done", "sh", root.sysfs]
        stdout: SplitParser {
            onRead: line => {
                const kind = line[0], path = line.slice(2);
                if (kind === "T" && root.tempFile === "")
                    root.tempFile = path;
                else if (kind === "L" && root.backlightDir === "" && !Theme.demo)
                    root.backlightDir = path;
                else if (kind === "B" && root.batteryDir === "" && !Theme.demo)
                    root.batteryDir = path;
            }
        }
    }

    // LOAD is skipped: UNIT LOAD ACTIVE SUB DESCRIPTION.
    Process {
        id: lister
        command: ["sh", "-c", "command -v systemctl >/dev/null 2>&1 || exit 0; "
            + "systemctl list-units --type=service --all --no-legend --plain 2>/dev/null; "
            + "systemctl --user list-units --type=service --all --no-legend --plain 2>/dev/null"]
        stdout: StdioCollector {
            onStreamFinished: {
                const found = [];
                for (const line of text.split("\n")) {
                    const f = line.trim().split(/\s+/);
                    if (f.length >= 4)
                        found.push({ name: f[0], active: f[2], sub: f[3] });
                }
                root.units = found;
            }
        }
    }

    Component.onCompleted: {
        if (!Theme.demo) {
            try {
                const now = Date.now() / 60000;
                batteryHistory = JSON.parse(store.text()).filter(s => now - s[0] < 1440);
            } catch (e) {
            }
            return;
        }
        const wave = [], day = [], wall = [];
        for (let i = 0; i < span; i++)
            wave.push(0.22 + 0.2 * Math.sin(i / 4.5) * Math.sin(i / 11) + 0.1 * Math.abs(Math.sin(i * 1.7)));
        history = wave;
        const now = Math.round(Date.now() / 60000);
        for (let i = 287; i >= 0; i--)
            day.push([now - i * 5, Math.round(62 + 30 * Math.cos(i / 46) - (i < 60 ? (60 - i) * 0.15 : 0))]);
        batteryHistory = day;
        for (let i = 0; i < 214; i++) {
            const quiet = i * 7 % 11 < 3 || i * 5 % 17 === 2;
            wall.push({ name: "unit" + i + ".service", active: quiet ? "inactive" : "active", sub: quiet ? "dead" : "running" });
        }
        wall[57] = { name: "fwupd-refresh.service", active: "failed", sub: "failed" };
        wall[131] = { name: "nix-gc.service", active: "activating", sub: "start" };
        units = wall;
    }
}
