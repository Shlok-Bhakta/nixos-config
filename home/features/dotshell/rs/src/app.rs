// The App: owns the Wayland connection, every surface (Win) and the shared
// State. Services report into State; views draw from it and ask through Out.
use crate::grab;
use crate::kbd::Kbd;
use crate::state::{Open, State};
use crate::ui::text::Text;
use crate::view::{Cx, Key, Out, Pointer, Spec, View};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, Region},
    delegate_compositor, delegate_layer, delegate_output, delegate_pointer, delegate_registry, delegate_seat, delegate_shm,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    reexports::{
        calloop::{
            timer::{TimeoutAction, Timer},
            LoopHandle, RegistrationToken,
        },
        client::{
            backend::ObjectId,
            globals::GlobalList,
            protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface},
            Connection, Dispatch, Proxy, QueueHandle, WEnum,
        },
        protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::{Shape, WpCursorShapeDeviceV1},
    },
    data_device_manager::{
        data_device::{DataDevice, DataDeviceHandler},
        data_offer::{DataOfferHandler, DragOffer},
        data_source::DataSourceHandler,
        DataDeviceManagerState, WritePipe,
    },
    delegate_data_device,
    seat::{
        pointer::{cursor_shape::CursorShapeManager, PointerEvent, PointerEventKind, PointerHandler},
        Capability, SeatHandler, SeatState,
    },
    shell::{
        wlr_layer::{KeyboardInteractivity, LayerShell, LayerShellHandler, LayerSurface, LayerSurfaceConfigure},
        WaylandSurface,
    },
    shm::{slot::SlotPool, Shm, ShmHandler},
};
use smithay_client_toolkit::reexports::protocols::wp::alpha_modifier::v1::client::{wp_alpha_modifier_surface_v1::WpAlphaModifierSurfaceV1, wp_alpha_modifier_v1::WpAlphaModifierV1};
use std::time::{Duration, Instant};
use crate::gfx::Canvas;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Bar,
    Panel,
    /// The dropdown another one replaced, still on screen under it until
    /// that one's first frame has shown: no gap between the two.
    Gone,
    /// The night light's moon beside the settings (night.rs).
    Moon,
    /// A dropdown or a tip that was closed: its last picture, fading.
    Fading,
    Toasts,
    Launcher,
    Tip,
    /// The keybind cheatsheet, or a clip as a code (pocket.rs).
    Sheet,
    /// The volume/brightness pill (osd.rs).
    Osd,
    /// The pre-lock countdown (idle.rs).
    Idle,
    /// The clock's blind under the bar (blind/).
    Blind,
    /// The keyboard that shows while Super is held (keybed/).
    Keybed,
    /// The film of windows while Alt is held with Tab (cut/).
    Cut,
    /// The lattice over a frozen screen, the print on its way from there,
    /// and in its corner (contact/).
    Select,
    Flight,
    Print,
    /// The table a print is marked on (bench/).
    Table,
    /// The dots round what is being filmed, a surface for each side (take/).
    Marks,
}

/// How a closed surface goes: the compositor shows its last picture fainter
/// and fainter, and nothing is drawn again.
struct Fade {
    since: Instant,
    alpha: WpAlphaModifierSurfaceV1,
}

const FADE_MS: u64 = 120;

impl Drop for Fade {
    fn drop(&mut self) {
        self.alpha.destroy();
    }
}

/// Shows a surface's buffer in another size.
struct Port(smithay_client_toolkit::reexports::protocols::wp::viewporter::client::wp_viewport::WpViewport);

impl Drop for Port {
    fn drop(&mut self) {
        self.0.destroy();
    }
}

impl Kind {
    /// Still on screen, but nothing to click or draw any more.
    fn left(self) -> bool {
        matches!(self, Kind::Gone | Kind::Fading)
    }
}

pub struct Win {
    pub view: Box<dyn View>,
    pub kind: Kind,
    /// The swapchain on the GPU renderer: before `layer`, so it is dropped
    /// before the wl_surface it draws to.
    #[cfg(feature = "gpu")]
    swap: Option<crate::gfx::gpu::Surface>,
    /// Presents that failed in a row; at 3 the swapchain is let go and the
    /// window's frames are read back and sent as shm buffers instead.
    #[cfg(feature = "gpu")]
    gpu_fails: u8,
    fade: Option<Fade>,
    /// For one that has more pixels than the shell counts (View::density).
    port: Option<Port>,
    pub layer: LayerSurface,
    pub output: wl_output::WlOutput,
    pub monitor: String,
    pub screen_w: f32,
    pub screen_h: f32,
    pub spec: Spec,
    asked: (u32, u32),
    size: (u32, u32),
    configured: bool,
    pub dirty: bool,
    frame_pending: bool,
    canvas: Option<Canvas>,
    /// What the committed frame looked like, to skip sending the same one again.
    shown: Option<u64>,
    /// A frame of it has been on screen since it opened, or since another
    /// surface was left there for it to take over from (hand_over).
    seen: bool,
    sent: bool,
    /// The last frame sent through shm (empty if the swapchain showed one
    /// since), for its damage.
    prev: Vec<u8>,
}

/// A page of the shell that the key list came over.
enum Back {
    Launcher(crate::launcher::Mode),
    /// Which one, on which monitor, under which x.
    Panel(String, String, f32),
    /// On which monitor, how far down, and the day that was chosen.
    Blind(String, usize, i32),
}

pub struct App {
    pub registry: RegistryState,
    pub seat: SeatState,
    pub outputs: OutputState,
    pub compositor: CompositorState,
    pub layer_shell: LayerShell,
    pub shm: Shm,
    pub pool: SlotPool,
    pub qh: QueueHandle<App>,
    pub lp: LoopHandle<'static, App>,
    cursor: Option<CursorShapeManager>,
    alpha: Option<WpAlphaModifierV1>,
    shape: Option<WpCursorShapeDeviceV1>,
    pointer: Option<wl_pointer::WlPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    enter_serial: u32,
    hand: Shape,
    /// There is none to be seen.
    bare: bool,
    turned: f64,
    pointer_on: Option<wl_surface::WlSurface>,
    key_on: Option<wl_surface::WlSurface>,
    kbd: Kbd,
    repeat: Option<RegistrationToken>,
    grabs: Option<grab::Manager>,
    pub clipboard: Option<DataDeviceManagerState>,
    pub data_device: Option<DataDevice>,
    /// What we put on the clipboard, while we own it.
    pub copied: Option<(smithay_client_toolkit::data_device_manager::data_source::CopyPasteSource, crate::contact::hand::Copied)>,
    /// The latest input serial, which setting the selection needs.
    pub serial: u32,
    /// What a screenshot needs of the compositor, the one that is asked for,
    /// the one being taken, and how many there were (contact/).
    pub shooter: Option<smithay_client_toolkit::reexports::protocols_wlr::screencopy::v1::client::zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1>,
    pub viewporter: Option<smithay_client_toolkit::reexports::protocols::wp::viewporter::client::wp_viewporter::WpViewporter>,
    pub asked: Option<(Instant, std::os::unix::net::UnixStream, crate::contact::What)>,
    pub shot: Option<crate::contact::capture::Shot>,
    pub shots: u32,
    /// The clock's blind has the keyboard (`blind_keys`).
    blind_keys: bool,
    /// When something was closed last that Hyprland fades out by itself.
    pub hushed: Option<Instant>,
    /// What the key list came over; and it shows that page's keys, not all.
    back: Option<(Back, bool)>,
    /// The print's picture, and the print while the pointer has it.
    pub png: Option<crate::contact::hand::Goods>,
    /// The screenshot under a marked one.
    pub negative: Option<std::sync::Arc<crate::contact::hand::Png>>,
    pub reads: u32,
    pub lift: Option<crate::contact::hand::Lift>,
    /// Dropped, on programs that are not done with it.
    pub given: Vec<crate::contact::hand::Lift>,
    /// The recorder, while it runs (take/).
    pub child: Option<crate::take::child::Child>,
    /// Hyprland says when the session locks.
    _lock: Option<crate::lock_notify::Notification>,
    /// Alt held with Tab (cut/).
    pub cut: crate::cut::Hold,
    /// The focus grab and the surface kind it closes when cleared.
    grab: Option<(grab::Grab, Kind)>,
    pub lamp: crate::night::Lamp,
    pub wins: Vec<Win>,
    /// Those that were there after the last round of drawing.
    stood: Vec<ObjectId>,
    /// Questions from `dotshell dialog`, by toast id, waiting for an answer.
    /// (asker, when it times out)
    pub dialogs: std::collections::HashMap<u32, (std::os::unix::net::UnixStream, Instant)>,
    /// A timed note under the bar, and the timer that takes it away.
    tip_timer: Option<RegistrationToken>,
    /// DOTSHELL_TRACE: when the launcher was asked for, to time its first frame.
    trace: Option<Instant>,
    next_dialog: u32,
    pub st: State,
    pub text: Text,
    /// The Wayland display, for Vulkan surfaces (GPU renderer only).
    #[cfg(feature = "gpu")]
    display: *mut std::ffi::c_void,
    pub services: crate::Services,
}

impl Win {
    /// A frame of it has been sent.
    pub fn sent(&self) -> bool {
        self.sent
    }

    /// The card of a dropdown that has been on screen: from x, to x and its
    /// foot, from the screen's left edge and the bar's foot.
    pub fn card(&self) -> Option<(f32, f32, f32)> {
        let r = self.view.input().filter(|_| self.seen)?.first().copied()?;
        let (top, left) = (self.spec.margin.0, self.spec.margin.3);
        Some(((left + r.0) as f32, (left + r.0 + r.2) as f32, (top + r.1 + r.3) as f32))
    }
}

impl App {
    pub fn new(globals: &GlobalList, qh: QueueHandle<App>, lp: LoopHandle<'static, App>, services: crate::Services) -> App {
        let shm = Shm::bind(globals, &qh).expect("wl_shm");
        let pool = SlotPool::new(1920 * 64 * 4, &shm).expect("pool");
        App {
            registry: RegistryState::new(globals),
            seat: SeatState::new(globals, &qh),
            outputs: OutputState::new(globals, &qh),
            compositor: CompositorState::bind(globals, &qh).expect("wl_compositor"),
            layer_shell: LayerShell::bind(globals, &qh).expect("layer shell"),
            shm,
            pool,
            cursor: CursorShapeManager::bind(globals, &qh).ok(),
            alpha: globals.bind(&qh, 1..=1, ()).ok(),
            shape: None,
            pointer: None,
            keyboard: None,
            enter_serial: 0,
            hand: Shape::Default,
            bare: false,
            turned: 0.0,
            pointer_on: None,
            key_on: None,
            kbd: Kbd::default(),
            repeat: None,
            grabs: globals.bind(&qh, 1..=1, ()).ok(),
            clipboard: DataDeviceManagerState::bind(globals, &qh).ok(),
            data_device: None,
            copied: None,
            serial: 0,
            shooter: globals.bind(&qh, 1..=3, ()).ok(),
            viewporter: globals.bind(&qh, 1..=1, ()).ok(),
            asked: None,
            shot: None,
            shots: 0,
            blind_keys: false,
            hushed: None,
            back: None,
            child: None,
            png: None,
            negative: None,
            reads: 0,
            lift: None,
            given: vec![],
            _lock: globals.bind::<crate::lock_notify::Notifier, _, _>(&qh, 1..=1, ()).ok().map(|n| n.get_lock_notification(&qh, ())),
            cut: Default::default(),
            grab: None,
            lamp: Default::default(),
            wins: vec![],
            stood: vec![],
            dialogs: Default::default(),
            tip_timer: None,
            trace: None,
            next_dialog: 0,
            st: State::default(),
            text: Text::default(),
            #[cfg(feature = "gpu")]
            display: std::ptr::null_mut(),
            services,
            qh,
            lp,
        }
    }

