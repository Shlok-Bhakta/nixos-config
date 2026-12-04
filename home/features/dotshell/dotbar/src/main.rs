// dotbar: dotshell's bar as one small native process. A layer surface per
// monitor, drawn into shared memory on the CPU, only when something it shows
// changes. No toolkit, no GPU context, no scripting engine.
mod art;
mod bar;
mod draw;
mod sources;

use bar::{Act, Data, Hit, HEIGHT, STRIP};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, Region},
    delegate_compositor, delegate_layer, delegate_output, delegate_pointer, delegate_registry,
    delegate_seat, delegate_shm,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    reexports::{
        calloop::{
            channel::{self, Event as ChanEvent},
            generic::Generic,
            timer::{TimeoutAction, Timer},
            EventLoop, Interest, LoopHandle, Mode, PostAction,
        },
        calloop_wayland_source::WaylandSource,
        client::{
            globals::registry_queue_init,
            protocol::{wl_output, wl_pointer, wl_seat, wl_shm, wl_surface},
            Connection, QueueHandle,
        },
        protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::{Shape, WpCursorShapeDeviceV1},
    },
    seat::{
        pointer::{cursor_shape::CursorShapeManager, PointerEvent, PointerEventKind, PointerHandler},
        Capability, SeatHandler, SeatState,
    },
    shell::{
        wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface, LayerSurfaceConfigure},
        WaylandSurface,
    },
    shm::{slot::SlotPool, Shm, ShmHandler},
};
use std::io::Read;
use std::process::{Child, Command};
use std::time::Duration;
use tiny_skia::Pixmap;

enum Msg {
    NetPoke,
    Net(sources::Net),
    Volume(f32, bool),
}

struct Bar {
    output: wl_output::WlOutput,
    monitor: String,
    layer: LayerSurface,
    pixmap: Option<Pixmap>,
    drawn: Option<Data>,
    hits: Vec<Hit>,
    sprites: bar::Sprites,
}

struct App {
    registry: RegistryState,
    seat: SeatState,
    outputs: OutputState,
    compositor: CompositorState,
    layer_shell: LayerShell,
    shm: Shm,
    pool: SlotPool,
    cursor: Option<CursorShapeManager>,
    pointer: Option<wl_pointer::WlPointer>,
    shape: Option<WpCursorShapeDeviceV1>,
    enter_serial: u32,
    over_hit: bool,
    turned: f64,
    bars: Vec<Bar>,
    data: Data,
    urgent: Vec<i64>,
    cpu: sources::Cpu,
    sys: sources::Sysfs,
    awake: Option<Child>,
    net_pending: bool,
    tx: channel::Sender<Msg>,
}

impl App {
    fn spaces(&mut self) {
        let (ws, active, focused) = sources::workspaces(&self.urgent);
        // A workspace you are on is no longer asking for you.
        self.urgent.retain(|id| !active.iter().any(|a| a.1 == *id));
        let ws = ws.into_iter().map(|mut w| { w.urgent = self.urgent.contains(&w.id); w }).collect();
        self.data.ws = ws;
        self.data.active = active;
        self.data.focused = focused;
    }

    fn draw_all(&mut self, qh: &QueueHandle<Self>) {
        for i in 0..self.bars.len() {
            self.draw(i, qh);
        }
    }

