// The pictures of the windows, from the compositor: ext-image-copy-capture-v1
// of a toplevel, into shared memory. A window is told from the others by its
// handle's identifier, which is Hyprland's stable id for it.
//
// This has a thread and a connection to the compositor of its own:
//   * a window that closes just as its picture is asked for is a protocol
//     error, which ends the connection it was made on. That is this one, and
//     it is made again; the shell's own does not know of it.
//   * reading a window's pixels and making them small holds up nothing.
// The connection is made at the first use, and with it the list of windows,
// and ends as a whole ten seconds after the last: it is told of every
// window's every title, which there are programs that change all day. (An
// object that is sent others is never let go of on a connection that lives
// on: libwayland can end it for that, wayland#74.)
//
// One picture at a time, the one in the gate first: Hyprland reads the whole
// window back from the GPU for each, in the frame it draws next, and draws
// nothing until that is done (20 to 50 ms on the laptop). So none is begun
// while the film moves, but for the first one's as it comes: that is over
// about when the film is there. What has gone out of sight before its turn is
// not taken. The memory a window's
// pixels are in goes with the picture that is made of them.
use super::{Shot, FH, FW};
use crate::contact::capture::{colors, solid};
use smithay_client_toolkit::{
    error::GlobalError,
    globals::ProvidesBoundGlobal,
    reexports::{
        client::{
            backend::WaylandError,
            event_created_child,
            globals::{registry_queue_init, GlobalList, GlobalListContents},
            protocol::{wl_buffer::WlBuffer, wl_registry::WlRegistry, wl_shm, wl_shm_pool::WlShmPool},
            Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum,
        },
        protocols::ext::{
            foreign_toplevel_list::v1::client::{
                ext_foreign_toplevel_handle_v1::{self as handle, ExtForeignToplevelHandleV1 as Handle},
                ext_foreign_toplevel_list_v1::{self as list, ExtForeignToplevelListV1 as List},
            },
            image_capture_source::v1::client::{
                ext_foreign_toplevel_image_capture_source_manager_v1::ExtForeignToplevelImageCaptureSourceManagerV1 as Sources, ext_image_capture_source_v1::ExtImageCaptureSourceV1 as Source,
            },
            image_copy_capture::v1::client::{
                ext_image_copy_capture_frame_v1::{self as frame, ExtImageCopyCaptureFrameV1 as Frame, FailureReason},
                ext_image_copy_capture_manager_v1::{ExtImageCopyCaptureManagerV1 as Copier, Options},
                ext_image_copy_capture_session_v1::{self as session, ExtImageCopyCaptureSessionV1 as Session},
            },
        },
    },
    shm::raw::RawPool,
};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tiny_skia::Pixmap;

/// A window that has not been drawn by then is on no screen (its picture
/// would never come), and the next one has its turn.
const LONG: Duration = Duration::from_millis(250);
/// How often a window may change its size while it is taken.
const AGAIN: u32 = 3;
/// And the connection be made anew in one hold.
const ANEW: u32 = 4;
/// Nothing was wanted for so long: the connection ends.
const REST: Duration = Duration::from_secs(10);

/// A picture, or that there is none to be had, for the hold `n`.
pub struct Got {
    pub n: u32,
    pub id: String,
    pub shot: Shot,
}

#[derive(Default, Clone)]
struct Want {
    n: u32,
    ids: Vec<String>,
    /// None is begun before this, but for one of them.
    rest: Option<Instant>,
    now: Option<String>,
}

impl Want {
    /// How long until the next may be begun, if that is not now.
    fn early(&self) -> Option<Duration> {
        let next = self.ids.first()?;
        let left = self.rest?.saturating_duration_since(Instant::now());
        (!left.is_zero() && self.now.as_ref() != Some(next)).then_some(left)
    }
}

pub struct Taker {
    want: Arc<Mutex<Want>>,
    bell: Arc<OwnedFd>,
}

impl Taker {
    pub fn start(tell: impl Fn(Got) + Send + 'static) -> Option<Taker> {
        let want = Arc::new(Mutex::new(Want::default()));
        let fd = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) };
        let bell = Arc::new((fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd) })?);
        let (w, b) = (want.clone(), bell.clone());
        std::thread::Builder::new().name("windows".into()).spawn(move || run(&w, &b, &tell)).ok()?;
        Some(Taker { want, bell })
    }

    /// These are wanted, in this order, and no others; none: that is all. The
    /// film moves for so long; `now` is to be begun all the same.
    pub fn want(&self, n: u32, ids: Vec<String>, moves: Duration, now: Option<String>) {
        *self.want.lock().unwrap_or_else(|e| e.into_inner()) = Want { n, ids, rest: Some(Instant::now() + moves), now };
        unsafe { libc::write(self.bell.as_raw_fd(), (&1u64 as *const u64).cast(), 8) };
    }
}

