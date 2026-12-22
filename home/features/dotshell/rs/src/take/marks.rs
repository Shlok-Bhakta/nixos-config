// The dots round what is filmed: a ring just outside it, as wide as the gap
// between two windows. Each side is a surface of its own that ends where the
// film begins, so there is nothing of the shell over it that could show in
// it, and nothing for the compositor to blend there. A side the screen has
// no room for is left out; of a whole screen there is none. That one has the
// bar's sign, and when a fullscreen window covers the bar, a lamp in the
// corner: it is in the film, but nothing films unseen.
use super::Take;
use crate::contact::{put, Rect};
use crate::gfx::Canvas;
use crate::osd::paint::Masks;
use crate::theme::*;
use crate::ui::draw::{fill_rect, Rgba};
use crate::ui::flow::Glide;
use crate::ui::rrect;
use crate::view::{Cx, Spec, View};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::time::Instant;

/// Its width: a dot with one pixel on either side.
pub const WIDE: f32 = 5.0;
const PITCH: f32 = 8.0;
/// The dots light up one after the other while the recorder starts, and
/// would be done in this; it is there long before.
const LEAD: u64 = 1100;
const TURN: u64 = 120;
const GO: u64 = 160;
/// The lamp's surface, and how far from the corner.
const LAMP: f32 = 11.0;
const CORNER: i32 = 5;

/// Where the dots are, clockwise from the top left.
fn dots(r: Rect) -> Vec<(f32, f32)> {
    // Along a side, from its middle, so both its ends are alike.
    let along = |a: f32, b: f32| {
        let n = ((b - a) / PITCH).floor().max(1.0);
        let from = a + ((b - a - (n - 1.0) * PITCH) / 2.0).floor();
        (0..n as i32).map(move |i| from + i as f32 * PITCH + 0.5)
    };
    let [l, t, rt, b] = [r[0].floor(), r[1].floor(), r[2].ceil(), r[3].ceil()];
    let h = WIDE / 2.0;
    let mut v: Vec<_> = along(l, rt).map(|x| (x, t - h)).collect();
    v.extend(along(t, b).map(|y| (rt + h, y)));
    v.extend(along(l, rt).map(|x| (x, b + h)).collect::<Vec<_>>().into_iter().rev());
    v.extend(along(t, b).map(|y| (l - h, y)).collect::<Vec<_>>().into_iter().rev());
    v
}

/// The ring round `r`, with the screen's (dx, dy) at the canvas's top left:
/// `ink` says a dot's colour by how far round it is (0-1).
pub fn ring(cv: &mut Canvas, mask: &Masks, r: Rect, (dx, dy): (f32, f32), k: f32, ink: impl Fn(f32) -> Rgba) {
    let ([l, t], [rt, b]) = ([r[0].floor() - dx, r[1].floor() - dy], [r[2].ceil() - dx, r[3].ceil() - dy]);
    let ground = CRUST.a(0.9 * k);
    // (From the canvas' edge on: what is left of it is rounded another way.)
    let mut fill = |x: f32, y: f32, x1: f32, y1: f32| {
        let (x, y) = (x.max(0.0), y.max(0.0));
        if x1 > x && y1 > y {
            fill_rect(cv, x, y, x1 - x, y1 - y, ground);
        }
    };
    fill(l - WIDE, t - WIDE, rt + WIDE, t);
    fill(l - WIDE, b, rt + WIDE, b + WIDE);
    fill(l - WIDE, t, l, b);
    fill(rt, t, rt + WIDE, b);
    let all = dots(r);
    let n = all.len() as f32;
    let (w, h) = (cv.width() as f32, cv.height() as f32);
    let here: Vec<_> = all
        .into_iter()
        .enumerate()
        .map(|(i, (x, y))| (x - dx, y - dy, ink((i as f32 + 0.5) / n)))
        .filter(|d| d.0 > -2.0 && d.1 > -2.0 && d.0 < w + 2.0 && d.1 < h + 2.0)
        .map(|(x, y, c)| (x, y, c.a(c.3 * k)))
        .collect();
    put(cv, mask, &here);
}

/// The surfaces' places on a screen that is `size` large.
pub fn sides(r: Rect, size: (f32, f32)) -> Vec<Rect> {
    let [l, t, rt, b] = [r[0].floor(), r[1].floor(), r[2].ceil(), r[3].ceil()];
    let (x0, x1) = ((l - WIDE).max(0.0), (rt + WIDE).min(size.0));
    let mut v = vec![];
    if t >= WIDE {
        v.push([x0, t - WIDE, x1, t]);
    }
    if rt + WIDE <= size.0 {
        v.push([rt, t, rt + WIDE, b]);
    }
    if b + WIDE <= size.1 {
        v.push([x0, b, x1, b + WIDE]);
    }
    if l >= WIDE {
        v.push([l - WIDE, t, l, b]);
    }
    v
}

