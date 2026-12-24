// The blind's pictures, each drawn once into a layer and kept until what
// it shows changes (a fetch, the minute, the chosen day): the ruler the bar
// becomes, the tags under it, the day, the week, and the calendar's month,
// pocket and the mark joining the chosen day to its pocket. Coordinates are
// the blind's: x across the bar, y down from the bar's foot.
use super::paint::*;
use super::sky::{self, Day, Now, DOWS, MONTHS};
use super::{Blind, STRIP};
use crate::gfx::Canvas;
use crate::state::State;
use crate::theme::*;
use crate::ui::draw::Rgba;
use crate::ui::text::{Style, Text};
use crate::ui::{rrect, rrect_border};
use crate::weather;

/// What a click on a layer does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    /// A day in the month: chosen, or unfolded if it is already.
    Day(i32),
    /// A day elsewhere (the week, the forecast): to the calendar on it.
    Pick(i32),
    Month(i32),
    Today,
    Week,
    Timer(i64),
    Pomo,
    Stop,
    Add,
}

#[derive(Clone, Copy, Debug)]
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

/// One day's row: its slat's top and height.
#[derive(Clone, Copy, Debug)]
pub struct Row {
    pub n: i32,
    pub y: f32,
    pub h: f32,
}

/// A slat's band (the day's hours) inside it: folded, unfolded (names
/// above the band) or a thin pleat.
#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Pleat,
    Fold,
    Open,
}

pub struct Band {
    pub by: f32,
    pub bh: f32,
    r0: f32,
    r1: f32,
    pub mode: Mode,
}

pub fn band(y: f32, h: f32) -> Band {
    if h <= 16.0 {
        Band { by: y, bh: h, r0: 1.0, r1: 2.0, mode: Mode::Pleat }
    } else if h <= 32.0 {
        Band { by: y, bh: 28.0, r0: 1.0, r1: 6.0, mode: Mode::Fold }
    } else {
        Band { by: y + h - 32.0, bh: 28.0, r0: 1.0, r1: 6.0, mode: Mode::Open }
    }
}

/// The weather's look for a code: its icon rows and colour.
fn wx_rows(code: i32) -> &'static [&'static str] {
    weather::icon(code)
}

fn deg(t: i32) -> String {
    format!("{t}°")
}

// ---- the ruler: the bar as today ---------------------------------------------------

/// The bar turned into today: the day's sky with its plans lit, the hours
/// ticked along the foot, and now as a bright column (the line from now to
/// the next plan is laid over it, view.rs). Clear behind (the bar's own cloth, with its
/// weave, is under it); the date and the roll-up mark are the bar's (bar.rs).
pub fn ruler(cv: &mut Canvas, today: &Day, ax: &Axis, now: &Now) {
    let s = crate::bar::STRIP as f32;
    sky_runs(cv, today, ax, 0.0, s, 1.2, now);
    blocks(cv, today, ax, 0.0, 1.0, 8.0, 1.0, now, 0.8);
    let mut b = Batch::default();
    for h in ax.first + 1..24 {
        b.add(g4(ax.x(h as f32 * 60.0)) + 2.5, 34.5, OVERLAY1.a(0.55), 0.0);
    }
    b.draw(cv);
    now_column(cv, ax, now, 0.0, s);
}

/// The two-second answers hanging under the ruler: the weather now left of
/// now, what is next (and how long until it) right of it, a running timer
/// at the far right if there is room (its thread says so too).
pub fn tags(cv: &mut Canvas, st: &State, today: &Day, ax: &Axis, now: &Now) {
    let xn = ax.x(now.min as f32);
    let y = 26.0;
    let w = &st.weather;
    if w.ready(now.t) {
        let rows = wx_rows(w.now_code);
        let s = deg(w.now_temp(now.t));
        let (iw, ih) = icon_size(rows, 2.0);
        let x = (xn - 12.0 - (iw + 8.0 + d2w(&s))).round();
        wx_icon(cv, x, y + ((D2H - ih) / 2.0).round(), rows, 2.0, wx_color(w.now_code), 2.0);
        d2(cv, x + iw + 8.0, y, &s, TEXT, 2.0);
    }
    let x = g4(xn) + 14.0;
    let till = if let Some(p) = today.current(now.min) {
        let lw = d2(cv, x, y, &p.label(), p.color, 2.0) + 12.0;
        lw + d2(cv, x + lw, y, &format!("TILL {}", sky::tshort(p.to)), PEACH, 2.0)
    } else if let Some(p) = today.next(now.min) {
        let lw = d2(cv, x, y, &p.label(), p.color, 2.0) + 12.0;
        lw + d2(cv, x + lw, y, &sky::until(p.from - now.min), PEACH, 2.0)
    } else if st.calendar.shown() {
        d2(cv, x, y, "NOTHING ELSE TODAY", OVERLAY1, 0.0)
    } else {
        0.0
    };
    if let Some(t) = &st.timer.current {
        let s = format!("{} {}", t.name().to_uppercase(), crate::timer::minutes(t.left(now.t)));
        let tx = cv.width() as f32 - 16.0 - d2w(&s);
        if tx >= x + till + 20.0 {
            d2(cv, tx, y, &s, t.color(), 2.0);
        }
    }
}

// ---- the strip, the day ------------------------------------------------------------

/// The strip under the bar: the hours named along the ruler.
fn strip(cv: &mut Canvas, ax: &Axis) {
    let w = cv.width() as f32;
    fab(cv, 0.0, 0.0, w, STRIP, TEXT.a(0.03));
    for h in ax.first..=24 {
        let x = ax.x(h as f32 * 60.0);
        // (NOON says which half it is already, where the hours are narrow.)
        let s = if h == 13 && ax.pxh < 72.0 { "1".into() } else { sky::hour_name(h) };
        let sw = d2w(&s);
        let c = if h % 6 == 0 { SUBTEXT1 } else { SUBTEXT0 };
        d2(cv, (if h == 24 { x - sw } else { x - sw / 2.0 }).round(), 4.0, &s, c.a(if h % 3 == 0 { 1.0 } else { 0.8 }), 0.0);
    }
}

/// Where today's band sits in the day, and how tall.
pub const DAY_BAND: (f32, f32) = (164.0, 56.0);

