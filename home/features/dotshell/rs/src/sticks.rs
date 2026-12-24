// USB sticks and memory cards: one that comes is said (udiskie mounts it),
// with what is free on it; while one is there the bar has a sign for it, and
// a click there puts it away: what was still to be written is, and then it
// says that it can be pulled out, or who still has something open on it.
// UDisks2 is listened to; nothing is asked for by the clock.
use crate::app::App;
use crate::dbus::{prop, Props};
use crate::notify::Notif;
use crate::state::State;
use crate::view::Out;
use futures_lite::StreamExt;
use smithay_client_toolkit::reexports::calloop::{channel, LoopHandle};
use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use zbus::zvariant::{OwnedObjectPath, Value};
use zbus::{Connection, MatchRule, MessageStream};

const UDISKS: &str = "org.freedesktop.UDisks2";
/// Its notifications' ids, away from the others'.
const BASE: u32 = 0x5000_0000;

pub fn ours(id: u32) -> bool {
    id & 0xF000_0000 == BASE
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Stick {
    /// Its drive's path: which one it is.
    pub drive: String,
    pub name: String,
    /// What is mounted of it: the block device, and where.
    pub parts: Vec<(String, String)>,
    /// What was unlocked to get there, to be locked again.
    pub locks: Vec<String>,
    /// It is switched off once put away. (A card's reader is not: it stays,
    /// and would be gone until the next start.)
    pub off: bool,
    /// What was free on it when it came, in words.
    pub room: String,
}

#[derive(Default)]
pub struct Sticks {
    /// None until they were first looked for.
    list: Option<Vec<Stick>>,
    /// Those being put away.
    leaving: Vec<String>,
    /// Which one a notification is about.
    about: Vec<String>,
}

#[derive(Debug)]
pub enum Fact {
    There(Vec<Stick>),
    /// It is put away; or not, and who keeps it (nobody known: "").
    Gone(Stick, Result<(), String>),
}

static TELL: OnceLock<channel::Sender<Fact>> = OnceLock::new();

type Objects = HashMap<OwnedObjectPath, HashMap<String, Props>>;

fn path(p: &Props, k: &str) -> String {
    prop::<OwnedObjectPath>(p, k).map(|p| p.to_string()).unwrap_or_default()
}

/// Bytes with a nought at their end, as UDisks2 writes paths.
fn plain(b: &[u8]) -> String {
    String::from_utf8_lossy(b.split(|c| *c == 0).next().unwrap_or(b)).into_owned()
}

/// The sticks with something mounted, among all there is.
fn sticks(all: &Objects) -> Vec<Stick> {
    let of = |p: &str, iface: &str| all.iter().find(|(k, _)| k.as_str() == p).and_then(|(_, i)| i.get(&format!("{UDISKS}.{iface}")));
    let mut out: Vec<Stick> = vec![];
    for (at, ifaces) in all {
        let (Some(block), Some(fs)) = (ifaces.get(&format!("{UDISKS}.Block")), ifaces.get(&format!("{UDISKS}.Filesystem"))) else { continue };
        let Some(mount) = prop::<Vec<Vec<u8>>>(fs, "MountPoints").and_then(|m| m.first().map(|m| plain(m))) else { continue };
        // (What was unlocked is not on a drive itself: what it is in is.)
        let lock = path(block, "CryptoBackingDevice");
        let drive = if lock.len() > 1 { of(&lock, "Block").map(|b| path(b, "Drive")).unwrap_or_default() } else { path(block, "Drive") };
        let Some(d) = of(&drive, "Drive") else { continue };
        let yes = |k: &str| prop::<bool>(d, k) == Some(true);
        let bus: String = prop(d, "ConnectionBus").unwrap_or_default();
        if !(bus == "usb" || bus == "sdio" || yes("Removable")) || yes("Optical") {
            continue;
        }
        let word = |k: &str| prop::<String>(d, k).unwrap_or_default().trim().to_string();
        let model = word("Model");
        let card = prop::<Vec<String>>(d, "MediaCompatibility").unwrap_or_default().iter().any(|m| m.starts_with("flash")) || bus == "sdio" || ["SD", "MMC", "Reader", "Card"].iter().any(|w| model.contains(w));
        let i = out.iter().position(|s| s.drive == drive).unwrap_or_else(|| {
            out.push(Stick { drive: drive.clone(), off: yes("CanPowerOff") && !card, ..Default::default() });
            out.len() - 1
        });
        let label: String = prop::<String>(block, "IdLabel").unwrap_or_default().trim().into();
        let s = &mut out[i];
        s.parts.push((at.to_string(), mount));
        s.locks.extend((lock.len() > 1).then_some(lock));
        // What someone called it, else who made it.
        if !label.is_empty() {
            s.name = label;
        } else if s.name.is_empty() {
            let made = [word("Vendor"), model].join(" ");
            s.name = if card { "Memory card".into() } else if made.trim().is_empty() { "USB stick".into() } else { made.trim().into() };
        }
    }
    out.iter_mut().for_each(|s| s.parts.sort());
    out.sort_by(|a, b| a.drive.cmp(&b.drive));
    out
}

async fn look(c: &Connection) -> Option<Vec<Stick>> {
    let m = c.call_method(Some(UDISKS), "/org/freedesktop/UDisks2", Some("org.freedesktop.DBus.ObjectManager"), "GetManagedObjects", &()).await.ok()?;
    Some(sticks(&m.body().deserialize().ok()?))
}

/// The programs of this user that have something open below `dir`.
fn holders(dir: &str) -> String {
    let below = |p: std::path::PathBuf| std::fs::read_link(p).is_ok_and(|t| t.starts_with(dir));
    let mut names: Vec<String> = vec![];
    for p in std::fs::read_dir("/proc").into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.join("comm").exists()) {
        let open = below(p.join("cwd")) || std::fs::read_dir(p.join("fd")).into_iter().flatten().flatten().any(|f| below(f.path()));
        if open {
            let n = std::fs::read_to_string(p.join("comm")).unwrap_or_default().trim().trim_start_matches('.').trim_end_matches("-wrapped").to_string();
            if !n.is_empty() && !names.contains(&n) {
                names.push(n);
            }
        }
    }
    names.truncate(3);
    names.join(", ")
}

