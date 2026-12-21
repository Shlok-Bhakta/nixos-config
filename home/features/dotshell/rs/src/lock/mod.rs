// `dotshell lock`: the lock screen on its own (lockscreen.qml + Lock.qml),
// started by dotshell-lock. It locks at once through ext-session-lock-v1 and
// quits when unlocked. It runs apart from the shell so a crash in either
// can't take the other down, and it starts in a blink. Password and
// fingerprint work at the same time.
pub mod auth;
pub mod face;
mod finger;
mod keyring;

use crate::kbd::Kbd;
use crate::view::{keys, Key};
use face::{Damage, Face, Finger, Screen};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
    delegate_compositor, delegate_output, delegate_pointer, delegate_registry, delegate_seat, delegate_session_lock, delegate_shm,
    output::{OutputHandler, OutputState},
    reexports::{
        calloop::{
            channel::{self, Event as ChanEvent},
            timer::{TimeoutAction, Timer},
            EventLoop, LoopHandle, RegistrationToken,
        },
        calloop_wayland_source::WaylandSource,
        client::{
            globals::registry_queue_init,
            protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface},
            Connection, Dispatch, QueueHandle, WEnum,
        },
    },
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        pointer::{PointerEvent, PointerEventKind, PointerHandler},
        Capability, SeatHandler, SeatState,
    },
    session_lock::{SessionLock, SessionLockHandler, SessionLockState, SessionLockSurface, SessionLockSurfaceConfigure},
    shm::{
        slot::{Buffer, SlotPool},
        Shm, ShmHandler,
    },
};
use std::time::{Duration, Instant};

enum Msg {
    /// A password check came back: (which submit, right).
    Pass(u32, bool),
    Bus(finger::Fact),
    /// The wallpaper, decoded off the main thread so the lock takes hold at once.
    Wall(image::RgbaImage),
    /// What's playing (MPRIS), for the corner opposite the battery.
    Media(crate::media::Media),
}

struct Buf {
    buf: Buffer,
    /// What changed on screen since this buffer was last filled.
    stale: Option<Damage>,
}

struct Surf {
    output: wl_output::WlOutput,
    /// The GPU swapchain, when the lock draws on the GPU. Declared before the
    /// lock surface so it goes first.
    #[cfg(feature = "gpu")]
    swap: Option<crate::gfx::gpu::Surface>,
    ls: SessionLockSurface,
    size: (u32, u32),
    canvas: Option<Screen>,
    bufs: Vec<Buf>,
    dirty: bool,
    frame_pending: bool,
}

struct Locker {
    registry: RegistryState,
    seat: SeatState,
    outputs: OutputState,
    compositor: CompositorState,
    shm: Shm,
    pool: SlotPool,
    qh: QueueHandle<Locker>,
    lp: LoopHandle<'static, Locker>,
    lock: Option<SessionLock>,
    surfs: Vec<Surf>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    kbd: Kbd,
    repeat: Option<RegistrationToken>,
    face: Face,
    /// What's typed. Wiped whenever it is let go.
    secret: Vec<u8>,
    /// Bumped per submit, so a check that comes back after unlocking is ignored.
    submits: u32,
    clear: Option<RegistrationToken>,
    wall: Option<image::RgbaImage>,
    tx: channel::Sender<Msg>,
    bus: async_channel::Sender<finger::Ask>,
    exit: Option<i32>,
    /// The Wayland display, for GPU swapchains (null on the CPU renderer).
    #[cfg(feature = "gpu")]
    display: *mut std::ffi::c_void,
}

fn marker() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into())).join("dotshell-locked")
}

fn wallpaper() -> Option<image::RgbaImage> {
    let path = std::env::var("DOTSHELL_WALL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| format!("{}/.config/hypr/wallpaper.gif", std::env::var("HOME").unwrap_or_default()));
    // A gif shows its first frame, as QML's Image does.
    image::open(path).ok().map(|i| i.to_rgba8())
}

/// "4:22" and "Fri 4 Dec", and seconds to the next minute.
fn clock() -> (String, String, u64) {
    clock_at(unsafe { libc::time(std::ptr::null_mut()) })
}

/// As clock(), at another time (the idle countdown shows the time it will
/// lock at).
pub fn clock_at(t: libc::time_t) -> (String, String, u64) {
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        let time = if crate::theme::CLOCK24 {
            format!("{}:{:02}", tm.tm_hour, tm.tm_min)
        } else {
            format!("{}:{:02}", if tm.tm_hour % 12 == 0 { 12 } else { tm.tm_hour % 12 }, tm.tm_min)
        };
        let date = format!("{} {} {}", DAYS[tm.tm_wday.rem_euclid(7) as usize], tm.tm_mday, MONTHS[tm.tm_mon.rem_euclid(12) as usize]);
        (time, date, (60 - tm.tm_sec as u64).max(1))
    }
}