/// The day: the date and the weather in the gutter, today's hours big with
/// the plans named above them, the weather hour by hour under them, and
/// the timers at the right.
pub fn day(cv: &mut Canvas, st: &State, d: &Day, ax: &Axis, now: &Now) -> Vec<Hit> {
    let w = cv.width() as f32;
    strip(cv, ax);
    let bottom = super::STOPS[super::DAY] + 4.0;
    fab(cv, 0.0, STRIP, w, bottom - STRIP, TEXT.a(0.03));
    let (_, m, dd) = sky::ymd(d.n);
    big(cv, 20.0, 60.0, &format!("{} {dd}", DOWS[sky::wday(d.n)]), TEXT, 3.0);
    d2(cv, 20.0, 102.0, MONTHS[m as usize], SUBTEXT0, 0.0);
    match &d.wx {
        Some(wx) => {
            let rows = wx_rows(wx.code);
            let (iw, _) = wx_icon(cv, 20.0, 144.0 + ((31.0 - icon_size(rows, 3.0).1) / 2.0).round(), rows, 3.0, wx_color(wx.code), 2.0);
            let t = if st.weather.ready(now.t) { st.weather.now_temp(now.t) } else { wx.hi };
            big(cv, 20.0 + iw + 12.0, 144.0, &deg(t), TEXT, 3.0);
            d2(cv, 20.0, 190.0, weather::word(wx.code), if wx.wet() { SKY } else { SUBTEXT1 }, 0.0);
            // High and low as the week's rows have them.
            let w1 = d2(cv, 20.0, 216.0, &deg(wx.hi), TEXT, 0.0);
            d2(cv, 20.0 + w1 + 10.0, 216.0, &deg(wx.lo), SUBTEXT0, 0.0);
        }
        None => {
            d2(cv, 20.0, 150.0, "NO FORECAST", OVERLAY0, 0.0);
        }
    }
    let (sr, ss) = d.sun;
    let sun = if now.min < ss { format!("SUNSET {}", sky::tclock(ss)) } else { format!("SUNRISE {}", sky::tclock(sr)) };
    d2(cv, 20.0, 242.0, &sun, PEACH, 0.0);

    // The band: today's hours, big.
    let (by, bh) = DAY_BAND;
    sky_runs(cv, d, ax, by, bh, 1.0, now);
    let next = d.next(now.min);
    if let Some(p) = next {
        let (xa, xb) = (g4(ax.x(now.min as f32)) + PIT, g4(ax.x(p.from as f32)) - PIT);
        fab(cv, xa, by + PIT, xb - xa, bh - 2.0 * PIT, PEACH.a(0.13));
    }
    if d.wx.as_ref().is_some_and(|w| w.wet()) {
        rain_cells(cv, ax, by, (bh / PIT) as i32);
    }
    blocks(cv, d, ax, by, 1.0, 13.0, 1.0, now, 1.0);
    let mut b = Batch::default();
    for h in ax.first..=24 {
        b.add(g4(ax.x(h as f32 * 60.0)) + 2.5, by + bh + 6.5, OVERLAY1.a(0.55), 0.0);
        if h < 24 {
            b.add(g4(ax.x(h as f32 * 60.0 + 30.0)) + 2.5, by + bh + 6.5, OVERLAY1.a(0.2), 0.0);
        }
    }
    // Names and times above the band, on two levels, each stitched down to its plan.
    let levels = [56.0, 106.0];
    let mut taken: [Vec<(f32, f32)>; 2] = [vec![], vec![]];
    // All day: a lit thread along the band's top and foot, the name at its start.
    for (k, p) in d.all.iter().take(2).enumerate() {
        lit(cv, ax.x0, by + k as f32 * (bh - PIT), ax.end() - ax.x0, PIT, p.color.a(0.6), 0.0);
        let s = p.label();
        let w0 = d2(cv, ax.x0, levels[k], &s, p.color, 2.0);
        d2(cv, ax.x0, levels[k] + 22.0, "ALL DAY", SUBTEXT0, 0.0);
        taken[k].push((ax.x0, ax.x0 + w0.max(d2w("ALL DAY")) + 16.0));
    }
    if d.timed.is_empty() && d.all.is_empty() {
        let s = if st.calendar.shown() { "NOTHING PLANNED TODAY" } else { "NO CALENDARS SET UP" };
        d2(cv, ax.x0, levels[0], s, OVERLAY1, 0.0);
    }
    for p in &d.timed {
        let Some((x, _)) = span(p, ax) else { continue };
        let past = now.past(d.n, p.to);
        let s = p.label();
        let sub = if past || p.place.is_empty() { sky::trange(p) } else { format!("{}  {}", sky::trange(p), p.place.to_uppercase()) };
        let is_next = next.is_some_and(|n| std::ptr::eq(n, p));
        let until = sky::until(p.from - now.min);
        let lw = d2w(&s) + if is_next { 12.0 + d2w(&until) } else { 0.0 };
        let wide = lw.max(d2w(&sub)).min(w - 16.0 - x);
        let Some(k) = (0..2).find(|&k| taken[k].iter().all(|&(u, v)| x + wide + 16.0 <= u || x >= v)) else { continue };
        taken[k].push((x, x + wide + 16.0));
        let al = if past { 0.6 } else { 1.0 };
        let ly = levels[k];
        let w0 = d2(cv, x, ly, &s, p.color.a(al), if past { 0.0 } else { 2.0 });
        if is_next {
            d2(cv, x + w0 + 12.0, ly, &until, PEACH, 2.0);
        }
        d2(cv, x, ly + 25.0, &sub, SUBTEXT1.a(0.85 * al), 0.0);
        let mut yy = ly + 49.0;
        while yy < by - 2.0 {
            b.add(x + 2.5, (yy / PIT).floor() * PIT + 2.5, p.color.a(0.4 * al), 0.0);
            yy += PIT;
        }
    }
    // The weather across the hours: every three hours its sky and
    // temperature, and the temperature as a rising curve of dots.
    if let Some(wx) = &d.wx {
        for h in (ax.first..24).step_by(3) {
            let m = h * 60;
            let x = g4(ax.x(m as f32)) + PIT;
            let night = m < sr || m > ss;
            let rows: &[&str] = if night { crate::art::MOON } else { wx_rows(wx.code) };
            let c = if night { LAVENDER } else { wx_color(wx.code) };
            let al = if d.n == now.day && m + 180 < now.min { 0.65 } else { 1.0 };
            let ih = icon_size(rows, 2.0).1;
            let (iw, _) = wx_icon(cv, x, 238.0 + ((D2H - ih) / 2.0).round(), rows, 2.0, c.a(al), 0.0);
            if let Some(t) = wx.at(m as f32) {
                d2(cv, x + iw + 8.0, 238.0, &deg(t.round() as i32), SUBTEXT1.a(al), 0.0);
            }
        }
        let (lo, hi) = (wx.lo as f32, (wx.hi as f32).max(wx.lo as f32 + 10.0));
        let mut x = ax.x0;
        while x < ax.end() {
            let m = ax.m(x + 2.0);
            if let Some(t) = wx.at(m) {
                let f = ((t - lo) / (hi - lo)).clamp(0.0, 1.0);
                let n = 1 + (f * 7.0).round() as i32;
                let c = mix(BLUE, PEACH, f);
                let k = if d.n == now.day && (m as i32) < now.min { 0.55 } else { 1.0 };
                for r in 0..n {
                    let top = r == n - 1;
                    b.add(x + 2.5, 294.5 - r as f32 * PIT, c.a(if top { 1.0 } else { 0.4 } * k), if top && k == 1.0 { 0.8 } else { 0.0 });
                }
            }
            x += PIT;
        }
    }
    b.draw(cv);
    if d.n == now.day {
        now_column(cv, ax, now, by - PIT, bottom - 4.0);
    }
    timers(cv, st, ax, now)
}