async fn away(c: &Connection, s: &Stick) -> Result<(), String> {
    let none: HashMap<&str, Value> = HashMap::new();
    let call = |p: String, iface: &'static str, m: &'static str| {
        let none = &none;
        async move {
            // (All that was copied is written first, however long that takes.)
            c.call_method(Some(UDISKS), p.as_str(), Some(format!("{UDISKS}.{iface}").as_str()), m, &(none,)).await
        }
    };
    for (block, mount) in &s.parts {
        if let Err(e) = call(block.clone(), "Filesystem", "Unmount").await {
            // (Someone else may have been first.)
            if !matches!(&e, zbus::Error::MethodError(n, _, _) if n.as_str().ends_with("NotMounted")) {
                return Err(holders(mount));
            }
        }
    }
    for l in &s.locks {
        let _ = call(l.clone(), "Encrypted", "Lock").await;
    }
    if s.off {
        let _ = call(s.drive.clone(), "Drive", "PowerOff").await;
    }
    Ok(())
}

pub fn start(h: &LoopHandle<'static, App>) {
    let (tx, rx) = channel::channel::<Fact>();
    let _ = TELL.set(tx.clone());
    h.insert_source(rx, |ev, _, app: &mut App| {
        if let channel::Event::Msg(f) = ev {
            heard(&mut app.st, f);
            app.dirty_all();
        }
    })
    .ok();
    std::thread::spawn(move || {
        futures_lite::future::block_on(async {
            let Some(c) = crate::bus::system() else { return };
            let Ok(rule) = MatchRule::builder().msg_type(zbus::message::Type::Signal).sender(UDISKS).map(|b| b.build()) else { return };
            let Ok(mut on) = MessageStream::for_match_rule(rule, &c, Some(128)).await else { return };
            let mut was = None;
            loop {
                let mut now = look(&c).await;
                // (Asked once, and here: a large one that is slow, or busy
                // being written to, takes seconds to say.)
                for s in now.iter_mut().flatten() {
                    let had = was.iter().flatten().find(|w: &&Stick| w.drive == s.drive).map(|w| w.room.clone());
                    s.room = had.or_else(|| s.parts.first().and_then(|p| free(&p.1))).unwrap_or_default();
                }
                if now.is_some() && now != was {
                    if tx.send(Fact::There(now.clone().unwrap_or_default())).is_err() {
                        return;
                    }
                    was = now;
                }
                if on.next().await.is_none() {
                    return;
                }
                // (A stick that comes says a dozen things at once.)
                async_io::Timer::after(Duration::from_millis(200)).await;
                while futures_lite::future::poll_once(on.next()).await.flatten().is_some() {}
            }
        });
    });
}

