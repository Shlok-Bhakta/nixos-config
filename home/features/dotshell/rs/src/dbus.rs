// The system's own services, spoken to directly over D-Bus: UPower for the
// battery, NetworkManager for the network, BlueZ for Bluetooth, logind to
// keep the screen awake, MPRIS for media. One thread runs them all; each
// waits on the service's change signals and reports a fresh summary.
use futures_lite::{Stream, StreamExt};
use std::collections::HashMap;
use zbus::zvariant::{OwnedFd, OwnedObjectPath, OwnedValue};
use zbus::{Connection, MatchRule, MessageStream};

#[derive(Clone, Debug, PartialEq)]
pub enum Fact {
    Battery { level: f32, charging: bool },
    Net { wifi: Option<i32>, wired: bool, vpn: bool },
    Bt { present: bool, on: bool, connected: u32 },
    Media { has: bool, playing: bool },
    Awake(bool),
}

#[derive(Clone, Debug)]
pub enum Ask {
    Awake(bool),
}

type Props = HashMap<String, OwnedValue>;

async fn get<T: TryFrom<OwnedValue>>(c: &Connection, dest: &str, path: &str, iface: &str, prop: &str) -> Option<T> {
    let m = c.call_method(Some(dest), path, Some("org.freedesktop.DBus.Properties"), "Get", &(iface, prop)).await.ok()?;
    let v: OwnedValue = m.body().deserialize().ok()?;
    T::try_from(v).ok()
}

async fn get_all(c: &Connection, dest: &str, path: &str, iface: &str) -> Props {
    match c.call_method(Some(dest), path, Some("org.freedesktop.DBus.Properties"), "GetAll", &(iface,)).await {
        Ok(m) => m.body().deserialize().unwrap_or_default(),
        Err(_) => Props::new(),
    }
}

fn prop<T: TryFrom<OwnedValue>>(p: &Props, k: &str) -> Option<T> {
    p.get(k).and_then(|v| v.try_clone().ok()).and_then(|v| T::try_from(v).ok())
}

/// Signals matching `rule`, as a stream of "something changed".
async fn changes(c: &Connection, rule: MatchRule<'static>) -> Option<MessageStream> {
    MessageStream::for_match_rule(rule, c, Some(64)).await.ok()
}

