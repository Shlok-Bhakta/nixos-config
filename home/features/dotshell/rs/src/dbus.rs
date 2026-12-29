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
    Awake(Awake),
    /// On mains power: super caffeinate is only offered (and kept) then.
    Plugged(bool),
}

/// Keep-awake: off, on (no idle dim, lock or sleep), or super (that, and
/// the lid can shut without putting the laptop to sleep).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Awake {
    #[default]
    Off,
    On,
    Super,
}

impl Awake {
    /// What logind is asked to hold off.
    fn what(self) -> Option<&'static str> {
        match self {
            Awake::Off => None,
            Awake::On => Some("idle"),
            Awake::Super => Some("idle:handle-lid-switch"),
        }
    }
    /// What the marker says. "on" was once an empty file.
    fn word(self) -> &'static str {
        if self == Awake::Super { "super" } else { "" }
    }
    fn read(s: &str) -> Awake {
        if s.trim() == "super" { Awake::Super } else { Awake::On }
    }
    /// Super needs mains power; without it, it is plain keep-awake.
    fn allowed(self, plugged: bool) -> Awake {
        if self == Awake::Super && !plugged { Awake::On } else { self }
    }
}

#[derive(Clone, Debug)]
pub enum Ask {
    /// The screen is filmed (take/), or no longer: it does not lock by itself.
    Film(bool),
    Awake(Awake),
    /// From the power watcher below: mains power came or went.
    Plugged(bool),
    /// The watcher has had its time: with no word from it, it is as if on
    /// battery (super would hold the lid for good).
    Unsaid,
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

/// Whether caffeinate, of either kind, is on.
pub fn kept_awake() -> bool {
    awake_marker().is_some_and(|m| m.exists())
}

/// On mains power? Unplugged only counts after fifteen seconds, so a charger
/// that drops out for a moment (one with a hub does when something is plugged
/// into it) doesn't end super caffeinate.
async fn plugged(c: Connection, tell: impl Fn(Fact)) -> Option<Fact> {
    const UP: &str = "org.freedesktop.UPower";
    let read = || get::<bool>(&c, UP, "/org/freedesktop/UPower", UP, "OnBattery");
    let mut battery = read().await?;
    if battery {
        // (The bar hears at once: no hold begins, or goes on, without it.)
        tell(Fact::Plugged(false));
        // (Back within that, it was never gone.)
        for _ in 0..15 {
            async_io::Timer::after(std::time::Duration::from_secs(1)).await;
            battery = read().await?;
            if !battery {
                break;
            }
        }
        // (And it hears again: who asked this is told only of a change.)
        tell(Fact::Plugged(!battery));
    }
    Some(Fact::Plugged(!battery))
}

async fn inhibit(c: &Connection, what: &str, why: &str) -> Option<OwnedFd> {
    let m = c
        .call_method(Some("org.freedesktop.login1"), "/org/freedesktop/login1", Some("org.freedesktop.login1.Manager"), "Inhibit", &(what, "dotshell", why, "block"))
        .await
        .ok()?;
    m.body().deserialize::<OwnedFd>().ok()
}

/// A second lock on the lid, of a process of its own. If this program alone had
/// one, the laptop would sleep with its lid down as soon as the shell crashed or
/// an update started it again. That process ends a while after the shell does
/// (its stdin), and at once if it is told to. (A copy of the shell's lock would
/// not do: logind passes over the lock of a process that is no more.)
struct Second(std::process::Child);

/// How long the lid is held for a shell that is to come back.
const GRACE: std::time::Duration = std::time::Duration::from_secs(20);

impl Second {
    fn on() -> Option<Second> {
        use std::os::unix::process::CommandExt;
        use std::process::{Command, Stdio};
        // (A group of its own: what ends the shell's does not end it.)
        let c = Command::new(crate::words::me()).arg("--hold").stdin(Stdio::piped()).stdout(Stdio::null()).process_group(0).spawn();
        c.map_err(|e| eprintln!("dotshell: nobody else holds the lid: {e}")).ok().map(Second)
    }
}

impl Drop for Second {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// `dotshell --hold`: that process.
pub fn second() {
    let lock = futures_lite::future::block_on(async {
        let c = Connection::system().await.ok()?;
        Some((inhibit(&c, "handle-lid-switch", "Caffeinate, while the shell starts again").await?, c))
    });
    if lock.is_none() {
        return eprintln!("dotshell: nobody else holds the lid");
    }
    outlive(std::io::stdin(), GRACE);
}

/// Returns so long after the other end is gone.
fn outlive(mut from: impl std::io::Read, grace: std::time::Duration) {
    let _ = std::io::copy(&mut from, &mut std::io::sink());
    std::thread::sleep(grace);
}

/// Starts the D-Bus thread. Facts go to `send`; asks come back on the returned channel.
pub fn start(send: impl Fn(Fact) + Send + Clone + 'static) -> async_channel::Sender<Ask> {
    let (tx, rx) = async_channel::unbounded::<Ask>();
    let own = tx.clone();
    std::thread::spawn(move || {
        let ex = async_executor::LocalExecutor::new();
        futures_lite::future::block_on(ex.run(async {
            let system = crate::bus::system();
            if let Some(sys) = system.clone() {
                let s = send.clone();
                ex.spawn(follow(sys.clone(), vec![props_changed("org.freedesktop.UPower", "/org/freedesktop/UPower/devices/DisplayDevice")], move |f| s(f), battery)).detach();
                let t = own.clone();
                let tell = send.clone();
                let on_plug = move |f| {
                    if let Fact::Plugged(p) = f {
                        let _ = t.try_send(Ask::Plugged(p));
                    }
                };
                ex.spawn(follow(sys.clone(), vec![props_changed("org.freedesktop.UPower", "/org/freedesktop/UPower")], on_plug, move |c| plugged(c, tell.clone()))).detach();
            }
            // Asks from the bar. Coffee outlives a restart of the shell (an
            // update restarts it) through a marker in the runtime directory,
            // which a reboot clears.
            let late = own.clone();
            ex.spawn(async move {
                async_io::Timer::after(std::time::Duration::from_secs(20)).await;
                let _ = late.try_send(Ask::Unsaid);
            })
            .detach();
            let mut held: Option<OwnedFd>;
            let mut _second: Option<Second> = None;
            let mut _film: Option<OwnedFd> = None;
            let mut mode = Awake::Off;
            let mut power: Option<bool> = None;
            // What the last shell was holding, taken up again at once: the lid
            // may be shut. The watcher says within seconds if it is unplugged.
            let mut want = awake_marker().and_then(|m| std::fs::read_to_string(m).ok()).map(|s| Awake::read(&s));
            loop {
                if let Some(to) = want.take() {
                    // The new lock before the old one goes (dropping the
                    // descriptor releases it), so nothing slips in between.
                    let new = match (to.what(), &system) {
                        (Some(what), Some(sys)) => inhibit(sys, what, "Caffeinate").await,
                        _ => None,
                    };
                    mode = if new.is_some() { to } else { Awake::Off };
                    _second = if mode == Awake::Super { Second::on() } else { None };
                    held = new;
                    if let Some(m) = awake_marker() {
                        let _ = if held.is_some() { std::fs::write(&m, mode.word()) } else { std::fs::remove_file(&m) };
                    }
                    send(Fact::Awake(mode));
                }
                let Ok(ask) = rx.recv().await else { break };
                match ask {
                    Ask::Film(on) => {
                        _film = match &system {
                            Some(sys) if on => inhibit(sys, "idle", "Recording").await,
                            _ => None,
                        };
                    }
                    Ask::Awake(to) => want = Some(to.allowed(power == Some(true))),
                    Ask::Plugged(p) => {
                        power = Some(p);
                        send(Fact::Plugged(p));
                        want = Some(mode.allowed(p)).filter(|&m| m != mode);
                    }
                    Ask::Unsaid => {
                        if power.is_none() {
                            want = Some(mode.allowed(false)).filter(|&m| m != mode);
                        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lid_is_held_a_while_longer_than_the_shell_lives() {
        use std::time::{Duration, Instant};
        let (shell, second) = std::os::unix::net::UnixStream::pair().unwrap();
        let t = std::thread::spawn(move || {
            outlive(second, Duration::from_millis(150));
            Instant::now()
        });
        std::thread::sleep(Duration::from_millis(50));
        assert!(!t.is_finished());
        let gone = Instant::now();
        drop(shell);
        assert!(t.join().unwrap() - gone >= Duration::from_millis(150));
    }

    #[test]
    fn super_needs_mains_and_survives_a_restart() {
        assert_eq!(Awake::Super.allowed(false), Awake::On);
        assert_eq!(Awake::Super.allowed(true), Awake::Super);
        assert_eq!(Awake::On.allowed(false), Awake::On);
        for m in [Awake::On, Awake::Super] {
            assert_eq!(Awake::read(m.word()), m);
        }
        // Only super holds the lid, and it always holds idle too.
        assert!(!Awake::On.what().unwrap().contains("lid"));
        assert_eq!(Awake::Super.what(), Some("idle:handle-lid-switch"));
    }
}
