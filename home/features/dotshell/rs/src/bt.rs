// Bluetooth from BlueZ over D-Bus (Bt.qml used Quickshell.Bluetooth, which is
// the same thing): the adapter's power and discovery, and the devices worth
// listing. Its own thread and system bus connection; reads again on BlueZ's
// change signals. Whom to pair with is asked by the shell itself (Agent): a
// notification has the number both sides show.
use crate::dbus::{prop, Props};
use futures_lite::future::or;
use futures_lite::StreamExt;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use zbus::zvariant::{OwnedObjectPath, Value};
use zbus::{Connection, MatchRule, MessageStream};

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Device {
    /// The BlueZ object, to act on.
    pub path: String,
    pub name: String,
    pub connected: bool,
    pub paired: bool,
    /// 0-1, or -1 when the device does not say.
    pub battery: f32,
    /// A phone: it looks after its own battery.
    pub phone: bool,
    /// What it is busy with, in a word, and what went wrong with the last.
    pub doing: Option<&'static str>,
    pub failed: Option<(Instant, &'static str)>,
}

/// What the bar and the Bluetooth dropdown show.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Bt {
    pub present: bool,
    pub on: bool,
    pub scanning: bool,
    /// Paired or connected (or anything, while scanning), connected first, at most 8.
    pub devices: Vec<Device>,
    /// What the switch was last put to, until it is so or is not to be; and
    /// since when that has not been possible.
    pub want: Option<bool>,
    pub stuck: Option<Instant>,
    /// Someone wants to pair, or shows a code to type in there.
    pub pairing: Option<Pairing>,
}

/// A question of BlueZ's while it pairs.
#[derive(Clone, Debug, PartialEq)]
pub struct Pairing {
    pub n: u32,
    pub name: String,
    pub code: String,
    /// The code is to be typed on the other side: nothing to answer here.
    pub shows: bool,
}

impl Bt {
    /// How its switch stands.
    pub fn switch(&self) -> bool {
        self.want.unwrap_or(self.on)
    }

    pub fn connected(&self) -> u32 {
        self.devices.iter().filter(|d| d.connected).count() as u32
    }
}

#[derive(Clone, Debug)]
pub enum Ask {
    TogglePower,
    ToggleScan,
    /// Disconnect, connect or pair the device at this path.
    Toggle(String),
    /// Everything known of it goes.
    Forget(String),
    /// The numbers are the same, or they are not.
    Answer(bool),
}

const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";

type Managed = HashMap<OwnedObjectPath, HashMap<String, Props>>;

