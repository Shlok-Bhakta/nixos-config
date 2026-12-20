// The blind on screen: the ruler the bar draws (Ruler) and the blind's own
// surface (BlindView). Every picture is drawn once into a layer and kept
// until what it shows changes (a fetch, the minute, the chosen day); a frame
// while the blind moves only lays those layers through the window the hem
// opens, then the hem, the cord and whatever is live (the spark, the rain,
// a ripple) on top. Nothing here blooms per frame.
use super::layouts::{self, Act, Hit, Row};
use super::paint::{g4, pocket_x, Axis, DOT, PIT, POCKET_W};
use super::sky::{self, Day, Now};
use super::{Blind, CAL, DAY, HEM, RIPPLE_MS, RULER, STRIP, WEEK};
use crate::gfx::Canvas;
use crate::state::State;
use crate::theme::*;
use crate::ui::draw::{dots, halo, with_bloom, Rgba};
use crate::ui::text::Text;
use crate::view::{keys, Cx, Key, Out, Pointer, Spec, View};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::hash::{Hash, Hasher};
use std::time::Instant;
use tiny_skia::{PixmapPaint, Transform};

/// The blind's cloth, under everything on it.
const CLOTH: Rgba = Rgba(17, 17, 28, 1.0);
/// The bloom on the blind's pictures (the bar's dimmer neon).
const NEON: f32 = 0.8;
/// A new face (another notch, month, the week big, a day unfolded) comes in
/// over the old one in a short crossfade: nothing goes dark.
const FADE_S: f32 = 0.11;

/// Where the hem rests at the foot of a screen `screen_h` tall (the bar's
/// strip above it), on the grid.
pub fn floor_for(screen_h: f32) -> f32 {
    ((screen_h - crate::bar::STRIP as f32 - HEM) / PIT).floor() * PIT
}

/// What the pictures show, as one number: a new fetch, the minute, a timer.
fn data_key(st: &State, now: &Now, w: f32) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let c = &st.calendar;
    (c.fetched, c.events.len(), c.cals.len()).hash(&mut h);
    let wx = &st.weather;
    (wx.fetched_at, wx.hourly.len(), wx.daily.len(), wx.ready(now.t)).hash(&mut h);
    (now.day, now.min, w.to_bits()).hash(&mut h);
    if let Some(t) = &st.timer.current {
        let kind = match t.kind {
            crate::timer::Kind::Plain => 0,
            crate::timer::Kind::Focus(n) => 1000 + n,
            crate::timer::Kind::Break(n) => 2000 + n,
        };
        (t.start, t.end, kind, t.lit(now.t, 12), (t.left(now.t) + 59) / 60).hash(&mut h);
    }
    h.finish()
}

fn key_of(base: u64, extra: impl Hash) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (base, extra).hash(&mut h);
    h.finish()
}

/// A picture kept between frames, with what was drawn into it and what
/// in it takes clicks.
#[derive(Default)]
struct Cached {
    cv: Option<Canvas>,
    key: u64,
    hits: Vec<Hit>,
}

impl Cached {
    /// Draws it afresh if `key` changed (into the old canvas when the size
    /// is the same). True if it did.
    fn ensure(&mut self, key: u64, w: u32, h: u32, f: impl FnOnce(&mut Canvas) -> Vec<Hit>) -> bool {
        if self.key == key && self.cv.as_ref().is_some_and(|c| (c.width(), c.height()) == (w, h)) {
            return false;
        }
        let mut cv = match self.cv.take() {
            Some(c) if (c.width(), c.height()) == (w, h) => c,
            _ => match Canvas::new(w.max(1), h.max(1)) {
                Some(c) => c,
                None => return false,
            },
        };
        cv.clear();
        self.hits = with_bloom(NEON, || f(&mut cv));
        self.cv = Some(cv);
        self.key = key;
        true
    }
    fn lay(&self, pm: &mut Canvas, x: f32, y: f32, clip: [i32; 4], opacity: f32) {
        let Some(cv) = &self.cv else { return };
        let (x, y) = (x.round(), y.round());
        let clip = [clip[0].max(x as i32), clip[1].max(y as i32), clip[2].min(x as i32 + cv.width() as i32), clip[3].min(y as i32 + cv.height() as i32)];
        let pp = PixmapPaint { opacity, ..Default::default() };
        pm.draw_canvas_clipped(cv, &pp, Transform::from_translate(x, y), clip);
    }
}

