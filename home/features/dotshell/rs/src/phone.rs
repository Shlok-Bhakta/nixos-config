// Phone.qml: the iPhone, by way of Tether (github.com/zackb/tether). Its
// daemon keeps the Bluetooth and Wi-Fi links and speaks newline-delimited
// JSON on a local socket; this listens there, on a thread of its own, and
// reports a fresh summary after each message that changes it. Nothing shows
// until that socket answers; while it does not, knock every five seconds.
use crate::app::App;
use crate::state::State;
use crate::theme::*;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::sync::mpsc;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Call {
    pub path: String,
    pub name: String,
    pub number: String,
    pub ringing: bool,
    pub outgoing: bool,
    pub connected: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Alert {
    pub uid: Value,
    pub app: String,
    pub title: String,
    pub body: String,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Thread {
    pub thread: String,
    pub name: String,
    pub preview: String,
    pub unread: bool,
    /// False for group threads MAP can't reply to; `why` says so.
    pub repliable: bool,
    pub why: String,
    /// When the last message was, seconds since the epoch (0 if unknown).
    pub when: i64,
    /// Everyone in it but us.
    pub who: Vec<Who>,
    /// Other conversations with the same person, shown as one with this.
    pub also: Vec<String>,
    /// "iMessage", "SMS" or "RCS", if known.
    pub service: String,
}

/// Someone: how they are matched (imsg::key), and what they are called.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Who {
    pub key: String,
    pub name: String,
}

/// A picture or a file sent along with a message.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Sent {
    pub guid: String,
    pub mime: String,
    pub name: String,
    pub bytes: u64,
}

/// One message in the open conversation.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Message {
    pub handle: String,
    pub body: String,
    pub outgoing: bool,
    pub read: bool,
    /// Seconds since the epoch (0 if the phone didn't say).
    pub when: i64,
    /// Whose it is, if not ours.
    pub from: Who,
    pub sent: Vec<Sent>,
    /// Nothing was written: `body` says what was sent instead.
    pub wordless: bool,
    /// Ours, and it did not get there.
    pub failed: bool,
    /// What was put on it, and by whom (their key; empty: us).
    pub marks: Vec<(String, String)>,
}

/// The conversation open in the dropdown.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Convo {
    pub thread: String,
    /// Oldest first.
    pub messages: Vec<Message>,
    /// Being asked for; or it could not be had.
    pub loading: bool,
    pub missing: bool,
    /// A send on its way, or why the last one failed.
    pub sending: bool,
    pub error: String,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct File {
    pub filename: String,
    pub path: String,
}

/// A Tether peer: paired, or asking to be.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Peer {
    pub name: String,
    pub fingerprint: String,
}

/// An iPhone or iPad on the tailnet.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct TsPeer {
    pub label: String,
    pub ip: String,
    pub online: bool,
    /// Offline for over a month.
    pub stale: bool,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct BtDev {
    pub address: String,
    pub name: String,
    pub apple: bool,
}

/// How the phone is reached, and what it takes to reach it (tether-gtk's
/// devices page, kept to the essentials).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Reach {
    /// The Wi-Fi link's path: "tailscale", "lan", or "" when there is none.
    pub via: String,
    pub paired: Vec<Peer>,
    pub pending: Vec<Peer>,
    pub tailnet: Vec<TsPeer>,
    /// The tailnet device we dial (its DNS label), "" for none.
    pub chosen: String,
    /// The phone's sound and mic come to the laptop (Tether's phone audio route).
    pub audio_here: bool,
    /// The bonded phone's Bluetooth address.
    pub bt_addr: String,
    /// The bonded phone's name.
    pub bt_name: String,
    pub bt_bonded: bool,
    pub bt_devices: Vec<BtDev>,
    /// Bluetooth pairing as it goes, for display.
    pub bt_step: String,
    /// A code to compare before pairing, and the operation it belongs to.
    pub bt_code: Option<(String, String)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Phone {
    /// Switched off: no daemon, no Bluetooth to the phone, nothing polled.
    pub off: bool,
    /// The daemon is there; the phone is within reach of it.
    pub present: bool,
    pub near: bool,
    pub wifi: bool,
    /// 0..1, or -1 while the phone has not said.
    pub battery: f32,
    /// 0..5 bars, and who provides them.
    pub signal: i32,
    pub carrier: String,
    /// Something to switch on at the phone (messages or contacts not allowed).
    pub hint: String,
    /// What the daemon says about the link, written for display.
    pub reason: String,
    pub calls: Vec<Call>,
    /// Newest first.
    pub alerts: Vec<Alert>,
    pub threads: Vec<Thread>,
    pub files: Vec<File>,
    pub reach: Reach,
    pub convo: Option<Convo>,
}