pub fn run() -> i32 {
    // Its own process name, so nothing aimed at the shell (pkill -x dotshell,
    // a restart) can take the lock screen down with it.
    unsafe {
        libc::prctl(libc::PR_SET_NAME, c"dotshell-lock".as_ptr() as libc::c_ulong, 0, 0, 0);
    }
    let Ok(conn) = Connection::connect_to_env() else {
        eprintln!("dotshell lock: no Wayland display");
        return 1;
    };
    let Ok((globals, queue)) = registry_queue_init::<Locker>(&conn) else { return 1 };
    let qh = queue.handle();
    let Ok(mut lp) = EventLoop::<'static, Locker>::try_new() else { return 1 };
    let h = lp.handle();
    if WaylandSource::new(conn.clone(), queue).insert(h.clone()).is_err() {
        return 1;
    }
    let Ok(shm) = Shm::bind(&globals, &qh) else { return 1 };
    let Ok(pool) = SlotPool::new(1920 * 1080 * 4 * 2, &shm) else { return 1 };
    let Ok(compositor) = CompositorState::bind(&globals, &qh) else { return 1 };
    let lock = match SessionLockState::new(&globals, &qh).lock(&qh) {
        Ok(l) => l,
        Err(_) => {
            eprintln!("dotshell lock: the compositor has no ext-session-lock-v1");
            return 1;
        }
    };

    // Ask for the lock before anything slow (the GPU), so it holds at once.
    let _ = conn.flush();
    #[cfg(feature = "gpu")]
    let display = start_gpu(&conn);

    let (tx, rx) = channel::channel::<Msg>();
    let t = tx.clone();
    let bus = finger::start(move |f| {
        let _ = t.send(Msg::Bus(f));
    });
    let now = Instant::now();
    let mut face = Face::new(now);
    face.held = crate::idle::take_handoff();
    face.has_finger = crate::idle::finger_hint();
    let (time, date, next) = clock();
    face.time = time;
    face.date = date;

    let mut lk = Locker {
        registry: RegistryState::new(&globals),
        seat: SeatState::new(&globals, &qh),
        outputs: OutputState::new(&globals, &qh),
        compositor,
        shm,
        pool,
        qh,
        lp: h.clone(),
        lock: Some(lock),
        surfs: vec![],
        keyboard: None,
        pointer: None,
        kbd: Kbd::default(),
        repeat: None,
        face,
        secret: Vec::with_capacity(1024),
        submits: 0,
        clear: None,
        wall: None,
        tx,
        bus,
        exit: None,
        #[cfg(feature = "gpu")]
        display,
    };

    let t = lk.tx.clone();
    std::thread::spawn(move || {
        if let Some(w) = wallpaper() {
            let _ = t.send(Msg::Wall(w));
        }
    });
    // Now playing: the shell's MPRIS reader, on its own session connection
    // (opened off this thread, so the lock still takes hold at once).
    let t = lk.tx.clone();
    std::thread::spawn(move || {
        crate::bus::open();
        let asks = crate::media::start(move |m| {
            let _ = t.send(Msg::Media(m));
        });
        // The reader stops when nobody can ask it anything; keep it going.
        std::mem::forget(asks);
    });
    h.insert_source(rx, |ev, _, lk: &mut Locker| {
        let ChanEvent::Msg(m) = ev else { return };
        lk.message(m);
    })
    .ok();
    // Clock: check every couple of seconds, redraw on the minute. Timers stop
    // while the machine sleeps, so waiting a whole minute would show the time
    // it went to sleep for up to a minute after waking.
    h.insert_source(Timer::from_duration(Duration::from_secs(next.min(2))), |_, _, lk: &mut Locker| {
        let (time, date, next) = clock();
        if time != lk.face.time || date != lk.face.date {
            lk.face.time = time;
            lk.face.date = date;
            lk.dirty_all();
        }
        TimeoutAction::ToDuration(Duration::from_secs(next.min(2)))
    })
    .ok();

    while lk.exit.is_none() {
        if lp.dispatch(None, &mut lk).is_err() {
            // The compositor went away; it keeps the session locked.
            return 1;
        }
        lk.render();
    }
    let _ = conn.flush();
    let _ = conn.roundtrip();
    lk.exit.unwrap_or(1)
}

