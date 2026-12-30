// The launcher's window: a scrim over the whole monitor and the sheet on it.
// Left, a picture in dots with the commit streak over it, covered by a
// closer look at the chosen entry when there is one; right, what is typed,
// which list, and the list (or the emoji grid).
use super::apps::{self, EMBLEM_N, PALETTE};
use super::calc::{self, Answer};
use super::all::{Found, What, LENS};
use super::{emoji, Ask, Data, Mode, MODES};
use crate::contact::loupe;
use crate::imsg;
use crate::timer;
use crate::ui::chip;
use crate::art;
use crate::theme::*;
use crate::ui::dots::{self, Cell};
use crate::ui::draw::{self, Rgba};
use crate::ui::pen::{Did, Pen, Way};
use crate::ui::text::{Span, Style};
use crate::ui::{fill, rrect, rrect_border, rrect_path};
use crate::view::{keys, out_cubic, Cx, Key, Out, Pointer, Spec, View, BTN_LEFT};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::sync::OnceLock;
use std::time::Instant;
use crate::gfx::{Canvas, Pic};
use tiny_skia::{FillRule, Pixmap, PixmapPaint, Transform};

const SHEET_H: f32 = 576.0;
const RADIUS: f32 = 16.0;
const SIDE_W: f32 = 320.0;
const SHOWN_ROWS: usize = 10;
const CALC_ROWS: usize = 8;
const GRID_COLS: usize = 13;
const GRID_ROWS: usize = 8;
const ROW_H: f32 = 45.0;
const TILE_H: f32 = 54.0;
const KEY_N: u32 = 49;
const KEY_P: u32 = 25;
const PROMPT: &[&str] = &["#....", ".#...", "..#..", "...#.", "..#..", ".#...", "#...."];
// The prefixed lists' row icons.
const RUN: &[&str] = &["#......", ".#.....", "..#....", ".#.....", "#......", ".......", "...####"];
const TERM: &[&str] = &["#######", "#.....#", "#.#...#", "#..#..#", "#.#.###", "#.....#", "#######"];
pub(super) const GLOBE: &[&str] = &["..###..", ".#.#.#.", "#..#..#", "#######", "#..#..#", ".#.#.#.", "..###.."];
pub(super) const WINDOW: &[&str] = &["#######", "#######", "#.....#", "#.....#", "#.....#", "#.....#", "#######"];
pub(super) const FOLDER: &[&str] = &["###....", "#..####", "#######", "#.....#", "#.....#", "#.....#", "#######"];
pub(super) const HOURGLASS: &[&str] = &["#######", ".#...#.", "..#.#..", "...#...", "..#.#..", ".#####.", "#######"];
pub(super) const STOP: &[&str] = &[".......", ".#####.", ".#####.", ".#####.", ".#####.", ".#####.", "......."];
/// So many people at the most are offered among the apps.
const PEOPLE: usize = 3;

/// What ? searches with, when it is not given an address.
const SEARCH: &str = "https://www.google.com/search?q=";

#[derive(Clone)]
pub(super) enum Act {
    App(usize),
    Copy(String),
    Emoji(&'static str),
    Power(usize),
    Clip(String),
    /// A window, by address.
    Focus(String),
    Shell(String),
    Term(String),
    Web(String),
    Dir(String),
    Timer(timer::Cmd),
    /// Messages, at this conversation.
    Chat(String),
    /// A note, by its file.
    Note(String),
    /// This on today's note; a new one by this name.
    Jot(String),
    Write(String),
    /// A tab of the browser's.
    Tab(super::seek::Tab),
    /// The calendar, on this day (as blind::sky counts them).
    Day(i32),
    /// Has the browser asked for them.
    Allow,
    /// A file, at this line.
    File(String, Option<usize>),
    /// What the shell itself does.
    Do(What),
}

/// Every list is rows of these.
#[derive(Clone)]
pub(super) struct Row {
    pub(super) title: String,
    pub(super) note: String,
    /// In a fixed column at the right (a window's workspace).
    pub(super) value: String,
    pub(super) lit: Vec<usize>,
    pub(super) app: Option<usize>,
    pub(super) glyph: &'static str,
    pub(super) icon: &'static [&'static str],
    /// A picture clip.
    pub(super) image: Option<String>,
    /// A clip that is a colour.
    pub(super) colour: Option<loupe::Colour>,
    /// A text clip.
    pub(super) clip_id: String,
    /// Someone.
    pub(super) face: Option<crate::imsg::Sender>,
    /// A note, and where in it what is typed is said.
    pub(super) note_at: Option<(usize, usize)>,
    /// A file to look into, and the line.
    pub(super) inside: Option<(String, usize)>,
    pub(super) act: Act,
}

impl Row {
    pub(super) fn new(title: String, note: String, act: Act) -> Row {
        Row { title, note, value: String::new(), lit: vec![], app: None, glyph: "", icon: &[], image: None, colour: None, clip_id: String::new(), face: None, note_at: None, inside: None, act }
    }
}

/// The right-hand column a row's value sits in.
const VALUE_W: f32 = 120.0;

/// Typed, and nothing matches: a lens struck through.
const NO_MATCH: &[&str] = &[".####..", "#..##..", "#.#.#..", "##..#..", "#####..", ".....#.", "......#"];

/// Which of the next is known by what it does, too.
const TUCK: usize = 2;
const POWER_ROWS: [(&str, &str, &[&str]); 7] = [
    ("Lock", "Super Ctrl Q", art::LOCK),
    ("Suspend", "", art::MOON),
    ("Tuck", "Screens off", art::TURTLE),
    ("Log out", "Super Ctrl Shift E", art::LOGOUT),
    ("Restart", "", art::REBOOT),
    ("Shut down", "", art::POWER),
    ("Hibernate", "", art::SNOW),
];

#[derive(Clone, Copy, PartialEq, Debug)]
enum HitId {
    Row(usize),
    Tile(usize),
    Tab(Mode),
    Field,
    Sheet,
}

pub struct LauncherView {
    /// The first frame on screen; the intro runs from there.
    since: Option<Instant>,
    /// The sheet as drawn, reused while the intro only scales and fades it.
    intro: Option<Canvas>,
    /// The button went down here. (It may have on something that made way for
    /// this: letting go of it then starts no program.)
    pressed: bool,
    pub(super) input: String,
    /// What the input is written with.
    pen: Pen,
    /// Where it is, and whether the button is down on it.
    field: (f32, f32, f32, f32),
    drag: bool,
    /// What was looked for in everything there is.
    pub(super) found: Found,
    /// The list a prefix was typed into.
    home: Mode,
    sel: i64,
    first: i64,
    seen: Option<Mode>,
    /// The chosen app's own colour.
    tint: Rgba,
    answer: Option<Answer>,
    /// One of the sums under it is chosen.
    chose: bool,
    /// Enter came before what was found: the first of that is meant, and
    /// whether with Alt.
    eager: Option<bool>,
    /// Where the sheet is on the surface, and its width.
    origin: (f32, f32),
    /// Top margin: the sheet sits 40% of the way down the screen.
    top: f32,
    sheet_w: f32,
    /// Sheet coordinates.
    pointer: Option<(f32, f32)>,
    hits: Vec<(f32, f32, f32, f32, HitId)>,
    /// Ctrl held with Enter: the other way to open it.
    alt: bool,
}

fn room(mode: Mode) -> usize {
    match mode {
        Mode::Emoji => GRID_COLS * GRID_ROWS,
        Mode::Calc => CALC_ROWS,
        _ => SHOWN_ROWS,
    }
}

fn accent_of(mode: Mode, tint: Rgba) -> Rgba {
    match mode {
        Mode::All | Mode::Apps => tint,
        Mode::Calc => GREEN,
        Mode::Clip => PEACH,
        Mode::Emoji => YELLOW,
        Mode::Power => RED,
        Mode::Windows => SKY,
        Mode::Run => PINK,
        Mode::Term => TEAL,
        Mode::Web => BLUE,
        Mode::Dirs => LAVENDER,
        Mode::Files => ROSEWATER,
    }
}

/// The colour of the list something is from, where all are one.
fn colour_of(act: &Act) -> Rgba {
    accent_of(
        match act {
            Act::Copy(_) => Mode::Calc,
            Act::Clip(_) => Mode::Clip,
            Act::Emoji(_) => Mode::Emoji,
            Act::Power(_) | Act::Do(What::Power(_)) => Mode::Power,
            Act::Focus(_) => Mode::Windows,
            Act::Web(_) => Mode::Web,
            Act::Dir(_) => Mode::Dirs,
            Act::Note(_) | Act::Jot(_) | Act::Write(_) | Act::Chat(_) => Mode::Term,
            Act::Tab(_) | Act::Allow => Mode::Windows,
            Act::File(..) => Mode::Files,
            _ => Mode::All,
        },
        MAUVE,
    )
}

/// The desktop entry a window's class belongs to, for its emblem.
pub fn app_of(list: &[apps::Entry], class: &str) -> Option<usize> {
    let c = class.to_lowercase();
    if c.is_empty() {
        return None;
    }
    let dotted = format!(".{c}");
    list.iter().position(|e| {
        let id = e.id.to_lowercase();
        id == c || id.ends_with(&dotted) || e.icon.to_lowercase() == c || e.name.to_lowercase() == c
    })
}

/// $HOME as ~.
pub(super) fn tilde(path: &str) -> String {
    match std::env::var("HOME").ok().filter(|h| !h.is_empty() && path.starts_with(h.as_str())) {
        Some(h) => format!("~{}", &path[h.len()..]),
        None => path.to_string(),
    }
}

/// Text that is an address rather than a search: a scheme, or a dotted name with no spaces.
pub(super) fn is_url(q: &str) -> bool {
    let q = q.trim();
    q.contains("://") || (!q.contains(' ') && q.contains('.') && !q.starts_with('.') && !q.ends_with('.') && q.split('/').next().map_or(false, |host| host.split('.').all(|p| !p.is_empty())))
}

fn percent(q: &str) -> String {
    q.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else if b == b' ' { "+".into() } else { format!("%{b:02X}") }).collect()
}

/// The browser's window comes forward, if it is open: Hyprland doesn't
/// follow a tab opened from outside.
pub fn to_browser() -> bool {
    to_window(&["ardia"])
}

