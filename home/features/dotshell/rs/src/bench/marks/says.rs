// What the screenshot says, where it says it. A code in it is framed as soon
// as it is found, with where it leads: clicked, that opens (or what it says
// is copied, if it is no link). With the text tool its words are lit, and
// those the pointer is pulled over are on the clipboard once it lets go.
//
// Who finds them is words/; places here are the screenshot's own pixels, but
// where it says otherwise.
use super::ink::{struck, Mark};
use crate::contact::{Ask, Rect};
use crate::gfx::Canvas;
use crate::pocket;
use crate::theme::*;
use crate::ui::draw::{fill_rect, Rgba};
use crate::ui::flow::Glide;
use crate::ui::rrect;
use crate::ui::text::{Style, Text};
use crate::words::lay::{lay, Word};
use crate::words::Reader;
use std::time::Instant;

/// The words come up, and a code's frame.
const LIGHTS: u64 = 160;
/// Down the picture once, for as long as it reads.
const SWEEP: f32 = 1100.0;
/// A label's height, what it has beside its text, and how large that is.
const TALL: f32 = 26.0;
const SIDE: f32 = 9.0;
const LETTERS: f32 = 14.0;

type At = (f32, f32);

#[derive(Default)]
pub struct Says {
    /// The text tool is the one.
    pub on: bool,
    /// Who looks for the codes, and who reads the words, since when.
    pub looks: Option<Reader>,
    pub reads: Option<(Reader, Instant)>,
    /// All there are. None: not read yet.
    found: (Vec<Word>, Option<Vec<Word>>),
    /// Those that nothing was scribbled over, in the order one reads them.
    codes: Vec<Word>,
    words: Vec<Word>,
    lit: Option<Glide>,
    framed: Option<Glide>,
    /// The words that are chosen, from the one it began at to the one the
    /// pointer is at; and what it is pulled from.
    chosen: Option<(usize, usize)>,
    from: Option<(usize, At)>,
    /// Where the codes' labels are.
    labels: Vec<Rect>,
    /// The pointer is over this code; the button went down on it, there.
    over: Option<usize>,
    pub down: Option<(usize, At)>,
    /// The chosen words are on the clipboard, or what this code says.
    pub took: bool,
    said: Option<usize>,
    /// What it wants done.
    pub ask: Option<Ask>,
}

/// A link as one reads it: whose it is (all of it, or its end), and what of
/// the rest there is room for.
fn link(text: &str) -> (String, String) {
    const MOST: usize = 44;
    let rest = text.trim().split_once("://").map_or("", |r| r.1);
    let rest = rest.split_whitespace().next().unwrap_or("");
    let path = rest.find(['/', '\\', '?', '#']).map_or("", |i| &rest[i..]).trim_end_matches('/');
    let host = pocket::host(text).unwrap_or_default().to_lowercase();
    let n = host.chars().count();
    let host = if n > MOST { format!("\u{2026}{}", host.chars().skip(n - MOST).collect::<String>()) } else { host };
    let room = MOST.saturating_sub(n);
    let path = if path.chars().count() > room { format!("{}\u{2026}", path.chars().take(room).collect::<String>()) } else { path.into() };
    (host, path)
}

/// Whether b goes on where a is, on the same line.
fn goes_on(a: &Word, b: &Word) -> bool {
    let both = a.at[3].min(b.at[3]) - a.at[1].max(b.at[1]);
    b.at[0] >= a.at[0] && both > 0.5 * (a.at[3] - a.at[1]).min(b.at[3] - b.at[1])
}

impl Says {
    pub fn codes_are(&mut self, codes: Vec<Word>, marks: &[Mark]) {
        (self.looks, self.found.0) = (None, codes);
        self.sift(marks);
    }

    pub fn words_are(&mut self, words: Vec<Word>, marks: &[Mark]) {
        (self.reads, self.found.1) = (None, Some(words));
        self.sift(marks);
    }

    /// They can't be had.
    pub fn fails(&mut self) {
        (self.reads, self.on) = (None, false);
    }

    /// It is the one from now on, or no longer.
    pub fn turn(&mut self, on: bool) {
        if on != self.on {
            (self.on, self.lit, self.chosen, self.from) = (on, None, None, None);
        }
    }

