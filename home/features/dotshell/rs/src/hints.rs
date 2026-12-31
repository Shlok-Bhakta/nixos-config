// What can be done here, for whoever does not know it by heart.
//
// - The frozen screen (contact/select.rs) says so by itself in one line at
//   its lower edge, once nothing has been done for a moment: who knows what
//   to do never sees it. `?` has it there at once, or puts it away.
// - The bench's signs (bench/table.rs) say what they are and which key does
//   the same, once the pointer rests on one. `?` has all of its keys on a
//   sheet, the one Super+/ has for the desktop's (cheats.rs).
// - The launcher, the dropdowns and the clock's blind have theirs on that
//   sheet too: Super+/ there (App::keys).
// - The print in its corner (contact/print.rs) says what it is good for.
use crate::cheats::{CheatsView, Combo, Row};
use crate::contact::What;
use crate::gfx::Canvas;
use crate::theme::*;
use crate::ui::chip::{keycap, keycap_w, CAP_H};
use crate::ui::draw::Rgba;
use crate::ui::flow::Glide;
use crate::ui::text::{Style, Text};
use crate::ui::{rrect, rrect_border};
use crate::view::{Cx, Key};
use std::time::{Duration, Instant};
use tiny_skia::{FilterQuality, PixmapPaint, Transform};

/// Nothing done on the frozen screen for so long, and it says what can be.
pub const RESTS: Duration = Duration::from_millis(1500);
/// The pointer on a sign for so long, and that says what it is; the next one
/// does at once.
pub const NEARS: Duration = Duration::from_millis(400);
const COMES: u64 = 140;
const GOES: u64 = 90;

/// `?`, on its key with or without Shift; or F1.
pub fn asks(k: &Key) -> bool {
    !k.ctrl && !k.alt && !k.logo && (matches!(k.ch, Some('?' | '/')) || k.code == 59)
}

// ---- The frozen screen ----

type Hint = (&'static [&'static str], &'static str);

pub fn frozen(what: What) -> &'static [Hint] {
    match what {
        What::Picture | What::Marked => &[(&["DRAG"], "Area"), (&["CLICK"], "Window"), (&["PRT SC"], "Whole screen"), (&["E"], "Draw on it"), (&["ESC"], "Cancel")],
        What::Film => &[(&["DRAG"], "Area"), (&["CLICK"], "Window"), (&["SHIFT", "PRT SC"], "Whole screen, again to stop"), (&["S"], "With sound"), (&["ESC"], "Cancel")],
        What::Colour => &[(&["CLICK"], "Copy color"), (&["←", "↑", "↓", "→"], "One pixel"), (&["SHIFT"], "Ten at a time"), (&["ESC"], "Cancel")],
    }
}

/// The line at the frozen screen's lower edge.
pub struct Line {
    /// Asked for, or put away; None: it comes by itself.
    asked: Option<bool>,
    since: Option<Instant>,
    up: Glide,
}

impl Default for Line {
    fn default() -> Line {
        Line { asked: None, since: None, up: Glide::still(0.0) }
    }
}

const TALL: f32 = CAP_H + 16.0;
const FOOT: f32 = 28.0;
const SIDE: f32 = 14.0;
/// Between two of them, from the caps to their word, and between two caps.
const APART: f32 = 24.0;
const NEXT: f32 = 9.0;
const CAPS: f32 = 4.0;
/// The pointer this near has it out of the way.
const NEAR: f32 = 48.0;

impl Line {
    pub fn turn(&mut self) {
        self.asked = Some(self.up.end() < 1.0);
    }

    /// Where it is on a screen this large.
    fn place(text: &mut Text, all: &[Hint], (w, h): (f32, f32)) -> [f32; 4] {
        let wide = all.iter().map(|(caps, word)| caps_w(caps) + NEXT + text.measure(word, letters(TEXT), None).0).sum::<f32>() + APART * (all.len() as f32 - 1.0) + 2.0 * SIDE;
        let x = ((w - wide) / 2.0).round();
        [x, h - FOOT - TALL, x + wide.ceil(), h - FOOT]
    }

