// iCalendar (RFC 5545) as Google Calendar's private addresses serve it: the
// events of one calendar, expanded into the occurrences that touch a window.
// Handles folded lines and escapes, all-day events, UTC, TZID and floating
// times, RRULE (DAILY/WEEKLY/MONTHLY/YEARLY with INTERVAL, COUNT, UNTIL,
// BYDAY, BYMONTHDAY, BYMONTH, BYSETPOS, WKST), RDATE, EXDATE, moved or
// cancelled instances (RECURRENCE-ID) and cancelled events. Zones come from
// the system's zoneinfo by IANA name; VTIMEZONE blocks are not read.
//
// Pure: no I/O, the local zone passed in, so the tests can pin it.
use jiff::tz::TimeZone;
use std::collections::{HashMap, HashSet};

/// One occurrence, in seconds since the epoch. An all-day one runs from
/// local midnight to local midnight.
#[derive(Clone, Debug, PartialEq)]
pub struct Occ {
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    pub title: String,
    pub location: String,
}

pub struct Parsed {
    /// X-WR-CALNAME, the calendar's own name.
    pub name: Option<String>,
    /// Sorted by start.
    pub events: Vec<Occ>,
}

// ---- civil days: days since 1970-01-01, proleptic Gregorian -------------------

pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

pub fn civil(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + (m <= 2) as i64, m, d)
}

/// 0 = Monday, as BYDAY counts.
fn weekday(z: i64) -> u8 {
    (z + 3).rem_euclid(7) as u8
}

fn days_in_month(y: i64, m: i64) -> i64 {
    days_from_civil(y + (m == 12) as i64, m % 12 + 1, 1) - days_from_civil(y, m, 1)
}

/// A wall-clock time in a zone as a moment. A time the clocks skip (spring
/// forward) lands after the gap; a repeated one takes the first.
pub fn instant(tz: &TimeZone, day: i64, sec: i64) -> i64 {
    let (y, m, d) = civil(day);
    let dt = i16::try_from(y)
        .ok()
        .and_then(|y| jiff::civil::DateTime::new(y, m as i8, d as i8, (sec / 3600) as i8, (sec / 60 % 60) as i8, (sec % 60) as i8, 0).ok());
    dt.and_then(|dt| tz.to_ambiguous_timestamp(dt).compatible().ok()).map_or(day * 86400 + sec, |t| t.as_second())
}

// ---- content lines -------------------------------------------------------------

/// Lines with their folds undone (a line starting with a space or tab
/// continues the one before).
fn unfold(text: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for raw in text.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if let Some(rest) = line.strip_prefix(' ').or_else(|| line.strip_prefix('\t')) {
            if let Some(last) = out.last_mut() {
                last.push_str(rest);
                continue;
            }
        }
        if !line.is_empty() {
            out.push(line.to_string());
        }
    }
    out
}

struct Prop {
    name: String,
    params: Vec<(String, String)>,
    value: String,
}

impl Prop {
    fn param(&self, k: &str) -> Option<&str> {
        self.params.iter().find(|(p, _)| p == k).map(|(_, v)| v.as_str())
    }
}

/// NAME;PARAM=a,"b:c";P2=x:value
fn prop(line: &str) -> Option<Prop> {
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() && b[i] != b';' && b[i] != b':' {
        i += 1;
    }
    let name = line[..i].to_ascii_uppercase();
    let mut params = vec![];
    while i < b.len() && b[i] == b';' {
        i += 1;
        let ks = i;
        while i < b.len() && !matches!(b[i], b'=' | b':' | b';') {
            i += 1;
        }
        let key = line[ks..i].to_ascii_uppercase();
        let mut val = String::new();
        if i < b.len() && b[i] == b'=' {
            i += 1;
            loop {
                if i < b.len() && b[i] == b'"' {
                    let s = i + 1;
                    i = s;
                    while i < b.len() && b[i] != b'"' {
                        i += 1;
                    }
                    val.push_str(&line[s..i]);
                    i = (i + 1).min(b.len());
                } else {
                    let s = i;
                    while i < b.len() && !matches!(b[i], b';' | b':' | b',') {
                        i += 1;
                    }
                    val.push_str(&line[s..i]);
                }
                if i < b.len() && b[i] == b',' {
                    val.push(',');
                    i += 1;
                } else {
                    break;
                }
            }
        }
        params.push((key, val));
    }
    if i >= b.len() || b[i] != b':' {
        return None;
    }
    Some(Prop { name, params, value: line[i + 1..].to_string() })
}

/// TEXT values: \n, \, \; \\ undone; newlines become spaces (one line shows).
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('n') | Some('N') => out.push(' '),
                Some(c) => out.push(c),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[derive(Clone, Debug, PartialEq)]
enum Zone {
    Utc,
    Named(String),
    /// No zone: the calendar's own (X-WR-TIMEZONE), else this machine's.
    Floating,
}

/// A DATE or DATE-TIME value: day, and for a time its second of the day and zone.
#[derive(Clone, Debug, PartialEq)]
enum Val {
    Date(i64),
    At(i64, i64, Zone),
}

impl Val {
    fn day(&self) -> i64 {
        match self {
            Val::Date(d) | Val::At(d, ..) => *d,
        }
    }
}

