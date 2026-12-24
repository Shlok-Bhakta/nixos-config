// The frozen screen: a lattice of dots over the picture of it (capture.rs
// lays that down, pixel for pixel), a box you drag that clears the lattice
// inside, its size in LED digits. A click without a drag takes the window
// under the pointer, whose corners are marked until then.
//
// Nothing here darkens or blurs what is under it: the lattice's dots are
// half dark and half light, so they show on any picture, and between them
// the screen is what it was.
use super::loupe::{Loupe, LEAVES};
use super::{put, Ask};
use crate::bench::signs;
use crate::hints;
use crate::take::marks;
use crate::gfx::Canvas;
use crate::osd::paint::Masks;
use crate::theme::*;
use crate::ui::dots::{icon_sized, icon_sized_size, led_text, led_text_w, LED_DOT, LED_GAP, LED_H};
use crate::ui::draw::{fill_rect, Rgba};
use crate::ui::flow::{Curve, Glide};
use crate::ui::rrect;
use crate::view::{keys, Cx, Key, Out, Pointer, Spec, View, BTN_LEFT};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::rc::Rc;
use std::time::Instant;
use tiny_skia::{PixmapPaint, Transform};

/// From one of the lattice's dots to the next.
const PITCH: i32 = 8;
const IN: u64 = 100;
const OPENS: u64 = 150;
/// Escape, or a screen the box was not on.
pub const OUT: u64 = 80;
const MARK: u64 = 90;
/// No print will come: the box, or the window's corners, stay for this long
/// in green.
const HELD: u64 = 160;
/// A press that moves less is a click.
const SLACK: f32 = 4.0;
/// A camera's light, as tall as the digits.
const LIGHT: &[&str] = &[".....", ".###.", "#####", "#####", "#####", ".###.", "....."];
/// A window's corner, in dots along each side.
const ARM: i32 = 5;

/// Left, top, right, bottom.
pub type Rect = [f32; 4];

/// One screen while it is frozen.
pub struct Field {
    pub monitor: String,
    /// As the shell counts, and in the screen's own pixels.
    pub size: (f32, f32),
    pub px: (u32, u32),
    /// Its windows, the topmost first.
    pub aims: Vec<Rect>,
    /// It is all one fullscreen window.
    pub full: bool,
    pub lattice: Glide,
}

impl Field {
    fn scale(&self) -> (f32, f32) {
        (self.px.0 as f32 / self.size.0, self.px.1 as f32 / self.size.1)
    }

    /// The pixels from `a` to `b`, both included: x, y, width, height.
    pub fn cut(&self, a: (f32, f32), b: (f32, f32)) -> [u32; 4] {
        let k = self.scale();
        let at = |v: f32, k: f32, n: u32| ((v * k).floor().max(0.0) as u32).min(n.saturating_sub(1));
        let (x0, x1) = (at(a.0.min(b.0), k.0, self.px.0), at(a.0.max(b.0), k.0, self.px.0));
        let (y0, y1) = (at(a.1.min(b.1), k.1, self.px.1), at(a.1.max(b.1), k.1, self.px.1));
        [x0, y0, x1 - x0 + 1, y1 - y0 + 1]
    }

    /// The same for a film, which has a least size: a smaller box grows from
    /// where it was begun, `back` (to the left, up) or not.
    pub fn strip(&self, a: (f32, f32), b: (f32, f32), back: (bool, bool)) -> [u32; 4] {
        let k = self.scale();
        let far = |a: f32, b: f32, k: f32, back: bool| {
            let least = (crate::take::reel::LEAST as f32 - 1.0) / k;
            if back { b.min(a - least) } else { b.max(a + least) }
        };
        self.cut(a, (far(a.0, b.0, k.0, back.0), far(a.1, b.1, k.1, back.1)))
    }

    /// The window at a point, or the whole screen.
    fn aim(&self, x: f32, y: f32) -> Option<Rect> {
        self.aims.iter().copied().find(|r| x >= r[0] && x < r[2] && y >= r[1] && y < r[3])
    }