// ---- the ruler, on the bar -----------------------------------------------------------

/// The bar as today, kept as a picture (clear behind: the bar's cloth shows
/// through) that the bar fades in over its cloth as the clock is clicked.
#[derive(Default)]
pub struct Ruler {
    pic: Cached,
    /// Now's column, and the columns the spark runs along (to the next plan).
    now_x: f32,
    spark: Option<(i32, i32)>,
    /// Today, as the bar writes it at the ruler's left ("SAT 19").
    date: String,
}

impl Ruler {
    /// Ready for a bar `w` wide: drawn afresh if what it shows changed.
    pub fn prepare(&mut self, st: &State, w: f32) {
        let now = Now::of(st);
        let ax = Axis::ruler(w);
        self.now_x = ax.x(now.min as f32);
        let key = data_key(st, &now, w);
        let mut spark = self.spark;
        let built = self.pic.ensure(key, w as u32, crate::bar::STRIP, |cv| {
            let today = Day::get(st, now.day, None);
            layouts::ruler(cv, &today, &ax, &now);
            spark = spark_cols(&today, &ax, &now);
            vec![]
        });
        if built || self.date.is_empty() {
            self.spark = spark;
            self.date = layouts::day_label(now.day);
        }
    }

    /// Where now is along the bar, for the clock to ride to.
    pub fn now_x(&self) -> f32 {
        self.now_x
    }

    pub fn date(&self) -> &str {
        &self.date
    }

    /// A spark to run (now and the next plan far enough apart).
    pub fn sparks(&self) -> bool {
        self.spark.is_some_and(|(a, b)| b - a >= 2)
    }

    /// Laid on the bar at `alpha` (the morph's second half), and the spark
    /// running along it while `live`.
    pub fn draw(&self, pm: &mut Canvas, alpha: f32, live: f32, t: f32) {
        if alpha <= 0.0 {
            return;
        }
        let w = pm.width() as i32;
        self.pic.lay(pm, 0.0, 0.0, [0, 0, w, crate::bar::STRIP as i32], alpha.min(1.0));
        if let (Some((n0, n1)), true) = (self.spark, live * alpha > 0.02) {
            spark(pm, n0, n1, &[17.0], live * alpha, t * 0.5);
        }
    }
}

/// The spark: a short peach comet running from now to the next plan along
/// grid rows (top-left y of each), its head haloed.
fn spark(pm: &mut Canvas, n0: i32, n1: i32, rows: &[f32], live: f32, phase: f32) {
    let n = n1 - n0;
    if n < 2 {
        return;
    }
    let pos = ((phase % 1.0) * n as f32).floor() as i32;
    for q in 0..5 {
        let c = n0 + pos - q;
        if c < n0 {
            break;
        }
        let x = c as f32 * PIT + 1.0;
        let a = (1.0 - q as f32 * 0.2) * live;
        for &y in rows {
            dots(pm, &[(x, y)], DOT, PEACH.a(a), 0.0, 0);
            if q == 0 {
                halo(pm, x + DOT / 2.0, y + DOT / 2.0, PEACH, 0.9 * live, 3.0);
            }
        }
    }
}

/// Rain running down a wet day's band: drops on the band's diagonals,
/// each a bright dot with a fading tail. `seed` keeps each day's own.
fn rain(out: &mut [Vec<(f32, f32)>; 3], ax: &Axis, seed: i32, by: f32, rows: i32, t: f32) {
    let hash = |v: f32| ((v.sin() * 43_758.547).fract()).abs();
    let (c0, c1) = ((ax.x0 / PIT) as i32, (ax.end() / PIT) as i32);
    let r0 = (by / PIT).ceil() as i32;
    for n in 0..34 {
        let cs = c0 + 8 + (hash(seed as f32 * 131.0 + n as f32) * (c1 - c0 - 8) as f32) as i32;
        let pos = (t * (0.6 + hash(n as f32 * 3.3) * 0.5) + hash(n as f32 * 7.0 + seed as f32)) % 1.0;
        let r = (pos * (rows + 5) as f32).floor() as i32 - 2;
        for (q, o) in out.iter_mut().enumerate() {
            let rr = r - q as i32;
            if rr < 0 || rr >= rows {
                continue;
            }
            let c = cs - rr;
            if (c + rr) % 6 != 0 {
                continue;
            }
            o.push((c as f32 * PIT + 1.0, (r0 + rr) as f32 * PIT + 1.0));
        }
    }
}

