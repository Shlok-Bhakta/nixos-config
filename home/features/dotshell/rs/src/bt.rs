// Bluetooth from BlueZ over D-Bus (Bt.qml used Quickshell.Bluetooth, which is
// the same thing): the adapter's power and discovery, and the devices worth
// listing. Its own thread and system bus connection; reads again on BlueZ's
// change signals.
use crate::dbus::{prop, Props};
use futures_lite::future::or;
use futures_lite::StreamExt;
use std::collections::HashMap;
use std::time::Duration;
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
}

/// What the bar and the Bluetooth dropdown show.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Bt {
    pub present: bool,
    pub on: bool,
    pub scanning: bool,
    /// Paired or connected (or anything, while scanning), connected first, at most 8.
    pub devices: Vec<Device>,
}

impl Bt {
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
        bt.devices.push(Device { path: path.to_string(), name, connected, paired, battery });
    }
    bt.devices.sort_by(|a, b| b.connected.cmp(&a.connected).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    bt.devices.truncate(8);
    (bt, adapter)
}

enum Ev {
    Signal,
    Ask(Ask),
    Gone,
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
            let (mut bt, mut adapter) = read(&c).await;
            send(bt.clone());
            loop {
                let ev = or(async { signals.next().await.map_or(Ev::Gone, |_| Ev::Signal) }, async { rx.recv().await.map_or(Ev::Gone, Ev::Ask) }).await;
                match ev {
                    Ev::Gone => return,
                    Ev::Signal => {
                        // Discovery is a stream of signal-strength updates: read once a burst settles.
                        async_io::Timer::after(Duration::from_millis(250)).await;
                        while futures_lite::future::poll_once(signals.next()).await.flatten().is_some() {}
                    }
                    Ev::Ask(a) => {
                        let Some(ad) = adapter.clone() else { continue };
                        let c = c.clone();
                        // Connecting can take seconds; the answer comes back as signals.
                        let job = async move {
                            let _ = match a {
                                Ask::TogglePower => {
                                    let on = bt_bool(&c, &ad, "Powered").await;
                                    // (The key on the keyboard blocks the radio, and BlueZ cannot lift that.)
                                    if !on {
                                        let _ = std::process::Command::new("rfkill").args(["unblock", "bluetooth"]).status();
                                        async_io::Timer::after(std::time::Duration::from_millis(400)).await;
                                    }
                                    c.call_method(Some("org.bluez"), ad.as_str(), Some("org.freedesktop.DBus.Properties"), "Set", &(ADAPTER, "Powered", Value::from(!on))).await
                                }
                                Ask::ToggleScan => {
                                    let on = bt_bool(&c, &ad, "Discovering").await;
                                    c.call_method(Some("org.bluez"), ad.as_str(), Some(ADAPTER), if on { "StopDiscovery" } else { "StartDiscovery" }, &()).await
                                }
                                Ask::Toggle(path) => {
                                    let connected = device_bool(&c, &path, "Connected").await;
                                    let paired = device_bool(&c, &path, "Paired").await;
                                    let method = if connected { "Disconnect" } else if paired { "Connect" } else { "Pair" };
                                    c.call_method(Some("org.bluez"), path.as_str(), Some(DEVICE), method, &()).await
                                }
                            };
                        };
                        ex.spawn(job).detach();
                        continue;
                    }
                }
                let (now, ad) = read(&c).await;
                adapter = ad;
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

async fn device_bool(c: &Connection, path: &str, p: &str) -> bool {
    crate::dbus::get::<bool>(c, "org.bluez", path, DEVICE, p).await == Some(true)
}
