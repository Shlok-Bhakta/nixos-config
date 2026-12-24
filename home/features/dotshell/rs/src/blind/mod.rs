// The clock's blind ("Notched Blind"). Click the bar's clock and the bar
// becomes today, 6 AM to midnight (all 24 hours before 6 AM): plans as lit stretches, the clock riding
// at now. Under the bar hangs a blind that pulls down notch by notch: the
// day (its hours big, the weather hour by hour, the timers), the week (seven
// slats) and, at the floor, the calendar (the month as rows of days, the
// chosen day in a pocket on the right).
//
// The bar draws the ruler itself (bar.rs, from this state); the blind is a
// surface of its own (view.rs) that exists only while it is down. Both read
// and step the one state here, so they move together.
//
// Battery: nothing runs at rest. Frames come only while the hem moves, a
// notch lands (a ripple), the pictures change (a short crossfade) or, for a
// few seconds after something was done, the spark runs to the next plan and
// rain falls on wet days (under half a second, then a short fade; snow three
// seconds). Otherwise the bar's minute tick moves "now". The
// bar is drawn only while it changes (the ruler coming or going, the spark),
// not for every frame the hem moves.
pub mod sky;
mod paint;
mod layouts;
pub mod thread;
pub mod view;

/// The blind's weave (3 px dots on the 4 px grid), for the bar's cloth.
pub use paint::fab as weave;

use std::time::{Duration, Instant};

/// Below the bar: the strip of hour names the ruler hangs.
pub const STRIP: f32 = 48.0;
/// The hem's height: tall enough for the notches' names (BAR DAY WEEK
/// MONTH) in the small dot text, so they can be read and clicked even at
/// the floor, where nothing shows below the hem.
pub const HEM: f32 = 24.0;
/// Stops (the hem's top, from the bar's foot): rest, ruler, day, week; the
/// calendar's is the floor, which depends on the screen.
const STOPS: [f32; 4] = [0.0, STRIP, 300.0, 672.0];
pub const RULER: usize = 1;
pub const DAY: usize = 2;
pub const WEEK: usize = 3;
pub const CAL: usize = 4;
/// The quiet that ends a scroll gesture.
const SCROLL_GAP_MS: u64 = 180;
/// How long the spark and the rain run after the last thing done, then
/// how long they take to fade: decoration, so kept short (frames cost).
const LIVE: Duration = Duration::from_millis(450);
const FADE: f32 = 0.2;
/// Snow is slow, and rare: it gets a few seconds before it lies still.
const SNOW: Duration = Duration::from_millis(3000);
const SNOW_FADE: f32 = 0.8;
/// The ripple along the hem when it clicks into a notch.
pub const RIPPLE_MS: u64 = 300;
/// How long the bar takes to turn into the ruler, and back (a fixed time,
/// so the morph is a known, short run of frames).
const MORPH_IN: f32 = 0.22;
const MORPH_OUT: f32 = 0.18;

/// What a click (a press with no real move) on the hem does.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tug {
    /// The next notch down; from the floor, all the way up (the cord).
    Next,
    /// All the way up (the bar's ruler: the roller it hangs from).
    Up,
}

#[derive(Clone, Debug)]
pub struct Drag {
    y0: f32,
    h0: f32,
    raw: f32,
    at: Instant,
    v: f32,
    moved: f32,
    /// The notch the hem last clicked into while dragged.
    notch: Option<usize>,
}

