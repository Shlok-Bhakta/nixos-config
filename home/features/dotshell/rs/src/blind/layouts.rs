// The curtain's pictures, each drawn once into a layer and kept until what it
// shows changes (a fetch, the minute, a tick): the ruler the bar becomes, the
// hours' names, today, a row for every other day, the little month. (The
// column with the chosen day is column.rs.) A picture knows nothing of where
// on the cloth it is laid (cloth.rs, view.rs).
//
// Light is dots, words are words: plans, rain, the weather and now are on the
// grid; names, times and dates are Space Grotesk.
use super::cloth;
use super::loose::Loose;
use super::names::{self, Name};
use super::paint::*;
use super::sky::{self, Day, Now, Plan, Wx, DAWN, DOWS, MONTHS};
use super::STRIP;
use crate::gfx::Canvas;
use crate::state::State;
use crate::theme::*;
use crate::ui::draw::{dots, fill_rect, Rgba};
use crate::ui::{rrect, rrect_border};
use crate::weather;

/// What a click on the curtain does.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// From the ruler down to today.
    Down,
    /// This day, chosen.
    Day(i32),
    /// The little month, some weeks on or back.
    Month(i32),
    Today,
    /// A call.
    Join(String),
    /// The timer's window.
    Timer,
    /// Something left over: done, or after all not.
    Tick(u64),
}

#[derive(Clone, Debug)]
pub struct Hit {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub act: Act,
}

impl Hit {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

/// What all of them are drawn from.
#[derive(Clone, Copy)]
pub struct Sheet<'a> {
    pub st: &'a State,
    pub now: &'a Now,
    pub ax: &'a Axis,
    pub loose: &'a [Loose],
}

impl Sheet<'_> {
    /// Day n, what comes back every week marked in it.
    pub fn day(&self, n: i32) -> Day {
        Day::get(self.st, n, Some(&self.st.calendar.routine()))
    }
    /// What of it still hangs into today.
    pub fn hangs(&self) -> Vec<u64> {
        self.loose.iter().filter(|l| !l.done).map(|l| l.key).collect()
    }
}

/// The weather's look for a code: its icon rows and colour; at night the
/// moon for a clear sky.
pub fn wx_look(code: i32, night: bool) -> (&'static [&'static str], Rgba) {
    if night && code <= 1 { (crate::art::MOON, LAVENDER) } else { (weather::icon(code), wx_color(code)) }
}

pub fn deg(t: i32) -> String {
    format!("{t}°")
}

/// The cloth's left margin, and its words' usual size.
const EDGE: f32 = 24.0;
const SIZE: f32 = 16.0;

/// The colour of a plan's name.
pub fn ink(t: Told) -> Rgba {
    match t {
        Told::Over => DIM,
        Told::Next => PEACH,
        Told::Due => RED,
        Told::Plain => TEXT,
    }
}

// ---- the ruler: the bar as today ---------------------------------------------------

/// The bar turned into today: its plans lit, rain where it falls, the hours
/// ticked along the foot, and now (the line from now to the next plan is laid
/// over it, view.rs). Clear behind (the bar's own cloth is under it).
pub fn ruler(cv: &mut Canvas, d: &Day, ax: &Axis, now: &Now) {
    let ticks: Vec<(f32, f32)> = (0..=24).map(|h| (g4(ax.x0 + h as f32 * ax.pxh) + 1.0, 33.0)).collect();
    dots(cv, &ticks, 2.4, FAINT, 0.0, 0);
    falls(cv, d, ax, PIT, 7, 0.9);
    marks(cv, d, ax, PIT, 7, now, &[]);
    lit(cv, g4(ax.x(now.min as f32)), 0.0, PIT, crate::bar::STRIP as f32, LAVENDER, 0.8);
}

// ---- the hours --------------------------------------------------------------------

/// The strip under the bar: the hours named, for all that hangs below, and by
/// midnight the moon as it is tonight.
pub fn strip(pen: &mut Pen, ax: &Axis, now: &Now) {
    const BASE: f32 = 26.0;
    for (h, x, s) in hours(ax) {
        let c = if h > 24 || h % 3 != 0 { DIM } else { SUBTEXT0 };
        let x = if h == 24 { x - 9.0 } else { x };
        pen.mid(x, BASE, &s, SIZE, c, false);
    }
    let x = ax.night() + 12.0;
    pen.on(|cv| moon(cv, x, BASE - 5.5, 7.0, sky::moon(sky::midnight(now.day + 1))));
}

