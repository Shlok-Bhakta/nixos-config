// A screenshot on the bench, and the marks on it: a grease pencil, an arrow,
// a box, and dots that hide. What it says can be had here too: its words
// with the text tool, and the codes in it (says.rs).
//
// The picture is laid out in tiles, each the marked screenshot's own pixels
// (ink.rs) at the size it is seen; a line that grows has the few tiles it
// runs through made again, and nothing else.
//
// A step is a mark. They are the print's for as long as there is one: it can
// be laid here again, and what is on it undone. The screenshot under them is
// kept as it was (App::negative), and is given to nobody.
pub mod ink;
pub mod says;

use super::signs;
use super::steps::Steps;
use crate::app::App;
use crate::contact::hand::{encode, Goods};
use crate::contact::{shrink, Rect};
use crate::gfx::{Canvas, Pic};
use crate::theme::*;
use crate::ui::draw::Rgba;
use crate::ui::text::Text;
use crate::view::Key;
use crate::words::{lay::Word, What};
use ink::{changed, develop, Mark, Paper, Part, Tool, INKS, TOOLS};
use says::Says;
use std::sync::Arc;
use std::time::Instant;
use tiny_skia::{FilterQuality, Pixmap, PixmapPaint, Transform};

const TILE: i32 = 128;
/// This near a word (in the shell's pixels) is on it; and a press that is
/// pulled further is none on a code.
const NEAR: f32 = 6.0;

/// Its tools and inks, in the row under it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sign {
    Tool(Tool),
    Text,
    Ink(usize),
}

pub const SIGNS: [Sign; 8] = [Sign::Tool(TOOLS[0]), Sign::Tool(TOOLS[1]), Sign::Tool(TOOLS[2]), Sign::Tool(TOOLS[3]), Sign::Text, Sign::Ink(0), Sign::Ink(1), Sign::Ink(2)];

impl Sign {
    pub fn rows(self) -> &'static [&'static str] {
        match self {
            Sign::Tool(Tool::Pencil) => signs::PENCIL,
            Sign::Tool(Tool::Arrow) => signs::ARROW,
            Sign::Tool(Tool::Box) => signs::BOX,
            Sign::Tool(Tool::Hide) => signs::HIDE,
            Sign::Text => signs::TEXT,
            // (Drawn as they are, not in dots; the room is the same.)
            Sign::Ink(_) => signs::INK,
        }
    }

    pub fn says(self) -> (&'static str, &'static str) {
        match self {
            Sign::Tool(Tool::Pencil) => ("Pencil", "P"),
            Sign::Tool(Tool::Arrow) => ("Arrow", "A"),
            Sign::Tool(Tool::Box) => ("Box", "B"),
            Sign::Tool(Tool::Hide) => ("Hide", "H"),
            Sign::Text => ("Copy text", "T"),
            Sign::Ink(_) => ("Color", "C"),
        }
    }

    /// The first of its kind.
    pub fn begins(self) -> bool {
        self == Sign::Ink(0)
    }

    /// It shows with a plate behind it that it is the one, or that the
    /// pointer is there. (An ink shows by its size.)
    pub fn plate(self) -> bool {
        !matches!(self, Sign::Ink(_))
    }
}

/// The screenshot's pixels.
pub type Raw = (Arc<Vec<u8>>, (u32, u32));

/// What the print has on it afterwards.
#[derive(Debug, PartialEq)]
pub enum Made {
    Same,
    /// All of it undone: that is the screenshot itself.
    Bare,
    Marked(Vec<u8>, (u32, u32)),
    /// A film was cut (film/).
    Film(super::film::Order),
}

