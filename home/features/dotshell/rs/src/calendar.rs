// Calendars for the clock's blind (blind/): iCal (ICS) addresses, such as Google
// Calendar's "secret address in iCal format", read-only and needing no
// sign-in. They are listed in ~/.config/dotshell/calendars (keep it mode 600:
// the addresses are passwords):
//
//   # address                                   label (optional)  colour (optional)
//   https://calendar.google.com/calendar/ical/…/basic.ics   Work   blue
//   webcal://example.com/holidays.ics                       US holidays  peach
//
// One calendar per line; blank lines and lines starting with # are skipped.
// The label may have spaces; the colour, last, is a Catppuccin Mocha name.
// Without a label the calendar's own name is used. Without the file nothing
// shows.
//
// Each address is fetched at most every 15 minutes, riding on the clock's
// regular check (no timer of its own), and again when the blind opens on
// data over 5 minutes old; failures retry after 2. The occurrences from 40
// days back to 400 ahead are kept in $XDG_CACHE_HOME/dotshell/calendar.json
// so they show offline and right after boot. Addresses are never logged or
// cached.
use crate::app::App;
use crate::blind::sky;
use crate::ics;
use crate::state::State;
use crate::theme::*;
use crate::ui::draw::Rgba;
use crate::when;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::OnceLock;

/// The colours a calendar may take, by name.
pub const PALETTE: [(&str, Rgba); 14] = [
    ("rosewater", ROSEWATER),
    ("flamingo", FLAMINGO),
    ("pink", PINK),
    ("mauve", MAUVE),
    ("red", RED),
    ("maroon", Rgba::hex(0xeba0ac)),
    ("peach", PEACH),
    ("yellow", YELLOW),
    ("green", GREEN),
    ("teal", TEAL),
    ("sky", SKY),
    ("sapphire", Rgba::hex(0x74c7ec)),
    ("blue", BLUE),
    ("lavender", LAVENDER),
];
/// Given in turn to calendars without a colour: blue, peach, green, mauve...
const DEFAULTS: [usize; 8] = [12, 6, 8, 3, 2, 9, 7, 10];

/// Refetch this often.
const EVERY: i64 = 15 * 60;
/// Opening the blind refetches data older than this.
const STALE: i64 = 5 * 60;
/// After every fetch failed.
const RETRY: i64 = 2 * 60;
/// The days kept, whole ones: the month before this one, and a year and a
/// month to come.
const BEHIND: i32 = 40;
const AHEAD: i32 = 400;
/// What lasts longer than this is kept track of by itself: there is little of it.
const LONG: i64 = 2 * 86400;
/// Three times within so many days is a routine.
const ROUTINE: i32 = 35;
/// An event starting this soon lights the dot by the bar's clock.
pub const SOON: i64 = 15 * 60;

#[derive(Clone, Debug, PartialEq)]
pub struct Cal {
    pub label: String,
    /// Into PALETTE.
    pub tint: usize,
    /// When it last brought anything; 0: never yet.
    pub good: i64,
    /// Rounds since that it was asked and brought nothing, while there was a
    /// line to ask on.
    pub misses: u32,
    /// The days its events are known for (counted as sky::civil does): the
    /// first, and the one after the last. The same twice: none.
    pub days: (i32, i32),
}

/// So long without anything new, and so many rounds, is more than bad luck.
const SILENT: i64 = 12 * 3600;
const MISSES: u32 = 4;

impl Cal {
    /// It stopped updating.
    pub fn stale(&self, now: i64) -> bool {
        self.misses >= MISSES && now - self.good > SILENT
    }