    /// What a click there takes, in pixels.
    pub fn click(&self, x: f32, y: f32) -> [u32; 4] {
        match self.aim(x, y) {
            // (Its last pixel, not the one after.)
            Some(r) => {
                let k = self.scale();
                self.cut((r[0], r[1]), (r[2] - 0.5 / k.0, r[3] - 0.5 / k.1))
            }
            None => [0, 0, self.px.0, self.px.1],
        }
    }

    /// Those pixels as the shell counts.
    pub fn place(&self, c: [u32; 4]) -> Rect {
        let k = self.scale();
        [c[0] as f32 / k.0, c[1] as f32 / k.1, (c[0] + c[2]) as f32 / k.0, (c[1] + c[3]) as f32 / k.1]
    }
}

/// What the box shows, and its size in pixels: a film's sides are even and
/// not too small (take/), and the box says so before it is let go of.
pub fn promise(f: &Field, cut: [u32; 4], film: bool) -> (Rect, (u32, u32)) {
    if !film {
        return (f.place(cut), (cut[2], cut[3]));
    }
    let ([x, y, w, h], px) = crate::take::reel::fit(cut, f.px, f.size);
    ([x, y, x + w, y + h].map(|v| v as f32), px)
}

struct Drag {
    monitor: String,
    from: (f32, f32),
    to: (f32, f32),
    /// It has left the spot: a box now, however small it gets again.
    moved: bool,
    /// Which way it is pulled. A hand is not that steady: only so far on the
    /// other side is it the other way.
    back: (bool, bool),
}

const TURNS: f32 = 8.0;

/// Pulled from `from` to `to`, and `back` before that.
pub fn way(from: f32, to: f32, back: bool, first: bool) -> bool {
    to - from < if first { 0.0 } else if back { TURNS } else { -TURNS }
}

/// Where a screenshot goes first: its corner, or the table to be marked.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum To {
    #[default]
    Print,
    Mark,
}

impl To {
    /// The sign that says so, and its colour.
    fn sign(self) -> Option<(&'static [&'static str], Rgba)> {
        match self {
            To::Print => None,
            To::Mark => Some((signs::PENCIL, RED)),
        }
    }
}

/// What the screens were frozen for.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum What {
    #[default]
    Picture,
    /// The same, to be marked at once.
    Marked,
    Film,
    Colour,
}

/// What is being chosen, over all screens.
#[derive(Default)]
pub struct Sel {
    pub fields: Vec<Field>,
    /// It will be filmed (take/), not photographed.
    pub film: bool,
    /// With what the screen's owner hears: only when it is asked for, and
    /// only this once.
    pub sound: bool,
    pub to: To,
    /// Not a box: the colour of one pixel.
    pub loupe: Option<Loupe>,
    /// What can be done here, if it takes you a moment.
    pub line: hints::Line,
    /// Where you were.
    home: String,
    pointer: Option<(String, f32, f32)>,
    drag: Option<Drag>,
    /// Let go of, or called off: nothing more to choose.
    pub over: bool,
    /// It is seen to that they all go.
    pub goes: bool,
    /// What was taken where no print can say so.
    took: Option<(String, [u32; 4])>,
}

impl Sel {
    pub fn new(fields: Vec<Field>, home: String) -> Sel {
        Sel { fields, home, ..Default::default() }
    }

    pub fn what(&self) -> What {
        if self.loupe.is_some() { What::Colour } else if self.film { What::Film } else { What::Picture }
    }

    /// It is for that, from now on.
    pub fn turn(&mut self, what: What) {
        self.film = what == What::Film;
        self.loupe = (what == What::Colour).then(Loupe::default);
        self.to = if what == What::Marked { To::Mark } else { To::Print };
        self.drag = None;
    }

    /// Where the pointer is on its screen.
    pub fn pointed(&self) -> Option<(f32, f32)> {
        self.pointer.as_ref().map(|p| (p.1, p.2))
    }

    /// The pixel under the pointer, and its screen.
    pub fn under(&self) -> Option<(String, (u32, u32))> {
        let (m, x, y) = self.pointer.as_ref()?;
        let c = self.field(m)?.cut((*x, *y), (*x, *y));
        Some((m.clone(), (c[0], c[1])))
    }

    /// The one screen that has the keyboard, for Escape: where you were, or
    /// another once that one is gone.
    pub fn keyed(&self, monitor: &str) -> bool {
        self.field(&self.home).or(self.fields.first()).is_some_and(|f| f.monitor == monitor)
    }

