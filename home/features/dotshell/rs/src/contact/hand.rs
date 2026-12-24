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
use std::os::fd::{AsRawFd, OwnedFd};
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering::SeqCst},
    Arc, Condvar, Mutex,
};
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
    /// The one its drops share, and when it was last asked for.
    file: Arc<Mutex<Option<(PathBuf, Instant)>>>,
}

/// Locks so far. A thread that makes a file for a drop looks at it after:
/// what was made across a lock goes again.
static LOCKS: AtomicU64 = AtomicU64::new(0);
/// There may be files of drops.
static MADE: AtomicBool = AtomicBool::new(false);
/// Each picture's file has a folder of its own, so that the name can be the
/// one you will read and still be nobody else's.
static FILES: AtomicU64 = AtomicU64::new(0);

enum Is {
    Coming,
    There(Arc<Vec<u8>>),
    /// It could not be made.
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
        *self.is.lock().unwrap_or_else(|e| e.into_inner()) = data.map_or(Is::Gone, |d| Is::There(Arc::new(d)));
        self.there.notify_all();
    }

    /// A file of it under `dir`, the same each time, for a program that wants
    /// one; `locks` is what LOCKS was when it asked. None: the session has
    /// been locked since, and there is no file.
    fn drop_file(&self, dir: &std::path::Path, locks: u64) -> Option<PathBuf> {
        let data = self.get()?;
        // (Two may ask at once: the second waits until it is whole.)
        let mut file = self.file.lock().unwrap_or_else(|e| e.into_inner());
        let path = match file.take().filter(|f| f.0.exists()) {
            Some((p, _)) => p,
            None => {
                MADE.store(true, SeqCst);
                write(&dir.join(FILES.fetch_add(1, SeqCst).to_string()), &self.name, &data, 0o600).ok()?
            }
        };
        if LOCKS.load(SeqCst) != locks {
            unmake(&path);
            return None;
        }
        *file = Some((path.clone(), Instant::now()));
        Some(path)
    }
}