impl Default for Phone {
    fn default() -> Self {
        Phone {
            off: false,
            present: false,
            near: false,
            wifi: false,
            battery: -1.0,
            signal: 0,
            carrier: String::new(),
            reason: String::new(),
            hint: String::new(),
            calls: vec![],
            alerts: vec![],
            threads: vec![],
            files: vec![],
            reach: Reach::default(),
            convo: None,
        }
    }
}

impl Phone {
    /// The call on show and acted on: one ringing in, ahead of one in progress.
    pub fn call(&self) -> Option<&Call> {
        self.calls.iter().find(|c| c.ringing).or(self.calls.first())
    }
    pub fn ringing(&self) -> bool {
        self.call().map_or(false, |c| c.ringing)
    }
    pub fn unread(&self) -> usize {
        self.threads.iter().filter(|t| t.unread).count()
    }
}

#[derive(Clone, Debug)]
pub enum Ask {
    Answer,
    HangUp,
    /// Where the call is heard: here (true) or on the phone.
    Hear(bool),
    /// Phone sound on the laptop or kept on the phone, from now on.
    PhoneAudio(bool),
    /// The whole phone link on or off.
    Power(bool),
    Dismiss(Value),
    ShareClipboard,
    /// Open a conversation (its messages come back), or close it with "".
    Open(String),
    /// Reply in the open conversation.
    Reply(String),
    /// The dropdown opened: look around now (tailnet, daemon, a dial).
    Refresh,
    Accept(String),
    Forget(String),
    /// Dial this tailnet device ("" for none); remembered.
    Choose(String),
    BtScan,
    BtPair(String),
    BtConfirm(bool),
}

enum Ev {
    Ask(Ask),
    /// A line from connection n, or its end.
    Line(u64, String),
    Closed(u64),
}

static TX: OnceLock<mpsc::Sender<Ev>> = OnceLock::new();

pub fn ask(a: Ask) {
    // With the Mac set up, conversations are iMessage's, phone or not.
    match a {
        Ask::Open(chat) if crate::imsg::on() => return crate::imsg::open(chat),
        Ask::Reply(body) if crate::imsg::on() => return crate::imsg::reply(body),
        _ => {}
    }
    if let Some(tx) = TX.get() {
        let _ = tx.send(Ev::Ask(a));
    }
}

fn path() -> String {
    let run = std::env::var("XDG_RUNTIME_DIR").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/run/user/1000".into());
    format!("{run}/tether/tetherd.sock")
}

/// The phone's own contacts as (address, name), from the copy Tether keeps
/// (so the phone need not be near). None if it does not say.
pub fn contacts() -> Option<Vec<(String, String)>> {
    let mut s = UnixStream::connect(path()).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(4))).ok()?;
    s.write_all(b"{\"command\":\"bt_list_contacts\",\"limit\":10000}\n").ok()?;
    let until = Instant::now() + Duration::from_secs(6);
    for line in BufReader::new(s).lines() {
        // (It tells everyone everything: ours is among what else goes on.)
        let Ok(m) = serde_json::from_str::<Value>(&line.ok()?) else { continue };
        if m["command"].as_str() == Some("bt_contacts") {
            return Some(addresses(&m));
        }
        if Instant::now() > until {
            break;
        }
    }
    None
}

fn addresses(m: &Value) -> Vec<(String, String)> {
    let mut out = vec![];
    for c in list(&m["contacts"]) {
        let name = text(&c["name"]).trim().to_string();
        for a in list(&c["addresses"]) {
            let a = text(&a);
            let addr = a.strip_prefix("tel:").or(a.strip_prefix("email:")).unwrap_or(&a);
            if !name.is_empty() && !addr.is_empty() {
                out.push((addr.to_string(), name.clone()));
            }
        }
    }
    out
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map_or(false, |f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        Value::Bool(false) => String::new(),
        other => other.to_string(),
    }
}

fn list(v: &Value) -> Vec<Value> {
    v.as_array().cloned().unwrap_or_default()
}

struct Link {
    out: UnixStream,
    phone: Phone,
    /// When to ask for the notifications again (a burst of changes settles first).
    relist: Option<Instant>,
    /// When to dial the chosen tailnet device next (only while there is no Wi-Fi link).
    dial: Option<Instant>,
}

/// Tailscale's addresses: 100.64.0.0/10 and its IPv6 range.
fn on_tailnet(addr: &str) -> bool {
    let a = addr.trim_start_matches('[');
    if a.starts_with("fd7a:115c:a1e0") {
        return true;
    }
    let mut it = a.split(['.', ':']).take(2).map(|p| p.parse::<u8>().unwrap_or(0));
    matches!((it.next(), it.next()), (Some(100), Some(b)) if (64..128).contains(&b))
}