/// What is free at `mount`, in words.
fn free(mount: &str) -> Option<String> {
    let p = std::ffi::CString::new(mount).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(p.as_ptr(), &mut s) } != 0 {
        return None;
    }
    let gb = |blocks: u64| blocks as f64 * s.f_frsize as f64 / 1e9;
    let (free, all) = (gb(s.f_bavail as u64), gb(s.f_blocks as u64));
    let say = |v: f64| if v >= 10.0 { format!("{v:.0} GB") } else if v >= 1.0 { format!("{v:.1} GB") } else { format!("{:.0} MB", v * 1000.0) };
    (all > 0.0).then(|| format!("{} of {} free", say(free), say(all)))
}

fn say(st: &mut State, drive: &str, summary: String, body: String, actions: &[(&str, &str)], timeout: i32, asked: bool) {
    let about = &mut st.sticks.about;
    let i = about.iter().position(|d| d == drive).unwrap_or_else(|| {
        about.push(drive.into());
        about.len() - 1
    });
    let actions = actions.iter().map(|(k, l)| (k.to_string(), l.to_string())).collect();
    let n = Notif { id: BASE + i as u32, app: "Drives".into(), summary, body, actions, transient: true, asked, timeout, ..Default::default() };
    st.notifs.incoming(n, Instant::now());
}

pub fn heard(st: &mut State, f: Fact) {
    match f {
        Fact::There(list) => {
            let had = st.sticks.list.replace(list.clone());
            // (Not of those that were there before the shell.)
            for s in list.iter().filter(|s| had.as_ref().is_some_and(|h| !h.iter().any(|o| o.drive == s.drive))) {
                say(st, &s.drive, s.name.clone(), s.room.clone(), &[("open", "Open"), ("eject", "Eject")], 6000, false);
            }
        }
        Fact::Gone(s, r) => {
            st.sticks.leaving.retain(|d| *d != s.drive);
            match r {
                Ok(()) => say(st, &s.drive, format!("{} can be unplugged", s.name), "Everything is written".into(), &[], 5000, true),
                Err(who) => {
                    let who = if who.is_empty() { "Something still has a file open on it".into() } else { format!("Still open in {who}") };
                    say(st, &s.drive, format!("{} is in use", s.name), who, &[("eject", "Try again")], 10_000, true);
                }
            }
        }
    }
    sign(st);
}

/// What the bar shows: nothing, one is there, one is being put away.
fn sign(st: &mut State) {
    let there = st.sticks.list.as_ref().is_some_and(|l| !l.is_empty());
    st.bar.stick = if !st.sticks.leaving.is_empty() { 2 } else { there as u8 };
}

/// For under the bar's sign.
pub fn tip(st: &State) -> String {
    let names: Vec<&str> = st.sticks.list.iter().flatten().map(|s| s.name.as_str()).collect();
    if !st.sticks.leaving.is_empty() { "still writing".into() } else if names.len() == 1 { format!("eject {}", names[0]) } else { names.join(", ") }
}

fn eject(st: &mut State, drive: &str) {
    let Some(s) = st.sticks.list.iter().flatten().find(|s| s.drive == drive).cloned() else { return };
    if st.sticks.leaving.contains(&s.drive) {
        return;
    }
    st.sticks.leaving.push(s.drive.clone());
    say(st, &s.drive, format!("Ejecting {}", s.name), "Leave it in until the last of it is written".into(), &[], 0, true);
    sign(st);
    if let Some(tell) = TELL.get().cloned() {
        std::thread::spawn(move || {
            let r = match crate::bus::system() {
                Some(c) => futures_lite::future::block_on(away(&c, &s)),
                None => Err(String::new()),
            };
            let _ = tell.send(Fact::Gone(s, r));
        });
    }
}

/// The bar's sign was clicked: the one there is; of several, which.
pub fn click(st: &mut State) {
    let list = st.sticks.list.clone().unwrap_or_default();
    if let [one] = &list[..] {
        return eject(st, &one.drive);
    }
    for s in list {
        say(st, &s.drive, s.name.clone(), String::new(), &[("eject", "Eject"), ("open", "Open")], 10_000, true);
    }
}