fn parse_val(s: &str, tzid: Option<&str>, date_only: bool) -> Option<Val> {
    let s = s.trim();
    let num = |a: usize, b: usize| -> Option<i64> {
        let t = s.get(a..b)?;
        if t.bytes().all(|c| c.is_ascii_digit()) { t.parse().ok() } else { None }
    };
    let (y, m, d) = (num(0, 4)?, num(4, 6)?, num(6, 8)?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let day = days_from_civil(y, m, d);
    if date_only || s.len() == 8 {
        return Some(Val::Date(day));
    }
    if !matches!(s.as_bytes().get(8), Some(b'T') | Some(b't')) {
        return None;
    }
    let (h, mi, se) = (num(9, 11)?, num(11, 13)?, num(13, 15).unwrap_or(0));
    let zone = if s.ends_with(['Z', 'z']) {
        Zone::Utc
    } else if let Some(t) = tzid.filter(|t| !t.is_empty()) {
        Zone::Named(t.to_string())
    } else {
        Zone::Floating
    };
    Some(Val::At(day, (h * 3600 + mi * 60 + se).min(86399), zone))
}

/// DURATION: [+-]P[nW][nD][T[nH][nM][nS]] in seconds.
fn duration(s: &str) -> Option<i64> {
    let s = s.trim();
    let (neg, s) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let s = s.strip_prefix(['P', 'p'])?;
    let (mut total, mut num) = (0i64, 0i64);
    for ch in s.chars() {
        let unit = match ch.to_ascii_uppercase() {
            c @ '0'..='9' => {
                num = num.saturating_mul(10).saturating_add(c as i64 - '0' as i64);
                continue;
            }
            'T' => continue,
            'W' => 7 * 86400,
            'D' => 86400,
            'H' => 3600,
            'M' => 60,
            'S' => 1,
            _ => return None,
        };
        total = total.saturating_add(num.saturating_mul(unit));
        num = 0;
    }
    Some(if neg { -total } else { total })
}

// ---- zones -----------------------------------------------------------------------

fn lookup(name: &str) -> Option<TimeZone> {
    let name = name.trim().trim_matches('"');
    if let Ok(tz) = TimeZone::get(name) {
        return Some(tz);
    }
    // "/mozilla.org/20050126_1/America/New_York" and the like.
    let parts: Vec<&str> = name.split('/').filter(|p| !p.is_empty()).collect();
    (2..=3).rev().filter(|n| parts.len() > *n).find_map(|n| TimeZone::get(&parts[parts.len() - n..].join("/")).ok())
}

struct Zones {
    local: TimeZone,
    floating: TimeZone,
    named: HashMap<String, TimeZone>,
}

impl Zones {
    fn get(&mut self, z: &Zone) -> TimeZone {
        match z {
            Zone::Utc => TimeZone::UTC,
            Zone::Floating => self.floating.clone(),
            // An unknown zone reads as the calendar's own.
            Zone::Named(n) => self.named.entry(n.clone()).or_insert_with(|| lookup(n).unwrap_or_else(|| self.floating.clone())).clone(),
        }
    }

    /// A date is its local midnight.
    fn instant(&mut self, v: &Val) -> i64 {
        match v {
            Val::Date(d) => instant(&self.local, *d, 0),
            Val::At(d, s, z) => {
                let tz = self.get(z);
                instant(&tz, *d, *s)
            }
        }
    }

    fn key(&mut self, v: &Val) -> Key {
        match v {
            Val::Date(d) => Key::Day(*d),
            Val::At(..) => Key::At(self.instant(v)),
        }
    }
}

/// What an EXDATE or RECURRENCE-ID names: a day (all-day) or a moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Key {
    Day(i64),
    At(i64),
}

// ---- recurrence rules ----------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Debug)]
enum Freq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

#[derive(Debug)]
struct Rule {
    freq: Freq,
    interval: i64,
    count: Option<usize>,
    until: Option<Val>,
    /// (ordinal, weekday): 0 = every one; -1 = the last.
    byday: Vec<(i64, u8)>,
    bymonthday: Vec<i64>,
    bymonth: Vec<i64>,
    bysetpos: Vec<i64>,
    wkst: u8,
}

fn weekday_code(s: &str) -> Option<u8> {
    ["MO", "TU", "WE", "TH", "FR", "SA", "SU"].iter().position(|w| w.eq_ignore_ascii_case(s)).map(|i| i as u8)
}

/// None for what we cannot expand (HOURLY and finer): the event then shows
/// once, at its start.
fn rule(s: &str) -> Option<Rule> {
    let mut r = Rule { freq: Freq::Daily, interval: 1, count: None, until: None, byday: vec![], bymonthday: vec![], bymonth: vec![], bysetpos: vec![], wkst: 0 };
    let mut freq = None;
    let list = |v: &str| -> Vec<i64> { v.split(',').filter_map(|n| n.trim().trim_start_matches('+').parse().ok()).collect() };
    for part in s.trim().split(';') {
        let Some((k, v)) = part.split_once('=') else { continue };
        match k.trim().to_ascii_uppercase().as_str() {
            "FREQ" => {
                freq = match v.trim().to_ascii_uppercase().as_str() {
                    "DAILY" => Some(Freq::Daily),
                    "WEEKLY" => Some(Freq::Weekly),
                    "MONTHLY" => Some(Freq::Monthly),
                    "YEARLY" => Some(Freq::Yearly),
                    _ => return None,
                }
            }
            "INTERVAL" => r.interval = v.trim().parse().unwrap_or(1).max(1),
            "COUNT" => r.count = v.trim().parse().ok(),
            "UNTIL" => r.until = parse_val(v, None, false),
            "BYDAY" => {
                r.byday = v
                    .split(',')
                    .filter_map(|d| {
                        let d = d.trim();
                        let cut = d.len().checked_sub(2)?;
                        let (n, w) = (d.get(..cut)?, d.get(cut..)?);
                        let n = n.trim_start_matches('+');
                        Some((if n.is_empty() { 0 } else { n.parse().ok()? }, weekday_code(w)?))
                    })
                    .collect()
            }
            "BYMONTHDAY" => r.bymonthday = list(v).into_iter().filter(|d| *d != 0 && d.abs() <= 31).collect(),
            "BYMONTH" => r.bymonth = list(v).into_iter().filter(|m| (1..=12).contains(m)).collect(),
            "BYSETPOS" => r.bysetpos = list(v).into_iter().filter(|p| *p != 0).collect(),
            "WKST" => r.wkst = weekday_code(v.trim()).unwrap_or(0),
            _ => {}
        }
    }
    r.freq = freq?;
    Some(r)
}