/// Seconds on a steady clock, for what runs in a loop (the spark, rain).
pub fn clock(now: Instant) -> f32 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    now.saturating_duration_since(*START.get_or_init(Instant::now)).as_secs_f32()
}

// ---- the blind ---------------------------------------------------------------------

/// Which picture the blind shows: it goes by where the hem is.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Face {
    Day,
    Week,
    /// The month shown, its week opened big (that week's Monday), a day unfolded.
    Month(i32, Option<i32>, Option<i32>),
}

impl Face {
    fn at(b: &Blind, hem: f32) -> Face {
        if hem < (b.stop(DAY) + b.stop(WEEK)) / 2.0 {
            Face::Day
        } else if hem < (b.stop(WEEK) + b.stop(CAL)) / 2.0 {
            Face::Week
        } else {
            Face::Month(b.month, b.week.then(|| sky::monday(b.sel)), b.unfolded)
        }
    }
}

/// A day band on the face where something runs while live.
#[derive(Clone, Copy)]
struct Band {
    n: i32,
    by: f32,
    bh: f32,
    wet: bool,
    /// Today's: the spark's columns, now to the next plan.
    spark: Option<(i32, i32)>,
}

pub struct BlindView {
    monitor: String,
    inset: (i32, i32),
    day: Cached,
    week: Cached,
    month: Cached,
    pocket: Cached,
    mark: Cached,
    tags: Cached,
    hem: Cached,
    rings: [Cached; 2],
    /// Where the chosen day's row sits in the month (for its mark).
    rows: Vec<Row>,
    /// The bands where the spark and the rain run, per face.
    bands: [Vec<Band>; 3],
    face: Option<Face>,
    /// A crossfade under way: the old face as one picture, and when it began.
    fade: Option<(Canvas, Instant)>,
    /// The chosen day the face was last drawn with (the old face's mark).
    shown_sel: i32,
    /// What was drawn last, for input() and spec().
    shown_hem: f32,
    shown_stage: usize,
    width: f32,
    dragging: bool,
    hot: bool,
    /// Reused each frame for the live dots (no allocation while it moves).
    scratch: [Vec<(f32, f32)>; 3],
    /// What the faces not on show were last drawn for, and whether a frame
    /// is wanted to draw them while the blind rests (not mid-pull, where a
    /// fresh week or month cost a few frames).
    warmed: u64,
    want_warm: bool,
}

impl BlindView {
    pub fn new(monitor: &str) -> BlindView {
        BlindView {
            monitor: monitor.to_string(),
            inset: (0, 0),
            day: Cached::default(),
            week: Cached::default(),
            month: Cached::default(),
            pocket: Cached::default(),
            mark: Cached::default(),
            tags: Cached::default(),
            hem: Cached::default(),
            rings: Default::default(),
            rows: vec![],
            bands: Default::default(),
            face: None,
            fade: None,
            shown_sel: 0,
            shown_hem: 0.0,
            shown_stage: RULER,
            width: 0.0,
            dragging: false,
            hot: false,
            scratch: Default::default(),
            warmed: 0,
            want_warm: false,
        }
    }