/// The iPhones and iPads on the tailnet, from tailscaled's local API (its
/// socket answers ordinary users for status).
fn tailnet() -> Vec<TsPeer> {
    use std::io::Read;
    let sock = ["/var/run/tailscale/tailscaled.sock", "/run/tailscale/tailscaled.sock"].into_iter().find_map(|p| UnixStream::connect(p).ok());
    let Some(mut s) = sock else { return vec![] };
    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
    if s.write_all(b"GET /localapi/v0/status HTTP/1.0\r\nHost: local-tailscaled.sock\r\n\r\n").is_err() {
        return vec![];
    }
    let mut body = Vec::new();
    let _ = s.read_to_end(&mut body);
    let body = String::from_utf8_lossy(&body);
    let Some(json) = body.split_once("\r\n\r\n").map(|(_, b)| b) else { return vec![] };
    let Ok(v) = serde_json::from_str::<Value>(json) else { return vec![] };
    let mut out: Vec<TsPeer> = v["Peer"]
        .as_object()
        .map(|m| m.values().collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .filter(|p| matches!(p["OS"].as_str(), Some("iOS")))
        .map(|p| TsPeer {
            // iPhones call themselves "localhost"; the DNS name is the useful one.
            label: p["DNSName"].as_str().unwrap_or("").split('.').next().unwrap_or("").to_string(),
            ip: p["TailscaleIPs"][0].as_str().unwrap_or("").to_string(),
            online: p["Online"].as_bool().unwrap_or(false),
            stale: !p["Online"].as_bool().unwrap_or(false) && days_ago(p["LastSeen"].as_str().unwrap_or("")) > 30,
        })
        // Phones not seen in a month are old installs, not choices.
        .filter(|p| !p.label.is_empty() && !p.ip.is_empty() && !p.stale)
        .collect();
    out.sort_by(|a, b| b.online.cmp(&a.online).then(a.label.cmp(&b.label)));
    out
}

/// Present while the phone link is switched off; holds the phone's Bluetooth
/// address, blocked meanwhile. The tetherd unit won't start while it exists.
fn off_marker() -> Option<std::path::PathBuf> {
    crate::when::state_path("phone-off")
}

fn is_off() -> bool {
    off_marker().map_or(false, |f| f.exists())
}

/// iMessage from the Mac, when it's there, stands in for the phone's own
/// message list and conversation (which need the phone near and MAP allowed).
pub fn merge(st: &mut State) {
    if crate::imsg::on() && (st.imsg.up || !st.imsg.threads.is_empty()) {
        st.phone.threads = st.imsg.threads.clone();
        st.phone.convo = st.imsg.convo.clone();
        st.phone.hint.clear();
    }
    rings(st);
}

/// Switches the phone link off (stop the daemon, block the phone in BlueZ so
/// it can't keep the radio busy) or back on. Blocking BlueZ lives across
/// reboots, as does the marker.
fn power(on: bool, addr: &str) {
    let Some(f) = off_marker() else { return };
    let addr = if on { std::fs::read_to_string(&f).unwrap_or_default().trim().to_string() } else { addr.to_string() };
    if on {
        let _ = std::fs::remove_file(&f);
    } else {
        let _ = std::fs::create_dir_all(f.parent().unwrap());
        let _ = std::fs::write(&f, &addr);
    }
    let systemctl = |verb: &str| {
        let _ = std::process::Command::new("systemctl").args(["--user", verb, "tetherd.service"]).status();
    };
    if !on {
        systemctl("stop");
    }
    if !addr.is_empty() {
        if let Some(c) = crate::bus::system() {
            let path = format!("/org/bluez/hci0/dev_{}", addr.replace(':', "_"));
            let _ = futures_lite::future::block_on(c.call_method(
                Some("org.bluez"),
                path.as_str(),
                Some("org.freedesktop.DBus.Properties"),
                "Set",
                &("org.bluez.Device1", "Blocked", zbus::zvariant::Value::from(!on)),
            ));
        }
    }
    if on {
        systemctl("start");
    }
}

/// The WirePlumber drop-in that lets the iPhone use the laptop as its speaker
/// and headset. The system config leaves the sink and hands-free roles out, so
/// without this file the phone keeps its own speaker and microphone.
fn headset_dropin() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config")))?;
    Some(base.join("wireplumber/wireplumber.conf.d/zz-dotshell-phone-headset.conf"))
}

const HFP_AG: &str = "0000111f-0000-1000-8000-00805f9b34fb";

