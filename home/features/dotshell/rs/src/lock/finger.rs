// The lock's system-bus thread: fprintd for the fingerprint (claim the
// reader, VerifyStart, follow VerifyStatus, as pam_fprintd does) and UPower
// for the battery. The fingerprint listens the whole time the screen is
// locked: after a miss it starts again, after a reader error it waits and
// starts again, and after five errors it leaves it to the password.
use super::face::Finger;
use futures_lite::{future, StreamExt};
use std::cell::Cell;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use zbus::zvariant::{OwnedObjectPath, OwnedValue};
use zbus::{Connection, MatchRule, MessageStream};

const FP: &str = "net.reactivated.Fprint";
const DEVICE: &str = "net.reactivated.Fprint.Device";

#[derive(Debug)]
pub enum Fact {
    /// There is a reader and this user has prints on it.
    Has(bool),
    Finger(Finger),
    Matched,
    Battery(Option<(i32, bool)>),
}

pub enum Ask {
    /// The lock holds: start listening.
    Listen,
    /// Unlocked: let the reader go.
    Stop,
}

enum Outcome {
    Matched,
    Failed,
    Error,
}

// A call to fprintd; None when it fails.
macro_rules! call {
    ($c:expr, $path:expr, $iface:expr, $method:expr, $body:expr) => {
        $c.call_method(Some(FP), $path, Some($iface), $method, $body).await.ok()
    };
}

/// One try as pam_fprintd makes it: up to three non-matching fingers, retry
/// prompts not counted. The reader is claimed for the try and let go after.
async fn attempt(c: &Connection, dev: &str, st: &mut MessageStream, send: &impl Fn(Fact), claimed: &Cell<bool>) -> Outcome {
    if call!(c, dev, DEVICE, "Claim", &("",)).is_none() {
        return Outcome::Error;
    }
    claimed.set(true);
    let mut misses = 0;
    // A miss shows red for a moment, then back to listening.
    let mut calm: Option<Instant> = None;
    loop {
        if call!(c, dev, DEVICE, "VerifyStart", &("any",)).is_none() {
            return Outcome::Error;
        }
        loop {
            let sig = async { Some(st.next().await) };
            let wait = async {
                match calm {
                    Some(t) => {
                        async_io::Timer::at(t).await;
                        None
                    }
                    None => future::pending().await,
                }
            };
            match future::or(sig, wait).await {
                None => {
                    calm = None;
                    send(Fact::Finger(Finger::Ready));
                }
                Some(None) => return Outcome::Error,
                Some(Some(m)) => {
                    let Ok(m) = m else { continue };
                    let Ok((result, done)) = m.body().deserialize::<(String, bool)>() else { continue };
                    match result.as_str() {
                        "verify-match" => return Outcome::Matched,
                        "verify-no-match" | "verify-retry-scan" | "verify-swipe-too-short" | "verify-finger-not-centered"
                        | "verify-remove-and-retry" => {
                            send(Fact::Finger(Finger::Miss));
                            calm = Some(Instant::now() + Duration::from_millis(700));
                            if result == "verify-no-match" {
                                misses += 1;
                                if misses >= 3 {
                                    return Outcome::Failed;
                                }
                            }
                            if done {
                                let _ = call!(c, dev, DEVICE, "VerifyStop", &());
                                break;
                            }
                        }
                        // verify-disconnected, verify-unknown-error: the reader failed.
                        _ => return Outcome::Error,
                    }
                }
            }
        }
    }
}