#[derive(Default)]
pub struct Blind {
    /// The monitor it hangs on; None when it is up (and nothing of it exists).
    pub monitor: Option<String>,
    /// The notch it is going to: 0 (rolled up) to CAL.
    pub stage: usize,
    /// The hem's top, from the bar's foot, and its speed.
    pub hem: f32,
    v: f32,
    /// The bar turned into the ruler, 0-1, linear in time (ease it to draw).
    pub open: f32,
    /// The cord's swing (radians).
    pub sway: f32,
    sway_v: f32,
    /// The lowest stop: the screen's foot (the view knows the screen).
    pub floor: f32,
    stepped: Option<Instant>,
    /// The hem reached its stop since the stage last changed.
    landed_here: bool,
    /// When the hem last clicked into a notch: the ripple runs from there.
    pub landed: Option<Instant>,
    pub drag: Option<Drag>,
    /// Let go after a drag and settling into the notch it lands on: the
    /// face shown stays the landing's (as it was while held), not the
    /// hem's way down or up. Any other move ends it.
    pub dropped: bool,
    /// The last thing done (the spark and the rain run a while after).
    touched: Option<Instant>,
    /// The last scroll event and its direction: a gesture's events, however
    /// many, move one notch.
    scrolled: Option<(Instant, i32)>,
    /// The calendar: the chosen day, the month shown (year * 12 + month),
    /// its week opened big, a day unfolded.
    pub sel: i32,
    pub month: i32,
    pub week: bool,
    pub unfolded: Option<i32>,
    /// Whether anything live is on show, as the views last drew it: rain
    /// or the spark on the blind's face, the spark on the bar's ruler.
    /// Without, the few live seconds after a move need no frames.
    pub face_live: bool,
    /// Snow on its face: it falls for longer than the rest (`snowing`).
    pub face_snow: bool,
    pub ruler_live: bool,
    /// The timer on today's hours, and whether the face shows it.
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

impl Blind {
    /// Hangs it on `monitor`: the ruler, or the calendar on `pick`.
    pub fn begin(&mut self, monitor: &str, today: i32, pick: Option<i32>, now: Instant) {
        let floor = self.floor;
        *self = Blind { monitor: Some(monitor.to_string()), floor, ..Default::default() };
        self.home(today);
        match pick {
            Some(n) => {
                self.select(n);
                self.set_stage(CAL, now);
            }
            None => self.set_stage(RULER, now),
        }
    }

    /// Taken down: nothing of it left but the screen's floor.
    pub fn reset(&mut self) {
        *self = Blind { floor: self.floor, ..Default::default() };
    }

    pub fn on(&self, monitor: &str) -> bool {
        self.monitor.as_deref() == Some(monitor)
    }

    /// Down to the calendar on this screen: it covers what sits top right.
    pub fn covers(&self, monitor: &str) -> bool {
        self.on(monitor) && self.stage == CAL
    }

    /// Where the hem rests at stop k.
    pub fn stop(&self, k: usize) -> f32 {
        let floor = self.floor.max(STRIP);
        if k >= CAL { floor } else { STOPS[k].min(floor) }
    }

    /// The notch nearest a hem at `y`.
    pub fn nearest(&self, y: f32) -> usize {
        (0..=CAL).min_by(|a, b| (y - self.stop(*a)).abs().total_cmp(&(y - self.stop(*b)).abs())).unwrap_or(0)
    }

    fn home(&mut self, today: i32) {
        self.sel = today;
        self.month = sky::month_of(today);
        self.week = false;
        self.unfolded = None;
    }

    /// Something was done: motion steps from now (not from whenever it
    /// last moved).
    fn wake(&mut self) {
        if !self.moving() {
            self.stepped = None;
        }
    }

    /// The blind went to another notch: the spark and the rain run again
    /// for a few seconds (and only then: choosing days runs nothing).
    fn arrive(&mut self, now: Instant) {
        if self.stage > 0 {
            self.touched = Some(now);
        }
    }

    pub fn set_stage(&mut self, s: usize, now: Instant) {
        let s = s.min(CAL);
        self.wake();
        self.dropped = false;
        if s != self.stage {
            self.stage = s;
            self.landed_here = false;
            self.arrive(now);
        }
        if s == 0 {
            // It closes: a thread in hand is let go of as it was.
            self.thread.drop();
        }
        if s < CAL {
            self.unfolded = None;
            self.week = false;
        }
    }