/// Lets the phone use the laptop as its headset, or stops it: writes or
/// removes the drop-in, restarts WirePlumber to apply it, and (on) asks the
/// phone for the hands-free link straight away.
fn set_headset(on: bool, addr: String) {
    let Some(f) = headset_dropin() else { return };
    let _ = if on {
        let _ = std::fs::create_dir_all(f.parent().unwrap());
        std::fs::write(
            &f,
            "# Written by dotshell (Phone > Link > Phone audio on laptop): the iPhone may\n\
             # use this laptop as its Bluetooth speaker and headset, calls and microphone included.\n\
             monitor.bluez.properties = {\n  bluez5.roles = [ a2dp_sink a2dp_source hsp_hs hsp_ag hfp_hf hfp_ag ]\n}\n",
        )
    } else {
        std::fs::remove_file(&f)
    };
    let say = |what: &str| {
        crate::ipc::send(&["say".into(), what.into()]);
    };
    std::thread::spawn(move || {
        if !std::process::Command::new("systemctl").args(["--user", "try-restart", "wireplumber"]).status().is_ok_and(|s| s.success()) {
            return say("The sound could not be moved");
        }
        if !on || addr.is_empty() {
            return;
        }
        // WirePlumber needs a moment to register the hands-free profile again.
        std::thread::sleep(Duration::from_secs(3));
        let Some(c) = crate::bus::system() else { return };
        let path = format!("/org/bluez/hci0/dev_{}", addr.replace(':', "_"));
        if futures_lite::future::block_on(c.call_method(Some("org.bluez"), path.as_str(), Some("org.bluez.Device1"), "ConnectProfile", &(HFP_AG,))).is_err() {
            say("The phone’s sound didn’t connect");
        }
    });
}

/// The phone's charge to the percent from BlueZ (org.bluez.Battery1), if it has one.
fn exact_battery(addr: &str) -> Option<f32> {
    if addr.is_empty() {
        return None;
    }
    let c = crate::bus::system()?;
    let path = format!("/org/bluez/hci0/dev_{}", addr.replace(':', "_"));
    let pct: u8 = futures_lite::future::block_on(crate::dbus::get(&c, "org.bluez", &path, "org.bluez.Battery1", "Percentage"))?;
    Some(pct as f32 / 100.0)
}

/// A Bluetooth name worth showing: not empty and not the address spelled out.
fn named(n: &str) -> bool {
    let hex = n.chars().filter(|c| c.is_ascii_hexdigit()).count();
    !n.is_empty() && !(n.len() == 17 && hex == 12)
}

/// Days since an RFC 3339 time ("2024-12-01T..."); 0 if it can't be read.
fn days_ago(t: &str) -> i64 {
    let num = |r: std::ops::Range<usize>| t.get(r).and_then(|s| s.parse::<i64>().ok());
    let (Some(y), Some(m), Some(d)) = (num(0..4), num(5..7), num(8..10)) else { return 0 };
    // Days from the civil date (Howard Hinnant's algorithm).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let then = era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64 / 86400);
    now - then
}

fn load_chosen() -> String {
    crate::when::state_path("phone.json")
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v["tailscale"].as_str().map(String::from))
        .unwrap_or_default()
}

fn save_chosen(label: &str) {
    if let Some(p) = crate::when::state_path("phone.json") {
        let _ = std::fs::write(p, json!({ "tailscale": label }).to_string());
    }
}

impl Link {
    fn send(&mut self, m: Value) {
        let _ = self.out.write_all(format!("{m}\n").as_bytes());
        let _ = self.out.flush();
    }

    fn call_action(&mut self, action: &str) {
        if let Some(path) = self.phone.call().map(|c| c.path.clone()) {
            self.send(json!({ "command": "bt_call_action", "action": action, "path": path }));
        }
    }

    fn act(&mut self, a: Ask) {
        match a {
            // Off is handled by the thread; on is what's already the case.
            Ask::Power(_) => {}
            Ask::Answer => self.call_action("answer"),
            Ask::Open(thread) => {
                if thread.is_empty() {
                    self.phone.convo = None;
                } else {
                    self.phone.convo = Some(Convo { thread: thread.clone(), ..Default::default() });
                    self.send(json!({ "command": "bt_list_messages", "thread": thread }));
                }
            }
            Ask::Reply(body) => {
                if let Some(c) = self.phone.convo.as_mut() {
                    c.sending = true;
                    c.error.clear();
                    let thread = c.thread.clone();
                    self.send(json!({ "command": "bt_send_message", "thread": thread, "body": body, "operation_id": "dotshell" }));
                }
            }
            Ask::HangUp => self.call_action("hangup"),
            Ask::Hear(here) => self.call_action(if here { "audio_here" } else { "audio_phone" }),
            Ask::PhoneAudio(here) => {
                self.phone.reach.audio_here = here;
                // Music follows Tether's route; calls and the mic follow the
                // headset role, which only exists while the drop-in does.
                self.send(json!({ "command": "bt_set_phone_audio", "route": if here { "here" } else { "phone" } }));
                set_headset(here, self.phone.reach.bt_addr.clone());
            }
            Ask::Dismiss(uid) => {
                self.send(json!({ "command": "bt_notification_action", "uid": uid, "action": "negative" }));
                self.phone.alerts.retain(|a| a.uid != uid);
            }
            Ask::ShareClipboard => self.send(json!({ "command": "clipboard_send" })),
            Ask::Refresh => {
                self.phone.reach.tailnet = tailnet();
                for c in ["state_snapshot", "bt_status", "bt_list_devices"] {
                    self.send(json!({ "command": c }));
                }
                self.dial_now();
            }
            Ask::Accept(fp) => self.send(json!({ "command": "accept_device", "fingerprint": fp })),
            Ask::Forget(fp) => self.send(json!({ "command": "forget_device", "fingerprint": fp })),
            Ask::Choose(label) => {
                save_chosen(&label);
                self.phone.reach.chosen = label;
                self.dial_now();
            }
            Ask::BtScan => {
                // A 20 s discovery; devices come in as bt_devices while it runs.
                self.phone.reach.bt_devices.clear();
                self.phone.reach.bt_step = "Open Settings › Bluetooth on the phone".into();
                self.send(json!({ "command": "bt_scan" }));
            }
            Ask::BtPair(addr) => {
                self.phone.reach.bt_step = "Pairing".into();
                self.send(json!({ "command": "bt_pair", "address": addr, "operation_id": "dotshell" }));
            }
            Ask::BtConfirm(yes) => {
                if let Some((_, op)) = self.phone.reach.bt_code.take() {
                    self.send(json!({ "command": "bt_pair_confirm", "operation_id": op, "accept": yes }));
                }
            }
        }
    }