/// How they look; the surfaces draw this.
pub struct Marks {
    around: Rect,
    /// 0-1, once round.
    lead: Glide,
    /// 1: it is being filmed.
    on: Glide,
    /// 0: gone.
    there: Glide,
    /// 1: the lamp is needed.
    lamp: Glide,
}

impl Marks {
    pub fn new(around: Rect, now: Instant) -> Marks {
        let mut m = Marks { around, lead: Glide::still(0.0), on: Glide::still(0.0), there: Glide::still(1.0), lamp: Glide::still(0.0) };
        m.lead.go(1.0, now, 0, LEAD, crate::ui::flow::Curve::Even);
        m
    }
    pub fn on(&mut self, now: Instant) {
        self.on.toward(1.0, now, TURN);
    }
    /// A fullscreen window has the screen, or no longer.
    pub fn covered(&mut self, yes: bool, now: Instant) {
        self.lamp.toward(if yes { 1.0 } else { 0.0 }, now, GO);
    }
    /// Told to end: light again until the recorder is gone.
    pub fn off(&mut self, now: Instant) {
        self.on.toward(0.0, now, TURN);
    }
    pub fn go(&mut self, now: Instant) {
        self.there.toward(0.0, now, GO);
    }
    pub fn gone(&self, now: Instant) -> bool {
        self.there.get(now) <= 0.0
    }
    fn busy(&self, now: Instant) -> bool {
        // (Red, how far the others were is no longer seen.)
        self.on.busy(now) || self.there.busy(now) || self.on.end() == 0.0 && self.lead.busy(now)
    }
    fn draw(&self, cv: &mut Canvas, mask: &Masks, at: (f32, f32), now: Instant) {
        let (lead, on) = (self.lead.get(now), self.on.get(now));
        ring(cv, mask, self.around, at, self.there.get(now), |i| {
            let c = if i < lead { TEXT.a(0.95) } else { TEXT.a(0.3) };
            crate::coffee::mix(c, RED, on)
        });
    }
}

/// The lamp, in the corner of a screen that is filmed whole.
pub struct LampView {
    mask: Masks,
    busy: bool,
}

impl LampView {
    pub fn new() -> LampView {
        LampView { mask: Masks::new(6), busy: true }
    }
}

impl View for LampView {
    fn spec(&self) -> Spec {
        Spec { layer: Layer::Overlay, anchor: Anchor::TOP | Anchor::RIGHT, exclusive: -1, keyboard: KeyboardInteractivity::None, namespace: "dotshell-take", margin: (CORNER, CORNER, 0, 0) }
    }
    fn size(&mut self, _: &mut Cx) -> (u32, u32) {
        (LAMP as u32, LAMP as u32)
    }
    fn draw(&mut self, cx: &mut Cx, cv: &mut Canvas) {
        self.busy = false;
        let Some(m) = &cx.st.take.marks else { return };
        let k = m.lamp.get(cx.now) * m.there.get(cx.now);
        if k > 0.0 {
            rrect(cv, 0.0, 0.0, LAMP, LAMP, LAMP / 2.0, CRUST.a(0.9 * k));
            let c = crate::coffee::mix(TEXT.a(0.95), RED, m.on.get(cx.now));
            put(cv, &self.mask, &[(LAMP / 2.0, LAMP / 2.0, c.a(c.3 * k))]);
        }
        self.busy = m.busy(cx.now) || m.lamp.busy(cx.now);
    }
    fn input(&self) -> Option<Vec<(i32, i32, i32, i32)>> {
        Some(vec![])
    }
    fn animating(&self, _: Instant) -> bool {
        self.busy
    }
}

/// One side.
pub struct MarksView {
    side: Rect,
    mask: Masks,
    busy: bool,
}

impl MarksView {
    pub fn new(side: Rect) -> MarksView {
        MarksView { side, mask: Masks::new(6), busy: true }
    }
}

impl View for MarksView {
    fn spec(&self) -> Spec {
        Spec {
            layer: Layer::Overlay,
            anchor: Anchor::TOP | Anchor::LEFT,
            exclusive: -1,
            keyboard: KeyboardInteractivity::None,
            namespace: "dotshell-take",
            margin: (self.side[1] as i32, 0, 0, self.side[0] as i32),
        }
    }
    fn size(&mut self, _: &mut Cx) -> (u32, u32) {
        ((self.side[2] - self.side[0]) as u32, (self.side[3] - self.side[1]) as u32)
    }
    fn draw(&mut self, cx: &mut Cx, cv: &mut Canvas) {
        let Take { marks, .. } = &cx.st.take;
        let Some(m) = marks else {
            self.busy = false;
            return;
        };
        m.draw(cv, &self.mask, (self.side[0], self.side[1]), cx.now);
        self.busy = m.busy(cx.now);
    }
    fn input(&self) -> Option<Vec<(i32, i32, i32, i32)>> {
        Some(vec![])
    }
    fn animating(&self, _: Instant) -> bool {
        self.busy
    }
}