    /// Steps the motion to `now`. The bar and the blind both call it each
    /// frame; the second call in a frame does nothing.
    pub fn step(&mut self, now: Instant) {
        let dt = match self.stepped {
            Some(t) if now <= t => return,
            Some(t) => now.duration_since(t).as_secs_f32().min(0.05),
            None => 0.0,
        };
        self.stepped = Some(now);
        if dt <= 0.0 {
            return;
        }
        let want = self.open_target();
        self.open = if want > self.open { (self.open + dt / MORPH_IN).min(want) } else { (self.open - dt / MORPH_OUT).max(want) };
        let pv = self.v;
        if self.drag.is_none() {
            let tgt = self.stop(self.stage);
            spring(&mut self.hem, &mut self.v, tgt, dt, 260.0, 30.0);
            if (self.hem - tgt).abs() < 0.25 && self.v.abs() < 4.0 {
                self.hem = tgt;
                self.v = 0.0;
            }
            if !self.landed_here && (self.hem - tgt).abs() < 3.0 {
                self.landed_here = true;
                if self.stage > 0 {
                    self.landed = Some(now);
                }
            }
        }
        // The cord swings against the hem's acceleration.
        let acc = (self.v - pv) / dt;
        self.sway_v -= acc * 0.0001;
        let (mut s, mut sv) = (self.sway, self.sway_v);
        spring(&mut s, &mut sv, 0.0, dt, 150.0, 22.0);
        self.sway = s.clamp(-0.7, 0.7);
        self.sway_v = sv;
        // Settled once the ring (35 px down the cord, laid on whole
        // pixels) would move less than half a pixel more: no frames for a
        // swing too small to see.
        if self.sway.abs() < 0.015 && self.sway_v.abs() < 0.1 {
            self.sway = 0.0;
            self.sway_v = 0.0;
        }
    }

    /// Where the bar's morph is going: the ruler while the blind is down or
    /// still rolling up past its strip; the bar again once only the strip
    /// is left (so the bar and the blind under it never show different days).
    fn open_target(&self) -> f32 {
        if self.stage > 0 || self.drag.is_some() || self.hem > STRIP + 0.5 { 1.0 } else { 0.0 }
    }

    /// The hem (or the cord) still moving, or held.
    fn hem_moving(&self) -> bool {
        self.drag.is_some() || self.hem != self.stop(self.stage) || self.v != 0.0 || self.sway != 0.0 || self.sway_v != 0.0
    }

    /// Still moving: the hem, the ruler opening, the cord, a drag.
    pub fn moving(&self) -> bool {
        let rest = if self.stage > 0 { 1.0 } else { 0.0 };
        self.hem_moving() || self.open != rest
    }

    /// The spark and the rain, 0-1: on for a while after the last thing
    /// done, then fading out for good.
    pub fn live(&self, now: Instant) -> f32 {
        let Some(t) = self.touched else { return 0.0 };
        let over = now.saturating_duration_since(t).saturating_sub(LIVE).as_secs_f32();
        (1.0 - over / FADE).clamp(0.0, 1.0)
    }

    /// The falling snow, 0-1, the same way.
    pub fn snowing(&self, now: Instant) -> f32 {
        let Some(t) = self.touched else { return 0.0 };
        let over = now.saturating_duration_since(t).saturating_sub(SNOW).as_secs_f32();
        (1.0 - over / SNOW_FADE).clamp(0.0, 1.0)
    }

    fn snow_on(&self, now: Instant) -> bool {
        self.touched.is_some_and(|t| now < t + SNOW + Duration::from_secs_f32(SNOW_FADE) + Duration::from_millis(60))
    }

    /// The spark and the rain still running (and one frame after, so what
    /// they leave is wiped).
    fn live_on(&self, now: Instant) -> bool {
        self.touched.is_some_and(|t| now < t + LIVE + Duration::from_secs_f32(FADE) + Duration::from_millis(60))
    }

    /// Frames wanted by the blind's surface: the hem moves, a ripple runs,
    /// or the spark or the rain while there is any on its face (and one
    /// frame after each). The bar's morph steps the state too, so it counts
    /// until the morph is over.
    pub fn busy(&self, now: Instant) -> bool {
        let ripple = self.landed.is_some_and(|t| now < t + Duration::from_millis(RIPPLE_MS + 60));
        self.monitor.is_some() && (self.moving() || ripple || (self.face_live && self.live_on(now)) || (self.face_snow && self.snow_on(now)) || (self.face_thread && self.thread.busy(now)))
    }

    /// Frames wanted by the bar it hangs from: only while the ruler comes or
    /// goes, and while the spark runs along it. The hem moving alone changes
    /// nothing on the bar, so the bar is not drawn for it.
    pub fn bar_busy(&self, now: Instant) -> bool {
        self.monitor.is_some() && (self.open != self.open_target() || (self.open > 0.0 && ((self.ruler_live && self.live_on(now)) || self.thread.busy(now))))
    }