    /// `busy`: a box is being drawn, or it is over. In how many ms it wants to
    /// be drawn again, if nothing else happens.
    pub fn draw(&mut self, cv: &mut Canvas, text: &mut Text, what: What, busy: bool, pointer: Option<(f32, f32)>, now: Instant) -> Option<u64> {
        let first = self.since.is_none();
        let since = *self.since.get_or_insert(now);
        let all = frozen(what);
        let at = Line::place(text, all, (cv.width() as f32, cv.height() as f32));
        let near = pointer.is_some_and(|(x, y)| x > at[0] - NEAR && x < at[2] + NEAR && y > at[1] - NEAR);
        let on = !busy && !near && self.asked.unwrap_or(now.saturating_duration_since(since) >= RESTS);
        self.up.toward(if on { 1.0 } else { 0.0 }, now, if on { COMES } else { GOES });
        let a = self.up.get(now);
        if a > 0.0 {
            let [x, y, r, b] = at;
            rrect(cv, x, y, r - x, b - y, 12.0, CRUST.a(0.94 * a));
            rrect_border(cv, x, y, r - x, b - y, 12.0, SURFACE0.a(a));
            // (The caps know no strength of their own.)
            let mut x = x + SIDE;
            for (caps, word) in all {
                for c in *caps {
                    x += cap(cv, x, y + 8.0, c, a) + CAPS;
                }
                x += NEXT - CAPS;
                let st = letters(TEXT.a(a));
                let (tw, th) = text.measure(word, st, None);
                text.draw(cv, x, y + ((TALL - th) / 2.0).round(), word, st, None);
                x += tw + APART;
            }
        }
        (first && self.asked.is_none()).then(|| RESTS.as_millis() as u64 + 5)
    }

    pub fn busy(&self, now: Instant) -> bool {
        self.up.busy(now)
    }
}

fn letters(c: Rgba) -> Style {
    Style::new(14.0, c)
}

fn caps_w(caps: &[&str]) -> f32 {
    caps.iter().map(|c| keycap_w(c)).sum::<f32>() + CAPS * (caps.len() as f32 - 1.0)
}

/// A key, `a` of it.
fn cap(cv: &mut Canvas, x: f32, y: f32, s: &str, a: f32) -> f32 {
    let w = keycap_w(s);
    if a >= 1.0 {
        return keycap(cv, x, y, s, LAVENDER);
    }
    if let Some(mut c) = Canvas::new(w.ceil() as u32, CAP_H as u32) {
        keycap(&mut c, 0.0, 0.0, s, LAVENDER);
        cv.draw_canvas(0, 0, &c, &PixmapPaint { opacity: a, ..Default::default() }, Transform::from_translate(x, y));
    }
    w
}

// ---- What the pointer is at ----

/// A sign's name and key, under it; `S` is which sign.
pub struct Tip<S> {
    /// The one the pointer is at, since when.
    at: Option<(S, Instant)>,
    /// The one it says something of.
    says: Option<S>,
    up: Glide,
    /// Until when the next one says it at once.
    warm: Option<Instant>,
}

impl<S> Default for Tip<S> {
    fn default() -> Tip<S> {
        Tip { at: None, says: None, up: Glide::still(0.0), warm: None }
    }
}

impl<S: Copy + PartialEq> Tip<S> {
    /// The pointer is at that one, or at none. In how many ms to look again.
    pub fn over(&mut self, s: Option<S>, now: Instant) -> Option<u64> {
        let since = match (s, self.at) {
            (Some(s), Some((was, t))) if s == was => Some(t),
            (s, _) => {
                self.at = s.map(|s| (s, now));
                s.map(|_| now)
            }
        };
        let Some((s, since)) = s.zip(since) else {
            if self.up.end() == 1.0 {
                self.warm = Some(now + NEARS);
            }
            self.up.toward(0.0, now, GOES);
            return None;
        };
        let waits = NEARS.saturating_sub(now.saturating_duration_since(since));
        // (One is there already, or was a moment ago.)
        if waits.is_zero() || self.up.get(now) > 0.0 || self.warm.is_some_and(|w| now < w) {
            (self.says, self.warm) = (Some(s), None);
            self.up.toward(1.0, now, COMES);
            return None;
        }
        Some(waits.as_millis() as u64 + 1)
    }

    /// Of which one, and how much of it there is.
    pub fn shows(&self, now: Instant) -> Option<(S, f32)> {
        self.says.zip(Some(self.up.get(now)).filter(|a| *a > 0.0))
    }

    pub fn busy(&self, now: Instant) -> bool {
        self.up.busy(now)
    }
}

/// How high a note is.
pub const NOTE: f32 = 24.0;

