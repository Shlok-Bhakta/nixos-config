// Wi-Fi, wired and VPN state straight from NetworkManager's D-Bus API (Net.qml
// read it through nmcli). Its own thread and system bus connection. Any signal
// from NetworkManager means "read again"; the full list (access points, saved
// connections) is read only while the Wi-Fi dropdown is open, as are the
// traffic counters in /proc/net/dev.
use crate::dbus::{get, get_all, prop, Props};
use crate::join::{Heard, Joins, Manager, Refused, Secret};
use futures_lite::future::{or, pending};
use futures_lite::StreamExt;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use zbus::zvariant::{OwnedObjectPath, Value};
use zbus::{Connection, MatchRule, MessageStream};

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Network {
    pub ssid: String,
    /// 0-100
    pub signal: i32,
    pub secure: bool,
    /// Needs more than a password (802.1X): left to nmtui, as Net.qml did.
    pub enterprise: bool,
    pub active: bool,
    pub known: bool,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Vpn {
    pub name: String,
    /// "vpn" or "wireguard"
    pub kind: String,
    pub active: bool,
}

/// What the bar and the Wi-Fi dropdown show.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Net {
    pub wifi_on: bool,
    /// One row per SSID, active first then strongest.
    pub networks: Vec<Network>,
    pub vpns: Vec<Vpn>,
    pub wired: bool,
    /// Strength of the access point in use, for the bar.
    pub signal: Option<i32>,
    pub vpn_on: bool,
    /// Bytes per second across real interfaces (only while watched).
    pub down: f64,
    pub up: f64,
    /// The network being joined, and the last one that would not be.
    pub joining: Option<String>,
    pub refused: Option<Refused>,
}

/// So many networks and no more: the rest are too weak to be of use.
const MOST: usize = 24;

#[derive(Clone, Debug)]
pub enum Ask {
    /// The Wi-Fi dropdown opened (rescan, read everything, count traffic) or closed.
    Watch(bool),
    ToggleWifi,
    /// Join a network by SSID; a new secured one brings its password, and so
    /// does one whose saved password no longer does.
    Connect(String, Option<Secret>),
    ToggleVpn(String),
}

const NM: &str = "org.freedesktop.NetworkManager";
const NM_PATH: &str = "/org/freedesktop/NetworkManager";
const ACTIVE: &str = "org.freedesktop.NetworkManager.Connection.Active";
const WIRELESS: &str = "org.freedesktop.NetworkManager.Device.Wireless";

// NM_802_11_AP_SEC_* and NM_802_11_AP_FLAGS_PRIVACY.
const KEY_MGMT_802_1X: u32 = 0x200;
const KEY_MGMT_SAE: u32 = 0x400;
const KEY_MGMT_PSK: u32 = 0x100;

/// Where to send what for a network, from the last read.
#[derive(Clone)]
struct Ap {
    path: OwnedObjectPath,
    device: OwnedObjectPath,
    flags: u32,
}

impl Ap {
    fn mgmt(&self) -> &'static str {
        if self.flags & KEY_MGMT_SAE != 0 && self.flags & KEY_MGMT_PSK == 0 { "sae" } else { "wpa-psk" }
    }
}

/// NetworkManager, for one access point.
struct Nm<'a> {
    c: &'a Connection,
    ap: Option<Ap>,
}

const SETTINGS: &str = "org.freedesktop.NetworkManager.Settings.Connection";

