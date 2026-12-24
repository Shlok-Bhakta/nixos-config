// What the machine has to say for itself, before it is too late to hear it:
// the battery is low, the disk nearly full, something that runs in the
// background has stopped, a calendar brings nothing new. Each is a
// notification like any other, said once, and said again only after it was
// right in between.
use crate::app::App;
use crate::machine::{Profile, Unit};
use crate::net::Online;
use crate::notify::Notif;
use crate::state::State;
use crate::view::Out;
use std::collections::HashSet;
use std::time::Instant;

/// Its notifications' ids, away from those the server gives out.
const BASE: u32 = 0x2000_0000;

#[derive(Clone, Copy, PartialEq, Debug)]
#[repr(u32)]
enum Of {
    Battery = 0,
    Disk = 1,
    Calendar = 2,
    Wifi = 3,
    Pairing = 4,
    Sound = 5,
    Note = 6,
    /// And up: one for each unit, each thing over Bluetooth, each message.
    Unit = 16,
    Gear = 0x10_0000,
    Unsent = 0x20_0000,
}

#[derive(Default)]
pub struct Warn {
    /// How low it has been said to be: 0 (not), then LOW's.
    battery: usize,
    disk: usize,
    /// The same of what is connected over Bluetooth: how many of FLAT's.
    gear: Vec<(String, usize)>,
    /// The units said to have stopped, and which one a notification is about.
    down: Option<HashSet<String>>,
    about: Vec<(u32, Unit)>,
    n: u32,
    cals: HashSet<String>,
    /// The network it has been said of that it leads nowhere, and how.
    net: Option<(String, Online)>,
    pairing: Option<u32>,
    came: u32,
    /// The note last added to.
    note: String,
    /// On the charger, as was last told; and that it is about to be told.
    plugged: Option<bool>,
    settling: bool,
    /// What it is connected by, as was last told (None: the shell just came);
    /// that a change of it is being waited out; and when someone last saw to
    /// that here, who needs no telling.
    link: Option<Option<String>>,
    linking: bool,
    pub meddled: Option<Instant>,
    /// The network last told not to have let us in.
    shut: Option<Instant>,
    /// The same of a VPN, and of something over Bluetooth.
    vpn: Option<Instant>,
    apart: Option<Instant>,
    /// The last message told not to have gone, and the conversations of those.
    unsent: u32,
    whose: Vec<(u32, String)>,
    /// Asked for on a notification, so to be told what came of it.
    pub saving: bool,
    /// The output that plays, by its own name.
    heard: String,
}

pub fn ours(id: u32) -> bool {
    id & 0xF000_0000 == BASE
}

fn say(st: &mut State, id: u32, app: &str, summary: String, body: String, critical: bool, actions: &[(&str, &str)]) {
    let actions = actions.iter().map(|(k, l)| (k.to_string(), l.to_string())).collect();
    // (One that is there still says the new thing in its place.)
    st.notifs.incoming(Notif { id, app: app.into(), summary, body, actions, critical, timeout: if critical { 0 } else { 10_000 }, ..Default::default() }, Instant::now());
}

fn unsay(st: &mut State, id: u32) {
    st.notifs.close(id, crate::notifs::CLOSED);
}

// ---- the headphones' battery ----------------------------------------------------

const FLAT: [f32; 2] = [0.15, 0.05];

/// Headphones, a mouse, a keyboard running low: said before they are gone,
/// once at each step, and again only after they were charged.
pub fn gear(st: &mut State) {
    let known: Vec<_> = st.bt.devices.iter().filter(|d| d.connected && !d.phone && d.battery >= 0.0).map(|d| (d.path.clone(), d.name.clone(), d.battery)).collect();
    for (path, name, level) in known {
        let k = st.warn.gear.iter().position(|g| g.0 == path).unwrap_or_else(|| {
            st.warn.gear.push((path, 0));
            st.warn.gear.len() - 1
        });
        let (was, id) = (st.warn.gear[k].1, BASE + Of::Gear as u32 + k as u32);
        let step = FLAT.iter().filter(|l| level <= **l + 0.001).count();
        if step > was {
            st.warn.gear[k].1 = step;
            say(st, id, "Bluetooth", format!("{name} at {}%", crate::when::js_round(level as f64 * 100.0)), "It needs charging soon".into(), false, &[]);
        } else if was > 0 && level > 0.25 {
            st.warn.gear[k].1 = 0;
            unsay(st, id);
        }
    }
}

