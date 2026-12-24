// Writing in a line or a box of text, as everywhere else: a caret that goes
// where one points it, a selection, words at a time, cut and copy, and undo.
// What is written belongs to whoever asks (a draft, a search): a Pen is held
// over it (`over`), does what a key means, and has the text as it is then.
use super::draw::Rgba;
use super::text::{caret, index, Row, Style, Text};
use super::{fill, Canvas};
use crate::view::{keys, Key};

/// What came before a change: the text, the caret and the selection's other end.
type Was = (String, usize, usize);

#[derive(Default)]
pub struct Pen {
    text: String,
    /// The caret, and where the selection was begun (there too: none).
    at: usize,
    from: usize,
    undo: Vec<Was>,
    redo: Vec<Was>,
    /// Letters typed (or taken off) one after another are undone together.
    doing: Doing,
    /// Where up and down keep to, though a line between is shorter.
    goal: Option<f32>,
    /// How far what shows is moved, so that the caret does.
    scroll: (f32, f32),
}

#[derive(Default, PartialEq, Clone, Copy)]
enum Doing {
    #[default]
    Nothing,
    Typing,
    Erasing,
}

/// What is left to whoever holds the pen.
#[derive(Debug, PartialEq)]
pub enum Did {
    /// Not a key for writing.
    No,
    Yes,
    Copy(String),
    /// Where that is depends on how it is laid out (`go`); extending or not.
    Go(Way, bool),
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Way {
    Up,
    Down,
    Home,
    End,
}

/// How wide the caret is.
pub const CARET: f32 = 2.0;

/// Part of the letter before it: accents, an emoji's tint and form.
fn joins(c: char) -> bool {
    matches!(c as u32, 0x300..=0x36f | 0x483..=0x489 | 0x591..=0x5bd | 0x610..=0x61a | 0x64b..=0x65f | 0x93a..=0x93c | 0x93e..=0x94f | 0xabc..=0xacd | 0x1ab0..=0x1aff | 0x1dc0..=0x1dff | 0x200d | 0x20d0..=0x20ff | 0xfe00..=0xfe0f | 0xfe20..=0xfe2f | 0x1f3fb..=0x1f3ff | 0xe0020..=0xe007f)
}

fn flag(c: char) -> bool {
    matches!(c as u32, 0x1f1e6..=0x1f1ff)
}

/// Where the letter at `i` ends, as one sees letters.
fn next(s: &str, i: usize) -> usize {
    let mut it = s[i..].char_indices();
    let Some((_, first)) = it.next() else { return i };
    let (mut last, mut pair) = (first, flag(first));
    for (n, c) in it {
        if joins(c) || last == '\u{200d}' {
            last = c;
        } else if pair && flag(c) {
            (last, pair) = (c, false);
        } else {
            return i + n;
        }
    }
    s.len()
}

fn prev(s: &str, i: usize) -> usize {
    // From where a letter surely starts: flags and joined emoji are only
    // told apart from their beginning.
    let mut at = s[..i].rfind('\n').map_or(0, |n| if n + 1 == i { n } else { n + 1 });
    loop {
        let n = next(s, at);
        if n >= i || n == at {
            return at;
        }
        at = n;
    }
}

/// 0 between words, 1 in one, 2 in a run of signs.
fn kind(c: char) -> u8 {
    if c.is_whitespace() { 0 } else if c.is_alphanumeric() || c == '_' || c == '\'' || c == '’' || joins(c) { 1 } else { 2 }
}

fn word_left(s: &str, i: usize) -> usize {
    let t = s[..i].trim_end();
    let Some(k) = t.chars().next_back().map(kind) else { return 0 };
    t.char_indices().rev().take_while(|(_, c)| kind(*c) == k).last().map_or(0, |(n, _)| n)
}

fn word_right(s: &str, i: usize) -> usize {
    let t = s[i..].trim_start();
    let at = s.len() - t.len();
    let Some(k) = t.chars().next().map(kind) else { return s.len() };
    t.find(|c| kind(c) != k).map_or(s.len(), |n| at + n)
}

/// Lights what is selected, behind letters laid out in `rows` from (ox, oy).
pub fn light(pm: &mut Canvas, rows: &[Row], (a, b): (usize, usize), ox: f32, oy: f32, tint: Rgba) {
    for (i, r) in rows.iter().enumerate() {
        let (s, e) = (r.stops[0].0, r.stops[r.stops.len() - 1].0);
        if b < s || a > e || (a == e && a != b && i + 1 < rows.len() && rows[i + 1].stops[0].0 == a) {
            continue;
        }
        let (x0, mut x1) = (r.x(a.max(s)), r.x(b.min(e)));
        if b > e {
            // The line's end is in it as well.
            x1 += 4.0;
        }
        fill(pm, ox + x0, oy + r.top, x1 - x0, r.h, tint.a(0.35));
    }
}

impl Pen {
    /// Held over this text. If it is not as the pen left it, someone else
    /// wrote there: on from its end, and what was is no longer known.
    pub fn over(&mut self, text: &str) {
        if self.text != text {
            *self = Pen::at_end(text);
        }
    }

