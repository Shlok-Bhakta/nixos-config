// The timer as a thread on today's hours: dots in a line from now to when
// it ends, the minutes left at its end (the time, if that is hours away).
// Take hold of the now line and pull right, and it pays out behind the
// pointer; take hold of its end and it gets longer, shorter, or (pushed
// back to now) goes. However a timer was started, this is how it shows,
// and there is only the one (timer.rs): nothing of it changes until the
// pointer lets go.
//
// The end is always at a five-minute mark of the clock or at the start of
// a plan, and what is drawn is where it is. The start of a plan holds the
// end from about 10 px either side, the marks from half-way to the next.
// Between them the end runs a little faster than the pointer, so it leaves
// a plan with a steady pull and passes every mark on the way.
//
// It lies on the bar's ruler, and on today's band in the day and the week
// (one axis for all three). Not in the month: its names are in the bands.
use super::paint::{d2, d2w, d3, fab, g4, mix, D2H, DOT, PIT};
use super::sky::{self, Day, Now};
use crate::gfx::Canvas;
use crate::state::State;
use crate::theme::*;
use crate::timer::{self, Timer};
use crate::ui::anim::Fade;
use crate::ui::dots::led_text_w;
use crate::ui::draw::{dots, dots_k, Rgba};
use std::time::{Duration, Instant};

/// The pointer has gone this far: which way it went decides, once, whether
/// it is the thread that is pulled or the blind.
const DECIDE: f32 = 6.0;
/// To pull a new one out of now it has to be meant: this far to the side,
/// well past the first mark. A click whose hand slips is still a click.
pub const MEANT: f32 = 20.0;
/// Either side of the now line, or of the thread's end, takes hold of it.
pub const GRIP: f32 = 13.0;
/// The clock's marks, in minutes, and how soon the first one may be.
const MARK: i32 = 5;
const SOON: i32 = 3;
/// How far from the start of a plan it is felt, and how stiffly: within
/// about 10 px the end is at the plan, and at 14 where the pointer is.
const FELT: f32 = 14.0;
const STIFF: f32 = 5.0;

const STEP_MS: u32 = 70;
const PAY_MS: u32 = 200;
const REEL_MS: u32 = 150;
const CLICK_MS: u64 = 80;
const RIPPLE_MS: u64 = 200;
const SIDE_MS: u32 = 90;
/// From the end to its label: past the pointer that holds it.
const GAP: f32 = 21.0;

/// The hours along the bar, for what the bar itself has to know of them.
pub use super::paint::Axis;

/// One of today's plans as it lies on the bar.
#[derive(Clone, Debug)]
pub struct Spot {
    pub x: f32,
    pub w: f32,
    pub plan: sky::Plan,
}

/// Today's plans on a bar `w` wide, in the order they are drawn: the later
/// one is on top.
pub fn spots(st: &State, w: f32) -> Vec<Spot> {
    let now = Now::of(st);
    let ax = Axis::ruler(w, &now);
    Day::get(st, now.day, None).timed.into_iter().filter_map(|p| super::paint::span(&p, &ax).map(|(x, w)| Spot { x, w, plan: p })).collect()
}

/// The spark runs once from now to the next plan each time the blind goes to
/// another notch: how far it is (0-1), and how bright. One clock for all that
/// show it, begun with the move, so the bar's and the blind's go side by side.
/// (It sets off as the ruler has come out, and is done before the frames are.)
pub fn spark(b: &super::Blind) -> Option<(f32, f32)> {
    const WAIT: f32 = 0.13;
    let t = (b.spark()? - WAIT) / (1.0 - WAIT);
    // (Quick to set off, slow to arrive; and it goes out as it does.)
    (0.0..1.0).contains(&t).then(|| (crate::view::out_cubic(t).min(0.999), (t * 8.0).min((1.0 - t) * 4.0).min(1.0)))
}

/// Which way a press on the handle went.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Way {
    /// Not far enough yet.
    Open,
    /// The thread is held (true: its end went somewhere else, so whatever
    /// shows it is to be drawn again).
    Thread(bool),
    /// It was the blind's all along.
    Blind,
}

/// The pointer has hold of the now line or of the thread's end.
#[derive(Clone, Debug)]
struct Hold {
    x0: f32,
    y0: f32,
    decided: bool,
    /// Where the end was, and is held now, on the axis.
    from: f32,
    x: f32,
    ax: Axis,
    /// The timer as it was: let go of unmoved, or dropped, it still is.
    was: Option<Timer>,
    day: i32,
    /// The minute it was taken hold of (which marks are too soon does not
    /// change while it is held).
    since: i32,
    /// Where it would end (a minute of today); None: no timer.
    to: Option<i32>,
}

/// What is drawn, on its way from what it was.
struct Motion {
    /// The end's column.
    end: Fade<1>,
    /// Whether there is a thread: the minutes, and what makes way for it.
    veil: Fade<1>,
    /// The label right of the end, left of it, left of now.
    sides: [Fade<1>; 3],
    side: usize,
    /// In someone's hand.
    held: Fade<1>,
    to: Option<i32>,
    text: String,
    color: Rgba,
    click: Option<Instant>,
    ripple: Option<Instant>,
    /// When all of it has arrived.
    until: Instant,
}

#[derive(Default)]
pub struct Thread {
    /// Now's column, as last drawn.
    now: i32,
    hold: Option<Hold>,
    motion: Option<Motion>,
}

/// The thread as one frame draws it.
#[derive(Clone, PartialEq, Debug)]
pub struct Look {
    /// Now's column, and the end's.
    now: i32,
    end: f32,
    color: Rgba,
    lifted: bool,
    /// The ripple's column and how strong it is.
    ripple: Option<(f32, f32)>,
    text: String,
    sides: [f32; 3],
    /// How much of it is in someone's hand: only then the bands under the bar
    /// say how long it is too. (At rest it is written once, on the bar, and
    /// what stands in the bands is not covered.)
    held: f32,
    pub veil: f32,
}

/// Minute `m` of day `n`.
pub fn at(n: i32, m: i32) -> i64 {
    let (y, mo, d) = sky::ymd(n);
    crate::when::make(y, mo, d, m / 60) + (m % 60) as i64 * 60
}

/// Where the end goes for a pointer at `x`: held back near the start of a
/// plan (`stops`, sorted), more the nearer it is, and nowhere a leap.
fn felt(x: f32, stops: &[f32], now_x: f32) -> f32 {
    let Some(i) = (0..stops.len()).min_by(|a, b| (x - stops[*a]).abs().total_cmp(&(x - stops[*b]).abs())) else { return x };
    let (s, off) = (stops[i], x - stops[i]);
    let next = if off < 0.0 {
        if i > 0 { (s - stops[i - 1]) / 2.0 } else { s - now_x }
    } else {
        stops.get(i + 1).map_or(f32::MAX, |n| (n - s) / 2.0)
    };
    let room = next.min(FELT);
    if off.abs() >= room { x } else { s + off.signum() * room * (off.abs() / room).powf(STIFF) }
}