// ---- the battery --------------------------------------------------------------

/// Said at these, the last two whatever is on the screen.
const LOW: [f32; 3] = [0.20, 0.10, 0.05];

/// The level or the charger changed.
pub fn battery(st: &mut State) {
    let (level, id) = (st.bar.battery, BASE + Of::Battery as u32);
    if level < 0.0 || st.machine.demo {
        return;
    }
    if st.bar.charging || st.bar.plugged {
        if std::mem::take(&mut st.warn.battery) > 0 {
            unsay(st, id);
        }
        return;
    }
    let step = LOW.iter().filter(|l| level <= **l + 0.001).count();
    if step <= st.warn.battery {
        return;
    }
    st.warn.battery = step;
    let left = crate::when::js_round(st.machine.battery_time / 60.0) as i64;
    // (Just off the charger it does not know yet; and a day is a guess.)
    let body = match left {
        3..=59 => format!("About {left} min left"),
        60..=600 => format!("About {} h {:02} min left", left / 60, left % 60),
        _ => String::new(),
    };
    let saves = st.machine.profiles && st.machine.profile != Some(Profile::Saver);
    say(st, id, "Battery", format!("Battery at {}%", crate::when::js_round(level as f64 * 100.0)), body, step > 1, if saves { &[("save", "Save power")] } else { &[] });
}

/// The charger came or went: a word on it, once it has made up its mind. (A
/// cable half in comes and goes. And the bar hears of a charger that is back
/// only after a while, of the battery that fills at once.)
pub fn charger(app: &mut App) {
    use smithay_client_toolkit::reexports::calloop::timer::{TimeoutAction, Timer};
    let on = |st: &State| st.bar.plugged || st.bar.charging;
    let now = Some(on(&app.st));
    let w = &mut app.st.warn;
    if w.plugged == now || std::mem::replace(&mut w.settling, true) {
        return;
    }
    let _ = app.lp.insert_source(Timer::from_duration(std::time::Duration::from_millis(1200)), move |_, _, app: &mut App| {
        let now = on(&app.st);
        app.st.warn.settling = false;
        // (As it was when the shell came is no news.)
        let was = app.st.warn.plugged.replace(now);
        if was.is_some_and(|w| w != now) && app.st.bar.battery >= 0.0 {
            let what = on_power(now, app.st.bar.charging, app.st.bar.battery);
            crate::tip::say(app, &what);
        }
        TimeoutAction::Drop
    });
}

fn on_power(plugged: bool, charging: bool, level: f32) -> String {
    let n = crate::when::js_round(level as f64 * 100.0);
    let how = match (plugged, charging && n < 100.0) {
        (false, _) => "On battery",
        (true, true) => "Charging",
        (true, false) => "Plugged in",
    };
    format!("{how}  ·  {n}%")
}

// ---- the disk -----------------------------------------------------------------

/// So little is left, of the whole and in bytes, whichever is less.
const FULL: [(f64, u64); 2] = [(0.08, 20 << 30), (0.02, 4 << 30)];

fn space(path: &str) -> Option<(u64, u64)> {
    let path = std::ffi::CString::new(path).ok()?;
    unsafe {
        let mut s: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(path.as_ptr(), &mut s) != 0 {
            return None;
        }
        Some((s.f_bavail as u64 * s.f_frsize as u64, s.f_blocks as u64 * s.f_frsize as u64))
    }
}

/// How full: 0 (there is room), 1, 2.
fn full((free, all): (u64, u64), was: usize) -> usize {
    let under = |k: f64| FULL.iter().filter(|(part, bytes)| (free as f64) < k * (part * all as f64).min(*bytes as f64)).count();
    // (Not in and out of it at the edge.)
    under(1.0).max(under(1.25).min(was))
}

fn disk(st: &mut State) {
    let Some(is) = space("/") else { return };
    let (was, id) = (st.warn.disk, BASE + Of::Disk as u32);
    let now = full(is, was);
    st.warn.disk = now;
    if now > was {
        let gb = is.0 as f64 / (1u64 << 30) as f64;
        say(st, id, "Disk", "Disk almost full".into(), if gb < 10.0 { format!("{gb:.1} GB left") } else { format!("{gb:.0} GB left") }, now > 1, &[("big", "What's big")]);
    } else if now == 0 && was > 0 {
        unsay(st, id);
    }
}

// ---- what runs in the background -------------------------------------------------