    pub fn monitor_of(&self, output: &wl_output::WlOutput) -> String {
        self.outputs.info(output).and_then(|i| i.name).unwrap_or_default()
    }

    pub fn output_named(&self, name: &str) -> Option<wl_output::WlOutput> {
        self.outputs.outputs().find(|o| self.monitor_of(o) == name)
    }

    /// Creates a surface for `view` on `output`.
    pub fn open(&mut self, kind: Kind, output: wl_output::WlOutput, mut view: Box<dyn View>) {
        // What is looked at instead of the keyboard, or stands in its place.
        if matches!(kind, Kind::Launcher | Kind::Sheet | Kind::Idle | Kind::Osd) {
            crate::keybed::leave(self);
        }
        // Nor does the print stay beside them, or a screenshot half taken.
        if matches!(kind, Kind::Launcher | Kind::Sheet | Kind::Idle) {
            crate::cut::leave(self);
            // (A table is put away, and what is on it is kept. The warning
            // before the lock is over it: it may be called off, and then all
            // is as it was. Nor does what is in no file yet go for that.)
            let holds = self.st.contact.print.as_ref().is_some_and(|p| p.holds());
            match self.st.bench.as_ref().is_some_and(|t| t.open) {
                true if kind != Kind::Idle => crate::bench::back(self),
                false if kind != Kind::Idle || !holds => crate::contact::send_off(self, true),
                _ => {}
            }
            crate::contact::cancel(self);
        }
        // (What is only looked at in between puts a table away, not its print.)
        if matches!(kind, Kind::Panel | Kind::Blind | Kind::Cut | Kind::Select) {
            crate::bench::back(self);
        }
        let monitor = self.monitor_of(&output);
        let size = self.outputs.info(&output).and_then(|i| i.logical_size);
        let screen_w = size.map_or(1920.0, |s| s.0 as f32);
        let screen_h = size.map_or(1080.0, |s| s.1 as f32);
        // The first commit must carry a size (and placement).
        let mut outs = vec![];
        let asked = {
            let mut cx = Cx { st: &mut self.st, text: &mut self.text, out: &mut outs, now: Instant::now(), screen_w, screen_h };
            view.size(&mut cx)
        };
        let spec = view.spec();
        let surface = self.compositor.create_surface(&self.qh);
        let layer = self.layer_shell.create_layer_surface(&self.qh, surface, spec.layer, Some(spec.namespace), Some(&output));
        apply_spec(&layer, &spec);
        layer.set_size(asked.0, asked.1);
        layer.commit();
        #[cfg(feature = "gpu")]
        let swap = self.swapchain(layer.wl_surface());
        let port = self.viewporter.as_ref().filter(|_| view.density() != 1.0).map(|v| Port(v.get_viewport(layer.wl_surface(), &self.qh, ())));
        self.wins.push(Win {
            port,
            view,
            kind,
            #[cfg(feature = "gpu")]
            swap,
            #[cfg(feature = "gpu")]
            gpu_fails: 0,
            fade: None, layer, output, monitor, screen_w, screen_h, spec, asked, size: (0, 0), configured: false, dirty: true, frame_pending: false, canvas: None, shown: None, seen: false, sent: false, prev: vec![] });
    }

    /// The surfaces of this kind stay on screen as they are, for a moment:
    /// until the dropdown, or the toasts, that come in their place have been
    /// there for a frame (frame()), or it takes them longer than this.
    fn hand_over(&mut self, kind: Kind, mut waits: u32) {
        // (One that never got to show leaves nothing: what is there for it
        // goes on being there for the next.)
        let seen = self.wins.iter().any(|w| w.kind == kind && w.shown.is_some());
        self.wins.retain(|w| w.kind != if seen { Kind::Gone } else { kind });
        for w in self.wins.iter_mut() {
            // (Those two only: it is their next frame that is waited for.)
            w.sent &= !matches!(w.kind, Kind::Panel | Kind::Toasts);
            if w.kind == kind {
                w.kind = Kind::Gone;
            }
        }
        // (This is for a first frame that never comes. Until then: better
        // late than a hole.)
        let _ = self.lp.insert_source(Timer::from_duration(Duration::from_millis(150)), move |_, _, app: &mut App| {
            waits -= 1;
            let next = if app.wins.iter().any(|w| w.kind == Kind::Panel) { Kind::Panel } else { Kind::Toasts };
            if waits > 0 && app.wins.iter().any(|w| w.kind == next && w.shown.is_none()) {
                return TimeoutAction::ToDuration(Duration::from_millis(150));
            }
            app.wins.retain(|w| w.kind != Kind::Gone);
            TimeoutAction::Drop
        });
    }

    /// What was left on screen for others to take its place goes if none do.
    pub fn nobody_follows(&mut self) {
        if !self.wins.iter().any(|w| matches!(w.kind, Kind::Panel | Kind::Toasts)) {
            self.fade_out(|w| w.kind == Kind::Gone);
        }
    }

    /// These go, softly if they are on screen. (Hyprland's own fade is off
    /// for us: it would run on top of what we draw as things open.)
    fn fade_out(&mut self, which: impl Fn(&Win) -> bool) {
        let now = Instant::now();
        let mut some = false;
        for w in self.wins.iter_mut().filter(|w| w.shown.is_some() && which(w)) {
            let Some(m) = &self.alpha else { break };
            let surface = w.layer.wl_surface();
            // (A frame's worth in: it moves at once.)
            w.fade = Some(Fade { since: now.checked_sub(Duration::from_millis(16)).unwrap_or(now), alpha: m.get_surface(surface, &self.qh, ()) });
            w.kind = Kind::Fading;
            some = true;
            set_input(surface, &self.compositor, Some(vec![]));
            w.layer.set_keyboard_interactivity(KeyboardInteractivity::None);
            fade_step(w, &self.qh, now);
        }
        self.wins.retain(|w| w.kind == Kind::Fading || !which(w));
        if some {
            // (No frames come for a screen that is off.)
            let _ = self.lp.insert_source(Timer::from_duration(Duration::from_millis(3 * FADE_MS)), |_, _, app: &mut App| {
                app.wins.retain(|w| w.fade.as_ref().is_none_or(|f| f.since.elapsed() < Duration::from_millis(2 * FADE_MS)));
                TimeoutAction::Drop
            });
        }
    }

    /// What is fading is gone now.
    pub fn unfade(&mut self) {
        self.wins.retain(|w| w.kind != Kind::Fading);
    }

    pub fn close_kind(&mut self, kind: Kind) {
        let had = self.wins.iter().any(|w| w.kind == kind);
        if had && kind == Kind::Panel {
            self.st.open = None;
            // (Its Caffeinate may have been held down.)
            self.st.bar.hold = None;
            // Toasts that come back do so in its place.
            if crate::toasts::wanted(&self.st) {
                self.hand_over(kind, 2);
            } else {
                self.wins.retain(|w| w.kind != Kind::Gone);
            }
            self.dirty_all();
        }
        if matches!(kind, Kind::Panel | Kind::Tip | Kind::Moon) {
            self.fade_out(|w| w.kind == kind || kind == Kind::Panel && w.kind == Kind::Moon);
        } else {
            self.wins.retain(|w| w.kind != kind);
        }
        if kind == Kind::Sheet {
            self.back = None;
            crate::displays::left(self);
        }
        if had && matches!(kind, Kind::Launcher | Kind::Sheet | Kind::Idle) {
            self.hushed = Some(Instant::now());
        }
        if had && kind == Kind::Launcher {
            self.st.launcher.closed();
        }
        if had && self.grab.as_ref().map_or(false, |g| g.1 == kind) {
            if let Some((g, _)) = self.grab.take() {
                g.destroy();
            }
        }
        if kind == Kind::Blind && self.st.blind.monitor.is_some() {
            self.st.blind.reset();
            self.dirty_all();
        }
        if had && matches!(kind, Kind::Panel | Kind::Launcher | Kind::Sheet | Kind::Blind | Kind::Flight | Kind::Print | Kind::Table | Kind::Cut) {
            self.shrink();
        }
    }

    /// Rolls the blind up (its surface goes once it is up), as a click
    /// outside it or `panel close` does.
    pub fn roll_up(&mut self) {
        if self.st.blind.monitor.is_some() && self.st.blind.stage > 0 {
            self.st.blind.set_stage(0, Instant::now());
            self.dirty_all();
        }
    }

    /// The clock's click: the bar becomes today's ruler and the blind hangs
    /// under it, or rolls back up. `pick` opens it down to the calendar on
    /// that day (calendar.pick, `dotshell msg calendar <date>`).
    pub fn toggle_blind(&mut self, monitor: &str, pick: Option<i32>) {
        use crate::blind::sky;
        let now = Instant::now();
        let pick = pick.or_else(|| self.st.calendar.pick.take().map(|(y, m, d)| sky::civil(y, m, d)));
        if self.st.blind.on(monitor) && self.wins.iter().any(|w| w.kind == Kind::Blind) {
            let b = &mut self.st.blind;
            match pick {
                Some(n) => b.pick(n, now),
                None if b.stage > 0 => b.set_stage(0, now),
                None => b.set_stage(crate::blind::RULER, now),
            }
            // (With a dropdown there since it began to roll up, in its place.)
            if self.st.blind.stage > 0 {
                self.close_kind(Kind::Panel);
            }
            self.dirty_all();
            return;
        }
        self.close_kind(Kind::Blind);
        self.close_kind(Kind::Panel);
        self.close_kind(Kind::Launcher);
        self.close_kind(Kind::Sheet);
        let Some(output) = self.output_named(monitor) else { return };
        let h = self.outputs.info(&output).and_then(|i| i.logical_size).map_or(1080.0, |s| s.1 as f32);
        self.st.blind.floor = crate::blind::view::floor_for(h);
        let today = sky::day_of(crate::when::now(&self.st));
        self.st.blind.begin(monitor, today, pick, now);
        // (The hours it begins with are those it keeps while it is down.)
        self.st.blind.first = Some(sky::Now::of(&self.st).first);
        // Fresh plans and weather for the days it shows.
        crate::weather::refresh(&mut self.st);
        crate::calendar::opened(&mut self.st);
        self.open(Kind::Blind, output, Box::new(crate::blind::view::BlindView::new(monitor)));
        self.grab_for(Kind::Blind);
        // (A new surface is given it as it comes.)
        self.blind_keys = true;
        self.dirty_all();
    }

    /// The blind by its key: down to the notch it was left at, not to the bar's
    /// hours alone as with a click on the clock.
    fn blind_key(&mut self, monitor: &str) {
        let (on, was) = (self.st.blind.on(monitor), self.st.blind.stage);
        if on && was > 0 {
            return self.toggle_blind(monitor, None);
        }
        self.toggle_blind(monitor, None);
        if self.st.blind.on(monitor) && self.st.blind.stage > 0 {
            self.st.blind.set_stage(self.st.blind.last.clamp(crate::blind::DAY, crate::blind::CAL), Instant::now());
        }
    }