    /// The morph, eased: 0 the bar, 1 the ruler.
    pub fn morph(&self) -> f32 {
        let t = self.open.clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    /// Rolled all the way up: time for its surface to go.
    pub fn gone(&self) -> bool {
        self.monitor.is_some() && self.stage == 0 && self.drag.is_none() && self.hem < 0.5 && self.open <= 0.0
    }

    // ---- the calendar's moves -------------------------------------------------------

    /// Chooses day n (bringing its month in), from any stop: to the calendar.
    pub fn select(&mut self, n: i32) {
        self.sel = n;
        self.month = sky::month_of(n);
        if self.unfolded.is_some() {
            self.unfolded = Some(n);
        }
    }

    pub fn pick(&mut self, n: i32, now: Instant) {
        if self.stage < CAL {
            self.set_stage(CAL, now);
        }
        self.wake();
        self.select(n);
    }

    pub fn by(&mut self, days: i32, now: Instant) {
        self.pick(self.sel + days, now);
    }

    /// Another month, on the same day of it (the last day, in a shorter
    /// month): paging there and back keeps the day chosen. T is for today.
    pub fn turn(&mut self, d: i32, now: Instant) {
        if self.stage < CAL {
            self.set_stage(CAL, now);
        }
        self.wake();
        let dom = self.sel - sky::month_first(self.month);
        self.month += d;
        self.unfolded = None;
        self.sel = sky::month_first(self.month) + dom.clamp(0, sky::month_days(self.month) - 1);
    }

    pub fn today(&mut self, today: i32, now: Instant) {
        if self.stage < CAL {
            self.set_stage(CAL, now);
        }
        self.wake();
        self.select(today);
    }

    pub fn toggle_week(&mut self, now: Instant) {
        if self.stage < CAL {
            self.set_stage(CAL, now);
        }
        self.wake();
        self.week = !self.week;
        self.unfolded = None;
    }

    /// Enter: the next notch, or at the calendar the chosen day unfolded.
    pub fn enter(&mut self, now: Instant) {
        if self.stage < CAL {
            return self.set_stage(self.stage + 1, now);
        }
        self.wake();
        self.week = false;
        self.unfolded = if self.unfolded == Some(self.sel) { None } else { Some(self.sel) };
    }

    /// A day clicked in the calendar: chosen, or (chosen already) unfolded.
    pub fn click_day(&mut self, n: i32, now: Instant) {
        if n == self.sel && self.stage == CAL {
            self.wake();
            self.week = false;
            self.unfolded = if self.unfolded == Some(n) { None } else { Some(n) };
        } else {
            self.pick(n, now);
        }
    }

    /// Escape: fold what is open (an unfolded day, then the week big),
    /// else all the way up, from any notch (↑ and a swipe go a notch).
    pub fn esc(&mut self, now: Instant) {
        self.wake();
        if self.stage == CAL && self.unfolded.is_some() {
            self.unfolded = None;
        } else if self.stage == CAL && self.week {
            self.week = false;
        } else {
            self.set_stage(0, now);
        }
    }

    pub fn down(&mut self, now: Instant) {
        if self.stage == CAL { self.by(7, now) } else { self.set_stage(self.stage + 1, now) }
    }

    pub fn up(&mut self, now: Instant) {
        if self.stage == CAL { self.by(-7, now) } else { self.set_stage(self.stage.saturating_sub(1), now) }
    }

    /// A scroll (+1 is up), over the bar or anywhere on the blind: a notch
    /// up or down (up from the ruler: away). One gesture moves one notch: a
    /// touchpad sends a stream of events, so the next notch needs a pause
    /// (or a turn the other way), and closing from the ruler a fresh swipe.
    pub fn scroll(&mut self, dir: i32, now: Instant) {
        let dir = dir.signum();
        let same = self.scrolled.is_some_and(|(t, d)| d == dir && now.saturating_duration_since(t) < Duration::from_millis(SCROLL_GAP_MS));
        self.scrolled = Some((now, dir));
        if same {
            return;
        }
        if dir > 0 {
            self.set_stage(self.stage.saturating_sub(1), now);
        } else {
            self.set_stage(self.stage + 1, now);
        }
    }

    // ---- dragging the hem -----------------------------------------------------------

    pub fn grab(&mut self, y: f32, now: Instant) {
        self.wake();
        self.drag = Some(Drag { y0: y, h0: self.hem, raw: self.hem, at: now, v: 0.0, moved: 0.0, notch: None });
    }

    /// The hem follows the pointer, sticking for a moment at each notch.
    pub fn pull(&mut self, y: f32, now: Instant) {
        let floor = self.stop(CAL);
        let Some(d) = self.drag.as_mut() else { return };
        let raw = (d.h0 + y - d.y0).clamp(0.0, floor);
        let dt = now.saturating_duration_since(d.at).as_secs_f32().max(0.008);
        d.v = (raw - d.raw) / dt;
        d.raw = raw;
        d.at = now;
        d.moved = d.moved.max((raw - d.h0).abs());
        let n = self.nearest(raw);
        let off = raw - self.stop(n);
        const ZONE: f32 = 12.0;
        self.hem = if off.abs() < ZONE { self.stop(n) + off.signum() * ZONE * (off.abs() / ZONE).powf(1.8) } else { raw };
        self.v = 0.0;
        let d = self.drag.as_mut().unwrap();
        if off.abs() < 6.0 && d.notch != Some(n) {
            d.notch = Some(n);
            if n > 0 {
                self.landed = Some(now);
            }
        }
        if off.abs() > ZONE {
            self.drag.as_mut().unwrap().notch = None;
        }
    }

    /// It was something else that was pulled: back to its notch.
    pub fn let_be(&mut self) {
        if self.drag.take().is_some() {
            self.stepped = None;
        }
    }

    /// Let go: a tug (no real move) does what `tug` says; a throw lands on
    /// the notch nearest where its speed would carry it.
    pub fn release(&mut self, tug: Tug, now: Instant) {
        let Some(d) = self.drag.take() else { return };
        self.stepped = None;
        // Held still before letting go: no throw (the last move's speed is
        // stale), it lands on the notch nearest the hem, as shown and lit.
        let v = if now.saturating_duration_since(d.at) > Duration::from_millis(60) { 0.0 } else { d.v };
        if d.moved < 4.0 {
            let to = match tug {
                Tug::Next if self.stage < CAL => self.stage + 1,
                _ => 0,
            };
            return self.set_stage(to, now);
        }
        let proj = self.hem + v.clamp(-3000.0, 3000.0) * 0.12;
        let n = self.nearest(proj);
        self.dropped = true;
        self.landed_here = (self.hem - self.stop(n)).abs() < 3.0;
        if n != self.stage {
            self.stage = n;
            self.arrive(now);
        }
        if n < CAL {
            self.unfolded = None;
            self.week = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Steps it 16 ms at a time for `ms`, as frames would.
    fn run(b: &mut Blind, t: &mut Instant, ms: u64) {
        for _ in 0..ms / 16 {
            *t += Duration::from_millis(16);
            b.step(*t);
        }
    }

    #[test]
    fn opens_settles_and_goes_quiet() {
        let mut t = Instant::now();
        let mut b = Blind { floor: 1032.0, ..Default::default() };
        b.begin("M", 100, None, t);
        assert_eq!(b.stage, RULER);
        // The spark runs under half a second after opening (if there is
        // one on show), fades, then nothing at all.
        b.face_live = true;
        run(&mut b, &mut t, 500);
        assert!(b.busy(t) && b.live(t) > 0.0 && b.live(t) < 1.0);
        run(&mut b, &mut t, 300);
        assert_eq!(b.live(t), 0.0);
        run(&mut b, &mut t, 1200);
        assert_eq!((b.hem, b.open), (STRIP, 1.0));
        assert!(!b.moving());
        assert_eq!(b.live(t), 0.0);
        assert!(!b.busy(t));
        // Choosing days runs nothing.
        b.set_stage(CAL, t);
        run(&mut b, &mut t, 8000);
        b.by(1, t);
        assert!(!b.busy(t));
        assert_eq!(b.sel, 101);
    }

    #[test]
    fn rolls_up_and_goes() {
        let mut t = Instant::now();
        let mut b = Blind { floor: 1032.0, ..Default::default() };
        b.begin("M", 100, Some(120), t);
        assert_eq!((b.stage, b.sel, b.month), (CAL, 120, sky::month_of(120)));
        run(&mut b, &mut t, 2000);
        assert_eq!(b.hem, 1032.0);
        // Esc folds what is open first: the day, then the week big...
        b.enter(t);
        assert_eq!(b.unfolded, Some(120));
        b.week = true;
        b.esc(t);
        assert_eq!((b.stage, b.week, b.unfolded), (CAL, true, None));
        b.esc(t);
        assert_eq!((b.stage, b.week), (CAL, false));
        // ...then rolls it all the way up in one press.
        b.esc(t);
        assert_eq!(b.stage, 0);
        assert!(!b.gone());
        run(&mut b, &mut t, 3000);
        assert!(b.gone());
        // From any notch.
        for k in [RULER, DAY, WEEK] {
            b.begin("M", 100, None, t);
            b.set_stage(k, t);
            run(&mut b, &mut t, 1000);
            b.esc(t);
            assert_eq!(b.stage, 0);
        }
    }

    #[test]
    fn paging_months_keeps_the_day() {
        let mut t = Instant::now();
        let mut b = Blind { floor: 1032.0, ..Default::default() };
        let dec6 = sky::civil(2026, 11, 6);
        let today = sky::civil(2026, 11, 4);
        b.begin("M", today, Some(dec6), t);
        b.turn(1, t);
        assert_eq!(sky::ymd(b.sel), (2027, 0, 6));
        assert_eq!(b.month, sky::month_of(b.sel));
        b.turn(-1, t);
        assert_eq!(b.sel, dec6);
        // A shorter month: its last day.
        b.select(sky::civil(2027, 0, 31));
        b.turn(1, t);
        assert_eq!(sky::ymd(b.sel), (2027, 1, 28));
        // T still goes to today.
        t += Duration::from_millis(16);
        b.today(today, t);
        assert_eq!((b.sel, b.month), (today, sky::month_of(today)));
    }

    #[test]
    fn a_scroll_gesture_moves_one_notch() {
        let mut t = Instant::now();
        let mut b = Blind { floor: 1032.0, ..Default::default() };
        b.begin("M", 100, None, t);
        // A touchpad swipe: a stream of events 16 ms apart for half a second.
        for _ in 0..30 {
            b.scroll(-1, t);
            t += Duration::from_millis(16);
        }
        assert_eq!(b.stage, DAY);
        // After a pause, the next swipe moves the next notch.
        t += Duration::from_millis(300);
        b.scroll(-1, t);
        assert_eq!(b.stage, WEEK);
        // Turning back counts at once.
        t += Duration::from_millis(16);
        b.scroll(1, t);
        assert_eq!(b.stage, DAY);
        // One swipe up, however long, stops at the ruler...
        t += Duration::from_millis(300);
        for _ in 0..30 {
            b.scroll(1, t);
            t += Duration::from_millis(16);
        }
        assert_eq!(b.stage, RULER);
        // ...and a fresh one closes it.
        t += Duration::from_millis(300);
        b.scroll(1, t);
        assert_eq!(b.stage, 0);
    }

    #[test]
    fn tug_and_throw() {
        let mut t = Instant::now();
        let mut b = Blind { floor: 1032.0, ..Default::default() };
        b.begin("M", 100, None, t);
        run(&mut b, &mut t, 2000);
        // A tug: the next notch.
        b.grab(50.0, t);
        b.release(Tug::Next, t);
        assert_eq!(b.stage, DAY);
        run(&mut b, &mut t, 2000);
        // A throw lands where its speed carries it: from the day to the
        // week, then from the week on to the floor.
        for (from, to) in [(300.0, WEEK), (672.0, CAL)] {
            b.grab(from, t);
            for k in 1..=5 {
                t += Duration::from_millis(16);
                b.pull(from + k as f32 * 40.0, t);
            }
            b.release(Tug::Next, t);
            assert_eq!(b.stage, to);
            run(&mut b, &mut t, 2000);
        }
        // From the floor a tug on the cord rolls it all the way up.
        run(&mut b, &mut t, 2000);
        b.grab(1032.0, t);
        b.release(Tug::Next, t);
        assert_eq!(b.stage, 0);
        // A click on the bar's ruler rolls it all the way up from any notch.
        b.set_stage(WEEK, t);
        run(&mut b, &mut t, 2000);
        b.grab(10.0, t);
        b.release(Tug::Up, t);
        assert_eq!(b.stage, 0);
    }

    #[test]
    fn frames_stop_soon_after_a_move() {
        // Every move, with the spark and rain on show: how long frames are
        // wanted after it (under 850 ms) (the hem, the cord's swing, the ripple, the live
        // run), as the frames would step it.
        let mut t = Instant::now();
        let mut b = Blind { floor: 1032.0, ..Default::default() };
        b.begin("M", 100, None, t);
        b.face_live = true;
        run(&mut b, &mut t, 3000);
        for k in [DAY, WEEK, CAL, WEEK, RULER, CAL, DAY, CAL, RULER] {
            b.set_stage(k, t);
            let t0 = t;
            while b.busy(t) {
                run(&mut b, &mut t, 16);
            }
            // ~0.4 s to land, then the ripple's 0.3 s; the cord has settled
            // with it, and the spark and the rain (0.45 + 0.2 s) before.
            let ms = t.duration_since(t0).as_millis();
            assert!(ms < 850, "to {k}: {ms} ms of frames");
            assert!(!b.moving());
        }
        // With snow on it: a few seconds more, and then still as well.
        b.face_snow = true;
        b.set_stage(DAY, t);
        let t0 = t;
        while b.busy(t) {
            run(&mut b, &mut t, 16);
        }
        let ms = t.duration_since(t0).as_millis();
        assert!((3500..4000).contains(&ms), "snow for {ms} ms");
        assert_eq!(b.snowing(t), 0.0);
    }

    #[test]
    fn a_held_drag_lands_where_it_shows() {
        let mut t = Instant::now();
        let mut b = Blind { floor: 1032.0, ..Default::default() };
        b.begin("M", 100, None, t);
        b.set_stage(WEEK, t);
        run(&mut b, &mut t, 2000);
        // Pulled slowly past the week toward the floor, held, let go.
        b.grab(672.0, t);
        for k in 1..=40 {
            t += Duration::from_millis(16);
            b.pull(672.0 + k as f32 * 2.0, t);
        }
        assert_eq!(b.nearest(b.hem), WEEK);
        t += Duration::from_millis(300);
        b.release(Tug::Next, t);
        assert_eq!(b.stage, WEEK);
        assert!(b.dropped);
        // Any other move ends the drop.
        b.set_stage(CAL, t);
        assert!(!b.dropped);
    }

    #[test]
    fn the_bar_morphs_only_when_the_blind_is_up() {
        let mut t = Instant::now();
        let mut b = Blind { floor: 1032.0, ..Default::default() };
        b.begin("M", 100, None, t);
        // Opening: the morph is a short, fixed run of frames.
        assert!(b.bar_busy(t));
        run(&mut b, &mut t, 240);
        assert_eq!(b.open, 1.0);
        b.set_stage(CAL, t);
        run(&mut b, &mut t, 8000);
        assert!(!b.bar_busy(t) && !b.busy(t));
        // Rolling up from the floor: the bar keeps the ruler (and needs no
        // frames) until only the strip is left, then turns back.
        b.set_stage(0, t);
        let mut bar_frames = 0;
        let mut first_morph = None;
        for k in 0..200 {
            t += Duration::from_millis(16);
            b.step(t);
            if b.open < 1.0 && first_morph.is_none() {
                first_morph = Some(b.hem);
            }
            if b.bar_busy(t) {
                bar_frames += 1;
            }
            if b.gone() {
                assert!(k < 80, "took {k} frames to go");
                break;
            }
        }
        assert!(b.gone());
        assert!(first_morph.is_some_and(|h| h <= STRIP + 0.5));
        assert!(bar_frames <= 16, "{bar_frames} bar frames");
    }
}
