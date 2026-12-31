// The days the blind shows, from the services: each day's plans (calendar.rs,
// every calendar in its own colour), its weather (weather.rs: the hours, the
// high and low, the sky's code) and its sun. Days are counted as civil day
// numbers (days since 1 January 1970, local calendar), so walking the month
// never trips over a DST hour.
use crate::state::State;
use crate::theme::*;
use crate::when;
use std::collections::HashSet;

/// The curtain's days begin when one gets up, not at midnight: from 5 AM to
/// 5 AM, so a night belongs to the evening it began. In minutes of its day.
pub const DAWN: i32 = 300;
pub const NIGHT: i32 = 1440;
pub const END: i32 = DAWN + 1440;

/// Days since 1970-01-01 of (year, month 0-11, day); the month may overflow.
pub fn civil(y: i32, m0: i32, d: i32) -> i32 {
    let y = y + m0.div_euclid(12);
    let m = m0.rem_euclid(12) + 1;
    // Howard Hinnant's days_from_civil.
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468 + d - 1
}

/// (year, month 0-11, day) of a civil day number.
pub fn ymd(n: i32) -> (i32, i32, i32) {
    let z = n + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + if m <= 2 { 1 } else { 0 }, m - 1, d)
}

/// 0 is Monday (1 January 1970 was a Thursday).
pub fn wday(n: i32) -> usize {
    (n + 3).rem_euclid(7) as usize
}

pub fn weekend(n: i32) -> bool {
    wday(n) >= 5
}

/// The Monday of n's week.
pub fn monday(n: i32) -> i32 {
    n - wday(n) as i32
}

/// Local midnight starting day n, in seconds since the epoch.
pub fn midnight(n: i32) -> i64 {
    let (y, m, d) = ymd(n);
    when::make(y, m, d, 0)
}

/// The day a moment falls on, here.
pub fn day_of(t: i64) -> i32 {
    let tm = when::local(t);
    civil(tm.year, tm.month, tm.day)
}

/// Months counted as year * 12 + month (0-11).
pub fn month_of(n: i32) -> i32 {
    let (y, m, _) = ymd(n);
    y * 12 + m
}

pub fn month_first(mo: i32) -> i32 {
    civil(mo.div_euclid(12), mo.rem_euclid(12), 1)
}

pub fn month_days(mo: i32) -> i32 {
    month_first(mo + 1) - month_first(mo)
}

/// Minutes past local midnight, by the wall clock.
pub fn minute(t: i64) -> i32 {
    let tm = when::local(t);
    tm.hour * 60 + tm.min
}

pub const DOWS: [&str; 7] = ["MON", "TUE", "WED", "THU", "FRI", "SAT", "SUN"];
pub const MONTHS: [&str; 12] = ["JANUARY", "FEBRUARY", "MARCH", "APRIL", "MAY", "JUNE", "JULY", "AUGUST", "SEPTEMBER", "OCTOBER", "NOVEMBER", "DECEMBER"];

/// Local 5 AM of day n: where it begins on the curtain.
pub fn dawn(n: i32) -> i64 {
    let (y, m, d) = ymd(n);
    when::make(y, m, d, DAWN / 60)
}

/// The day a moment belongs to on the curtain, and its minute there (300 to
/// 1739: 2 AM is minute 1560 of the day before).
pub fn awake(t: i64) -> (i32, i32) {
    let (n, m) = (day_of(t), minute(t));
    if m < DAWN { (n - 1, m + 1440) } else { (n, m) }
}

/// A moment as a minute of day n, whatever day it is on.
fn minute_on(n: i32, t: i64) -> i32 {
    (day_of(t) - n) * 1440 + minute(t)
}

/// Now: the moment, its day and its minute.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Now {
    pub t: i64,
    pub day: i32,
    pub min: i32,
}

impl Now {
    /// By the calendar on the wall.
    pub fn of(st: &State) -> Now {
        let t = when::now(st);
        Now { t, day: day_of(t), min: minute(t) }
    }
    /// As the curtain counts: still the same day at 2 AM.
    pub fn awake(st: &State) -> Now {
        let t = when::now(st);
        let (day, min) = awake(t);
        Now { t, day, min }
    }
}