    /// The keyboard goes back to the window the moment the blind starts to roll
    /// up, not when it is up: one types on at once. Down again on the way, it
    /// takes it again, and to ask for it is not enough (as in `listen`).
    fn blind_keys(&mut self) {
        let down = self.st.blind.monitor.is_some() && self.st.blind.stage > 0;
        if std::mem::replace(&mut self.blind_keys, down) == down {
            return;
        }
        if !down {
            if let Some((g, _)) = self.grab.take_if(|g| g.1 == Kind::Blind) {
                g.destroy();
            }
        }
        use KeyboardInteractivity::{Exclusive, None as Not, OnDemand};
        let asks: &[KeyboardInteractivity] = if down { &[Not, Exclusive, OnDemand] } else { &[Not] };
        let Some(w) = self.wins.iter_mut().find(|w| w.kind == Kind::Blind) else { return };
        for k in asks {
            w.layer.set_keyboard_interactivity(*k);
            w.layer.commit();
            w.spec.keyboard = *k;
        }
        if down {
            self.grab_for(Kind::Blind);
        }
        self.flush();
    }

    /// After a big surface goes: give back its buffers, its glyphs and the
    /// heap it used. The bar's next frame comes from a fresh, small pool.
    pub fn shrink(&mut self) {
        if self.wins.iter().any(|w| matches!(w.kind, Kind::Panel | Kind::Launcher | Kind::Sheet | Kind::Blind | Kind::Select | Kind::Flight | Kind::Table)) {
            return;
        }
        if let Ok(p) = SlotPool::new(1920 * 64 * 4, &self.shm) {
            self.pool = p;
            self.dirty_all();
        }
        // (The glyph cache stays: dropping it made every launcher open
        // rasterise its text and emoji again.)
        #[cfg(feature = "gpu")]
        crate::gfx::gpu::with(|g| g.trim(true));
        #[cfg(target_env = "gnu")]
        unsafe {
            libc::malloc_trim(0);
        }
    }

    /// These hear and take nothing any more, from this moment: not when they
    /// are drawn next, which waits for the screen.
    pub fn deafen(&mut self, kind: Kind) {
        for w in self.wins.iter().filter(|w| w.kind == kind) {
            set_input(w.layer.wl_surface(), &self.compositor, Some(vec![]));
            w.layer.set_keyboard_interactivity(KeyboardInteractivity::None);
            w.layer.commit();
        }
        self.flush();
    }

    /// Whenever a surface of ours goes (a toast, the volume, a print), Hyprland
    /// gives the keyboard to the window under the pointer, or the last one,
    /// though the launcher, the frozen screen or a table is there to have it
    /// alone: what was typed went into that window. It has to be asked for
    /// again.
    fn listen(&mut self) {
        let now: Vec<_> = self.wins.iter().map(|w| w.layer.wl_surface().id()).collect();
        let gone = self.stood.iter().any(|s| !now.contains(s));
        self.stood = now;
        if !gone {
            return;
        }
        // (The last to come, if there are two.)
        let alone = |w: &&Win| !w.kind.left() && w.spec.keyboard == KeyboardInteractivity::Exclusive;
        let Some(kind) = self.wins.iter().rev().find(alone).map(|w| w.kind) else { return };
        // (Its grab would take this for a click somewhere else, and close it.)
        let grabs = matches!(kind, Kind::Launcher | Kind::Sheet);
        if let Some((g, _)) = self.grab.take_if(|_| grabs) {
            g.destroy();
        }
        for w in self.wins.iter().filter(alone).filter(|w| w.kind == kind) {
            for k in [KeyboardInteractivity::None, KeyboardInteractivity::Exclusive] {
                w.layer.set_keyboard_interactivity(k);
                w.layer.commit();
            }
        }
        if grabs {
            self.grab_for(kind);
        }
        self.flush();
    }

    /// Its screen is gone, or the compositor took it away: what goes with it
    /// is put back too (the grab, what is open), not only the surface.
    fn lost(&mut self, which: impl Fn(&Win) -> bool) {
        for kind in [Kind::Blind, Kind::Panel, Kind::Launcher, Kind::Sheet] {
            if self.wins.iter().any(|w| w.kind == kind && which(w)) {
                self.close_kind(kind);
            }
        }
        self.wins.retain(|w| !which(w));
    }

    /// The next frame of these counts as their first.
    pub fn renew(&mut self, kind: Kind) {
        for w in self.wins.iter_mut().filter(|w| w.kind == kind) {
            (w.seen, w.sent, w.shown, w.dirty) = (false, false, None, true);
        }
    }

    pub fn dirty_kind(&mut self, kind: Kind) {
        for w in self.wins.iter_mut().filter(|w| w.kind == kind) {
            w.dirty = true;
        }
    }

    pub fn dirty_all(&mut self) {
        for w in &mut self.wins {
            w.dirty = true;
        }
    }

    /// Draws every surface that needs it.
    pub fn render(&mut self) {
        self.blind_keys();
        let now = Instant::now();
        stats::tick(now);
        let mut outs = vec![];
        // Whose they are.
        let (mut whose, mut last) = (vec![], Kind::Bar);
        let mut wakes = vec![];
        let leaving = self.wins.iter().any(|w| w.kind == Kind::Gone);
        for i in 0..self.wins.len() {
            if self.wins[i].kind.left() || self.st.contact.waits(self.wins[i].kind, now) {
                continue;
            }
            // (Nothing over a screen that is not frozen yet.)
            if self.wins[i].kind == Kind::Select && !self.shot.as_ref().is_some_and(|s| s.shown) {
                continue;
            }
            let animating = self.wins[i].view.animating(now) || blind_frames(&self.st, &self.wins[i], now);
            if !(self.wins[i].dirty || animating) || self.wins[i].frame_pending {
                continue;
            }
            let (st, text) = (&mut self.st, &mut self.text);
            let w = &mut self.wins[i];
            whose.resize(outs.len(), last);
            last = w.kind;
            let mut cx = Cx { st, text, out: &mut outs, now, screen_w: w.screen_w, screen_h: w.screen_h };
            // Placement and size first; a change waits for the compositor's configure.
            // Size before spec: sizing is where a view works out its placement.
            let want = w.view.size(&mut cx);
            let mut spec = w.view.spec();
            if w.kind == Kind::Blind {
                // (The view knows of it a frame later, and would undo it.)
                spec.keyboard = w.spec.keyboard;
            }
            if spec != w.spec {
                apply_spec(&w.layer, &spec);
                w.spec = spec;
                w.layer.commit();
            }
            if want != w.asked {
                w.layer.set_size(want.0, want.1);
                w.asked = want;
                w.layer.commit();
                w.configured = false;
            }
            if !w.configured {
                continue;
            }
            let (mut pw, mut ph) = w.size;
            if pw == 0 || ph == 0 {
                continue;
            }
            if let Some(p) = &w.port {
                p.0.set_destination(pw as i32, ph as i32);
                let k = w.view.density();
                (pw, ph) = ((pw as f32 * k).round() as u32, (ph as f32 * k).round() as u32);
            }
            if w.canvas.as_ref().map(|p| (p.width(), p.height())) != Some((pw, ph)) {
                w.canvas = Canvas::new(pw, ph);
            }
            let blind_busy = blind_frames(cx.st, w, now);
            // A first frame, or the first in the place of another surface,
            // is asked after too: once it has been shown, that can go.
            let waited = !w.seen || leaving;
            let Some(pm) = w.canvas.as_mut() else { continue };
            pm.clear();
            let drew = Instant::now();
            if w.dirty {
                w.view.invalidate();
            }
            w.view.draw(&mut cx, pm);
            // (Here it is still known who asks.)
            cx.out.retain(|o| match o {
                Out::Wake(ms) => {
                    wakes.push((w.kind, *ms));
                    false
                }
                _ => true,
            });
            stats::drew(drew.elapsed());
            w.dirty = false;
            if w.kind == Kind::Launcher {
                if let Some(t0) = self.trace {
                    eprintln!("launcher: draw {:.1} ms, at {:.1} ms after the ask", drew.elapsed().as_secs_f64() * 1000.0, t0.elapsed().as_secs_f64() * 1000.0);
                }
            }
            // A redraw that came out the same (the Wi-Fi strength moved but not
            // its glyph, say) is not sent: the compositor would recompose and
            // re-blur under the bar for nothing.
            let input = w.view.input();
            let animating = w.view.animating(now) || blind_busy;
            // A GPU frame the swapchain could not show, drawn offscreen and
            // read back, goes out through shm like a CPU frame.
            #[cfg(feature = "gpu")]
            let mut readback = None;
            #[cfg(feature = "gpu")]
            if let Canvas::Gpu(l) = pm {
                // The same check on what was drawn, as a list.
                let look = Some(l.digest() ^ frame_hash(&[], (pw, ph), &input));
                if !animating && look == w.shown {
                    continue;
                }
                if let Some(swap) = w.swap.as_mut() {
                    let surface = w.layer.wl_surface();
                    set_input(surface, &self.compositor, input.clone());
                    if animating || waited {
                        surface.frame(&self.qh, surface.clone());
                        w.frame_pending = true;
                    }
                    // Presenting commits the surface (and the input region and
                    // frame request with it).
                    match swap.present(l) {
                        Ok(()) => {
                            w.prev = vec![];
                            stats::shown(w.kind);
                            w.shown = look;
                            w.sent = true;
                            w.gpu_fails = 0;
                            continue;
                        }
                        Err(e) => {
                            w.gpu_fails += 1;
                            eprintln!("dotshell: {:?} frame not presented ({e}); sending it as shm", w.kind);
                            if w.gpu_fails >= 3 {
                                eprintln!("dotshell: {:?} swapchain let go; its frames are read back from now on", w.kind);
                                w.swap = None;
                            }
                        }
                    }
                }
                readback = crate::gfx::gpu::read_back(l);
                if readback.is_none() {
                    w.frame_pending = false;
                    w.shown = None;
                    continue;
                }
            }
            #[cfg(feature = "gpu")]
            let px = match readback.as_ref() {
                Some(px) => px,
                None => match pm.pixmap() {
                    Some(px) => px,
                    None => continue,
                },
            };
            #[cfg(not(feature = "gpu"))]
            let Some(px) = pm.pixmap() else { continue };
            let look = Some(frame_hash(px.data(), (pw, ph), &input));
            if !animating && look == w.shown {
                continue;
            }
            let Ok((buffer, canvas)) = self.pool.create_buffer(pw as i32, ph as i32, pw as i32 * 4, wl_shm::Format::Argb8888) else { continue };
            for (dst, src) in canvas.chunks_exact_mut(4).zip(px.data().chunks_exact(4)) {
                dst[0] = src[2];
                dst[1] = src[1];
                dst[2] = src[0];
                dst[3] = src[3];
            }
            let surface = w.layer.wl_surface();
            set_input(surface, &self.compositor, input);
            // Only the tiles that changed since the last frame sent this way
            // (all of it after a resize, or after frames went by swapchain):
            // the compositor recomposites, and re-blurs under, only those.
            match changed_tiles(&w.prev, px.data(), pw, ph) {
                Some(rects) => {
                    for r in rects {
                        surface.damage_buffer(r[0], r[1], r[2], r[3]);
                    }
                }
                None => surface.damage_buffer(0, 0, pw as i32, ph as i32),
            }
            w.prev.clear();
            w.prev.extend_from_slice(px.data());
            if animating || waited {
                surface.frame(&self.qh, surface.clone());
                w.frame_pending = true;
            }
            if buffer.attach_to(surface).is_ok() {
                stats::shown(w.kind);
                w.layer.commit();
                w.shown = look;
                w.sent = true;
            }
            if w.kind == Kind::Launcher {
                if let Some(t0) = self.trace.take() {
                    eprintln!("launcher: first frame committed {:.1} ms after the ask", t0.elapsed().as_secs_f64() * 1000.0);
                }
            }
        }
        // The blind rolled all the way up: its surface goes.
        if self.st.blind.gone() {
            self.close_kind(Kind::Blind);
        }
        // Super was let go of, and the keyboard has faded.
        if self.wins.iter().any(|w| w.kind == Kind::Keybed && w.view.done()) {
            self.close_kind(Kind::Keybed);
        }
        // The last toast has been seen leaving, or a dropdown has their place.
        if self.wins.iter().any(|w| w.kind == Kind::Toasts && w.view.done()) {
            self.close_kind(Kind::Toasts);
            self.st.notifs.hover(None, now);
        }
        crate::cut::sweep(self);
        crate::contact::sweep(self);
        self.listen();
        #[cfg(feature = "gpu")]
        if crate::gfx::gpu::with(|g| std::mem::take(&mut g.missing)) == Some(true) {
            // A cached drawing named a picture the GPU has let go: draw afresh.
            self.dirty_all();
        }
        wakes.into_iter().for_each(|(kind, ms)| self.wake(kind, ms));
        whose.resize(outs.len(), last);
        for (o, kind) in outs.into_iter().zip(whose) {
            self.handle(vec![o], Some(kind));
        }
    }

