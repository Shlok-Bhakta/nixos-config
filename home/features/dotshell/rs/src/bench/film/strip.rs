// The strip under the picture: how it is drawn, and what is where on it.
//
// It is always as long as there is room for, so its scale changes with what
// is on it; while the pointer has hold of an end the scale stays (or gives
// way, if that is pulled past the strip's own end), and what is let go of
// glides to where it will lie. The pictures in it belong to the film, not to
// the piece: an end that moves uncovers them, it does not move them.
use super::pieces::{self, Piece, RATE};
use super::{shelf, Film, Grip, Hold};
use crate::contact::{put, shrink, Rect};
use crate::gfx::{Canvas, Pic};
use crate::osd::paint::Masks;
use crate::theme::*;
use crate::ui::dots::led_text;
use crate::ui::draw::fill_rect;
use crate::ui::flow::{Curve, Glide};
use crate::ui::{rrect, rrect_border};
use std::collections::HashMap;
use std::time::Instant;

/// The seconds' dots over it, the rows of holes, the pictures.
const RULE: f32 = 18.0;
const HOLES: f32 = 9.0;
const PICS: f32 = 46.0;
const LONG: f32 = HOLES + PICS + HOLES;
/// And under them, where there is something to be heard, how loud it is.
const LANE: f32 = 34.0;

/// All of it, with the air under it.
pub fn foot(loud: bool) -> f32 {
    under(f32::from(u8::from(loud)))
}

/// With so much of the lane under it.
pub fn under(lane: f32) -> f32 {
    RULE + LONG + LANE * lane + 14.0
}

/// Between two pieces, and the grip at an end.
const GAP: f32 = 3.0;
const GRIP: f32 = 6.0;
/// An end is had hold of this far outside and inside of it.
const OUTSIDE: f32 = 6.0;
const INSIDE: f32 = 12.0;
/// Holes, and the playhead's dots.
const HOLE: f32 = 8.0;
const DOT: f32 = 4.0;
/// A fade is had hold of at the pictures' upper edge: this far inside of the
/// end if there is none yet, and this far around that.
const CORNER: f32 = 14.0;
const AROUND_IT: f32 = 9.0;
pub const SETTLE: u64 = 200;
const AROUND: u64 = 140;
const LIGHT: u64 = 120;
/// How long a picture takes to come up.
pub const COMES: u64 = 160;
/// How dark the pieces are that are not meant.
const DARK: f32 = 0.42;

/// Where a piece lies, from its left to its right.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Spot {
    pub id: u32,
    pub l: f32,
    pub r: f32,
}

pub struct Strip {
    /// How high a piece is.
    tall: f32,
    /// The strip and the seconds over it.
    pub area: Rect,
    was: Vec<Spot>,
    run: Glide,
    /// Pieces that went, on their way out; true: into one that is there.
    gone: Vec<(Piece, Spot, bool)>,
    /// Those of which one came up over the other, before that.
    crossed: Vec<(u32, u32)>,
    goes: Glide,
    /// The piece in the pointer's hand.
    pub lift: Option<Spot>,
    lit: HashMap<u32, Glide>,
    /// So much of the film to a picture: what it was, what it is.
    level: Option<(u32, u32, Glide)>,
    /// The piece whose loudness was changed, and when: its number stays a
    /// moment.
    pub said: Option<(u32, Instant)>,
    /// The last step was that, by a key: another goes on with it.
    pub more: bool,
}

impl Strip {
    pub fn new() -> Strip {
        Strip { tall: LONG, area: [0.0; 4], was: vec![], run: Glide::still(1.0), gone: vec![], crossed: vec![], goes: Glide::still(1.0), lift: None, lit: HashMap::new(), level: None, said: None, more: false }
    }
}

impl Strip {
    /// So much of the lane is there.
    pub fn lane(&mut self, k: f32) {
        self.tall = LONG + LANE * k;
    }

    pub fn high(&self) -> f32 {
        self.tall
    }
}

fn laid(p: &[Piece], scale: f32, origin: f32) -> Vec<Spot> {
    p.iter().zip(pieces::starts(p)).map(|(q, s)| Spot { id: q.id, l: origin + s as f32 * scale, r: origin + (s + q.long()) as f32 * scale }).collect()
}

