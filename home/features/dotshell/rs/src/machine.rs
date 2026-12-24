// Machine.qml: the machine's vitals for the Sys dropdown. Processor load
// accumulates on the 2 s tick that also drives the bar's core glyph; memory,
// temperature and uptime are read from /proc and /sys only while the
// dropdown is open. The services wall comes from systemd's managers over
// D-Bus (system and user), listed each time the dropdown opens; the battery's
// time left from UPower, following its change signals. The power profile
// (ThinkPad only) is read once at start and again each time the dropdown
// opens, never polled.
use crate::app::{App, Kind};
use crate::state::State;
use crate::when;
use futures_lite::StreamExt;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::OnceLock;
use zbus::zvariant::{OwnedObjectPath, OwnedValue};
use zbus::{Connection, MatchRule, MessageStream};

/// Samples of total load kept for the graph.
pub const SPAN: usize = 60;

/// Kilobytes. apps is what programs hold; cache is what the kernel would give back.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Mem {
    pub total: f64,
    pub apps: f64,
    pub cache: f64,
    pub free: f64,
    pub swap_total: f64,
    pub swap_used: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Unit {
    pub name: String,
    pub active: String,
    pub sub: String,
    /// The user's own, not the system's.
    pub user: bool,
}

pub struct Machine {
    /// Total load, 0-1, and its history, newest last.
    pub load: f32,
    pub threads: Vec<f32>,
    pub history: Vec<f32>,
    /// Degrees Celsius, -1 when no sensor is readable.
    pub temp: f32,
    pub mem: Mem,
    pub uptime: f64,
    /// Seconds until empty (or full while charging); 0 when unknown.
    pub battery_time: f64,
    /// (minutes since the epoch, percent), one every five minutes for a day.
    pub battery_history: Vec<(i64, i32)>,
    /// System services then the user's.
    pub units: Vec<Unit>,
    /// `thinkpad-power-profile` is on PATH (the laptop; not the desktop).
    pub profiles: bool,
    /// The profile last read; None until read (or when it reads as unknown).
    pub profile: Option<Profile>,
    /// A switch in flight, until the re-read comes back.
    pub profile_want: Option<Profile>,
    /// The last switch did not take: the one asked for, and when.
    pub profile_failed: Option<(Profile, std::time::Instant)>,
    temp_file: Option<PathBuf>,
    recording: bool,
    pub demo: bool,
}

impl Default for Machine {
    fn default() -> Self {
        Machine {
            load: 0.0,
            threads: vec![],
            history: vec![],
            temp: -1.0,
            mem: Mem::default(),
            uptime: 0.0,
            battery_time: 0.0,
            battery_history: vec![],
            units: vec![],
            profiles: false,
            profile: None,
            profile_want: None,
            profile_failed: None,
            temp_file: None,
            recording: false,
            demo: false,
        }
    }
}

/// thinkpad-power-profile's four profiles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    Saver,
    Balanced,
    TurboLite,
    Performance,
}

impl Profile {
    pub const ALL: [Profile; 4] = [Profile::Saver, Profile::Balanced, Profile::TurboLite, Profile::Performance];

    /// The name the command takes and prints.
    pub fn name(self) -> &'static str {
        match self {
            Profile::Saver => "power-saver",
            Profile::Balanced => "balanced",
            Profile::TurboLite => "turbo-lite",
            Profile::Performance => "performance",
        }
    }

    pub fn parse(s: &str) -> Option<Profile> {
        Profile::ALL.into_iter().find(|p| p.name() == s.trim())
    }

    pub fn label(self) -> &'static str {
        match self {
            Profile::Saver => "Saver",
            Profile::Balanced => "Balanced",
            Profile::TurboLite => "Turbo lite",
            Profile::Performance => "Performance",
        }
    }
}

const PROFILE_CMD: &str = "thinkpad-power-profile";

fn on_path(name: &str) -> bool {
    std::env::var_os("PATH").map_or(false, |p| std::env::split_paths(&p).any(|d| d.join(name).is_file()))
}

