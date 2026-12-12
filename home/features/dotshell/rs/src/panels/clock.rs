// ClockPanel.qml: the date, a month calendar (scroll to change month, click
// the date to come back), today's hours, five days as thermal candles, a
// month of moons, and the year with its daylight underneath. Laid out wide in
// three columns: the forecast with a timer under it; the calendar in the
// middle, under the clock; the moons over the year. With calendars set up
// (calendar.rs), dates carry a dot per event and can be clicked, and an
// agenda under the month lists the chosen day, or what is next.
use super::kit::{right, rule, R};
use super::Panel;
use crate::calendar::{Calendars, Event};
use crate::state::State;
use crate::theme::*;
use crate::ui::dots::{grid, js_round, text, text_sized, text_sized_w, text_w, Cell, TEXT_H};
use crate::ui::draw::Rgba;
use crate::ui::chip::{mini, mini_w};
use crate::ui::text::Style;
use crate::ui::{fill, rrect, rrect_border, Ui};
use crate::view::Cx;
use crate::weather::{self, Status};
use crate::when::{self, DAYS, MONTHS};
use std::f64::consts::PI;

pub struct Clock {
    /// Months from this one; each opening starts on this month.
    pub(super) offset: i32,
    /// The day whose events the agenda lists: (year, month 0-11, day).
    pub(super) preview: Option<i32>,
    expanded: bool,
    pub(super) selected: Option<(i32, i32, i32)>,
}

impl Clock {
    pub fn new(st: &mut State) -> Clock {
        weather::refresh(st);
        crate::calendar::opened(st);
        let selected = st.calendar.pick.take();
        let t = when::local(when::now(st));
        let offset = selected.map_or(0, |(y, m, _)| (y * 12 + m) - (t.year * 12 + t.month));
        Clock { offset, selected, expanded: selected.is_some(), preview: None }
    }
}

/// The agenda's rows, always all of them so the panel keeps its height.
const ROWS: usize = 4;
const ROW_H: f32 = 28.0;
/// The bar's small LED font: 2px dots 1px apart, 14px tall.
const MINI: (f32, f32) = (2.0, 1.0);
const MINI_H: f32 = 14.0;

/// "4:30" and "PM" (or the 24-hour time and nothing).
pub(super) fn clock_time(t: i64) -> (String, &'static str) {
    let tm = when::local(t);
    if crate::theme::CLOCK24 {
        return (format!("{}:{:02}", tm.hour, tm.min), "");
    }
    let h = if tm.hour % 12 == 0 { 12 } else { tm.hour % 12 };
    (format!("{h}:{:02}", tm.min), if tm.hour < 12 { "AM" } else { "PM" })
}