impl Manager for Nm<'_> {
    async fn add(&mut self, password: Option<&Secret>) -> Option<(OwnedObjectPath, OwnedObjectPath)> {
        let ap = self.ap.as_ref()?;
        // It fills in the rest from the access point.
        let mut settings: HashMap<&str, HashMap<&str, Value>> = HashMap::new();
        if let Some(Secret(psk)) = password {
            settings.insert("802-11-wireless-security", HashMap::from([("key-mgmt", Value::from(ap.mgmt())), ("psk", Value::from(psk.as_str()))]));
        }
        call(self.c, NM_PATH, NM, "AddAndActivateConnection", &(settings, &ap.device, &ap.path)).await?.body().deserialize().ok()
    }

    async fn start(&mut self, profile: &OwnedObjectPath) -> Option<OwnedObjectPath> {
        let ap = self.ap.as_ref()?;
        call(self.c, NM_PATH, NM, "ActivateConnection", &(profile, &ap.device, &ap.path)).await?.body().deserialize().ok()
    }

    async fn set_password(&mut self, profile: &OwnedObjectPath, Secret(psk): &Secret) -> bool {
        let (Some(ap), Some(m)) = (&self.ap, call(self.c, profile.as_str(), SETTINGS, "GetSettings", &()).await) else { return false };
        let body = m.body();
        let Ok(mut s) = body.deserialize::<HashMap<String, HashMap<String, Value>>>() else { return false };
        let sec = s.entry("802-11-wireless-security".into()).or_default();
        sec.entry("key-mgmt".into()).or_insert(Value::from(ap.mgmt()));
        sec.insert("psk".into(), Value::from(psk.as_str()));
        // Kept with the profile, whoever kept the last one.
        sec.insert("psk-flags".into(), Value::from(0u32));
        call(self.c, profile.as_str(), SETTINGS, "Update", &(s,)).await.is_some()
    }

    async fn delete(&mut self, profile: &OwnedObjectPath) {
        call(self.c, profile.as_str(), SETTINGS, "Delete", &()).await;
    }

    async fn state(&mut self, running: &OwnedObjectPath) -> Option<u32> {
        get(self.c, NM, running.as_str(), ACTIVE, "State").await
    }
}

#[derive(Default)]
struct Svc {
    net: Net,
    watched: bool,
    aps: HashMap<String, Ap>,
    /// Saved Wi-Fi connections by SSID.
    saved: HashMap<String, OwnedObjectPath>,
    /// VPN name -> (saved connection, active connection if up).
    vpns: HashMap<String, (OwnedObjectPath, Option<OwnedObjectPath>)>,
    wifi_devices: Vec<OwnedObjectPath>,
    last: Option<(Instant, u64, u64)>,
    joins: Joins,
    /// One coming up by itself, or at someone else's word.
    coming: Option<String>,
}

async fn call<B: zbus::export::serde::ser::Serialize + zbus::zvariant::DynamicType>(c: &Connection, path: &str, iface: &str, method: &str, body: &B) -> Option<zbus::Message> {
    c.call_method(Some(NM), path, Some(iface), method, body).await.ok()
}

