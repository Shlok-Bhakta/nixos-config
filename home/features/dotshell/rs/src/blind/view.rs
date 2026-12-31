// The curtain on screen: the ruler the bar draws (Ruler) and the curtain's own
// surface (BlindView). Every picture (the hours' names, today, each other day,
// the column with the chosen day) is drawn once into a layer and kept until
// what it shows changes; a frame while it moves only lays those layers where
// the cloth has them (cloth.rs, Blind::row), down to the hem. Nothing on the
// cloth is ever swapped for something else, and nothing is drawn afresh for
// the minute or a fetch until the curtain is at rest.
use super::cloth;
use super::column;
use super::layouts::{self, Act, Hit, Sheet};
use super::loose::{self, Loose};
use super::paint::{self, g4, hash, Axis, Pen, CLOTH, DARK, DOT, LIT, PIT};
use super::sky::{self, Day, Falls, Now, Plan};
use super::thread::{self, Way};
use super::{out_cubic, Blind, Tug, CAL, DAY, HEM, MARK_S, RIPPLE_S, RULER, STRIP, WEEK};
use crate::gfx::Canvas;
use crate::state::State;
use crate::theme::*;
use crate::ui::draw::{dots, fill_rect, halo, with_bloom, Rgba};
use crate::ui::text::Text;
use crate::view::{keys, Cx, Key, Out, Pointer, Spec, View, BTN_LEFT};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::time::Instant;
use tiny_skia::{PixmapPaint, Transform};

/// The bloom on the curtain's pictures (the bar's dimmer neon).
const NEON: f32 = 0.8;
/// The plate with a plan's name coming in under the pointer.
const PLATE_S: f32 = 0.09;
/// The thread of what was left undone, let go of.
const FALL_S: f32 = 0.45;
/// The inner corners where the chosen day's row goes over into the column.
const ROUND: f32 = 12.0;
/// How far a press may slip and still be a click.
const SLIP: f32 = 8.0;

/// The notches by name, and how wide a place each has on the hem.
const NAMES: [(&str, usize); 3] = [("Day", DAY), ("Week", WEEK), ("Month", CAL)];
const NAME_W: f32 = 84.0;

/// Where the names' places begin on a hem `w` wide: the middle one in the
/// middle of the screen, under the cord.
fn names_at(w: f32) -> [f32; 3] {
    let mid = (w / 2.0).round();
    [-1.5, -0.5, 0.5].map(|k| mid + k * NAME_W)
}

/// Where the hem rests at the foot of a screen `screen_h` tall (the bar's
/// strip above it), on the grid.
pub fn floor_for(screen_h: f32) -> f32 {
    ((screen_h - crate::bar::STRIP as f32 - HEM) / PIT).floor() * PIT
}

/// What the calendars say, as one number (a fetch that brought back what was
/// there already changes nothing).
fn plans_key(st: &State) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for e in &st.calendar.events {
        (e.cal, e.start, e.end, e.all_day, &e.title, &e.location, &e.link, e.unsure).hash(&mut h);
    }
    for c in &st.calendar.cals {
        let q = c.color();
        (&c.label, q.0, q.1, q.2).hash(&mut h);
    }
    h.finish()
}

/// What the days show, whatever the time: plans, weather, the day it is.
fn days_key(st: &State, now: &Now, w: f32, plans: u64) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let wx = &st.weather;
    (plans, st.calendar.fetched == 0).hash(&mut h);
    (wx.fetched_at, wx.hourly.len(), wx.daily.len()).hash(&mut h);
    (now.day, st.ticks.rev, w.to_bits()).hash(&mut h);
    h.finish()
}