impl Strip {
    /// How large a sixtieth is, and where the first one begins.
    pub fn fits(&self, p: &[Piece]) -> (f32, f32) {
        ((self.area[2] - self.area[0]) / pieces::long(p).max(1) as f32, self.area[0])
    }

    /// How they will lie.
    pub fn fitted(&self, p: &[Piece]) -> Vec<Spot> {
        let (scale, origin) = self.fits(p);
        laid(p, scale, origin)
    }

    /// How they lie now.
    pub fn spots(&self, p: &[Piece], now: Instant) -> Vec<Spot> {
        let e = self.run.get(now);
        let mut v = self.fitted(p);
        if e < 1.0 {
            let mut edge = self.area[0];
            for s in &mut v {
                // (One that is new opens where its place is.)
                let (l, r) = self.was.iter().find(|w| w.id == s.id).map_or((edge, edge), |w| (w.l, w.r));
                edge = r;
                (s.l, s.r) = (l + (s.l - l) * e, r + (s.r - r) * e);
            }
        }
        for s in &mut v {
            if let Some(l) = self.lift.filter(|l| l.id == s.id) {
                *s = l;
            }
        }
        v
    }

    /// While the pointer has hold of something.
    pub(super) fn held(&self, p: &[Piece], h: &Hold, now: Instant) -> Vec<Spot> {
        let Grip::End(i, right) = h.what else {
            return if let Grip::Fade(..) = h.what { laid(p, h.scale, h.origin) } else { self.spots(p, now) };
        };
        let s = pieces::starts(p);
        let (mut scale, mut origin) = (h.scale, h.origin);
        if right {
            let edge = (s[i] + p[i].long()) as f32;
            if origin + edge * scale > h.at.max(self.area[2]) {
                scale = (h.at.max(self.area[2]) - origin) / edge;
            }
        } else {
            // What is right of it stays where it is.
            let end = origin + pieces::long(&h.was) as f32 * scale;
            let left = (s[s.len() - 1] - s[i]) as f32;
            if end - left * scale < h.at.min(self.area[0]) {
                scale = (end - h.at.min(self.area[0])) / left;
            }
            origin = end - s[s.len() - 1] as f32 * scale;
        }
        laid(p, scale, origin)
    }

    /// So many sixtieths is a pull by `by` pixels to `x`: past the strip's
    /// end it goes faster the further it is, as there is little room there.
    pub fn far(&self, by: f32, x: f32, right: bool, scale: f32) -> f32 {
        let past = if right { x - self.area[2] } else { self.area[0] - x }.max(0.0);
        let more = past * past / 6.0;
        (by + if right { more } else { -more }) / scale
    }

    /// The ith of them is in the hand, pulled by so much: where it would go
    /// among the others.
    pub fn lifts(&mut self, was: &[Piece], i: usize, by: f32) -> usize {
        let spots = self.fitted(was);
        let s = spots[i];
        self.lift = Some(Spot { l: s.l + by, r: s.r + by, ..s });
        // Past the middle of another, that one makes room.
        let others = spots.iter().enumerate().filter(|(j, _)| *j != i);
        others.filter(|(j, o)| if *j < i { s.l + by > (o.l + o.r) / 2.0 } else { s.r + by > (o.l + o.r) / 2.0 }).count()
    }

    /// They lie otherwise from now on, and come from `from`.
    pub fn glide(&mut self, from: Vec<Spot>, p: &[Piece], was: &[Piece], now: Instant) {
        // (Two that were one lie as that did.)
        let ends = |v: &[Spot]| v.first().zip(v.last()).map(|(a, b)| (a.l.round(), b.r.round()));
        let to = self.fitted(p);
        let cut = to.len() != from.len() && ends(&from) == ends(&to) && pieces::long(p) == pieces::long(was) && self.lift.is_none();
        // It all begins as bright as it was: what is new is as what it is of,
        // and what went into another lies on that until it has gone.
        let of = |a: &Piece, b: &Piece| a.of == b.of && a.a < b.b && b.a < a.b;
        for q in p.iter().filter(|q| !was.iter().any(|w| w.id == q.id)) {
            if let Some(g) = was.iter().find(|w| of(q, w)).and_then(|w| self.lit.get(&w.id)) {
                let k = g.get(now);
                self.lit.insert(q.id, Glide::still(k));
            }
        }
        self.gone = was.iter().zip(&from).filter(|(q, _)| !p.iter().any(|r| r.id == q.id)).map(|(q, s)| (*q, *s, cut && p.iter().any(|r| of(q, r)))).collect();
        self.crossed = was.windows(2).filter(|w| w[1].over > 0).map(|w| (w[0].id, w[1].id)).collect();
        self.goes = Glide::still(0.0);
        self.goes.go(1.0, now, 0, LIGHT, Curve::Out);
        if cut {
            self.run = Glide::still(1.0);
            return;
        }
        self.was = from;
        self.run = Glide::still(0.0);
        self.run.go(1.0, now, 0, if self.lift.is_some() { AROUND } else { SETTLE }, Curve::Out);
    }

