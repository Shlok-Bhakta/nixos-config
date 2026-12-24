// `dotshell timer`: the timer in a window of its own, an hourglass of LEDs.
// The shell keeps the timer (timer.rs) and rings; this shows what is written
// down of it, hears when that changed, and asks for things as `dotshell msg`
// does. `dotshell timer small` is the tiny one that floats over the rest:
// either takes the other's place.
//
// It draws when a second is over, a grain has fallen a little (while it is
// the window in front), or something was done; without a timer it sleeps.
mod face;
mod glass;

use crate::kbd::Kbd;
use crate::ui::text::Text;
use crate::view::{Key, Out, BTN_LEFT};
use face::{Do, Face, SMALL};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
    delegate_compositor, delegate_output, delegate_pointer, delegate_registry, delegate_seat, delegate_shm, delegate_xdg_shell, delegate_xdg_window,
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
        protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::{Shape, WpCursorShapeDeviceV1},
    },
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        pointer::{cursor_shape::CursorShapeManager, PointerEvent, PointerEventKind, PointerHandler},
        Capability, SeatHandler, SeatState,
    },
    shell::{
        xdg::{
            window::{Window, WindowConfigure, WindowDecorations, WindowHandler},
            XdgShell,
        },
        WaylandSurface,
    },
    shm::{slot::SlotPool, Shm, ShmHandler},
};
use std::os::unix::net::{UnixDatagram, UnixStream};
use std::time::{Duration, Instant};

struct Sand {
    registry: RegistryState,
    seats: SeatState,
    outputs: OutputState,
    compositor: CompositorState,
    xdg: XdgShell,
    shm: Shm,
    pool: SlotPool,
    qh: QueueHandle<Sand>,
    lp: LoopHandle<'static, Sand>,
    window: Window,
    seat: Option<wl_seat::WlSeat>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    cursor: Option<CursorShapeManager>,
    shape: Option<WpCursorShapeDeviceV1>,
    kbd: Kbd,
    repeat: Option<RegistrationToken>,
    enter_serial: u32,
    size: (u32, u32),
    configured: bool,
    dirty: bool,
    exit: bool,
    front: bool,
    /// The compositor has not shown the last frame yet.
    waiting: bool,
    drew: Instant,
    /// Two fingers' way that is no whole notch yet.
    turned: f64,
    pressed: Option<String>,
    hover: String,
    text: Text,
    face: Face,
}

fn wall() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

/// What a click on the bar's timer does.
pub fn open() -> Out {
    Out::Spawn(vec![crate::words::me().to_string_lossy().into(), "timer".into()])
}