    /// Asks the daemon to dial the chosen tailnet device, if it is online and
    /// there is no Wi-Fi link yet; again in 30 s while there is none. The
    /// phone only listens while the Tether app is open, so most knocks fail
    /// quietly until it is. The daemon's own mDNS covers the local network.
    fn dial_now(&mut self) {
        self.dial = None;
        let r = &mut self.phone.reach;
        if r.chosen.is_empty() || !r.via.is_empty() {
            return;
        }
        r.tailnet = tailnet();
        if let Some(p) = r.tailnet.iter().find(|p| p.label == r.chosen && p.online).cloned() {
            self.send(json!({ "command": "pair_request", "host": p.ip, "port": 5134, "device_name": p.label }));
        }
        self.dial = Some(Instant::now() + Duration::from_secs(30));
    }

    fn take(&mut self, m: &Value) {
        self.read(m);
        // The Wi-Fi link went: start knocking on the tailnet again.
        let r = &self.phone.reach;
        if r.via.is_empty() && !r.chosen.is_empty() && self.dial.is_none() {
            self.dial = Some(Instant::now() + Duration::from_secs(5));
        }
    }

    fn read(&mut self, m: &Value) {
        let p = &mut self.phone;
        match m["command"].as_str().unwrap_or("") {
            "state_snapshot" => {
                let clients = list(&m["connected_clients"]);
                p.wifi = clients.iter().any(|c| truthy(&c["paired"]));
                p.reach.via = clients
                    .iter()
                    .find(|c| truthy(&c["paired"]))
                    .map(|c| if on_tailnet(&text(&c["address"])) { "tailscale" } else { "lan" }.to_string())
                    .unwrap_or_default();
                let peer = |d: &Value| Peer {
                    name: [text(&d["device_name"]), text(&d["name"]), text(&d["address"])].into_iter().find(|s| !s.is_empty()).unwrap_or_default(),
                    fingerprint: text(&d["fingerprint"]),
                };
                p.reach.paired = list(&m["paired_devices"]).iter().map(peer).collect();
                p.reach.pending = list(&m["pending_pairs"]).iter().map(peer).collect();
                p.files = list(&m["recent_received_files"]).iter().take(3).map(|f| File { filename: text(&f["filename"]), path: text(&f["path"]) }).collect();
            }
            "client_connected" | "client_disconnected" | "pair_accepted" | "pair_rejected" | "pair_request_received" | "pair_pending" | "accept_device_result" | "forget_device_result" => {
                self.send(json!({ "command": "state_snapshot" }))
            }
            "bt_status" => {
                p.reach.bt_bonded = truthy(&m["capability"]["bonded_device_present"]);
                p.reach.bt_addr = text(&m["device_address"]);
                p.reach.audio_here = headset_dropin().map_or(false, |f| f.exists());
            }
            "bt_devices" => {
                if let Some(d) = list(&m["devices"]).iter().find(|d| truthy(&d["paired"]) && (p.reach.bt_addr.is_empty() || text(&d["address"]) == p.reach.bt_addr)) {
                    p.reach.bt_name = text(&d["name"]);
                }
                // Only phones that say their name: an iPhone does while its
                // Bluetooth settings are open; otherwise it is an anonymous
                // address nobody could pick out.
                p.reach.bt_devices = list(&m["devices"])
                    .iter()
                    .map(|d| BtDev { address: text(&d["address"]), name: text(&d["name"]), apple: truthy(&d["apple_nearby"]) || text(&d["name"]).contains("iPhone") })
                    .filter(|d| !d.address.is_empty() && named(&d.name) && (d.apple || d.name.contains("iPad")))
                    .collect();
                if !p.reach.bt_devices.is_empty() {
                    p.reach.bt_step.clear();
                }
            }
            "bt_scan_result" => {
                if p.reach.bt_devices.is_empty() {
                    p.reach.bt_step = "Not found: open Settings › Bluetooth on the phone and scan again".into();
                }
            }
            "bt_pair_progress" => p.reach.bt_step = [text(&m["detail"]), text(&m["step"])].into_iter().find(|s| !s.is_empty()).unwrap_or_default(),
            "bt_pair_confirm_request" => p.reach.bt_code = Some((text(&m["code"]), text(&m["operation_id"]))),
            "bt_pair_result" => {
                p.reach.bt_code = None;
                p.reach.bt_step = if truthy(&m["success"]) { String::new() } else { text(&m["message"]) };
                p.reach.bt_devices.clear();
                self.send(json!({ "command": "bt_status" }));
            }
            "bt_connection_changed" => {
                p.near = truthy(&m["classic_connected"]) || truthy(&m["le_connected"]);
                // Hands-free reports charge in tenths; BlueZ's battery
                // service, when the phone offers it over LE, to the percent.
                p.battery = exact_battery(&p.reach.bt_addr).or(m["battery"].as_f64().map(|b| b as f32 / 100.0)).unwrap_or(-1.0);
                let calls = &m["calls"];
                p.signal = if truthy(calls) && truthy(&calls["available"]) { calls["signal"].as_f64().unwrap_or(0.0) as i32 } else { 0 };
                p.carrier = if truthy(calls) { text(&calls["operator"]) } else { String::new() };
                p.reason = text(&m["link_reason"]);
                // A permission off on the phone: the daemon's own sentence says where.
                let off = |k: &str| text(&m[k]) == "forbidden";
                p.hint = if p.near && (off("map_error") || off("pbap_error")) { text(&m["profile_reason"]) } else { String::new() };
            }
            "bt_calls" => {
                p.calls = list(&m["calls"])
                    .iter()
                    .map(|c| Call {
                        path: text(&c["path"]),
                        name: text(&c["name"]),
                        number: text(&c["number"]),
                        ringing: truthy(&c["ringing"]),
                        outgoing: truthy(&c["outgoing"]),
                        connected: truthy(&c["connected"]),
                    })
                    .collect();
            }
            "bt_notifications" => {
                // Messages arrive as threads; listing them twice is noise.
                let mut a: Vec<Alert> = list(&m["notifications"])
                    .iter()
                    .filter(|n| n["app_id"].as_str() != Some("com.apple.MobileSMS"))
                    .map(|n| {
                        let app = text(&n["app_name"]);
                        let title = Some(text(&n["title"])).filter(|t| !t.is_empty()).unwrap_or_else(|| app.clone());
                        let body = [text(&n["subtitle"]), text(&n["body"])].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
                        Alert { uid: n["uid"].clone(), app, title, body }
                    })
                    .collect();
                a.reverse();
                a.truncate(4);
                p.alerts = a;
            }
            "bt_notification" | "bt_notification_removed" => self.relist = Some(Instant::now() + Duration::from_millis(300)),
            "bt_threads" => {
                p.threads = list(&m["threads"])
                    .iter()
                    .take(5)
                    .map(|t| Thread {
                        thread: text(&t["thread"]),
                        name: text(&t["name"]),
                        preview: text(&t["preview"]),
                        unread: truthy(&t["unread"]),
                        repliable: t["repliable"].as_bool().unwrap_or(true),
                        why: text(&t["reply_reason"]),
                        ..Default::default()
                    })
                    .collect();
            }
            "bt_messages" => {
                let thread = text(&m["thread"]);
                let mut marks = vec![];
                if let Some(c) = p.convo.as_mut().filter(|c| c.thread == thread) {
                    c.messages = list(&m["messages"])
                        .iter()
                        .map(|x| {
                            // Seconds or milliseconds, depending on who wrote it down.
                            let t = x["timestamp"].as_i64().unwrap_or(0);
                            let when = if t > 100_000_000_000 { t / 1000 } else { t };
                            Message { handle: text(&x["handle"]), body: text(&x["body"]), outgoing: truthy(&x["outgoing"]), read: truthy(&x["read"]), when, ..Default::default() }
                        })
                        .collect();
                    // Oldest first, whatever order they came in.
                    c.messages.sort_by_key(|x| x.when);
                    // Seen here is read on the phone too.
                    marks = c.messages.iter().filter(|x| !x.outgoing && !x.read && !x.handle.is_empty()).map(|x| x.handle.clone()).collect();
                }
                for h in marks {
                    self.send(json!({ "command": "bt_mark_read", "handle": h, "read": true }));
                }
            }
            "bt_send_result" => {
                if let Some(c) = self.phone.convo.as_mut() {
                    c.sending = false;
                    if !truthy(&m["success"]) {
                        c.error = Some(text(&m["message"])).filter(|e| !e.is_empty()).unwrap_or_else(|| "Not sent".into());
                    }
                }
            }
            "bt_message" | "bt_message_read" => {
                self.send(json!({ "command": "bt_list_threads" }));
                if let Some(t) = self.phone.convo.as_ref().map(|c| c.thread.clone()) {
                    self.send(json!({ "command": "bt_list_messages", "thread": t }));
                }
            }
            "file_received" => {
                p.files.insert(0, File { filename: text(&m["filename"]), path: text(&m["path"]) });
                p.files.truncate(3);
            }
            _ => {}
        }
    }
}