/// The minute the end is at with the pointer at `x`: the start of a plan or
/// a mark, whichever is nearest to where it goes; None at now.
fn aim(x: f32, ax: &Axis, plans: &[i32], since: i32, now: i32) -> Option<i32> {
    let mut plans: Vec<i32> = plans.iter().copied().filter(|p| *p >= since + 2 && *p > now).collect();
    plans.sort_unstable();
    plans.dedup();
    let stops: Vec<f32> = plans.iter().map(|p| ax.x(*p as f32)).collect();
    let now_x = ax.x(now as f32);
    let x = felt(x, &stops, now_x).min(ax.end());
    let m = ax.m(x);
    let below = (m / MARK as f32).floor() as i32 * MARK;
    // (Midnight always is one: in its last minutes the day has no other.)
    let marks = [below, below + MARK, (since + SOON + MARK - 1).div_euclid(MARK) * MARK].into_iter().filter(|m| *m >= since + SOON && *m > now && *m < 1440).chain([1440]);
    let far = |m: i32| (ax.x(m as f32) - x).abs();
    let best = plans.iter().copied().chain(marks).min_by(|a, b| far(*a).total_cmp(&far(*b)))?;
    ((x - now_x).abs() >= far(best) && x > now_x).then_some(best)
}

/// The starts of today's plans.
fn starts(st: &State, day: i32) -> Vec<i32> {
    Day::get(st, day, None).timed.iter().map(|p| p.from).collect()
}

fn col(ax: &Axis, m: f32) -> i32 {
    (g4(ax.x(m)) / PIT) as i32
}

/// The minute of today a timer ends, or midnight if it is not today.
fn minute_of(end: i64, now: &Now) -> f32 {
    match sky::day_of(end) - now.day {
        d if d > 0 => 1440.0,
        0 => (sky::minute(end) as f32 + end.rem_euclid(60) as f32 / 60.0).max(now.min as f32),
        _ => now.min as f32,
    }
}

/// Takes hold at (x, y) of a surface `w` wide, if that is on the thread's
/// end, or without a timer on the now line. (With one, the now line is not
/// a handle: nothing starts over by accident.)
pub fn grab(st: &mut State, x: f32, y: f32, w: f32) -> bool {
    let now = Now::of(st);
    let ax = Axis::ruler(w, &now);
    if !on_handle(st, x, w) {
        return false;
    }
    let was = st.timer.current.clone();
    let from = ax.x(was.as_ref().map_or(now.min as f32, |t| minute_of(t.end, &now)));
    st.blind.thread.hold = Some(Hold { x0: x, y0: y, decided: false, from, x: from, ax, was, day: now.day, since: now.min, to: None });
    true
}

pub fn on_handle(st: &State, x: f32, w: f32) -> bool {
    handle(st, w).is_some_and(|c| (x - c).abs() <= GRIP)
}

/// Where it is taken hold of (its middle).
pub fn handle(st: &State, w: f32) -> Option<f32> {
    let now = Now::of(st);
    let ax = Axis::ruler(w, &now);
    let c = match &st.timer.current {
        Some(t) => col(&ax, minute_of(t.end, &now)).max(col(&ax, now.min as f32) + 1),
        None => col(&ax, now.min as f32),
    };
    Some(c as f32 * PIT + 2.5)
}

/// The pointer moved with the handle pressed.
pub fn pull(st: &mut State, x: f32, y: f32) -> Way {
    let Some(h) = st.blind.thread.hold.as_mut() else { return Way::Blind };
    let (dx, dy) = (x - h.x0, y - h.y0);
    if !h.decided {
        if dy.abs() >= DECIDE && dx.abs() <= dy.abs() {
            st.blind.thread.hold = None;
            return Way::Blind;
        }
        if dx.abs() < if h.was.is_some() { DECIDE } else { MEANT } {
            return Way::Open;
        }
        h.decided = true;
    }
    h.x = h.from + dx;
    let was = h.to;
    reach(st);
    Way::Thread(st.blind.thread.hold.as_ref().map_or(true, |h| h.to != was))
}

/// Where the end that is held goes, by what the day is like now. False if
/// there is nothing to hold any more: another day, or the timer was changed
/// by something else.
fn reach(st: &mut State) -> bool {
    let now = Now::of(st);
    let Some(h) = &st.blind.thread.hold else { return true };
    if h.day != now.day || h.was != st.timer.current {
        st.blind.thread.hold = None;
        return false;
    }
    let to = aim(h.x, &h.ax, &starts(st, now.day), h.since, now.min);
    if let Some(h) = st.blind.thread.hold.as_mut() {
        h.to = to;
    }
    true
}

/// Let go. True if the thread was held: the timer runs until where its end
/// is, or is none. (Without a real pull it is a click on what is there.)
pub fn release(st: &mut State, now: Instant) -> bool {
    if !st.blind.thread.held() {
        st.blind.thread.hold = None;
        return false;
    }
    if reach(st) {
        if let Some(h) = st.blind.thread.hold.take() {
            let end = h.end();
            timer::until(st, end);
            if let (Some(m), Some(_)) = (st.blind.thread.motion.as_mut(), end) {
                m.ripple = Some(now);
                m.until = m.until.max(now + Duration::from_millis(RIPPLE_MS));
            }
        }
    }
    true
}

impl Hold {
    /// When the timer would end. (One that ends another day is pulled along
    /// from midnight: not moved from there, or on, it stays as it was.)
    fn end(&self) -> Option<i64> {
        let kept = self.was.as_ref().filter(|t| self.to == Some(1440) && self.x >= self.from && sky::day_of(t.end) > self.day);
        kept.map(|t| t.end).or(self.to.map(|m| at(self.day, m)))
    }
}

impl Thread {
    /// The end is in someone's hand.
    pub fn held(&self) -> bool {
        self.hold.as_ref().is_some_and(|h| h.decided)
    }

    /// Never mind: the timer is as it was. True if the thread was held.
    pub fn drop(&mut self) -> bool {
        self.hold.take().is_some_and(|h| h.decided)
    }

    /// This timer's end is being moved: it does not ring until that is done.
    pub fn moves(&self, t: &Timer) -> bool {
        self.hold.as_ref().is_some_and(|h| h.decided && h.was.as_ref() == Some(t))
    }