fn props_changed(sender: &'static str) -> MatchRule<'static> {
    MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender(sender)
        .unwrap()
        .interface("org.freedesktop.DBus.Properties")
        .unwrap()
        .member("PropertiesChanged")
        .unwrap()
        .build()
}

/// Runs `read` now and again after every burst of signals from `rules`.
async fn follow<F, Fut>(c: Connection, rules: Vec<MatchRule<'static>>, send: impl Fn(Fact), read: F)
where
    F: Fn(Connection) -> Fut,
    Fut: std::future::Future<Output = Option<Fact>>,
{
    let mut streams = vec![];
    for r in rules {
        if let Some(s) = changes(&c, r).await {
            streams.push(s);
        }
    }
    let mut last = None;
    loop {
        let now = read(c.clone()).await;
        if now.is_some() && now != last {
            send(now.clone().unwrap());
            last = now;
        }
        if streams.is_empty() {
            return;
        }
        // Wait for any stream to say something, then let a burst settle.
        let got = futures_lite::future::poll_fn(|cx| {
            for s in streams.iter_mut() {
                if let std::task::Poll::Ready(v) = std::pin::Pin::new(s).poll_next(cx) {
                    return std::task::Poll::Ready(v.is_some());
                }
            }
            std::task::Poll::Pending
        })
        .await;
        if !got {
            return;
        }
        async_io::Timer::after(std::time::Duration::from_millis(250)).await;
        for s in streams.iter_mut() {
            while futures_lite::future::poll_once(s.next()).await.flatten().is_some() {}
        }
    }
}

async fn battery(c: Connection) -> Option<Fact> {
    let p = get_all(&c, "org.freedesktop.UPower", "/org/freedesktop/UPower/devices/DisplayDevice", "org.freedesktop.UPower.Device").await;
    if prop::<bool>(&p, "IsPresent") != Some(true) {
        return Some(Fact::Battery { level: -1.0, charging: false });
    }
    let level = prop::<f64>(&p, "Percentage").unwrap_or(-100.0) as f32 / 100.0;
    let state = prop::<u32>(&p, "State").unwrap_or(0);
    Some(Fact::Battery { level, charging: state == 1 || state == 4 })
}

async fn network(c: Connection) -> Option<Fact> {
    const NM: &str = "org.freedesktop.NetworkManager";
    let active: Vec<OwnedObjectPath> = get(&c, NM, "/org/freedesktop/NetworkManager", NM, "ActiveConnections").await?;
    let (mut wifi, mut wired, mut vpn) = (None, false, false);
    for a in active {
        let p = get_all(&c, NM, a.as_str(), "org.freedesktop.NetworkManager.Connection.Active").await;
        match prop::<String>(&p, "Type").as_deref() {
            Some("vpn") | Some("wireguard") => vpn = true,
            Some("802-3-ethernet") => wired = true,
            Some("802-11-wireless") => {
                if let Some(ap) = prop::<OwnedObjectPath>(&p, "SpecificObject") {
                    let s: Option<u8> = get(&c, NM, ap.as_str(), "org.freedesktop.NetworkManager.AccessPoint", "Strength").await;
                    wifi = Some(s.unwrap_or(0) as i32);
                }
            }
            _ => {}
        }
    }
    Some(Fact::Net { wifi, wired, vpn })
}

type Managed = HashMap<OwnedObjectPath, HashMap<String, Props>>;

async fn bluetooth(c: Connection) -> Option<Fact> {
    let m = c.call_method(Some("org.bluez"), "/", Some("org.freedesktop.DBus.ObjectManager"), "GetManagedObjects", &()).await;
    let Ok(m) = m else { return Some(Fact::Bt { present: false, on: false, connected: 0 }) };
    let objs: Managed = m.body().deserialize().ok()?;
    let (mut present, mut on, mut connected) = (false, false, 0);
    for ifaces in objs.values() {
        if let Some(a) = ifaces.get("org.bluez.Adapter1") {
            present = true;
            on |= prop::<bool>(a, "Powered") == Some(true);
        }
        if let Some(d) = ifaces.get("org.bluez.Device1") {
            if prop::<bool>(d, "Connected") == Some(true) {
                connected += 1;
            }
        }
    }
    Some(Fact::Bt { present, on, connected })
}

async fn media(c: Connection) -> Option<Fact> {
    let m = c.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "ListNames", &()).await.ok()?;
    let names: Vec<String> = m.body().deserialize().ok()?;
    let players: Vec<_> = names.into_iter().filter(|n| n.starts_with("org.mpris.MediaPlayer2.")).collect();
    let mut playing = false;
    for p in &players {
        let s: Option<String> = get(&c, p, "/org/mpris/MediaPlayer2", "org.mpris.MediaPlayer2.Player", "PlaybackStatus").await;
        playing |= s.as_deref() == Some("Playing");
    }
    Some(Fact::Media { has: !players.is_empty(), playing })
}

async fn inhibit(c: &Connection) -> Option<OwnedFd> {
    let m = c
        .call_method(Some("org.freedesktop.login1"), "/org/freedesktop/login1", Some("org.freedesktop.login1.Manager"), "Inhibit", &("idle", "dotshell", "Keep awake", "block"))
        .await
        .ok()?;
    m.body().deserialize::<OwnedFd>().ok()
}

/// Starts the D-Bus thread. Facts go to `send`; asks come back on the returned channel.
pub fn start(send: impl Fn(Fact) + Send + Clone + 'static) -> async_channel::Sender<Ask> {
    let (tx, rx) = async_channel::unbounded::<Ask>();
    std::thread::spawn(move || {
        let ex = async_executor::LocalExecutor::new();
        futures_lite::future::block_on(ex.run(async {
            let system = Connection::system().await.ok();
            let session = Connection::session().await.ok();
            if let Some(sys) = system.clone() {
                let s = send.clone();
                ex.spawn(follow(sys.clone(), vec![props_changed("org.freedesktop.UPower")], move |f| s(f), battery)).detach();
                let s = send.clone();
                ex.spawn(follow(sys.clone(), vec![props_changed("org.freedesktop.NetworkManager")], move |f| s(f), network)).detach();
                let s = send.clone();
                let objects = |m: &'static str| {
                    MatchRule::builder().msg_type(zbus::message::Type::Signal).sender("org.bluez").unwrap()
                        .interface("org.freedesktop.DBus.ObjectManager").unwrap().member(m).unwrap().build()
                };
                ex.spawn(follow(sys.clone(), vec![props_changed("org.bluez"), objects("InterfacesAdded"), objects("InterfacesRemoved")], move |f| s(f), bluetooth)).detach();
            }
            if let Some(ses) = session.clone() {
                let s = send.clone();
                let owners = MatchRule::builder().msg_type(zbus::message::Type::Signal).sender("org.freedesktop.DBus").unwrap()
                    .member("NameOwnerChanged").unwrap().arg0ns("org.mpris.MediaPlayer2").unwrap().build();
                let player = MatchRule::builder().msg_type(zbus::message::Type::Signal).path("/org/mpris/MediaPlayer2").unwrap()
                    .interface("org.freedesktop.DBus.Properties").unwrap().member("PropertiesChanged").unwrap().build();
                ex.spawn(follow(ses, vec![owners, player], move |f| s(f), media)).detach();
            }
            // Asks from the bar.
            let mut held: Option<OwnedFd> = None;
            while let Ok(ask) = rx.recv().await {
                match ask {
                    Ask::Awake(on) => {
                        // Dropping the descriptor releases the inhibitor.
                        drop(held.take());
                        if on {
                            if let Some(sys) = &system {
                                held = inhibit(sys).await;
                            }
                        }
                        send(Fact::Awake(held.is_some()));
                    }
                }
            }
        }));
    });
    tx
}