/// Under the month: the chosen day's events, or today's and what comes next.
fn agenda(ui: &mut Ui, cal: &Calendars, picked: Option<(i32, i32, i32)>, now: i64) {
    rule(ui);
    let (x, w) = (ui.x, ui.w);
    let y = ui.next(0.0);
    let t = when::local(now);
    let today = when::make(t.year, t.month, t.day, 0);
    let (title, items, day) = match picked {
        Some((yy, mm, dd)) => {
            let (from, to) = (when::make(yy, mm, dd, 0), when::make(yy, mm, dd + 1, 0));
            let d = when::date(yy, mm, dd);
            let title = if from == today { "TODAY".to_string() } else { format!("{} {} {}", DAYS[d.wday as usize], d.day, MONTHS[d.month as usize]) };
            (title, cal.day(from, to), Some(from))
        }
        None => ("NEXT UP".to_string(), cal.upcoming(now, ROWS), None),
    };
    let tw = text_w(&title);
    ui.paint(|pm, _| text(pm, x, y, &title, if picked.is_some() { MAUVE } else { TEXT }, GLOW, 1));
    if picked.is_some() {
        // Back to what is next.
        ui.hit(x, y - 4.0, tw + 8.0, TEXT_H + 8.0, "cal:back");
    }
    // The calendars on the right, a dot and a name each; just the dots when
    // the names do not fit.
    let names: Vec<(f32, &str, Rgba)> = cal.cals.iter().map(|c| (ui.measure(&c.label, Style::new(12.0, OVERLAY1), Some(160.0)).0, c.label.as_str(), c.color())).collect();
    let full: f32 = names.iter().map(|n| 10.0 + n.0).sum::<f32>() + 14.0 * names.len().saturating_sub(1) as f32;
    let with_names = full <= w - tw - 24.0;
    let mut lx = x + w - if with_names { full } else { names.len() as f32 * 12.0 - 8.0 };
    for (nw, label, c) in names {
        let ly = y + ((TEXT_H - 4.0) / 2.0).round();
        ui.paint(|pm, _| crate::ui::draw::dots(pm, &[(lx, ly)], 4.0, c, GLOW, 1));
        if with_names {
            ui.label(lx + 10.0, y + 3.0, label, Style::new(12.0, OVERLAY1), Some(160.0));
            lx += 10.0 + nw + 14.0;
        } else {
            lx += 12.0;
        }
    }
    ui.advance(TEXT_H);

    let y = ui.next(2.0);
    let fits = if items.len() > ROWS { ROWS - 1 } else { items.len() };
    let labels: Vec<(String, &str)> = items.iter().take(fits).map(|e| when_label(e, now, today, day)).collect();
    // Titles line up after the widest time.
    let time_w = labels.iter().map(|(m, s)| mini_w(m, MINI.0, MINI.1) + if s.is_empty() { 0.0 } else { 4.0 + mini_w(s, MINI.0, MINI.1) }).fold(60.0, f32::max) + 18.0;
    for (k, (e, label)) in items.iter().zip(&labels).enumerate() {
        event_row(ui, cal, e, x, y + k as f32 * ROW_H, w, now, label, time_w);
    }
    if items.len() > ROWS {
        let more = format!("+{} MORE", items.len() - fits);
        let ry = y + fits as f32 * ROW_H + ((ROW_H - MINI_H) / 2.0).round();
        ui.paint(|pm, _| mini(pm, x + 14.0, ry, &more, MINI.0, MINI.1, OVERLAY1, GLOW));
    }
    if items.is_empty() {
        let note = if day.is_some() { "Nothing on the calendar" } else { "Nothing coming up" };
        ui.label(x + 14.0, y + 5.0, note, Style::new(13.0, OVERLAY0), None);
    }
    ui.advance(ROWS as f32 * ROW_H - 4.0);
}

/// When an agenda row's event is, for its time column: words, then a dim suffix.
pub(super) fn when_label(e: &Event, now: i64, today: i64, day: Option<i64>) -> (String, &'static str) {
    let t = when::local(today);
    let tomorrow = when::make(t.year, t.month, t.day + 1, 0);
    match day {
        Some(from) if e.all_day => (if e.end - e.start > 86400 + 3600 { day_span(e, from) } else { "ALL DAY".into() }, ""),
        // Began the day before: when it ends.
        Some(from) if e.start < from => {
            let (h, s) = clock_time(e.end);
            (format!("TO {h}"), s)
        }
        Some(_) => clock_time(e.start),
        None if e.all_day => (if e.start < tomorrow { "TODAY".into() } else { day_name(e.start, today) }, ""),
        None if e.start <= now => ("NOW".into(), ""),
        None if e.start < tomorrow => clock_time(e.start),
        None => {
            let (h, s) = clock_time(e.start);
            (format!("{} {h}", day_name(e.start, today)), s)
        }
    }
}