/// One thing on the calendar, placed on its day by minutes (DAWN to END).
#[derive(Clone, Debug)]
pub struct Plan {
    pub from: i32,
    pub to: i32,
    pub title: String,
    pub place: String,
    /// It comes back week after week (standups, the gym): the month leaves
    /// it unnamed so the rest stands out.
    pub routine: bool,
    /// It starts on this day, and ends on it (an all-day plan over several
    /// days is one plan per day: the first has `first`, the last `last`).
    pub first: bool,
    pub last: bool,
    /// When it really begins and ends, whatever day it is shown on.
    pub start: i64,
    pub end: i64,
    /// Where the call is, if it is one.
    pub link: Option<String>,
    /// Not answered yet, or answered with maybe: drawn hollow.
    pub unsure: bool,
}

impl Plan {
    /// Its name, on one line.
    pub fn name(&self) -> String {
        let s = self.title.split_whitespace().collect::<Vec<_>>().join(" ");
        if s.is_empty() { "Untitled".into() } else { s }
    }
    /// All day over several days: a trip, a visit.
    pub fn trip(&self) -> bool {
        !(self.first && self.last)
    }
    /// A moment (homework due), not a stretch of time.
    pub fn moment(&self) -> bool {
        self.end <= self.start
    }
    /// Whole minutes from now until it begins, by the clock on the wall of the
    /// world and not of the room (they differ on two nights a year).
    pub fn wait(&self, now: &Now) -> i32 {
        (self.start.div_euclid(60) - now.t.div_euclid(60)) as i32
    }
}

/// One day's weather.
#[derive(Clone, Debug)]
pub struct Wx {
    pub hi: i32,
    pub lo: i32,
    pub code: i32,
    /// The forecast temperature at each hour from 5 AM on (`slot`), where it
    /// has one.
    pub temps: [Option<f32>; 24],
    /// Each hour's own sky as it begins (WMO code), and the chance of rain or
    /// snow in it, %.
    pub codes: [Option<i32>; 24],
    pub chance: [u8; 24],
}

impl Wx {
    pub fn wet(&self) -> bool {
        wet(self.code)
    }
    /// The hour (0-23, from 5 AM on) minute `m` of the day is in.
    pub fn slot(m: i32) -> usize {
        ((m - DAWN).div_euclid(60)).clamp(0, 23) as usize
    }
    /// Whether something falls in hour `h`, likely enough to say so.
    pub fn falls_in(&self, h: usize) -> bool {
        // (The sky as the hour ends counts as well: the first drops come within it.)
        let wet = |h: usize| self.codes.get(h).copied().flatten().is_some_and(wet);
        self.chance[h] >= 50 || self.chance[h] >= 30 && (wet(h) || wet(h + 1))
    }
    /// The temperature at a minute of the day, between the hours.
    pub fn at(&self, m: f32) -> Option<f32> {
        let h = ((m - DAWN as f32) / 60.0).clamp(0.0, 23.0);
        let (a, b) = (h.floor() as usize, (h.floor() as usize + 1).min(23));
        match (self.temps[a], self.temps[b]) {
            (Some(x), Some(y)) => Some(x + (y - x) * (h - h.floor())),
            (x, y) => x.or(y),
        }
    }
}

/// Drizzle, rain, snow, showers, storms.
pub fn wet(code: i32) -> bool {
    code >= 51
}

/// Snow of any kind: flakes, grains, showers.
pub fn snowy(code: i32) -> bool {
    (71..=77).contains(&code) || code == 85 || code == 86
}

/// What comes down over a day's band.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Falls {
    Rain,
    Snow,
}

#[derive(Clone, Debug)]
pub struct Day {
    pub n: i32,
    pub all: Vec<Plan>,
    pub timed: Vec<Plan>,
    pub wx: Option<Wx>,
    /// Sunrise and sunset, minutes past midnight.
    pub sun: (i32, i32),
    /// Its plans are known (it lies in what the calendars keep).
    pub known: bool,
}

impl Day {
    /// What its forecast brings down. Christmas Eve and Christmas Day get
    /// snow wherever you are, unless they are wet with something else.
    pub fn falls(&self) -> Option<Falls> {
        let (_, m, d) = ymd(self.n);
        match &self.wx {
            Some(w) if snowy(w.code) => Some(Falls::Snow),
            Some(w) if w.wet() => Some(Falls::Rain),
            _ if m == 11 && (d == 24 || d == 25) => Some(Falls::Snow),
            _ => None,
        }
    }