/// A button on one of its notifications.
pub fn action(st: &mut State, id: u32, key: &str) -> Vec<Out> {
    let Some(drive) = st.sticks.about.get((id - BASE) as usize).cloned() else { return vec![] };
    let at = st.sticks.list.iter().flatten().find(|s| s.drive == drive).and_then(|s| s.parts.first()).map(|p| p.1.clone());
    match (key, at) {
        ("eject", _) => eject(st, &drive),
        ("open" | "default", Some(at)) => return vec![Out::Spawn(vec!["nautilus".into(), "--new-window".into(), at])],
        _ => {}
    }
    vec![]
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::OwnedValue;

    fn v(x: impl Into<Value<'static>>) -> OwnedValue {
        OwnedValue::try_from(x.into()).unwrap()
    }
    fn p(s: &str) -> OwnedObjectPath {
        OwnedObjectPath::try_from(s.to_string()).unwrap()
    }
    fn props(l: Vec<(&str, OwnedValue)>) -> Props {
        l.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
    }
    fn drive(model: &str, bus: &str) -> HashMap<String, Props> {
        HashMap::from([(format!("{UDISKS}.Drive"), props(vec![("Model", v(model.to_string())), ("Vendor", v("Acme".to_string())), ("ConnectionBus", v(bus.to_string())), ("Removable", v(bus == "usb")), ("CanPowerOff", v(true))]))])
    }
    fn block(drive: &str, label: &str, lock: &str, mounts: &[&str]) -> HashMap<String, Props> {
        let m: Vec<Vec<u8>> = mounts.iter().map(|m| [m.as_bytes(), &[0]].concat()).collect();
        HashMap::from([
            (format!("{UDISKS}.Block"), props(vec![("Drive", v(p(drive).into_inner())), ("IdLabel", v(label.to_string())), ("CryptoBackingDevice", v(p(lock).into_inner()))])),
            (format!("{UDISKS}.Filesystem"), props(vec![("MountPoints", v(m))])),
        ])
    }

    fn there() -> Vec<Stick> {
        sticks(&HashMap::from([
            (p("/d/ssd"), drive("KIOXIA", "")),
            (p("/d/stick"), drive("Fast", "usb")),
            (p("/d/reader"), drive("SD/MMC", "usb")),
            (p("/d/vault"), drive("Vault", "usb")),
            (p("/b/root"), block("/d/ssd", "root", "/", &["/"])),
            (p("/b/s1"), block("/d/stick", "", "/", &["/run/media/me/s1"])),
            (p("/b/s2"), block("/d/stick", "Films", "/", &["/run/media/me/Films"])),
            (p("/b/s3"), block("/d/stick", "Not mounted", "/", &[])),
            (p("/b/card"), block("/d/reader", "", "/", &["/run/media/me/card"])),
            (p("/b/shut"), block("/d/vault", "", "/", &[])),
            (p("/b/open"), block("/", "Papers", "/b/shut", &["/run/media/me/Papers"])),
        ]))
    }

    #[test]
    fn what_can_be_pulled_out_is_known() {
        let s = there();
        assert_eq!(s.iter().map(|s| (s.name.as_str(), s.parts.len(), s.off, s.locks.len())).collect::<Vec<_>>(), [("Memory card", 1, false, 0), ("Films", 2, true, 0), ("Papers", 1, true, 1)]);
        assert_eq!(s[1].parts[0].1, "/run/media/me/s1");
    }

    #[test]
    fn one_that_comes_is_said_and_goes_when_asked() {
        let mut st = State::default();
        let all = there();
        // There since before: nothing is said, but the sign is there.
        heard(&mut st, Fact::There(vec![all[1].clone()]));
        assert_eq!((st.bar.stick, st.sticks.about.len()), (1, 0));
        heard(&mut st, Fact::There(all[1..].to_vec()));
        assert_eq!(st.notifs.get(BASE).map(|n| n.summary.clone()).as_deref(), Some("Papers"));
        // Of two: which. Of one: that.
        click(&mut st);
        assert_eq!((st.sticks.about.len(), st.bar.stick), (2, 1));
        action(&mut st, BASE, "eject");
        assert_eq!((st.bar.stick, st.notifs.get(BASE).unwrap().summary.as_str()), (2, "Ejecting Papers"));
        heard(&mut st, Fact::Gone(all[2].clone(), Err("nvim".into())));
        assert_eq!(st.notifs.get(BASE).unwrap().body, "Still open in nvim");
        heard(&mut st, Fact::There(vec![all[1].clone()]));
        heard(&mut st, Fact::Gone(all[2].clone(), Ok(())));
        assert_eq!((st.bar.stick, st.notifs.get(BASE).unwrap().summary.as_str()), (1, "Papers can be unplugged"));
        heard(&mut st, Fact::There(vec![]));
        assert_eq!(st.bar.stick, 0);
    }
}