/// One event: its calendar's colour, when (LED digits), the title, and the
/// place when it is short. Finished ones are dimmed.
#[allow(clippy::too_many_arguments)]
fn event_row(ui: &mut Ui, cal: &Calendars, e: &Event, x: f32, y: f32, w: f32, now: i64, label: &(String, &str), time_w: f32) {
    let c = cal.color(e);
    let fade = if e.end.max(e.start + 60) <= now { 0.45 } else { 1.0 };
    let (main, suffix) = (label.0.as_str(), label.1);
    let (mx, my) = (x + 14.0, y + ((ROW_H - MINI_H) / 2.0).round());
    let now_c = if main == "NOW" { GREEN } else { TEXT };
    ui.paint(|pm, _| {
        // Three dots stacked: the calendar.
        let cells: Vec<(f32, f32)> = (0..3).map(|i| (x, y + 6.0 + i as f32 * 6.0)).collect();
        crate::ui::draw::dots(pm, &cells, 4.0, c.a(fade), GLOW, 1);
        mini(pm, mx, my, main, MINI.0, MINI.1, now_c.a(fade), GLOW);
        if !suffix.is_empty() {
            let sx = mx + mini_w(main, MINI.0, MINI.1) + 4.0;
            mini(pm, sx, my, suffix, MINI.0, MINI.1, OVERLAY1.a(fade), GLOW);
        }
    });
    let tx = x + 14.0 + time_w;
    let room = (x + w - tx).max(1.0);
    let (tw, _) = ui.label(tx, y + 4.0, &e.title, Style::new(14.0, TEXT.a(fade)), Some(room));
    // A short place (up to its first comma) where it fits.
    let place = e.location.split(',').next().unwrap_or("").trim();
    let left = room - tw - 12.0;
    if !place.is_empty() && place.chars().count() <= 24 && left >= 48.0 {
        ui.label(tx + tw + 12.0, y + 6.0, place, Style::new(12.0, OVERLAY1.a(fade)), Some(left));
    }
}

/// "MON" within the week, "DEC 12" beyond it.
fn day_name(t: i64, today: i64) -> String {
    let d = when::local(t);
    if when::days_between(today, when::make(d.year, d.month, d.day, 0)) < 7 {
        DAYS[d.wday as usize].to_string()
    } else {
        format!("{} {}", MONTHS[d.month as usize], d.day)
    }
}

/// Day n of m for an all-day event over several days.
fn day_span(e: &Event, from: i64) -> String {
    let n = when::days_between(e.start, from) + 1;
    let m = when::days_between(e.start, e.end);
    format!("DAY {n}/{m}")
}

/// A dot-text button; returns its width.
fn button(ui: &mut Ui, x: f32, y: f32, label: &str, id: &str, c: Rgba) -> f32 {
    let (w, h) = (text_w(label) + 24.0, 36.0);
    let hot = ui.hovered(x, y, w, h);
    let lit = ui.ease(&format!("hover:{id}"), if hot { 1.0 } else { 0.0 }, 90).clamp(0.0, 1.0);
    ui.paint(|pm, _| {
        rrect(pm, x, y, w, h, 9.0, c.a(0.05 + 0.11 * lit));
        rrect_border(pm, x, y, w, h, 9.0, c.a(0.2 + 0.3 * lit));
        text(pm, x + 12.0, y + ((h - TEXT_H) / 2.0).round(), label, c, GLOW, 1);
    });
    ui.hit(x, y, w, h, id);
    w
}