    pub fn get(st: &State, n: i32, routine: Option<&HashSet<String>>) -> Day {
        let cal = &st.calendar;
        let plan = |e: &crate::calendar::Event, first, last| {
            let (from, to) = (minute_on(n, e.start).max(DAWN), minute_on(n, e.end).min(END));
            Plan {
                from,
                to: to.max(from + 1),
                title: e.title.clone(),
                place: e.location.split(',').next().unwrap_or("").trim().to_string(),
                routine: routine.is_some_and(|r| r.contains(&e.title)),
                first,
                last,
                start: e.start,
                end: e.end,
                link: e.link.clone(),
                unsure: e.unsure,
            }
        };
        // From midnight to midnight, said so or not: that is the whole of the
        // days on the wall.
        let whole = |e: &crate::calendar::Event| e.all_day || e.end - e.start >= 23 * 3600 && minute(e.start) == 0 && minute(e.end) == 0;
        let (from, to) = (midnight(n), midnight(n + 1));
        let mut all: Vec<Plan> = cal.day(from, to).into_iter().filter(|e| whole(e)).map(|e| plan(e, e.start >= from, e.end <= to)).collect();
        let (from, to) = (dawn(n), dawn(n + 1));
        let mut timed = vec![];
        for e in cal.day(from, to).into_iter().filter(|e| !whole(e)) {
            let p = plan(e, e.start >= from, e.end <= to);
            // (The days in the middle of something long are all its.)
            if e.start <= from && e.end >= to { all.push(p) } else { timed.push(p) }
        }
        Day { n, all, timed, wx: weather(st, n), sun: sun(st, n), known: cal.knows(midnight(n), when::now(st)) }
    }

    /// The first plan still to start after minute `m`.
    pub fn next(&self, m: i32) -> Option<&Plan> {
        self.timed.iter().find(|p| p.from > m)
    }
}

/// The day of the next plan to begin after now (within a week): tomorrow once
/// today is over.
pub fn coming(st: &State, now: &Now) -> Option<i32> {
    st.calendar.after(now.t).iter().take_while(|e| e.start < now.t + 7 * 86400).find(|e| !e.all_day).map(|e| awake(e.start).0)
}

/// Day n's weather from the hourly forecast (and the day's own code when the
/// forecast has days).
fn weather(st: &State, n: i32) -> Option<Wx> {
    let w = &st.weather;
    let (from, to) = (dawn(n), dawn(n + 1));
    let mut temps = [None; 24];
    let mut hours = [None; 24];
    let mut chance = [0u8; 24];
    let mut codes = vec![];
    for s in w.hourly.iter().filter(|s| s.t >= from && s.t < to) {
        let hour = when::local(s.t).hour;
        let h = Wx::slot(if hour < DAWN / 60 { hour * 60 + 1440 } else { hour * 60 });
        temps[h] = Some(s.temp as f32);
        hours[h] = Some(s.code);
        chance[h] = s.rain.clamp(0.0, 100.0) as u8;
        if (8..=20).contains(&hour) {
            codes.push(s.code);
        }
    }
    let known: Vec<f32> = temps.iter().flatten().copied().collect();
    if known.len() < 6 {
        return None;
    }
    let hi = known.iter().cloned().fold(f32::MIN, f32::max);
    let lo = known.iter().cloned().fold(f32::MAX, f32::min);
    let daily = w.daily.iter().find(|d| d.sunrise >= midnight(n) && d.sunrise < midnight(n + 1)).map(|d| d.code);
    // Without the day's own code: the worst weather that lasts two hours or more.
    let code = daily.unwrap_or_else(|| {
        let lasting = |c: &i32| codes.iter().filter(|x| *x == c).count() >= 2;
        codes.iter().copied().filter(lasting).max().unwrap_or(3)
    });
    Some(Wx { hi: hi.round() as i32, lo: lo.round() as i32, code, temps, codes: hours, chance })
}