    fn draw(&mut self, i: usize, _qh: &QueueHandle<Self>) {
        let bar = &mut self.bars[i];
        let Some(pm) = bar.pixmap.as_mut() else { return };
        if bar.drawn.as_ref() == Some(&self.data) {
            return;
        }
        bar.hits = bar::render(pm, &mut bar.sprites, &self.data, &bar.monitor);
        bar.drawn = Some(self.data.clone());
        let (w, h) = (pm.width() as i32, pm.height() as i32);
        let Ok((buffer, canvas)) = self.pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888) else { return };
        // tiny-skia is RGBA; wl_shm ARGB8888 is BGRA in memory. Both premultiplied.
        for (dst, src) in canvas.chunks_exact_mut(4).zip(pm.data().chunks_exact(4)) {
            dst[0] = src[2];
            dst[1] = src[1];
            dst[2] = src[0];
            dst[3] = src[3];
        }
        let surface = bar.layer.wl_surface();
        surface.damage_buffer(0, 0, w, h);
        if buffer.attach_to(surface).is_ok() {
            bar.layer.commit();
        }
    }

    fn act(&mut self, act: &Act, button: u32) {
        const MIDDLE: u32 = 0x112;
        match act {
            Act::Space(id, name) => focus_space(*id, name),
            Act::Panel(p) => panel(p),
            Act::Sun => panel("Sys"),
            Act::Sound if button == MIDDLE => sources::spawn(&["wpctl", "set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"]),
            Act::Sound => panel("Sound"),
            Act::Cup => {
                if let Some(mut c) = self.awake.take() {
                    let _ = c.kill();
                    let _ = c.wait();
                } else {
                    self.awake = Command::new("systemd-inhibit")
                        .args(["--what=idle", "--who=dotbar", "--why=Keep awake", "--mode=block", "sleep", "infinity"])
                        .spawn()
                        .ok();
                }
                self.data.awake = self.awake.is_some();
            }
            Act::Empty => {}
        }
    }

    fn notch(&mut self, act: &Act, dir: i32) {
        match act {
            Act::Space(..) => {
                let Some(active) = self.data.active.iter().find(|a| a.0 == self.data.focused).map(|a| a.1) else { return };
                let mine: Vec<_> = self.data.ws.iter().filter(|w| w.monitor == self.data.focused).collect();
                if let Some(i) = mine.iter().position(|w| w.id == active) {
                    let j = i as i32 - dir;
                    if j >= 0 && (j as usize) < mine.len() {
                        focus_space(mine[j as usize].id, &mine[j as usize].name);
                    }
                }
            }
            Act::Sound => {
                let step = if dir > 0 { "5%+" } else { "5%-" };
                sources::spawn(&["wpctl", "set-volume", "-l", "1", "@DEFAULT_AUDIO_SINK@", step]);
            }
            Act::Sun => {
                let step = if dir > 0 { "5%+" } else { "5%-" };
                sources::spawn(&["brightnessctl", "-q", "set", step]);
            }
            _ => {}
        }
    }

    fn hit_at(&self, surface: &wl_surface::WlSurface, x: f64) -> Option<Act> {
        let bar = self.bars.iter().find(|b| b.layer.wl_surface() == surface)?;
        // The last match is the most specific (the first entry is the whole strip).
        bar.hits.iter().rev().find(|h| (x as f32) >= h.x0 && (x as f32) < h.x1).map(|h| h.act.clone())
    }
}

fn focus_space(id: i64, name: &str) {
    if id > 0 {
        sources::dispatch(&format!("hl.dsp.focus({{ workspace = {id} }})"));
    } else {
        sources::dispatch(&format!("hl.dsp.focus({{ workspace = \"name:{name}\" }})"));
    }
}

// The dropdowns are still dotshell's.
fn panel(name: &str) {
    sources::spawn(&["qs", "-c", "dotshell", "ipc", "call", "panel", "toggle", name]);
}