pub struct Marks {
    size: (u32, u32),
    /// So many pixels of it are one of the shell's.
    k: f32,
    /// As it is seen, in the screen's pixels.
    shown: (i32, i32),
    raw: Option<Raw>,
    pub steps: Steps<Mark>,
    /// What was on it as it came.
    before: Steps<Mark>,
    live: Option<Mark>,
    pub tool: Tool,
    pub ink: usize,
    tiles: Vec<Option<Pic>>,
    /// All of it in one piece, for as long as it changes size on its way.
    whole: Option<Pic>,
    pub says: Says,
}

impl Marks {
    pub fn new(size: (u32, u32), k: f32, shown: (i32, i32), steps: Steps<Mark>) -> Marks {
        let tiles = ((shown.0 + TILE - 1) / TILE * ((shown.1 + TILE - 1) / TILE)) as usize;
        Marks { size, k, shown, raw: None, before: steps.clone(), steps, live: None, tool: Tool::Pencil, ink: 0, tiles: vec![None; tiles], whole: None, says: Says::default() }
    }

    /// The screenshot is there; and it `grows` on its way to its place.
    pub fn lay(&mut self, raw: Raw, grows: bool) {
        if raw.1 != self.size {
            return;
        }
        if grows {
            let px = develop(&paper(&raw), self.steps.made(), [0, 0, raw.1 .0 as i32, raw.1 .1 as i32]);
            self.whole = tiny_skia::IntSize::from_wh(raw.1 .0, raw.1 .1).and_then(|s| Pixmap::from_vec(px, s)).map(Pic::new);
        }
        self.raw = Some(raw);
    }

    pub fn laid(&self) -> bool {
        self.raw.is_some()
    }

    /// It lies where it will.
    pub fn lies(&mut self) {
        self.whole = None;
    }

    // ---- What it is asked to do ----

    pub fn chosen(&self, s: Sign) -> bool {
        match s {
            Sign::Tool(t) => t == self.tool && !self.says.on,
            Sign::Text => self.says.on,
            Sign::Ink(i) => i == self.ink,
        }
    }

    pub fn color(&self, s: Sign, over: bool) -> Rgba {
        match s {
            Sign::Tool(Tool::Hide) if self.chosen(s) => TEXT,
            Sign::Tool(_) if self.chosen(s) => INKS[self.ink],
            Sign::Text if self.says.on => YELLOW,
            Sign::Ink(i) => INKS[i],
            _ if over => TEXT,
            _ => OVERLAY1,
        }
    }

    pub fn does(&mut self, s: Sign) {
        match s {
            Sign::Tool(t) => self.tool = t,
            Sign::Ink(i) => self.ink = i,
            Sign::Text => {
                self.settle();
                self.says.nears();
            }
        }
        // (An ink is for drawing with.)
        self.says.turn(s == Sign::Text);
    }

    /// The pointer is at that sign: it may be wanted next.
    pub fn nears(&mut self, s: Sign) {
        if s == Sign::Text && self.laid() {
            self.says.nears();
        }
    }

    /// What was found in it.
    pub fn says_are(&mut self, what: What, all: Vec<Word>) {
        match what {
            What::Codes => self.says.codes_are(all, self.steps.made()),
            What::Words => self.says.words_are(all, self.steps.made()),
        }
    }

    /// The screenshot, for whoever reads it.
    pub fn raw(&self) -> Option<&Raw> {
        self.raw.as_ref()
    }

    /// 1 to 5, or P, A, B, H, T (where those letters are); C is the next ink.
    pub fn key(&self, k: &Key) -> Option<Sign> {
        const P: u32 = 25;
        const A: u32 = 30;
        const B: u32 = 48;
        const C: u32 = 46;
        const T: u32 = 20;
        match k.code {
            T => Some(Sign::Text),
            C => Some(Sign::Ink((self.ink + 1) % INKS.len())),
            P => Some(Sign::Tool(Tool::Pencil)),
            A => Some(Sign::Tool(Tool::Arrow)),
            B => Some(Sign::Tool(Tool::Box)),
            crate::view::keys::H => Some(Sign::Tool(Tool::Hide)),
            _ => k.ch.and_then(|c| c.to_digit(10)).and_then(|n| SIGNS[..=TOOLS.len()].get(n.wrapping_sub(1) as usize)).copied(),
        }
    }