/// Sunrise and sunset in minutes: the forecast's, or worked out from where we
/// are (35°N in the middle of the time zone, when nobody has said).
pub fn sun(st: &State, n: i32) -> (i32, i32) {
    let (from, to) = (midnight(n), midnight(n + 1));
    // (Far north it sets after midnight, or not at all.)
    let here = |t: i64| if t <= from { 0 } else if t >= to { 1440 } else { minute(t) };
    let w = &st.weather;
    if let Some(d) = w.daily.iter().find(|d| d.sunrise >= from && d.sunrise < to) {
        return (here(d.sunrise), here(d.sunset));
    }
    let noon = from + 12 * 3600;
    let (rise, set) = daylight(n, noon, w.latitude.unwrap_or(35.0), w.longitude.unwrap_or_else(|| meridian(noon)));
    (here(rise), here(set))
}

/// When the sun rises and sets on day n there (degrees north and east), to a
/// minute or so: the usual formula, with the earth's uneven year in it, and
/// the sun's rim showing over the horizon while it is still under it. `noon`
/// is about when it is noon there. Where it does not rise the two are one;
/// where it does not set they are a day apart.
pub fn daylight(n: i32, noon: i64, lat: f64, lon: f64) -> (i64, i64) {
    let transit = |n: i32| {
        // Days since noon on 1 January 2000, at mean noon there.
        let j = (n - 10957) as f64 - lon / 360.0;
        let m = (357.5291 + 0.98560028 * j).to_radians();
        let c = 1.9148 * m.sin() + 0.02 * (2.0 * m).sin() + 0.0003 * (3.0 * m).sin();
        let l = m + (c + 180.0 + 102.9372).to_radians();
        let t = j + 0.0053 * m.sin() - 0.0069 * (2.0 * l).sin();
        (((t + 10957.5) * 86400.0) as i64, l)
    };
    // (Just west of the date line it is a day later than its longitude has it.)
    let off = ((transit(n).0 - noon) as f64 / 86400.0).round() as i32;
    let (at, l) = transit(n - off);
    let (decl, lat) = ((l.sin() * 23.4397f64.to_radians().sin()).asin(), lat.to_radians());
    let cos = ((-0.833f64).to_radians().sin() - lat.sin() * decl.sin()) / (lat.cos() * decl.cos());
    let half = (cos.clamp(-1.0, 1.0).acos() / std::f64::consts::TAU * 86400.0) as i64;
    (at - half, at + half)
}

/// The longitude this time zone's clocks go by, degrees east.
fn meridian(t: i64) -> f64 {
    unsafe {
        let t = t as libc::time_t;
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        (tm.tm_gmtoff as i64 - if tm.tm_isdst > 0 { 3600 } else { 0 }) as f64 / 240.0
    }
}

// ---- words ---------------------------------------------------------------------

/// "5:30", "7" (a whole hour), or the 24-hour "17:30".
pub fn tshort(m: i32) -> String {
    let (h, mi) = ((m / 60) % 24, m % 60);
    if CLOCK24 {
        return format!("{h}:{mi:02}");
    }
    let h12 = if h % 12 == 0 { 12 } else { h % 12 };
    if mi == 0 { h12.to_string() } else { format!("{h12}:{mi:02}") }
}

fn ap(m: i32) -> &'static str {
    if (m / 60) % 24 < 12 { "AM" } else { "PM" }
}

/// "4:52" (a clock reading: whole hours keep their :00).
pub fn tclock(m: i32) -> String {
    let s = tshort(m);
    if s.contains(':') { s } else { s + ":00" }
}

/// "2 AM", "11:59 PM".
pub fn oclock(m: i32) -> String {
    if CLOCK24 { tclock(m) } else { format!("{} {}", tshort(m), ap(m)) }
}

/// "5:30-7 PM", "11 AM-12:30 PM", from minute to minute.
fn stretch(a: i32, b: i32) -> String {
    if CLOCK24 {
        return format!("{}-{}", tclock(a), tclock(b));
    }
    if ap(a) == ap(b) { format!("{}-{}", tshort(a), oclock(b)) } else { format!("{}-{}", oclock(a), oclock(b)) }
}

/// Into the next morning, but no further: one does not ask of which day.
fn overnight(p: &Plan) -> bool {
    day_of(p.end) - day_of(p.start) == 1 && minute(p.end) <= 12 * 60
}

/// When it ends, with the day where that is another: "SUN 3 PM", "JAN 9".
fn ending(p: &Plan) -> String {
    let (n, m) = (day_of(p.end), minute(p.end));
    // (A week on the day's name is another day's.)
    if p.end - p.start >= 6 * 86400 {
        let (_, mo, d) = ymd(n);
        return format!("{} {d}", &MONTHS[mo as usize][..3]);
    }
    format!("{} {}", DOWS[wday(n)], oclock(m))
}

