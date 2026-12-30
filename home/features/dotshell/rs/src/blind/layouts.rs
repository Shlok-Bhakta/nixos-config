// The curtain's pictures, each drawn once into a layer and kept until what it
// shows changes (a fetch, the minute, the chosen day): the ruler the bar
// becomes, what is next under it, today, a row for every other day, the panel
// with the chosen day and the little month. A picture knows nothing of where
// on the cloth it is laid (cloth.rs, view.rs).
use super::cloth;
use super::paint::*;
use super::sky::{self, Day, Now, Plan, DOWS, MONTHS};
use super::STRIP;
use crate::gfx::Canvas;
use crate::state::State;
use crate::theme::*;
use crate::ui::draw::Rgba;
use crate::ui::{rrect, rrect_border};
use crate::weather;

/// What a click on the curtain does.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// From the ruler down to today.
    Down,
    /// A day: in the panel, or the panel away if it is there already.
    Day(i32),
    /// A month on or back.
    Month(i32),
    /// This day, chosen (the little month).
    Pick(i32),
    Today,
    /// The panel away.
    Shut,
    /// A call.
    Join(String),
    /// The timer's window.
    Timer,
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

/// The weather's look for a code: its icon rows and colour; at night the
/// moon for a clear sky.
fn wx_look(code: i32, night: bool) -> (&'static [&'static str], Rgba) {
    if night && code <= 1 { (crate::art::MOON, LAVENDER) } else { (weather::icon(code), wx_color(code)) }
}

fn deg(t: i32) -> String {
    format!("{t}°")
}

/// Cut to `room` px where it does not fit: at a word if enough is left, and
/// with two dots that say so. Nothing if hardly any of it would be left.
pub fn cut(s: &str, room: f32) -> Option<String> {
    if d2w(s) <= room {
        return Some(s.to_string());
    }
    let n = ((room - d2w("..") - 2.0) / 18.0).floor().max(0.0) as usize;
    let mut out: String = s.chars().take(n).collect();
    while !out.is_empty() && d2w(&out) + 2.0 + d2w("..") > room {
        out.pop();
    }
    if let Some(at) = out.rfind(' ').filter(|at| *at * 3 >= out.len() * 2 && s.chars().nth(n) != Some(' ')) {
        out.truncate(at);
    }
    let out = out.trim_end_matches([' ', '-', ':', ',', '&', '(']).to_string();
    (out.chars().count() >= 4).then(|| out + "..")
}

/// How a name that is over is written: its colour gone grey, but legible.
fn faded(c: Rgba) -> Rgba {
    mix(c, OVERLAY1, 0.55)
}

// ---- the ruler: the bar as today ---------------------------------------------------

/// The bar turned into today: the day's sky with its plans lit, the hours
/// ticked along the foot, what is on all day as a line along the top, and now
/// as a bright column (the line from now to the next plan is laid over it,
/// view.rs). Clear behind (the bar's own cloth, with its weave, is under it).
pub fn ruler(cv: &mut Canvas, today: &Day, ax: &Axis, now: &Now) {
    let s = crate::bar::STRIP as f32;
    sky_runs(cv, today, ax, 0.0, s, 1.2, now);
    if let Some(a) = today.all.first() {
        lit(cv, ax.x0, 0.0, ax.end() - ax.x0, PIT, a.color.a(0.55), 0.0);
    }
    blocks(cv, today, ax, 0.0, 1.0, 8.0, 1.0, now, 0.8);
    let mut b = Batch::default();
    for h in ax.first + 1..24 {
        b.add(g4(ax.x(h as f32 * 60.0)) + 2.5, 34.5, OVERLAY1.a(0.55), 0.0);
    }
    b.draw(cv);
    now_column(cv, ax, now, 0.0, s);
}

/// A few words in their colours, one after another.
type Words = Vec<(String, Rgba, f32)>;

fn words_w(v: &Words) -> f32 {
    v.iter().map(|w| d2w(&w.0)).sum::<f32>() + 12.0 * v.len().saturating_sub(1) as f32
}

fn write(cv: &mut Canvas, mut x: f32, y: f32, v: &Words) {
    for (s, c, glow) in v {
        x += d2(cv, x, y, s, *c, *glow) + 12.0;
    }
}

/// "TOMORROW", or the weekday (and its date from a week on).
fn when_day(n: i32, now: &Now) -> String {
    match n - now.day {
        0 => "TODAY".into(),
        1 => "TOMORROW".into(),
        2..=6 => DOWS[sky::wday(n)].into(),
        _ => day_label(n),
    }
}

/// The answers hanging under the ruler: what is on and what is next, and in
/// how long, to the right of now (to the left where it would not fit), the
/// weather now on its other side.
pub fn tags(cv: &mut Canvas, st: &State, today: &Day, ax: &Axis, now: &Now) {
    let (xn, w, y) = (g4(ax.x(now.min as f32)), cv.width() as f32, 32.0);
    let next = today.next(now.min);
    let soon = next.is_some_and(|p| p.wait(now) <= 15);
    let mut told: Vec<(Words, usize)> = vec![];
    let ahead = |p: &Plan| (vec![(p.label(), p.color, 2.0), (sky::until(p.wait(now)), PEACH, 2.0)], 0);
    if let Some(p) = today.current(now.min) {
        let till = (vec![(p.label(), p.color, 2.0), (sky::till(p), SUBTEXT0, 0.0)], 0);
        match next {
            Some(n) if soon => told.extend([ahead(n), till]),
            Some(n) => told.extend([till, ahead(n)]),
            None => told.push(till),
        }
    } else if let Some(p) = next {
        told.push(ahead(p));
    } else if let Some((n, p)) = sky::coming(st, now).filter(|c| c.0 <= now.day + 1) {
        let when = if p.wait(now) < 120 { sky::until(p.wait(now)) } else { format!("{} {}", when_day(n, now), sky::oclock(p.from)) };
        told.push((vec![(p.label(), p.color, 2.0), (when, PEACH, 0.0)], 0));
    } else if let Some(a) = today.all.first() {
        told.push((vec![(a.label(), a.color, 2.0), ("ALL DAY".into(), SUBTEXT0, 0.0)], 0));
    } else if st.calendar.shown() {
        told.push((vec![("NOTHING ELSE TODAY".into(), OVERLAY1, 0.0)], 0));
    }
    let wx = &st.weather;
    let night = now.min < today.sun.0 || now.min > today.sun.1;
    let sky = wx.ready(now.t).then(|| (wx_look(wx.code_now(now.t), night), deg(wx.now_temp(now.t))));
    let sky_w = sky.as_ref().map_or(0.0, |((rows, _), s)| icon_size(rows, 2.0).0 + 8.0 + d2w(s));
    // Right of now, all of it if there is room; else left, past the weather
    // taking the right. The time is never what is cut, but the name.
    let (right, left) = (w - 16.0 - (xn + 14.0), xn - 12.0 - 20.0);
    let first = told.first().map_or(0.0, |t| words_w(&t.0));
    let on_right = first <= right || right >= left;
    let mut room = if on_right { right } else { left };
    let mut fits: Vec<Words> = vec![];
    for (mut v, _) in told {
        let own = words_w(&v) - d2w(&v[0].0);
        let Some(s) = cut(&v[0].0, room - own) else { break };
        v[0].0 = s;
        room -= words_w(&v) + 40.0;
        fits.push(v);
    }
    let all: f32 = fits.iter().map(words_w).sum::<f32>() + 40.0 * fits.len().saturating_sub(1) as f32;
    let mut x = if on_right { xn + 14.0 } else { (xn - 12.0 - all).round() };
    for (k, v) in fits.iter().enumerate() {
        if k > 0 {
            d2(cv, x - 23.0, y, "·", OVERLAY0, 0.0);
        }
        write(cv, x, y, v);
        x += words_w(v) + 40.0;
    }
    if let Some(((rows, c), s)) = sky {
        let (iw, ih) = icon_size(rows, 2.0);
        let x = if on_right { xn - 12.0 - sky_w } else { xn + 14.0 };
        if x >= 8.0 && x + sky_w <= w - 8.0 {
            wx_icon(cv, x.round(), y + ((D2H - ih) / 2.0).round(), rows, 2.0, c, 2.0);
            d2(cv, x.round() + iw + 8.0, y, &s, TEXT, 2.0);
        }
    }
}