/// The hours that are named, and where their middles are.
fn hours(ax: &Axis) -> Vec<(i32, f32, String)> {
    let all = |h: &i32| ax.pxh >= 26.0 || h % 3 == 0 && *h != 6 || *h == DAWN / 60;
    (DAWN / 60..=DAWN / 60 + 24).filter(all).map(|h| (h, ax.x(h as f32 * 60.0), if h == 12 && ax.pxh < 44.0 { "12".into() } else { sky::hour_name(h) })).collect()
}

/// The moon round (cx, cy): the lit part bright, the rest barely there.
fn moon(cv: &mut Canvas, cx: f32, cy: f32, r: f32, phase: f32) {
    let edge = (phase * std::f32::consts::TAU).cos();
    let n = (r + 1.0) as i32;
    for y in -n..n {
        for x in -n..n {
            let (mut whole, mut lit) = (0, 0);
            for k in 0..16 {
                let (u, v) = ((x as f32 + (k % 4) as f32 * 0.25 + 0.125) / r, (y as f32 + (k / 4) as f32 * 0.25 + 0.125) / r);
                if u * u + v * v <= 1.0 {
                    let t = edge * (1.0 - v * v).sqrt();
                    whole += 1;
                    lit += if phase < 0.5 { u > t } else { u < -t } as i32;
                }
            }
            let (px, py) = (cx.round() + x as f32, cy.round() + y as f32);
            for (n, c) in [(whole, FAINT), (lit, ROSEWATER)] {
                if n > 0 {
                    fill_rect(cv, px, py, 1.0, 1.0, c.a(n as f32 / 16.0));
                }
            }
        }
    }
}

// ---- names under the marks -----------------------------------------------------------

/// A day's names for its line (or lines): what is on all day first.
fn named(s: &Sheet, d: &Day) -> Vec<Name> {
    let (now, hangs) = (s.now, s.hangs());
    let again = d.n == now.day || d.n == now.day + 1 || d.n == now.day - 2;
    // (A trip has its name where it begins; the rest of it is stitched.)
    // (There are stitches for two: a third is named again each day.)
    let more: Vec<u64> = d.all.iter().filter(|p| p.trip()).skip(2).map(super::loose::key).collect();
    let all = d.all.iter().filter(|p| p.first || again || sky::minute(p.start) != 0 || more.contains(&super::loose::key(p)));
    let mut v: Vec<Name> = all
        .map(|p| {
            let c = if hangs.contains(&super::loose::key(p)) { YELLOW } else if d.n < now.day { DIM } else if p.trip() { MAUVE } else { SUBTEXT0 };
            Name { s: p.name(), c, x: s.ax.x0, from: DAWN, to: DAWN, all: true }
        })
        .collect();
    v.extend(d.timed.iter().map(|p| {
        let t = told(p, d.n, now);
        let c = if hangs.contains(&super::loose::key(p)) { YELLOW } else { ink(t) };
        // (Under a diamond, from its left point on.)
        let x = span(p, s.ax).0 - if p.moment() { 2.0 * PIT } else { 0.0 };
        Name { s: p.name(), c, x: x.max(s.ax.x0), from: p.from, to: p.to, all: false }
    }));
    v
}

/// The stitches of a trip beside its days, from y0 to y1; `y`: where that is
/// on the cloth (so they go on evenly from row to row).
fn stitches(cv: &mut Canvas, d: &Day, ax: &Axis, y: f32, (y0, y1): (f32, f32)) {
    for (k, p) in d.all.iter().filter(|p| p.trip()).take(2).enumerate() {
        let x = g4(ax.x0 - 28.0 - k as f32 * 12.0) + 1.0;
        let (a, b) = (if p.first { y0.max(y1 - 36.0) } else { 0.0 }, if p.last { y1 - 8.0 } else { y1 });
        let mut v = vec![];
        let mut r = (a / PIT).ceil() as i32;
        while (r + 1) as f32 * PIT <= b {
            if (r + (y / PIT) as i32).rem_euclid(5) < 3 {
                v.extend([(x, r as f32 * PIT + 1.0), (x + PIT, r as f32 * PIT + 1.0)]);
            }
            r += 1;
        }
        dots(cv, &v, DOT, MAUVE.a(if p.trip() { 1.0 } else { 0.5 }), 0.0, 0);
    }
}