/// The other window, if there is one, is told what is wanted of it.
fn there(small: bool) -> bool {
    let Ok(s) = UnixDatagram::unbound() else { return false };
    if s.send_to(if small { b"small" } else { b"large" }, crate::timer::door()).is_err() {
        return false;
    }
    if !small {
        // Hyprland's Lua config takes Lua for dispatch.
        let _ = std::process::Command::new("hyprctl").args(["dispatch", r#"hl.dsp.focus({ window = "class:^(dotshell-timer)$" })"#]).output();
    }
    true
}

pub fn run(args: &[String]) -> i32 {
    unsafe {
        libc::prctl(libc::PR_SET_NAME, c"dotshell-timer".as_ptr() as libc::c_ulong, 0, 0, 0);
    }
    let small = args.first().is_some_and(|a| a == "small");
    if there(small) {
        return 0;
    }
    let Ok(conn) = Connection::connect_to_env() else {
        eprintln!("dotshell timer: no Wayland display");
        return 1;
    };
    let door = crate::timer::door();
    let _ = std::fs::remove_file(&door);
    let Ok(ear) = UnixDatagram::bind(&door) else {
        eprintln!("dotshell timer: cannot listen at {}", door.display());
        return 1;
    };
    let code = window(&conn, ear, small);
    let _ = std::fs::remove_file(&door);
    code.map_or(1, |_| 0)
}

fn window(conn: &Connection, ear: UnixDatagram, small: bool) -> Option<()> {
    let (globals, queue) = registry_queue_init::<Sand>(conn).ok()?;
    let qh = queue.handle();
    let mut lp = EventLoop::<'static, Sand>::try_new().ok()?;
    let h = lp.handle();
    WaylandSource::new(conn.clone(), queue).insert(h.clone()).ok()?;
    let compositor = CompositorState::bind(&globals, &qh).ok()?;
    let shm = Shm::bind(&globals, &qh).ok()?;
    let xdg = XdgShell::bind(&globals, &qh).ok()?;
    let pool = SlotPool::new(640 * 720 * 4, &shm).ok()?;

    let (tx, rx) = channel::channel::<String>();
    h.insert_source(rx, |ev, _, s: &mut Sand| {
        let ChanEvent::Msg(m) = ev else { return };
        match m.as_str() {
            "small" => s.become_(true),
            "large" => s.become_(false),
            _ => {}
        }
        s.face.changed(crate::timer::kept(), wall(), Instant::now());
        s.dirty = true;
    })
    .ok()?;
    std::thread::spawn(move || {
        let mut b = [0; 64];
        while let Ok(n) = ear.recv(&mut b) {
            if tx.send(String::from_utf8_lossy(&b[..n]).into()).is_err() {
                break;
            }
        }
    });

    let mut s = Sand {
        registry: RegistryState::new(&globals),
        seats: SeatState::new(&globals, &qh),
        outputs: OutputState::new(&globals, &qh),
        cursor: CursorShapeManager::bind(&globals, &qh).ok(),
        window: make(&compositor, &xdg, &qh, small),
        compositor,
        xdg,
        shm,
        pool,
        qh,
        lp: h,
        seat: None,
        keyboard: None,
        pointer: None,
        shape: None,
        kbd: Kbd::default(),
        repeat: None,
        enter_serial: 0,
        size: if small { SMALL } else { (460, 720) },
        configured: false,
        dirty: true,
        exit: false,
        front: false,
        waiting: false,
        drew: Instant::now(),
        turned: 0.0,
        pressed: None,
        hover: String::new(),
        text: Text::default(),
        face: Face::new(crate::timer::kept(), small),
    };
    while !s.exit {
        // (While a frame waits to be shown, the next one waits for that.)
        let wait = if s.waiting || !s.configured { None } else { s.face.next(wall(), Instant::now(), s.front) };
        let before = wait.map(|w| Instant::now() + w);
        lp.dispatch(wait, &mut s).ok()?;
        s.dirty |= before.is_some_and(|b| Instant::now() + Duration::from_millis(1) >= b);
        s.render();
        let _ = conn.flush();
    }
    drop(s);
    let _ = conn.flush();
    Some(())
}

fn make(compositor: &CompositorState, xdg: &XdgShell, qh: &QueueHandle<Sand>, small: bool) -> Window {
    let window = xdg.create_window(compositor.create_surface(qh), WindowDecorations::RequestServer, qh);
    window.set_title("Timer");
    if small {
        window.set_app_id("dotshell-timer-small");
        window.set_min_size(Some(SMALL));
        window.set_max_size(Some(SMALL));
    } else {
        window.set_app_id("dotshell-timer");
        window.set_min_size(Some((420, 420)));
    }
    window.commit();
    window
}

/// `dotshell msg timer` this. (Not waited for: the window hears of what came of it.)
fn say(words: String) {
    std::thread::spawn(move || {
        use std::io::{Read, Write};
        let Ok(mut s) = UnixStream::connect(crate::ipc::path()) else { return };
        let _ = writeln!(s, "timer {words}");
        let _ = s.set_read_timeout(Some(Duration::from_secs(1)));
        let _ = s.read(&mut [0; 256]);
    });
}

impl Sand {
    fn become_(&mut self, small: bool) {
        if self.face.small == small {
            return;
        }
        self.window = make(&self.compositor, &self.xdg, &self.qh, small);
        self.size = if small { SMALL } else { (460, 720) };
        (self.configured, self.waiting, self.front) = (false, false, false);
        (self.face.small, self.face.at, self.pressed) = (small, None, None);
        self.hover.clear();
    }

    fn render(&mut self) {
        for d in std::mem::take(&mut self.face.out) {
            match d {
                Do::Say(words) => say(words),
                Do::Small => self.become_(true),
                Do::Large => self.become_(false),
            }
        }
        if !self.configured || !self.dirty || self.waiting {
            return;
        }
        let (w, h) = self.size;
        let Some(pm) = tiny_skia::Pixmap::new(w, h) else { return };
        let mut cv = crate::gfx::Canvas::Cpu(pm);
        self.face.draw(&mut cv, &mut self.text, wall(), Instant::now());
        #[allow(irrefutable_let_patterns)]
        let crate::gfx::Canvas::Cpu(pm) = cv else { return };
        self.dirty = false;
        self.drew = Instant::now();
        let Ok((buffer, canvas)) = self.pool.create_buffer(w as i32, h as i32, w as i32 * 4, wl_shm::Format::Argb8888) else { return };
        // Premultiplied RGBA into ARGB8888 (BGRA in memory).
        for (d, s) in canvas.chunks_exact_mut(4).zip(pm.data().chunks_exact(4)) {
            d.copy_from_slice(&[s[2], s[1], s[0], s[3]]);
        }
        let surface = self.window.wl_surface();
        surface.damage_buffer(0, 0, w as i32, h as i32);
        surface.frame(&self.qh, surface.clone());
        if buffer.attach_to(surface).is_ok() {
            surface.commit();
            self.waiting = true;
        }
    }

    fn point(&mut self, at: Option<(f32, f32)>) {
        self.face.at = at;
        let id = at.and_then(|(x, y)| self.face.hit_at(x, y)).map(|h| h.id.clone()).unwrap_or_default();
        if id == self.hover {
            return;
        }
        let shape = if matches!(id.as_str(), "" | "move" | "glass" | "time") { Shape::Default } else { Shape::Pointer };
        if let Some(s) = &self.shape {
            s.set_shape(self.enter_serial, shape);
        }
        self.hover = id;
        self.dirty = true;
    }

    fn key(&mut self, k: Key) {
        self.face.key(&k);
        self.dirty = true;
    }

    fn stop_repeat(&mut self) {
        if let Some(t) = self.repeat.take() {
            self.lp.remove(t);
        }
    }

    fn start_repeat(&mut self, k: Key) {
        use crate::view::keys;
        // (Only what is gone through: nothing starts or stops twice.)
        if self.kbd.rate <= 0 || !matches!(k.code, keys::UP | keys::DOWN | keys::BACKSPACE) {
            return;
        }
        let every = Duration::from_millis((1000 / self.kbd.rate) as u64);
        let t = self.lp.insert_source(Timer::from_duration(Duration::from_millis(self.kbd.delay.max(1) as u64)), move |_, _, s: &mut Sand| {
            s.key(k.clone());
            TimeoutAction::ToDuration(every)
        });
        self.repeat = t.ok();
    }
}

// ---- Wayland ------------------------------------------------------------------------

impl WindowHandler for Sand {
    fn request_close(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Window) {
        self.exit = true;
    }
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, w: &Window, cfg: WindowConfigure, _: u32) {
        if w != &self.window {
            return;
        }
        let new = |n: Option<std::num::NonZeroU32>, was: u32| n.map_or(was, |v| v.get()).clamp(32, 8192);
        self.size = if self.face.small { SMALL } else { (new(cfg.new_size.0, self.size.0), new(cfg.new_size.1, self.size.1)) };
        self.configured = true;
        self.waiting = false;
        self.dirty = true;
    }
}

impl CompositorHandler for Sand {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: i32) {}
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, s: &wl_surface::WlSurface, _: u32) {
        if s == self.window.wl_surface() {
            // (Drawn again when what it shows changes; at once if it was out
            // of sight for a while and is behind.)
            self.waiting = false;
            self.dirty |= self.drew.elapsed() > Duration::from_millis(1100) && self.face.next(wall(), Instant::now(), self.front).is_some();
        }
    }
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}