/// False if there is none.
pub fn to_window(classes: &[&str]) -> bool {
    let there = last_window(classes, "");
    if let Some(address) = &there {
        crate::sources::dispatch(&format!("hl.dsp.focus({{ window = \"address:{address}\" }})"));
    }
    there.is_some()
}

/// The browser's window with this on show, false if there is none.
pub fn to_page(title: &str) -> bool {
    let there = last_window(&["ardia"], title);
    if let Some(address) = &there {
        crate::sources::dispatch(&format!("hl.dsp.focus({{ window = \"address:{address}\" }})"));
    }
    there.is_some()
}

/// The window used last of these classes, its title beginning so. (A browser's main ones; web apps
/// have classes of their own.)
fn last_window(classes: &[&str], title: &str) -> Option<String> {
    let list: serde_json::Value = serde_json::from_str(&crate::sources::hypr("j/clients")?).ok()?;
    let c = list.as_array()?.iter().filter(|c| c["class"].as_str().is_some_and(|n| classes.contains(&n)) && c["title"].as_str().is_some_and(|t| t.starts_with(title))).min_by_key(|c| c["focusHistoryID"].as_i64().unwrap_or(i64::MAX))?;
    c["address"].as_str().map(String::from)
}

/// What opens a note in Obsidian: its window comes first, if there is one.
pub fn open_note(path: &str) -> Vec<String> {
    let url = format!("obsidian://open?path={}", percent(path).replace('+', "%20"));
    let window = last_window(&["obsidian", "md.obsidian.Obsidian"], "").map(|a| format!("hl.dsp.focus({{ window = \"address:{a}\" }})"));
    window.into_iter().chain([apps::exec(&format!("xdg-open {}", apps::sh_quote(&url)))]).collect()
}

/// The same from the shell, which says that Obsidian is on its way. (It says
/// so itself where it is open already.)
pub fn to_note(path: &str) -> Vec<Out> {
    let how = open_note(path);
    let slow = (how.len() == 1).then(|| Out::Opening("Obsidian".into()));
    slow.into_iter().chain(how.into_iter().map(Out::Hypr)).collect()
}

/// A command for Ghostty, run in the login shell so aliases work, which
/// stays open afterwards. In its own tmux session, as every Ghostty window
/// is: closing the window detaches, and `tmux attach` brings it back.
fn in_ghostty(cmd: &str) -> String {
    let shell = std::env::var("SHELL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "sh".into());
    let inner = format!("{cmd}; exec {}", apps::sh_quote(&shell));
    format!("ghostty -e tmux new-session {} -ic {}", apps::sh_quote(&shell), apps::sh_quote(&inner))
}

/// The input's placeholder, per list.
fn hint(mode: Mode) -> &'static str {
    match mode {
        // The prefixes, named as their chips are.
        Mode::All => ": emoji   @ windows   > run   $ term   ? web   ~ dirs   / files",
        Mode::Apps => "@ windows   > run   $ term   ? web   ~ dirs   t 25m timer",
        // The chip names the list; only the hidden key needs saying.
        Mode::Run => "ctrl ⏎ in Ghostty",
        Mode::Dirs => "ctrl ⏎ Ghostty here",
        Mode::Files => "ctrl ⏎ its folder",
        Mode::Clip => "del forgets one",
        _ => "",
    }
}

impl LauncherView {
    pub fn new() -> LauncherView {
        LauncherView {
            since: None,
            intro: None,
            pressed: false,
            input: String::new(),
            pen: Pen::default(),
            field: (0.0, 0.0, 0.0, 0.0),
            drag: false,
            found: Found::default(),
            home: Mode::All,
            sel: 0,
            first: 0,
            seen: None,
            tint: MAUVE,
            answer: None,
            chose: false,
            eager: None,
            origin: (0.0, 0.0),
            top: 0.0,
            sheet_w: 1080.0,
            pointer: None,
            hits: vec![],
            alt: false,
        }
    }

    fn list(&self, st: &crate::state::State) -> Vec<Row> {
        if st.launcher.mode == Mode::All {
            return self.everything(st, crate::when::now(st));
        }
        let mut out = self.rows(&st.launcher, st.timer.current.as_ref(), crate::when::now(st));
        if st.launcher.mode == Mode::Apps {
            // People, after the apps with a word that starts so, but before
            // those that only have the letters somewhere.
            let who = imsg::find(&st.imsg, &self.input, PEOPLE);
            let starts = |r: &Row| {
                let name: Vec<char> = r.title.chars().collect();
                r.app.is_none() || r.lit.first().is_some_and(|&i| i == 0 || !name[i - 1].is_alphanumeric()) && r.lit.windows(2).all(|w| w[1] == w[0] + 1)
            };
            let at = out.iter().position(|r| !starts(r)).unwrap_or(out.len());
            let people = who.into_iter().map(|f| self.person(st, f));
            out.splice(at..at, people);
        }
        out
    }

    fn rows(&self, d: &Data, timer: Option<&timer::Timer>, now: i64) -> Vec<Row> {
        let q = self.input.as_str();
        let needle = q.trim().to_lowercase();
        let qc: Vec<char> = needle.chars().collect();
        let icon = |mut r: Row, i: &'static [&'static str]| {
            r.icon = i;
            r
        };
        match d.mode {
            // (Those are everything there is: `everything`.)
            Mode::All => vec![],
            // "t 25m tea" or "pomo" offers a timer above the apps.
            Mode::Apps => self.timers(q, timer, now).into_iter().chain(self.apps(d, q, 60)).collect(),
            // The window before this one first, this one last.
            Mode::Windows => {
                let mut list: Vec<&super::Window> = d.windows.iter().collect();
                list.sort_by_key(|w| if w.focus == 0 { i64::MAX } else { w.focus });
                let mut hits: Vec<(u8, usize, Row)> = vec![];
                for (n, w) in list.into_iter().enumerate() {
                    let title: Vec<char> = w.title.to_lowercase().chars().collect();
                    let m = if qc.is_empty() { Some((0, vec![])) } else { apps::matches(&title, &qc).or_else(|| apps::matches(&w.class.to_lowercase().chars().collect::<Vec<_>>(), &qc).map(|(k, _)| (k + 4, vec![]))) };
                    let Some((kind, lit)) = m else { continue };
                    let mut r = self.window(d, w);
                    r.lit = lit;
                    hits.push((kind, n, r));
                }
                hits.sort_by_key(|h| (h.0, h.1));
                // (And what is in the browser's, but not on show there.)
                hits.into_iter().map(|h| h.2).chain(self.tabs(d, q.trim()).map(|t| t.1)).collect()
            }
            Mode::Files => d.files.iter().map(|h| self.file(h)).collect(),
            Mode::Run | Mode::Term => {
                let term = d.mode == Mode::Term;
                let act = |c: &str| if term { Act::Term(c.to_string()) } else { Act::Shell(c.to_string()) };
                let mut out = vec![];
                if !needle.is_empty() {
                    out.push(icon(Row::new(q.trim().to_string(), String::new(), act(q.trim())), if term { TERM } else { RUN }));
                }
                for c in d.runs.iter().filter(|c| c.to_lowercase().contains(&needle) && c.as_str() != q.trim()) {
                    out.push(icon(Row::new(c.clone(), String::new(), act(c)), if term { TERM } else { RUN }));
                }
                out
            }
            Mode::Web => {
                if needle.is_empty() {
                    return vec![];
                }
                let q = q.trim();
                let mut out = vec![];
                if is_url(q) {
                    out.push(icon(Row::new(format!("Open {q}"), String::new(), Act::Web(q.to_string())), GLOBE));
                }
                out.push(icon(Row::new(format!("Search “{q}”"), String::new(), Act::Web(format!("?{q}"))), GLOBE));
                out
            }
            Mode::Dirs => {
                let mut out = vec![];
                // A path typed out in full opens even if zoxide has never seen it.
                let typed = q.trim();
                if typed.starts_with('/') || typed.starts_with('~') {
                    let home = std::env::var("HOME").unwrap_or_default();
                    // (The ~ that led here is gone from the line: /x may be ~/x.)
                    let full = match typed.strip_prefix('~') {
                        Some(rest) => vec![format!("{home}{rest}")],
                        None => vec![format!("{home}{typed}"), typed.to_string()],
                    };
                    for full in full.into_iter().map(|f| f.trim_end_matches('/').to_string()).filter(|f| !f.is_empty()) {
                        if std::path::Path::new(&full).is_dir() && !d.dirs.contains(&full) {
                            out.push(icon(Row::new(tilde(&full), "open".into(), Act::Dir(full)), FOLDER));
                        }
                    }
                }
                let mut hits: Vec<(u8, usize, Row)> = vec![];
                for (n, p) in d.dirs.iter().enumerate() {
                    let shown = tilde(p);
                    let m = if qc.is_empty() { Some((0, vec![])) } else { apps::matches(&shown.to_lowercase().chars().collect::<Vec<_>>(), &qc) };
                    let Some((kind, lit)) = m else { continue };
                    let mut r = icon(Row::new(shown, String::new(), Act::Dir(p.clone())), FOLDER);
                    r.lit = lit;
                    // The last part matching beats a match higher up the path.
                    let last = p.rsplit('/').next().unwrap_or("").to_lowercase();
                    let k = if !qc.is_empty() && last.contains(&needle) { 0 } else { kind + 1 };
                    hits.push((k, n, r));
                }
                hits.sort_by_key(|h| (h.0, h.1));
                out.extend(hits.into_iter().map(|h| h.2));
                out
            }
            Mode::Calc => d.sums.iter().map(|s| Row::new(s.ask.clone(), if s.approx { format!("≈ {}", calc::shown(&s.got)) } else { format!("= {}", s.got) }, Act::Copy(s.got.clone()))).collect(),
            Mode::Emoji => emoji::search(&d.emoji, q)
                .into_iter()
                .map(|e| {
                    let mut r = Row::new(e.1.to_string(), e.2.to_string(), Act::Emoji(e.0));
                    r.glyph = e.0;
                    r
                })
                .collect(),
            Mode::Power => {
                let needle = q.trim().to_lowercase();
                POWER_ROWS
                    .iter()
                    .enumerate()
                    .filter(|(i, p)| p.0.to_lowercase().contains(&needle) || (*i == TUCK && p.1.to_lowercase().starts_with(&needle)))
                    .map(|(i, p)| {
                        let mut r = Row::new(p.0.into(), p.1.into(), Act::Power(i));
                        r.icon = p.2;
                        r
                    })
                    .collect()
            }
            Mode::Clip => {
                let needle = q.trim().to_lowercase();
                d.clips
                    .iter()
                    .filter(|c| needle.is_empty() || c.image.as_ref().map_or_else(|| c.text.to_lowercase(), |i| format!("image picture screenshot {}", i.kind.to_lowercase())).contains(&needle))
                    .map(|c| match &c.image {
                        Some(i) => {
                            let dims = if i.w > 0 { format!("{}×{}", i.w, i.h) } else { String::new() };
                            let note = [i.kind.clone(), dims, i.size.clone()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("  ·  ");
                            // What it is, as the row's text (the thumbnail shows it is a picture).
                            let mut r = Row::new(note, String::new(), Act::Clip(c.id.clone()));
                            r.image = Some(c.id.clone());
                            r
                        }
                        None => {
                            let mut r = Row::new(c.text.trim().to_string(), String::new(), Act::Clip(c.id.clone()));
                            r.clip_id = c.id.clone();
                            r.colour = loupe::parse(&c.text);
                            r
                        }
                    })
                    .collect()
            }
        }
    }