    pub fn color(&self) -> Rgba {
        PALETTE[self.tint.min(PALETTE.len() - 1)].1
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Event {
    /// Into Calendars::cals.
    pub cal: usize,
    /// Seconds since the epoch; all-day ones run local midnight to midnight.
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    pub title: String,
    pub location: String,
    /// Where the call is, if it is one: an https address.
    pub link: Option<String>,
    /// Not answered yet, or answered with maybe.
    pub unsure: bool,
}

impl Event {
    /// Touches [from, to) (a moment-long event, its start).
    pub fn during(&self, from: i64, to: i64) -> bool {
        self.start < to && self.end.max(self.start + 1) > from
    }
}

/// What is asked of the events with every picture, worked out once for them.
#[derive(Default)]
struct Sorted {
    /// Which events: how many, the first's and the last's start. (Those who put
    /// some in by hand, for a picture, need not say so: it is done the slow way.)
    of: (usize, i64, i64),
    /// Where the long ones are.
    long: Vec<usize>,
    routine: HashSet<String>,
}

#[derive(Default)]
pub struct Calendars {
    /// Empty when there is no calendars file: then nothing shows.
    pub cals: Vec<Cal>,
    /// By start.
    pub events: Vec<Event>,
    sorted: Sorted,
    /// The last fetch that brought anything back.
    pub fetched: i64,
    tried: i64,
    due: i64,
    fetching: bool,
    demo: bool,
    /// The day (year, month 0-11, day) the blind's calendar opens on next (--shot).
    pub pick: Option<(i32, i32, i32)>,
}

impl Calendars {
    pub fn shown(&self) -> bool {
        !self.cals.is_empty()
    }

    pub fn color(&self, e: &Event) -> Rgba {
        self.cals.get(e.cal).map_or(OVERLAY1, Cal::color)
    }

    /// Whether the local day from midnight `from` lies in what is kept: a day
    /// outside may be full of things nobody has looked up. (As does every day
    /// until a calendar has come for the first time; one that never does is
    /// not waited for.)
    pub fn knows(&self, from: i64, now: i64) -> bool {
        let n = sky::day_of(from);
        let within = |d: (i32, i32)| d.0 <= n && n < d.1;
        let mut got = self.cals.iter().map(|c| c.days).filter(|d| d.0 < d.1).peekable();
        if self.cals.is_empty() {
            return within(span(now));
        }
        got.peek().is_some() && got.all(within)
    }

    /// What touches the local day [from, to): what is there all day first (what
    /// is only this day's, then what begins on it, then what goes on, the
    /// longest last), then by start.
    pub fn day(&self, from: i64, to: i64) -> Vec<&Event> {
        let ev = &self.events;
        let upto = ev.partition_point(|e| e.start < to);
        // (Asked for every day on show: not every event is looked at.)
        let near = if self.sorted.of == stamp(ev) { ev[..upto].partition_point(|e| e.start < from - LONG) } else { 0 };
        let long = self.sorted.long.iter().filter(|_| near > 0).filter_map(|&i| ev[..near].get(i));
        let mut v: Vec<&Event> = long.chain(&ev[near..upto]).filter(|e| e.during(from, to)).collect();
        v.sort_by_key(|e| {
            if !e.all_day && !(e.start <= from && e.end >= to) {
                return (3, 0, e.start);
            }
            let kind = if e.start < from { 2 } else { (e.end > to) as u8 };
            (kind, e.end - e.start, e.start)
        });
        v
    }

    /// Those that begin after `t`, by start.
    pub fn after(&self, t: i64) -> &[Event] {
        &self.events[self.events.partition_point(|e| e.start <= t)..]
    }

    /// What comes back week after week, by title.
    pub fn routine(&self) -> HashSet<String> {
        if self.sorted.of == stamp(&self.events) { self.sorted.routine.clone() } else { routine(&self.events) }
    }

    /// The colour of the next timed event if it starts within SOON.
    pub fn soon(&self, now: i64) -> Option<Rgba> {
        self.after(now).iter().take_while(|e| e.start <= now + SOON).find(|e| !e.all_day).map(|e| self.color(e))
    }

    /// After every change of the events: puts them in order.
    fn settle(&mut self) {
        self.events.sort_by_key(|e| (e.start, !e.all_day));
        let long = self.events.iter().enumerate().filter(|(_, e)| e.end - e.start > LONG).map(|(i, _)| i).collect();
        self.sorted = Sorted { of: stamp(&self.events), long, routine: routine(&self.events) };
    }
}

fn stamp(ev: &[Event]) -> (usize, i64, i64) {
    (ev.len(), ev.first().map_or(0, |e| e.start), ev.last().map_or(0, |e| e.start))
}

/// The days looked up at `now`: the first, and the one after the last.
fn span(now: i64) -> (i32, i32) {
    let today = sky::day_of(now);
    (today - BEHIND, today + AHEAD + 1)
}

/// The titles of what is on three days or more within five weeks, whenever
/// that is: over a whole year a dentist comes three times too.
fn routine(ev: &[Event]) -> HashSet<String> {
    let mut on: HashMap<&str, Vec<i32>> = HashMap::new();
    // (They come by start: most are on the day of the one before.)
    let mut day = (0, 0, 0);
    for e in ev.iter().filter(|e| !e.all_day) {
        if !(day.0..day.1).contains(&e.start) {
            let n = sky::day_of(e.start);
            day = (sky::midnight(n), sky::midnight(n + 1), n);
        }
        let days = on.entry(&e.title).or_default();
        if days.last() != Some(&day.2) {
            days.push(day.2);
        }
    }
    on.into_iter().filter(|(_, d)| d.windows(3).any(|w| w[2] - w[0] <= ROUTINE)).map(|(t, _)| t.to_string()).collect()
}

// ---- the calendars file ------------------------------------------------------------

/// One line of the file. Not Debug: the address is a secret.
pub struct Source {
    url: String,
    label: Option<String>,
    tint: Option<usize>,
}

impl Source {
    /// Whose calendar it is, where Google's address says so:
    /// …/calendar/ical/<address>/private-…/basic.ics
    fn owner(&self) -> Option<String> {
        let id = self.url.strip_prefix("https://calendar.google.com/calendar/ical/")?.split('/').next()?;
        Some(id.replace("%40", "@")).filter(|a| a.contains('@'))
    }
}

fn config_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("dotshell/calendars"))
}

fn tint_named(s: &str) -> Option<usize> {
    PALETTE.iter().position(|(n, _)| n.eq_ignore_ascii_case(s))
}