/// When it is, by its real beginning and end: "5:30-7 PM", "8 PM-2 AM" (and
/// "TILL 2 AM" the day after), "5 PM-SUN 3 PM", "11:59 PM" for a moment.
pub fn trange(p: &Plan) -> String {
    let (a, b) = (minute(p.start), minute(p.end));
    if p.moment() {
        return oclock(a);
    }
    if a == 0 && b == 0 {
        return "ALL DAY".into();
    }
    if !p.first {
        return till(p);
    }
    if day_of(p.start) == day_of(p.end) || overnight(p) { stretch(a, b) } else { format!("{}-{}", oclock(a), ending(p)) }
}

/// "TILL 5 PM", "TILL SUN 3 PM" while that is not today.
pub fn till(p: &Plan) -> String {
    if p.last || overnight(p) { format!("TILL {}", oclock(minute(p.end))) } else { format!("TILL {}", ending(p)) }
}

/// What still falls from hour `h` (of the day's, `Wx::slot`) on and when:
/// "Rain 3 to 7 PM", "Snow until 11 AM"; and shorter, for less room.
pub fn rain(wx: &Wx, h: usize) -> Option<[String; 2]> {
    // Showers with an hour between them are one.
    let mut spells: Vec<(usize, usize)> = vec![];
    for k in (h..24).filter(|&k| wx.falls_in(k)) {
        match spells.last_mut() {
            Some(s) if k <= s.1 + 1 => s.1 = k + 1,
            _ => spells.push((k, k + 1)),
        }
    }
    let word = |s: &(usize, usize)| {
        let codes: Vec<i32> = wx.codes[s.0..s.1].iter().flatten().copied().filter(|c| wet(*c)).collect();
        if codes.iter().any(|c| *c >= 95) {
            "Storm"
        } else if codes.iter().filter(|c| snowy(**c)).count() * 2 > codes.len() || codes.is_empty() && snowy(wx.code) {
            "Snow"
        } else {
            "Rain"
        }
    };
    let clock = |h: usize| if DAWN + h as i32 * 60 == NIGHT { "midnight".into() } else { oclock(DAWN + h as i32 * 60) };
    let when = |s: &(usize, usize)| match *s {
        (0, 24) => "all day".into(),
        (a, 24) if a == h => "all night".into(),
        (a, 24) => format!("from {}", clock(a)),
        (a, b) if a == h => format!("until {}", clock(b)),
        (a, b) => from_to(DAWN + a as i32 * 60, DAWN + b as i32 * 60),
    };
    let short = |s: &(usize, usize)| format!("{} {}", word(s), when(s));
    match &spells[..] {
        [] => None,
        [a] => Some([short(a), short(a)]),
        [a, b] if word(a) == word(b) => Some([format!("{} and {}", short(a), when(b)), short(a)]),
        [a, b] => Some([format!("{}, {} {}", short(a), word(b).to_lowercase(), when(b)), short(a)]),
        [a, ..] => Some([format!("{} on and off", word(a)), word(a).to_string()]),
    }
}

/// "3 to 7 PM", "11 AM to 1 PM".
pub fn from_to(a: i32, b: i32) -> String {
    if CLOCK24 || ap(a) != ap(b) { format!("{} to {}", oclock(a), oclock(b)) } else { format!("{} to {}", tshort(a), oclock(b)) }
}

/// "In 10 min", "In 1 h 20 min", "In 3 h", "Now" (`Plan::wait` is what to
/// give it).
pub fn wait(mins: i32) -> String {
    if mins <= 0 { "Now".into() } else { format!("In {}", lasting(mins)) }
}