    /// Draws what is of this kind once more, in so many ms.
    fn wake(&mut self, kind: Kind, ms: u64) {
        let _ = self.lp.insert_source(Timer::from_duration(Duration::from_millis(ms)), move |_, _, app: &mut App| {
            app.dirty_kind(kind);
            TimeoutAction::Drop
        });
    }

    /// Brings up the GPU renderer if DOTSHELL_RENDER allows it, trying a
    /// swapchain on a scratch surface first; on any failure the CPU draws.
    #[cfg(feature = "gpu")]
    pub fn start_gpu(&mut self, conn: &smithay_client_toolkit::reexports::client::Connection) {
        use crate::gfx::{self, gpu, Backend};
        if gfx::wanted() == Backend::Cpu {
            eprintln!("dotshell: CPU renderer");
            return;
        }
        let display = conn.backend().display_ptr() as *mut std::ffi::c_void;
        let res = gpu::init(Some(gpu::Display(display))).and_then(|info| {
            let probe = self.compositor.create_surface(&self.qh);
            let ok = unsafe { gpu::Surface::new(display, probe.id().as_ptr() as *mut _) }.map(drop);
            probe.destroy();
            ok.map(|_| info)
        });
        match res {
            Ok(info) => {
                self.display = display;
                gfx::set_backend(Backend::Gpu);
                eprintln!("dotshell: GPU renderer on {info}");
            }
            Err(e) => {
                gpu::shutdown();
                eprintln!("dotshell: GPU renderer unavailable ({e}); drawing on the CPU");
            }
        }
    }

    #[cfg(feature = "gpu")]
    fn swapchain(&self, surface: &wl_surface::WlSurface) -> Option<crate::gfx::gpu::Surface> {
        if crate::gfx::backend() != crate::gfx::Backend::Gpu {
            return None;
        }
        match unsafe { crate::gfx::gpu::Surface::new(self.display, surface.id().as_ptr() as *mut _) } {
            Ok(s) => Some(s),
            Err(e) => {
                eprintln!("dotshell: no swapchain for a surface ({e})");
                None
            }
        }
    }

    /// Carries out what views asked for. `from` is the surface that asked.
    pub fn handle(&mut self, outs: Vec<Out>, from: Option<Kind>) {
        for o in outs {
            match o {
                Out::Close if from == Some(Kind::Sheet) => self.put_back(),
                Out::Close => {
                    if let Some(k) = from {
                        self.close_kind(k);
                    }
                }
                Out::ClosePanel => {
                    self.close_kind(Kind::Panel);
                    self.roll_up();
                }
                Out::Away => {
                    // (Nothing it was opened from comes back.)
                    for k in [Kind::Sheet, Kind::Launcher, Kind::Panel] {
                        self.close_kind(k);
                    }
                    self.roll_up();
                }
                Out::Panel(name, x) => {
                    let monitor = self.pointer_monitor().unwrap_or_else(|| self.st.bar.focused.clone());
                    self.toggle_panel(&name, &monitor, x);
                }
                Out::Spawn(cmd) => crate::sources::spawn(&cmd.iter().map(|s| s.as_str()).collect::<Vec<_>>()),
                Out::Hypr(cmd) => crate::sources::dispatch(&cmd),
                Out::Bus(a) => {
                    let _ = self.services.bus.try_send(a);
                }
                Out::Audio(a) => {
                    let _ = self.services.audio.send(a);
                }
                Out::Net(a) => {
                    if matches!(a, crate::net::Ask::Connect(..) | crate::net::Ask::Disconnect(_) | crate::net::Ask::Forget(_) | crate::net::Ask::ToggleWifi) {
                        self.st.warn.meddled = Some(Instant::now());
                    }
                    let _ = self.services.net.try_send(a);
                }
                Out::Bt(a) => {
                    let _ = self.services.bt.try_send(a);
                }
                Out::Media(a) => {
                    let _ = self.services.media.try_send(a);
                }
                Out::Phone(a) => crate::phone::ask(a),
                Out::Launcher(a) => {
                    let _ = self.services.launcher.send(a);
                }
                Out::Contact(a) => crate::contact::handle(self, a),
                Out::Displays(a) => crate::displays::handle(self, a),
                Out::Take => {
                    crate::take::end(self);
                }
                Out::Unwrite => crate::bench::film::write::off(self),
                Out::Changed => self.dirty_all(),
                Out::Copy(text) => self.copy(text),
                Out::Night => crate::night::set(self, None),
                Out::Hush(pw) => self.copy_secret(pw),
                Out::Wifi(ssid, pw) => crate::pocket::wifi(self, &ssid, &pw),
                Out::Photo(p) => self.copy_picture(crate::contact::hand::photo(p)),
                Out::Tip(what) => self.tip(what),
                Out::Say(what) => crate::tip::say(self, &what),
                Out::Opening(name) => crate::tip::opening(self, name),
                Out::Web(url) => crate::messages::web::open(url),
                Out::Wake(ms) => {
                    if let Some(k) = from {
                        self.wake(k, ms);
                    }
                }
            }
        }
    }

    fn pointer_monitor(&self) -> Option<String> {
        let s = self.pointer_on.as_ref()?;
        self.wins.iter().find(|w| w.layer.wl_surface() == s).map(|w| w.monitor.clone())
    }

    /// Whether `name` (as `dotshell msg panel` takes it) is showing on `monitor`.
    fn showing(&self, name: &str, monitor: &str) -> bool {
        if crate::panels::resolve(name, &self.st).as_deref() == Some("Clock") {
            return self.st.blind.on(monitor) && self.st.blind.stage > 0;
        }
        let Some(o) = self.st.open.as_ref().filter(|o| o.monitor == monitor) else { return false };
        match crate::panels::settings_page(name) {
            // The settings button: any page of it.
            Some("Settings") => crate::panels::settings_page(&o.panel).is_some(),
            _ => crate::panels::resolve(name, &self.st).map_or(false, |n| n == o.panel),
        }
    }

    /// Opens a dropdown under x (x < 0: under its own bar icon), closes it if
    /// it is the open one. A settings page asked for while another shows
    /// turns the page.
    pub fn toggle_panel(&mut self, name: &str, monitor: &str, x: f32) {
        if crate::panels::resolve(name, &self.st).as_deref() == Some("Clock") {
            return self.toggle_blind(monitor, None);
        }
        if self.showing(name, monitor) {
            self.close_kind(Kind::Panel);
            return;
        }
        let Some(name) = crate::panels::resolve(name, &self.st) else { return };
        // (Up it goes behind the dropdown; it is not snatched away.)
        self.roll_up();
        let was = self.st.open.clone();
        // Turning the page keeps the card where it hangs.
        let paging = was.as_ref().map_or(false, |o| o.monitor == monitor && crate::panels::settings_page(&o.panel).is_some() && crate::panels::settings_page(&name).is_some());
        if paging && self.wins.iter().any(|w| w.kind == Kind::Panel) {
            if let Some(o) = self.st.open.as_mut() { o.panel = name.clone(); }
            self.st.page = name.clone();
            if name == "Phone" { crate::phone::ask(crate::phone::Ask::Refresh); }
            self.dirty_all();
            return;
        }
        let x = if paging && x < 0.0 { was.as_ref().map_or(x, |o| o.x) } else { x };
        let x = if x >= 0.0 { x } else { crate::bar::icon_x(&self.wins, monitor, &name).unwrap_or(-1.0) };
        let fresh = was.as_ref().map_or(true, |o| o.monitor != monitor);
        let Some(output) = self.output_named(monitor) else { return };
        // (Both have the keyboard to themselves, and a dropdown takes it.)
        self.close_kind(Kind::Launcher);
        self.close_kind(Kind::Sheet);
        self.hand_over(Kind::Panel, 10);
        // In the place of toasts it is simply there too, or in that of one
        // closed just now that is still to be seen.
        let fresh = fresh && !self.wins.iter().any(|w| w.monitor == monitor && (w.kind == Kind::Toasts && w.seen || w.kind == Kind::Gone));
        self.st.open = Some(Open { panel: name.clone(), monitor: monitor.to_string(), x, fresh });
        let Some(view) = crate::panels::make(&name, &mut self.st, fresh) else { return };
        if name == "Phone" {
            crate::phone::ask(crate::phone::Ask::Refresh);
        }
        self.open(Kind::Panel, output, view);
        crate::night::hang(self);
        self.grab_for(Kind::Panel);
        self.dirty_all();
    }

    /// The print came while a dropdown is open: it too is no click elsewhere.
    pub fn grab_print(&mut self) {
        if let Some((g, _)) = self.grab.as_ref().filter(|g| g.1 == Kind::Panel) {
            for w in self.wins.iter().filter(|w| w.kind == Kind::Print) {
                g.add_surface(w.layer.wl_surface());
            }
            g.commit();
        }
    }

    /// Nor is one on the moon.
    pub fn grab_moon(&mut self) {
        if let Some((g, _)) = self.grab.as_ref().filter(|g| g.1 == Kind::Panel) {
            for w in self.wins.iter().filter(|w| w.kind == Kind::Moon) {
                g.add_surface(w.layer.wl_surface());
            }
            g.commit();
        }
    }

    /// A click anywhere but the bar and this surface closes it. (Nor does one
    /// on the print, with a dropdown: it may be dragged there.)
    pub fn grab_for(&mut self, kind: Kind) {
        if let Some((g, _)) = self.grab.take() {
            g.destroy();
        }
        let Some(m) = &self.grabs else { return };
        let g = m.create_grab(&self.qh, ());
        for w in &self.wins {
            if w.kind == Kind::Bar || w.kind == kind || (kind == Kind::Panel && matches!(w.kind, Kind::Print | Kind::Moon)) {
                g.add_surface(w.layer.wl_surface());
            }
        }
        g.commit();
        self.grab = Some((g, kind));
    }

    fn win_of(&self, s: &wl_surface::WlSurface) -> Option<usize> {
        self.wins.iter().position(|w| w.layer.wl_surface() == s)
    }

    fn to_view(&mut self, i: usize, f: impl FnOnce(&mut dyn View, &mut Cx)) {
        let mut outs = vec![];
        let kind = self.wins[i].kind;
        {
            let (st, text) = (&mut self.st, &mut self.text);
            let w = &mut self.wins[i];
            let mut cx = Cx { st, text, out: &mut outs, now: Instant::now(), screen_w: w.screen_w, screen_h: w.screen_h };
            f(w.view.as_mut(), &mut cx);
            w.dirty = true;
        }
        self.handle(outs, Some(kind));
    }