/// Those that fail by the way, and nobody misses: no network yet, a program
/// that ended badly in a unit made for it.
fn minor(name: &str) -> bool {
    ["run-", "app-", "user@", "session-", "systemd-coredump", "nixos-rebuild", "fwupd-refresh", "NetworkManager-wait-online", "nh-clean", "nix-gc", "nix-optimise", "logrotate"].iter().any(|m| name.starts_with(m))
}

/// What a person calls it.
fn called(name: &str) -> String {
    let bare = name.trim_end_matches(".service");
    let known = [
        ("tetherd", "The phone link"), ("bluetooth", "Bluetooth"), ("NetworkManager", "The network"), ("cliphist", "Clipboard history"), ("cliphist-images", "Clipboard history"),
        ("pipewire", "Sound"), ("pipewire-pulse", "Sound"), ("wireplumber", "Sound"), ("tailscaled", "Tailscale"), ("thinkpad-power-monitor", "Power switching"),
        ("hypridle", "Automatic locking"), ("cups", "Printing"), ("open-fprintd", "The fingerprint reader"), ("tlp", "Battery saving"), ("syncthing", "Syncthing"),
    ];
    known.iter().find(|k| k.0 == bare).map_or_else(|| bare.to_string(), |k| k.1.to_string())
}

/// Where those said are kept, so that a new shell does not say them again.
fn kept() -> Option<std::path::PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR").filter(|_| !cfg!(test)).map(|d| std::path::PathBuf::from(d).join("dotshell-failed"))
}

/// systemd's services, as they are now.
pub fn units(st: &mut State) {
    if st.machine.demo || st.machine.units.is_empty() {
        return;
    }
    let bad: Vec<Unit> = st.machine.units.iter().filter(|u| u.active == "failed" && !minor(&u.name)).cloned().collect();
    let was = st.warn.down.take().unwrap_or_else(|| kept().and_then(|p| std::fs::read_to_string(p).ok()).map_or_else(HashSet::new, |t| t.lines().map(String::from).collect()));
    let now: HashSet<String> = bad.iter().map(|u| u.name.clone()).collect();
    if was != now {
        if let Some(p) = kept() {
            let _ = std::fs::write(p, now.iter().map(|n| format!("{n}\n")).collect::<String>());
        }
    }
    // Right again: nothing to say any more.
    let right: Vec<u32> = st.warn.about.iter().filter(|a| !now.contains(&a.1.name)).map(|a| a.0).collect();
    st.warn.about.retain(|a| now.contains(&a.1.name));
    right.into_iter().for_each(|id| unsay(st, id));
    st.warn.down = Some(now);
    let new: Vec<Unit> = bad.into_iter().filter(|u| !was.contains(&u.name)).collect();
    // (A whole row of them is one thing gone wrong.)
    let more = new.len().saturating_sub(3);
    for u in new.into_iter().take(3) {
        if u.name == "disk-health.service" || u.name.starts_with("btrfs-scrub") {
            say(st, BASE + Of::Disk as u32, "Disk", "The disk may be failing".into(), "Copy what matters somewhere else".into(), true, &[("log", "Details")]);
            continue;
        }
        st.warn.n = (st.warn.n + 1) % 0x00FF_FFFF;
        let id = BASE + Of::Unit as u32 + st.warn.n;
        let body = if more > 0 { format!("And {more} more") } else { u.name.clone() };
        say(st, id, "System", format!("{} stopped working", called(&u.name)), body, false, &[("again", "Restart"), ("log", "Why")]);
        st.warn.about.push((id, u));
    }
}

// ---- calendars ------------------------------------------------------------------

/// After a round of fetches: those that have brought nothing for long.
pub fn calendars(st: &mut State) {
    let (now, id) = (crate::when::now(st), BASE + Of::Calendar as u32);
    let stale: Vec<(String, i64)> = st.calendar.cals.iter().filter(|c| c.stale(now)).map(|c| (c.label.clone(), c.good)).collect();
    let new = stale.iter().find(|c| !st.warn.cals.contains(&c.0)).cloned();
    st.warn.cals = stale.iter().map(|c| c.0.clone()).collect();
    if let Some((name, good)) = new {
        let days = (now - good) / 86_400;
        let body = match days {
            _ if good == 0 => "Its link doesn't work".into(),
            0 => "Nothing new since this morning".to_string(),
            1 => "Nothing new since yesterday".into(),
            n => format!("Nothing new for {n} days"),
        };
        say(st, id, "Calendar", format!("{name} stopped updating"), body, false, &[]);
    } else if stale.is_empty() {
        unsay(st, id);
    }
}

