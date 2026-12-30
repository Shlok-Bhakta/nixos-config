// The curtain on screen: the ruler the bar draws (Ruler) and the curtain's own
// surface (BlindView). Every picture (the hours' names, today, each other day,
// the panel) is drawn once into a layer and kept until what it shows changes;
// a frame while it moves only lays those layers where the cloth has them
// (cloth.rs, Blind::row), down to where it lies in pleats on the hem: there
// each day to come is a line, and becomes its row as it comes off. Nothing on
// the cloth is ever swapped for something else, and nothing is drawn afresh
// for the minute or a fetch until the curtain is at rest.
use super::cloth;
use super::layouts::{self, Act, Hit};
use super::paint::{d2, d2w, g4, hash, Axis, D2H, DOT, PIT};
use super::sky::{self, Day, Falls, Now, Plan};
use super::thread::{self, Way};
use super::{out_cubic, Blind, Tug, CAL, DAY, HEM, RIPPLE_S, RULER, STRIP, WEEK};
use crate::gfx::Canvas;
use crate::state::State;
use crate::theme::*;
use crate::ui::draw::{dots, fill_rect, halo, with_bloom, Rgba};
use crate::view::{keys, Cx, Key, Out, Pointer, Spec, View, BTN_LEFT};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::time::Instant;
use tiny_skia::{PixmapPaint, Transform};

/// The curtain's cloth, under everything on it.
const CLOTH: Rgba = Rgba(17, 17, 28, 1.0);
/// The bloom on the curtain's pictures (the bar's dimmer neon).
const NEON: f32 = 0.8;
/// The panel turning to another day: the one fades into the other.
const TURN_S: f32 = 0.11;
/// The plate with a plan's name coming in under the pointer.
const PLATE_S: f32 = 0.09;
/// The panel's top on the cloth, and its room to the pleats and to the edge.
const PANEL_Y: f32 = STRIP + 8.0;
const PANEL_AIR: f32 = 12.0;
const PANEL_EDGE: f32 = 8.0;
/// The little month, in the margin right of the days.
const INDEX_Y: f32 = cloth::TODAY.1 + 12.0;
/// How far a press may slip and still be a click.
const SLIP: f32 = 8.0;

/// The notches' names on the hem, and the notch each goes to.
const NAMES: [(&str, usize); 4] = [("BAR", RULER), ("DAY", DAY), ("WEEK", WEEK), ("MONTH", CAL)];
/// The room between two names (a dot in its middle).
const NAME_GAP: f32 = 28.0;

