// The OSD, "Dust Cone": when the volume, the microphone's mute, the
// backlight or the keyboard light changes (from a key, a slider or another
// program alike), a speaker cone lands in the bottom edge of the focused
// screen, on the dropdowns' own dot screen (fewer, bigger LEDs than the
// bar's, as the glyph matrix has them): a half disc of LED bands round the
// icon, the value in LED digits above. It reads within about 120 ms of the
// change: its LEDs land as a short burst of dust from just outside them.
// Every later change throws LEDs out of the mouth (or sucks them back),
// and how far the bands reach is the level (100% is the whole screen). A
// mute slumps it into a pile of red sand; the backlight throws rays of sun,
// the live microphone draws green dust in (a red seal when muted), the
// keyboard light two blue bands. 1.2 s after the last change it crumbles
// into dust that is gone within 300 ms, and its surface closes.
//
// Not while a dropdown or the clock's blind is open on that screen: they
// either show the same thing already or are what is being looked at.
//
// It runs on a laptop's battery, so it only draws while something moves:
// once the cone has landed it asks for no frames until the next change or
// the let-go, and a redraw then is the last picture again. A press costs
// about half a second of frames all told. The surface is only what the
// cone and its dust need (cone::W x cone::H), and only while it shows.
//
// Bottom centre rather than under the bar: it sits on the overlay layer, so
// it shows over a fullscreen video (where the bar is hidden), and it never
// covers the clock's dropdown, the toasts or a tip, which all live at the top.
mod cone;
pub mod paint;