    /// The pictures a face needs, drawn afresh where what they show changed.
    fn prepare(&mut self, st: &State, text: &mut Text, face: Face, w: f32) {
        let now = Now::of(st);
        let base = data_key(st, &now, w);
        let b = &st.blind;
        let wi = w as u32;
        match face {
            Face::Day => {
                let ax = Axis::ruler(w);
                let h = (super::STOPS[DAY] + PIT) as u32;
                if self.day.ensure(key_of(base, "day"), wi, h, |cv| {
                    cv.fill(CLOTH);
                    let d = Day::get(st, now.day, None);
                    layouts::day(cv, st, &d, &ax, &now)
                }) {
                    let d = Day::get(st, now.day, None);
                    let (by, bh) = layouts::DAY_BAND;
                    self.bands[0] = vec![Band { n: now.day, by, bh, wet: false, spark: spark_cols(&d, &ax, &now) }];
                }
            }
            Face::Week => {
                let ax = Axis::ruler(w);
                let h = (super::STOPS[WEEK] + 2.0 * PIT) as u32;
                if self.week.ensure(key_of(base, "week"), wi, h, |cv| {
                    cv.fill(CLOTH);
                    layouts::week(cv, st, &ax, &now)
                }) {
                    self.bands[1] = layouts::week_rows(now.day).iter().map(|r| band_of(st, r, &ax, &now)).collect();
                }
            }
            Face::Month(..) => {
                let ax = Axis::month(w);
                let floor = b.stop(CAL);
                let h = floor as u32;
                let mk = key_of(base, (b.month, b.week, b.week.then(|| sky::monday(b.sel)), b.unfolded, floor.to_bits()));
                // The rows go with the month's picture (worked out again only with it).
                if mk != self.month.key || self.rows.is_empty() {
                    self.rows = layouts::month_rows(b);
                }
                let rows = &self.rows;
                if self.month.ensure(mk, wi, h, |cv| {
                    cv.fill(CLOTH);
                    layouts::month(cv, text, st, b, rows, &now)
                }) {
                    let shown = sky::month_of(now.day) == b.month;
                    self.bands[2] = rows.iter().filter(|_| shown).map(|r| band_of(st, r, &ax, &now)).filter(|x| x.wet).collect();
                }
                let px = pocket_x(w);
                self.pocket.ensure(key_of(base, ("pocket", b.sel, floor.to_bits())), POCKET_W as u32, h, |cv| layouts::pocket(cv, text, st, b, &now, px));
                match rows.iter().find(|r| r.n == b.sel).copied() {
                    Some(r) => {
                        self.mark.ensure(key_of(w.to_bits() as u64, (r.n, r.y.to_bits(), r.h.to_bits())), wi, (r.h + 16.0) as u32, |cv| {
                            layouts::mark(cv, &r);
                            vec![]
                        });
                    }
                    None => self.mark = Cached::default(),
                }
            }
        }
    }

    /// A face's pictures laid at the top of `pm`, through `clip`.
    fn lay_face(&self, pm: &mut Canvas, face: Face, clip: [i32; 4], sel: i32) {
        let w = pm.width() as f32;
        let (pic, h) = match face {
            Face::Day => (&self.day, super::STOPS[DAY] + PIT),
            Face::Week => (&self.week, super::STOPS[WEEK] + 2.0 * PIT),
            Face::Month(..) => (&self.month, f32::MAX),
        };
        pic.lay(pm, 0.0, 0.0, clip, 1.0);
        // The cloth goes on below a picture shorter than the window.
        if (clip[3] as f32) > h {
            crate::ui::draw::fill_rect(pm, 0.0, h, w, clip[3] as f32 - h, CLOTH);
        }
        if let Face::Month(..) = face {
            if let Some(r) = self.rows.iter().find(|r| r.n == sel) {
                self.mark.lay(pm, 0.0, r.y - 8.0, clip, 1.0);
            }
            self.pocket.lay(pm, pocket_x(w), 0.0, clip, 1.0);
        }
    }

    /// The old face as one picture, as tall as the window (`h`), to fade
    /// out over the new one. Drawn into the last one's canvas when it can be.
    fn snapshot(&mut self, face: Face, w: u32, h: u32, sel: i32) -> Option<Canvas> {
        let mut cv = match self.fade.take() {
            Some((c, _)) if (c.width(), c.height()) == (w, h.max(1)) => c,
            _ => Canvas::new(w, h.max(1))?,
        };
        cv.clear();
        self.lay_face(&mut cv, face, [0, 0, w as i32, h as i32], sel);
        Some(cv)
    }