fn trace(what: std::fmt::Arguments) {
    if std::env::var_os("DOTSHELL_TRACE").is_some() {
        eprintln!("cut: {what}");
    }
}

/// Waits until one of these has something to read, or for so long.
fn wait(fds: &[i32], long: Option<Duration>) {
    let mut p: Vec<libc::pollfd> = fds.iter().map(|&fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 }).collect();
    unsafe { libc::poll(p.as_mut_ptr(), p.len() as _, long.map_or(-1, |d| d.as_millis() as i32 + 1)) };
}

fn run(want: &Mutex<Want>, bell: &OwnedFd, tell: &dyn Fn(Got)) {
    let mut line: Option<Line> = None;
    let mut todo = Want::default();
    let mut made = 0;
    let mut used = Instant::now();
    loop {
        // (Cleared first: what is asked for after this rings it again.)
        let mut n = 0u64;
        unsafe { libc::read(bell.as_raw_fd(), (&mut n as *mut u64).cast(), 8) };
        if n > 0 {
            let new = want.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if new.n != todo.n {
                made = 0;
            }
            todo = new;
        }
        if !todo.ids.is_empty() {
            used = Instant::now();
        } else if used.elapsed() >= REST {
            line = None;
        }
        if !todo.ids.is_empty() && line.is_none() && made < ANEW {
            made += 1;
            line = Line::new();
        }
        let Some(l) = line.as_mut() else {
            // Nobody to ask.
            for id in todo.ids.drain(..) {
                tell(Got { n: todo.n, id, shot: None });
            }
            wait(&[bell.as_raw_fd()], None);
            continue;
        };
        if l.turn(&mut todo, tell).and_then(|_| l.wait(bell, &todo, REST.saturating_sub(used.elapsed()))).is_none() {
            // Most likely a window that was gone by then. All that is still
            // wanted is asked for on a new one.
            trace(format_args!("the pictures' connection ended"));
            if let Some(j) = line.take().and_then(|l| l.eyes.job) {
                todo.ids.retain(|id| *id != j.id);
                tell(Got { n: todo.n, id: j.id.clone(), shot: None });
            }
        }
    }
}

/// The connection.
struct Line {
    conn: Connection,
    queue: EventQueue<Eyes>,
    eyes: Eyes,
}

struct Eyes {
    list: Vec<(Handle, String)>,
    job: Option<Job>,
    shm: Shm,
    sources: Sources,
    copier: Copier,
}

struct Shm(wl_shm::WlShm);

impl ProvidesBoundGlobal<wl_shm::WlShm, 1> for Shm {
    fn bound_global(&self) -> Result<wl_shm::WlShm, GlobalError> {
        Ok(self.0.clone())
    }
}

/// A window being taken.
struct Job {
    id: String,
    since: Instant,
    source: Source,
    session: Session,
    size: (u32, u32),
    /// The one it comes in, if that is known here, and of two an 8 bit one.
    format: Option<wl_shm::Format>,
    /// The compositor has said all of that.
    told: bool,
    /// What it is copied to, as large as the window was then.
    shot: Option<(Frame, WlBuffer, RawPool)>,
    asked: ((u32, u32), wl_shm::Format),
    tries: u32,
    end: Option<bool>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.put_down();
        self.session.destroy();
        self.source.destroy();
    }
}

impl Job {
    fn put_down(&mut self) {
        if let Some((frame, buffer, _)) = self.shot.take() {
            frame.destroy();
            buffer.destroy();
        }
    }
}

impl Line {
    fn new() -> Option<Line> {
        // (Under test: another compositor than the one it is drawn on.)
        let conn = match std::env::var_os("DOTSHELL_PICTURES") {
            Some(path) => Connection::from_socket(std::os::unix::net::UnixStream::connect(path).ok()?).ok()?,
            None => Connection::connect_to_env().ok()?,
        };
        let (globals, queue): (GlobalList, EventQueue<Eyes>) = registry_queue_init(&conn).ok()?;
        let qh = queue.handle();
        // The list last: it is only asked for if the rest is there.
        let eyes = Eyes {
            shm: Shm(globals.bind(&qh, 1..=1, ()).ok()?),
            sources: globals.bind(&qh, 1..=1, ()).ok()?,
            copier: globals.bind(&qh, 1..=1, ()).ok()?,
            list: vec![],
            job: None,
        };
        globals.bind::<List, _, _>(&qh, 1..=1, ()).ok()?;
        let mut line = Line { conn, queue, eyes };
        // Once for the handles, once for what they are.
        for _ in 0..2 {
            line.queue.roundtrip(&mut line.eyes).ok()?;
        }
        Some(line)
    }