/// The strip under the bar: the hours named along the ruler, for all that
/// hangs below.
pub fn strip(cv: &mut Canvas, ax: &Axis) {
    let w = cv.width() as f32;
    fab(cv, 0.0, 0.0, w, STRIP, TEXT.a(0.03));
    for (h, x, s) in hours(ax) {
        let c = if h % 6 == 0 { SUBTEXT1 } else { SUBTEXT0 };
        d2(cv, x, 5.0, &s, c.a(if h % 3 == 0 { 1.0 } else { 0.8 }), 0.0);
    }
}

/// The hours that are named, and where: those the day turns on first, then
/// each that has room beside them.
fn hours(ax: &Axis) -> Vec<(i32, f32, String)> {
    let mut v: Vec<(i32, f32, String)> = vec![];
    for step in [6, 3, 1] {
        // (Narrow, every third: not whichever happens to fit.)
        if step == 1 && ax.pxh < 44.0 {
            break;
        }
        for h in (ax.first..=24).filter(|h| h % step == 0) {
            let x = ax.x(h as f32 * 60.0);
            // (NOON says which half it is already, where the hours are narrow.)
            let s = if h == 13 && ax.pxh < 72.0 { "1".into() } else { sky::hour_name(h) };
            let sw = d2w(&s);
            let x = (if h == 24 { x - sw } else { x - sw / 2.0 }).round();
            if v.iter().all(|o| x + sw + 6.0 <= o.1 || o.1 + d2w(&o.2) + 6.0 <= x) {
                v.push((h, x, s));
            }
        }
    }
    v
}

// ---- names ---------------------------------------------------------------------

/// What gets its name first where there is not room for all: what is on, what
/// comes, soonest first, what comes back every week, and last what is over.
fn worth(p: &Plan, d: &Day, now: &Now) -> (i32, i32) {
    let past = now.past(d.n, p.to);
    (if past { 3 } else if p.routine { 2 } else if !p.first { 1 } else { 0 }, if past { -p.to } else { p.from })
}

/// The plans in that order, without the tails of last night's.
fn by_worth<'a>(d: &'a Day, now: &Now) -> Vec<&'a Plan> {
    let mut v: Vec<&Plan> = d.timed.iter().filter(|p| !p.tail() || p.to >= 480).collect();
    v.sort_by_key(|p| worth(p, d, now));
    v
}

/// Lettering along lines, clear of each other.
struct Lines {
    taken: Vec<Vec<(f32, f32)>>,
    from: f32,
    to: f32,
}

const AIR: f32 = 16.0;

impl Lines {
    fn new(n: usize, from: f32, to: f32) -> Lines {
        Lines { taken: vec![vec![]; n], from, to }
    }
    fn free(&self, k: usize, a: f32, b: f32) -> bool {
        a >= self.from && b <= self.to && self.taken[k].iter().all(|&(u, v)| b + AIR <= u || a >= v + AIR)
    }
    /// The line and place for something `w` wide that belongs at `x`: there,
    /// or drawn back from the right edge.
    fn put(&mut self, x: f32, w: f32) -> Option<(usize, f32)> {
        let at = x.min(self.to - w);
        let k = (0..self.taken.len()).find(|&k| self.free(k, at, at + w))?;
        self.taken[k].push((at, at + w));
        Some((k, at))
    }
    /// The first place on line k from `x` on for something `w` wide.
    fn after(&self, k: usize, x: f32, w: f32) -> Option<f32> {
        let mut at: Vec<f32> = self.taken[k].iter().map(|t| t.1 + AIR).filter(|a| *a > x).collect();
        at.sort_by(f32::total_cmp);
        at.into_iter().find(|&a| self.free(k, a, a + w))
    }
    /// The room there is from `x` on, on the line with most.
    fn room(&self, x: f32) -> f32 {
        let on = |t: &Vec<(f32, f32)>| {
            if t.iter().any(|&(u, v)| x > u - AIR && x < v + AIR) { 0.0 } else { t.iter().filter(|t| t.0 > x).map(|t| t.0 - AIR).fold(self.to, f32::min) - x }
        };
        self.taken.iter().map(on).fold(0.0, f32::max)
    }
}

// ---- today ---------------------------------------------------------------------

/// Where today's band sits on the cloth, and how tall.
pub const DAY_BAND: (f32, f32) = (cloth::TODAY.0 + 116.0, 56.0);