    /// The old face fading out over the new one, if it still is.
    fn fade_out(&self, pm: &mut Canvas, hem: f32, now: Instant) {
        let Some((old, t0)) = &self.fade else { return };
        let t = now.saturating_duration_since(*t0).as_secs_f32() / FADE_S;
        if t >= 1.0 {
            return;
        }
        let a = 1.0 - t * t * (3.0 - 2.0 * t);
        let w = pm.width() as i32;
        let pp = PixmapPaint { opacity: a, ..Default::default() };
        pm.draw_canvas_clipped(old, &pp, Transform::identity(), [0, 0, w, hem as i32]);
    }

    /// Whether the face shown through `hem` has rain or a spark on it.
    fn has_live(&self, face: Face, hem: f32) -> bool {
        let i = match face {
            Face::Day => 0,
            Face::Week => 1,
            Face::Month(..) => 2,
        };
        self.bands[i].iter().any(|b| b.by + b.bh <= hem && (b.wet || b.spark.is_some_and(|(a, z)| z - a >= 2)))
    }

    /// The spark and the rain over the face, while live.
    fn live(&mut self, pm: &mut Canvas, face: Face, hem: f32, live: f32, t: f32, w: f32) {
        if live <= 0.02 {
            return;
        }
        let (i, ax) = match face {
            Face::Day => (0, Axis::ruler(w)),
            Face::Week => (1, Axis::ruler(w)),
            Face::Month(..) => (2, Axis::month(w)),
        };
        for v in self.scratch.iter_mut() {
            v.clear();
        }
        for b in self.bands[i].iter().filter(|b| b.by + b.bh <= hem) {
            if b.wet {
                rain(&mut self.scratch, &ax, b.n, b.by, (b.bh / PIT) as i32, t);
            }
            if let Some((n0, n1)) = b.spark {
                spark(pm, n0, n1, &[b.by + 1.0, b.by + b.bh - PIT + 1.0], live, t * 0.45);
            }
        }
        for (q, v) in self.scratch.iter().enumerate() {
            dots(pm, v, DOT, SKY.a(if q == 0 { 1.0 } else { 0.45 / q as f32 } * live), 0.0, 0);
        }
    }

    /// The hem: its weave, the handle with a dot per notch (this one lit),
    /// the shadow it casts; drawn once per notch.
    fn hem_pic(&mut self, w: f32, stage: usize) {
        let cx = (w / 2.0).round();
        self.hem.ensure(key_of(w.to_bits() as u64, stage), w as u32, (HEM + 44.0) as u32, |cv| {
            // The shadow under the hem, fading over 44 px (in 2 px steps:
            // the GPU's list has no gradients).
            for k in 0..22 {
                crate::ui::draw::fill_rect(cv, 0.0, HEM + k as f32 * 2.0, w, 2.0, Rgba(0, 0, 0, 0.55 * (1.0 - k as f32 / 22.0)));
            }
            crate::ui::draw::fill_rect(cv, 0.0, 0.0, w, HEM, Rgba(26, 26, 40, 1.0));
            super::paint::fab(cv, 0.0, 0.0, w, PIT, OVERLAY0.a(0.55));
            super::paint::fab(cv, 0.0, PIT, w, PIT, OVERLAY1.a(0.7));
            super::paint::fab(cv, 0.0, 2.0 * PIT, w, PIT, SUBTEXT1.a(0.5));
            crate::ui::rrect(cv, cx - 40.0, 0.0, 80.0, HEM + 3.0, 5.0, Rgba(38, 38, 58, 1.0));
            for k in 1..=4usize {
                let on = k == stage;
                let c = if on { PEACH } else if k < stage { SUBTEXT0 } else { OVERLAY0 };
                let x = cx - 27.0 + (k - 1) as f32 * 18.0;
                crate::ui::draw::dots_k(cv, &[(x - 2.0, 4.0)], 4.0, c.a(if on { 1.0 } else { 0.7 }), if on { 2.5 } else { 0.0 }, 1.0);
            }
            vec![]
        });
    }