fn main() {
    // musl looks for zones only in fixed places; honour TZDIR (as on NixOS
    // sessions that set TZ by name) by handing it the file itself.
    if let (Ok(tz), Ok(dir)) = (std::env::var("TZ"), std::env::var("TZDIR")) {
        let file = std::path::Path::new(&dir).join(tz.trim_start_matches(':'));
        if !tz.starts_with('/') && file.exists() {
            std::env::set_var("TZ", file);
        }
    }
    if std::env::args().nth(1).as_deref() == Some("--bench") {
        let mut d = Data::default();
        d.ws = (1..=5).map(|i| bar::Ws { id: i, name: i.to_string(), monitor: "M".into(), urgent: false }).collect();
        d.active = vec![("M".into(), 2)];
        d.focused = "M".into();
        d.time = "12:34".into();
        d.cores = vec![1, 0, 2, 0, 0, 3, 0, 1];
        d.battery = 0.8;
        d.brightness = 0.5;
        d.wifi = Some(70);
        d.volume = 0.4;
        let mut pm = Pixmap::new(1920, HEIGHT).unwrap();
        let mut sp = bar::Sprites::default();
        bar::render(&mut pm, &mut sp, &d, "M");
        let t = std::time::Instant::now();
        for i in 0..200 {
            d.cores[0] = (i % 2) as u8;
            bar::render(&mut pm, &mut sp, &d, "M");
        }
        println!("render: {:.2} ms", t.elapsed().as_secs_f64() * 1000.0 / 200.0);
        return;
    }
    let conn = Connection::connect_to_env().expect("no Wayland display");
    let (globals, queue) = registry_queue_init::<App>(&conn).expect("registry");
    let qh = queue.handle();
    let mut lp: EventLoop<App> = EventLoop::try_new().expect("event loop");
    let h: LoopHandle<App> = lp.handle();
    WaylandSource::new(conn.clone(), queue).insert(h.clone()).expect("wayland source");

    let shm = Shm::bind(&globals, &qh).expect("wl_shm");
    let pool = SlotPool::new(1920 * HEIGHT as usize * 4, &shm).expect("pool");
    let (tx, rx) = channel::channel::<Msg>();
    let mut app = App {
        registry: RegistryState::new(&globals),
        seat: SeatState::new(&globals, &qh),
        outputs: OutputState::new(&globals, &qh),
        compositor: CompositorState::bind(&globals, &qh).expect("wl_compositor"),
        layer_shell: LayerShell::bind(&globals, &qh).expect("layer shell"),
        shm,
        pool,
        cursor: CursorShapeManager::bind(&globals, &qh).ok(),
        pointer: None,
        shape: None,
        enter_serial: 0,
        over_hit: false,
        turned: 0.0,
        bars: vec![],
        data: Data::default(),
        urgent: vec![],
        cpu: sources::Cpu::default(),
        sys: sources::Sysfs::probe(),
        awake: None,
        net_pending: false,
        tx: tx.clone(),
    };

    // First facts.
    app.spaces();
    app.data.time = sources::clock().0;
    app.cpu.sample();
    (app.data.battery, app.data.charging) = app.sys.battery();
    app.data.brightness = app.sys.brightness();
    (app.data.bt_present, app.data.bt_on) = sources::bluetooth();

    // Messages from watcher threads.
    h.insert_source(rx, |ev, _, app: &mut App| {
        if let ChanEvent::Msg(m) = ev {
            match m {
                Msg::NetPoke => {
                    // A reconnect prints a burst of lines; read once it goes quiet.
                    if !app.net_pending {
                        app.net_pending = true;
                        let tx = app.tx.clone();
                        std::thread::spawn(move || {
                            std::thread::sleep(Duration::from_millis(500));
                            let _ = tx.send(Msg::Net(sources::net()));
                        });
                    }
                }
                Msg::Net(n) => {
                    app.net_pending = false;
                    app.data.wifi = n.wifi;
                    app.data.wired = n.wired;
                    app.data.vpn = n.vpn;
                }
                Msg::Volume(v, m) => {
                    app.data.volume = v;
                    app.data.muted = m;
                }
            }
        }
    })
    .unwrap();

    // Hyprland's event stream: anything about workspaces or monitors means re-read.
    if let Some(dir) = sources::hypr_dir() {
        if let Ok(stream) = std::os::unix::net::UnixStream::connect(dir.join(".socket2.sock")) {
            stream.set_nonblocking(true).ok();
            let mut pending = String::new();
            h.insert_source(Generic::new(stream, Interest::READ, Mode::Level), move |_, s, app: &mut App| {
                let mut buf = [0u8; 8192];
                let mut changed = false;
                loop {
                    match (&**s).read(&mut buf) {
                        Ok(0) => return Ok(PostAction::Remove),
                        Ok(n) => pending.push_str(&String::from_utf8_lossy(&buf[..n])),
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                        Err(_) => return Ok(PostAction::Remove),
                    }
                }
                while let Some(i) = pending.find('\n') {
                    let line: String = pending.drain(..=i).collect();
                    let (ev, arg) = line.trim_end().split_once(">>").unwrap_or((line.trim_end(), ""));
                    match ev {
                        "urgent" => {
                            if let Some(id) = sources::window_space(arg) {
                                if !app.urgent.contains(&id) {
                                    app.urgent.push(id);
                                }
                                changed = true;
                            }
                        }
                        e if e.starts_with("workspace") || e.starts_with("focusedmon") || e.starts_with("createworkspace")
                            || e.starts_with("destroyworkspace") || e.starts_with("moveworkspace") || e.starts_with("renameworkspace")
                            || e.starts_with("monitoradded") || e.starts_with("monitorremoved") => changed = true,
                        _ => {}
                    }
                }
                if changed {
                    app.spaces();
                }
                Ok(PostAction::Continue)
            })
            .unwrap();
        }
    }

    // Kernel uevents: battery and charger changes arrive as they happen.
    if let Some(fd) = sources::uevents() {
        h.insert_source(Generic::new(fd, Interest::READ, Mode::Level), |_, fd, app: &mut App| {
            let mut buf = [0u8; 4096];
            let mut power = false;
            loop {
                let n = unsafe { libc::recv(std::os::fd::AsRawFd::as_raw_fd(&**fd), buf.as_mut_ptr() as *mut _, buf.len(), 0) };
                if n <= 0 {
                    break;
                }
                if buf[..n as usize].windows(23).any(|w| w == b"SUBSYSTEM=power_supply\0") {
                    power = true;
                }
            }
            if power {
                (app.data.battery, app.data.charging) = app.sys.battery();
            }
            Ok(PostAction::Continue)
        })
        .unwrap();
    }

    // Clock: wake on the minute.
    h.insert_source(Timer::from_duration(Duration::from_secs(sources::clock().1)), |_, _, app: &mut App| {
        let (t, next) = sources::clock();
        app.data.time = t;
        TimeoutAction::ToDuration(Duration::from_secs(next))
    })
    .unwrap();
    // Processor glyph: changes only when a thread changes step.
    h.insert_source(Timer::from_duration(Duration::from_secs(2)), |_, _, app: &mut App| {
        if let Some(l) = app.cpu.sample() {
            app.data.cores = l;
        }
        TimeoutAction::ToDuration(Duration::from_secs(2))
    })
    .unwrap();
    // Backlight keys and rfkill do not announce themselves.
    h.insert_source(Timer::from_duration(Duration::from_secs(5)), |_, _, app: &mut App| {
        app.data.brightness = app.sys.brightness();
        (app.data.bt_present, app.data.bt_on) = sources::bluetooth();
        TimeoutAction::ToDuration(Duration::from_secs(5))
    })
    .unwrap();
    // Battery as a fallback if uevents are not delivered; Wi-Fi signal drifts silently.
    h.insert_source(Timer::from_duration(Duration::from_secs(60)), |_, _, app: &mut App| {
        (app.data.battery, app.data.charging) = app.sys.battery();
        let _ = app.tx.send(Msg::NetPoke);
        TimeoutAction::ToDuration(Duration::from_secs(60))
    })
    .unwrap();

    // Watchers.
    let t = tx.clone();
    sources::watch_lines(&["nmcli", "monitor"], move |_| { let _ = t.send(Msg::NetPoke); });
    let _ = tx.send(Msg::NetPoke);
    let t = tx.clone();
    std::thread::spawn(move || {
        if let Some((v, m)) = sources::volume() {
            let _ = t.send(Msg::Volume(v, m));
        }
    });
    let t = tx.clone();
    sources::watch_lines(&["pactl", "subscribe"], move |line| {
        if line.contains("sink") || line.contains("server") {
            if let Some((v, m)) = sources::volume() {
                let _ = t.send(Msg::Volume(v, m));
            }
        }
    });

    loop {
        lp.dispatch(None, &mut app).expect("dispatch");
        app.draw_all(&qh);
    }
}