impl Locker {
    fn dirty_all(&mut self) {
        for s in &mut self.surfs {
            s.dirty = true;
        }
    }

    fn message(&mut self, m: Msg) {
        let now = Instant::now();
        match m {
            Msg::Pass(n, ok) => {
                if n == self.submits {
                    self.settle(ok);
                }
            }
            Msg::Bus(f) => match f {
                finger::Fact::Has(on) => {
                    self.face.has_finger = on;
                    crate::idle::note_finger(on);
                }
                finger::Fact::Finger(state) => {
                    if !self.face.leaving {
                        self.face.set_finger(state, now);
                    }
                }
                finger::Fact::Matched => {
                    if !self.face.leaving {
                        self.face.set_finger(Finger::Done, now);
                        self.unlock();
                    }
                }
                finger::Fact::Battery(b) => self.face.battery = b,
            },
            Msg::Media(m) => {
                // Only the line it shows; a moving position is no reason to draw.
                let now = (m.has && !m.title.trim().is_empty()).then(|| (m.title, m.artist, m.playing));
                if now == self.face.media {
                    return;
                }
                self.face.media = now;
            }
            Msg::Wall(w) => {
                for s in &mut self.surfs {
                    if let Some(cv) = s.canvas.as_mut() {
                        cv.set_wall(&w, now);
                    }
                }
                self.wall = Some(w);
            }
        }
        self.dirty_all();
    }

    fn set_secret_len(&mut self) {
        let n = String::from_utf8_lossy(&self.secret).chars().count();
        self.face.set_typed(n, Instant::now());
    }

    fn wipe(&mut self) {
        auth::wipe(&mut self.secret);
        self.face.set_typed(0, Instant::now());
    }

    fn key(&mut self, k: Key) {
        if self.face.leaving || self.face.checking {
            return;
        }
        // Key codes are already the keymap's meaning (Kbd::canonical).
        let is = |codes: &[u32]| codes.contains(&k.code);
        if is(&[keys::ENTER, keys::KPENTER]) {
            self.submit();
        } else if is(&[keys::BACKSPACE]) {
            if k.ctrl {
                self.wipe();
            } else {
                // Drop the last character, wiping its bytes.
                let s = String::from_utf8_lossy(&self.secret).into_owned();
                let keep = s.char_indices().last().map_or(0, |(i, _)| i);
                for b in self.secret[keep..].iter_mut() {
                    unsafe { std::ptr::write_volatile(b, 0) };
                }
                self.secret.truncate(keep);
                self.set_secret_len();
            }
        } else if is(&[keys::ESC]) {
            self.wipe();
        } else if let Some(c) = k.ch {
            if !k.ctrl && !k.alt && c as u32 >= 32 && c as u32 != 127 && self.secret.len() + 4 <= self.secret.capacity() {
                let mut b = [0u8; 4];
                self.secret.extend_from_slice(c.encode_utf8(&mut b).as_bytes());
                self.set_secret_len();
            }
        }
        self.dirty_all();
    }