    /// Whatever can be done without waiting. None if the connection ended.
    fn turn(&mut self, todo: &mut Want, tell: &dyn Fn(Got)) -> Option<()> {
        self.queue.dispatch_pending(&mut self.eyes).ok()?;
        let qh = self.queue.handle();
        // Nobody waits for it any more: the film is gone, or has it.
        if self.eyes.job.as_ref().is_some_and(|j| !todo.ids.contains(&j.id)) {
            self.eyes.job = None;
        }
        loop {
            if let Some(j) = self.eyes.job.as_mut() {
                if j.end.is_none() && j.told && j.shot.is_none() {
                    j.take(&self.eyes.shm, &qh);
                }
                if j.end.is_none() && j.since.elapsed() >= LONG {
                    j.end = Some(false);
                }
                let Some(good) = j.end else { break };
                let shot = if good { j.small() } else { None };
                let (id, (w, h)) = (j.id.clone(), j.asked.0);
                trace(format_args!("{} bytes read back in {} ms, {}", w as usize * h as usize * 4, j.since.elapsed().as_millis(), if shot.is_some() { "a picture" } else { "no picture" }));
                todo.ids.retain(|i| *i != id);
                tell(Got { n: todo.n, id, shot: shot.map(Arc::new) });
                self.eyes.job = None;
            }
            let Some(id) = todo.ids.first().filter(|_| todo.early().is_none()).cloned() else { break };
            match self.eyes.list.iter().find(|h| h.1 == id) {
                Some((handle, _)) => {
                    let source = self.eyes.sources.create_source(handle, &qh, ());
                    let session = self.eyes.copier.create_session(&source, Options::empty(), &qh, ());
                    self.eyes.job = Some(Job { id, since: Instant::now(), source, session, size: (0, 0), format: None, told: false, shot: None, asked: ((0, 0), wl_shm::Format::Xrgb8888), tries: 0, end: None });
                }
                None => {
                    todo.ids.remove(0);
                    tell(Got { n: todo.n, id, shot: None });
                }
            }
        }
        self.conn.flush().ok()?;
        Some(())
    }

    /// Until the compositor says something, the bell rings, the window that is
    /// being taken has had its time, the next may be begun, or nothing was
    /// wanted for the `rest` of its time.
    /// None if the connection ended.
    fn wait(&mut self, bell: &OwnedFd, todo: &Want, rest: Duration) -> Option<()> {
        let long = self.eyes.job.as_ref().map_or_else(|| todo.early().or(Some(rest)), |j| Some(LONG.saturating_sub(j.since.elapsed())));
        // (None: there is something to be handled already.)
        let Some(guard) = self.conn.prepare_read() else { return Some(()) };
        wait(&[guard.connection_fd().as_raw_fd(), bell.as_raw_fd()], long);
        match guard.read() {
            Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => Some(()),
            r => r.ok().map(drop),
        }
    }
}

impl Job {
    /// Asks for the pixels, in memory of the window's size.
    fn take(&mut self, shm: &Shm, qh: &QueueHandle<Eyes>) {
        let ((w, h), Some(format), true) = (self.size, self.format, self.tries < AGAIN) else {
            self.end = Some(false);
            return;
        };
        let pool = (w > 0 && h > 0 && w <= 16384 && h <= 16384).then(|| RawPool::new((w * h * 4) as usize, shm).ok()).flatten();
        let Some(mut pool) = pool else {
            self.end = Some(false);
            return;
        };
        self.tries += 1;
        let buffer = pool.create_buffer(0, w as i32, h as i32, w as i32 * 4, format, (), qh);
        let frame = self.session.create_frame(qh, ());
        frame.attach_buffer(&buffer);
        frame.damage_buffer(0, 0, w as i32, h as i32);
        frame.capture();
        self.shot = Some((frame, buffer, pool));
        self.asked = (self.size, format);
    }

    fn small(&mut self) -> Option<Pixmap> {
        let ((w, h), f) = self.asked;
        small(self.shot.as_mut()?.2.mmap(), f, (w as usize, h as usize), (FW as usize, FH as usize))
    }
}

