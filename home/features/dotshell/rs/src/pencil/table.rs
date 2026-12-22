// The table a print lies on while it is marked: the middle of its screen, the
// desktop dim under the lattice, one row of signs under the picture.
//
// The picture is laid out in tiles, each the marked screenshot's own pixels
// (ink.rs) at the size it is seen; a line that grows has the few tiles it
// runs through made again, and nothing else. Where the compositor scales the
// screen the surface has the screen's pixels all the same, so a screenshot is
// as sharp as it was.
use super::ink::{self, develop, Mark, Paper, Part, Roll, Tool, INKS, TOOLS};
use super::signs;
use crate::contact::{lattice, Ask, Rect};
use crate::gfx::{Canvas, Pic};
use crate::osd::paint::Masks;
use crate::theme::*;
use crate::ui::draw::fill_rect;
use crate::ui::flow::{Curve, Glide};
use crate::ui::{rrect, rrect_border};
use crate::view::{keys, Cx, Key, Out, Pointer, Spec, View, BTN_LEFT};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;
use tiny_skia::{FilterQuality, Pixmap, PixmapPaint, Transform};

/// What the picture leaves free of the screen: at the sides, over it (the
/// bar's height and a little), and under it for the signs.
const SIDE: f32 = 32.0;
const OVER: f32 = 48.0;
const UNDER: f32 = 76.0;
/// One that is smaller than this once enlarged is enlarged, in whole steps
/// and three times at most.
const SMALL: (f32, f32) = (760.0, 480.0);
/// The row of signs: how high, how far under the picture.
const ROW: f32 = 43.0;
const GAP: f32 = 14.0;
/// Beside a sign, and between two kinds of them.
const PAD: f32 = 9.0;
const SPACE: f32 = 12.0;
const TILE: i32 = 128;
/// How dark the desktop gets.
const DIM: f32 = 0.5;
const VEIL: u64 = 200;
/// From where the box was drawn to the middle.
const SLIDE: u64 = 240;
/// A press this near the picture (in the shell's pixels) is one on it.
const NEAR: f32 = 10.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sign {
    Tool(Tool),
    Ink(usize),
    Undo,
    Redo,
    Away,
    Done,
}

const SIGNS: [Sign; 11] = [
    Sign::Tool(TOOLS[0]),
    Sign::Tool(TOOLS[1]),
    Sign::Tool(TOOLS[2]),
    Sign::Tool(TOOLS[3]),
    Sign::Ink(0),
    Sign::Ink(1),
    Sign::Ink(2),
    Sign::Undo,
    Sign::Redo,
    Sign::Away,
    Sign::Done,
];

impl Sign {
    fn rows(self, chosen: bool) -> &'static [&'static str] {
        match self {
            Sign::Tool(Tool::Pencil) => signs::PENCIL,
            Sign::Tool(Tool::Arrow) => signs::ARROW,
            Sign::Tool(Tool::Box) => signs::BOX,
            Sign::Tool(Tool::Hide) => signs::HIDE,
            Sign::Ink(_) if chosen => signs::INK,
            Sign::Ink(_) => signs::DOT,
            Sign::Undo => signs::UNDO,
            Sign::Redo => signs::REDO,
            Sign::Away => signs::AWAY,
            Sign::Done => signs::DONE,
        }
    }

    /// The room it has, whichever way it looks.
    fn wide(self) -> f32 {
        signs::wide(self.rows(true)) + 2.0 * PAD
    }

    /// The first of its kind.
    fn begins(self) -> bool {
        matches!(self, Sign::Ink(0) | Sign::Undo | Sign::Away)
    }

    pub fn name(self) -> String {
        format!("{self:?}").to_lowercase()
    }
}

/// The screenshot's pixels.
pub type Raw = (Arc<Vec<u8>>, (u32, u32));