impl OutputHandler for Sand {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl PointerHandler for Sand {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for ev in events {
            if &ev.surface != self.window.wl_surface() {
                continue;
            }
            let at = (ev.position.0 as f32, ev.position.1 as f32);
            match ev.kind {
                PointerEventKind::Enter { serial } => {
                    self.enter_serial = serial;
                    self.hover = "?".into();
                    self.point(Some(at));
                }
                PointerEventKind::Leave { .. } => {
                    self.pressed = None;
                    self.point(None);
                }
                PointerEventKind::Motion { .. } => self.point(Some(at)),
                PointerEventKind::Press { button: BTN_LEFT, serial, .. } => {
                    let id = self.face.hit_at(at.0, at.1).map(|h| h.id.clone());
                    if id.as_deref() == Some("move") {
                        if let Some(seat) = &self.seat {
                            self.window.move_(seat, serial);
                        }
                    }
                    self.pressed = id;
                }
                PointerEventKind::Release { button: BTN_LEFT, .. } => {
                    let id = self.face.hit_at(at.0, at.1).map(|h| h.id.clone());
                    if let Some(id) = self.pressed.take().filter(|p| Some(p) == id.as_ref()) {
                        self.face.click(&id);
                        self.dirty = true;
                    }
                }
                PointerEventKind::Axis { vertical, .. } => {
                    let v = if vertical.discrete != 0 { vertical.discrete as f64 * 120.0 } else { vertical.absolute * 12.0 };
                    let Some(id) = self.face.hit_at(at.0, at.1).map(|h| h.id.clone()) else { continue };
                    self.turned -= v;
                    while self.turned.abs() >= 120.0 {
                        let by = self.turned.signum();
                        self.turned -= 120.0 * by;
                        self.face.turn(&id, by as i64);
                        self.dirty = true;
                    }
                }
                _ => {}
            }
        }
    }
}