/// And what today shows besides: the minute, a timer.
fn data_key(st: &State, now: &Now, days: u64) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (days, now.min, st.weather.ready(now.t), st.calendar.fetched == 0).hash(&mut h);
    if let Some(t) = &st.timer.current {
        let kind = match t.kind {
            crate::timer::Kind::Plain => 0,
            crate::timer::Kind::Focus(n) => 1000 + n,
            crate::timer::Kind::Break(n) => 2000 + n,
            crate::timer::Kind::Long(n) => 3000 + n,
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
    /// The timer's thread along it.
    thread: Strand,
}

impl Ruler {
    /// Ready for a bar `w` wide: drawn afresh if what it shows changed.
    pub fn prepare(&mut self, st: &State, w: f32) {
        let now = Now::awake(st);
        let ax = Axis::ruler(w);
        self.now_x = ax.x(now.min as f32);
        let key = data_key(st, &now, days_key(st, &now, w, st.calendar.fetched as u64));
        let mut spark = self.spark;
        let built = self.pic.ensure(key, w as u32, crate::bar::STRIP, |cv| {
            let today = Day::get(st, now.day, None);
            layouts::ruler(cv, &today, &ax, &now);
            spark = spark_cols(&today, &ax, &now);
            vec![]
        });
        if built {
            self.spark = spark;
        }
    }

    /// The timer's thread for the next frame; `left`: how far the clock at
    /// now reaches.
    pub fn thread(&mut self, look: Option<thread::Look>, w: f32, left: f32) {
        self.thread.draw(look, w, crate::bar::STRIP as f32, left);
    }

    /// Where now is along the bar, for the clock to ride to.
    pub fn now_x(&self) -> f32 {
        self.now_x
    }

    /// How wide it is (the bar).
    pub fn width(&self) -> f32 {
        self.pic.cv.as_ref().map_or(0.0, |c| c.width() as f32)
    }

    /// A spark to run (now and the next plan far enough apart).
    pub fn sparks(&self) -> bool {
        self.spark.is_some_and(|(a, b)| b - a >= 2)
    }

    /// Laid on the bar at `alpha` (the morph's second half), and the spark
    /// running along it while `live`. The timer's thread takes the place of
    /// the line to the next plan.
    pub fn draw(&self, pm: &mut Canvas, alpha: f32, live: f32, phase: f32) {
        if alpha <= 0.0 {
            return;
        }
        let w = pm.width() as i32;
        self.pic.lay(pm, 0.0, 0.0, [0, 0, w, crate::bar::STRIP as i32], alpha.min(1.0));
        let alone = alpha.min(1.0) * (1.0 - self.thread.look.as_ref().map_or(0.0, |l| l.veil));
        if let Some((n0, n1)) = self.spark {
            super::paint::fab(pm, n0 as f32 * PIT, 16.0, (n1 - n0) as f32 * PIT, PIT, PEACH.a(0.5 * alone));
            if live * alone > 0.02 {
                spark(pm, n0, n1, &[17.0], live * alone, phase);
            }
        }
        self.thread.lay(pm, 0.0, crate::bar::STRIP as i32, alpha.min(1.0));
    }
}

/// The spark: a short peach comet running from now to the next plan along
/// grid rows (top-left y of each), its head haloed.
fn spark(pm: &mut Canvas, n0: i32, n1: i32, rows: &[f32], live: f32, phase: f32) {
    let n = n1 - n0;
    if n < 2 {
        return;
    }
    let pos = (phase.clamp(0.0, 0.999) * n as f32).floor() as i32;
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

/// Snow coming down a day's band: single flakes, slowly, swaying a dot.
fn snow(out: &mut Vec<(f32, f32)>, ax: &Axis, seed: i32, by: f32, rows: i32, t: f32) {
    let (c0, c1) = ((ax.x0 / PIT) as i32, (ax.end() / PIT) as i32);
    let r0 = (by / PIT).ceil() as i32;
    let seed = (seed % 977) as f32;
    for n in 0..64 {
        let n = n as f32;
        // Dots a second, each flake its own; it goes round over the band.
        let fell = t * (5.0 + hash(n * 3.3) * 5.0) + hash(n * 7.0 + seed) * (rows + 3) as f32;
        let r = (fell % (rows + 3) as f32) as i32 - 2;
        if r < 0 || r >= rows - 1 {
            continue;
        }
        let sway = ((fell * 0.5 + n).sin() * 1.2).round() as i32;
        let c = c0 + 1 + (hash(seed * 1.3 + n * 11.0) * (c1 - c0 - 3) as f32) as i32 + sway;
        out.push((c.clamp(c0, c1 - 1) as f32 * PIT + 1.0, (r0 + r) as f32 * PIT + 1.0));
    }
}

// ---- the curtain -------------------------------------------------------------------

/// The timer's thread as a picture of its band, so the hem can cut it.
#[derive(Default)]
struct Strand {
    pic: Cached,
    look: Option<thread::Look>,
}

impl Strand {
    /// Drawn afresh if it looks different: a band `w` wide and `h` tall.
    fn draw(&mut self, look: Option<thread::Look>, w: f32, h: f32, left: f32) {
        if let Some(l) = &look {
            self.pic.ensure(key_of(l.key(), (w.to_bits(), left.to_bits())), w as u32, h as u32, |cv| {
                l.draw(cv, h, left);
                vec![]
            });
        }
        self.look = look;
    }

    /// Laid with its top at `y`, down to `foot`: only where there is any.
    fn lay(&self, pm: &mut Canvas, y: f32, foot: i32, alpha: f32) {
        if let Some(l) = &self.look {
            let (x0, x1) = l.reach();
            self.pic.lay(pm, 0.0, y, [x0 as i32, 0, x1 as i32, foot], alpha);
        }
    }
}

/// What the hem shows: the notch lit, the name under the pointer, and what is
/// wrong with the calendars, if something is.
#[derive(Clone, PartialEq, Hash)]
struct HemLook {
    lit: usize,
    hover: Option<usize>,
    stale: Option<String>,
}

/// One other day's row, and the day it shows.
#[derive(Default)]
struct RowPic {
    row: Cached,
    day: Option<Day>,
}

/// A press that is a click if it is let go of about where it was.
struct Press {
    act: Act,
    at: (f32, f32),
}

pub struct BlindView {
    monitor: String,
    inset: (i32, i32),
    strip: Cached,
    today: Cached,
    /// Today, as its picture shows it, and the spark's columns on its band.
    day: Option<Day>,
    spark: Option<(i32, i32)>,
    rows: HashMap<i32, RowPic>,
    /// The round inner corners over and under the lit row.
    corners: [Cached; 2],
    hem: Cached,
    rings: [Cached; 2],
    /// The column: the day in it, and the one before that while it goes.
    pages: [Cached; 2],
    /// What the page on top shows (its day, and how tight).
    page: Option<(i32, u8)>,
    /// Since when, how plain the one before was then, and whether it is
    /// another day's.
    turned: Option<(Instant, f32, bool)>,
    /// How tight the page is, for what it was worked out.
    fit: (u64, u8),
    /// The little month: from which Monday on, and for which chosen day.
    month: Cached,
    /// The chosen day on it.
    block: Cached,
    /// Whether the page on top is the one that is chosen (its first frame it
    /// is not drawn yet, and takes no clicks).
    page_live: bool,
    month_from: i32,
    month_of: Option<i32>,
    /// What was left undone, the thread it hangs by, and when that was let go.
    loose: Vec<Loose>,
    hang: Cached,
    hangs: bool,
    fell: Option<Instant>,
    /// The timer's thread on today's band.
    strand: Strand,
    /// A press on its handle, and what a click there does.
    threading: Option<Option<Act>>,
    /// Where the timer's thread is taken hold of: its middle, from, to.
    grip: Option<(f32, f32, f32)>,
    press: Option<Press>,
    /// What the calendars said when last looked at (and which fetch that was).
    plans: (i64, usize, u64),
    /// What the pictures are of: kept while the curtain moves.
    now: Option<Now>,
    days: u64,
    data: u64,
    /// What was drawn last, for input() and the pointer.
    shown_hem: f32,
    shown_stage: usize,
    width: f32,
    /// Where the little month is, while it is there.
    month_y: Option<f32>,
    dragging: bool,
    hot: bool,
    /// The pointer on the cloth, while nothing is held.
    at: Option<(f32, f32)>,
    /// The notch whose name on the hem is under the pointer, and where the
    /// hem was then (it moving off a still pointer ends the hover).
    hover: Option<usize>,
    hover_at: f32,
    /// The plan under the pointer: its day and which, since when, and its plate.
    pointed: Option<((i32, usize), Instant)>,
    plate: Cached,
    /// Rows still to be drawn ahead, while the curtain rests.
    cold: bool,
    scratch: Vec<(f32, f32)>,
}

impl BlindView {
    pub fn new(monitor: &str) -> BlindView {
        BlindView {
            monitor: monitor.to_string(),
            inset: (0, 0),
            strip: Cached::default(),
            today: Cached::default(),
            day: None,
            spark: None,
            rows: HashMap::new(),
            corners: Default::default(),
            hem: Cached::default(),
            rings: Default::default(),
            pages: Default::default(),
            page: None,
            turned: None,
            fit: (0, 0),
            month: Cached::default(),
            block: Cached::default(),
            page_live: true,
            month_from: 0,
            month_of: None,
            loose: vec![],
            hang: Cached::default(),
            hangs: false,
            fell: None,
            strand: Strand::default(),
            threading: None,
            grip: None,
            press: None,
            plans: (0, 0, 0),
            now: None,
            days: 0,
            data: 0,
            shown_hem: 0.0,
            shown_stage: RULER,
            width: 0.0,
            month_y: None,
            dragging: false,
            hot: false,
            at: None,
            hover: None,
            hover_at: 0.0,
            pointed: None,
            plate: Cached::default(),
            cold: false,
            scratch: vec![],
        }
    }

    /// What the pictures are to show from now on: looked at only while the
    /// curtain rests (or is new), so that nothing is drawn afresh mid-move.
    fn look(&mut self, cx: &mut Cx, w: f32) -> Now {
        let st = &*cx.st;
        let now = Now::awake(st);
        if let Some(was) = self.now.filter(|n| st.blind.moving() && n.day == now.day && self.width == w) {
            return was;
        }
        let c = &st.calendar;
        if (self.plans.0, self.plans.1) != (c.fetched, c.events.len()) || self.now.is_none() {
            self.plans = (c.fetched, c.events.len(), plans_key(st));
        }
        let was = self.data;
        self.days = days_key(st, &now, w, self.plans.2);
        self.data = data_key(st, &now, self.days);
        self.now = Some(now);
        if self.data != was {
            self.loose = loose::left(st, &now);
            let hangs = self.loose.iter().any(|l| !l.done);
            self.fell = if hangs { None } else if self.hangs { Some(cx.now) } else { self.fell };
            self.hangs = hangs;
            // (How far down today goes in the column: that far is a day.)
            let ax = Axis::ruler(w);
            let s = Sheet { st, now: &now, ax: &ax, loose: &self.loose };
            let told = column::height(cx.text, &s, &s.day(now.day), w - ax.col()) + 12.0;
            cx.st.blind.told = told;
        }
        now
    }

    fn ensure_today(&mut self, text: &mut Text, st: &State, ax: &Axis, now: &Now) {
        let mut seen = None;
        let s = Sheet { st, now, ax, loose: &self.loose };
        if self.today.ensure(self.data, ax.col() as u32, (cloth::TODAY.1 - cloth::TODAY.0) as u32, |cv| {
            let d = s.day(now.day);
            layouts::today(&mut Pen::new(cv, text), &s, &d);
            seen = Some(d);
            vec![]
        }) {
            self.spark = seen.as_ref().and_then(|d| spark_cols(d, ax, now));
            self.day = seen;
        }
    }

    /// Day n's row, drawn if it is not yet. True if it had to be.
    fn ensure_row(&mut self, text: &mut Text, st: &State, n: i32, ax: &Axis, now: &Now) -> bool {
        let pinned = cloth::pinned(n, now.day);
        let gap = if pinned.is_some() { 0.0 } else { cloth::gap(n) };
        let (at, h) = pinned.unwrap_or((cloth::LIST + cloth::top(n, now.day), cloth::ROW));
        let key = key_of(self.days, n);
        let r = self.rows.entry(n).or_default();
        let s = Sheet { st, now, ax, loose: &self.loose };
        let day = &mut r.day;
        r.row.ensure(key, ax.col() as u32, (gap + h) as u32, |cv| {
            let d = s.day(n);
            layouts::row(&mut Pen::new(cv, text), &s, &d, gap, at - gap);
            *day = Some(d);
            vec![]
        })
    }

    /// The hem: a rolled edge, the notches' names in its middle (the one it is
    /// at, or nearest while dragged, on a plate), the keys at its right, the
    /// shadow it casts. Drawn again only when its look changes.
    fn hem_pic(&mut self, text: &mut Text, w: f32, look: &HemLook) {
        self.hem.ensure(key_of(w.to_bits() as u64, look), w as u32, (HEM + 44.0) as u32, |cv| {
            // The shadow under the hem, fading over 44 px (in 2 px steps:
            // the GPU's list has no gradients).
            for k in 0..22 {
                fill_rect(cv, 0.0, HEM + k as f32 * 2.0, w, 2.0, Rgba(0, 0, 0, 0.55 * (1.0 - k as f32 / 22.0)));
            }
            for k in 0..(HEM / 2.0) as i32 {
                let f = k as f32 * 2.0 / HEM;
                let (a, b, t) = if f < 0.14 { (0x0b0b13, 0x1b1b2a, f / 0.14) } else if f < 0.5 { (0x1b1b2a, 0x27283b, (f - 0.14) / 0.36) } else { (0x27283b, 0x13131f, (f - 0.5) / 0.5) };
                fill_rect(cv, 0.0, k as f32 * 2.0, w, 2.0, paint::mix(Rgba::hex(a), Rgba::hex(b), t));
            }
            let base = (HEM / 2.0).round() + 6.0;
            let mut pen = Pen::new(cv, text);
            for (x, (name, n)) in names_at(w).into_iter().zip(NAMES) {
                let (on, hover) = (n == look.lit, look.hover == Some(n));
                if on || hover {
                    pen.on(|cv| crate::ui::rrect(cv, x + 4.0, base - 21.0, NAME_W - 8.0, 30.0, 8.0, Rgba::hex(0x3b3d56).a(if on { 1.0 } else { 0.5 })));
                }
                pen.mid(x + NAME_W / 2.0, base, name, 17.0, if on || hover { paint::HIGH } else { SUBTEXT0 }, false);
            }
            let side = names_at(w)[2] + NAME_W + 24.0;
            let keys = "↑ ↓ day     ← → week     T today     Esc close";
            if side + pen.w(keys, 16.0, false) + 28.0 <= w {
                pen.right(w - 28.0, base, keys, 16.0, SUBTEXT0, false);
            }
            if let Some(s) = &look.stale {
                let s = pen.cut(s, 16.0, names_at(w)[0] - 48.0);
                pen.put(24.0, base, &s, 16.0, RED, false);
            }
            vec![]
        });
    }

    /// The notch whose name is under (x, y) on the hem, if one is.
    fn name_at(&self, x: f32, y: f32) -> Option<usize> {
        let hem = self.shown_hem;
        if y < hem - 2.0 || y > hem + HEM + 3.0 {
            return None;
        }
        names_at(self.width).into_iter().zip(NAMES).find(|(nx, _)| x >= *nx && x < nx + NAME_W).map(|(_, n)| n.1)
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

    /// The hem, or the ring.
    fn on_handle(&self, x: f32, y: f32) -> bool {
        let hem = self.shown_hem;
        let (_, ring) = self.cord(hem, 0.0, self.width);
        (y >= hem - 6.0 && y <= hem + HEM + 6.0) || (x - ring.0).hypot(y - ring.1) < 22.0
    }

    fn col(&self) -> f32 {
        Axis::ruler(self.width).col()
    }

    /// The day whose row is under y, and where its marks are there.
    fn day_at(&self, b: &Blind, y: f32) -> Option<(i32, f32)> {
        if y < STRIP || y >= self.shown_hem {
            return None;
        }
        let past = y < cloth::TODAY.0;
        let n = if past {
            b.today - 2 + ((y - STRIP) / cloth::PAST).min(1.0) as i32
        } else if y < cloth::LIST {
            return Some((b.today, cloth::TODAY.0 + layouts::TODAY_MARKS.0));
        } else {
            cloth::day_at(y - cloth::LIST + b.scroll, b.today)
        };
        // (Drawn back over the days before today: those over it are there
        // twice, and both are that day.)
        let top = if past { b.row(n).0 } else { cloth::LIST + cloth::top(n, b.today) - b.scroll };
        Some((n, top + layouts::marks_at(n, self.now.as_ref()?)))
    }

    /// The plan under (x, y): its day, which of the day's, and its marks' top.
    fn plan_at(&self, b: &Blind, x: f32, y: f32) -> Option<(i32, usize, f32)> {
        let (n, my) = self.day_at(b, y).filter(|_| x < self.col())?;
        let (d, rows) = if n == b.today { (self.day.as_ref()?, layouts::TODAY_MARKS.1) } else { (self.rows.get(&n)?.day.as_ref()?, layouts::ROWS) };
        layouts::plan_at(d, &Axis::ruler(self.width), rows, x, y - my).map(|k| (n, k, my))
    }

    fn plan(&self, today: i32, n: i32, k: usize) -> Option<&Plan> {
        let d = if n == today { self.day.as_ref()? } else { self.rows.get(&n)?.day.as_ref()? };
        d.timed.get(k)
    }

    /// What a click at (x, y) on the cloth does.
    fn act_at(&self, b: &Blind, x: f32, y: f32) -> Option<Act> {
        if y >= self.shown_hem || y < 0.0 {
            return None;
        }
        let col = self.col();
        if x >= col {
            let find = |c: &Cached, y: f32| c.hits.iter().find(|h| h.contains(x - col, y)).map(|h| h.act.clone());
            return match self.month_y {
                Some(my) if y >= my => find(&self.month, y - my),
                _ if b.stage == RULER => Some(Act::Down),
                _ if self.page_live => find(&self.pages[0], y),
                _ => None,
            };
        }
        if y < STRIP {
            return (b.stage == RULER).then_some(Act::Down);
        }
        self.day_at(b, y).map(|(n, _)| Act::Day(n))
    }

    fn act(&mut self, cx: &mut Cx, a: Act) {
        let now = cx.now;
        let b = &mut cx.st.blind;
        match a {
            Act::Down => b.set_stage(DAY, now),
            Act::Day(n) => b.pick(n, now),
            Act::Month(by) => self.month_from += by * 28,
            Act::Today => {
                b.home(now);
                // (Its weeks too, if another month was looked at.)
                self.month_of = None;
            }
            Act::Timer => {
                b.set_stage(0, now);
                cx.out.push(crate::sand::open());
            }
            Act::Join(url) => {
                b.set_stage(0, now);
                cx.out.push(Out::Web(url));
            }
            Act::Tick(k) => {
                let today = b.today;
                if let Some(l) = self.loose.iter().find(|l| l.key == k) {
                    cx.st.ticks.turn(l, today);
                }
            }
        }
    }

    /// The cloth down to the hem: what is chosen lit from behind, the hours,
    /// the days before today, today, and those under it as far as they are
    /// drawn along.
    #[allow(clippy::too_many_arguments)]
    fn lay_cloth(&mut self, pm: &mut Canvas, text: &mut Text, st: &State, ax: &Axis, now: &Now, hem: f32, w: f32, t: Instant) {
        let b = &st.blind;
        let (col, night) = (ax.col(), ax.night());
        let ci = col as i32;
        fill_rect(pm, 0.0, 0.0, col, hem, CLOTH);
        fill_rect(pm, night, 0.0, col - night, hem, DARK);
        fill_rect(pm, col, 0.0, w - col, hem, LIT);
        let clip = [0, 0, ci, hem as i32];
        let list = [0, cloth::LIST as i32, ci, hem as i32];

        // The chosen day and the column are one piece. (At rest a day of the
        // list goes in under today with it; on its way the light is over all.)
        let (y, h, k) = b.mark();
        let (y, foot) = (y.round(), (y + h).round());
        let from = if k < 1.0 || cloth::pinned(b.sel, now.day).is_some() { 0.0 } else { cloth::LIST };
        let (y0, y1) = (y.max(from), foot.min(hem));
        if y1 > y0 {
            fill_rect(pm, 0.0, y0, col, y1 - y0, LIT);
            // (The night, fading before it gets to the column.)
            let shade = Rgba::hex(0x0c0c15);
            fill_rect(pm, night, y0, col - night - 48.0, y1 - y0, shade.a(0.32));
            for i in 0..12 {
                fill_rect(pm, col - 48.0 + i as f32 * 4.0, y0, 4.0, y1 - y0, shade.a(0.32 * (1.0 - (i as f32 + 0.5) / 12.0)));
            }
        }
        if let Some((n, _)) = self.at.filter(|p| p.0 < col && b.drag.is_none()).and_then(|(_, y)| self.day_at(b, y)) {
            if n != b.sel {
                let (y, h) = b.row(n);
                // (Today's with the air round it: up to the days next to it.)
                let (y0, y1) = match cloth::pinned(n, now.day) {
                    Some(_) if n == now.day => (y - cloth::AIR, cloth::LIST),
                    Some(_) => (y, y + h),
                    None => (y.max(cloth::LIST), y + h),
                };
                fill_rect(pm, 0.0, y0, col, y1.min(hem) - y0, TEXT.a(0.035));
            }
        }

        self.strip.ensure(key_of(w.to_bits() as u64, now.day), ci as u32, STRIP as u32, |cv| {
            layouts::strip(&mut Pen::new(cv, text), ax, now);
            vec![]
        });
        self.strip.lay(pm, 0.0, 0.0, clip, 1.0);
        for n in now.day - 2..now.day {
            let y = b.row(n).0;
            if y < hem {
                self.ensure_row(text, st, n, ax, now);
                self.rows[&n].row.lay(pm, 0.0, y, clip, 1.0);
            }
        }
        if hem > cloth::TODAY.0 {
            self.ensure_today(text, st, ax, now);
            self.today.lay(pm, 0.0, cloth::TODAY.0, clip, 1.0);
        }
        if hem > cloth::LIST {
            let mut n = cloth::day_at(b.scroll, now.day);
            loop {
                let gap = cloth::gap(n);
                let (y, h) = ((cloth::LIST + cloth::top(n, now.day) - b.scroll).round() - gap, gap + cloth::ROW);
                if y >= hem {
                    break;
                }
                // (A day comes up as it is out of the hem, or from under
                // today, whole: no half words.)
                let out = (hem - y).min(y + h - cloth::LIST) / h;
                let a = ((out - 0.75) / 0.25).clamp(0.0, 1.0);
                if a > 0.0 {
                    self.ensure_row(text, st, n, ax, now);
                    self.rows[&n].row.lay(pm, 0.0, y, list, a);
                }
                n += 1;
            }
            // Drawn along, the days go in under today: its shadow falls on them.
            if b.scroll != 0.0 {
                let k = (b.scroll.abs() / 40.0).min(1.0);
                for i in 0..6 {
                    let y = cloth::TODAY.1 + i as f32 * 2.0;
                    if y >= hem {
                        break;
                    }
                    let a = 0.4 * k * (1.0 - i as f32 / 6.0);
                    // (On the lit row it is gone where the column begins.)
                    let lit = y + 2.0 > y0 && y < y1;
                    fill_rect(pm, 0.0, y, if lit { col - 48.0 } else { col }, 2.0, Rgba(0, 0, 0, a));
                    for i in 0..if lit { 12 } else { 0 } {
                        fill_rect(pm, col - 48.0 + i as f32 * 4.0, y, 4.0, 2.0, Rgba(0, 0, 0, a * (1.0 - (i as f32 + 0.5) / 12.0)));
                    }
                }
            }
        }

        // The corners go over whatever is next to the lit row, today's foot
        // and its shadow too; of a row all but gone in under today, hardly any.
        if y1 > y0 {
            for (i, at) in [(0, y0 - ROUND), (1, foot)] {
                self.corners[i].ensure(1, ROUND as u32, ROUND as u32, |cv| {
                    corner(cv, i == 1);
                    vec![]
                });
                if i == 0 || y1 == foot {
                    self.corners[i].lay(pm, col - ROUND, at, clip, ((y1 - y0) / ROUND).min(1.0));
                }
            }
        }

        // What was left undone hangs into today by a thread, until it is
        // ticked: then it falls.
        if self.hangs {
            let mut ys: Vec<f32> = self.loose.iter().filter(|l| !l.done).map(|l| b.row(l.day).0 + 10.0).collect();
            ys.dedup();
            self.hang.ensure(key_of(5, ys.iter().map(|y| *y as i32).collect::<Vec<_>>()), layouts::THREAD_W as u32, layouts::THREAD_H as u32, |cv| {
                layouts::thread(cv, &ys);
                vec![]
            });
        }
        let k = self.fell.map(|f| t.saturating_duration_since(f).as_secs_f32() / FALL_S);
        if k.is_some_and(|k| k >= 1.0) {
            self.fell = None;
        }
        if self.hangs || self.fell.is_some() {
            let k = k.unwrap_or(0.0);
            self.hang.lay(pm, ax.x0 - 22.0, STRIP + 90.0 * k * k, clip, 1.0 - k);
        }
    }

    /// Where the little month is at the column's foot, if the screen has room
    /// for it under a list.
    fn month_top(b: &Blind) -> Option<f32> {
        Some(b.stop(CAL) - layouts::MONTH_H).filter(|y| *y >= 240.0)
    }

    /// The column's words: the chosen day, one going as the next comes, and at
    /// its foot the little month.
    #[allow(clippy::too_many_arguments)]
    fn lay_column(&mut self, pm: &mut Canvas, text: &mut Text, st: &State, ax: &Axis, now: &Now, hem: f32, w: f32, t: Instant) {
        let b = &st.blind;
        let (col, cw) = (ax.col(), w - ax.col());
        let s = Sheet { st, now, ax, loose: &self.loose };
        // As full as there is room for at the notch it is going to. (On its
        // way up it stays as it was.)
        let room = match b.stage {
            CAL => Self::month_top(b).unwrap_or(b.stop(CAL) - 8.0),
            k => b.stop(k.max(DAY)) - 4.0,
        };
        let key = key_of(self.data, (b.sel, room as i32));
        if self.fit.0 != key && (b.stage > 0 || self.page.is_none()) {
            self.fit = (key, column::tight(&mut Pen::dry(text), &s, &s.day(b.sel), cw, room));
        }
        let want = if b.stage > 0 || self.page.is_none() { (b.sel, self.fit.1) } else { self.page.unwrap_or_default() };
        if self.page != Some(want) {
            if let Some(was) = self.page {
                let k = self.turn(t).1;
                self.pages.swap(0, 1);
                self.turned = Some((t, k, was.0 != want.0));
            }
            self.page = Some(want);
        }
        let room = if want.1 >= 3 { room } else { f32::MAX };
        // (Another day's words come in only after a moment: they are drawn in
        // the frame after the one that sets off, not in the same.)
        let sets_off = self.turned.is_some_and(|f| f.2 && f.0 == t);
        self.page_live = !sets_off;
        if !sets_off {
            self.pages[0].ensure(key_of(self.data, (want, room as i64)), cw as u32, b.stop(CAL).max(1.0) as u32, |cv| column::draw(&mut Pen::new(cv, text), &s, &s.day(want.0), cw, want.1, room).1);
        }
        let clip = [col as i32, 0, w as i32, hem as i32];
        let (old, new, by) = self.turn(t);
        if old > 0.0 {
            self.pages[1].lay(pm, col, (-6.0 * by).round(), clip, old);
        }
        if new > 0.0 && !sets_off {
            // (Whatever a day holds, never over the little month.)
            let clip = if want.1 >= 3 { [clip[0], clip[1], clip[2], clip[3].min(room as i32 + 4)] } else { clip };
            self.pages[0].lay(pm, col, (8.0 * by).round(), clip, new);
        }
        if self.turned.is_some_and(|f| t.saturating_duration_since(f.0).as_secs_f32() >= MARK_S) {
            self.turned = None;
        }

        self.month_y = None;
        let Some(y) = Self::month_top(b) else { return };
        let a = (((hem - y) / layouts::MONTH_H - 0.75) / 0.25).clamp(0.0, 1.0);
        if a <= 0.0 {
            return;
        }
        self.month_y = (a >= 1.0).then_some(y);
        if self.month_of != Some(b.sel) {
            // (The weeks round today, unless the chosen day is not in them.)
            let near = sky::monday(now.day) - 7;
            let has = |from: i32| (from..from + 35).contains(&b.sel);
            if b.sel == now.day || self.month_of.is_none() && has(near) {
                self.month_from = near;
            } else if !has(self.month_from) {
                self.month_from = sky::monday(b.sel) - 14;
            }
            self.month_of = Some(b.sel);
        }
        let (from, sel) = (self.month_from, b.sel);
        self.month.ensure(key_of(self.days, from), cw as u32, layouts::MONTH_H as u32, |cv| layouts::month(&mut Pen::new(cv, text), &s, from));
        self.month.lay(pm, col, y, clip, a);
        if let Some((bx, by)) = layouts::block_at(from, sel, cw) {
            self.block.ensure(key_of(7, sel), layouts::BLOCK.0 as u32, layouts::BLOCK.1 as u32, |cv| {
                layouts::block(&mut Pen::new(cv, text), sel);
                vec![]
            });
            self.block.lay(pm, col + bx, y + by, clip, a);
        }
    }

    /// Of the page before and the one on top: how plain each is, and how much
    /// of the way is left.
    fn turn(&self, t: Instant) -> (f32, f32, f32) {
        let Some((since, was, other)) = self.turned else { return (0.0, 1.0, 0.0) };
        let k = t.saturating_duration_since(since).as_secs_f32() / MARK_S;
        if k >= 1.0 {
            return (0.0, 1.0, 0.0);
        }
        let e = out_cubic(k);
        // (Another day: the one is gone before the other is there. The same
        // one, tighter: the one into the other.)
        if other { (was * (1.0 - e * 2.6).max(0.0), ((e - 0.3) / 0.7).max(0.0), 1.0 - e) } else { (was * (1.0 - e), e, 0.0) }
    }

    /// The name and time of the plan under the pointer.
    fn lay_plate(&mut self, pm: &mut Canvas, text: &mut Text, st: &State, ax: &Axis, now: &Now, t: Instant) {
        let b = &st.blind;
        let found = self.at.filter(|_| self.threading.is_none() && b.drag.is_none() && !b.moving()).and_then(|(x, y)| self.plan_at(b, x, y));
        let Some((n, k, my)) = found else {
            self.pointed = None;
            return;
        };
        if self.pointed.is_none_or(|p| p.0 != (n, k)) {
            // (From one to the next it does not fade in again.)
            let since = self.pointed.map_or(t, |p| p.1);
            self.pointed = Some(((n, k), since));
        }
        let Some(p) = self.plan(now.day, n, k) else { return };
        let mut pen = Pen::dry(text);
        let time = layouts::when(p, n);
        let words = (pen.cut(&p.name(), 16.0, ax.col() * 0.6), time);
        let pw = layouts::plate_w(&mut pen, &words).ceil();
        let x = paint::span(p, ax).0.min(ax.col() - 8.0 - pw).max(8.0).round();
        self.plate.ensure(key_of(self.days, (n, k)), pw as u32, layouts::PLATE_H as u32, |cv| {
            layouts::plate(&mut Pen::new(cv, text), &words, pw);
            vec![]
        });
        let a = self.pointed.map_or(1.0, |p| (t.saturating_duration_since(p.1).as_secs_f32() / PLATE_S).min(1.0));
        self.plate.lay(pm, x, my - layouts::PLATE_H - 4.0, [0, 0, ax.col() as i32, pm.height() as i32], a);
    }

    /// At rest: the days it can be pulled down to, drawn ahead, a couple a
    /// frame.
    fn warm(&mut self, text: &mut Text, st: &State, ax: &Axis, now: &Now) {
        self.cold = false;
        let b = &st.blind;
        if b.stage == 0 || b.moving() {
            return;
        }
        let deep = b.stop(if b.stage == RULER { DAY } else { CAL });
        let mut left = 2;
        let mut n = now.day - 2;
        while n <= now.day || cloth::LIST + cloth::top(n, now.day) < deep {
            if n == now.day {
                self.ensure_today(text, st, ax, now);
            } else if self.ensure_row(text, st, n, ax, now) {
                left -= 1;
            }
            if left == 0 {
                self.cold = true;
                return;
            }
            n += 1;
        }
        // Far-off days that were gone by are let go of.
        if self.rows.len() > 90 {
            let mid = cloth::day_at(b.scroll, now.day);
            self.rows.retain(|n, _| (n - mid).abs() < 45 || (n - now.day).abs() < 45);
        }
    }
}

/// The lit cloth round the inner corner over the chosen day's row, or under it.
fn corner(cv: &mut Canvas, under: bool) {
    let n = ROUND as i32;
    for y in 0..n {
        for x in 0..n {
            let out = (0..64).filter(|k| {
                let (u, v) = (x as f32 + (k % 8) as f32 / 8.0 + 0.0625, y as f32 + (k / 8) as f32 / 8.0 + 0.0625);
                u.hypot(if under { ROUND - v } else { v }) > ROUND
            });
            let a = out.count() as f32 / 64.0;
            if a > 0.0 {
                fill_rect(cv, x as f32, y as f32, 1.0, 1.0, LIT.a(a));
            }
        }
    }
}

/// The curtain gone in: a last ripple along the bar's foot, out from where the
/// ring went (`k`, 0-1 of its way). The bar draws it.
pub fn tuck(pm: &mut Canvas, y: f32, k: f32) {
    let w = pm.width() as f32;
    let (mid, reach) = ((w / 2.0).round(), 40.0 + out_cubic(k) * w * 0.32);
    let fade = 1.0 - k;
    let mut by: [Vec<(f32, f32)>; 3] = Default::default();
    let mut x = 1.0;
    while x < w {
        let d = ((x + 1.5 - mid).abs() - reach).abs();
        for (i, v) in by.iter_mut().enumerate() {
            if d >= i as f32 * 28.0 && d < (i + 1) as f32 * 28.0 {
                v.push((x, y));
            }
        }
        x += PIT;
    }
    for (i, v) in by.iter().enumerate() {
        dots(pm, v, DOT, LAVENDER.a([0.9, 0.5, 0.2][i] * fade), 0.0, 0);
    }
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
            // Keys while it is down (the arrows, Esc); none while it rolls up.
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
        let t = cx.now;
        cx.st.blind.step(t);
        if !cx.st.blind.on(&self.monitor) {
            return;
        }
        let day = Now::awake(cx.st).day;
        cx.st.blind.dawn(day);
        let w = pm.width() as f32;
        let (wi, hi) = (w as i32, pm.height() as i32);
        let now = self.look(cx, w);
        let ax = Axis::ruler(w);
        let b = &cx.st.blind;
        let hem = b.hem.round().min(hi as f32);
        let (stage, sway) = (b.stage, b.sway());
        self.width = w;
        (self.shown_hem, self.shown_stage) = (hem, stage);
        let (by, bh) = layouts::DAY_BAND;

        // The timer's thread and what runs, on today's hours.
        let on_show = hem > by;
        let look = if on_show { thread::look(cx.st, w, t) } else { None };
        let b = &mut cx.st.blind;
        b.face_thread = on_show;
        let whole = hem >= by + bh;
        b.face_live = whole && look.is_none() && self.spark.is_some_and(|(a, z)| z - a >= 2);
        b.face_snow = whole && self.day.as_ref().is_some_and(|d| d.falls() == Some(Falls::Snow));
        let veil = look.as_ref().map_or(0.0, |l| l.veil);
        let left = look.as_ref().map_or(0.0, |l| l.now_x());
        self.strand.draw(look, w, bh, left);
        self.grip = thread::handle(cx.st, w).filter(|_| on_show).map(|x| (x, by, (by + bh).min(hem)));

        let (st, text) = (&*cx.st, &mut *cx.text);
        let b = &st.blind;
        if hem >= 1.0 {
            self.lay_cloth(pm, text, st, &ax, &now, hem, w, t);
            if whole {
                let snowing = if b.face_snow { b.snowing() } else { 0.0 };
                if snowing > 0.02 {
                    let mut flakes = std::mem::take(&mut self.scratch);
                    flakes.clear();
                    snow(&mut flakes, &ax, now.day, by, (bh / PIT) as i32, b.t);
                    dots(pm, &flakes, DOT, TEXT.a(0.9 * snowing), 0.0, 0);
                    self.scratch = flakes;
                }
                if let (Some((n0, n1)), Some((k, lit))) = (self.spark, thread::spark(b)) {
                    spark(pm, n0, n1, &[by + 1.0, by + bh - PIT + 1.0], lit * (1.0 - veil), k);
                }
            }
            if on_show {
                self.strand.lay(pm, by, hem as i32, 1.0);
            }
            self.lay_column(pm, text, st, &ax, &now, hem, w, t);
            self.lay_plate(pm, text, st, &ax, &now, t);
        }

        // The hem (the notch it is at lit, or while dragged the one it would
        // go to), the cord and its ring.
        if (hem - self.hover_at).abs() > 0.5 {
            self.hover = None;
        }
        let lit = if b.drag.is_some() { b.bound(t) } else { stage };
        let old: Vec<&str> = st.calendar.cals.iter().filter(|c| c.stale(now.t)).map(|c| c.label.split('@').next().unwrap_or("")).collect();
        let stale = (!old.is_empty()).then(|| format!("Not up to date: {}", old.join(", ")));
        self.hem_pic(text, w, &HemLook { lit, hover: self.hover, stale });
        self.hem.lay(pm, 0.0, hem, [0, 0, wi, hi], 1.0);
        if let Some(k) = b.ripple() {
            // The click into a notch runs out from the handle along the hem.
            let ct = k * RIPPLE_S;
            let rip = (-ct * 4.0).exp();
            let v = &mut self.scratch;
            v.clear();
            let cxm = (w / 2.0).round();
            let mut x = 1.0;
            while x < w {
                let d = (x + 1.5 - cxm).abs() - ct * 5000.0;
                if rip * (-(d * d) / 9000.0).exp() > 0.08 {
                    v.push((x, hem + HEM - PIT + 1.0));
                }
                x += PIT;
            }
            // Fading as it ends, so its last frame leaves nothing behind.
            dots(pm, v, DOT, LAVENDER.a(0.95 * (1.0 - k)), 0.0, 0);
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
        self.rings[hot as usize].lay(pm, rx - 20.0, ry - 20.0, [0, 0, wi, hi], 1.0);

        self.warm(text, st, &ax, &now);
        if b.flurry() && !b.busy(t) {
            cx.out.push(Out::Wake(66));
        }
    }

    fn input(&self) -> Option<Vec<(i32, i32, i32, i32)>> {
        if self.shown_stage == 0 {
            // Rolling up: clicks go through to what is under it.
            return Some(vec![]);
        }
        let (h, w) = (self.shown_hem.max(0.0) as i32, self.width as i32);
        let (_, ring) = self.cord(self.shown_hem, 0.0, self.width);
        Some(vec![(0, 0, w.max(1), h + HEM as i32 + 4), (ring.0 as i32 - 24, h + HEM as i32, 48, 60)])
    }

    fn clickable(&self, x: f32, y: f32) -> bool {
        if self.threading.is_some() || self.on_handle(x, y) {
            return true;
        }
        if y >= self.shown_hem {
            return false;
        }
        if x >= self.col() && self.shown_stage > RULER {
            let on = |c: &Cached, y: f32| c.hits.iter().any(|h| h.contains(x - self.col(), y));
            return self.month_y.filter(|my| y >= *my).map_or_else(|| self.page_live && on(&self.pages[0], y), |my| on(&self.month, y - my));
        }
        y >= STRIP || self.shown_stage == RULER
    }

    fn pulls(&self, x: f32, y: f32) -> bool {
        // (In hand it stays that, wherever the pointer goes.)
        self.threading.is_some() || self.grip.is_some_and(|g| (x - g.0).abs() <= thread::GRIP && y >= g.1 && y < g.2)
    }

    fn animating(&self, now: Instant) -> bool {
        let runs = |t: Instant, s: f32| now.saturating_duration_since(t).as_secs_f32() < s + 0.03;
        self.cold || self.turned.is_some() || self.fell.is_some() || self.pointed.is_some_and(|p| runs(p.1, PLATE_S))
    }

    fn pointer(&mut self, cx: &mut Cx, ev: &Pointer) {
        let now = cx.now;
        match *ev {
            Pointer::Enter(x, y) | Pointer::Motion(x, y) => {
                if self.dragging {
                    cx.st.blind.pull(y, now);
                }
                if let Some(click) = self.threading.clone() {
                    match thread::pull(cx.st, x, y) {
                        Way::Open => {}
                        Way::Thread(changed) => {
                            // (Not a click any more, however it ends.)
                            self.threading = Some(None);
                            if changed {
                                cx.out.push(Out::Changed);
                            }
                        }
                        // Not along the thread: it was what lies there.
                        Way::Blind => {
                            self.threading = None;
                            self.press = click.map(|act| Press { act, at: (x, y) });
                        }
                    }
                }
                if self.press.as_ref().is_some_and(|p| (p.at.0 - x).hypot(p.at.1 - y) > SLIP) {
                    self.press = None;
                }
                self.hot = self.on_handle(x, y);
                self.hover = if self.dragging { None } else { self.name_at(x, y) };
                self.hover_at = self.shown_hem;
                self.at = (!self.dragging && self.threading.is_none()).then_some((x, y));
            }
            Pointer::Leave => {
                self.hot = false;
                self.hover = None;
                self.at = None;
                self.press = None;
                // (A pointer that is held does not leave: it was taken away.)
                if self.threading.take().is_some() {
                    cx.st.blind.thread.drop();
                    cx.out.push(Out::Changed);
                }
                if std::mem::take(&mut self.dragging) {
                    cx.st.blind.let_be();
                    cx.out.push(Out::Changed);
                }
            }
            // (The other buttons do nothing.)
            Pointer::Press { button, .. } | Pointer::Release { button, .. } if button != BTN_LEFT => {}
            Pointer::Press { x, y, .. } => {
                self.hover = None;
                self.press = None;
                if self.on_handle(x, y) {
                    self.dragging = true;
                    self.at = None;
                    cx.st.blind.grab(y, now);
                } else if self.pulls(x, y) && thread::grab(cx.st, x, y, self.width) {
                    self.threading = Some(self.act_at(&cx.st.blind, x, y));
                } else if let Some(act) = self.act_at(&cx.st.blind, x, y) {
                    self.press = Some(Press { act, at: (x, y) });
                }
            }
            Pointer::Release { x, y, .. } => {
                if let Some(click) = self.threading.take() {
                    if thread::release(cx.st, now) {
                        cx.out.push(Out::Changed);
                    } else if let Some(a) = click {
                        self.act(cx, a);
                    }
                } else if std::mem::take(&mut self.dragging) {
                    // On a notch's name: straight there.
                    let tug = self.name_at(x, y).map_or(Tug::Next, Tug::To);
                    cx.st.blind.release(tug, now);
                } else if let Some(p) = self.press.take() {
                    // (Under a press nothing moves on: it is still that.)
                    if self.act_at(&cx.st.blind, x, y).as_ref() == Some(&p.act) {
                        self.act(cx, p.act);
                        cx.out.push(Out::Changed);
                    }
                }
                self.at = Some((x, y));
            }
            // Anywhere on it, the notches; at the floor, the days along.
            Pointer::Scroll { dir, .. } => {
                for _ in 0..dir.abs() {
                    cx.st.blind.scroll(dir.signum(), now);
                }
            }
            Pointer::Pan { dy, lift, .. } => cx.st.blind.pan(-dy, lift, now),
        }
    }

    fn key(&mut self, cx: &mut Cx, k: &Key) {
        let now = cx.now;
        // (Already on its way out.)
        if cx.st.blind.stage == 0 {
            return;
        }
        // Esc is out, from anywhere, whatever is in hand.
        if k.code == keys::ESC {
            self.dragging = false;
            self.press = None;
            if self.threading.take().is_some() {
                cx.out.push(Out::Changed);
            }
            return cx.st.blind.set_stage(0, now);
        }
        let next = sky::coming(cx.st, &Now::awake(cx.st));
        let b = &mut cx.st.blind;
        match k.code {
            keys::LEFT => b.by(-7, now),
            keys::RIGHT => b.by(7, now),
            keys::UP => b.up(now),
            keys::DOWN => b.down(now),
            keys::ENTER | keys::KPENTER | keys::SPACE => b.enter(now),
            keys::HOME => {
                b.home(now);
                self.month_of = None;
            }
            keys::PAGEUP => b.turn(-1, now),
            keys::PAGEDOWN => b.turn(1, now),
            _ => match k.ch.map(|c| c.to_ascii_lowercase()) {
                Some('h') => b.by(-7, now),
                Some('l') => b.by(7, now),
                Some('k') => b.up(now),
                Some('j') => b.down(now),
                Some('t') => {
                    b.home(now);
                    self.month_of = None;
                }
                Some('d') => b.set_stage(DAY, now),
                Some('w') => b.set_stage(WEEK, now),
                Some('m') => b.set_stage(CAL, now),
                Some('n') => {
                    if let Some(n) = next {
                        b.pick(n, now)
                    }
                }
                Some('[') => b.turn(-1, now),
                Some(']') => b.turn(1, now),
                _ => {}
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::text::Text;
    use std::time::Duration;

    const W: u32 = 1920;
    const H: u32 = 1080;

    struct Rig {
        st: State,
        text: Text,
        out: Vec<Out>,
        view: BlindView,
        pm: Canvas,
        t: Instant,
    }

    impl Rig {
        fn new(stage: usize) -> Rig {
            let mut st = State::demo();
            crate::calendar::demo(&mut st);
            st.fixed_now = Some(sky::midnight(sky::civil(2026, 11, 30)) + 800 * 60);
            crate::weather::demo(&mut st);
            let t = Instant::now();
            let now = Now::awake(&st);
            st.blind.floor = floor_for(H as f32);
            st.blind.begin("DEMO", now.day, None, t);
            st.blind.set_stage(stage, t);
            let mut r = Rig { st, text: Text::default(), out: vec![], view: BlindView::new("DEMO"), pm: Canvas::new(W, cover(H as f32)).unwrap(), t };
            r.rest();
            r
        }
        fn with<R>(&mut self, f: impl FnOnce(&mut BlindView, &mut Cx, &mut Canvas) -> R) -> R {
            let mut cx = Cx { st: &mut self.st, text: &mut self.text, out: &mut self.out, now: self.t, screen_w: W as f32, screen_h: H as f32 };
            f(&mut self.view, &mut cx, &mut self.pm)
        }
        fn frame(&mut self) {
            self.t += Duration::from_millis(16);
            self.pm.clear();
            self.with(|v, cx, pm| v.draw(cx, pm));
        }
        fn rest(&mut self) {
            for _ in 0..300 {
                self.frame();
                if !self.st.blind.busy(self.t) && !self.view.animating(self.t) {
                    return;
                }
            }
            panic!("it never rests");
        }
        fn hear(&mut self, p: Pointer) {
            self.with(|v, cx, _| v.pointer(cx, &p));
        }
        fn click(&mut self, x: f32, y: f32) {
            self.hear(Pointer::Motion(x, y));
            self.hear(Pointer::Press { x, y, button: BTN_LEFT });
            self.hear(Pointer::Release { x, y, button: BTN_LEFT });
        }
        fn key(&mut self, code: u32, ch: Option<char>) {
            self.with(|v, cx, _| v.key(cx, &Key { code, ch, ..Default::default() }));
        }
        /// The rows of pixels from y0 to y1.
        fn seen(&self, y0: usize, y1: usize) -> Vec<u8> {
            let line = W as usize * 4;
            self.pm.pixmap().unwrap().data()[y0 * line..y1 * line].to_vec()
        }
    }

    #[test]
    fn nothing_on_the_cloth_moves_as_it_comes_down() {
        let mut r = Rig::new(DAY);
        r.st.blind.set_stage(CAL, r.t);
        let mut was: Option<(usize, Vec<u8>)> = None;
        let mut frames = 0;
        while r.st.blind.hem_moving() {
            r.frame();
            // (All above the day that is just coming up, but for the
            // column's foot, where the little month does.)
            let foot = r.view.shown_hem as usize - cloth::ROW as usize - 8;
            let now = r.seen(STRIP as usize, foot);
            if let Some((h, old)) = &was {
                let same = old.chunks(4).zip(now.chunks(4)).enumerate().all(|(i, (a, b))| a == b || i % W as usize > 1408 && i / W as usize + 44 > 700);
                assert!(same, "something on it moved between {h} and {foot}");
            }
            was = Some((foot, now));
            frames += 1;
        }
        assert!(frames > 10);
    }

    #[test]
    fn the_lit_row_goes_over_into_the_column_round() {
        let mut r = Rig::new(CAL);
        let (today, col) = (r.st.blind.today, r.view.col() as usize);
        // (Then those again and the days drawn along; and the one that is next
        // under today by that.)
        for k in 0..14 {
            let n = if k == 13 { cloth::day_at(r.st.blind.scroll, today) } else { today - 2 + k % 10 };
            r.st.blind.pick(n, r.t);
            r.rest();
            if (10..13).contains(&k) {
                (0..3).for_each(|_| r.hear(Pointer::Scroll { x: 700.0, y: 600.0, dir: -1 }));
                r.rest();
            }
            assert_eq!(r.st.blind.scroll > 40.0, k >= 10, "{k}");
            let (y, h) = r.st.blind.row(n);
            let px = |x: usize, y: f32| r.seen(y as usize, y as usize + 1)[x * 4..][..3].to_vec();
            let lit = px(col + 2, y);
            // (Right in the corner over it and under it; and not further in.)
            for (at, to) in [(y - 1.0, -1.0), (y + h, 1.0)] {
                assert_eq!(px(col - 1, at), lit, "day {}, at {at}", n - today);
                assert_ne!(px(col - 1, at + to * ROUND), lit, "day {}, at {at}", n - today);
            }
        }
    }

    #[test]
    fn esc_closes_from_anywhere() {
        for way in 0..5 {
            let mut r = Rig::new(CAL);
            match way {
                1 => r.key(keys::ENTER, None),
                2 => r.key(keys::PAGEDOWN, None),
                3 => {
                    let y = r.view.shown_hem + 4.0;
                    r.hear(Pointer::Press { x: 900.0, y, button: BTN_LEFT });
                    r.hear(Pointer::Motion(900.0, y - 80.0));
                }
                4 => {
                    let (x, y, _) = r.view.grip.unwrap();
                    r.hear(Pointer::Press { x, y: y + 20.0, button: BTN_LEFT });
                    r.hear(Pointer::Motion(x + 90.0, y + 20.0));
                }
                _ => {}
            }
            r.frame();
            r.key(keys::ESC, None);
            assert_eq!(r.st.blind.stage, 0, "way {way}");
            r.rest();
            assert!(r.st.blind.gone(), "way {way}");
            assert!(r.st.timer.current.is_none(), "way {way}");
        }
    }

    #[test]
    fn a_key_that_goes_to_a_view_does_the_same_twice() {
        let mut r = Rig::new(RULER);
        for (c, k) in [('w', WEEK), ('w', WEEK), ('m', CAL), ('m', CAL), ('d', DAY), ('d', DAY)] {
            r.key(0, Some(c));
            assert_eq!(r.st.blind.stage, k);
        }
    }

    #[test]
    fn clicks_land_on_what_is_under_them() {
        let mut r = Rig::new(CAL);
        let today = r.st.blind.today;
        // Every day on show, by its row: chosen, and chosen again no less.
        for n in [today - 2, today - 1, today, today + 1, today + 6, today + 9, today + 9] {
            let (y, h) = r.st.blind.row(n);
            r.click(700.0, y + h / 2.0);
            assert_eq!(r.st.blind.sel, n);
            r.rest();
        }
        // In the column only what is on it counts: words are no buttons.
        let (n, col) = (r.st.blind.sel, r.view.col());
        r.click(col + 60.0, 34.0);
        assert_eq!(r.st.blind.sel, n);
        // The little month: a day of it, and further on.
        let y = r.view.month_y.unwrap();
        let day = |r: &Rig, k: usize| r.view.month.hits.iter().filter(|h| matches!(h.act, Act::Day(_))).nth(k).cloned().unwrap();
        let h = day(&r, 20);
        r.click(col + h.x + 9.0, y + h.y + 9.0);
        assert_eq!(Act::Day(r.st.blind.sel), h.act);
        r.rest();
        let was = r.view.month_from;
        let next = r.view.month.hits.iter().find(|h| h.act == Act::Month(1)).cloned().unwrap();
        r.click(col + next.x + 9.0, y + next.y + 9.0);
        r.rest();
        assert_eq!(r.view.month_from, was + 28);
        r.key(0, Some('t'));
        r.rest();
        assert!((r.view.month_from..r.view.month_from + 35).contains(&today));
        let n = r.st.blind.sel;
        // A press that wanders off is no click, and nor is another button.
        let y = r.st.blind.row(today + 4).0 + 10.0;
        r.hear(Pointer::Press { x: 700.0, y, button: BTN_LEFT });
        r.hear(Pointer::Motion(760.0, y));
        r.hear(Pointer::Release { x: 700.0, y, button: BTN_LEFT });
        r.hear(Pointer::Press { x: 700.0, y, button: 0x111 });
        r.hear(Pointer::Release { x: 700.0, y, button: 0x111 });
        assert_eq!(r.st.blind.sel, n);
        // The names on the hem.
        let names = names_at(W as f32);
        for (k, stage) in [(0, DAY), (2, CAL), (1, WEEK)] {
            r.click(names[k] + 5.0, r.view.shown_hem + 10.0);
            assert_eq!(r.st.blind.stage, stage);
            r.rest();
        }
        // (Week is in the middle of the screen, under the cord.)
        assert_eq!(names[1] + NAME_W / 2.0, W as f32 / 2.0);
        // The hours: down to today.
        r.st.blind.set_stage(RULER, r.t);
        r.rest();
        r.click(1300.0, 20.0);
        assert_eq!(r.st.blind.stage, DAY);
    }

    #[test]
    fn at_rest_it_asks_for_nothing_and_draws_the_same() {
        for stage in [RULER, DAY, WEEK, CAL] {
            let mut r = Rig::new(stage);
            r.frame();
            let a = r.seen(0, cover(H as f32) as usize);
            r.st.calendar.fetched += 60;
            r.frame();
            assert!(!r.st.blind.busy(r.t) && !r.view.animating(r.t), "{stage}");
            assert!(a == r.seen(0, cover(H as f32) as usize), "{stage}");
        }
    }

    /// Something left over from yesterday, ticked in today's list: the thread
    /// falls, and it is gone when the curtain comes down the next time.
    #[test]
    fn what_is_ticked_lets_go() {
        let mut r = Rig::new(CAL);
        let n = r.st.blind.today - 1;
        let e = crate::calendar::Event { title: "Submit the form".into(), start: sky::dawn(n) + 7200, end: sky::dawn(n) + 9000, ..Default::default() };
        r.st.calendar.events.push(e);
        r.st.calendar.events.sort_by_key(|e| e.start);
        r.rest();
        assert!(r.view.hangs);
        let tick = |r: &Rig| r.view.pages[0].hits.iter().find(|h| matches!(h.act, Act::Tick(_))).cloned();
        let h = tick(&r).unwrap();
        r.click(r.view.col() + h.x + 30.0, h.y + 9.0);
        r.frame();
        assert!(!r.view.hangs && r.view.fell.is_some());
        r.rest();
        assert!(r.view.fell.is_none());
        // (Until then a slip can be undone.)
        r.click(r.view.col() + h.x + 30.0, h.y + 9.0);
        r.rest();
        assert!(r.view.hangs);
        r.click(r.view.col() + h.x + 30.0, h.y + 9.0);
        r.st.ticks.settle();
        r.rest();
        assert!(!r.view.hangs && tick(&r).is_none());
    }

    /// To another day and straight back: its buttons are there again.
    #[test]
    fn there_and_back_the_buttons_work() {
        let mut r = Rig::new(CAL);
        let today = r.st.blind.today;
        r.st.calendar.events.push(crate::calendar::Event { title: "Submit the form".into(), start: sky::dawn(today - 1) + 7200, end: sky::dawn(today - 1) + 9000, ..Default::default() });
        r.st.calendar.events.sort_by_key(|e| e.start);
        r.rest();
        let h = r.view.pages[0].hits.iter().find(|h| matches!(h.act, Act::Tick(_))).cloned().unwrap();
        for waits in [0, 1, 2, 30] {
            r.key(keys::DOWN, None);
            (0..waits).for_each(|_| r.frame());
            r.key(keys::UP, None);
            r.rest();
            assert_eq!(r.st.blind.sel, today);
            let (x, y) = (r.view.col() + h.x + 30.0, h.y + 9.0);
            assert!(r.view.clickable(x, y) && r.view.act_at(&r.st.blind, x, y) == Some(h.act.clone()), "{waits}");
        }
        // The little month's name brings its weeks back too.
        let next = r.view.month.hits.iter().find(|h| h.act == Act::Month(1)).cloned().unwrap();
        let (col, y, was) = (r.view.col(), r.view.month_y.unwrap(), r.view.month_from);
        r.click(col + next.x + 9.0, y + next.y + 9.0);
        r.rest();
        assert_ne!(r.view.month_from, was);
        r.key(0, Some('t'));
        r.rest();
        assert_eq!(r.view.month_from, was);
    }

    /// Whatever a day holds, its list stays over the little month, and none of
    /// it is left out without a word.
    #[test]
    fn a_full_day_fits() {
        for (many, whole) in [(0, 0), (3, 0), (9, 0), (16, 0), (40, 0), (1, 30), (40, 30)] {
            let mut r = Rig::new(CAL);
            let n = r.st.blind.today + 1;
            r.st.calendar.events.retain(|e| sky::awake(e.start).0 != n);
            r.st.calendar.events.extend((0..many).map(|k| crate::calendar::Event { title: format!("Plan number {k} of a very full day"), start: sky::dawn(n) + k * 1800, end: sky::dawn(n) + k * 1800 + 1500, location: "Room 4".into(), ..Default::default() }));
            r.st.calendar.events.extend((0..whole).map(|k| crate::calendar::Event { title: format!("All day {k}"), start: sky::midnight(n), end: sky::midnight(n + 1), all_day: true, ..Default::default() }));
            r.st.calendar.events.sort_by_key(|e| e.start);
            r.st.blind.pick(n, r.t);
            r.rest();
            let col = r.view.col() as usize;
            let y = r.view.month_y.unwrap() as usize;
            // Nothing written from the list's foot to the month's top.
            let line = r.seen(y - 3, y);
            let words = line.chunks(4).enumerate().filter(|(i, p)| i % W as usize > col && *p != [LIT.0, LIT.1, LIT.2, 255]).count();
            assert_eq!(words, 0, "{many}");
        }
    }
}