    /// All of the words, or those that are chosen once more. False: that key
    /// is none of the text tool's.
    pub fn first(&mut self, k: &Key) -> bool {
        const A: u32 = 30;
        const C: u32 = 46;
        match k.code {
            _ if !self.says.on || !k.ctrl => false,
            A => {
                self.says.all();
                true
            }
            C => self.says.copy(),
            _ => false,
        }
    }

    /// So many of the screenshot's pixels.
    fn near(&self) -> f32 {
        NEAR * self.k / self.zoom().0
    }

    fn code_at(&self, at: (f32, f32)) -> Option<usize> {
        self.says.code_at(self.pixel(at))
    }

    /// The pointer is there and has hold of nothing; None: it is elsewhere.
    pub fn hover(&mut self, at: Option<(f32, f32)>) {
        let over = at.and_then(|at| self.code_at(at));
        self.says.hover(over);
    }

    /// The button is down on it, there.
    pub fn press(&mut self, at: (f32, f32)) {
        match self.code_at(at) {
            // (It may be the first of a line all the same.)
            Some(i) => self.says.down = Some((i, at)),
            None => self.begin(at),
        }
    }

    fn begin(&mut self, at: (f32, f32)) {
        if self.says.on {
            return self.says.press(self.pixel(at), self.near());
        }
        let m = Mark { tool: self.tool, ink: self.ink, wide: ink::width(self.size, self.k), at: vec![self.pixel(at)] };
        self.touch(None, Some(&m));
        self.live = Some(m);
    }

    /// The pointer pulls it there. False: it has hold of nothing.
    pub fn pull(&mut self, at: (f32, f32)) -> bool {
        if let Some((_, from)) = self.says.down {
            if (at.0 - from.0).hypot(at.1 - from.1) <= NEAR * self.k {
                return true;
            }
            self.says.down = None;
            self.says.hover(None);
            self.begin(from);
        }
        if self.says.pull(self.pixel(at), self.near()) {
            return true;
        }
        let Some(mut m) = self.live.take() else { return false };
        let was = m.clone();
        m.go(self.pixel(at));
        self.touch(Some(&was), Some(&m));
        self.live = Some(m);
        true
    }

    /// The pointer has hold of something of it.
    pub fn held(&self) -> bool {
        self.live.is_some()
    }

    /// The mark in the making is one. Or a code was clicked, or words were
    /// chosen.
    pub fn settle(&mut self) {
        self.says.follow();
        self.says.settle();
        if let Some(m) = self.live.take() {
            if m.any() {
                self.steps.add(m);
                self.says.sift(self.steps.made());
            } else {
                self.touch(Some(&m), None);
            }
        }
    }

    /// It is not as it came.
    pub fn marked(&self) -> bool {
        self.held() || self.steps.made() != self.before.made()
    }

    /// Whether there is something to undo, and to do again.
    pub fn undoes(&self) -> (bool, bool) {
        (self.held() || !self.steps.made().is_empty(), self.steps.more())
    }

    pub fn undo(&mut self) {
        if let Some(m) = self.live.take().or_else(|| self.steps.undo().cloned()) {
            self.touch(Some(&m), None);
            self.says.sift(self.steps.made());
        }
    }

    pub fn redo(&mut self) {
        if self.live.is_none() {
            if let Some(m) = self.steps.redo().cloned() {
                self.touch(None, Some(&m));
                self.says.sift(self.steps.made());
            }
        }
    }

    /// As it came. (What was drawn can be had back.)
    pub fn forget(&mut self) -> Made {
        self.says.down = None;
        self.settle();
        self.steps.back_to(&self.before);
        Made::Same
    }

