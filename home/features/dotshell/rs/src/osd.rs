// The OSD, "Dust Cone": when the volume, the microphone's mute, the
// backlight or the keyboard light changes (from a key, a slider or another
// program alike), loose dust drifts in and builds a speaker cone in the
// bottom edge of the focused screen: a half disc of dot rings with the icon
// at its heart and the value in LED digits above. The first change throws
// the cone's rings out to the level; every later one pumps it and throws
// (or sucks back) one more ring, and how far the rings reach is the level
// (past the dashed 100 ring the dust runs peach to red: boost). A mute
// slumps it into a pile of red sand; the backlight throws rays of sun
// dust, the live microphone draws green dust in (a red seal when muted),
// the keyboard light two blue bands. 1.5 s after the last change it
// crumbles back into dust that drifts off, and its surface closes.
//
// It runs on a laptop's battery, so it only draws while something moves:
// once the cone has settled it asks for no frames until the next change or
// the let-go, and a redraw then is the last picture again. The surface is
// only what the cone and its dust need (cone::W x cone::H), and only while
// it shows. The dust is drawn cheaply (paint.rs).
//
// Bottom centre rather than under the bar: it sits on the overlay layer, so
// it shows over a fullscreen video (where the bar is hidden), and it never
// covers the clock's dropdown, the toasts or a tip, which all live at the top.
mod cone;
mod paint;

use crate::app::{App, Kind};
use crate::gfx::Canvas;
use crate::theme::*;
use crate::ui::text::Style;
use crate::view::{Cx, Spec, View};
use cone::{Ch, Cone, Ev, Reading, STEP};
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
    /// 0-1 (volume can go past 1).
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

/// How long the cone stays after the last change, and how long its dust
/// takes to drift off after that.
const HOLD: u64 = 1500;
const GONE: u64 = 2000;

/// Something changed: show it (or keep showing, with the new value).
pub fn show(app: &mut App, what: What, level: f32, muted: bool) {
    // An open dropdown that shows this already says it.
    let shown_by = match what {
        What::Volume | What::Mic => "Sound",
        What::Brightness => "Light",
        What::Keyboard => "Power",
    };
    // Nor under the lock screen, where it can't be seen.
    if app.st.open.as_ref().map_or(false, |o| o.panel == shown_by) || crate::idle::locked() {
        return;
    }
    let osd = &mut app.st.osd;
    osd.changes = osd.changes.wrapping_add(1);
    osd.shown = Some(Show { what, level, muted, until: Instant::now() + Duration::from_millis(HOLD), n: osd.changes });
    if !app.wins.iter().any(|w| w.kind == Kind::Osd) {
        let focused = app.st.bar.focused.clone();
        let Some(out) = app.output_named(&focused).or_else(|| app.outputs.outputs().next()) else { return };
        app.open(Kind::Osd, out, Box::new(OsdView::default()));
    }
    for w in app.wins.iter_mut().filter(|w| w.kind == Kind::Osd) {
        w.dirty = true;
    }
    // Wake once to let go (frames run the dust off from there), once to close.
    if let Some(t) = app.st.osd.timer.take() {
        app.lp.remove(t);
    }
    let mut letting_go = false;
    let t = app.lp.insert_source(Timer::from_duration(Duration::from_millis(HOLD)), move |_, _, app: &mut App| {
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
    let p = pct(s.level).max(0);
    match s.what {
        What::Volume => Reading { ch: Ch::Vol, pct: p.min(150), muted: s.muted },
        What::Mic => Reading { ch: Ch::Mic, pct: p, muted: s.muted },
        What::Brightness => Reading { ch: Ch::Bri, pct: p.min(100), muted: false },
        What::Keyboard => Reading { ch: Ch::Kbd, pct: p.min(100), muted: false },
    }
}

/// How `new` came from the last reading of its kind.
fn event(old: Option<Reading>, new: Reading) -> Ev {
    let Some(o) = old else {
        // Nothing to compare with (another kind was showing): a step up.
        return Ev { dir: 1, out: new.ch != Ch::Mic, ..Ev::default() };
    };
    let dir = (new.pct - o.pct).signum();
    match new.ch {
        Ch::Vol => Ev { dir, toggled: o.muted != new.muted, unmute: o.muted && !new.muted, out: dir > 0, back: dir < 0 },
        Ch::Bri => Ev { dir, out: dir > 0, back: dir < 0, ..Ev::default() },
        Ch::Mic => Ev { dir: if new.muted { -1 } else { 1 }, toggled: o.muted != new.muted, ..Ev::default() },
        // Every step of the keyboard light throws its bands.
        Ch::Kbd => Ev { dir, out: true, ..Ev::default() },
    }
}

fn slot(ch: Ch) -> usize {
    match ch {
        Ch::Vol => 0,
        Ch::Bri => 1,
        Ch::Mic => 2,
        Ch::Kbd => 3,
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
    /// The last reading of each kind, to tell which way a change went.
    last: [Option<Reading>; 4],
    busy: bool,
    /// The settled picture, laid again for redraws that change nothing.
    rest: Option<Canvas>,
    script: Option<Script>,
}

impl OsdView {
    fn hear(&mut self, s: &Show) {
        let r = reading(s);
        let cone = self.cone.get_or_insert_with(Cone::new);
        cone.kick(event(self.last[slot(r.ch)], r), r);
        self.last[slot(r.ch)] = Some(r);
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
        // A wait at rest is not replayed step by step (nothing moved), nor
        // more than a quarter second of a stall.
        if let Some(c) = self.cone.as_mut().filter(|_| self.script.is_none()) {
            if to - c.t > 0.25 {
                c.t = to - if self.busy { 0.25 } else { 0.0 };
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
        let note = cone.paint(&mut self.ink);
        self.ink.flush(pm);
        if let Some((x, y, a)) = note {
            // A word, as the dropdowns label things.
            let st = Style::new(11.0, RED.a(a)).phase(true);
            let h = cx.text.measure("BOOST", st, None).1;
            cx.text.draw(pm, x, (y - h / 2.0).round(), "BOOST", st, None);
        }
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
/// from the first change, the hold running out 1.5 s after the last).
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