    pub fn field(&self, monitor: &str) -> Option<&Field> {
        self.fields.iter().find(|f| f.monitor == monitor)
    }

    /// The box on this screen, in its pixels, once there is one.
    pub fn boxed(&self, monitor: &str) -> Option<[u32; 4]> {
        let d = self.drag.as_ref().filter(|d| d.moved && d.monitor == monitor)?;
        let f = self.field(monitor)?;
        Some(if self.film { f.strip(d.from, d.to, d.back) } else { f.cut(d.from, d.to) })
    }

    /// The window that would be taken on this screen.
    fn aimed(&self, monitor: &str) -> Option<Rect> {
        if self.over || self.drag.as_ref().is_some_and(|d| d.moved) {
            return None;
        }
        let (_, x, y) = self.pointer.as_ref().filter(|p| p.0 == monitor)?;
        self.field(monitor)?.aim(*x, *y)
    }

    /// What can be done is said on this screen: where the pointer is, or you
    /// were.
    fn tells(&self, monitor: &str) -> bool {
        self.pointer.as_ref().map_or(self.keyed(monitor), |p| p.0 == monitor)
    }

    /// All of the screen the pointer is on (or where you were), unless a box
    /// is being drawn.
    pub fn whole(&self) -> Option<(String, [u32; 4])> {
        if self.over || self.drag.is_some() {
            return None;
        }
        let f = self.pointer.as_ref().and_then(|p| self.field(&p.0)).or(self.field(&self.home)).or(self.fields.first())?;
        Some((f.monitor.clone(), [0, 0, f.px.0, f.px.1]))
    }

    /// It is taken, and no print will show it: it says so here, and goes.
    pub fn took(&mut self, monitor: &str, cut: [u32; 4], now: Instant) {
        self.leave(Some(monitor), now);
        self.took = Some((monitor.into(), cut));
        for f in self.fields.iter_mut().filter(|f| f.monitor == monitor) {
            f.lattice.go(0.0, now, HELD, OUT, Curve::Out);
        }
    }

    /// It is that colour, on this screen: it runs out there, and goes.
    pub fn picked(&mut self, now: Instant) -> Option<super::loupe::Colour> {
        let l = self.loupe.as_mut().filter(|l| !self.over && l.taken.is_none())?;
        let (c, m) = (l.colour()?, l.at.as_ref()?.0.clone());
        l.taken = Some((c, now));
        self.leave(Some(&m), now);
        for f in self.fields.iter_mut().filter(|f| f.monitor == m) {
            f.lattice.go(0.0, now, LEAVES.0, LEAVES.1, Curve::Out);
        }
        Some(c)
    }

    /// The lattices go, all or all but one screen's (the print leaves from
    /// there and takes its along).
    pub fn leave(&mut self, but: Option<&str>, now: Instant) {
        self.over = true;
        for f in self.fields.iter_mut().filter(|f| Some(f.monitor.as_str()) != but) {
            f.lattice.toward(0.0, now, OUT);
        }
    }
}

/// What lies over the frozen picture of a screen, as last drawn: the print's
/// flight begins with it still there.
#[derive(Default, Clone)]
pub struct Scrim {
    pub dots: Option<Rc<Canvas>>,
    pub hole: Option<Rect>,
    pub label: String,
    /// What is taken is filmed: the box is a piece of film, and red.
    pub film: bool,
    /// It is to have sound; false: and there is none to be had.
    pub sound: Option<bool>,
    /// It is to be marked; and until there is a box the sign that
    /// says so goes with the pointer.
    pub to: To,
    pub sign: Option<(f32, f32)>,
    /// Windows' corners, and how lit they are.
    pub marks: Vec<(Rect, f32)>,
    /// Taken: what says so is green.
    pub took: bool,
}