    fn at(&self, n: usize) -> usize {
        (self.sel.max(0) as usize).min(n.saturating_sub(1))
    }

    /// The first entry on show: keeps the chosen one in view. In the grid it
    /// is always the start of a row.
    fn keep(&mut self, mode: Mode, n: usize) {
        let at = self.at(n) as i64;
        if mode == Mode::Emoji {
            let (cols, rows) = (GRID_COLS as i64, GRID_ROWS as i64);
            let (row, top) = (at / cols, self.first / cols);
            self.first = top.min(row).max(row - rows + 1) * cols;
        } else {
            self.first = self.first.min(at).max(at - room(mode) as i64 + 1);
        }
    }

    fn step(&mut self, mode: Mode, n: usize, by: i64) {
        if n == 0 {
            return;
        }
        let at = self.at(n) as i64;
        // (The first one down, from the line above them.)
        if mode == Mode::Calc && !self.input.trim().is_empty() && !std::mem::replace(&mut self.chose, true) {
            self.sel = if by > 0 { 0 } else { n as i64 - 1 };
            return;
        }
        self.sel = if mode == Mode::Emoji { (at + by).clamp(0, n as i64 - 1) } else { (at + by).rem_euclid(n as i64) };
    }

    /// A change of list starts it with nothing typed.
    fn fresh(&mut self) {
        self.input.clear();
        self.sel = 0;
        self.first = 0;
        self.answer = None;
        self.chose = false;
    }

    fn pick(&mut self, cx: &mut Cx, mode: Mode) {
        if cx.st.launcher.mode == mode {
            self.fresh();
        }
        cx.st.launcher.mode = mode;
        self.sync(cx);
    }

    fn turn(&mut self, cx: &mut Cx, by: i64) {
        let i = MODES.iter().position(|m| *m == cx.st.launcher.mode).unwrap_or(0) as i64;
        self.pick(cx, MODES[(i + by).rem_euclid(MODES.len() as i64) as usize]);
    }

    /// Catches up with the mode (a tab, Tab, or a keybind while open) and
    /// with what the chosen row needs fetched.
    fn sync(&mut self, cx: &mut Cx) {
        let mode = cx.st.launcher.mode;
        if self.seen != Some(mode) {
            if self.seen.is_none() {
                cx.out.push(Out::Launcher(Ask::LoadApps));
            }
            self.seen = Some(mode);
            self.fresh();
            self.entered(cx, mode);
        }
        self.pen.over(&self.input);
        if mode == Mode::Files && cx.st.launcher.files_want != self.input {
            cx.st.launcher.files_want = self.input.clone();
            cx.out.push(Out::Launcher(Ask::Files(self.input.clone(), false)));
        }
        if mode == Mode::All {
            self.found.look(cx.st, &self.input);
        }
        let rows = self.list(cx.st);
        self.keep(mode, rows.len());
        let hit = rows.get(self.at(rows.len()));
        let d = &mut cx.st.launcher;
        if let Some(h) = hit {
            if matches!(mode, Mode::Clip | Mode::All) && !h.clip_id.is_empty() && d.peek_want != h.clip_id {
                d.peek_want = h.clip_id.clone();
                cx.out.push(Out::Launcher(Ask::Peek(h.clip_id.clone())));
            }
            if let Some(id) = &h.image {
                if d.look_want != *id {
                    d.look_want = id.clone();
                    cx.out.push(Out::Launcher(Ask::Look(id.clone())));
                }
            }
            if let Some(at) = h.inside.as_ref().filter(|at| **at != d.inside_want) {
                d.inside_want = at.clone();
                cx.out.push(Out::Launcher(Ask::Inside(at.0.clone(), at.1)));
            }
            if matches!(mode, Mode::All | Mode::Apps) {
                self.tint = match h.app {
                    Some(i) => apps::tint(&emblem_cells(&d.apps[i])),
                    None if mode == Mode::Apps => self.tint,
                    None => colour_of(&h.act),
                };
            }
        } else if matches!(mode, Mode::All | Mode::Apps) {
            self.tint = MAUVE;
        }
    }

    /// A list was opened: read what it shows (only now, never in the background).
    fn entered(&mut self, cx: &mut Cx, mode: Mode) {
        match mode {
            Mode::Clip => cx.out.push(Out::Launcher(Ask::Clips { held: cx.st.launcher.thumbs.keys().cloned().collect() })),
            Mode::All => {
                let had = cx.st.launcher.notes.clone();
                cx.out.extend([Ask::Windows, Ask::Tabs, Ask::Dirs, Ask::Words, Ask::Notes(had)].map(Out::Launcher));
            }
            Mode::Windows => cx.out.extend([Ask::Windows, Ask::Tabs].map(Out::Launcher)),
            Mode::Files => {
                cx.st.launcher.files_want = self.input.clone();
                cx.out.push(Out::Launcher(Ask::Files(self.input.clone(), true)));
            }
            Mode::Dirs => cx.out.push(Out::Launcher(Ask::Dirs)),
            _ => {}
        }
    }

    fn typed(&mut self, cx: &mut Cx) {
        self.chose = false;
        self.eager = None;
        self.sel = 0;
        self.first = 0;
        // A prefix typed (or pasted) first into one of the first two lists
        // opens its own, keeping whatever came after it.
        if matches!(cx.st.launcher.mode, Mode::All | Mode::Apps) {
            if let Some(m) = self.input.chars().next().and_then(Mode::of_prefix) {
                self.input = self.input.chars().skip(1).collect::<String>().trim_start().to_string();
                self.home = cx.st.launcher.mode;
                cx.st.launcher.mode = m;
                self.seen = Some(m);
                self.entered(cx, m);
            }
        }
        if cx.st.launcher.mode == Mode::Calc {
            self.answer = calc::eval(&self.input);
        }
        // Three letters in, what the browser's pages say counts too.
        let d = &mut cx.st.launcher;
        if matches!(d.mode, Mode::All | Mode::Windows) && d.pages.is_none() && !d.tabs.is_empty() && self.input.trim().chars().count() >= 3 {
            d.pages = Some(Default::default());
            let ids = d.tabs.iter().filter(|t| !t.asleep).map(|t| t.id.clone()).collect();
            cx.out.push(Out::Launcher(Ask::Pages(ids)));
        }
    }

    /// What the pen wrote is what is typed.
    fn written(&mut self, cx: &mut Cx) {
        if self.pen.text() != self.input {
            self.input = self.pen.text().to_string();
            self.typed(cx);
        }
    }

    /// The place in what is typed under this one on the sheet.
    fn place(&mut self, cx: &mut Cx, x: f32) -> usize {
        self.pen.over(&self.input);
        let rows = cx.text.rows(&self.input, Style::new(20.0, TEXT), None);
        self.pen.under(&rows, x - self.field.0, 1.0)
    }

    fn enter(&mut self, cx: &mut Cx, alt: bool) {
        self.alt = alt;
        let mode = cx.st.launcher.mode;
        // (What is listed is still what was found for something else.)
        if mode == Mode::Files && cx.st.launcher.files_for != self.input {
            self.eager = Some(alt);
            return;
        }
        if mode == Mode::Calc && !self.input.trim().is_empty() && !self.chose {
            // (Half a sum has none: nor is an old one meant.)
            let Some(a) = self.answer.clone() else { return };
            let d = &mut cx.st.launcher;
            d.sums.insert(0, calc::Sum { ask: self.input.trim().to_string(), got: a.text.clone(), approx: a.approx });
            d.sums.truncate(30);
            cx.out.push(Out::Say(format!("Copied {}", a.text)));
            cx.out.push(Out::Copy(a.text));
            cx.out.push(Out::Close);
            return;
        }
        let rows = self.list(cx.st);
        if let Some(r) = rows.get(self.at(rows.len())).cloned() {
            self.run(cx, &r);
        }
    }