/// The weather column's foot: presets that start a timer, or the running
/// one in big minutes with its row of dots going out.
fn timer(ui: &mut Ui, st: &State, now: i64) {
    use crate::timer;
    let x = ui.x;
    let running = st.timer.current.as_ref();
    let y = ui.next(14.0);
    ui.paint(|pm, _| text(pm, x, y, "TIMER", TEXT, GLOW, 1));
    match running {
        Some(t) => {
            let end = when::local(t.end);
            let h = if crate::theme::CLOCK24 { end.hour } else if end.hour % 12 == 0 { 12 } else { end.hour % 12 };
            let name = if t.label.is_empty() && t.kind == timer::Kind::Plain { String::new() } else { format!("{}  ", t.name()) };
            right(ui, y, TEXT_H, 12.0, &[R::text(format!("{name}ENDS {h}:{:02}", end.min), OVERLAY1)]);
        }
        None => {
            right(ui, y, TEXT_H, 12.0, &[R::text("OR T 25M TEA", OVERLAY0)]);
        }
    }
    ui.advance(TEXT_H);
    let y = ui.next(0.0);
    match running {
        Some(t) => {
            let c = t.color();
            let left = t.left(now);
            let big = ((left + 59) / 60).to_string();
            let bw = text_sized_w(&big, 4.0, 2.0);
            let big_h = 8.0 * 6.0 - 2.0;
            ui.paint(|pm, _| {
                text_sized(pm, x, y, &big, 4.0, 2.0, c, GLOW, 1);
                text(pm, x + bw + 12.0, y + big_h - TEXT_H, "MIN", OVERLAY1, GLOW, 1);
            });
            let stop_w = text_w("STOP") + 24.0;
            let add_w = text_w("+5") + 24.0;
            let bx = x + ui.w - stop_w - 10.0 - add_w;
            button(ui, bx, y + 5.0, "+5", "timer:add", c);
            button(ui, bx + add_w + 10.0, y + 5.0, "STOP", "timer:stop", OVERLAY1);
            ui.advance(big_h);
            // The same 47 columns as the hours above, going out left to right.
            let y = ui.next(0.0);
            let lit = t.lit(now, 47);
            let cells: Vec<Cell> = (0..47).map(|i| if i < lit { Cell::Lit(c) } else { Cell::Ghost }).collect();
            ui.paint(|pm, _| grid(pm, x, y, 47, &cells, 6.0, 3.0, GLOW, GHOST));
            ui.advance(6.0);
        }
        None => {
            let mut bx = x;
            for m in [5, 10, 25, 50] {
                bx += button(ui, bx, y, &m.to_string(), &format!("timer:{}", m * 60), PEACH) + 10.0;
            }
            button(ui, bx, y, "POMO", "timer:pomo", RED);
            ui.advance(36.0);
        }
    }
}

/// 0 = new, 0.5 = full, counted from the new moon of 6 Jan 2000 18:14 UTC.
fn moon_phase(t: i64) -> f64 {
    let p = (t as f64 / 86400.0 - 10962.76) / 29.530588853;
    p - p.floor()
}

/// Hours of daylight at a latitude (degrees) on a day of the year (1-366).
fn daylight(lat: f64, day: f64) -> f64 {
    let dec = -23.44 * (2.0 * PI * (day + 10.0) / 365.0).cos() * PI / 180.0;
    let c = -(lat * PI / 180.0).tan() * dec.tan();
    // Beyond the polar circles the sun stays up, or down, all day.
    24.0 * c.clamp(-1.0, 1.0).acos() / PI
}

const GHOST: crate::ui::draw::Rgba = TEXT.a(0.07);

/// Each column: 53 week columns at an 8px pitch set it; everything else fits it.
const COL: f32 = 421.0;
/// Between columns: a hairline with 16px either side.
const GAP: f32 = 33.0;

impl Panel for Clock {
    fn width(&self) -> f32 {
        if !self.expanded { return 628.0; }
        2.0 * 16.0 + 3.0 * COL + 2.0 * GAP
    }