// ---- the network, and what pairs --------------------------------------------------

/// Connected, but not to the internet.
pub fn net(st: &mut State) {
    let id = BASE + Of::Wifi as u32;
    let is = (st.net.online != Online::Yes).then(|| (st.net.using.clone().unwrap_or_default(), st.net.online));
    if st.warn.net == is {
        return;
    }
    st.warn.net = is.clone();
    let Some((name, how)) = is else { return unsay(st, id) };
    let name = if name.is_empty() { "The network".into() } else { name };
    match how {
        Online::Portal => say(st, id, "Wi-Fi", format!("{name} needs you to sign in"), String::new(), false, &[("default", ""), ("signin", "Sign in")]),
        _ => say(st, id, "Wi-Fi", format!("{name} has no internet"), String::new(), false, &[]),
    }
}

const CABLE: &str = "the cable";

/// The Wi-Fi dropped, or it is another one now: a word on it, if that lasts.
pub fn link(app: &mut App) {
    use smithay_client_toolkit::reexports::calloop::timer::{TimeoutAction, Timer};
    let now = |st: &State| if st.net.wired { Some(CABLE.to_string()) } else { st.net.using.clone() };
    // Asked for on the page, and that is closed by now.
    if let Some(r) = app.st.net.refused.clone().filter(|r| app.st.warn.shut != Some(r.at)) {
        app.st.warn.shut = Some(r.at);
        if !app.wins.iter().any(|w| w.kind == crate::app::Kind::Panel) {
            crate::tip::say(app, &refused_says(&r));
        }
    }
    if let Some((name, at)) = app.st.net.vpn_failed.clone().filter(|f| app.st.warn.vpn != Some(f.1)) {
        app.st.warn.vpn = Some(at);
        crate::tip::say(app, &format!("The VPN didn’t connect  ·  {name}"));
    }
    let is = now(&app.st);
    if app.st.warn.link.as_ref() == Some(&is) || std::mem::replace(&mut app.st.warn.linking, true) {
        return;
    }
    // (It mostly is back at once by itself.)
    let wait = std::time::Duration::from_millis(if is.is_some() { 800 } else { 6000 });
    let _ = app.lp.insert_source(Timer::from_duration(wait), move |_, _, app: &mut App| {
        let is = now(&app.st);
        app.st.warn.linking = false;
        let was = app.st.warn.link.replace(is.clone());
        let own = !app.st.net.wifi_on || app.st.warn.meddled.is_some_and(|m| m.elapsed().as_secs() < 20);
        let seen = app.wins.iter().any(|w| w.kind == crate::app::Kind::Panel);
        if let Some(what) = was.filter(|_| !seen).and_then(|was| link_says(was.as_deref(), is.as_deref(), own)) {
            crate::tip::say(app, &what);
        }
        TimeoutAction::Drop
    });
}

/// Whether someone looks at that page of the settings.
pub fn on_page(app: &App, name: &str) -> bool {
    app.wins.iter().any(|w| w.kind == crate::app::Kind::Panel) && app.st.open.as_ref().is_some_and(|o| o.panel == name)
}

/// Bluetooth did not do what was asked of it, and the page that says why is
/// closed by now.
pub fn apart(app: &mut App) {
    let Some((at, what)) = apart_says(&app.st.bt).filter(|(at, _)| app.st.warn.apart.is_none_or(|t| t < *at)) else { return };
    app.st.warn.apart = Some(at);
    if !on_page(app, "Bt") {
        crate::tip::say(app, &what);
    }
}

fn apart_says(bt: &crate::bt::Bt) -> Option<(Instant, String)> {
    let gone = bt.devices.iter().filter_map(|d| d.failed.filter(|f| f.1 != "Cancelled").map(|(at, why)| (at, format!("{why}  ·  {}", d.name))));
    gone.chain(bt.stuck.map(|at| (at, "Bluetooth didn’t come on".into()))).max_by_key(|f| f.0)
}

/// A message written on the phone's page did not go, and that conversation is
/// not the one there to `see`: it is to be found among the notifications, and
/// a click on it goes there.
pub fn unsent(st: &mut State, see: Option<&str>) {
    let new: Vec<_> = st.imsg.lost.iter().filter(|l| l.n > st.warn.unsent).cloned().collect();
    for l in new {
        st.warn.unsent = l.n;
        if see == Some(&l.chat) {
            continue;
        }
        let id = BASE + Of::Unsent as u32 + l.n;
        st.warn.whose.push((id, l.chat));
        let text = if l.text.is_empty() { "A picture".into() } else { l.text };
        say(st, id, "Messages", crate::imsg::unsent(&l.name, &l.why), text, false, &[("default", "")]);
    }
}

