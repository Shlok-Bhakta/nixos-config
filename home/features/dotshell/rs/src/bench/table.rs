// The bench: where a print is worked on. The middle of its screen, the desktop
// dim under the lattice, and one row of signs under what lies there: first
// that one's own tools, then undo and redo, and away and done.
//
// This is the place, whatever lies on it (on.rs: a screenshot and what is
// drawn on it, or a film and its pieces). That is asked for its signs, what
// they look like and do, and which keys they have; whether it needs room under
// it for something of its own; to take the pointer, in the screen's pixels
// from its corner; to undo and to do again; and to draw itself.
//
// Where the compositor scales the screen the surface has the screen's pixels
// all the same, so a screenshot is as sharp as it was.
use super::on::{self, On};
use super::signs;
use crate::hints::{self, Sheet, Tip};
use crate::contact::{lattice, Ask, Rect};
use crate::gfx::Canvas;
use crate::osd::paint::Masks;
use crate::theme::*;
use crate::ui::draw::fill_rect;
use crate::ui::flow::{Curve, Glide};
use crate::ui::{rrect, rrect_border};
use crate::view::{keys, Cx, Key, Out, Pointer, Spec, View, BTN_LEFT};
use smithay_client_toolkit::reexports::protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::Shape;
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::rc::Rc;
use std::time::Instant;
use tiny_skia::{FilterQuality, PixmapPaint, Transform};

/// What lies there leaves free of the screen: at the sides, over it (the
/// bar's height and a little), and under it for the signs.
const SIDE: f32 = 32.0;
const OVER: f32 = 48.0;
const UNDER: f32 = 90.0;
/// One that is smaller than this once enlarged is enlarged, in whole steps
/// and three times at most.
const SMALL: (f32, f32) = (760.0, 480.0);
/// The row of signs: how high, how far under the picture.
const ROW: f32 = 43.0;
const GAP: f32 = 14.0;
/// Beside a sign, and between two kinds of them.
const PAD: f32 = 9.0;
const SPACE: f32 = 12.0;
/// How dark the desktop gets.
const DIM: f32 = 0.5;
const VEIL: u64 = 200;
/// From where the box was drawn to the middle.
const SLIDE: u64 = 240;
/// A press this near the picture (in the shell's pixels) is one on it.
const NEAR: f32 = 10.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sign {
    /// Of what lies there.
    On(on::Sign),
    Undo,
    Redo,
    /// All of the keys.
    Keys,
    Away,
    Done,
}

impl Sign {
    fn rows(self, on: &On) -> &'static [&'static str] {
        match self {
            Sign::On(s) => on.rows(s),
            Sign::Undo => signs::UNDO,
            Sign::Redo => signs::REDO,
            Sign::Keys => signs::KEYS,
            Sign::Away => signs::AWAY,
            Sign::Done => signs::DONE,
        }
    }

    /// The room it has.
    fn wide(self, on: &On) -> f32 {
        let all = signs::wide(self.rows(on)) + 2.0 * PAD;
        if let Sign::On(s) = self { all * on.room(s) } else { all }
    }

    /// The first of its kind.
    fn begins(self) -> bool {
        match self {
            Sign::On(s) => s.begins(),
            s => matches!(s, Sign::Undo | Sign::Away),
        }
    }

    /// What it says when the pointer rests there, and the key for it.
    fn says(self, on: &On) -> (&'static str, &'static str) {
        let film = on.marks().is_none();
        match self {
            Sign::On(s) => on.says(s),
            Sign::Undo => ("Undo", "Ctrl+Z"),
            Sign::Redo => ("Redo", "Ctrl+Y"),
            Sign::Keys => ("All keys", "?"),
            // (With nothing done there is nothing to lose.)
            Sign::Away if on.marked() => ("Back, as it was", "Esc"),
            Sign::Away => ("Back", "Esc"),
            Sign::Done if !on.marked() => ("Done", "Enter"),
            Sign::Done if film => ("Save as a new film", "Enter"),
            Sign::Done => ("Copy it", "Enter"),
        }
    }

    pub fn name(self) -> String {
        match self {
            Sign::On(s) => s.name(),
            s => format!("{s:?}"),
        }
        .to_lowercase()
    }
}