/// The `ord`th of `days` (0: all of them; negative: from the end).
fn pick(days: &[i64], ord: i64, out: &mut Vec<i64>) {
    match ord {
        0 => out.extend_from_slice(days),
        n if n > 0 => out.extend(days.get(n as usize - 1)),
        n => out.extend(days.len().checked_sub(n.unsigned_abs() as usize).map(|i| days[i])),
    }
}

/// When an expansion stops: after a day (a DATE UNTIL), or after a moment.
enum Until {
    Day(i64),
    At(i64),
}

/// The days of a recurrence, DTSTART's day first (it always counts), up to
/// COUNT, UNTIL or the first one starting at or after `to`. `at` turns a day
/// into the moment that day's occurrence starts.
fn expand(r: &Rule, d0: i64, until: Option<Until>, to: i64, mut at: impl FnMut(i64) -> i64) -> Vec<i64> {
    let mut out = vec![d0];
    let max = r.count.unwrap_or(usize::MAX);
    if out.len() >= max {
        return out;
    }
    let (y0, m0, dm0) = civil(d0);
    let w0 = weekday(d0);
    // A period that starts after this can hold nothing in the window.
    let last = to.div_euclid(86400) + 2;
    let step = r.interval;
    let has_day = |d: i64| r.byday.iter().any(|&(_, w)| w == weekday(d));
    let in_month = |d: i64| r.bymonth.is_empty() || r.bymonth.contains(&civil(d).1);
    let month_days = |y: i64, m: i64| -> Vec<i64> {
        let (n, first) = (days_in_month(y, m), days_from_civil(y, m, 1));
        let mut c = vec![];
        if !r.bymonthday.is_empty() {
            for &md in &r.bymonthday {
                let dm = if md > 0 { md } else { n + 1 + md };
                let d = first + dm - 1;
                if (1..=n).contains(&dm) && (r.byday.is_empty() || has_day(d)) {
                    c.push(d);
                }
            }
        } else if !r.byday.is_empty() {
            for &(ord, w) in &r.byday {
                let all: Vec<i64> = (first..first + n).filter(|&d| weekday(d) == w).collect();
                pick(&all, ord, &mut c);
            }
        } else if dm0 <= n {
            c.push(first + dm0 - 1);
        }
        c
    };
    for k in 0..200_000i64 {
        let (first, mut c): (i64, Vec<i64>) = match r.freq {
            Freq::Daily => {
                let d = d0 + k * step;
                let (y, m, dm) = civil(d);
                let n = days_in_month(y, m);
                let ok = in_month(d)
                    && (r.bymonthday.is_empty() || r.bymonthday.iter().any(|&md| md == dm || md == dm - n - 1))
                    && (r.byday.is_empty() || has_day(d));
                (d, if ok { vec![d] } else { vec![] })
            }
            Freq::Weekly => {
                let start = d0 - (w0 as i64 - r.wkst as i64).rem_euclid(7) + 7 * k * step;
                let c = (start..start + 7).filter(|&d| (if r.byday.is_empty() { weekday(d) == w0 } else { has_day(d) }) && in_month(d)).collect();
                (start, c)
            }
            Freq::Monthly => {
                let mi = m0 - 1 + k * step;
                let (y, m) = (y0 + mi.div_euclid(12), mi.rem_euclid(12) + 1);
                let c = if r.bymonth.is_empty() || r.bymonth.contains(&m) { month_days(y, m) } else { vec![] };
                (days_from_civil(y, m, 1), c)
            }
            Freq::Yearly => {
                let y = y0 + k * step;
                let jan1 = days_from_civil(y, 1, 1);
                let c = if r.bymonth.is_empty() && r.bymonthday.is_empty() && !r.byday.is_empty() {
                    // BYDAY across the whole year: 20MO is the 20th Monday.
                    let len = days_from_civil(y + 1, 1, 1) - jan1;
                    let mut c = vec![];
                    for &(ord, w) in &r.byday {
                        let all: Vec<i64> = (jan1..jan1 + len).filter(|&d| weekday(d) == w).collect();
                        pick(&all, ord, &mut c);
                    }
                    c
                } else {
                    let months: Vec<i64> = if !r.bymonth.is_empty() {
                        r.bymonth.clone()
                    } else if !r.bymonthday.is_empty() {
                        (1..=12).collect()
                    } else {
                        vec![m0]
                    };
                    months.into_iter().flat_map(|m| month_days(y, m)).collect()
                };
                (jan1, c)
            }
        };
        if first > last {
            break;
        }
        c.sort_unstable();
        c.dedup();
        if !r.bysetpos.is_empty() {
            let mut s = vec![];
            for &p in &r.bysetpos {
                pick(&c, p, &mut s);
            }
            s.sort_unstable();
            s.dedup();
            c = s;
        }
        for d in c {
            if d <= d0 {
                continue;
            }
            let t = at(d);
            match until {
                Some(Until::Day(u)) if d > u => return out,
                Some(Until::At(u)) if t > u => return out,
                _ => {}
            }
            if t >= to {
                return out;
            }
            out.push(d);
            if out.len() >= max {
                return out;
            }
        }
    }
    out
}

