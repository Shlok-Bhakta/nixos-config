// The clock's curtain. Click the bar's clock and the bar becomes today, 5 AM
// to 5 AM: plans as lit stretches, the clock at now. Under the bar hangs one
// sheet of cloth that is pulled down as far as one likes: the hours; the two
// days before today, and today, large; the days after it, one after another
// for as long as the calendar goes on (cloth.rs says where each lies). At its
// right, on the same cloth, is a column with the chosen day in full
// (column.rs): it and that day's row are one lit shape, today's to begin with.
// More of it shows as it comes down and nothing on it ever moves for that:
// today stays where it is. The days after today can be drawn along under
// today (`scroll`); choosing another day slides the light there.
//
// The bar draws the ruler itself (bar.rs, from this state); the curtain is a
// surface of its own (view.rs) that exists only while it is down. Both read
// and step the one state here, so they move together: everything that moves
// goes by the one clock kept here (`t`), which stands still at rest and does
// not leap after a frame that took long.
//
// Battery: nothing runs at rest. Frames come only while something moves and,
// for a moment after it, while the spark runs to the next plan or a ripple
// along the hem. Otherwise the bar's minute tick moves "now". The bar is
// drawn only while it changes (the ruler coming or going, the spark), not for
// every frame the hem moves.
pub mod sky;
pub mod cloth;
mod column;
mod layouts;
pub mod loose;
mod names;
mod paint;
pub mod thread;
pub mod view;

/// The curtain's weave (3 px dots on the 4 px grid), for the bar's cloth.
pub use paint::fab as weave;

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Below the bar: the hours' names, and the chosen day's.
pub const STRIP: f32 = 44.0;
/// The hem's height: tall enough for the notches' names (Day Week Month), so
/// they can be read and clicked even at the floor, where nothing shows below
/// the hem.
pub const HEM: f32 = 48.0;
/// How far the cord and its ring hang below the hem's foot.
const TAIL: f32 = 52.0;
/// Where the hem is when it is up: past the bar's foot, ring and all, so it
/// comes out from behind the bar and goes in there, whole.
const UP: f32 = -(HEM + TAIL);
pub const RULER: usize = 1;
pub const DAY: usize = 2;
pub const WEEK: usize = 3;
pub const CAL: usize = 4;
/// Wheel clicks closer than this are one turn of the wheel.
const BURST: Duration = Duration::from_millis(320);
/// How long one run of the spark takes, from now to the next plan.
const SPARK_S: f32 = 0.63;
/// Snow is slow, and rare: it gets a few seconds before it lies still.
const SNOW_S: f32 = 3.0;
const SNOW_FADE: f32 = 0.8;
/// The ripple along the hem when it clicks into a notch.
const RIPPLE_S: f32 = 0.3;
/// And along the bar's foot once the curtain has gone in there.
const TUCK_S: f32 = 0.32;
/// How long the bar takes to turn into the ruler, and back (a fixed time,
/// so the morph is a known, short run of frames).
const MORPH_IN: f32 = 0.22;
const MORPH_OUT: f32 = 0.18;
/// The light going from day to day.
const MARK_S: f32 = 0.22;
/// A press that moves no further than this is a click: a fast mouse slips.
const SLIP: f32 = 8.0;
/// Pulled this much of the way to the next notch and let go, it goes there.
const FAR_ENOUGH: f32 = 0.25;

/// Whether a key goes on doing what it does on the curtain while it is held:
/// only those that go from day to day.
pub fn repeats(k: &crate::view::Key) -> bool {
    use crate::view::keys::*;
    matches!(k.code, UP | DOWN | LEFT | RIGHT | PAGEUP | PAGEDOWN | H | J | K | L) || matches!(k.ch, Some('[' | ']'))
}

/// What a click (a press with no real move) on the hem does.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tug {
    /// The next notch down; from the floor, one back up.
    Next,
    /// All the way up (the bar's ruler: the roller it hangs from).
    Up,
    /// To this notch (its name on the hem).
    To(usize),
}

/// A move from one place to another in a time of its own: it starts with the
/// speed it had and comes to a stop just where it should, with no creeping
/// over the last few pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Glide {
    from: f32,
    to: f32,
    /// The slope it starts with, in ways per whole time.
    slope: f32,
    t0: f32,
    secs: f32,
}

impl Glide {
    /// A short way takes less time than a long one, but not in proportion.
    fn go(from: f32, v: f32, to: f32, t0: f32) -> Glide {
        let d = to - from;
        let mut secs = 0.15 + 0.0082 * d.abs().sqrt();
        let mut slope = if d.abs() < 0.01 { 0.0 } else { v * secs / d };
        if v.abs() < 60.0 {
            // From rest: off at once, then ever slower.
            slope = 2.2;
        } else if slope > 3.0 {
            // Faster than this it would shoot past: there sooner instead.
            secs = (3.0 * d / v).max(0.06);
            slope = 3.0;
        } else {
            slope = slope.max(-2.0);
        }
        Glide { from, to, slope, t0, secs }
    }

    /// Where it is and how fast at `t`, and whether it has arrived.
    fn at(&self, t: f32) -> (f32, f32, bool) {
        let s = ((t - self.t0) / self.secs).max(0.0);
        if s >= 1.0 {
            return (self.to, 0.0, true);
        }
        let d = self.to - self.from;
        let k = self.slope * (s * s * s - 2.0 * s * s + s) + 3.0 * s * s - 2.0 * s * s * s;
        let dk = self.slope * (3.0 * s * s - 4.0 * s + 1.0) + 6.0 * s - 6.0 * s * s;
        (self.from + d * k, d * dk / self.secs, false)
    }
}

