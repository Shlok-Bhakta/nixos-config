// The days the blind shows, from the services: each day's plans (calendar.rs,
// every calendar in its own colour), its weather (weather.rs: the hours, the
// high and low, the sky's code) and its sun. Days are counted as civil day
// numbers (days since 1 January 1970, local calendar), so walking the month
// never trips over a DST hour.
use crate::state::State;
use crate::theme::*;
use crate::ui::draw::Rgba;
use crate::when;
use std::collections::HashSet;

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

/// Now, as the blind counts it: the moment, its day and its minute.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Now {
    pub t: i64,
    pub day: i32,
    pub min: i32,
}

impl Now {
    pub fn of(st: &State) -> Now {
        let t = when::now(st);
        Now { t, day: day_of(t), min: minute(t) }
    }
    /// Whether minute `m` of day `n` has gone by.
    pub fn past(&self, n: i32, m: i32) -> bool {
        n < self.day || (n == self.day && m <= self.min)
    }
}

/// One thing on the calendar, placed on its day by minutes (clamped to the day).
#[derive(Clone, Debug)]
pub struct Plan {
    pub from: i32,
    pub to: i32,
    pub title: String,
    pub place: String,
    pub color: Rgba,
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
    /// The name as the dot font writes it.
    pub fn label(&self) -> String {
        self.title.trim().to_uppercase()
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
    /// The forecast temperature at each hour, where it has one.
    pub temps: [Option<f32>; 24],
    /// Each hour's own sky (WMO code) and its chance of rain or snow, %.
    pub codes: [Option<i32>; 24],
    pub chance: [u8; 24],
}

impl Wx {
    pub fn wet(&self) -> bool {
        wet(self.code)
    }
    /// Whether something falls in hour `h` (0-23), likely enough to say so.
    pub fn falls_in(&self, h: usize) -> bool {
        self.chance[h] >= 30 && self.codes[h].is_some_and(wet) || self.chance[h] >= 50
    }
    pub fn sunny(&self) -> bool {
        self.code <= 1
    }
    /// The temperature at a minute of the day, between the hours.
    pub fn at(&self, m: f32) -> Option<f32> {
        let h = (m / 60.0).clamp(0.0, 23.0);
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
        let (from, to) = (midnight(n), midnight(n + 1));
        let cal = &st.calendar;
        let (mut all, mut timed) = (vec![], vec![]);
        for e in cal.day(from, to) {
            let p = Plan {
                from: if e.start <= from { 0 } else { minute(e.start) },
                to: if e.end >= to { 1440 } else { minute(e.end).max(minute(e.start.max(from)) + 1) },
                title: e.title.clone(),
                place: e.location.split(',').next().unwrap_or("").trim().to_string(),
                color: cal.color(e),
                routine: routine.is_some_and(|r| r.contains(&e.title)),
                first: e.start >= from,
                last: e.end <= to,
                start: e.start,
                end: e.end,
                link: e.link.clone(),
                unsure: e.unsure,
            };
            if e.all_day || (e.start <= from && e.end >= to) {
                all.push(p);
            } else {
                timed.push(p);
            }
        }
        Day { n, all, timed, wx: weather(st, n), sun: sun(st, n), known: cal.knows(from, when::now(st)) }
    }