    /// The ring at the cord's end, bloom and all (normal and under the pointer).
    fn ring_pic(&mut self, hot: bool) -> &Cached {
        let i = hot as usize;
        self.rings[i].ensure(1, 40, 40, |cv| {
            let c = if hot { LAVENDER } else { SUBTEXT1 };
            let pts: Vec<(f32, f32)> = (0..14)
                .map(|j| {
                    let a = j as f32 / 14.0 * std::f32::consts::TAU;
                    (20.0 + a.cos() * 8.0 - DOT / 2.0, 20.0 + a.sin() * 8.0 - DOT / 2.0)
                })
                .collect();
            dots(cv, &pts, DOT, c, if hot { 3.0 } else { 2.0 }, 1);
            vec![]
        });
        &self.rings[i]
    }

    /// The cord's top and its ring's centre, for a hem at `hem`.
    fn cord(&self, hem: f32, sway: f32, w: f32) -> ((f32, f32), (f32, f32)) {
        let cx = (w / 2.0).round();
        let top = hem + HEM + 3.0;
        let l = 26.0;
        ((cx, top), (cx + sway.sin() * (l + 9.0), top + sway.cos() * l + 9.0))
    }

    fn on_handle(&self, x: f32, y: f32) -> bool {
        let hem = self.shown_hem;
        let (_, ring) = self.cord(hem, 0.0, self.width);
        (y >= hem - 6.0 && y <= hem + HEM + 6.0) || (x - ring.0).hypot(y - ring.1) < 22.0
    }

    /// What a click at (x, y) on the face shown does.
    fn act_at(&self, x: f32, y: f32) -> Option<Act> {
        if y >= self.shown_hem {
            return None;
        }
        let none: &[Hit] = &[];
        let (a, b) = match self.face {
            Some(Face::Day) => (&self.day.hits[..], none),
            Some(Face::Week) => (&self.week.hits[..], none),
            Some(Face::Month(..)) => (&self.pocket.hits[..], &self.month.hits[..]),
            None => (none, none),
        };
        a.iter().chain(b).find(|h| h.contains(x, y)).map(|h| h.act)
    }

    fn act(&mut self, cx: &mut Cx, a: Act) {
        let now = cx.now;
        let today = Now::of(cx.st).day;
        let st = &mut *cx.st;
        match a {
            Act::Day(n) => st.blind.click_day(n, now),
            Act::Pick(n) => st.blind.pick(n, now),
            Act::Month(d) => st.blind.turn(d, today, now),
            Act::Today => st.blind.today(today, now),
            Act::Week => st.blind.toggle_week(now),
            Act::Timer(secs) => crate::timer::start(st, secs, "", crate::timer::Kind::Plain),
            Act::Pomo => crate::timer::run(st, &crate::timer::Cmd::Pomodoro),
            Act::Stop => crate::timer::stop(st),
            Act::Add => crate::timer::add(st, 5 * 60),
        }
        if matches!(a, Act::Timer(_) | Act::Pomo | Act::Stop | Act::Add) {
            cx.out.push(Out::Changed);
        }
    }
}

/// A row's band, and whether rain or the spark runs on it.
fn band_of(st: &State, r: &Row, ax: &Axis, now: &Now) -> Band {
    let b = layouts::band(r.y, r.h);
    let d = Day::get(st, r.n, None);
    let wet = b.mode != layouts::Mode::Pleat && d.wx.as_ref().is_some_and(|w| w.wet());
    let spark = if r.n == now.day && b.mode != layouts::Mode::Pleat { spark_cols(&d, ax, now) } else { None };
    Band { n: r.n, by: b.by, bh: b.bh, wet, spark }
}

fn spark_cols(d: &Day, ax: &Axis, now: &Now) -> Option<(i32, i32)> {
    let p = d.next(now.min)?;
    Some(((g4(ax.x(now.min as f32)) / PIT) as i32 + 1, (g4(ax.x(p.from as f32)) / PIT) as i32 - 1))
}

/// How tall the surface is: always the whole screen under the bar's strip.
/// A layer surface that changes size while shown is drawn for a frame with
/// its old picture stretched (or missing) in the new box, so the blind never
/// resizes; below the hem it is clear and lets clicks through (`input`).
fn cover(screen_h: f32) -> u32 {
    (screen_h - crate::bar::STRIP as f32).max(1.0) as u32
}