pub fn parse_config(text: &str) -> Vec<Source> {
    let mut out = vec![];
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut words: Vec<&str> = line.split_whitespace().collect();
        let first = words.remove(0);
        let url = if let Some(rest) = first.strip_prefix("webcal://").or_else(|| first.strip_prefix("webcals://")) {
            format!("https://{rest}")
        } else if first.starts_with("https://") || first.starts_with("http://") || first.starts_with("file://") {
            first.to_string()
        } else if first.starts_with('/') {
            format!("file://{first}")
        } else {
            continue;
        };
        let tint = words.last().and_then(|w| tint_named(w));
        if tint.is_some() {
            words.pop();
        }
        let label = Some(words.join(" ")).filter(|l| !l.is_empty());
        out.push(Source { url, label, tint });
    }
    out
}

/// The listed calendars, or None without the file.
fn read_config() -> Option<Vec<Source>> {
    let path = config_path()?;
    let text = std::fs::read_to_string(&path).ok()?;
    let sources = parse_config(&text);
    // Say so (once) if others can read web addresses (local files are no secret).
    static WARNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    use std::os::unix::fs::PermissionsExt;
    let secret = sources.iter().any(|s| !s.url.starts_with("file://"));
    if secret && std::fs::metadata(&path).map_or(false, |m| m.permissions().mode() & 0o077 != 0) && !WARNED.swap(true, std::sync::atomic::Ordering::Relaxed) {
        eprintln!("dotshell: {} can be read by others; chmod 600 it", path.display());
    }
    Some(sources)
}

/// Labels and colours as the file gives them (None: the calendar's own name).
fn looks(sources: &[Source]) -> Vec<(Option<String>, usize)> {
    sources.iter().enumerate().map(|(i, s)| (s.label.clone(), s.tint.unwrap_or(DEFAULTS[i % DEFAULTS.len()]))).collect()
}

// ---- fetching ----------------------------------------------------------------------

/// What one round of fetches brings back, a result per calendar (None: failed).
pub struct Fetched {
    looks: Vec<(Option<String>, usize)>,
    results: Vec<Option<ics::Parsed>>,
    /// The days they were looked through for.
    days: (i32, i32),
}

type Send = Box<dyn Fn(Fetched) + std::marker::Send + Sync>;
static SEND: OnceLock<Send> = OnceLock::new();

/// Shows the cached calendars at once; `send` takes each round of fetches.
pub fn start(st: &mut State, send: impl Fn(Fetched) + std::marker::Send + Sync + 'static) {
    let _ = SEND.set(Box::new(send));
    if let Some(sources) = read_config().filter(|s| !s.is_empty()) {
        load(&mut st.calendar, &looks(&sources));
    }
}

/// The clock's regular check: fetch when due (the first check, at start, is).
/// Also keeps the bar's soon dot.
pub fn tick(app: &mut App) {
    let now = when::now(&app.st);
    if now >= app.st.calendar.due {
        fetch_now(&mut app.st);
    }
    let soon = app.st.calendar.soon(now);
    if app.st.bar.soon != soon {
        app.st.bar.soon = soon;
        app.dirty_all();
    }
}

/// The clock's blind opened: fetch if what it shows is getting old.
pub fn opened(st: &mut State) {
    let now = when::now(st);
    let c = &st.calendar;
    if now - c.fetched >= STALE && now - c.tried >= 60 {
        fetch_now(st);
    }
}

fn fetch_now(st: &mut State) {
    let now = when::now(st);
    let c = &mut st.calendar;
    if c.demo || c.fetching {
        return;
    }
    let Some(send) = SEND.get() else { return };
    c.tried = now;
    c.due = now + EVERY;
    let Some(sources) = read_config().filter(|s| !s.is_empty()) else {
        // No file (any more): nothing shows. Looked for again when due.
        c.cals.clear();
        c.events.clear();
        c.settle();
        return;
    };
    c.fetching = true;
    let looks = looks(&sources);
    let days = span(now);
    std::thread::spawn(move || {
        let results = fetch(&sources, days);
        send(Fetched { looks, results, days });
    });
}

/// Every calendar, one after another, off the main thread. Errors are not
/// printed: ureq's would carry the address.
fn fetch(sources: &[Source], days: (i32, i32)) -> Vec<Option<ics::Parsed>> {
    let agent = crate::weather::agent_with(30);
    let local = when::zone();
    sources
        .iter()
        .map(|s| {
            // Local files: e.g. ICS exported elsewhere and synced in.
            let text = if let Some(path) = s.url.strip_prefix("file://") {
                std::fs::read_to_string(path).ok()?
            } else {
                let mut res = agent.get(&s.url).call().ok()?;
                res.body_mut().with_config().limit(64 << 20).read_to_string().ok()?
            };
            // A login page or an error, not a calendar.
            if !text.trim_start().starts_with("BEGIN:VCALENDAR") {
                return None;
            }
            Some(ics::parse_of(&text, &local, sky::midnight(days.0), sky::midnight(days.1), s.owner().as_deref()))
        })
        .collect()
}

/// A round of fetches came back.
pub fn apply(app: &mut App, f: Fetched) {
    let now = when::now(&app.st);
    let c = &mut app.st.calendar;
    c.fetching = false;
    let online = app.st.net.wired || app.st.net.signal.is_some();
    merge(c, f, online, now);
    save(c);
    crate::warn::calendars(&mut app.st);
    tick(app);
    app.dirty_all();
}

impl Event {
    fn of(cal: usize, o: ics::Occ) -> Event {
        Event { cal, start: o.start, end: o.end, all_day: o.all_day, title: o.title, location: o.location, link: o.link, unsure: o.unsure }
    }
}