/// Today: the date and the weather in the gutter, its hours big with the
/// plans named above them, the weather hour by hour under them, and at the
/// right the timer that runs or, once today is over, what tomorrow brings.
pub fn day(cv: &mut Canvas, st: &State, d: &Day, ax: &Axis, now: &Now) -> Vec<Hit> {
    let w = cv.width() as f32;
    let mut hits = vec![];
    fab(cv, 0.0, 0.0, w, cv.height() as f32, TEXT.a(0.045));
    let (_, m, dd) = sky::ymd(d.n);
    big(cv, 14.0, 10.0, &format!("{} {dd}", DOWS[sky::wday(d.n)]), TEXT, 3.0);
    d2(cv, 14.0, 52.0, MONTHS[m as usize], SUBTEXT0, 0.0);
    let (sr, ss) = d.sun;
    let night = now.min < sr || now.min > ss;
    let ready = st.weather.ready(now.t);
    if ready || d.wx.is_some() {
        // Now's sky by now's temperature; the day's high and low below.
        let code = if ready { st.weather.code_now(now.t) } else { d.wx.as_ref().map_or(3, |w| w.code) };
        let (rows, c) = wx_look(code, night && ready);
        let (iw, ih) = icon_size(rows, 3.0);
        wx_icon(cv, 14.0, 88.0 + ((31.0 - ih) / 2.0).round(), rows, 3.0, c, 2.0);
        let t = if ready { st.weather.now_temp(now.t) } else { d.wx.as_ref().map_or(0, |w| w.hi) };
        big(cv, 14.0 + iw + 12.0, 88.0, &deg(t), TEXT, 3.0);
        d2(cv, 14.0, 130.0, if night && code <= 1 { "CLEAR" } else { weather::word(code) }, if sky::wet(code) { SKY } else { SUBTEXT1 }, 0.0);
    } else {
        d2(cv, 14.0, 94.0, if st.weather.status == weather::Status::Failed { "NO CONNECTION" } else { "NO FORECAST" }, OVERLAY1, 0.0);
    }
    let mut y = 156.0;
    if let Some(wx) = &d.wx {
        let w1 = d2(cv, 14.0, y, &deg(wx.hi), TEXT, 0.0);
        d2(cv, 14.0 + w1 + 10.0, y, &deg(wx.lo), SUBTEXT0, 0.0);
        y += 25.0;
        if let Some(s) = sky::rain_from(wx, (now.min / 60) as usize) {
            // (Without its AM or PM where that would run into the hours.)
            let s = if 14.0 + d2w(&s) > ax.x0 - 14.0 { s.trim_end_matches([' ', 'A', 'P', 'M']).to_string() } else { s };
            d2(cv, 14.0, y, &s, SKY, 0.0);
            y += 25.0;
        }
    }
    let sun = if now.min < sr { format!("SUNRISE {}", sky::tclock(sr)) } else if now.min < ss { format!("SUNSET {}", sky::tclock(ss)) } else { format!("SUNRISE {}", sky::tclock(sky::sun(st, d.n + 1).0)) };
    d2(cv, 14.0, y, &sun, YELLOW.a(0.8), 0.0);

    // At the right: the timer, or tomorrow once nothing more is to come.
    let next = d.next(now.min);
    let side = ax.end() + 12.0;
    if st.timer.current.is_some() {
        hits.extend(timer(cv, st, ax, now));
    } else if next.is_none() && d.current(now.min).is_none() {
        if let Some((_, p)) = sky::coming(st, now).filter(|c| c.0 == now.day + 1) {
            let room = w - 8.0 - side;
            d2(cv, side, 8.0, "TOMORROW", SUBTEXT0, 0.0);
            if let Some(s) = cut(&p.label(), room) {
                d2(cv, side, 33.0, &s, p.color, 2.0);
            }
            d2(cv, side, 58.0, &sky::oclock(p.from), TEXT, 0.0);
        }
    }
    let lim = if st.timer.current.is_some() || next.is_none() { ax.end() + 4.0 } else { w - 16.0 };

    // The band: today's hours, big.
    let (by, bh) = (DAY_BAND.0 - cloth::TODAY.0, DAY_BAND.1);
    sky_runs(cv, d, ax, by, bh, 1.0, now);
    if let Some(p) = next {
        let (xa, xb) = (g4(ax.x(now.min as f32)) + PIT, g4(ax.x(p.from as f32)) - PIT);
        fab(cv, xa, by + PIT, xb - xa, bh - 2.0 * PIT, PEACH.a(0.13));
    }
    falls_cells(cv, d, ax, by, (bh / PIT) as i32, 1.0);
    blocks(cv, d, ax, by, TODAY_ROWS.0, TODAY_ROWS.1, 1.0, now, 1.0);
    let mut b = Batch::default();
    for h in ax.first..=24 {
        b.add(g4(ax.x(h as f32 * 60.0)) + 2.5, by + bh + 6.5, OVERLAY1.a(0.55), 0.0);
        if h < 24 {
            b.add(g4(ax.x(h as f32 * 60.0 + 30.0)) + 2.5, by + bh + 6.5, OVERLAY1.a(0.2), 0.0);
        }
    }
    // Names and times above the band, on two levels, each stitched down to its plan.
    const LEVELS: [f32; 2] = [8.0, 58.0];
    let mut lines = Lines::new(2, ax.x0, lim);
    // All day: a line along the band's top and foot, the name at its start.
    for (k, p) in d.all.iter().take(2).enumerate() {
        lit(cv, ax.x0, by + k as f32 * (bh - PIT), ax.end() - ax.x0, PIT, p.color.a(0.6), 0.0);
        let more = d.all.len().saturating_sub(2);
        let sub = if k == 1 && more > 0 { format!("AND {more} MORE") } else { "ALL DAY".into() };
        let Some(s) = cut(&p.label(), 420.0) else { continue };
        d2(cv, ax.x0, LEVELS[k], &s, p.color, 2.0);
        d2(cv, ax.x0, LEVELS[k] + 22.0, &sub, SUBTEXT0, 0.0);
        lines.taken[k].push((ax.x0, ax.x0 + d2w(&s).max(d2w(&sub))));
    }
    if d.timed.is_empty() && d.all.is_empty() {
        let s = if !st.calendar.shown() { "NO CALENDARS: LIST THEM IN ~/.CONFIG/DOTSHELL/CALENDARS" } else { "NOTHING PLANNED TODAY" };
        d2(cv, ax.x0, LEVELS[0], s, OVERLAY1, 0.0);
    }
    let mut stalks = vec![];
    // As many of those to come as can be named: long names give way first.
    let bare = lines.taken.clone();
    let mut try_with = |cap: usize| {
        lines.taken = bare.clone();
        let named: Vec<Named> = by_worth(d, now).into_iter().filter_map(|p| name_today(p, d, ax, now, next, cap, &mut lines)).collect();
        (named.iter().filter(|n| !now.past(d.n, n.p.to)).count(), named)
    };
    let mut best = try_with(usize::MAX);
    for cap in [26, 18, 12] {
        let t = try_with(cap);
        if t.0 > best.0 {
            best = t;
        }
    }
    lines.taken = bare;
    for n in best.1 {
        let p = n.p;
        let past = now.past(d.n, p.to);
        lines.taken[n.line].push((n.at, n.at + n.wide));
        let (y, c) = (LEVELS[n.line], if past { faded(p.color) } else { p.color });
        let mut xx = n.at + d2(cv, n.at, y, &n.name, c, if past { 0.0 } else { 2.0 }) + 12.0;
        write(cv, xx, y, &n.tail);
        if let Some(url) = n.join {
            xx += if n.tail.is_empty() { 0.0 } else { words_w(&n.tail) + 12.0 };
            let jw = pill(cv, xx, y - 5.0, "JOIN", PEACH, true);
            hits.push(Hit { x: xx, y: y - 7.0, w: jw, h: 34.0, act: Act::Join(url) });
        }
        d2(cv, n.at, y + 25.0, &n.sub, if past { OVERLAY1 } else { SUBTEXT1.a(0.85) }, 0.0);
        stalks.push((n.x + 2.5, y + 49.0, n.line, c));
    }
    for (x, mut y, k, c) in stalks {
        while y < by - 2.0 {
            // (Not through what is written on the line below.)
            let hidden = k == 0 && y > LEVELS[1] - 4.0 && lines.taken[1].iter().any(|&(u, v)| x > u - 6.0 && x < v + 6.0);
            if !hidden {
                b.add(x, (y / PIT).floor() * PIT + 2.5, c.a(0.45), 0.0);
            }
            y += PIT;
        }
    }
    // The weather across the hours: every three hours its sky and
    // temperature, how likely it is to fall, and the temperature as a rising
    // curve of dots.
    let nx = g4(ax.x(now.min as f32));
    if let Some(wx) = &d.wx {
        let mut clear = 0.0;
        for h in (ax.first..24).step_by(3) {
            let m = h * 60;
            let (code, chance) = (wx.codes[h as usize].unwrap_or(wx.code), wx.chance[h as usize]);
            let (rows, c) = wx_look(code, m < sr || m > ss);
            let al = if m + 180 < now.min { 0.65 } else { 1.0 };
            let (iw, ih) = icon_size(rows, 2.0);
            let t = wx.at(m as f32).map(|t| deg(t.round() as i32)).unwrap_or_default();
            let ww = iw + 8.0 + d2w(&t);
            let mut x = g4(ax.x(m as f32)) + PIT;
            if nx + 2.0 * PIT > x && nx < x + ww {
                x = nx + 2.0 * PIT;
            }
            if x < clear {
                continue;
            }
            clear = x + ww + 8.0;
            wx_icon(cv, x, 190.0 + ((D2H - ih) / 2.0).round(), rows, 2.0, c.a(al), 0.0);
            d2(cv, x + iw + 8.0, 190.0, &t, SUBTEXT1.a(al), 0.0);
            let s = format!("{chance}%");
            // (Not into the next one, where the hours are narrow.)
            let fits = h >= 21 || x + ww + 12.0 + d2w(&s) + 4.0 <= g4(ax.x(m as f32 + 180.0)) + PIT;
            if chance >= 30 && fits && !(nx + PIT > x + ww + 4.0 && nx < x + ww + 14.0 + d2w(&s)) {
                d2(cv, x + ww + 12.0, 190.0, &s, SKY.a(al), 0.0);
            }
        }
        let (lo, hi) = (wx.lo as f32, (wx.hi as f32).max(wx.lo as f32 + 10.0));
        let mut x = ax.x0;
        while x < ax.end() {
            let m = ax.m(x + 2.0);
            if let Some(t) = wx.at(m) {
                let f = ((t - lo) / (hi - lo)).clamp(0.0, 1.0);
                let n = 1 + (f * 7.0).round() as i32;
                let c = mix(BLUE, FLAMINGO, f);
                let k = if (m as i32) < now.min { 0.55 } else { 1.0 };
                for r in 0..n {
                    let top = r == n - 1;
                    b.add(x + 2.5, 246.5 - r as f32 * PIT, c.a(if top { 1.0 } else { 0.4 } * k), if top && k == 1.0 { 0.8 } else { 0.0 });
                }
            }
            x += PIT;
        }
    }
    b.draw(cv);
    now_column(cv, ax, now, by - PIT, 252.0);
    hits
}

