// Done: the pieces become a film of their own beside the first one, which is
// left as it is.
//
// The file has no name until all of it is there (O_TMPFILE): whatever ends
// the writing, the shell's own end too, the disk has nothing of it. It is
// encoded on the GPU, or on the processor where that does not work.
//
// The print is back in its corner meanwhile, and its holes say how far it
// is. When there is a file that is what one pastes, if the print is still
// there; if it is not, a line says where the film is. Thrown away while it
// is being written, the print takes only the writing with it: the film that
// was cut stays. Put away meanwhile, the bar says how far it is, and a
// click there ends it.
use super::eyes::Kid;
use super::graph;
use super::pieces::{Piece, RATE};
use super::reel::Reel;
use super::Order;
use crate::app::{App, Kind};
use crate::contact::hand::{Copied, Goods};
use crate::contact::print::Works;
use crate::contact::Saved;
use crate::state::State;
use crate::take::{self, child};
use smithay_client_toolkit::reexports::calloop::channel;
use std::io::{BufRead, BufReader};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::Arc;
use std::time::Instant;
use tiny_skia::Pixmap;

const GPU: &str = "/dev/dri/renderD128";
/// So much is left free on the disk.
const ROOM: u64 = 64 << 20;

#[derive(Clone, PartialEq, Debug)]
pub enum Fails {
    /// It was called off.
    Off,
    Full,
    /// One of its films is not there any more, or is another.
    Gone(String),
    Not,
}

/// Where it is until it has a name.
struct File {
    fd: std::fs::File,
    /// Where the disk knows no files without one.
    named: Option<PathBuf>,
}

impl File {
    fn new(dir: &Path) -> std::io::Result<File> {
        let open = |o: &mut std::fs::OpenOptions, p: &Path| o.read(true).write(true).mode(0o666).open(p);
        if let Ok(fd) = open(std::fs::OpenOptions::new().custom_flags(libc::O_TMPFILE), dir) {
            return Ok(File { fd, named: None });
        }
        static HAD: AtomicU32 = AtomicU32::new(0);
        let p = dir.join(format!(".dotshell-{}-{}.part", std::process::id(), HAD.fetch_add(1, Relaxed)));
        let fd = open(std::fs::OpenOptions::new().create_new(true), &p)?;
        Ok(File { fd, named: Some(p) })
    }

    /// The first of these names that nobody has is its own.
    fn name(mut self, names: impl Iterator<Item = PathBuf>) -> std::io::Result<PathBuf> {
        for n in names {
            let done = match &self.named {
                Some(p) => std::fs::hard_link(p, &n),
                None => {
                    let c = |p: &[u8]| std::ffi::CString::new(p).map_err(std::io::Error::from);
                    let (from, to) = (c(format!("/proc/self/fd/{}", self.fd.as_raw_fd()).as_bytes())?, c(n.as_os_str().as_bytes())?);
                    match unsafe { libc::linkat(libc::AT_FDCWD, from.as_ptr(), libc::AT_FDCWD, to.as_ptr(), libc::AT_SYMLINK_FOLLOW) } {
                        0 => Ok(()),
                        _ => Err(std::io::Error::last_os_error()),
                    }
                }
            };
            match done {
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
                Ok(()) => {
                    self.named.take().into_iter().for_each(|p| drop(std::fs::remove_file(p)));
                    return Ok(n);
                }
            }
        }
        Err(std::io::ErrorKind::AlreadyExists.into())
    }
}

impl Drop for File {
    fn drop(&mut self) {
        self.named.take().into_iter().for_each(|p| drop(std::fs::remove_file(p)));
    }
}

/// What is said of a film that is not the one that was read.
pub fn gone(film: &Path) -> String {
    format!("{} is gone, or is not what it was.", film.file_name().unwrap_or_default().to_string_lossy())
}

/// x_dotshell.mp4 cut is x_dotshell-cut.mp4, and then -cut-2.
fn names(of: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    let stem = of.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    (1..1000).map(move |n| of.with_file_name(if n == 1 { format!("{stem}-cut.mp4") } else { format!("{stem}-cut-{n}.mp4") }))
}

