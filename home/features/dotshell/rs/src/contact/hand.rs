// What is given away of a picture: its PNG on the clipboard, the print
// dragged into another program, a file when it is clicked.
//
// The PNG is made in a thread of its own; whoever asks for it before it is
// done gets it then, from another thread, so a slow reader never holds up
// the shell. No file is written unless the print is clicked, or dropped on a
// program that wants a file rather than a picture: that one is in the
// runtime directory (memory), for as long as a program may take to read it.
use super::Saved;
use crate::app::App;
use smithay_client_toolkit::{
    compositor::Surface,
    data_device_manager::data_source::DragSource,
    data_device_manager::WritePipe,
    reexports::{
        calloop::{
            channel,
            timer::{TimeoutAction, Timer},
        },
        client::{
            protocol::{wl_data_device_manager::DndAction, wl_data_source::WlDataSource, wl_shm},
            Proxy,
        },
    },
    shell::WaylandSurface,
};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

pub const PNG: &str = "image/png";
pub const URIS: &str = "text/uri-list";
/// A dropped file is read when the program gets to it (a browser, as the
/// form is sent).
const KEEP: Duration = Duration::from_secs(600);
/// Dropped, and then not a word.
const MUTE: Duration = Duration::from_secs(10);

/// A PNG that may still be in the making.
pub struct Png {
    is: Mutex<Is>,
    there: Condvar,
    /// The name a file of it gets.
    name: String,
}

enum Is {
    Coming,
    There(Arc<Vec<u8>>),
    /// The session locked, or it could not be made.
    Gone,
}

impl Png {
    /// Waits for it.
    pub fn get(&self) -> Option<Arc<Vec<u8>>> {
        let mut is = self.is.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            match &*is {
                Is::There(d) => return Some(d.clone()),
                Is::Gone => return None,
                Is::Coming => is = self.there.wait(is).unwrap_or_else(|e| e.into_inner()),
            }
        }
    }

    fn put(&self, data: Option<Vec<u8>>) {
        let mut is = self.is.lock().unwrap_or_else(|e| e.into_inner());
        // (Forgotten meanwhile: it stays so.)
        if matches!(*is, Is::Coming) {
            *is = data.map_or(Is::Gone, |d| Is::There(Arc::new(d)));
        }
        self.there.notify_all();
    }

    fn forget(&self) {
        *self.is.lock().unwrap_or_else(|e| e.into_inner()) = Is::Gone;
        self.there.notify_all();
    }
}

/// RGBA, solid, to PNG.
fn png(rgba: &[u8], (w, h): (u32, u32)) -> Option<Vec<u8>> {
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};
    use image::ImageEncoder;
    let rgb: Vec<u8> = rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
    let mut out = vec![];
    PngEncoder::new_with_quality(&mut out, CompressionType::Fast, FilterType::Adaptive).write_image(&rgb, w, h, image::ExtendedColorType::Rgb8).ok()?;
    Some(out)
}

pub fn encode(rgba: Arc<Vec<u8>>, size: (u32, u32)) -> Arc<Png> {
    let p = Arc::new(Png { is: Mutex::new(Is::Coming), there: Condvar::new(), name: name() });
    let q = p.clone();
    let made = std::thread::Builder::new().name("png".into()).spawn(move || q.put(png(&rgba, size)));
    if made.is_err() {
        p.put(None);
    }
    p
}

/// As today's tool names them, but for the last word.
fn name() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let t = crate::when::local(now);
    format!("{:04}-{:02}-{:02}-{:02}{:02}{:02}_dotshell.png", t.year, t.month + 1, t.day, t.hour, t.min, now.rem_euclid(60))
}

/// Where today's tool saves (hyprshot): HYPRSHOT_DIR, XDG_PICTURES_DIR, the
/// pictures folder of user-dirs.dirs, the home folder.
fn folder(var: impl Fn(&str) -> Option<String>, dirs: Option<String>) -> Option<PathBuf> {
    let var = |k: &str| var(k).filter(|v| !v.is_empty());
    let home = var("HOME")?;
    if let Some(d) = var("HYPRSHOT_DIR").or_else(|| var("XDG_PICTURES_DIR")) {
        return Some(d.into());
    }
    let named = dirs.unwrap_or_default().lines().rev().find_map(|l| {
        let v = l.trim().strip_prefix("XDG_PICTURES_DIR=")?.trim_matches('"');
        let v = v.strip_prefix("$HOME").map_or_else(|| v.to_string(), |r| format!("{home}{r}"));
        v.starts_with('/').then_some(v)
    });
    Some(named.unwrap_or(home).into())
}