    /// What is seen at `x`.
    pub fn when(&self, p: &[Piece], spots: &[Spot], x: f32) -> u32 {
        let s = pieces::starts(p);
        let i = spots.iter().rposition(|s| s.l <= x).unwrap_or(0);
        let Some(at) = spots.get(i) else { return 0 };
        let k = ((x - at.l) / (at.r - at.l).max(0.01)).clamp(0.0, 1.0);
        s[i] + ((k * p[i].long() as f32) as u32).min(p[i].long() - u32::from(i + 1 < p.len()))
    }

    /// Where `n` is.
    pub fn at(p: &[Piece], spots: &[Spot], n: u32) -> f32 {
        let i = pieces::at(p, n);
        let (Some(s), Some(q)) = (spots.get(i), p.get(i)) else { return 0.0 };
        s.l + (s.r - s.l) * ((n - pieces::starts(p)[i]) as f32 / q.long() as f32).min(1.0)
    }

    pub fn busy(&self, now: Instant) -> bool {
        self.run.busy(now) || self.goes.busy(now) || self.lit.values().any(|g| g.busy(now)) || self.level.is_some_and(|l| l.2.busy(now)) || self.said.is_some_and(|s| told(s.1, now) > 0.0)
    }
}

/// How much of a number is there still that was said `then`.
fn told(then: Instant, now: Instant) -> f32 {
    ((0.95 - now.saturating_duration_since(then).as_secs_f32()) / 0.2).clamp(0.0, 1.0)
}

/// "1:05.40", as its hundredths.
pub fn clock(n: u32) -> String {
    format!("{}:{:02}.{:02}", n / RATE / 60, n / RATE % 60, n % RATE * 100 / RATE)
}

impl Film {
    /// Its place is there, over `y`s of its own.
    pub fn stands(&mut self, area: Rect) {
        let [l, t, r, _] = area;
        self.strip.area = [l, t, r - shelf::ROOM, area[3]];
        self.shelf.all = [l, t, r, t + RULE + self.strip.tall];
    }

    /// Between which two something at this place would go: before the ith.
    pub fn between(&self, x: f32, y: f32, now: Instant) -> usize {
        let ([_, t, r, _], n) = (self.strip.area, self.now.len());
        if y < t - 6.0 || y > t + RULE + self.strip.tall + 6.0 || x > r {
            return n;
        }
        self.spots(now).iter().filter(|s| (s.l + s.r) / 2.0 < x).count()
    }

    /// What there is to take hold of at this place.
    pub fn grip(&self, x: f32, y: f32, now: Instant) -> Option<Grip> {
        let [l, t, r, _] = self.strip.area;
        let top = t + RULE;
        if !self.reels.is_empty() && self.plus(x, y) {
            return Some(Grip::More);
        }
        if self.reels.is_empty() || y < t - 6.0 || y >= top + self.strip.tall + 6.0 || x < l - 16.0 || x > r + 16.0 {
            return None;
        }
        let spots = self.spots(now);
        let meant = self.chosen_piece();
        // (Those of the one that is meant; they are seen.)
        if (top - 1.0..top + HOLES + 9.0).contains(&y) {
            let near = [false, true].into_iter().filter_map(|right| Some((right, (self.corner(meant, spots[meant], right)? - x).abs())));
            if let Some((right, _)) = near.filter(|n| n.1 <= AROUND_IT).min_by(|a, b| a.1.total_cmp(&b.1)) {
                return Some(Grip::Fade(meant, right));
            }
        }
        // The seconds and the upper holes are the playhead's.
        if y < top + HOLES {
            return Some(Grip::Head);
        }
        let mut near: Option<(f32, Grip)> = None;
        for (i, s) in spots.iter().enumerate() {
            let inside = INSIDE.min((s.r - s.l) / 3.0);
            for (right, d) in [(false, x - s.l), (true, s.r - x)] {
                // (Of two that meet, the end of the one that is meant.)
                let far = d.abs() - if i == meant { 3.0 } else { 0.0 };
                if d >= -OUTSIDE && d <= inside && near.is_none_or(|n| far < n.0) {
                    near = Some((far, Grip::End(i, right)));
                }
            }
        }
        if let Some((_, g)) = near {
            return Some(g);
        }
        // (Not the playhead, where there are several: a piece that was clicked
        // has it under the pointer, and is what one pulls next.)
        let i = spots.iter().rposition(|s| x >= s.l && x < s.r);
        if self.loud && y >= top + LONG {
            return i.map(Grip::Loud);
        }
        if self.now.len() < 2 {
            return Some(Grip::Head);
        }
        i.map(Grip::Piece)
    }