pub struct Table {
    /// Its screen's pixels to one of the shell's.
    k: f32,
    above: bool,
    /// What it is laid by: the thing's pixels, the screen, and the room under
    /// it.
    by: ((u32, u32), (f32, f32), f32),
    /// Where it lies, in the screen's pixels.
    lies: [i32; 4],
    pub on: On,
    /// The desktop's dimming; the lattice, and what else was over a frozen
    /// screen; and there is still the box's hole in it.
    veil: Glide,
    dots: Glide,
    rest: Glide,
    hole: bool,
    /// It comes from where the box was, not from its corner.
    from: Option<(Rect, Glide)>,
    /// It has the keyboard and the pointer.
    pub open: bool,
    /// It has been seen: what it takes over from has gone.
    pub seen: bool,
    /// It has drawn all of it, and has been seen with that: until then the
    /// print stays in its corner as well, and nothing moves. (Its first real
    /// frame is a large one, and takes the laptop three of the screen's.)
    drawn: bool,
    rolls: bool,
    over: Option<Sign>,
    down: Option<Sign>,
    /// What the sign says that the pointer is at; and all of the keys.
    tip: Tip<Sign>,
    pub sheet: Option<Sheet>,
    /// The pointer is over what lies there.
    within: bool,
    /// When the pointer moved that the next frame shows (DOTSHELL_TRACE).
    pub moved: Option<Instant>,
}

/// How large something is on the table, and how many times itself.
/// (`foot`: it has something of its own under it.)
fn fit((w, h): (u32, u32), (sw, sh): (f32, f32), k: f32, foot: f32) -> (i32, i32) {
    let (w, h) = (w as f32, h as f32);
    let (aw, ah) = ((sw - 2.0 * SIDE) * k, (sh - OVER - UNDER - foot) * k);
    if w > aw || h > ah {
        let f = (aw / w).min(ah / h);
        return ((w * f).round().max(1.0) as i32, (h * f).round().max(1.0) as i32);
    }
    let most = (SMALL.0.min(aw / k) * k / w).min(SMALL.1.min(ah / k) * k / h);
    let n = most.floor().clamp(1.0, 3.0);
    ((w * n) as i32, (h * n) as i32)
}

/// And where that is.
fn lay(size: (u32, u32), screen: (f32, f32), k: f32, foot: f32) -> [i32; 4] {
    let (w, h) = fit(size, screen, k, foot);
    let x = ((screen.0 * k - w as f32) / 2.0).floor() as i32;
    let y = (OVER * k + ((screen.1 - OVER - UNDER - foot) * k - h as f32) / 2.0).floor() as i32;
    [x, y, x + w, y + h]
}

impl Table {
    /// For something of this many pixels, `k` to one of the shell's, on a
    /// screen `screen` large; `on` makes it, for the size it will have in the
    /// screen's pixels. `from`: it lies there now.
    pub fn new(screen: (f32, f32), size: (u32, u32), k: f32, above: bool, from: Option<Rect>, foot: f32, on: impl FnOnce((i32, i32)) -> On) -> Table {
        let lies = lay(size, screen, k, foot);
        let (w, h) = (lies[2] - lies[0], lies[3] - lies[1]);
        Table {
            k,
            above,
            by: (size, screen, foot),
            lies,
            on: on((w, h)),
            veil: Glide::still(0.0),
            dots: Glide::still(if from.is_some() { 1.0 } else { 0.0 }),
            rest: Glide::still(1.0),
            hole: from.is_some(),
            from: from.map(|r| (r, Glide::still(0.0))),
            open: true,
            seen: false,
            drawn: false,
            rolls: false,
            over: None,
            down: None,
            tip: Tip::default(),
            sheet: None,
            within: false,
            moved: None,
        }
    }