/// A plan of today's with its name laid out over the band.
struct Named<'a> {
    p: &'a Plan,
    name: String,
    tail: Words,
    sub: String,
    join: Option<String>,
    /// Where the plan is, and its lettering: from, how wide, on which line.
    x: f32,
    at: f32,
    wide: f32,
    line: usize,
}

/// Finds a place for plan p: its name (of at most `cap` letters) with what
/// goes with it, and under it when and where.
fn name_today<'a>(p: &'a Plan, d: &Day, ax: &Axis, now: &Now, next: Option<&Plan>, cap: usize, lines: &mut Lines) -> Option<Named<'a>> {
    let (x, _) = span(p, ax)?;
    let past = now.past(d.n, p.to);
    let on = !past && p.from <= now.min;
    let mut tail: Words = vec![];
    if next.is_some_and(|n| std::ptr::eq(n, p)) {
        tail.push((sky::until(p.wait(now)), PEACH, 2.0));
    }
    let join = p.link.clone().filter(|_| !past && (on || p.wait(now) <= 15));
    let own = if tail.is_empty() { 0.0 } else { 12.0 + words_w(&tail) } + if join.is_some() { 88.0 } else { 0.0 };
    let place = p.place.to_uppercase();
    let long = if past || place.is_empty() { sky::trange(p) } else { format!("{}  {place}", sky::trange(p)) };
    // All of it; without the place; and with the name cut short.
    let label = if p.label().chars().count() > cap { cut(&p.label(), cap as f32 * 18.0)? } else { p.label() };
    let mut tries = vec![(label.clone(), sky::trange(p))];
    if d2w(&long) <= (d2w(&label) + own).max(240.0) || cap == usize::MAX {
        tries.insert(0, (label.clone(), long));
    }
    let room = lines.room(x);
    if let Some(s) = cut(&label, room - own) {
        let brief = sky::oclock(p.from);
        let sub = if d2w(&sky::trange(p)) <= room { sky::trange(p) } else if d2w(&brief) <= room { brief } else { String::new() };
        tries.push((s, sub));
    }
    tries.into_iter().find_map(|(name, sub)| {
        let wide = (d2w(&name) + own).max(d2w(&sub));
        lines.put(x, wide).map(|(line, at)| Named { p, name, tail: tail.clone(), sub, join: join.clone(), x, at, wide, line })
    })
}

/// A pill: an outlined rounded button with a label in the small font.
fn pill(cv: &mut Canvas, x: f32, y: f32, s: &str, c: Rgba, on: bool) -> f32 {
    let w = d2w(s) + 20.0;
    rrect(cv, x, y, w, 30.0, 8.0, c.a(if on { 0.18 } else { 0.06 }));
    rrect_border(cv, x, y, w, 30.0, 8.0, c.a(if on { 0.8 } else { 0.45 }));
    d2(cv, x + 10.0, y + 5.0, s, c, if on { 2.0 } else { 0.0 });
    w
}

/// The timer running, at today's right end: big minutes, draining dot by
/// dot. A click opens its window (sand/).
fn timer(cv: &mut Canvas, st: &State, ax: &Axis, now: &Now) -> Vec<Hit> {
    let Some(t) = &st.timer.current else { return vec![] };
    let x = ax.end() + 20.0;
    let c = t.color();
    d2(cv, x, 8.0, &t.name().to_uppercase(), c, 2.0);
    let mins = ((t.left(now.t) + 59) / 60).to_string();
    let bw = big(cv, x, 36.0, &mins, c, 3.0);
    // (Hours of them leave less room for it.)
    if let Some(unit) = ["MIN", "M"].iter().find(|u| x + bw + 8.0 + d2w(u) <= cv.width() as f32 - 8.0) {
        d2(cv, x + bw + 8.0, 47.0, unit, SUBTEXT0, 0.0);
    }
    let n = 12usize;
    let lit_n = t.lit(now.t, n);
    let mut b = Batch::default();
    for i in 0..n {
        b.add(x + i as f32 * PIT + 2.5, 80.5, if i < lit_n { c } else { TEXT.a(0.12) }, 0.0);
    }
    b.draw(cv);
    if t.paused.is_some() {
        d2(cv, x, 96.0, "PAUSED", SUBTEXT0, 0.0);
    } else {
        d2(cv, x, 96.0, "ENDS", SUBTEXT0, 0.0);
        d2(cv, x, 122.0, &sky::tclock(sky::minute(t.end)), SUBTEXT0, 0.0);
    }
    vec![Hit { x: x - 8.0, y: 0.0, w: cv.width() as f32 - x, h: 150.0, act: Act::Timer }]
}

// ---- the other days ----------------------------------------------------------------

/// The day's label colour: weekends mauve.
fn day_color(n: i32, now: &Now) -> Rgba {
    if n == now.day { TEXT } else if sky::weekend(n) { MAUVE } else { SUBTEXT1 }
}

pub fn day_label(n: i32) -> String {
    format!("{} {}", DOWS[sky::wday(n)], sky::ymd(n).2)
}

/// Where a day's plans light up in its band: rows from, to; and today's.
pub const ROWS: (f32, f32) = (1.0, 6.0);
pub const TODAY_ROWS: (f32, f32) = (1.0, 13.0);