    /// Where a piece's fade ends, or could begin. None: there can be none, as
    /// another comes up there, or there is no room to say so.
    fn corner(&self, i: usize, s: Spot, right: bool) -> Option<f32> {
        let q = self.now.get(i)?;
        let crossed = if right { self.now.get(i + 1).is_some_and(|n| n.over > 0) } else { q.over > 0 };
        if crossed || s.r - s.l < 4.0 * CORNER {
            return None;
        }
        let scale = (s.r - s.l) / q.long() as f32;
        Some(if right { s.r - (q.outs as f32 * scale).max(CORNER) } else { s.l + (q.ins as f32 * scale).max(CORNER) })
    }

    /// Dots from one place to another.
    fn dotted(v: &mut Vec<(f32, f32, crate::ui::draw::Rgba)>, a: (f32, f32), b: (f32, f32), c: crate::ui::draw::Rgba) {
        let n = ((b.0 - a.0).hypot(b.1 - a.1) / DOT).round().max(1.0);
        v.extend((0..=n as u32).map(|i| i as f32 / n).map(|k| (a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k, c)));
    }

    /// Out of black and into it: what is dark is dark in the strip, with the
    /// light's way up over it.
    fn fades(cv: &mut Canvas, mask: &Masks, q: &Piece, s: Spot, top: f32, a: f32) {
        let scale = (s.r - s.l) / q.long() as f32;
        let (y0, y1) = (top + HOLES, top + HOLES + PICS);
        let mut dots = vec![];
        for (right, n) in [(false, q.ins), (true, q.outs)] {
            let w = n as f32 * scale;
            if n > 0 && w >= 2.0 {
                let (x0, x1) = if right { (s.r, s.r - w) } else { (s.l, s.l + w) };
                let (l, r) = (x0.min(x1).round() as i32, x0.max(x1).round() as i32);
                for x in (l..r).step_by(2) {
                    let k = ((x as f32 + 1.0 - x0) / (x1 - x0)).clamp(0.0, 1.0);
                    fill_rect(cv, x as f32, y0, (r - x).min(2) as f32, PICS, CRUST.a(a * 0.92 * (1.0 - k)));
                }
                Self::dotted(&mut dots, (x0 + (x1 - x0).signum() * 3.0, y1 - 2.5), (x1, y0 + 2.5), TEXT.a(a));
            }
        }
        put(cv, mask, &dots);
    }

    /// What one pulls those by.
    fn handles(&self, cv: &mut Canvas, mask: &Masks, i: usize, s: Spot, top: f32, a: f32) {
        for right in [false, true] {
            let Some(x) = self.corner(i, s, right) else { continue };
            let held = self.grips() == Some(Grip::Fade(i, right));
            let (x, y) = (x.round(), top + HOLES);
            rrect(cv, x - 6.0, y - 6.0, 12.0, 12.0, 6.0, if held { TEXT } else { LAVENDER }.a(a));
            put(cv, mask, &[(-2.0, -2.0), (2.0, -2.0), (-2.0, 2.0), (2.0, 2.0)].map(|(dx, dy)| (x + dx, y + dy, CRUST.a(a))));
        }
    }