    fn submit(&mut self) {
        if self.secret.is_empty() {
            return;
        }
        self.face.set_checking(true, Instant::now());
        self.submits += 1;
        let n = self.submits;
        let mut secret = self.secret.clone();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let ok = auth::check(&secret);
            // The right password also opens the login keyring, which a
            // fingerprint can't. Before answering: the lock quits soon after.
            if ok {
                match keyring::unlock(&secret[..secret.len().min(auth::MAX)]) {
                    keyring::Unlock::Ok | keyring::Unlock::NoDaemon => {}
                    r => eprintln!("dotshell lock: login keyring not unlocked: {r:?}"),
                }
            }
            auth::wipe(&mut secret);
            let _ = tx.send(Msg::Pass(n, ok));
        });
    }

    /// The end of a password check.
    fn settle(&mut self, ok: bool) {
        if !self.face.checking {
            return;
        }
        let now = Instant::now();
        self.face.set_checking(false, now);
        if ok {
            self.unlock();
            return;
        }
        // Red and shaking, then cleared.
        self.face.miss(now);
        self.face.wrong = true;
        self.face.retint(now);
        if let Some(t) = self.clear.take() {
            self.lp.remove(t);
        }
        self.clear = self
            .lp
            .insert_source(Timer::from_duration(Duration::from_millis(420)), |_, _, lk: &mut Locker| {
                lk.clear = None;
                lk.wipe();
                lk.face.wrong = false;
                lk.face.retint(Instant::now());
                lk.dirty_all();
                TimeoutAction::Drop
            })
            .ok();
    }

    fn unlock(&mut self) {
        if self.face.leaving {
            return;
        }
        let now = Instant::now();
        self.face.leave(now);
        self.wipe();
        self.submits += 1;
        let _ = self.bus.try_send(finger::Ask::Stop);
        self.dirty_all();
        // Let the faces fade, then hand the session back.
        self.lp
            .insert_source(Timer::from_duration(Duration::from_millis(200)), |_, _, lk: &mut Locker| {
                if let Some(l) = lk.lock.take() {
                    l.unlock();
                }
                lk.exit = Some(0);
                TimeoutAction::Drop
            })
            .ok();
    }

    fn new_surface(&mut self, output: wl_output::WlOutput) {
        let Some(lock) = &self.lock else { return };
        let surface = self.compositor.create_surface(&self.qh);
        let ls = lock.create_lock_surface(surface, &output, &self.qh);
        #[cfg(feature = "gpu")]
        let swap = self.swapchain(ls.wl_surface());
        self.surfs.push(Surf {
            output,
            #[cfg(feature = "gpu")]
            swap,
            ls,
            size: (0, 0),
            canvas: None,
            bufs: vec![],
            dirty: true,
            frame_pending: false,
        });
    }

    #[cfg(feature = "gpu")]
    fn swapchain(&mut self, surface: &wl_surface::WlSurface) -> Option<crate::gfx::gpu::Surface> {
        use crate::gfx::{backend, Backend};
        if backend() != Backend::Gpu {
            return None;
        }
        match unsafe { crate::gfx::gpu::Surface::new(self.display, smithay_client_toolkit::reexports::client::Proxy::id(surface).as_ptr() as *mut _) } {
            Ok(s) => Some(s),
            Err(e) => {
                self.to_cpu(&format!("no swapchain: {e}"));
                None
            }
        }
    }

    /// Something on the GPU failed: the lock must still show, so every
    /// surface goes back to shm buffers drawn on the CPU, for good.
    #[cfg(feature = "gpu")]
    fn to_cpu(&mut self, why: &str) {
        use crate::gfx::{set_backend, Backend};
        eprintln!("dotshell lock: GPU renderer failed ({why}); drawing on the CPU");
        set_backend(Backend::Cpu);
        for s in &mut self.surfs {
            s.swap = None;
            s.canvas = None;
            s.bufs.clear();
            s.dirty = true;
            s.frame_pending = false;
        }
        crate::gfx::gpu::shutdown();
    }

    fn render(&mut self) {
        let now = Instant::now();
        let face_moving = self.face.animating(now);
        #[cfg(feature = "gpu")]
        let mut failed: Option<String> = None;
        for i in 0..self.surfs.len() {
            let s = &mut self.surfs[i];
            if s.frame_pending || s.size.0 == 0 {
                continue;
            }
            if s.canvas.as_ref().map(|c| (c.pm.width(), c.pm.height())) != Some(s.size) {
                s.canvas = Screen::new(s.size.0, s.size.1, self.wall.as_ref(), now);
                s.bufs.clear();
                s.dirty = true;
            }
            let Some(cv) = s.canvas.as_mut() else { continue };
            let moving = face_moving || cv.animating(&self.face, now);
            if !(s.dirty || moving) {
                continue;
            }
            let dmg = cv.paint(&self.face, now);
            s.dirty = false;
            // On the GPU every paint is a whole frame, presented (and
            // committed) by the swapchain.
            #[cfg(feature = "gpu")]
            if let (Some(swap), crate::gfx::Canvas::Gpu(l)) = (s.swap.as_mut(), &cv.pm) {
                let surface = s.ls.wl_surface();
                if moving || cv.animating(&self.face, now) {
                    surface.frame(&self.qh, surface.clone());
                    s.frame_pending = true;
                }
                if let Err(e) = swap.present(l) {
                    failed = Some(e);
                    break;
                }
                continue;
            }
            for b in &mut s.bufs {
                b.stale = Some(union(b.stale, dmg));
            }
            // A buffer the compositor is done with, or a new one.
            let (w, h) = s.size;
            let free = s.bufs.iter().position(|b| self.pool.canvas(&b.buf).is_some());
            let idx = match free {
                Some(i) => i,
                None if s.bufs.len() < 3 => {
                    let Ok((buf, _)) = self.pool.create_buffer(w as i32, h as i32, w as i32 * 4, wl_shm::Format::Argb8888) else { continue };
                    s.bufs.push(Buf { buf, stale: Some((0, 0, w as i32, h as i32)) });
                    s.bufs.len() - 1
                }
                None => {
                    s.dirty = true;
                    continue;
                }
            };
            let b = &mut s.bufs[idx];
            let Some(dst) = self.pool.canvas(&b.buf) else { continue };
            if let Some(r) = b.stale.take() {
                if let Some(px) = cv.pm.pixmap() {
                    copy(dst, px, r);
                }
            }
            let surface = s.ls.wl_surface();
            surface.damage_buffer(dmg.0, dmg.1, dmg.2, dmg.3);
            if moving || cv.animating(&self.face, now) {
                surface.frame(&self.qh, surface.clone());
                s.frame_pending = true;
            }
            if b.buf.attach_to(surface).is_ok() {
                surface.commit();
            }
        }
        #[cfg(feature = "gpu")]
        {
            if let Some(e) = failed {
                self.to_cpu(&e);
                return self.render();
            }
            // An image the list counted on was let go before it drew.
            if crate::gfx::gpu::with(|g| std::mem::take(&mut g.missing)) == Some(true) {
                self.dirty_all();
            }
        }
    }
}

