// How bright a monitor is, asked and told over the wire its picture comes by
// (DDC/CI, the thing its own buttons change). A television mostly has none of
// it: then nothing is offered.
use crate::app::App;
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::time::Duration;

const BRIGHTNESS: u8 = 0x10;
const SLAVE: libc::c_ulong = 0x0703;

/// The bus of the output called `name`: /sys/class/drm/card1-HDMI-A-1/ddc, or
/// for a DisplayPort the one inside.
fn bus(name: &str) -> Option<File> {
    let card = std::fs::read_dir("/sys/class/drm").ok()?.flatten().find(|e| e.file_name().to_string_lossy().split_once('-').is_some_and(|(_, n)| n == name))?.path();
    let of = |p: &std::path::Path| p.file_name().map(|n| n.to_string_lossy().to_string()).filter(|n| n.starts_with("i2c-"));
    let inside = || std::fs::read_dir(&card).ok()?.flatten().find_map(|e| of(&e.path()));
    let dev = inside().or_else(|| std::fs::canonicalize(card.join("ddc")).ok().and_then(|p| of(&p)))?;
    let f = File::options().read(true).write(true).open(format!("/dev/{dev}")).ok()?;
    // SAFETY: a plain number to a descriptor we own.
    (unsafe { libc::ioctl(f.as_raw_fd(), SLAVE, 0x37) } == 0).then_some(f)
}

/// What is sent: how much of it, and at the end all of it folded together.
fn packed(body: &[u8]) -> Vec<u8> {
    let mut out = vec![0x51, 0x80 | body.len() as u8];
    out.extend(body);
    out.push(out.iter().fold(0x6E, |a, b| a ^ b));
    out
}

/// An answer about it: (now, most).
fn answer(b: &[u8]) -> Option<(u16, u16)> {
    let [0x6E, 0x88, 0x02, 0, BRIGHTNESS, _, mh, ml, h, l, sum] = *b.first_chunk::<11>()? else { return None };
    let most = u16::from_be_bytes([mh, ml]);
    (b[..10].iter().fold(0x50, |a, b| a ^ b) == sum && most > 0).then_some((u16::from_be_bytes([h, l]), most))
}

fn get(f: &mut File) -> Option<(u16, u16)> {
    // (Some do not hear the first one.)
    for _ in 0..3 {
        f.write_all(&packed(&[0x01, BRIGHTNESS])).ok()?;
        std::thread::sleep(Duration::from_millis(50));
        let mut b = [0u8; 11];
        if f.read_exact(&mut b).is_ok() {
            if let Some(a) = answer(&b) {
                return Some(a);
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    None
}

/// Asks every monitor there is; what they say comes with the next frame.
pub fn ask(app: &mut App) {
    ask_then(app, |_| {})
}

fn ask_then(app: &mut App, then: impl Fn(&mut App) + 'static) {
    let names: Vec<String> = app.st.displays.others.iter().filter(|s| s.on).map(|s| s.name.clone()).collect();
    if names.is_empty() {
        return then(app);
    }
    let (tx, rx) = smithay_client_toolkit::reexports::calloop::channel::channel();
    std::thread::spawn(move || {
        for n in names {
            if let Some((now, most)) = bus(&n).and_then(|mut f| get(&mut f)) {
                let _ = tx.send((n, now as f32 / most as f32));
            }
        }
    });
    use smithay_client_toolkit::reexports::calloop::channel::Event;
    let _ = app.lp.insert_source(rx, move |ev, _, app: &mut App| match ev {
        Event::Msg((n, v)) => {
            app.st.displays.light.insert(n, v);
            app.dirty_all();
        }
        // (They all had their say.)
        Event::Closed => then(app),
    });
}

/// So bright. Dragged, there is a new one every frame, and a monitor takes 50 ms
/// to think about each: only the last one counts.
pub fn set(app: &mut App, name: &str, to: f32) {
    use std::sync::{mpsc, OnceLock};
    static TX: OnceLock<std::sync::Mutex<mpsc::Sender<(String, f32)>>> = OnceLock::new();
    let tx = TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<(String, f32)>();
        std::thread::spawn(move || {
            while let Ok(mut one) = rx.recv() {
                while let Ok(newer) = rx.try_recv() {
                    one = newer;
                }
                if let Some(mut f) = bus(&one.0) {
                    let most = get(&mut f).map_or(100, |a| a.1);
                    let v = ((one.1.clamp(0.0, 1.0) * most as f32).round() as u16).to_be_bytes();
                    let _ = f.write_all(&packed(&[0x03, BRIGHTNESS, v[0], v[1]]));
                    std::thread::sleep(Duration::from_millis(60));
                }
            }
        });
        std::sync::Mutex::new(tx)
    });
    app.st.displays.light.insert(name.to_string(), to.clamp(0.0, 1.0));
    if let Ok(tx) = tx.lock() {
        let _ = tx.send((name.to_string(), to));
    }
    app.dirty_all();
}

/// A brightness key, for the monitor there is to see.
pub fn by_key(app: &mut App, up: bool) {
    let Some(name) = app.st.displays.alone().map(|s| s.name.clone()) else { return };
    let Some(now) = app.st.displays.light.get(&name).copied() else {
        // It has not said yet: then the key counts once it has.
        if !std::mem::replace(&mut app.st.displays.asking, true) {
            ask_then(app, move |app| {
                app.st.displays.asking = false;
                if app.st.displays.light.contains_key(&name) {
                    by_key(app, up);
                } else {
                    crate::tip::say(app, "This screen’s brightness can’t be set from here");
                }
            });
        }
        return;
    };
    let to = (now + if up { 0.05 } else { -0.05 }).clamp(0.0, 1.0);
    set(app, &name, to);
    crate::osd::show(app, crate::osd::What::Brightness, to, false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_said_the_way_monitors_say_it() {
        // (From the standard: asking for the brightness.)
        assert_eq!(packed(&[0x01, 0x10]), [0x51, 0x82, 0x01, 0x10, 0xAC]);
        assert_eq!(packed(&[0x03, 0x10, 0x00, 0x32]), [0x51, 0x84, 0x03, 0x10, 0x00, 0x32, 0x9A]);
        let mut a = vec![0x6E, 0x88, 0x02, 0x00, 0x10, 0x00, 0x00, 0x64, 0x00, 0x32];
        a.push(a.iter().fold(0x50, |a, b| a ^ b));
        assert_eq!(answer(&a), Some((50, 100)));
        a[9] = 0x33;
        assert_eq!(answer(&a), None, "a mistake on the way");
        assert_eq!(answer(&[0x6E, 0x80]), None);
    }
}