/// A pill: an outlined rounded button with a label in the small font.
fn pill(cv: &mut Canvas, x: f32, y: f32, s: &str, c: Rgba, on: bool) -> f32 {
    pill_w(cv, x, y, d2w(s) + 24.0, s, c, on)
}

/// A pill `w` wide, its label centred.
fn pill_w(cv: &mut Canvas, x: f32, y: f32, w: f32, s: &str, c: Rgba, on: bool) -> f32 {
    rrect(cv, x, y, w, 32.0, 8.0, c.a(if on { 0.16 } else { 0.06 }));
    rrect_border(cv, x, y, w, 32.0, 8.0, c.a(if on { 0.8 } else { 0.45 }));
    d2(cv, (x + (w - d2w(s)) / 2.0).round(), y + 6.0, s, if on { TEXT } else { c }, if on { 2.0 } else { 0.0 });
    w
}

/// The timers, at the day's right end: presets to start one, or the
/// running one in big minutes draining dot by dot, with +5 and stop.
fn timers(cv: &mut Canvas, st: &State, ax: &Axis, now: &Now) -> Vec<Hit> {
    let mut hits = vec![];
    let x = ax.end() + 32.0;
    let mut hit = |x: f32, y: f32, w: f32, act: Act| hits.push(Hit { x, y, w, h: 32.0, act });
    match &st.timer.current {
        None => {
            d2(cv, x, 56.0, "TIMER", SUBTEXT0, 0.0);
            // Two equal columns of presets, POMO across both, and their
            // keys (from any notch) centred under them: the heading has no
            // room for them at the screen's edge.
            let rows: [&[(&str, Act)]; 3] = [&[("5", Act::Timer(300)), ("10", Act::Timer(600))], &[("25", Act::Timer(1500)), ("50", Act::Timer(3000))], &[("POMO", Act::Pomo)]];
            let cw = ["5", "10", "25", "50"].iter().map(|s| d2w(s)).fold(0.0, f32::max) + 24.0;
            let all = 2.0 * cw + 8.0;
            for (i, row) in rows.iter().enumerate() {
                let y = 84.0 + i as f32 * 40.0;
                let pw = if row.len() == 1 { all } else { cw };
                let mut px = x;
                for (s, act) in row.iter() {
                    let c = if *act == Act::Pomo { RED } else { PEACH };
                    pill_w(cv, px, y, pw, s, c, false);
                    hit(px, y, pw, *act);
                    px += pw + 8.0;
                }
            }
            let keys = "1–4 · P";
            d2(cv, (x + (all - d2w(keys)) / 2.0).round(), 206.0, keys, SUBTEXT0, 0.0);
        }
        Some(t) => {
            let c = t.color();
            d2(cv, x, 56.0, &t.name().to_uppercase(), c, 2.0);
            let mins = ((t.left(now.t) + 59) / 60).to_string();
            let bw = big(cv, x, 84.0, &mins, c, 3.0);
            // (Hours of them leave less room for it.)
            if let Some(unit) = ["MIN", "M"].iter().find(|u| x + bw + 8.0 + d2w(u) <= cv.width() as f32 - 12.0) {
                d2(cv, x + bw + 8.0, 95.0, unit, SUBTEXT0, 0.0);
            }
            let n = 12usize;
            let lit_n = t.lit(now.t, n);
            let mut b = Batch::default();
            for i in 0..n {
                b.add(x + i as f32 * PIT + 2.5, 128.5, if i < lit_n { c } else { TEXT.a(0.12) }, 0.0);
            }
            b.draw(cv);
            let pw = pill(cv, x, 140.0, "+5", c, false);
            hit(x, 140.0, pw, Act::Add);
            let sw = pill(cv, x, 180.0, "STOP", OVERLAY1, false);
            hit(x, 180.0, sw, Act::Stop);
            let end = sky::minute(t.end);
            d2(cv, x, 224.0, "ENDS", SUBTEXT0, 0.0);
            d2(cv, x, 250.0, &sky::tclock(end), SUBTEXT0, 0.0);
        }
    }
    hits
}

// ---- slats: the week, the month ----------------------------------------------------

/// The day's label colour: today bright, weekends mauve.
fn day_color(n: i32, now: &Now) -> Rgba {
    if n == now.day { TEXT } else if sky::weekend(n) { MAUVE } else { SUBTEXT0 }
}

pub fn day_label(n: i32) -> String {
    format!("{} {}", DOWS[sky::wday(n)], sky::ymd(n).2)
}