/// A w x h picture, whole and as large as a frame lets it be: each pixel the
/// mean of those it stands for.
pub fn small(data: &[u8], f: wl_shm::Format, (w, h): (usize, usize), (fw, fh): (usize, usize)) -> Option<Pixmap> {
    let of = colors(f)?;
    let deep = matches!(solid(f), wl_shm::Format::Xrgb2101010 | wl_shm::Format::Xbgr2101010);
    let first = matches!(solid(f), wl_shm::Format::Rgbx8888 | wl_shm::Format::Bgrx8888);
    let clear = solid(f) != f && !deep;
    if w == 0 || h == 0 || data.len() < w * h * 4 {
        return None;
    }
    let s = (fw as f32 / w as f32).min(fh as f32 / h as f32).min(1.0);
    let fit = |side: usize, most: usize| ((side as f32 * s).round() as usize).clamp(1, most.min(side));
    let (tw, th) = (fit(w, fw), fit(h, fh));
    let mut pm = Pixmap::new(tw as u32, th as u32)?;
    let mut sums = vec![[0u32; 4]; tw];
    for (y, row) in pm.pixels_mut().chunks_exact_mut(tw).enumerate() {
        let rows = y * h / th..(y + 1) * h / th;
        sums.fill([0; 4]);
        for v in rows.clone() {
            let line = &data[v * w * 4..][..w * 4];
            for (x, sum) in sums.iter_mut().enumerate() {
                for p in line[x * w / tw * 4..(x + 1) * w / tw * 4].chunks_exact(4) {
                    // (Ten bits a colour do not lie in bytes of their own.)
                    let p = if deep { let c = of([p[0], p[1], p[2], p[3]]); [c[0], c[1], c[2], 255] } else { [p[0], p[1], p[2], p[3]] };
                    for (s, p) in sum.iter_mut().zip(p) {
                        *s += p as u32;
                    }
                }
            }
        }
        for (x, (out, sum)) in row.iter_mut().zip(&sums).enumerate() {
            let n = (((x + 1) * w / tw - x * w / tw) * rows.len()) as u32;
            let m = sum.map(|s| ((s + n / 2) / n) as u8);
            let c = if deep { [m[0], m[1], m[2]] } else { of(m) };
            // What can be seen through comes with its colours so much darker.
            let a = if clear { m[if first { 0 } else { 3 }] } else { 255 };
            *out = tiny_skia::PremultipliedColorU8::from_rgba(c[0].min(a), c[1].min(a), c[2].min(a), a)?;
        }
    }
    Some(pm)
}

impl Dispatch<List, ()> for Eyes {
    fn event(eyes: &mut Self, _: &List, event: list::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let list::Event::Toplevel { toplevel } = event {
            eyes.list.push((toplevel, String::new()));
        }
    }
    event_created_child!(Eyes, List, [
        list::EVT_TOPLEVEL_OPCODE => (Handle, ()),
    ]);
}

impl Dispatch<Handle, ()> for Eyes {
    fn event(eyes: &mut Self, proxy: &Handle, event: handle::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            handle::Event::Identifier { identifier } => eyes.list.iter_mut().filter(|h| h.0 == *proxy).for_each(|h| h.1.clone_from(&identifier)),
            handle::Event::Closed => {
                eyes.list.retain(|h| h.0 != *proxy);
                proxy.destroy();
            }
            // (Not its title, nor anything else that is none of our business.)
            _ => {}
        }
    }
}

impl Dispatch<Session, ()> for Eyes {
    fn event(eyes: &mut Self, proxy: &Session, event: session::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        // (What is still said of one that was let go of.)
        let Some(j) = eyes.job.as_mut().filter(|j| j.session == *proxy) else { return };
        // It is all said once more if any of it changes.
        if j.told && !matches!(event, session::Event::Done | session::Event::Stopped) {
            (j.told, j.format) = (false, None);
        }
        match event {
            session::Event::BufferSize { width, height } => j.size = (width, height),
            session::Event::ShmFormat { format: WEnum::Value(f) } if colors(f).is_some() => {
                let deep = |f| matches!(solid(f), wl_shm::Format::Xrgb2101010 | wl_shm::Format::Xbgr2101010);
                if j.format.is_none_or(|had| deep(had) && !deep(f)) {
                    j.format = Some(f);
                }
            }
            session::Event::Done => j.told = true,
            session::Event::Stopped => j.end = Some(false),
            _ => {}
        }
    }
}

impl Dispatch<Frame, ()> for Eyes {
    fn event(eyes: &mut Self, proxy: &Frame, event: frame::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let Some(j) = eyes.job.as_mut().filter(|j| j.shot.as_ref().is_some_and(|s| s.0 == *proxy)) else { return };
        match event {
            frame::Event::Ready => j.end = Some(true),
            // The window has another size by now: once more.
            frame::Event::Failed { reason: WEnum::Value(FailureReason::BufferConstraints) } => {
                j.put_down();
                // (Unless that is known already, it is about to be said.)
                j.told &= j.asked.0 != j.size;
            }
            frame::Event::Failed { .. } => j.end = Some(false),
            _ => {}
        }
    }
}

macro_rules! silent {
    ($($t:ty => $d:ty),*) => {$(
        impl Dispatch<$t, $d> for Eyes {
            fn event(_: &mut Self, _: &$t, _: <$t as Proxy>::Event, _: &$d, _: &Connection, _: &QueueHandle<Self>) {}
        }
    )*};
}
silent!(WlRegistry => GlobalListContents, wl_shm::WlShm => (), WlShmPool => (), WlBuffer => (), Sources => (), Source => (), Copier => ());