impl SeatHandler for Sand {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seats
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat, cap: Capability) {
        if cap == Capability::Pointer && self.pointer.is_none() {
            self.pointer = self.seats.get_pointer(qh, &seat).ok();
            if let (Some(c), Some(p)) = (&self.cursor, &self.pointer) {
                self.shape = Some(c.get_shape_device(p, qh));
            }
        }
        if cap == Capability::Keyboard && self.keyboard.is_none() {
            self.keyboard = Some(seat.get_keyboard(qh, ()));
        }
        self.seat = Some(seat);
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, cap: Capability) {
        if cap == Capability::Pointer {
            self.shape = None;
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

impl Dispatch<wl_keyboard::WlKeyboard, ()> for Sand {
    fn event(s: &mut Self, _: &wl_keyboard::WlKeyboard, event: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        use wl_keyboard::Event as E;
        match event {
            E::Keymap { fd, size, .. } => s.kbd.keymap(fd, size),
            E::Enter { .. } => s.front = true,
            E::Leave { .. } => {
                s.front = false;
                s.stop_repeat();
            }
            E::Modifiers { mods_depressed, mods_latched, mods_locked, group, .. } => s.kbd.modifiers(mods_depressed, mods_latched, mods_locked, group),
            E::RepeatInfo { rate, delay } => (s.kbd.rate, s.kbd.delay) = (rate, delay),
            E::Key { key, state, .. } => {
                s.stop_repeat();
                if state == WEnum::Value(wl_keyboard::KeyState::Pressed) {
                    let k = s.kbd.key(key);
                    s.key(k.clone());
                    s.start_repeat(k);
                }
            }
            _ => {}
        }
    }
}

impl ShmHandler for Sand {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for Sand {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState, SeatState];
}

delegate_compositor!(Sand);
delegate_output!(Sand);
delegate_shm!(Sand);
delegate_seat!(Sand);
delegate_pointer!(Sand);
delegate_xdg_shell!(Sand);
delegate_xdg_window!(Sand);
delegate_registry!(Sand);