    /// What has become of it.
    pub fn make(&mut self) -> Made {
        self.says.down = None;
        self.settle();
        if self.steps.made() == self.before.made() {
            return Made::Same;
        }
        match self.develop() {
            Some(_) if self.steps.made().is_empty() => Made::Bare,
            Some(px) => Made::Marked(px, self.size),
            None => Made::Same,
        }
    }

    /// The print's photo of that, if it is another.
    pub fn photo(&self, made: &Made, size: (u32, u32)) -> Option<Pixmap> {
        match made {
            Made::Same | Made::Film(_) => None,
            Made::Bare => self.develop().map(|px| shrink(&px, self.size, size)),
            Made::Marked(px, of) => Some(shrink(px, *of, size)),
        }
    }

    /// All of it, marked, in the screenshot's own pixels.
    pub fn develop(&self) -> Option<Vec<u8>> {
        let raw = self.raw.as_ref()?;
        Some(develop(&paper(raw), self.steps.made(), [0, 0, self.size.0 as i32, self.size.1 as i32]))
    }

    // ---- How it is seen ----

    fn zoom(&self) -> (f32, f32) {
        (self.shown.0 as f32 / self.size.0 as f32, self.shown.1 as f32 / self.size.1 as f32)
    }

    /// The screenshot's pixel there; one on its edge if that is outside.
    fn pixel(&self, (x, y): (f32, f32)) -> (f32, f32) {
        let ((w, h), z) = ((self.size.0 as f32, self.size.1 as f32), self.zoom());
        ((x / z.0).clamp(0.0, w), (y / z.1).clamp(0.0, h))
    }

    /// Of the tiles, which this part of the screenshot is in.
    fn stale(&mut self, p: Part) {
        let (w, h) = self.shown;
        let z = self.zoom();
        let cols = (w + TILE - 1) / TILE;
        // (One more all round: a fitted picture's pixel is a mean of several.)
        let on = |v: i32, by: i32, z: f32, most: i32| ((((v + by) as f32 * z) as i32 + by).clamp(0, most - 1)) / TILE;
        if p[2] <= 0 || p[3] <= 0 || p[0] >= self.size.0 as i32 || p[1] >= self.size.1 as i32 {
            return;
        }
        for r in on(p[1], -1, z.1, h)..=on(p[3], 1, z.1, h) {
            for c in on(p[0], -1, z.0, w)..=on(p[2], 1, z.0, w) {
                if let Some(t) = self.tiles[(r * cols + c) as usize].take() {
                    t.forget();
                }
            }
        }
    }

    fn touch(&mut self, was: Option<&Mark>, now: Option<&Mark>) {
        // (Nothing of it is baked before it is there.)
        let Some(raw) = self.raw.clone() else { return };
        let p = paper(&raw);
        for part in changed(was, now, &p) {
            self.stale(part);
        }
    }

    /// Makes the tiles that are missing.
    fn bake(&mut self) {
        let Some(raw) = &self.raw else { return };
        let p = paper(raw);
        let (w, h) = self.shown;
        let cols = (w + TILE - 1) / TILE;
        let mut marks = self.steps.made();
        let with: Vec<Mark>;
        if let Some(m) = &self.live {
            with = marks.iter().chain([m]).cloned().collect();
            marks = &with;
        }
        for (i, t) in self.tiles.iter_mut().enumerate().filter(|t| t.1.is_none()) {
            let (x, y) = (i as i32 % cols * TILE, i as i32 / cols * TILE);
            *t = tile(&p, marks, (w, h), [x, y, (x + TILE).min(w), (y + TILE).min(h)]).map(Pic::new);
        }
    }

