// The first list: everything the others have, by whatever one types. What
// fits best comes first, whichever list it is from, and a web search is
// always the last of it, so that no question is left without an answer.
use super::view::{collapse, is_url, tilde, Act, LauncherView, Row, FOLDER, GLOBE, HOURGLASS, WINDOW};
use super::{apps, calc, Data, Mode};
use crate::art;
use crate::blind::sky;
use crate::calendar::{Calendars, Event};
use crate::contact::loupe;
use crate::imsg;
use crate::messages::codes;
use crate::state::State;
use crate::timer;
use std::collections::HashMap;

/// How well something fits, best first. (What is after LOOSE is only shown
/// where there is room below the rest.)
const SURE: u8 = 0;
const BEGINS: u8 = 1;
const WORD: u8 = 2;
const KIN: u8 = 3;
const PART: u8 = 4;
const SAID: u8 = 5;
const LOOSE: u8 = 6;

/// Of each kind at the most.
const APPS: usize = 6;
const PEOPLE: usize = 3;
const WINDOWS: usize = 3;
const TABS: usize = 4;
const NOTES: usize = 4;
const DIRS: usize = 2;
const EMOJI: usize = 2;
const CLIPS: usize = 3;
const PLANS: usize = 4;

const ASK_TABS: &str = "Show Ardia’s tabs here";

/// (Also a file.)
pub(super) const NOTE: &[&str] = art::PAGE;
const SUM: &[&str] = &[".......", ".......", "#######", ".......", "#######", ".......", "......."];

/// A line of a page.
const LINE: &[&str] = &["#######", ".......", "#####..", ".......", "#######", ".......", "###...."];
const CAL: &[&str] = &["#######", "#######", "#.....#", "#.#.#.#", "#.....#", "#.#.#.#", "#######"];
const FRAME: &[&str] = &["##...##", "#.....#", ".......", "...#...", ".......", "#.....#", "##...##"];
const REC: &[&str] = &[".#####.", "#.....#", "#.###.#", "#.###.#", "#.###.#", "#.....#", ".#####."];
const PICK: &[&str] = &[".....##", "....###", "..####.", "...##..", "..#.#..", ".#.....", "#......"];
const KEYS: &[&str] = &["#######", "#.#.#.#", "#.....#", "#.#.#.#", "#.....#", "#.###.#", "#######"];
/// The tab of it: a lens.
pub const LENS: &[&str] = &[".###...", "#...#..", "#...#..", "#...#..", ".###...", "....##.", ".....##"];