    fn key_pressed(&mut self, k: Key) {
        let Some(s) = self.key_on.clone() else { return };
        // Ctrl+V and Shift+Insert paste into whatever has the keyboard.
        if (k.ctrl && k.code == 47) || (k.shift && k.code == 110) {
            self.paste();
            return;
        }
        // (What is typed while the blind rolls up is not meant for it.)
        let up = self.st.blind.stage == 0;
        if let Some(i) = self.win_of(&s).filter(|&i| !self.wins[i].kind.left() && !(up && self.wins[i].kind == Kind::Blind)) {
            self.to_view(i, |v, cx| v.key(cx, &k));
        }
    }

    /// Shows a note under the bar, or hides it. A timed note outlives hover.
    pub fn tip(&mut self, what: Option<(String, f32, Option<u64>)>) {
        let Some((text, x, ms)) = what else {
            if self.tip_timer.is_none() {
                self.close_kind(Kind::Tip);
            }
            return;
        };
        let monitor = self.pointer_monitor().unwrap_or_else(|| self.st.bar.focused.clone());
        self.note(monitor, text, x, ms);
    }

    /// The same, on this screen.
    pub fn note(&mut self, monitor: String, text: String, x: f32, ms: Option<u64>) {
        if let Some(t) = self.tip_timer.take() {
            self.lp.remove(t);
        }
        let mut reworded = false;
        if let Some(i) = self.wins.iter().position(|w| w.kind == Kind::Tip && w.monitor == monitor) {
            self.to_view(i, |v, cx| reworded = v.reword(cx, &text, x));
        }
        if !reworded {
            self.close_kind(Kind::Tip);
            let Some(output) = self.output_named(&monitor).or_else(|| self.outputs.outputs().next()) else { return };
            self.open(Kind::Tip, output, Box::new(crate::tip::TipView::new(text, x, None)));
        }
        if let Some(m) = ms {
            let t = self.lp.insert_source(Timer::from_duration(Duration::from_millis(m)), |_, _, app: &mut App| {
                app.tip_timer = None;
                if app.st.submap && app.st.mode.is_some() { crate::tip::remind(app) } else { app.close_kind(Kind::Tip) }
                TimeoutAction::Drop
            });
            self.tip_timer = t.ok();
        }
    }

    /// Whatever it says, and however long it was to stay.
    pub fn untip(&mut self) {
        if let Some(t) = self.tip_timer.take() {
            self.lp.remove(t);
        }
        self.close_kind(Kind::Tip);
    }

    /// A question from `dotshell dialog`: a toast with the two answers as
    /// buttons. The asker's connection is answered when the toast is.
    pub fn dialog(&mut self, json: &str, stream: std::os::unix::net::UnixStream) {
        let Ok(q) = serde_json::from_str::<serde_json::Value>(json) else { return };
        let s = |k: &str| q[k].as_str().unwrap_or("").to_string();
        self.next_dialog += 1;
        let id = crate::notifs::DIALOG | self.next_dialog;
        let n = crate::notify::Notif {
            id,
            app: crate::notify::IPHONE.into(),
            summary: s("title"),
            body: s("body"),
            actions: vec![("accept".into(), s("accept")), ("reject".into(), s("reject"))],
            critical: false,
            resident: false,
            transient: false,
            asked: false,
            timeout: (q["timeout"].as_u64().unwrap_or(60) * 1000) as i32,
            tag: None,
            phone: false,
            chat: None,
            from: None,
        };
        // A toast's own timeout only hides it; the dialog keeps its own clock.
        let secs = q["timeout"].as_u64().unwrap_or(60);
        self.dialogs.insert(id, (stream, Instant::now() + std::time::Duration::from_secs(secs)));
        self.st.notifs.incoming(n, Instant::now());
        self.dirty_all();
    }

    /// Tells a dialog's asker how it ended (tether-dialog's exit codes).
    pub fn answer(&mut self, id: u32, code: i32) {
        if let Some((s, _)) = self.dialogs.remove(&id) {
            crate::ipc::reply(&s, &code.to_string());
        }
    }

    /// A command from `dotshell msg`.
    pub fn command(&mut self, words: &[String]) -> String {
        let w: Vec<&str> = words.iter().map(|s| s.as_str()).collect();
        let focused = self.st.bar.focused.clone();
        match w.as_slice() {
            ["panel", "toggle", name] if crate::panels::resolve(name, &self.st).as_deref() == Some("Clock") => self.blind_key(&focused),
            ["panel", "toggle", name] => self.toggle_panel(name, &focused, -1.0),
            ["panel", "close"] => {
                self.close_kind(Kind::Panel);
                self.roll_up();
            }
            // Down to the calendar on a day: `calendar 2026-12-24` (or today).
            ["calendar", rest @ ..] => {
                let day = match rest {
                    [] => crate::blind::sky::day_of(crate::when::now(&self.st)),
                    [d] => match parse_date(d) {
                        Some(n) => n,
                        None => return "calendar [YYYY-MM-DD]".into(),
                    },
                    _ => return "calendar [YYYY-MM-DD]".into(),
                };
                self.toggle_blind(&focused, Some(day));
            }
            ["panel", "open", name] => {
                if !self.showing(name, &focused) {
                    self.toggle_panel(name, &focused, -1.0);
                }
            }
            ["phone", "answer"] => crate::phone::ask(crate::phone::Ask::Answer),
            ["phone", "hangUp"] => crate::phone::ask(crate::phone::Ask::HangUp),
            ["phone", "mute"] => {
                let s = self.st.notifs.mute_phone();
                self.dirty_all();
                return self.command(&["say".into(), s.into()]);
            }
            ["launcher", "toggle"] => self.launcher(None),
            ["launcher", "mode", m] => self.launcher(Some(m)),
            ["launcher", "close"] => self.close_kind(Kind::Launcher),
            // (On a page with keys of its own: those.)
            ["cheats", "toggle"] if self.st.contact.sel.as_ref().is_some_and(|s| !s.over) => {
                self.st.contact.sel.iter_mut().for_each(|s| s.line.turn());
                self.dirty_kind(Kind::Select);
            }
            ["cheats", "toggle"] if self.st.bench.as_ref().is_some_and(|t| t.open) => {
                self.st.bench.iter_mut().for_each(|t| t.keys(Instant::now()));
                self.dirty_kind(Kind::Table);
            }
            ["cheats", "toggle"] => self.keys(),
            ["cheats", "open"] => self.cheats(true),
            ["cheats", "close"] => self.cheats(false),
            ["pocket"] => crate::pocket::toggle(self),
            // The stick that is there is put away, as by a click on its sign.
            ["eject"] => {
                if self.st.bar.stick == 0 {
                    return "no stick is there".into();
                }
                crate::sticks::click(&mut self.st);
                self.dirty_all();
            }
            // For hyprland.lua's keys: something in words, an application on
            // its way, what the keys mean for now.
            ["say", what @ ..] => crate::tip::say(self, &what.join(" ")),
            ["opening", name @ ..] => crate::tip::opening(self, name.join(" ")),
            ["unopened", name @ ..] => crate::tip::unopened(self, &name.join(" ")),
            ["recent"] => crate::tip::recent(self),
            ["ended", code, secs, name @ ..] => crate::tip::ended(self, code, secs, &name.join(" ")),
            ["mode", keys @ ..] => crate::tip::mode(self, Some(keys.join(" "))),
            // The picture just taken: a file of it, as a click on it makes.
            ["keep"] => {
                // (On the table still: with what is drawn on it, as its tick
                // does it, and then the file.)
                if self.st.bench.as_ref().is_some_and(|t| t.open) {
                    crate::bench::done(self);
                }
                if self.st.contact.print.as_ref().is_some_and(|p| !p.leaving()) {
                    crate::contact::handle(self, crate::contact::Ask::Save);
                } else {
                    crate::tip::say(self, "No screenshot to save");
                }
            }
            // The display key; again, the next of its four.
            ["displays"] => crate::displays::key(self),
            // The brightness keys while the laptop's own screen is dark.
            ["light", to @ ("up" | "down")] => crate::displays::ddc::by_key(self, *to == "up"),
            ["timer", rest @ ..] => {
                if let Err(e) = crate::timer::command(&mut self.st, rest) {
                    return e;
                }
                self.dirty_all();
            }
            // The media keys: a tap, and while next or previous is held.
            ["media", what] => match crate::media::Key::of(what) {
                Some(k) => crate::media::key(self, k),
                None => return "media toggle|next|previous|forward|back".into(),
            },
            ["night", to @ ..] => {
                let to = match to {
                    [] => None,
                    ["on"] => Some(true),
                    ["off"] => Some(false),
                    _ => return "night [on|off]".into(),
                };
                crate::night::set(self, to);
                let on = self.st.night.on;
                crate::tip::say(self, if on { "Night light on" } else { "Night light off" });
            }
            ["caffeinate", to @ ("on" | "off" | "super")] => {
                use crate::dbus::{Ask, Awake};
                if *to == "super" && !self.st.bar.plugged {
                    return "super needs the charger".into();
                }
                let to = match *to {
                    "on" => Awake::On,
                    "off" => Awake::Off,
                    _ => Awake::Super,
                };
                let _ = self.services.bus.try_send(Ask::Awake(to));
            }
            // A shell's hooks: a command starts, ends, or waits (pilot.rs).
            ["job", rest @ ..] => {
                if let Err(e) = crate::pilot::command(self, rest) {
                    return e;
                }
            }
            // Before a screenshot (hyprland.lua).
            ["keybed", "off"] => {
                crate::keybed::off(self);
                crate::cut::off(self);
            }
            // hypridle, just before it locks, and on any input after.
            ["idle", "warn"] => crate::idle::warn(self, 5),
            ["idle", "warn", secs] => crate::idle::warn(self, secs.parse().unwrap_or(5)),
            ["idle", "cancel"] => crate::idle::cancel(self),
            _ => return format!("unknown command: {}", words.join(" ")),
        }
        "ok".into()
    }
}

impl App {
    /// The keybind cheatsheet: open (Some(true)), close, or toggle. The binds
    /// are read from Hyprland now, every time, so they are never stale.
    /// Super+/: the keys of the page that is open, then all of them, then that
    /// page again.
    fn keys(&mut self) {
        use crate::hints::Page;
        if self.sheet_is("dotshell-cheats") {
            // (`all` closes the sheet, and forgets where it came from.)
            match self.back.take() {
                Some((b, true)) => {
                    self.all_keys();
                    self.back = Some((b, false));
                }
                b => {
                    self.back = b;
                    self.put_back();
                }
            }
            return;
        }
        let there = |k: Kind| self.wins.iter().any(|w| w.kind == k);
        let from = if there(Kind::Launcher) {
            Some((Page::Launcher, Back::Launcher(self.st.launcher.mode)))
        } else if let Some(o) = self.st.open.as_ref().filter(|_| there(Kind::Panel)) {
            let page = if crate::panels::settings_page(&o.panel).is_some() { Page::Settings } else { Page::Notifications };
            Some((page, Back::Panel(o.panel.clone(), o.monitor.clone(), o.x)))
        } else if let Some(m) = self.st.blind.monitor.clone().filter(|_| self.st.blind.stage > 0) {
            Some((Page::Clock, Back::Blind(m, self.st.blind.stage, self.st.blind.sel)))
        } else {
            None
        };
        match from {
            Some((page, back)) => {
                self.sheet(Box::new(crate::cheats::CheatsView::over(page.title(), page.rows())));
                self.back = Some((back, true));
            }
            None => self.all_keys(),
        }
    }

    /// Closes the sheet, and has what it came over there again.
    fn put_back(&mut self) {
        let back = self.back.take();
        self.close_kind(Kind::Sheet);
        match back.map(|b| b.0) {
            Some(Back::Launcher(m)) => self.launcher(Some(m.name())),
            Some(Back::Panel(name, monitor, x)) => self.toggle_panel(&name, &monitor, x),
            Some(Back::Blind(monitor, stage, day)) => {
                self.toggle_blind(&monitor, Some(day));
                self.st.blind.set_stage(stage, Instant::now());
            }
            None => {}
        }
    }

