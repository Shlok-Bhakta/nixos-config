// The pictures of the screens. Every screen is asked for at once
// (wlr-screencopy, which Hyprland answers with its next frame), into shared
// memory; and the very buffer the compositor filled is what the frozen
// screen shows, on a surface as large as the screen, so there is nothing
// between the two that could change a pixel. The lattice is a surface of its
// own above it.
//
// A frame of every screen costs as much memory as the screens have pixels.
// They go when the lattices do: after the cut, one frame later.
use super::select::{windows as parse, Field, SelectView};
use super::{Sel, What};
use crate::app::{App, Kind};
use crate::ui::flow::Glide;
use smithay_client_toolkit::{
    compositor::Region,
    reexports::{
        calloop::timer::{TimeoutAction, Timer},
        client::{
            protocol::{wl_output, wl_shm, wl_surface},
            Connection, Dispatch, Proxy, QueueHandle, WEnum,
        },
        protocols::wp::viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter},
        protocols_wlr::screencopy::v1::client::{
            zwlr_screencopy_frame_v1::{self as frame, ZwlrScreencopyFrameV1 as Frame},
            zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1 as Manager,
        },
    },
    shell::{
        wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerSurface, LayerSurfaceConfigure},
        WaylandSurface,
    },
    shm::slot::{Buffer, Slot, SlotPool},
};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

/// A screen that has not answered by then is asleep or gone; if none has,
/// today's tool takes over (`dotshell msg shot` fails).
const LONG: Duration = Duration::from_millis(500);
/// Old things leave first, but no longer than this.
const CLEAR: Duration = Duration::from_millis(80);
/// The launcher, the key list and the countdown go with Hyprland's own fade
/// (fadeLayersOut in hyprland.lua, 150 ms) and a frame.
const HUSH: Duration = Duration::from_millis(170);
/// The flight's first frame, seen or not.
const HIDDEN: Duration = Duration::from_millis(120);

/// From the message to the last frozen screen's end.
pub struct Shot {
    id: u32,
    since: Instant,
    /// Who asked, until there is an answer.
    asker: Option<UnixStream>,
    screens: Vec<Screen>,
    pub shown: bool,
}

struct Screen {
    monitor: String,
    size: (i32, i32),
    turn: wl_output::Transform,
    frame: Option<Frame>,
    said: Option<(wl_shm::Format, u32, u32, u32)>,
    flipped: bool,
    pool: Option<(SlotPool, Slot, Buffer)>,
    ready: bool,
    face: Option<Face>,
}

/// The frozen picture's surface.
struct Face {
    port: WpViewport,
    layer: LayerSurface,
    /// The size the compositor gave it.
    given: Option<(u32, u32)>,
    /// What it shows (as `pool`'s buffer, but solid).
    _shows: Option<Buffer>,
}

impl Drop for Screen {
    fn drop(&mut self) {
        if let Some(f) = self.frame.take() {
            f.destroy();
        }
        if let Some(f) = &self.face {
            f.port.destroy();
        }
    }
}

/// A new surface is drawn over the ones there are in its layer. Hyprland does
/// that (and the tools this stands in for count on it too); the protocol
/// leaves it open, and the Sway this is tested with has it the other way
/// round: DOTSHELL_STACK=down.
fn stacks_down() -> bool {
    std::env::var("DOTSHELL_STACK").is_ok_and(|v| v == "down")
}