fn ssid_of(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

impl Svc {
    /// The summary the bar needs, plus the full list when watched.
    async fn read(&mut self, c: &Connection) {
        let n = &mut self.net;
        n.wifi_on = get::<bool>(c, NM, NM_PATH, NM, "WirelessEnabled").await.unwrap_or(false);
        let active: Vec<OwnedObjectPath> = get(c, NM, NM_PATH, NM, "ActiveConnections").await.unwrap_or_default();
        let (mut signal, mut wired, mut vpn_on) = (None, false, false);
        let mut coming = None;
        // Saved connection path -> active connection path, for VPN rows.
        let mut up: HashMap<OwnedObjectPath, OwnedObjectPath> = HashMap::new();
        for a in active {
            let p = get_all(c, NM, a.as_str(), ACTIVE).await;
            if let Some(conn) = prop::<OwnedObjectPath>(&p, "Connection") {
                up.insert(conn, a.clone());
            }
            match prop::<String>(&p, "Type").as_deref() {
                Some("802-3-ethernet") => wired = true,
                Some("vpn" | "wireguard") => vpn_on = true,
                Some("802-11-wireless") => {
                    if let Some(ap) = prop::<OwnedObjectPath>(&p, "SpecificObject") {
                        // On its way up (activating), whoever asked for it.
                        if prop::<u32>(&p, "State") == Some(1) {
                            let ssid: Option<Vec<u8>> = get(c, NM, ap.as_str(), "org.freedesktop.NetworkManager.AccessPoint", "Ssid").await;
                            coming = ssid.map(|s| ssid_of(&s)).filter(|s| !s.is_empty());
                        }
                        let s: Option<u8> = get(c, NM, ap.as_str(), "org.freedesktop.NetworkManager.AccessPoint", "Strength").await;
                        signal = Some(s.unwrap_or(0) as i32);
                    }
                }
                _ => {}
            }
        }
        n.signal = signal;
        self.coming = coming;
        n.wired = wired;
        if self.watched {
            self.read_saved(c, &up).await;
            self.read_aps(c).await;
        } else {
            // Keep the rows from the last full read current.
            for (name, (conn, act)) in self.vpns.iter_mut() {
                *act = up.get(conn).cloned();
                if let Some(v) = self.net.vpns.iter_mut().find(|v| &v.name == name) {
                    v.active = act.is_some();
                }
            }
        }
        self.net.vpn_on = vpn_on;
    }

    async fn read_saved(&mut self, c: &Connection, up: &HashMap<OwnedObjectPath, OwnedObjectPath>) {
        let list: Vec<OwnedObjectPath> = match call(c, "/org/freedesktop/NetworkManager/Settings", "org.freedesktop.NetworkManager.Settings", "ListConnections", &()).await {
            Some(m) => m.body().deserialize().unwrap_or_default(),
            None => return,
        };
        self.saved.clear();
        self.vpns.clear();
        let mut vpns = vec![];
        for path in list {
            let Some(m) = call(c, path.as_str(), SETTINGS, "GetSettings", &()).await else { continue };
            let Ok(s) = m.body().deserialize::<HashMap<String, Props>>() else { continue };
            let Some(conn) = s.get("connection") else { continue };
            let id = prop::<String>(conn, "id").unwrap_or_default();
            match prop::<String>(conn, "type").as_deref() {
                Some(kind @ ("vpn" | "wireguard")) => {
                    let act = up.get(&path).cloned();
                    vpns.push(Vpn { name: id.clone(), kind: kind.into(), active: act.is_some() });
                    self.vpns.insert(id, (path, act));
                }
                Some("802-11-wireless") => {
                    let ssid = s.get("802-11-wireless").and_then(|w| prop::<Vec<u8>>(w, "ssid")).map(|b| ssid_of(&b)).unwrap_or(id);
                    if !self.joins.trying(&path) {
                        self.saved.insert(ssid, path);
                    }
                }
                _ => {}
            }
        }
        self.net.vpns = vpns;
    }

    async fn read_aps(&mut self, c: &Connection) {
        let devices: Vec<OwnedObjectPath> = get(c, NM, NM_PATH, NM, "Devices").await.unwrap_or_default();
        self.wifi_devices.clear();
        self.aps.clear();
        let mut nets: HashMap<String, Network> = HashMap::new();
        for d in devices {
            if get::<u32>(c, NM, d.as_str(), "org.freedesktop.NetworkManager.Device", "DeviceType").await != Some(2) {
                continue;
            }
            self.wifi_devices.push(d.clone());
            let using: Option<OwnedObjectPath> = get(c, NM, d.as_str(), WIRELESS, "ActiveAccessPoint").await;
            let aps: Vec<OwnedObjectPath> = get(c, NM, d.as_str(), WIRELESS, "AccessPoints").await.unwrap_or_default();
            for ap in aps {
                let p = get_all(c, NM, ap.as_str(), "org.freedesktop.NetworkManager.AccessPoint").await;
                let ssid = ssid_of(&prop::<Vec<u8>>(&p, "Ssid").unwrap_or_default());
                if ssid.is_empty() {
                    continue;
                }
                let privacy = prop::<u32>(&p, "Flags").unwrap_or(0) & 1 != 0;
                let flags = prop::<u32>(&p, "WpaFlags").unwrap_or(0) | prop::<u32>(&p, "RsnFlags").unwrap_or(0);
                let net = Network {
                    ssid: ssid.clone(),
                    signal: prop::<u8>(&p, "Strength").unwrap_or(0) as i32,
                    secure: privacy || flags != 0,
                    enterprise: flags & KEY_MGMT_802_1X != 0 && flags & (KEY_MGMT_PSK | KEY_MGMT_SAE) == 0,
                    active: using.as_ref() == Some(&ap) && self.joins.joining() != Some(&ssid),
                    known: self.saved.contains_key(&ssid),
                };
                // One row per SSID: the active access point, else the strongest.
                let better = match nets.get(&ssid) {
                    None => true,
                    Some(old) => net.active || (!old.active && net.signal > old.signal),
                };
                if better {
                    self.aps.insert(ssid.clone(), Ap { path: ap.clone(), device: d.clone(), flags });
                    nets.insert(ssid, net);
                }
            }
        }
        let mut list: Vec<Network> = nets.into_values().collect();
        list.sort_by(|a, b| b.active.cmp(&a.active).then(b.signal.cmp(&a.signal)));
        list.truncate(MOST);
        self.net.networks = list;
    }

    /// What is being joined, for the page.
    fn told(&mut self) {
        self.net.joining = self.joins.joining().map(String::from).or(self.coming.clone());
        self.net.refused = self.joins.refused().cloned();
        if let Some(n) = self.net.networks.iter_mut().find(|n| Some(&n.ssid) == self.net.joining.as_ref()) {
            n.active = false;
        }
    }

    async fn rescan(&self, c: &Connection) {
        let none: HashMap<&str, Value> = HashMap::new();
        for d in &self.wifi_devices {
            let _ = call(c, d.as_str(), WIRELESS, "RequestScan", &(none.clone(),)).await;
        }
    }

    /// Bytes in and out over real interfaces; rates against the last read.
    fn traffic(&mut self) {
        let Ok(text) = std::fs::read_to_string("/proc/net/dev") else { return };
        let (mut rx, mut tx) = (0u64, 0u64);
        for line in text.lines().skip(2) {
            let f: Vec<&str> = line.split(|c: char| c == ':' || c.is_whitespace()).filter(|s| !s.is_empty()).collect();
            if f.len() < 10 || ["lo", "tailscale", "docker", "podman", "veth", "br-", "virbr"].iter().any(|p| f[0].starts_with(p)) {
                continue;
            }
            rx += f[1].parse::<u64>().unwrap_or(0);
            tx += f[9].parse::<u64>().unwrap_or(0);
        }
        let now = Instant::now();
        if let Some((t, lrx, ltx)) = self.last {
            let dt = now.duration_since(t).as_secs_f64();
            if dt > 0.0 {
                self.net.down = rx.saturating_sub(lrx) as f64 / dt;
                self.net.up = tx.saturating_sub(ltx) as f64 / dt;
            }
        }
        self.last = Some((now, rx, tx));
    }

    async fn ask(&mut self, c: &Connection, ask: Ask) {
        match ask {
            Ask::Watch(on) => {
                self.watched = on;
                if on {
                    self.last = None;
                    self.net.down = 0.0;
                    self.net.up = 0.0;
                    self.traffic();
                    self.read(c).await;
                    self.rescan(c).await;
                }
            }
            Ask::ToggleWifi => {
                let to = !self.net.wifi_on;
                let _ = call(c, NM_PATH, "org.freedesktop.DBus.Properties", "Set", &(NM, "WirelessEnabled", Value::from(to))).await;
                // Read back at once: the switch moves now, and a refusal
                // (no permission) sends no signal.
                self.read(c).await;
            }
            Ask::Connect(ssid, password) => {
                let Some(ap) = self.aps.get(&ssid).cloned() else { return };
                let secure = self.net.networks.iter().any(|n| n.ssid == ssid && n.secure);
                let device = ap.device.clone();
                self.joins.join(&mut Nm { c, ap: Some(ap) }, &ssid, secure, &device, self.saved.get(&ssid), password.as_ref(), Instant::now()).await;
                self.told();
            }
            Ask::ToggleVpn(name) => {
                let Some((conn, act)) = self.vpns.get(&name).cloned() else { return };
                match act {
                    Some(a) => {
                        let _ = call(c, NM_PATH, NM, "DeactivateConnection", &(a,)).await;
                    }
                    None => {
                        let root = OwnedObjectPath::try_from("/").unwrap();
                        let _ = call(c, NM_PATH, NM, "ActivateConnection", &(conn, &root, &root)).await;
                    }
                }
            }
        }
    }
}

enum Ev {
    /// A signal; true when it only moves strength or bitrate.
    Signal(bool, Option<Heard>),
    Ask(Ask),
    Tick,
    Stale,
    Gone,
}

/// Strength and bitrate wander every few seconds; nothing else on the bar
/// cares, so while the dropdown is closed they don't need a full read.
fn minor(m: &zbus::Result<zbus::Message>) -> bool {
    let Ok(m) = m else { return false };
    if m.header().member().map(|x| x.as_str()) != Some("PropertiesChanged") {
        return false;
    }
    let Ok((_, changed, gone)) = m.body().deserialize::<(String, HashMap<String, zbus::zvariant::OwnedValue>, Vec<String>)>() else { return false };
    gone.is_empty() && changed.keys().all(|k| matches!(k.as_str(), "Strength" | "Bitrate" | "LastSeen"))
}

/// A device's state, or that of what runs on it.
fn heard(m: &zbus::Result<zbus::Message>) -> Option<Heard> {
    let m = m.as_ref().ok()?;
    let h = m.header();
    if h.member()?.as_str() != "StateChanged" {
        return None;
    }
    let path = h.path()?.to_string();
    match h.interface()?.as_str() {
        "org.freedesktop.NetworkManager.Device" => m.body().deserialize::<(u32, u32, u32)>().ok().map(|(state, _, reason)| Heard::Device { path, state, reason }),
        ACTIVE => m.body().deserialize::<(u32, u32)>().ok().map(|(_, reason)| Heard::Running { path, reason }),
        _ => None,
    }
}

/// Starts the network thread. Every change goes to `send`.
pub fn start(send: impl Fn(Net) + Send + 'static) -> async_channel::Sender<Ask> {
    let (tx, rx) = async_channel::unbounded::<Ask>();
    std::thread::spawn(move || {
        futures_lite::future::block_on(async {
            let Some(c) = crate::bus::system() else { return };
            // NetworkManager's own objects only (see bus.rs: the connection is shared).
            let rule = MatchRule::builder().msg_type(zbus::message::Type::Signal).sender(NM).unwrap().path_namespace("/org/freedesktop/NetworkManager").unwrap().build();
            let Ok(mut signals) = MessageStream::for_match_rule(rule, &c, Some(256)).await else { return };
            let mut svc = Svc::default();
            svc.read(&c).await;
            svc.told();
            send(svc.net.clone());
            let mut tick: Option<Instant> = None;
            // A read owed to strength changes, done at most every 30 s.
            let mut stale: Option<Instant> = None;
            loop {
                let ev = or(
                    or(async { signals.next().await.map_or(Ev::Gone, |m| Ev::Signal(minor(&m), heard(&m))) }, async { rx.recv().await.map_or(Ev::Gone, Ev::Ask) }),
                    or(
                        async {
                            match tick {
                                Some(at) => {
                                    async_io::Timer::at(at).await;
                                    Ev::Tick
                                }
                                None => pending().await,
                            }
                        },
                        async {
                            // (Or it is time to give up on a network.)
                            match stale.into_iter().chain(svc.joins.until()).min() {
                                Some(at) => {
                                    async_io::Timer::at(at).await;
                                    Ev::Stale
                                }
                                None => pending().await,
                            }
                        },
                    ),
                )
                .await;
                let before = svc.net.clone();
                match ev {
                    Ev::Gone => return,
                    Ev::Signal(true, _) if !svc.watched => {
                        stale.get_or_insert(Instant::now() + Duration::from_secs(30));
                    }
                    Ev::Signal(_, first) => {
                        // A reconnect is a burst of signals: read once it settles.
                        async_io::Timer::after(Duration::from_millis(250)).await;
                        first.iter().for_each(|h| svc.joins.heard(h));
                        while let Some(m) = futures_lite::future::poll_once(signals.next()).await.flatten() {
                            heard(&m).iter().for_each(|h| svc.joins.heard(h));
                        }
                        svc.read(&c).await;
                        stale = None;
                    }
                    Ev::Stale => {
                        svc.read(&c).await;
                        stale = None;
                    }
                    Ev::Ask(a) => svc.ask(&c, a).await,
                    Ev::Tick => svc.traffic(),
                }
                if svc.joins.look(&mut Nm { c: &c, ap: None }, Instant::now()).await {
                    svc.read(&c).await;
                }
                svc.told();
                // Counters every 2 s, only while the dropdown is open.
                if !svc.watched {
                    tick = None;
                } else if tick.map_or(true, |t| t <= Instant::now()) {
                    tick = Some(Instant::now() + Duration::from_secs(2));
                }
                if svc.net != before {
                    send(svc.net.clone());
                }
            }
        });
    });
    tx
}