/// Into a file nobody had, with these permissions at most.
fn write(dir: &std::path::Path, name: &str, data: &[u8], mode: u32) -> std::io::Result<PathBuf> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::create_dir_all(dir)?;
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, "png"));
    for n in 1..1000 {
        let path = dir.join(if n == 1 { name.to_string() } else { format!("{stem}-{n}.{ext}") });
        match std::fs::OpenOptions::new().write(true).create_new(true).mode(mode).open(&path) {
            Ok(mut f) => {
                return match f.write_all(data) {
                    Ok(()) => Ok(path),
                    // A full disk leaves no half picture behind.
                    Err(e) => {
                        let _ = std::fs::remove_file(&path);
                        Err(e)
                    }
                };
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::ErrorKind::AlreadyExists.into())
}

/// The files drops needed.
fn drops() -> PathBuf {
    let p = crate::ipc::path();
    p.with_extension("prints")
}

/// None are left from before.
pub fn wipe() {
    let _ = std::fs::remove_dir_all(drops());
}

/// A path as a file:// address.
fn uri(p: &std::path::Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut s = String::from("file://");
    for &b in p.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
            s.push(b as char);
        } else {
            s += &format!("%{b:02X}");
        }
    }
    s
}

/// All of `data` into a pipe whose reader may be slow, or never come.
fn pour(fd: WritePipe, data: &[u8]) {
    use std::os::fd::{AsRawFd, OwnedFd};
    let fd: OwnedFd = fd.into();
    let raw = fd.as_raw_fd();
    let mut at = 0;
    unsafe {
        let flags = libc::fcntl(raw, libc::F_GETFL);
        libc::fcntl(raw, libc::F_SETFL, flags | libc::O_NONBLOCK);
        while at < data.len() {
            let mut p = libc::pollfd { fd: raw, events: libc::POLLOUT, revents: 0 };
            if libc::poll(&mut p, 1, 10_000) <= 0 {
                return;
            }
            let n = libc::write(raw, data[at..].as_ptr() as *const _, data.len() - at);
            if n > 0 {
                at += n as usize;
            } else if !matches!(std::io::Error::last_os_error().kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted) {
                return;
            }
        }
    }
}

/// Somebody reads the picture, as `mime`.
fn serve(png: Arc<Png>, mime: String, fd: WritePipe) {
    let _ = std::thread::Builder::new().name("give".into()).spawn(move || {
        let Some(data) = png.get() else { return };
        if mime == URIS {
            let dir = drops();
            // The same file each time it is asked for.
            let path = dir.join(&png.name);
            let path = if path.exists() { Ok(path) } else { write(&dir, &png.name, &data, 0o600) };
            if let Ok(p) = path {
                // (The session locked in the meantime.)
                if png.get().is_none() {
                    let _ = std::fs::remove_file(&p);
                    return;
                }
                pour(fd, format!("{}\r\n", uri(&p)).as_bytes());
            }
        } else {
            pour(fd, &data);
        }
    });
}

/// What we put on the clipboard, while we own it.
pub enum Copied {
    Text(String),
    Picture(Arc<Png>),
}

/// The print in the pointer's hand.
pub struct Lift {
    source: DragSource,
    /// Kept for as long as it is shown.
    _icon: Surface,
    png: Arc<Png>,
}

impl App {
    pub fn can_copy(&self) -> bool {
        self.clipboard.is_some() && self.data_device.is_some()
    }

    /// The picture is what one pastes now.
    pub fn copy_picture(&mut self, png: Arc<Png>) {
        let (Some(m), Some(dd)) = (self.clipboard.as_ref(), self.data_device.as_ref()) else { return };
        let source = m.create_copy_paste_source(&self.qh, [PNG]);
        source.set_selection(dd, self.serial);
        self.copied = Some((source, Copied::Picture(png)));
    }
}

/// The program that pastes, or that it is dropped on, reads.
pub fn send(app: &mut App, source: &WlDataSource, mime: String, mut fd: WritePipe) {
    match &app.copied {
        // Small text; a blocking write to the reader's pipe is fine.
        Some((s, Copied::Text(t))) if s.inner() == source => {
            let _ = fd.write_all(t.as_bytes());
        }
        Some((s, Copied::Picture(p))) if s.inner() == source => serve(p.clone(), mime, fd),
        _ => {
            if let Some(l) = app.lift.as_ref().filter(|l| l.source.inner() == source) {
                serve(l.png.clone(), mime, fd);
            }
        }
    }
}