/// `dotshell msg shot`, `take` for a film (take/), or `pick`. Answers "ok" once the
/// screens are frozen (or there is nothing to do); anything else, or nothing,
/// and the screenshot's bind takes the whole screen with grim.
pub fn ask(app: &mut App, asker: UnixStream, what: What) {
    let since = Instant::now();
    // Given up on us already (and taken the other tool).
    let mut b = [0u8; 1];
    asker.set_nonblocking(true).ok();
    if let Ok(0) = std::io::Read::read(&mut (&asker), &mut b) {
        return;
    }
    // Not in the picture, whoever takes it: the keyboard (Super may have
    // been held for this), and what was closed and is fading.
    crate::keybed::off(app);
    app.unfade();
    if crate::idle::locked() {
        // (Nor is there one left from before the lock.)
        super::purge(app);
        return crate::ipc::reply(&asker, "ok");
    }
    if app.shot.as_ref().is_some_and(|s| s.shown) {
        match app.st.contact.sel.as_mut().filter(|s| !s.over) {
            // The other's key: what is chosen is for that, now.
            Some(s) if s.what() != what => {
                s.turn(what);
                app.close_kind(Kind::Flight);
                super::peek(app, None);
                app.aim();
                app.dirty_kind(Kind::Select);
            }
            Some(_) if what == What::Colour => super::handle(app, super::Ask::Pick),
            // Its own once more: all of this screen.
            Some(s) => {
                if let Some((m, cut)) = s.whole() {
                    super::take(app, &m, cut);
                }
            }
            None => {}
        }
    }
    // Dropped, and the program has not said that it has it: no reason to wait.
    if app.lift.as_ref().is_some_and(|l| l.dropped) {
        super::hand::set_aside(app);
    }
    if app.asked.is_some() || app.shot.is_some() || app.lift.is_some() {
        return crate::ipc::reply(&asker, "ok");
    }
    if app.shooter.is_none() || app.viewporter.is_none() || !app.can_copy() {
        return crate::ipc::reply(&asker, "cannot take a picture here");
    }
    // (With something done on a table, that is put away first, to its corner.
    // Pressed once more, this is meant.)
    if app.st.bench.as_ref().is_some_and(|t| t.open && t.on.marked()) {
        crate::bench::back(app);
        return crate::ipc::reply(&asker, "ok");
    }
    app.asked = Some((since, asker, what));
    // Nor is the print before.
    super::send_off(app, true);
    go(app);
    if app.asked.is_some() {
        let _ = app.lp.insert_source(Timer::from_duration(CLEAR.max(hushes(app))), |_, _, app: &mut App| {
            if app.asked.is_none() {
                return TimeoutAction::Drop;
            }
            super::end(app);
            go(app);
            // (Something else was closed meanwhile.)
            TimeoutAction::ToDuration(hushes(app).max(Duration::from_millis(5)))
        });
    }
}

/// How much longer Hyprland fades what was closed last.
fn hushes(app: &App) -> Duration {
    app.hushed.map_or(Duration::ZERO, |t| HUSH.saturating_sub(t.elapsed()))
}

/// Whoever asked is told that it is dealt with, whatever became of it: any
/// other answer, or none, and the bind runs grim, on the lock.
pub fn call_off(app: &mut App) {
    let waits = app.asked.take().map(|a| a.1);
    let taken = app.shot.take().and_then(|mut s| s.asker.take());
    for a in waits.iter().chain(&taken) {
        crate::ipc::reply(a, "ok");
    }
}

/// Asks for the screens' pictures as soon as nothing of ours is in the way.
pub fn go(app: &mut App) {
    if app.asked.is_none() || app.wins.iter().any(|w| matches!(w.kind, Kind::Print | Kind::Flight | Kind::Table)) || !hushes(app).is_zero() {
        return;
    }
    // Locked while it waited: no picture of that, and no other tool's either.
    if crate::idle::locked() {
        return call_off(app);
    }
    // (Once more: a tip may have been closed since.)
    crate::keybed::off(app);
    app.unfade();
    let Some((since, asker, what)) = app.asked.take() else { return };
    let Some(shooter) = app.shooter.clone() else { return };
    app.shots = app.shots.wrapping_add(1);
    let id = app.shots;
    let mut screens = vec![];
    let outputs: Vec<_> = app.outputs.outputs().collect();
    for o in &outputs {
        let Some(info) = app.outputs.info(o) else { continue };
        let (Some(monitor), Some(size)) = (info.name.clone(), info.logical_size) else { continue };
        let frame = shooter.capture_output(0, o, &app.qh, id);
        screens.push(Screen { monitor, size, turn: info.transform, frame: Some(frame), said: None, flipped: false, pool: None, ready: false, face: None });
    }
    if screens.is_empty() {
        return crate::ipc::reply(&asker, "no screen");
    }
    app.flush();
    app.shot = Some(Shot { id, since, asker: Some(asker), screens, shown: false });
    // Where the windows are, for a click: asked now, as the picture is taken.
    let found = windows();
    let focused = app.st.bar.focused.clone();
    let fields: Vec<Field> = app
        .shot
        .iter()
        .flat_map(|s| &s.screens)
        .map(|s| {
            let w = found.iter().find(|w| w.0 == s.monitor);
            Field { monitor: s.monitor.clone(), size: (s.size.0 as f32, s.size.1 as f32), px: (1, 1), aims: w.map_or(vec![], |w| w.1.clone()), full: w.is_some_and(|w| w.2), lattice: Glide::still(0.0) }
        })
        .collect();
    let names: Vec<_> = fields.iter().map(|f| f.monitor.clone()).collect();
    let mut sel = Sel::new(fields, focused);
    sel.turn(what);
    app.st.contact.sel = Some(sel);
    app.st.contact.scrims.clear();
    let lattices = |app: &mut App| {
        for m in &names {
            if let Some(o) = app.output_named(m) {
                app.open(Kind::Select, o, Box::new(SelectView::new(m.clone())));
            }
        }
    };
    if stacks_down() {
        lattices(app);
        faces(app);
    } else {
        faces(app);
        lattices(app);
    }
    app.flush();
    let _ = app.lp.insert_source(Timer::from_duration(LONG), move |_, _, app: &mut App| {
        if app.shot.as_ref().is_some_and(|s| s.id == id && !s.shown) {
            // Those that answered are enough.
            let late: Vec<_> = app.shot.iter().flat_map(|s| &s.screens).filter(|s| !s.whole()).map(|s| s.monitor.clone()).collect();
            late.iter().for_each(|m| uncover(app, m));
            show(app);
        }
        TimeoutAction::Drop
    });
}

