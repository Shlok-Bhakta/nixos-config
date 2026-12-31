// The column at the curtain's right: the chosen day in full. It is part of
// the cloth, always there, one lit shape with that day's row. What it says:
// the date, the weather, what is on all day, what was left undone (with a box
// to tick), what is over in a line each, now, and what comes with when, where
// and a way into the call, and the free hours between.
//
// Nothing of a day is left out while there is room: as it gets less, first the
// free hours go, then what is over becomes one line, then what comes takes one
// line each, and only then is the rest counted.
use super::layouts::{deg, ink, wx_look, Act, Hit, Sheet};
use super::loose::{self, whose};
use super::paint::*;
use super::sky::{self, Day, Plan, Wx, MONTHS, WEEKDAYS};
use crate::theme::*;
use crate::ui::draw::{dots, Rgba};
use crate::ui::{rrect, rrect_border};

/// Its margins, and where the names begin.
const LEFT: f32 = 24.0;
const RIGHT: f32 = 28.0;
const NAME: f32 = 132.0;
/// Up to where the times go.
const TIME: f32 = NAME - 34.0;
/// Where the list begins.
const LIST: f32 = 104.0;
/// The tightest it gets.
const MOST: u8 = 3;

/// How tight day `d` has to be told to fit into `room` px.
pub fn tight(pen: &mut Pen, s: &Sheet, d: &Day, w: f32, room: f32) -> u8 {
    (0..MOST).find(|&t| draw(pen, s, d, w, t, f32::MAX).0 <= room).unwrap_or(MOST)
}

/// How tall the whole of it is.
pub fn height(t: &mut crate::ui::text::Text, s: &Sheet, d: &Day, w: f32) -> f32 {
    draw(&mut Pen::dry(t), s, d, w, 0, f32::MAX).0
}