async fn listen(c: &Connection, send: &impl Fn(Fact), dev_out: &Cell<Option<OwnedObjectPath>>, claimed: &Cell<bool>) {
    let Some(m) = call!(c, "/net/reactivated/Fprint/Manager", "net.reactivated.Fprint.Manager", "GetDefaultDevice", &()) else { return };
    let Ok(dev) = m.body().deserialize::<OwnedObjectPath>() else { return };
    let fingers: Vec<String> = match call!(c, dev.as_str(), DEVICE, "ListEnrolledFingers", &("",)) {
        Some(m) => m.body().deserialize().unwrap_or_default(),
        None => vec![],
    };
    if fingers.is_empty() {
        return;
    }
    let Ok(rule) = MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender(FP)
        .and_then(|b| b.path(dev.clone()))
        .and_then(|b| b.interface(DEVICE))
        .and_then(|b| b.member("VerifyStatus"))
        .map(|b| b.build())
    else {
        return;
    };
    let Ok(mut st) = MessageStream::for_match_rule(rule, c, Some(16)).await else { return };
    let path = dev.as_str().to_string();
    dev_out.set(Some(dev));
    send(Fact::Has(true));
    let mut errors = 0;
    loop {
        send(Fact::Finger(Finger::Ready));
        let outcome = attempt(c, &path, &mut st, send, claimed).await;
        if let Outcome::Matched = outcome {
            send(Fact::Matched);
        }
        let _ = call!(c, path.as_str(), DEVICE, "VerifyStop", &());
        if claimed.replace(false) {
            let _ = call!(c, path.as_str(), DEVICE, "Release", &());
        }
        match outcome {
            Outcome::Matched => return,
            Outcome::Failed => send(Fact::Finger(Finger::Miss)),
            Outcome::Error => {
                errors += 1;
                send(Fact::Finger(Finger::Off));
                if errors >= 5 {
                    return;
                }
            }
        }
        async_io::Timer::after(Duration::from_millis(1500)).await;
    }
}

type Props = HashMap<String, OwnedValue>;

fn prop<T: TryFrom<OwnedValue>>(p: &Props, k: &str) -> Option<T> {
    p.get(k).and_then(|v| v.try_clone().ok()).and_then(|v| T::try_from(v).ok())
}

/// UPower's display device, when it is a laptop battery.
async fn battery(c: Connection, send: impl Fn(Fact)) {
    const UP: &str = "org.freedesktop.UPower";
    const DD: &str = "/org/freedesktop/UPower/devices/DisplayDevice";
    let rule = MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender(UP)
        .and_then(|b| b.path(DD))
        .and_then(|b| b.interface("org.freedesktop.DBus.Properties"))
        .and_then(|b| b.member("PropertiesChanged"))
        .map(|b| b.build());
    let mut st = match rule {
        Ok(r) => MessageStream::for_match_rule(r, &c, Some(16)).await.ok(),
        Err(_) => None,
    };
    let mut last = None;
    loop {
        let p: Props = match c.call_method(Some(UP), DD, Some("org.freedesktop.DBus.Properties"), "GetAll", &("org.freedesktop.UPower.Device",)).await {
            Ok(m) => m.body().deserialize().unwrap_or_default(),
            Err(_) => Props::new(),
        };
        // Type 2 is a battery; PowerSupply says it powers this machine.
        let laptop = prop::<u32>(&p, "Type") == Some(2) && prop::<bool>(&p, "PowerSupply") == Some(true);
        let now = laptop.then(|| {
            let pct = prop::<f64>(&p, "Percentage").unwrap_or(0.0);
            let level = (if pct > 1.0 { pct } else { pct * 100.0 }).round() as i32;
            let state = prop::<u32>(&p, "State").unwrap_or(0);
            (level, state == 1 || state == 4)
        });
        if Some(now) != last {
            send(Fact::Battery(now));
            last = Some(now);
        }
        let Some(s) = st.as_mut() else { return };
        if s.next().await.is_none() {
            return;
        }
    }
}

/// Starts the thread. Facts go to `send`.
pub fn start(send: impl Fn(Fact) + Send + Clone + 'static) -> async_channel::Sender<Ask> {
    let (tx, rx) = async_channel::unbounded::<Ask>();
    std::thread::spawn(move || {
        let ex = async_executor::LocalExecutor::new();
        future::block_on(ex.run(async {
            let Ok(c) = Connection::system().await else { return };
            ex.spawn(battery(c.clone(), send.clone())).detach();
            loop {
                match rx.recv().await {
                    Ok(Ask::Listen) => break,
                    Ok(Ask::Stop) | Err(_) => return,
                }
            }
            let dev = Cell::new(None);
            let claimed = Cell::new(false);
            let stop = async {
                let _ = rx.recv().await;
            };
            let stopped = future::or(
                async {
                    listen(&c, &send, &dev, &claimed).await;
                    false
                },
                async {
                    stop.await;
                    true
                },
            )
            .await;
            // Stopped mid-listen: let the reader go (fprintd would on our exit anyway).
            if let Some(d) = dev.take() {
                let _ = call!(&c, d.as_str(), DEVICE, "VerifyStop", &());
                if claimed.get() {
                    let _ = call!(&c, d.as_str(), DEVICE, "Release", &());
                }
            }
            // Done listening on its own: keep the battery going until unlocked.
            if !stopped {
                let _ = rx.recv().await;
            }
        }));
    });
    tx
}