    /// How loud a piece is, all along it, as it will be: its volume and its
    /// fades are in it.
    fn wave(&self, cv: &mut Canvas, mask: &Masks, q: &Piece, s: Spot, y: f32, a: f32, light: f32, now: Instant) {
        const ROWS: i32 = 3;
        let w = &self.waves[q.of];
        let scale = (s.r - s.l) / q.long() as f32;
        let mid = y + (LANE - 4.0) / 2.0;
        let c = if q.volume() == 0 { SURFACE2 } else { TEAL }.a(a * (0.45 + 0.55 * light));
        let mut dots = vec![];
        let mut x = s.l + GRIP + 4.0;
        while x < s.r - GRIP - 2.0 {
            let (j0, j1) = (((x - s.l) / scale) as u32, ((x + DOT - s.l) / scale) as u32);
            let (j0, j1) = (j0.min(q.long() - 1), j1.clamp(j0 + 1, q.long()));
            let top = (q.a + j0..q.a + j1).map(|n| w.get(n as usize).copied().unwrap_or(0)).max().unwrap_or(0) as f32 / 255.0;
            let up = |n: u32, t: u32| if n > 0 { (t as f32 / n as f32).min(1.0) } else { 1.0 };
            // (Muted, it is there still, and dark.)
            let k = if q.mute { q.loud } else { q.volume() } as f32 / 100.0 * up(q.ins, j0) * up(q.outs, q.long() - j1);
            // (By the ear, that is, not by the number: quiet music is no line.)
            let high = (top * k).min(1.0).cbrt() * (ROWS as f32 + 0.5);
            let n = high as i32;
            // (The next one is as bright as it is near.)
            if n > 0 && n < ROWS {
                let c = c.a(c.3 * high.fract());
                dots.extend([-n - 1, n + 1].map(|i| (x.round() + 0.5, mid + i as f32 * DOT, c)));
            }
            for i in -n..=n {
                // (More than there can be is cut off, and is heard to be.)
                let c = if n > 0 && i.abs() == n && top * k > 1.0 { RED.a(c.3) } else { c };
                dots.push((x.round() + 0.5, mid + i as f32 * DOT, if n == 0 { c.a(c.3 * 0.45) } else { c }));
            }
            x += DOT;
        }
        put(cv, mask, &dots);
        // How loud, while that is pulled and a moment after.
        let held = self.hold.as_ref().is_some_and(|h| h.moved && matches!(h.what, Grip::Loud(i) if self.now.get(i).is_some_and(|p| p.id == q.id)));
        let a = a * if held { 1.0 } else { self.strip.said.filter(|s| s.0 == q.id).map_or(0.0, |s| told(s.1, now)) };
        if a > 0.0 {
            let text = q.volume().to_string();
            let w = crate::ui::dots::led_text_w(&text);
            let mut x = ((s.l + s.r - w) / 2.0).round();
            // (Beside the playhead, not under it.)
            let i = self.now.iter().position(|p| p.id == q.id).map_or(0, |i| pieces::starts(&self.now)[i]);
            let head = s.l + (self.head as f32 - i as f32) * scale;
            if head > x - 13.0 && head < x + w + 13.0 {
                x = (head + if head + w + 28.0 < s.r { 14.0 } else { -14.0 - w }).round();
            }
            rrect(cv, x - 8.0, y, w + 16.0, LANE - 3.0, 6.0, CRUST.a(0.94 * a));
            led_text(cv, x, y + 2.0, &text, TEXT.a(a), 0.0, 1);
        }
    }

    /// One comes up over the other from `l` to `r`.
    fn crossed(cv: &mut Canvas, mask: &Masks, (l, r): (f32, f32), top: f32, a: f32) {
        if r - l < 3.0 {
            return;
        }
        let (y0, y1) = (top + HOLES, top + HOLES + PICS);
        fill_rect(cv, l, y0, r - l, PICS, CRUST.a(0.5 * a));
        let mut dots = vec![];
        for (from, to) in [(y1 - 2.5, y0 + 2.5), (y0 + 2.5, y1 - 2.5)] {
            Self::dotted(&mut dots, (l + 1.5, from), (r - 1.5, to), TEXT.a(a));
        }
        put(cv, mask, &dots);
    }