    /// It will be wanted, most likely: reading takes a moment.
    pub fn nears(&mut self) {
        if self.found.1.is_none() && self.reads.is_none() {
            self.ask = Some(Ask::Words);
        }
    }

    /// What has been scribbled over says nothing. (There are other marks
    /// than before.)
    pub fn sift(&mut self, marks: &[Mark]) {
        let there = |w: &&Word| !struck(w.at, marks);
        // (A code's squares are taken for letters.)
        let words: Vec<Word> = self.found.1.iter().flatten().filter(there).filter(|w| !self.found.0.iter().any(|c| w.within(c.at))).cloned().collect();
        if words != self.words {
            (self.words, self.chosen, self.from, self.took) = (words, None, None, false);
        }
        let codes: Vec<Word> = self.found.0.iter().filter(there).cloned().collect();
        if codes != self.codes {
            self.codes = codes;
            self.labels.clear();
            (self.over, self.down, self.said) = (None, None, None);
        }
    }

    // ---- The pointer ----

    /// The word there, or the nearest: one on the same line before others.
    /// And how far off that is.
    fn word_at(&self, (x, y): At) -> Option<(usize, f32)> {
        let off = |a: f32, b: f32, v: f32| (a - v).max(v - b).max(0.0);
        let far = self.words.iter().map(|w| (off(w.at[0], w.at[2], x), off(w.at[1], w.at[3], y)));
        far.enumerate().min_by(|a, b| (a.1 .0 + a.1 .1 * 8.0).total_cmp(&(b.1 .0 + b.1 .1 * 8.0))).map(|(i, d)| (i, d.0.max(d.1)))
    }

    /// The button is down there. A word that is no further off than `near`
    /// is meant; between them it takes a pull.
    pub fn press(&mut self, at: At, near: f32) {
        let w = self.word_at(at);
        self.from = w.map(|w| (w.0, at));
        self.chosen = w.filter(|w| w.1 <= near).map(|w| (w.0, w.0));
        (self.took, self.said) = (false, None);
    }

    /// False: it has hold of nothing.
    pub fn pull(&mut self, at: At, near: f32) -> bool {
        let Some((from, was)) = self.from else { return false };
        if self.chosen.is_some() || (at.0 - was.0).hypot(at.1 - was.1) > near {
            self.chosen = self.word_at(at).map(|w| (from, w.0));
        }
        true
    }

    /// Let go of: they are copied.
    pub fn settle(&mut self) {
        if self.from.take().is_some() {
            self.copy();
        }
    }

    pub fn all(&mut self) {
        self.chosen = self.words.len().checked_sub(1).map(|n| (0, n));
        self.copy();
    }

    pub fn copy(&mut self) -> bool {
        let Some(text) = self.text() else { return false };
        (self.took, self.said) = (true, None);
        self.ask = Some(Ask::Copy(text));
        true
    }

    fn those(&self) -> Option<(usize, usize)> {
        self.chosen.map(|(a, b)| (a.min(b), a.max(b)))
    }

    /// The chosen words as text.
    pub fn text(&self) -> Option<String> {
        let (a, b) = self.those()?;
        let text = lay(self.words[a..=b].to_vec()).1;
        // (From the middle of a line on: that is no indentation.)
        let inside = a > 0 && goes_on(&self.words[a - 1], &self.words[a]);
        Some(if inside { text.trim_start().to_string() } else { text })
    }

    /// The code there, or whose label is.
    pub fn code_at(&self, (x, y): At) -> Option<usize> {
        let on = |r: &Rect| x >= r[0] && x < r[2] && y >= r[1] && y < r[3];
        self.codes.iter().position(|c| on(&c.at)).or_else(|| self.labels.iter().position(on))
    }

    pub fn hover(&mut self, over: Option<usize>) {
        self.over = over;
    }

    pub fn over(&self) -> bool {
        self.over.is_some()
    }

    /// Clicked: a link opens, anything else is copied.
    pub fn follow(&mut self) {
        let Some((i, _)) = self.down.take() else { return };
        let Some(c) = self.codes.get(i) else { return };
        if pocket::host(&c.text).is_some() {
            self.ask = Some(Ask::Follow(c.text.clone()));
        } else {
            self.ask = Some(Ask::Copy(c.text.clone()));
            (self.took, self.said) = (true, Some(i));
        }
    }