/// The lattice over all of a w x h screen.
pub fn lattice(w: u32, h: u32) -> Option<Rc<Canvas>> {
    let mut cv = Canvas::new(w, h)?;
    let mask = Masks::new(6);
    let (cols, rows) = (w as i32 / PITCH + 1, h as i32 / PITCH + 1);
    // From the middle, so both sides end alike.
    let (ox, oy) = ((w as i32 - (cols - 1) * PITCH) / 2, (h as i32 - (rows - 1) * PITCH) / 2);
    let dots: Vec<_> = (0..rows)
        .flat_map(|r| (0..cols).map(move |c| (c, r)))
        .map(|(c, r)| {
            let ink = if (c + r) % 2 == 0 { TEXT.a(0.42) } else { CRUST.a(0.55) };
            ((ox + c * PITCH) as f32 + 0.5, (oy + r * PITCH) as f32 + 0.5, ink)
        })
        .collect();
    put(&mut cv, &mask, &dots);
    Some(Rc::new(cv))
}

impl Scrim {
    /// All of it at strength `k`.
    pub fn draw(&self, cv: &mut Canvas, mask: &Masks, k: f32) {
        self.draw_to(cv, mask, k, k);
    }

    /// The dots at strength `d`, and all else at `k`.
    pub fn draw_to(&self, cv: &mut Canvas, mask: &Masks, d: f32, k: f32) {
        if k <= 0.0 && d <= 0.0 {
            return;
        }
        let (w, h) = (cv.width() as i32, cv.height() as i32);
        let paint = PixmapPaint { opacity: d, ..Default::default() };
        let hole = self.hole.map(|r| [r[0].floor() as i32, r[1].floor() as i32, r[2].ceil() as i32, r[3].ceil() as i32]);
        if let Some(d) = &self.dots {
            let parts = match hole {
                None => vec![[0, 0, w, h]],
                Some([l, t, r, b]) => vec![[0, 0, w, t], [0, t, l, b], [r, t, w, b], [0, b, w, h]],
            };
            for p in parts {
                cv.draw_canvas_clipped(d, &paint, Transform::identity(), p);
            }
        }
        if k <= 0.0 {
            return;
        }
        let to = self.to.sign().filter(|_| !self.film);
        for (r, on) in self.marks.iter().filter(|m| m.1 > 0.0) {
            corners(cv, mask, *r, if self.took { GREEN } else if self.film { RED } else { to.map_or(MAUVE, |t| t.1) }, on * k);
        }
        let ink = if self.took { GREEN } else { to.map_or(TEXT, |t| t.1) };
        // If what plays is recorded too, a speaker; dark if nothing can be.
        // (Unlit until it is asked for: there is one to be had.)
        let speaker = self.film.then_some(match self.sound {
            Some(true) => (crate::art::bar::SPEAKER, YELLOW),
            Some(false) => (crate::bench::film::MUTED, OVERLAY1),
            None => (crate::art::bar::SPEAKER, SURFACE2),
        });
        if let (Some((rows, c)), Some((x, y)), true) = (to.or(speaker.filter(|_| self.sound.is_some())), self.sign, self.label.is_empty()) {
            // Under the pointer's hand, or over it where the screen ends.
            let (sw, sh) = (signs::wide(rows) + 16.0, LED_H + 12.0);
            let x = if x + 16.0 + sw > w as f32 { x - 16.0 - sw } else { x + 16.0 };
            let y = if y + 16.0 + sh > h as f32 { y - 16.0 - sh } else { y + 16.0 };
            rrect(cv, x.floor(), y.floor(), sw, sh, 8.0, CRUST.a(0.94 * k));
            signs::draw(cv, rows, (x.floor(), y.floor(), sw, sh), c.a(k));
        }
        // (With no box, the size is all of the screen's.)
        let ([l, t, r, b], line) = (hole.unwrap_or([0, 0, w, h]), hole.is_some() && !self.film);
        if self.film {
            // (With no box, the screen itself is the piece, seen from within.)
            let e = if hole.is_some() { 0.0 } else { marks::WIDE };
            marks::ring(cv, mask, [l as f32 + e, t as f32 + e, r as f32 - e, b as f32 - e], (0.0, 0.0), k, |_| TEXT.a(0.9));
        }
        // A line just outside what is taken, light with a dark one round it:
        // one of the two shows on any picture.
        for (o, c) in [(2, CRUST.a(0.5 * k)), (1, ink.a(0.95 * k))].into_iter().filter(|_| line) {
            let (l, t, r, b) = ((l - o) as f32, (t - o) as f32, (r + o) as f32, (b + o) as f32);
            fill_rect(cv, l, t, r - l, 1.0, c);
            fill_rect(cv, l, b - 1.0, r - l, 1.0, c);
            fill_rect(cv, l, t + 1.0, 1.0, b - t - 2.0, c);
            fill_rect(cv, r - 1.0, t + 1.0, 1.0, b - t - 2.0, c);
        }
        if !self.label.is_empty() || self.film {
            // Under the box's right end; where the screen ends it slides in
            // over the box.
            let lw = if self.label.is_empty() { 0.0 } else { led_text_w(&self.label) };
            // Before it, or alone, the red light of a camera.
            let light = if self.film { icon_sized_size(LIGHT, LED_DOT, LED_GAP).0 + if lw > 0.0 { 10.0 } else { 0.0 } } else { 0.0 };
            let light = to.map_or(light, |t| signs::wide(t.0) + 10.0);
            // And after that the speaker.
            let speaks = speaker.map_or(0.0, |s| signs::wide(s.0) + 10.0);
            let (spot, light) = (light + if lw > 0.0 || speaks == 0.0 { 0.0 } else { 10.0 }, light + speaks);
            let (pw, ph) = (light + lw + 20.0, LED_H + 16.0);
            let x = (r as f32 - pw).max(8.0).min(w as f32 - pw - 8.0);
            let y = (b as f32 + 10.0).min(h as f32 - ph - 8.0).max(8.0);
            rrect(cv, x, y, pw, ph, 8.0, CRUST.a(0.94 * k));
            if self.film {
                icon_sized(cv, x + 10.0, y + 8.0, LIGHT, LED_DOT, LED_GAP, RED.a(k), 0.0);
            }
            if let Some((rows, c)) = speaker {
                signs::draw(cv, rows, (x + 10.0 + spot, y + 8.0, signs::wide(rows), LED_H), c.a(k));
            }
            if let Some((rows, c)) = to {
                signs::draw(cv, rows, (x + 10.0, y + 8.0, signs::wide(rows), LED_H), c.a(k));
            }
            led_text(cv, x + 10.0 + light, y + 8.0, &self.label, ink.a(k), 0.0, 0);
        }
    }
}