/// The state, and the adapter's path to act on.
async fn read(c: &Connection) -> (Bt, Option<String>) {
    let m = c.call_method(Some("org.bluez"), "/", Some("org.freedesktop.DBus.ObjectManager"), "GetManagedObjects", &()).await;
    let Some(objs) = m.ok().and_then(|m| m.body().deserialize::<Managed>().ok()) else { return (Bt::default(), None) };
    let mut bt = Bt::default();
    let mut adapter = None;
    let mut paths: Vec<_> = objs.keys().collect();
    paths.sort_by_key(|p| p.as_str());
    for path in &paths {
        if let Some(a) = objs[*path].get(ADAPTER) {
            if adapter.is_none() {
                adapter = Some(path.to_string());
                bt.present = true;
                bt.on = prop::<bool>(a, "Powered") == Some(true);
                bt.scanning = prop::<bool>(a, "Discovering") == Some(true);
            }
        }
    }
    for path in paths {
        let ifaces = &objs[path];
        let Some(d) = ifaces.get(DEVICE) else { continue };
        let paired = prop::<bool>(d, "Paired") == Some(true);
        let connected = prop::<bool>(d, "Connected") == Some(true);
        if !(paired || connected || bt.scanning) {
            continue;
        }
        let name = [prop::<String>(d, "Alias"), prop::<String>(d, "Name"), prop::<String>(d, "Address")]
            .into_iter()
            .flatten()
            .find(|s| !s.is_empty())
            .unwrap_or_default();
        let battery = ifaces.get("org.bluez.Battery1").and_then(|b| prop::<u8>(b, "Percentage")).map_or(-1.0, |p| p as f32 / 100.0);
        bt.devices.push(Device { path: path.to_string(), name, connected, paired, battery, phone: prop::<String>(d, "Icon").as_deref() == Some("phone"), ..Default::default() });
    }
    bt.devices.sort_by(|a, b| b.connected.cmp(&a.connected).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    bt.devices.truncate(8);
    (bt, adapter)
}

enum Ev {
    Signal,
    Ask(Ask),
    Done(Done),
    Agent(Option<Pairing>, Option<async_channel::Sender<bool>>),
    /// What went wrong has been read.
    Stale,
    Gone,
}

/// What became of something asked for.
enum Done {
    Power,
    Device(String, Result<(), &'static str>),
}

/// So long it says what went wrong.
const SAID: Duration = Duration::from_secs(8);
/// The radio may take so long to come back from the keyboard's key.
const RADIO: Duration = Duration::from_millis(3500);

/// BlueZ's words for what went wrong, in ours.
fn why(e: &zbus::Error, pairing: bool) -> &'static str {
    let (name, text) = match e {
        zbus::Error::MethodError(name, text, _) => (name.as_str().to_string(), text.clone().unwrap_or_default()),
        e => (String::new(), e.to_string()),
    };
    let has = |all: &[&str]| all.iter().any(|w| name.contains(w) || text.contains(w));
    match () {
        _ if has(&["Canceled", "Rejected"]) => "Cancelled",
        _ if has(&["key-missing", "AuthenticationFailed"]) && !pairing => "Pair it again",
        _ if has(&["AuthenticationTimeout"]) => "No answer",
        _ if has(&["AuthenticationFailed"]) => "Wrong code",
        _ if has(&["page-timeout", "ConnectionAttemptFailed", "Host is down", "host-down", "abort-by-local", "UnknownObject", "Timeout", "NoReply"]) => "Not in range",
        _ if pairing => "Didn't pair",
        _ => "Didn't connect",
    }
}

/// Whom BlueZ asks while something pairs that was asked for here. (What
/// comes by itself goes to whoever is its agent for that: the phone's link.)
struct Agent {
    tell: async_channel::Sender<Ev>,
    c: Connection,
    n: std::sync::atomic::AtomicU32,
}

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.bluez.Error")]
enum No {
    #[zbus(error)]
    ZBus(zbus::Error),
    Rejected(String),
}

impl Agent {
    async fn about(&self, device: &OwnedObjectPath, code: String, shows: bool) -> Pairing {
        let name = crate::dbus::get::<String>(&self.c, "org.bluez", device.as_str(), DEVICE, "Alias").await.unwrap_or_default();
        Pairing { n: self.n.fetch_add(1, std::sync::atomic::Ordering::Relaxed), name, code, shows }
    }
}

#[zbus::interface(name = "org.bluez.Agent1")]
impl Agent {
    async fn request_confirmation(&self, device: OwnedObjectPath, passkey: u32) -> Result<(), No> {
        let (tx, rx) = async_channel::bounded(1);
        let p = self.about(&device, format!("{passkey:06}"), false).await;
        let _ = self.tell.send(Ev::Agent(Some(p), Some(tx))).await;
        match rx.recv().await {
            Ok(true) => Ok(()),
            _ => Err(No::Rejected("Not the same".into())),
        }
    }
    async fn display_passkey(&self, device: OwnedObjectPath, passkey: u32, _entered: u16) {
        let p = self.about(&device, format!("{passkey:06}"), true).await;
        let _ = self.tell.send(Ev::Agent(Some(p), None)).await;
    }
    async fn display_pin_code(&self, device: OwnedObjectPath, pincode: String) -> Result<(), No> {
        let p = self.about(&device, pincode, true).await;
        let _ = self.tell.send(Ev::Agent(Some(p), None)).await;
        Ok(())
    }
    /// (Things with neither keys nor a screen, and this for a code.)
    async fn request_pin_code(&self, _device: OwnedObjectPath) -> Result<String, No> {
        Ok("0000".into())
    }
    async fn request_passkey(&self, _device: OwnedObjectPath) -> Result<u32, No> {
        Ok(0)
    }
    /// (It was asked for here.)
    async fn request_authorization(&self, _device: OwnedObjectPath) -> Result<(), No> {
        Ok(())
    }
    async fn authorize_service(&self, _device: OwnedObjectPath, _uuid: String) -> Result<(), No> {
        Ok(())
    }
    async fn cancel(&self) {
        let _ = self.tell.send(Ev::Agent(None, None)).await;
    }
    async fn release(&self) {}
}

const AGENT: &str = "/org/dotshell/agent";

/// BlueZ knows us (again, once it has started anew).
async fn enlist(c: &Connection) {
    let path = zbus::zvariant::ObjectPath::from_static_str_unchecked(AGENT);
    let _ = c.call_method(Some("org.bluez"), "/org/bluez", Some("org.bluez.AgentManager1"), "RegisterAgent", &(path, "DisplayYesNo")).await;
}

async fn set(c: &Connection, path: &str, iface: &str, key: &str, v: bool) -> bool {
    c.call_method(Some("org.bluez"), path, Some("org.freedesktop.DBus.Properties"), "Set", &(iface, key, Value::from(v))).await.is_ok()
}

/// On, whatever the keyboard's key has done to the radio, or off.
async fn power(c: &Connection, on: bool, mut ad: Option<String>) {
    if !on {
        if let Some(ad) = ad {
            set(c, &ad, ADAPTER, "Powered", false).await;
        }
        return;
    }
    // (The key blocks the radio, which BlueZ cannot lift; the adapter may be
    // gone altogether meanwhile.)
    let _ = std::process::Command::new("rfkill").args(["unblock", "bluetooth"]).status();
    let until = Instant::now() + RADIO;
    loop {
        if ad.is_none() {
            ad = read(c).await.1;
        }
        if let Some(ad) = &ad {
            set(c, ad, ADAPTER, "Powered", true).await;
            if bt_bool(c, ad, "Powered").await {
                return;
            }
        }
        if Instant::now() >= until {
            return;
        }
        async_io::Timer::after(Duration::from_millis(400)).await;
    }
}

const STAYS: &str = "Didn't disconnect";

/// Connects or disconnects; or pairs, and then connects, for good.
async fn toggle(c: &Connection, path: &str, connected: bool, paired: bool) -> Result<(), &'static str> {
    let call = |method: &'static str| c.call_method(Some("org.bluez"), path, Some(DEVICE), method, &());
    if connected {
        return call("Disconnect").await.map(|_| ()).map_err(|_| STAYS);
    }
    if !paired {
        call("Pair").await.map_err(|e| why(&e, true))?;
        // (So that it may come back by itself.)
        set(c, path, DEVICE, "Trusted", true).await;
    }
    call("Connect").await.map(|_| ()).map_err(|e| why(&e, false))
}