/// The day, `w` wide, told as `tight` as that and in no more than `room`:
/// how tall it is, and what in it takes clicks.
pub fn draw(pen: &mut Pen, s: &Sheet, d: &Day, w: f32, tight: u8, room: f32) -> (f32, Vec<Hit>) {
    let (st, now) = (s.st, s.now);
    let right = w - RIGHT;
    let (past, today) = (d.n < now.day, d.n == now.day);
    let mut hits = vec![];
    head(pen, s, d, right);
    let mut y = LIST;

    // The timer that runs. A click opens its window (sand/).
    if let Some(t) = st.timer.current.as_ref().filter(|_| today) {
        let c = t.color();
        let mins = ((t.left(now.t) + 59) / 60) as i32;
        pen.right(TIME, y, &if t.paused.is_some() { "Paused".into() } else { sky::tclock(sky::minute(t.end)) }, 16.0, c, false);
        pen.on(|cv| diamond(cv, NAME - 20.0, y - 6.0, 1, c));
        let x = NAME + pen.put(NAME, y, &sky::proper(&t.name()), 18.0, c, false) + 10.0;
        pen.put(x, y, &format!("{} left", sky::lasting(mins)), 16.0, SUBTEXT0, false);
        hits.push(Hit { x: LEFT, y: y - 20.0, w: right - LEFT, h: 28.0, act: Act::Timer });
        y += 28.0;
    }
    // (Where there is little room the timed ones come first: a few of these,
    // and how many more.)
    let undone: Vec<u64> = s.loose.iter().map(|l| l.key).collect();
    let all: Vec<&Plan> = d.all.iter().filter(|p| !past || !undone.contains(&loose::key(p))).collect();
    let few = if tight >= 3 && room < f32::MAX { (((room - y) / 28.0) as usize).saturating_sub(s.loose.len() + 4).max(1) } else { usize::MAX };
    let few = if all.len() > few { few - 1 } else { all.len() };
    for p in &all[..few] {
        let c = if past { DIM } else if p.trip() { MAUVE } else { TEXT };
        pen.right(TIME, y, "All day", 16.0, SUBTEXT0, false);
        pen.on(|cv| diamond(cv, NAME - 20.0, y - 6.0, 1, if p.trip() { MAUVE } else { ROSEWATER }));
        let days = (p.end - p.start + 43200) / 86400;
        let which = if p.trip() && days > 1 { format!("day {} of {days}", (sky::midnight(d.n) - p.start + 43200) / 86400 + 1) } else { String::new() };
        let ww = pen.w(&which, 16.0, false);
        let name = pen.cut(&p.name(), 18.0, right - NAME - ww - 10.0);
        let x = NAME + pen.put(NAME, y, &name, 18.0, c, false) + 10.0;
        pen.put(x, y, &which, 16.0, SUBTEXT0, false);
        y += 28.0;
    }
    if few < all.len() {
        pen.right(TIME, y, "All day", 16.0, SUBTEXT0, false);
        pen.put(NAME, y, &format!("+{} more", all.len() - few), 17.0, PEACH, true);
        y += 28.0;
    }
    // What was left undone: in today's list, and in that of its own day.
    let mine = |l: &&loose::Loose| today || l.day == d.n;
    for l in s.loose.iter().filter(mine) {
        let c = if l.done { DIM } else { YELLOW };
        if today {
            pen.right(TIME, y, whose(l.day, now.day), 16.0, c, false);
        }
        pen.on(|cv| {
            rrect_border(cv, NAME - 26.0, y - 13.0, 15.0, 15.0, 4.0, c);
            if l.done {
                rrect(cv, NAME - 23.0, y - 10.0, 9.0, 9.0, 2.0, c);
            }
        });
        let says = if l.done { "done" } else { "left over" };
        let sw = pen.w(says, 16.0, false);
        let name = pen.cut(&l.name, 18.0, right - NAME - sw - 10.0);
        let x = NAME + pen.put(NAME, y, &name, 18.0, c, false) + 10.0;
        pen.put(x, y, says, 16.0, if l.done { DIM } else { SUBTEXT0 }, false);
        hits.push(Hit { x: LEFT, y: y - 20.0, w: right - LEFT, h: 28.0, act: Act::Tick(l.key) });
        y += 28.0;
    }
    if y > LIST {
        y += 10.0;
    }
    if !d.known {
        pen.put(if y == LIST { LEFT } else { NAME }, y, "Not loaded yet", 18.0, DIM, false);
        return (y + 12.0, hits);
    }
    let list: Vec<&Plan> = d.timed.iter().filter(|p| !past || !undone.contains(&loose::key(p))).collect();
    if list.is_empty() && y == LIST {
        let says = if st.calendar.shown() { "Nothing planned" } else { "No calendars yet" };
        pen.put(LEFT, y, says, 18.0, DIM, false);
        y += 28.0;
    }

    let (over, coming): (Vec<&&Plan>, Vec<&&Plan>) = list.iter().partition(|p| told(p, d.n, now) == Told::Over);
    let now_line = |pen: &mut Pen, y: &mut f32| {
        pen.right(TIME, *y, &sky::tclock(now.min), 16.0, LAVENDER, true);
        let line: Vec<(f32, f32)> = (0..((right - NAME + 22.0) / PIT) as i32).map(|k| (NAME - 22.0 + k as f32 * PIT, *y - 8.0)).collect();
        pen.on(|cv| dots(cv, &line, 2.8, LAVENDER, 0.0, 0));
        *y += 28.0;
    };
    // What is over: a line each, or (tight) one for all of it.
    if tight >= 2 && !past && over.len() > 1 {
        pen.put(NAME, y, &format!("{} earlier", over.len()), 16.0, DIM, false);
        y += 27.0;
    } else {
        for (k, p) in over.iter().enumerate() {
            if y + 54.0 > room && k + 1 < over.len() {
                pen.put(NAME, y, &format!("+{} more", over.len() - k), 16.0, DIM, false);
                return (y + 12.0, hits);
            }
            line(pen, d, p, y, right, DIM, DIM);
            y += 27.0;
        }
    }
    let mut busy = over.iter().map(|p| p.end).max();
    let mut told_now = !today;
    for (k, p) in coming.iter().enumerate() {
        if !told_now && p.wait(now) > 0 {
            now_line(pen, &mut y);
            told_now = true;
        }
        // The free hours before it (today, those still to come).
        let free = busy.map_or(0, |b| ((p.start - b) / 60) as i32);
        if tight == 0 && free >= 90 && (!today || busy.is_some_and(|b| b >= now.t)) {
            pen.put(NAME, y - 3.0, &format!("{} free", sky::lasting(free)), 15.0, DIM, false);
            pen.on(|cv| dots(cv, &[(NAME - 20.0, y - 15.0), (NAME - 20.0, y - 8.0), (NAME - 20.0, y - 1.0)], 2.4, Rgba::hex(0x4a4c64), 0.0, 0));
            y += 26.0;
        }
        busy = busy.max(Some(p.end));
        let need = if tight >= 3 { 27.0 } else { 57.0 };
        if y + need + 27.0 > room && k + 1 < coming.len() {
            pen.put(NAME, y, &format!("+{} more", coming.len() - k), 17.0, PEACH, true);
            y += 27.0;
            return (y, hits);
        }
        if tight >= 3 {
            let t = told(p, d.n, now);
            line(pen, d, p, y, right, ink(t), if t == Told::Plain { TEXT } else { ink(t) });
            if let Some(url) = p.link.clone() {
                hits.push(Hit { x: LEFT, y: y - 20.0, w: right - LEFT, h: 27.0, act: Act::Join(url) });
            }
            y += 27.0;
        } else {
            y = whole(pen, s, d, p, y, right, &mut hits);
        }
    }
    if !told_now {
        now_line(pen, &mut y);
    }
    // Once today is over: what tomorrow begins with.
    if today && coming.is_empty() && tight == 0 {
        if let Some(p) = s.day(d.n + 1).timed.iter().find(|p| p.first) {
            let when = format!("Tomorrow from {}", sky::oclock(p.from));
            pen.put(NAME, y + 6.0, &when, 16.0, SUBTEXT0, false);
            let name = pen.cut(&p.name(), 18.0, right - NAME);
            pen.put(NAME, y + 30.0, &name, 18.0, TEXT, false);
            y += 48.0;
        }
    }
    (y - 8.0, hits)
}