    /// Does what a row means, then closes.
    fn run(&mut self, cx: &mut Cx, r: &Row) {
        let d = &mut cx.st.launcher;
        match &r.act {
            Act::App(i) => {
                let e = d.apps[*i].clone();
                apps::record(&mut d.history, &e.id);
                super::save("launcher.json", &apps::write_history(&d.history));
                if let Some(cmd) = apps::launch_dispatch(&e) {
                    cx.out.push(Out::Hypr(cmd));
                    cx.out.push(Out::Opening(e.name.clone()));
                }
            }
            Act::Copy(s) => {
                if d.mode == Mode::All {
                    d.sums.insert(0, calc::Sum { ask: self.input.trim().to_string(), got: s.clone(), approx: r.title.starts_with('≈') });
                    d.sums.truncate(30);
                }
                cx.out.push(Out::Copy(s.clone()));
                cx.out.push(Out::Say(format!("Copied {s}")));
            }
            Act::Emoji(e) => {
                let u = d.emoji.entry(e.to_string()).or_insert((0, 0));
                u.0 += 1;
                u.1 = apps::now();
                super::save("emoji.json", &emoji::write_uses(&d.emoji));
                // Onto the clipboard only, never typed.
                cx.out.push(Out::Copy(e.to_string()));
                cx.out.push(Out::Say("Copied".into()));
            }
            Act::Power(i) => cx.out.push(match *i {
                0 => Out::Launcher(Ask::Lock),
                1 => Out::Launcher(Ask::Power("Suspend")),
                TUCK => Out::Launcher(Ask::Tuck),
                3 => Out::Hypr("hl.dsp.exit()".into()),
                4 => Out::Launcher(Ask::Power("Reboot")),
                5 => Out::Launcher(Ask::Power("PowerOff")),
                _ => Out::Launcher(Ask::Power("Hibernate")),
            }),
            Act::Clip(id) => cx.out.push(Out::Launcher(Ask::CopyClip(id.clone()))),
            Act::Focus(address) => cx.out.push(Out::Hypr(format!("hl.dsp.focus({{ window = \"address:{address}\" }})"))),
            // Ctrl+Enter runs a > command in Ghostty instead.
            Act::Shell(c) | Act::Term(c) => {
                d.ran(c);
                let term = matches!(r.act, Act::Term(_)) || self.alt;
                cx.out.push(Out::Hypr(apps::exec(&if term { in_ghostty(c) } else { apps::heard(c) })));
            }
            Act::Web(q) => {
                let url = match q.strip_prefix('?') {
                    Some(words) => format!("{SEARCH}{}", percent(words)),
                    None if q.contains("://") => q.clone(),
                    None => format!("https://{q}"),
                };
                // The page opens in the browser's last window, so go there
                // first: Hyprland doesn't follow a tab opened from outside.
                // With no browser open, xdg-open starts one here.
                match last_window(&["ardia"], "") {
                    Some(address) => cx.out.push(Out::Hypr(format!("hl.dsp.focus({{ window = \"address:{address}\" }})"))),
                    None => cx.out.push(Out::Opening("Browser".into())),
                }
                cx.out.push(Out::Hypr(apps::exec(&apps::opened(&format!("xdg-open {}", apps::sh_quote(&url)), "The page"))));
            }
            Act::Dir(p) => {
                let q = apps::sh_quote(p);
                // Picked here counts as a visit, as cd would.
                let open = if self.alt { format!("ghostty --working-directory={q}") } else { format!("nautilus --new-window {q}") };
                let name = p.rsplit('/').next().unwrap_or("it");
                cx.out.push(Out::Hypr(apps::exec(&apps::opened(&format!("zoxide add {q}; {open}"), name))));
                cx.out.push(Out::Opening(name.into()));
            }
            Act::Chat(c) => cx.out.push(Out::Spawn(vec![crate::words::me().to_string_lossy().into_owned(), "messages".into(), c.clone()])),
            Act::Note(p) => {
                cx.out.extend(to_note(p));
            }
            Act::Jot(text) => cx.out.push(Out::Launcher(Ask::Jot(text.clone()))),
            Act::Write(title) => cx.out.push(Out::Launcher(Ask::Write(title.clone()))),
            Act::Day(n) => {
                let (y, m, d) = crate::blind::sky::ymd(*n);
                let day = format!("{y:04}-{:02}-{d:02}", m + 1);
                cx.out.push(Out::Spawn(vec![crate::words::me().to_string_lossy().into_owned(), "msg".into(), "calendar".into(), day]));
            }
            Act::Allow => cx.out.push(Out::Launcher(Ask::Allow)),
            Act::Tab(t) => cx.out.push(Out::Launcher(Ask::Show(t.clone()))),
            // Ctrl+Enter shows where it is.
            Act::File(p, line) => {
                let q = apps::sh_quote(p);
                let name = p.rsplit('/').next().unwrap_or("it");
                let open = match line {
                    _ if self.alt => format!("nautilus --select {q}"),
                    Some(n) => format!("edit +{n} {q}"),
                    None => format!("xdg-open {q}"),
                };
                cx.out.push(Out::Hypr(apps::exec(&apps::opened(&open, name))));
                cx.out.push(Out::Opening(name.into()));
            }
            Act::Do(what) => match *what {
                What::List(m) => return self.pick(cx, m),
                What::Type(s) => {
                    self.input = s.into();
                    self.pen.over(&self.input);
                    self.pen.put(self.input.len(), false);
                    self.typed(cx);
                    return self.sync(cx);
                }
                // (What ends the session is asked for twice: here, and there.)
                What::Power(i) if i > 2 => {
                    self.pick(cx, Mode::Power);
                    self.sel = i as i64;
                    return self.sync(cx);
                }
                What::Power(i) => return self.run(cx, &Row::new(String::new(), String::new(), Act::Power(i))),
                What::Msg(words) | What::After(words) => {
                    let me = crate::words::me().to_string_lossy().into_owned();
                    // (A picture of the screen is to be one without the launcher.)
                    let wait = if matches!(what, What::After(_)) { "sleep 0.35; " } else { "" };
                    cx.out.push(Out::Spawn(vec!["sh".into(), "-c".into(), format!("{wait}exec \"$0\" msg {words}"), me]));
                }
            },
            Act::Timer(c) => {
                timer::run(cx.st, c);
                cx.out.push(Out::Changed);
            }
        }
        cx.out.push(Out::Close);
    }

    fn hit_at(&self, x: f32, y: f32) -> Option<HitId> {
        self.hits.iter().rev().find(|h| x >= h.0 && x < h.0 + h.2 && y >= h.1 && y < h.1 + h.3).map(|h| h.4)
    }

    fn local(&self, x: f32, y: f32) -> (f32, f32) {
        (x - self.origin.0, y - self.origin.1)
    }

    fn hovered(&self, x: f32, y: f32, w: f32, h: f32) -> bool {
        self.pointer.map_or(false, |(px, py)| px >= x && px < x + w && py >= y && py < y + h)
    }

    // ---- drawing ---------------------------------------------------------------