fn refused_says(r: &crate::join::Refused) -> String {
    format!("{}  ·  {}", if r.ask { "Wrong password" } else { "Didn’t connect" }, r.ssid)
}

fn link_says(was: Option<&str>, is: Option<&str>, own: bool) -> Option<String> {
    match (was, is) {
        (a, b) if a == b => None,
        (_, Some(b)) => Some(format!("Connected  ·  {b}")),
        (Some(CABLE), None) => Some("The cable is out".into()),
        (Some(a), None) if !own => Some(format!("Wi-Fi dropped  ·  {a}")),
        _ => None,
    }
}

/// Headphones came, and are heard through now: said for a moment.
pub fn sound(st: &mut State) {
    let id = BASE + Of::Sound as u32;
    let n = st.sound.came.as_ref().map_or(0, |c| c.0);
    if n == st.warn.came {
        return;
    }
    st.warn.came = n;
    if let Some((_, name)) = st.sound.came.clone() {
        through(st, id, &name);
    }
}

fn through(st: &mut State, id: u32, name: &str) {
    let n = Notif { id, app: "Sound".into(), summary: format!("Playing through {name}"), transient: true, timeout: 3000, ..Default::default() };
    st.notifs.incoming(n, Instant::now());
}

/// They went, out of reach or empty, and something else plays now: that is
/// said too. (A headset that changes how it is connected is gone for a moment.)
pub fn unheard(app: &mut App) {
    use smithay_client_toolkit::reexports::calloop::timer::{TimeoutAction, Timer};
    let st = &mut app.st;
    let Some(is) = st.sound.sinks.iter().find(|d| d.active).map(|d| d.name.clone()) else { return };
    let was = std::mem::replace(&mut st.warn.heard, is);
    let gone = |st: &State, name: &str| !st.sound.sinks.iter().any(|d| d.name == name);
    if !crate::audio::worn(&was) || !gone(st, &was) {
        return;
    }
    let _ = app.lp.insert_source(Timer::from_duration(std::time::Duration::from_millis(1500)), move |_, _, app: &mut App| {
        let now = app.st.sound.sinks.iter().find(|d| d.active && d.name != "auto_null").map(|d| d.label.clone());
        if let Some(name) = now.filter(|_| gone(&app.st, &was)) {
            through(&mut app.st, BASE + Of::Sound as u32, &name);
            app.dirty_all();
        }
        TimeoutAction::Drop
    });
}

/// Something was put on today's note, from the launcher; or could not be.
pub fn noted(st: &mut State, text: String, at: Option<String>) {
    let id = BASE + Of::Note as u32;
    let Some(at) = at else { return say(st, id, "Notes", "That note could not be written".into(), text, false, &[]) };
    st.warn.note = at;
    let n = Notif { id, app: "Notes".into(), summary: "Added to today’s note".into(), body: text, actions: vec![("open".into(), "Open".into())], transient: true, timeout: 4000, ..Default::default() };
    st.notifs.incoming(n, Instant::now());
}

/// Something pairs, and has a number to compare or to type.
pub fn pairing(st: &mut State) {
    let id = BASE + Of::Pairing as u32;
    let is = st.bt.pairing.clone();
    if st.warn.pairing == is.as_ref().map(|p| p.n) {
        return;
    }
    st.warn.pairing = is.as_ref().map(|p| p.n);
    let Some(p) = is else { return unsay(st, id) };
    let name = if p.name.is_empty() { "a device" } else { &p.name };
    if p.shows {
        say(st, id, "Bluetooth", format!("Type {} on {name}", p.code), "Then press Enter there".into(), true, &[]);
    } else {
        say(st, id, "Bluetooth", format!("Pair with {name}?"), format!("It should show {}", p.code), true, &[("pair", "Pair"), ("no", "No")]);
    }
}

// ---- in the shell ----------------------------------------------------------------

fn in_terminal(cmd: &str) {
    crate::sources::spawn(&["ghostty", "-e", "sh", "-c", cmd]);
}