/// What is known of what was asked for, on what BlueZ says.
#[derive(Default)]
struct Mine {
    doing: HashMap<String, &'static str>,
    failed: HashMap<String, (Instant, &'static str)>,
    want: Option<bool>,
    stuck: Option<Instant>,
    pairing: Option<(Pairing, Option<async_channel::Sender<bool>>)>,
    /// The question was answered with a no: that it did not pair is no news.
    no: bool,
}

impl Mine {
    fn over(&mut self, bt: &mut Bt, now: Instant) {
        self.failed.retain(|_, f| now < f.0 + SAID);
        self.stuck = self.stuck.filter(|s| now < *s + SAID && !bt.on);
        for d in bt.devices.iter_mut() {
            d.doing = self.doing.get(&d.path).copied();
            // (There by itself in the meantime: then nothing went wrong.)
            d.failed = self.failed.get(&d.path).copied().filter(|f| !d.connected || f.1 == STAYS);
        }
        (bt.want, bt.stuck) = (self.want, self.stuck);
        bt.pairing = self.pairing.as_ref().map(|p| p.0.clone());
    }

    fn until(&self) -> Option<Instant> {
        self.failed.values().map(|f| f.0).chain(self.stuck).min().map(|t| t + SAID)
    }
}

/// Starts the Bluetooth thread. Every change goes to `send`.
pub fn start(send: impl Fn(Bt) + Send + 'static) -> async_channel::Sender<Ask> {
    let (tx, rx) = async_channel::unbounded::<Ask>();
    std::thread::spawn(move || {
        let ex = async_executor::LocalExecutor::new();
        futures_lite::future::block_on(ex.run(async {
            let Some(c) = crate::bus::system() else { return };
            // BlueZ's objects, and its object manager at "/" for devices coming
            // and going (paths keep other services' signals out; bus.rs).
            let objects = MatchRule::builder().msg_type(zbus::message::Type::Signal).sender("org.bluez").unwrap().path_namespace("/org/bluez").unwrap().build();
            let manager = MatchRule::builder().msg_type(zbus::message::Type::Signal).sender("org.bluez").unwrap().path("/").unwrap().interface("org.freedesktop.DBus.ObjectManager").unwrap().build();
            let (Ok(a), Ok(b)) = (MessageStream::for_match_rule(objects, &c, Some(256)).await, MessageStream::for_match_rule(manager, &c, Some(64)).await) else { return };
            let mut signals = futures_lite::StreamExt::or(a, b);
            let (told, tells) = async_channel::unbounded::<Ev>();
            let _ = c.object_server().at(AGENT, Agent { tell: told.clone(), c: c.clone(), n: Default::default() }).await;
            enlist(&c).await;
            let mut mine = Mine::default();
            let (mut bt, mut adapter) = read(&c).await;
            send(bt.clone());
            loop {
                let ev = or(
                    or(async { signals.next().await.map_or(Ev::Gone, |_| Ev::Signal) }, async { rx.recv().await.map_or(Ev::Gone, Ev::Ask) }),
                    or(async { tells.recv().await.unwrap_or(Ev::Gone) }, async {
                        match mine.until() {
                            Some(at) => drop(async_io::Timer::at(at).await),
                            None => futures_lite::future::pending::<()>().await,
                        }
                        Ev::Stale
                    }),
                )
                .await;
                match ev {
                    Ev::Gone => return,
                    Ev::Stale => {}
                    Ev::Signal => {
                        // Discovery is a stream of signal-strength updates: read once a burst settles.
                        async_io::Timer::after(Duration::from_millis(250)).await;
                        while futures_lite::future::poll_once(signals.next()).await.flatten().is_some() {}
                    }
                    Ev::Done(Done::Power) => {
                        let on = read(&c).await.0.on;
                        mine.stuck = (mine.want == Some(true) && !on).then(Instant::now);
                        mine.want = None;
                    }
                    Ev::Done(Done::Device(path, how)) => {
                        mine.doing.remove(&path);
                        mine.pairing = None;
                        let no = std::mem::take(&mut mine.no);
                        if let Err(e) = how.or_else(|e| if no { Ok(()) } else { Err(e) }) {
                            mine.failed.insert(path, (Instant::now(), e));
                        }
                    }
                    Ev::Agent(p, answer) => mine.pairing = p.map(|p| (p, answer)),
                    Ev::Ask(Ask::Answer(yes)) => {
                        if let Some((_, Some(to))) = mine.pairing.take() {
                            mine.no = !yes;
                            let _ = to.try_send(yes);
                        }
                    }
                    Ev::Ask(Ask::TogglePower) => {
                        // (While it is being switched it goes nowhere else.)
                        if mine.want.is_none() {
                            let on = !bt.on;
                            (mine.want, mine.stuck) = (Some(on), None);
                            let (c, ad, told) = (c.clone(), adapter.clone(), told.clone());
                            ex.spawn(async move {
                                power(&c, on, ad).await;
                                let _ = told.send(Ev::Done(Done::Power)).await;
                            })
                            .detach();
                        }
                    }
                    Ev::Ask(Ask::ToggleScan) => {
                        let Some(ad) = adapter.clone() else { continue };
                        let c = c.clone();
                        ex.spawn(async move {
                            let on = bt_bool(&c, &ad, "Discovering").await;
                            let _ = c.call_method(Some("org.bluez"), ad.as_str(), Some(ADAPTER), if on { "StopDiscovery" } else { "StartDiscovery" }, &()).await;
                        })
                        .detach();
                        continue;
                    }
                    Ev::Ask(Ask::Toggle(path)) => {
                        let Some(d) = bt.devices.iter().find(|d| d.path == path).filter(|_| !mine.doing.contains_key(&path)) else { continue };
                        let (connected, paired) = (d.connected, d.paired);
                        (mine.no, _) = (false, mine.failed.remove(&path));
                        mine.doing.insert(path.clone(), if connected { "Disconnecting…" } else if paired { "Connecting…" } else { "Pairing…" });
                        if !connected && !paired {
                            // (BlueZ may have started anew since.)
                            enlist(&c).await;
                        }
                        let (c, told) = (c.clone(), told.clone());
                        ex.spawn(async move {
                            let how = toggle(&c, &path, connected, paired).await;
                            let _ = told.send(Ev::Done(Done::Device(path, how))).await;
                        })
                        .detach();
                    }
                    Ev::Ask(Ask::Forget(path)) => {
                        let Some(ad) = adapter.clone() else { continue };
                        if let Ok(p) = zbus::zvariant::ObjectPath::try_from(path.as_str()) {
                            let _ = c.call_method(Some("org.bluez"), ad.as_str(), Some(ADAPTER), "RemoveDevice", &(p,)).await;
                        }
                        mine.failed.remove(&path);
                    }
                }
                let (mut now, ad) = read(&c).await;
                adapter = ad;
                mine.over(&mut now, Instant::now());
                if now != bt {
                    bt = now;
                    send(bt.clone());
                }
            }
        }));
    });
    tx
}

async fn bt_bool(c: &Connection, path: &str, p: &str) -> bool {
    crate::dbus::get::<bool>(c, "org.bluez", path, ADAPTER, p).await == Some(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_went_wrong_is_said_for_a_while() {
        let t = Instant::now();
        let mut m = Mine { stuck: Some(t), ..Default::default() };
        m.failed.insert("a".into(), (t, "Not in range"));
        m.doing.insert("b".into(), "Connecting…");
        let d = |p: &str| Device { path: p.into(), ..Default::default() };
        let mut here = Bt { devices: vec![Device { connected: true, ..d("a") }], ..Default::default() };
        m.over(&mut here, t);
        assert_eq!(here.devices[0].failed, None, "it is there after all");
        let mut bt = Bt { devices: vec![d("a"), d("b")], ..Default::default() };
        m.over(&mut bt, t);
        assert!(bt.devices[0].failed.is_some() && bt.devices[1].doing.is_some() && bt.stuck.is_some());
        assert_eq!(m.until(), Some(t + SAID));
        m.over(&mut bt, t + SAID);
        assert!(bt.devices[0].failed.is_none() && bt.devices[1].doing.is_some() && bt.stuck.is_none());
        // On after all: nothing is stuck.
        m.stuck = Some(t);
        m.over(&mut Bt { on: true, ..Default::default() }, t);
        assert!(m.stuck.is_none());
    }

    #[test]
    fn what_bluez_says_is_put_in_plain_words() {
        let e = |s: &str| zbus::Error::Failure(s.into());
        assert_eq!(why(&e("br-connection-page-timeout"), false), "Not in range");
        assert_eq!(why(&e("br-connection-key-missing"), false), "Pair it again");
        assert_eq!(why(&e("something else"), false), "Didn't connect");
        assert_eq!(why(&e("something else"), true), "Didn't pair");
    }
}