/// "50 min", "3 h", "1 h 20 min".
pub fn lasting(mins: i32) -> String {
    match (mins / 60, mins % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

/// When plan p of day n is over: "4 PM", "3 AM Thursday", "Sunday 3 PM".
pub fn ends(p: &Plan, n: i32) -> String {
    let (d, m) = (day_of(p.end), minute(p.end));
    let day = WEEKDAYS[wday(d)];
    match d - n {
        ..=0 => oclock(m),
        1 if m <= DAWN => format!("{} {day}", oclock(m)),
        2.. if p.end - p.start >= 6 * 86400 => {
            let (_, mo, dd) = ymd(d);
            format!("{} {dd}", proper(MONTHS[mo as usize]))
        }
        _ => format!("{day} {}", oclock(m)),
    }
}

/// "Today", "Tomorrow", "In 3 days", "2 days ago".
pub fn away(n: i32, today: i32) -> String {
    match n - today {
        d if d.abs() < 2 => proper(&rel(n, today)),
        d if d > 0 => format!("In {d} days"),
        d => format!("{} days ago", -d),
    }
}

/// "DECEMBER" as one writes it.
pub fn proper(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + &c.as_str().to_lowercase())
}

pub const WEEKDAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

/// How far the moon is on its way, 0 new, 0.5 full, 1 new again: from a new
/// moon (6 January 2000, 18:14 UTC) by its mean month.
pub fn moon(t: i64) -> f32 {
    ((t - 947_182_440) as f64 / (29.530_588_853 * 86400.0)).rem_euclid(1.0) as f32
}

/// "TODAY", "TOMORROW", "IN 3 DAYS", "2 DAYS AGO".
pub fn rel(n: i32, today: i32) -> String {
    match n - today {
        0 => "TODAY".into(),
        1 => "TOMORROW".into(),
        -1 => "YESTERDAY".into(),
        d if d > 0 => format!("IN {d} DAYS"),
        d => format!("{} DAYS AGO", -d),
    }
}

/// An hour's name along the day: 5 AM, 6 ... Noon, 1 ... 12, 1 ... 5.
pub fn hour_name(h: i32) -> String {
    match h {
        _ if CLOCK24 => format!("{}", h % 24),
        5 => "5 AM".into(),
        12 => "Noon".into(),
        h => ((h + 11) % 12 + 1).to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_days() {
        assert_eq!(civil(1970, 0, 1), 0);
        assert_eq!(ymd(0), (1970, 0, 1));
        assert_eq!(wday(0), 3);
        let n = civil(2026, 11, 4);
        assert_eq!(ymd(n), (2026, 11, 4));
        assert_eq!(DOWS[wday(n)], "FRI");
        assert_eq!(civil(2026, 12, 1), civil(2027, 0, 1));
        assert_eq!(month_days(2026 * 12 + 1), 28);
        assert_eq!(month_days(2028 * 12 + 1), 29);
        assert_eq!(monday(n), civil(2026, 10, 30));
    }

    /// A plan of December 2026 as day `on` has it, from and to a day and a minute.
    fn shown(title: &str, on: i32, a: (i32, i32), b: (i32, i32)) -> Option<Plan> {
        let at = |(d, m): (i32, i32)| { let t = when::make(2026, 11, d, m / 60); t + (m % 60) as i64 * 60 };
        let mut st = State::default();
        st.calendar.events = vec![crate::calendar::Event { title: title.into(), start: at(a), end: at(b), ..Default::default() }];
        let d = Day::get(&st, civil(2026, 11, on), None);
        d.all.into_iter().chain(d.timed).next()
    }

    #[test]
    fn a_plan_over_midnight_keeps_its_times() {
        let party = |on| shown("Party", on, (4, 20 * 60), (5, 120));
        let (eve, morning) = (party(4).unwrap(), party(5));
        // The night is the evening's: nothing of it is on the next day.
        assert_eq!((eve.from, eve.to, eve.first, eve.last, ends(&eve, civil(2026, 11, 4))), (1200, 1560, true, true, "2 AM Saturday".into()));
        assert!(morning.is_none());
        assert_eq!(shown("Raid", 4, (5, 60), (5, 180)).unwrap().from, 1500);
        // Up all night: what is after dawn is the next day's as well.
        let night = |on| shown("Drive", on, (4, 22 * 60), (5, 7 * 60)).unwrap();
        assert_eq!((night(4).from, night(4).to, night(4).last), (1320, END, false));
        assert_eq!((night(5).from, night(5).to, night(5).first), (DAWN, 420, false));
        let late = shown("Late", 4, (4, 22 * 60), (5, 0)).unwrap();
        assert!(late.last && late.to == 1440);
        let camp = |on| shown("Camp", on, (4, 17 * 60), (6, 15 * 60)).unwrap();
        assert_eq!(ends(&camp(4), civil(2026, 11, 4)), "Sunday 3 PM");
        if !CLOCK24 {
            assert_eq!((trange(&eve).as_str(), till(&eve).as_str()), ("8 PM-2 AM", "TILL 2 AM"));
            assert_eq!(trange(&late), "10 PM-12 AM");
            assert_eq!([4, 5, 6].map(|n| trange(&camp(n))), ["5 PM-SUN 3 PM", "TILL SUN 3 PM", "TILL 3 PM"]);
            assert_eq!(trange(&shown("Course", 7, (4, 9 * 60), (18, 10 * 60)).unwrap()), "TILL DEC 18");
        }
        assert_eq!(trange(&shown("Off", 4, (4, 0), (5, 0)).unwrap()), "ALL DAY");
    }

    #[test]
    fn a_deadline_is_a_moment() {
        let p = shown("Homework", 4, (4, 1439), (4, 1439)).unwrap();
        assert!(p.moment() && p.first && p.last);
        assert_eq!((p.from, p.to), (1439, 1440));
        if !CLOCK24 {
            assert_eq!(trange(&p), "11:59 PM");
        }
        assert!(shown("Midnight", 3, (4, 0), (4, 0)).unwrap().moment(), "midnight is the evening's");
        assert!(!shown("Call", 4, (4, 600), (4, 601)).unwrap().moment());
    }

    #[test]
    fn the_wait_is_by_what_passes_not_by_the_wall() {
        // (The two half past ones of an autumn night: an hour apart, with the
        // same minute of the same day.)
        let mut p = shown("Brunch", 4, (4, 600), (4, 660)).unwrap();
        let now = |t| Now { t, day: 0, min: 90 };
        p.start = 1_793_550_600 + 9 * 3600 + 1800;
        assert_eq!((wait(p.wait(&now(1_793_550_600))), wait(p.wait(&now(1_793_550_600 + 3600)))), ("In 9 h 30 min".into(), "In 8 h 30 min".into()));
        // The clock shows whole minutes: so does the wait.
        assert_eq!(p.wait(&now(1_793_550_659)), 570);
    }

    fn wx(code: i32, rain: &[(usize, u8, i32)]) -> Wx {
        let mut w = Wx { hi: 0, lo: 0, code, temps: [None; 24], codes: [Some(3); 24], chance: [0; 24] };
        for &(h, c, k) in rain {
            (w.chance[h], w.codes[h]) = (c, Some(k));
        }
        w
    }

    #[test]
    fn rain_in_words() {
        // (Hours of the day from 5 AM on.)
        let hours = |a: usize, b: usize, code| (a - 5..b - 5).map(|h| (h, 60, code)).collect::<Vec<_>>();
        let say = |w: &Wx, h: usize| rain(w, h - 5).map_or(String::new(), |r| r[0].clone());
        let w = wx(3, &hours(15, 19, 61));
        if !CLOCK24 {
            assert_eq!([5, 15, 17, 19].map(|h| say(&w, h)), ["Rain 3 to 7 PM", "Rain until 7 PM", "Rain until 7 PM", ""]);
            assert_eq!(say(&wx(73, &hours(5, 11, 73)), 5), "Snow until 11 AM");
            assert_eq!(say(&wx(61, &hours(18, 29, 61)), 9), "Rain from 6 PM");
            assert_eq!(say(&wx(95, &hours(18, 29, 95)), 18), "Storm all night");
            let two: Vec<_> = hours(6, 9, 61).into_iter().chain(hours(15, 17, 73)).collect();
            assert_eq!(say(&wx(73, &two), 5), "Rain 6 to 9 AM, snow 3 to 5 PM");
            // An hour's pause is none.
            let near: Vec<_> = hours(6, 8, 61).into_iter().chain(hours(9, 11, 61)).collect();
            assert_eq!(say(&wx(61, &near), 5), "Rain 6 to 11 AM");
        }
        assert_eq!(say(&wx(61, &hours(5, 29, 61)), 5), "Rain all day");
        let many: Vec<_> = [2, 8, 13, 19].map(|h| (h, 70, 80)).into();
        assert_eq!(say(&wx(80, &many), 5), "Rain on and off");
        // Hardly likely, or likely under a dry sky; and from a third on where
        // the sky says so too, at the hour's end as well.
        assert_eq!(rain(&wx(3, &[(9, 25, 61)]), 0), None);
        assert_eq!(rain(&wx(3, &[(9, 40, 3)]), 0), None);
        assert!(wx(3, &[(9, 40, 3), (10, 0, 61)]).falls_in(9) && wx(3, &[(23, 40, 61)]).falls_in(23));
    }

    #[test]
    fn the_day_goes_on_past_midnight() {
        let at = |d, h| when::make(2026, 11, d, h);
        let n = civil(2026, 11, 30);
        assert_eq!([at(30, 5), at(30, 23), at(31, 2), at(31, 4)].map(awake), [(n, 300), (n, 1380), (n, 1560), (n, 1680)]);
        assert_eq!(awake(at(31, 5)), (n + 1, 300));
    }

    #[test]
    fn the_moon_is_full_when_it_is() {
        // Full on 23 December 2026 (19:28 UTC), new on 7 January 2027 (20:24).
        assert!((moon(1_798_054_080) - 0.5).abs() < 0.03, "{}", moon(1_798_054_080));
        let new = moon(1_799_353_440);
        assert!(new < 0.03 || new > 0.97, "{new}");
    }

    #[test]
    fn the_sun_where_one_is() {
        // 4 January 2027, as almanacs have it (Universal Time), to two minutes.
        let n = civil(2027, 0, 4);
        let at = |h: i64, m: i64| n as i64 * 86400 + h * 3600 + m * 60;
        let near = |a: i64, b: i64| (a - b).abs() <= 120;
        for (lat, lon, rise, set) in [(32.78, -96.80, at(13, 29), at(23, 33)), (41.88, -87.63, at(13, 18), at(22, 32)), (42.33, -83.05, at(13, 1), at(22, 13)), (51.51, -0.13, at(8, 5), at(16, 6)), (-33.87, 151.21, at(-5, -11), at(9, 9))] {
            let d = daylight(n, n as i64 * 86400 + ((12.0 - lon / 15.0) * 3600.0) as i64, lat, lon);
            assert!(near(d.0, rise) && near(d.1, set), "{lat} {lon}: {:?}", ((d.0 - rise) / 60, (d.1 - set) / 60));
        }
        // West of the date line by its longitude, east of it by its clocks (UTC+14).
        let noon = at(-2, 0);
        let d = daylight(n, noon, 1.87, -157.4);
        assert!(d.0 < noon && noon < d.1);
        // No day, and no night.
        let d = daylight(n, at(11, 0), 78.2, 15.6);
        assert_eq!(d.0, d.1);
        let june = civil(2027, 5, 21);
        let d = daylight(june, june as i64 * 86400 + 11 * 3600, 78.2, 15.6);
        assert_eq!(d.1 - d.0, 86400);
    }

    #[test]
    fn what_falls() {
        let day = |d, code: Option<i32>| Day { n: civil(2026, 11, d), all: vec![], timed: vec![], wx: code.map(|code| Wx { hi: 0, lo: 0, code, temps: [None; 24], codes: [None; 24], chance: [0; 24] }), sun: (0, 0), known: true }.falls();
        assert_eq!(day(4, Some(1)), None);
        assert_eq!(day(4, Some(61)), Some(Falls::Rain));
        assert_eq!(day(4, Some(73)), Some(Falls::Snow));
        assert_eq!(day(24, None), Some(Falls::Snow));
        assert_eq!(day(25, Some(3)), Some(Falls::Snow));
        assert_eq!(day(25, Some(61)), Some(Falls::Rain), "the forecast is never hidden");
        assert_eq!(day(26, Some(3)), None);
    }

    #[test]
    fn words() {
        let p = |a, b| shown("", 4, (4, a), (4, b)).unwrap();
        if !CLOCK24 {
            assert_eq!(trange(&p(17 * 60 + 30, 19 * 60)), "5:30-7 PM");
            assert_eq!(trange(&p(11 * 60, 12 * 60 + 30)), "11 AM-12:30 PM");
            assert_eq!(tclock(16 * 60 + 52), "4:52");
        }
        assert_eq!([0, 25, 69, 120].map(wait), ["Now", "In 25 min", "In 1 h 9 min", "In 2 h"]);
        assert_eq!([-2, 0, 1, 4].map(|d| away(10 + d, 10)), ["2 days ago", "Today", "Tomorrow", "In 4 days"]);
    }
}