// ---- the other days ----------------------------------------------------------------

/// Where a day's marks are in its row (from its top), and how many rows of dots.
pub const ROWS: usize = 3;
pub fn marks_at(n: i32, now: &Now) -> f32 {
    if n < now.day { 4.0 } else { 8.0 }
}

/// One day as a row, under a seam `gap` tall if a week begins: the gutter (the
/// date, its forecast), its plans as light and their names under them.
/// `at`: where it is on the cloth.
pub fn row(pen: &mut Pen, s: &Sheet, d: &Day, gap: f32, at: f32) {
    let (ax, now) = (s.ax, s.now);
    let past = d.n < now.day;
    let h = if past { cloth::PAST } else { cloth::ROW };
    let my = gap + marks_at(d.n, now);
    pen.on(|cv| {
        if gap > 0.0 {
            let seam: Vec<(f32, f32)> = (0..).map(|k| (EDGE + k as f32 * 8.0 + 1.0, 2.0)).take_while(|p| p.0 < ax.col() - EDGE).collect();
            dots(cv, &seam, 2.0, FAINT, 0.0, 0);
        }
        let hours: Vec<(f32, f32)> = (0..=24).map(|k| (g4(ax.x0 + k as f32 * ax.pxh) + 1.0, my + PIT + 1.0)).collect();
        dots(cv, &hours, 2.0, FAINT.a(0.8), 0.0, 0);
        falls(cv, d, ax, my - PIT, 5, if past { 0.5 } else { 1.0 });
        marks(cv, d, ax, my, ROWS, now, &s.hangs());
        stitches(cv, d, ax, at, (gap, gap + h));
    });
    let base = gap + if past { 32.0 } else { 37.0 };
    if !d.known {
        // Nobody has looked this far: rather that than a free day.
        pen.put(ax.x0, base, "Not loaded yet", SIZE, DIM, false);
    }
    let size = if past { 15.0 } else { SIZE };
    for l in names::lay(pen, named(s, d), size, 1, (ax.x0, ax.end() + 4.0)) {
        names::write(pen, &l, base, 0.0, size, if past { DIM } else { PEACH });
    }
    // The gutter.
    let base = gap + h / 2.0 + 6.0;
    let c = if past { DIM } else if sky::weekend(d.n) { MAUVE } else { TEXT };
    let mut x = EDGE + pen.put(EDGE, base, &label(d.n), 18.0, c, false) + 7.0;
    let (_, m, dd) = sky::ymd(d.n);
    if dd == 1 {
        x += pen.put(x, base, &sky::proper(&MONTHS[m as usize][..3]), 18.0, if past { DIM } else { HIGH }, true) + 7.0;
    }
    if let Some(wx) = d.wx.as_ref().filter(|_| !past) {
        let (rows, c) = wx_look(wx.code, false);
        let (iw, ih) = icon_size(rows, 3.0);
        let right = ax.x0 - 50.0;
        let tw = pen.right(right, base, &deg(wx.hi), SIZE, SUBTEXT0, false);
        let ix = (right - 66.0).min(right - tw - 8.0 - iw);
        if ix >= x {
            pen.on(|cv| {
                wx_icon(cv, ix.round(), (gap + (h - ih) / 2.0).round(), rows, 3.0, c);
            });
        }
    }
}

/// "Wed 30"
pub fn label(n: i32) -> String {
    format!("{} {}", sky::proper(DOWS[sky::wday(n)]), sky::ymd(n).2)
}

// ---- today ---------------------------------------------------------------------

/// Today's band of light in its part of the cloth: from its top, how tall;
/// and the marks in it.
const BAND: (f32, f32) = (8.0, 44.0);
pub const TODAY_MARKS: (f32, usize) = (12.0, 9);
/// The same on the cloth.
pub const DAY_BAND: (f32, f32) = (cloth::TODAY.0 + BAND.0, BAND.1);