/// Starts the thread; summaries go to `send`.
pub fn start(send: impl Fn(Phone) + std::marker::Send + 'static) {
    let (tx, rx) = mpsc::channel::<Ev>();
    let _ = TX.set(tx.clone());
    std::thread::spawn(move || {
        let mut gen = 0u64;
        // Kept across connections: what the phone said last stays on show.
        let mut phone = Phone::default();
        loop {
            // Switched off: show that, and wait for the switch.
            if is_off() {
                phone = Phone { off: true, reach: phone.reach.clone(), ..Phone::default() };
                send(phone.clone());
                loop {
                    match rx.recv() {
                        Ok(Ev::Ask(Ask::Power(true))) => {
                            power(true, "");
                            phone.off = false;
                            send(phone.clone());
                            break;
                        }
                        Ok(_) => {}
                        Err(_) => return,
                    }
                }
                // The daemon takes a moment to open its socket.
                std::thread::sleep(Duration::from_millis(800));
            }
            if let Ok(s) = UnixStream::connect(path()) {
                gen += 1;
                if let Ok(read) = s.try_clone() {
                    let (tx, g) = (tx.clone(), gen);
                    std::thread::spawn(move || {
                        for line in BufReader::new(read).lines() {
                            let Ok(line) = line else { break };
                            if tx.send(Ev::Line(g, line)).is_err() {
                                return;
                            }
                        }
                        let _ = tx.send(Ev::Closed(g));
                    });
                    phone.present = true;
                    send(phone.clone());
                    let mut link = Link { out: s, phone: phone.clone(), relist: None, dial: None };
                    if link.phone.reach.chosen.is_empty() {
                        link.phone.reach.chosen = load_chosen();
                    }
                    // The snapshot says whether there is a link; dial shortly if not.
                    link.dial = Some(Instant::now() + Duration::from_secs(3));
                    // Subscribing answers with the snapshot and the link state.
                    for c in ["subscribe", "bt_status", "bt_list_calls", "bt_list_notifications", "bt_list_threads"] {
                        link.send(json!({ "command": c }));
                    }
                    // With iMessage from the Mac, the phone isn't asked for
                    // messages or contacts (without the car-kit class it
                    // refuses, and the daemon would keep asking).
                    if crate::imsg::on() {
                        for profile in ["map", "pbap"] {
                            link.send(json!({ "command": "bt_hold", "profile": profile, "held": true }));
                        }
                    }
                    loop {
                        let next = [link.relist, link.dial].into_iter().flatten().min();
                        let ev = match next {
                            Some(at) => match rx.recv_timeout(at.saturating_duration_since(Instant::now())) {
                                Ok(ev) => ev,
                                Err(mpsc::RecvTimeoutError::Timeout) => {
                                    let now = Instant::now();
                                    if link.relist.map_or(false, |t| t <= now) {
                                        link.relist = None;
                                        link.send(json!({ "command": "bt_list_notifications" }));
                                    }
                                    if link.dial.map_or(false, |t| t <= now) {
                                        let before = link.phone.clone();
                                        link.dial_now();
                                        if link.phone != before {
                                            send(link.phone.clone());
                                        }
                                    }
                                    continue;
                                }
                                Err(_) => return,
                            },
                            None => match rx.recv() {
                                Ok(ev) => ev,
                                Err(_) => return,
                            },
                        };
                        let before = link.phone.clone();
                        match ev {
                            Ev::Ask(Ask::Power(false)) => {
                                power(false, &link.phone.reach.bt_addr);
                                break;
                            }
                            Ev::Ask(a) => link.act(a),
                            // The daemon also answers a bare "OK" to some commands.
                            Ev::Line(g, line) if g == gen && line.starts_with('{') => {
                                if let Ok(m) = serde_json::from_str::<Value>(&line) {
                                    link.take(&m);
                                }
                            }
                            Ev::Closed(g) if g == gen => break,
                            _ => {}
                        }
                        if link.phone != before {
                            send(link.phone.clone());
                        }
                    }
                    let _ = link.out.shutdown(std::net::Shutdown::Both);
                    phone = link.phone;
                    phone.present = false;
                    phone.near = false;
                    phone.wifi = false;
                    phone.calls.clear();
                    send(phone.clone());
                    if is_off() {
                        continue;
                    }
                }
            }
            // No daemon yet, or it went away: knock again in five seconds
            // (asks meanwhile have nowhere to go).
            let until = Instant::now() + Duration::from_secs(5);
            loop {
                let left = until.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                match rx.recv_timeout(left) {
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    Ok(Ev::Ask(Ask::Power(false))) => {
                        power(false, &phone.reach.bt_addr);
                        break;
                    }
                    _ => {}
                }
            }
        }
    });
}