/// The plan at x, and `y` px down the band (`rows` of it): which of the day's.
pub fn plan_at(d: &Day, ax: &Axis, rows: (f32, f32), x: f32, y: f32) -> Option<usize> {
    if y < 0.0 || y >= (rows.1 + 1.0) * PIT {
        return None;
    }
    let most = (((rows.1 - rows.0) + 1.0) / 3.0).floor().max(1.0) as usize;
    let near = |v: f32, a: f32, b: f32| if v < a { a - v } else if v > b { v - b } else { 0.0 };
    let all = d.timed.iter().zip(lanes(d, ax, most)).enumerate();
    all.filter_map(|(k, (p, l))| {
        let (px, pw) = span(p, ax)?;
        let (a, b) = lane_rows(rows.0, rows.1, l);
        let off = near(x, px, px + pw);
        // (The narrow ones are easier to hit than they look.)
        (off <= 4.0).then_some((k, off * 4.0 + near(y, a * PIT, b * PIT)))
    })
    .min_by(|a, b| a.1.total_cmp(&b.1))
    .map(|b| b.0)
}

/// One day as a row, `h` tall (cloth::THIN or WIDE), under a seam `y` tall if
/// a week begins: the gutter (the date, its forecast), the band (its
/// hours: sky, rain, plans), and names over the band or in it.
pub fn row(cv: &mut Canvas, d: &Day, h: f32, y: f32, ax: &Axis, now: &Now) {
    let w = cv.width() as f32;
    let by = y + h - cloth::THIN;
    let past = d.n < now.day;
    let dim = if past { 0.75 } else { 1.0 };
    let (x0, x1) = (ax.x0, ax.end());
    fab(cv, 0.0, y, x0 - 8.0, h, TEXT.a(0.03));
    fab(cv, x1 + PIT, y, w - x1 - PIT, h, TEXT.a(0.03));
    if y > 0.0 {
        seam(cv, 1.5, w);
    }
    if d.known {
        sky_runs(cv, d, ax, by, cloth::THIN, dim, now);
        falls_cells(cv, d, ax, by, 7, dim * 0.9);
    } else {
        // Nobody has looked this far: no hours, rather than free ones.
        let mut b = Batch::default();
        let mut x = x0;
        while x < x1 {
            b.add(x + 2.5, by + 14.5, OVERLAY0.a(0.5), 0.0);
            x += 16.0;
        }
        b.draw(cv);
        d2(cv, x0 + 8.0, by + 4.0, "NOT LOADED", OVERLAY1, 0.0);
    }
    if let Some(a) = d.all.first() {
        let c = a.color.a(0.6 * dim);
        // Over several days: one frame round all of them, its top on the
        // first day, its foot on the last, its sides running through.
        let one = a.first && a.last;
        if a.first || one {
            lit(cv, x0, by, x1 - x0, PIT, c, 0.0);
        }
        if a.last || one {
            lit(cv, x0, by + cloth::THIN - PIT, x1 - x0, PIT, c, 0.0);
        }
        if !one {
            let top = if a.first { by } else { 0.0 };
            for x in [x0, x1 - PIT] {
                lit(cv, x, top, PIT, y + h - top, c, 0.0);
            }
        }
    }
    blocks(cv, d, ax, by, ROWS.0, ROWS.1, if past { 1.0 } else { 0.95 }, now, if h > cloth::THIN { 0.8 } else { 0.5 });
    // The gutter.
    let dc = if past { faded(day_color(d.n, now)) } else { day_color(d.n, now) };
    let mut x = 14.0 + d2(cv, 14.0, y + 4.0, &day_label(d.n), dc, 0.0) + 14.0;
    let (_, m, dd) = sky::ymd(d.n);
    if dd == 1 {
        d2(cv, x, y + 4.0, &MONTHS[m as usize][..3], TEXT, 2.0);
        x += 66.0;
    }
    if let Some(wx) = &d.wx {
        let (rows, c) = wx_look(wx.code, false);
        let (iw, ih) = icon_size(rows, 2.0);
        if h > cloth::THIN {
            let yy = by + 2.0;
            wx_icon(cv, 14.0, yy + ((D2H - ih) / 2.0).round(), rows, 2.0, c, 0.0);
            let w1 = d2(cv, 14.0 + iw + 8.0, yy, &deg(wx.hi), TEXT, 0.0);
            let w2 = d2(cv, 14.0 + iw + 18.0 + w1, yy, &deg(wx.lo), SUBTEXT0, 0.0);
            let most = wx.chance.iter().copied().max().unwrap_or(0);
            if wx.wet() && most >= 30 {
                d2(cv, 14.0 + iw + 28.0 + w1 + w2, yy, &format!("{most}%"), SKY, 0.0);
            }
        } else if x + iw + 8.0 + d2w(&deg(wx.hi)) <= x0 - 12.0 {
            let x = x.max(126.0);
            wx_icon(cv, x, by + 4.0 + ((D2H - ih) / 2.0).round(), rows, 2.0, c.a(dim), 0.0);
            d2(cv, x + iw + 6.0, by + 4.0, &deg(wx.hi), SUBTEXT1.a(dim), 0.0);
        }
    }
    if h > cloth::THIN { over_names(cv, d, ax, by, now) } else { in_names(cv, d, ax, by, now) }
}

/// The time in front of a name that does not say it by where it stands: one
/// before the hours shown.
fn early(p: &Plan, ax: &Axis) -> String {
    if p.from < ax.from() && p.first { format!("{} {}", sky::tshort(p.from), p.label()) } else { p.label() }
}

/// Over the band: when each plan is and what it is, on one line: as many of
/// them as can be named, long names giving way first.
fn over_names(cv: &mut Canvas, d: &Day, ax: &Axis, by: f32, now: &Now) {
    let y = by - 24.0;
    // (Clear of a frame's sides.)
    let mut lines = Lines::new(1, ax.x0, ax.end() - 8.0);
    for p in d.all.iter().filter(|p| p.first || d.n == now.day + 1) {
        if let Some(s) = cut(&p.label(), lines.room(ax.x0 + 8.0).min(420.0)) {
            if let Some((_, at)) = lines.put(ax.x0 + 8.0, d2w(&s)) {
                d2(cv, at, y, &s, p.color, 2.0);
            }
        }
    }
    let bare = lines.taken.clone();
    let mut try_with = |cap: usize| {
        lines.taken = bare.clone();
        let one = |p: &Plan| {
            let (x, _) = span(p, ax)?;
            let time = sky::tshort(p.from);
            let tw = d2w(&time) + 10.0;
            let label = p.label();
            let name = if label.chars().count() > cap { cut(&label, cap as f32 * 18.0)? } else { label.clone() };
            if let Some((_, at)) = lines.put(x, tw + d2w(&name)) {
                return Some((at, time, name, p.color));
            }
            // A little further on: its time says which it is.
            if let Some(at) = lines.after(0, x, tw + d2w(&name)).filter(|at| at - x <= 180.0) {
                lines.taken[0].push((at, at + tw + d2w(&name)));
                return Some((at, time, name, p.color));
            }
            let s = cut(&name, lines.room(x) - tw).filter(|s| s.len() > 6)?;
            let (_, at) = lines.put(x, tw + d2w(&s))?;
            Some((at, time, s, p.color))
        };
        by_worth(d, now).into_iter().filter_map(one).collect::<Vec<_>>()
    };
    let mut best = try_with(usize::MAX);
    for cap in [20, 13, 9] {
        let t = try_with(cap);
        if t.len() > best.len() {
            best = t;
        }
    }
    for (mut at, time, name, c) in best {
        at += d2(cv, at, y, &time, OVERLAY2, 0.0) + 10.0;
        d2(cv, at, y, &name, c, 2.0);
    }
}