/// Writes it, saying how far it is now and then.
pub fn write(reels: &[Arc<Reel>], pieces: &[Piece], kid: &Kid, tell: impl Fn(f32)) -> Result<PathBuf, Fails> {
    let first = &reels[0].path;
    let dir = first.parent().ok_or(Fails::Not)?;
    let full = || child::room(dir).is_some_and(|r| r < ROOM);
    if full() {
        return Err(Fails::Full);
    }
    let other = || {
        let r = reels.iter().enumerate().find(|(i, r)| pieces.iter().any(|p| p.of == *i) && !r.there())?.1;
        Some(Fails::Gone(r.path.file_name().unwrap_or_default().to_string_lossy().into_owned()))
    };
    if let Some(g) = other() {
        return Err(g);
    }
    let file = File::new(dir).map_err(|_| Fails::Not)?;
    let g = graph::graph(reels, pieces, 0, None);
    let lead = &reels[0];
    let gpu = std::fs::metadata(GPU).is_ok();
    for gpu in [gpu, false].into_iter().skip(usize::from(!gpu)) {
        let mut c = child::tool("ffmpeg");
        c.args(["-nostdin", "-v", "error", "-y", "-nostats", "-stats_period", "0.2", "-progress", "pipe:1"]);
        if gpu {
            c.args(["-vaapi_device", GPU]);
        }
        c.arg("-copyts").args(&g.reads);
        let sound = g.sound.as_ref().map_or(String::new(), |s| format!(";{s}"));
        c.arg("-filter_complex").arg(format!("{};[v]{}[out]{sound}", g.filter, if gpu { "format=nv12,hwupload" } else { "null" }));
        c.args(["-map", "[out]", "-fps_mode", "passthrough"]);
        if g.sound.is_some() {
            c.args(["-map", "[a]", "-c:a", "aac", "-b:a", "192k"]);
        }
        match gpu {
            true => c.args(["-c:v", "h264_vaapi", "-rc_mode", "CQP", "-qp", "20", "-bf", "0", "-profile:v", "high"]),
            false => c.args(["-c:v", "libx264", "-preset", "veryfast", "-crf", "18", "-profile:v", "high"]),
        };
        c.args(["-g", &RATE.to_string(), "-level", child::level(lead.size)]);
        c.args(["-colorspace", lead.matrix, "-color_primaries", "bt709", "-color_trc", "bt709", "-color_range", "tv"]);
        let fd = file.fd.as_raw_fd();
        c.args(["-movflags", "+faststart", "-video_track_timescale", "60000", "-f", "mp4", &format!("/proc/self/fd/{fd}")]);
        c.stderr(if std::env::var_os("DOTSHELL_TRACE").is_some() { Stdio::inherit() } else { Stdio::null() });
        unsafe {
            c.pre_exec(move || {
                // (The desktop comes first.)
                libc::nice(8);
                match libc::fcntl(fd, libc::F_SETFD, 0) {
                    -1 => Err(std::io::Error::last_os_error()),
                    _ => Ok(()),
                }
            });
        }
        let Some(out) = kid.start(&mut c) else {
            if kid.is_over() {
                return Err(Fails::Off);
            }
            continue;
        };
        let mut n = 0;
        for l in BufReader::new(out).lines().map_while(Result::ok) {
            if let Some(f) = l.strip_prefix("frame=").and_then(|f| f.trim().parse::<u32>().ok()) {
                n = f;
                tell(n as f32 / g.long.max(1) as f32);
            }
        }
        let done = kid.wait();
        if kid.is_over() || done.is_some_and(|s| by_hand(s, n)) {
            return Err(Fails::Off);
        }
        // (What it read meanwhile may have been anything.)
        if let Some(g) = other() {
            return Err(g);
        }
        // (All of it, or it is not that film.)
        if done.is_some_and(|s| s.success()) && n == g.long {
            return file.name(names(first)).map_err(|_| Fails::Not);
        }
        if full() {
            return Err(Fails::Full);
        }
        eprintln!("dotshell: the film was not written ({}, {n} of {} pictures)", if gpu { "GPU" } else { "CPU" }, g.long);
    }
    Err(Fails::Not)
}