/// Picked up, by this point of its card.
pub fn lift(app: &mut App, grip: (f32, f32)) {
    let now = Instant::now();
    let Some(png) = app.png.clone().filter(|_| app.lift.is_none()) else { return };
    let (Some(m), Some(dd)) = (app.clipboard.as_ref(), app.data_device.as_ref()) else { return };
    let Some(p) = app.st.contact.print.as_mut() else { return };
    let Some(origin) = app.wins.iter().find(|w| w.kind == crate::app::Kind::Print).map(|w| w.layer.wl_surface().clone()) else { return };
    let Some((pic, off)) = p.icon(grip) else { return };
    let Ok(icon) = Surface::new(&app.compositor, &app.qh) else { return };
    let (w, h) = (pic.width() as i32, pic.height() as i32);
    let Ok((buffer, canvas)) = app.pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888) else { return };
    for (d, s) in canvas.chunks_exact_mut(4).zip(pic.data().chunks_exact(4)) {
        d.copy_from_slice(&[s[2], s[1], s[0], s[3]]);
    }
    // (This says the actions, once; saying them again is an error.)
    let source = m.create_drag_and_drop_source(&app.qh, [PNG, URIS], DndAction::Copy);
    source.start_drag(dd, &origin, Some(icon.wl_surface()), app.serial);
    let s = icon.wl_surface();
    if buffer.attach_to(s).is_ok() {
        if s.version() >= 5 {
            s.offset(off.0, off.1);
        }
        s.damage_buffer(0, 0, w, h);
        s.commit();
    }
    p.lift(true, now);
    app.lift = Some(Lift { source, _icon: icon, png });
    app.dirty_kind(crate::app::Kind::Print);
}

fn holds(app: &App, source: &WlDataSource) -> bool {
    app.lift.as_ref().is_some_and(|l| l.source.inner() == source)
}

/// Nobody wants what this offers any more.
pub fn cancelled(app: &mut App, source: &WlDataSource) {
    // Someone else owns the clipboard now.
    if app.copied.as_ref().is_some_and(|(s, _)| s.inner() == source) {
        app.copied = None;
    }
    if !holds(app, source) {
        return;
    }
    // (An X11 program says that it has it, and then this: by then it is no
    // longer held.)
    app.lift = None;
    back(app);
}

/// It was not taken: there it is again.
fn back(app: &mut App) {
    if let Some(p) = app.st.contact.print.as_mut() {
        p.lift(false, Instant::now());
    }
    app.dirty_kind(crate::app::Kind::Print);
}

/// Let go of over a program that takes it, which reads it now.
pub fn dropped(app: &mut App, source: &WlDataSource) {
    if !holds(app, source) {
        return;
    }
    let id = source.id();
    let _ = app.lp.insert_source(Timer::from_duration(MUTE), move |_, _, app: &mut App| {
        if app.lift.as_ref().is_some_and(|l| l.source.inner().id() == id) {
            finished(app, None);
        }
        TimeoutAction::Drop
    });
}

/// The program has it: the print is where it was going.
pub fn finished(app: &mut App, source: Option<&WlDataSource>) {
    if source.is_some_and(|s| !holds(app, s)) {
        return;
    }
    let Some(l) = app.lift.take() else { return };
    let file = drops().join(&l.png.name);
    drop(l);
    super::end(app);
    // A file made for it goes later: programs read it when they get to it.
    let _ = app.lp.insert_source(Timer::from_duration(KEEP), move |_, _, _: &mut App| {
        let _ = std::fs::remove_file(&file);
        TimeoutAction::Drop
    });
}

/// Clicked: a file, where today's tool puts them.
pub fn save(app: &mut App) {
    let Some(png) = app.png.clone() else { return };
    let of = png.clone();
    let (tx, rx) = channel::channel::<bool>();
    let _ = std::thread::Builder::new().name("save".into()).spawn(move || {
        let dirs = std::env::var("XDG_CONFIG_HOME").ok().filter(|s| !s.is_empty()).map(PathBuf::from).or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config")));
        let dirs = dirs.and_then(|d| std::fs::read_to_string(d.join("user-dirs.dirs")).ok());
        let done = folder(|k| std::env::var(k).ok(), dirs).zip(png.get()).map(|(dir, data)| write(&dir, &png.name, &data, 0o666));
        if let Some(Err(e)) = &done {
            eprintln!("dotshell: the screenshot was not saved: {e}");
        }
        let _ = tx.send(matches!(done, Some(Ok(_))));
    });
    let _ = app.lp.insert_source(rx, move |ev, _, app: &mut App| {
        // (Another print by now.)
        if !app.png.as_ref().is_some_and(|p| Arc::ptr_eq(p, &of)) {
            return;
        }
        if let (channel::Event::Msg(ok), Some(p)) = (ev, app.st.contact.print.as_mut()) {
            p.saved = if ok { Saved::Yes(Instant::now()) } else { Saved::Failed };
            app.dirty_kind(crate::app::Kind::Print);
        }
    });
}