    /// The first plan still to start after minute `m`, and one under way.
    pub fn next(&self, m: i32) -> Option<&Plan> {
        self.timed.iter().find(|p| p.from > m)
    }
    pub fn current(&self, m: i32) -> Option<&Plan> {
        self.timed.iter().rfind(|p| p.from <= m && m < p.to)
    }
}

/// The next plan to begin after now, on whatever day (within a week), and
/// that day: tomorrow's first once today is over.
pub fn coming(st: &State, now: &Now) -> Option<(i32, Plan)> {
    let first = st.calendar.events.iter().find(|e| !e.all_day && e.start > now.t && e.start < now.t + 7 * 86400)?;
    let n = day_of(first.start);
    Day::get(st, n, None).timed.into_iter().find(|p| p.start == first.start).map(|p| (n, p))
}

/// What comes back week after week.
pub fn routine(st: &State) -> HashSet<String> {
    let mut seen: std::collections::HashMap<&str, HashSet<i32>> = Default::default();
    for e in st.calendar.events.iter().filter(|e| !e.all_day) {
        seen.entry(e.title.as_str()).or_default().insert(day_of(e.start));
    }
    seen.into_iter().filter(|(_, d)| d.len() >= 3).map(|(t, _)| t.to_string()).collect()
}

/// Day n's weather from the hourly forecast (and the day's own code when the
/// forecast has days).
fn weather(st: &State, n: i32) -> Option<Wx> {
    let w = &st.weather;
    let (from, to) = (midnight(n), midnight(n + 1));
    let mut temps = [None; 24];
    let mut hours = [None; 24];
    let mut chance = [0u8; 24];
    let mut codes = vec![];
    for s in w.hourly.iter().filter(|s| s.t >= from && s.t < to) {
        let h = when::local(s.t).hour as usize;
        temps[h] = Some(s.temp as f32);
        hours[h] = Some(s.code);
        chance[h] = s.rain.clamp(0.0, 100.0) as u8;
        if (8..=20).contains(&h) {
            codes.push(s.code);
        }
    }
    let known: Vec<f32> = temps.iter().flatten().copied().collect();
    if known.len() < 6 {
        return None;
    }
    let hi = known.iter().cloned().fold(f32::MIN, f32::max);
    let lo = known.iter().cloned().fold(f32::MAX, f32::min);
    let daily = w.daily.iter().find(|d| d.sunrise >= from && d.sunrise < to).map(|d| d.code);
    // Without the day's own code: the worst weather that lasts two hours or more.
    let code = daily.unwrap_or_else(|| {
        let lasting = |c: &i32| codes.iter().filter(|x| *x == c).count() >= 2;
        codes.iter().copied().filter(lasting).max().unwrap_or(3)
    });
    Some(Wx { hi: hi.round() as i32, lo: lo.round() as i32, code, temps, codes: hours, chance })
}

/// Sunrise and sunset in minutes: the forecast's, or worked out from the
/// latitude (35°N when nobody has said) with noon at 12, an hour later
/// under daylight saving.
pub fn sun(st: &State, n: i32) -> (i32, i32) {
    let (from, to) = (midnight(n), midnight(n + 1));
    if let Some(d) = st.weather.daily.iter().find(|d| d.sunrise >= from && d.sunrise < to) {
        return (minute(d.sunrise), minute(d.sunset));
    }
    let lat = st.weather.latitude.unwrap_or(35.0).to_radians();
    let (y, _, _) = ymd(n);
    let doy = (n - civil(y, 0, 1) + 1) as f64;
    let decl = (-23.44 * (std::f64::consts::TAU * (doy + 10.0) / 365.0).cos()).to_radians();
    let half = (-(lat.tan()) * decl.tan()).clamp(-1.0, 1.0).acos().to_degrees() / 15.0 * 60.0;
    let noon = 12.0 * 60.0 + if dst(from + 12 * 3600) { 60.0 } else { 0.0 };
    ((noon - half).round() as i32, (noon + half).round() as i32)
}

fn dst(t: i64) -> bool {
    unsafe {
        let t = t as libc::time_t;
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        tm.tm_isdst > 0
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

/// "5:30-7 PM", "11 AM-12:30 PM".
pub fn trange(p: &Plan) -> String {
    let (a, b) = (p.from, p.to);
    if CLOCK24 {
        return format!("{}-{}", tclock(a), tclock(b));
    }
    if ap(a) == ap(b) { format!("{}-{} {}", tshort(a), tshort(b), ap(b)) } else { format!("{} {}-{} {}", tshort(a), ap(a), tshort(b), ap(b)) }
}

/// "IN 1H 9M", "IN 25M".
pub fn until(mins: i32) -> String {
    let (h, m) = (mins / 60, mins % 60);
    match (h, m) {
        (0, m) => format!("IN {m}M"),
        (h, 0) => format!("IN {h}H"),
        (h, m) => format!("IN {h}H {m}M"),
    }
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

/// An hour's name on the ruler: 6AM, 7 ... NOON, 1PM ... 12 (midnight).
pub fn hour_name(h: i32) -> String {
    if CLOCK24 {
        return format!("{}", h % 24);
    }
    match h {
        6 => "6AM".into(),
        0 => "12AM".into(),
        12 => "NOON".into(),
        13 => "1PM".into(),
        24 => "12".into(),
        h => (h % 12).to_string(),
    }
}

/// Words broken into lines of at most `n` characters.
pub fn wrap(s: &str, n: usize) -> Vec<String> {
    let mut out = vec![];
    let mut line = String::new();
    for w in s.split_whitespace() {
        if !line.is_empty() && line.chars().count() + 1 + w.chars().count() > n {
            out.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(w);
    }
    if !line.is_empty() {
        out.push(line);
    }
    out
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
        let p = |from, to| Plan { from, to, title: String::new(), place: String::new(), color: TEXT, routine: false, first: true, last: true, start: 0, end: 0, link: None, unsure: false };
        if !CLOCK24 {
            assert_eq!(trange(&p(17 * 60 + 30, 19 * 60)), "5:30-7 PM");
            assert_eq!(trange(&p(11 * 60, 12 * 60 + 30)), "11 AM-12:30 PM");
            assert_eq!(tclock(16 * 60 + 52), "4:52");
        }
        assert_eq!(until(69), "IN 1H 9M");
        assert_eq!(until(25), "IN 25M");
        assert_eq!(wrap("QUARTERLY BUSINESS REVIEW", 18), vec!["QUARTERLY BUSINESS", "REVIEW"]);
    }
}