pub fn apply(app: &mut App, p: Phone) {
    let was = app.st.phone.ringing();
    app.st.phone = p;
    merge(&mut app.st);
    // A call coming in drops the panel open by itself, on the screen in use.
    if app.st.phone.ringing() && !was && app.st.open.as_ref().map_or(true, |o| o.panel != "Phone") {
        let monitor = app.st.bar.focused.clone();
        if !monitor.is_empty() {
            app.toggle_panel("Phone", &monitor, -1.0);
        }
    }
    app.dirty_all();
}

/// The bar's ring: its charge around it; green when it rings, blue with
/// unread messages, dim when it is out of reach.
pub fn rings(st: &mut State) {
    let p = &st.phone;
    if p.off {
        // A dim phone, no ring: there to switch back on, blue while
        // messages (from the Mac) are unread.
        st.bar.phone = Some((0.0, OFF, if p.unread() > 0 { BLUE } else { OFF }));
        return;
    }
    st.bar.phone = p.present.then(|| {
        let icon = if p.ringing() {
            GREEN
        } else if !(p.near || p.wifi) {
            OFF
        } else if p.unread() > 0 {
            BLUE
        } else {
            TEXT
        };
        (p.battery.max(0.0), if p.battery <= 0.2 { RED } else { GREEN }, icon)
    });
}