const OVERLAY2: Rgba = Rgba::hex(0x9399b2);

/// In a thin row's band: only what is out of the routine gets a name, beside
/// its plan where there is room.
fn in_names(cv: &mut Canvas, d: &Day, ax: &Axis, by: f32, now: &Now) {
    let y = by + 4.0;
    let mut l = Lines::new(1, ax.x0 + 6.0, ax.end());
    l.taken[0].extend(d.timed.iter().filter_map(|p| span(p, ax)).map(|(x, w)| (x + AIR - 6.0, x + w + PIT - AIR + 6.0)));
    let shade = |p: &Plan| if now.past(d.n, p.to) { (faded(p.color), 0.0) } else { (p.color, 1.5) };
    // (Of the last two days all of it: what was missed is looked for there.)
    let of_late = (now.day - 2..now.day).contains(&d.n);
    let mut named: Vec<&Plan> = d.timed.iter().filter(|p| (of_late || !p.routine) && (!p.tail() || p.to >= 480)).collect();
    named.sort_by_key(|p| p.routine);
    for p in named {
        let Some((xa, bw)) = span(p, ax) else { continue };
        let s = early(p, ax);
        let (c, glow) = shade(p);
        let (rx, lx) = (xa + bw + PIT + 8.0, xa - 10.0);
        let sw = d2w(&s);
        // After the plan; before it, only whole and only if it must.
        if l.free(0, rx, rx + sw) || !l.free(0, lx - sw, lx) {
            let Some(s) = cut(&s, l.room(rx)).filter(|c| *c == s || c.len() >= 10) else { continue };
            l.taken[0].push((rx, rx + d2w(&s)));
            d2(cv, rx, y, &s, c, glow);
        } else {
            l.taken[0].push((lx - sw, lx));
            d2(cv, lx - sw, y, &s, c, glow);
        }
    }
    for p in d.all.iter().filter(|p| p.first) {
        // Named once, on its first day, in the first place clear of the rest.
        let Some(s) = cut(&p.label(), 420.0) else { continue };
        let sw = d2w(&s);
        let mut at: Vec<f32> = std::iter::once(ax.x0 + 10.0).chain(l.taken[0].iter().map(|t| t.1 + AIR)).collect();
        at.sort_by(f32::total_cmp);
        if let Some(x) = at.into_iter().find(|&x| l.free(0, x, x + sw)) {
            l.taken[0].push((x, x + sw));
            let (c, glow) = shade(p);
            d2(cv, x, y, &s, c, glow);
        }
    }
}

/// A day as one line of the pleats on the hem.
pub fn pleat(cv: &mut Canvas, d: &Day, ax: &Axis, now: &Now) {
    let w = cv.width() as f32;
    fab(cv, 0.0, 0.0, w, PIT, OVERLAY0.a(0.34));
    if d.n < now.day {
        return;
    }
    for p in &d.timed {
        let Some((x, bw)) = span(p, ax) else { continue };
        lit(cv, x, 0.0, bw, PIT, p.color.a(0.9), 0.0);
    }
}

/// A dotted seam between weeks.
fn seam(cv: &mut Canvas, y: f32, x1: f32) {
    let mut b = Batch::default();
    let mut x = 6.5;
    while x < x1 {
        b.add(x, y + 1.0, OVERLAY0.a(0.6), 0.0);
        x += 8.0;
    }
    b.draw(cv);
}

/// The light behind the chosen day, as wide as the cloth.
pub fn mark(cv: &mut Canvas, ax: &Axis) {
    let h = cv.height() as f32;
    let w = cv.width() as f32;
    fab(cv, 0.0, 0.0, ax.x0 - 8.0, h, LAVENDER.a(0.24));
    fab(cv, ax.x0, 0.0, ax.end() - ax.x0, h, LAVENDER.a(0.16));
    fab(cv, ax.end() + PIT, 0.0, w - ax.end() - PIT, h, LAVENDER.a(0.16));
}

/// Its date, dark on a lavender block, over the one the row has.
pub fn chip(cv: &mut Canvas, n: i32) {
    let label = day_label(n);
    rrect(cv, 8.0, 1.0, d2w(&label) + 12.0, cloth::THIN - 2.0, 4.0, LAVENDER);
    d2(cv, 14.0, 4.0, &label, CRUST, 0.0);
}

/// A row under the pointer: barely lit.
pub fn glow(cv: &mut Canvas, ax: &Axis) {
    let w = cv.width() as f32;
    let h = cv.height() as f32;
    fab(cv, 0.0, 0.0, ax.x0 - 8.0, h, TEXT.a(0.07));
    fab(cv, ax.x0, 0.0, ax.end() - ax.x0, h, TEXT.a(0.05));
    fab(cv, ax.end() + PIT, 0.0, w - ax.end() - PIT, h, TEXT.a(0.07));
}

/// What the plan under the pointer is, for a plate of its own: name and time.
pub fn plate_words(p: &Plan) -> (String, String) {
    (cut(&p.label(), 900.0).unwrap_or_default(), sky::trange(p))
}

pub fn plate_w((name, time): &(String, String)) -> f32 {
    d2w(name) + 12.0 + d2w(time) + 24.0
}

pub fn plate(cv: &mut Canvas, words: &(String, String), c: Rgba) {
    let w = cv.width() as f32;
    rrect(cv, 0.0, 0.0, w, 30.0, 7.0, Rgba::hex(0x1b1b2a));
    rrect_border(cv, 0.0, 0.0, w, 30.0, 7.0, c.a(0.55));
    let x = 12.0 + d2(cv, 12.0, 5.0, &words.0, c, 2.0) + 12.0;
    d2(cv, x, 5.0, &words.1, SUBTEXT1, 0.0);
}

// ---- the panel ----------------------------------------------------------------------

pub const PANEL_W: f32 = 456.0;
/// The panel's own cloth.
const PIT_C: Rgba = Rgba::hex(0x0c0c15);

/// How wide a date can get ("WED 28"), so what follows it does not move from
/// day to day.
fn date_w() -> f32 {
    DOWS.iter().flat_map(|d| (10..=31).map(move |n| big_w(&format!("{d} {n}")))).fold(0.0, f32::max)
}

/// The panel's cloth, its corners round.
pub fn slab(cv: &mut Canvas) {
    let (w, h) = (cv.width() as f32, cv.height() as f32);
    rrect(cv, 0.0, 0.0, w, h, 12.0, PIT_C);
    fab(cv, 4.0, 4.0, w - 8.0, h - 8.0, TEXT.a(0.03));
    rrect_border(cv, 0.0, 0.0, w, h, 12.0, LAVENDER.a(0.28));
}