    /// A small picture as large as the strip has it.
    fn thumb(&mut self, of: usize, n: u32) -> Option<(&Pic, Instant)> {
        let r = &self.reels[of];
        let s = self.small.get_mut(of)?;
        let k = r.picture(n);
        let j = s.which.partition_point(|w| *w <= k).max(1) - 1;
        // (The nearer one of the two.)
        let j = if s.which.get(j + 1).is_some_and(|b| r.slot(*b).abs_diff(n) < r.slot(s.which[j]).abs_diff(n)) { j + 1 } else { j };
        let (p, came) = s.px[j].as_ref()?;
        if s.thumbs[j].is_none() {
            let w = (PICS * p.width() as f32 / p.height() as f32).round().clamp(4.0, 400.0) as u32;
            s.thumbs[j] = Some(Pic::new(shrink(p.data(), (p.width(), p.height()), (w, PICS as u32))));
        }
        Some((s.thumbs[j].as_ref()?, *came))
    }

    pub fn wide(&self, of: usize) -> f32 {
        let (w, h) = self.reels[of].size;
        (PICS * w as f32 / h as f32).round().clamp(4.0, 400.0)
    }

    /// The step of another film, when the first one's is that: its pictures
    /// may be narrower, and are never further apart than one is wide either.
    /// Always the same share of it, so that all change at once.
    pub fn steps(&self, of: usize, step: u32) -> u32 {
        let k = (self.wide(of) / self.wide(0)).log2().floor() as i32;
        if k < 0 { (step >> -k).max(1) } else { step << k.min(6) }
    }

    /// The pictures of a piece, one for every step of its film.
    fn pics(&mut self, cv: &mut Canvas, q: &Piece, s: Spot, y: f32, step: u32, a: f32, now: Instant) {
        let step = self.steps(q.of, step);
        let scale = (s.r - s.l) / q.long() as f32;
        let zero = s.l - q.a as f32 * scale;
        let (l, r) = (s.l.round() as i32, s.r.round() as i32);
        let long = self.reels[q.of].long;
        let wide = self.wide(q.of) as i32;
        let (y0, y1) = (y as i32, (y + PICS) as i32);
        let mut i = q.a / step;
        let mut had = l - 3;
        while i * step < q.b {
            let (x0, x1) = ((zero + (i * step) as f32 * scale).round() as i32, (zero + ((i + 1) * step) as f32 * scale).round() as i32);
            i += 1;
            if x1 <= l || x0 >= r || x1 - had < 3 {
                continue;
            }
            had = x1;
            let Some((pic, came)) = self.thumb(q.of, (i * step - step / 2 - 1).min(long - 1)) else { continue };
            let up = (now.saturating_duration_since(came).as_secs_f32() * 1000.0 / COMES as f32).min(1.0);
            // (Its middle; and as often as it takes, while there is too much room.)
            let mut x = x0 + ((x1 - x0 - wide) / 2).min(0);
            while x < x1 {
                cv.draw_part(pic, x, y0, [x.max(x0).max(l), y0, (x + wide).min(x1).min(r), y1], a * up);
                x += wide;
            }
        }
    }