/// A button on one of them.
pub fn action(st: &mut State, id: u32, key: &str) -> Option<Vec<Out>> {
    let unit = st.warn.about.iter().find(|a| a.0 == id).map(|a| a.1.clone());
    match (key, unit) {
        ("signin", _) | ("default", _) if id == BASE + Of::Wifi as u32 => return Some(vec![Out::Net(crate::net::Ask::SignIn), Out::Web(crate::net::SIGN_IN.into())]),
        ("open" | "default", _) if id == BASE + Of::Note as u32 => return Some(crate::launcher::to_note(&st.warn.note)),
        ("pair" | "no", _) => return Some(vec![Out::Bt(crate::bt::Ask::Answer(key == "pair"))]),
        ("default", _) if id >= BASE + Of::Unsent as u32 => {
            let chat = st.warn.whose.iter().find(|w| w.0 == id)?.1.clone();
            return Some(vec![Out::Spawn(vec![crate::words::me().to_string_lossy().into_owned(), "messages".into(), chat])])
        }
        ("save", _) => {
            crate::machine::set_profile(st, Profile::Saver);
            st.warn.saving = st.machine.profile_want == Some(Profile::Saver);
        }
        ("big", _) => in_terminal("dust -d 3 ~ 2>/dev/null; echo; df -h /; read -r _"),
        ("again", Some(u)) => {
            // (The system's own ask for a finger or the password.)
            let mut cmd = vec!["systemctl"];
            cmd.extend(u.user.then_some("--user"));
            cmd.extend(["restart", &u.name]);
            // (If it fails again that is news again; and some take a while to.)
            st.warn.down.iter_mut().for_each(|d| {
                d.remove(&u.name);
            });
            let name = called(&u.name);
            let says = Out::Say(format!("Restarting {}", name.strip_prefix("The ").map_or_else(|| name.clone(), |n| format!("the {n}"))));
            let cmd: Vec<String> = cmd.into_iter().map(String::from).collect();
            std::thread::spawn(move || {
                let run = |verb: &str| {
                    let mut c = std::process::Command::new(&cmd[0]);
                    c.args(cmd[1..].iter().map(|w| if w == "restart" { verb } else { w }));
                    c.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).status().is_ok_and(|s| s.success())
                };
                let done = run("restart");
                std::thread::sleep(std::time::Duration::from_secs(1));
                crate::machine::recheck();
                if done && run("is-active") {
                    crate::ipc::send(&["say".into(), format!("{name} is running again")]);
                }
                std::thread::sleep(std::time::Duration::from_secs(10));
                crate::machine::recheck();
            });
            return Some(vec![says]);
        }
        ("log", Some(u)) => in_terminal(&format!("journalctl {}-b -e -n 200 -u '{}'", if u.user { "--user " } else { "" }, u.name.replace('\'', ""))),
        ("log", None) => in_terminal("journalctl -b -e -n 200 -u disk-health.service -u 'btrfs-scrub@*'"),
        _ => {}
    }
    None
}