pub fn demo(st: &mut State) {
    let p = &mut st.phone;
    p.present = true;
    p.near = true;
    p.wifi = true;
    p.battery = 0.64;
    p.signal = 4;
    p.carrier = "T-Mobile".into();
    p.reach.via = "tailscale".into();
    p.reach.chosen = "shlok-iphone-16".into();
    p.reach.tailnet = vec![TsPeer { label: "shlok-iphone-16".into(), ip: "100.120.110.4".into(), online: true, stale: false }, TsPeer { label: "ipad-pro".into(), ip: "100.107.212.74".into(), online: false, stale: false }];
    p.reach.paired = vec![Peer { name: "iPhone".into(), fingerprint: "10:08".into() }];
    p.reach.bt_bonded = true;
    p.reach.audio_here = false;
    let alert = |uid: i64, app: &str, title: &str, body: &str| Alert { uid: json!(uid), app: app.into(), title: title.into(), body: body.into() };
    p.alerts = vec![
        alert(1, "Duolingo", "Duolingo", "Your streak is waiting. Five minutes is all it takes."),
        alert(2, "Chase", "Chase", "You made a $12.48 purchase at H-E-B."),
        alert(3, "Calendar", "Dentist", "Tomorrow at 9:30 AM"),
    ];
    let thread = |t: &str, name: &str, preview: &str, unread: bool| Thread { thread: t.into(), name: name.into(), preview: preview.into(), unread, repliable: true, ..Default::default() };
    p.threads = vec![
        thread("a", "Mom", "Call me when you land", true),
        thread("b", "Arjun", "bro the build finally passed", true),
        thread("c", "+1 844 555 0110", "Your code is 481 220", false),
    ];
    if std::env::var_os("DOTSHELL_SHOT_CONVO").is_some() {
        p.convo = Some(demo_convo(st.fixed_now));
    }
    p.files = vec![File { filename: "IMG_4471.HEIC".into(), path: "/home/shlok/Downloads/IMG_4471.HEIC".into() }];
    rings(st);
}

/// The conversation of the demo.
pub fn demo_convo(now: Option<i64>) -> Convo {
    let t0 = now.unwrap_or(1_796_500_000) - 26 * 3600;
    let m = |body: &str, outgoing: bool, mins: i64| Message { handle: String::new(), body: body.into(), outgoing, read: true, when: t0 + mins * 60, ..Default::default() };
    Convo {
        thread: "b".into(),
        messages: vec![
            m("you coming tonight?", false, 0),
            m("ya after the gym", true, 3),
            m("did the deploy go through", true, 1500),
            m("bro the build finally passed", false, 1502),
            m("the bar is so much faster now, like actually instant. whatever you did to the launcher worked", false, 1503),
            m("lets go", true, 1504),
        ],
        sending: false,
        error: String::new(),
        ..Default::default()
    }
}