pub struct Table {
    /// Its screen's pixels to one of the shell's.
    k: f32,
    above: bool,
    size: (u32, u32),
    /// Where the picture lies, in the screen's pixels.
    lies: Part,
    raw: Option<Raw>,
    pub roll: Roll,
    /// What was on it as it came.
    before: Roll,
    live: Option<Mark>,
    pub tool: Tool,
    pub ink: usize,
    tiles: Vec<Option<Pic>>,
    /// The desktop's dimming; the lattice, and what else was over a frozen
    /// screen; and there is still the box's hole in it.
    veil: Glide,
    dots: Glide,
    rest: Glide,
    hole: bool,
    /// It comes from where the box was, not from its corner; and all of it
    /// in one piece, for as long as it changes size on the way.
    from: Option<(Rect, Glide)>,
    whole: Option<Pic>,
    /// It has the keyboard and the pointer.
    pub open: bool,
    /// It has been seen: what it takes over from has gone.
    pub seen: bool,
    over: Option<Sign>,
    down: Option<Sign>,
    /// The pointer is over the picture.
    on: bool,
    /// When the pointer moved that the next frame shows (DOTSHELL_TRACE).
    pub moved: Option<Instant>,
}

/// How large a picture is on the table, and how many times itself.
fn fit((w, h): (u32, u32), (sw, sh): (f32, f32), k: f32) -> (i32, i32) {
    let (w, h) = (w as f32, h as f32);
    let (aw, ah) = ((sw - 2.0 * SIDE) * k, (sh - OVER - UNDER) * k);
    if w > aw || h > ah {
        let f = (aw / w).min(ah / h);
        return ((w * f).round().max(1.0) as i32, (h * f).round().max(1.0) as i32);
    }
    let most = (SMALL.0.min(aw / k) * k / w).min(SMALL.1.min(ah / k) * k / h);
    let n = most.floor().clamp(1.0, 3.0);
    ((w * n) as i32, (h * n) as i32)
}

impl Table {
    /// For a picture of this many pixels, `k` to one of the shell's, on a
    /// screen `screen` large. `from`: it lies there now.
    pub fn new(screen: (f32, f32), size: (u32, u32), k: f32, above: bool, roll: Roll, from: Option<Rect>) -> Table {
        let (w, h) = fit(size, screen, k);
        let x = ((screen.0 * k - w as f32) / 2.0).floor() as i32;
        let y = (OVER * k + ((screen.1 - OVER - UNDER) * k - h as f32) / 2.0).floor() as i32;
        let tiles = ((w + TILE - 1) / TILE * ((h + TILE - 1) / TILE)) as usize;
        Table {
            k,
            above,
            size,
            lies: [x, y, x + w, y + h],
            raw: None,
            before: roll.clone(),
            roll,
            live: None,
            tool: Tool::Pencil,
            ink: 0,
            tiles: vec![None; tiles],
            veil: Glide::still(0.0),
            dots: Glide::still(if from.is_some() { 1.0 } else { 0.0 }),
            rest: Glide::still(1.0),
            hole: from.is_some(),
            from: from.map(|r| (r, Glide::still(0.0))),
            whole: None,
            open: true,
            seen: false,
            over: None,
            down: None,
            on: false,
            moved: None,
        }
    }

    /// Where it lies, as the shell counts.
    pub fn place(&self) -> Rect {
        self.lies.map(|v| v as f32 / self.k)
    }

    /// Where it is now: there, or on its way.
    pub fn is_at(&self, now: Instant) -> Rect {
        self.from.as_ref().map_or(self.place(), |f| self.is_at_of(f, now))
    }

    fn is_at_of(&self, (from, g): &(Rect, Glide), now: Instant) -> Rect {
        let (to, e) = (self.place(), g.get(now));
        std::array::from_fn(|i| from[i] + (to[i] - from[i]) * e)
    }