    // ---- How it is seen ----

    /// What a code's label says: where it leads, and more of that, fainter.
    fn label(&self, i: usize) -> (String, String) {
        let text = &self.codes[i].text;
        match pocket::host(text) {
            _ if self.said == Some(i) => ("Copied".into(), String::new()),
            Some(_) => link(text),
            None => ("Copy text".into(), String::new()),
        }
    }

    pub fn busy(&self, now: Instant) -> bool {
        self.on && self.reads.is_some() || self.lit.is_some_and(|g| g.busy(now)) || self.framed.is_some_and(|g| g.busy(now))
    }

    /// Over the picture at `at`, in the screen's pixels.
    pub fn draw(&mut self, cv: &mut Canvas, text: &mut Text, at: Rect, size: (u32, u32), k: f32, a: f32, now: Instant) {
        let zoom = ((at[2] - at[0]) / size.0 as f32, (at[3] - at[1]) / size.1 as f32);
        let on = |r: Rect| [at[0] + r[0] * zoom.0, at[1] + r[1] * zoom.1, at[0] + r[2] * zoom.0, at[1] + r[3] * zoom.1].map(f32::round);
        let comes = |g: &mut Option<Glide>| {
            let up = g.get_or_insert_with(|| {
                let mut g = Glide::still(0.0);
                g.toward(1.0, now, LIGHTS);
                g
            });
            up.get(now) * a
        };
        if let Some((_, since)) = self.reads.as_ref().filter(|_| self.on) {
            // A line goes down the picture, and leaves some light behind.
            let t = (now.saturating_duration_since(*since).as_secs_f32() * 1000.0 / SWEEP).fract();
            let (y, tail) = (at[1] + t * (at[3] - at[1]), 56.0 * k);
            for i in 0..14 {
                let (from, to) = (y - tail * (i + 1) as f32 / 14.0, y - tail * i as f32 / 14.0);
                let (from, to) = (from.round().max(at[1]), to.round());
                if to > from {
                    fill_rect(cv, at[0], from, at[2] - at[0], to - from, YELLOW.a(0.16 * (1.0 - i as f32 / 14.0) * a));
                }
            }
            fill_rect(cv, at[0], y.round(), at[2] - at[0], (1.0 * k).round().min(at[3] - y.round()).max(0.0), YELLOW.a(0.8 * a));
        }
        if self.on && self.found.1.is_some() {
            let up = comes(&mut self.lit);
            let those = self.those();
            let (px, py) = (2.0 * k, 1.0 * k);
            let mut i = 0;
            while i < self.words.len() {
                // As much of a line as is chosen, or is not, in one piece.
                let is = |i: usize| those.is_some_and(|(a, b)| i >= a && i <= b);
                let (first, mut r) = (i, self.words[i].at);
                while i + 1 < self.words.len() && is(first) && is(i + 1) && goes_on(&self.words[i], &self.words[i + 1]) {
                    i += 1;
                    let w = self.words[i].at;
                    r = [r[0], r[1].min(w[1]), w[2], r[3].max(w[3])];
                }
                i += 1;
                let [l, t, r, b] = on(r);
                let c = if !is(first) { YELLOW.a(0.15 * up) } else if self.took { GREEN.a(0.42 * up) } else { YELLOW.a(0.42 * up) };
                rrect(cv, l - px, t - py, r - l + 2.0 * px, b - t + 2.0 * py, 3.0 * k, c);
            }
            if self.words.is_empty() {
                let p = plate(text, ("No text here", ""), k);
                let to = ((at[0] + at[2] - p.0) / 2.0, (at[1] + at[3] - p.1) / 2.0);
                label(cv, text, ("No text here", ""), k, to, SUBTEXT0, CRUST.a(0.94), up);
            } else if let Some((_, b)) = those.filter(|_| self.took && self.said.is_none()) {
                // Behind the last of them, or under it where the picture ends.
                let (e, p) = (on(self.words[b].at), plate(text, ("Copied", ""), k));
                let to = if e[2] + 8.0 * k + p.0 <= at[2] {
                    (e[2] + 8.0 * k, (e[1] + e[3] - p.1) / 2.0)
                } else {
                    let under = e[3] + 6.0 * k;
                    (e[2] - p.0, if under + p.1 > at[3] { e[1] - 6.0 * k - p.1 } else { under })
                };
                label(cv, text, ("Copied", ""), k, (to.0.max(at[0] + 4.0 * k), to.1), CRUST, GREEN, up);
            }
        }
        if self.codes.is_empty() {
            return;
        }
        let up = comes(&mut self.framed);
        let mut labels = vec![];
        for (i, c) in self.codes.iter().enumerate() {
            let over = self.over == Some(i);
            let ink = if self.said == Some(i) { GREEN } else { BLUE };
            let [l, t, r, b] = on(c.at);
            if over {
                rrect(cv, l, t, r - l, b - t, 4.0 * k, ink.a(0.16 * up));
            }
            // Its four corners: a third of each side, and a dark rim that
            // makes them seen on white too.
            let (long, thick) = (((r - l).min(b - t) / 4.0).round(), (4.0 * k).round());
            for (out, c) in [(1.0 * k, CRUST.a(0.7 * up)), (0.0, ink.a(up))] {
                for (x, y) in [(l - thick, t - thick), (r + thick - long, t - thick), (l - thick, b), (r + thick - long, b)] {
                    fill_rect(cv, x - out, y - out, long + 2.0 * out, thick + 2.0 * out, c);
                }
                for (x, y) in [(l - thick, t - thick), (r, t - thick), (l - thick, b + thick - long), (r, b + thick - long)] {
                    fill_rect(cv, x - out, y - out, thick + 2.0 * out, long + 2.0 * out, c);
                }
            }
            // Its label is under it, or on its lower edge where the picture
            // ends.
            let (host, more) = self.label(i);
            let says = (host.as_str(), more.as_str());
            let p = plate(text, says, k);
            let x = ((l + r - p.0) / 2.0).min(at[2] - p.0 - 4.0 * k).max(at[0]);
            let y = (b + 10.0 * k).min(at[3] - p.1 - 4.0 * k).max(at[1]);
            label(cv, text, says, k, (x, y), if over { CRUST } else { ink }, if over { ink } else { CRUST.a(0.94) }, up);
            let r = [x - at[0], y - at[1], x - at[0] + p.0, y - at[1] + p.1];
            labels.push([r[0] / zoom.0, r[1] / zoom.1, r[2] / zoom.0, r[3] / zoom.1]);
        }
        self.labels = labels;
    }
}