/// One day as a slat: the gutter (the date, its forecast) and the band
/// (its hours: sky, rain, plans). `month`: in the calendar, left of the
/// pocket, with the routine left unnamed.
#[allow(clippy::too_many_arguments)]
pub fn slat(cv: &mut Canvas, d: &Day, y: f32, h: f32, ax: &Axis, now: &Now, month: bool, right: f32) -> Band {
    let b = band(y, h);
    let today = d.n == now.day;
    let dim = if d.n < now.day { 0.55 } else { 1.0 };
    let (x0, x1) = (ax.x0, ax.end());
    fab(cv, 0.0, y, x0 - 8.0, h, TEXT.a(0.03));
    fab(cv, x1 + PIT, y, right - x1 - PIT, h, TEXT.a(0.03));
    sky_runs(cv, d, ax, b.by, b.bh, dim, now);
    let wet = d.wx.as_ref().is_some_and(|w| w.wet());
    if wet && b.mode != Mode::Pleat {
        rain_cells(cv, ax, b.by, 7);
    }
    if let (Some(a), true) = (d.all.first(), b.mode != Mode::Pleat) {
        let c = a.color.a(0.6 * dim);
        if b.mode == Mode::Fold && !(a.first && a.last) {
            // Over several days in the month: one frame round all of them,
            // its top on the first day, its foot on the last, its sides
            // running through (and over a seam between weeks).
            let top = if a.first { b.by } else if sky::wday(d.n) == 0 { y - PIT } else { y };
            let foot = if a.last { b.by + b.bh } else { y + h };
            if a.first {
                lit(cv, x0, b.by, x1 - x0, PIT, c, 0.0);
            }
            if a.last {
                lit(cv, x0, b.by + b.bh - PIT, x1 - x0, PIT, c, 0.0);
            }
            lit(cv, x0, top, PIT, foot - top, c, 0.0);
            lit(cv, x1 - PIT, top, PIT, foot - top, c, 0.0);
        } else {
            lit(cv, x0, b.by, x1 - x0, PIT, c, 0.0);
            lit(cv, x0, b.by + b.bh - PIT, x1 - x0, PIT, c, 0.0);
        }
    }
    if today {
        if let Some(p) = d.next(now.min) {
            let (xa, xb) = (g4(ax.x(now.min as f32)) + PIT, g4(ax.x(p.from as f32)) - PIT);
            fab(cv, xa, b.by + b.r0 * PIT, xb - xa, (b.r1 - b.r0) * PIT, PEACH.a(0.14));
        }
    }
    blocks(cv, d, ax, b.by, b.r0, b.r1, dim, now, if month && !today { 0.0 } else { 0.8 });
    let dc = day_color(d.n, now);
    let hot = if today { 2.0 } else { 0.0 };
    let label = day_label(d.n);
    match b.mode {
        Mode::Fold => {
            d2(cv, 14.0, y + 4.0, &label, dc.a(dim), hot);
            if let Some(wx) = &d.wx {
                let rows = wx_rows(wx.code);
                let ih = icon_size(rows, 2.0).1;
                let (iw, _) = wx_icon(cv, 104.0, y + 4.0 + ((D2H - ih) / 2.0).round(), rows, 2.0, wx_color(wx.code).a(dim), 0.0);
                d2(cv, 104.0 + iw + 6.0, y + 4.0, &deg(wx.hi), SUBTEXT1.a(dim), 0.0);
            }
            if month {
                fold_labels(cv, d, ax, y, dim, now, right);
            }
        }
        Mode::Open => {
            d3(cv, 13.0, b.by + 1.0, &label, dc.a(dim), if today { 3.0 } else { 0.0 });
            if let Some(wx) = &d.wx {
                let yy = b.by - 26.0;
                let rows = wx_rows(wx.code);
                let ih = icon_size(rows, 2.0).1;
                let (iw, _) = wx_icon(cv, 14.0, yy + ((D2H - ih) / 2.0).round(), rows, 2.0, wx_color(wx.code), 2.0);
                let w1 = d2(cv, 14.0 + iw + 8.0, yy, &deg(wx.hi), TEXT, 0.0);
                d2(cv, 14.0 + iw + 8.0 + w1 + 10.0, yy, &deg(wx.lo), SUBTEXT0, 0.0);
            }
            if today {
                d2(cv, 14.0, b.by - 50.0, "TODAY", PEACH, 2.0);
            }
            open_labels(cv, d, ax, b.by, dim, now);
        }
        Mode::Pleat => {
            crate::ui::chip::mini(cv, 14.0, y + 2.0, &sky::ymd(d.n).2.to_string(), 1.0, 0.5, dc.a(0.8 * dim), 0.0);
        }
    }
    if today {
        now_column(cv, ax, now, b.by, b.by + b.bh);
    }
    b
}

/// A folded month slat: only what is out of the routine gets a name, beside
/// its plan where there is room.
fn fold_labels(cv: &mut Canvas, d: &Day, ax: &Axis, y: f32, dim: f32, now: &Now, right: f32) {
    for (x, s, c, glow) in fold_spots(d, ax, dim, now, right) {
        d2(cv, x, y + 4.0, &s, c, glow);
    }
}

/// Where fold_labels puts each name (left, text, colour, glow), on the
/// slat's one line.
fn fold_spots(d: &Day, ax: &Axis, dim: f32, now: &Now, right: f32) -> Vec<(f32, String, Rgba, f32)> {
    let mut out = vec![];
    let lim = (right - 4.0).min(ax.end() + 8.0);
    let mut taken: Vec<(f32, f32)> = d.timed.iter().filter_map(|p| span(p, ax)).map(|(x, w)| (x, x + w + PIT)).collect();
    let free = |taken: &[(f32, f32)], a: f32, b: f32| a >= ax.x0 && b <= lim && taken.iter().all(|&(u, v)| b <= u - 6.0 || a >= v + 4.0);
    for p in &d.all {
        // Named once: on its first day (or the month's first, if it began
        // before), in the first place clear of the plans.
        if !p.first && sky::ymd(d.n).2 != 1 {
            continue;
        }
        let s = p.label();
        let w = d2w(&s);
        let mut at: Vec<f32> = std::iter::once(ax.x0 + 8.0).chain(taken.iter().map(|t| t.1 + 8.0)).collect();
        at.sort_by(f32::total_cmp);
        if let Some(x) = at.into_iter().find(|&x| free(&taken, x, x + w)) {
            taken.push((x, x + w));
            out.push((x, s, p.color.a(dim), 2.0 * dim));
        }
    }
    for p in d.timed.iter().filter(|p| !p.routine) {
        let Some((xa, bw)) = span(p, ax) else { continue };
        let s = p.label();
        // Beside the plan, on whichever side has more room, cut short to fit.
        let (rx, lx) = (xa + bw + 2.0 * PIT, xa - 10.0);
        let right = if taken.iter().any(|&(u, v)| u <= rx && v > rx) { 0.0 } else { taken.iter().filter(|t| t.0 > rx).map(|t| t.0 - 6.0).fold(lim, f32::min) - rx };
        let left = if taken.iter().any(|&(u, v)| u < lx && v >= lx) { 0.0 } else { lx - taken.iter().filter(|t| t.1 <= lx).map(|t| t.1 + 4.0).fold(ax.x0, f32::max) };
        let (room, on_right) = if right >= d2w(&s) || right >= left { (right, true) } else { (left, false) };
        let Some(s) = fit(&s, room) else { continue };
        let w = d2w(&s);
        let x = if on_right { rx } else { lx - w };
        taken.push((x, x + w));
        let past = now.past(d.n, p.to);
        out.push((x, s, p.color.a(if past { 0.5 } else { 0.95 } * dim), if past { 0.0 } else { 2.0 }));
    }
    out
}

/// The chosen slat's lettering (folded: weather and names; opened: its
/// weather), as boxes (left, top, right, foot):
/// the month picture is laid again through them over the chosen day's
/// lavender, so its weather and names sit on plain cloth and stay legible.
pub fn fold_backs(st: &State, row: &Row, w: f32, now: &Now) -> Vec<[f32; 4]> {
    let b = band(row.y, row.h);
    let d = Day::get(st, row.n, Some(&sky::routine(st)));
    if b.mode == Mode::Open {
        // Opened (unfolded, or the week big): its weather above the plans.
        return d.wx.iter().map(|wx| {
            let (yy, iw) = (b.by - 26.0, icon_size(wx_rows(wx.code), 2.0).0);
            [12.0, yy - 2.0, 14.0 + iw + 8.0 + d2w(&deg(wx.hi)) + 10.0 + d2w(&deg(wx.lo)) + 2.0, yy + D2H + 2.0]
        }).collect();
    }
    if b.mode != Mode::Fold {
        return vec![];
    }
    let ax = Axis::month(w, now);
    let (top, foot) = (row.y + 2.0, (row.y + 4.0 + D2H + 2.0).min(row.y + row.h));
    let mut out = vec![];
    if let Some(wx) = &d.wx {
        let iw = icon_size(wx_rows(wx.code), 2.0).0;
        out.push([102.0, top, 104.0 + iw + 6.0 + d2w(&deg(wx.hi)) + 2.0, foot]);
    }
    for (x, s, _, _) in fold_spots(&d, &ax, 1.0, now, pocket_x(w) - 16.0) {
        out.push([x - 2.0, top, x + d2w(&s) + 2.0, foot]);
    }
    out
}