/// Takes in a round: a calendar that failed keeps what it had.
fn merge(c: &mut Calendars, f: Fetched, online: bool, now: i64) {
    let old_cals = std::mem::take(&mut c.cals);
    let old = std::mem::take(&mut c.events);
    let mut any = false;
    // (One of them came: then there is a line.)
    let line = online || f.results.iter().any(|r| r.is_some());
    for (i, ((label, tint), res)) in f.looks.into_iter().zip(f.results).enumerate() {
        let fallback = || format!("Calendar {}", i + 1);
        match res {
            Some(p) => {
                any = true;
                c.cals.push(Cal { label: label.or(p.name).unwrap_or_else(fallback), tint, good: now, misses: 0, days: f.days });
                c.events.extend(p.events.into_iter().map(|o| Event::of(i, o)));
            }
            None => {
                let (good, misses, days) = old_cals.get(i).map_or((0, 0, (0, 0)), |c| (c.good, c.misses, c.days));
                c.cals.push(Cal { label: label.or_else(|| old_cals.get(i).map(|c| c.label.clone())).unwrap_or_else(fallback), tint, good, misses: misses + line as u32, days });
                c.events.extend(old.iter().filter(|e| e.cal == i).cloned());
            }
        }
    }
    c.settle();
    if any {
        c.fetched = now;
    } else {
        c.due = now + RETRY;
    }
}

// ---- the cache ---------------------------------------------------------------------

fn cache_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))?;
    let dir = base.join("dotshell");
    let _ = std::fs::create_dir_all(&dir);
    Some(dir.join("calendar.json"))
}

/// Labels, colours and occurrences; never the addresses. Private to the user.
fn save(c: &Calendars) {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let Some(path) = cache_path() else { return };
    let tmp = path.with_extension("json.tmp");
    let ok = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)
        .and_then(|mut f| f.write_all(written(c).to_string().as_bytes()));
    if ok.is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

/// What the cache file says. What is the same every time something comes back
/// (its title, its place) is there once; all-day events are written as days,
/// which they are in whatever zone the file is read.
fn written(c: &Calendars) -> serde_json::Value {
    use serde_json::json;
    let mut at: HashMap<(&str, &str, Option<&str>), usize> = HashMap::new();
    let mut names = vec![];
    let events: Vec<_> = c
        .events
        .iter()
        .map(|e| {
            let k = (e.title.as_str(), e.location.as_str(), e.link.as_deref());
            let name = *at.entry(k).or_insert_with(|| {
                names.push(json!([k.0, k.1, k.2]));
                names.len() - 1
            });
            let (a, b) = if e.all_day { (sky::day_of(e.start) as i64, sky::day_of(e.end) as i64) } else { (e.start, e.end) };
            json!([e.cal, a, b, e.all_day as u8, name, e.unsure as u8])
        })
        .collect();
    json!({
        "fetched": c.fetched,
        "cals": c.cals.iter().map(|k| json!([k.label, PALETTE[k.tint].0, k.good, k.days.0, k.days.1])).collect::<Vec<_>>(),
        "names": names,
        "events": events,
    })
}

/// The last fetch, under the file's current labels and colours.
fn load(c: &mut Calendars, looks: &[(Option<String>, usize)]) {
    if let Some(j) = cache_path().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()) {
        read(c, &j, looks);
    }
}

fn read(c: &mut Calendars, j: &serde_json::Value, looks: &[(Option<String>, usize)]) {
    let cached: Vec<&serde_json::Value> = j["cals"].as_array().map(|a| a.iter().collect()).unwrap_or_default();
    c.cals = looks
        .iter()
        .enumerate()
        .map(|(i, (label, tint))| {
            let k = cached.get(i);
            let name = k.and_then(|k| k[0].as_str()).map(String::from);
            let good = k.and_then(|k| k[2].as_i64()).or(j["fetched"].as_i64()).unwrap_or(0);
            let day = |n: usize| k.and_then(|k| k[n].as_i64()).map(|d| d as i32);
            let days = match (day(3), day(4)) {
                (Some(a), Some(b)) => (a, b),
                // (From before they were written down: a week back, by the hour,
                // and sixty days ahead.)
                _ if good > 0 => (sky::day_of(good) - 6, sky::day_of(good) + 60),
                _ => (0, 0),
            };
            Cal { label: label.clone().or(name).unwrap_or_else(|| format!("Calendar {}", i + 1)), tint: *tint, good, misses: 0, days }
        })
        .collect();
    let n = c.cals.len();
    let mut midnights: HashMap<i64, i64> = HashMap::new();
    let events = j["events"].as_array().map(Vec::as_slice).unwrap_or_default().iter().filter_map(|e| {
        let (a, b) = (e[1].as_i64()?, e[2].as_i64()?);
        let cal = e[0].as_u64()? as usize;
        // (Of old each had its own title and place, and all were moments.)
        if let Some(title) = e[4].as_str() {
            return Some(Event { cal, start: a, end: b, all_day: e[3].as_bool()?, title: title.into(), location: e[5].as_str().unwrap_or("").into(), ..Default::default() });
        }
        let name = &j["names"][e[4].as_u64()? as usize];
        let all_day = e[3].as_u64()? == 1;
        let mut at = |t: i64| if all_day { *midnights.entry(t).or_insert_with(|| sky::midnight(t as i32)) } else { t };
        Some(Event {
            cal,
            start: at(a),
            end: at(b),
            all_day,
            title: name[0].as_str()?.into(),
            location: name[1].as_str().unwrap_or("").into(),
            link: name[2].as_str().map(String::from),
            unsure: e[5].as_u64() == Some(1),
        })
    });
    c.events = events.filter(|e| e.cal < n).collect();
    c.fetched = j["fetched"].as_i64().unwrap_or(0);
    c.settle();
}

