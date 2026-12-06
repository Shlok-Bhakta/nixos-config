// The system's own services, spoken to directly over D-Bus: UPower for the
// battery, logind to keep the screen awake. One thread runs them; each waits
// on the service's change signals and reports a fresh summary. Network,
// Bluetooth and media have their own modules (net, bt, media).
use futures_lite::{Stream, StreamExt};
use std::collections::HashMap;
use zbus::zvariant::{OwnedFd, OwnedValue};
use zbus::{Connection, MatchRule, MessageStream};

#[derive(Clone, Debug, PartialEq)]
pub enum Fact {
    Battery { level: f32, charging: bool },
    Awake(bool),
}

#[derive(Clone, Debug)]
pub enum Ask {
    Awake(bool),
    /// Backlight device name and raw value, set through logind.
    Brightness(String, u32),
}

pub type Props = HashMap<String, OwnedValue>;

pub async fn get<T: TryFrom<OwnedValue>>(c: &Connection, dest: &str, path: &str, iface: &str, prop: &str) -> Option<T> {
    let m = c.call_method(Some(dest), path, Some("org.freedesktop.DBus.Properties"), "Get", &(iface, prop)).await.ok()?;
    let v: OwnedValue = m.body().deserialize().ok()?;
    T::try_from(v).ok()
}

pub async fn get_all(c: &Connection, dest: &str, path: &str, iface: &str) -> Props {
    match c.call_method(Some(dest), path, Some("org.freedesktop.DBus.Properties"), "GetAll", &(iface,)).await {
        Ok(m) => m.body().deserialize().unwrap_or_default(),
        Err(_) => Props::new(),
    }
}

pub fn prop<T: TryFrom<OwnedValue>>(p: &Props, k: &str) -> Option<T> {
    p.get(k).and_then(|v| v.try_clone().ok()).and_then(|v| T::try_from(v).ok())
}

/// Signals matching `rule`, as a stream of "something changed".
pub async fn changes(c: &Connection, rule: MatchRule<'static>) -> Option<MessageStream> {
    MessageStream::for_match_rule(rule, c, Some(64)).await.ok()
}

/// PropertiesChanged from `sender` on `path`. The path matters: every
/// service shares one connection, and a path filter is checked locally for
/// sure, so one service's signals do not wake the others.
pub fn props_changed(sender: &'static str, path: &'static str) -> MatchRule<'static> {
    MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender(sender)
        .unwrap()
        .path(path)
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

fn awake_marker() -> Option<std::path::PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR").map(|d| std::path::PathBuf::from(d).join("dotshell-awake"))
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
            let system = crate::bus::system();
            if let Some(sys) = system.clone() {
                let s = send.clone();
                ex.spawn(follow(sys.clone(), vec![props_changed("org.freedesktop.UPower", "/org/freedesktop/UPower/devices/DisplayDevice")], move |f| s(f), battery)).detach();
            }
            // Asks from the bar. Coffee outlives a restart of the shell (an
            // update restarts it) through a marker in the runtime directory,
            // which a reboot clears.
            let mut held: Option<OwnedFd> = None;
            if awake_marker().map_or(false, |m| m.exists()) {
                if let Some(sys) = &system {
                    held = inhibit(sys).await;
                }
                send(Fact::Awake(held.is_some()));
            }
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
                        if let Some(m) = awake_marker() {
                            let _ = if held.is_some() { std::fs::write(&m, b"") } else { std::fs::remove_file(&m) };
                        }
                        send(Fact::Awake(held.is_some()));
                    }
                    Ask::Brightness(name, raw) => {
                        if let Some(sys) = &system {
                            let _ = sys
                                .call_method(Some("org.freedesktop.login1"), "/org/freedesktop/login1/session/auto", Some("org.freedesktop.login1.Session"), "SetBrightness", &("backlight", name.as_str(), raw))
                                .await;
                        }
                    }
                }
            }
        }));
    });
    tx
}