/// A window's four corners in dots, just inside it, dark dots round the light
/// ones' far ends so they are found on a white page too.
fn corners(cv: &mut Canvas, mask: &Masks, r: Rect, ink: Rgba, k: f32) {
    let p = crate::ui::dots::LED_DOT + crate::ui::dots::LED_GAP;
    let (l, t) = (r[0].round() + 5.5, r[1].round() + 5.5);
    let (rt, b) = (r[2].round() - 5.5, r[3].round() - 5.5);
    if rt - l < p * 3.0 || b - t < p * 3.0 {
        return;
    }
    let arm = ARM.min(((rt - l).min(b - t) / p / 2.0) as i32);
    let mut dots = vec![];
    for (x, sx) in [(l, 1.0), (rt, -1.0)] {
        for (y, sy) in [(t, 1.0), (b, -1.0)] {
            // Their ground.
            let (gx, gy) = (x - sx * 4.0, y - sy * 4.0);
            let len = (arm as f32 - 1.0) * p + 8.0;
            fill_rect(cv, gx.min(gx + sx * len), gy.min(gy + sy * 8.0), len, 8.0, CRUST.a(0.85 * k));
            fill_rect(cv, gx.min(gx + sx * 8.0), (gy + sy * 8.0).min(gy + sy * len), 8.0, len - 8.0, CRUST.a(0.85 * k));
            for i in 0..arm {
                dots.push((x + sx * i as f32 * p, y, ink.a(k)));
                if i > 0 {
                    dots.push((x, y + sy * i as f32 * p, ink.a(k)));
                }
            }
        }
    }
    put(cv, mask, &dots);
}

pub struct SelectView {
    monitor: String,
    /// Escape is heard here.
    keyed: bool,
    mask: Masks,
    marks: Vec<(Rect, Glide)>,
    busy: bool,
    gone: bool,
}

impl SelectView {
    pub fn new(monitor: String) -> SelectView {
        SelectView { monitor, keyed: false, mask: Masks::new(6), marks: vec![], busy: true, gone: false }
    }