/// Somebody else ended it (`pkill ffmpeg`): then there is no other try. A
/// driver that falls over is something else. ffmpeg answers a signal with
/// 255; one that never made a picture may have had another reason for that.
pub(super) fn by_hand(s: std::process::ExitStatus, pictures: u32) -> bool {
    matches!(s.signal(), Some(libc::SIGTERM | libc::SIGINT | libc::SIGHUP | libc::SIGKILL)) || s.code() == Some(255) && pictures > 0
}

/// One that is being written, for as long as it is.
pub struct Write {
    pub id: u32,
    pub kid: Kid,
    pub began: Instant,
    pub far: f32,
    /// The bar says so, from when it did.
    pub said: bool,
}

/// It has to have this long to go to be said in the bar: a sign that is gone
/// as it comes says nothing.
const WORTH: f32 = 1.0;

/// What the bar says: how far one is whose print does not say it, the first
/// of them. True: that is something else now.
pub fn sign(st: &mut State, now: Instant) -> bool {
    let print = st.contact.print.as_ref().filter(|p| !p.leaving()).and_then(|p| Some(p.film.as_ref()?.works.as_ref()?.id));
    for w in st.writes.iter_mut().filter(|w| Some(w.id) != print) {
        let took = now.saturating_duration_since(w.began).as_secs_f32();
        w.said |= w.far > 0.0 && took * (1.0 - w.far) / w.far > WORTH;
    }
    let says = st.writes.iter().find(|w| w.said).map(|w| (w.far * 100.0) as u32);
    std::mem::replace(&mut st.bar.cuts, says) != says
}

fn signs(app: &mut App) {
    if sign(&mut app.st, Instant::now()) {
        app.dirty_kind(Kind::Bar);
    }
}

/// The bar's sign is clicked: that one ends, and the film it was cut from is
/// as it was.
pub fn off(app: &mut App) {
    if let Some(i) = app.st.writes.iter().position(|w| w.said) {
        app.st.writes.remove(i).kid.over();
        signs(app);
    }
}

enum Said {
    So(f32),
    There(Result<PathBuf, Fails>),
    /// What its print plays.
    Plays(Vec<Pixmap>),
}

/// The bench is done with it. An order for nothing: the first film as it is.
pub fn give(app: &mut App, order: Option<Order>) {
    app.st.contact.print.iter_mut().filter_map(|p| p.film.as_mut()).for_each(|f| f.stays = false);
    let order = match order {
        // Nothing was done: that is what one pastes.
        None => return app.st.contact.print.is_some().then(|| copy(app)).unwrap_or_default(),
        Some(o) if o.pieces.is_empty() => {
            // (Whatever was owed is not any more.)
            if let Some(p) = app.st.contact.print.as_mut() {
                p.worked(true);
            }
            let film = o.reels[0].path.clone();
            app.png = Some(Goods::File(film.clone()));
            plays(app, film);
            return copy(app);
        }
        Some(o) => o,
    };
    let kid = Kid::default();
    static IDS: AtomicU32 = AtomicU32::new(1);
    let id = IDS.fetch_add(1, Relaxed);
    let Some(p) = app.st.contact.print.as_mut() else { return };
    let small = p.photo_size();
    p.saved = Saved::No;
    let Some(f) = p.film.as_mut() else { return };
    f.works = Some(Works { id, far: 0.0, kid: kid.clone() });
    // (What one pasted until now is not what the print shows: better nothing,
    // until there is a file of that. What others copied is theirs.)
    if matches!((&app.copied, &app.png), (Some((_, Copied::Goods(Goods::File(a)))), Some(Goods::File(b))) if a == b) {
        app.copied = None;
        app.flush();
    }
    app.st.writes.push(Write { id, kid: kid.clone(), began: Instant::now(), far: 0.0, said: false });
    let (tx, rx) = channel::channel();
    let _ = std::thread::Builder::new().name("write".into()).spawn(move || {
        let film = write(&order.reels, &order.pieces, &kid, |k| drop(tx.send(Said::So(k))));
        let _ = tx.send(Said::There(film.clone()));
        if let Ok(f) = film {
            let _ = tx.send(Said::Plays(child::plays(&f, small)));
        }
    });
    let mut made = None;
    let _ = app.lp.insert_source(rx, move |ev, _, app: &mut App| {
        let channel::Event::Msg(said) = ev else { return };
        match said {
            Said::So(k) => {
                if let Some(w) = works(app, id) {
                    w.far = w.far.max(k);
                    app.dirty_kind(Kind::Print);
                }
                if let Some(w) = app.st.writes.iter_mut().find(|w| w.id == id) {
                    w.far = w.far.max(k);
                }
                signs(app);
            }
            Said::There(film) => {
                app.st.writes.retain(|w| w.id != id);
                signs(app);
                there(app, id, film.clone());
                made = film.ok();
            }
            Said::Plays(frames) => {
                let its = made.as_ref().is_some_and(|m| matches!(&app.png, Some(Goods::File(f)) if f == m));
                if let (true, Some(p)) = (its, app.st.contact.print.as_mut().filter(|p| !p.away())) {
                    p.plays(frames, Instant::now());
                    app.dirty_kind(Kind::Print);
                }
            }
        }
    });
}