/// Today: the date and the weather in the gutter; its hours large with the
/// names under them on two lines; the weather hour by hour, and the
/// temperature as a rising curve.
pub fn today(pen: &mut Pen, s: &Sheet, d: &Day) {
    let (st, ax, now) = (s.st, s.ax, s.now);
    let h = cloth::TODAY.1 - cloth::TODAY.0;
    gutter(pen, s, d);
    let (my, rows) = TODAY_MARKS;
    pen.on(|cv| {
        let edge = |y: f32| (0..=((ax.end() - ax.x0) / PIT) as i32).map(move |k| (ax.x0 + k as f32 * PIT + 1.0, y + 1.0));
        dots(cv, &edge(BAND.0).chain(edge(BAND.0 + BAND.1 - PIT)).collect::<Vec<_>>(), 2.0, FAINT.a(0.8), 0.0, 0);
        falls(cv, d, ax, my, rows as i32, 1.1);
        marks(cv, d, ax, my, rows, now, &[]);
        stitches(cv, d, ax, cloth::TODAY.0, (0.0, h));
    });
    // What the now line keeps clear of.
    let mut words: Vec<[f32; 4]> = vec![];
    const NAMES: (f32, f32, f32) = (74.0, 21.0, 17.0);
    for l in names::lay(pen, named(s, d), NAMES.2, 2, (ax.x0, ax.end() + 4.0)) {
        names::write(pen, &l, NAMES.0, NAMES.1, NAMES.2, PEACH);
        words.push([l.x, NAMES.0 - 15.0, l.x + l.w, NAMES.0 + 5.0 + (l.lines.len() - 1) as f32 * NAMES.1]);
    }
    if d.timed.is_empty() && d.all.is_empty() {
        let s = if st.calendar.shown() { "Nothing planned" } else { "No calendars yet: list them in ~/.config/dotshell/calendars" };
        let w = pen.put(ax.x0, NAMES.0, s, NAMES.2, DIM, false);
        words.push([ax.x0, NAMES.0 - 15.0, ax.x0 + w, NAMES.0 + 5.0]);
    }
    // Every three hours the sky, its temperature, and how likely it is to rain.
    const SKY_Y: f32 = 121.0;
    if let Some(wx) = &d.wx {
        for h in (6..29).step_by(3) {
            let m = h * 60;
            let k = Wx::slot(m);
            let Some(t) = wx.temps[k] else { continue };
            let (rows, c) = wx_look(wx.codes[k].unwrap_or(wx.code), m < d.sun.0 || m > d.sun.1);
            let a = if m + 120 < now.min { 0.5 } else { 1.0 };
            let (iw, ih) = icon_size(rows, 3.0);
            let x = g4(ax.x(m as f32));
            pen.on(|cv| {
                wx_icon(cv, x, (SKY_Y - ih / 2.0).round(), rows, 3.0, c.a(a));
            });
            let mut w = iw + 7.0;
            w += pen.put(x + w, SKY_Y + 6.0, &deg(t.round() as i32), SIZE, SUBTEXT0.a(a), false);
            let chance = format!("{}%", wx.chance[k]);
            if wx.falls_in(k) && w + 6.0 + pen.w(&chance, SIZE, false) + 6.0 < (3.0 * ax.pxh).min(ax.end() - x) {
                w += 6.0;
                w += pen.put(x + w, SKY_Y + 6.0, &chance, SIZE, SKY.a(a), false);
            }
            words.push([x, SKY_Y - 12.0, x + w, SKY_Y + 12.0]);
        }
        pen.on(|cv| curve(cv, wx, ax, now, h - 12.0));
    }
    let nx = g4(ax.x(now.min as f32));
    let line: Vec<(f32, f32)> = (0..((h - 4.0) / PIT) as i32).map(|k| (nx + 1.0, k as f32 * PIT + 1.0)).filter(|p| !words.iter().any(|r| p.0 + 3.0 > r[0] - 5.0 && p.0 < r[2] + 5.0 && p.1 + 3.0 > r[1] - 1.0 && p.1 < r[3])).collect();
    pen.on(|cv| dots(cv, &line, DOT, LAVENDER, 0.0, 0));
}

/// The temperature over the day, standing on `foot`.
fn curve(cv: &mut Canvas, wx: &Wx, ax: &Axis, now: &Now, foot: f32) {
    let (lo, hi) = (wx.lo as f32, (wx.hi as f32).max(wx.lo as f32 + 10.0));
    let mut b = Batch::default();
    let mut x = ax.x0;
    while x < ax.end() {
        let m = ax.m(x + 2.0);
        if let Some(t) = wx.at(m) {
            let f = ((t - lo) / (hi - lo)).clamp(0.0, 1.0);
            let n = 1 + (f * 6.0).round() as i32;
            let c = mix(BLUE, FLAMINGO, f);
            let k = if (m as i32) < now.min { 0.5 } else { 1.0 };
            for r in 0..n {
                b.add(x + 2.5, foot + 2.5 - r as f32 * PIT, c.a(if r == n - 1 { 1.0 } else { 0.26 } * k), 0.0);
            }
        }
        x += PIT;
    }
    b.draw(cv);
}