/// The machine is in another time zone: what is all day long is so there too,
/// and everything is looked up again (some times are nobody's zone's).
pub fn rezone(app: &mut App, was: &jiff::tz::TimeZone, is: &jiff::tz::TimeZone) {
    let c = &mut app.st.calendar;
    moved(&mut c.events, was, is);
    c.settle();
    c.due = 0;
}

fn moved(ev: &mut [Event], was: &jiff::tz::TimeZone, is: &jiff::tz::TimeZone) {
    let there = |t: i64| {
        let Ok(at) = jiff::Timestamp::from_second(t) else { return t };
        let d = was.to_datetime(at).date();
        ics::instant(is, ics::days_from_civil(d.year() as i64, d.month() as i64, d.day() as i64), 0)
    };
    for e in ev.iter_mut().filter(|e| e.all_day) {
        (e.start, e.end) = (there(e.start), there(e.end));
    }
}

// ---- demo --------------------------------------------------------------------------

/// Three calendars around the shot's Friday 4 December 2026, 4:21 pm, read
/// through the real parser (floating times: this machine's zone).
const DEMO: [(&str, &str, usize); 3] = [
    (
        "Work",
        "BEGIN:VEVENT\nUID:standup\nSUMMARY:Standup\nDTSTART:20261123T093000\nDURATION:PT15M\nRRULE:FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR\n\
         EXDATE:20261126T093000,20261127T093000\nEND:VEVENT\n\
         BEGIN:VEVENT\nUID:review\nSUMMARY:Design review\nLOCATION:Room 4B\nDTSTART:20261204T163000\nDTEND:20261204T173000\nEND:VEVENT\n\
         BEGIN:VEVENT\nUID:one\nSUMMARY:1:1 with Priya\nDTSTART:20261110T140000\nDTEND:20261110T143000\nRRULE:FREQ=WEEKLY;BYDAY=TU\nEND:VEVENT\n\
         BEGIN:VEVENT\nUID:one\nRECURRENCE-ID:20261208T140000\nSUMMARY:1:1 with Priya\nDTSTART:20261209T150000\nDTEND:20261209T153000\nEND:VEVENT\n\
         BEGIN:VEVENT\nUID:plan\nSUMMARY:Sprint planning\nLOCATION:Zoom\nDTSTART:20261130T100000\nDTEND:20261130T110000\nRRULE:FREQ=WEEKLY;INTERVAL=2;BYDAY=MO\nEND:VEVENT\n\
         BEGIN:VEVENT\nUID:qbr\nSUMMARY:Quarterly business review\nLOCATION:Main conference room, 3rd floor\nDTSTART:20261209T130000\nDTEND:20261209T150000\nEND:VEVENT\n",
        12,
    ),
    (
        "Home",
        "BEGIN:VEVENT\nUID:gym\nSUMMARY:Gym\nDTSTART:20261102T070000\nDTEND:20261102T080000\nRRULE:FREQ=WEEKLY;BYDAY=MO,WE,FR\nEND:VEVENT\n\
         BEGIN:VEVENT\nUID:dinner\nSUMMARY:Dinner with Sam\nLOCATION:Luigi's\\, 5th St\nDTSTART:20261204T193000\nDTEND:20261204T210000\nEND:VEVENT\n\
         BEGIN:VEVENT\nUID:hair\nSUMMARY:Haircut\nDTSTART:20261209T180000\nDTEND:20261209T183000\nEND:VEVENT\n\
         BEGIN:VEVENT\nUID:dentist\nSUMMARY:Dentist\nDTSTART:20261210T083000\nDTEND:20261210T093000\nEND:VEVENT\n\
         BEGIN:VEVENT\nUID:mom\nSUMMARY:Mom's birthday\nDTSTART;VALUE=DATE:20101212\nRRULE:FREQ=YEARLY\nEND:VEVENT\n\
         BEGIN:VEVENT\nUID:trip\nSUMMARY:Austin trip\nDTSTART;VALUE=DATE:20261218\nDTEND;VALUE=DATE:20261222\nEND:VEVENT\n",
        8,
    ),
    (
        "Holidays",
        "BEGIN:VEVENT\nUID:h1\nSUMMARY:Thanksgiving\nDTSTART;VALUE=DATE:20261126\nEND:VEVENT\n\
         BEGIN:VEVENT\nUID:h2\nSUMMARY:Christmas Eve\nDTSTART;VALUE=DATE:20261224\nEND:VEVENT\n\
         BEGIN:VEVENT\nUID:h3\nSUMMARY:Christmas Day\nDTSTART;VALUE=DATE:20261225\nEND:VEVENT\n\
         BEGIN:VEVENT\nUID:h4\nSUMMARY:New Year's Eve\nDTSTART;VALUE=DATE:20261231\nEND:VEVENT\n",
        6,
    ),
];