    /// From where to where on the axis the end with its label, and the
    /// ripple, fly while they do (the flicker checker is told: what they
    /// pass is there again).
    pub fn flying(&self, now: Instant) -> impl Iterator<Item = (f32, f32)> {
        let (m, d) = (self.motion.as_ref(), Duration::from_millis(17));
        let end = m.filter(|m| m.end.busy(now)).map(|m| {
            let (end, lw) = (m.end.get(now)[0] * PIT, led_text_w(&m.text));
            ((end - 24.0 - lw).max(0.0), end + GAP + lw + 12.0)
        });
        let wave = m.and_then(|m| {
            let (k, end) = (now.saturating_duration_since(m.ripple?).as_secs_f32() / RIPPLE_MS as f32 * 1000.0, m.end.get(now)[0]);
            let at = (end + (self.now as f32 - end) * k) * PIT;
            (m.ripple? + Duration::from_millis(RIPPLE_MS) + d > now).then_some(((at - 24.0).max(0.0), at + 28.0))
        });
        end.into_iter().chain(wave)
    }

    /// Frames wanted (and one after the last, at rest).
    pub fn busy(&self, now: Instant) -> bool {
        self.motion.as_ref().is_some_and(|m| now < m.until + Duration::from_millis(20))
    }
}

/// The thread for a surface `w` wide at this moment: sent on its way to
/// where the timer, or the hand on it, has it. None if there is none.
pub fn look(st: &mut State, w: f32, t: Instant) -> Option<Look> {
    reach(st);
    let now = Now::of(st);
    let ax = Axis::ruler(w, &now);
    let here = col(&ax, now.min as f32);
    st.blind.thread.now = here;
    let th = &st.blind.thread;
    let held = th.held();
    // Where it ends, in columns, in minutes, and the time itself.
    let running = st.timer.current.as_ref();
    let aim = match th.hold.as_ref().filter(|h| h.decided) {
        Some(h) => h.to.zip(h.end()).map(|(m, end)| (m as f32, end)),
        None => running.map(|t| (minute_of(t.end, &now), t.end)),
    };
    let to = aim.map(|(m, _)| col(&ax, m).max(here + 1));
    let text = aim.map(|(m, end)| {
        // The start of a plan, or hours away: the time it is. Else what is left.
        let left = ((end - now.t).max(0) + 59) / 60;
        if left > 99 || end.rem_euclid(60) == 0 && m < 1440.0 && starts(st, now.day).contains(&(m as i32)) { sky::tclock(sky::minute(end)) } else { format!("{left}M") }
    });
    let color = running.map(|t| t.color()).or(held.then_some(PEACH));
    let side = |to: i32, text: &str, was: usize| {
        let lw = led_text_w(text);
        let x = to as f32 * PIT;
        // (Back only with room to spare: it does not go to and fro.)
        let spare = |k: usize| if was == k { 0.0 } else { 16.0 };
        if x + GAP + lw + spare(0) <= ax.end() + 2.0 * PIT {
            0
        } else if x - 14.0 - lw - spare(1) >= here as f32 * PIT + 16.0 {
            1
        } else {
            2
        }
    };
    let m = match st.blind.thread.motion.as_mut() {
        Some(m) => m,
        None => {
            // The blind has just come down: what runs is there already.
            let k = side(to.unwrap_or(here), text.as_deref().unwrap_or(""), 3);
            let lit = if to.is_some() { 1.0 } else { 0.0 };
            st.blind.thread.motion.insert(Motion {
                end: Fade::at([to.unwrap_or(here) as f32], t),
                veil: Fade::at([lit], t),
                sides: std::array::from_fn(|i| Fade::at([if i == k { 1.0 } else { 0.0 }], t)),
                side: k,
                held: Fade::at([if held { 1.0 } else { 0.0 }], t),
                to,
                text: String::new(),
                color: PEACH,
                click: None,
                ripple: None,
                until: t,
            })
        }
    };
    let mut wait = |ms: u32| m.until = m.until.max(t + Duration::from_millis(ms as u64));
    m.held.send([if held { 1.0 } else { 0.0 }], t, 0, SIDE_MS);
    if m.held.busy(t) {
        wait(SIDE_MS);
    }
    if to != m.to {
        let ms = match to {
            _ if held && to.is_some() => STEP_MS,
            Some(_) => PAY_MS,
            None => REEL_MS,
        };
        if m.to.is_none() && !m.end.busy(t) {
            m.end = Fade::at([here as f32], t);
        }
        m.end.send([to.unwrap_or(here) as f32], t, 0, ms);
        m.veil.send([if to.is_some() { 1.0 } else { 0.0 }], t, 0, if to.is_some() { SIDE_MS } else { REEL_MS });
        wait(ms.max(SIDE_MS));
        if held && to.is_some() {
            m.click = Some(t);
            wait(CLICK_MS as u32);
        }
        m.to = to;
    }
    if let (Some(to), Some(text)) = (to, text) {
        let k = side(to, &text, m.side);
        if k != m.side {
            m.side = k;
            let fresh = m.veil.get(t)[0] <= 0.0;
            for (i, s) in m.sides.iter_mut().enumerate() {
                // (One goes before the other comes.)
                if fresh {
                    *s = Fade::at([if i == k { 1.0 } else { 0.0 }], t);
                    continue;
                }
                s.send([if i == k { 1.0 } else { 0.0 }], t, if i == k { SIDE_MS / 2 } else { 0 }, SIDE_MS);
            }
            wait(SIDE_MS * 3 / 2);
        }
        m.text = text;
    }
    m.color = color.unwrap_or(m.color);
    let ms = |since: Option<Instant>, of: u64| since.map(|s| t.saturating_duration_since(s).as_secs_f32() * 1000.0 / of as f32).filter(|k| *k < 1.0);
    let (end, veil) = (m.end.get(t)[0], m.veil.get(t)[0]);
    if to.is_none() && veil <= 0.0 {
        return None;
    }
    let ripple = ms(m.ripple, RIPPLE_MS).map(|k| (end + (here as f32 - end) * k, (1.0 - k).sqrt().min(k * 6.0).min(1.0)));
    let sides = std::array::from_fn(|i| m.sides[i].get(t)[0] * veil);
    Some(Look { now: here, end, color: m.color, lifted: ms(m.click, CLICK_MS).is_some_and(|k| (0.1..0.8).contains(&k)), ripple, text: m.text.clone(), sides, held: m.held.get(t)[0], veil })
}