/// A few words and a key on a plate, the middle of its upper edge at (x, y),
/// kept within the `wide` of the canvas. False: there is no room for it.
#[allow(clippy::too_many_arguments)]
pub fn note(cv: &mut Canvas, text: &mut Text, (what, key): (&str, &str), (x, y): (f32, f32), wide: (f32, f32), size: f32, a: f32) -> bool {
    let (w, h) = text.measure(what, Style::new(size, TEXT), None);
    let more = if key.is_empty() { 0.0 } else { 10.0 + text.measure(key, Style::new(size, TEXT), None).0 };
    let all = (w + more + 18.0).ceil();
    if all > wide.1 - wide.0 {
        return false;
    }
    let (x, y) = ((x - all / 2.0).round().clamp(wide.0, wide.1 - all), y.round());
    rrect(cv, x, y, all, NOTE, 7.0, CRUST.a(0.94 * a));
    rrect_border(cv, x, y, all, NOTE, 7.0, SURFACE0.a(a));
    let y = y + ((NOTE - h) / 2.0).round();
    text.draw(cv, x + 9.0, y, what, Style::new(size, TEXT.a(a)), None);
    if more > 0.0 {
        text.draw(cv, x + 9.0 + w + 10.0, y, key, Style::new(size, OVERLAY1.a(a)), None);
    }
    true
}

// ---- All of a page's keys ----

/// The sheet over the bench.
pub struct Sheet {
    card: CheatsView,
    up: Glide,
}

impl Sheet {
    pub fn new(title: &'static str, rows: Vec<Row>, now: Instant) -> Sheet {
        let mut up = Glide::still(0.0);
        up.toward(1.0, now, COMES);
        Sheet { card: CheatsView::page(title, rows), up }
    }

    pub fn open(&self) -> bool {
        self.up.end() == 1.0
    }

    pub fn turn(&mut self, on: bool, now: Instant) {
        self.up.toward(if on { 1.0 } else { 0.0 }, now, if on { COMES } else { GOES });
    }

    pub fn busy(&self, now: Instant) -> bool {
        self.up.busy(now)
    }

    /// In the middle of the screen; `k` pixels to one of the shell's.
    pub fn draw(&mut self, cx: &mut Cx, cv: &mut Canvas, k: f32) {
        let a = self.up.get(cx.now);
        if a <= 0.0 {
            return;
        }
        let ((x, y), Some(c)) = self.card.card(cx) else { return };
        let pp = PixmapPaint { opacity: a, quality: if k == 1.0 { FilterQuality::Nearest } else { FilterQuality::Bilinear }, ..Default::default() };
        let drop = -8.0 * (1.0 - a);
        cv.draw_canvas(0, 0, c, &pp, Transform::from_row(k, 0.0, 0.0, k, (x * k).round(), ((y + drop) * k).round()));
    }
}

/// What is done to a thing that is no key.
pub const WAYS: [&str; 4] = ["DRAG", "CLICK", "HOLD", "M CLICK"];

/// "Group: what it does" by keys: "CTRL+Z" is one combo, "A|B" are two.
fn rows(all: &[(&str, &str, &str)]) -> Vec<Row> {
    let combo = |c: &str| {
        let mut keys: Vec<&str> = c.split('+').collect();
        let key = keys.pop().unwrap_or("").to_string();
        let mods = keys.iter().filter_map(|m| ["SUPER", "CTRL", "ALT", "SHIFT"].into_iter().chain(WAYS).find(|n| n == m)).collect();
        Combo { mods, keys: vec![key] }
    };
    all.iter().map(|(group, keys, label)| Row { group: (*group).into(), label: (*label).into(), combos: keys.split('|').map(combo).collect() }).collect()
}

/// A page of the shell that has keys of its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Page {
    Launcher,
    Notifications,
    Settings,
    Clock,
}

