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
// data over 5 minutes old; failures retry after 2. The occurrences from a
// week back to 60 days ahead are kept in $XDG_CACHE_HOME/dotshell/calendar.json
// so they show offline and right after boot. Addresses are never logged or
// cached.
use crate::app::App;
use crate::ics;
use crate::state::State;
use crate::theme::*;
use crate::ui::draw::Rgba;
use crate::when;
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
/// The window kept: a week back, two months ahead.
const BEHIND: i64 = 7 * 86400;
const AHEAD: i64 = 60 * 86400;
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

#[derive(Default)]
pub struct Calendars {
    /// Empty when there is no calendars file: then nothing shows.
    pub cals: Vec<Cal>,
    /// By start.
    pub events: Vec<Event>,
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

    /// Whether all of the local day from midnight `from` lies in what is kept:
    /// a day outside may be full of things nobody has looked up.
    pub fn knows(&self, from: i64, now: i64) -> bool {
        from >= now - BEHIND && from + 86400 <= now + AHEAD
    }

    /// What touches the local day [from, to): all-day first, then by start.
    pub fn day(&self, from: i64, to: i64) -> Vec<&Event> {
        let mut v: Vec<&Event> = self.events.iter().filter(|e| e.during(from, to)).collect();
        v.sort_by_key(|e| (!e.all_day, e.start));
        v
    }

    /// The colour of the next timed event if it starts within SOON.
    pub fn soon(&self, now: i64) -> Option<Rgba> {
        self.events.iter().find(|e| !e.all_day && e.start > now && e.start <= now + SOON).map(|e| self.color(e))
    }
}

// ---- the calendars file ------------------------------------------------------------

/// One line of the file. Not Debug: the address is a secret.
pub struct Source {
    url: String,
    label: Option<String>,
    tint: Option<usize>,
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
        return;
    };
    c.fetching = true;
    let looks = looks(&sources);
    std::thread::spawn(move || {
        let results = fetch(&sources, now);
        send(Fetched { looks, results });
    });
}

/// Every calendar, one after another, off the main thread. Errors are not
/// printed: ureq's would carry the address.
fn fetch(sources: &[Source], now: i64) -> Vec<Option<ics::Parsed>> {
    let agent = crate::weather::agent_with(30);
    let local = jiff::tz::TimeZone::try_system().unwrap_or(jiff::tz::TimeZone::UTC);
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
            Some(ics::parse(&text, &local, now - BEHIND, now + AHEAD))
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
                c.cals.push(Cal { label: label.or(p.name).unwrap_or_else(fallback), tint, good: now, misses: 0 });
                c.events.extend(p.events.into_iter().map(|o| Event { cal: i, start: o.start, end: o.end, all_day: o.all_day, title: o.title, location: o.location, ..Default::default() }));
            }
            None => {
                let (good, misses) = old_cals.get(i).map_or((0, 0), |c| (c.good, c.misses));
                c.cals.push(Cal { label: label.or_else(|| old_cals.get(i).map(|c| c.label.clone())).unwrap_or_else(fallback), tint, good, misses: misses + line as u32 });
                c.events.extend(old.iter().filter(|e| e.cal == i).cloned());
            }
        }
    }
    c.events.sort_by_key(|e| (e.start, !e.all_day));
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
    let j = serde_json::json!({
        "fetched": c.fetched,
        "cals": c.cals.iter().map(|k| serde_json::json!([k.label, PALETTE[k.tint].0, k.good])).collect::<Vec<_>>(),
        "events": c.events.iter().map(|e| serde_json::json!([e.cal, e.start, e.end, e.all_day, e.title, e.location])).collect::<Vec<_>>(),
    });
    let tmp = path.with_extension("json.tmp");
    let ok = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)
        .and_then(|mut f| f.write_all(j.to_string().as_bytes()));
    if ok.is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