    pub fn at_end(text: &str) -> Pen {
        Pen { text: text.into(), at: text.len(), from: text.len(), ..Default::default() }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn at(&self) -> usize {
        self.at
    }

    pub fn range(&self) -> (usize, usize) {
        (self.at.min(self.from), self.at.max(self.from))
    }

    pub fn selected(&self) -> &str {
        let (a, b) = self.range();
        &self.text[a..b]
    }

    /// Takes the caret there; the selection comes along, or is let go.
    pub fn put(&mut self, at: usize, extend: bool) {
        self.at = self.whole(at);
        if !extend {
            self.from = self.at;
        }
        (self.doing, self.goal) = (Doing::Nothing, None);
    }

    /// Not into the middle of a letter.
    fn whole(&self, at: usize) -> usize {
        let mut at = at.min(self.text.len());
        while !self.text.is_char_boundary(at) {
            at -= 1;
        }
        if at == 0 || at == self.text.len() { at } else { prev(&self.text, next(&self.text, at)) }
    }

    pub fn all(&mut self) {
        self.put(self.text.len(), false);
        self.from = 0;
    }

    /// The word there (a second click), or its line (a third).
    pub fn word(&mut self, at: usize) {
        let s = &self.text;
        let at = self.whole(at);
        // (At a line's end: the last one on it.)
        let Some(k) = s[at..].chars().next().filter(|c| *c != '\n').or(s[..at].chars().next_back()).map(kind) else { return };
        let a = s[..at].char_indices().rev().take_while(|(_, c)| kind(*c) == k && *c != '\n').last().map_or(at, |(n, _)| n);
        let b = s[at..].find(|c| kind(c) != k || c == '\n').map_or(s.len(), |n| at + n);
        self.put(b, false);
        self.from = a;
    }

    pub fn line(&mut self, at: usize) {
        let at = self.whole(at);
        let a = self.text[..at].rfind('\n').map_or(0, |n| n + 1);
        let b = self.text[at..].find('\n').map_or(self.text.len(), |n| at + n);
        self.put(b, false);
        self.from = a;
    }

    /// `new` in place of what lies between.
    fn change(&mut self, a: usize, b: usize, new: &str, doing: Doing) {
        if a == b && new.is_empty() {
            return;
        }
        if doing == Doing::Nothing || doing != self.doing {
            self.undo.push((self.text.clone(), self.at, self.from));
            if self.undo.len() > 200 {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.text.replace_range(a..b, new);
        self.at = a + new.len();
        self.from = self.at;
        (self.doing, self.goal) = (doing, None);
    }

    /// `new` in place of what is from `a` to `b`, to be undone by itself.
    pub fn swap(&mut self, a: usize, b: usize, new: &str) {
        self.change(a, b, new, Doing::Nothing);
    }

    /// Typed or pasted: in place of what is selected.
    pub fn insert(&mut self, s: &str) {
        let (a, b) = self.range();
        // (A word at a time: a space begins the next.)
        let one = a == b && s.chars().count() == 1;
        if one && s.starts_with(char::is_whitespace) {
            self.doing = Doing::Nothing;
        }
        let doing = if one { Doing::Typing } else { Doing::Nothing };
        self.change(a, b, s, doing);
    }

    fn again(&mut self, back: bool) {
        let (from, to) = if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        if let Some(was) = from.pop() {
            to.push((std::mem::replace(&mut self.text, was.0), self.at, self.from));
            (self.at, self.from) = (was.1, was.2);
        }
        (self.doing, self.goal) = (Doing::Nothing, None);
    }

    /// What a key means here. (Enter and Escape are for whoever holds it.)
    pub fn key(&mut self, k: &Key) -> Did {
        let (a, b) = self.range();
        let some = a != b;
        if k.logo || k.alt {
            return Did::No;
        }
        match k.code {
            keys::LEFT if some && !k.shift && !k.ctrl => self.put(a, false),
            keys::RIGHT if some && !k.shift && !k.ctrl => self.put(b, false),
            keys::LEFT => self.put(if k.ctrl { word_left(&self.text, self.at) } else { prev(&self.text, self.at) }, k.shift),
            keys::RIGHT => self.put(if k.ctrl { word_right(&self.text, self.at) } else { next(&self.text, self.at) }, k.shift),
            keys::HOME if k.ctrl => self.put(0, k.shift),
            keys::END if k.ctrl => self.put(self.text.len(), k.shift),
            keys::HOME => return Did::Go(Way::Home, k.shift),
            keys::END => return Did::Go(Way::End, k.shift),
            keys::UP if !k.ctrl => return Did::Go(Way::Up, k.shift),
            keys::DOWN if !k.ctrl => return Did::Go(Way::Down, k.shift),
            keys::DELETE if k.shift && some => return self.cut(),
            keys::BACKSPACE | keys::DELETE if some => self.change(a, b, "", Doing::Nothing),
            keys::BACKSPACE if k.ctrl => self.change(word_left(&self.text, b), b, "", Doing::Nothing),
            keys::BACKSPACE => self.change(prev(&self.text, b), b, "", Doing::Erasing),
            keys::DELETE if k.ctrl => self.change(b, word_right(&self.text, b), "", Doing::Nothing),
            keys::DELETE => self.change(b, next(&self.text, b), "", Doing::Erasing),
            keys::A if k.ctrl => self.all(),
            keys::C | keys::INSERT if k.ctrl => return if some { Did::Copy(self.selected().into()) } else { Did::Yes },
            keys::X if k.ctrl => return self.cut(),
            keys::Z if k.ctrl => self.again(!k.shift),
            keys::Y if k.ctrl => self.again(false),
            _ => match k.ch {
                Some(c) if !k.ctrl && !c.is_control() => self.insert(c.encode_utf8(&mut [0; 4])),
                _ => return Did::No,
            },
        }
        Did::Yes
    }

    fn cut(&mut self) -> Did {
        let (a, b) = self.range();
        if a == b {
            return Did::Yes;
        }
        let cut = self.selected().to_string();
        self.change(a, b, "", Doing::Nothing);
        Did::Copy(cut)
    }

    /// Up, down, or to a line's end, as it is laid out in `rows`.
    pub fn go(&mut self, rows: &[Row], way: Way, extend: bool) {
        let (r, x) = caret(rows, self.at);
        let goal = self.goal.unwrap_or(x);
        let mid = |r: usize| rows[r].top + rows[r].h / 2.0;
        let to = match way {
            Way::Home => index(rows, -1.0, mid(r)),
            Way::End => index(rows, f32::MAX, mid(r)),
            // (Over the first line there is its beginning, under the last its end.)
            Way::Up if r == 0 => 0,
            Way::Down if r + 1 == rows.len() => self.text.len(),
            Way::Up => index(rows, goal, mid(r - 1)),
            Way::Down => index(rows, goal, mid(r + 1)),
        };
        self.put(to, extend);
        if matches!(way, Way::Up | Way::Down) {
            self.goal = Some(goal);
        }
    }

    /// Which place in the text is under a point of the box (from its top left).
    pub fn under(&self, rows: &[Row], x: f32, y: f32) -> usize {
        index(rows, x + self.scroll.0, y + self.scroll.1)
    }

    /// The text in a box at (x, y), as much of it as is around the caret;
    /// `on`: it is written here, so caret and selection show.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, pm: &mut Canvas, text: &mut Text, (x, y, w, h): (f32, f32, f32, f32), st: Style, wrap: bool, on: bool, tint: Rgba) {
        // (A little to the left, for a caret before the first letter.)
        const LEFT: f32 = 1.0;
        let max = wrap.then_some(w - CARET);
        let rows = text.rows(&self.text, st, max);
        let (r, cx) = caret(&rows, self.at);
        let (all_w, all_h) = (rows.iter().map(|r| r.stops.last().map_or(0.0, |s| s.1)).fold(0.0, f32::max) + CARET, rows.last().map_or(0.0, |r| r.top + r.h));
        let keep = |s: f32, a: f32, b: f32, room: f32, all: f32| s.min(a).max(b - room).min(all - room).max(0.0);
        self.scroll = (keep(self.scroll.0, cx, cx + CARET, w, all_w).round(), keep(self.scroll.1, rows[r].top, rows[r].top + rows[r].h, h, all_h).round());
        let Some(mut layer) = Canvas::new((w + LEFT) as u32, h as u32) else { return };
        let (ox, oy) = (LEFT - self.scroll.0, -self.scroll.1);
        let (a, b) = self.range();
        if on && a != b {
            light(&mut layer, &rows, (a, b), ox, oy, tint);
        }
        text.draw(&mut layer, ox, oy, &self.text, st, max);
        if on {
            fill(&mut layer, (ox + cx - 1.0).max(0.0).round(), oy + rows[r].top, CARET, rows[r].h, tint);
        }
        crate::cards::lay(pm, &layer, x - LEFT, y, 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k(code: u32) -> Key {
        Key { code, ..Default::default() }
    }
    fn ctrl(code: u32) -> Key {
        Key { code, ctrl: true, ..Default::default() }
    }
    fn typed(p: &mut Pen, s: &str) {
        for c in s.chars() {
            p.key(&Key { code: 0, ch: Some(c), ..Default::default() });
        }
    }
    /// "ab|c", "a[bc|": the caret, and the selection's other end.
    fn see(p: &Pen) -> String {
        let mut s = p.text.clone();
        if p.at == p.from {
            s.insert(p.at, '|');
        } else {
            let (a, b) = p.range();
            s.insert(b, if b == p.at { '|' } else { ']' });
            s.insert(a, if a == p.at { '|' } else { '[' });
        }
        s
    }

    #[test]
    fn it_is_written_where_the_caret_is() {
        let mut p = Pen::default();
        typed(&mut p, "hello world");
        p.key(&ctrl(keys::LEFT));
        typed(&mut p, "big ");
        assert_eq!(see(&p), "hello big |world");
        p.key(&k(keys::LEFT));
        p.key(&k(keys::BACKSPACE));
        assert_eq!(see(&p), "hello bi| world");
        p.key(&k(keys::DELETE));
        assert_eq!(see(&p), "hello bi|world");
        p.key(&ctrl(keys::HOME));
        p.key(&ctrl(keys::RIGHT));
        assert_eq!(see(&p), "hello| biworld");
        p.key(&ctrl(keys::DELETE));
        assert_eq!(see(&p), "hello|");
        p.key(&ctrl(keys::BACKSPACE));
        assert_eq!(see(&p), "|");
        for c in [keys::BACKSPACE, keys::DELETE, keys::LEFT, keys::RIGHT] {
            assert_eq!(p.key(&k(c)), Did::Yes);
            assert_eq!(p.key(&ctrl(c)), Did::Yes);
        }
    }

    #[test]
    fn all_of_it_can_be_taken_and_replaced() {
        let mut p = Pen::at_end("some words");
        p.key(&ctrl(keys::A));
        assert_eq!(see(&p), "[some words|");
        assert_eq!(p.key(&ctrl(keys::C)), Did::Copy("some words".into()));
        // Letting go of it, to either side.
        p.key(&k(keys::LEFT));
        assert_eq!(see(&p), "|some words");
        p.key(&ctrl(keys::A));
        p.key(&k(keys::RIGHT));
        assert_eq!(see(&p), "some words|");
        p.key(&Key { shift: true, ..ctrl(keys::LEFT) });
        assert_eq!(see(&p), "some |words]");
        assert_eq!(p.key(&ctrl(keys::X)), Did::Copy("words".into()));
        assert_eq!(see(&p), "some |");
        // Nothing taken: nothing copied over what one had.
        assert_eq!(p.key(&ctrl(keys::X)), Did::Yes);
        assert_eq!(p.key(&ctrl(keys::C)), Did::Yes);
        p.key(&ctrl(keys::A));
        typed(&mut p, "x");
        assert_eq!(see(&p), "x|");
    }

    #[test]
    fn what_was_done_is_undone() {
        let mut p = Pen::default();
        typed(&mut p, "one two");
        p.key(&ctrl(keys::A));
        p.key(&k(keys::BACKSPACE));
        assert_eq!(see(&p), "|");
        p.key(&ctrl(keys::Z));
        assert_eq!(see(&p), "[one two|");
        p.key(&ctrl(keys::Z));
        assert_eq!(see(&p), "one|");
        p.key(&ctrl(keys::Z));
        assert_eq!(see(&p), "|");
        p.key(&ctrl(keys::Z));
        p.key(&Key { shift: true, ..ctrl(keys::Z) });
        p.key(&ctrl(keys::Y));
        assert_eq!(p.text(), "one two");
        // Written over since: that is gone.
        p.key(&ctrl(keys::Z));
        typed(&mut p, "!");
        p.key(&ctrl(keys::Y));
        assert_eq!(p.text(), "one!");
        // It is another's text now.
        p.over("sent");
        assert_eq!(see(&p), "sent|");
        p.key(&ctrl(keys::Z));
        assert_eq!(p.text(), "sent");
    }

    #[test]
    fn a_letter_is_what_one_sees_as_one() {
        for one in ["é", "e\u{301}", "👍🏽", "❤️", "👨‍👩‍👧", "🇺🇸"] {
            let mut p = Pen::at_end(&format!("a{one}{one}"));
            p.key(&k(keys::BACKSPACE));
            assert_eq!(p.text(), format!("a{one}"), "{one}");
            p.key(&k(keys::LEFT));
            assert_eq!(p.at, 1, "{one}");
            p.key(&k(keys::RIGHT));
            assert_eq!(p.at, 1 + one.len(), "{one}");
            // Pointed into the middle of it.
            for i in 1..1 + one.len() {
                p.put(i, false);
                assert_eq!(p.at, 1, "{one} {i}");
            }
        }
        let mut p = Pen::at_end("a\n");
        p.key(&k(keys::BACKSPACE));
        assert_eq!(p.text(), "a");
    }

    #[test]
    fn words_are_taken_by_a_second_click() {
        let mut p = Pen::at_end("it's here:\nnow");
        p.word(6);
        assert_eq!(p.selected(), "here");
        p.word(1);
        assert_eq!(p.selected(), "it's");
        for i in [9, 10] {
            p.word(i);
            assert_eq!(p.selected(), ":");
        }
        p.line(3);
        assert_eq!(p.selected(), "it's here:");
        p.line(14);
        assert_eq!(p.selected(), "now");
        let mut p = Pen::default();
        p.word(0);
        p.line(0);
        assert_eq!(see(&p), "|");
    }

    #[test]
    fn it_goes_by_the_lines_it_is_laid_out_in() {
        let mut text = Text::default();
        let st = Style::new(14.0, Rgba(255, 255, 255, 1.0)).lines(200);
        let s = "a longer line that has to wrap somewhere\nx\n\nlast one here\n";
        let rows = text.rows(s, st, Some(150.0));
        // Every place in the text is on a line, and is found again there.
        assert_eq!(rows.len(), 6);
        assert_eq!((rows[0].stops[0].0, rows.last().unwrap().stops.last().unwrap().0), (0, s.len()));
        for (i, _) in s.char_indices().chain([(s.len(), ' ')]) {
            let (r, x) = caret(&rows, i);
            assert_eq!(index(&rows, x, rows[r].top + 1.0), i, "{i}");
        }
        let mut p = Pen::at_end(s);
        // Up through the short ones, and still as far in as it was.
        p.put(s.find(" one").unwrap(), false);
        for _ in 0..3 {
            p.go(&rows, Way::Up, false);
        }
        let (r, _) = caret(&rows, p.at);
        assert_eq!(p.at - rows[r].stops[0].0, 4);
        p.go(&rows, Way::End, false);
        let end = p.at;
        p.go(&rows, Way::End, false);
        assert!(p.at == end && caret(&rows, p.at).0 == r);
        p.go(&rows, Way::Home, true);
        assert_eq!((p.at, p.from), (rows[r].stops[0].0, end));
        for _ in 0..20 {
            p.go(&rows, Way::Up, false);
        }
        assert_eq!(p.at, 0);
        for _ in 0..20 {
            p.go(&rows, Way::Down, true);
        }
        assert_eq!(p.selected(), s);
        // Nothing written is a line, too.
        let none = text.rows("", st, Some(150.0));
        assert_eq!((none.len(), caret(&none, 0)), (1, (0, 0.0)));
    }
}