/// Brings up the GPU renderer for the lock (unless DOTSHELL_RENDER=cpu), and
/// gives back the display pointer swapchains need, or null on the CPU.
#[cfg(feature = "gpu")]
fn start_gpu(conn: &Connection) -> *mut std::ffi::c_void {
    use crate::gfx::{self, gpu, Backend};
    if gfx::wanted() == Backend::Cpu {
        return std::ptr::null_mut();
    }
    let display = conn.backend().display_ptr() as *mut std::ffi::c_void;
    match gpu::init(Some(gpu::Display(display))) {
        Ok(info) => {
            gfx::set_backend(Backend::Gpu);
            eprintln!("dotshell lock: GPU renderer on {info}");
            display
        }
        Err(e) => {
            gpu::shutdown();
            eprintln!("dotshell lock: GPU renderer unavailable ({e}); drawing on the CPU");
            std::ptr::null_mut()
        }
    }
}

fn union(a: Option<Damage>, b: Damage) -> Damage {
    match a {
        None => b,
        Some(a) => {
            let (x0, y0) = (a.0.min(b.0), a.1.min(b.1));
            let (x1, y1) = ((a.0 + a.2).max(b.0 + b.2), (a.1 + a.3).max(b.1 + b.3));
            (x0, y0, x1 - x0, y1 - y0)
        }
    }
}

/// Premultiplied RGBA into wl_shm's ARGB8888 (BGRA in memory), one rectangle.
fn copy(dst: &mut [u8], pm: &tiny_skia::Pixmap, (x, y, w, h): Damage) {
    let pw = pm.width() as usize;
    let src = pm.data();
    let (x, w) = (x.max(0) as usize, w.max(0) as usize);
    for row in y.max(0) as usize..((y + h) as usize).min(pm.height() as usize) {
        let a = (row * pw + x) * 4;
        let b = (a + w * 4).min(src.len()).min(dst.len());
        for (d, s) in dst[a..b].chunks_exact_mut(4).zip(src[a..b].chunks_exact(4)) {
            d[0] = s[2];
            d[1] = s[1];
            d[2] = s[0];
            d[3] = s[3];
        }
    }
}

// ---- Wayland ------------------------------------------------------------------------