    fn draw_sheet(&mut self, cx: &mut Cx, pm: &mut Canvas) {
        let w = self.sheet_w;
        self.hits.clear();
        self.hits.push((0.0, 0.0, w, SHEET_H, HitId::Sheet));
        rrect(pm, 0.0, 0.0, w, SHEET_H, RADIUS, CRUST.a(0.96));
        rrect_border(pm, 0.0, 0.0, w, SHEET_H, RADIUS, TEXT.a(0.1));
        let rows = self.list(cx.st);
        let mode = cx.st.launcher.mode;
        let at = self.at(rows.len());
        let hit = rows.get(at);
        let accent = accent_of(mode, self.tint);
        self.draw_side(cx, pm, hit);

        // Right: what is typed, which list, and the list.
        let mx = SIDE_W + 1.0;
        let mw = w - mx;
        let (pw, ph) = dots::icon_sized_size(PROMPT, 2.0, 1.0);
        dots::icon_sized(pm, mx + 28.0, 32.0, PROMPT, 2.0, 1.0, accent, GLOW);
        let input_y = (32.0 + ph / 2.0 - 18.0_f32).round();
        let _ = pw;
        // A prefixed list names itself in a chip before what is typed.
        let mut ix = mx + 56.0;
        if mode.prefix().is_some() {
            ix += chip::chip(pm, ix, 32.0 + ph / 2.0, mode.name(), accent) + 12.0;
        }
        self.draw_input(cx, pm, ix, input_y, mx + mw - 272.0 - ix, accent, hint(mode));

        // The tabs, right-aligned.
        let tab = 20.0;
        let mut tx = mx + mw - 28.0 - (MODES.len() as f32 * tab + (MODES.len() - 1) as f32 * 22.0);
        for m in MODES {
            let on = m == mode;
            let rows = match m {
                Mode::All => LENS,
                Mode::Apps => art::APPS,
                Mode::Calc => art::CALC,
                Mode::Clip => art::CLIP,
                Mode::Emoji => art::EMOJI,
                _ => art::POWER,
            };
            dots::icon(pm, tx, 32.0, rows, if on { accent } else { OVERLAY0 }, if on { GLOW } else { 0.0 }, &[]);
            self.hits.push((tx - 9.0, 32.0 - 9.0, tab + 18.0, tab + 18.0, HitId::Tab(m)));
            tx += tab + 22.0;
        }
        fill(pm, mx + 28.0, 76.0, mw - 56.0, 1.0, TEXT.a(0.08));

        // The calculator's answer, above its past sums.
        let result_h = if mode == Mode::Calc { 86.0 } else { 0.0 };
        if mode == Mode::Calc {
            let (rx, ry, rw) = (mx + 28.0, 92.0, mw - 56.0);
            let cy = ry + result_h / 2.0;
            let shown = self.answer.as_ref();
            let mut hint_w = 0.0;
            if shown.is_some() {
                let st = Style::new(12.0, OVERLAY1);
                let (hw, hh) = cx.text.measure("⏎ copy", st, None);
                cx.text.draw(pm, rx + rw - hw, cy - hh / 2.0, "⏎ copy", st, None);
                hint_w = hw;
            }
            // Nothing until there is an answer; input that makes none (yet:
            // "2+" is half typed) a dim "=" where the answer will be.
            // Approximate answers to 6 figures (the copy keeps them all).
            let said = match shown {
                None if self.input.trim().is_empty() => None,
                None => Some(("=".to_string(), OVERLAY0)),
                Some(a) if a.approx => Some((format!("≈ {}", calc::shown(&a.text)), GREEN)),
                Some(a) => Some((format!("= {}", a.text), GREEN)),
            };
            if let Some((s, c)) = said {
                let st = Style::new(40.0, c);
                let lh = (40.0f32 * 1.3).round();
                cx.text.draw(pm, rx, cy - lh / 2.0, &s, st, Some(rw - hint_w - 16.0));
            }
        }

        if mode == Mode::Emoji {
            self.draw_grid(cx, pm, &rows, at, mx, mw, accent);
        } else {
            // (Enter is for the sum until one of the others is chosen.)
            let at = if mode == Mode::Calc && !self.input.trim().is_empty() && !self.chose { usize::MAX } else { at };
            self.draw_list(cx, pm, &rows, at, mx + 16.0, 88.0 + result_h, mw - 32.0, accent, mode);
        }
        // Typed, and nothing matches: a slashed lens where the first entry
        // would be, quiet and still. (The calculator answers in its own row.)
        let looked = mode != Mode::Files || cx.st.launcher.files_for == self.input;
        if rows.is_empty() && !self.input.trim().is_empty() && mode != Mode::Calc && looked {
            let (gw, gh) = dots::icon_sized_size(NO_MATCH, 3.0, 1.5);
            let (gx, gy) = if mode == Mode::Emoji {
                let cell = ((mw - 40.0) / GRID_COLS as f32).floor();
                (mx + ((mw - GRID_COLS as f32 * cell) / 2.0).round() + ((cell - gw) / 2.0).round(), 92.0 + ((TILE_H - gh) / 2.0).round())
            } else {
                (mx + 16.0 + 22.0, 88.0 + result_h + ((ROW_H - gh) / 2.0).round())
            };
            dots::icon_sized(pm, gx, gy, NO_MATCH, 3.0, 1.5, OVERLAY1, 0.0);
        }

        // How far down the list the entries on show are.
        let grid = mode == Mode::Emoji;
        let total = if grid { rows.len().div_ceil(GRID_COLS) } else { rows.len() };
        let fits = if grid { GRID_ROWS } else { room(mode) };
        if total > fits {
            let shown_from = if grid { self.first as usize / GRID_COLS } else { self.first as usize };
            let span = if grid { GRID_ROWS as f32 * TILE_H } else { room(mode) as f32 * ROW_H };
            let origin = if grid { 92.0 } else { 88.0 + result_h };
            let h = (span * fits as f32 / total.max(1) as f32).max(18.0);
            let y = origin + (span - h) * shown_from as f32 / (total - fits).max(1) as f32;
            rrect(pm, mx + mw - 6.0 - 2.0, y, 2.0, h, 1.0, TEXT.a(0.22));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_input(&mut self, cx: &mut Cx, pm: &mut Canvas, x: f32, y: f32, w: f32, accent: Rgba, hint: &str) {
        let area = (x + 1.0, y + 5.0, w.max(1.0), 26.0);
        self.field = area;
        self.hits.push((x - 8.0, y - 6.0, w + 8.0, 48.0, HitId::Field));
        if self.input.is_empty() && !hint.is_empty() {
            let hs = Style::new(14.0, OVERLAY0);
            let hh = (14.0f32 * 1.3).round();
            cx.text.draw(pm, x + 10.0, y + 18.0 - hh / 2.0, hint, hs, Some(w - 10.0));
        }
        self.pen.over(&self.input);
        self.pen.draw(pm, cx.text, area, Style::new(20.0, TEXT), false, true, accent);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_list(&mut self, cx: &mut Cx, pm: &mut Canvas, rows: &[Row], at: usize, lx: f32, ly: f32, lw: f32, accent: Rgba, mode: Mode) {
        let counted = matches!(mode, Mode::Calc | Mode::Clip);
        // (Rows with an emblem, or what else stands in its place.)
        let wide = matches!(mode, Mode::All | Mode::Apps | Mode::Windows);
        let d = &cx.st.launcher;
        for i in 0..SHOWN_ROWS.min(room(mode)) {
            let rank = self.first as usize + i;
            let Some(item) = rows.get(rank) else { continue };
            let on = rank == at;
            let y = ly + i as f32 * ROW_H;
            let cy = y + ROW_H / 2.0;
            let bg = if on { accent.a(0.13) } else if self.hovered(lx, y, lw, ROW_H) { TEXT.a(0.04) } else { Rgba(0, 0, 0, 0.0) };
            rrect(pm, lx, y, lw, ROW_H, 10.0, bg);
            self.hits.push((lx, y, lw, ROW_H, HitId::Row(rank)));
            if on {
                rrect(pm, lx, cy - 13.0, 3.0, 26.0, 1.5, accent);
            }
            if wide {
                if !item.glyph.is_empty() {
                    let (w, h) = cx.text.emoji(None, 0.0, 0.0, item.glyph, 24.0);
                    cx.text.emoji(Some(pm), (lx + 14.0 + (EMBLEM_N as f32 * 3.0 - w) / 2.0).round(), (cy - h / 2.0).round(), item.glyph, 24.0);
                }
                if let Some(a) = item.app {
                    emblem(pm, lx + 14.0, cy - (EMBLEM_N as f32 * 3.0) / 2.0, &emblem_cells(&d.apps[a]), if on { 3.0 } else { 0.0 }, if on { 1.0 } else { 0.8 });
                }
            }
            if counted {
                let s = format!("{:02}", rank + 1);
                dots::text(pm, lx + 72.0 - dots::text_w(&s), cy - dots::TEXT_H / 2.0, &s, if on { accent } else { OVERLAY0 }, if on { GLOW } else { 0.0 }, 1);
            }
            if let Some(f) = &item.face {
                crate::messages::robot::face(pm, lx + 14.0 + (EMBLEM_N as f32 * 3.0 - 32.0) / 2.0, cy - 16.0, 32.0, &f.key, f.photo.as_ref());
            }
            if !item.icon.is_empty() && item.app.is_none() {
                let (iw, ih) = dots::icon_sized_size(item.icon, 2.0, 1.0);
                // In the apps list (a timer row) and windows, centred where emblems sit.
                let ix = if wide { lx + 14.0 + (EMBLEM_N as f32 * 3.0 - iw) / 2.0 } else { lx + 22.0 };
                let c = if on { accent } else if mode == Mode::Apps { PEACH } else { OVERLAY1 };
                dots::icon_sized(pm, ix, cy - ih / 2.0, item.icon, 2.0, 1.0, c, if on { GLOW } else { 0.0 });
            }
            let thumb = item.image.is_some() || item.colour.is_some();
            if let Some(c) = item.colour.filter(|_| !wide) {
                loupe::field(pm, [lx + 88.0, cy - 17.0, lx + 144.0, cy + 17.0], c);
            }
            if let Some(id) = &item.image {
                rrect(pm, lx + 88.0, cy - 17.0, 56.0, 34.0, 5.0, SURFACE0);
                if let Some(p) = d.thumbs.get(id) {
                    crate::ui::image(pm, p, lx + 88.0, cy - 17.0, 56.0, 34.0, 0.0, 1.0);
                }
            }
            let spark = matches!(mode, Mode::All | Mode::Apps) && item.app.is_some() && item.value.is_empty();
            let tx = if wide { 64.0 } else if counted { if thumb { 156.0 } else { 88.0 } } else { 56.0 };
            let size = 15.0;
            let lh = (size * 1.3f32).round();
            let name: String = collapse(&item.title).chars().take(160).collect();
            let color = if on { TEXT } else { SUBTEXT0 };
            let chars: Vec<char> = name.chars().collect();
            let mut runs: Vec<(String, Rgba, bool)> = vec![];
            for (ci, ch) in chars.iter().enumerate() {
                let lit = item.lit.contains(&ci);
                let (c, b) = if lit { (accent, true) } else { (color, false) };
                match runs.last_mut() {
                    Some(r) if r.1 == c && r.2 == b => r.0.push(*ch),
                    _ => runs.push((ch.to_string(), c, b)),
                }
            }
            let spans: Vec<Span> = runs.iter().map(|r| Span { text: &r.0, color: r.1, bold: r.2 }).collect();
            let has_note = !item.note.is_empty();
            // A value (a window's workspace) in a fixed column at the right,
            // 16 px clear of the title and note, which are cut short first.
            let end = if spark { 190.0 } else if !item.value.is_empty() || mode == Mode::Windows { 24.0 + VALUE_W + 16.0 } else { 24.0 };
            if !item.value.is_empty() {
                let st = Style::new(13.0, OVERLAY1);
                let (vw, vh) = cx.text.measure(&item.value, st, Some(VALUE_W));
                cx.text.draw(pm, lx + lw - 24.0 - vw, cy - vh / 2.0, &item.value, st, Some(VALUE_W));
            }
            let max_w = lw - tx - end - if has_note { 120.0 } else { 0.0 };
            let (nat, _) = cx.text.spans(None, 0.0, 0.0, &spans, size, None);
            let title_w = nat.min(max_w);
            cx.text.spans(Some(pm), lx + tx, cy - lh / 2.0, &spans, size, Some(title_w + 1.0));
            if has_note {
                let nx = tx + title_w + 14.0;
                let nw = lw - nx - end;
                let ns = if mode == Mode::Calc { 16.0 } else { 13.0 };
                let st = Style::new(ns, if mode == Mode::Calc { GREEN } else { OVERLAY1 });
                let nlh = (ns * 1.3f32).round();
                let mut x = lx + nx;
                if mode == Mode::Power {
                    let (w, _) = cx.text.measure(&item.note, st, Some(nw));
                    x += nw - w;
                }
                cx.text.draw(pm, x, cy - nlh / 2.0, &item.note, st, Some(nw.max(1.0)));
            }
            // Two weeks of launches; today at the right.
            if spark {
                if let Some(a) = item.app {
                    let days = apps::days(&d.history, &d.apps[a].id, d.demo);
                    let days = &days[apps::WINDOW - 14..];
                    let most = (*days.iter().max().unwrap_or(&0)).max(1) as f32;
                    let base = if on { accent } else { TEXT };
                    let cells: Vec<Cell> = days.iter().map(|&n| if n > 0 { Cell::Lit(base.a(0.3 + 0.7 * n as f32 / most)) } else { Cell::Ghost }).collect();
                    let gw = 14.0 * 7.0 - 3.0;
                    dots::grid(pm, lx + lw - 20.0 - gw, cy - 2.0, 14, &cells, 4.0, 3.0, if on { 3.0 } else { 0.0 }, TEXT.a(0.07));
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_grid(&mut self, cx: &mut Cx, pm: &mut Canvas, rows: &[Row], at: usize, mx: f32, mw: f32, accent: Rgba) {
        let cell = ((mw - 40.0) / GRID_COLS as f32).floor();
        let gx = mx + ((mw - GRID_COLS as f32 * cell) / 2.0).round();
        let gy = 92.0;
        for i in 0..GRID_COLS * GRID_ROWS {
            let rank = self.first as usize + i;
            let (x, y) = (gx + (i % GRID_COLS) as f32 * cell, gy + (i / GRID_COLS) as f32 * TILE_H);
            let Some(item) = rows.get(rank) else { continue };
            let on = rank == at;
            if on {
                rrect(pm, x, y, cell, TILE_H, 10.0, accent.a(0.16));
                rrect_border(pm, x, y, cell, TILE_H, 10.0, accent.a(0.5));
            } else if self.hovered(x, y, cell, TILE_H) {
                rrect(pm, x, y, cell, TILE_H, 10.0, TEXT.a(0.05));
            }
            let (w, h) = cx.text.emoji(None, 0.0, 0.0, item.glyph, 30.0);
            cx.text.emoji(Some(pm), x + ((cell - w) / 2.0).round(), y + ((TILE_H - h) / 2.0).round(), item.glyph, 30.0);
            self.hits.push((x, y, cell, TILE_H, HitId::Tile(rank)));
        }
    }

    fn draw_side(&mut self, cx: &mut Cx, pm: &mut Canvas, hit: Option<&Row>) {
        let (sx, sy, sw, sh) = (1.0, 1.0, SIDE_W, SHEET_H - 2.0);
        if let Some(a) = art_pane() {
            pm.draw_image(sx as i32, sy as i32, a, &PixmapPaint::default(), Transform::identity());
        }
        let d = &cx.st.launcher;
        // The closer look: a copied picture or colour, a clip in full, or the
        // emoji at size.
        let image = hit.and_then(|h| h.image.clone());
        // (With the line of it that was found, where one was.)
        let (full, found) = hit
            .filter(|h| !h.clip_id.is_empty() && h.clip_id == d.peek_for && (d.peek_text.chars().count() > 60 || d.peek_text.trim().contains('\n')))
            .map(|_| (d.peek_text.clone(), None))
            .or_else(|| {
                // A note, from a little before where it is said.
                let (i, at) = hit?.note_at?;
                let text = &d.notes.get(i)?.text;
                let from = text[..at.min(text.len())].rmatch_indices('\n').nth(3).map_or(0, |(n, _)| n + 1);
                let upto = &text[from..at.max(from).min(text.len())];
                let col = upto.len() - upto.rfind('\n').map_or(0, |n| n + 1);
                Some((text[from..].trim_end().to_string(), (at > 0).then_some((upto.matches('\n').count(), col))))
            })
            // (Of a file the last one read, until this one is.)
            .or_else(|| hit?.inside.as_ref().map(|_| {
                let n = super::seek::nth(d.inside.1);
                let q = self.input.trim_start_matches('/').trim().to_lowercase();
                let line = n.and_then(|n| d.inside.2.split('\n').nth(n)).unwrap_or("").to_lowercase();
                let col = line.find(&q).or_else(|| line.find(q.split(' ').next()?)).unwrap_or(0);
                (d.inside.2.clone(), n.map(|n| (n, col)))
            }))
            .unwrap_or_default();
        let glyph = hit.map_or("", |h| h.glyph);
        let colour = hit.and_then(|h| h.colour);
        let look = image.is_some() || colour.is_some() || !full.is_empty() || !glyph.is_empty();
        if !look {
            let gh = &cx.st.github;
            if gh.known() {
                let (x, y) = (sx + 16.0, sy + 26.0);
                let streak = gh.streak();
                let lit = streak > 0;
                let (fw, fh) = dots::icon_sized_size(art::FLAME, 3.0, 2.0);
                let s = streak.to_string();
                let th = 8.0 * 6.0 - 2.0;
                let row_h = fh.max(th);
                icon_tinted(pm, x, y + row_h - fh, art::FLAME, 3.0, 2.0, if lit { PEACH } else { OVERLAY0 }, if lit { 6.0 } else { 0.0 }, ('a', if lit { YELLOW } else { OVERLAY1 }));
                dots::text_sized(pm, x + fw + 14.0, y + row_h - th, &s, 4.0, 2.0, TEXT, 6.0, 1);
                // Half a year of GitHub contributions, a column a week.
                let weeks = &gh.weeks[gh.weeks.len().saturating_sub(31)..];
                let strength = [0.0, 0.38, 0.58, 0.8, 1.0];
                let mut cells = vec![];
                for day in 0..7 {
                    for w in weeks {
                        cells.push(match w.as_bytes().get(day) {
                            None => Cell::Hole,
                            Some(b'0') => Cell::Ghost,
                            Some(l) => Cell::Lit(GREEN.a(strength[((l - b'0') as usize).min(4)])),
                        });
                    }
                }
                dots::grid(pm, x, y + row_h + 14.0, weeks.len().max(1), &cells, 6.0, 3.0, 2.0, TEXT.a(0.13));
            }
        } else {
            let bg = match colour {
                Some(c) => loupe::ink(c),
                None => MANTLE.a(if glyph.is_empty() { 0.97 } else { 0.82 }),
            };
            // (Round at the left only; in one piece, as one sees through it.)
            if let Some(mut layer) = Canvas::new(sw as u32, sh as u32) {
                rrect(&mut layer, 0.0, 0.0, sw + RADIUS, sh, RADIUS - 1.0, bg);
                crate::cards::lay(pm, &layer, sx, sy, 1.0);
            }
            if let Some(id) = &image {
                if let Some((lid, p)) = &d.look {
                    if lid == id {
                        // Fit inside, keeping its shape.
                        let (bx, by, bw, bh) = (sx + 16.0, sy + 16.0, sw - 32.0, sh - 64.0);
                        let s = (bw / p.width() as f32).min(bh / p.height() as f32);
                        let (w, h) = (p.width() as f32 * s, p.height() as f32 * s);
                        let t = Transform::from_row(s, 0.0, 0.0, s, bx + (bw - w) / 2.0, by + (bh - h) / 2.0);
                        let pp = PixmapPaint { quality: tiny_skia::FilterQuality::Bicubic, ..Default::default() };
                        pm.draw_image(0, 0, p, &pp, t);
                    }
                }
            }
            if let Some(c) = colour {
                let (h, s, l) = loupe::hsl(c);
                let on = loupe::on(c);
                // (Its number is on its row.)
                let says = [loupe::name(c).unwrap_or_default().to_string(), format!("rgb({}, {}, {})", c[0], c[1], c[2]), format!("hsl({h}, {s}%, {l}%)")];
                let mut y = sy + sh - 20.0;
                for (i, s) in says.iter().enumerate().rev().filter(|s| !s.1.is_empty()) {
                    let style = Style::new(if i == 0 { 20.0 } else { 14.0 }, on);
                    y -= cx.text.measure(s, style, None).1 + if i == 0 { 8.0 } else { 4.0 };
                    cx.text.draw(pm, sx + 20.0, y, s, style, None);
                }
            }
            if !full.is_empty() {
                let st = Style::new(13.0, SUBTEXT1);
                let parts = match found.map(|(n, col)| super::seek::excerpt(&full, n, col)) {
                    Some((before, here, after)) if !here.is_empty() => {
                        let (a, b) = (!before.is_empty(), !after.is_empty());
                        vec![(before, a, false), (here, true, true), (after, b, false)]
                    }
                    _ => vec![(full.chars().take(4000).collect(), true, false)],
                };
                let mut y = sy + 20.0;
                for (part, _, here) in parts.iter().filter(|p| p.1) {
                    let room = sy + sh - 20.0 - y;
                    if room < 17.0 {
                        break;
                    }
                    let st = if *here { Style::new(13.0, TEXT) } else { st };
                    if *here {
                        let h = cx.text.block(None, 0.0, 0.0, part, st, sw - 40.0, room, 1.15, 0, false, false).1;
                        fill(pm, sx, y - 2.0, sw - 1.0, h + 3.0, hit.map_or(TEXT, |r| colour_of(&r.act)).a(0.12));
                    }
                    y += cx.text.block(Some(pm), sx + 20.0, y, part, st, sw - 40.0, room, 1.15, 0, false, false).1;
                }
            }
            if !glyph.is_empty() {
                let h = hit.unwrap();
                let cw = sw - 40.0;
                let (gw, gh) = cx.text.emoji(None, 0.0, 0.0, glyph, 112.0);
                let ts = Style::new(16.0, TEXT);
                let (_, th) = cx.text.block(None, 0.0, 0.0, &h.title, ts, cw, 0.0, 1.0, 20, true, false);
                // The emoji and its name (its keywords are for searching).
                let total = gh + 14.0 + th;
                let mut y = sy + ((sh - total) / 2.0).round();
                cx.text.emoji(Some(pm), sx + ((sw - gw) / 2.0).round(), y, glyph, 112.0);
                y += gh + 14.0;
                cx.text.block(Some(pm), sx + 20.0, y, &h.title, ts, cw, 0.0, 1.0, 20, true, false);
            }
        }
        fill(pm, sx + sw - 1.0, sy, 1.0, sh, TEXT.a(0.08));
    }
}

/// Runs of white space as one space.
pub(super) fn collapse(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut gap = false;
    for c in s.chars() {
        if c.is_whitespace() {
            if !gap {
                out.push(' ');
            }
            gap = true;
        } else {
            out.push(c);
            gap = false;
        }
    }
    out
}

/// A DotIcon with one lettered slot recoloured.
#[allow(clippy::too_many_arguments)]
fn icon_tinted(pm: &mut Canvas, x: f32, y: f32, rows: &[&str], dot: f32, gap: f32, c: Rgba, glow: f32, slot: (char, Rgba)) {
    let p = dot + gap;
    let (mut plain, mut tinted) = (vec![], vec![]);
    for (j, r) in rows.iter().enumerate() {
        for (i, ch) in r.chars().enumerate() {
            let at = (x + i as f32 * p, y + j as f32 * p);
            if ch == slot.0 {
                tinted.push(at);
            } else if ch != '.' {
                plain.push(at);
            }
        }
    }
    draw::dots(pm, &plain, dot, c, glow, 1);
    draw::dots(pm, &tinted, dot, slot.1, glow, 1);
}

pub fn emblem_cells(e: &apps::Entry) -> std::sync::Arc<Vec<(f32, i8)>> {
    e.cells.clone().unwrap_or_else(|| std::sync::Arc::new(apps::identicon(&e.name, EMBLEM_N, 10)))
}

/// Emblem.qml at pitch 3: each cell a dot sized by its fill, in its palette colour.
fn emblem(pm: &mut Canvas, x: f32, y: f32, cells: &[(f32, i8)], glow: f32, opacity: f32) {
    let p = 3.0f32;
    let pad = 8.0;
    let side = EMBLEM_N as f32 * p + 2.0 * pad;
    let Some(mut layer) = Canvas::new(side as u32, side as u32) else { return };
    // (colour, size) -> dots
    let mut groups: Vec<(i8, f32, Vec<(f32, f32)>)> = vec![];
    for (i, &(f, c)) in cells.iter().enumerate() {
        if c < 0 {
            continue;
        }
        let s = (p * f).round().min(p - 1.0).max(1.0);
        let o = ((p - s) / 2.0).floor();
        let at = (pad + (i % EMBLEM_N) as f32 * p + o, pad + (i / EMBLEM_N) as f32 * p + o);
        match groups.iter_mut().find(|g| g.0 == c && g.1 == s) {
            Some(g) => g.2.push(at),
            None => groups.push((c, s, vec![at])),
        }
    }
    // Bloom for every colour first, so no halo lands on a crisp dot.
    if glow > 0.0 {
        for g in &groups {
            draw::dots(&mut layer, &g.2, g.1, PALETTE[g.0 as usize], glow, 1);
        }
    }
    for g in &groups {
        draw::dots(&mut layer, &g.2, g.1, PALETTE[g.0 as usize], 0.0, 0);
    }
    let pp = PixmapPaint { opacity, ..Default::default() };
    pm.draw_canvas((x - pad).round() as i32, (y - pad).round() as i32, &layer, &pp, Transform::identity());
}

/// The pane's picture: DOTSHELL_ART, else the dragon.
pub fn art_source() -> Option<Pixmap> {
    let data = match std::env::var("DOTSHELL_ART").ok().filter(|s| !s.is_empty()) {
        Some(p) => std::fs::read(p.trim_start_matches("file://")).ok()?,
        None => include_bytes!("../../assets/dragon.jpg").to_vec(),
    };
    let img = image::load_from_memory(&data).ok()?.to_rgba8();
    let mut pm = Pixmap::new(img.width(), img.height())?;
    for (d, s) in pm.pixels_mut().iter_mut().zip(img.pixels()) {
        *d = tiny_skia::ColorU8::from_rgba(s[0], s[1], s[2], s[3]).premultiply();
    }
    Some(pm)
}

/// Art.qml, solid, for the left pane: the picture covering it with a dot
/// lattice cut into it, darkened over its top half, the left corners round.
fn art_pane() -> Option<&'static Pic> {
    static ART: OnceLock<Option<Pic>> = OnceLock::new();
    ART.get_or_init(|| {
        let (w, h) = (SIDE_W, SHEET_H - 2.0);
        let src = art_source()?;
        let mut pm = Pixmap::new(w as u32, h as u32)?;
        let (iw, ih) = (src.width() as f32, src.height() as f32);
        let sw = (iw / w).min(ih / h);
        let (ox, oy) = ((iw - w * sw) * 0.5, (ih - h * sw) / 2.0);
        let t = Transform::from_row(1.0 / sw, 0.0, 0.0, 1.0 / sw, -ox / sw, -oy / sw);
        let pp = PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() };
        pm.draw_pixmap(0, 0, src.as_ref(), &pp, t, None);
        // A picture, so drawn on the CPU whatever the renderer (once).
        let mut pm = Canvas::Cpu(pm);
        let p = 4.0;
        let mut gx = p - 1.0;
        while gx < w {
            fill(&mut pm, gx, 0.0, 1.0, h, CRUST.a(0.5));
            gx += p;
        }
        let mut gy = p - 1.0;
        while gy < h {
            fill(&mut pm, 0.0, gy, w, 1.0, CRUST.a(0.5));
            gy += p;
        }
        #[allow(irrefutable_let_patterns)]
        let Canvas::Cpu(mut pm) = pm else { return None };
        let shade = h * 0.5;
        let c = |a: f32| tiny_skia::Color::from_rgba8(CRUST.0, CRUST.1, CRUST.2, (a * 255.0).round() as u8);
        let stops = vec![tiny_skia::GradientStop::new(0.0, c(0.92)), tiny_skia::GradientStop::new(0.7, c(0.8)), tiny_skia::GradientStop::new(1.0, c(0.0))];
        if let Some(sh) = tiny_skia::LinearGradient::new(tiny_skia::Point::from_xy(0.0, 0.0), tiny_skia::Point::from_xy(0.0, shade), stops, tiny_skia::SpreadMode::Pad, Transform::identity()) {
            let paint = tiny_skia::Paint { shader: sh, ..Default::default() };
            if let Some(r) = tiny_skia::Rect::from_xywh(0.0, 0.0, w, shade) {
                pm.fill_rect(r, &paint, Transform::identity(), None);
            }
        }
        // Round the left corners only: the right edge meets the list.
        let q = RADIUS - 1.0;
        let mut mask = tiny_skia::Mask::new(w as u32, h as u32)?;
        if let Some(path) = rrect_path(0.0, 0.0, w + q * 2.0, h, q) {
            mask.fill_path(&path, FillRule::Winding, true, Transform::identity());
        }
        pm.apply_mask(&mask);
        Some(Pic::new(pm))
    })
    .as_ref()
}

impl View for LauncherView {
    fn spec(&self) -> Spec {
        Spec {
            // Only the sheet: Hyprland centres it across and dims the rest
            // (dim_around on this namespace), so a frame is the sheet alone.
            layer: Layer::Overlay,
            anchor: Anchor::TOP,
            exclusive: -1,
            keyboard: KeyboardInteractivity::Exclusive,
            namespace: "dotshell-launcher",
            margin: (self.top as i32, 0, 0, 0),
        }
    }

    fn size(&mut self, cx: &mut Cx) -> (u32, u32) {
        self.sheet_w = 1080f32.min(cx.screen_w - 48.0).max(SIDE_W + 200.0).round();
        self.top = ((cx.screen_h - SHEET_H) * 0.4).round().max(0.0);
        (self.sheet_w as u32, SHEET_H as u32)
    }

    fn draw(&mut self, cx: &mut Cx, pm: &mut Canvas) {
        use crate::ui::anim::{hypr, t};
        self.sync(cx);
        if let Some(alt) = self.eager.filter(|_| cx.st.launcher.mode == Mode::Files && cx.st.launcher.files_for == self.input) {
            self.eager = None;
            self.enter(cx, alt);
        }
        let since = *self.since.get_or_insert(cx.now);
        // A quick fade while it drops into place on Hyprland's curve: whole
        // pixel shifts only (scaling a sheet this size costs a frame's time).
        let opacity = out_cubic(t(since, cx.now, 100));
        let drop = -12.0 * (1.0 - hypr(t(since, cx.now, 220)));
        if opacity >= 1.0 && drop.abs() < 0.5 {
            // Settled: straight onto the surface.
            self.draw_sheet(cx, pm);
            return;
        }
        let (pw, ph) = (pm.width(), pm.height());
        let sheet = match self.intro.take().filter(|s| s.width() == pw && s.height() == ph) {
            Some(s) => s,
            None => {
                let Some(mut s) = Canvas::new(pw, ph) else { return };
                self.draw_sheet(cx, &mut s);
                s
            }
        };
        let pp = PixmapPaint { opacity, ..Default::default() };
        pm.draw_canvas(0, drop.round() as i32, &sheet, &pp, Transform::identity());
        self.intro = Some(sheet);
    }

    fn clickable(&self, x: f32, y: f32) -> bool {
        let (x, y) = self.local(x, y);
        matches!(self.hit_at(x, y), Some(HitId::Row(_) | HitId::Tile(_) | HitId::Tab(_)))
    }

    fn pointer(&mut self, cx: &mut Cx, ev: &Pointer) {
        self.intro = None;
        match *ev {
            Pointer::Enter(x, y) | Pointer::Motion(x, y) => {
                self.pointer = Some(self.local(x, y));
                if self.drag {
                    let at = self.place(cx, self.local(x, y).0);
                    self.pen.put(at, true);
                }
            }
            Pointer::Leave => self.pointer = None,
            Pointer::Press { x, y, button } => {
                self.pressed |= button == BTN_LEFT;
                let (x, y) = self.local(x, y);
                if button == BTN_LEFT && self.hit_at(x, y) == Some(HitId::Field) {
                    let at = self.place(cx, x);
                    self.pen.put(at, false);
                    self.drag = true;
                }
            }
            Pointer::Release { x, y, button } => {
                self.drag = false;
                if button != BTN_LEFT || !std::mem::take(&mut self.pressed) {
                    return;
                }
                let (x, y) = self.local(x, y);
                match self.hit_at(x, y) {
                    None => {}
                    Some(HitId::Tab(m)) => self.pick(cx, m),
                    Some(HitId::Row(rank) | HitId::Tile(rank)) => {
                        let rows = self.list(cx.st);
                        if let Some(r) = rows.get(rank).cloned() {
                            self.sel = rank as i64;
                            self.alt = false;
                            self.run(cx, &r);
                        }
                    }
                    Some(HitId::Field | HitId::Sheet) => {}
                }
            }
            Pointer::Swipe { .. } | Pointer::Pan { .. } => {}
            Pointer::Scroll { x, y, dir } => {
                // The wheel walks the list (a row of the grid at a time).
                let (x, _) = self.local(x, y);
                if x < SIDE_W + 1.0 || x > self.sheet_w {
                    return;
                }
                let mode = cx.st.launcher.mode;
                let n = self.list(cx.st).len();
                let by = if mode == Mode::Emoji { GRID_COLS as i64 } else { 1 };
                self.step(mode, n, -dir as i64 * by);
                self.sync(cx);
            }
        }
    }

    fn key(&mut self, cx: &mut Cx, k: &Key) {
        self.intro = None;
        let mode = cx.st.launcher.mode;
        let grid = mode == Mode::Emoji;
        let n = self.list(cx.st).len();
        let down = if grid { GRID_COLS as i64 } else { 1 };
        let room = room(mode) as i64;
        let c = k.ctrl;
        match k.code {
            keys::ESC => cx.out.push(Out::Close),
            keys::ENTER | keys::KPENTER => self.enter(cx, c),
            // Backspace with nothing typed leaves a prefixed list for the apps.
            keys::BACKSPACE if self.input.is_empty() && mode.prefix().is_some() => {
                let home = self.home;
                cx.st.launcher.mode = home;
                self.seen = Some(home);
                self.typed(cx);
                self.entered(cx, home);
            }
            keys::DOWN => self.step(mode, n, down),
            KEY_N | keys::J if c => self.step(mode, n, down),
            keys::UP => self.step(mode, n, -down),
            KEY_P | keys::K if c => self.step(mode, n, -down),
            keys::RIGHT if grid => self.step(mode, n, 1),
            keys::L if grid && c => self.step(mode, n, 1),
            keys::LEFT if grid => self.step(mode, n, -1),
            keys::H if grid && c => self.step(mode, n, -1),
            keys::PAGEDOWN => self.step(mode, n, room),
            keys::PAGEUP => self.step(mode, n, -room),
            keys::TAB => self.turn(cx, if k.shift { -1 } else { 1 }),
            // Nothing after the caret to delete: the clip that is chosen.
            keys::DELETE if mode == Mode::Clip && (k.shift || self.pen.at() >= self.input.len() && self.pen.selected().is_empty()) => {
                if let Some(Act::Clip(id)) = self.list(cx.st).get(self.at(n)).map(|r| r.act.clone()) {
                    cx.st.launcher.clips.retain(|c| c.id != id);
                    cx.out.push(Out::Launcher(Ask::Delete(id)));
                }
            }
            // The rest is the text field's.
            _ => {
                self.pen.over(&self.input);
                match self.pen.key(k) {
                    Did::Copy(s) => cx.out.push(Out::Copy(s)),
                    Did::Go(Way::Home | Way::Up, extend) => self.pen.put(0, extend),
                    Did::Go(_, extend) => self.pen.put(self.input.len(), extend),
                    Did::Yes | Did::No => {}
                }
                self.written(cx);
            }
        }
        self.sync(cx);
    }

    fn animating(&self, now: Instant) -> bool {
        self.since.map_or(false, |s| crate::ui::anim::t(s, now, 220) < 1.0)
    }

    fn paste(&mut self, cx: &mut Cx, text: &str) {
        self.intro = None;
        // One line: newlines and tabs become spaces.
        let add: String = text.trim_end_matches(['\n', '\r']).chars().map(|c| if c.is_whitespace() { ' ' } else { c }).filter(|c| !c.is_control()).collect();
        if add.is_empty() {
            return;
        }
        self.pen.over(&self.input);
        self.pen.insert(&add);
        self.written(cx);
        self.sync(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn people_are_among_the_apps() {
        let mut st = crate::state::State { launcher: Data::demo(), imsg: imsg::tests::told(), ..Default::default() };
        st.launcher.mode = Mode::Apps;
        let mut v = LauncherView::new();
        let titles = |v: &LauncherView, st: &crate::state::State| v.list(st).iter().map(|r| r.title.clone()).collect::<Vec<_>>();
        let all = titles(&v, &st).len();
        assert_eq!(all, st.launcher.apps.len().min(60));
        v.input = "sam".into();
        assert_eq!(titles(&v, &st)[..3], ["Sam Okafor", "Robin, Sam, Only", "Samira Lund"]);
        // An app of that name is still the first.
        v.input = "rob".into();
        let mut one = st.launcher.apps[0].clone();
        one.name = "Robocode".into();
        st.launcher.apps.push(one);
        assert_eq!(titles(&v, &st)[..2], ["Robocode", "Robin Vale"]);
        let (mut text, mut out) = (crate::ui::text::Text::default(), vec![]);
        let mut cx = Cx { st: &mut st, text: &mut text, out: &mut out, now: Instant::now(), screen_w: 1920.0, screen_h: 1080.0 };
        let r = v.list(cx.st).swap_remove(1);
        v.run(&mut cx, &r);
        assert!(cx.out.iter().any(|o| matches!(o, Out::Spawn(c) if c[1..] == ["messages", "any;-;+15555550101"])));
        if let Some(d) = std::env::var_os("DOTSHELL_LOOK") {
            let (w, h) = v.size(&mut cx);
            v.draw(&mut cx, &mut Canvas::Cpu(Pixmap::new(1, 1).unwrap()));
            v.paste(&mut cx, "sa");
            cx.now += std::time::Duration::from_secs(1);
            let mut pm = Canvas::Cpu(Pixmap::new(w, h).unwrap());
            v.draw(&mut cx, &mut pm);
            pm.pixmap().unwrap().save_png(std::path::PathBuf::from(d).join("launcher.png")).unwrap();
        }
    }

    #[test]
    fn enter_means_the_sum_and_delete_the_clip() {
        let mut st = crate::state::State { launcher: Data::demo(), ..Default::default() };
        let (mut text, mut out) = (crate::ui::text::Text::default(), vec![]);
        let mut cx = Cx { st: &mut st, text: &mut text, out: &mut out, now: Instant::now(), screen_w: 1920.0, screen_h: 1080.0 };
        let mut v = LauncherView::new();
        cx.st.launcher.mode = Mode::Calc;
        cx.st.launcher.sums = vec![calc::Sum { ask: "2+2".into(), got: "4".into(), approx: false }, calc::Sum { ask: "3*3".into(), got: "9".into(), approx: false }];
        let had = 2;
        // Half a sum: nothing happens, no old answer is copied.
        v.input = "12 *".into();
        v.enter(&mut cx, false);
        assert!(cx.out.is_empty() && cx.st.launcher.sums.len() == had);
        // An old one that was gone down to is.
        v.step(Mode::Calc, had, 1);
        assert_eq!((v.sel, v.chose), (0, true));
        v.enter(&mut cx, false);
        assert!(cx.out.iter().any(|o| matches!(o, Out::Copy(_))));

        cx.out.clear();
        let mut v = LauncherView::new();
        cx.st.launcher.mode = Mode::Clip;
        let ids: Vec<_> = cx.st.launcher.clips.iter().map(|c| c.id.clone()).collect();
        v.key(&mut cx, &Key { code: keys::DELETE, ..Default::default() });
        assert!(matches!(cx.out.first(), Some(Out::Launcher(Ask::Delete(id))) if *id == ids[0]));
        assert_eq!(cx.st.launcher.clips.len(), ids.len() - 1);
    }

    #[test]
    fn a_slash_looks_in_files_and_nothing_flickers_meanwhile() {
        use super::super::{seek::Hit, Fact};
        let mut st = crate::state::State { launcher: Data { mode: Mode::All, ..Default::default() }, ..Default::default() };
        let (mut text, mut out) = (crate::ui::text::Text::default(), vec![]);
        let mut cx = Cx { st: &mut st, text: &mut text, out: &mut out, now: Instant::now(), screen_w: 1920.0, screen_h: 1080.0 };
        let mut v = LauncherView::new();
        v.sync(&mut cx);
        v.paste(&mut cx, "/lamp");
        assert_eq!((cx.st.launcher.mode, v.input.as_str()), (Mode::Files, "lamp"));
        assert!(cx.out.iter().any(|o| matches!(o, Out::Launcher(Ask::Files(q, true)) if q == "lamp")));
        let hits = vec![Hit { path: "/home/someone/shell/lamp.rs".into(), line: None, lit: vec![0, 1, 2, 3] }, Hit { path: "/home/someone/shell/night.rs".into(), line: Some((41, "let lamp = Lamp::new(WARM);".into())), lit: vec![] }];
        // Enter before anything was found waits for that, once.
        cx.st.launcher.files = vec![Hit { path: "/home/someone/other".into(), line: None, lit: vec![] }];
        cx.out.clear();
        v.enter(&mut cx, false);
        assert!(cx.out.is_empty() && v.eager == Some(false));
        cx.st.launcher.apply(Fact::Files("lamp".into(), hits.clone()));
        let mut pm = Canvas::new(1080, SHEET_H as u32).unwrap();
        v.size(&mut cx);
        v.draw(&mut cx, &mut pm);
        assert!(cx.out.iter().any(|o| format!("{o:?}").contains("lamp.rs")) && v.eager.is_none());
        cx.out.clear();
        v.sync(&mut cx);
        assert_eq!(cx.st.launcher.inside_want.1, 0);
        cx.st.launcher.apply(Fact::Inside("/home/someone/shell/lamp.rs".into(), 0, "// A lamp\nuse crate::night;\n\npub struct Lamp {\n    on: bool,\n}".into()));
        // One more letter: what was there stands until the new is.
        cx.out.clear();
        v.paste(&mut cx, "s");
        assert!(matches!(&cx.out[..], [Out::Launcher(Ask::Files(q, false))] if q == "lamps"));
        assert_eq!(v.list(cx.st).len(), 2);
        cx.st.launcher.apply(Fact::Files("lam".into(), vec![]));
        assert_eq!(v.list(cx.st).len(), 2, "a late answer to something else");
        if let Some(d) = std::env::var_os("DOTSHELL_LOOK") {
            let (w, h) = v.size(&mut cx);
            v.draw(&mut cx, &mut Canvas::Cpu(Pixmap::new(1, 1).unwrap()));
            cx.now += std::time::Duration::from_secs(1);
            let mut pm = Canvas::Cpu(Pixmap::new(w, h).unwrap());
            v.draw(&mut cx, &mut pm);
            pm.pixmap().unwrap().save_png(std::path::PathBuf::from(d).join("files.png")).unwrap();
        }
        let r = v.list(cx.st).swap_remove(1);
        cx.out.clear();
        v.run(&mut cx, &r);
        assert!(cx.out.iter().any(|o| matches!(o, Out::Hypr(c) if c.contains("edit +41 "))));
    }

    #[test]
    fn a_path_from_home_is_found() {
        let st = crate::state::State { launcher: Data { mode: Mode::Dirs, ..Default::default() }, ..Default::default() };
        let home = std::path::PathBuf::from(std::env::var("HOME").unwrap());
        let Some(sub) = std::fs::read_dir(&home).unwrap().flatten().find(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().to_string()) else { return };
        let mut v = LauncherView::new();
        // (What is left of "~/x" once the ~ has led here.)
        for typed in [format!("/{sub}"), format!("~/{sub}/")] {
            v.input = typed;
            assert!(v.list(&st).iter().any(|r| matches!(&r.act, Act::Dir(d) if *d == home.join(&sub).to_string_lossy())), "{}", v.input);
        }
    }
}