/// Where the names sit on a hem `w` wide (their left edges and widths),
/// centred under the cord.
fn names_at(w: f32) -> [(f32, f32); 4] {
    let total = NAMES.iter().map(|n| d2w(n.0)).sum::<f32>() + NAME_GAP * 3.0;
    let mut x = ((w - total) / 2.0).round();
    let mut out = [(0.0, 0.0); 4];
    for (o, n) in out.iter_mut().zip(NAMES) {
        let nw = d2w(n.0);
        *o = (x, nw);
        x += nw + NAME_GAP;
    }
    out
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
    (now.day, now.first, w.to_bits()).hash(&mut h);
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
        let now = Now::of(st);
        let ax = Axis::ruler(w, &now);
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

/// What the hem shows besides its weave: the notch lit, the name under the
/// pointer, and beside them the calendars' colours and the keys.
#[derive(Clone, Copy, PartialEq, Hash)]
struct HemLook {
    lit: usize,
    hover: Option<usize>,
    panel: bool,
    cals: u64,
}

/// One day: its row, and it as a line on the hem.
#[derive(Default)]
struct RowPic {
    row: Cached,
    pleat: Cached,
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
    tags: Cached,
    /// How plain what is next was, last.
    told: f32,
    today: Cached,
    /// Today, as its picture shows it, and the spark's columns on its band.
    day: Option<Day>,
    spark: Option<(i32, i32)>,
    rows: HashMap<i32, RowPic>,
    /// The light on the chosen day, its date on it, and the one under the pointer.
    mark: Cached,
    chip: Cached,
    glow: Cached,
    index: Cached,
    hem: Cached,
    rings: [Cached; 2],
    /// The panel: its cloth, and the day in it and the one before that.
    slab: Cached,
    pages: [Cached; 2],
    /// What the page on top shows, and since when.
    page: Option<(i32, u32)>,
    turned: Option<Instant>,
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
    shown_foot: f32,
    shown_stage: usize,
    width: f32,
    /// The panel's left edge, if it is there at all.
    panel_x: Option<f32>,
    index_on: bool,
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
            tags: Cached::default(),
            told: 0.0,
            today: Cached::default(),
            day: None,
            spark: None,
            rows: HashMap::new(),
            mark: Cached::default(),
            chip: Cached::default(),
            glow: Cached::default(),
            index: Cached::default(),
            hem: Cached::default(),
            rings: Default::default(),
            slab: Cached::default(),
            pages: Default::default(),
            page: None,
            turned: None,
            strand: Strand::default(),
            threading: None,
            grip: None,
            press: None,
            plans: (0, 0, 0),
            now: None,
            days: 0,
            data: 0,
            shown_hem: 0.0,
            shown_foot: 0.0,
            shown_stage: RULER,
            width: 0.0,
            panel_x: None,
            index_on: false,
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
    fn look(&mut self, st: &State, w: f32) -> Now {
        let now = Now::of(st);
        if let Some(was) = self.now.filter(|n| st.blind.moving() && n.day == now.day && n.first == now.first && self.width == w) {
            return was;
        }
        let c = &st.calendar;
        if (self.plans.0, self.plans.1) != (c.fetched, c.events.len()) || self.now.is_none() {
            self.plans = (c.fetched, c.events.len(), plans_key(st));
        }
        self.days = days_key(st, &now, w, self.plans.2);
        self.data = data_key(st, &now, self.days);
        self.now = Some(now);
        now
    }

    fn ensure_today(&mut self, st: &State, ax: &Axis, now: &Now, w: f32) {
        let mut seen = None;
        if self.today.ensure(self.data, w as u32, (cloth::TODAY.1 - cloth::TODAY.0) as u32, |cv| {
            let d = Day::get(st, now.day, None);
            let hits = layouts::day(cv, st, &d, ax, now);
            seen = Some(d);
            hits
        }) {
            self.spark = seen.as_ref().and_then(|d| spark_cols(d, ax, now));
            self.day = seen;
        }
    }

    /// Day n's row, drawn if it is not yet. True if it had to be.
    fn ensure_row(&mut self, st: &State, n: i32, ax: &Axis, now: &Now, w: f32) -> bool {
        let gap = if cloth::pinned(n, now.day).is_some() { 0.0 } else { cloth::gap(n) };
        let h = cloth::height(n, now.day);
        let key = key_of(self.days, n);
        let r = self.rows.entry(n).or_default();
        let day = &mut r.day;
        r.row.ensure(key, w as u32, (gap + h) as u32, |cv| {
            let mut d = Day::get(st, n, None);
            let often = st.calendar.routine();
            for p in &mut d.timed {
                p.routine = often.contains(&p.title);
            }
            layouts::row(cv, &d, h, gap, ax, now);
            *day = Some(d);
            vec![]
        })
    }

    fn ensure_pleat(&mut self, st: &State, n: i32, ax: &Axis, now: &Now, w: f32) {
        let key = key_of(self.days, n);
        self.rows.entry(n).or_default().pleat.ensure(key, w as u32, PIT as u32, |cv| {
            layouts::pleat(cv, &Day::get(st, n, None), ax, now);
            vec![]
        });
    }

    /// The hem: its weave, a tab with the notches' names (the one it is at,
    /// or nearest while dragged, lit; the one under the pointer bright and
    /// underlined), the calendars at its left, the keys at its right, the
    /// shadow it casts. Drawn again only when its look changes.
    fn hem_pic(&mut self, st: &State, w: f32, look: HemLook) {
        self.hem.ensure(key_of(w.to_bits() as u64, look), w as u32, (HEM + 44.0) as u32, |cv| {
            // The shadow under the hem, fading over 44 px (in 2 px steps:
            // the GPU's list has no gradients).
            for k in 0..22 {
                fill_rect(cv, 0.0, HEM + k as f32 * 2.0, w, 2.0, Rgba(0, 0, 0, 0.55 * (1.0 - k as f32 / 22.0)));
            }
            let base = Rgba(26, 26, 40, 1.0);
            fill_rect(cv, 0.0, 0.0, w, HEM, base);
            super::paint::fab(cv, 0.0, 0.0, w, 4.0 * PIT, OVERLAY0.a(0.3));
            super::paint::fab(cv, 0.0, 4.0 * PIT, w, PIT, OVERLAY1.a(0.7));
            super::paint::fab(cv, 0.0, 5.0 * PIT, w, PIT, SUBTEXT1.a(0.5));
            let names = names_at(w);
            let (x0, x1) = (names[0].0 - 16.0, names[3].0 + names[3].1 + 16.0);
            crate::ui::rrect(cv, x0, 0.0, x1 - x0, HEM + 3.0, 5.0, Rgba(38, 38, 58, 1.0));
            // A row up from the middle: room for the underline under it.
            let ty = ((HEM - D2H) / 2.0).round() - 1.0;
            let lit = look.lit;
            for (k, (&(x, nw), (name, n))) in names.iter().zip(NAMES).enumerate() {
                let hover = look.hover == Some(n);
                let c = if n == lit { TEXT } else if hover { TEXT } else if n < lit { SUBTEXT0 } else { OVERLAY1 };
                d2(cv, x, ty, name, c, if n == lit { 2.0 } else { 0.0 });
                if hover {
                    let pts: Vec<(f32, f32)> = (0..((nw + 1.0) / 3.0) as i32).map(|i| (x + i as f32 * 3.0, ty + D2H + 1.0)).collect();
                    dots(cv, &pts, 2.0, c, 0.0, 0);
                }
                if k < 3 {
                    d2(cv, (x + nw + NAME_GAP / 2.0 - 1.0).round(), ty, "·", OVERLAY0, 0.0);
                }
            }
            if lit >= WEEK {
                // On slots of their own (the weave would eat them).
                let room = x0 - 20.0 - 14.0;
                if st.calendar.shown() {
                    let lw = layouts::legend_w(st, room - 16.0);
                    crate::ui::rrect(cv, 6.0, 0.0, lw + 16.0, HEM, 5.0, base);
                    layouts::legend(cv, st, 14.0, ty, room - 16.0);
                }
                let s = if look.panel { "↑↓ DAY  ←→ WEEK  ENTER SHUT  ESC CLOSE" } else { "↑↓ DAY  ←→ WEEK  ENTER OPEN  ESC CLOSE" };
                let sw = d2w(s);
                if sw + 24.0 < w - x1 - 20.0 {
                    let hx = w - sw - 14.0;
                    crate::ui::rrect(cv, hx - 8.0, 0.0, sw + 16.0, HEM, 5.0, base);
                    d2(cv, hx, ty, s, OVERLAY1, 0.0);
                }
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
        let pad = NAME_GAP / 2.0;
        names_at(self.width).iter().zip(NAMES).find(|((nx, nw), _)| x >= nx - pad && x < nx + nw + pad).map(|(_, n)| n.1)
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

    /// The hem, with the pleats on it, or the ring.
    fn on_handle(&self, x: f32, y: f32) -> bool {
        let hem = self.shown_hem;
        let (_, ring) = self.cord(hem, 0.0, self.width);
        (y >= self.shown_foot.min(hem - 6.0) && y <= hem + HEM + 6.0) || (x - ring.0).hypot(y - ring.1) < 22.0
    }

    /// Whether (x, y) is on the panel.
    fn on_panel(&self, x: f32, y: f32) -> bool {
        self.panel_x.is_some_and(|px| x >= px && x < px + layouts::PANEL_W && y >= PANEL_Y && y < self.shown_foot - PANEL_AIR)
    }

    fn on_index(&self, x: f32, y: f32) -> bool {
        self.index_on && x >= self.index_x() - 4.0 && y >= INDEX_Y && y < (INDEX_Y + layouts::INDEX.1).min(self.shown_foot)
    }

    fn index_x(&self) -> f32 {
        self.width - layouts::INDEX.0 - 8.0
    }

    /// The day whose row is under y, and where its band is there.
    fn day_at(&self, b: &Blind, y: f32) -> Option<(i32, f32)> {
        if y < STRIP || y >= self.shown_foot {
            return None;
        }
        let n = if y < cloth::TODAY.0 {
            b.today - 2 + ((y - STRIP) / cloth::THIN) as i32
        } else if y < cloth::TODAY.1 {
            return Some((b.today, layouts::DAY_BAND.0));
        } else {
            cloth::day_at(y - cloth::TODAY.1 + b.scroll, b.today)
        };
        // (Drawn back over the days before today: those over it are there
        // twice, and both are that day.)
        let top = if y < cloth::TODAY.0 { b.row(n) } else { (cloth::TODAY.1 + cloth::top(n, b.today) - b.scroll, cloth::height(n, b.today)) };
        Some((n, cloth::band(top)))
    }

    /// The plan under (x, y): its day, which of the day's, and its band's top.
    fn plan_at(&self, b: &Blind, x: f32, y: f32) -> Option<(i32, usize, f32)> {
        let now = self.now?;
        let (n, by) = self.day_at(b, y)?;
        let ax = Axis::ruler(self.width, &now);
        let (d, rows) = if n == b.today { (self.day.as_ref()?, layouts::TODAY_ROWS) } else { (self.rows.get(&n)?.day.as_ref()?, layouts::ROWS) };
        layouts::plan_at(d, &ax, rows, x, y - by).map(|k| (n, k, by))
    }

    fn plan(&self, today: i32, n: i32, k: usize) -> Option<&Plan> {
        let d = if n == today { self.day.as_ref()? } else { self.rows.get(&n)?.day.as_ref()? };
        d.timed.get(k)
    }

    /// What a click at (x, y) on the cloth does.
    fn act_at(&self, b: &Blind, x: f32, y: f32) -> Option<Act> {
        if y >= self.shown_foot || y < 0.0 {
            return None;
        }
        let find = |c: &Cached, x: f32, y: f32| c.hits.iter().find(|h| h.contains(x, y)).map(|h| h.act.clone());
        if self.on_panel(x, y) {
            return find(&self.pages[0], x - self.panel_x.unwrap_or(0.0), y - PANEL_Y);
        }
        if self.on_index(x, y) {
            return find(&self.index, x - self.index_x(), y - INDEX_Y);
        }
        if y < STRIP {
            return (b.stage == RULER).then_some(Act::Down);
        }
        if let Some(a) = (y >= cloth::TODAY.0 && y < cloth::TODAY.1).then(|| find(&self.today, x, y - cloth::TODAY.0)).flatten() {
            return Some(a);
        }
        self.day_at(b, y).map(|(n, _)| Act::Day(n))
    }

    fn act(&mut self, cx: &mut Cx, a: Act) {
        let now = cx.now;
        let b = &mut cx.st.blind;
        match a {
            Act::Down => b.set_stage(DAY, now),
            Act::Day(n) => b.open_day(n, now),
            Act::Pick(n) => b.pick(n, now),
            Act::Month(d) => b.turn(d, now),
            Act::Today => b.home(now),
            Act::Shut => b.shut(),
            Act::Timer => {
                b.set_stage(0, now);
                cx.out.push(crate::sand::open());
            }
            Act::Join(url) => {
                b.set_stage(0, now);
                cx.out.push(Out::Web(url));
            }
        }
    }

    /// The cloth down to `foot`, and the days to come in pleats from there to
    /// the hem.
    #[allow(clippy::too_many_arguments)]
    fn lay_cloth(&mut self, pm: &mut Canvas, st: &State, ax: &Axis, now: &Now, hem: f32, foot: f32, w: f32) {
        let b = &st.blind;
        let wi = w as i32;
        fill_rect(pm, 0.0, 0.0, w, hem, CLOTH);
        let clip = [0, 0, wi, foot as i32];
        let list = [0, cloth::TODAY.1 as i32, wi, foot as i32];
        let end = cloth::TODAY.1.min(foot);

        // The days on show, top to bottom: the two before today, then those
        // under it as far as they are drawn along.
        let mut shown: Vec<(i32, f32, [i32; 4])> = vec![];
        let mut n = now.day - 2;
        // (The first day not all there: what is not is on the hem.)
        let mut rest: Option<(i32, f32)> = None;
        while n < now.day {
            let (y, h) = b.row(n);
            if y < foot {
                shown.push((n, y, clip));
            }
            if y + h > foot && rest.is_none() {
                rest = Some((n, ((foot - y) / h).clamp(0.0, 1.0)));
            }
            n += 1;
        }
        if rest.is_none() && foot < cloth::TODAY.1 {
            rest = Some((now.day, (foot - cloth::TODAY.0) / (cloth::TODAY.1 - cloth::TODAY.0)));
        }
        if rest.is_none() {
            n = cloth::day_at(b.scroll, now.day);
            loop {
                let (gap, h) = (cloth::gap(n), cloth::height(n, now.day));
                let y = (cloth::TODAY.1 + cloth::top(n, now.day) - b.scroll).round() - gap;
                if y < foot {
                    shown.push((n, y, list));
                }
                if y + gap + h > foot {
                    rest = Some((n, ((foot - y) / (gap + h)).clamp(0.0, 1.0)));
                    break;
                }
                n += 1;
            }
        }

        // What is chosen, and what is under the pointer, are lit from behind.
        // (Cut to its height, which changes on the way to a taller row.)
        let light = b.mark().map(|(y, h, lit)| {
            let c = if y < cloth::TODAY.1 - cloth::THIN { clip } else { list };
            (y.round(), lit, [0, c[1], wi, c[3].min((y + h).round() as i32)])
        });
        if let Some((y, lit, c)) = light {
            self.mark.ensure(key_of(w.to_bits() as u64, now.first), w as u32, cloth::WIDE as u32, |cv| {
                layouts::mark(cv, ax);
                vec![]
            });
            self.mark.lay(pm, 0.0, y, c, lit);
        }
        if let Some((n, by)) = self.at.filter(|&(x, y)| !self.on_panel(x, y) && !self.on_index(x, y)).and_then(|(_, y)| self.day_at(b, y)) {
            if n != now.day && n != b.sel {
                let h = b.row(n).1;
                let by = by + cloth::THIN - h;
                self.glow.ensure(key_of(w.to_bits() as u64, (now.first, h as u32)), w as u32, h as u32, |cv| {
                    layouts::glow(cv, ax);
                    vec![]
                });
                self.glow.lay(pm, 0.0, by, if by < cloth::TODAY.0 { clip } else { list }, 1.0);
            }
        }

        // The hours, and what is next under them until the curtain is pulled
        // past that.
        let base = key_of(w.to_bits() as u64, now.first);
        self.strip.ensure(base, w as u32, STRIP as u32, |cv| {
            layouts::strip(cv, ax);
            vec![]
        });
        self.strip.lay(pm, 0.0, 0.0, clip, 1.0);
        let a = (1.0 - (hem - STRIP) / 90.0).clamp(0.0, 1.0);
        // (On its way out it does not come up once more.)
        let a = if b.stage == 0 { a.min(self.told) } else { a };
        self.told = a;
        if a > 0.01 {
            self.tags.ensure(self.data, w as u32, STRIP as u32, |cv| {
                layouts::tags(cv, st, &Day::get(st, now.day, None), ax, now);
                vec![]
            });
            self.tags.lay(pm, 0.0, 0.0, clip, a);
        }
        for &(n, y, c) in &shown {
            self.ensure_row(st, n, ax, now, w);
            self.rows[&n].row.lay(pm, 0.0, y, c, 1.0);
        }
        if foot > cloth::TODAY.0 {
            self.ensure_today(st, ax, now, w);
            self.today.lay(pm, 0.0, cloth::TODAY.0, [0, cloth::TODAY.0 as i32, wi, end as i32], 1.0);
        }
        if let Some((y, lit, c)) = light {
            let sel = b.sel;
            // (Going out: what it was on is not it any more.)
            if sel != now.day {
                self.chip.ensure(key_of(1, sel), 140, cloth::THIN as u32, |cv| {
                    layouts::chip(cv, sel);
                    vec![]
                });
                self.chip.lay(pm, 0.0, y, c, lit);
            }
        }
        // Drawn along, the days go in under today: its shadow falls on them.
        if b.scroll != 0.0 && foot > cloth::TODAY.1 {
            let k = (b.scroll.abs() / 40.0).min(1.0);
            for i in 0..6 {
                let y = cloth::TODAY.1 + i as f32 * 2.0;
                if y < foot {
                    fill_rect(pm, 0.0, y, w, 2.0, Rgba(0, 0, 0, 0.5 * k * (1.0 - i as f32 / 6.0)));
                }
            }
        }

        // The pleats: a line for each day still to come. As the hem comes
        // down the first of them opens into its row and the rest move up.
        let (Some((n0, part)), true) = (rest, hem > foot) else { return };
        let depth = (hem - foot).max(1.0);
        // (Where the cloth goes over into them.)
        for i in 0..5 {
            let y = foot - 2.0 * (i + 1) as f32;
            fill_rect(pm, 0.0, y, w, 2.0, Rgba(0, 0, 0, 0.32 * (1.0 - i as f32 / 5.0) * (depth / cloth::PLEATS).min(1.0)));
        }
        fill_rect(pm, 0.0, foot, w, depth, Rgba(10, 10, 18, 1.0));
        let clip = [0, foot as i32, wi, hem as i32];
        let mut i = 0;
        loop {
            let y = foot + PIT * (i as f32 - part) + 0.0;
            if y >= hem || i > 40 {
                break;
            }
            let n = n0 + i;
            self.ensure_pleat(st, n, ax, now, w);
            let k = 1.0 - 0.75 * ((y - foot) / depth.max(cloth::PLEATS)).clamp(0.0, 1.0);
            self.rows[&n].pleat.lay(pm, 0.0, y, clip, k);
            i += 1;
        }
    }

    /// The panel with the chosen day, as far in as it is.
    fn lay_panel(&mut self, pm: &mut Canvas, st: &State, now: &Now, foot: f32, w: f32, t: Instant) {
        let b = &st.blind;
        self.panel_x = None;
        if b.side <= 0.0 {
            self.page = None;
            return;
        }
        let s = b.side.clamp(0.0, 1.0);
        let s = s * s * (3.0 - 2.0 * s);
        let x = (w - layouts::PANEL_W - PANEL_EDGE + (1.0 - s) * (layouts::PANEL_W + PANEL_EDGE + 12.0)).round();
        let h = ((foot - PANEL_AIR - PANEL_Y) / PIT).floor() * PIT;
        if h < 40.0 {
            return;
        }
        self.panel_x = Some(x);
        let pw = layouts::PANEL_W;
        // As tall as there is room for at the notch it is going to.
        let full = |k: usize| (((b.foot(k) - PANEL_AIR - PANEL_Y) / PIT).floor() * PIT).max(80.0);
        // (While it goes away it stays as it was.)
        let want = if b.panel { (b.sel, full(b.stage.max(WEEK)) as u32) } else { self.page.unwrap_or((b.sel, full(WEEK) as u32)) };
        if self.page != Some(want) {
            if self.page.is_some() {
                self.pages.swap(0, 1);
                self.turned = Some(t);
            }
            self.page = Some(want);
        }
        self.pages[0].ensure(key_of(self.data, want), pw as u32, want.1, |cv| layouts::panel(cv, st, &Day::get(st, want.0, None), now));
        let tall = full(CAL).max(h);
        self.slab.ensure(key_of(7, tall as u32), pw as u32, tall as u32, |cv| {
            layouts::slab(cv);
            vec![]
        });
        // Its cloth, cut to height: all but the foot, and the foot.
        const FOOT: f32 = 16.0;
        // (A shadow on the days beside it.)
        for i in 0..8 {
            fill_rect(pm, x - 2.0 * (i + 1) as f32, PANEL_Y + 6.0, 2.0, h - 12.0, Rgba(0, 0, 0, 0.4 * (1.0 - i as f32 / 8.0)));
        }
        let (x0, x1, y1) = (x as i32, (x + pw).min(w) as i32, (PANEL_Y + h - FOOT) as i32);
        self.slab.lay(pm, x, PANEL_Y, [x0, 0, x1, y1], 1.0);
        self.slab.lay(pm, x, PANEL_Y + h - tall, [x0, y1, x1, (PANEL_Y + h) as i32], 1.0);
        let clip = [x0, PANEL_Y as i32, x1, (PANEL_Y + h - 4.0) as i32];
        let k = self.turned.map_or(1.0, |t0| (t.saturating_duration_since(t0).as_secs_f32() / TURN_S).min(1.0));
        if k < 1.0 {
            self.pages[1].lay(pm, x, PANEL_Y, clip, 1.0 - k);
        } else {
            self.turned = None;
        }
        self.pages[0].lay(pm, x, PANEL_Y, clip, k);
    }

    /// The little month in the right margin.
    fn lay_index(&mut self, pm: &mut Canvas, st: &State, now: &Now, hem: f32, foot: f32) {
        let b = &st.blind;
        let a = ((hem - b.stop(WEEK)) / 90.0).clamp(0.0, 1.0);
        self.index_on = a > 0.5 && self.panel_x.is_none();
        if a <= 0.0 || b.side >= 1.0 || foot <= INDEX_Y {
            return;
        }
        let first = cloth::day_at(b.scroll + 4.0, now.day);
        let last = cloth::day_at(b.scroll + (foot - cloth::TODAY.1 - 4.0).max(0.0), now.day);
        // The month of the chosen day while that is on show.
        let of = if (first..=last).contains(&b.sel) { b.sel } else if b.scroll == 0.0 { now.day } else { (first + last) / 2 };
        let mo = sky::month_of(of);
        if !b.moving() || self.index.cv.is_none() {
            self.index.ensure(key_of(self.data, (mo, first, last, b.sel)), layouts::INDEX.0 as u32, layouts::INDEX.1 as u32, |cv| layouts::index(cv, st, mo, (first, last), b.sel, now));
        }
        self.index.lay(pm, self.index_x(), INDEX_Y, [0, 0, pm.width() as i32, foot as i32], a);
    }

    /// The name and time of the plan under the pointer.
    fn lay_plate(&mut self, pm: &mut Canvas, st: &State, now: &Now, w: f32, t: Instant) {
        let b = &st.blind;
        let found = self.at.filter(|&(x, y)| self.threading.is_none() && b.drag.is_none() && !b.moving() && !self.on_panel(x, y) && !self.on_index(x, y)).and_then(|(x, y)| self.plan_at(b, x, y));
        let Some((n, k, by)) = found else {
            self.pointed = None;
            return;
        };
        if self.pointed.is_none_or(|p| p.0 != (n, k)) {
            // (From one to the next it does not fade in again.)
            let since = self.pointed.map_or(t, |p| p.1);
            self.pointed = Some(((n, k), since));
        }
        let Some(p) = self.plan(now.day, n, k) else { return };
        let (words, c) = (layouts::plate_words(p), p.color);
        let pw = layouts::plate_w(&words);
        let ax = Axis::ruler(w, now);
        let x = super::paint::span(p, &ax).map_or(ax.x0, |s| s.0);
        let right = self.panel_x.unwrap_or(w) - 8.0;
        let x = x.min(right - pw).max(8.0).round();
        let y = if n == now.day { by + layouts::DAY_BAND.1 + 6.0 } else { by - 34.0 };
        self.plate.ensure(key_of(self.days, (n, k)), pw as u32, 30, |cv| {
            layouts::plate(cv, &words, c);
            vec![]
        });
        let a = self.pointed.map_or(1.0, |p| (t.saturating_duration_since(p.1).as_secs_f32() / PLATE_S).min(1.0));
        self.plate.lay(pm, x, y, [0, 0, w as i32, pm.height() as i32], a);
    }

    /// At rest: the days it can be pulled down to, drawn ahead, a couple a
    /// frame.
    fn warm(&mut self, st: &State, ax: &Axis, now: &Now, w: f32) {
        self.cold = false;
        let b = &st.blind;
        if b.stage == 0 || b.moving() {
            return;
        }
        let deep = b.stop(if b.stage == RULER { DAY } else { CAL });
        let mut left = 2;
        let mut n = now.day - 2;
        while n <= now.day || cloth::TODAY.1 + cloth::top(n, now.day) < deep {
            if n == now.day {
                self.ensure_today(st, ax, now, w);
            } else if self.ensure_row(st, n, ax, now, w) {
                left -= 1;
            }
            self.ensure_pleat(st, n, ax, now, w);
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
        let day = Now::of(cx.st).day;
        cx.st.blind.dawn(day);
        let w = pm.width() as f32;
        let (wi, hi) = (w as i32, pm.height() as i32);
        let now = self.look(cx.st, w);
        let ax = Axis::ruler(w, &now);
        let b = &cx.st.blind;
        let hem = b.hem.round().min(hi as f32);
        let foot = (hem - b.pleats()).round();
        let (stage, sway) = (b.stage, b.sway());
        self.width = w;
        (self.shown_hem, self.shown_foot, self.shown_stage) = (hem, foot, stage);
        let (by, bh) = layouts::DAY_BAND;

        // The timer's thread and what runs, on today's hours.
        let on_show = foot > by;
        let look = if on_show { thread::look(cx.st, w, t) } else { None };
        let b = &mut cx.st.blind;
        b.face_thread = on_show;
        let whole = foot >= by + bh;
        b.face_live = whole && look.is_none() && self.spark.is_some_and(|(a, z)| z - a >= 2);
        b.face_snow = whole && self.day.as_ref().is_some_and(|d| d.falls() == Some(Falls::Snow));
        let veil = look.as_ref().map_or(0.0, |l| l.veil);
        let left = look.as_ref().map_or(0.0, |l| l.now_x());
        self.strand.draw(look, w, bh, left);
        self.grip = thread::handle(cx.st, w).filter(|_| on_show).map(|x| (x, by, (by + bh).min(foot)));

        let st = &*cx.st;
        let b = &st.blind;
        if hem >= 1.0 {
            self.lay_cloth(pm, st, &ax, &now, hem, foot, w);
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
                self.strand.lay(pm, by, foot as i32, 1.0);
            }
            self.lay_panel(pm, st, &now, foot, w, t);
            self.lay_index(pm, st, &now, hem, foot);
            self.lay_plate(pm, st, &now, w, t);
        } else {
            self.panel_x = None;
        }

        // The hem (the notch it is at lit, or while dragged the one it would
        // go to), the cord and its ring.
        if (hem - self.hover_at).abs() > 0.5 {
            self.hover = None;
        }
        let lit = if b.drag.is_some() { b.bound(t) } else { stage };
        let look = HemLook { lit, hover: self.hover, panel: b.panel, cals: if lit >= WEEK { self.days } else { 0 } };
        self.hem_pic(st, w, look);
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

        self.warm(st, &ax, &now, w);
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
        if self.on_panel(x, y) {
            return self.pages[0].hits.iter().any(|h| h.contains(x - self.panel_x.unwrap_or(0.0), y - PANEL_Y));
        }
        if self.on_index(x, y) {
            return self.index.hits.iter().any(|h| h.contains(x - self.index_x(), y - INDEX_Y));
        }
        y < self.shown_foot && (y >= STRIP || self.shown_stage == RULER)
    }

    fn pulls(&self, x: f32, y: f32) -> bool {
        // (In hand it stays that, wherever the pointer goes.)
        self.threading.is_some() || !self.on_panel(x, y) && self.grip.is_some_and(|g| (x - g.0).abs() <= thread::GRIP && y >= g.1 && y < g.2)
    }

    fn animating(&self, now: Instant) -> bool {
        let runs = |t: Instant, s: f32| now.saturating_duration_since(t).as_secs_f32() < s + 0.03;
        self.cold || self.turned.is_some() || self.pointed.is_some_and(|p| runs(p.1, PLATE_S))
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
        let next = sky::coming(cx.st, &Now::of(cx.st)).map(|c| c.0);
        let b = &mut cx.st.blind;
        match k.code {
            keys::LEFT => b.by(-7, now),
            keys::RIGHT => b.by(7, now),
            keys::UP => b.up(now),
            keys::DOWN => b.down(now),
            keys::ENTER | keys::KPENTER | keys::SPACE => b.enter(now),
            keys::HOME => b.home(now),
            keys::PAGEUP => b.turn(-1, now),
            keys::PAGEDOWN => b.turn(1, now),
            _ => match k.ch.map(|c| c.to_ascii_lowercase()) {
                Some('h') => b.by(-7, now),
                Some('l') => b.by(7, now),
                Some('k') => b.up(now),
                Some('j') => b.down(now),
                Some('t') => b.home(now),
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
            let now = Now::of(&st);
            st.blind.floor = floor_for(H as f32);
            st.blind.begin("DEMO", now.day, None, t);
            st.blind.first = Some(6);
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
            // (All above where it goes over into the pleats, but for the
            // panel's side, where the little month comes up.)
            let foot = r.view.shown_foot as usize - 12;
            let now = r.seen(STRIP as usize, foot);
            if let Some((h, old)) = &was {
                let same = old.chunks(4).zip(now.chunks(4)).enumerate().all(|(i, (a, b))| a == b || i % W as usize > 1750);
                assert!(same, "something on it moved between {h} and {foot}");
            }
            was = Some((foot, now));
            frames += 1;
        }
        assert!(frames > 10);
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
        // Every day on show, by its row.
        for n in [today - 2, today - 1, today, today + 1, today + 6, today + 9] {
            let (y, h) = r.st.blind.row(n);
            r.click(700.0, y + h / 2.0);
            assert_eq!((r.st.blind.sel, r.st.blind.panel), (n, true));
            r.rest();
        }
        // On the panel only what is on it counts; its cross shuts it.
        let px = r.view.panel_x.unwrap();
        let (n, y) = (r.st.blind.sel, r.st.blind.row(today + 3).0);
        r.click(px + 60.0, y + 20.0);
        assert_eq!((r.st.blind.sel, r.st.blind.panel), (n, true));
        r.click(px + layouts::PANEL_W - 26.0, PANEL_Y + 24.0);
        assert!(!r.st.blind.panel);
        r.rest();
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
        for (k, stage) in [(1, DAY), (3, CAL), (2, WEEK), (0, RULER)] {
            r.click(names[k].0 + 5.0, r.view.shown_hem + 10.0);
            assert_eq!(r.st.blind.stage, stage);
            r.rest();
        }
        // The hours: down to today.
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
}