impl SessionLockHandler for Locker {
    fn locked(&mut self, _: &Connection, _: &QueueHandle<Self>, _: SessionLock) {
        // dotshell-lock waits for this file to know the lock really holds.
        let _ = std::fs::File::create(marker());
        let _ = self.bus.try_send(finger::Ask::Listen);
    }
    fn finished(&mut self, _: &Connection, _: &QueueHandle<Self>, _: SessionLock) {
        // Refused (another locker) or ended by the compositor.
        self.lock = None;
        if self.exit.is_none() {
            self.exit = Some(if self.face.leaving { 0 } else { 1 });
        }
    }
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, surface: SessionLockSurface, cfg: SessionLockSurfaceConfigure, _: u32) {
        if let Some(s) = self.surfs.iter_mut().find(|s| s.ls.wl_surface() == surface.wl_surface()) {
            s.size = cfg.new_size;
            s.dirty = true;
        }
    }
}

impl CompositorHandler for Locker {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: i32) {}
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, surface: &wl_surface::WlSurface, _: u32) {
        if let Some(s) = self.surfs.iter_mut().find(|s| s.ls.wl_surface() == surface) {
            s.frame_pending = false;
        }
    }
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}

impl OutputHandler for Locker {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        self.new_surface(output);
    }
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        self.surfs.retain(|s| s.output != output);
    }
}

impl PointerHandler for Locker {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, pointer: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for ev in events {
            // No cursor on the lock screen.
            if let PointerEventKind::Enter { serial } = ev.kind {
                pointer.set_cursor(serial, None, 0, 0);
            }
        }
    }
}

impl SeatHandler for Locker {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat, cap: Capability) {
        if cap == Capability::Pointer && self.pointer.is_none() {
            self.pointer = self.seat.get_pointer(qh, &seat).ok();
        }
        if cap == Capability::Keyboard && self.keyboard.is_none() {
            self.keyboard = Some(seat.get_keyboard(qh, ()));
        }
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, cap: Capability) {
        if cap == Capability::Pointer {
            if let Some(p) = self.pointer.take() {
                p.release();
            }
        }
        if cap == Capability::Keyboard {
            if let Some(k) = self.keyboard.take() {
                k.release();
            }
            self.stop_repeat();
        }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for Locker {
    fn event(lk: &mut Self, _: &wl_keyboard::WlKeyboard, event: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        use wl_keyboard::Event as E;
        match event {
            E::Keymap { fd, size, .. } => lk.kbd.keymap(fd, size),
            E::Leave { .. } => lk.stop_repeat(),
            E::Modifiers { mods_depressed, mods_latched, mods_locked, group, .. } => {
                lk.kbd.modifiers(mods_depressed, mods_latched, mods_locked, group);
                // XKB's Lock bit is Caps Lock.
                let caps = mods_locked & 2 != 0;
                if caps != lk.face.caps {
                    lk.face.caps = caps;
                    lk.dirty_all();
                }
            }
            E::RepeatInfo { rate, delay } => {
                lk.kbd.rate = rate;
                lk.kbd.delay = delay;
            }
            E::Key { key, state, .. } => {
                lk.stop_repeat();
                if state == WEnum::Value(wl_keyboard::KeyState::Pressed) {
                    let k = lk.kbd.key(key);
                    lk.key(k.clone());
                    lk.start_repeat(k);
                }
            }
            _ => {}
        }
    }
}

impl Locker {
    fn stop_repeat(&mut self) {
        if let Some(t) = self.repeat.take() {
            self.lp.remove(t);
        }
    }
    fn start_repeat(&mut self, k: Key) {
        // Modifiers, Escape and Enter do not repeat.
        if self.kbd.rate <= 0 || matches!(k.code, 1 | 28 | 29 | 42 | 54 | 56 | 58 | 96 | 97 | 100 | 125 | 126) {
            return;
        }
        let every = Duration::from_millis((1000 / self.kbd.rate.max(1)) as u64);
        let t = self.lp.insert_source(Timer::from_duration(Duration::from_millis(self.kbd.delay.max(1) as u64)), move |_, _, lk: &mut Locker| {
            lk.key(k.clone());
            lk.render();
            TimeoutAction::ToDuration(every)
        });
        self.repeat = t.ok();
    }
}

impl ShmHandler for Locker {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for Locker {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState, SeatState];
}

delegate_compositor!(Locker);
delegate_output!(Locker);
delegate_shm!(Locker);
delegate_seat!(Locker);
delegate_pointer!(Locker);
delegate_session_lock!(Locker);
delegate_registry!(Locker);