/// The weekday, the date and how far that is; at the right the weather.
fn head(pen: &mut Pen, s: &Sheet, d: &Day, right: f32) {
    let now = s.now;
    let (_, m, dd) = sky::ymd(d.n);
    let today = d.n == now.day;
    let night = today && now.min >= sky::NIGHT;
    let name = WEEKDAYS[sky::wday(d.n)];
    // (After midnight it is still the evening before.)
    let long = format!("{name} night");
    let room = right - LEFT - if d.wx.is_some() { 130.0 } else { 0.0 };
    let name = if night && pen.w(&long, 30.0, true) <= room { &long } else { name };
    pen.put(LEFT, 34.0, name, 30.0, HIGH, true);
    let away = if night { "Tonight".into() } else { sky::away(d.n, now.day) };
    let x = LEFT + pen.put(LEFT, 63.0, &format!("{} {dd}  ·  {away}", sky::proper(MONTHS[m as usize])), 17.0, if today { PEACH } else { SUBTEXT0 }, false);
    let Some(wx) = &d.wx else { return };
    let (rows, c) = wx_look(wx.code, false);
    let (iw, ih) = icon_size(rows, 4.0);
    let tw = pen.right(right, 34.0, &deg(wx.hi), 26.0, HIGH, true);
    pen.on(|cv| {
        wx_icon(cv, (right - tw - 14.0 - iw).round(), (25.0 - ih / 2.0).round(), rows, 4.0, c);
    });
    let word = sky::proper(crate::weather::word(wx.code));
    let rain = sky::rain(wx, if today { Wx::slot(now.min) } else { 0 });
    let c = if rain.is_some() { SKY } else { SUBTEXT0 };
    let says = rain.into_iter().flatten().chain([word]).find(|s| pen.w(s, 17.0, false) <= right - x - 20.0);
    pen.right(right, 63.0, &says.unwrap_or_default(), 17.0, c, false);
}