/// Something the shell does, by its name and what else one may call it.
pub struct Deed {
    pub name: &'static str,
    words: &'static str,
    icon: &'static [&'static str],
    pub what: What,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum What {
    /// `dotshell msg` this.
    Msg(&'static str),
    /// The same, once the launcher is gone from the screen.
    After(&'static str),
    List(Mode),
    /// This into the line, to be gone on with.
    Type(&'static str),
    /// One of the power menu's.
    Power(usize),
}

const fn deed(name: &'static str, words: &'static str, icon: &'static [&'static str], what: What) -> Deed {
    Deed { name, words, icon, what }
}

pub const DEEDS: &[Deed] = &[
    deed("Wi-Fi", "wifi internet network", art::WIFI, What::Msg("panel open wifi")),
    deed("Bluetooth", "bt headphones", art::BT, What::Msg("panel open bt")),
    deed("Sound", "volume audio speaker microphone output", art::SPEAKER, What::Msg("panel open sound")),
    deed("Brightness", "light screen", art::SUN, What::Msg("panel open light")),
    deed("Night light", "warm blue evening screen", art::MOON, What::Msg("night")),
    deed("Battery", "power charge energy", art::BATTERY, What::Msg("panel open battery")),
    deed("System", "cpu memory ram temperature", art::GEAR, What::Msg("panel open sys")),
    deed("Phone", "iphone", art::PHONE, What::Msg("panel open phone")),
    deed("Notifications", "alerts", art::BELL, What::Msg("panel open notif")),
    deed("iPhone notifications", "mute silence phone on off", art::PHONE, What::Msg("phone mute")),
    deed("Recent results", "what happened last said missed message copied failed", art::BELL, What::Msg("recent")),
    deed("Calendar", "date month week events", CAL, What::Msg("panel open clock")),
    deed("Screenshot", "capture ocr text qr", FRAME, What::After("shot")),
    deed("Record screen", "video film capture", REC, What::After("take")),
    deed("Color picker", "colour hex eyedropper", PICK, What::After("pick")),
    deed("Keybinds", "shortcuts keys help", KEYS, What::Msg("cheats open")),
    deed("Clipboard", "copied paste history", art::CLIP, What::List(Mode::Clip)),
    deed("Emoji", "smileys", art::EMOJI, What::List(Mode::Emoji)),
    deed("Search in files", "find grep text contents documents", FOLDER, What::List(Mode::Files)),
    deed("New note", "quick daily obsidian write jot", NOTE, What::Type("note ")),
    deed("Calculator", "math sums", art::CALC, What::List(Mode::Calc)),
    deed("Lock", "", art::LOCK, What::Power(0)),
    deed("Suspend", "sleep", art::MOON, What::Power(1)),
    deed("Tuck: screens off", "display monitor dark black turtle", art::TURTLE, What::Power(2)),
    deed("Log out", "logout exit", art::LOGOUT, What::Power(3)),
    deed("Restart", "reboot", art::REBOOT, What::Power(4)),
    deed("Shut down", "shutdown poweroff", art::POWER, What::Power(5)),
    deed("Hibernate", "", art::SNOW, What::Power(6)),
];

/// A note of an Obsidian vault.
#[derive(Clone)]
pub struct Note {
    pub path: String,
    pub name: String,
    /// Where in the vault it is.
    pub folder: String,
    pub text: String,
    /// The same in small letters, each where it is in `text`.
    pub low: String,
    pub changed: std::time::SystemTime,
    pub size: u64,
}

/// (Not a word of what it says, wherever that would be printed.)
impl std::fmt::Debug for Note {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Note")
    }
}

/// What takes longer to find than a frame should: found once for what is typed.
#[derive(Default)]
pub struct Found {
    of: (String, u64),
    sum: Option<calc::Answer>,
    emoji: Vec<(&'static str, String)>,
    /// Which notes, how well they fit, the letters lit, and where in them it is said.
    notes: Vec<(u8, usize, Vec<usize>, Option<usize>)>,
    /// Plans to come, and as of which calendars and minute.
    plans: Vec<Coming>,
    plans_of: (i64, usize, i64),
}

/// A plan by the name that is typed.
struct Coming {
    tier: u8,
    lit: Vec<usize>,
    title: String,
    day: i32,
    when: String,
}

/// "SAT JAN 9 · 10:05 AM", "TODAY · TILL 5 PM", "FRI DEC 18 · 4 DAYS".
fn when(e: &Event, now: &sky::Now) -> (i32, String) {
    // (What has begun is looked for where it is now.)
    let n = sky::day_of(e.start).max(now.day);
    let (y, m, d) = sky::ymd(n);
    let day = match n - now.day {
        0 | 1 => sky::rel(n, now.day),
        far => format!("{} {} {d}{}", sky::DOWS[sky::wday(n)], &sky::MONTHS[m as usize][..3], if far > 330 { format!(" {y}") } else { String::new() }),
    };
    let days = sky::day_of(e.end) - n;
    let at = match e.all_day {
        true if days > 1 => format!("{days} DAYS"),
        true => "ALL DAY".into(),
        false if e.start <= now.t && e.end > e.start => format!("TILL {}", sky::oclock(sky::minute(e.end))),
        false => sky::oclock(sky::minute(e.start)),
    };
    (n, format!("{day} · {at}"))
}

/// The plans to come (or under way) that are called so, the next one first:
/// what comes back every week once, anything else twice (there and back).
fn plans(c: &Calendars, now: &sky::Now, q: &str) -> Vec<Coming> {
    let routine = c.routine();
    let mut fits: HashMap<&str, (Option<(u8, Vec<usize>)>, usize)> = HashMap::new();
    let mut out: Vec<Coming> = vec![];
    for e in c.events.iter().filter(|e| e.start > now.t || e.end > now.t) {
        let (fits, left) = fits.entry(&e.title).or_insert_with(|| (fit(&e.title, q).filter(|m| m.0 < 3), if routine.contains(&e.title) { 1 } else { 2 }));
        let Some((kind, lit)) = fits.as_ref().filter(|_| *left > 0) else { continue };
        *left -= 1;
        let (day, when) = when(e, now);
        // (Of two flights the next, not the one whose name begins so.)
        out.push(Coming { tier: tier(*kind).max(WORD), lit: lit.clone(), title: e.title.clone(), day, when });
    }
    out.sort_by_key(|p| p.tier);
    out.truncate(PLANS);
    out
}

fn small(s: &str) -> Vec<char> {
    s.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect()
}

/// How `name` fits what is typed: 0 it begins so, 1 a later word does, or
/// each word typed begins one; 2 it has it somewhere; 3 only its letters, in
/// order. (Those only for a few letters: a sentence has any.)
pub fn fit(name: &str, q: &str) -> Option<(u8, Vec<usize>)> {
    let (n, qc) = (small(name), small(q));
    let whole = apps::matches(&n, &qc).filter(|m| m.0 < 3);
    if whole.is_some() {
        return whole;
    }
    let words: Vec<Vec<char>> = q.split_whitespace().map(small).collect();
    if words.len() > 1 {
        let each: Option<Vec<(u8, Vec<usize>)>> = words.iter().map(|w| apps::matches(&n, w).filter(|m| m.0 < 3)).collect();
        if let Some(each) = each {
            let kind = each.iter().map(|m| m.0).max().unwrap_or(2).max(1);
            let mut lit: Vec<usize> = each.into_iter().flat_map(|m| m.1).collect();
            lit.sort();
            lit.dedup();
            return Some((kind, lit));
        }
    }
    let begins = |i: usize| i == 0 || !n[i - 1].is_alphanumeric();
    (2..=5).contains(&qc.len()).then(|| apps::matches(&n, &qc)).flatten().filter(|m| m.1.first().is_some_and(|&i| begins(i)))
}

/// How a tab fits whose page only says it.
const IN_PAGE: u8 = 8;

fn tier(kind: u8) -> u8 {
    match kind {
        IN_PAGE => SAID,
        0 => BEGINS,
        1 => WORD,
        2 => PART,
        _ => LOOSE,
    }
}

/// A sum, rather than a name with a number in it: "12*7", "5 km in miles",
/// "20% of 80"; not "7zip" or "2048".
fn sum(q: &str) -> Option<calc::Answer> {
    let q = q.trim().trim_end_matches('=');
    let number = q.chars().any(|c| c.is_ascii_digit());
    let does = q.chars().skip(1).any(|c| "+-*/^%×÷".contains(c)) || q.contains(' ') || q.contains('(');
    // (An address, a date or a number of someone's is none either.)
    let phone = q.chars().all(|c| c.is_ascii_digit() || "+-() ".contains(c)) && q.chars().filter(char::is_ascii_digit).count() >= 9 && !q.contains(" + ") && !q.contains(" - ");
    if !number || !does || phone || q.contains("//") {
        return None;
    }
    calc::eval(q).filter(|a| a.text != q && !a.text.is_empty())
}

/// The line of a note where it is said, as much of it as a row holds.
fn said(text: &str, at: usize) -> String {
    let from = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let to = text[at..].find('\n').map_or(text.len(), |i| at + i);
    let line = &text[from..to];
    // (Far into a long line: from a little before it.)
    let mut a = (at - from).saturating_sub(40);
    while !line.is_char_boundary(a) {
        a -= 1;
    }
    let a = if a == 0 { 0 } else { line[a..].find(' ').map_or(a, |s| a + s + 1) };
    let s: String = line[a..].trim_start_matches(['#', '-', '*', '>', ' ', '\t']).chars().take(160).collect();
    if a > 0 { format!("…{s}") } else { s }
}

/// "n buy oats", "note Heat transfer": what is to be written.
fn to_write(q: &str) -> Option<&str> {
    let (word, rest) = q.split_once(' ')?;
    (["n", "note"].contains(&word.to_lowercase().as_str())).then(|| rest.trim()).filter(|r| !r.is_empty())
}

impl Found {
    /// What is found for this now. (`rev`: what there is to find has changed.)
    pub fn look(&mut self, st: &State, input: &str) {
        let (d, c, now) = (&st.launcher, &st.calendar, sky::Now::of(st));
        let of = (input.to_string(), d.rev);
        let plans_of = (c.fetched, c.events.len(), now.t.div_euclid(60));
        let q = input.trim();
        if self.of != of || self.plans_of != plans_of {
            let named = q.chars().count() >= 2 && !q.starts_with(':') && to_write(q).is_none();
            (self.plans, self.plans_of) = (if named { plans(c, &now, q) } else { vec![] }, plans_of);
        }
        if self.of == of {
            return;
        }
        *self = Found { of, plans: std::mem::take(&mut self.plans), plans_of, ..Default::default() };
        if q.is_empty() {
            return;
        }
        if let Some(name) = q.strip_prefix(':') {
            self.emoji = if name.is_empty() { vec![] } else { codes::find(name.trim_end_matches(':'), 10) };
            return;
        }
        self.sum = sum(q);
        if q.chars().count() >= 3 {
            // (By their names: what they merely have to do with is found with ":".)
            let whole = q.to_lowercase().replace(' ', "_");
            self.emoji = codes::find(&whole, 20).into_iter().filter(|e| e.1.starts_with(&whole) || e.1.contains(&format!("_{whole}"))).take(EMOJI).collect();
        }
        // (To write one, one says so: those there are by that name first.)
        let q = to_write(q).unwrap_or(q);
        let low = q.to_ascii_lowercase();
        let deep = q.chars().count() >= 3;
        for (i, n) in d.notes.iter().enumerate() {
            if let Some((kind, lit)) = fit(&n.name, q).filter(|m| m.0 < 3) {
                self.notes.push((tier(kind), i, lit, None));
            } else if let Some(at) = deep.then(|| n.low.find(&low)).flatten() {
                self.notes.push((SAID, i, vec![], Some(at)));
            }
        }
        // (They come newest first.)
        self.notes.sort_by_key(|n| n.0);
        self.notes.truncate(NOTES);
    }
}

impl LauncherView {
    /// The rows for what is typed, from all of them. Nothing typed: the apps,
    /// the ones used most first.
    pub(super) fn everything(&self, st: &State, now: i64) -> Vec<Row> {
        let d = &st.launcher;
        let q = self.input.trim();
        let mut out: Vec<(u8, Row)> = vec![];
        let icon = |mut r: Row, i: &'static [&'static str]| {
            r.icon = i;
            r
        };
        let f = &self.found;
        let emoji = |e: &'static str, name: &str| {
            let mut r = Row::new(name.replace('_', " "), String::new(), Act::Emoji(e));
            r.glyph = e;
            r
        };
        if q.starts_with(':') {
            return f.emoji.iter().map(|(e, name)| emoji(e, name)).collect();
        }
        if q.is_empty() {
            return self.apps(d, "", 60);
        }

        if let Some(a) = &f.sum {
            let r = Row::new(if a.approx { format!("≈ {}", calc::shown(&a.text)) } else { format!("= {}", a.text) }, "copy".into(), Act::Copy(a.text.clone()));
            out.push((SURE, icon(r, SUM)));
        }
        out.extend(self.timers(q, st.timer.current.as_ref(), now).into_iter().map(|r| (SURE, r)));
        if is_url(q) {
            out.push((SURE, icon(Row::new(format!("Open {q}"), String::new(), Act::Web(q.into())), GLOBE)));
        }

        if let Some(text) = to_write(q).filter(|_| !d.notes.is_empty()) {
            // Those that are there, a new one, and a line for today's.
            let there = |s: &str| d.notes.iter().any(|n| n.name.to_lowercase() == s.to_lowercase());
            let mut rows: Vec<Row> = self.notes(d).filter(|n| n.0 < SAID).map(|n| n.1).collect();
            if !there(text) {
                rows.push(icon(Row::new("New note".into(), text.into(), Act::Write(text.into())), NOTE));
            }
            rows.push(icon(Row::new("Add to today’s note".into(), text.into(), Act::Jot(text.into())), NOTE));
            return rows;
        }

        // (An app, a person and a window of the same name, in this order.)
        let mut list: Vec<(u8, u64, Row)> = d
            .apps
            .iter()
            .enumerate()
            .filter_map(|(i, e)| {
                let (kind, lit) = fit(&e.name, q)?;
                let mut r = Row::new(e.name.clone(), String::new(), Act::App(i));
                (r.lit, r.app) = (lit, Some(i));
                Some((tier(kind), apps::count(&d.history, &e.id, d.demo), r))
            })
            .collect();
        list.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)).then_with(|| a.2.title.to_lowercase().cmp(&b.2.title.to_lowercase())));
        out.extend(list.into_iter().take(APPS).map(|(t, _, r)| (t, r)));

        for p in imsg::find(&st.imsg, q, PEOPLE) {
            let t = if p.lit.first() == Some(&0) { BEGINS } else { WORD };
            out.push((t, self.person(st, p)));
        }

        for i in DEEDS {
            // (By its own name, or the beginning of another; and never one
            // that ends something for a letter or two.)
            let own = fit(i.name, q).filter(|m| m.0 < 2);
            let kin = q.chars().count() >= 3 && i.words.split(' ').any(|w| w.starts_with(&q.to_lowercase()));
            let ends = matches!(i.what, What::Power(n) if n > 2);
            let (t, lit) = match own {
                Some((k, lit)) => (tier(k).max(WORD), lit),
                None if kin => (KIN, vec![]),
                None => continue,
            };
            if ends && q.chars().count() < 4 {
                continue;
            }
            let mut r = icon(Row::new(i.name.into(), String::new(), Act::Do(i.what)), i.icon);
            r.lit = lit;
            out.push((t, r));
        }

        out.extend(f.plans.iter().map(|p| {
            let mut r = icon(Row::new(p.title.clone(), p.when.clone(), Act::Day(p.day)), CAL);
            r.lit = p.lit.clone();
            (p.tier, r)
        }));

        let mut open: Vec<&super::Window> = d.windows.iter().filter(|w| w.focus != 0).collect();
        open.sort_by_key(|w| w.focus);
        let fits = open.into_iter().filter_map(|w| {
            let (kind, lit) = fit(&w.title, q).or_else(|| fit(w.class.rsplit('.').next()?, q).map(|m| (m.0, vec![]))).filter(|m| m.0 < 3)?;
            let mut r = self.window(d, w);
            if !r.value.starts_with("scratchpad") {
                r.value = format!("workspace {}", r.value);
            }
            r.lit = lit;
            Some((tier(kind).max(WORD), r))
        });
        out.extend(fits.take(WINDOWS));
        out.extend(self.tabs(d, q).take(TABS).map(|(k, r)| (tier(k).max(WORD), r)));

        out.extend(self.notes(d));

        // (By the folder's own name; those above it do not count.)
        let dirs = d.dirs.iter().filter_map(|p| {
            let (kind, _) = fit(p.rsplit('/').next()?, q).filter(|m| m.0 < 2)?;
            Some((tier(kind).max(KIN), icon(Row::new(tilde(p), String::new(), Act::Dir(p.clone())), FOLDER)))
        });
        out.extend(dirs.take(DIRS));

        let whole = q.to_lowercase().replace(' ', "_");
        for (e, name) in &f.emoji {
            let t = if *name == whole { WORD } else if name.starts_with(&whole) { PART } else { SAID };
            out.push((t.max(KIN), emoji(e, name)));
        }

        if q.chars().count() >= 3 {
            let low = q.to_lowercase();
            let clips = d.clips.iter().filter(|c| c.image.is_none() && c.text.to_lowercase().contains(&low)).map(|c| {
                let mut r = icon(Row::new(collapse(c.text.trim()), String::new(), Act::Clip(c.id.clone())), art::CLIP);
                r.clip_id = c.id.clone();
                r.colour = loupe::parse(&c.text);
                (SAID, r)
            });
            out.extend(clips.take(CLIPS));
        }

        out.sort_by_key(|r| r.0);
        // Anything can be asked of the web: last, but before what fits only
        // by its letters here and there.
        let at = out.iter().position(|r| r.0 >= LOOSE).filter(|_| q.contains(' ')).unwrap_or(out.len());
        out.insert(at, (SAID, icon(Row::new(format!("Search the web for “{q}”"), String::new(), Act::Web(format!("?{q}"))), GLOBE)));
        out.into_iter().map(|r| r.1).collect()
    }

    /// The notes found, by name before by what they say.
    fn notes<'a>(&'a self, d: &'a Data) -> impl Iterator<Item = (u8, Row)> + 'a {
        self.found.notes.iter().filter_map(|(t, i, lit, at)| {
            let n = d.notes.get(*i)?;
            let mut r = Row::new(n.name.clone(), at.map_or_else(|| n.folder.clone(), |a| said(&n.text, a)), Act::Note(n.path.clone()));
            (r.icon, r.lit, r.note_at) = (NOTE, lit.clone(), Some((*i, at.unwrap_or(0))));
            Some(((*t).max(WORD), r))
        })
    }

    /// The browser's tabs that fit, by title or by whose page it is, and how
    /// well. (Not the one that is a window's title: that is the window.)
    pub(super) fn tabs<'a>(&self, d: &'a Data, q: &str) -> impl Iterator<Item = (u8, Row)> + 'a {
        let browser = super::view::app_of(&d.apps, "ardia");
        let mut list: Vec<(u8, Row)> = d
            .tabs
            .iter()
            .filter(|t| !d.windows.iter().any(|w| w.class == "ardia" && (w.title.starts_with(&t.title) || w.title.starts_with(&t.page))))
            .filter_map(|t| {
                let (kind, lit) = if q.is_empty() { (0, vec![]) } else { fit(&t.title, q).or_else(|| fit(t.host(), q).map(|m| (m.0, vec![]))).filter(|m| m.0 < 3)? };
                let mut r = Row::new(t.title.clone(), t.host().into(), Act::Tab(t.clone()));
                (r.lit, r.app, r.value) = (lit, browser, "tab".into());
                if browser.is_none() {
                    r.icon = GLOBE;
                }
                Some((kind, r))
            })
            .collect();
        // Then those whose page says it, wherever they are. (One that is on
        // show too: its window's title does not say so.)
        let low = q.to_lowercase();
        for t in d.tabs.iter().filter(|_| q.chars().count() >= 3) {
            if list.iter().any(|(_, r)| matches!(&r.act, Act::Tab(o) if o.id == t.id)) {
                continue;
            }
            let Some((p, at)) = d.pages.as_ref().and_then(|p| p.get(&t.id)).and_then(|p| Some((p, p.low.find(&low)?))) else { continue };
            if fit(&t.title, q).is_some_and(|m| m.0 < 3) {
                continue;
            }
            let mut r = Row::new(t.title.clone(), said(&p.text, at), Act::Tab(t.clone()));
            (r.app, r.value) = (browser, "tab".into());
            if browser.is_none() {
                r.icon = GLOBE;
            }
            list.push((IN_PAGE, r));
        }
        list.sort_by_key(|t| t.0);
        // (Ardia is there, but was never asked for them.)
        if let Some((kind, lit)) = (d.tabs_shut && d.windows.iter().any(|w| w.class == "ardia")).then(|| if q.is_empty() { Some((9, vec![])) } else { fit(ASK_TABS, q).filter(|m| m.0 < 3 && q.len() > 2) }).flatten() {
            let mut r = Row::new(ASK_TABS.into(), "Ardia will ask you first".into(), Act::Allow);
            (r.lit, r.app) = (lit, browser);
            list.push((kind, r));
        }
        list.into_iter()
    }

    /// A file, or a line of one.
    pub(super) fn file(&self, h: &super::seek::Hit) -> Row {
        let (folder, name) = h.path.rsplit_once('/').unwrap_or(("", &h.path));
        let line = h.line.as_ref().map(|l| l.0);
        let mut r = Row::new(name.into(), h.line.as_ref().map_or_else(|| tilde(folder), |l| l.1.clone()), Act::File(h.path.clone(), line));
        (r.icon, r.lit, r.inside) = (if line.is_some() { LINE } else { NOTE }, h.lit.clone(), Some((h.path.clone(), line.unwrap_or(0))));
        r
    }

    /// "t 25m tea" or "pomo" is a timer; "timer" the way to stop the one running.
    pub(super) fn timers(&self, q: &str, timer: Option<&timer::Timer>, now: i64) -> Vec<Row> {
        let icon = |mut r: Row, i: &'static [&'static str]| {
            r.icon = i;
            r
        };
        let mut out = vec![];
        match timer::parse_command(q) {
            Some(timer::Cmd::Start(secs, label)) => {
                let title = if label.is_empty() { format!("Timer for {}", timer::spoken(secs)) } else { format!("Timer for {}: {label}", timer::spoken(secs)) };
                out.push(icon(Row::new(title, if timer.is_some() { "replaces the one running".into() } else { String::new() }, Act::Timer(timer::Cmd::Start(secs, label))), HOURGLASS));
            }
            Some(timer::Cmd::Pomodoro) => out.push(icon(Row::new("Pomodoro".into(), "25 min on, 5 off, until stopped".into(), Act::Timer(timer::Cmd::Pomodoro)), HOURGLASS)),
            _ => {}
        }
        let q = q.trim().to_lowercase();
        let of = |w: &str| ["t", "timer", "pomo"].contains(&q.as_str()) || q.strip_prefix("timer ").or(q.strip_prefix("t ")) == Some(w);
        let hold = |t: &timer::Timer| if t.paused.is_some() { ("Resume", "resume") } else { ("Pause", "pause") };
        if let Some(t) = timer.filter(|t| of(hold(t).1)) {
            out.push(icon(Row::new(format!("{} {}", hold(t).0, t.name().to_lowercase()), format!("{} left", timer::spoken(t.left(now))), Act::Timer(timer::Cmd::Toggle)), HOURGLASS));
        }
        if let Some(t) = timer.filter(|_| of("stop")) {
            out.push(icon(Row::new(format!("Stop {}", t.name().to_lowercase()), format!("{} left", timer::spoken(t.left(now))), Act::Timer(timer::Cmd::Stop)), super::view::STOP));
        }
        out
    }

    pub(super) fn apps(&self, d: &Data, q: &str, most: usize) -> Vec<Row> {
        let row = |(i, lit): (usize, Vec<usize>)| {
            // The name alone: the search matches only names, so a .desktop
            // note ("A terminal emulator") never explains a hit.
            let mut r = Row::new(d.apps[i].name.clone(), String::new(), Act::App(i));
            (r.lit, r.app) = (lit, Some(i));
            r
        };
        apps::search(&d.apps, &d.history, d.demo, q, most).into_iter().map(row).collect()
    }

    pub(super) fn person(&self, st: &State, f: imsg::Found) -> Row {
        let mut r = Row::new(f.name.clone(), f.number.unwrap_or_else(|| "message".into()), Act::Chat(f.chat));
        r.lit = f.lit;
        r.face = imsg::sender(&st.imsg, &f.name);
        r
    }

    pub(super) fn window(&self, d: &Data, w: &super::Window) -> Row {
        let short = w.class.rsplit('.').next().unwrap_or(&w.class).to_string();
        let space = if let Some(s) = w.workspace.strip_prefix("special:") { format!("scratchpad {s}") } else { w.workspace.trim_start_matches("name:").to_string() };
        let mut r = Row::new(if w.title.is_empty() { short.clone() } else { w.title.clone() }, short, Act::Focus(w.address.clone()));
        r.value = space;
        r.app = super::view::app_of(&d.apps, &w.class);
        if r.app.is_none() {
            r.icon = WINDOW;
        }
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(name: &str, text: &str) -> Note {
        Note { path: format!("/v/{name}.md"), name: name.into(), folder: "Notes".into(), text: text.into(), low: text.to_ascii_lowercase(), changed: std::time::UNIX_EPOCH, size: 0 }
    }

    fn typed(st: &State, q: &str) -> Vec<Row> {
        let mut v = LauncherView::new();
        v.input = q.into();
        v.found.look(st, q);
        v.everything(st, 0)
    }

    fn there() -> State {
        let mut st = State { launcher: Data::demo(), imsg: imsg::tests::told(), ..Default::default() };
        st.launcher.mode = Mode::All;
        let mut app = |name: &str| {
            let mut e = st.launcher.apps[0].clone();
            (e.name, e.id) = (name.into(), name.to_lowercase());
            st.launcher.apps.push(e);
        };
        for n in ["Wireshark", "Visual Studio Code", "Samba Settings", "7-Zip"] {
            app(n);
        }
        st.launcher.notes = std::sync::Arc::new(vec![note("Heat transfer", "# Conduction\n- the Nusselt number, and why it matters"), note("Groceries", "- [ ] oats\n- [ ] rice")]);
        st.launcher.dirs = vec!["/tmp/heat-lab".into(), "/tmp/other".into()];
        st
    }

    #[test]
    fn anything_is_found_from_one_place() {
        let st = there();
        let first = |q: &str| typed(&st, q).swap_remove(0);
        assert_eq!(first("12*7").title, "= 84");
        assert_eq!(first("20% of 80").title, "= 16");
        assert!(matches!(first("skull").act, Act::Emoji("💀")));
        assert!(matches!(first(":skul").act, Act::Emoji("💀")));
        assert_eq!(first("stu code").title, "Visual Studio Code");
        assert_eq!(first("wifi").title, "Wi-Fi");
        assert_eq!(first("volu").title, "Sound");
        assert_eq!(first("reboot").title, "Restart");
        for q in ["tuck", "screens off", "turtle"] {
            assert!(matches!(first(q).act, Act::Do(What::Power(2))), "{q}");
        }
        assert_eq!(first("robin").title, "Robin Vale");
        assert!(!typed(&st, "heat").iter().any(|r| matches!(r.act, Act::Emoji(_))));
        assert!(matches!(first("example.com").act, Act::Web(u) if u == "example.com"));
        assert_eq!(first("t 25m tea").title, "Timer for 25 min: tea");
        // Notes by name, and by what they say; and a folder of the name.
        let heat = typed(&st, "heat");
        assert!(matches!(&heat[0].act, Act::Note(p) if p == "/v/Heat transfer.md") && heat.iter().any(|r| r.title.ends_with("heat-lab")));
        let said = first("nusselt");
        assert_eq!((said.title.as_str(), said.note.as_str()), ("Heat transfer", "the Nusselt number, and why it matters"));
        // Nothing here: the web, and always the web last.
        let web = typed(&st, "how tall is the tower in pisa");
        assert!(web.len() == 1 && matches!(&web[0].act, Act::Web(q) if q == "?how tall is the tower in pisa"));
        for q in ["a", "sam", "wifi", "12*7", "zzz", "lo"] {
            assert!(matches!(typed(&st, q).pop().unwrap().act, Act::Web(_)), "{q}");
        }
        // Nothing typed: the apps.
        assert!(typed(&st, "").iter().all(|r| r.app.is_some()));
    }

    #[test]
    fn a_plan_is_found_by_its_name() {
        let mut st = there();
        st.fixed_now = Some(crate::when::make(2026, 11, 29, 9));
        let ev = |t: &str, rest: &str| format!("BEGIN:VEVENT\nUID:{t}{rest}\nSUMMARY:{t}\n{rest}\nEND:VEVENT\n");
        let text = [
            ev("Oslo flight", "DTSTART:20270109T100500\nDURATION:PT9H"),
            ev("Flight home", "DTSTART:20270116T180000\nDURATION:PT9H"),
            ev("Flight long ago", "DTSTART:20261220T180000\nDURATION:PT9H"),
            ev("Dentist", "DTSTART:20261201T083000\nRDATE:20261230T083000,20270601T083000,20271229T083000"),
            ev("Gym", "DTSTART:20261201T070000\nRRULE:FREQ=DAILY"),
            ev("Ski trip", "DTSTART;VALUE=DATE:20261228\nDTEND;VALUE=DATE:20270101"),
            ev("Heat pump due", "DTSTART:20261229T235900"),
            ev("Lecture", "DTSTART:20261229T080000\nDTEND:20261229T110000"),
            ev("Wireshark class", "DTSTART:20270105T080000\nDTEND:20270105T110000"),
        ];
        crate::calendar::put(&mut st, "Mine", &format!("BEGIN:VCALENDAR\n{}END:VCALENDAR\n", text.concat()), 0);
        let of = |q: &str| typed(&st, q).into_iter().filter_map(|r| if let Act::Day(n) = r.act { Some((r.title, r.note, sky::ymd(n))) } else { None }).collect::<Vec<_>>();
        let says = |q: &str| of(q).into_iter().map(|p| p.0 + ": " + &p.1).collect::<Vec<_>>();
        if !crate::theme::CLOCK24 {
            assert_eq!(of("flight")[0], ("Oslo flight".into(), "SAT JAN 9 · 10:05 AM".into(), (2027, 0, 9)));
            assert_eq!(says("flight"), ["Oslo flight: SAT JAN 9 · 10:05 AM", "Flight home: SAT JAN 16 · 6 PM"]);
            assert_eq!(says("dentist"), ["Dentist: TOMORROW · 8:30 AM", "Dentist: TUE JUN 1 · 8:30 AM"]);
            assert_eq!(says("gym"), ["Gym: TOMORROW · 7 AM"], "every day, said once");
            assert_eq!(says("heat pump"), ["Heat pump due: TODAY · 11:59 PM"]);
            assert_eq!(says("lecture"), ["Lecture: TODAY · TILL 11 AM"]);
        }
        assert_eq!(says("ski"), ["Ski trip: TODAY · 3 DAYS"]);
        assert_eq!((says("g").len(), says("zzz").len(), says("n gym").len()), (0, 0, 0));
        // An app that fits as well is before it.
        let shark = typed(&st, "wireshark");
        assert!(shark[0].app.is_some() && matches!(shark[1].act, Act::Day(_)));
        // The minute it is over it is not to come.
        let (mut v, end) = (LauncherView::new(), crate::when::make(2026, 11, 29, 11));
        for (t, n) in [(end - 60, 1), (end, 0)] {
            st.fixed_now = Some(t);
            v.found.look(&st, "lecture");
            assert_eq!(v.found.plans.len(), n);
        }
    }

    #[test]
    fn a_tab_of_the_browser_is_found() {
        let mut st = there();
        let tab = |id: &str, title: &str, url: &str| super::super::seek::Tab { id: id.into(), title: title.into(), page: title.into(), url: url.into(), asleep: false };
        st.launcher.tabs = vec![tab("tab-1", "Heat pumps, compared", "https://www.example.com/a"), tab("tab-2", "Inbox", "https://mail.example.org/"), tab("tab-3", "On show", "https://example.com/")];
        st.launcher.windows = vec![super::super::Window { address: "0x1".into(), class: "ardia".into(), title: "On show - Ardia".into(), workspace: "B".into(), focus: 1 }];
        let of = |st: &State, q: &str| typed(st, q).into_iter().filter_map(|r| if let Act::Tab(t) = r.act { Some(t.id) } else { None }).collect::<Vec<_>>();
        assert_eq!(of(&st, "heat"), ["tab-1"]);
        assert_eq!(of(&st, "mail"), ["tab-2"], "by whose page it is");
        assert_eq!(of(&st, "on show"), [""; 0], "the window is it");
        assert!(matches!(typed(&st, "on show")[0].act, Act::Focus(_)));
        // By what its page says, once that is known, and with that line.
        assert_eq!(of(&st, "compressor"), [""; 0]);
        let page = |s: &str| super::super::seek::Page::new(s.into());
        st.launcher.pages = Some([("tab-1", page("Intro\nThe Compressor is what hums")), ("tab-3", page("a heat İ compressor"))].map(|(k, p)| (k.to_string(), p)).into());
        assert_eq!(of(&st, "compressor"), ["tab-1", "tab-3"], "the one on show too");
        assert_eq!(typed(&st, "compressor").iter().find(|r| matches!(&r.act, Act::Tab(t) if t.id == "tab-1")).unwrap().note, "The Compressor is what hums");
        assert_eq!(of(&st, "heat"), ["tab-1", "tab-3"], "by its name first");
        let asks = |st: &State, q: &str| typed(st, q).iter().any(|r| matches!(r.act, Act::Allow));
        assert!(!asks(&st, "tabs"), "they are there");
        (st.launcher.tabs, st.launcher.tabs_shut) = (vec![], true);
        assert!(asks(&st, "tabs") && !asks(&st, "s"));
        st.launcher.windows.clear();
        assert!(!asks(&st, "tabs"), "no browser to ask");
    }

    #[test]
    fn a_note_is_opened_or_begun_or_added_to() {
        let st = there();
        let acts = |q: &str| typed(&st, q).into_iter().map(|r| r.act).collect::<Vec<_>>();
        assert!(matches!(&acts("note bolts for the shelf")[..], [Act::Write(a), Act::Jot(b)] if a == "bolts for the shelf" && a == b));
        assert!(matches!(&acts("n groc")[..], [Act::Note(_), Act::Write(_), Act::Jot(_)]));
        // One there is under that very name is not begun again.
        assert!(matches!(&acts("n groceries")[..], [Act::Note(_), Act::Jot(_)]));
        assert!(!acts("notes on it").iter().any(|a| matches!(a, Act::Write(_))));
    }

    #[test]
    fn a_name_is_no_sum_and_nothing_ends_by_accident() {
        let st = there();
        for q in ["7zip", "2048", "7-zip", "555-555-0101", "2026-12-24 notes"] {
            assert!(!typed(&st, q)[0].title.starts_with(['=', '≈']), "{q}");
        }
        assert_eq!(typed(&st, "7-z")[0].title, "7-Zip");
        for q in ["re", "res", "shu", "log"] {
            assert!(!typed(&st, q).iter().any(|r| matches!(r.act, Act::Do(What::Power(n)) if n > 2)), "{q}");
        }
    }

    #[test]
    fn it_looks_like_one_list() {
        use crate::gfx::Canvas;
        use crate::view::{Cx, View};
        let mut st = there();
        st.launcher.windows = vec![super::super::Window { address: "0x1".into(), class: "org.wireshark.Wireshark".into(), title: "wlan0 capture, heat pump".into(), workspace: "3".into(), focus: 2 }];
        st.launcher.clips.push(super::super::service::Clip { id: "9".into(), text: "the heat exchanger, 40 mm".into(), image: None });
        let mut text = crate::ui::text::Text::default();
        st.fixed_now = Some(crate::when::make(2026, 11, 4, 16));
        crate::calendar::demo(&mut st);
        for (i, q) in ["trip", "stand", "", "heat", "sa", "5 km in miles", "skull", "nusselt", "lock", "how tall is it"].iter().enumerate() {
            let mut v = LauncherView::new();
            let mut out = vec![];
            st.launcher.mode = Mode::All;
            let mut cx = Cx { st: &mut st, text: &mut text, out: &mut out, now: std::time::Instant::now(), screen_w: 1920.0, screen_h: 1080.0 };
            let (w, h) = v.size(&mut cx);
            v.draw(&mut cx, &mut Canvas::Cpu(tiny_skia::Pixmap::new(1, 1).unwrap()));
            v.paste(&mut cx, q);
            cx.now += std::time::Duration::from_secs(1);
            let mut pm = Canvas::Cpu(tiny_skia::Pixmap::new(w, h).unwrap());
            v.draw(&mut cx, &mut pm);
            if let Some(d) = std::env::var_os("DOTSHELL_LOOK") {
                pm.pixmap().unwrap().save_png(std::path::PathBuf::from(d).join(format!("all{i}.png"))).unwrap();
            }
        }
    }

    /// How long a key takes with a big vault: cargo test … -- --ignored vault --nocapture
    #[test]
    #[ignore]
    fn a_big_vault_is_no_burden() {
        let mut st = there();
        let page = "Some words of a lecture, with a formula or two and what was said about them. ".repeat(170);
        st.launcher.notes = std::sync::Arc::new((0..608).map(|i| note(&format!("Lecture {i} on something"), &page)).collect());
        let mut most = std::time::Duration::ZERO;
        for q in ["h", "he", "hea", "heat", "heat t", "zzqx", "a formula or", "12*7+"] {
            let mut f = Found::default();
            let t = std::time::Instant::now();
            f.look(&st, q);
            eprintln!("{q:14} {:?}", t.elapsed());
            most = most.max(t.elapsed());
        }
        assert!(most.as_millis() < 30);
    }
}