/// A label cut to `room` px (at least three letters, else nothing).
fn fit(s: &str, room: f32) -> Option<String> {
    if d2w(s) <= room {
        return Some(s.to_string());
    }
    let mut out: String = s.chars().take(((room + 2.0) / 18.0).floor().max(0.0) as usize).collect();
    while !out.is_empty() && d2w(&out) > room {
        out.pop();
    }
    let out = out.trim_end().to_string();
    (out.chars().count() >= 3).then_some(out)
}

/// An unfolded slat: every name above its plan on two levels, stitched down.
fn open_labels(cv: &mut Canvas, d: &Day, ax: &Axis, by: f32, dim: f32, now: &Now) {
    let ys = [by - 50.0, by - 26.0];
    let mut taken: [Vec<(f32, f32)>; 2] = [vec![], vec![]];
    let next = if d.n == now.day { d.next(now.min) } else { None };
    let mut b = Batch::default();
    let items = d.all.iter().map(|p| (p, ax.x0 + PIT, true)).chain(d.timed.iter().filter_map(|p| span(p, ax).map(|(x, _)| (p, x, false))));
    for (p, x, all) in items {
        let s = p.label();
        let is_next = next.is_some_and(|n| std::ptr::eq(n, p));
        let until = sky::until(p.from - now.min);
        let w = d2w(&s) + if is_next { 12.0 + d2w(&until) } else { 0.0 };
        let Some(k) = (0..2).find(|&k| taken[k].iter().all(|&(u, v)| x + w + 14.0 <= u || x >= v)) else { continue };
        taken[k].push((x, x + w + 14.0));
        let past = !all && now.past(d.n, p.to);
        let a = if past { 0.6 } else { 1.0 } * dim;
        let w0 = d2(cv, x, ys[k], &s, p.color.a(a), if past { 0.0 } else { 2.0 });
        if is_next {
            d2(cv, x + w0 + 12.0, ys[k], &until, PEACH, 2.0);
        }
        if !all {
            let mut yy = ys[k] + 24.0;
            while yy < by {
                b.add(x + 2.5, (yy / PIT).floor() * PIT + 2.5, p.color.a(0.4 * a), 0.0);
                yy += PIT;
            }
        }
    }
    b.draw(cv);
}

/// A dotted seam between weeks.
fn seam(cv: &mut Canvas, y: f32, x1: f32) {
    let mut b = Batch::default();
    let mut x = 6.0;
    while x < x1 {
        b.add(x, y, OVERLAY0.a(0.5), 0.0);
        x += 8.0;
    }
    b.draw(cv);
}

/// The week's slats, from today: where each starts (a gap before Monday).
pub fn week_rows(today: i32) -> Vec<Row> {
    let mut y = STRIP;
    let mut out = vec![];
    for k in 0..7 {
        let n = today + k;
        if k > 0 && sky::wday(n) == 0 {
            y += 8.0;
        }
        out.push(Row { n, y, h: 88.0 });
        y += 88.0;
    }
    out
}

/// The week: seven slats from today, each with its plans and weather.
pub fn week(cv: &mut Canvas, st: &State, ax: &Axis, now: &Now) -> Vec<Hit> {
    let w = cv.width() as f32;
    strip(cv, ax);
    let mut hits = vec![];
    let mut prev = STRIP;
    for r in week_rows(now.day) {
        if r.y > prev {
            fab(cv, 0.0, prev, w, r.y - prev, TEXT.a(0.03));
            seam(cv, r.y - 3.5, w);
        }
        let d = Day::get(st, r.n, None);
        slat(cv, &d, r.y, r.h, ax, now, false, w);
        hits.push(Hit { x: 0.0, y: r.y, w, h: r.h, act: Act::Pick(r.n) });
        prev = r.y + r.h;
    }
    hits
}

// ---- the calendar ------------------------------------------------------------------

/// Where the month's slats start.
pub const MONTH_TOP: f32 = 76.0;
const FOLD: f32 = 28.0;
const OPEN: f32 = 88.0;
const PLEAT: f32 = 12.0;

/// The tallest month: 31 days, five seams between weeks.
const MAX_DAYS: f32 = 31.0;
const MAX_SEAMS: f32 = 5.0;

/// A folded slat's height on a floor this low: as tall as the screen
/// allows for the tallest month, so every month's slats are the same and
/// paging from one to the next moves nothing but the days.
fn fold_h(floor: f32) -> f32 {
    let room = floor - MONTH_TOP - 40.0 - MAX_SEAMS * PIT;
    ((room / MAX_DAYS / PIT).floor() * PIT).clamp(16.0, FOLD)
}

/// Where the keys go under the month: below the tallest month, whatever
/// month is shown.
fn keys_y(floor: f32) -> f32 {
    MONTH_TOP + MAX_DAYS * fold_h(floor) + MAX_SEAMS * PIT + 18.0
}

/// The calendar's keys the month doesn't show by itself (on one line under
/// the month, or at the pocket's foot): 1-4 and P start a timer. With one
/// running the hem says 0 STOP, and Esc is left to the hem too (ESC BACK
/// wherever it folds something).
fn key_groups(b: &Blind, timing: bool) -> Vec<&'static str> {
    let enter = if b.unfolded.is_some() { "Enter  fold" } else { "Enter  open" };
    let mut keys = vec![enter, "W  week big", "T  today", "[  ]  month"];
    if !timing {
        keys.push("1–4 · P  timer");
    }
    keys
}

/// A timer running (its keys change).
pub fn timing(st: &State, now: &Now) -> bool {
    st.timer.current.as_ref().is_some_and(|t| t.left(now.t) > 0)
}

/// Where the keys go under the month: below the tallest month, or None
/// when the rows (a day unfolded, the week big) run on to the floor; then
/// they go at the pocket's foot instead, so they are always on show.
pub fn keys_at(floor: f32, rows: &[Row]) -> Option<f32> {
    let prev = rows.last().map_or(MONTH_TOP, |r| r.y + r.h);
    let ky = keys_y(floor).max(prev + 18.0);
    (ky + 22.0 < floor).then_some(ky)
}