fn letters(c: Rgba, k: f32) -> Style {
    Style::new(LETTERS * k, c)
}

/// How large a label's plate is.
fn plate(text: &mut Text, (says, more): (&str, &str), k: f32) -> At {
    let c = letters(TEXT, k);
    let w = text.measure(says, c, None).0 + if more.is_empty() { 0.0 } else { text.measure(more, c, None).0 };
    (w + 2.0 * SIDE * k, TALL * k)
}

fn label(cv: &mut Canvas, text: &mut Text, says: (&str, &str), k: f32, (x, y): At, c: Rgba, plate_: Rgba, a: f32) {
    let ((w, h), (x, y)) = (plate(text, says, k), (x.round(), y.round()));
    rrect(cv, x, y, w, h, 7.0 * k, plate_.a(plate_.3 * a));
    let high = text.measure(says.0, letters(c, k), None).1;
    let (x, y) = (x + SIDE * k, y + ((h - high) / 2.0).round());
    let (w, _) = text.draw(cv, x, y, says.0, letters(c.a(a), k), None);
    text.draw(cv, x + w, y, says.1, letters(c.a(0.65 * a), k), None);
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (u32, u32) = (400, 200);

    fn word(x: f32, y: f32, text: &str) -> Word {
        Word::alone([x, y, x + text.len() as f32 * 8.0, y + 12.0], text.into(), y as u32)
    }

    /// "let x = 1;" / "    go(x)" and a word far off.
    fn page() -> Says {
        let mut s = Says { on: true, ..Default::default() };
        let words = vec![word(10.0, 20.0, "let"), word(42.0, 20.0, "x"), word(58.0, 20.0, "="), word(74.0, 20.0, "1;"), word(42.0, 40.0, "go(x)"), word(300.0, 150.0, "end")];
        s.words_are(words, &[]);
        s
    }

    fn pulled(s: &mut Says, a: At, b: At) -> Option<Ask> {
        s.press(a, 4.0);
        assert!(s.pull(b, 4.0));
        s.settle();
        assert!(!s.pull(b, 4.0), "it has let go");
        s.ask.take()
    }

    #[test]
    fn what_is_pulled_over_is_copied() {
        let mut s = page();
        let copy = |t: &str| Some(Ask::Copy(t.into()));
        assert_eq!(pulled(&mut s, (12.0, 25.0), (76.0, 27.0)), copy("let x = 1;"));
        assert!(s.took);
        // To the left as well, and from a line's middle into the next one.
        assert_eq!(pulled(&mut s, (60.0, 45.0), (44.0, 25.0)), copy("x = 1;\ngo(x)"));
        assert_eq!(pulled(&mut s, (10.0, 25.0), (60.0, 45.0)), copy("let x = 1;\n    go(x)"));
        // One word is a click; nothing, a click beside them; and what lies
        // right of a line is its last word.
        assert_eq!(pulled(&mut s, (45.0, 45.0), (45.0, 45.0)), copy("go(x)"));
        assert_eq!(pulled(&mut s, (200.0, 100.0), (201.0, 100.0)), None);
        assert_eq!(pulled(&mut s, (250.0, 26.0), (59.0, 26.0)), copy("= 1;"));
        s.all();
        assert!(matches!(s.ask.take(), Some(Ask::Copy(t)) if t.starts_with("let x = 1;\n    go(x)") && t.ends_with("end")));
    }

    #[test]
    fn a_link_opens_and_another_code_is_copied() {
        let mut s = page();
        s.codes_are(vec![Word::alone([200.0, 20.0, 290.0, 110.0], "https://example.org/cat".into(), 0), Word::alone([300.0, 120.0, 390.0, 196.0], "4711".into(), 1)], &[]);
        assert_eq!(s.words.len(), 5, "what is in a code is no word");
        let click = |s: &mut Says, at| {
            s.down = s.code_at(at).map(|i| (i, at));
            s.follow();
            s.ask.take()
        };
        // (Drawn, its labels are somewhere, and in the picture.)
        let mut cv = Canvas::Cpu(tiny_skia::Pixmap::new(400, 200).unwrap());
        s.draw(&mut cv, &mut Text::default(), [0.0, 0.0, 400.0, 200.0], SIZE, 1.0, 1.0, Instant::now());
        assert!(s.labels.len() == 2 && s.labels.iter().all(|r| r[0] >= 0.0 && r[1] >= 0.0 && r[2] <= 400.0 && r[3] <= 200.0), "{:?}", s.labels);
        assert_eq!(click(&mut s, (240.0, 60.0)), Some(Ask::Follow("https://example.org/cat".into())));
        assert_eq!(click(&mut s, (245.0, 130.0)), Some(Ask::Follow("https://example.org/cat".into())), "its label");
        assert_eq!(click(&mut s, (340.0, 140.0)), Some(Ask::Copy("4711".into())));
        assert_eq!(s.label(1).0, "Copied");
        assert_eq!(click(&mut s, (20.0, 100.0)), None);
        // Hidden, it is none.
        let hide = Mark { tool: super::super::ink::Tool::Hide, ink: 0, wide: 4.0, at: vec![(190.0, 10.0), (300.0, 115.0)] };
        s.sift(&[hide]);
        assert_eq!(s.codes.len(), 1);
    }

    #[test]
    fn a_link_shows_whose_it_is() {
        let says = |t: &str| link(t);
        let two = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(says("https://www.Example.org/Cat?n=7"), two("example.org", "/Cat?n=7"));
        assert_eq!(says("http://example.org/"), two("example.org", ""));
        // What only looks like it does not.
        assert_eq!(says("https://example.org@elsewhere.net/x"), two("elsewhere.net", "/x"));
        let long = says(&format!("https://example.org.{}.elsewhere.net/{}", "a".repeat(40), "b".repeat(90)));
        assert!(long.0.starts_with('\u{2026}') && long.0.ends_with(".elsewhere.net") && long.1 == "\u{2026}", "{long:?}");
        assert!(says(&format!("https://example.org/{}", "b".repeat(90))).1.chars().count() < 40);
    }
}