    fn all_keys(&mut self) {
        let rows = crate::cheats::rows(&crate::sources::hypr("j/binds").unwrap_or_default());
        self.sheet(Box::new(crate::cheats::CheatsView::new(rows)));
    }

    fn cheats(&mut self, want: bool) {
        match (want, self.sheet_is("dotshell-cheats")) {
            (true, false) => self.all_keys(),
            (false, true) => self.close_kind(Kind::Sheet),
            _ => {}
        }
    }

    /// Which of them is there.
    pub fn sheet_is(&self, name: &str) -> bool {
        self.wins.iter().any(|w| w.kind == Kind::Sheet && w.spec.namespace == name)
    }

    /// A card in the middle of the screen that has the keyboard, and nothing
    /// else is open: the key list, or a clip as a code (pocket.rs).
    pub fn sheet(&mut self, view: Box<dyn View>) {
        self.close_kind(Kind::Panel);
        self.close_kind(Kind::Launcher);
        self.close_kind(Kind::Blind);
        self.close_kind(Kind::Sheet);
        let focused = self.st.bar.focused.clone();
        let Some(output) = self.output_named(&focused).or_else(|| self.outputs.outputs().next()) else { return };
        self.open(Kind::Sheet, output, view);
        self.grab_for(Kind::Sheet);
    }

    /// `launcher toggle`, or `launcher mode <list>` to open straight into one
    /// list (a second press of the same key closes).
    fn launcher(&mut self, want: Option<&str>) {
        // (Asked for by a key let go of after the screen locked. "ok" all the
        // same: it is dealt with.)
        if crate::idle::locked() {
            return;
        }
        use crate::launcher::Mode;
        let open = self.wins.iter().any(|w| w.kind == Kind::Launcher);
        let mode = want.and_then(Mode::parse);
        if open && (want.is_none() || mode == Some(self.st.launcher.mode)) {
            self.close_kind(Kind::Launcher);
            return;
        }
        self.close_kind(Kind::Panel);
        self.close_kind(Kind::Sheet);
        self.close_kind(Kind::Blind);
        if std::env::var_os("DOTSHELL_TRACE").is_some() {
            self.trace = Some(Instant::now());
        }
        self.st.launcher.mode = mode.unwrap_or(Mode::All);
        if !open {
            // The left pane's contribution graph, at most every half hour.
            crate::github::refresh(&mut self.st);
            let focused = self.st.bar.focused.clone();
            let Some(output) = self.output_named(&focused).or_else(|| self.outputs.outputs().next()) else { return };
            self.st.launcher.closed();
            self.open(Kind::Launcher, output, Box::new(crate::launcher::LauncherView::new()));
            self.grab_for(Kind::Launcher);
        }
        self.dirty_all();
    }
}

/// While the blind moves (or its spark, rain or ripple runs) it wants
/// frames; the bar it hangs from only while the bar itself changes (turning
/// into the ruler and back, the spark along it). At rest, none.
fn blind_frames(st: &State, w: &Win, now: Instant) -> bool {
    st.blind.on(&w.monitor)
        && match w.kind {
            Kind::Bar => st.blind.bar_busy(now),
            Kind::Blind => st.blind.busy(now),
            // (They stand under it.)
            Kind::Toasts => st.blind.moving(),
            _ => false,
        }
}

/// "2026-12-24" as a day number.
fn parse_date(s: &str) -> Option<i32> {
    let mut it = s.split('-').map(|p| p.parse::<i32>().ok());
    let (y, m, d) = (it.next()??, it.next()??, it.next()??);
    ((1..=12).contains(&m) && (1..=31).contains(&d)).then(|| crate::blind::sky::civil(y, m - 1, d))
}

fn apply_spec(layer: &LayerSurface, s: &Spec) {
    layer.set_layer(s.layer);
    layer.set_anchor(s.anchor);
    layer.set_exclusive_zone(s.exclusive);
    layer.set_keyboard_interactivity(s.keyboard);
    layer.set_margin(s.margin.0, s.margin.1, s.margin.2, s.margin.3);
}

// ---- Wayland ------------------------------------------------------------------------

impl LayerShellHandler for App {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        crate::contact::capture::closed(self, layer);
        self.lost(|w| &w.layer == layer);
    }
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface, cfg: LayerSurfaceConfigure, _: u32) {
        if crate::contact::capture::configured(self, layer, &cfg) {
            return;
        }
        if let Some(w) = self.wins.iter_mut().find(|w| &w.layer == layer) {
            let width = if cfg.new_size.0 == 0 { w.asked.0.max(1) } else { cfg.new_size.0 };
            let height = if cfg.new_size.1 == 0 { w.asked.1.max(1) } else { cfg.new_size.1 };
            w.size = (width, height);
            w.configured = true;
            // A configure wants a commit, even of the same picture.
            w.shown = None;
            if w.kind == Kind::Launcher {
                if let Some(t0) = self.trace {
                    eprintln!("launcher: configured {:.1} ms after the ask", t0.elapsed().as_secs_f64() * 1000.0);
                }
            }
            w.dirty = true;
        }
    }
}

impl CompositorHandler for App {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: i32) {}
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, qh: &QueueHandle<Self>, surface: &wl_surface::WlSurface, _: u32) {
        let (mut over, mut kind) = (false, None);
        // (A dropdown's place is for the next one, if one is coming: toasts
        // that are there besides do not take it.)
        let coming = self.wins.iter().any(|w| w.kind == Kind::Panel);
        if let Some(w) = self.wins.iter_mut().find(|w| w.layer.wl_surface() == surface) {
            w.frame_pending = false;
            if w.kind == Kind::Fading {
                if !fade_step(w, qh, Instant::now()) {
                    self.wins.retain(|w| w.layer.wl_surface() != surface);
                }
                return;
            }
            w.seen |= w.sent;
            kind = Some(w.kind).filter(|_| w.sent);
            over = w.sent && (w.kind == Kind::Panel || w.kind == Kind::Toasts && !coming);
        }
        if over && coming {
            self.wins.retain(|w| w.kind != Kind::Gone);
        } else if over {
            // The dropdown goes from under the toasts.
            self.fade_out(|w| w.kind == Kind::Gone);
        }
        match kind {
            Some(Kind::Flight) => crate::contact::set_off(self),
            // The print is in its corner: the surface it flew on goes.
            Some(Kind::Print) => {
                self.close_kind(Kind::Flight);
                crate::bench::landed(self);
            }
            Some(Kind::Table) => crate::bench::shown(self),
            None => crate::contact::capture::seen(self, surface),
            _ => {}
        }
    }
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        let monitor = self.monitor_of(&output);
        self.open(Kind::Bar, output, Box::new(crate::bar::BarView::new(monitor)));
        crate::night::tick(self);
    }
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        let name = self.monitor_of(&output);
        for w in self.wins.iter_mut().filter(|w| w.output == output) {
            if w.monitor != name {
                w.monitor = name.clone();
                if w.kind == Kind::Bar {
                    w.view = Box::new(crate::bar::BarView::new(name.clone()));
                }
                w.dirty = true;
            }
        }
    }
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        self.lost(|w| w.output == output);
        let monitor = self.monitor_of(&output);
        crate::contact::screen_gone(self, &monitor);
        crate::take::screen_gone(self, &monitor);
    }
}