/// The chosen day in full, as tall as the canvas: its date, weather and sun, what is on
/// all day, and then a list: when, what, where, a door to the call, and the
/// free hours between. Its hits are in its own coordinates.
pub fn panel(cv: &mut Canvas, st: &State, d: &Day, now: &Now) -> Vec<Hit> {
    let (w, h) = (cv.width() as f32, cv.height() as f32);
    let mut hits = vec![];
    let (x, right) = (22.0, w - 18.0);
    let (past, today) = (d.n < now.day, d.n == now.day);
    let (_, mm, dd) = sky::ymd(d.n);
    big(cv, x, 18.0, &format!("{} {dd}", DOWS[sky::wday(d.n)]), if sky::weekend(d.n) { MAUVE } else { TEXT }, 3.0);
    let xx = x + date_w() + 22.0;
    d2(cv, xx, 16.0, &format!("{}", &MONTHS[mm as usize][..MONTHS[mm as usize].len().min(9)]), SUBTEXT0, 0.0);
    d2(cv, xx, 40.0, &sky::rel(d.n, now.day), if today { PEACH } else { SUBTEXT1 }, if today { 2.0 } else { 0.0 });
    // Shut.
    crate::ui::dots::icon_slots(cv, right - 16.0, 20.0, &["#...#", ".#.#.", "..#..", ".#.#.", "#...#"], 2.0, 1.0, SUBTEXT0, 0.0, &[]);
    hits.push(Hit { x: right - 32.0, y: 4.0, w: 46.0, h: 46.0, act: Act::Shut });
    let mut y = 74.0;
    if let Some(wx) = &d.wx {
        let (rows, c) = wx_look(wx.code, false);
        let (iw, ih) = icon_size(rows, 3.0);
        wx_icon(cv, x, y + ((31.0 - ih) / 2.0).round(), rows, 3.0, c, 2.0);
        let mut xx = x + iw + 14.0;
        xx += big(cv, xx, y, &deg(wx.hi), TEXT, 3.0) + 12.0;
        xx += d2(cv, xx, y + 11.0, &deg(wx.lo), SUBTEXT0, 0.0) + 18.0;
        let s = if today { sky::rain_from(wx, (now.min / 60) as usize) } else { sky::rain_words(wx) };
        let falls = s.is_some();
        let s = s.filter(|s| d2w(s) <= right - xx).unwrap_or_else(|| weather::word(wx.code).into());
        d2(cv, xx, y + 11.0, &s, if falls || wx.wet() { SKY } else if wx.sunny() { YELLOW } else { SUBTEXT1 }, 0.0);
        y += 42.0;
    } else if !past && st.weather.status == weather::Status::Failed {
        d2(cv, x, y, "NO CONNECTION", OVERLAY1, 0.0);
        y += 28.0;
    }
    d2(cv, x, y, &format!("DAYLIGHT {} - {}", sky::tclock(d.sun.0), sky::tclock(d.sun.1)), OVERLAY2, 0.0);
    y += 34.0;
    for p in &d.all {
        lit(cv, x, g4(y) + PIT, 12.0, 12.0, p.color.a(0.95), 0.0);
        if let Some(s) = cut(&p.label(), right - x - 22.0 - 12.0 - d2w("ALL DAY")) {
            let sw = d2(cv, x + 22.0, y, &s, p.color, 2.0);
            d2(cv, x + 22.0 + sw + 12.0, y, "ALL DAY", OVERLAY2, 0.0);
        }
        y += 25.0;
    }
    if !d.all.is_empty() {
        y += 8.0;
    }
    if !d.known {
        d2(cv, x, y + 10.0, "NOT LOADED", OVERLAY1, 0.0);
        return hits;
    }
    if d.timed.is_empty() {
        let s = if !st.calendar.shown() { "NO CALENDARS" } else if d.all.is_empty() { "NOTHING PLANNED" } else { "NOTHING ELSE" };
        d2(cv, x, y + 10.0, s, OVERLAY1, 0.0);
        return hits;
    }
    // The list, as airy as there is room for.
    struct Item<'a> {
        p: &'a Plan,
        name: Vec<String>,
        place: Option<String>,
        free: i32,
    }
    const LINE: f32 = 25.0;
    let tx = x + 100.0;
    let max_c = ((right - tx) / 18.0).floor() as usize;
    let mut busy = 0;
    let mut items: Vec<Item> = vec![];
    for p in &d.timed {
        let mut name = sky::wrap(&p.label(), max_c);
        if name.len() > 2 {
            // (Two lines of it, and the dots that say there is more.)
            let more = name.split_off(1).join(" ");
            name.push(more);
        }
        for s in &mut name {
            *s = cut(s, right - tx).unwrap_or_default();
        }
        let free = if busy >= 480 || (busy > 0 && p.from > busy) { p.from - busy } else { 0 };
        items.push(Item { p, name, place: cut(&p.place.to_uppercase(), right - tx).filter(|s| !s.is_empty()), free: if past { 0 } else { free } });
        busy = busy.max(p.to);
    }
    let tall = |i: &Item, tight: u8| {
        let names = if tight >= 2 { 1 } else { i.name.len() };
        let place = (i.place.is_some() || i.p.link.is_some()) && tight < 3;
        names as f32 * LINE + if tight < 3 { LINE } else if place { 0.0 } else { 0.0 } + if i.free >= 60 && tight < 1 { 34.0 } else { 0.0 } + if tight >= 2 { 6.0 } else { 14.0 }
    };
    let room = h - 14.0 - y;
    let tight = (0..3).find(|&t| items.iter().map(|i| tall(i, t)).sum::<f32>() <= room).unwrap_or(3);
    let (mut left, mut b) = (items.len(), Batch::default());
    for (k, i) in items.iter().enumerate() {
        let need = tall(i, tight);
        if y + need + if left > 1 { LINE } else { 0.0 } > h - 14.0 {
            // (What is over makes way for what is to come.)
            d2(cv, tx, y + 2.0, &format!("+{left} MORE"), SUBTEXT1, 0.0);
            break;
        }
        left -= 1;
        if i.free >= 60 && tight < 1 && k > 0 {
            let (fh, fm) = (i.free / 60, i.free % 60);
            d2(cv, tx, y + 2.0, &if fm == 0 { format!("FREE {fh}H") } else { format!("FREE {fh}H {fm}M") }, OVERLAY0, 0.0);
            let mut yy = g4(y);
            while yy < y + 26.0 {
                b.add(tx - 11.5, yy + 2.5, OVERLAY0.a(0.5), 0.0);
                yy += 2.0 * PIT;
            }
            y += 34.0;
        }
        let p = i.p;
        let over = now.past(d.n, p.to);
        let on = today && !over && p.from <= now.min;
        let c = if over { faded(p.color) } else { p.color };
        let t = sky::tshort(p.from);
        d2(cv, tx - 26.0 - d2w(&t), y, &t, if on { PEACH } else if over { OVERLAY1 } else { TEXT }, if on { 2.0 } else { 0.0 });
        let y0 = y;
        for s in i.name.iter().take(if tight >= 2 { 1 } else { 2 }) {
            d2(cv, tx, y, s, c, if over { 0.0 } else { 2.0 });
            y += LINE;
        }
        if tight < 3 {
            // When it ends and where; the door to a call.
            let mut xx = tx + d2(cv, tx, y, &sky::trange(p), if over { OVERLAY1 } else { SUBTEXT1.a(0.85) }, 0.0) + 14.0;
            if let Some(url) = p.link.clone().filter(|_| !over) {
                let jw = d2w("JOIN") + 20.0;
                let xj = right - jw;
                pill(cv, xj, y - 6.0, "JOIN", PEACH, on || p.wait(now) <= 15 && p.wait(now) > 0);
                hits.push(Hit { x: xj, y: y - 8.0, w: jw, h: 34.0, act: Act::Join(url) });
                xx = xx.max(tx);
                if let Some(s) = i.place.as_ref().filter(|s| xx + d2w(s) <= xj - 10.0) {
                    d2(cv, xx, y, s, OVERLAY2, 0.0);
                }
            } else if let Some(s) = i.place.as_ref().and_then(|s| cut(s, right - xx)) {
                d2(cv, xx, y, &s, OVERLAY2, 0.0);
            }
            y += LINE;
        }
        lit(cv, g4(tx - 16.0), g4(y0), 2.0 * PIT, (g4(y - 6.0) - g4(y0)).max(PIT), c.a(if over { 0.4 } else { 0.95 }), if over { 0.0 } else { 0.8 });
        y += if tight >= 2 { 6.0 } else { 14.0 };
    }
    b.draw(cv);
    hits
}