    fn piece(&mut self, cv: &mut Canvas, mask: &Masks, q: &Piece, s: Spot, top: f32, a: f32, now: Instant) {
        let light = self.strip.lit.get(&q.id).map_or(0.0, |g| g.get(now));
        let up = self.strip.lift.is_some_and(|l| l.id == q.id);
        let top = if up { top - 5.0 } else { top };
        let tall = self.strip.tall;
        let (l, r) = ((s.l + GAP / 2.0).round(), (s.r - GAP / 2.0).round().max((s.l + GAP / 2.0).round() + 2.0));
        if up {
            rrect(cv, l - 3.0, top - 1.0, r - l + 6.0, tall + 8.0, 6.0, CRUST.a(0.6 * a));
        }
        rrect(cv, l, top, r - l, tall, 3.0, CRUST.a(a));
        let inner = Spot { l: s.l.max(l + 1.0), r: s.r.min(r - 1.0), ..s };
        if inner.r > inner.l {
            let shade = a * (DARK + (1.0 - DARK) * light);
            let level = self.strip.level;
            match level {
                Some((old, new, g)) if g.get(now) < 1.0 => {
                    self.pics(cv, q, s, top + HOLES, old, shade, now);
                    self.pics(cv, q, s, top + HOLES, new, shade * g.get(now), now);
                }
                Some((_, new, _)) => self.pics(cv, q, s, top + HOLES, new, shade, now),
                None => {}
            }
        }
        let i = self.now.iter().position(|p| p.id == q.id);
        if r - l > 4.0 {
            Self::fades(cv, mask, q, Spot { l, r, ..s }, top, a * (0.5 + 0.5 * light));
        }
        if tall > LONG {
            self.wave(cv, mask, q, Spot { l, r, ..s }, top + LONG, a * ((tall - LONG) / LANE).min(1.0), light, now);
        }
        // Its holes, which are the film's too.
        let scale = (s.r - s.l) / q.long() as f32;
        let from = (s.l - q.a as f32 * scale).rem_euclid(HOLE);
        let c = TEXT.a(a * (0.22 + 0.4 * light));
        let mut dots = vec![];
        let mut x = l + (from - l).rem_euclid(HOLE);
        while x < r {
            if x > l + 3.0 && x < r - 3.0 {
                dots.push((x.round() + 0.5, top + HOLES / 2.0, c));
                dots.push((x.round() + 0.5, top + LONG - HOLES / 2.0, c));
            }
            x += HOLE;
        }
        put(cv, mask, &dots);
        rrect_border(cv, l, top, r - l, tall, 3.0, SURFACE2.a(a * (1.0 - light) * 0.8));
        if light > 0.0 {
            for d in 0..2 {
                let d = d as f32;
                rrect_border(cv, l - d, top - d, r - l + 2.0 * d, tall + 2.0 * d, 3.0 + d, LAVENDER.a(a * light));
            }
        }
        // The grips, of the one that is meant, and of one the pointer is at.
        let held = self.grips();
        for right in [false, true] {
            let on = i.is_some_and(|i| held == Some(Grip::End(i, right)));
            let k = if on { 1.0 } else { light };
            if k <= 0.0 || r - l < 3.0 * GRIP {
                continue;
            }
            let x = if right { r - GRIP } else { l };
            rrect(cv, x, top, GRIP, tall, 3.0, if on { TEXT } else { LAVENDER }.a(a * k));
            let n: Vec<_> = (-1..=1).map(|j| (x + GRIP / 2.0, top + tall / 2.0 + j as f32 * 5.0, CRUST.a(a * k))).collect();
            put(cv, mask, &n);
        }
        if let Some(i) = i.filter(|_| light > 0.0) {
            self.handles(cv, mask, i, Spot { l, r, ..s }, top, a * light);
        }
    }