impl Look {
    /// All of it as one number.
    pub fn key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let c = self.color;
        let (r, k) = self.ripple.map_or((-1.0, 0.0), |r| r);
        (self.now, self.lifted, &self.text, (c.0, c.1, c.2)).hash(&mut h);
        [self.end, r, k, self.sides[0], self.sides[1], self.sides[2], self.held, self.veil].map(f32::to_bits).hash(&mut h);
        h.finish()
    }

    /// Now's left edge.
    pub fn now_x(&self) -> f32 {
        self.now as f32 * PIT
    }

    /// Where the label is on side `k`, `lw` wide. `left`: how far left of now
    /// what stands there reaches, or, right of now, how far right.
    fn label_x(&self, k: usize, lw: f32, left: f32) -> f32 {
        let end = self.end.round() * PIT + 1.0;
        match k {
            0 if left > self.now_x() => (end + GAP).max(left + GAP - 4.0),
            0 => end + GAP,
            1 => end - 14.0 - lw,
            _ => left.min(self.now_x()) - 14.0 - lw,
        }
    }

    /// From where to where there is any of it (the label left of now, too).
    pub fn reach(&self) -> (f32, f32) {
        let lw = led_text_w(&self.text);
        let x0 = if self.sides[2] > 0.0 { self.now_x() - 200.0 - lw } else { self.now_x() };
        // (Past the clock, if that is right of now.)
        (x0.max(0.0), (self.end * PIT).max(self.now_x() + 132.0) + GAP + lw + 24.0)
    }

    /// Drawn along the middle of a band `h` tall; `left`: how far what
    /// stands at now reaches (the clock, on the bar), as `label_x` has it.
    pub fn draw(&self, pm: &mut Canvas, h: f32, left: f32) {
        let mid = (h / 2.0 / PIT).floor() * PIT + 1.0;
        let (c0, c1) = (self.now + 1, self.end.ceil() as i32);
        // How far each dot is there: the last one as the end gets to it.
        let there = |c: i32| (self.end - c as f32 + 1.0).clamp(0.0, 1.0);
        let end_at = |c: i32| (1.0 - (self.end - c as f32).abs()).max(0.0) * (self.end - self.now as f32).clamp(0.0, 1.0);
        // Plans go under it: a dark bed, so it is one line all along.
        if c1 >= c0 {
            let x1 = (self.end + 1.0) * PIT;
            crate::ui::draw::fill_rect(pm, c0 as f32 * PIT, mid - 1.0 - PIT, (x1 - c0 as f32 * PIT).max(0.0), 3.0 * PIT + 1.0, BASE.a(0.88 * self.veil));
            fab(pm, c0 as f32 * PIT, mid - 1.0 - PIT, (x1 - c0 as f32 * PIT).max(0.0), 3.0 * PIT + 1.0, TEXT.a(0.07 * self.veil));
        }
        for c in c0..=c1 {
            let x = c as f32 * PIT + 1.0;
            let e = end_at(c);
            let wave = self.ripple.map_or(0.0, |(p, k)| (1.0 - (c as f32 - p).abs() / 2.5).max(0.0) * k);
            let lift = if self.lifted && e > 0.5 { 1.0 } else { 0.0 };
            let ink = mix(self.color, TEXT, 0.6 * wave);
            let a = there(c);
            if a > 0.01 {
                dots_k(pm, &[(x, mid - lift)], DOT, ink.a(a), 2.4, 0.8);
            }
            // The end, a dot more above and below to take hold of; the
            // ripple goes by as wide as that.
            let v = e.max(0.7 * wave * a);
            if v > 0.01 {
                dots(pm, &[(x, mid - PIT - lift), (x, mid + PIT - lift)], DOT, ink.a(v), 0.0, 0);
            }
        }
        let small = h < 32.0;
        let lw = if small { d2w(&self.text) } else { led_text_w(&self.text) };
        let th = if small { D2H } else { 27.0 };
        let ty = ((h - th) / 2.0).round();
        let on_bar = h == crate::bar::STRIP as f32;
        let said = if on_bar { 1.0 } else { self.held };
        for (k, a) in self.sides.into_iter().map(|a| a * said).enumerate().filter(|(_, a)| *a > 0.01) {
            let x = self.label_x(k, lw, left);
            // (Clear of the hours ticked along the foot.)
            let (y0, y1) = ((ty - 3.0).max(0.0), (ty + th + 3.0).min(h - PIT));
            if on_bar {
                // (As the clock's, in whole dots: a round one cuts them.)
                let c = ((x - 1.0) / PIT).round() * PIT;
                crate::bar::bed(pm, c, c + ((lw + 1.0) / PIT).ceil() * PIT, h, a);
            } else {
                crate::ui::rrect(pm, x - 7.0, y0, lw + 13.0, y1 - y0, 6.0, BASE.a(0.95 * a));
            }
            if small { d2(pm, x, ty, &self.text, self.color.a(a), 2.0) } else { d3(pm, x, ty, &self.text, self.color.a(a), 3.0) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bar::BarView;
    use crate::blind::view::BlindView;
    use crate::blind::{Blind, DAY, RULER, STRIP, WEEK};
    use crate::shot::flicker::Guard;
    use crate::view::{keys, Cx, Key, Out, Pointer, View, BTN_LEFT};

    const W: f32 = 1920.0;
    const H: f32 = 1080.0;

    /// The bar and the blind as the shell keeps them, a frame at a time.
    struct Rig {
        st: State,
        text: crate::ui::text::Text,
        bar: BarView,
        view: BlindView,
        pm: Canvas,
        face: Canvas,
        t: Instant,
        dirty: bool,
        frames: u32,
        /// The surface the button went down on (it keeps the pointer).
        on_bar: bool,
        down: bool,
    }

    impl Rig {
        fn new(stage: usize) -> Rig {
            let mut st = State::demo();
            crate::calendar::demo(&mut st);
            st.blind.floor = H - crate::bar::STRIP as f32 - 12.0;
            let t = Instant::now();
            let today = Now::of(&st).day;
            st.blind.begin("DEMO", today, None, t);
            st.blind.set_stage(stage, t);
            let mut r = Rig {
                st,
                text: Default::default(),
                bar: BarView::new("DEMO".into()),
                view: BlindView::new("DEMO"),
                pm: Canvas::new(W as u32, crate::bar::HEIGHT).unwrap(),
                face: Canvas::new(W as u32, H as u32 - crate::bar::STRIP).unwrap(),
                t,
                dirty: true,
                frames: 0,
                on_bar: true,
                down: false,
            };
            r.run(150);
            r
        }
        fn cx(&mut self, f: impl FnOnce(&mut BarView, &mut BlindView, &mut Canvas, &mut Canvas, &mut Cx)) {
            let mut out = vec![];
            let mut cx = Cx { st: &mut self.st, text: &mut self.text, out: &mut out, now: self.t, screen_w: W, screen_h: H };
            f(&mut self.bar, &mut self.view, &mut self.pm, &mut self.face, &mut cx);
            for o in out {
                match o {
                    Out::Panel(p, _) if p == "Clock" => self.st.blind.set_stage(if self.st.blind.stage > 0 { 0 } else { RULER }, self.t),
                    _ => {}
                }
                self.dirty = true;
            }
        }
        fn frame(&mut self) {
            self.t += Duration::from_micros(16_667);
            let (t, d) = (self.t, std::mem::take(&mut self.dirty));
            let mut n = 0;
            self.cx(|bar, view, pm, face, cx| {
                if d || cx.st.blind.bar_busy(t) || bar.animating(t) {
                    pm.clear();
                    bar.draw(cx, pm);
                    n += 1;
                }
                if d || cx.st.blind.busy(t) || view.animating(t) {
                    face.clear();
                    view.draw(cx, face);
                    n += 1;
                }
            });
            self.frames += n;
        }
        fn run(&mut self, n: u32) {
            (0..n).for_each(|_| self.frame());
        }
        /// Frames drawn over the next `n` with nothing done.
        fn drawn(&mut self, n: u32) -> u32 {
            self.dirty = false;
            let had = self.frames;
            self.run(n);
            self.frames - had
        }
        fn send(&mut self, e: Pointer) {
            let on_bar = self.on_bar;
            self.cx(|bar, view, _, _, cx| if on_bar { bar.pointer(cx, &e) } else { view.pointer(cx, &e) });
            self.dirty = true;
        }
        fn press(&mut self, on_bar: bool, x: f32, y: f32) {
            self.on_bar = on_bar;
            self.down = true;
            self.send(Pointer::Motion(x, y));
            self.send(Pointer::Press { x, y, button: BTN_LEFT });
            self.frame();
        }
        fn to(&mut self, x: f32, y: f32) {
            self.send(Pointer::Motion(x, y));
            self.frame();
        }
        fn release(&mut self) {
            self.down = false;
            self.send(Pointer::Release { x: 0.0, y: 0.0, button: BTN_LEFT });
            self.frame();
        }
        fn key(&mut self, code: u32) {
            self.cx(|_, view, _, _, cx| view.key(cx, &Key { code, ch: None, ctrl: false, shift: false, alt: false, logo: false }));
            self.dirty = true;
        }
        fn with_char(&mut self, ch: char) {
            self.cx(|_, view, _, _, cx| view.key(cx, &Key { ch: Some(ch), ..Default::default() }));
            self.dirty = true;
        }
        /// The clock goes on, and the shell's check with it.
        fn later(&mut self, secs: i64) {
            self.st.fixed_now = self.st.fixed_now.map(|t| t + secs);
            if !timer::ring(&mut self.st) {
                let now = crate::when::now(&self.st);
                self.st.bar.timer = self.st.timer.current.as_ref().map(|t| t.look(now));
            }
            self.dirty = true;
        }
        fn plan(&mut self, from: i32, to: i32) {
            let day = Now::of(&self.st).day;
            self.st.calendar.events.push(crate::calendar::Event { cal: 0, start: at(day, from), end: at(day, to), all_day: false, title: "Plan".into(), location: String::new(), ..Default::default() });
            self.st.calendar.events.sort_by_key(|e| (e.start, !e.all_day));
            self.dirty = true;
        }
        fn now_x(&self) -> f32 {
            Axis::ruler(W, &Now::of(&self.st)).x(Now::of(&self.st).min as f32) + 1.0
        }
        /// The minute of today the timer ends.
        fn end(&self) -> Option<i32> {
            self.st.timer.current.as_ref().map(|t| sky::minute(t.end))
        }
        fn look(&mut self) -> Option<Look> {
            look(&mut self.st, W, self.t)
        }
        /// Pulls the now line (or `from`) to where minute `m` is.
        fn pull_to(&mut self, from: f32, m: i32) {
            let (x0, x1) = (from, Axis::ruler(W, &Now::of(&self.st)).x(m as f32) + 1.0);
            self.press(true, x0, 18.0);
            for k in 1..=20 {
                self.to(x0 + (x1 - x0) * k as f32 / 20.0, 18.0);
            }
        }
    }

    /// 4:21 PM; design review at 4:30, dinner at 7:30.
    const NOW: i32 = 16 * 60 + 21;

    fn clock(min: i32) -> Now {
        Now { t: 0, day: 0, min, first: 6 }
    }

    #[test]
    fn the_pull_is_steady_and_passes_every_mark() {
        for (now, plans) in [(3, vec![20, 1170]), (190, vec![]), (NOW, vec![990, 1170]), (NOW, vec![]), (NOW, vec![1003]), (NOW, vec![1001, 1009, 1012, 1040]), (NOW, vec![983, 984, 1439]), (362, vec![363, 368, 720]), (1430, vec![1437]), (1438, vec![])] {
            let ax = Axis::ruler(W, &clock(now));
            let stops: Vec<f32> = plans.iter().filter(|p| **p >= now + 2).map(|p| ax.x(*p as f32)).collect();
            let now_x = ax.x(now as f32);
            let (mut was, mut seen) = (felt(now_x - 20.0, &stops, now_x), vec![]);
            let mut x = now_x - 20.0;
            while x < ax.end() + 40.0 {
                x += 0.1;
                let to = felt(x, &stops, now_x);
                assert!(to >= was - 1e-3 && to - was < 0.1 * STIFF + 0.02, "at {x}: {was} to {to} ({plans:?})");
                was = to;
                let m = aim(x, &ax, &plans, now, now);
                if seen.last() != Some(&m) {
                    seen.push(m);
                }
            }
            // Every mark and every plan once, in order, from now to midnight.
            let mut want: Vec<i32> = (0..=288).map(|k| k * 5).filter(|m| *m >= now + SOON || *m == 1440).chain(plans.iter().copied().filter(|p| *p >= now + 2)).collect();
            want.sort_unstable();
            want.dedup();
            let want: Vec<Option<i32>> = std::iter::once(None).chain(want.into_iter().map(Some)).collect();
            assert_eq!(seen, want, "{now} {plans:?}");
        }
    }

    #[test]
    fn a_plan_holds_the_end() {
        let ax = Axis::ruler(W, &clock(NOW));
        // On a mark or off it, about 10 px on both sides; a mark 3.5.
        for p in [1170, 1173, 1171] {
            let hold = |m: i32| (0..4000).map(|k| 1200.0 + k as f32 * 0.1).filter(|x| aim(*x, &ax, &[p], NOW, NOW) == Some(m)).map(|x| x - ax.x(m as f32)).fold((0.0f32, 0.0f32), |a, d| (a.0.min(d), a.1.max(d)));
            let (a, b) = hold(p);
            assert!((-11.5..-7.5).contains(&a) && (7.5..11.5).contains(&b), "{p}: {a} {b}");
            let (a, b) = hold(1100);
            assert!((a + 3.5).abs() < 0.2 && (b - 3.5).abs() < 0.2, "{a} {b}");
        }
    }

    #[test]
    fn what_is_drawn_follows_without_a_leap() {
        // Out over two plans and back, 4 px a frame: the end goes one way,
        // a few dots at a time (the first ones as it sets off).
        let mut r = Rig::new(RULER);
        let x = r.now_x();
        r.press(true, x, 18.0);
        let mut was = r.look().map_or(278.0, |l| l.end);
        for way in [1.0, -1.0] {
            for k in 0..100 {
                r.to(if way > 0.0 { x + k as f32 * 4.0 } else { x + 400.0 - k as f32 * 4.0 }, 18.0);
                let Some(l) = r.look() else { continue };
                let step = (l.end - was) * way;
                assert!((-0.01..=4.0).contains(&step) || k < 8, "{k}: {was} to {}", l.end);
                was = l.end;
            }
        }
    }

    #[test]
    fn pulled_out_let_go_and_it_runs() {
        let mut r = Rig::new(RULER);
        let x = r.now_x();
        r.pull_to(x, 1100);
        assert!(r.st.timer.current.is_none(), "nothing runs until it is let go of");
        assert_eq!(r.look().unwrap().text, "6:20");
        r.release();
        assert_eq!((r.end(), r.st.blind.stage), (Some(1100), RULER));
        let t = r.st.timer.current.clone().unwrap();
        assert_eq!((t.kind, t.end - t.start), (timer::Kind::Plain, 119 * 60));
        // To the start of a plan, on a mark or not: exactly then, and the time.
        r.plan(1113, 1140);
        for (from, to, says) in [(1100, 1116, "6:33"), (1113, 990, "4:30"), (990, 1026, "44M")] {
            let x = Axis::ruler(W, &clock(NOW)).x(from as f32) + 1.0;
            r.pull_to(x, to);
            assert_eq!(r.look().unwrap().text, says);
            r.release();
        }
        assert_eq!(r.end(), Some(1025));
        assert_eq!(r.st.timer.current.as_ref().unwrap().end % 60, 0);
        // It is the same timer still, not a new one.
        assert_eq!(r.st.timer.current.as_ref().unwrap().start, t.start);
        // Back to now: none.
        let x = Axis::ruler(W, &clock(NOW)).x(1025.0) + 1.0;
        r.pull_to(x, NOW - 3);
        assert!(r.st.timer.current.is_some());
        r.release();
        assert!(r.st.timer.current.is_none() && r.st.bar.timer.is_none());
        r.run(12);
        assert_eq!(r.look(), None);
    }

    #[test]
    fn however_it_was_started_it_says_what_the_clock_says() {
        for words in [vec!["17m", "tea"], vec!["90m"], vec!["pomodoro"], vec!["90s"]] {
            let mut r = Rig::new(RULER);
            timer::command(&mut r.st, &words).unwrap();
            r.dirty = true;
            r.run(15);
            while r.st.timer.current.is_some() && r.st.bar.timer.as_ref().is_some_and(|t| t.color != GREEN) {
                let (l, b) = (r.look().unwrap(), r.st.bar.timer.clone().unwrap());
                let t = r.st.timer.current.clone().unwrap();
                assert_eq!((&l.text, l.color), (&b.text, b.color), "{words:?}");
                assert_eq!(r.st.blind.thread.motion.as_ref().unwrap().to, Some(col(&Axis::ruler(W, &clock(NOW)), minute_of(t.end, &Now::of(&r.st))).max(l.now + 1)));
                r.later(20);
                r.frame();
            }
        }
        // One that is stopped reels in.
        let mut r = Rig::new(DAY);
        timer::command(&mut r.st, &["25m"]).unwrap();
        r.dirty = true;
        r.run(15);
        assert_eq!(r.look().unwrap().text, "25M");
        timer::stop(&mut r.st);
        r.dirty = true;
        r.run(5);
        let l = r.look().unwrap();
        assert!(l.veil < 1.0 && l.veil > 0.0 && l.end < 300.0);
        r.run(10);
        assert_eq!(r.look(), None);
    }

    #[test]
    fn a_click_or_a_pull_down_is_the_blinds() {
        // The same pointer on the now line and well away from it: the same
        // blind, frame by frame.
        let moves: [&[(f32, f32)]; 4] = [&[], &[(1.0, 3.0), (2.0, 4.0)], &[(1.0, 5.0), (3.0, 20.0), (4.0, 90.0), (60.0, 200.0), (300.0, 260.0)], &[(5.0, 7.0), (200.0, 7.0), (400.0, 8.0)]];
        for path in moves {
            let hems = |away: f32| {
                let mut r = Rig::new(RULER);
                let x = r.now_x() + away;
                r.press(true, x, 18.0);
                let mut v = vec![];
                for (dx, dy) in path {
                    r.to(x + dx, 18.0 + dy);
                    v.push(r.st.blind.hem);
                }
                r.release();
                assert!(r.st.timer.current.is_none() && r.st.blind.thread.hold.is_none());
                for _ in 0..90 {
                    r.frame();
                    v.push(r.st.blind.hem);
                }
                (v, r.st.blind.stage)
            };
            let (a, b) = (hems(0.0), hems(200.0));
            assert_eq!(a.1, b.1, "{path:?}");
            assert!(a.0.iter().zip(&b.0).all(|(a, b)| (a - b).abs() < 0.01), "{path:?}");
        }
    }

    /// A click on the now line that slips a little to the side is a click: the
    /// blind goes up and no timer starts.
    #[test]
    fn a_slip_is_a_click() {
        for slip in [0.0, 3.0, 7.0, 12.0, MEANT - 0.5, -9.0] {
            let mut r = Rig::new(RULER);
            let x = r.now_x();
            r.press(true, x, 18.0);
            for k in 1..=4 {
                r.to(x + slip * k as f32 / 4.0, 18.0);
                assert!(r.look().is_none(), "{slip}");
            }
            r.release();
            assert_eq!((r.end(), r.st.blind.stage), (None, 0), "{slip}");
        }
        // One that is there is moved from its first few pixels, as ever.
        let mut r = Rig::new(RULER);
        let end = at(Now::of(&r.st).day, 1200);
        timer::until(&mut r.st, Some(end));
        r.dirty = true;
        r.run(20);
        let x = Axis::ruler(W, &clock(NOW)).x(1200.0) + 1.0;
        r.press(true, x, 18.0);
        r.to(x + 8.0, 18.0);
        assert!(r.st.blind.thread.held());
        r.release();
        assert_eq!((r.end(), r.st.blind.stage), (Some(1205), RULER));
    }

    /// Along the hours is not a click on them, however it ends.
    #[test]
    fn a_drag_along_the_hours_does_not_close() {
        let mut r = Rig::new(RULER);
        let x = r.now_x() + 250.0;
        r.press(true, x, 18.0);
        for k in 0..10 {
            r.to(x + k as f32 * 9.0, 19.0);
        }
        r.release();
        r.run(60);
        assert_eq!((r.st.blind.stage, r.end()), (RULER, None));
        assert!((r.st.blind.hem - STRIP).abs() < 0.5);
    }

    #[test]
    fn sideways_first_is_the_threads_to_the_end() {
        let mut r = Rig::new(RULER);
        let x = r.now_x();
        r.press(true, x, 18.0);
        // Not far enough to say: the blind goes with the pointer.
        r.to(x + 2.0, 21.0);
        assert!(r.st.blind.drag.is_some());
        // Nor is a slip of a few marks: there is no timer yet.
        r.to(x + 7.0, 22.0);
        r.to(x + MEANT - 1.0, 21.0);
        assert!(r.st.blind.drag.is_some() && r.look().is_none());
        r.to(x + MEANT, 22.0);
        assert!(r.st.blind.drag.is_none() && r.st.blind.thread.held());
        for y in [60.0, 200.0, 700.0] {
            r.to(x + 100.0, y);
            r.run(10);
        }
        assert!((r.st.blind.hem - STRIP).abs() < 0.5);
        r.release();
        assert_eq!((r.st.blind.stage, r.end()), (RULER, Some(1050)));
    }

    #[test]
    fn on_the_blind_too() {
        for (stage, y) in [(DAY, 256.0), (WEEK, 256.0)] {
            let mut r = Rig::new(stage);
            let x = r.now_x();
            r.press(false, x, y);
            for k in 0..30 {
                r.to(x + k as f32 * 4.0, y + 3.0);
            }
            assert_eq!(r.look().unwrap().text, "84M");
            r.release();
            assert_eq!((r.end(), r.st.blind.stage), (Some(1065), stage));
            // Its end, a click: what a click there does.
            let x = Axis::ruler(W, &clock(NOW)).x(1065.0) + 1.0;
            r.press(false, x, y);
            assert_eq!(r.st.blind.stage, stage);
            r.release();
            assert_eq!((r.end(), r.st.blind.stage), (Some(1065), WEEK));
        }
        // Dropped in mid-pull (Esc), what lies under it is not clicked.
        let mut r = Rig::new(WEEK);
        let x = r.now_x();
        r.press(false, x, 256.0);
        r.to(x + 60.0, 256.0);
        r.key(keys::ESC);
        r.to(x + 90.0, 256.0);
        r.release();
        assert_eq!((r.st.blind.stage, r.end()), (0, None));
        // More of the curtain comes down (a key): it is still in hand.
        let mut r = Rig::new(WEEK);
        r.press(false, x, 256.0);
        r.to(x + 60.0, 256.0);
        r.with_char('m');
        r.run(60);
        assert!(r.st.blind.thread.held() && r.st.blind.stage == crate::blind::CAL);
        r.release();
        assert!(r.end().is_some());
    }

    /// In hand, a timer or none, from 5:05 to 6:20; `f`, and the pointer goes on and lets go.
    fn midway(timer: bool, f: impl FnOnce(&mut Rig)) -> Rig {
        let mut r = Rig::new(RULER);
        if timer {
            let end = at(Now::of(&r.st).day, 1025);
            timer::until(&mut r.st, Some(end));
            r.dirty = true;
            r.run(20);
        }
        let x = if timer { Axis::ruler(W, &clock(NOW)).x(1025.0) + 1.0 } else { r.now_x() };
        r.pull_to(x, 1100);
        assert!(r.st.blind.thread.held());
        f(&mut r);
        r.frame();
        r.to(Axis::ruler(W, &clock(NOW)).x(1120.0), 18.0);
        r.release();
        r
    }

    #[test]
    fn whatever_comes_between_it_ends_well() {
        for timer in [false, true] {
            let as_it_was = timer.then_some(1025);
            // Escape: the thread is let go of, and the curtain goes.
            let r = midway(timer, |r| r.key(keys::ESC));
            assert_eq!((r.end(), r.st.blind.stage), (as_it_was, 0));
            // The pointer is taken away.
            let r = midway(timer, |r| r.send(Pointer::Leave));
            assert_eq!((r.end(), r.st.blind.stage), (as_it_was, RULER));
            // The blind closes.
            let r = midway(timer, |r| r.st.blind.set_stage(0, r.t));
            assert_eq!((r.end(), r.st.blind.stage), (as_it_was, 0));
            // Midnight goes by.
            let r = midway(timer, |r| r.st.fixed_now = Some(at(Now::of(&r.st).day + 1, 420)));
            assert_eq!(r.st.timer.current.is_some(), timer);
            // The timer is changed by something else: that holds.
            let r = midway(timer, |r| timer::command(&mut r.st, &["10m"]).unwrap());
            assert_eq!(r.end(), Some(NOW + 10));
            // Another button is nothing.
            let r = midway(timer, |r| {
                r.send(Pointer::Press { x: 900.0, y: 18.0, button: 0x111 });
                r.send(Pointer::Release { x: 900.0, y: 18.0, button: 0x111 });
            });
            assert_eq!(r.end(), Some(1120));
        }
        let r = midway(true, |r| timer::stop(&mut r.st));
        assert_eq!(r.end(), None);
        // Plans come and go under it: it is held by those there are.
        let r = midway(false, |r| {
            r.plan(1118, 1150);
            r.frame();
            r.st.calendar.events.retain(|e| e.title == "Plan");
        });
        assert_eq!(r.end(), Some(1118));
        // The minute held to goes by: the next one.
        let mut r = Rig::new(RULER);
        r.st.calendar.events.clear();
        let x = r.now_x();
        r.press(true, x, 18.0);
        r.to(x + 24.0, 18.0);
        // (Once it is one it may be as short as one likes.)
        r.to(x + 7.0, 18.0);
        assert_eq!(r.look().unwrap().text, "4M");
        r.later(6 * 60);
        r.frame();
        r.run(20);
        assert_eq!(r.look(), None);
        r.release();
        assert_eq!(r.end(), None);
    }

    #[test]
    fn it_does_not_ring_in_the_hand() {
        for esc in [false, true] {
            let mut r = midway(true, |r| {
                r.later(45 * 60);
                assert!(r.st.timer.current.is_some() && r.st.blind.thread.held());
                if esc {
                    r.key(keys::ESC);
                }
            });
            if esc {
                // As it was: over, so it rings now.
                assert_eq!(r.end(), Some(1025));
                r.later(0);
                assert!(r.st.timer.current.is_none() && r.st.timer.flash.is_some());
            } else {
                r.later(0);
                assert_eq!(r.end(), Some(1120));
                assert!(r.st.timer.flash.is_none());
            }
        }
        // Only taken hold of, it rings; and that press is a click no more on it.
        let mut r = Rig::new(RULER);
        let end = at(Now::of(&r.st).day, 1025);
        timer::until(&mut r.st, Some(end));
        r.press(true, Axis::ruler(W, &clock(NOW)).x(1025.0) + 1.0, 18.0);
        r.later(45 * 60);
        assert!(r.st.timer.current.is_none());
        r.to(1300.0, 18.0);
        r.release();
        assert_eq!((r.end(), r.st.blind.stage), (None, RULER));
    }

    #[test]
    fn one_that_ends_tomorrow_stays_or_comes_in() {
        let mut r = Rig::new(RULER);
        timer::command(&mut r.st, &["10h"]).unwrap();
        r.dirty = true;
        r.run(20);
        let end = r.st.timer.current.as_ref().unwrap().end;
        assert_eq!(r.look().unwrap().text, "2:21");
        let x = Axis::ruler(W, &clock(NOW)).end() + 1.0;
        r.press(true, x, 18.0);
        r.to(x + 8.0, 18.0);
        r.to(x + 3.0, 18.0);
        r.release();
        assert_eq!(r.st.timer.current.as_ref().unwrap().end, end);
        r.pull_to(x, 1380);
        r.release();
        assert_eq!(r.end(), Some(1380));
    }

    #[test]
    fn the_label_keeps_clear() {
        // Of the clock at now, and of the bar's icons at its right end.
        let mut r = Rig::new(RULER);
        let day = Now::of(&r.st).day;
        r.st.calendar.events.clear();
        for now in (0..1438).step_by(7) {
            let ax = Axis::ruler(W, &clock(now));
            r.st.fixed_now = Some(at(day, now));
            for end in (now + 2..=1440).step_by(if now > 1200 { 3 } else { 31 }) {
                r.st.timer.current = Some(Timer { start: at(day, now), end: at(day, end), label: String::new(), kind: timer::Kind::Plain, paused: None });
                r.t += Duration::from_secs(1);
                r.look();
                r.t += Duration::from_secs(1);
                let l = r.look().unwrap();
                // (Early in the day the clock is right of now.)
                let at = ax.x(now as f32);
                let (left, right) = crate::bar::clock_at(&ax, at, "12:00");
                let clock = if left > at { right } else { left };
                assert_eq!(l.sides.iter().filter(|a| **a > 0.0).count(), 1);
                let k = l.sides.iter().position(|a| *a > 0.0).unwrap();
                let lw = led_text_w(&l.text);
                let (x0, x1) = (l.label_x(k, lw, clock) - 7.0, l.label_x(k, lw, clock) + lw + 6.0);
                let now_x = l.now_x();
                assert!(x0 > 0.0 && x1 < 1772.0 && (x0 > now_x.max(clock) || x1 <= clock.min(now_x)), "{now} {end}: {x0} {x1} {clock}");
                // Nor over the end of it.
                assert!(x1 < l.end * PIT || x0 > (l.end + 1.0) * PIT);
            }
        }
    }

    #[test]
    fn at_rest_it_draws_nothing() {
        for stage in [RULER, DAY, WEEK] {
            let mut r = Rig::new(stage);
            let x = r.now_x();
            r.pull_to(x, 1100);
            // Held still.
            r.run(10);
            assert_eq!(r.drawn(120), 0);
            r.release();
            r.run(16);
            assert_eq!(r.drawn(120), 0);
            r.key(11);
            r.run(14);
            assert_eq!(r.drawn(120), 0);
        }
    }

    /// Part of the screen, big enough for the checker to see one dot.
    fn big(c: &Canvas, (x0, y0, w, h): (u32, u32, u32, u32)) -> Canvas {
        let src = c.pixmap().unwrap();
        let mut out = tiny_skia::Pixmap::new(w * 4, h * 4).unwrap();
        for y in 0..h * 4 {
            for x in 0..w * 4 {
                out.pixels_mut()[(y * w * 4 + x) as usize] = src.pixel(x0 + x / 4, y0 + y / 4).unwrap();
            }
        }
        Canvas::Cpu(out)
    }

    #[test]
    fn nothing_flickers_under_the_hand() {
        for mut g in Guard::each() {
            let mut b = Guard::default();
            let stage = [RULER, DAY, WEEK][g.dice(3) as usize];
            let mut r = Rig::new(stage);
            let ax = Axis::ruler(W, &clock(NOW));
            let (mut x, mut to, mut next) = (0.0, 0.0, 0);
            for f in 0..420 {
                let mut asked = false;
                let mut finger = false;
                if f >= next && f < 360 {
                    next = f + 1 + g.dice(24);
                    asked = true;
                    match g.dice(10) {
                        0..=6 if !r.down => {
                            x = r.end().map_or(r.now_x(), |m| ax.x(m as f32) + 1.0);
                            to = x + 40.0;
                            let y = [18.0, 18.0, 256.0, 256.0][if g.dice(2) == 0 { 0 } else { stage }];
                            r.on_bar = y == 18.0;
                            r.down = true;
                            r.send(Pointer::Press { x, y, button: BTN_LEFT });
                        }
                        0..=3 => to = ax.x((NOW - 10 + g.dice(280) as i32) as f32),
                        4 | 5 if r.down => {
                            r.send(Pointer::Release { x, y: 0.0, button: BTN_LEFT });
                            r.down = false;
                        }
                        6 if r.st.blind.thread.held() => r.key(keys::ESC),
                        7 => timer::command(&mut r.st, &[["25m", "50m", "pomodoro", "stop"][g.dice(4) as usize]]).unwrap(),
                        8 => r.later(1 + g.dice(50) as i64),
                        9 => {
                            if g.dice(2) == 0 { r.plan(1000 + g.dice(100) as i32, 1120) } else { r.st.calendar.events.retain(|e| e.title != "Plan") }
                        }
                        _ => {}
                    }
                    r.st.timer.flash = None;
                    r.dirty = true;
                }
                if r.down && (x - to).abs() > 0.5 {
                    x += (to - x).clamp(-24.0, 24.0);
                    let y = if r.on_bar { 18.0 } else { [0.0, 0.0, 256.0, 256.0][stage] };
                    r.send(Pointer::Motion(x, y));
                    finger = true;
                }
                r.frame();
                if r.st.blind.stage != stage {
                    break;
                }
                for (a, z) in r.st.blind.thread.flying(r.t) {
                    let at = |x: f32| ((x - 1000.0).clamp(0.0, 500.0) * 4.0) as usize;
                    g.flies((at(a), 0, at(z) - at(a), 160));
                    b.flies((at(a), 0, at(z) - at(a), 256));
                }
                // The label itself stays while there is a thread: one side's
                // goes only as another's comes.
                if let Some(l) = r.look() {
                    let lit: f32 = l.sides.iter().sum();
                    assert!(lit >= 0.45 * l.veil, "{l:?}");
                }
                let (bar, face) = (&r.pm, &r.face);
                g.finger = finger;
                b.finger = finger;
                g.look(&big(bar, (1000, 0, 500, 40)), "thread-bar", &r.bar, &[], asked);
                let y = 224;
                if stage != RULER {
                    b.look(&big(face, (1000, y, 500, 64)), "thread-face", &r.view, &[], asked);
                }
            }
        }
    }

    #[test]
    fn the_blind_forgets_it_with_the_rest() {
        let mut r = midway(false, |_| {});
        r.st.blind.set_stage(0, r.t);
        r.run(120);
        assert!(r.st.blind.gone());
        r.st.blind.reset();
        assert!(r.st.blind.thread.motion.is_none() && r.end() == Some(1120));
        // (Down again, it is there from the first frame.)
        let today = Now::of(&r.st).day;
        let b = &mut r.st.blind;
        *b = Blind { floor: b.floor, ..Default::default() };
        b.begin("DEMO", today, None, r.t);
        assert_eq!(r.look().map(|l| (l.veil, l.text)), Some((1.0, "6:40".into())));
    }
}