/// Whether any picture is still here to be had.
pub fn any(app: &App) -> bool {
    app.png.is_some() || app.lift.is_some() || matches!(app.copied, Some((_, Copied::Picture(_))))
}

/// The lock: nothing is kept, and nothing given.
pub fn purge(app: &mut App) {
    if let Some(p) = app.png.take() {
        p.forget();
    }
    if let Some(l) = app.lift.take() {
        l.png.forget();
    }
    if let Some((_, Copied::Picture(p))) = &app.copied {
        p.forget();
        // (Dropping its source takes it off the clipboard.)
        app.copied = None;
    }
    if drops().exists() {
        wipe();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_where_the_other_tool_does() {
        let at = |vars: &[(&str, &str)], dirs: Option<&str>| {
            let vars: Vec<(String, String)> = vars.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
            folder(move |k| vars.iter().find(|v| v.0 == k).map(|v| v.1.clone()), dirs.map(String::from)).map(|p| p.display().to_string())
        };
        let home = ("HOME", "/h");
        let dirs = "# made by xdg-user-dirs-update\nXDG_DESKTOP_DIR=\"$HOME/Desktop\"\nXDG_PICTURES_DIR=\"$HOME/My Pictures\"\n";
        assert_eq!(at(&[home, ("HYPRSHOT_DIR", "/a"), ("XDG_PICTURES_DIR", "/b")], Some(dirs)).unwrap(), "/a");
        assert_eq!(at(&[home, ("HYPRSHOT_DIR", ""), ("XDG_PICTURES_DIR", "/b")], Some(dirs)).unwrap(), "/b");
        assert_eq!(at(&[home], Some(dirs)).unwrap(), "/h/My Pictures");
        assert_eq!(at(&[home], Some("XDG_PICTURES_DIR=\"/mnt/p\"")).unwrap(), "/mnt/p");
        assert_eq!(at(&[home], None).unwrap(), "/h");
        assert_eq!(at(&[], None), None);
    }

    #[test]
    fn a_file_is_never_written_over() {
        let dir = std::env::temp_dir().join(format!("dotshell-contact-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let a = write(&dir.join("new"), "x.png", b"one", 0o600).unwrap();
        let b = write(&dir.join("new"), "x.png", b"two", 0o600).unwrap();
        assert!(a.ends_with("x.png") && b.ends_with("x-2.png"));
        assert_eq!(std::fs::read(&a).unwrap(), b"one");
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&a).unwrap().permissions().mode() & 0o777, 0o600);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(uri(std::path::Path::new("/run/a b/\u{e9}#1.png")), "file:///run/a%20b/%C3%A9%231.png");
    }

    #[test]
    fn the_png_is_the_picture_and_the_lock_forgets_it() {
        let rgba: Vec<u8> = (0..31 * 17u32).flat_map(|i| [i as u8, (i / 3) as u8, (i * 7) as u8, 255]).collect();
        let p = encode(Arc::new(rgba.clone()), (31, 17));
        let back = image::load_from_memory(&p.get().unwrap()).unwrap().to_rgba8();
        assert_eq!((back.width(), back.height()), (31, 17));
        assert_eq!(back.as_raw(), &rgba);
        let n = &p.name;
        assert!(n.len() == "2026-12-04-162100_dotshell.png".len() && n.ends_with("_dotshell.png"), "{n}");
        p.forget();
        assert!(p.get().is_none());
        // Locked while it is made: whoever waits is told, and it stays gone.
        let p = Arc::new(Png { is: Mutex::new(Is::Coming), there: Condvar::new(), name: String::new() });
        let q = p.clone();
        let waits = std::thread::spawn(move || q.get().is_none());
        p.forget();
        p.put(Some(vec![1]));
        assert!(waits.join().unwrap() && p.get().is_none());
    }
}