    /// All of it, `a` of the way there. `row`: where the signs are, whose
    /// ends have the time: the playhead's, and all.
    pub fn foot(&mut self, cv: &mut Canvas, mask: &Masks, now: Instant, row: (f32, f32), a: f32) {
        if self.reels.is_empty() || a <= 0.0 {
            return;
        }
        let meant = self.chosen_piece();
        let first = self.strip.lit.is_empty();
        for (i, p) in self.now.iter().enumerate() {
            let to = f32::from(u8::from(i == meant));
            let g = self.strip.lit.entry(p.id).or_insert(Glide::still(if first { to } else { 0.0 }));
            g.toward(to, now, LIGHT);
        }
        // So much of the first film to a picture that they are never further
        // apart than one is wide. (The others: `steps`.)
        let scale = self.strip.fits(&self.now).0;
        let wide = self.wide(0);
        let step = 1u32 << (wide / scale).max(1.0).log2().floor().min(24.0) as u32;
        if !self.held() {
            self.strip.level = match self.strip.level {
                None => Some((step, step, Glide::still(1.0))),
                Some((_, new, g)) if new != step && !g.busy(now) => {
                    let mut g = Glide::still(0.0);
                    g.go(1.0, now, 0, SETTLE, Curve::Even);
                    Some((new, step, g))
                }
                same => same,
            };
        }
        let [_, t, _, _] = self.strip.area;
        let top = t + RULE;
        let spots = self.spots(now);
        // The seconds.
        let every = [6, 30, 60, 300, 600, 1800, 3600, 18000];
        let k = every.iter().position(|e| *e as f32 * scale >= 14.0).unwrap_or(every.len() - 1);
        let (small, big) = (every[k], every.get(k + 1).copied().unwrap_or(54000));
        let all = pieces::long(&self.now);
        let dots: Vec<_> = (0..=all / small).map(|i| i * small).map(|n| (Strip::at(&self.now, &spots, n).round() + 0.5, t + RULE / 2.0 - 0.5, if n % big == 0 { OVERLAY1 } else { SURFACE2 }.a(a))).collect();
        put(cv, mask, &dots);
        // The pieces: those that go, those that are there, the one in the hand;
        // and over them those that go into one of these.
        let going = 1.0 - self.strip.goes.get(now);
        if going <= 0.0 {
            self.strip.gone.clear();
        }
        let up = self.strip.lift.map(|l| l.id);
        let gone = self.strip.gone.clone();
        for (q, s, _) in gone.iter().filter(|g| !g.2) {
            self.piece(cv, mask, q, *s, top, a * going, now);
        }
        for last in [false, true] {
            for (i, s) in spots.iter().enumerate().filter(|(_, s)| (Some(s.id) == up) == last) {
                let q = self.now[i];
                self.piece(cv, mask, &q, *s, top, a, now);
            }
        }
        // (Not before that one has its light.)
        for (q, s, _) in gone.iter().filter(|g| g.2) {
            self.piece(cv, mask, q, *s, top, a * (2.0 * going).min(1.0), now);
        }
        // What comes up over another: as they lie now, on their way there and
        // back as well, and as it would be if this were let go of.
        let would = self.hold.iter().flat_map(|h| &h.over).filter(|o| o.1 > 0).map(|o| o.0);
        let is = (1..self.now.len()).filter(|i| self.now[*i].over > 0 && up.is_none_or(|u| u != self.now[*i].id && u != self.now[*i - 1].id));
        let mut pairs: Vec<(u32, u32, f32)> = is.chain(would).map(|i| (self.now[i - 1].id, self.now[i].id, 1.0)).collect();
        if up.is_none() && (going > 0.0 || self.strip.run.busy(now)) {
            for (l, r) in &self.strip.crossed {
                if !pairs.iter().any(|p| (p.0, p.1) == (*l, *r)) {
                    let k = if gone.iter().any(|g| g.0.id == *l || g.0.id == *r) { going } else { 1.0 };
                    pairs.push((*l, *r, k));
                }
            }
        }
        let find = |id: u32| spots.iter().chain(gone.iter().map(|g| &g.1)).find(|s| s.id == id).copied();
        for (l, r, k) in pairs {
            if let Some((l, r)) = find(l).zip(find(r)) {
                Self::crossed(cv, mask, (r.l, l.r), top, a * k);
            }
        }
        // The playhead: a column of dots, and its head among the seconds.
        if up.is_none() {
            let x = Strip::at(&self.now, &spots, self.head).round() + 0.5;
            fill_rect(cv, x - 2.5, t + RULE - 1.0, 5.0, self.strip.tall + 6.0, CRUST.a(0.55 * a));
            let c = TEXT.a(a);
            let mut dots = vec![(x, t + 5.5, c), (x - DOT, t + 5.5, c), (x + DOT, t + 5.5, c), (x - DOT, t + 9.5, c), (x + DOT, t + 9.5, c), (x, t + 9.5, c)];
            let mut y = t + 13.5;
            while y < top + self.strip.tall + 4.0 {
                dots.push((x, y, c));
                y += DOT;
            }
            put(cv, mask, &dots);
        }
        // Where what is held over it would go.
        if let Some(i) = self.drop {
            let x = spots.get(i).map_or_else(|| spots.last().map_or(0.0, |s| s.r), |s| s.l).round() + 0.5;
            fill_rect(cv, x - 4.0, t, 8.0, RULE + self.strip.tall + 4.0, CRUST.a(0.8 * a));
            let n = ((RULE + self.strip.tall) / DOT) as i32;
            let dots: Vec<_> = (0..=n).flat_map(|j| [-0.5, 0.5].map(|d| (x + d * DOT, t + 2.0 + j as f32 * DOT, LAVENDER.a(a)))).collect();
            put(cv, mask, &dots);
        }
        self.draw_shelf(cv, now, a);
        let (y, h) = row;
        let y = y + ((h - 27.0) / 2.0).floor();
        led_text(cv, self.strip.area[0] + 2.0, y, &clock(self.head), TEXT.a(a), 0.0, 1);
        let end = clock(all);
        led_text(cv, self.shelf.all[2] - 2.0 - crate::ui::dots::led_text_w(&end), y, &end, OVERLAY1.a(a), 0.0, 1);
    }
}