/// Once the shell is up: what nothing tells it of.
pub fn start(app: &mut App) {
    use smithay_client_toolkit::reexports::calloop::timer::{TimeoutAction, Timer};
    let every = std::time::Duration::from_secs(600);
    let _ = app.lp.insert_source(Timer::from_duration(std::time::Duration::from_secs(20)), move |_, _, app: &mut App| {
        let was = app.st.warn.disk;
        disk(&mut app.st);
        if app.st.warn.disk != was {
            app.dirty_all();
        }
        TimeoutAction::ToDuration(every)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(st: &State) -> Vec<(String, bool)> {
        st.notifs.tracked.iter().map(|n| (n.summary.clone(), n.critical)).collect()
    }

    #[test]
    fn a_network_that_leads_nowhere_is_said_until_it_does() {
        let mut st = State::default();
        net(&mut st);
        assert!(said(&st).is_empty());
        (st.net.using, st.net.online) = (Some("Airport".into()), Online::Portal);
        net(&mut st);
        net(&mut st);
        assert_eq!(said(&st), [("Airport needs you to sign in".to_string(), false)]);
        let out = action(&mut st, BASE + Of::Wifi as u32, "signin").unwrap();
        assert!(matches!(&out[..], [Out::Net(crate::net::Ask::SignIn), Out::Web(_)]));
        st.net.online = Online::Yes;
        net(&mut st);
        assert!(said(&st).is_empty());
    }

    #[test]
    fn a_number_to_compare_waits_for_an_answer() {
        let mut st = State::default();
        st.bt.pairing = Some(crate::bt::Pairing { n: 0, name: "Keyboard".into(), code: "012345".into(), shows: false });
        pairing(&mut st);
        assert_eq!(said(&st), [("Pair with Keyboard?".to_string(), true)]);
        assert!(matches!(action(&mut st, BASE + Of::Pairing as u32, "no").as_deref(), Some([Out::Bt(crate::bt::Ask::Answer(false))])));
        st.bt.pairing = None;
        pairing(&mut st);
        assert!(said(&st).is_empty());
    }

    #[test]
    fn headphones_running_low_are_told_once_a_step() {
        let mut st = State::default();
        let mut at = |battery: f32, phone: bool, connected: bool| {
            st.bt.devices = vec![crate::bt::Device { path: "/a".into(), name: "Buds".into(), connected, battery, phone, ..Default::default() }];
            gear(&mut st);
            said(&st).into_iter().map(|s| s.0).collect::<Vec<_>>()
        };
        assert!(at(-1.0, false, true).is_empty() && at(0.4, false, true).is_empty() && at(0.1, true, true).is_empty());
        assert_eq!(at(0.1, false, true), ["Buds at 10%"]);
        assert_eq!(at(0.1, false, false), ["Buds at 10%"]);
        assert_eq!(at(0.08, false, true), ["Buds at 10%"], "coming back is no news");
        assert_eq!(at(0.05, false, true), ["Buds at 5%"]);
        assert!(at(0.8, false, true).is_empty());
        assert_eq!(at(0.15, false, true), ["Buds at 15%"]);
        let mut st = State::default();
        let two = |a| ["Mouse", "Keyboard"].map(|n| crate::bt::Device { path: n.into(), name: n.into(), connected: true, battery: if n == "Mouse" { a } else { 0.1 }, ..Default::default() }).to_vec();
        st.bt.devices = two(0.1);
        gear(&mut st);
        assert_eq!(said(&st).len(), 2, "each its own");
        st.bt.devices = two(1.0);
        gear(&mut st);
        assert_eq!(said(&st), [("Keyboard at 10%".to_string(), false)]);
    }

    #[test]
    fn what_bluetooth_would_not_do_is_told() {
        let (t, dev) = (Instant::now(), |failed| crate::bt::Device { name: "Buds".into(), failed, ..Default::default() });
        let bt = |devices, stuck| crate::bt::Bt { devices, stuck, ..Default::default() };
        assert_eq!(apart_says(&bt(vec![dev(None)], None)), None);
        assert_eq!(apart_says(&bt(vec![dev(None), dev(Some((t, "Not in range")))], None)), Some((t, "Not in range  ·  Buds".into())));
        assert_eq!(apart_says(&bt(vec![], Some(t))).unwrap().1, "Bluetooth didn’t come on");
    }

    #[test]
    fn a_message_that_did_not_go_is_told_once() {
        let mut st = State::default();
        let lost = |n, text: &str| crate::imsg::Lost { n, chat: "chat".into(), name: "Ada".into(), text: text.into(), picture: None, why: "no".into() };
        st.imsg.lost.push(lost(1, "hello"));
        unsent(&mut st, Some("chat"));
        unsent(&mut st, None);
        assert!(said(&st).is_empty(), "seen where it was written");
        st.imsg.lost.push(lost(2, ""));
        st.imsg.lost.push(crate::imsg::Lost { why: "The Mac stopped answering: this may have gone out".into(), chat: "other".into(), ..lost(3, "x") });
        unsent(&mut st, Some("elsewhere"));
        let mut all: Vec<_> = said(&st).into_iter().map(|s| s.0).collect();
        all.sort();
        assert_eq!(all, ["May not have gone to Ada", "Not sent to Ada"]);
        assert!(matches!(action(&mut st, BASE + Of::Unsent as u32 + 2, "default").as_deref(), Some([Out::Spawn(c)]) if c[1..] == ["messages", "chat"]));
    }

    #[test]
    fn a_link_that_is_lost_is_told_unless_it_was_let_go() {
        let says = |a, b, own| link_says(a, b, own);
        let r = |ask| crate::join::Refused { ssid: "Inn".into(), at: Instant::now(), ask };
        assert_eq!((refused_says(&r(true)).as_str(), refused_says(&r(false)).as_str()), ("Wrong password  ·  Inn", "Didn’t connect  ·  Inn"));
        assert_eq!(says(Some("Inn"), None, false).as_deref(), Some("Wi-Fi dropped  ·  Inn"));
        assert_eq!((says(Some("Inn"), None, true), says(Some("Inn"), Some("Inn"), false), says(None, None, false)), (None, None, None));
        assert_eq!(says(None, Some("Inn"), true).as_deref(), Some("Connected  ·  Inn"));
        assert_eq!((says(Some("Inn"), Some(CABLE), false).as_deref(), says(Some(CABLE), None, false).as_deref()), (Some("Connected  ·  the cable"), Some("The cable is out")));
    }

    #[test]
    fn the_charger_is_told_as_it_is() {
        assert_eq!(on_power(true, true, 0.63), "Charging  ·  63%");
        // (UPower says "full" as it says "charging"; or it holds at a limit.)
        assert_eq!((on_power(true, true, 1.0), on_power(true, false, 0.8)), ("Plugged in  ·  100%".into(), "Plugged in  ·  80%".into()));
        assert_eq!(on_power(false, false, 0.63), "On battery  ·  63%");
    }

    #[test]
    fn a_low_battery_is_said_once_at_each_step() {
        let mut st = State::default();
        (st.bar.battery, st.bar.plugged, st.bar.charging) = (0.5, false, false);
        battery(&mut st);
        assert!(said(&st).is_empty());
        for (level, n) in [(0.21, 0), (0.20, 1), (0.19, 1), (0.11, 1), (0.10, 1), (0.05, 1)] {
            st.bar.battery = level;
            st.machine.battery_time = 25.0 * 60.0;
            battery(&mut st);
            assert_eq!(st.notifs.tracked.len(), n, "{level}");
        }
        assert_eq!(said(&st), [("Battery at 5%".to_string(), true)]);
        assert_eq!(st.notifs.tracked[0].body, "About 25 min left");
        // Dismissed, it is not said again for the same step.
        let id = st.notifs.tracked[0].id;
        st.notifs.close(id, 2);
        st.bar.battery = 0.04;
        battery(&mut st);
        assert!(said(&st).is_empty());
        // On the charger all of that is over.
        st.bar.plugged = true;
        battery(&mut st);
        (st.bar.plugged, st.bar.battery) = (false, 0.09);
        battery(&mut st);
        assert_eq!(said(&st), [("Battery at 9%".to_string(), true)]);
        st.bar.plugged = true;
        battery(&mut st);
        assert!(said(&st).is_empty());
    }

    #[test]
    fn a_disk_is_full_by_what_is_left() {
        const G: u64 = 1 << 30;
        assert_eq!(full((331 * G, 451 * G), 0), 0);
        assert_eq!(full((19 * G, 451 * G), 0), 1);
        // A small one by its part.
        assert_eq!((full((6 * G, 60 * G), 0), full((4 * G, 60 * G), 0)), (0, 1));
        assert_eq!(full((3 * G, 451 * G), 1), 2);
        // At the edge it stays what it was.
        assert_eq!((full((22 * G, 451 * G), 1), full((22 * G, 451 * G), 0), full((26 * G, 451 * G), 1)), (1, 0, 0));
        assert!(space("/").is_some_and(|s| s.0 <= s.1 && s.1 > 0));
    }

    #[test]
    fn what_stopped_is_said_until_it_runs() {
        let unit = |name: &str, active: &str| Unit { name: name.into(), active: active.into(), sub: active.into(), user: true };
        let mut st = State::default();
        st.machine.units = vec![unit("tetherd.service", "active"), unit("run-u12.service", "failed"), unit("fwupd-refresh.service", "failed")];
        units(&mut st);
        assert!(said(&st).is_empty());
        st.machine.units[0].active = "failed".into();
        units(&mut st);
        units(&mut st);
        assert_eq!(said(&st), [("The phone link stopped working".to_string(), false)]);
        assert!(ours(st.notifs.tracked[0].id) && !crate::timer::ours(st.notifs.tracked[0].id));
        st.machine.units[0].active = "active".into();
        units(&mut st);
        assert!(said(&st).is_empty());
        // Five at once are not five notifications.
        st.machine.units = (0..5).map(|i| unit(&format!("a{i}.service"), "failed")).collect();
        units(&mut st);
        assert!(st.notifs.tracked.len() == 3 && st.notifs.tracked[0].body == "And 2 more");
        // And the disk's own check is about the disk.
        st.machine.units = vec![unit("disk-health.service", "failed")];
        units(&mut st);
        assert_eq!(said(&st), [("The disk may be failing".to_string(), true)]);
    }
}