impl View for BlindView {
    fn spec(&self) -> Spec {
        Spec {
            layer: Layer::Top,
            anchor: Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
            exclusive: 0,
            // Keys while it is down (the calendar's arrows, Esc); none
            // while it rolls up.
            keyboard: if self.shown_stage > 0 { KeyboardInteractivity::OnDemand } else { KeyboardInteractivity::None },
            namespace: "dotshell-blind",
            margin: (0, self.inset.1, 0, self.inset.0),
        }
    }

    fn size(&mut self, cx: &mut Cx) -> (u32, u32) {
        let g = cx.st.gaps_out;
        self.inset = (g[3].max(0), g[1].max(0));
        cx.st.blind.floor = floor_for(cx.screen_h);
        (0, cover(cx.screen_h))
    }

    fn draw(&mut self, cx: &mut Cx, pm: &mut Canvas) {
        let now = cx.now;
        cx.st.blind.step(now);
        if !cx.st.blind.on(&self.monitor) {
            return;
        }
        let w = pm.width() as f32;
        let b = &cx.st.blind;
        let hem = b.hem.round().clamp(0.0, pm.height() as f32);
        let (stage, sway, sel) = (b.stage, b.sway, b.sel);
        let face = Face::at(b, hem);
        // A new face: the old one, as it was last shown, fades out over it
        // (only what the window shows of it: a fade at the floor is a
        // screenful, one picture mid-pull is a few rows).
        if let Some(old) = self.face.filter(|f| *f != face) {
            let (h, old_sel) = (hem.max(1.0) as u32, self.shown_sel);
            self.fade = self.snapshot(old, w as u32, h, old_sel).map(|c| (c, now));
        } else if self.fade.as_ref().is_some_and(|f| now.saturating_duration_since(f.1).as_secs_f32() >= FADE_S) {
            self.fade = None;
        }
        self.prepare(cx.st, cx.text, face, w);
        cx.st.blind.face_live = self.has_live(face, hem);
        let st = &*cx.st;
        self.face = Some(face);
        self.width = w;
        self.shown_hem = hem;
        self.shown_stage = stage;
        self.shown_sel = sel;

        // The face, through the window the hem opens.
        if hem >= 1.0 {
            self.lay_face(pm, face, [0, 0, w as i32, hem as i32], sel);
            let live = st.blind.live(now);
            self.live(pm, face, hem, live, clock(now), w);
            self.fade_out(pm, hem, now);
            // Under the ruler: the weather now and what is next, until the
            // blind is pulled past them.
            let a = (1.0 - (hem - STRIP) / 70.0).clamp(0.0, 1.0);
            if a > 0.01 {
                let nowv = Now::of(st);
                let key = data_key(st, &nowv, w);
                self.tags.ensure(key, w as u32, STRIP as u32, |cv| {
                    let today = Day::get(st, nowv.day, None);
                    layouts::tags(cv, st, &today, &Axis::ruler(w), &nowv);
                    vec![]
                });
                self.tags.lay(pm, 0.0, 0.0, [0, 0, w as i32, hem as i32], a);
            }
        }

        // The hem, the cord and its ring.
        self.hem_pic(w, stage);
        self.hem.lay(pm, 0.0, hem, [0, 0, w as i32, pm.height() as i32], 1.0);
        if let Some(t) = st.blind.landed {
            let ms = now.saturating_duration_since(t).as_millis() as u64;
            if ms < RIPPLE_MS {
                // The click into a notch runs out from the handle along the hem.
                let ct = ms as f32 / 1000.0;
                let rip = (-ct * 2.6).exp();
                let v = &mut self.scratch[0];
                v.clear();
                let cxm = (w / 2.0).round();
                let mut x = 1.0;
                while x < w {
                    let d = (x + 1.5 - cxm).abs() - ct * 2000.0;
                    if rip * (-(d * d) / 9000.0).exp() > 0.08 {
                        v.push((x, hem + PIT + 1.0));
                    }
                    x += PIT;
                }
                // Fading as it ends, so its last frame leaves nothing behind.
                dots(pm, v, DOT, PEACH.a(0.95 * (1.0 - ms as f32 / RIPPLE_MS as f32)), 0.0, 0);
            }
        }
        let ((tx, ty), (rx, ry)) = self.cord(hem, sway, w);
        let mut cord = [(0.0, 0.0); 4];
        for (k, c) in cord.iter_mut().enumerate() {
            let f = k as f32 / 4.0;
            *c = (tx + sway.sin() * f * 26.0 - DOT / 2.0, ty + sway.cos() * f * 26.0 - DOT / 2.0);
        }
        dots(pm, &cord, DOT, OVERLAY1.a(0.9), 0.0, 0);
        let hot = self.hot || self.dragging;
        self.ring_pic(hot);
        self.rings[hot as usize].lay(pm, rx - 20.0, ry - 20.0, [0, 0, w as i32, pm.height() as i32], 1.0);

        // At rest, every face it can be pulled to drawn ahead: one frame
        // after it stops (so the landing is not held up), and again only
        // when what they show changes.
        let b = &cx.st.blind;
        let want = key_of(data_key(cx.st, &Now::of(cx.st), w), (b.sel, b.stage));
        if b.moving() || b.stage == 0 || self.fade.is_some() || want == self.warmed {
            self.want_warm = false;
        } else if !self.want_warm {
            self.want_warm = true;
        } else {
            self.want_warm = false;
            self.warmed = want;
            let faces = [Face::at(b, b.stop(DAY)), Face::at(b, b.stop(WEEK)), Face::at(b, b.stop(CAL))];
            for f in faces {
                self.prepare(cx.st, cx.text, f, w);
            }
        }
    }