// ---- events ----------------------------------------------------------------------

#[derive(Default)]
struct Raw {
    uid: String,
    summary: String,
    location: String,
    start: Option<Val>,
    end: Option<Val>,
    duration: Option<i64>,
    rrule: Option<String>,
    rdate: Vec<Val>,
    exdate: Vec<Val>,
    rid: Option<Val>,
    cancelled: bool,
}

/// Every occurrence of every event in `text` that overlaps [from, to).
pub fn parse(text: &str, local: &TimeZone, from: i64, to: i64) -> Parsed {
    let mut name = None;
    let mut cal_tz = None;
    let mut raws: Vec<Raw> = vec![];
    let mut cur: Option<Raw> = None;
    // Components inside the event (VALARM) have properties of their own.
    let mut nested = 0;
    for line in unfold(text) {
        let Some(p) = prop(&line) else { continue };
        match p.name.as_str() {
            "BEGIN" => {
                if cur.is_some() {
                    nested += 1;
                } else if p.value.trim().eq_ignore_ascii_case("VEVENT") {
                    cur = Some(Raw::default());
                }
                continue;
            }
            "END" => {
                if nested > 0 {
                    nested -= 1;
                } else if p.value.trim().eq_ignore_ascii_case("VEVENT") {
                    raws.extend(cur.take());
                }
                continue;
            }
            _ => {}
        }
        let Some(ev) = cur.as_mut() else {
            match p.name.as_str() {
                "X-WR-CALNAME" => name = Some(unescape(&p.value)).filter(|n| !n.is_empty()),
                "X-WR-TIMEZONE" => cal_tz = Some(p.value.trim().to_string()),
                _ => {}
            }
            continue;
        };
        if nested > 0 {
            continue;
        }
        let date_only = p.param("VALUE").map_or(false, |v| v.eq_ignore_ascii_case("DATE"));
        let tzid = p.param("TZID");
        let val = |s: &str| parse_val(s, tzid, date_only);
        match p.name.as_str() {
            "UID" => ev.uid = p.value.trim().to_string(),
            "SUMMARY" => ev.summary = unescape(&p.value),
            "LOCATION" => ev.location = unescape(&p.value),
            "DTSTART" => ev.start = val(&p.value),
            "DTEND" => ev.end = val(&p.value),
            "DURATION" => ev.duration = duration(&p.value),
            "RRULE" => ev.rrule = Some(p.value.clone()),
            // A PERIOD value starts where it starts.
            "RDATE" => ev.rdate.extend(p.value.split(',').filter_map(|s| val(s.split('/').next().unwrap_or(s)))),
            "EXDATE" => ev.exdate.extend(p.value.split(',').filter_map(val)),
            "RECURRENCE-ID" => ev.rid = val(&p.value),
            "STATUS" => ev.cancelled = p.value.trim().eq_ignore_ascii_case("CANCELLED"),
            _ => {}
        }
    }

    let floating = cal_tz.as_deref().and_then(lookup).unwrap_or_else(|| local.clone());
    let mut z = Zones { local: local.clone(), floating, named: HashMap::new() };
    // Instances moved or cancelled, by series.
    let mut moved: HashMap<&str, HashSet<Key>> = HashMap::new();
    for r in &raws {
        if let Some(rid) = &r.rid {
            let k = z.key(rid);
            moved.entry(r.uid.as_str()).or_default().insert(k);
        }
    }
    let mut events = vec![];
    for r in &raws {
        if r.cancelled {
            continue;
        }
        let Some(start) = &r.start else { continue };
        let title = if r.summary.is_empty() { "(No title)".to_string() } else { r.summary.clone() };
        let mut push = |s: i64, e: i64, all_day: bool| {
            if e.max(s + 1) > from && s < to {
                events.push(Occ { start: s, end: e.max(s), all_day, title: title.clone(), location: r.location.clone() });
            }
        };
        match start {
            Val::Date(d0) => {
                let days = match &r.end {
                    Some(e) => e.day() - d0,
                    None => r.duration.map_or(1, |s| s / 86400),
                }
                .clamp(1, 400);
                let local = z.local.clone();
                let span = |d: i64| (instant(&local, d, 0), instant(&local, d + days, 0));
                let rule = r.rrule.as_deref().filter(|_| r.rid.is_none()).and_then(rule);
                if rule.is_none() && (r.rdate.is_empty() || r.rid.is_some()) {
                    let (s, e) = span(*d0);
                    push(s, e, true);
                    continue;
                }
                let mut skip: HashSet<Key> = r.exdate.iter().map(|v| Key::Day(v.day())).collect();
                skip.extend(moved.get(r.uid.as_str()).into_iter().flatten().copied());
                let mut days_on = match &rule {
                    Some(rule) => {
                        let until = rule.until.as_ref().map(|u| match u {
                            Val::Date(d) => Until::Day(*d),
                            Val::At(..) => Until::At(z.instant(u)),
                        });
                        expand(rule, *d0, until, to, |d| instant(&local, d, 0))
                    }
                    None => vec![*d0],
                };
                days_on.extend(r.rdate.iter().map(Val::day));
                days_on.sort_unstable();
                days_on.dedup();
                for d in days_on {
                    if !skip.contains(&Key::Day(d)) {
                        let (s, e) = span(d);
                        push(s, e, true);
                    }
                }
            }
            Val::At(d0, sec, zone) => {
                let tz = z.get(zone);
                let s0 = instant(&tz, *d0, *sec);
                let len = match (&r.end, r.duration) {
                    (Some(e), _) => z.instant(e) - s0,
                    (None, Some(d)) => d,
                    (None, None) => 0,
                }
                // Nothing runs for over a year (and no bad DTEND overflows).
                .clamp(0, 400 * 86400);
                let rule = r.rrule.as_deref().filter(|_| r.rid.is_none()).and_then(rule);
                if rule.is_none() && (r.rdate.is_empty() || r.rid.is_some()) {
                    push(s0, s0 + len, false);
                    continue;
                }
                let mut skip: HashSet<Key> = HashSet::new();
                for v in &r.exdate {
                    // A date-only EXDATE on a timed series takes out that day.
                    let k = z.key(v);
                    skip.insert(k);
                }
                skip.extend(moved.get(r.uid.as_str()).into_iter().flatten().copied());
                let mut starts: Vec<(i64, i64)> = match &rule {
                    Some(rule) => {
                        let until = rule.until.as_ref().map(|u| match u {
                            Val::Date(d) => Until::Day(*d),
                            // A floating UNTIL is in the series' own zone.
                            Val::At(d, s, Zone::Floating) => Until::At(instant(&tz, *d, *s)),
                            Val::At(..) => Until::At(z.instant(u)),
                        });
                        expand(rule, *d0, until, to, |d| instant(&tz, d, *sec)).into_iter().map(|d| (d, instant(&tz, d, *sec))).collect()
                    }
                    None => vec![(*d0, s0)],
                };
                for v in &r.rdate {
                    let t = z.instant(v);
                    starts.push((v.day(), t));
                }
                starts.sort_unstable_by_key(|s| s.1);
                starts.dedup_by_key(|s| s.1);
                for (d, s) in starts {
                    if !skip.contains(&Key::At(s)) && !skip.contains(&Key::Day(d)) {
                        push(s, s + len, false);
                    }
                }
            }
        }
    }
    events.sort_by(|a, b| (a.start, !a.all_day, &a.title).cmp(&(b.start, !b.all_day, &b.title)));
    Parsed { name, events }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chicago() -> TimeZone {
        TimeZone::get("America/Chicago").expect("zoneinfo has America/Chicago")
    }

    /// Local midnight of a day in Chicago, and a wall time there.
    fn at(y: i64, m: i64, d: i64, h: i64, min: i64) -> i64 {
        instant(&chicago(), days_from_civil(y, m, d), h * 3600 + min * 60)
    }

    fn utc(y: i64, m: i64, d: i64, h: i64, min: i64) -> i64 {
        days_from_civil(y, m, d) * 86400 + h * 3600 + min * 60
    }

    fn cal(events: &str) -> String {
        format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nX-WR-CALNAME:Test\r\nX-WR-TIMEZONE:America/Chicago\r\n{}END:VCALENDAR\r\n", events.replace('\n', "\r\n"))
    }

    /// Everything from 2026-01-01 to 2028-01-01 (Chicago).
    fn run(events: &str) -> Vec<Occ> {
        parse(&cal(events), &chicago(), at(2026, 1, 1, 0, 0), at(2028, 1, 1, 0, 0)).events
    }

    fn starts(v: &[Occ]) -> Vec<i64> {
        v.iter().map(|o| o.start).collect()
    }

    #[test]
    fn civil_round_trip() {
        for z in [-800_000, -1, 0, 1, 10_957, 20_000, 2_000_000] {
            let (y, m, d) = civil(z);
            assert_eq!(days_from_civil(y, m, d), z);
        }
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(weekday(0), 3); // a Thursday
        assert_eq!(weekday(days_from_civil(2026, 12, 4)), 4); // a Friday
        assert_eq!(days_in_month(2028, 2), 29);
        assert_eq!(days_in_month(2026, 2), 28);
        assert_eq!(days_in_month(2026, 12), 31);
    }

    #[test]
    fn utc_tzid_and_floating() {
        let v = run("BEGIN:VEVENT\nUID:a\nSUMMARY:Utc\nDTSTART:20261204T150000Z\nDTEND:20261204T160000Z\nEND:VEVENT\n\
                     BEGIN:VEVENT\nUID:b\nSUMMARY:New York\nDTSTART;TZID=America/New_York:20261204T100000\nDTEND;TZID=America/New_York:20261204T103000\nEND:VEVENT\n\
                     BEGIN:VEVENT\nUID:c\nSUMMARY:Floating\nDTSTART:20261204T080000\nDURATION:PT45M\nEND:VEVENT\n\
                     BEGIN:VEVENT\nUID:d\nSUMMARY:Quoted\nDTSTART;TZID=\"Europe/London\":20260704T120000\nEND:VEVENT\n");
        let get = |t: &str| v.iter().find(|o| o.title == t).unwrap().clone();
        assert_eq!(get("Utc").start, utc(2026, 12, 4, 15, 0));
        assert_eq!(get("Utc").end - get("Utc").start, 3600);
        // 10:00 in New York is 9:00 in Chicago.
        assert_eq!(get("New York").start, at(2026, 12, 4, 9, 0));
        assert_eq!(get("New York").end, at(2026, 12, 4, 9, 30));
        // No zone: the calendar's X-WR-TIMEZONE.
        assert_eq!(get("Floating").start, at(2026, 12, 4, 8, 0));
        assert_eq!(get("Floating").end - get("Floating").start, 45 * 60);
        // British summer time: 12:00 BST = 11:00 UTC.
        assert_eq!(get("Quoted").start, utc(2026, 7, 4, 11, 0));
        assert!(v.iter().all(|o| !o.all_day));
    }

    #[test]
    fn weekly_keeps_wall_time_across_dst() {
        // Clocks go back in Chicago on Sunday 1 November 2026.
        let v = run("BEGIN:VEVENT\nUID:w\nSUMMARY:Standup\nDTSTART;TZID=America/Chicago:20261026T090000\nDTEND;TZID=America/Chicago:20261026T091500\n\
                     RRULE:FREQ=WEEKLY;BYDAY=MO,WE;COUNT=4\nEND:VEVENT\n");
        assert_eq!(starts(&v), vec![at(2026, 10, 26, 9, 0), at(2026, 10, 28, 9, 0), at(2026, 11, 2, 9, 0), at(2026, 11, 4, 9, 0)]);
        // 9:00 CDT is 14:00 UTC; 9:00 CST is 15:00 UTC.
        assert_eq!(v[0].start, utc(2026, 10, 26, 14, 0));
        assert_eq!(v[2].start, utc(2026, 11, 2, 15, 0));
        assert!(v.iter().all(|o| o.end - o.start == 15 * 60));
    }

    #[test]
    fn spring_forward_gap_lands_after() {
        // 02:30 does not exist in Chicago on 8 March 2026: it reads as 03:30 CDT.
        let v = run("BEGIN:VEVENT\nUID:g\nSUMMARY:Gap\nDTSTART;TZID=America/Chicago:20260307T023000\nRRULE:FREQ=DAILY;COUNT=3\nEND:VEVENT\n");
        assert_eq!(v.len(), 3);
        assert_eq!(v[0].start, utc(2026, 3, 7, 8, 30));
        assert_eq!(v[1].start, utc(2026, 3, 8, 8, 30));
        assert_eq!(v[2].start, utc(2026, 3, 9, 7, 30));
    }

    #[test]
    fn all_day_single_and_multi_day() {
        let v = run("BEGIN:VEVENT\nUID:x\nSUMMARY:Trip\nDTSTART;VALUE=DATE:20261224\nDTEND;VALUE=DATE:20261227\nEND:VEVENT\n\
                     BEGIN:VEVENT\nUID:y\nSUMMARY:Holiday\nDTSTART;VALUE=DATE:20261225\nEND:VEVENT\n\
                     BEGIN:VEVENT\nUID:z\nSUMMARY:Over DST\nDTSTART;VALUE=DATE:20261031\nDTEND;VALUE=DATE:20261102\nEND:VEVENT\n");
        let get = |t: &str| v.iter().find(|o| o.title == t).unwrap().clone();
        let trip = get("Trip");
        assert!(trip.all_day);
        assert_eq!((trip.start, trip.end), (at(2026, 12, 24, 0, 0), at(2026, 12, 27, 0, 0)));
        let h = get("Holiday");
        assert_eq!((h.start, h.end), (at(2026, 12, 25, 0, 0), at(2026, 12, 26, 0, 0)));
        // Two local days, one of them 25 hours long.
        let d = get("Over DST");
        assert_eq!((d.start, d.end), (at(2026, 10, 31, 0, 0), at(2026, 11, 2, 0, 0)));
        assert_eq!(d.end - d.start, 49 * 3600);
    }

    #[test]
    fn exdate_and_count() {
        // COUNT counts the excluded one too (RFC 5545): five generated, one taken out.
        let v = run("BEGIN:VEVENT\nUID:e\nSUMMARY:Gym\nDTSTART;TZID=America/Chicago:20260302T070000\nRRULE:FREQ=DAILY;COUNT=5\n\
                     EXDATE;TZID=America/Chicago:20260304T070000\nEND:VEVENT\n");
        assert_eq!(starts(&v), vec![at(2026, 3, 2, 7, 0), at(2026, 3, 3, 7, 0), at(2026, 3, 5, 7, 0), at(2026, 3, 6, 7, 0)]);
        // Several EXDATEs on one line, in UTC; and a second EXDATE line.
        let v = run("BEGIN:VEVENT\nUID:e2\nSUMMARY:Sync\nDTSTART;TZID=America/Chicago:20260601T100000\nRRULE:FREQ=WEEKLY;COUNT=5\n\
                     EXDATE:20260608T150000Z,20260615T150000Z\nEXDATE;TZID=America/Chicago:20260629T100000\nEND:VEVENT\n");
        assert_eq!(starts(&v), vec![at(2026, 6, 1, 10, 0), at(2026, 6, 22, 10, 0)]);
        // All-day.
        let v = run("BEGIN:VEVENT\nUID:e3\nSUMMARY:Bins\nDTSTART;VALUE=DATE:20260105\nRRULE:FREQ=WEEKLY;COUNT=3\nEXDATE;VALUE=DATE:20260112\nEND:VEVENT\n");
        assert_eq!(starts(&v), vec![at(2026, 1, 5, 0, 0), at(2026, 1, 19, 0, 0)]);
    }

    #[test]
    fn overrides_move_and_cancel_instances() {
        let v = run("BEGIN:VEVENT\nUID:s@google.com\nSUMMARY:1:1\nDTSTART;TZID=America/Chicago:20261103T140000\nDTEND;TZID=America/Chicago:20261103T143000\n\
                     RRULE:FREQ=WEEKLY;UNTIL=20261124T235959Z\nEND:VEVENT\n\
                     BEGIN:VEVENT\nUID:s@google.com\nRECURRENCE-ID;TZID=America/Chicago:20261110T140000\nSUMMARY:1:1 (moved)\n\
                     DTSTART;TZID=America/Chicago:20261111T160000\nDTEND;TZID=America/Chicago:20261111T170000\nLOCATION:Room 4\nEND:VEVENT\n\
                     BEGIN:VEVENT\nUID:s@google.com\nRECURRENCE-ID:20261117T200000Z\nSTATUS:CANCELLED\nSUMMARY:1:1\n\
                     DTSTART;TZID=America/Chicago:20261117T140000\nEND:VEVENT\n");
        let got: Vec<(i64, &str)> = v.iter().map(|o| (o.start, o.title.as_str())).collect();
        assert_eq!(got, vec![(at(2026, 11, 3, 14, 0), "1:1"), (at(2026, 11, 11, 16, 0), "1:1 (moved)"), (at(2026, 11, 24, 14, 0), "1:1")]);
        assert_eq!(v[1].location, "Room 4");
        assert_eq!(v[1].end - v[1].start, 3600);
    }

    #[test]
    fn until_is_inclusive() {
        let v = run("BEGIN:VEVENT\nUID:u\nSUMMARY:U\nDTSTART;TZID=America/Chicago:20260105T090000\nRRULE:FREQ=WEEKLY;UNTIL=20260119T150000Z\nEND:VEVENT\n");
        assert_eq!(starts(&v), vec![at(2026, 1, 5, 9, 0), at(2026, 1, 12, 9, 0), at(2026, 1, 19, 9, 0)]);
        let v = run("BEGIN:VEVENT\nUID:u2\nSUMMARY:U\nDTSTART;VALUE=DATE:20260105\nRRULE:FREQ=DAILY;UNTIL=20260107\nEND:VEVENT\n");
        assert_eq!(v.len(), 3);
    }

    #[test]
    fn monthly_and_yearly_rules() {
        let days = |v: &[Occ]| -> Vec<(i64, i64)> {
            v.iter().map(|o| { let (_, m, d) = civil(o.start.div_euclid(86400)); (m, d) }).collect()
        };
        // The last Friday of each month (times at noon UTC so the day is plain).
        let v = run("BEGIN:VEVENT\nUID:m1\nSUMMARY:M\nDTSTART:20260130T120000Z\nRRULE:FREQ=MONTHLY;BYDAY=-1FR;COUNT=4\nEND:VEVENT\n");
        assert_eq!(days(&v), vec![(1, 30), (2, 27), (3, 27), (4, 24)]);
        // The 31st skips the short months.
        let v = run("BEGIN:VEVENT\nUID:m2\nSUMMARY:M\nDTSTART:20260131T120000Z\nRRULE:FREQ=MONTHLY;COUNT=4\nEND:VEVENT\n");
        assert_eq!(days(&v), vec![(1, 31), (3, 31), (5, 31), (7, 31)]);
        // Every other month on the second Monday.
        let v = run("BEGIN:VEVENT\nUID:m3\nSUMMARY:M\nDTSTART:20260112T120000Z\nRRULE:FREQ=MONTHLY;INTERVAL=2;BYDAY=2MO;COUNT=3\nEND:VEVENT\n");
        assert_eq!(days(&v), vec![(1, 12), (3, 9), (5, 11)]);
        // The last weekday of the month, through BYSETPOS.
        let v = run("BEGIN:VEVENT\nUID:m4\nSUMMARY:M\nDTSTART:20260130T120000Z\nRRULE:FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1;COUNT=3\nEND:VEVENT\n");
        assert_eq!(days(&v), vec![(1, 30), (2, 27), (3, 31)]);
        // Thanksgiving: the fourth Thursday of November.
        let v = run("BEGIN:VEVENT\nUID:y1\nSUMMARY:Y\nDTSTART;VALUE=DATE:20261126\nRRULE:FREQ=YEARLY;BYMONTH=11;BYDAY=4TH\nEND:VEVENT\n");
        assert_eq!(starts(&v), vec![at(2026, 11, 26, 0, 0), at(2027, 11, 25, 0, 0)]);
        // A birthday on 29 February shows only in leap years.
        let v = parse(&cal("BEGIN:VEVENT\nUID:y2\nSUMMARY:Leap\nDTSTART;VALUE=DATE:20240229\nRRULE:FREQ=YEARLY\nEND:VEVENT\n"), &chicago(), at(2025, 1, 1, 0, 0), at(2033, 1, 1, 0, 0)).events;
        assert_eq!(starts(&v), vec![at(2028, 2, 29, 0, 0), at(2032, 2, 29, 0, 0)]);
        // Negative BYMONTHDAY: the last day of the month.
        let v = run("BEGIN:VEVENT\nUID:m5\nSUMMARY:M\nDTSTART:20260131T120000Z\nRRULE:FREQ=MONTHLY;BYMONTHDAY=-1;COUNT=3\nEND:VEVENT\n");
        assert_eq!(days(&v), vec![(1, 31), (2, 28), (3, 31)]);
    }

    #[test]
    fn weekly_interval_honours_wkst() {
        // Every other week on Tuesday and Sunday: which Sunday pairs with a
        // Tuesday depends on where weeks start (RFC 5545's own example).
        let base = "BEGIN:VEVENT\nUID:k\nSUMMARY:K\nDTSTART:19970805T090000Z\nRRULE:FREQ=WEEKLY;INTERVAL=2;COUNT=4;BYDAY=TU,SU;WKST=";
        let d = |wkst: &str| -> Vec<i64> {
            let v = parse(&cal(&format!("{base}{wkst}\nEND:VEVENT\n")), &chicago(), utc(1997, 1, 1, 0, 0), utc(1998, 1, 1, 0, 0)).events;
            v.iter().map(|o| civil(o.start.div_euclid(86400)).2).collect()
        };
        assert_eq!(d("MO"), vec![5, 10, 19, 24]);
        assert_eq!(d("SU"), vec![5, 17, 19, 31]);
    }

    #[test]
    fn only_the_window_is_expanded() {
        // A daily series since 2015, forever: only the window's days come back.
        let text = cal("BEGIN:VEVENT\nUID:l\nSUMMARY:Pills\nDTSTART;TZID=America/Chicago:20150101T080000\nRRULE:FREQ=DAILY\nEND:VEVENT\n");
        let (from, to) = (at(2026, 11, 27, 0, 0), at(2027, 2, 2, 0, 0));
        let v = parse(&text, &chicago(), from, to).events;
        assert_eq!(v.len(), 67);
        assert_eq!(v[0].start, at(2026, 11, 27, 8, 0));
        assert_eq!(v.last().unwrap().start, at(2027, 2, 1, 8, 0));
        // A COUNT that ran out before the window leaves nothing.
        let text = cal("BEGIN:VEVENT\nUID:l2\nSUMMARY:Old\nDTSTART;TZID=America/Chicago:20150101T080000\nRRULE:FREQ=WEEKLY;COUNT=10\nEND:VEVENT\n");
        assert!(parse(&text, &chicago(), from, to).events.is_empty());
        // Something already under way when the window opens still counts.
        let text = cal("BEGIN:VEVENT\nUID:l3\nSUMMARY:Long\nDTSTART;VALUE=DATE:20261120\nDTEND;VALUE=DATE:20261201\nEND:VEVENT\n");
        assert_eq!(parse(&text, &chicago(), from, to).events.len(), 1);
    }

    #[test]
    fn folding_escapes_alarms_and_cancelled() {
        let v = run("BEGIN:VEVENT\nUID:f\nSUMMARY:Dinner with Sam\\, Alex \n and Jo\\; bring\\nwine\nLOCATION:Luigi's\\, 5th St\n\
                     DTSTART:20260704T230000Z\nBEGIN:VALARM\nACTION:DISPLAY\nSUMMARY:alarm text\nDESCRIPTION:Reminder\nTRIGGER:-PT10M\nEND:VALARM\nEND:VEVENT\n\
                     BEGIN:VEVENT\nUID:c\nSUMMARY:Called off\nSTATUS:CANCELLED\nDTSTART:20260705T230000Z\nEND:VEVENT\n\
                     BEGIN:VEVENT\nUID:h\nSUMMARY:Hourly\nDTSTART:20260706T230000Z\nRRULE:FREQ=HOURLY;COUNT=5\nEND:VEVENT\n");
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].title, "Dinner with Sam, Alex and Jo; bring wine");
        assert_eq!(v[0].location, "Luigi's, 5th St");
        // A rule we cannot expand shows the first occurrence only.
        assert_eq!(v[1].title, "Hourly");
    }

    #[test]
    fn rdate_adds_occurrences() {
        let v = run("BEGIN:VEVENT\nUID:r\nSUMMARY:R\nDTSTART;TZID=America/Chicago:20260105T090000\nRRULE:FREQ=WEEKLY;COUNT=2\n\
                     RDATE;TZID=America/Chicago:20260107T130000\nEND:VEVENT\n");
        assert_eq!(starts(&v), vec![at(2026, 1, 5, 9, 0), at(2026, 1, 7, 13, 0), at(2026, 1, 12, 9, 0)]);
    }

    #[test]
    fn calendar_name_and_bad_input() {
        let p = parse(&cal("BEGIN:VEVENT\nUID:q\nDTSTART:garbage\nEND:VEVENT\nBEGIN:VEVENT\nSUMMARY:no start\nEND:VEVENT\n"), &chicago(), 0, i64::MAX / 4);
        assert_eq!(p.name.as_deref(), Some("Test"));
        assert!(p.events.is_empty());
        assert!(parse("not a calendar at all", &chicago(), 0, 1 << 40).events.is_empty());
        assert_eq!(duration("P1W2DT3H4M5S"), Some(7 * 86400 + 2 * 86400 + 3 * 3600 + 4 * 60 + 5));
        assert_eq!(duration("-PT15M"), Some(-900));
    }
}