// ---- Wayland plumbing -----------------------------------------------------------

impl App {
    fn add_bar(&mut self, qh: &QueueHandle<Self>, output: wl_output::WlOutput) {
        let monitor = self.outputs.info(&output).and_then(|i| i.name).unwrap_or_default();
        let surface = self.compositor.create_surface(qh);
        let layer = self.layer_shell.create_layer_surface(qh, surface, Layer::Top, Some("dotshell-bar"), Some(&output));
        layer.set_anchor(Anchor::TOP | Anchor::LEFT | Anchor::RIGHT);
        layer.set_size(0, HEIGHT);
        layer.set_exclusive_zone(STRIP as i32);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        // Only the strip takes the pointer; the bloom below it is click-through.
        if let Ok(region) = Region::new(&self.compositor) {
            region.add(0, 0, 1 << 15, STRIP as i32);
            layer.wl_surface().set_input_region(Some(region.wl_region()));
        }
        layer.commit();
        self.bars.push(Bar { output, monitor, layer, pixmap: None, drawn: None, hits: vec![], sprites: Default::default() });
    }
}

impl LayerShellHandler for App {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        self.bars.retain(|b| &b.layer != layer);
    }
    fn configure(&mut self, _: &Connection, qh: &QueueHandle<Self>, layer: &LayerSurface, cfg: LayerSurfaceConfigure, _: u32) {
        let Some(i) = self.bars.iter().position(|b| &b.layer == layer) else { return };
        let w = if cfg.new_size.0 == 0 { 1920 } else { cfg.new_size.0 };
        let bar = &mut self.bars[i];
        if bar.pixmap.as_ref().map(|p| p.width()) != Some(w) {
            bar.pixmap = Pixmap::new(w, HEIGHT);
            bar.drawn = None;
        }
        self.draw(i, qh);
    }
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }
    fn new_output(&mut self, _: &Connection, qh: &QueueHandle<Self>, output: wl_output::WlOutput) {
        self.add_bar(qh, output);
    }
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        let name = self.outputs.info(&output).and_then(|i| i.name).unwrap_or_default();
        for b in self.bars.iter_mut().filter(|b| b.output == output) {
            if b.monitor != name {
                b.monitor = name.clone();
                b.drawn = None;
            }
        }
    }
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        self.bars.retain(|b| b.output != output);
    }
}