    /// At `at`, in the canvas's pixels. `still`: it has not moved yet, and
    /// what it is drawn over shows the same.
    /// `says`: how much of what it says is seen over it.
    pub fn draw(&mut self, cv: &mut Canvas, at: Rect, a: f32, still: bool, says: Option<(f32, &mut Text)>, now: Instant) {
        if let Some(w) = &self.whole {
            let (sx, sy) = ((at[2] - at[0]) / self.size.0 as f32, (at[3] - at[1]) / self.size.1 as f32);
            // (Whole steps stay whole ones, where they are.)
            let quality = if still { FilterQuality::Nearest } else { FilterQuality::Bilinear };
            return cv.draw_image(0, 0, w, &PixmapPaint { opacity: a, quality, ..Default::default() }, Transform::from_row(sx, 0.0, 0.0, sy, at[0], at[1]));
        }
        self.bake();
        let (x0, y0) = (at[0].round() as i32, at[1].round() as i32);
        let cols = (self.shown.0 + TILE - 1) / TILE;
        for (i, tile) in self.tiles.iter().enumerate().filter_map(|(i, t)| Some((i as i32, t.as_ref()?))) {
            let (x, y) = (x0 + i % cols * TILE, y0 + i / cols * TILE);
            cv.draw_part(tile, x, y, [x, y, x + tile.width() as i32, y + tile.height() as i32], a);
        }
        if let Some((a, text)) = says {
            self.says.draw(cv, text, at, self.size, self.k, a, now);
        }
    }
}

/// Done: the marked picture is what one pastes now, and what the print is of.
pub fn give(app: &mut App, made: Made) {
    match made {
        Made::Same | Made::Film(_) => {}
        Made::Bare => app.png = app.negative.clone().map(Goods::Picture),
        Made::Marked(px, size) => app.png = Some(Goods::Picture(encode(Arc::new(px), size))),
    }
    if let Some(Goods::Picture(png)) = app.png.clone() {
        app.copy_picture(png);
        app.flush();
    }
}

fn paper(raw: &Raw) -> Paper<'_> {
    Paper { px: &raw.0, w: raw.1 .0 as i32, h: raw.1 .1 as i32 }
}

/// `part` of the picture as it is seen, `shown` large.
fn tile(p: &Paper, marks: &[Mark], shown: (i32, i32), part: Part) -> Option<Pixmap> {
    let (w, h) = ((part[2] - part[0]) as u32, (part[3] - part[1]) as u32);
    let size = tiny_skia::IntSize::from_wh(w, h)?;
    if shown == (p.w, p.h) {
        return Pixmap::from_vec(develop(p, marks, part), size);
    }
    // Pixel i of n is this much of the `of` there are.
    let span = |i: i32, n: i32, of: i32| {
        let a = (i as i64 * of as i64 / n as i64) as i32;
        let b = (((i as i64 + 1) * of as i64 + n as i64 - 1) / n as i64) as i32;
        (a, if n >= of { a + 1 } else { b.clamp(a + 1, of) })
    };
    let xs: Vec<_> = (part[0]..part[2]).map(|x| span(x, shown.0, p.w)).collect();
    let ys: Vec<_> = (part[1]..part[3]).map(|y| span(y, shown.1, p.h)).collect();
    let from = [xs.first()?.0, ys.first()?.0, xs.last()?.1, ys.last()?.1];
    let px = develop(p, marks, from);
    let line = (from[2] - from[0]) as usize * 4;
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for &(y0, y1) in &ys {
        for &(x0, x1) in &xs {
            let mut c = [0u32; 3];
            for y in y0..y1 {
                for q in px[(y - from[1]) as usize * line + (x0 - from[0]) as usize * 4..][..(x1 - x0) as usize * 4].chunks_exact(4) {
                    (0..3).for_each(|i| c[i] += q[i] as u32);
                }
            }
            let n = ((x1 - x0) * (y1 - y0)) as u32;
            out.extend_from_slice(&[((c[0] + n / 2) / n) as u8, ((c[1] + n / 2) / n) as u8, ((c[2] + n / 2) / n) as u8, 255]);
        }
    }
    Pixmap::from_vec(out, size)
}