// ---- the little month -----------------------------------------------------------------

/// How large the little month is.
pub const INDEX: (f32, f32) = (152.0, 204.0);

/// The month being looked at as a grid of blocks, brighter where more is on:
/// for finding a date and going far. Those on show stand out; a click goes
/// there.
pub fn index(cv: &mut Canvas, st: &State, mo: i32, shown: (i32, i32), sel: i32, now: &Now) -> Vec<Hit> {
    let mut hits = vec![];
    let (first, n) = (sky::month_first(mo), sky::month_days(mo));
    let away = sel != now.day || shown.0 != now.day + 1;
    let weeks = (n - 1 + sky::wday(first) as i32) / 7 + 1;
    rrect(cv, 0.0, 0.0, cv.width() as f32, 36.0 + weeks as f32 * 20.0 + if away { 44.0 } else { 4.0 }, 8.0, Rgba(17, 17, 28, 0.94));
    let name = &MONTHS[mo.rem_euclid(12) as usize][..3];
    let year = format!("{:02}", mo.div_euclid(12).rem_euclid(100));
    let nw = d2(cv, 26.0, 4.0, name, TEXT, 2.0);
    d2(cv, 26.0 + nw + 8.0, 4.0, &year, OVERLAY1, 0.0);
    for (x, rows, d) in [(4.0, LEFT, -1), (130.0, RIGHT, 1)] {
        crate::ui::dots::icon_slots(cv, x, 4.0, rows, 2.0, 1.0, SUBTEXT1, 0.0, &[]);
        hits.push(Hit { x: x - 6.0, y: 0.0, w: 30.0, h: 30.0, act: Act::Month(d) });
    }
    let at = |d: i32| {
        let k = d - first + sky::wday(first) as i32;
        (4.0 + (k % 7) as f32 * 20.0, 36.0 + (k / 7) as f32 * 20.0)
    };
    for d in first..first + n {
        let (x, y) = at(d);
        let day = Day::get(st, d, None);
        let plans = day.timed.len() + day.all.len();
        let seen = (shown.0..=shown.1).contains(&d) || (now.day - 2..=now.day).contains(&d);
        let c = if d == now.day { TEXT } else if sky::weekend(d) { MAUVE } else { LAVENDER };
        let a = if !day.known { 0.06 } else { [0.14, 0.32, 0.5, 0.75][plans.min(3)] } * if seen { 1.0 } else { 0.6 };
        fab(cv, x, y, 16.0, 16.0, c.a(if d == now.day { 0.95 } else { a }));
        if d == sel && sel != now.day {
            rrect_border(cv, x - 2.0, y - 2.0, 20.0, 20.0, 3.0, LAVENDER);
        }
        hits.push(Hit { x: x - 2.0, y: y - 2.0, w: 20.0, h: 20.0, act: Act::Pick(d) });
    }
    if away {
        let (_, y) = at(first + n - 1);
        let w = pill(cv, 4.0, y + 28.0, "TODAY", LAVENDER, false);
        hits.push(Hit { x: 4.0, y: y + 28.0, w, h: 30.0, act: Act::Today });
    }
    hits
}

const LEFT: &[&str] = &["...#", "..##", ".###", "####", ".###", "..##", "...#"];
const RIGHT: &[&str] = &["#...", "##..", "###.", "####", "###.", "##..", "#..."];

/// How wide the calendars' names are together, or as much as there is room for.
pub fn legend_w(st: &State, room: f32) -> f32 {
    let one = |c: &crate::calendar::Cal| {
        let name = c.label.split('@').next().unwrap_or("").to_uppercase();
        18.0 + d2w(&cut(&name, 216.0).unwrap_or(name)) + 22.0
    };
    (st.calendar.cals.iter().map(one).sum::<f32>() - 22.0).min(room)
}

/// The calendars and their colours, as many as fit in `room`; one that
/// stopped updating first, hollow and red.
pub fn legend(cv: &mut Canvas, st: &State, x: f32, y: f32, room: f32) {
    let now = crate::when::now(st);
    let mut v: Vec<_> = st.calendar.cals.iter().collect();
    v.sort_by_key(|c| !c.stale(now));
    let (mut at, end) = (x, x + room);
    for (k, c) in v.iter().enumerate() {
        let left = v.len() - k;
        let name = c.label.split('@').next().unwrap_or("").to_uppercase();
        let name = cut(&name, 216.0).unwrap_or(name);
        let w = 18.0 + d2w(&name);
        if at + w + if left > 1 { 50.0 } else { 0.0 } > end {
            d2(cv, at, y, &format!("+{left}"), SUBTEXT0, 0.0);
            break;
        }
        if c.stale(now) {
            lit(cv, g4(at), 4.0, 12.0, 12.0, RED.a(0.35), 0.0);
            lit(cv, g4(at) + 4.0, 8.0, 4.0, 4.0, RED, 0.0);
        } else {
            lit(cv, g4(at), 4.0, 12.0, 12.0, c.color().a(0.95), 0.0);
        }
        d2(cv, g4(at) + 18.0, y, &name, SUBTEXT0, 0.0);
        at += w + 22.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// However narrow the screen and whatever hour it begins at, no hour's
    /// name touches another's, and noon and midnight are there.
    #[test]
    fn the_hours_keep_apart() {
        for w in [1280.0, 1366.0, 1536.0, 1600.0, 1920.0, 2560.0, 3840.0] {
            for (first, min) in [(0, 100), (6, 800)] {
                let v = hours(&Axis::ruler(w, &Now { t: 0, day: 0, min, first }));
                for (k, a) in v.iter().enumerate() {
                    assert!(v[k + 1..].iter().all(|b| a.1 + d2w(&a.2) < b.1 || b.1 + d2w(&b.2) < a.1), "{w} {first}: {v:?}");
                }
                assert!([first, 12, 24].iter().all(|h| v.iter().any(|o| o.0 == *h)), "{w} {first}: {v:?}");
                assert!(w < 1920.0 || v.len() as i32 == 25 - first, "{w} {first}: all of them: {v:?}");
            }
        }
    }
}