/// A drop's file and its folder.
fn unmake(path: &std::path::Path) {
    let _ = std::fs::remove_file(path);
    if let Some(d) = path.parent() {
        let _ = std::fs::remove_dir(d);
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

/// A PNG's pixels, RGBA.
pub fn decode(png: &[u8]) -> Option<(Vec<u8>, (u32, u32))> {
    let p = image::load_from_memory_with_format(png, image::ImageFormat::Png).ok()?.to_rgba8();
    let size = (p.width(), p.height());
    Some((p.into_raw(), size))
}

/// Any picture, as every program takes one.
pub fn photo(data: Arc<Vec<u8>>) -> Arc<Png> {
    making(move || match image::guess_format(&data).ok()? {
        image::ImageFormat::Png => Some(data.to_vec()),
        _ => {
            // (The way up it is seen.)
            let pm = crate::messages::whole(&data)?;
            match pm.pixels().iter().all(|p| p.alpha() == 255) {
                true => png(pm.data(), (pm.width(), pm.height())),
                false => pm.encode_png().ok(),
            }
        }
    })
}

pub fn encode(rgba: Arc<Vec<u8>>, size: (u32, u32)) -> Arc<Png> {
    making(move || png(&rgba, size))
}

fn making(make: impl FnOnce() -> Option<Vec<u8>> + Send + 'static) -> Arc<Png> {
    let p = Arc::new(Png { is: Mutex::new(Is::Coming), there: Condvar::new(), name: name("png"), file: Default::default() });
    let q = p.clone();
    let made = std::thread::Builder::new().name("png".into()).spawn(move || q.put(make()));
    if made.is_err() {
        p.put(None);
    }
    p
}

/// As today's tool names them, but for the last word.
pub fn name(ext: &str) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let t = crate::when::local(now);
    format!("{:04}-{:02}-{:02}-{:02}{:02}{:02}_dotshell.{ext}", t.year, t.month + 1, t.day, t.hour, t.min, now.rem_euclid(60))
}

/// Where today's tool saves (hyprshot): HYPRSHOT_DIR, XDG_PICTURES_DIR, the
/// pictures folder of user-dirs.dirs, the home folder.
fn folder(var: impl Fn(&str) -> Option<String>, dirs: Option<String>) -> Option<PathBuf> {
    let var = |k: &str| var(k).filter(|v| !v.is_empty());
    let home = var("HOME")?;
    if let Some(d) = var("HYPRSHOT_DIR").or_else(|| var("XDG_PICTURES_DIR")) {
        return Some(d.into());
    }
    Some(user_dir("XDG_PICTURES_DIR", &home, &dirs.unwrap_or_default()).unwrap_or(home).into())
}

/// One of the folders in user-dirs.dirs.
pub fn user_dir(key: &str, home: &str, dirs: &str) -> Option<String> {
    dirs.lines().rev().find_map(|l| {
        let v = l.trim().strip_prefix(key)?.strip_prefix('=')?.trim_matches('"');
        let v = v.strip_prefix("$HOME").map_or_else(|| v.to_string(), |r| format!("{home}{r}"));
        v.starts_with('/').then_some(v)
    })
}

/// What user-dirs.dirs says.
pub fn user_dirs() -> Option<String> {
    let dirs = std::env::var("XDG_CONFIG_HOME").ok().filter(|s| !s.is_empty()).map(PathBuf::from).or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config")));
    std::fs::read_to_string(dirs?.join("user-dirs.dirs")).ok()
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
pub fn uri(p: &std::path::Path) -> String {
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

/// The files of a text/uri-list, and the first that is none here.
pub fn paths(list: &str) -> (Vec<std::path::PathBuf>, Option<String>) {
    use std::os::unix::ffi::OsStringExt;
    let (mut v, mut not) = (vec![], None);
    for l in list.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        // (file:///x, and with a host's name before that: it is this one.)
        let path = l.strip_prefix("file://").and_then(|p| p.find('/').map(|i| &p[i..]));
        let Some(p) = path else {
            not.get_or_insert_with(|| l.chars().take(60).collect());
            continue;
        };
        let (b, mut out, mut i) = (p.as_bytes(), vec![], 0);
        while i < b.len() {
            let hex = b.get(i + 1..i + 3).filter(|_| b[i] == b'%').and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
            out.push(hex.unwrap_or(b[i]));
            i += if hex.is_some() { 3 } else { 1 };
        }
        v.push(std::ffi::OsString::from_vec(out).into());
    }
    (v, not)
}

/// All of `data` into a pipe whose reader may be slow, or never come.
pub fn pour(fd: OwnedFd, data: &[u8]) {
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
pub fn serve(png: Arc<Png>, mime: String, fd: WritePipe) {
    let locks = LOCKS.load(SeqCst);
    let _ = std::thread::Builder::new().name("give".into()).spawn(move || {
        if mime == URIS {
            if let Some(p) = png.drop_file(&drops(), locks) {
                pour(fd.into(), format!("{}\r\n", uri(&p)).as_bytes());
            }
        } else if let Some(data) = png.get() {
            pour(fd.into(), &data);
        }
    });
}

/// What a print is of, and what is given away of it.
#[derive(Clone)]
pub enum Goods {
    Picture(Arc<Png>),
    /// A film (take/), which has its file.
    File(PathBuf),
}

impl Goods {
    fn mimes(&self, drag: bool) -> &'static [&'static str] {
        match self {
            Goods::Picture(_) if drag => &[PNG, URIS],
            Goods::Picture(_) => &[PNG],
            Goods::File(_) => &[URIS],
        }
    }

    fn serve(&self, mime: String, fd: WritePipe) {
        match self {
            Goods::Picture(p) => serve(p.clone(), mime, fd),
            // (A line, into a pipe.)
            Goods::File(p) => pour(fd.into(), format!("{}\r\n", uri(p)).as_bytes()),
        }
    }
}

/// What tells a clipboard's history to leave something out.
pub const HUSH: &str = "x-kde-passwordManagerHint";

/// What we put on the clipboard, while we own it.
pub enum Copied {
    Text(String),
    Secret(crate::join::Secret),
    Goods(Goods),
}

/// The print in the pointer's hand.
pub struct Lift {
    source: DragSource,
    /// Kept for as long as it is shown.
    _icon: Surface,
    goods: Goods,
    /// Let go of over a program that takes it.
    pub dropped: bool,
}

impl App {
    pub fn can_copy(&self) -> bool {
        self.clipboard.is_some() && self.data_device.is_some()
    }

    /// The picture is what one pastes now.
    pub fn copy_picture(&mut self, png: Arc<Png>) {
        self.copy_goods(Goods::Picture(png));
    }

    pub fn copy_goods(&mut self, goods: Goods) {
        let (Some(m), Some(dd)) = (self.clipboard.as_ref(), self.data_device.as_ref()) else { return };
        let source = m.create_copy_paste_source(&self.qh, goods.mimes(false).iter().copied());
        source.set_selection(dd, self.serial);
        self.copied = Some((source, Copied::Goods(goods)));
    }
}

/// The program that pastes, or that it is dropped on, reads.
pub fn send(app: &mut App, source: &WlDataSource, mime: String, mut fd: WritePipe) {
    match &app.copied {
        // Small text goes into an empty pipe at once, whoever reads it; more
        // would wait for that here.
        Some((s, Copied::Text(t))) if s.inner() == source && t.len() > 4096 => {
            let t = t.clone();
            let _ = std::thread::Builder::new().name("give".into()).spawn(move || pour(fd.into(), t.as_bytes()));
        }
        Some((s, Copied::Text(t))) if s.inner() == source => {
            let _ = fd.write_all(t.as_bytes());
        }
        Some((s, Copied::Secret(pw))) if s.inner() == source => {
            let _ = fd.write_all(if mime == HUSH { b"secret" } else { pw.0.as_bytes() });
        }
        Some((s, Copied::Goods(g))) if s.inner() == source => g.serve(mime, fd),
        _ => {
            let Some(goods) = app.lift.iter().chain(&app.given).find(|l| l.source.inner() == source).map(|l| l.goods.clone()) else { return };
            if let (true, Goods::Picture(png)) = (mime == URIS, &goods) {
                // Whether it then takes the file or not.
                expire(app, png.file.clone());
            }
            goods.serve(mime, fd);
        }
    }
}

/// A drop's file goes KEEP after it was last asked for: programs read it when
/// they get to it.
fn expire(app: &App, file: Arc<Mutex<Option<(PathBuf, Instant)>>>) {
    let _ = app.lp.insert_source(Timer::from_duration(KEEP), move |_, _, _: &mut App| {
        let mut f = file.lock().unwrap_or_else(|e| e.into_inner());
        match f.as_ref().map(|f| KEEP.saturating_sub(f.1.elapsed())) {
            Some(left) if !left.is_zero() => TimeoutAction::ToDuration(left),
            _ => {
                if let Some((p, _)) = f.take() {
                    unmake(&p);
                }
                TimeoutAction::Drop
            }
        }
    });
}

/// Picked up, by this point of its card.
pub fn lift(app: &mut App, grip: (f32, f32)) {
    let now = Instant::now();
    // (Not one that is still being made.)
    if app.st.contact.print.as_ref().is_some_and(|p| p.works() || p.owes()) {
        return;
    }
    let Some(goods) = app.png.clone().filter(|_| app.lift.is_none()) else { return };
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
    let source = m.create_drag_and_drop_source(&app.qh, goods.mimes(true).iter().copied(), DndAction::Copy);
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
    app.lift = Some(Lift { source, _icon: icon, goods, dropped: false });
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
    app.given.retain(|l| l.source.inner() != source);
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
    if let Some(l) = app.lift.as_mut() {
        l.dropped = true;
    }
    let id = source.id();
    let _ = app.lp.insert_source(Timer::from_duration(MUTE), move |_, _, app: &mut App| {
        app.given.retain(|l| l.source.inner().id() != id);
        if app.lift.as_ref().is_some_and(|l| l.source.inner().id() == id) {
            finished(app, None);
        }
        TimeoutAction::Drop
    });
}

/// Another shot is wanted while a program still takes its time with what was
/// dropped on it: the print is no more, the program gets it all the same.
pub fn set_aside(app: &mut App) {
    app.given.extend(app.lift.take());
    super::end(app);
}

/// The program has it: the print is where it was going.
pub fn finished(app: &mut App, source: Option<&WlDataSource>) {
    if let Some(s) = source {
        app.given.retain(|l| l.source.inner() != s);
    }
    if source.is_some_and(|s| !holds(app, s)) {
        return;
    }
    if app.lift.take().is_some() {
        super::end(app);
    }
}

/// Clicked: a file, where today's tool puts them. (A film has one: that is
/// what one pastes now.)
pub fn save(app: &mut App) {
    if app.st.contact.print.as_ref().is_some_and(|p| p.works()) {
        return;
    }
    if app.st.contact.print.as_ref().is_some_and(|p| p.owes()) {
        return crate::bench::film::write::again(app);
    }
    let png = match app.png.clone() {
        Some(Goods::Picture(p)) => p,
        Some(file) => {
            app.copy_goods(file);
            if let Some(p) = app.st.contact.print.as_mut() {
                p.saved = Saved::Yes(Instant::now());
            }
            return app.dirty_kind(crate::app::Kind::Print);
        }
        None => return,
    };
    let of = png.clone();
    let (tx, rx) = channel::channel::<bool>();
    let _ = std::thread::Builder::new().name("save".into()).spawn(move || {
        let done = folder(|k| std::env::var(k).ok(), user_dirs()).zip(png.get()).map(|(dir, data)| write(&dir, &png.name, &data, 0o666));
        if let Some(Err(e)) = &done {
            eprintln!("dotshell: the screenshot was not saved: {e}");
        }
        let _ = tx.send(matches!(done, Some(Ok(_))));
    });
    let _ = app.lp.insert_source(rx, move |ev, _, app: &mut App| {
        // (Another print by now.)
        if !matches!(&app.png, Some(Goods::Picture(p)) if Arc::ptr_eq(p, &of)) {
            return;
        }
        if let (channel::Event::Msg(ok), Some(p)) = (ev, app.st.contact.print.as_mut()) {
            p.saved = if ok { Saved::Yes(Instant::now()) } else { Saved::Failed };
            app.dirty_kind(crate::app::Kind::Print);
        }
    });
}

/// Held down: the picture is thrown away. It has no file; what there is of it
/// is on the clipboard, if nothing was copied since, and in its history.
pub fn toss(app: &mut App) {
    let mut of: Vec<Arc<Png>> = app.negative.take().into_iter().collect();
    if let Some(Goods::Picture(p)) = app.png.take() {
        of.push(p);
    }
    if matches!(&app.copied, Some((_, Copied::Goods(Goods::Picture(p)))) if of.iter().any(|o| Arc::ptr_eq(o, p))) {
        app.copied = None;
    }
    if let Some(p) = app.st.contact.print.as_mut() {
        p.leave(Instant::now(), false);
    }
    app.dirty_kind(crate::app::Kind::Print);
    let _ = std::thread::Builder::new().name("forget".into()).spawn(move || {
        let of: Vec<_> = of.iter().filter_map(|p| p.get()).collect();
        crate::launcher::service::forget(&of);
        // (The history may have been reading it just now.)
        std::thread::sleep(Duration::from_millis(700));
        crate::launcher::service::forget(&of);
    });
}

/// Whether there is still a print to be had, or a file of one.
pub fn any(app: &App) -> bool {
    app.png.is_some() || app.lift.is_some() || !app.given.is_empty() || MADE.load(SeqCst)
}

/// The lock: the print is no more, nor are the files of its drops. (What was
/// copied stays copied, as text does: the clipboard's history has it too, and
/// nobody can paste on the lock.)
pub fn purge(app: &mut App) {
    // (The clipboard has the same picture: only let go of here.)
    app.png = None;
    app.negative = None;
    app.lift = None;
    app.given.clear();
    // (Before the files go: a thread that makes one now sees it, or its file
    // is among them.)
    LOCKS.fetch_add(1, SeqCst);
    MADE.store(false, SeqCst);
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
        let (v, not) = paths("# a list\r\nfile:///run/a%20b/%C3%A9%231.png\r\nfile://host/x%zz.mp4\nhttps://a.b/c.mp4\r\n\r\n");
        assert_eq!((v, not), (vec!["/run/a b/\u{e9}#1.png".into(), "/x%zz.mp4".into()], Some("https://a.b/c.mp4".into())));
        assert_eq!(paths("file://\0garbage\n%"), (vec![], Some("file://\0garbage".into())));
    }

    #[test]
    fn a_drops_file_is_its_own_and_none_outlives_a_lock() {
        let dir = std::env::temp_dir().join(format!("dotshell-drops-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let made = |v: u8| Png { is: Mutex::new(Is::There(Arc::new(vec![v; 9]))), there: Condvar::new(), name: "same.png".into(), file: Default::default() };
        let (a, b, locks) = (made(1), made(2), LOCKS.load(SeqCst));
        // Two of the same second.
        let (pa, pb) = (a.drop_file(&dir, locks).unwrap(), b.drop_file(&dir, locks).unwrap());
        assert!(pa != pb && pa.ends_with("same.png") && pb.ends_with("same.png"));
        assert_eq!((std::fs::read(&pa).unwrap()[0], std::fs::read(&pb).unwrap()[0]), (1, 2));
        // Asked again, it is the one it was.
        assert_eq!(a.drop_file(&dir, locks).unwrap(), pa);
        // The lock, and then a thread that was still at it: nothing is left.
        LOCKS.fetch_add(1, SeqCst);
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(a.drop_file(&dir, locks).is_none() && b.drop_file(&dir, locks).is_none());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_png_is_the_picture_and_whoever_waits_hears() {
        let rgba: Vec<u8> = (0..31 * 17u32).flat_map(|i| [i as u8, (i / 3) as u8, (i * 7) as u8, 255]).collect();
        let p = encode(Arc::new(rgba.clone()), (31, 17));
        let back = image::load_from_memory(&p.get().unwrap()).unwrap().to_rgba8();
        assert_eq!((back.width(), back.height()), (31, 17));
        assert_eq!(back.as_raw(), &rgba);
        let n = &p.name;
        assert!(n.len() == "2026-12-04-162100_dotshell.png".len() && n.ends_with("_dotshell.png"), "{n}");
        // It could not be made: whoever waits is told.
        let p = Arc::new(Png { is: Mutex::new(Is::Coming), there: Condvar::new(), name: String::new(), file: Default::default() });
        let q = p.clone();
        let waits = std::thread::spawn(move || q.get().is_none());
        p.put(None);
        assert!(waits.join().unwrap() && p.get().is_none());
    }
}