/// The surfaces the pictures will be shown on, waiting without one.
fn faces(app: &mut App) {
    let Some(porter) = app.viewporter.clone() else { return };
    let outputs: Vec<_> = app.outputs.outputs().map(|o| (app.monitor_of(&o), o)).collect();
    for s in app.shot.iter_mut().flat_map(|s| s.screens.iter_mut()) {
        let Some((_, o)) = outputs.iter().find(|o| o.0 == s.monitor) else { continue };
        let surface = app.compositor.create_surface(&app.qh);
        // (The lattice over it has the pointer.)
        if let Ok(r) = Region::new(&app.compositor) {
            surface.set_input_region(Some(r.wl_region()));
        }
        let port = porter.get_viewport(&surface, &app.qh, ());
        let layer = app.layer_shell.create_layer_surface(&app.qh, surface, Layer::Overlay, Some("dotshell-frozen"), Some(o));
        layer.set_anchor(Anchor::all());
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        layer.commit();
        s.face = Some(Face { port, layer, given: None, _shows: None });
    }
}

/// Per screen its windows, the topmost first, and whether it is all one.
pub fn windows() -> Vec<(String, Vec<super::Rect>, bool)> {
    let json = |q: &str| serde_json::from_str::<serde_json::Value>(&crate::sources::hypr(q)?).ok();
    match (json("j/clients"), json("j/monitors")) {
        (Some(c), Some(m)) => parse(&c, &m),
        _ => vec![],
    }
}

/// All screens are there: they freeze, together.
fn show(app: &mut App) {
    let Some(shot) = app.shot.as_mut().filter(|s| !s.shown) else { return };
    if !shot.screens.iter().all(Screen::whole) {
        return;
    }
    if crate::idle::locked() {
        return super::purge(app);
    }
    for s in shot.screens.iter_mut() {
        let (lies, px) = (s.lies(), s.upright());
        let (Some((pool, slot, _)), Some((f, w, h, stride)), Some(face)) = (s.pool.as_mut(), s.said, s.face.as_mut()) else { continue };
        let Some(given) = face.given else { continue };
        let Ok(shows) = pool.create_buffer_in(slot, w as i32, h as i32, stride as i32, solid(f)) else { continue };
        let surface = face.layer.wl_surface();
        face.port.set_destination(given.0 as i32, given.1 as i32);
        surface.set_buffer_transform(lies);
        if let Ok(r) = Region::new(&app.compositor) {
            r.add(0, 0, given.0 as i32, given.1 as i32);
            surface.set_opaque_region(Some(r.wl_region()));
        }
        if shows.attach_to(surface).is_err() {
            continue;
        }
        surface.damage_buffer(0, 0, w as i32, h as i32);
        surface.frame(&app.qh, surface.clone());
        surface.commit();
        face._shows = Some(shows);
        if let Some(f) = app.st.contact.sel.as_mut().and_then(|c| c.fields.iter_mut().find(|f| f.monitor == s.monitor)) {
            f.px = px;
        }
    }
    shot.shown = true;
    if let Some(a) = shot.asker.take() {
        crate::ipc::reply(&a, "ok");
    }
    if trace() {
        eprintln!("shot: pictures taken and sent {:.1} ms after the message", shot.since.elapsed().as_secs_f64() * 1000.0);
    }
    app.flush();
    app.dirty_kind(Kind::Select);
    super::peek(app, None);
}