/// Runs `set` (when asked) then `get`; blocking, so off the UI thread.
fn run_profile(set: Option<Profile>) -> Option<Profile> {
    use std::process::{Command, Stdio};
    if let Some(p) = set {
        let _ = Command::new(PROFILE_CMD).args(["set", p.name()]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
    let out = Command::new(PROFILE_CMD).arg("get").stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    Profile::parse(&String::from_utf8_lossy(&out.stdout))
}

impl Machine {
    /// Average charge in each of `cols` equal slices of the last day, -1
    /// where nothing was recorded.
    pub fn battery_series(&self, cols: usize, now: i64) -> Vec<f32> {
        let now = now as f64 / 60.0;
        let slice = 1440.0 / cols as f64;
        let (mut sum, mut n) = (vec![0.0; cols], vec![0; cols]);
        for &(t, pct) in &self.battery_history {
            let i = cols as i64 - 1 - ((now - t as f64) / slice).floor().max(0.0) as i64;
            if i >= 0 && (i as usize) < cols {
                sum[i as usize] += pct as f64;
                n[i as usize] += 1;
            }
        }
        sum.iter().zip(n).map(|(s, n)| if n > 0 { (s / n as f64 / 100.0) as f32 } else { -1.0 }).collect()
    }

    /// The readings that only matter while the dropdown is open.
    pub fn slow(&mut self) {
        if let Ok(text) = fs::read_to_string("/proc/meminfo") {
            let mut kb: HashMap<&str, f64> = HashMap::new();
            for line in text.lines() {
                if let Some((k, v)) = line.split_once(':') {
                    if let Some(n) = v.split_whitespace().next().and_then(|n| n.parse().ok()) {
                        kb.insert(k, n);
                    }
                }
            }
            let get = |k: &str| kb.get(k).copied().unwrap_or(0.0);
            let (total, free) = (get("MemTotal"), get("MemFree"));
            let available = kb.get("MemAvailable").copied().unwrap_or(free);
            self.mem = Mem {
                total,
                apps: total - available,
                cache: available - free,
                free,
                swap_total: get("SwapTotal"),
                swap_used: get("SwapTotal") - get("SwapFree"),
            };
        }
        if let Some(up) = fs::read_to_string("/proc/uptime").ok().and_then(|t| t.split_whitespace().next()?.parse().ok()) {
            self.uptime = up;
        }
        if let Some(f) = &self.temp_file {
            self.temp = fs::read_to_string(f).ok().and_then(|t| t.trim().parse::<f32>().ok()).map_or(-1.0, |v| v / 1000.0);
        }
    }
}

/// Sensor files are numbered differently on every machine; look once.
fn probe_temp() -> Option<PathBuf> {
    let list = |base: &str, prefix: &str| -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = fs::read_dir(base)
            .map(|d| d.flatten().map(|e| e.path()).filter(|p| p.file_name().map_or(false, |n| n.to_string_lossy().starts_with(prefix))).collect())
            .unwrap_or_default();
        v.sort();
        v
    };
    let name = |p: PathBuf| fs::read_to_string(p).map(|s| s.trim().to_string()).unwrap_or_default();
    for h in list("/sys/class/hwmon", "hwmon") {
        if matches!(name(h.join("name")).as_str(), "k10temp" | "coretemp" | "zenpower" | "cpu_thermal") {
            return Some(h.join("temp1_input"));
        }
    }
    for z in list("/sys/class/thermal", "thermal_zone") {
        if matches!(name(z.join("type")).as_str(), "x86_pkg_temp" | "acpitz" | "cpu-thermal" | "cpu_thermal") {
            return Some(z.join("temp"));
        }
    }
    None
}

// ---- the 2 s tick and the dropdown ---------------------------------------------

/// A processor sample came in (total load, after the first).
pub fn tick(app: &mut App, total: Option<f32>) {
    let m = &mut app.st.machine;
    // Redraw the settings rail when its whole CPU percentage changes.
    let dots = |v: f32| (v.clamp(0.0, 1.0) * 100.0).round() as i32;
    let load_changed = total.map_or(false, |t| dots(t) != dots(m.load));
    if let Some(t) = total {
        m.load = t;
        if m.history.len() >= SPAN {
            m.history.drain(..m.history.len() + 1 - SPAN);
        }
        m.history.push(t);
    }
    let page = app.st.open.as_ref().and_then(|o| crate::panels::settings_page(&o.panel));
    let machine_page = matches!(page, Some("Sys" | "Power"));
    if machine_page {
        app.st.machine.slow();
    }
    if machine_page || (page.is_some() && load_changed) {
        for w in app.wins.iter_mut().filter(|w| w.kind == Kind::Panel) {
            w.dirty = true;
        }
    }
}

/// The settings dropdown opened: read the power profile for its tile.
pub fn peek_profile(st: &mut State) {
    if st.machine.demo || !st.machine.profiles || st.machine.profile_want.is_some() {
        return;
    }
    if let Some(tx) = ASK.get() {
        let _ = tx.try_send(Ask::Profile(None));
    }
}

/// The dropdown opened: read the slow things now and list the services.
pub fn opened(st: &mut State) {
    if st.machine.demo {
        return;
    }
    st.machine.slow();
    if let Some(tx) = ASK.get() {
        let _ = tx.try_send(Ask::Units);
        if st.machine.profiles && st.machine.profile_want.is_none() {
            let _ = tx.try_send(Ask::Profile(None));
        }
    }
}

/// Switches the power profile; the dropdown shows the choice at once and the
/// re-read settles it. Ignored while a switch is still going.
pub fn set_profile(st: &mut State, p: Profile) {
    let m = &mut st.machine;
    if !m.profiles || m.profile_want.is_some() || m.profile == Some(p) {
        return;
    }
    m.profile_failed = None;
    if m.demo {
        m.profile = Some(p);
        st.bar.profile = Some(p);
        return;
    }
    if let Some(tx) = ASK.get() {
        if tx.try_send(Ask::Profile(Some(p))).is_ok() {
            m.profile_want = Some(p);
        }
    }
}

/// Sets the backlight through logind, showing the new level at once.
pub fn set_brightness(st: &mut State, out: &mut Vec<crate::view::Out>, v: f32) {
    let v = v.clamp(0.01, 1.0);
    st.bar.brightness = v;
    st.brightness_held = Some(std::time::Instant::now());
    if let Some((name, raw)) = crate::sources::Sysfs::probe().backlight_raw(v) {
        out.push(crate::view::Out::Bus(crate::dbus::Ask::Brightness(name, raw)));
    }
}

// ---- battery history ------------------------------------------------------------

fn load_history(m: &mut Machine, now: i64) {
    let Some(text) = when::state_path("battery.json").and_then(|p| fs::read_to_string(p).ok()) else { return };
    let Ok(serde_json::Value::Array(list)) = serde_json::from_str(&text) else { return };
    let now = now as f64 / 60.0;
    m.battery_history = list
        .iter()
        .filter_map(|s| Some((s.get(0)?.as_f64()? as i64, s.get(1)?.as_f64()? as i32)))
        .filter(|s| now - (s.0 as f64) < 1440.0)
        .collect();
}

fn record(st: &mut State) {
    if st.bar.battery < 0.0 {
        return;
    }
    let now = when::js_round(when::now(st) as f64 / 60.0) as i64;
    let m = &mut st.machine;
    m.battery_history.retain(|s| now - s.0 < 1440);
    if m.battery_history.last().map_or(false, |s| now - s.0 < 5) {
        return;
    }
    m.battery_history.push((now, when::js_round(st.bar.battery as f64 * 100.0) as i32));
    let json: Vec<serde_json::Value> = m.battery_history.iter().map(|s| serde_json::json!([s.0, s.1])).collect();
    if let Some(p) = when::state_path("battery.json") {
        let _ = fs::write(p, serde_json::Value::Array(json).to_string());
    }
}

/// The battery reported in: once there is one, record its charge every five
/// minutes (the day of history survives restarts).
pub fn battery_seen(app: &mut App) {
    if app.st.bar.battery < 0.0 || app.st.machine.recording || app.st.machine.demo {
        return;
    }
    app.st.machine.recording = true;
    record(&mut app.st);
    use smithay_client_toolkit::reexports::calloop::timer::{TimeoutAction, Timer};
    let every = std::time::Duration::from_secs(300);
    let _ = app.lp.insert_source(Timer::from_duration(every), move |_, _, app: &mut App| {
        record(&mut app.st);
        TimeoutAction::ToDuration(every)
    });
}

// ---- D-Bus: systemd and UPower --------------------------------------------------

#[derive(Debug)]
pub enum Fact {
    Units(Vec<Unit>),
    BatteryTime(f64),
    /// The profile read back (after a switch to the one given, if any).
    Profile(Option<Profile>, Option<Profile>),
}

#[derive(Debug)]
pub enum Ask {
    Units,
    /// Read the power profile, switching to this one first.
    Profile(Option<Profile>),
}

static ASK: OnceLock<async_channel::Sender<Ask>> = OnceLock::new();

type Listed = Vec<(String, String, String, String, String, String, OwnedObjectPath, u32, String, OwnedObjectPath)>;

/// One manager's services, in systemctl's order.
async fn services(c: &Connection, user: bool) -> Vec<Unit> {
    let Ok(m) = c.call_method(Some("org.freedesktop.systemd1"), "/org/freedesktop/systemd1", Some("org.freedesktop.systemd1.Manager"), "ListUnits", &()).await else {
        return vec![];
    };
    let list: Listed = m.body().deserialize().unwrap_or_default();
    let mut out: Vec<Unit> = list
        .into_iter()
        .filter(|u| u.0.ends_with(".service"))
        .map(|u| Unit { name: u.0, active: u.3, sub: u.4, user })
        .collect();
    out.sort_by_key(|u| u.name.to_lowercase());
    out
}

async fn failures(c: &Option<Connection>) -> u32 {
    let Some(c) = c else { return 0 };
    let m = c.call_method(Some("org.freedesktop.systemd1"), "/org/freedesktop/systemd1", Some("org.freedesktop.DBus.Properties"), "Get", &("org.freedesktop.systemd1.Manager", "NFailedUnits")).await;
    m.ok().and_then(|m| m.body().deserialize::<OwnedValue>().ok()).and_then(|v| u32::try_from(v).ok()).unwrap_or(0)
}

/// Lists the services again.
pub fn recheck() {
    if let Some(tx) = ASK.get() {
        let _ = tx.try_send(Ask::Units);
    }
}

async fn battery_time(c: &Connection) -> f64 {
    let m = c
        .call_method(Some("org.freedesktop.UPower"), "/org/freedesktop/UPower/devices/DisplayDevice", Some("org.freedesktop.DBus.Properties"), "GetAll", &("org.freedesktop.UPower.Device",))
        .await;
    let p: HashMap<String, OwnedValue> = m.ok().and_then(|m| m.body().deserialize().ok()).unwrap_or_default();
    let get = |k: &str| p.get(k).and_then(|v| v.try_clone().ok());
    let is_battery = get("Type").and_then(|v| u32::try_from(v).ok()) == Some(2);
    let present = get("IsPresent").and_then(|v| bool::try_from(v).ok()) == Some(true);
    if !is_battery || !present {
        return 0.0;
    }
    let state = get("State").and_then(|v| u32::try_from(v).ok()).unwrap_or(0);
    let key = if state == 1 || state == 4 { "TimeToFull" } else { "TimeToEmpty" };
    get(key).and_then(|v| i64::try_from(v).ok()).unwrap_or(0) as f64
}

/// Starts the D-Bus thread and finds the temperature sensor.
pub fn start(st: &mut State, send: impl Fn(Fact) + Send + Clone + 'static) {
    st.machine.temp_file = probe_temp();
    st.machine.profiles = on_path(PROFILE_CMD);
    let now = when::now(st);
    load_history(&mut st.machine, now);
    let (tx, rx) = async_channel::unbounded::<Ask>();
    if st.machine.profiles {
        // Once, for the bar's battery tint; after this only on opening.
        let _ = tx.try_send(Ask::Profile(None));
    }
    let _ = ASK.set(tx);
    std::thread::spawn(move || {
        let ex = async_executor::LocalExecutor::new();
        futures_lite::future::block_on(ex.run(async {
            let system = crate::bus::system();
            let session = crate::bus::session();
            if let Some(sys) = system.clone() {
                let s = send.clone();
                ex.spawn(async move {
                    let rule = MatchRule::builder()
                        .msg_type(zbus::message::Type::Signal)
                        .sender("org.freedesktop.UPower")
                        .unwrap()
                        .path("/org/freedesktop/UPower/devices/DisplayDevice")
                        .unwrap()
                        .interface("org.freedesktop.DBus.Properties")
                        .unwrap()
                        .member("PropertiesChanged")
                        .unwrap()
                        .build();
                    let mut stream = MessageStream::for_match_rule(rule, &sys, Some(64)).await.ok();
                    let mut last = -1.0;
                    loop {
                        let t = battery_time(&sys).await;
                        if t != last {
                            s(Fact::BatteryTime(t));
                            last = t;
                        }
                        let Some(st) = stream.as_mut() else { return };
                        if st.next().await.is_none() {
                            return;
                        }
                        // Let a burst of changes settle.
                        async_io::Timer::after(std::time::Duration::from_millis(250)).await;
                        while futures_lite::future::poll_once(st.next()).await.flatten().is_some() {}
                    }
                })
                .detach();
            }
            // How many have failed is one number, asked for once a minute; what
            // they are only when it is another one.
            {
                let (system, session) = (system.clone(), session.clone());
                ex.spawn(async move {
                    let mut last = [0u32; 2];
                    async_io::Timer::after(std::time::Duration::from_secs(15)).await;
                    loop {
                        let now = [failures(&system).await, failures(&session).await];
                        if now != last {
                            last = now;
                            recheck();
                        }
                        async_io::Timer::after(std::time::Duration::from_secs(60)).await;
                    }
                })
                .detach();
            }
            while let Ok(ask) = rx.recv().await {
                match ask {
                    Ask::Units => {
                        let mut all = vec![];
                        if let Some(c) = &system {
                            all.extend(services(c, false).await);
                        }
                        if let Some(c) = &session {
                            all.extend(services(c, true).await);
                        }
                        send(Fact::Units(all));
                    }
                    Ask::Profile(set) => {
                        // sudo and TLP take a moment; keep D-Bus moving.
                        let s = send.clone();
                        std::thread::spawn(move || s(Fact::Profile(set, run_profile(set))));
                    }
                }
            }
        }));
    });
}

pub fn apply(app: &mut App, f: Fact) {
    match f {
        Fact::Units(u) => {
            app.st.machine.units = u;
            crate::warn::units(&mut app.st);
            app.dirty_all();
        }
        Fact::BatteryTime(t) => app.st.machine.battery_time = t,
        Fact::Profile(set, got) => {
            let m = &mut app.st.machine;
            if let Some(p) = set {
                m.profile_want = None;
                m.profile_failed = (got != set).then(|| (p, std::time::Instant::now()));
            }
            m.profile = got;
            if set.is_some() && std::mem::take(&mut app.st.warn.saving) {
                crate::tip::say(app, if got == set { "Saving power" } else { "Power saving didn’t come on" });
            }
            if app.st.bar.profile != got {
                app.st.bar.profile = got;
                app.dirty_all();
            }
        }
    }
    if app.st.open.as_ref().map_or(false, |o| crate::panels::settings_page(&o.panel).is_some()) {
        app.dirty_all();
    }
}

/// The sample machine of DOTSHELL_DEMO=1 (memory, uptime and temperature as
/// the reference screenshot's machine had them).
pub fn demo(st: &mut State) {
    let now = when::now(st);
    let m = &mut st.machine;
    m.demo = true;
    m.history = (0..SPAN)
        .map(|i| {
            let i = i as f32;
            0.22 + 0.2 * (i / 4.5).sin() * (i / 11.0).sin() + 0.1 * (i * 1.7).sin().abs()
        })
        .collect();
    m.load = 0.15;
    m.temp = 55.0;
    m.uptime = (75 * 24 + 22) as f64 * 3600.0 + 600.0;
    m.mem = Mem { total: 14_260_000.0, apps: 4_823_000.0, cache: 5_352_000.0, free: 4_085_000.0, swap_total: 8_000_000.0, swap_used: 7_900_000.0 };
    m.battery_time = 11520.0;
    m.profiles = true;
    m.profile = Some(Profile::TurboLite);
    st.bar.profile = m.profile;
    let m = &mut st.machine;
    let minutes = when::js_round(now as f64 / 60.0) as i64;
    m.battery_history = (0..288)
        .rev()
        .map(|i| {
            let f = i as f64;
            let pct = 62.0 + 30.0 * (f / 46.0).cos() - if i < 60 { (60.0 - f) * 0.15 } else { 0.0 };
            (minutes - i * 5, when::js_round(pct) as i32)
        })
        .collect();
    let mut wall: Vec<Unit> = (0..214)
        .map(|i| {
            let quiet = i * 7 % 11 < 3 || i * 5 % 17 == 2;
            Unit {
                name: format!("unit{i}.service"),
                active: if quiet { "inactive" } else { "active" }.into(),
                sub: if quiet { "dead" } else { "running" }.into(),
                user: false,
            }
        })
        .collect();
    wall[57] = Unit { name: "fwupd-refresh.service".into(), active: "failed".into(), sub: "failed".into(), user: false };
    wall[131] = Unit { name: "nix-gc.service".into(), active: "activating".into(), sub: "start".into(), user: false };
    m.units = wall;
}

#[cfg(test)]
mod tests {
    use super::Profile;

    #[test]
    fn profile_names_round_trip() {
        for p in Profile::ALL {
            assert_eq!(Profile::parse(p.name()), Some(p));
        }
        assert_eq!(Profile::parse("turbo-lite\n"), Some(Profile::TurboLite));
        assert_eq!(Profile::parse("unknown"), None);
    }
}