/// It could not be written, and is to be tried again.
pub fn again(app: &mut App) {
    let cut = app.st.contact.print.as_ref().and_then(|p| p.film.as_ref()?.cut.as_ref());
    let order = cut.and_then(|c| Some(Order { reels: c.reels.clone(), pieces: c.steps.made().last()?.clone() }));
    if order.is_some() {
        give(app, order);
        app.dirty_kind(Kind::Print);
    }
}

fn works(app: &mut App, id: u32) -> Option<&mut Works> {
    app.st.contact.print.as_mut()?.film.as_mut()?.works.as_mut().filter(|w| w.id == id)
}

/// The pictures its print plays now.
fn plays(app: &mut App, film: PathBuf) {
    let Some(small) = app.st.contact.print.as_ref().map(|p| p.photo_size()) else { return };
    let (tx, rx) = channel::channel();
    let of = film.clone();
    let _ = std::thread::Builder::new().name("film".into()).spawn(move || drop(tx.send(child::plays(&of, small))));
    let _ = app.lp.insert_source(rx, move |ev, _, app: &mut App| {
        if let (channel::Event::Msg(frames), true) = (ev, matches!(&app.png, Some(Goods::File(f)) if *f == film)) {
            if let Some(p) = app.st.contact.print.as_mut().filter(|p| !p.away()) {
                p.plays(frames, Instant::now());
                app.dirty_kind(Kind::Print);
            }
        }
    });
}

fn copy(app: &mut App) {
    if let Some(g) = app.png.clone() {
        app.copy_goods(g);
        app.flush();
    }
}

fn there(app: &mut App, id: u32, film: Result<PathBuf, Fails>) {
    let waits = works(app, id).is_some() && app.st.contact.print.as_ref().is_some_and(|p| !p.leaving());
    if waits {
        if let Some(p) = app.st.contact.print.as_mut() {
            p.worked(film.is_ok());
        }
        app.dirty_kind(Kind::Print);
    }
    match film {
        Ok(f) if waits => {
            app.png = Some(Goods::File(f));
            copy(app);
        }
        // (Nothing on the lock; it is in its folder.)
        _ if crate::idle::locked() => {}
        Ok(f) => take::say(app, true, "Cut", &f.file_name().unwrap_or_default().to_string_lossy()),
        Err(Fails::Off) => {}
        Err(Fails::Full) => take::say(app, false, "Not cut", "The disk is full. The recording is as it was."),
        Err(Fails::Gone(name)) => take::say(app, false, "Not cut", &gone(Path::new(&name))),
        Err(Fails::Not) => take::say(app, false, "Not cut", "The recording is as it was."),
    }
}