pub fn demo(st: &mut State) {
    let now = when::now(st);
    let (local, days) = (when::zone(), span(now));
    let c = &mut st.calendar;
    *c = Calendars { demo: true, fetched: now, ..Default::default() };
    for (i, (label, body, tint)) in DEMO.iter().enumerate() {
        let text = format!("BEGIN:VCALENDAR\n{body}END:VCALENDAR\n");
        let p = ics::parse(&text, &local, sky::midnight(days.0), sky::midnight(days.1));
        c.cals.push(Cal { label: label.to_string(), tint: *tint, good: 0, misses: 0, days });
        c.events.extend(p.events.into_iter().map(|o| Event::of(i, o)));
    }
    c.settle();
    st.bar.soon = st.calendar.soon(now);
}

/// One more, from its text (--play).
pub fn put(st: &mut State, label: &str, text: &str, tint: usize) {
    let now = when::now(st);
    let days = span(now);
    let p = ics::parse(text, &when::zone(), sky::midnight(days.0), sky::midnight(days.1));
    let c = &mut st.calendar;
    let i = c.cals.len();
    c.cals.push(Cal { label: label.into(), tint: tint % PALETTE.len(), good: now, misses: 0, days });
    c.events.extend(p.events.into_iter().map(|o| Event::of(i, o)));
    c.settle();
    st.bar.soon = st.calendar.soon(now);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_lines() {
        let s = parse_config(
            "# my calendars\n\n  https://calendar.google.com/calendar/ical/a/private-b/basic.ics   Work  blue \n\
             webcal://example.com/h.ics US holidays Peach\n\
             https://example.com/x.ics\n\
             https://example.com/y.ics  Side project\n\
             not-a-url Work red\n",
        );
        let got: Vec<(&str, Option<&str>, Option<usize>)> = s.iter().map(|s| (s.url.as_str(), s.label.as_deref(), s.tint)).collect();
        assert_eq!(
            got,
            vec![
                ("https://calendar.google.com/calendar/ical/a/private-b/basic.ics", Some("Work"), tint_named("blue")),
                ("https://example.com/h.ics", Some("US holidays"), tint_named("peach")),
                ("https://example.com/x.ics", None, None),
                ("https://example.com/y.ics", Some("Side project"), None),
            ]
        );
        let l = looks(&s);
        assert_eq!(l[2], (None, DEFAULTS[2]));
    }

    #[test]
    fn failed_calendar_keeps_its_events() {
        let ev = |cal, start| Event { cal, start, end: start + 60, all_day: false, title: "x".into(), location: String::new(), ..Default::default() };
        let cal = |label: &str, tint| Cal { label: label.into(), tint, good: 900, misses: 0, days: (-7, 60) };
        let mut c = Calendars { cals: vec![cal("A", 0), cal("B", 1)], events: vec![ev(0, 10), ev(1, 20)], ..Default::default() };
        let fresh = ics::Parsed { name: Some("Named".into()), events: vec![ics::Occ { start: 30, end: 90, all_day: false, title: "new".into(), location: String::new(), link: None, unsure: false }] };
        merge(&mut c, Fetched { looks: vec![(None, 0), (None, 1)], results: vec![Some(fresh), None], days: (-40, 401) }, false, 1000);
        assert_eq!(c.cals[0].label, "Named");
        assert_eq!(c.cals[1].label, "B");
        assert_eq!(c.events.iter().map(|e| (e.cal, e.start)).collect::<Vec<_>>(), vec![(1, 20), (0, 30)]);
        assert_eq!(c.fetched, 1000);
        // Everything failing keeps everything and retries soon.
        merge(&mut c, Fetched { looks: vec![(None, 0), (None, 1)], results: vec![None, None], days: (-39, 402) }, false, 2000);
        assert_eq!(c.events.len(), 2);
        assert_eq!((c.fetched, c.due), (1000, 2000 + RETRY));
        // The one that failed while the other came missed a round; one with
        // no line to ask on does not count.
        assert_eq!(c.cals.iter().map(|c| (c.good, c.misses)).collect::<Vec<_>>(), [(1000, 0), (900, 1)]);
        for n in 1..=4 {
            merge(&mut c, Fetched { looks: vec![(None, 0), (None, 1)], results: vec![None, None], days: (-39, 402) }, true, 3000 + n);
        }
        assert!(!c.cals[0].stale(3004), "it is not long yet");
        assert!(c.cals[0].stale(1000 + SILENT + 1));
    }

    /// Calendars with these in them, asked for at noon on a day of December 2026.
    fn full(day: i32, texts: &[&str]) -> (State, i64) {
        let mut st = State { fixed_now: Some(when::make(2026, 11, day, 12)), ..Default::default() };
        for t in texts {
            put(&mut st, "Mine", &format!("BEGIN:VCALENDAR\n{t}END:VCALENDAR\n"), 0);
        }
        let now = when::now(&st);
        (st, now)
    }

    fn ev(title: &str, rest: &str) -> String {
        format!("BEGIN:VEVENT\nUID:{title}\nSUMMARY:{title}\n{rest}\nEND:VEVENT\n")
    }

    const DAILY: &str = "DTSTART:20200101T013000\nDURATION:PT30M\nRRULE:FREQ=DAILY";

    #[test]
    fn whole_days_are_kept_and_known() {
        let (st, now) = full(29, &[&ev("Early", DAILY)]);
        let c = &st.calendar;
        let today = sky::day_of(now);
        let on = |n: i32| c.day(sky::midnight(n), sky::midnight(n + 1)).len();
        // (At noon: what began at half past one, forty days ago, is there.)
        for (n, there) in [(-41, 0), (-40, 1), (0, 1), (400, 1), (401, 0)] {
            assert_eq!((on(today + n), c.knows(sky::midnight(today + n), now)), (there, there == 1), "{n}");
        }
        assert_eq!(c.events.len(), 441);
        // A calendar that has not come yet says nothing about a day; beside one
        // that has, it is not waited for.
        let mut c = Calendars { cals: vec![Cal { label: "A".into(), tint: 0, good: 0, misses: 0, days: (0, 0) }], ..Default::default() };
        assert!(!c.knows(sky::midnight(today), now));
        c.cals.push(Cal { days: span(now), ..c.cals[0].clone() });
        assert!(c.knows(sky::midnight(today), now));
        // One that stopped days ago: as far as both go.
        c.cals.push(Cal { days: span(now - 5 * 86400), ..c.cals[0].clone() });
        assert!(!c.knows(sky::midnight(today + 398), now) && c.knows(sky::midnight(today + 395), now));
    }

    #[test]
    fn a_routine_is_three_times_in_five_weeks() {
        let (st, _) = full(4, &[&[
            ev("Gym", "DTSTART:20261201T070000\nRRULE:FREQ=WEEKLY"),
            ev("Sprint", "DTSTART:20270601T070000\nRRULE:FREQ=WEEKLY;INTERVAL=2;COUNT=3"),
            ev("Rent", "DTSTART:20261201T070000\nRRULE:FREQ=MONTHLY"),
            ev("Dentist", "DTSTART:20261201T070000\nRDATE:20270401T070000,20270801T070000"),
            ev("Twice", "DTSTART:20261201T070000\nRRULE:FREQ=WEEKLY;COUNT=2"),
            ev("Thrice a day", "DTSTART:20261201T070000\nRDATE:20261201T120000,20261201T180000"),
            ev("Term", "DTSTART;VALUE=DATE:20261201\nRRULE:FREQ=WEEKLY"),
        ]
        .concat()]);
        let mut r: Vec<String> = st.calendar.routine().into_iter().collect();
        r.sort();
        assert_eq!(r, ["Gym", "Sprint"]);
        assert_eq!(routine(&st.calendar.events), st.calendar.routine());
    }

    #[test]
    fn a_day_has_what_is_only_its_own_first() {
        let (mut st, _) = full(20, &[
            &(ev("Break", "DTSTART;VALUE=DATE:20261212\nDTEND;VALUE=DATE:20270104") + &ev("Visit", "DTSTART;VALUE=DATE:20261223\nDTEND;VALUE=DATE:20261228")),
            &(ev("Ski", "DTSTART;VALUE=DATE:20261225\nDTEND;VALUE=DATE:20261229") + &ev("Birthday", "DTSTART;VALUE=DATE:20261225") + &ev("Watch", "DTSTART:20261224T200000\nDTEND:20261226T080000") + &ev("Lunch", "DTSTART:20261225T120000\nDTEND:20261225T130000") + &ev("Night", "DTSTART:20261224T230000\nDTEND:20261225T010000") + &ev("Due", "DTSTART:20261225T235900\nDTEND:20261225T235900")),
        ]);
        let n = sky::civil(2026, 11, 25);
        let names = |st: &State| st.calendar.day(sky::midnight(n), sky::midnight(n + 1)).iter().map(|e| e.title.clone()).collect::<Vec<_>>();
        let want = ["Birthday", "Ski", "Watch", "Visit", "Break", "Night", "Lunch", "Due"];
        assert_eq!(names(&st), want);
        let d = sky::Day::get(&st, n, None);
        assert_eq!(d.all.iter().map(|p| p.title.as_str()).collect::<Vec<_>>(), ["Birthday", "Ski", "Visit", "Break", "Watch"]);
        // (The night before is the day before's.)
        assert!(d.known && d.timed.last().unwrap().moment() && d.timed[0].title == "Lunch");
        // Put in by hand (a picture's): found all the same.
        let sorted = std::mem::take(&mut st.calendar.sorted);
        assert_eq!(names(&st), want);
        st.calendar.sorted = sorted;
        st.calendar.events.retain(|e| e.title != "Lunch");
        assert_eq!(names(&st).len(), want.len() - 1);
    }

    #[test]
    fn the_cache_brings_everything_back() {
        let (st, _) = full(4, &[&(ev("Call", "DTSTART:20261204T150000Z\nDTEND:20261204T160000Z\nLOCATION:Room 4\nSTATUS:TENTATIVE\nURL:https://zoom.us/j/1\nRRULE:FREQ=DAILY;COUNT=9") + &ev("Trip", "DTSTART;VALUE=DATE:20261030\nDTEND;VALUE=DATE:20261102"))]);
        let c = &st.calendar;
        let j: serde_json::Value = serde_json::from_str(&written(c).to_string()).unwrap();
        assert_eq!(j["names"].as_array().unwrap().len(), 2, "said once");
        let mut back = Calendars::default();
        read(&mut back, &j, &[(None, 3)]);
        assert_eq!(back.events, c.events);
        assert!(back.events[1].unsure && back.events[1].link.is_some() && back.events[0].all_day);
        assert_eq!((back.cals[0].days, back.cals[0].tint, back.cals[0].label.as_str(), back.fetched), (c.cals[0].days, 3, "Mine", c.fetched));
        // One from before: moments, each with its own title; and what it knew of.
        let good = when::make(2026, 11, 4, 12);
        let old = serde_json::json!({"fetched": good, "cals": [["Work", "blue", good]], "events": [[0, good, good + 60, false, "Standup", "Room 1"], [7, 1, 2, false, "Nobody's", ""]]});
        let mut c = Calendars::default();
        read(&mut c, &old, &[(None, 0)]);
        assert_eq!(c.events, [Event { start: good, end: good + 60, title: "Standup".into(), location: "Room 1".into(), ..Default::default() }]);
        let d = sky::day_of(good);
        assert_eq!([-8, -6, 59, 60].map(|n| c.knows(sky::midnight(d + n), good)), [false, true, true, false]);
        read(&mut c, &serde_json::json!({}), &[(None, 0)]);
        assert!(c.events.is_empty() && !c.knows(sky::midnight(d), good));
    }

    #[test]
    fn a_day_off_is_that_day_in_another_zone() {
        let zone = |n: &str| jiff::tz::TimeZone::get(n).unwrap();
        let (chi, tok) = (zone("America/Chicago"), zone("Asia/Tokyo"));
        let day = |z, d| ics::instant(z, ics::days_from_civil(2026, 11, d), 0);
        // (Over the end of summer time in the one.)
        let mut v = vec![Event { start: day(&chi, 1), end: day(&chi, 3), all_day: true, ..Default::default() }, Event { start: 5, end: 9, ..Default::default() }];
        moved(&mut v, &chi, &tok);
        assert_eq!((v[0].start, v[0].end), (day(&tok, 1), day(&tok, 3)));
        assert_eq!((v[1].start, v[1].end), (5, 9), "a moment is one everywhere");
        moved(&mut v, &tok, &chi);
        assert_eq!((v[0].start, v[0].end), (day(&chi, 1), day(&chi, 3)));
    }

    #[test]
    fn googles_address_says_whose_it_is() {
        let of = |u: &str| parse_config(u)[0].owner();
        assert_eq!(of("https://calendar.google.com/calendar/ical/me%40example.com/private-0/basic.ics").as_deref(), Some("me@example.com"));
        assert_eq!(of("https://calendar.google.com/calendar/ical/abc/private-0/basic.ics"), None);
        assert_eq!(of("https://example.com/calendar/ical/me%40example.com/x.ics"), None);
    }

    /// What a very full year weighs: cargo test … -- --ignored full_year --nocapture
    #[test]
    #[ignore]
    fn a_full_year_is_no_burden() {
        let one = |k: usize| (0..6).map(|i| ev(&format!("Daily thing {k} {i}"), &DAILY.replace("T0130", &format!("T{:02}30", 6 + 2 * i)))).collect::<String>() + &(0..3000).map(|i| ev(&format!("Past {i}"), &format!("DTSTART:20{:02}{:02}{:02}T100000\nDURATION:PT1H", 12 + i % 14, 1 + i % 12, 1 + i % 28))).collect::<String>();
        let texts: Vec<String> = (0..6).map(one).collect();
        let t = std::time::Instant::now();
        let (st, now) = full(29, &texts.iter().map(String::as_str).collect::<Vec<_>>());
        eprintln!("{} events, {} KB of ics: read and sorted in {:?}", st.calendar.events.len(), texts.iter().map(String::len).sum::<usize>() / 1024, t.elapsed());
        let t = std::time::Instant::now();
        let j = written(&st.calendar).to_string();
        eprintln!("cache {} KB, written in {:?}", j.len() / 1024, t.elapsed());
        let t = std::time::Instant::now();
        read(&mut Calendars::default(), &serde_json::from_str(&j).unwrap(), &vec![(None, 0); 6]);
        eprintln!("read again in {:?}", t.elapsed());
        let heap: usize = st.calendar.events.iter().map(|e| std::mem::size_of::<Event>() + e.title.capacity() + e.location.capacity()).sum();
        eprintln!("in memory {} KB", heap / 1024);
        let today = sky::day_of(now);
        let t = std::time::Instant::now();
        for n in 0..400 {
            std::hint::black_box(st.calendar.day(sky::midnight(today + n), sky::midnight(today + n + 1)).len());
        }
        eprintln!("a day {:?}", t.elapsed() / 400);
        let t = std::time::Instant::now();
        for n in 0..40 {
            std::hint::black_box(sky::Day::get(&st, today + n, Some(&st.calendar.routine())));
        }
        eprintln!("forty days as shown {:?}", t.elapsed());
    }
}