    /// What can be done here, over all the rest.
    fn tell(&mut self, cx: &mut Cx, cv: &mut Canvas) {
        let Some(sel) = cx.st.contact.sel.as_mut().filter(|s| s.tells(&self.monitor)) else { return };
        let (what, busy) = (sel.what(), sel.over || sel.drag.is_some());
        let pointer = sel.pointed();
        if let Some(ms) = sel.line.draw(cv, cx.text, what, busy, pointer, cx.now) {
            cx.out.push(Out::Wake(ms));
        }
        self.busy |= sel.line.busy(cx.now);
    }

    fn frozen(&mut self, cx: &mut Cx, cv: &mut Canvas) {
        let now = cx.now;
        let Some(sel) = cx.st.contact.sel.as_mut() else {
            self.gone = true;
            self.busy = false;
            return;
        };
        if sel.loupe.is_some() {
            let (over, l) = (sel.over, sel.loupe.as_ref());
            self.marks.clear();
            let Some(f) = sel.fields.iter_mut().find(|f| f.monitor == self.monitor) else { return };
            // (It opens where the pointer is; there may be none yet.)
            if let Some(l) = l.filter(|l| l.at.as_ref().is_some_and(|a| a.0 == self.monitor)) {
                if !over {
                    f.lattice.toward(1.0, now, OPENS);
                }
                l.draw(cv, cx.text, f.size, f.scale(), f.lattice.get(now), now);
                self.busy = f.lattice.busy(now) || l.busy(now);
            } else {
                f.lattice = Glide::still(0.0);
                self.busy = false;
            }
            self.gone = over && f.lattice.get(now) <= 0.0;
            return;
        }
        let aimed = sel.aimed(&self.monitor);
        let hole = sel.boxed(&self.monitor);
        let over = sel.over;
        let Some(f) = sel.fields.iter_mut().find(|f| f.monitor == self.monitor) else { return };
        if !over {
            f.lattice.toward(1.0, now, IN);
        }
        let k = f.lattice.get(now);
        // (Once let go of they stay as they are; the lattice's fade takes them.)
        for m in self.marks.iter_mut().filter(|m| Some(m.0) != aimed && !over) {
            m.1.toward(0.0, now, MARK);
        }
        if let Some(r) = aimed {
            if !self.marks.iter().any(|m| m.0 == r) {
                self.marks.push((r, Glide::still(0.0)));
            }
            self.marks.iter_mut().filter(|m| m.0 == r).for_each(|m| m.1.toward(1.0, now, MARK));
        }
        self.marks.retain(|m| m.1.end() > 0.0 || m.1.busy(now));
        let dots = cx.st.contact.scrims.get(&self.monitor).and_then(|s| s.dots.clone()).or_else(|| lattice(cv.width(), cv.height()));
        let sel = cx.st.contact.sel.as_ref();
        let film = sel.is_some_and(|s| s.film);
        let shown = |c| Some(promise(sel?.field(&self.monitor)?, c, film));
        let place = hole.and_then(shown).map(|p| p.0);
        let took = sel.and_then(|s| s.took.as_ref()).filter(|t| t.0 == self.monitor).map(|t| t.1);
        let label = hole.or(took).and_then(shown).map_or(String::new(), |(_, (w, h))| format!("{w}X{h}"));
        let to = sel.map_or(To::Print, |s| s.to);
        let sound = sel.filter(|s| s.sound).map(|_| crate::take::hears(&cx.st.sound).is_some());
        let sign = sel.and_then(|s| s.pointer.as_ref()).filter(|p| p.0 == self.monitor && (to != To::Print || sound.is_some())).map(|p| (p.1, p.2));
        let scrim = Scrim { dots, hole: place, label, film, sound, to, sign, took: took.is_some(), marks: self.marks.iter().map(|m| (m.0, m.1.get(now))).collect() };
        scrim.draw(cv, &self.mask, k);
        let lattice = sel.and_then(|s| s.field(&self.monitor)).map(|f| f.lattice);
        self.busy = lattice.is_some_and(|l| l.busy(now)) || self.marks.iter().any(|m| m.1.busy(now));
        self.gone = over && k <= 0.0;
        cx.st.contact.scrims.insert(self.monitor.clone(), scrim);
    }
}