fn trace() -> bool {
    std::env::var_os("DOTSHELL_TRACE").is_some()
}

/// The compositor has shown a frame with a frozen screen in it.
pub fn seen(app: &App, surface: &wl_surface::WlSurface) {
    if let Some(s) = app.shot.as_ref().filter(|s| trace() && s.screens.iter().filter_map(|s| s.face.as_ref()).any(|f| f.layer.wl_surface() == surface)) {
        eprintln!("shot: frozen on screen {:.1} ms after the message", s.since.elapsed().as_secs_f64() * 1000.0);
    }
}

pub fn configured(app: &mut App, layer: &LayerSurface, cfg: &LayerSurfaceConfigure) -> bool {
    let Some(f) = app.shot.iter_mut().flat_map(|s| s.screens.iter_mut()).filter_map(|s| s.face.as_mut()).find(|f| &f.layer == layer) else { return false };
    let first = f.given.is_none();
    f.given = Some(cfg.new_size);
    if first {
        show(app);
    } else {
        // (The screen changed under it.)
        f.port.set_destination(cfg.new_size.0 as i32, cfg.new_size.1 as i32);
        f.layer.commit();
    }
    true
}

/// The compositor took one of the surfaces away.
pub fn closed(app: &mut App, layer: &LayerSurface) {
    if let Some(m) = app.shot.iter().flat_map(|s| &s.screens).find(|s| s.face.as_ref().is_some_and(|f| &f.layer == layer)).map(|s| s.monitor.clone()) {
        uncover(app, &m);
    }
}

/// The frozen screens have been let go of, and each goes when it has drawn
/// its last. One that is switched off draws no more: it goes all the same.
pub fn lets_go(app: &mut App) {
    if !app.st.contact.sel.as_mut().is_some_and(|s| s.over && !std::mem::replace(&mut s.goes, true)) {
        return;
    }
    let Some(id) = app.shot.as_ref().map(|s| s.id) else { return };
    let _ = app.lp.insert_source(Timer::from_duration(Duration::from_millis(1500)), move |_, _, app: &mut App| {
        while let Some(m) = app.shot.as_ref().filter(|s| s.id == id).and_then(|s| Some(s.screens.first()?.monitor.clone())) {
            uncover(app, &m);
        }
        TimeoutAction::Drop
    });
}

/// This screen is live again; with the last one the shot is over.
pub fn uncover(app: &mut App, monitor: &str) {
    let Some(shot) = app.shot.as_mut() else { return };
    // The lattice and the picture under it, in one go.
    app.wins.retain(|w| !(w.kind == Kind::Select && w.monitor == monitor));
    shot.screens.retain(|s| s.monitor != monitor);
    let last = shot.screens.is_empty();
    if let Some(s) = app.st.contact.sel.as_mut() {
        s.fields.retain(|f| f.monitor != monitor);
    }
    // (As large as the screen; the print has what it needs of it.)
    app.st.contact.scrims.remove(monitor);
    if !last {
        // (Escape may have been heard there: another takes that over.)
        return app.dirty_kind(Kind::Select);
    }
    if let Some(a) = app.shot.take().and_then(|mut s| s.asker.take()) {
        crate::ipc::reply(&a, if crate::idle::locked() { "ok" } else { "no picture" });
    }
    app.st.contact.sel = None;
    if app.st.contact.print.is_none() {
        app.close_kind(Kind::Flight);
    }
    app.shrink();
}