#[derive(Clone, Debug)]
pub struct Drag {
    y0: f32,
    h0: f32,
    raw: f32,
    /// The notch it was taken from.
    from: usize,
    /// Where the hand was over the last moments: its speed. (A mouse says
    /// where it is a thousand times a second; two of those say nothing.)
    trail: VecDeque<(Instant, f32)>,
    moved: f32,
    /// The notch the hem last clicked into while dragged.
    notch: Option<usize>,
    /// Two fingers on a touchpad have it.
    fingers: bool,
}

#[derive(Default)]
pub struct Blind {
    /// The monitor it hangs on; None when it is up (and nothing of it exists).
    pub monitor: Option<String>,
    /// The notch it is going to: 0 (rolled up) to CAL.
    pub stage: usize,
    /// The notch it was at when it was last put away: a key opens it there.
    pub last: usize,
    /// The hem's top, from the bar's foot, and its speed.
    pub hem: f32,
    v: f32,
    glide: Option<Glide>,
    /// The bar turned into the ruler, 0-1, linear in time (ease it to draw).
    pub open: f32,
    /// The cord's swing (radians, before it is held back near its ends).
    swing: f32,
    swing_v: f32,
    /// The lowest stop: the screen's foot (the view knows the screen).
    pub floor: f32,
    /// Its own clock, in seconds: it goes only while something moves.
    pub t: f32,
    stepped: Option<Instant>,
    /// The hem reached its stop since the stage last changed.
    landed_here: bool,
    /// When the hem last clicked into a notch: the ripple runs from there.
    landed: Option<f32>,
    /// When it went in behind the bar: a last ripple along the bar's foot.
    tucked: Option<f32>,
    pub drag: Option<Drag>,
    /// When it last went to another notch (the spark runs once after it).
    touched: Option<f32>,
    /// The wheel's last click, and whether the rest of its turn is spent.
    wheel: Option<(Instant, bool)>,
    /// Today, as far as the cloth goes: it follows at midnight.
    pub today: i32,
    /// How far down all of today is told in the column (the view knows).
    pub told: f32,
    /// The chosen day, and the day of the month wished for while going from
    /// month to month.
    pub sel: i32,
    wish: Option<i32>,
    /// How far the days after today are drawn along under it, in px.
    pub scroll: f32,
    /// Two fingers on them: when they last moved.
    fingers: Option<Instant>,
    scroll_v: f32,
    drawn: Option<Glide>,
    /// The light on the chosen day: where it came from (its top, how tall it
    /// was) and when it left.
    light: Option<((f32, f32), f32)>,
    /// Whether anything live is on show, as the views last drew it: the
    /// spark or snow on the cloth, the spark on the bar's ruler. Without, the
    /// few live seconds after a move need no frames.
    pub face_live: bool,
    pub face_snow: bool,
    pub ruler_live: bool,
    /// The timer on today's hours, and whether it is on show.
    pub thread: thread::Thread,
    pub face_thread: bool,
}

/// A damped spring, stepped finely so a long frame stays stable.
fn spring(x: &mut f32, v: &mut f32, target: f32, dt: f32, k: f32, c: f32) {
    let n = (dt * 240.0).ceil().max(1.0) as usize;
    let h = dt / n as f32;
    for _ in 0..n {
        *v += ((target - *x) * k - *v * c) * h;
        *x += *v * h;
    }
}