    /// The screenshot is there.
    pub fn lay(&mut self, raw: Raw) {
        if raw.1 != self.size {
            return;
        }
        let (at, to) = (self.from.as_ref().map(|f| f.0), self.place());
        if at.is_some_and(|a| (a[2] - a[0] - to[2] + to[0]).abs() > 0.01) {
            let all = [0, 0, raw.1 .0 as i32, raw.1 .1 as i32];
            let px = develop(&paper(&raw), self.roll.shown(), all);
            self.whole = tiny_skia::IntSize::from_wh(raw.1 .0, raw.1 .1).and_then(|s| Pixmap::from_vec(px, s)).map(Pic::new);
        }
        self.raw = Some(raw);
    }

    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    pub fn laid(&self) -> bool {
        self.raw.is_some()
    }

    /// Its first frame has been on screen: it comes up.
    pub fn comes(&mut self, now: Instant) {
        self.seen = true;
        if self.open {
            self.veil.toward(1.0, now, VEIL);
            self.dots.toward(1.0, now, VEIL);
            self.rest.toward(0.0, now, VEIL / 2);
        }
        if let Some((_, g)) = self.from.as_mut().filter(|_| self.open) {
            g.go(1.0, now, 0, SLIDE, Curve::Out);
        }
    }

    /// Nothing more is drawn on it, and it goes.
    pub fn shut(&mut self, now: Instant) {
        self.open = false;
        // (On its way still: it flies from where it is.)
        self.from = self.from.take().filter(|f| f.1.get(now) < 1.0).map(|f| (self.is_at_of(&f, now), Glide::still(0.0)));
        for g in [&mut self.veil, &mut self.dots, &mut self.rest] {
            g.toward(0.0, now, VEIL);
        }
        (self.over, self.down, self.on) = (None, None, false);
    }

    /// The mark in the making is one.
    pub fn settle(&mut self) {
        if let Some(m) = self.live.take() {
            if m.any() {
                self.roll.add(m);
            } else {
                self.touch(Some(&m), None);
            }
        }
    }

    /// Something was drawn or undone since it came.
    pub fn changed(&self) -> bool {
        self.roll.shown() != self.before.shown()
    }

    /// As it came. (What was drawn can be had back.)
    pub fn forget(&mut self) {
        self.settle();
        self.roll.back_to(&self.before);
    }

    /// All of it, marked, in the screenshot's own pixels.
    pub fn develop(&self) -> Option<Vec<u8>> {
        let raw = self.raw.as_ref()?;
        Some(develop(&paper(raw), self.roll.shown(), [0, 0, self.size.0 as i32, self.size.1 as i32]))
    }

    fn zoom(&self) -> (f32, f32) {
        ((self.lies[2] - self.lies[0]) as f32 / self.size.0 as f32, (self.lies[3] - self.lies[1]) as f32 / self.size.1 as f32)
    }

    /// The screenshot's pixel at a place on the surface.
    fn pixel(&self, x: f32, y: f32) -> (f32, f32) {
        let z = self.zoom();
        ((x * self.k - self.lies[0] as f32) / z.0, (y * self.k - self.lies[1] as f32) / z.1)
    }

    fn within(&self, (x, y): (f32, f32)) -> (f32, f32) {
        (x.clamp(0.0, self.size.0 as f32), y.clamp(0.0, self.size.1 as f32))
    }

    /// Of the tiles, which this part of the screenshot is in.
    fn stale(&mut self, p: Part) {
        let (z, (w, h)) = (self.zoom(), (self.lies[2] - self.lies[0], self.lies[3] - self.lies[1]));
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
        let p = Paper { px: &[], w: self.size.0 as i32, h: self.size.1 as i32 };
        for part in ink::changed(was, now, &p) {
            self.stale(part);
        }
    }

    pub fn undo(&mut self) {
        if let Some(m) = self.live.take() {
            return self.touch(Some(&m), None);
        }
        if let Some(m) = self.roll.undo().cloned() {
            self.touch(Some(&m), None);
        }
    }

    pub fn redo(&mut self) {
        if self.live.is_none() {
            if let Some(m) = self.roll.redo().cloned() {
                self.touch(None, Some(&m));
            }
        }
    }