/// The print's surface has drawn, or will not in this long.
pub fn covers_wait(app: &mut App) {
    let _ = app.lp.insert_source(Timer::from_duration(HIDDEN), |_, _, app: &mut App| {
        super::set_off(app);
        TimeoutAction::Drop
    });
}

/// As `f`, but nothing shines through: what the screen's alpha holds is no
/// part of the picture.
pub fn solid(f: wl_shm::Format) -> wl_shm::Format {
    use wl_shm::Format as F;
    match f {
        F::Argb8888 => F::Xrgb8888,
        F::Abgr8888 => F::Xbgr8888,
        F::Rgba8888 => F::Rgbx8888,
        F::Bgra8888 => F::Bgrx8888,
        F::Argb2101010 => F::Xrgb2101010,
        F::Abgr2101010 => F::Xbgr2101010,
        f => f,
    }
}

/// A pixel's red, green and blue; None for a format that is not known.
pub fn colors(f: wl_shm::Format) -> Option<fn([u8; 4]) -> [u8; 3]> {
    use wl_shm::Format as F;
    // Ten bits to eight, to the nearest.
    fn ten(v: u32) -> u8 {
        (((v & 0x3ff) * 255 + 511) / 1023) as u8
    }
    Some(match solid(f) {
        F::Xrgb8888 => |p| [p[2], p[1], p[0]],
        F::Xbgr8888 => |p| [p[0], p[1], p[2]],
        F::Rgbx8888 => |p| [p[3], p[2], p[1]],
        F::Bgrx8888 => |p| [p[1], p[2], p[3]],
        F::Xrgb2101010 => |p| {
            let v = u32::from_le_bytes(p);
            [ten(v >> 20), ten(v >> 10), ten(v)]
        },
        F::Xbgr2101010 => |p| {
            let v = u32::from_le_bytes(p);
            [ten(v), ten(v >> 10), ten(v >> 20)]
        },
        _ => return None,
    })
}

/// Where a w x h upright picture's pixel lies in a buffer that is turned.
fn turned(t: wl_output::Transform, (x, y): (u32, u32), (w, h): (u32, u32)) -> (u32, u32) {
    use wl_output::Transform as T;
    match t {
        T::_90 => (y, w - 1 - x),
        T::_180 => (w - 1 - x, h - 1 - y),
        T::_270 => (h - 1 - y, x),
        T::Flipped => (w - 1 - x, y),
        T::Flipped90 => (y, x),
        T::Flipped180 => (x, h - 1 - y),
        T::Flipped270 => (h - 1 - y, w - 1 - x),
        _ => (x, y),
    }
}

/// How a buffer of bw x bh lies on a screen `size` large and turned by `t`.
/// Hyprland hands the picture over upright, others as the panel has it; that
/// shows in the sides unless they say nothing, and then it is Hyprland's way.
fn lies(t: wl_output::Transform, size: (i32, i32), (bw, bh): (u32, u32)) -> wl_output::Transform {
    use wl_output::Transform as T;
    let side = matches!(t, T::_90 | T::_270 | T::Flipped90 | T::Flipped270);
    if side && size.0 != size.1 && (size.0 > size.1) != (bw > bh) {
        t
    } else {
        T::Normal
    }
}