use crate::app::{App, Kind};
use crate::gfx::Canvas;
use crate::view::{Cx, Spec, View};
use cone::{Ch, Cone, Reading, STEP};
use paint::Painter;
use smithay_client_toolkit::reexports::calloop::{
    channel,
    timer::{TimeoutAction, Timer},
    LoopHandle, RegistrationToken,
};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum What {
    Volume,
    Mic,
    Brightness,
    Keyboard,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Show {
    pub what: What,
    /// 0-1 (the volume can go past 1: the cone shows it as full).
    pub level: f32,
    pub muted: bool,
    /// When the cone lets go (it stays while changes keep coming).
    pub until: Instant,
    /// Counts the changes, so each one is seen once.
    pub n: u32,
}

#[derive(Default)]
pub struct Osd {
    pub shown: Option<Show>,
    timer: Option<RegistrationToken>,
    changes: u32,
}

/// How long the cone stays after the last change, and how long after that
/// its surface closes (its dust is gone within 300 ms).
const HOLD: u64 = 1200;
const GONE: u64 = 320;

/// Something changed: show it (or keep showing, with the new value).
pub fn show(app: &mut App, what: What, level: f32, muted: bool) {
    // Not under the lock screen, where it can't be seen.
    if crate::idle::locked() {
        return;
    }
    // Where it shows: where it already is, else the focused screen.
    let focused = app.st.bar.focused.clone();
    let out = app.wins.iter().find(|w| w.kind == Kind::Osd).map(|w| w.output.clone()).or_else(|| app.output_named(&focused)).or_else(|| app.outputs.outputs().next());
    let Some(out) = out else { return };
    if covered(app, &app.monitor_of(&out)) {
        // A dropdown or the blind is open there: it says it already, or is
        // what is being looked at. A cone still showing lets go.
        return let_go(app);
    }
    let osd = &mut app.st.osd;
    osd.changes = osd.changes.wrapping_add(1);
    osd.shown = Some(Show { what, level, muted, until: Instant::now() + Duration::from_millis(HOLD), n: osd.changes });
    if !app.wins.iter().any(|w| w.kind == Kind::Osd) {
        app.open(Kind::Osd, out, Box::new(OsdView::default()));
    }
    arm(app, HOLD);
}

/// A cone that is showing goes now: something else comes in its place.
pub fn let_go(app: &mut App) {
    if let Some(s) = app.st.osd.shown.as_mut().filter(|s| s.until > Instant::now()) {
        s.until = Instant::now();
        arm(app, 0);
    }
}

/// Whether a dropdown (any of them) or the clock's blind is open on `monitor`.
fn covered(app: &App, monitor: &str) -> bool {
    app.wins.iter().any(|w| matches!(w.kind, Kind::Panel | Kind::Blind | Kind::Strip | Kind::Cut) && w.monitor == monitor)
        || app.st.open.as_ref().map_or(false, |o| o.monitor == monitor)
        || (app.st.blind.stage > 0 && app.st.blind.monitor.as_deref() == Some(monitor))
}

/// Wakes the cone in `hold` ms to let go (frames run the dust off from
/// there), then GONE ms later to close its surface.
fn arm(app: &mut App, hold: u64) {
    for w in app.wins.iter_mut().filter(|w| w.kind == Kind::Osd) {
        w.dirty = true;
    }
    if let Some(t) = app.st.osd.timer.take() {
        app.lp.remove(t);
    }
    let mut letting_go = false;
    let t = app.lp.insert_source(Timer::from_duration(Duration::from_millis(hold)), move |_, _, app: &mut App| {
        if !letting_go {
            letting_go = true;
            for w in app.wins.iter_mut().filter(|w| w.kind == Kind::Osd) {
                w.dirty = true;
            }
            return TimeoutAction::ToDuration(Duration::from_millis(GONE));
        }
        app.st.osd.timer = None;
        app.st.osd.shown = None;
        app.close_kind(Kind::Osd);
        TimeoutAction::Drop
    });
    app.st.osd.timer = t.ok();
}

fn pct(v: f32) -> i32 {
    (v * 100.0).round() as i32
}

/// A new picture of the sound: the volume or a mute changed?
pub fn sound(app: &mut App, new: &crate::audio::Sound) {
    let old = &app.st.sound;
    // The first reading, or the server coming back, is not a change.
    if old.sinks.is_empty() || new.sinks.is_empty() {
        return;
    }
    if pct(old.volume) != pct(new.volume) || old.muted != new.muted {
        show(app, What::Volume, new.volume, new.muted);
    } else if old.mic_muted != new.mic_muted {
        // Only the mute: apps with automatic gain move the mic level all call long.
        show(app, What::Mic, new.mic_volume, new.mic_muted);
    }
}

/// The keyboard light, through UPower, which announces every change made
/// through it (the Fn key script asks UPower too). Event-driven.
pub fn start(h: &LoopHandle<'static, App>) {
    let (tx, rx) = channel::channel::<f32>();
    std::thread::spawn(move || {
        futures_lite::future::block_on(async {
            use futures_lite::StreamExt;
            const UP: &str = "org.freedesktop.UPower";
            const PATH: &str = "/org/freedesktop/UPower/KbdBacklight";
            const IFACE: &str = "org.freedesktop.UPower.KbdBacklight";
            let Some(c) = crate::bus::system() else { return };
            let Ok(m) = c.call_method(Some(UP), PATH, Some(IFACE), "GetMaxBrightness", &()).await else { return };
            let max: i32 = m.body().deserialize().unwrap_or(0);
            if max <= 0 {
                return;
            }
            let Ok(rule) = zbus::MatchRule::builder()
                .msg_type(zbus::message::Type::Signal)
                .sender(UP)
                .and_then(|b| b.path(PATH))
                .and_then(|b| b.interface(IFACE))
                .and_then(|b| b.member("BrightnessChanged"))
                .map(|b| b.build())
            else {
                return;
            };
            let Ok(mut st) = zbus::MessageStream::for_match_rule(rule, &c, Some(8)).await else { return };
            while let Some(Ok(m)) = st.next().await {
                if let Ok(v) = m.body().deserialize::<i32>() {
                    let _ = tx.send(v as f32 / max as f32);
                }
            }
        });
    });
    h.insert_source(rx, |ev, _, app: &mut App| {
        if let channel::Event::Msg(v) = ev {
            show(app, What::Keyboard, v, false);
        }
    })
    .ok();
}

// ---- the cone's surface -------------------------------------------------------------

fn reading(s: &Show) -> Reading {
    // 100% is the whole cone; past it (a boost) shows as full.
    let p = pct(s.level).clamp(0, 100);
    match s.what {
        What::Volume => Reading { ch: Ch::Vol, pct: p, muted: s.muted },
        What::Mic => Reading { ch: Ch::Mic, pct: p, muted: s.muted },
        What::Brightness => Reading { ch: Ch::Bri, pct: p, muted: false },
        What::Keyboard => Reading { ch: Ch::Kbd, pct: p, muted: false },
    }
}

/// For --shot: changes at set times instead of keys, and a head start.
struct Script {
    /// Seconds after the first change, and the change.
    steps: Vec<(f32, Show)>,
    next: usize,
    /// Simulated before the first frame (a still at rest).
    head: f32,
    /// Whether the hold runs out (a sequence of frames) or never (a still).
    lets_go: bool,
}

#[derive(Default)]
pub struct OsdView {
    cone: Option<Cone>,
    ink: Painter,
    /// The first change's frame: the simulation's zero.
    t0: Option<Instant>,
    seen: u32,
    busy: bool,
    /// The settled picture, laid again for redraws that change nothing.
    rest: Option<Canvas>,
    script: Option<Script>,
}

impl OsdView {
    fn hear(&mut self, s: &Show) {
        self.cone.get_or_insert_with(Cone::new).kick(reading(s));
    }

    /// Runs the dust up to `to` seconds, taking in changes as they come.
    fn run(&mut self, s: &mut Show, t0: Instant, to: f32) {
        loop {
            let t = self.cone.as_ref().map_or(0.0, |c| c.t);
            if let Some(sc) = self.script.as_mut() {
                while let Some(&(at, next)) = sc.steps.get(sc.next) {
                    if at > t + 1e-4 {
                        break;
                    }
                    let hold = if sc.lets_go { at + HOLD as f32 / 1000.0 } else { 3600.0 };
                    *s = Show { n: s.n.wrapping_add(1), until: t0 + Duration::from_secs_f32(hold), ..next };
                    sc.next += 1;
                }
            }
            if s.n != self.seen {
                self.seen = s.n;
                self.hear(s);
            }
            let Some(cone) = self.cone.as_mut() else { return };
            cone.release_at = s.until.saturating_duration_since(t0).as_secs_f32();
            if cone.t + STEP > to {
                return;
            }
            cone.step();
        }
    }
}

impl View for OsdView {
    fn spec(&self) -> Spec {
        Spec {
            layer: Layer::Overlay,
            anchor: Anchor::BOTTOM,
            exclusive: 0,
            keyboard: KeyboardInteractivity::None,
            namespace: "dotshell-osd",
            margin: (0, 0, 0, 0),
        }
    }

    fn size(&mut self, _: &mut Cx) -> (u32, u32) {
        (cone::W as u32, cone::H as u32)
    }

    fn draw(&mut self, cx: &mut Cx, pm: &mut Canvas) {
        let Some(mut s) = cx.st.osd.shown else { return };
        let head = self.script.as_ref().map_or(0.0, |sc| sc.head);
        let t0 = *self.t0.get_or_insert(cx.now - Duration::from_secs_f32(head));
        let to = cx.now.saturating_duration_since(t0).as_secs_f32();
        // A wait at rest is not replayed (nothing moved, and a change heard
        // now starts now), nor more than a quarter second of a stall.
        if let Some(c) = self.cone.as_mut().filter(|_| self.script.is_none()) {
            if !self.busy {
                c.t = c.t.max(to);
            } else if to - c.t > 0.25 {
                c.t = to - 0.25;
            }
        }
        self.run(&mut s, t0, to);
        cx.st.osd.shown = Some(s);
        let Some(cone) = self.cone.as_mut() else { return };
        let was_busy = self.busy;
        self.busy = !cone.settle();
        if self.busy {
            self.rest = None;
        } else if let Some(r) = self.rest.as_ref().filter(|r| !was_busy && (r.width(), r.height()) == (pm.width(), pm.height())) {
            pm.copy_from(r);
            return;
        }
        cone.paint(&mut self.ink);
        self.ink.flush(pm);
        if !self.busy {
            self.rest = Some(pm.snapshot());
        }
    }

    fn input(&self) -> Option<Vec<(i32, i32, i32, i32)>> {
        // Never in the way of the pointer.
        Some(vec![])
    }

    fn animating(&self, _: Instant) -> bool {
        self.busy
    }
}

/// For --shot: the cone summoned by a change to `what`, then `steps` (a
/// comma-separated list of up, down and mute: five points each, the first
/// a second after, then 0.22 s apart). Settled, unless `timed` (frames
/// from the first change, the hold running out 1.2 s after the last).
pub fn shot_view(st: &mut crate::state::State, what: What, level: f32, muted: bool, steps: &str, timed: bool) -> Result<Box<dyn View>, String> {
    let now = Instant::now();
    let first = Show { what, level, muted, until: now, n: 0 };
    let mut script = vec![(0.0, first)];
    let mut cur = first;
    for (i, step) in steps.split(',').filter(|s| !s.is_empty()).enumerate() {
        match step {
            "up" => cur.level += 0.05,
            "down" => cur.level = (cur.level - 0.05).max(0.0),
            "mute" => cur.muted = !cur.muted,
            _ => return Err(format!("no osd step {step} (up, down, mute)")),
        }
        script.push((1.0 + 0.22 * i as f32, cur));
    }
    let last = script.last().map_or(0.0, |s| s.0);
    st.osd.shown = Some(first);
    let head = if timed { 0.0 } else { last + 3.0 };
    Ok(Box::new(OsdView { script: Some(Script { steps: script, next: 0, head, lets_go: timed }), ..OsdView::default() }))
}

#[cfg(test)]
mod bench {
    use super::*;

    fn cpu() -> f64 {
        let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &mut ts) };
        ts.tv_sec as f64 + ts.tv_nsec as f64 * 1e-9
    }

    /// What a press costs as the shell would draw it: a frame at 60 Hz
    /// while the cone asks for them, and at the timer's wakes (the change
    /// itself, the let-go). DOTSHELL_RENDER=gpu for the GPU renderer.
    /// cargo test --profile fast press_cost -- --ignored --nocapture
    #[test]
    #[ignore]
    fn press_cost() {
        #[cfg(feature = "gpu")]
        if std::env::var("DOTSHELL_RENDER").is_ok_and(|v| v == "gpu") {
            crate::gfx::gpu::init_headless().unwrap();
            crate::gfx::set_backend(crate::gfx::Backend::Gpu);
        }
        for (name, what, level, muted, steps) in [
            ("volume", What::Volume, 0.64, false, ""),
            ("volume:up,up,up", What::Volume, 0.64, false, "up,up,up"),
            ("volume:mute", What::Volume, 0.64, false, "mute"),
            ("brightness", What::Brightness, 0.7, false, ""),
        ] {
            let mut best = (f64::MAX, 0, 0.0);
            for _ in 0..5 {
                let mut st = crate::state::State::demo();
                let mut text = crate::ui::text::Text::default();
                let mut outs = vec![];
                let mut view = shot_view(&mut st, what, level, muted, steps, true).unwrap();
                let t0 = Instant::now();
                let mut cx = Cx { st: &mut st, text: &mut text, out: &mut outs, now: t0, screen_w: 1920.0, screen_h: 1080.0 };
                let (w, h) = view.size(&mut cx);
                let mut pm = Canvas::new(w, h).unwrap();
                let n_steps = steps.split(',').filter(|s| !s.is_empty()).count();
                let mut wakes: Vec<f64> = (0..n_steps).map(|i| 1.0 + 0.22 * i as f64).collect();
                let last = wakes.last().copied().unwrap_or(0.0);
                wakes.push(last + HOLD as f64 / 1000.0);
                let end = last + (HOLD + GONE) as f64 / 1000.0;
                let mut buf = vec![];
                let (mut frames, mut spent, mut last_t) = (0, 0.0, 0.0);
                let mut prev = -1.0;
                let mut live = true;
                let mut k = 0u32;
                loop {
                    let t = k as f64 / 60.0;
                    if t > end {
                        break;
                    }
                    let woken = wakes.iter().any(|&w| w > prev && w <= t);
                    if k == 0 || live || woken {
                        cx.now = t0 + Duration::from_secs_f64(t);
                        let c0 = cpu();
                        pm.clear();
                        view.draw(&mut cx, &mut pm);
                        match &mut pm {
                            Canvas::Cpu(p) => {
                                buf.resize(p.data().len(), 0);
                                for (d, s) in buf.chunks_exact_mut(4).zip(p.data().chunks_exact(4)) {
                                    d[0] = s[2];
                                    d[1] = s[1];
                                    d[2] = s[0];
                                    d[3] = s[3];
                                }
                            }
                            #[cfg(feature = "gpu")]
                            Canvas::Gpu(l) => crate::gfx::gpu::bench_frame(l),
                        }
                        spent += cpu() - c0;
                        frames += 1;
                        live = view.animating(cx.now);
                        if live {
                            last_t = t;
                        }
                    }
                    prev = t;
                    k += 1;
                }
                if spent < best.0 {
                    best = (spent, frames, last_t);
                }
            }
            eprintln!("{name}: {} frames, {:.1} ms CPU, last moving frame {:.2} s after the press ({}x{})", best.1, best.0 * 1000.0, best.2, cone::W, cone::H);
        }
    }
}