    fn ui(&mut self, ui: &mut Ui, st: &State) {
        if !self.expanded { return self.compact(ui, st); }
        let now = when::now(st);
        let t = when::local(now);
        let (year, month, date, hour) = (t.year, t.month, t.day, t.hour);
        let shown = when::date(year, month + self.offset, 1);
        let blanks = (shown.wday + 6) % 7;
        let day_count = when::date(shown.year, shown.month + 1, 0).day;
        let day_of_year = when::days_between(when::make(year, 0, 1, 0), when::make(year, month, date, 0)) as i32;
        let year_days = if when::date(year, 1, 29).day == 29 { 366 } else { 365 };
        let (x0, y0) = (ui.x, ui.y);
        let col = |i: f32| x0 + i * (COL + GAP);
        ui.column(col(1.0), y0, COL);
        let x = ui.x;

        // Today, or the month being browsed.
        let y = ui.next(0.0);
        let today = self.offset == 0;
        let big = if today { format!("{} {}", DAYS[t.wday as usize], date) } else { MONTHS[shown.month as usize].to_string() };
        let small = if today { format!("{} {}", MONTHS[month as usize], shown.year) } else { shown.year.to_string() };
        let bw = text_sized_w(&big, 4.0, 2.0);
        let big_h = 8.0 * 6.0 - 2.0;
        ui.paint(|pm, _| {
            text_sized(pm, x, y, &big, 4.0, 2.0, if today { TEXT } else { MAUVE }, GLOW, 1);
            text(pm, x + bw + 16.0, y + big_h - TEXT_H, &small, if today { OVERLAY1 } else { MAUVE }, GLOW, 1);
        });
        if !today {
            ui.hit(x, y, ui.w, big_h, "today");
        }
        ui.advance(big_h);

        // Monday first, always six weeks so the panel never changes height.
        // The neighbouring months fill the ends, faintly. With calendars, up
        // to three dots under a date for its events, and dates to click.
        let y = ui.next(4.0);
        let cal = &st.calendar;
        // A little more room between weeks for the dots.
        let row = if cal.shown() { TEXT_H + 11.0 } else { TEXT_H + 7.0 };
        let today_start = when::make(year, month, date, 0);
        let days: Vec<(when::Tm, i64, i64)> = (0..42)
            .map(|i| {
                let d = when::date(shown.year, shown.month, i - blanks + 1);
                (d, when::make(d.year, d.month, d.day, 0), when::make(d.year, d.month, d.day + 1, 0))
            })
            .collect();
        let mut marks: Vec<Vec<Rgba>> = vec![vec![]; 42];
        if cal.shown() {
            for (i, (d, from, to)) in days.iter().enumerate() {
                marks[i] = cal.events.iter().filter(|e| e.during(*from, *to)).take(3).map(|e| cal.color(e)).collect();
                let (cx, ty) = (x + (i % 7) as f32 * 60.0, y + (1 + i / 7) as f32 * row);
                let picked = self.selected == Some((d.year, d.month, d.day));
                let hot = ui.hovered(cx, ty - 4.0, 60.0, row);
                let lit = if hot { 1.0 } else { 0.0 };
                if picked || lit > 0.0 {
                    ui.paint(|pm, _| {
                        rrect(pm, cx + 8.0, ty - 4.0, 44.0, row - 1.0, 8.0, if picked { MAUVE.a(0.12) } else { TEXT.a(0.05 * lit) });
                        if picked {
                            rrect_border(pm, cx + 8.0, ty - 4.0, 44.0, row - 1.0, 8.0, MAUVE.a(0.45));
                        }
                    });
                }
                ui.hit(cx, ty - 4.0, 60.0, row, format!("day:{}:{}:{}", d.year, d.month, d.day));
            }
        }
        ui.paint(|pm, _| {
            for (c, l) in ["M", "T", "W", "T", "F", "S", "S"].iter().enumerate() {
                text(pm, x + c as f32 * 60.0 + 23.0, y, l, OVERLAY0, GLOW, 1);
            }
            for i in 0..42 {
                let day = when::date(shown.year, shown.month, i - blanks + 1);
                let in_month = i >= blanks && i < blanks + day_count;
                let is_today = day.day == date && day.month == month && day.year == year;
                let s = day.day.to_string();
                let (c, g, n) = if is_today {
                    (MAUVE, HOT, 2)
                } else if !in_month {
                    (TEXT.a(0.16), 0.0, 1)
                } else if i % 7 >= 5 {
                    (OVERLAY0, GLOW, 1)
                } else {
                    (SUBTEXT1, GLOW, 1)
                };
                let cx = x + (i % 7) as f32 * 60.0 + js_round((60.0 - text_w(&s)) / 2.0);
                let ty = y + (1 + i / 7) as f32 * row;
                text(pm, cx, ty, &s, c, g, n);
                // 3px dots 2px apart in the gap under the digits; dimmer for
                // days gone and the neighbouring months.
                let m = &marks[i as usize];
                let fade = if !in_month { 0.3 } else if days[i as usize].1 < today_start { 0.55 } else { 1.0 };
                let dx = x + (i % 7) as f32 * 60.0 + js_round((60.0 - (m.len() as f32 * 5.0 - 2.0)) / 2.0);
                for (k, mc) in m.iter().enumerate() {
                    crate::ui::draw::dots(pm, &[(dx + k as f32 * 5.0, ty + TEXT_H + 2.0)], 3.0, mc.a(fade), 2.0, 1);
                }
            }
        });
        ui.advance(TEXT_H + 6.0 * row);
        if cal.shown() {
            agenda(ui, cal, self.selected, now);
        }
        let mut bottom = ui.y;

        ui.column(col(0.0), y0, COL);
        let x = ui.x;

        // Today hour by hour: a dot at each hour's temperature, rain hanging
        // under it in blue, longer the likelier. Hours stand two columns apart.
        let w = &st.weather;
        let ready = w.ready(now);
        let y = ui.next(0.0);
        ui.paint(|pm, _| text(pm, x, y, "TODAY", TEXT, GLOW, 1));
        let code = w.now_code;
        let mut items = vec![];
        if ready {
            items.push(R::Icon(weather::icon(code), 2.0, 1.0, weather::tint(code), vec![('a', if code >= 95 { YELLOW } else { BLUE }, GLOW)]));
            items.push(R::text(format!("{}°{}", w.now_temp(now), weather::unit()), TEXT));
        }
        let failed = w.status == Status::Failed;
        items.push(R::text(
            if ready { weather::word(code) } else if failed { "NO FORECAST" } else { "LOADING" },
            if ready { weather::tint(code) } else if failed { PEACH } else { OVERLAY1 },
        ));
        right(ui, y, TEXT_H, 12.0, &items);
        ui.advance(TEXT_H);

        let y = ui.next(0.0);
        let mut cells = vec![Cell::Ghost; 470];
        if ready {
            let hours = w.hours(now);
            let temps: Vec<f64> = hours.iter().flatten().map(|s| s.temp).collect();
            let lo = temps.iter().cloned().fold(f64::INFINITY, f64::min);
            let hi = temps.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
            for (h, s) in hours.iter().enumerate() {
                let Some(s) = s else { continue };
                let fade = if (h as i32) < hour { 0.4 } else { 1.0 };
                // Seven levels for the temperature leave three rows for rain.
                let r = if hi > lo { when::js_round((hi - s.temp) / (hi - lo) * 6.0) as usize } else { 3 };
                cells[r * 47 + h * 2] = Cell::Lit(if h as i32 == hour { MAUVE } else { YELLOW.a(fade) });
                let drops = if s.rain >= 75.0 { 3 } else if s.rain >= 50.0 { 2 } else if s.rain >= 30.0 { 1 } else { 0 };
                for d in 1..=drops {
                    cells[(r + d) * 47 + h * 2] = Cell::Lit(BLUE.a(fade));
                }
            }
        }
        ui.paint(|pm, _| grid(pm, x, y, 47, &cells, 6.0, 3.0, GLOW, GHOST));
        ui.advance(10.0 * 9.0 - 3.0);

        // Thermal candles: each day spans its low to its high on one shared
        // scale, every dot the colour of its own temperature.
        let y = ui.next(6.0);
        let days = w.days(now);
        let known: Vec<_> = days.iter().filter(|d| ready && d.hi.is_some()).collect();
        let lo = known.iter().filter_map(|d| d.lo).fold(f64::INFINITY, f64::min);
        let hi = known.iter().filter_map(|d| d.hi).fold(f64::NEG_INFINITY, f64::max);
        let step = ((hi - lo) / 9.0).max(0.1);
        let now_temp = w.now_temp(now) as f64;
        ui.paint(|pm, _| {
            for (i, day) in days.iter().enumerate().take(5) {
                let cx = x + i as f32 * 84.0;
                let mut cells = vec![Cell::Ghost; 30];
                let ok = ready && day.hi.is_some();
                if let (true, Some(dhi), Some(dlo)) = (ok, day.hi, day.lo) {
                    let now = dlo.max(dhi.min(now_temp));
                    for r in 0..10 {
                        let t = hi - r as f64 * step;
                        if t < dlo - step / 2.0 || t > dhi + step / 2.0 {
                            continue;
                        }
                        for c in 0..3 {
                            cells[r * 3 + c] = Cell::Lit(weather::heat(t));
                        }
                        // Today's candle carries the temperature right now.
                        if i == 0 && (t - now).abs() <= step / 2.0 {
                            cells[r * 3 + 1] = Cell::Lit(MAUVE);
                        }
                    }
                }
                grid(pm, cx, y, 3, &cells, 5.0, 2.0, GLOW, GHOST);
                let num = |v: Option<f64>| if ok { format!("{}", v.unwrap_or(0.0) as i64) } else { "--".into() };
                text(pm, cx + 28.0, y, &num(day.hi), TEXT, GLOW, 1);
                text(pm, cx + 28.0, y + 45.0, &num(day.lo), OVERLAY1, GLOW, 1);
                text(pm, cx, y + 76.0, day.day, if i == 0 { TEXT } else { OVERLAY1 }, GLOW, 1);
            }
        });
        ui.advance(99.0);

        timer(ui, st, now);
        bottom = bottom.max(ui.y);

        ui.column(col(2.0), y0, COL);
        let x = ui.x;

        // Moonth: the next thirty nights, tonight first.
        let y = ui.next(0.0);
        let mut cells = vec![Cell::Hole; 103 * 12];
        for n in 0..30 {
            let phase = moon_phase(when::make(year, month, date + n as i32, 21));
            // The terminator crosses the disc as the cosine of the phase.
            let k = (2.0 * PI * phase).cos();
            for yy in 0..5i32 {
                for xx in 0..5i32 {
                    if (xx == 0 || xx == 4) && (yy == 0 || yy == 4) {
                        continue;
                    }
                    let at = (xx - 2) as f64 / (6.6 - ((yy - 2) * (yy - 2)) as f64).sqrt();
                    let lit = if phase < 0.5 { at > k } else { at < -k };
                    let i = ((n / 15) * 7 + yy as usize) * 103 + (n % 15) * 7 + xx as usize;
                    cells[i] = if n == 0 {
                        Cell::Lit(MAUVE.a(if lit { 1.0 } else { 0.22 }))
                    } else if lit {
                        Cell::Lit(TEXT.a(0.85))
                    } else {
                        Cell::Ghost
                    };
                }
            }
        }
        let mx = x + ((ui.w - (103.0 * 4.0 - 1.0)) / 2.0).round();
        ui.paint(|pm, _| grid(pm, mx, y, 103, &cells, 3.0, 1.0, GLOW, GHOST));
        ui.advance(12.0 * 4.0 - 1.0);

        rule(ui);

        let y = ui.next(0.0);
        ui.paint(|pm, _| text(pm, x, y, &year.to_string(), TEXT, GLOW, 1));
        right(ui, y, TEXT_H, 21.0, &[R::text(format!("{}/{}", day_of_year + 1, year_days), OVERLAY1)]);
        ui.advance(TEXT_H);

        // The year, a dot a day in week-long columns, over the daylight lens:
        // the same 53 columns, 24 rows for the hours, lit from sunrise to sunset.
        let y = ui.next(0.0);
        let week = day_of_year / 7;
        let latitude = w.latitude.unwrap_or(35.0);
        let mut cells = Vec::with_capacity(53 * 32);
        for i in 0..53 * 7 {
            let d = i % 53 * 7 + i / 53;
            cells.push(if d >= year_days { Cell::Hole } else if d < day_of_year { Cell::Lit(TEXT.a(0.5)) } else { Cell::Ghost });
        }
        cells.extend(std::iter::repeat(Cell::Hole).take(53));
        for i in 0..53 * 24 {
            let wk = i % 53;
            let past = wk < week;
            let half = daylight(latitude, year_days.min(wk * 7 + 4) as f64) / 2.0;
            let off = ((i / 53) as f64 + 0.5 - 12.0).abs();
            // One dot of twilight beyond each end of the day.
            cells.push(if off < half {
                Cell::Lit(if wk == week { MAUVE } else { YELLOW.a(if past { 0.85 } else { 0.28 }) })
            } else if off < half + 1.0 {
                Cell::Lit(PEACH.a(if wk <= week { 0.5 } else { 0.18 }))
            } else {
                Cell::Ghost
            });
        }
        ui.paint(|pm, _| {
            grid(pm, x, y, 53, &cells, 5.0, 3.0, GLOW, GHOST);
            // Today, alone, so it can glow harder than the rest.
            grid(pm, x + week as f32 * 8.0, y + (day_of_year % 7) as f32 * 8.0, 1, &[Cell::Lit(MAUVE)], 5.0, 2.0, HOT, GHOST);
        });
        ui.advance(32.0 * 8.0 - 3.0);
        bottom = bottom.max(ui.y);

        // Hairlines between the columns, the whole height.
        ui.paint(|pm, _| {
            for i in [1.0, 2.0] {
                fill(pm, col(i) - 17.0, y0, 1.0, bottom - y0, TEXT.a(0.08));
            }
        });
        ui.column(x0, bottom, 3.0 * COL + 2.0 * GAP);
        super::phase::label(ui, x0, bottom + 8., 220., "‹  Back to week", 15., super::phase::GOLD, true);
        ui.hit(x0, bottom, 220., 34., "compact");
        ui.advance(34.);
    }