/// The last fetch, under the file's current labels and colours.
fn load(c: &mut Calendars, looks: &[(Option<String>, usize)]) {
    let Some(j) = cache_path().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()) else {
        return;
    };
    let cached: Vec<&serde_json::Value> = j["cals"].as_array().map(|a| a.iter().collect()).unwrap_or_default();
    c.cals = looks
        .iter()
        .enumerate()
        .map(|(i, (label, tint))| {
            let name = cached.get(i).and_then(|k| k[0].as_str()).map(String::from);
            let good = cached.get(i).and_then(|k| k[2].as_i64()).or(j["fetched"].as_i64()).unwrap_or(0);
            Cal { label: label.clone().or(name).unwrap_or_else(|| format!("Calendar {}", i + 1)), tint: *tint, good, misses: 0 }
        })
        .collect();
    let n = c.cals.len();
    c.events = j["events"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|e| {
                    Some(Event {
                        cal: e[0].as_u64()? as usize,
                        start: e[1].as_i64()?,
                        end: e[2].as_i64()?,
                        all_day: e[3].as_bool()?,
                        title: e[4].as_str()?.to_string(),
                        location: e[5].as_str().unwrap_or("").to_string(),
                        ..Default::default()
                    })
                })
                .filter(|e| e.cal < n)
                .collect()
        })
        .unwrap_or_default();
    c.fetched = j["fetched"].as_i64().unwrap_or(0);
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
    let local = jiff::tz::TimeZone::try_system().unwrap_or(jiff::tz::TimeZone::UTC);
    let c = &mut st.calendar;
    *c = Calendars { demo: true, fetched: now, ..Default::default() };
    for (i, (label, body, tint)) in DEMO.iter().enumerate() {
        let text = format!("BEGIN:VCALENDAR\n{body}END:VCALENDAR\n");
        let p = ics::parse(&text, &local, now - BEHIND, now + AHEAD);
        c.cals.push(Cal { label: label.to_string(), tint: *tint, good: 0, misses: 0 });
        c.events.extend(p.events.into_iter().map(|o| Event { cal: i, start: o.start, end: o.end, all_day: o.all_day, title: o.title, location: o.location, ..Default::default() }));
    }
    c.events.sort_by_key(|e| (e.start, !e.all_day));
    st.bar.soon = st.calendar.soon(now);
}

/// One more, from its text (--play).
pub fn put(st: &mut State, label: &str, text: &str, tint: usize) {
    let now = when::now(st);
    let local = jiff::tz::TimeZone::try_system().unwrap_or(jiff::tz::TimeZone::UTC);
    let p = ics::parse(text, &local, now - BEHIND, now + AHEAD);
    let c = &mut st.calendar;
    let i = c.cals.len();
    c.cals.push(Cal { label: label.into(), tint: tint % PALETTE.len(), good: now, misses: 0 });
    c.events.extend(p.events.into_iter().map(|o| Event { cal: i, start: o.start, end: o.end, all_day: o.all_day, title: o.title, location: o.location, ..Default::default() }));
    c.events.sort_by_key(|e| (e.start, !e.all_day));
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
        let mut c = Calendars { cals: vec![Cal { label: "A".into(), tint: 0, good: 900, misses: 0 }, Cal { label: "B".into(), tint: 1, good: 900, misses: 0 }], events: vec![ev(0, 10), ev(1, 20)], ..Default::default() };
        let fresh = ics::Parsed { name: Some("Named".into()), events: vec![ics::Occ { start: 30, end: 90, all_day: false, title: "new".into(), location: String::new() }] };
        merge(&mut c, Fetched { looks: vec![(None, 0), (None, 1)], results: vec![Some(fresh), None] }, false, 1000);
        assert_eq!(c.cals[0].label, "Named");
        assert_eq!(c.cals[1].label, "B");
        assert_eq!(c.events.iter().map(|e| (e.cal, e.start)).collect::<Vec<_>>(), vec![(1, 20), (0, 30)]);
        assert_eq!(c.fetched, 1000);
        // Everything failing keeps everything and retries soon.
        merge(&mut c, Fetched { looks: vec![(None, 0), (None, 1)], results: vec![None, None] }, false, 2000);
        assert_eq!(c.events.len(), 2);
        assert_eq!((c.fetched, c.due), (1000, 2000 + RETRY));
        // The one that failed while the other came missed a round; one with
        // no line to ask on does not count.
        assert_eq!(c.cals.iter().map(|c| (c.good, c.misses)).collect::<Vec<_>>(), [(1000, 0), (900, 1)]);
        for n in 1..=4 {
            merge(&mut c, Fetched { looks: vec![(None, 0), (None, 1)], results: vec![None, None] }, true, 3000 + n);
        }
        assert!(!c.cals[0].stale(3004), "it is not long yet");
        assert!(c.cals[0].stale(1000 + SILENT + 1));
    }
}