impl PointerHandler for App {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for ev in events {
            let Some(i) = self.win_of(&ev.surface).filter(|&i| !self.wins[i].kind.left()) else { continue };
            let (x, y) = (ev.position.0 as f32, ev.position.1 as f32);
            let p = match ev.kind {
                PointerEventKind::Enter { serial } => {
                    self.enter_serial = serial;
                    self.pointer_on = Some(ev.surface.clone());
                    self.hand = self.wins[i].view.points().unwrap_or(if self.wins[i].view.cross() { Shape::Crosshair } else { Shape::Default });
                    self.bare = self.wins[i].view.bare(&self.st);
                    self.point();
                    if self.wins[i].kind == Kind::Toasts {
                        self.st.pilot.aim = self.st.pilot.typed_in(Instant::now());
                    }
                    Pointer::Enter(x, y)
                }
                PointerEventKind::Leave { .. } => {
                    self.pointer_on = None;
                    Pointer::Leave
                }
                PointerEventKind::Motion { .. } => Pointer::Motion(x, y),
                PointerEventKind::Press { button, serial, .. } => {
                    self.serial = serial;
                    Pointer::Press { x, y, button }
                }
                PointerEventKind::Release { button, .. } => Pointer::Release { x, y, button },
                PointerEventKind::Axis { vertical, horizontal, source, .. } => {
                    // Two fingers: cards, toasts and lists go with them, to the pixel
                    // (and the bar takes a whole swipe for one step).
                    // (Scrolling is the other way about: what is under the
                    // pointer moves by minus the axis.)
                    let kind = self.wins[i].kind;
                    let finger = source == Some(wl_pointer::AxisSource::Finger);
                    let lift = horizontal.stop || vertical.stop;
                    // (The curtain too, and the bar it hangs from: a step a swipe there.)
                    let curtain = kind == Kind::Blind || kind == Kind::Bar;
                    if (curtain || matches!(kind, Kind::Panel | Kind::Toasts)) && (finger || lift) {
                        let (dx, dy) = (-horizontal.absolute as f32, -vertical.absolute as f32);
                        self.to_view(i, |v, cx| v.pointer(cx, &Pointer::Pan { x, y, dx, dy, lift }));
                        continue;
                    }
                    // One step per wheel notch, however the device chops it up.
                    // Qt's angleDelta: a notch is 120, a continuous step of 10 is a notch too.
                    let v = if vertical.discrete != 0 { vertical.discrete as f64 * 120.0 } else { vertical.absolute * 12.0 };
                    self.turned -= v;
                    let mut dir = 0;
                    while self.turned.abs() >= 120.0 {
                        let d = if self.turned > 0.0 { 1 } else { -1 };
                        self.turned -= 120.0 * d as f64;
                        dir += d;
                    }
                    if dir == 0 {
                        continue;
                    }
                    Pointer::Scroll { x, y, dir }
                }
            };
            self.to_view(i, |v, cx| v.pointer(cx, &p));
            // (Then what it looks like: over what it is now.)
            let Some(i) = self.win_of(&ev.surface).filter(|_| matches!(p, Pointer::Motion(..) | Pointer::Enter(..))) else { continue };
            {
                let v = &self.wins[i].view;
                let hand = if let Some(s) = v.points() {
                    s
                } else if v.cross() {
                    Shape::Crosshair
                } else if v.pulls(x, y) {
                    Shape::EwResize
                } else if v.clickable(x, y) {
                    Shape::Pointer
                } else {
                    Shape::Default
                };
                let bare = v.bare(&self.st);
                if hand != self.hand || bare != self.bare {
                    (self.hand, self.bare) = (hand, bare);
                    self.point();
                }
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
        if cap == Capability::Keyboard && self.keyboard.is_none() {
            self.keyboard = Some(seat.get_keyboard(qh, ()));
        }
        if self.data_device.is_none() {
            self.data_device = self.clipboard.as_ref().map(|m| m.get_data_device(qh, &seat));
        }
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, cap: Capability) {
        if cap == Capability::Pointer {
            if let Some(p) = self.pointer.take() {
                p.release();
            }
            self.shape = None;
        }
        if cap == Capability::Keyboard {
            if let Some(k) = self.keyboard.take() {
                k.release();
            }
        }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for App {
    fn event(app: &mut Self, _: &wl_keyboard::WlKeyboard, event: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        use wl_keyboard::Event as E;
        match event {
            E::Keymap { fd, size, .. } => app.kbd.keymap(fd, size),
            E::Enter { surface, .. } => app.key_on = Some(surface),
            E::Leave { .. } => {
                app.key_on = None;
                app.stop_repeat();
            }
            E::Modifiers { mods_depressed, mods_latched, mods_locked, group, .. } => app.kbd.modifiers(mods_depressed, mods_latched, mods_locked, group),
            E::RepeatInfo { rate, delay } => {
                app.kbd.rate = rate;
                app.kbd.delay = delay;
            }
            E::Key { key, state, serial, .. } => {
                app.serial = serial;
                app.stop_repeat();
                if state == WEnum::Value(wl_keyboard::KeyState::Pressed) {
                    let k = app.kbd.key(key);
                    app.key_pressed(k.clone());
                    app.start_repeat(k);
                }
            }
            _ => {}
        }
    }
}

impl App {
    fn stop_repeat(&mut self) {
        if let Some(t) = self.repeat.take() {
            self.lp.remove(t);
        }
    }
    fn start_repeat(&mut self, k: Key) {
        // Modifiers and Escape/Enter do not repeat.
        if self.kbd.rate <= 0 || matches!(k.code, 1 | 28 | 29 | 42 | 54 | 56 | 97 | 100 | 125 | 126) {
            return;
        }
        // On the curtain only what goes from day to day does.
        let curtain = self.key_on.as_ref().and_then(|s| self.win_of(s)).is_some_and(|i| self.wins[i].kind == Kind::Blind);
        if curtain && !crate::blind::repeats(&k) {
            return;
        }
        // Nor does what is switched on and off by one: on the frozen screens
        // all of them, on a film Space, X, M and A; and one V is one film more.
        let film = self.st.bench.as_mut().is_some_and(|t| t.on.film_mut().is_some());
        if self.st.bench.is_some() && crate::hints::asks(&k) {
            return;
        }
        // (The loupe goes on, pixel by pixel.)
        if self.st.contact.sel.as_ref().is_some_and(|s| s.what() != crate::contact::What::Colour || !matches!(k.code, 103 | 105 | 106 | 108)) || film && matches!(k.code, 57 | 45 | 50 | 30 | 47 | 110) {
            return;
        }
        let every = Duration::from_millis((1000 / self.kbd.rate.max(1)) as u64);
        let t = self.lp.insert_source(Timer::from_duration(Duration::from_millis(self.kbd.delay.max(1) as u64)), move |_, _, app: &mut App| {
            app.key_pressed(k.clone());
            app.render();
            TimeoutAction::ToDuration(every)
        });
        self.repeat = t.ok();
    }
}

impl App {
    /// Reads the clipboard's text through a pipe the compositor hands to its
    /// owner, and gives it to the focused surface when the pipe closes.
    fn paste(&mut self) {
        let Some(to) = self.key_on.clone() else { return };
        let Some(offer) = self.data_device.as_ref().and_then(|d| d.data().selection_offer()) else { return };
        // A picture's file copied elsewhere, for whoever is written to.
        if self.written_to(&to).is_some() && offer.with_mime_types(|m| m.iter().any(|x| x == crate::contact::hand::URIS)) {
            if let Ok(pipe) = offer.receive(crate::contact::hand::URIS.into()) {
                self.drain(pipe.into(), 64 << 10, move |app, got| {
                    let Some(i) = app.win_of(&to).filter(|_| app.key_on.as_ref() == Some(&to)) else { return };
                    match crate::messages::copied(got) {
                        Some(picture) => app.to_view(i, |v, cx| v.picture(cx, picture)),
                        None => app.paste_words(to),
                    }
                    app.render();
                });
                return;
            }
        }
        self.paste_words(to);
    }

    fn paste_words(&mut self, to: wl_surface::WlSurface) {
        let Some(offer) = self.data_device.as_ref().and_then(|d| d.data().selection_offer()) else { return };
        // (Files, for a film on the bench.)
        let films = self.win_of(&to).is_some_and(|i| self.wins[i].kind == Kind::Table) && crate::bench::film_there(self).is_some();
        let want: &[&str] = if films { &[crate::contact::hand::URIS] } else { &["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "STRING", "TEXT"] };
        let find = |want: &[&str]| offer.with_mime_types(|m| want.iter().find(|w| m.iter().any(|x| x == *w)).map(|w| w.to_string()));
        let Some(mime) = find(want) else {
            // A picture, for whoever is written to in a dropdown.
            let panel = self.win_of(&to).is_some_and(|i| self.wins[i].kind == Kind::Panel);
            if let Some(pipe) = find(&["image/png", "image/jpeg"]).filter(|_| panel).and_then(|m| offer.receive(m).ok()) {
                self.drain(pipe.into(), 64 << 20, move |app, got| {
                    if let Some(i) = app.win_of(&to).filter(|_| app.key_on.as_ref() == Some(&to)) {
                        app.to_view(i, |v, cx| v.picture(cx, got));
                        app.render();
                    }
                });
                return;
            }
            if films {
                crate::take::say(self, false, "No film copied", "Copy one in the file manager.");
            }
            return;
        };
        let Ok(pipe) = offer.receive(mime) else { return };
        self.drain(pipe.into(), 64 << 10, move |app, got| {
            // (What is there by now, or has the keyboard, may be another one.)
            let Some(i) = app.win_of(&to) else { return };
            if films {
                crate::bench::bring(app, &got, crate::bench::Whither::Head);
            } else if app.key_on.as_ref() == Some(&to) {
                let text = String::from_utf8_lossy(&got).into_owned();
                app.to_view(i, |v, cx| v.paste(cx, &text));
                app.render();
            }
        });
    }

    /// All that comes out of another program's pipe, once it is all there.
    fn drain(&mut self, fd: std::os::fd::OwnedFd, most: usize, then: impl FnOnce(&mut App, Vec<u8>) + 'static) {
        unsafe {
            let flags = libc::fcntl(std::os::fd::AsRawFd::as_raw_fd(&fd), libc::F_GETFL);
            libc::fcntl(std::os::fd::AsRawFd::as_raw_fd(&fd), libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
        let (mut got, mut then): (Vec<u8>, _) = (vec![], Some(then));
        let src = smithay_client_toolkit::reexports::calloop::generic::Generic::new(fd, smithay_client_toolkit::reexports::calloop::Interest::READ, smithay_client_toolkit::reexports::calloop::Mode::Level);
        let _ = self.lp.insert_source(src, move |_, fd, app: &mut App| {
            let mut buf = [0u8; 8192];
            loop {
                let n = unsafe { libc::read(std::os::fd::AsRawFd::as_raw_fd(&**fd), buf.as_mut_ptr() as *mut _, buf.len()) };
                if n > 0 {
                    // A pasted novel is not a search; keep it bounded.
                    if got.len() < most {
                        got.extend_from_slice(&buf[..n as usize]);
                    }
                    continue;
                }
                if n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::WouldBlock {
                    return Ok(smithay_client_toolkit::reexports::calloop::PostAction::Continue);
                }
                break;
            }
            if let Some(then) = then.take() {
                then(app, std::mem::take(&mut got));
            }
            Ok(smithay_client_toolkit::reexports::calloop::PostAction::Remove)
        });
    }

    /// Whom a picture let go of over this surface would be for: the one
    /// written to in the dropdown.
    fn written_to(&self, s: &wl_surface::WlSurface) -> Option<String> {
        let there = self.st.open.as_ref().is_some_and(|o| o.panel == "Phone") && self.win_of(s).is_some_and(|i| self.wins[i].kind == Kind::Panel);
        crate::panels::phone::writes(&self.st).filter(|_| there)
    }

    /// Something is dragged over one of our surfaces: the bench takes files,
    /// a conversation a picture.
    fn dragged(&mut self, x: f64, y: f64) {
        let Some(o) = self.data_device.as_ref().and_then(|d| d.data().drag_offer()) else { return };
        if self.written_to(&o.surface).is_some() {
            let mime = o.with_mime_types(|m| crate::messages::DROPS.iter().find(|w| m.iter().any(|x| x == *w)).copied());
            o.accept_mime_type(o.serial, mime.map(String::from));
            let copy = if mime.is_some() { DndAction::Copy } else { DndAction::empty() };
            o.set_actions(copy, copy);
            return self.dragged_on(mime.is_some());
        }
        let bench = self.win_of(&o.surface).is_some_and(|i| self.wins[i].kind == Kind::Table);
        let files = o.with_mime_types(|m| m.iter().any(|x| x == crate::contact::hand::URIS));
        let there = bench && files && crate::bench::film_there(self).is_some();
        o.accept_mime_type(o.serial, there.then(|| crate::contact::hand::URIS.into()));
        let copy = if there { DndAction::Copy } else { DndAction::empty() };
        o.set_actions(copy, copy);
        self.dragged_to(there.then_some((x as f32, y as f32)));
    }

    /// The conversation shows that it takes it.
    fn dragged_on(&mut self, on: bool) {
        if crate::messages::inset::over(on) {
            self.dirty_kind(Kind::Panel);
        }
    }

    fn dragged_to(&mut self, at: Option<(f32, f32)>) {
        if let Some(f) = crate::bench::film_there(self) {
            f.held_over(at, Instant::now());
            self.dirty_kind(Kind::Table);
        }
    }

    /// It is let go of there.
    fn dragged_in(&mut self) {
        self.dragged_on(false);
        let Some(o) = self.data_device.as_ref().and_then(|d| d.data().drag_offer()) else { return };
        if let Some(chat) = self.written_to(&o.surface) {
            let mime = o.with_mime_types(|m| crate::messages::DROPS.iter().find(|w| m.iter().any(|x| x == *w)).copied());
            let ends = o.selected_action == DndAction::Copy;
            match mime.map(|m| (m, o.receive(m.into()))) {
                Some((mime, Ok(pipe))) => self.drain(pipe.into(), 64 << 20, move |app, got| {
                    if ends {
                        o.finish();
                    }
                    o.destroy();
                    crate::messages::inset::dropped(&app.st, &mut app.text, &chat, mime, got);
                    app.dirty_kind(Kind::Panel);
                    app.render();
                }),
                _ => o.destroy(),
            }
            return;
        }
        let bench = self.win_of(&o.surface).is_some_and(|i| self.wins[i].kind == Kind::Table);
        let files = o.with_mime_types(|m| m.iter().any(|x| x == crate::contact::hand::URIS));
        let Some(before) = crate::bench::film_there(self).filter(|_| bench && files).map(|f| f.dropped()) else { return o.destroy() };
        // (Asked to finish what it never let us have, a compositor ends us.)
        let ends = o.selected_action == DndAction::Copy;
        self.dirty_kind(Kind::Table);
        match o.receive(crate::contact::hand::URIS.into()) {
            Ok(pipe) => self.drain(pipe.into(), 64 << 10, move |app, got| {
                if ends {
                    o.finish();
                }
                o.destroy();
                // (Not to another film that is there by now.)
                if app.win_of(&o.surface).is_some() {
                    crate::bench::bring(app, &got, crate::bench::Whither::Before(before));
                }
            }),
            Err(_) => o.destroy(),
        }
    }
}

use smithay_client_toolkit::reexports::client::protocol::wl_data_device_manager::DndAction;

impl App {
    /// What is under the pointer is there for something else now.
    pub fn aim(&mut self) {
        let Some(i) = self.pointer_on.as_ref().and_then(|s| self.win_of(s)) else { return };
        let v = &self.wins[i].view;
        self.hand = v.points().unwrap_or(if v.cross() { Shape::Crosshair } else { Shape::Default });
        self.bare = v.bare(&self.st);
        self.point();
    }

    /// The pointer looks as it is to.
    fn point(&self) {
        match (&self.shape, &self.pointer) {
            (_, Some(p)) if self.bare => p.set_cursor(self.enter_serial, None, 0, 0),
            (Some(s), _) => s.set_shape(self.enter_serial, self.hand),
            _ => {}
        }
    }

    /// Offers `text` as the clipboard, from this process (no wl-copy).
    pub fn copy(&mut self, text: String) {
        let (Some(m), Some(dd)) = (self.clipboard.as_ref(), self.data_device.as_ref()) else { return };
        let source = m.create_copy_paste_source(&self.qh, ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "STRING", "TEXT"]);
        source.set_selection(dd, self.serial);
        self.copied = Some((source, crate::contact::hand::Copied::Text(text)));
    }

    /// A password: it says so, and the clipboard's history leaves it out.
    fn copy_secret(&mut self, pw: crate::join::Secret) {
        let (Some(m), Some(dd)) = (self.clipboard.as_ref(), self.data_device.as_ref()) else { return };
        let source = m.create_copy_paste_source(&self.qh, ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "STRING", "TEXT", crate::contact::hand::HUSH]);
        source.set_selection(dd, self.serial);
        self.copied = Some((source, crate::contact::hand::Copied::Secret(pw)));
    }
}

impl DataDeviceHandler for App {
    fn enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &smithay_client_toolkit::reexports::client::protocol::wl_data_device::WlDataDevice, x: f64, y: f64, _: &wl_surface::WlSurface) {
        self.dragged(x, y);
    }
    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &smithay_client_toolkit::reexports::client::protocol::wl_data_device::WlDataDevice) {
        self.dragged_on(false);
        self.dragged_to(None);
    }
    fn motion(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &smithay_client_toolkit::reexports::client::protocol::wl_data_device::WlDataDevice, x: f64, y: f64) {
        self.dragged(x, y);
    }
    fn selection(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &smithay_client_toolkit::reexports::client::protocol::wl_data_device::WlDataDevice) {}
    fn drop_performed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &smithay_client_toolkit::reexports::client::protocol::wl_data_device::WlDataDevice) {
        self.dragged_in();
    }
}

impl DataOfferHandler for App {
    fn source_actions(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &mut DragOffer, _: smithay_client_toolkit::reexports::client::protocol::wl_data_device_manager::DndAction) {}
    fn selected_action(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &mut DragOffer, _: smithay_client_toolkit::reexports::client::protocol::wl_data_device_manager::DndAction) {}
}

impl DataSourceHandler for App {
    fn accept_mime(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &smithay_client_toolkit::reexports::client::protocol::wl_data_source::WlDataSource, _: Option<String>) {}
    fn send_request(&mut self, _: &Connection, _: &QueueHandle<Self>, source: &smithay_client_toolkit::reexports::client::protocol::wl_data_source::WlDataSource, mime: String, fd: WritePipe) {
        crate::contact::hand::send(self, source, mime, fd);
    }
    fn cancelled(&mut self, _: &Connection, _: &QueueHandle<Self>, source: &smithay_client_toolkit::reexports::client::protocol::wl_data_source::WlDataSource) {
        crate::contact::hand::cancelled(self, source);
    }
    fn dnd_dropped(&mut self, _: &Connection, _: &QueueHandle<Self>, source: &smithay_client_toolkit::reexports::client::protocol::wl_data_source::WlDataSource) {
        crate::contact::hand::dropped(self, source);
    }
    fn dnd_finished(&mut self, _: &Connection, _: &QueueHandle<Self>, source: &smithay_client_toolkit::reexports::client::protocol::wl_data_source::WlDataSource) {
        crate::contact::hand::finished(self, Some(source));
    }
    fn action(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &smithay_client_toolkit::reexports::client::protocol::wl_data_source::WlDataSource, _: smithay_client_toolkit::reexports::client::protocol::wl_data_device_manager::DndAction) {}
}

impl Dispatch<grab::Manager, ()> for App {
    fn event(_: &mut Self, _: &grab::Manager, _: <grab::Manager as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<grab::Grab, ()> for App {
    fn event(app: &mut Self, grab: &grab::Grab, event: grab::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let grab::Event::Cleared = event;
        if let Some(kind) = app.grab.as_ref().filter(|g| &g.0 == grab).map(|g| g.1) {
            if kind == Kind::Blind {
                // A click elsewhere rolls the blind up rather than snatching it away.
                if let Some((g, _)) = app.grab.take() {
                    g.destroy();
                }
                app.roll_up();
            } else {
                app.close_kind(kind);
            }
        }
    }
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

smithay_client_toolkit::reexports::client::delegate_noop!(App: WpAlphaModifierV1);
smithay_client_toolkit::reexports::client::delegate_noop!(App: WpAlphaModifierSurfaceV1);
delegate_compositor!(App);
delegate_output!(App);
delegate_shm!(App);
delegate_seat!(App);
delegate_pointer!(App);
delegate_layer!(App);
delegate_registry!(App);
delegate_data_device!(App);

/// The next step of a fade, or false: it is over.
fn fade_step(w: &mut Win, qh: &QueueHandle<App>, now: Instant) -> bool {
    let Some(f) = &w.fade else { return false };
    let left = 1.0 - crate::ui::anim::t(f.since, now, FADE_MS) as f64;
    if left <= 0.0 {
        return false;
    }
    f.alpha.set_multiplier((left * left * u32::MAX as f64) as u32);
    let surface = w.layer.wl_surface();
    if !w.frame_pending {
        surface.frame(qh, surface.clone());
        w.frame_pending = true;
    }
    w.layer.commit();
    true
}

fn set_input(surface: &wl_surface::WlSurface, compositor: &CompositorState, input: Option<Vec<(i32, i32, i32, i32)>>) {
    match input {
        Some(rects) => {
            if let Ok(region) = Region::new(compositor) {
                for (x, y, rw, rh) in rects {
                    region.add(x, y, rw, rh);
                }
                surface.set_input_region(Some(region.wl_region()));
            }
        }
        None => surface.set_input_region(None),
    }
}

/// A quick fingerprint of a frame: its pixels, size and input region.
/// The 32 px tiles of `cur` that differ from `prev` (w x h RGBA), as runs
/// along each row (x, y, w, h); None if there is no `prev` to go by.
fn changed_tiles(prev: &[u8], cur: &[u8], w: u32, h: u32) -> Option<Vec<[i32; 4]>> {
    const T: u32 = 32;
    if prev.len() != cur.len() || cur.len() != (w * h * 4) as usize {
        return None;
    }
    let mut out = vec![];
    for ty in 0..h.div_ceil(T) {
        let rows = ty * T..((ty + 1) * T).min(h);
        let mut run: Option<u32> = None;
        for tx in 0..=w.div_ceil(T) {
            let changed = tx < w.div_ceil(T)
                && rows.clone().any(|y| {
                    let a = ((y * w + tx * T) * 4) as usize;
                    let b = ((y * w + ((tx + 1) * T).min(w)) * 4) as usize;
                    prev[a..b] != cur[a..b]
                });
            match (changed, run) {
                (true, None) => run = Some(tx),
                (false, Some(x0)) => {
                    let x1 = (tx * T).min(w);
                    out.push([(x0 * T) as i32, rows.start as i32, (x1 - x0 * T) as i32, (rows.end - rows.start) as i32]);
                    run = None;
                }
                _ => {}
            }
        }
    }
    Some(out)
}

fn frame_hash(px: &[u8], size: (u32, u32), input: &Option<Vec<(i32, i32, i32, i32)>>) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ ((size.0 as u64) << 32 | size.1 as u64);
    let mix = |h: u64, v: u64| (h ^ v).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(29);
    let mut chunks = px.chunks_exact(8);
    for c in &mut chunks {
        h = mix(h, u64::from_le_bytes(c.try_into().unwrap()));
    }
    for &b in chunks.remainder() {
        h = mix(h, b as u64);
    }
    match input {
        None => mix(h, 1),
        Some(rects) => rects.iter().fold(mix(h, 2), |h, r| mix(h, (r.0 as u64) << 48 ^ (r.1 as u64) << 32 ^ (r.2 as u64) << 16 ^ r.3 as u64)),
    }
}

/// DOTSHELL_STATS=1: every 5 s, what the shell drew and what it cost (frames
/// committed per surface kind, CPU time, and the GPU renderer's counts).
mod stats {
    use super::Kind;
    use std::cell::RefCell;
    use std::time::{Duration, Instant};

    #[derive(Default)]
    struct S {
        on: Option<bool>,
        since: Option<Instant>,
        cpu: f64,
        draw: Duration,
        draws: u64,
        /// The longest of them.
        worst: Duration,
        shown: Vec<(Kind, u64)>,
    }

    thread_local! {
        static S: RefCell<S> = RefCell::new(S::default());
    }

    fn on(s: &mut S) -> bool {
        *s.on.get_or_insert_with(|| std::env::var_os("DOTSHELL_STATS").is_some())
    }

    fn cpu_time() -> f64 {
        let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &mut ts) };
        ts.tv_sec as f64 + ts.tv_nsec as f64 * 1e-9
    }