    fn drag(&mut self, id: &str, frac: f32, _: &mut Cx) {
        if id == "drag:sky" { self.preview = Some((frac * 48.).round() as i32); }
    }

    fn release(&mut self, _: &str, _: &mut Cx) {
        self.preview = None;
    }

    fn click(&mut self, id: &str, cx: &mut Cx) {
        use crate::timer::{self, Kind};
        match id {
            "expand" => self.expanded = true,
            "compact" => self.expanded = false,
            "earlier" => self.week(-1, cx.st),
            "later" => self.week(1, cx.st),
            "today" => {
                self.offset = 0;
                self.selected = None;
            }
            "cal:back" => self.selected = None,
            _ if id.starts_with("day:") => {
                let v: Vec<i32> = id[4..].split(':').filter_map(|n| n.parse().ok()).collect();
                if let [y, m, d] = v[..] {
                    if self.selected == Some((y, m, d)) {
                        self.selected = None;
                    } else {
                        // A date in a neighbouring month brings that month in.
                        self.selected = Some((y, m, d));
                        let t = when::local(when::now(cx.st));
                        self.offset = (y * 12 + m) - (t.year * 12 + t.month);
                    }
                }
            }
            "timer:pomo" => timer::start(cx.st, timer::FOCUS, "", Kind::Focus(1)),
            "timer:stop" => timer::stop(cx.st),
            "timer:add" => timer::add(cx.st, 5 * 60),
            _ => {
                if let Some(secs) = id.strip_prefix("timer:").and_then(|m| m.parse().ok()) {
                    timer::start(cx.st, secs, "", Kind::Plain);
                }
            }
        }
    }

    /// One month per wheel notch, anywhere on the card.
    fn scroll(&mut self, _: &str, dir: i32, cx: &mut Cx) {
        if self.expanded { self.offset -= dir; } else { self.week(-dir, cx.st); }
    }
}