impl View for SelectView {
    fn spec(&self) -> Spec {
        Spec {
            layer: Layer::Overlay,
            anchor: Anchor::all(),
            exclusive: -1,
            keyboard: if self.keyed { KeyboardInteractivity::Exclusive } else { KeyboardInteractivity::None },
            namespace: "dotshell-shot",
            margin: (0, 0, 0, 0),
        }
    }

    fn size(&mut self, cx: &mut Cx) -> (u32, u32) {
        // (Asked before every frame, and before spec().)
        if let Some(s) = &cx.st.contact.sel {
            self.keyed = s.keyed(&self.monitor);
        }
        (0, 0)
    }

    fn draw(&mut self, cx: &mut Cx, cv: &mut Canvas) {
        self.frozen(cx, cv);
        self.tell(cx, cv);
    }

    fn animating(&self, _: Instant) -> bool {
        self.busy
    }

    fn done(&self) -> bool {
        self.gone
    }

    fn cross(&self) -> bool {
        true
    }

    fn bare(&self, st: &crate::state::State) -> bool {
        st.contact.sel.as_ref().is_some_and(|s| s.loupe.is_some())
    }

    fn pointer(&mut self, cx: &mut Cx, ev: &Pointer) {
        let Some(sel) = cx.st.contact.sel.as_mut().filter(|s| !s.over) else { return };
        let Some(size) = sel.field(&self.monitor).map(|f| f.size) else { return };
        // A drag goes on past the screen's edge: the box ends there.
        let at = |x: f32, y: f32| (x.clamp(0.0, size.0 - 0.01), y.clamp(0.0, size.1 - 0.01));
        if sel.loupe.is_some() {
            let (x, y) = match ev {
                Pointer::Enter(x, y) | Pointer::Motion(x, y) | Pointer::Press { x, y, .. } => at(*x, *y),
                _ => return,
            };
            let was = sel.pointer.replace((self.monitor.clone(), x, y));
            let still = sel.loupe.as_ref().and_then(|l| l.stepped).is_some_and(|p| (p.0 - x).hypot(p.1 - y) < SLACK);
            let moved = !still && was != sel.pointer;
            return cx.out.extend(match ev {
                Pointer::Press { button: BTN_LEFT, .. } => vec![Ask::Pick],
                Pointer::Press { .. } => vec![Ask::Cancel],
                _ if moved => vec![Ask::Look],
                _ => vec![],
            }.into_iter().map(Out::Contact));
        }
        match ev {
            Pointer::Enter(x, y) | Pointer::Motion(x, y) => {
                let p = at(*x, *y);
                sel.pointer = Some((self.monitor.clone(), p.0, p.1));
                if let Some(d) = sel.drag.as_mut().filter(|d| d.monitor == self.monitor) {
                    d.to = p;
                    d.back = (way(d.from.0, p.0, d.back.0, !d.moved), way(d.from.1, p.1, d.back.1, !d.moved));
                    d.moved |= (p.0 - d.from.0).abs().max((p.1 - d.from.1).abs()) >= SLACK;
                }
            }
            Pointer::Leave => {
                if sel.pointer.as_ref().is_some_and(|p| p.0 == self.monitor) {
                    sel.pointer = None;
                }
            }
            Pointer::Press { x, y, button: BTN_LEFT } => {
                let p = at(*x, *y);
                sel.pointer = Some((self.monitor.clone(), p.0, p.1));
                sel.drag = Some(Drag { monitor: self.monitor.clone(), from: p, to: p, moved: false, back: (false, false) });
                if !sel.film {
                    cx.out.push(Out::Contact(Ask::Ready(self.monitor.clone())));
                }
            }
            // Any other button calls it off.
            Pointer::Press { .. } => cx.out.push(Out::Contact(Ask::Cancel)),
            Pointer::Release { x, y, button: BTN_LEFT } => {
                let p = at(*x, *y);
                let Some(d) = sel.drag.as_mut().filter(|d| d.monitor == self.monitor) else { return };
                d.to = p;
                let (moved, from, back) = (d.moved, d.from, d.back);
                let Some(f) = sel.field(&self.monitor) else { return };
                let cut = if moved && sel.film { f.strip(from, p, back) } else if moved { f.cut(from, p) } else { f.click(from.0, from.1) };
                cx.out.push(Out::Contact(Ask::Take { monitor: self.monitor.clone(), cut }));
            }
            _ => {}
        }
    }