/// Today's date, and the weather now and today.
fn gutter(pen: &mut Pen, s: &Sheet, d: &Day) {
    let (st, now) = (s.st, s.now);
    let room = s.ax.x0 - 34.0 - EDGE;
    pen.put(EDGE, 36.0, &label(d.n), 28.0, HIGH, true);
    let (sr, ss) = d.sun;
    let ready = st.weather.ready(now.t);
    let wall = now.min % 1440;
    let night = wall < sr || wall > ss;
    if !ready && d.wx.is_none() {
        let s = if st.weather.status == weather::Status::Failed { "No connection" } else { "No forecast" };
        pen.put(EDGE, 70.0, s, SIZE, DIM, false);
    } else {
        // Now's sky by now's temperature; the day's high and low below.
        let code = if ready { st.weather.code_now(now.t) } else { d.wx.as_ref().map_or(3, |w| w.code) };
        let (rows, c) = wx_look(code, night && ready);
        let (iw, ih) = icon_size(rows, 3.0);
        pen.on(|cv| {
            wx_icon(cv, EDGE, (62.0 - ih / 2.0).round(), rows, 3.0, c);
        });
        let t = if ready { st.weather.now_temp(now.t) } else { d.wx.as_ref().map_or(0, |w| w.hi) };
        let x = EDGE + iw + 10.0;
        let x = x + pen.put(x, 70.0, &deg(t), 22.0, HIGH, false) + 8.0;
        let word = sky::proper(weather::word(code));
        if x + pen.w(&word, SIZE, false) <= EDGE + room {
            pen.put(x, 69.0, &word, SIZE, SUBTEXT0, false);
        }
    }
    let mut y = 98.0;
    if let Some(wx) = &d.wx {
        let w = pen.put(EDGE, y, &deg(wx.hi), SIZE, SUBTEXT0, false);
        pen.put(EDGE + w + 9.0, y, &deg(wx.lo), SIZE, DIM, false);
        y += 26.0;
        if let Some(says) = sky::rain(wx, Wx::slot(now.min)).and_then(|r| r.into_iter().find(|s| pen.w(s, SIZE, false) <= room)) {
            pen.put(EDGE, y, &says, SIZE, SKY, false);
            y += 26.0;
        }
    }
    let sun = if now.min < sr { format!("Sunrise {}", sky::tclock(sr)) } else if now.min < ss { format!("Sunset {}", sky::tclock(ss)) } else { format!("Sunrise {}", sky::tclock(sky::sun(st, d.n + 1).0)) };
    pen.put(EDGE, y, &sun, SIZE, YELLOW.a(0.85), false);
}

/// What is left undone, hanging from its day into today: `ys`, where on the
/// cloth its days are; a picture of the strip of gutter it is in, STRIP at
/// its top, to today's date.
pub const THREAD_W: f32 = 20.0;
pub const THREAD_H: f32 = cloth::TODAY.0 + 44.0 - STRIP;
pub fn thread(cv: &mut Canvas, ys: &[f32]) {
    let Some(top) = ys.first().map(|y| y - STRIP) else { return };
    let foot = THREAD_H - 16.0;
    let sway = |y: f32| 8.5 + (y / 13.0).sin() * 2.5;
    let mut v = vec![];
    let mut y = top;
    while y < foot {
        v.push((sway(y), y));
        y += 5.0;
    }
    // Its end curls up; and a knot at each day it holds something from.
    v.extend([(-4.0, 1.0), (-7.0, 6.0), (-4.0, 10.0), (1.0, 8.0), (3.0, 3.0)].map(|(x, dy)| (sway(foot) + x, foot + dy)));
    dots(cv, &v, 2.8, YELLOW, 0.0, 0);
    let knots: Vec<(f32, f32)> = ys.iter().map(|y| (sway(y - STRIP) - 1.0, y - STRIP - 1.0)).collect();
    dots(cv, &knots, 5.0, YELLOW, 0.0, 0);
}