    fn input(&self) -> Option<Vec<(i32, i32, i32, i32)>> {
        if self.shown_stage == 0 {
            // Rolling up: clicks go through to what is under it.
            return Some(vec![]);
        }
        let (h, w) = (self.shown_hem as i32, self.width as i32);
        let (_, ring) = self.cord(self.shown_hem, 0.0, self.width);
        Some(vec![(0, 0, w.max(1), h + HEM as i32 + 4), (ring.0 as i32 - 24, h + HEM as i32, 48, 60)])
    }

    fn clickable(&self, x: f32, y: f32) -> bool {
        self.on_handle(x, y) || self.act_at(x, y).is_some()
    }

    fn animating(&self, now: Instant) -> bool {
        // (A frame past the end, to lay the face plainly.)
        self.want_warm || self.fade.as_ref().is_some_and(|f| now.saturating_duration_since(f.1).as_secs_f32() < FADE_S + 0.04)
    }

    fn pointer(&mut self, cx: &mut Cx, ev: &Pointer) {
        let now = cx.now;
        match *ev {
            Pointer::Enter(x, y) | Pointer::Motion(x, y) => {
                if self.dragging {
                    cx.st.blind.pull(y, now);
                }
                self.hot = self.on_handle(x, y);
            }
            Pointer::Leave => self.hot = false,
            Pointer::Press { x, y, .. } => {
                if self.on_handle(x, y) {
                    self.dragging = true;
                    cx.st.blind.grab(y, now);
                } else if let Some(a) = self.act_at(x, y) {
                    self.act(cx, a);
                }
            }
            Pointer::Release { .. } => {
                if self.dragging {
                    self.dragging = false;
                    cx.st.blind.release(super::Tug::Next, now);
                }
            }
            Pointer::Scroll { x, y, dir } => {
                let on_days = y < self.shown_hem && !self.on_handle(x, y) && matches!(Face::at(&cx.st.blind, self.shown_hem), Face::Month(..));
                cx.st.blind.scroll(dir, !on_days, now)
            }
        }
    }

    fn key(&mut self, cx: &mut Cx, k: &Key) {
        let now = cx.now;
        let today = Now::of(cx.st).day;
        let b = &mut cx.st.blind;
        match k.code {
            keys::ESC => b.esc(now),
            keys::LEFT => b.by(-1, now),
            keys::RIGHT => b.by(1, now),
            keys::UP => b.up(now),
            keys::DOWN => b.down(now),
            keys::ENTER | keys::KPENTER => b.enter(now),
            keys::W => b.toggle_week(now),
            keys::HOME | 20 => b.today(today, now),
            keys::PAGEUP => b.turn(-1, today, now),
            keys::PAGEDOWN => b.turn(1, today, now),
            _ => match k.ch {
                Some('[') => b.turn(-1, today, now),
                Some(']') => b.turn(1, today, now),
                _ => {}
            },
        }
    }
}