pub fn out_cubic(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

impl Blind {
    /// Hangs it on `monitor`: the ruler, or the days with `pick` chosen.
    pub fn begin(&mut self, monitor: &str, today: i32, pick: Option<i32>, now: Instant) {
        let (floor, last, told) = (self.floor, self.last, self.told);
        *self = Blind { monitor: Some(monitor.to_string()), floor, last, told, today, sel: today, hem: UP, ..Default::default() };
        match pick {
            Some(n) => self.pick(n, now),
            None => self.set_stage(RULER, now),
        }
    }

    /// Taken down: nothing of it left but the screen's floor and the notch it
    /// was last at.
    pub fn reset(&mut self) {
        *self = Blind { floor: self.floor, last: self.last, told: self.told, ..Default::default() };
    }

    pub fn on(&self, monitor: &str) -> bool {
        self.monitor.as_deref() == Some(monitor)
    }

    /// Down over this screen's top right corner, for good.
    pub fn covers(&self, monitor: &str) -> bool {
        self.on(monitor) && self.stage == CAL
    }

    /// Where the hem rests at stop k: under a whole day. (A day: as many of
    /// those after it as it takes to have all of today in the column.)
    pub fn stop(&self, k: usize) -> f32 {
        let floor = self.floor.max(STRIP);
        let foot = |n: i32| if n == self.today { cloth::TODAY.1 } else { cloth::LIST + cloth::top(n, self.today) + cloth::ROW } + 4.0;
        match k {
            0 => UP,
            RULER => STRIP,
            DAY => (self.today..self.today + 6).map(foot).find(|y| *y >= self.told).unwrap_or(foot(self.today + 6)).min(floor),
            WEEK => foot(self.today + 6).min(floor),
            _ => floor,
        }
    }

    /// The notch nearest a hem at `y`.
    pub fn nearest(&self, y: f32) -> usize {
        (0..=CAL).min_by(|a, b| (y - self.stop(*a)).abs().total_cmp(&(y - self.stop(*b)).abs())).unwrap_or(0)
    }

    /// Something was done: motion steps from now (not from whenever it
    /// last moved).
    fn wake(&mut self) {
        if !self.moving() {
            self.stepped = None;
        }
    }

    pub fn set_stage(&mut self, s: usize, now: Instant) {
        let s = s.min(CAL);
        self.wake();
        if s != self.stage {
            if s == 0 && self.stage > RULER {
                self.last = self.stage;
            }
            self.stage = s;
            self.landed_here = false;
            self.tucked = None;
            if s > 0 {
                self.touched = Some(self.t);
            }
        }
        if s == 0 {
            // It closes: whatever is in hand is let go of as it was.
            self.thread.drop();
            self.drag = None;
        }
        self.settle();
        let _ = now;
    }

    /// What belongs only to the notches further down goes with them.
    fn settle(&mut self) {
        if self.stage < CAL && self.stage > 0 {
            self.draw_to(0.0);
            // (A day that is rolled up is not the one that is told.)
            let seen = cloth::LIST + cloth::top(self.sel, self.today) + cloth::ROW <= self.stop(self.stage);
            if self.sel > self.today && !seen || self.sel < self.today - 2 {
                self.choose(self.today);
            }
        }
    }

    /// Another day began while it was down.
    pub fn dawn(&mut self, today: i32) {
        if self.monitor.is_none() || self.today == today {
            return;
        }
        if self.sel == self.today {
            self.sel = today;
            self.light = None;
        }
        // (One gone from over today is not to be seen any more.)
        if self.sel < today - 2 && self.scroll == 0.0 && self.drawn.is_none() {
            self.sel = today;
            self.light = None;
        }
        // (The days further on stay where they are being looked at.)
        if self.scroll != 0.0 || self.drawn.is_some() {
            let by = cloth::top(today + 1, self.today) - cloth::gap(today + 1);
            self.drawn = None;
            self.scroll -= by;
        }
        self.today = today;
    }

    /// Steps the motion to `now`. The bar and the curtain both call it each
    /// frame; the second call in a frame does nothing.
    pub fn step(&mut self, now: Instant) {
        let dt = match self.stepped {
            Some(t) if now <= t => return,
            // (After a frame that took long it goes on from where it was
            // seen, all of it together, rather than leap.)
            Some(t) => now.duration_since(t).as_secs_f32().min(0.05),
            // The first frame after something was done shows it begun.
            None => 1.0 / 120.0,
        };
        self.stepped = Some(now);
        if dt <= 0.0 {
            return;
        }
        self.t += dt;
        let want = self.open_target();
        self.open = if want > self.open { (self.open + dt / MORPH_IN).min(want) } else { (self.open - dt / MORPH_OUT).max(want) };
        let was = self.v;
        match &self.drag {
            Some(d) => self.v = d.speed(now),
            None => {
                let to = self.stop(self.stage);
                if self.glide.is_none_or(|g| g.to != to) {
                    self.glide = (self.hem != to || self.v != 0.0).then(|| Glide::go(self.hem, self.v, to, self.t - dt));
                }
                if let Some(g) = self.glide {
                    let (x, v, there) = g.at(self.t);
                    // (Not a rounding error past it.)
                    (self.hem, self.v) = (if (x - to).abs() < 1e-3 { to } else { x }, v);
                    // (It clicks in as it gets there, not when the last
                    // hair's breadth is done.)
                    if !self.landed_here && (there || (x - to).abs() < 1.5) {
                        self.landed_here = true;
                        self.landed = (self.stage > 0).then_some(self.t);
                    }
                    if self.stage == 0 && self.hem < 0.0 && self.tucked.is_none() {
                        self.tucked = Some(self.t);
                    }
                    if there {
                        self.glide = None;
                    }
                }
            }
        }
        if let Some(g) = self.drawn {
            let (x, v, there) = g.at(self.t);
            (self.scroll, self.scroll_v) = (x, v);
            if there {
                (self.drawn, self.scroll_v) = (None, 0.0);
            }
        }
        // The cord swings against what the hem does, in the hand too.
        self.swing_v -= (self.v - was) * 0.006;
        spring(&mut self.swing, &mut self.swing_v, 0.0, dt, 150.0, 22.0);
        // Settled once the ring (35 px down the cord, laid on whole
        // pixels) would move less than half a pixel more: no frames for a
        // swing too small to see.
        if self.swing.abs() < 0.015 && self.swing_v.abs() < 0.1 {
            (self.swing, self.swing_v) = (0.0, 0.0);
        }
    }

    /// The cord's swing in radians: ever harder to push the further it is.
    pub fn sway(&self) -> f32 {
        0.75 * (self.swing / 0.75).tanh()
    }

    /// Where the bar's morph is going: the ruler while the curtain is down or
    /// still going up past its strip; the bar again once only the strip is
    /// left (so the bar and the cloth under it never show different days).
    fn open_target(&self) -> f32 {
        if self.stage > 0 || self.drag.is_some() || self.hem > STRIP + 0.5 { 1.0 } else { 0.0 }
    }

    /// The hem (or the cord) still moving, or held.
    pub fn hem_moving(&self) -> bool {
        self.drag.is_some() || self.glide.is_some() || self.hem != self.stop(self.stage) || self.swing != 0.0 || self.swing_v != 0.0
    }

    /// Still moving: any of it.
    pub fn moving(&self) -> bool {
        let rest = if self.stage > 0 { 1.0 } else { 0.0 };
        self.hem_moving() || self.open != rest || self.drawn.is_some() || self.light.is_some_and(|l| self.t - l.1 < MARK_S)
    }

    /// The spark's one run after it went to another notch, 0-1. The bar's
    /// and the cloth's go by it, so they are one.
    pub fn spark(&self) -> Option<f32> {
        self.touched.map(|t| (self.t - t) / SPARK_S).filter(|k| (0.0..1.0).contains(k))
    }

    /// The falling snow, 0-1: a few seconds, then it lies.
    pub fn snowing(&self) -> f32 {
        self.touched.map_or(0.0, |t| (1.0 - (self.t - t - SNOW_S).max(0.0) / SNOW_FADE).clamp(0.0, 1.0))
    }

    /// The ripple along the hem, 0-1 of its way.
    pub fn ripple(&self) -> Option<f32> {
        self.landed.map(|t| (self.t - t) / RIPPLE_S).filter(|k| (0.0..1.0).contains(k))
    }

    /// The ripple along the bar's foot as the curtain goes in, 0-1 of its way.
    pub fn tuck(&self) -> Option<f32> {
        self.tucked.map(|t| (self.t - t) / TUCK_S).filter(|k| (0.0..1.0).contains(k))
    }

    /// Still running, or run out since it was last drawn (one frame more, so
    /// what it leaves is wiped).
    fn runs(&self, since: Option<f32>, secs: f32) -> bool {
        since.is_some_and(|t| self.t - t < secs + 0.03)
    }

    /// Frames wanted by the curtain's surface. The bar's morph steps the
    /// state too, so it counts until the morph is over.
    pub fn busy(&self, now: Instant) -> bool {
        self.monitor.is_some() && (self.moving() || self.runs(self.landed, RIPPLE_S) || self.runs(self.tucked, TUCK_S) || (self.face_live && self.runs(self.touched, SPARK_S)) || (self.face_thread && self.thread.busy(now)))
    }

    /// Whether snow is falling on show: a few frames a second are plenty for
    /// flakes that hop from dot to dot.
    pub fn flurry(&self) -> bool {
        self.monitor.is_some() && self.stage > 0 && self.face_snow && self.runs(self.touched, SNOW_S + SNOW_FADE)
    }

    /// Frames wanted by the bar it hangs from: only while the ruler comes or
    /// goes, and while the spark runs along it. The hem moving alone changes
    /// nothing on the bar, so the bar is not drawn for it.
    pub fn bar_busy(&self, now: Instant) -> bool {
        self.monitor.is_some() && (self.open != self.open_target() || self.runs(self.tucked, TUCK_S) || (self.open > 0.0 && ((self.ruler_live && self.runs(self.touched, SPARK_S)) || self.thread.busy(now))))
    }

    /// The morph, eased: 0 the bar, 1 the ruler.
    pub fn morph(&self) -> f32 {
        let t = self.open.clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    /// Gone in behind the bar: time for its surface to go.
    pub fn gone(&self) -> bool {
        self.monitor.is_some() && self.stage == 0 && self.drag.is_none() && self.hem <= UP && self.open <= 0.0 && !self.runs(self.tucked, TUCK_S)
    }

    // ---- the days ----------------------------------------------------------------------

    /// Where day n's row is on the cloth, from the bar's foot, and how tall:
    /// its place over today for the two before it, else in the days that are
    /// drawn along under today.
    pub fn row(&self, n: i32) -> (f32, f32) {
        if let Some(r) = cloth::pinned(n, self.today) {
            return r;
        }
        (cloth::LIST + cloth::top(n, self.today) - self.scroll, cloth::ROW)
    }

    /// The light on the chosen day: its top and how tall it is; and how far
    /// it is on its way from the last one, 0-1.
    pub fn mark(&self) -> (f32, f32, f32) {
        let to = self.row(self.sel);
        let k = self.light.map_or(1.0, |l| out_cubic((self.t - l.1) / MARK_S));
        match self.light {
            Some(((y, h), _)) if k < 1.0 => (y + (to.0 - y) * k, h + (to.1 - h) * k, k),
            _ => (to.0, to.1, 1.0),
        }
    }

    fn choose(&mut self, n: i32) {
        if n == self.sel {
            return;
        }
        self.wake();
        // (From far off it comes the last screen's way only.)
        let (y, h, _) = self.mark();
        self.light = Some(((y.clamp(-cloth::ROW, self.floor.max(self.hem)), h), self.t));
        self.sel = n;
    }

    /// Draws the days along until `to` px of them are past.
    fn draw_to(&mut self, to: f32) {
        // (It stops with a whole day at the top.)
        let n = cloth::day_at(to, self.today);
        let at = |n: i32| cloth::top(n, self.today) - cloth::gap(n);
        let to = if to - at(n) <= at(n + 1) - to { at(n) } else { at(n + 1) };
        if self.drawn.map_or(self.scroll, |g| g.to) == to {
            return;
        }
        self.wake();
        // From far off it comes the last screen's way only: a year of days
        // rushing by shows nobody anything.
        let far = 2.0 * self.floor.max(200.0);
        if (self.scroll - to).abs() > far {
            self.scroll = to + (self.scroll - to).signum() * far;
        }
        self.drawn = Some(Glide::go(self.scroll, self.scroll_v, to, self.t));
    }

    /// Where the days' part of the cloth is going to be drawn to.
    fn drawn_to(&self) -> f32 {
        self.drawn.map_or(self.scroll, |g| g.to)
    }

    /// How tall the days' part is at the floor.
    fn room(&self) -> f32 {
        (self.stop(CAL) - cloth::LIST).max(cloth::ROW)
    }

    /// Chooses day n and lets the curtain down far enough to show it.
    pub fn pick(&mut self, n: i32, now: Instant) {
        self.wish = None;
        self.go(n, now);
    }

    fn go(&mut self, n: i32, now: Instant) {
        let foot = cloth::LIST + cloth::top(n, self.today) + cloth::ROW;
        let need = if n < self.today - 2 { CAL } else { (DAY..CAL).find(|&k| n <= self.today || foot <= self.stop(k)).unwrap_or(CAL) };
        if self.stage < need {
            self.set_stage(need, now);
        }
        self.choose(n);
        if self.stage < CAL {
            return;
        }
        if cloth::pinned(n, self.today).is_some() {
            return self.draw_to(0.0);
        }
        // Drawn along just as far as it takes, with a day or two to spare on
        // the side one is going to.
        let (top, h, at) = (cloth::top(n, self.today), cloth::ROW, self.drawn_to());
        let spare = cloth::ROW;
        if top - spare < at {
            let to = top - spare;
            // (Within the next days there is nothing before tomorrow to see.)
            self.draw_to(if n > self.today { to.max(0.0) } else { to });
        } else if top + h + spare > at + self.room() {
            self.draw_to(top + h + spare - self.room());
        }
    }

    pub fn by(&mut self, days: i32, now: Instant) {
        self.pick(self.sel + days, now);
    }

    /// Another month, on the same day of it (the last day, in a shorter
    /// month): paging there and back keeps the day.
    pub fn turn(&mut self, d: i32, now: Instant) {
        let mo = sky::month_of(self.sel);
        let wish = self.wish.unwrap_or(self.sel - sky::month_first(mo));
        let to = sky::month_first(mo + d) + wish.min(sky::month_days(mo + d) - 1);
        self.go(to, now);
        self.wish = Some(wish);
    }

    /// Back to today, at the notch it is at.
    pub fn home(&mut self, now: Instant) {
        self.wish = None;
        if self.stage < DAY {
            self.set_stage(DAY, now);
        }
        self.choose(self.today);
        self.draw_to(0.0);
    }

    /// The arrow down: the day after. (With only the hours on show, first
    /// today itself.)
    pub fn down(&mut self, now: Instant) {
        if self.stage == RULER { self.set_stage(DAY, now) } else { self.by(1, now) }
    }

    pub fn up(&mut self, now: Instant) {
        self.by(-1, now)
    }

    /// Enter: from the hours down to today. (There is nothing else to open.)
    pub fn enter(&mut self, now: Instant) {
        if self.stage == RULER {
            self.set_stage(DAY, now)
        }
    }

    // ---- wheel and touchpad --------------------------------------------------------------

    /// A click of the wheel (+1 is up): a notch, or at the floor two days
    /// along. One turn of it stops where the one becomes the other, and at
    /// the ruler (closing takes a fresh turn).
    pub fn scroll(&mut self, dir: i32, now: Instant) {
        let turning = self.wheel.filter(|(t, _)| now.saturating_duration_since(*t) < BURST);
        let spent = turning.is_some_and(|w| w.1);
        self.wheel = Some((now, spent));
        if spent || self.stage == 0 {
            return;
        }
        let along = self.drawn_to();
        if self.stage == CAL && (dir < 0 || along != 0.0) {
            let to = along - dir.signum() as f32 * 2.0 * cloth::ROW;
            // (It does not run past the first day without a pause there.)
            let home = along * to <= 0.0 && along != 0.0;
            self.draw_to(if home { 0.0 } else { to });
            self.wheel = Some((now, home));
            return;
        }
        if dir > 0 {
            self.set_stage(self.stage - 1, now);
        } else {
            self.set_stage(self.stage + 1, now);
        }
        self.wheel = Some((now, self.stage == CAL || (dir > 0 && self.stage == RULER)));
    }

    /// Two fingers on the touchpad moved it by `by` px (down is more of it):
    /// the hem goes with them and, at the floor, the days. Lifted, it settles.
    pub fn pan(&mut self, by: f32, lift: bool, now: Instant) {
        if self.stage == 0 {
            return;
        }
        let held = self.drag.as_ref().is_some_and(|d| d.fingers);
        if !held && self.drag.is_none() && by != 0.0 {
            // At the floor the days go along; upwards from the first of
            // them it is the hem again.
            let at_floor = self.stage == CAL && self.glide.is_none();
            // (One pull stops where the hem gives over to the days, and the
            // other way about: a fresh one goes on.)
            if self.stage == CAL && self.wheel.is_some_and(|w| w.1 && now.saturating_duration_since(w.0) < BURST) {
                self.wheel = Some((now, !lift));
                if lift {
                    self.wheel = None;
                }
                return;
            }
            if at_floor && (by > 0.0 || self.scroll != 0.0) {
                let to = self.scroll + by;
                let home = self.scroll * to <= 0.0 && self.scroll != 0.0;
                self.wake();
                self.drawn = None;
                // (Their speed, evened out, for when they let go.)
                let dt = self.fingers.replace(now).map_or(1.0, |t| now.saturating_duration_since(t).as_secs_f32().max(0.004));
                self.scroll_v = if dt > 0.08 { 0.0 } else { self.scroll_v * 0.6 + by / dt * 0.4 };
                self.scroll = if home { 0.0 } else { to };
                self.wheel = Some((now, home));
            } else {
                self.grab(0.0, now);
                if let Some(d) = &mut self.drag {
                    d.fingers = true;
                }
            }
        }
        if let Some(d) = self.drag.as_ref().filter(|d| d.fingers) {
            let y = d.y0 + (d.raw - d.h0) + by * 1.5;
            self.pull(y, now);
            // All the way down: the days take over.
            if by > 0.0 && self.hem >= self.stop(CAL) {
                self.release(Tug::Next, now);
                self.wheel = Some((now, true));
            }
        }
        if lift {
            if self.drag.as_ref().is_some_and(|d| d.fingers) {
                self.release(Tug::Next, now);
            }
            if self.fingers.take().is_some_and(|t| now.saturating_duration_since(t) < Duration::from_millis(60)) && self.scroll != 0.0 {
                let to = self.scroll + self.scroll_v.clamp(-3000.0, 3000.0) * 0.22;
                self.draw_to(if self.scroll * to <= 0.0 { 0.0 } else { to });
            } else {
                self.scroll_v = 0.0;
            }
            self.wheel = None;
        }
    }

    // ---- dragging the hem -----------------------------------------------------------

    pub fn grab(&mut self, y: f32, now: Instant) {
        self.wake();
        self.glide = None;
        self.drag = Some(Drag { y0: y, h0: self.hem, raw: self.hem, from: self.stage, trail: VecDeque::from([(now, self.hem)]), moved: 0.0, notch: Some(self.stage), fingers: false });
    }

    /// The hem follows the hand, sticking for a moment at each notch.
    pub fn pull(&mut self, y: f32, now: Instant) {
        let floor = self.stop(CAL);
        let Some(d) = self.drag.as_mut() else { return };
        let raw = (d.h0 + y - d.y0).clamp(UP, floor);
        d.raw = raw;
        d.trail.push_back((now, raw));
        while d.trail.len() > 2 && now.saturating_duration_since(d.trail[1].0) > Duration::from_millis(60) {
            d.trail.pop_front();
        }
        d.moved = d.moved.max((raw - d.h0).abs());
        let n = self.nearest(raw);
        let off = raw - self.stop(n);
        const ZONE: f32 = 12.0;
        self.hem = if off.abs() < ZONE { self.stop(n) + off.signum() * ZONE * (off.abs() / ZONE).powf(1.8) } else { raw };
        let t = self.t;
        let Some(d) = self.drag.as_mut() else { return };
        if off.abs() < 6.0 && d.notch != Some(n) {
            d.notch = Some(n);
            if n > 0 {
                self.landed = Some(t);
            }
        }
    }

    /// It was something else that was pulled: back to its notch.
    pub fn let_be(&mut self) {
        if self.drag.take().is_some() {
            self.v = 0.0;
        }
    }

    /// Where it would come to rest if it were let go of now.
    pub fn bound(&self, now: Instant) -> usize {
        let Some(d) = &self.drag else { return self.stage };
        let v = d.speed(now);
        let n = self.nearest(self.hem + v.clamp(-4000.0, 4000.0) * 0.15);
        let gone = self.hem - d.h0;
        if n != d.from || gone.abs() < SLIP || v * gone < -1.0 {
            return n;
        }
        // Not halfway, but clearly meant.
        let on = if gone > 0.0 { d.from + 1 } else { d.from.saturating_sub(1) };
        if on <= CAL && gone.abs() > FAR_ENOUGH * (self.stop(on) - d.h0).abs() { on } else { n }
    }

    /// Let go: a tug (no real move) does what `tug` says; else it goes on
    /// with the speed it has to where it was going.
    pub fn release(&mut self, tug: Tug, now: Instant) {
        let to = self.bound(now);
        let Some(d) = self.drag.take() else { return };
        if d.moved < SLIP && !d.fingers {
            self.v = 0.0;
            let to = match tug {
                Tug::Next if self.stage < CAL => self.stage + 1,
                Tug::Next => self.stage - 1,
                Tug::Up => 0,
                Tug::To(k) => k,
            };
            return self.set_stage(to, now);
        }
        self.v = d.speed(now);
        self.stepped = Some(now);
        self.glide = None;
        self.set_stage(to, now);
        // (Let go of in the notch it clicked into on the way: once is enough.)
        self.landed_here = d.notch == Some(to) && (self.hem - self.stop(to)).abs() < 6.0;
    }
}

impl Drag {
    /// Its speed over the last moments; none once it has been held still.
    fn speed(&self, now: Instant) -> f32 {
        let (Some(a), Some(b)) = (self.trail.front(), self.trail.back()) else { return 0.0 };
        let secs = b.0.saturating_duration_since(a.0).as_secs_f32();
        if now.saturating_duration_since(b.0) > Duration::from_millis(60) || secs < 0.004 { 0.0 } else { (b.1 - a.1) / secs }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Duration = Duration::from_millis(8);
    const TODAY: i32 = 20_817; // a Wednesday

    struct Rig {
        b: Blind,
        t: Instant,
    }

    impl Rig {
        fn at(stage: usize) -> Rig {
            let t = Instant::now();
            let mut b = Blind { floor: 1020.0, ..Default::default() };
            b.begin("A", TODAY, None, t);
            b.set_stage(stage, t);
            let mut r = Rig { b, t };
            r.rest();
            r
        }
        fn step(&mut self) {
            self.t += FRAME;
            self.b.step(self.t);
        }
        /// Until it asks for no more frames (and it does stop asking).
        fn rest(&mut self) -> usize {
            for n in 0..400 {
                if !self.b.busy(self.t) {
                    return n;
                }
                self.step();
            }
            panic!("it never rests: {}", self.b.hem);
        }
        /// The hem pulled by `by` px in so many frames, and let go.
        fn drag(&mut self, by: f32, frames: usize) {
            self.b.grab(0.0, self.t);
            for k in 1..=frames {
                self.t += FRAME;
                self.b.pull(by * k as f32 / frames as f32, self.t);
                self.b.step(self.t);
            }
        }
        fn shows(&self, n: i32) -> bool {
            let (y, h) = self.b.row(n);
            let from = if cloth::pinned(n, self.b.today).is_some() { STRIP } else { cloth::LIST };
            y >= from && y + h <= self.b.hem + 0.5
        }
    }

    #[test]
    fn it_goes_to_a_notch_without_turning_back_or_shooting_past() {
        for from in 0..=CAL {
            for to in 0..=CAL {
                let mut r = Rig::at(from.max(RULER));
                if from == 0 {
                    r = Rig { b: Blind { floor: 1020.0, ..Default::default() }, t: r.t };
                    r.b.begin("A", TODAY, None, r.t);
                }
                r.b.set_stage(to, r.t);
                let (goal, mut was) = (r.b.stop(to), r.b.hem);
                let way = goal - was;
                for k in 0..200 {
                    r.step();
                    assert!((r.b.hem - was) * way >= 0.0, "{from} to {to}: {was} then {}", r.b.hem);
                    assert!((goal - r.b.hem) * way.signum() >= -0.01, "{from} to {to}: past it, {}", r.b.hem);
                    // No frame leaps: at most a ninth of the way at 120 Hz.
                    assert!((r.b.hem - was).abs() <= way.abs() / 6.0 + 4.0, "{from} to {to}: {was} to {} in one frame", r.b.hem);
                    was = r.b.hem;
                    if r.b.hem == goal {
                        assert!(k < 65, "{from} to {to}: {k} frames");
                        break;
                    }
                }
                assert_eq!(r.b.hem, goal);
                r.rest();
                assert_eq!(r.b.gone(), to == 0);
            }
        }
    }

    #[test]
    fn a_long_frame_makes_it_late_and_never_leap() {
        let mut r = Rig::at(RULER);
        r.b.set_stage(CAL, r.t);
        r.step();
        let was = r.b.hem;
        r.t += Duration::from_millis(400);
        r.b.step(r.t);
        assert!(r.b.hem - was < 400.0, "{was} to {}", r.b.hem);
        r.rest();
        assert_eq!(r.b.hem, r.b.stop(CAL));
    }

    #[test]
    fn turned_round_on_the_way_it_keeps_its_speed() {
        let mut r = Rig::at(DAY);
        r.b.set_stage(CAL, r.t);
        for _ in 0..8 {
            r.step();
        }
        r.b.set_stage(0, r.t);
        let mut was = (r.b.hem, 0.0);
        r.step();
        was = (r.b.hem, r.b.hem - was.0);
        for _ in 0..60 {
            r.step();
            let v = r.b.hem - was.0;
            assert!((v - was.1).abs() < 22.0, "from {} to {v} a frame", was.1);
            was = (r.b.hem, v);
        }
        r.rest();
        assert!(r.b.gone());
    }

    #[test]
    fn pulled_a_quarter_of_the_way_it_goes_on_and_barely_moved_it_does_not() {
        let mut r = Rig::at(DAY);
        let way = r.b.stop(WEEK) - r.b.stop(DAY);
        r.drag(way * 0.3, 60);
        for _ in 0..20 {
            r.step();
        }
        r.b.release(Tug::Next, r.t);
        assert_eq!(r.b.stage, WEEK);
        r.rest();
        let mut r = Rig::at(DAY);
        r.drag(way * 0.12, 60);
        for _ in 0..20 {
            r.step();
        }
        r.b.release(Tug::Next, r.t);
        assert_eq!(r.b.stage, DAY);
        // A flick goes the way it was flicked; up from the ruler, away.
        let mut r = Rig::at(WEEK);
        r.drag(-60.0, 5);
        r.b.release(Tug::Next, r.t);
        assert_eq!(r.b.stage, DAY);
        let mut r = Rig::at(RULER);
        r.drag(-40.0, 5);
        r.b.release(Tug::Next, r.t);
        assert_eq!(r.b.stage, 0);
        // A press that slips a little is a click.
        let mut r = Rig::at(DAY);
        r.drag(5.0, 3);
        r.b.release(Tug::To(CAL), r.t);
        assert_eq!(r.b.stage, CAL);
    }

    #[test]
    fn a_chosen_day_is_on_show_whole() {
        let mut r = Rig::at(RULER);
        for by in [-1, -1, -1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 7, 7, 7, 7, 7, -7, -7, 30, -90, 7, 1, 400, -1, -399] {
            r.b.by(by, r.t);
            r.rest();
            assert!(r.shows(r.b.sel), "{} days on, drawn along by {}", r.b.sel - TODAY, r.b.scroll);
            // A whole day at the top.
            let n = cloth::day_at(r.b.scroll, TODAY);
            assert_eq!(cloth::top(n, TODAY) - cloth::gap(n), r.b.scroll);
        }
        r.b.home(r.t);
        r.rest();
        assert_eq!((r.b.sel, r.b.scroll, r.b.stage), (TODAY, 0.0, CAL));
    }

    #[test]
    fn months_there_and_back_keep_the_day() {
        let mut r = Rig::at(CAL);
        let jan31 = sky::civil(2027, 0, 31);
        r.b.pick(jan31, r.t);
        r.b.turn(1, r.t);
        assert_eq!(sky::ymd(r.b.sel), (2027, 1, 28));
        r.b.turn(1, r.t);
        assert_eq!(sky::ymd(r.b.sel), (2027, 2, 31));
        r.b.turn(-2, r.t);
        assert_eq!(r.b.sel, jan31);
    }

    #[test]
    fn one_turn_of_the_wheel_stops_at_the_ruler_and_at_the_first_day() {
        let mut r = Rig::at(WEEK);
        for _ in 0..12 {
            r.b.scroll(1, r.t);
            r.t += Duration::from_millis(20);
            r.b.step(r.t);
        }
        assert_eq!(r.b.stage, RULER);
        r.t += Duration::from_millis(500);
        r.b.scroll(1, r.t);
        assert_eq!(r.b.stage, 0);
        // Down to the floor; a fresh turn draws the days along, and back.
        let mut r = Rig::at(DAY);
        for _ in 0..6 {
            r.b.scroll(-1, r.t);
            r.t += Duration::from_millis(20);
        }
        assert_eq!((r.b.stage, r.b.scroll), (CAL, 0.0));
        r.rest();
        r.b.scroll(-1, r.t);
        r.rest();
        assert!(r.b.scroll > 0.0);
        r.t += Duration::from_millis(500);
        for _ in 0..6 {
            r.b.scroll(1, r.t);
            r.t += Duration::from_millis(20);
        }
        r.rest();
        assert_eq!((r.b.stage, r.b.scroll), (CAL, 0.0));
    }

    #[test]
    fn two_fingers_pull_it_down_and_the_days_along() {
        let mut r = Rig::at(RULER);
        let swipe = |r: &mut Rig, px: f32, n: usize| {
            for _ in 0..n {
                r.b.pan(px, false, r.t);
                r.step();
            }
            r.b.pan(0.0, true, r.t);
            r.rest();
        };
        swipe(&mut r, 14.0, 14);
        assert!(r.b.stage >= DAY, "{}", r.b.stage);
        swipe(&mut r, 30.0, 40);
        assert_eq!(r.b.stage, CAL);
        swipe(&mut r, 12.0, 20);
        assert!(r.b.scroll > 100.0, "{}", r.b.scroll);
        swipe(&mut r, -20.0, 60);
        assert_eq!((r.b.scroll, r.b.stage), (0.0, CAL));
        swipe(&mut r, -20.0, 20);
        assert!(r.b.stage < CAL);
    }

    #[test]
    fn a_day_comes_down_as_far_as_it_is_told() {
        let mut r = Rig::at(DAY);
        assert_eq!(r.b.stop(DAY), cloth::TODAY.1 + 4.0);
        // More of it: whole days under it, and never past the week.
        for told in [350.0, 420.0, 500.0, 2000.0] {
            r.b.told = told;
            let y = r.b.stop(DAY);
            assert!(y >= told.min(r.b.stop(WEEK)) && y <= r.b.stop(WEEK) && y - told < cloth::ROW + 9.0, "{told}: {y}");
            r.step();
            r.rest();
            assert_eq!(r.b.hem, y);
        }
        // One that is on show is chosen without a move; one that is not, not.
        r.b.told = 420.0;
        r.rest();
        r.b.pick(TODAY + 1, r.t);
        assert_eq!((r.b.stage, r.b.sel), (DAY, TODAY + 1));
        r.b.pick(TODAY + 6, r.t);
        assert_eq!((r.b.stage, r.b.sel), (WEEK, TODAY + 6));
        // Rolled up again it is not what is told any more.
        r.b.set_stage(DAY, r.t);
        assert_eq!(r.b.sel, TODAY);
    }

    #[test]
    fn the_light_goes_from_day_to_day() {
        let mut r = Rig::at(WEEK);
        let (from, to) = (r.b.row(TODAY), r.b.row(TODAY + 4));
        r.b.pick(TODAY + 4, r.t);
        let mut was = r.b.mark();
        assert_eq!((was.0, was.1), from);
        for _ in 0..40 {
            r.step();
            let m = r.b.mark();
            assert!(m.0 >= was.0 && m.1 <= was.1 && m.2 >= was.2);
            was = m;
        }
        assert_eq!((was.0, was.1, was.2), (to.0, to.1, 1.0));
        assert!(!r.b.moving());
    }

    #[test]
    fn a_day_gone_from_over_today_is_not_chosen_any_more() {
        for (sel, then) in [(TODAY - 2, TODAY + 1), (TODAY - 1, TODAY - 1), (TODAY, TODAY + 1), (TODAY + 1, TODAY + 1)] {
            let mut r = Rig::at(CAL);
            r.b.pick(sel, r.t);
            r.rest();
            r.b.dawn(TODAY + 1);
            assert_eq!(r.b.sel, then);
        }
    }

    #[test]
    fn midnight_moves_today_and_what_is_chosen_with_it() {
        let mut r = Rig::at(DAY);
        r.b.dawn(TODAY + 1);
        assert_eq!((r.b.today, r.b.sel), (TODAY + 1, TODAY + 1));
        r.b.pick(TODAY + 40, r.t);
        r.rest();
        let was = r.b.row(TODAY + 40).0;
        r.b.dawn(TODAY + 2);
        assert_eq!(r.b.sel, TODAY + 40);
        assert!((r.b.row(TODAY + 40).0 - was).abs() <= 60.0, "{was} to {}", r.b.row(TODAY + 40).0);
    }

    #[test]
    fn a_small_screen_has_its_notches_in_order() {
        for floor in [300.0, 480.0, 700.0, 1020.0, 1380.0] {
            let b = Blind { floor, today: TODAY, ..Default::default() };
            for k in 1..=CAL {
                assert!(b.stop(k) >= b.stop(k - 1) && b.stop(k) <= floor, "{floor}: {k}");
            }
        }
    }
}