/// The dots beside a plan, from y0 to y1.
fn bar(pen: &mut Pen, p: &Plan, y0: f32, y1: f32, c: Rgba) {
    pen.on(|cv| {
        if p.moment() {
            return diamond(cv, NAME - 20.0, y0 + 6.0, 1, c);
        }
        let mut v = vec![];
        let mut y = y0;
        while y < y1 {
            for x in [NAME - 24.0, NAME - 20.0] {
                if !p.unsure || y == y0 || y + PIT >= y1 || ((y - y0) / PIT) as i32 % 2 == 0 {
                    v.push((x + 1.0, y));
                }
            }
            y += PIT;
        }
        dots(cv, &v, DOT, c, 0.0, 0);
    });
}

/// A plan in one line.
fn line(pen: &mut Pen, d: &Day, p: &Plan, y: f32, right: f32, name: Rgba, time: Rgba) {
    let _ = d;
    pen.right(TIME, y, &sky::tshort(sky::minute(p.start)), 17.0, time, false);
    let c = if name == DIM { ROSEWATER.a(0.34) } else if name == TEXT { ROSEWATER } else { name };
    bar(pen, p, y - 13.0, y + 7.0, c);
    let mut room = right - NAME;
    if p.link.is_some() && name != DIM {
        room -= pen.right(right, y, "Join", 16.0, PEACH, true) + 12.0;
    }
    let s = pen.cut(&p.name(), 17.0, room);
    pen.put(NAME, y, &s, 17.0, name, false);
}

/// A plan with all there is to say: its name in full, until when and where,
/// and the way into its call. Where the next one begins.
fn whole(pen: &mut Pen, s: &Sheet, d: &Day, p: &Plan, y0: f32, right: f32, hits: &mut Vec<Hit>) -> f32 {
    let now = s.now;
    let t = told(p, d.n, now);
    let c = ink(t);
    pen.right(TIME, y0, &sky::tshort(sky::minute(p.start)), 17.0, if t == Told::Next { PEACH } else { TEXT }, false);
    let door = if p.link.is_some() { 92.0 } else { 0.0 };
    let name = if t == Told::Due { RED } else { HIGH };
    let n = pen.para(NAME, y0, &p.name(), 19.0, name, right - NAME - door, 2, 23.0);
    let y = y0 + n as f32 * 23.0;
    let mut x = NAME;
    if t == Told::Next {
        x += pen.put(x, y, &sky::wait(p.wait(now)), 16.0, PEACH, false) + 12.0;
    }
    let mut says = if !p.moment() {
        format!("Until {}", sky::ends(p, d.n))
    } else if d.n == now.day && p.from >= 1200 {
        "Due tonight".into()
    } else {
        format!("Due {}", sky::oclock(p.from))
    };
    if !p.place.is_empty() && !p.place.contains("://") {
        says += &format!("  ·  {}", p.place);
    }
    if p.unsure {
        says += "  ·  not answered";
    }
    let room = right - x - if n == 1 { door } else { 0.0 };
    let says = pen.cut(&says, 16.0, room);
    pen.put(x, y, &says, 16.0, SUBTEXT0, false);
    bar(pen, p, y0 - 13.0, y + 5.0, if t == Told::Plain { ROSEWATER } else { c });
    if let Some(url) = p.link.clone() {
        let (bx, by) = (right - 76.0, y0 - 20.0);
        let near = t == Told::Next || d.n == now.day && p.from <= now.min;
        pen.on(|cv| if near { rrect(cv, bx, by, 76.0, 36.0, 9.0, PEACH) } else { rrect_border(cv, bx, by, 76.0, 36.0, 9.0, PEACH) });
        pen.mid(bx + 38.0, y0 + 4.0, "Join", 18.0, if near { BASE } else { PEACH }, true);
        hits.push(Hit { x: bx, y: by, w: 76.0, h: 36.0, act: Act::Join(url) });
    }
    y + 34.0
}