    /// What is under it needs another room than it had: it makes that.
    fn grows_foot(&mut self, now: Instant) {
        self.on.grows(now);
        let (size, screen, foot) = self.by;
        if self.on.foot() != foot {
            self.by.2 = self.on.foot();
            self.lies = lay(size, screen, self.k, self.by.2);
        }
        self.on.sized((self.lies[2] - self.lies[0], self.lies[3] - self.lies[1]), now);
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

    /// It changes size on its way there.
    pub fn grows(&self) -> bool {
        let to = self.place();
        self.from.as_ref().is_some_and(|(a, _)| (a[2] - a[0] - to[2] + to[0]).abs() > 0.01)
    }

    /// Another of its frames has been on screen. True: the first with all of it
    /// there. It all begins to move now, not when that was begun: half of it
    /// would be over.
    pub fn takes(&mut self, now: Instant) -> bool {
        if !self.drawn || std::mem::replace(&mut self.rolls, true) {
            return false;
        }
        if self.open {
            self.veil = Glide::still(0.0);
            self.dots = Glide::still(if self.hole { 1.0 } else { 0.0 });
            self.rest = Glide::still(1.0);
            self.from.iter_mut().for_each(|f| f.1 = Glide::still(0.0));
            self.comes(now);
        }
        true
    }

    /// The print is in its corner still, whatever is done with it here.
    pub fn waits(&self) -> bool {
        self.open && !self.rolls && !self.hole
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

    /// Nothing more is done on it, and it goes.
    pub fn shut(&mut self, now: Instant) {
        self.open = false;
        // (On its way still: it flies from where it is.)
        self.from = self.from.take().filter(|f| f.1.get(now) < 1.0).map(|f| (self.is_at_of(&f, now), Glide::still(0.0)));
        for g in [&mut self.veil, &mut self.dots, &mut self.rest] {
            g.toward(0.0, now, VEIL);
        }
        (self.over, self.down, self.within) = (None, None, false);
        self.leaf(false, now);
    }

    /// Its keys are there, or are put away. False: they were not there.
    fn leaf(&mut self, on: bool, now: Instant) -> bool {
        let was = self.sheet.as_ref().is_some_and(|s| s.open());
        if on && !was {
            let new = || match &self.on {
                On::Marks(_) => Sheet::new("DRAWING", hints::marks(), now),
                On::Film(f) => Sheet::new("CUTTING", hints::film(f.loud), now),
            };
            self.sheet = Some(new());
        } else if !on {
            self.sheet.iter_mut().for_each(|s| s.turn(false, now));
        }
        was
    }

    /// `?`, or the sign.
    pub fn keys(&mut self, now: Instant) {
        let open = self.sheet.as_ref().is_some_and(|s| s.open());
        self.leaf(!open, now);
    }

    /// The place on what lies there, in the screen's pixels from its corner;
    /// and how far off it that is, as the shell counts.
    fn at(&self, x: f32, y: f32) -> ((f32, f32), f32) {
        let [l, t, r, b] = self.place();
        let far = (l - x).max(x - r).max(t - y).max(y - b).max(0.0);
        ((x * self.k - self.lies[0] as f32, y * self.k - self.lies[1] as f32), far)
    }

    /// The row of signs: its plate, and each one's place.
    fn row(&self, screen: (f32, f32)) -> (Rect, Vec<(Sign, Rect)>) {
        let all_of: Vec<Sign> = self.on.signs().into_iter().map(Sign::On).chain([Sign::Undo, Sign::Redo, Sign::Keys, Sign::Away, Sign::Done]).collect();
        let all: f32 = all_of.iter().map(|s| s.wide(&self.on) + if s.begins() { SPACE } else { 0.0 }).sum::<f32>() + 8.0;
        let at = self.place();
        let x0 = ((at[0] + at[2] - all) / 2.0).clamp(4.0, (screen.0 - all - 4.0).max(4.0)).floor();
        let y = (at[3] + GAP + self.on.foot()).min(screen.1 - ROW - 4.0).floor();
        let mut x = x0 + 4.0;
        let signs = all_of.into_iter().map(|s| {
            x += if s.begins() { SPACE } else { 0.0 };
            let r = [x, y, x + s.wide(&self.on), y + ROW];
            x = r[2];
            (s, r)
        });
        let signs = signs.collect();
        ([x0, y, x0 + all, y + ROW], signs)
    }

    fn sign_at(&self, screen: (f32, f32), x: f32, y: f32) -> Option<Sign> {
        self.row(screen).1.into_iter().find(|(_, r)| x >= r[0] && x < r[2] && y >= r[1] && y < r[3]).map(|s| s.0)
    }

    fn does(&mut self, s: Sign, now: Instant) -> Option<Ask> {
        match s {
            Sign::On(s) => self.on.does(s, now),
            // (Not before it is there: nobody could see which.)
            Sign::Undo if self.on.laid() => self.on.undo(now),
            Sign::Redo if self.on.laid() => self.on.redo(now),
            Sign::Undo | Sign::Redo => {}
            Sign::Keys => self.keys(now),
            // (First what is on its way, then all of it.)
            Sign::Away if self.on.calls_off() => {}
            Sign::Away => return Some(Ask::Back),
            Sign::Done if self.on.reads() => {}
            Sign::Done => return Some(Ask::Done),
        }
        None
    }

    fn busy(&self, now: Instant) -> bool {
        self.veil.busy(now) || self.dots.busy(now) || self.rest.busy(now) || self.from.as_ref().is_some_and(|f| f.1.busy(now)) || self.on.busy(now) || self.tip.busy(now) || self.sheet.as_ref().is_some_and(|s| s.busy(now))
    }
}

pub struct TableView {
    mask: Masks,
    above: bool,
    k: f32,
    keyed: bool,
    points: Option<Shape>,
    hand: bool,
    busy: bool,
    /// The desktop's dimming with all of the lattice, kept.
    ground: Option<(Rc<Canvas>, Canvas)>,
    hits: Vec<crate::ui::Hit>,
    trace: bool,
}

impl TableView {
    pub fn new(t: &Table) -> TableView {
        TableView { mask: Masks::new(6), above: t.above, k: t.k, keyed: t.open, points: None, hand: false, busy: true, ground: None, hits: vec![], trace: std::env::var_os("DOTSHELL_TRACE").is_some() }
    }

    /// What lies under it, as the shell counts.
    fn under(&mut self, cx: &mut Cx, cv: &mut Canvas) {
        let now = cx.now;
        let (w, h) = (cv.width(), cv.height());
        let (Some(p), Some(t)) = (cx.st.contact.print.as_ref(), cx.st.bench.as_mut()) else { return };
        let stays = 1.0 - p.dust(now);
        let v = t.veil.get(now) * stays;
        let whole = [0, 0, w as i32, h as i32];
        if t.open {
            t.grows_foot(now);
        }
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
        let ([x, row, r, b], signs) = t.row((w as f32, h as f32));
        let y = row;
        // (What it has of its own is as wide as there is room for, and has one
        // plate with the signs.)
        let top = t.place()[3] + GAP;
        let area = [2.0 * SIDE, top, w as f32 - 2.0 * SIDE, top + t.on.foot()];
        let [x, y, r, b] = if t.on.foot() > 0.0 { [area[0] - 14.0, top - 4.0, area[2] + 14.0, b + 4.0] } else { [x, y, r, b] };
        rrect(cv, x, y, r - x, b - y, 12.0, CRUST.a(0.94 * v));
        rrect_border(cv, x, y, r - x, b - y, 12.0, SURFACE0.a(v));
        for (s, at) in signs {
            let over = t.over == Some(s);
            let (chosen, plate) = match s {
                Sign::On(s) => (t.on.chosen(s), s.plate()),
                _ => (false, true),
            };
            let c = match s {
                Sign::On(s) => t.on.color(s, over),
                Sign::Undo if !t.on.undoes().0 => SURFACE2.a(0.6),
                Sign::Redo if !t.on.undoes().1 => SURFACE2.a(0.6),
                // (Lit once there is something to be had from it.)
                Sign::Done if t.on.reads() => SURFACE2.a(0.6),
                Sign::Done if over || t.on.marked() => GREEN,
                _ if over => TEXT,
                _ => OVERLAY1,
            };
            let (x, y, w, h) = (at[0], at[1], at[2] - at[0], at[3] - at[1]);
            if plate && (chosen || over) {
                rrect(cv, x + 2.0, y + 4.0, w - 4.0, h - 8.0, 8.0, SURFACE0.a(v * if chosen { 1.0 } else { 0.6 }));
            }
            let up = if let Sign::On(s) = s { t.on.room(s) } else { 1.0 };
            match s {
                Sign::On(on::Sign::Marks(super::marks::Sign::Ink(_))) => signs::ink(cv, (x, y, w, h), c.a(c.3 * v), chosen, over),
                _ => signs::draw(cv, s.rows(&t.on), (x, y, w, h), c.a(c.3 * v * up)),
            }
            self.hits.push(crate::ui::Hit { x, y, w, h, id: s.name() });
        }
        t.on.draw_foot(cv, &self.mask, now, area, (row, ROW), v);
        // What the one says that the pointer is at, under it. (Not while the
        // button is down, nor over the sheet that says it all.)
        let at = t.over.filter(|_| t.open && t.down.is_none() && !t.sheet.as_ref().is_some_and(|s| s.open()));
        if let Some(ms) = t.tip.over(at, now) {
            cx.out.push(Out::Wake(ms));
        }
        if let Some((s, a)) = t.tip.shows(now) {
            if let Some(h) = self.hits.iter().find(|h| h.id == s.name()) {
                hints::note(cv, cx.text, s.says(&t.on), (h.x + h.w / 2.0, b + 4.0), (4.0, w as f32 - 4.0), 13.0, a * v);
            }
        }
    }

    /// What lies there, in the screen's pixels.
    fn thing(&mut self, cx: &mut Cx, cv: &mut Canvas) {
        let now = cx.now;
        let (Some(p), Some(t)) = (cx.st.contact.print.as_ref(), cx.st.bench.as_mut()) else { return };
        let a = (1.0 - p.gone(now)) * (1.0 - p.dust(now) * 2.5).max(0.0);
        if a <= 0.0 || !t.on.laid() || !(t.seen || t.hole) {
            return;
        }
        if t.from.as_ref().is_some_and(|f| f.1.end() == 1.0 && !f.1.busy(now)) {
            t.from = None;
            t.on.lies();
        }
        let at = t.is_at(now).map(|v| v * t.k);
        // An edge round it, or a dark one has none on a dark desktop.
        let (e, v) = (t.k.round().max(1.0), a * t.veil.get(now));
        let [x, y, r, b] = at.map(f32::round);
        for (x, y, w, h) in [(x - e, y - e, r - x + 2.0 * e, e), (x - e, b, r - x + 2.0 * e, e), (x - e, y, e, b - y), (r, y, e, b - y)] {
            fill_rect(cv, x, y, w, h, SURFACE2.a(v));
        }
        // (What it says is over it once it lies there.)
        let says = (t.from.is_none() && p.t(now) <= 0.0 && v > 0.0).then_some((v, &mut *cx.text));
        t.on.draw(cv, at, a, !t.seen, says, now);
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
        self.keyed = cx.st.bench.as_ref().is_some_and(|t| t.open);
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
        self.thing(cx, cv);
        // All of the keys, over all of it.
        if let Some(mut s) = cx.st.bench.as_mut().and_then(|t| t.sheet.take()) {
            s.draw(cx, cv, self.k);
            if let Some(t) = cx.st.bench.as_mut().filter(|_| s.open() || s.busy(now)) {
                t.sheet = Some(s);
            }
        }
        cx.st.bench.iter_mut().for_each(|t| t.drawn |= t.seen);
        let busy = cx.st.bench.as_ref().is_some_and(|t| t.busy(now)) || cx.st.contact.print.as_ref().is_some_and(|p| p.busy(now));
        // (While a line grows it is drawn once for every frame of the
        // screen, with the pointer where it is by then.)
        let grows = cx.st.bench.as_mut().and_then(|t| t.moved.take());
        if let Some(at) = grows.filter(|_| self.trace) {
            eprintln!("bench: drawn {:.2} ms after the pointer moved, in {:.2} ms", at.elapsed().as_secs_f64() * 1000.0, now.elapsed().as_secs_f64() * 1000.0);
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

    fn points(&self) -> Option<Shape> {
        self.points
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
        let Some(t) = cx.st.bench.as_mut().filter(|t| t.open) else { return };
        let ready = ready && t.on.laid() && t.from.is_none();
        // A click anywhere puts the keys away, and does nothing else. (On
        // their sign it would have them back.)
        if matches!(ev, Pointer::Press { .. }) && t.leaf(false, cx.now) {
            return;
        }
        match *ev {
            Pointer::Enter(x, y) | Pointer::Motion(x, y) => {
                let (at, far) = t.at(x, y);
                t.within = far <= 0.0;
                if t.on.pull(at, (x, y), cx.now) {
                    t.moved.get_or_insert(cx.now);
                } else {
                    t.over = t.sign_at(screen, x, y);
                    t.on.hover(t.over.is_none().then_some((at, (x, y))), cx.now);
                    if let Some(Sign::On(s)) = t.over {
                        t.on.nears(s);
                    }
                }
            }
            Pointer::Leave => {
                (t.over, t.down, t.within) = (None, None, false);
                t.on.hover(None, cx.now);
            }
            Pointer::Press { x, y, button: BTN_LEFT } => {
                t.down = t.sign_at(screen, x, y);
                let (at, far) = t.at(x, y);
                if t.down.is_some() {
                    t.on.shuts(cx.now);
                }
                if t.down.is_none() && t.seen && t.on.laid() && !t.on.press_foot(x, y, cx.now) && far <= NEAR {
                    if !ready {
                        // It need not land first: whoever draws has it there.
                        t.from = None;
                        t.on.lies();
                        cx.st.contact.print.iter_mut().for_each(|p| p.be_out(cx.now));
                    }
                    t.on.press(at, x, cx.now);
                }
            }
            Pointer::Release { x, y, button: BTN_LEFT } => {
                if t.on.pull(t.at(x, y).0, (x, y), cx.now) {
                    t.on.settle(cx.now);
                } else if let Some(s) = t.down.take().filter(|s| t.sign_at(screen, x, y) == Some(*s)) {
                    cx.out.extend(t.does(s, cx.now).map(Out::Contact));
                }
            }
            // Any other button calls it off, as with the lattice.
            Pointer::Press { .. } if t.on.shuts(cx.now) => {}
            Pointer::Press { .. } => cx.out.push(Out::Contact(Ask::Back)),
            _ => {}
        }
        self.points = t.on.points(t.within && t.over.is_none());
        self.hand = t.over.is_some();
        cx.out.extend(t.on.asks().map(Out::Contact));
    }

    fn key(&mut self, cx: &mut Cx, k: &Key) {
        let Some(t) = cx.st.bench.as_mut().filter(|t| t.open) else { return };
        // (In the letters' places.)
        const C: u32 = 46;
        const Y: u32 = 21;
        const Z: u32 = 44;
        if hints::asks(k) {
            return t.keys(cx.now);
        }
        // (Escape puts them away; any other key does what it does.)
        if t.leaf(false, cx.now) && k.code == keys::ESC {
            return;
        }
        if !k.alt && !k.logo && t.on.first(k, cx.now) {
            return cx.out.extend(t.on.asks().map(Out::Contact));
        }
        let sign = match (k.ctrl, k.code) {
            _ if k.alt || k.logo => None,
            (false, keys::ESC) => Some(Sign::Away),
            (_, keys::ENTER | keys::KPENTER) | (true, C) => Some(Sign::Done),
            (true, Z) => Some(if k.shift { Sign::Redo } else { Sign::Undo }),
            (true, Y) => Some(Sign::Redo),
            (true, _) => None,
            _ => {
                t.on.key(k, cx.now);
                None
            }
        };
        if let Some(s) = sign {
            cx.out.extend(t.does(s, cx.now).map(Out::Contact));
        }
        cx.out.extend(t.on.asks().map(Out::Contact));
    }
}