impl Page {
    pub fn title(self) -> &'static str {
        match self {
            Page::Launcher => "LAUNCHER",
            Page::Notifications => "NOTIFICATIONS",
            Page::Settings => "SETTINGS",
            Page::Clock => "CLOCK",
        }
    }

    pub fn rows(self) -> Vec<Row> {
        rows(match self {
            Page::Launcher => &[
                ("Type first", "@", "Windows"),
                ("Type first", ">", "Run a command"),
                ("Type first", "$", "Run it in a terminal"),
                ("Type first", "?", "Search the web"),
                ("Type first", "~", "Folders"),
                ("Lists", "TAB", "Next list"),
                ("Lists", "SHIFT+TAB", "The one before"),
                ("Lists", "↑|↓|CTRL+P|N", "Up, down"),
                ("Lists", "BKSP", "Back to the apps"),
                ("Open", "ENTER", "Open, or copy it"),
                ("Open", "CTRL+ENTER", "In a terminal"),
            ],
            Page::Notifications => &[
                ("Cards", "↑|↓", "One up, down"),
                ("Cards", "ENTER", "Open it"),
                ("Cards", "TAB", "Its buttons"),
                ("Cards", "→", "All of it, or its stack"),
                ("Cards", "←", "Fold it again"),
                ("Dismiss", "DEL", "The one chosen"),
                ("Dismiss", "DRAG+CARD", "Sideways, off the edge"),
                ("Dismiss", "M CLICK+CARD", "At once"),
                ("Bar", "M CLICK+BELL", "All, private, quiet"),
            ],
            Page::Settings => &[
                ("Pages", "↑|↓", "One up, down"),
                ("Pages", "ENTER", "More of it"),
                ("Pages", "BKSP", "Back"),
                ("Pages", "ESC", "Away, from anywhere"),
                ("Pages", "TAB", "Through its buttons"),
                ("On a page", "←|→|WHEEL", "Turn the dial"),
                ("On a page", "SPACE", "Switch it on, off"),
                ("Power", "HOLD+CAFFEINATE", "On with the lid shut"),
            ],
            Page::Clock => &[
                ("Curtain", "DRAG+RING", "Further down, or up"),
                ("Curtain", "D|W|M", "Day, week, month"),
                ("Curtain", "ESC", "Away, from anywhere"),
                ("Days", "↑|↓", "One up, down"),
                ("Days", "←|→", "One week"),
                ("Days", "[|]", "One month"),
                ("Days", "ENTER", "Open it, shut it"),
                ("Days", "T", "Today"),
                ("Days", "N", "The next plan"),
                ("Timer", "DRAG+NOW LINE", "Ends where you let go"),
            ],
        })
    }
}

/// A screenshot's.
pub fn marks() -> Vec<Row> {
    rows(&[
        ("Tools", "P", "Pencil"),
        ("Tools", "A", "Arrow"),
        ("Tools", "B", "Box"),
        ("Tools", "H", "Hide what is there"),
        ("Tools", "T", "Copy text"),
        ("Tools", "C", "Next color"),
        ("Text", "DRAG+WORDS", "Copy them"),
        ("Text", "CTRL+A", "Copy all of it"),
        ("Text", "CLICK+QR", "Open its link"),
        ("Page", "CTRL+Z", "Undo"),
        ("Page", "CTRL+Y", "Redo"),
        ("Page", "ENTER", "Done, and copy it"),
        ("Page", "ESC", "Back, as it was"),
    ])
}