/// The month's rows: folded slats (as tall as the screen allows), the
/// unfolded day or the week opened big (the rest of the month pleated thin).
pub fn month_rows(b: &Blind) -> Vec<Row> {
    let first = sky::month_first(b.month);
    let n = sky::month_days(b.month);
    let fold = fold_h(b.stop(super::CAL));
    let wk = sky::monday(b.sel);
    let mut y = MONTH_TOP;
    let mut out = vec![];
    for k in 0..n {
        let d = first + k;
        if k > 0 && sky::wday(d) == 0 {
            y += PIT;
        }
        let h = if b.week {
            if sky::monday(d) == wk { OPEN } else { PLEAT }
        } else if b.unfolded == Some(d) {
            OPEN
        } else {
            fold
        };
        out.push(Row { n: d, y, h });
        y += h;
    }
    out
}

const LEFT: &[&str] = &["...#", "..##", ".###", "####", ".###", "..##", "...#"];
const RIGHT: &[&str] = &["#...", "##..", "###.", "####", "###.", "##..", "#..."];

/// How wide the month's title can get ("SEPTEMBER 8888"): the arrows,
/// pills and calendars after it sit at the same place in every month.
fn title_w() -> f32 {
    let month = MONTHS.iter().map(|m| big_w(m)).fold(0.0, f32::max);
    let year = (0..=9).map(|d| big_w(&d.to_string().repeat(4))).fold(0.0, f32::max);
    month + 18.0 + year
}

/// The month: its name, ◀ ▶, TODAY and WEEK, the calendars' colours, the
/// hours along the top, and a slat per day; the keys underneath if there
/// is room. The chosen day is marked by its own layer (mark()).
pub fn month(cv: &mut Canvas, text: &mut Text, st: &State, b: &Blind, rows: &[Row], now: &Now) -> Vec<Hit> {
    let w = cv.width() as f32;
    let ax = Axis::month(w, now);
    let px = pocket_x(w);
    let right = px - 16.0;
    let floor = b.stop(super::CAL);
    let mut hits = vec![];
    fab(cv, 0.0, 0.0, right, floor, TEXT.a(0.025));

    let mo = b.month;
    let x = 20.0 + big(cv, 20.0, 10.0, MONTHS[mo.rem_euclid(12) as usize], TEXT, 3.0) + 18.0;
    big(cv, x, 10.0, &mo.div_euclid(12).to_string(), OVERLAY1, 0.0);
    // Everything after the title in fixed places, on the grid.
    let mut x = g4(20.0 + title_w() + 30.0);
    for (rows, d) in [(LEFT, -1), (RIGHT, 1)] {
        crate::ui::dots::icon_slots(cv, x + 8.0, 13.0, rows, 3.0, 1.0, SUBTEXT1, 2.0, &[]);
        hits.push(Hit { x: x - 4.0, y: 4.0, w: 40.0, h: 44.0, act: Act::Month(d) });
        x += 44.0;
    }
    x += 16.0;
    let on_today = sky::month_of(now.day) == mo && b.sel == now.day;
    let tw = pill(cv, x, 8.0, "TODAY", LAVENDER, on_today);
    hits.push(Hit { x, y: 8.0, w: tw, h: 32.0, act: Act::Today });
    x += tw + 12.0;
    let ww = pill(cv, x, 8.0, "WEEK BIG", LAVENDER, b.week);
    hits.push(Hit { x, y: 8.0, w: ww, h: 32.0, act: Act::Week });
    x += ww + 48.0;
    for c in &st.calendar.cals {
        let name = c.label.to_uppercase();
        if x + 20.0 + d2w(&name) > right {
            break;
        }
        // (One that stopped updating: hollow, in red.)
        if c.stale(crate::when::now(st)) {
            lit(cv, g4(x), 16.0, 12.0, 12.0, RED.a(0.35), 0.0);
            lit(cv, g4(x) + 4.0, 20.0, 4.0, 4.0, RED, 0.0);
        } else {
            lit(cv, g4(x), 16.0, 12.0, 12.0, c.color().a(0.95), 0.0);
        }
        x += 20.0 + d2(cv, g4(x) + 20.0, 14.0, &name, SUBTEXT0, 0.0) + 20.0;
    }
    let mut tb = Batch::default();
    for h in ax.first..=24 {
        let xx = g4(ax.x(h as f32 * 60.0));
        tb.add(xx + 2.5, 70.5, OVERLAY1.a(if h % 3 == 0 { 0.7 } else { 0.3 }), 0.0);
        if h % 3 == 0 {
            let s = sky::hour_name(h);
            let sw = d2w(&s);
            d2(cv, if h == 24 { xx - sw + 4.0 } else { (xx + 2.0 - sw / 2.0).round() }, 46.0, &s, SUBTEXT0, 0.0);
        }
    }
    tb.draw(cv);

    let routine = sky::routine(st);
    let mut prev = MONTH_TOP;
    for r in rows {
        if r.y > prev {
            seam(cv, r.y - 2.5, right - 8.0);
        }
        let d = Day::get(st, r.n, Some(&routine));
        slat(cv, &d, r.y, r.h, &ax, now, true, right);
        hits.push(Hit { x: 0.0, y: r.y, w: right, h: r.h, act: Act::Day(r.n) });
        prev = r.y + r.h;
    }
    // The keys under the month (at the pocket's foot while the rows leave
    // no room for them: keys_at).
    if let Some(ky) = keys_at(floor, rows) {
        let style = Style::new(15.0, SUBTEXT1).phase(false);
        text.draw(cv, 24.0, ky, &key_groups(b, timing(st, now)).join("      "), style, Some(right - 40.0));
    }
    hits
}

/// The chosen day marked over the month: its slat lit lavender, its date
/// inverted (dark on a lavender block, where today's is bright on the
/// cloth), a lit edge, and a tab joining it to the pocket. Drawn on a
/// canvas as wide as the blind and 16 px taller than the row (laid 8 px
/// above it).
pub fn mark(cv: &mut Canvas, row: &Row, now: &Now) {
    let w = cv.width() as f32;
    let ax = Axis::month(w, now);
    let px = pocket_x(w);
    let (y, h) = (8.0, row.h);
    let b = band(y, h);
    fab(cv, 0.0, y, ax.x0 - 8.0, h, LAVENDER.a(0.24));
    fab(cv, ax.x0, b.by, ax.end() - ax.x0, b.bh, LAVENDER.a(0.2));
    let label = day_label(row.n);
    match b.mode {
        Mode::Fold => {
            let lw = d2w(&label);
            rrect(cv, 8.0, y + 1.0, lw + 12.0, h - 2.0, 4.0, LAVENDER);
            d2(cv, 14.0, y + 4.0, &label, CRUST, 0.0);
        }
        Mode::Open => {
            let lw = crate::ui::dots::led_text_w(&label);
            rrect(cv, 7.0, b.by - 3.0, lw + 12.0, 34.0, 5.0, LAVENDER);
            d3(cv, 13.0, b.by + 1.0, &label, CRUST, 0.0);
        }
        Mode::Pleat => {
            let s = sky::ymd(row.n).2.to_string();
            let lw = crate::ui::chip::mini_w(&s, 1.0, 0.5);
            rrect(cv, 11.0, y, lw + 6.0, h, 3.0, LAVENDER);
            crate::ui::chip::mini(cv, 14.0, y + 2.0, &s, 1.0, 0.5, CRUST, 0.0);
        }
    }
    lit(cv, 0.0, y + PIT, PIT, h - 2.0 * PIT, LAVENDER, 1.0);
    lit(cv, ax.end() + PIT, g4(b.by + b.bh / 2.0 - 2.0), px - ax.end() - PIT, PIT, LAVENDER.a(0.9), 1.0);
    lit(cv, px, y + PIT, PIT, (h - 2.0 * PIT).max(8.0), LAVENDER, 1.0);
}