    fn begin(&mut self, at: (f32, f32)) {
        let m = Mark { tool: self.tool, ink: self.ink, wide: ink::width(self.size, self.k), at: vec![self.within(at)] };
        self.touch(None, Some(&m));
        self.live = Some(m);
    }

    fn draw_to(&mut self, at: (f32, f32)) {
        let at = self.within(at);
        let Some(mut m) = self.live.take() else { return };
        let was = m.clone();
        m.go(at);
        self.touch(Some(&was), Some(&m));
        self.live = Some(m);
    }

    /// Makes the tiles that are missing.
    fn bake(&mut self) {
        let Some(raw) = &self.raw else { return };
        let p = paper(raw);
        let (w, h) = (self.lies[2] - self.lies[0], self.lies[3] - self.lies[1]);
        let cols = (w + TILE - 1) / TILE;
        let mut marks = self.roll.shown();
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

    /// The row of signs: its plate, and each one's place.
    fn row(&self, screen: (f32, f32)) -> (Rect, Vec<(Sign, Rect)>) {
        let all: f32 = SIGNS.iter().map(|s| s.wide() + if s.begins() { SPACE } else { 0.0 }).sum::<f32>() + 8.0;
        let at = self.place();
        let x0 = ((at[0] + at[2] - all) / 2.0).clamp(4.0, (screen.0 - all - 4.0).max(4.0)).floor();
        let y = (at[3] + GAP).min(screen.1 - ROW - 4.0).floor();
        let mut x = x0 + 4.0;
        let signs = SIGNS.map(|s| {
            x += if s.begins() { SPACE } else { 0.0 };
            let r = [x, y, x + s.wide(), y + ROW];
            x = r[2];
            (s, r)
        });
        ([x0, y, x0 + all, y + ROW], signs.to_vec())
    }

    fn sign_at(&self, screen: (f32, f32), x: f32, y: f32) -> Option<Sign> {
        self.row(screen).1.into_iter().find(|(_, r)| x >= r[0] && x < r[2] && y >= r[1] && y < r[3]).map(|s| s.0)
    }

    fn does(&mut self, s: Sign) -> Option<Ask> {
        match s {
            Sign::Tool(t) => self.tool = t,
            Sign::Ink(i) => self.ink = i,
            Sign::Undo => self.undo(),
            Sign::Redo => self.redo(),
            Sign::Away => return Some(Ask::Back),
            Sign::Done => return Some(Ask::Done),
        }
        None
    }

    fn busy(&self, now: Instant) -> bool {
        self.veil.busy(now) || self.dots.busy(now) || self.rest.busy(now) || self.from.as_ref().is_some_and(|f| f.1.busy(now))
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

pub struct TableView {
    mask: Masks,
    above: bool,
    k: f32,
    keyed: bool,
    cross: bool,
    hand: bool,
    busy: bool,
    /// The desktop's dimming with all of the lattice, kept.
    ground: Option<(Rc<Canvas>, Canvas)>,
    hits: Vec<crate::ui::Hit>,
    trace: bool,
}

impl TableView {
    pub fn new(t: &Table) -> TableView {
        TableView { mask: Masks::new(6), above: t.above, k: t.k, keyed: t.open, cross: false, hand: false, busy: true, ground: None, hits: vec![], trace: std::env::var_os("DOTSHELL_TRACE").is_some() }
    }

    /// What lies under the picture, as the shell counts.
    fn under(&mut self, cx: &mut Cx, cv: &mut Canvas) {
        let now = cx.now;
        let (w, h) = (cv.width(), cv.height());
        let (Some(p), Some(t)) = (cx.st.contact.print.as_ref(), cx.st.pencil.as_mut()) else { return };
        let stays = 1.0 - p.dust(now);
        let v = t.veil.get(now) * stays;
        let whole = [0, 0, w as i32, h as i32];
        t.hole &= v < 1.0;
        // Out of a frozen screen: its lattice is there from the start, but
        // for the box.
        if t.hole && v < 1.0 {
            fill_rect(cv, 0.0, 0.0, w as f32, h as f32, CRUST.a(DIM * v));
            if let (Some(d), Some(r)) = (&p.scrim.dots, p.scrim.hole) {
                let clip = [r[0].floor() as i32, r[1].floor() as i32, r[2].ceil() as i32, r[3].ceil() as i32];
                cv.draw_canvas_clipped(d, &PixmapPaint { opacity: v, ..Default::default() }, Transform::identity(), clip);
            }
            p.scrim.draw_to(cv, &self.mask, t.dots.get(now) * stays, t.rest.get(now) * stays);
        } else if v > 0.0 {
            if self.ground.as_ref().is_none_or(|g| (g.0.width(), g.0.height()) != (w, h)) {
                let dots = p.scrim.dots.clone().filter(|d| (d.width(), d.height()) == (w, h)).or_else(|| lattice(w, h));
                if let (Some(dots), Some(mut g)) = (dots, Canvas::new(w, h)) {
                    fill_rect(&mut g, 0.0, 0.0, w as f32, h as f32, CRUST.a(DIM));
                    g.draw_canvas_clipped(&dots, &PixmapPaint::default(), Transform::identity(), whole);
                    self.ground = Some((dots, g));
                }
            }
            if let Some((_, g)) = &self.ground {
                cv.draw_canvas_clipped(g, &PixmapPaint { opacity: v, ..Default::default() }, Transform::identity(), whole);
            }
        }
        // (Until the table is seen the print is still in its corner.)
        if t.seen || t.hole {
            p.draw(cv, &self.mask, now, (0.0, 0.0));
        }
        self.hits.clear();
        if v <= 0.0 {
            return;
        }
        let ([x, y, r, b], signs) = t.row((w as f32, h as f32));
        rrect(cv, x, y, r - x, b - y, 12.0, CRUST.a(0.94 * v));
        rrect_border(cv, x, y, r - x, b - y, 12.0, SURFACE0.a(v));
        for (s, at) in signs {
            let (over, chosen) = (t.over == Some(s), s == Sign::Tool(t.tool) || s == Sign::Ink(t.ink));
            let ink = INKS[t.ink];
            let c = match s {
                Sign::Tool(Tool::Hide) if chosen => TEXT,
                Sign::Tool(_) if chosen => ink,
                Sign::Ink(i) => INKS[i],
                Sign::Undo if t.roll.shown().is_empty() && t.live.is_none() => SURFACE2.a(0.6),
                Sign::Redo if !t.roll.more() => SURFACE2.a(0.6),
                Sign::Done if over => GREEN,
                _ if over => TEXT,
                _ => OVERLAY1,
            };
            let (x, y, w, h) = (at[0], at[1], at[2] - at[0], at[3] - at[1]);
            if chosen && matches!(s, Sign::Tool(_)) || over && !matches!(s, Sign::Ink(_)) {
                rrect(cv, x + 2.0, y + 4.0, w - 4.0, h - 8.0, 8.0, SURFACE0.a(v * if chosen { 1.0 } else { 0.6 }));
            }
            signs::draw(cv, s.rows(chosen), (x, y, w, h), c.a(c.3 * v));
            self.hits.push(crate::ui::Hit { x, y, w, h, id: s.name() });
        }
    }

    /// The picture, in the screen's pixels.
    fn picture(&mut self, cx: &mut Cx, cv: &mut Canvas) {
        let now = cx.now;
        let (Some(p), Some(t)) = (cx.st.contact.print.as_ref(), cx.st.pencil.as_mut()) else { return };
        let a = (1.0 - p.gone(now)) * (1.0 - p.dust(now) * 2.5).max(0.0);
        if a <= 0.0 || !t.laid() || !(t.seen || t.hole) {
            return;
        }
        if t.from.as_ref().is_some_and(|f| f.1.end() == 1.0 && !f.1.busy(now)) {
            (t.from, t.whole) = (None, None);
        }
        let at = t.is_at(now).map(|v| v * t.k);
        // An edge round it, or a dark one has none on a dark desktop.
        let (e, v) = (t.k.round().max(1.0), a * t.veil.get(now));
        let [x, y, r, b] = at.map(f32::round);
        for (x, y, w, h) in [(x - e, y - e, r - x + 2.0 * e, e), (x - e, b, r - x + 2.0 * e, e), (x - e, y, e, b - y), (r, y, e, b - y)] {
            fill_rect(cv, x, y, w, h, SURFACE2.a(v));
        }
        if let Some(w) = &t.whole {
            let (sx, sy) = ((at[2] - at[0]) / t.size.0 as f32, (at[3] - at[1]) / t.size.1 as f32);
            // (Whole steps stay whole ones, where they are.)
            let quality = if t.seen { FilterQuality::Bilinear } else { FilterQuality::Nearest };
            cv.draw_image(0, 0, w, &PixmapPaint { opacity: a, quality, ..Default::default() }, Transform::from_row(sx, 0.0, 0.0, sy, at[0], at[1]));
            return;
        }
        t.bake();
        let (x0, y0) = (at[0].round() as i32, at[1].round() as i32);
        let cols = (t.lies[2] - t.lies[0] + TILE - 1) / TILE;
        for (i, tile) in t.tiles.iter().enumerate().filter_map(|(i, t)| Some((i as i32, t.as_ref()?))) {
            let (x, y) = (x0 + i % cols * TILE, y0 + i / cols * TILE);
            cv.draw_part(tile, x, y, [x, y, x + tile.width() as i32, y + tile.height() as i32], a);
        }
    }
}

impl View for TableView {
    fn spec(&self) -> Spec {
        Spec {
            // (As the print's: under the toasts and the volume.)
            layer: if self.above { Layer::Overlay } else { Layer::Top },
            anchor: Anchor::all(),
            exclusive: -1,
            keyboard: if self.keyed { KeyboardInteractivity::Exclusive } else { KeyboardInteractivity::None },
            namespace: "dotshell-bench",
            margin: (0, 0, 0, 0),
        }
    }

    fn size(&mut self, cx: &mut Cx) -> (u32, u32) {
        self.keyed = cx.st.pencil.as_ref().is_some_and(|t| t.open);
        (0, 0)
    }

    fn density(&self) -> f32 {
        self.k
    }

    fn draw(&mut self, cx: &mut Cx, cv: &mut Canvas) {
        let now = cx.now;
        if self.k == 1.0 {
            self.under(cx, cv);
        } else if let Some(mut c) = Canvas::new((cv.width() as f32 / self.k).round() as u32, (cv.height() as f32 / self.k).round() as u32) {
            self.under(cx, &mut c);
            let t = Transform::from_scale(cv.width() as f32 / c.width() as f32, cv.height() as f32 / c.height() as f32);
            cv.draw_canvas(0, 0, &c, &PixmapPaint { quality: FilterQuality::Bilinear, ..Default::default() }, t);
        }
        self.picture(cx, cv);
        let busy = cx.st.pencil.as_ref().is_some_and(|t| t.busy(now)) || cx.st.contact.print.as_ref().is_some_and(|p| p.busy(now));
        // (While a line grows it is drawn once for every frame of the
        // screen, with the pointer where it is by then.)
        let grows = cx.st.pencil.as_mut().and_then(|t| t.moved.take());
        if let Some(at) = grows.filter(|_| self.trace) {
            eprintln!("pencil: drawn {:.2} ms after the pointer moved, in {:.2} ms", at.elapsed().as_secs_f64() * 1000.0, now.elapsed().as_secs_f64() * 1000.0);
        }
        self.busy = busy || grows.is_some();
    }

    fn input(&self) -> Option<Vec<(i32, i32, i32, i32)>> {
        // (All of it, or nothing once it goes.)
        (!self.keyed).then(Vec::new)
    }

    fn animating(&self, _: Instant) -> bool {
        self.busy
    }

    fn cross(&self) -> bool {
        self.cross
    }

    fn clickable(&self, _: f32, _: f32) -> bool {
        self.hand
    }

    fn hits(&self) -> &[crate::ui::Hit] {
        &self.hits
    }

    fn pointer(&mut self, cx: &mut Cx, ev: &Pointer) {
        let screen = (cx.screen_w, cx.screen_h);
        let ready = cx.st.contact.print.as_ref().is_some_and(|p| p.t(cx.now) <= 0.0);
        let Some(t) = cx.st.pencil.as_mut().filter(|t| t.open) else { return };
        let ready = ready && t.laid() && t.from.is_none();
        match *ev {
            Pointer::Enter(x, y) | Pointer::Motion(x, y) => {
                let at = t.pixel(x, y);
                t.on = t.within(at) == at;
                if t.live.is_some() {
                    t.moved.get_or_insert(cx.now);
                    t.draw_to(at);
                } else {
                    t.over = t.sign_at(screen, x, y);
                }
            }
            Pointer::Leave => (t.over, t.down, t.on) = (None, None, false),
            Pointer::Press { x, y, button: BTN_LEFT } => {
                t.down = t.sign_at(screen, x, y);
                let (at, z) = (t.pixel(x, y), t.zoom());
                let near = t.within(at);
                let far = ((at.0 - near.0) * z.0).abs().max(((at.1 - near.1) * z.1).abs()) / t.k;
                if t.down.is_none() && ready && far <= NEAR {
                    t.begin(at);
                }
            }
            Pointer::Release { x, y, button: BTN_LEFT } => {
                if t.live.is_some() {
                    let at = t.pixel(x, y);
                    t.draw_to(at);
                    t.settle();
                } else if let Some(s) = t.down.take().filter(|s| t.sign_at(screen, x, y) == Some(*s)) {
                    cx.out.extend(t.does(s).map(Out::Contact));
                }
            }
            // Any other button calls it off, as with the lattice.
            Pointer::Press { .. } => cx.out.push(Out::Contact(Ask::Back)),
            _ => {}
        }
        self.cross = t.live.is_some() || t.on && t.over.is_none();
        self.hand = t.over.is_some();
    }

    fn key(&mut self, cx: &mut Cx, k: &Key) {
        let Some(t) = cx.st.pencil.as_mut().filter(|t| t.open) else { return };
        // (In the letters' places: 1 to 4, or P, A, B, H.)
        const P: u32 = 25;
        const A: u32 = 30;
        const B: u32 = 48;
        const C: u32 = 46;
        const Y: u32 = 21;
        const Z: u32 = 44;
        let sign = match (k.ctrl, k.code) {
            _ if k.alt || k.logo => None,
            (false, keys::ESC) => Some(Sign::Away),
            (_, keys::ENTER | keys::KPENTER) | (true, C) => Some(Sign::Done),
            (true, Z) => Some(if k.shift { Sign::Redo } else { Sign::Undo }),
            (true, Y) => Some(Sign::Redo),
            (false, C) => Some(Sign::Ink((t.ink + 1) % INKS.len())),
            (false, P) => Some(Sign::Tool(Tool::Pencil)),
            (false, A) => Some(Sign::Tool(Tool::Arrow)),
            (false, B) => Some(Sign::Tool(Tool::Box)),
            (false, keys::H) => Some(Sign::Tool(Tool::Hide)),
            (false, _) => k.ch.and_then(|c| c.to_digit(10)).and_then(|n| TOOLS.get(n.wrapping_sub(1) as usize)).map(|t| Sign::Tool(*t)),
            _ => None,
        };
        if let Some(s) = sign {
            cx.out.extend(t.does(s).map(Out::Contact));
        }
    }
}