    pub fn tick(now: Instant) {
        S.with(|s| {
            let mut s = s.borrow_mut();
            if !on(&mut s) {
                return;
            }
            let Some(since) = s.since else {
                s.since = Some(now);
                s.cpu = cpu_time();
                return;
            };
            let dt = now.duration_since(since).as_secs_f64();
            if dt < 5.0 {
                return;
            }
            let cpu = cpu_time();
            let shown: Vec<String> = s.shown.iter().map(|(k, n)| format!("{k:?} {:.1}/s", *n as f64 / dt)).collect();
            #[allow(unused_mut)]
            let mut line = format!(
                "dotshell stats: cpu {:.1}%, view.draw {:.3} ms (worst {:.1}) x{} ({})",
                (cpu - s.cpu) / dt * 100.0,
                s.draw.as_secs_f64() * 1000.0 / s.draws.max(1) as f64,
                s.worst.as_secs_f64() * 1000.0,
                s.draws,
                shown.join(", ")
            );
            #[cfg(feature = "gpu")]
            if crate::gfx::backend() == crate::gfx::Backend::Gpu {
                line += &format!("; gpu: {}", crate::gfx::gpu::take_stats().line());
            }
            eprintln!("{line}");
            *s = S { on: Some(true), since: Some(now), cpu, ..Default::default() };
        });
    }

    pub fn drew(d: Duration) {
        S.with(|s| {
            let mut s = s.borrow_mut();
            s.draw += d;
            s.worst = s.worst.max(d);
            s.draws += 1;
        });
    }

    pub fn shown(k: Kind) {
        S.with(|s| {
            let mut s = s.borrow_mut();
            match s.shown.iter_mut().find(|e| e.0 == k) {
                Some(e) => e.1 += 1,
                None => s.shown.push((k, 1)),
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::changed_tiles;

    #[test]
    fn tiles_that_changed() {
        let (w, h) = (100u32, 70u32);
        let a = vec![0u8; (w * h * 4) as usize];
        let mut b = a.clone();
        assert_eq!(changed_tiles(&a, &b, w, h), Some(vec![]));
        // A pixel in the last (narrow, short) tile, and two side by side.
        b[((65 * w + 99) * 4) as usize] = 1;
        b[((10 * w + 31) * 4) as usize] = 1;
        b[((10 * w + 32) * 4) as usize] = 1;
        assert_eq!(changed_tiles(&a, &b, w, h), Some(vec![[0, 0, 64, 32], [96, 64, 4, 6]]));
        assert_eq!(changed_tiles(&[], &b, w, h), None);
    }
}