/// The pixels `cut` (x, y, w, h) of a picture, as RGBA.
fn crop(data: &[u8], f: wl_shm::Format, (bw, bh, stride): (u32, u32, u32), t: wl_output::Transform, cut: [u32; 4]) -> Option<Vec<u8>> {
    let of = colors(f)?;
    let side = !matches!(t, wl_output::Transform::Normal) && turned(t, (0, 1), (8, 8)).1 == turned(t, (0, 0), (8, 8)).1;
    let (w, h) = if side { (bh, bw) } else { (bw, bh) };
    let [x, y, cw, ch] = cut;
    if cw == 0 || ch == 0 || x + cw > w || y + ch > h {
        return None;
    }
    let mut out = Vec::with_capacity(cw as usize * ch as usize * 4);
    for v in y..y + ch {
        if t == wl_output::Transform::Normal {
            let row = &data[(v * stride + x * 4) as usize..][..cw as usize * 4];
            for p in row.chunks_exact(4) {
                let c = of([p[0], p[1], p[2], p[3]]);
                out.extend_from_slice(&[c[0], c[1], c[2], 255]);
            }
            continue;
        }
        for u in x..x + cw {
            let (bx, by) = turned(t, (u, v), (w, h));
            let i = (by * stride + bx * 4) as usize;
            let c = of([data[i], data[i + 1], data[i + 2], data[i + 3]]);
            out.extend_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }
    Some(out)
}

impl Screen {
    /// There is all it takes to show it.
    fn whole(&self) -> bool {
        self.ready && self.face.as_ref().is_some_and(|f| f.given.is_some())
    }

    fn lies(&self) -> wl_output::Transform {
        lies(self.turn, self.size, self.said.map_or((1, 1), |s| (s.1, s.2)))
    }

    /// Its size in its own pixels, as one sees it.
    fn upright(&self) -> (u32, u32) {
        let Some((_, w, h, _)) = self.said else { return (1, 1) };
        if self.lies() != wl_output::Transform::Normal { (h, w) } else { (w, h) }
    }
}

impl Shot {
    /// Cut out of a screen's picture.
    pub fn cut(&mut self, monitor: &str, cut: [u32; 4]) -> Option<Vec<u8>> {
        let s = self.screens.iter_mut().find(|s| s.monitor == monitor)?;
        let (f, w, h, stride) = s.said?;
        let t = s.lies();
        let (pool, slot, _) = s.pool.as_mut()?;
        crop(pool.raw_data_mut(slot), f, (w, h, stride), t, cut)
    }
}

impl App {
    /// Sends what has been asked of the compositor now.
    pub fn flush(&self) {
        if let Some(b) = self.shm.wl_shm().backend().upgrade() {
            let _ = b.flush();
        }
    }
}

impl Dispatch<Frame, u32> for App {
    fn event(app: &mut Self, proxy: &Frame, event: frame::Event, id: &u32, _: &Connection, _: &QueueHandle<Self>) {
        let Some(shot) = app.shot.as_mut().filter(|s| s.id == *id) else { return };
        let Some(s) = shot.screens.iter_mut().find(|s| s.frame.as_ref() == Some(proxy)) else { return };
        let mut copy = false;
        match event {
            frame::Event::Buffer { format: WEnum::Value(f), width, height, stride } => {
                if s.said.is_none() && colors(f).is_some() {
                    s.said = Some((f, width, height, stride));
                }
                copy = proxy.version() < 3;
            }
            frame::Event::BufferDone => copy = true,
            frame::Event::Flags { flags: WEnum::Value(f) } => s.flipped = f.contains(frame::Flags::YInvert),
            frame::Event::Ready { .. } => {
                if let (true, Some((pool, slot, _)), Some((_, _, h, stride))) = (s.flipped, s.pool.as_mut(), s.said) {
                    // Upside down: turned round here, once.
                    let (data, n) = (pool.raw_data_mut(slot), stride as usize);
                    for y in 0..h as usize / 2 {
                        let (a, b) = data.split_at_mut((h as usize - 1 - y) * n);
                        a[y * n..][..n].swap_with_slice(&mut b[..n]);
                    }
                }
                s.ready = true;
                if let Some(f) = s.frame.take() {
                    f.destroy();
                }
                if trace() {
                    eprintln!("shot: {} copied {:.1} ms after the message", s.monitor, shot.since.elapsed().as_secs_f64() * 1000.0);
                }
                return show(app);
            }
            frame::Event::Failed => {
                let m = s.monitor.clone();
                uncover(app, &m);
                return show(app);
            }
            _ => {}
        }
        if !copy || s.pool.is_some() {
            return;
        }
        let made = s.said.and_then(|(f, w, h, stride)| {
            let mut pool = SlotPool::new((stride * h) as usize, &app.shm).ok()?;
            let slot = pool.new_slot((stride * h) as usize).ok()?;
            let b = pool.create_buffer_in(&slot, w as i32, h as i32, stride as i32, f).ok()?;
            Some((pool, slot, b))
        });
        match made {
            Some(p) => {
                proxy.copy(p.2.wl_buffer());
                s.pool = Some(p);
            }
            None => {
                let m = s.monitor.clone();
                uncover(app, &m);
                show(app);
            }
        }
    }
}

impl Dispatch<Manager, ()> for App {
    fn event(_: &mut Self, _: &Manager, _: <Manager as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<WpViewporter, ()> for App {
    fn event(_: &mut Self, _: &WpViewporter, _: <WpViewporter as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<WpViewport, ()> for App {
    fn event(_: &mut Self, _: &WpViewport, _: <WpViewport as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<crate::lock_notify::Notifier, ()> for App {
    fn event(_: &mut Self, _: &crate::lock_notify::Notifier, _: <crate::lock_notify::Notifier as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<crate::lock_notify::Notification, ()> for App {
    fn event(app: &mut Self, _: &crate::lock_notify::Notification, event: crate::lock_notify::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if matches!(event, crate::lock_notify::Event::Locked) {
            super::purge(app);
            crate::cut::off(app);
            crate::pocket::off(app);
            crate::take::lock(app);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wl_output::Transform as T;
    use wl_shm::Format as F;

    /// A picture whose pixels say where they belong, as a panel turned by `t`
    /// would have it.
    fn panel(t: T, (w, h): (u32, u32)) -> (Vec<u8>, (u32, u32, u32)) {
        let side = matches!(t, T::_90 | T::_270 | T::Flipped90 | T::Flipped270);
        let (bw, bh) = if side { (h, w) } else { (w, h) };
        // Lines are longer than the picture.
        let stride = bw * 4 + 12;
        let mut data = vec![0u8; (stride * bh) as usize];
        for y in 0..h {
            for x in 0..w {
                let (bx, by) = turned(t, (x, y), (w, h));
                assert!(bx < bw && by < bh, "{t:?}");
                let i = (by * stride + bx * 4) as usize;
                data[i..i + 4].copy_from_slice(&[7, y as u8, x as u8, 0]);
            }
        }
        (data, (bw, bh, stride))
    }

    #[test]
    fn a_cut_is_upright_whichever_way_the_panel_is() {
        for t in [T::Normal, T::_90, T::_180, T::_270, T::Flipped, T::Flipped90, T::Flipped180, T::Flipped270] {
            let (data, size) = panel(t, (13, 6));
            let got = crop(&data, F::Argb8888, size, t, [3, 1, 4, 5]).unwrap();
            let want: Vec<u8> = (1..6).flat_map(|y| (3..7).flat_map(move |x| [x, y, 7, 255])).collect();
            assert_eq!(got, want, "{t:?}");
            assert!(crop(&data, F::Argb8888, size, t, [3, 2, 4, 5]).is_none(), "{t:?}: past the end");
        }
    }

    #[test]
    fn pictures_that_come_upright_stay_so() {
        // Hyprland: a screen on its side, its picture upright.
        assert_eq!(lies(T::_90, (1080, 1920), (1080, 1920)), T::Normal);
        // As the panel has it.
        assert_eq!(lies(T::_90, (1080, 1920), (1920, 1080)), T::_90);
        assert_eq!(lies(T::Flipped270, (1280, 2048), (3072, 1920)), T::Flipped270);
        assert_eq!(lies(T::_180, (1920, 1080), (1920, 1080)), T::Normal);
        assert_eq!(lies(T::Normal, (1920, 1080), (2880, 1620)), T::Normal);
    }

    #[test]
    fn every_format_gives_its_colours() {
        let of = |f, p| colors(f).unwrap()(p);
        assert_eq!(of(F::Argb8888, [3, 2, 1, 0]), [1, 2, 3]);
        assert_eq!(of(F::Xbgr8888, [1, 2, 3, 0]), [1, 2, 3]);
        // Ten bits: the ends stay the ends, and 8-bit colours come back.
        let ten = |r: u32, g: u32, b: u32| (3 << 30 | r << 20 | g << 10 | b).to_le_bytes();
        assert_eq!(of(F::Argb2101010, ten(1023, 0, 512)), [255, 0, 128]);
        assert_eq!(of(F::Abgr2101010, ten(1023, 0, 512)), [128, 0, 255]);
        for v in 0..256u32 {
            let up = (v * 1023 + 127) / 255;
            assert_eq!(of(F::Xrgb2101010, ten(up, up, up)), [v as u8; 3]);
        }
        assert!(colors(F::Rgb565).is_none());
        assert_eq!(solid(F::Abgr2101010), F::Xbgr2101010);
    }
}