impl PointerHandler for App {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for ev in events {
            match ev.kind {
                PointerEventKind::Enter { serial } => {
                    self.enter_serial = serial;
                    self.over_hit = false;
                    if let Some(s) = &self.shape {
                        s.set_shape(serial, Shape::Default);
                    }
                }
                PointerEventKind::Motion { .. } => {
                    let over = !matches!(self.hit_at(&ev.surface, ev.position.0), None | Some(Act::Empty));
                    if over != self.over_hit {
                        self.over_hit = over;
                        if let Some(s) = &self.shape {
                            s.set_shape(self.enter_serial, if over { Shape::Pointer } else { Shape::Default });
                        }
                    }
                }
                PointerEventKind::Press { button, .. } => {
                    if let Some(a) = self.hit_at(&ev.surface, ev.position.0) {
                        self.act(&a, button);
                    }
                }
                PointerEventKind::Axis { vertical, .. } => {
                    // One step per wheel notch, however the device chops it up.
                    let v = if vertical.discrete != 0 { vertical.discrete as f64 * 120.0 } else { vertical.absolute * 8.0 };
                    self.turned -= v;
                    while self.turned.abs() >= 120.0 {
                        let dir = if self.turned > 0.0 { 1 } else { -1 };
                        self.turned -= 120.0 * dir as f64;
                        if let Some(a) = self.hit_at(&ev.surface, ev.position.0) {
                            self.notch(&a, dir);
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat, cap: Capability) {
        if cap == Capability::Pointer && self.pointer.is_none() {
            if let Ok(p) = self.seat.get_pointer(qh, &seat) {
                self.shape = self.cursor.as_ref().map(|c| c.get_shape_device(&p, qh));
                self.pointer = Some(p);
            }
        }
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, cap: Capability) {
        if cap == Capability::Pointer {
            if let Some(p) = self.pointer.take() {
                p.release();
            }
            self.shape = None;
        }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl CompositorHandler for App {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: i32) {}
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {}
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState, SeatState];
}

delegate_compositor!(App);
delegate_output!(App);
delegate_shm!(App);
delegate_seat!(App);
delegate_pointer!(App);
delegate_layer!(App);
delegate_registry!(App);