// ---- under the pointer -----------------------------------------------------------------

/// The plan at x, `y` px down from the marks' top: which of the day's.
pub fn plan_at(d: &Day, ax: &Axis, rows: usize, x: f32, y: f32) -> Option<usize> {
    if y < -PIT || y >= (rows + 1) as f32 * PIT {
        return None;
    }
    let near = |v: f32, a: f32, b: f32| if v < a { a - v } else if v > b { v - b } else { 0.0 };
    let all = d.timed.iter().zip(lanes(d, ax, most(rows))).enumerate();
    all.filter_map(|(k, (p, l))| {
        let (px, pw) = span(p, ax);
        let (a, b) = lane_rows(0.0, rows as f32, l);
        // (Something due reaches two dots to either side.)
        let out = if p.moment() { 2.0 * PIT } else { 0.0 };
        let off = near(x, px - out, px + pw + out);
        // (The narrow ones are easier to hit than they look.)
        (off <= 5.0).then_some((k, off * 4.0 + near(y, a * PIT, b * PIT)))
    })
    .min_by(|a, b| a.1.total_cmp(&b.1))
    .map(|b| b.0)
}

/// When plan p of day n is: "5:30 to 7 PM", "Due 11:59 PM", "Until 4 PM".
pub fn when(p: &Plan, n: i32) -> String {
    let (a, b) = (sky::minute(p.start), sky::minute(p.end));
    if p.moment() {
        format!("Due {}", sky::oclock(a))
    } else if !p.first {
        format!("Until {}", sky::ends(p, n))
    } else if p.last {
        sky::from_to(a, b)
    } else {
        format!("{} to {}", sky::oclock(a), sky::ends(p, n))
    }
}

/// A plate for the plan under the pointer: its name, and when it is.
pub const PLATE_H: f32 = 32.0;
pub fn plate_w(pen: &mut Pen, (name, time): &(String, String)) -> f32 {
    pen.w(name, SIZE, false) + 10.0 + pen.w(time, SIZE, false) + 24.0
}

pub fn plate(pen: &mut Pen, (name, time): &(String, String), w: f32) {
    pen.on(|cv| {
        rrect(cv, 0.0, 0.0, w, PLATE_H, 8.0, Rgba::hex(0x32334a));
        rrect_border(cv, 0.0, 0.0, w, PLATE_H, 8.0, Rgba::hex(0x4a4c64));
    });
    let x = 12.0 + pen.put(12.0, 21.0, name, SIZE, HIGH, false) + 10.0;
    pen.put(x, 21.0, time, SIZE, SUBTEXT0, false);
}

// ---- the little month -----------------------------------------------------------------

/// How tall it is: its name, the days' letters, five weeks.
pub const MONTH_H: f32 = 232.0;