/// How wide the pocket's date can get ("WED 28"), so what follows it does
/// not move from day to day.
fn date_w() -> f32 {
    DOWS.iter().flat_map(|d| (10..=31).map(move |n| big_w(&format!("{d} {n}")))).fold(0.0, f32::max)
}

/// The pocket: the chosen day readable in full. Its date, weather, sun and
/// all-day plans; its hours as a vertical ruler with every plan named; the
/// next six days' forecast at the foot, and under it the keys when the
/// month has no room for them (`keys`). A canvas POCKET_W wide, laid at
/// pocket_x; hits come back in the blind's coordinates.
pub fn pocket(cv: &mut Canvas, text: &mut Text, st: &State, b: &Blind, now: &Now, at: f32, keys: bool) -> Vec<Hit> {
    let floor = b.stop(super::CAL);
    let mut hits = vec![];
    let d = Day::get(st, b.sel, None);
    let past = d.n < now.day;
    rrect(cv, 0.0, 8.0, POCKET_W, floor - 16.0, 12.0, Rgba::hex(0x0c0c15));
    fab(cv, 4.0, 12.0, POCKET_W - 8.0, floor - 24.0, TEXT.a(0.03));
    let x = 22.0;
    let (yy, mm, dd) = sky::ymd(d.n);
    big(cv, x, 26.0, &format!("{} {dd}", DOWS[sky::wday(d.n)]), if sky::weekend(d.n) { MAUVE } else { TEXT }, 3.0);
    // How far off it is in a fixed place, past the widest date; above it
    // the month, only when the face shows another (its header says it).
    let w = date_w();
    let other = yy * 12 + mm != b.month;
    if other {
        d2(cv, x + w + 18.0, 26.0, &format!("{} {yy}", MONTHS[mm as usize]), SUBTEXT0, 0.0);
    }
    let today = d.n == now.day;
    d2(cv, x + w + 18.0, if other { 50.0 } else { 30.0 }, &sky::rel(d.n, now.day), if today { PEACH } else { SUBTEXT1 }, if today { 2.0 } else { 0.0 });
    match &d.wx {
        Some(wx) => {
            let rows = wx_rows(wx.code);
            let (iw, ih) = icon_size(rows, 3.0);
            wx_icon(cv, x, 84.0 + ((31.0 - ih) / 2.0).round(), rows, 3.0, wx_color(wx.code), 2.0);
            let w1 = big(cv, x + iw + 14.0, 84.0, &deg(wx.hi), TEXT, 3.0);
            let w2 = d2(cv, x + iw + 14.0 + w1 + 12.0, 96.0, &deg(wx.lo), SUBTEXT0, 0.0);
            let word = weather::word(wx.code);
            d2(cv, x + iw + 14.0 + w1 + 12.0 + w2 + 22.0, 96.0, word, if wx.wet() { SKY } else if wx.sunny() { YELLOW } else { SUBTEXT1 }, 0.0);
        }
        None => {
            d2(cv, x, 92.0, "NO FORECAST YET", OVERLAY0, 0.0);
        }
    }
    d2(cv, x, 136.0, &format!("SUNRISE {}   SUNSET {}", sky::tclock(d.sun.0), sky::tclock(d.sun.1)), SUBTEXT0, 0.0);
    let max_c = ((POCKET_W - 18.0 - x - 22.0) / 18.0).floor() as usize;
    // Two lines kept for the all-day plans, used or not, so the hours below
    // stay put from day to day (a third and more are counted on the second).
    let mut ay = 168.0;
    let n_all = d.all.len();
    for (k, p) in d.all.iter().take(2).enumerate() {
        lit(cv, x, ay + PIT, 12.0, 12.0, p.color.a(0.95), 0.0);
        let s = if k == 1 && n_all > 2 { format!("{} MORE ALL DAY", n_all - 1) } else { format!("{}  ALL DAY", p.label()) };
        let s: String = s.chars().take(max_c).collect();
        d2(cv, x + 22.0, ay, &s, if k == 1 && n_all > 2 { SUBTEXT1 } else { p.color }, 2.0);
        ay += 26.0;
    }

    // The hours, top to bottom.
    let fy = floor - 208.0;
    let py0 = g4(196.0 + 2.0 * 26.0);
    // (From midnight if there is something on before six.)
    let first = if d.timed.iter().any(|p| p.from < 360) { 0 } else if today { super::paint::first(now) } else { 6 };
    let phh = ((fy - 24.0 - py0) / (24 - first) as f32).clamp(12.0, 30.0);
    let py = |m: f32| py0 + (m - first as f32 * 60.0) / 60.0 * phh;
    let cx = x + 66.0;
    let cw = 24.0;
    let mut tb = Batch::default();
    for h in first..=24 {
        let yh = py(h as f32 * 60.0);
        tb.add(cx - 9.5, (yh / PIT).floor() * PIT + 2.5, OVERLAY1.a(if h % 3 == 0 { 0.7 } else { 0.3 }), 0.0);
        if h % 3 == 0 {
            let s = sky::hour_name(h);
            d2(cv, cx - 18.0 - d2w(&s), (yh - 8.0).round(), &s, SUBTEXT0, 0.0);
        }
    }
    tb.draw(cv);
    let mut run: Option<(i32, Rgba)> = None;
    let flush = |cv: &mut Canvas, from: i32, to: i32, c: Rgba| {
        let (a, b) = (g4(py(from as f32)), g4(py(to as f32)));
        fab(cv, cx, a, cw, b - a, c);
    };
    for m in (first * 60..=1440).step_by(15) {
        let c = (m < 1440).then(|| {
            let (c, a) = sky_at(&d, m as f32);
            let k = if today && m < now.min { 0.6 } else { 1.0 } * if past { 0.55 } else { 1.0 };
            c.a(a * k)
        });
        match (run, c) {
            (Some((from, rc)), c) if c != Some(rc) => {
                flush(cv, from, m, rc);
                run = c.map(|c| (m, c));
            }
            (None, Some(c)) => run = Some((m, c)),
            _ => {}
        }
    }
    let lx = cx + cw + 26.0;
    let max_c = ((POCKET_W - 18.0 - lx) / 18.0).floor() as usize;
    let mut bottom = 0.0f32;
    let mut cb = Batch::default();
    for p in &d.timed {
        let done = past || (today && p.to <= now.min);
        let al = if done { 0.6 } else { 1.0 };
        let y0 = g4(py(p.from as f32));
        let y1 = (g4(py(p.to as f32)) - PIT).max(y0 + 8.0);
        lit(cv, cx, y0, cw, y1 - y0, p.color.a(if done { 0.35 } else { 0.95 }), if done { 0.0 } else { 0.8 });
        let mut lines = sky::wrap(&p.label(), max_c);
        lines.truncate(2);
        let mut subs = vec![sky::trange(p)];
        let place = p.place.to_uppercase();
        if !place.is_empty() {
            if subs[0].chars().count() + 2 + place.chars().count() <= max_c {
                subs[0] = format!("{}  {place}", subs[0]);
            } else {
                subs.extend(sky::wrap(&place, max_c).into_iter().take(1));
            }
        }
        // Each row as tall as its wrapped name and its time and place,
        // with air between lines (LINE) and between rows.
        const LINE: f32 = D2H + 5.0;
        let mut ty = (y0 - 2.0).max(bottom + 12.0);
        if ty + 22.0 > fy - 24.0 {
            break;
        }
        // A stitch from the plan to its name.
        for q in 0..4 {
            let f = q as f32 / 3.0;
            let yq = if ty > y0 + 6.0 { y0 + 4.0 + (ty + 8.0 - y0 - 4.0) * f } else { y0 + 8.0 };
            cb.add(cx + cw + 6.0 + q as f32 * PIT, yq, p.color.a(0.5 * al), 0.0);
        }
        for s in &lines {
            d2(cv, lx, ty, s, p.color.a(al), if done { 0.0 } else { 2.0 });
            ty += LINE;
        }
        for s in &subs {
            if ty + 20.0 > fy - 24.0 {
                break;
            }
            d2(cv, lx, ty, s, SUBTEXT1.a(0.85 * al), 0.0);
            ty += LINE;
        }
        bottom = ty - (LINE - D2H);
    }
    cb.draw(cv);
    if d.timed.is_empty() {
        if st.calendar.shown() {
            d2(cv, lx, py(720.0).round(), "NOTHING PLANNED", OVERLAY1, 0.0);
        } else {
            d2(cv, lx, py(660.0).round(), "NO CALENDARS", OVERLAY1, 0.0);
            let style = Style::new(14.0, OVERLAY1).phase(false).lines(3);
            text.draw(cv, lx, py(660.0).round() + 30.0, "List iCal addresses in ~/.config/dotshell/calendars to see your plans here.", style, Some(POCKET_W - lx - 24.0));
        }
    }
    if today {
        lit(cv, cx - 6.0, g4(py(now.min as f32)), cw + 12.0, PIT, TEXT, 1.0);
    }

    // The next six days, from today (whatever month is shown): titled
    // with the days they are.
    let (_, m0, a) = sky::ymd(now.day);
    let (_, m1, z) = sky::ymd(now.day + 5);
    let mon = |m: i32| &MONTHS[m as usize][..3];
    let span = if m0 == m1 { format!("{} {a} – {z}", mon(m0)) } else { format!("{} {a} – {} {z}", mon(m0), mon(m1)) };
    // The day chosen outside them: said to be from today, clearly dimmer,
    // so it does not read as that day's forecast.
    let apart = !(now.day..=now.day + 5).contains(&b.sel);
    let (c_hi, c_lo, c_dow, c_wx) = if apart { (OVERLAY1, OVERLAY1.a(0.75), OVERLAY1, 0.5) } else { (TEXT, SUBTEXT0, SUBTEXT0, 1.0) };
    if apart {
        d2(cv, x, fy, &format!("FROM TODAY · {span}"), OVERLAY1, 0.0);
    } else {
        d2(cv, x, fy, &span, SUBTEXT0, 0.0);
    }
    for k in 0..6 {
        let n = now.day + k;
        let fd = Day::get(st, n, None);
        let fx = x + k as f32 * 78.0;
        let on = n == b.sel;
        if on {
            fab(cv, fx - 8.0, fy + 28.0, 70.0, 112.0, LAVENDER.a(0.16));
        }
        let dc = if on { TEXT } else if sky::weekend(n) { MAUVE.a(c_wx) } else { c_dow };
        d2(cv, fx, fy + 34.0, DOWS[sky::wday(n)], dc, if on { 2.0 } else { 0.0 });
        match &fd.wx {
            Some(wx) => {
                let rows = wx_rows(wx.code);
                let ih = icon_size(rows, 2.0).1;
                wx_icon(cv, fx, fy + 62.0 + ((D2H - ih) / 2.0).round(), rows, 2.0, wx_color(wx.code).a(c_wx), 0.0);
                if on {
                    // The pocket's own colour under the numbers, off the weave.
                    for (yy, t) in [(fy + 90.0, deg(wx.hi)), (fy + 114.0, deg(wx.lo))] {
                        rrect(cv, fx - 3.0, yy - 2.0, d2w(&t) + 6.0, D2H + 2.0, 3.0, Rgba::hex(0x0c0c15));
                    }
                }
                d2(cv, fx, fy + 90.0, &deg(wx.hi), c_hi, 0.0);
                d2(cv, fx, fy + 114.0, &deg(wx.lo), c_lo, 0.0);
            }
            None => {
                d2(cv, fx, fy + 90.0, "--", OVERLAY0, 0.0);
            }
        }
        hits.push(Hit { x: at + fx - 8.0, y: fy + 28.0, w: 70.0, h: 112.0, act: Act::Pick(n) });
    }
    if keys {
        // Wrapped by hand at the groups (never inside one), if it ever must.
        let style = Style::new(15.0, SUBTEXT1).phase(false);
        let room = POCKET_W - 2.0 * x;
        let mut lines: Vec<String> = vec![String::new()];
        for g in key_groups(b, timing(st, now)) {
            let last = lines.last_mut().unwrap();
            let joined = if last.is_empty() { g.to_string() } else { format!("{last}     {g}") };
            if last.is_empty() || text.measure(&joined, style, None).0 <= room {
                *last = joined;
            } else {
                lines.push(g.to_string());
            }
        }
        for (k, s) in lines.iter().enumerate() {
            text.draw(cv, x, fy + 146.0 + k as f32 * 20.0, s, style, Some(room));
        }
    }
    hits
}