    fn key(&mut self, cx: &mut Cx, k: &Key) {
        if k.code == keys::ESC {
            cx.out.push(Out::Contact(Ask::Cancel));
        }
        if hints::asks(k) {
            cx.st.contact.sel.iter_mut().for_each(|s| s.line.turn());
            return;
        }
        // The loupe goes by pixels, ten of them with Shift.
        if cx.st.contact.sel.as_ref().is_some_and(|s| s.loupe.is_some()) {
            let n = if k.shift { 10 } else { 1 };
            let ask = match k.code {
                keys::LEFT => Ask::Step(-n, 0),
                keys::RIGHT => Ask::Step(n, 0),
                keys::UP => Ask::Step(0, -n),
                keys::DOWN => Ask::Step(0, n),
                keys::ENTER | keys::KPENTER | keys::SPACE => Ask::Pick,
                _ => return,
            };
            return cx.out.push(Out::Contact(ask));
        }
        // E and T, before the box or while it is drawn; once more, and it is
        // a plain one again.
        const E: u32 = 18;
        // A film has S, for its sound.
        const S: u32 = 31;
        if let (S, Some(s)) = (k.code, cx.st.contact.sel.as_mut().filter(|s| !s.over && s.film)) {
            s.sound = !s.sound;
            return;
        }
        let to = match k.code {
            E => To::Mark,
            _ => return,
        };
        if let Some(s) = cx.st.contact.sel.as_mut().filter(|s| !s.over && !s.film) {
            s.to = if s.to == to { To::Print } else { to };
        }
    }
}

/// Each screen's windows as they lie, the topmost first, cut to the screen;
/// and whether it is all one fullscreen window. From `j/clients` and
/// `j/monitors`.
pub fn windows(clients: &serde_json::Value, monitors: &serde_json::Value) -> Vec<(String, Vec<Rect>, bool)> {
    let num = |v: &serde_json::Value| v.as_f64().unwrap_or(0.0) as f32;
    // A workspace's name says which it is, whatever its number.
    let name = |v: &serde_json::Value| v["name"].as_str().unwrap_or("").to_string();
    let mut out = vec![];
    for m in monitors.as_array().into_iter().flatten() {
        let scale = num(&m["scale"]).max(0.1);
        let (w, h) = (num(&m["width"]) / scale, num(&m["height"]) / scale);
        let (w, h) = if m["transform"].as_i64().unwrap_or(0) % 2 == 1 { (h, w) } else { (w, h) };
        let (mx, my) = (num(&m["x"]), num(&m["y"]));
        let (here, special) = (name(&m["activeWorkspace"]), name(&m["specialWorkspace"]));
        let mut list: Vec<(i64, bool, i64, Rect)> = vec![];
        let mut full = false;
        for c in clients.as_array().into_iter().flatten() {
            if c["mapped"].as_bool() == Some(false) || c["hidden"].as_bool() == Some(true) || c["monitor"] != m["id"] {
                continue;
            }
            let ws = name(&c["workspace"]);
            let over = !special.is_empty() && ws == special;
            let pinned = c["pinned"].as_bool() == Some(true);
            if !(over || ws == here || pinned) {
                continue;
            }
            let whole = c["fullscreen"].as_i64().unwrap_or(0);
            full |= whole >= 2 && (over || special.is_empty());
            let tiled = !pinned && c["floating"].as_bool() != Some(true);
            let rank = if over { 0 } else if whole > 0 { 1 } else { 2 };
            let (x, y) = (num(&c["at"][0]) - mx, num(&c["at"][1]) - my);
            let r = if whole >= 2 { [0.0, 0.0, w, h] } else { [x.max(0.0), y.max(0.0), (x + num(&c["size"][0])).min(w), (y + num(&c["size"][1])).min(h)] };
            if r[2] - r[0] >= 8.0 && r[3] - r[1] >= 8.0 {
                list.push((rank, tiled, c["focusHistoryID"].as_i64().unwrap_or(0), r));
            }
        }
        list.sort_by_key(|l| (l.0, l.1, l.2));
        out.push((name(m), list.into_iter().map(|l| l.3).collect(), full));
    }
    out
}