/// Five weeks from Monday `from` on, at the column's foot: every day with a
/// dot for each plan, today peach, the chosen one on a block. For finding a
/// date and going far.
/// (The block is a picture of its own, `block`: another day chosen draws no
/// month afresh.)
pub fn month(pen: &mut Pen, s: &Sheet, from: i32) -> Vec<Hit> {
    let (st, now) = (s.st, s.now);
    let w = pen.cv.as_ref().map_or(0.0, |c| c.width() as f32);
    let (x0, x1) = (24.0, w - 28.0);
    let cw = (x1 - x0) / 7.0;
    let mut hits = vec![];
    pen.on(|cv| dots(cv, &(0..((x1 - x0) / 8.0) as i32).map(|k| (x0 + k as f32 * 8.0, 4.0)).collect::<Vec<_>>(), 2.0, Rgba::hex(0x4a4c64), 0.0, 0));
    // Whose month: that of its middle week.
    let (y, m, _) = sky::ymd(from + 17);
    let name = sky::proper(MONTHS[m as usize]);
    let nw = pen.put(x0, 32.0, &name, 17.0, HIGH, true);
    // (Its name is the way back.)
    hits.push(Hit { x: x0 - 8.0, y: 8.0, w: nw + 60.0, h: 34.0, act: Act::Today });
    if y != sky::ymd(now.day).0 {
        pen.put(x0 + nw + 8.0, 32.0, &y.to_string(), 17.0, DIM, false);
    }
    for (x, by, rows) in [(x1 - 58.0, -1, crate::art::BACK), (x1 - 18.0, 1, NEXT)] {
        pen.on(|cv| {
            wx_icon(cv, x, 16.0, rows, 2.4, SUBTEXT0);
        });
        hits.push(Hit { x: x - 14.0, y: 8.0, w: 38.0, h: 34.0, act: Act::Month(by) });
    }
    for k in 0..7 {
        pen.mid(x0 + (k as f32 + 0.5) * cw, 62.0, &DOWS[k][..1], 15.0, if k > 4 { MAUVE.a(0.8) } else { DIM }, false);
    }
    for k in 0..35 {
        let n = from + k;
        let (x, base) = (x0 + ((k % 7) as f32 + 0.5) * cw, 92.0 + (k / 7) as f32 * 31.0);
        let dd = sky::ymd(n).2;
        let c = if n == now.day { PEACH } else if n < now.day { DIM } else if sky::weekend(n) { MAUVE } else { TEXT };
        pen.mid(x, base, &dd.to_string(), 17.0, c, dd == 1 || n == now.day);
        let busy = Day::get(st, n, None);
        let v: Vec<(f32, f32)> = (0..(busy.timed.len() + busy.all.len()).min(3)).map(|q| (x + 15.0, base - 5.0 - q as f32 * 5.0)).collect();
        pen.on(|cv| dots(cv, &v, 2.2, SUBTEXT0, 0.0, 0));
        hits.push(Hit { x: x - cw / 2.0, y: base - 21.0, w: cw, h: 31.0, act: Act::Day(n) });
    }
    hits
}

/// The chosen day in the little month: its block with the number on it, and
/// where that is in weeks from `from` on, `w` wide.
pub const BLOCK: (f32, f32) = (38.0, 28.0);
pub fn block(pen: &mut Pen, n: i32) {
    pen.on(|cv| rrect(cv, 0.0, 0.0, BLOCK.0, BLOCK.1, 8.0, ROSEWATER));
    pen.mid(BLOCK.0 / 2.0, 20.0, &sky::ymd(n).2.to_string(), 17.0, BASE, true);
}
pub fn block_at(from: i32, n: i32, w: f32) -> Option<(f32, f32)> {
    let k = Some(n - from).filter(|k| (0..35).contains(k))?;
    let cw = (w - 52.0) / 7.0;
    Some(((24.0 + ((k % 7) as f32 + 0.5) * cw - 19.0).round(), 72.0 + (k / 7) as f32 * 31.0))
}

const NEXT: &[&str] = &["#...", ".#..", "..#.", "...#", "..#.", ".#..", "#..."];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::text::Text;

    /// However narrow the screen, no hour's name touches another's, and noon
    /// and midnight are there.
    #[test]
    fn the_hours_keep_apart() {
        let mut t = Text::default();
        let mut pen = Pen::dry(&mut t);
        for w in [1024.0, 1280.0, 1366.0, 1536.0, 1600.0, 1920.0, 2560.0, 3840.0] {
            let v = hours(&Axis::ruler(w));
            let at: Vec<(f32, f32)> = v
                .iter()
                .map(|(h, x, s)| {
                    let sw = pen.w(s, SIZE, false) / 2.0;
                    if *h == 24 { (x - 9.0 - sw, x + 19.0) } else { (x - sw, x + sw) }
                })
                .collect();
            assert!(at.windows(2).all(|p| p[0].1 + 2.0 <= p[1].0), "{w}: {v:?}");
            assert!([5, 12, 24].iter().all(|h| v.iter().any(|o| o.0 == *h)), "{w}: {v:?}");
        }
    }

    #[test]
    fn the_axis_leaves_room_for_the_column() {
        for w in [1024.0, 1280.0, 1366.0, 1536.0, 1920.0, 2560.0, 3440.0, 3840.0] {
            let ax = Axis::ruler(w);
            assert!(ax.x0 % PIT == 0.0 && ax.pxh % PIT == 0.0 && ax.pxh >= 16.0, "{w}: {ax:?}");
            assert!((360.0..800.0).contains(&(w - ax.col())), "{w}: {ax:?}");
            assert_eq!(ax.m(ax.x(777.0)).round(), 777.0);
        }
        assert_eq!(Axis::ruler(1920.0), Axis { x0: 232.0, pxh: 48.0 });
    }
}