/// A film's; `loud`: it can be heard.
pub fn film(loud: bool) -> Vec<Row> {
    let mut all = vec![
        ("Look", "SPACE", "Play, pause"),
        ("Look", "←|→", "One picture"),
        ("Look", "SHIFT+←|→", "One second"),
        ("Look", "HOME|END", "First, last"),
        ("Cut", "S", "Split here"),
        ("Cut", "I|O", "Begin, end here"),
        ("Cut", "X", "Crossfade"),
        ("Cut", "DEL", "Remove a piece"),
        ("Pull", "DRAG+EDGE", "Trim"),
        ("Pull", "DRAG+CORNER", "Fade in, out"),
        ("Pull", "DRAG+PIECE", "Move, or overlap"),
    ];
    if loud {
        all.extend([("Pull", "DRAG+LINE", "How loud"), ("Sound", "-|=", "Quieter, louder"), ("Sound", "M", "Mute a piece")]);
    }
    all.extend([
        ("Films", "A", "Add another"),
        ("Films", "CTRL+V", "Paste one"),
        ("Page", "CTRL+Z", "Undo"),
        ("Page", "CTRL+Y", "Redo"),
        ("Page", "ENTER", "Done, and save it"),
        ("Page", "ESC", "Back, as it was"),
    ]);
    rows(&all)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(ch: Option<char>, code: u32) -> Key {
        Key { code, ch, ctrl: false, shift: false, alt: false, logo: false }
    }

    #[test]
    fn who_knows_what_to_do_never_sees_it() {
        let (mut l, mut text, t0) = (Line::default(), Text::default(), Instant::now());
        let mut cv = Canvas::Cpu(tiny_skia::Pixmap::new(1920, 1080).unwrap());
        let at = |ms| t0 + Duration::from_millis(ms);
        assert!(l.draw(&mut cv, &mut text, What::Picture, false, None, t0).is_some(), "it is woken for it");
        assert!(l.draw(&mut cv, &mut text, What::Picture, false, None, at(1400)).is_none() && l.up.end() == 0.0);
        // A box is begun: it stays away, however long that takes.
        l.draw(&mut cv, &mut text, What::Picture, true, None, at(1600));
        assert_eq!(l.up.end(), 0.0);
        l.draw(&mut cv, &mut text, What::Picture, false, None, at(1700));
        assert_eq!(l.up.end(), 1.0);
        // The pointer comes for what is under it.
        l.draw(&mut cv, &mut text, What::Picture, false, Some((960.0, 1040.0)), at(2000));
        assert_eq!(l.up.end(), 0.0);
        l.draw(&mut cv, &mut text, What::Picture, false, Some((960.0, 500.0)), at(2100));
        assert_eq!(l.up.end(), 1.0);
        l.turn();
        l.draw(&mut cv, &mut text, What::Picture, false, None, at(2400));
        assert_eq!(l.up.end(), 0.0, "put away");
        // And asked for at once.
        let mut l = Line::default();
        l.turn();
        l.draw(&mut cv, &mut text, What::Film, false, None, t0);
        assert_eq!(l.up.end(), 1.0);
    }

    #[test]
    fn it_fits_on_a_small_screen() {
        let mut text = Text::default();
        for what in [What::Picture, What::Film, What::Colour] {
            let r = Line::place(&mut text, frozen(what), (1280.0, 720.0));
            assert!(r[0] >= 8.0 && r[2] <= 1272.0, "{r:?}");
        }
    }

    #[test]
    fn a_sign_says_what_it_is_and_the_next_one_at_once() {
        let (mut t, t0) = (Tip::<u8>::default(), Instant::now());
        let at = |ms| t0 + Duration::from_millis(ms);
        assert_eq!(t.over(Some(1), t0), Some(401));
        assert_eq!(t.over(Some(1), at(200)), Some(201));
        // Only passing.
        assert!(t.over(None, at(300)).is_none() && t.shows(at(300)).is_none());
        assert_eq!(t.over(Some(1), at(400)), Some(401));
        assert_eq!(t.over(Some(1), at(801)), None);
        assert_eq!(t.shows(at(1000)), Some((1, 1.0)));
        assert_eq!(t.over(Some(2), at(1000)), None);
        assert_eq!(t.shows(at(1000)), Some((2, 1.0)), "without blinking");
        t.over(None, at(1100));
        assert!(t.shows(at(1300)).is_none());
        // Over the gap between two; and long after, from the start.
        assert!(t.over(Some(3), at(1350)).is_none() && t.up.end() == 1.0);
        t.over(None, at(1600));
        assert_eq!(t.over(Some(1), at(2100)), Some(401));
    }

    #[test]
    fn every_page_has_its_keys_whole() {
        let mut text = Text::default();
        for p in [Page::Launcher, Page::Notifications, Page::Settings, Page::Clock] {
            let rows = p.rows();
            assert!(rows.iter().all(|r| CheatsView::wide(r) <= 300.0), "{p:?}: a key would be cut off");
            assert!(rows.iter().all(|r| text.measure(&r.label, letters(TEXT), None).0 <= 230.0), "{p:?}: a word would be");
            assert!(rows.iter().flat_map(|r| &r.combos).all(|c| c.mods.len() + c.keys.len() > 0 && !c.keys.contains(&String::new())), "{p:?}");
        }
        // (A sign the dots do not have would be a question mark.)
        for c in "@>$~[]=-".chars() {
            assert_ne!(crate::art::small_glyph(c), crate::art::small_glyph('?'), "{c}");
        }
        // What is no key keeps its name, and stands by what it is done to.
        let r = &Page::Notifications.rows()[7];
        assert_eq!((r.combos[0].mods[0], r.combos[0].keys[0].as_str()), ("M CLICK", "CARD"));
    }

    #[test]
    fn question_mark_asks() {
        assert!(asks(&key(Some('?'), 53)) && asks(&key(Some('/'), 53)) && asks(&key(None, 59)));
        assert!(!asks(&key(Some('e'), 18)) && !asks(&Key { ctrl: true, ..key(Some('/'), 53) }));
    }
}
