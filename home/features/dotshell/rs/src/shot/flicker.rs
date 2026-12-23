// The flicker checker: looks at every frame of a recording, not samples, for
// what the eye catches as a flash. A 16 px tile that shows one thing, then
// for one to three frames another, then the first again (A-B-A) is one,
// unless what came and went is something passing over: that is somewhere
// next to it in the frame before or after. Used by the tour
// (DOTSHELL_TOUR_FLICKER), by the views' tests, and on any raw recording
// (`--shot flicker <raw>`, see run()).
//
// Two more kinds: what is under everything (the `ground`) shows through for
// a moment between two things, even if they are not the same (a hand-over
// with a hole in it); and something in calm surroundings that is another
// picture from one frame to the next (`pops`), or a light that swells and
// fades and drops in one frame.
//
// Regions that glow or turn by design (`lively`) are only held to not
// blinking: their light as a whole may not drop or leap for a frame or two.

pub const T: usize = 16;
/// How different two tiles are (mean of the channels' differences, 0-255)
/// to count as the same, and as another picture. A card's faint fill on the
/// panel is about 8.
const SAME: f32 = 0.6;
const OTHER: f32 = 3.5;
/// How far something passes over in a frame.
const REACH: i32 = 96;
/// How many frames a flash may last.
const LAST: usize = 3;
/// And a hole between two things: longer, it is two separate things.
const HOLE: u8 = 8;
/// So many frames after it was asked to a surface may still go: its place is
/// kept until another has it, and that one's size is agreed on first.
const LATE: u64 = 6;
/// So many frames after it was asked for a fold may begin.
const WAIT: u64 = 8;
/// So many tiles that all jump alike did.
const JUMP: usize = 6;
/// How much light (an 8 px spot's mean, 0-255) a place may lose in a frame
/// where it swells and fades: a swell of 0.9 s loses about 4 at its fastest,
/// cut off it loses 14 to 70.
const FALL: f32 = 10.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Flash {
    /// The frame it began on, and how many it lasted.
    pub frame: u64,
    pub frames: usize,
    pub what: &'static str,
    /// Around the tiles that did it.
    pub at: (usize, usize, usize, usize),
    pub tiles: usize,
}

/// A region watched for its light alone.
pub type Rect = (usize, usize, usize, usize);

#[derive(Default)]
pub struct Checker {
    w: usize,
    h: usize,
    /// The last few frames, newest last, as RGB (over black).
    past: Vec<Vec<u8>>,
    /// For how many frames each tile has been the same to the pixel: most of
    /// them are, and need no closer look.
    still: Vec<u8>,
    n: u64,
    /// The frames something was asked for on.
    asked: Vec<u64>,
    /// The frames a finger (or a held button) took what is there along on.
    fingers: Vec<u64>,
    pub found: Vec<Flash>,
    /// What was let pass because it was asked for: called back on its way,
    /// or two requests that close together; or as something that went by
    /// between others.
    pub excused: usize,
    /// What is there when nothing else is, as RGB, for the holes.
    pub ground: Option<Vec<u8>>,
    /// The tiles of the next frame that a surface lies over: whatever it
    /// shows there, it is no hole (a card's own ground is much like the
    /// desktop's).
    pub solid: Vec<bool>,
    /// The frames a dropdown or the blind was asked to come or go on.
    /// (and whether to come).
    turned: Vec<(u64, bool)>,
    /// For how many frames each tile has shown just that, and whether there
    /// was something before.
    bare: Vec<(u8, bool)>,
    /// What was another picture at once: not a flash, but nothing should
    /// (a surface that comes or goes does, see `swap`).
    pub pops: Vec<Flash>,
    swaps: Vec<u64>,
    /// What flew over in which frame, faster than `REACH` can tell.
    flew: Vec<(u64, Rect)>,
}

fn luma(p: &[u8]) -> f32 {
    (p[0] as f32 + p[1] as f32 + p[2] as f32) / 3.0
}

impl Checker {
    /// Something was asked for just before the next frame: what is on the
    /// move may turn round there.
    pub fn asked(&mut self) {
        self.asked.push(self.n);
    }

    /// A dropdown, or the blind, was asked to `come` or to go just before
    /// the next frame.
    pub fn turned(&mut self, come: bool) {
        self.turned.push((self.n, come));
    }

    /// A finger takes what is there along with the next frame: what goes the
    /// other way by itself may then seem to go to and fro. (That it is the
    /// same picture that does is still asked.)
    pub fn finger(&mut self) {
        self.fingers.push(self.n);
    }

    /// In the next frame something flies over the rest here, by its own
    /// account: what it covers for a moment is there again after it.
    pub fn flies(&mut self, over: Rect) {
        self.flew.push((self.n, over));
    }

    /// The next frame is the last one again.
    pub fn skip(&mut self) {
        self.n += 1;
    }

    /// A whole surface comes or goes with the next frame.
    pub fn swap(&mut self) {
        self.swaps.push(self.n);
    }

    /// Something was asked for on the frame that is `i` in `past`, or up
    /// to `ago` before.
    fn asked_at(&self, i: usize, ago: u64) -> bool {
        let f = self.n + 1 + i as u64 - self.past.len() as u64;
        self.asked.iter().any(|a| *a <= f && a + ago >= f)
    }

    /// Between frames `a` and `z` one thing was asked for, and then another.
    fn there_and_back(&self, a: usize, z: usize) -> bool {
        let from = self.n + 1 - (self.past.len() - 1 - a) as u64;
        // (A dropdown opened and closed.)
        if self.turned.iter().filter(|f| f.0 + LATE >= from && f.0 <= self.n).count() > 1 {
            return true;
        }
        // (What is put away fades first: the rest follows up to WAIT later.)
        self.asked_at(a + 1, WAIT) && self.asked_at(z, 4) && self.asked.iter().filter(|f| **f + WAIT >= from).count() > 1
    }

    /// Whether the picture `from`, moved by this much, is what `to` shows
    /// in a tile.
    fn moved(&self, from: &[u8], to: &[u8], x: usize, y: usize, dx: i32, dy: i32) -> bool {
        let (x1, y1) = ((x + T).min(self.w), (y + T).min(self.h));
        let (sx, sy, n) = (x as i32 - dx, y as i32 - dy, (x1 - x) * 3);
        if sx < 0 || sy < 0 || sx + (x1 - x) as i32 > self.w as i32 || sy + (y1 - y) as i32 > self.h as i32 {
            return false;
        }
        let most = (1.5 * (n * (y1 - y)) as f32) as u32;
        let mut sum = 0u32;
        (0..y1 - y).all(|k| {
            let (a, o) = (((y + k) * self.w + x) * 3, ((sy as usize + k) * self.w + sx as usize) * 3);
            sum += to[a..a + n].iter().zip(&from[o..o + n]).map(|(p, q)| p.abs_diff(*q) as u32).sum::<u32>();
            sum <= most
        })
    }

    /// Something moved near a tile (up to REACH above or below it) between
    /// frame `i` and the one before.
    fn stirs(&self, i: usize, x: usize, y: usize) -> bool {
        let top = y.saturating_sub(REACH as usize) / T * T;
        i > 0 && (top..(y + REACH as usize).min(self.h)).step_by(T).any(|yy| self.diff(&self.past[i - 1], &self.past[i], x, yy) > SAME)
    }

    /// The same picture on the move, from `a` through its neighbour to `z`:
    /// on one way (lines of text come round, dots in a row do), or, if that
    /// was `asked`, called back.
    fn moving(&self, a: usize, z: usize, x: usize, y: usize, asked: bool) -> bool {
        [(0, 1), (1, 0)].into_iter().any(|(h, v)| {
            let ways = |p: usize, q: usize| [1, -1].map(|s| (1..=REACH).any(|d| self.moved(&self.past[p], &self.past[q], x, y, h * d * s, v * d * s)));
            let (on, then) = (ways(a, a + 1), ways(z - 1, z));
            on[0] && then[0] || on[1] && then[1] || asked && (on[0] || on[1]) && (then[0] || then[1])
        })
    }

    /// The last few frames next to each other, to see what was found.
    pub fn strip(&self, file: &str) {
        let n = self.past.len();
        let Some(mut pm) = tiny_skia::Pixmap::new((self.w * n) as u32, self.h as u32) else { return };
        for (i, f) in self.past.iter().enumerate() {
            for (y, row) in f.chunks_exact(self.w * 3).enumerate() {
                let at = (y * self.w * n + i * self.w) * 4;
                for (o, p) in pm.data_mut()[at..at + self.w * 4].chunks_exact_mut(4).zip(row.chunks_exact(3)) {
                    o.copy_from_slice(&[p[0], p[1], p[2], 255]);
                }
            }
        }
        let _ = pm.save_png(file);
    }

    /// The next frame, RGBA (premultiplied, so what is clear is black).
    pub fn push(&mut self, px: &[u8], w: usize, h: usize, lively: &[Rect]) {
        if (w, h) != (self.w, self.h) {
            if self.w > 0 {
                self.found.push(Flash { frame: self.n, frames: 0, what: "the surface changed size", at: (0, 0, w, h), tiles: 0 });
            }
            (self.w, self.h) = (w, h);
            self.past.clear();
        }
        let mut rgb = vec![0; w * h * 3];
        for (o, p) in rgb.chunks_exact_mut(3).zip(px.chunks_exact(4)) {
            o.copy_from_slice(&p[..3]);
        }
        if self.past.len() == LAST + 3 {
            self.past.remove(0);
        }
        self.past.push(rgb);
        self.stills();
        self.look(lively);
        self.jumps(lively);
        self.holes();
        self.at_once(lively);
        self.n += 1;
    }

    fn stills(&mut self) {
        let cols = self.w.div_ceil(T);
        self.still.resize(cols * self.h.div_ceil(T), 0);
        let [.., a, b] = &self.past[..] else { return self.still.fill(0) };
        for (y, tiles) in self.still.chunks_mut(cols.max(1)).enumerate() {
            let rows = y * T..((y + 1) * T).min(self.h);
            for (x, n) in tiles.iter_mut().enumerate() {
                let same = rows.clone().all(|r| {
                    let at = (r * self.w + x * T) * 3..(r * self.w + ((x + 1) * T).min(self.w)) * 3;
                    a[at.clone()] == b[at]
                });
                *n = if same { n.saturating_add(1) } else { 0 };
            }
        }
    }

    /// Whether the tile was the same in the last `n` frames and the one before.
    fn stood(&self, x: usize, y: usize, n: usize) -> bool {
        self.still[y / T * self.w.div_ceil(T) + x / T] as usize >= n
    }

    /// Several tiles as one find, if they are enough.
    fn find(&self, hit: &[(usize, usize)], frame: u64, frames: usize, what: &'static str) -> Option<Flash> {
        // One tile alone is the tip of something moving, not a flash.
        if hit.len() < 3 {
            return None;
        }
        let x0 = hit.iter().map(|t| t.0).min()?;
        let y0 = hit.iter().map(|t| t.1).min()?;
        let x1 = hit.iter().map(|t| t.0 + T).max()?.min(self.w);
        let y1 = hit.iter().map(|t| t.1 + T).max()?.min(self.h);
        Some(Flash { frame, frames, what, at: (x0, y0, x1 - x0, y1 - y0), tiles: hit.len() })
    }

    /// What stood still before and is there again after, and is a few pixels
    /// off for one frame between: the same picture in all of these places,
    /// moved alike, and most of what changed at all. (A strip between two
    /// cards that pass may look like it, among much else that moves.) Nothing
    /// that was asked for looks like that, so nothing excuses it; only a
    /// finger that goes against what moves by itself may be a pixel or two out.
    fn jumps(&mut self, lively: &[Rect]) {
        let [.., w, a, m, z] = &self.past[..] else { return };
        let n = self.past.len();
        let frame = self.n - 1;
        if self.found.iter().any(|f| f.frame == frame && f.tiles >= JUMP) {
            return;
        }
        let inside = |x: usize, y: usize| lively.iter().any(|r| x + T > r.0 && x < r.0 + r.2 && y + T > r.1 && y < r.1 + r.3);
        let (mut off, mut all) = (vec![], 0);
        for y in (0..self.h).step_by(T) {
            for x in (0..self.w).step_by(T) {
                if !self.stood(x, y, 2) && !inside(x, y) && self.diff(a, m, x, y) > OTHER {
                    all += 1;
                    if self.diff(a, z, x, y) <= SAME {
                        off.push((x, y));
                    }
                }
            }
        }
        if off.len() < JUMP {
            return;
        }
        let finger = self.fingers.iter().any(|f| *f + 3 > self.n);
        let ways = (if finger { 3 } else { 1 }..=12).flat_map(|d| [(0, d), (0, -d), (d, 0), (-d, 0)]);
        let of = |(dx, dy): (i32, i32)| (off.iter().copied().filter(|t| self.moved(a, m, t.0, t.1, dx, dy)).collect::<Vec<_>>(), (dx, dy));
        let (most, (dx, dy)) = ways.map(of).max_by_key(|hit| hit.0.len()).unwrap_or_default();
        // (Called back on its way it was on that way before, there or where it
        // came from. And a row of dots that goes by looks the same again soon.)
        let still = |x: usize, y: usize| self.diff(w, a, x, y) <= SAME;
        let from = |t: &(usize, usize)| ((t.0 as i32 - dx) as usize, (t.1 as i32 - dy) as usize);
        let stood = most.iter().filter(|t| still(t.0, t.1) && still(from(t).0, from(t).1) && !self.moving(n - 3, n - 1, t.0, t.1, false)).count();
        if stood >= JUMP && 2 * stood > most.len() && 2 * most.len() > all {
            let f = self.find(&most, frame, 1, "it jumps");
            self.found.extend(f);
        }
    }

    /// Where something was, then the bare ground, and now something again.
    /// (Asked for twice in between, it was closed and opened.)
    fn holes(&mut self) {
        let Some(ground) = self.ground.take().filter(|g| g.len() == self.w * self.h * 3) else { return };
        let mut bare = std::mem::take(&mut self.bare);
        bare.resize(self.w.div_ceil(T) * self.h.div_ceil(T), (u8::MAX, false));
        let mut hit: std::collections::BTreeMap<u8, Vec<(usize, usize)>> = Default::default();
        let mut tiles = bare.iter_mut();
        let mut solid = std::mem::take(&mut self.solid).into_iter();
        for y in (0..self.h).step_by(T) {
            for x in (0..self.w).step_by(T) {
                let Some(b) = tiles.next() else { continue };
                if !solid.next().unwrap_or(false) && self.diff(&self.past[self.past.len() - 1], &ground, x, y) <= 2.0 * SAME {
                    b.0 = b.0.saturating_add(1);
                    continue;
                }
                if b.1 && (1..=HOLE).contains(&b.0) {
                    hit.entry(b.0).or_default().push((x, y));
                }
                *b = (0, true);
            }
        }
        self.bare = bare;
        self.ground = Some(ground);
        for (k, tiles) in hit {
            let from = self.n - k as u64;
            // (All of a card; a gap that goes by is thin.)
            let mut core: std::collections::HashSet<_> = tiles.iter().copied().filter(|(x, y)| [y.wrapping_sub(T), y + T].iter().all(|yy| tiles.contains(&(*x, *yy)))).collect();
            // (In one piece.)
            let mut most = 0;
            while let Some(first) = core.iter().next().copied() {
                let (mut next, mut size) = (vec![first], 0);
                core.remove(&first);
                while let Some((x, y)) = next.pop() {
                    size += 1;
                    next.extend([(x.wrapping_sub(T), y), (x + T, y), (x, y.wrapping_sub(T)), (x, y + T)].into_iter().filter(|t| core.remove(t)));
                }
                most = most.max(size);
            }
            let Some(f) = self.find(&tiles, from, k as usize, "a hole between two things").filter(|f| f.tiles >= 90 && most >= 40) else { continue };
            // A dropdown asked for once has to come without one; closed and
            // opened again it is what was asked for. So is what comes into a
            // place that was free, or closed, before it was asked to come.
            // Where no dropdown did it, two requests do: toasts come and go.
            // (It goes up to LATE frames after it was asked to.)
            let turned: Vec<_> = self.turned.iter().filter(|a| a.0 + LATE >= from && a.0 <= self.n).collect();
            let later = |a: u64| a > from && a <= self.n;
            let twice = turned.is_empty() && self.asked.iter().filter(|a| **a + LATE >= from && **a <= self.n).count() > 1;
            if twice || turned.len() > 1 || turned.iter().any(|a| later(a.0)) || turned.iter().all(|a| !a.1) && self.asked.iter().any(|a| later(*a)) {
                self.excused += 1;
            } else {
                self.found.push(f);
            }
        }
    }

    /// The frame before the last, against the one before that: another
    /// picture at once where nothing moves.
    fn at_once(&mut self, lively: &[Rect]) {
        let n = self.past.len();
        if n < 4 || self.swaps.iter().any(|s| *s + 1 == self.n) {
            return;
        }
        let f = |i: usize| &self.past[n - 4 + i];
        let inside = |x: usize, y: usize| lively.iter().any(|r| x + T > r.0 && x < r.0 + r.2 && y + T > r.1 && y < r.1 + r.3);
        let calm = |x: usize, y: usize| {
            let (x0, y0) = (x.saturating_sub(2 * T), y.saturating_sub(2 * T));
            (y0..(y + 3 * T).min(self.h)).step_by(T).all(|yy| (x0..(x + 3 * T).min(self.w)).step_by(T).all(|xx| self.diff(f(0), f(1), xx, yy) <= SAME && self.diff(f(2), f(3), xx, yy) <= SAME))
        };
        let near = |x: usize, y: usize| (1..=6).any(|d| [(0, d), (0, -d), (d, 0), (-d, 0)].iter().any(|(dx, dy)| self.moved(f(1), f(2), x, y, *dx, *dy)));
        let mut hit = vec![];
        for y in (0..self.h).step_by(T) {
            for x in (0..self.w).step_by(T) {
                if !self.stood(x, y, 2) && !inside(x, y) && self.diff(f(1), f(2), x, y) > OTHER && calm(x, y) && !near(x, y) {
                    hit.push((x, y));
                }
            }
        }
        if let Some(f) = self.find(&hit, self.n - 1, 0, "another picture at once") {
            self.pops.push(f);
        }
    }

    /// Holds a light that swells and fades to not dropping: call it after
    /// each frame, for where that is (not for what is written in `but`).
    pub fn glows(&mut self, (r, but): (Rect, Rect)) {
        let [.., w4, w3, z, a, b] = &self.past[..] else { return };
        if self.swaps.iter().any(|s| *s + 1 == self.n) {
            return;
        }
        let mean = |f: &[u8], x: usize, y: usize| {
            let mut s = 0u32;
            for yy in y..y + 8 {
                s += f[(yy * self.w + x) * 3..(yy * self.w + x + 8) * 3].iter().map(|v| *v as u32).sum::<u32>();
            }
            s as f32 / 192.0
        };
        let written = |x: usize, y: usize| x + 8 > but.0 && x < but.0 + but.2 && y + 8 > but.1 && y < but.1 + but.3;
        let fall = |x: usize, y: usize| if written(x, y) { 0.0 } else { mean(a, x, y) - mean(b, x, y) };
        let (w, h) = (self.w.min(r.0 + r.2).saturating_sub(8), self.h.min(r.1 + r.3).saturating_sub(8));
        let mut hit = vec![];
        for y in (r.1..h).step_by(8) {
            for x in (r.0..w).step_by(8) {
                // (What was on its way down already only fades.)
                if fall(x, y) <= FALL || fall(x, y) < 2.5 * (mean(z, x, y) - mean(a, x, y)) {
                    continue;
                }
                // (Light that only moved on is there next to it, or some of
                // it, if it moved onto something as bright.)
                let round = |v: usize, from: usize, to: usize| (v.saturating_sub(24).max(from)..(v + 25).min(to)).step_by(8);
                let (mut up, mut down) = (0.0, 0.0);
                for f in round(y, r.1, h).flat_map(|yy| round(x, r.0, w).map(move |xx| (xx, yy))).map(|(xx, yy)| fall(xx, yy)) {
                    if f > 0.0 { down += f } else { up -= f }
                }
                // (And what was not there four frames ago came by: into
                // something as bright, next to nothing of it shows.)
                let came = [w4, w3, z].iter().any(|f| mean(f, x, y) - mean(b, x, y) <= FALL);
                if up < if came { 0.001 } else { 0.02 } * down {
                    hit.push((x, y));
                }
            }
        }
        // (A dot is on two at least; one alone is the edge of one that went
        // into a brighter.)
        if let Some(h) = hit.first().filter(|_| hit.len() > 1) {
            self.found.push(Flash { frame: self.n - 1, frames: 1, what: "a glow drops at once", at: (h.0, h.1, 8, 8), tiles: hit.len() });
        }
    }

    fn diff(&self, a: &[u8], b: &[u8], x: usize, y: usize) -> f32 {
        let (x1, y1) = ((x + T).min(self.w), (y + T).min(self.h));
        let mut sum = 0u32;
        for yy in y..y1 {
            let (s, e) = ((yy * self.w + x) * 3, (yy * self.w + x1) * 3);
            sum += a[s..e].iter().zip(&b[s..e]).map(|(p, q)| p.abs_diff(*q) as u32).sum::<u32>();
        }
        sum as f32 / ((x1 - x) * (y1 - y) * 3) as f32
    }

    /// How much is drawn in a tile (0: one flat colour).
    fn busy(&self, a: &[u8], x: usize, y: usize) -> f32 {
        let (x1, y1) = ((x + T).min(self.w), (y + T).min(self.h));
        let (mut lo, mut hi) = (255.0f32, 0.0f32);
        for yy in y..y1 {
            for p in a[(yy * self.w + x) * 3..(yy * self.w + x1) * 3].chunks_exact(3) {
                lo = lo.min(luma(p));
                hi = hi.max(luma(p));
            }
        }
        hi - lo
    }

    /// Whether what `of` shows in the tile, over the `ground` it is on
    /// otherwise, is in `other` too, a little way off: something passing.
    /// (Cut off by an edge it passes under, or fading as it goes, it still
    /// has the same shape.)
    fn passing(&self, of: &[u8], ground: &[u8], other: &[u8], x: usize, y: usize) -> bool {
        let (x1, y1) = ((x + T).min(self.w), (y + T).min(self.h));
        let mut spots: Vec<(i32, i32, [f32; 3], [f32; 3])> = vec![];
        let mut own = 0.0;
        for yy in y..y1 {
            for xx in x..x1 {
                let i = (yy * self.w + xx) * 3;
                let g = [0, 1, 2].map(|c| ground[i + c] as f32);
                let d = [0, 1, 2].map(|c| of[i + c] as f32 - g[c]);
                let e = d.iter().map(|v| v * v).sum::<f32>();
                if e > 12.0 {
                    own += e;
                    spots.push((xx as i32, yy as i32, d, g));
                }
            }
        }
        let fits = |dx: i32, dy: i32| {
            let (mut dot, mut size) = (0.0f32, 0.0f32);
            for (sx, sy, d, g) in &spots {
                let (ox, oy) = (sx + dx, sy + dy);
                if ox < 0 || oy < 0 || ox >= self.w as i32 || oy >= self.h as i32 {
                    return false;
                }
                let i = (oy as usize * self.w + ox as usize) * 3;
                for c in 0..3 {
                    let v = other[i + c] as f32 - g[c];
                    dot += v * d[c];
                    size += v * v;
                }
            }
            size > 0.04 * own && dot > 0.85 * (own * size).sqrt()
        };
        // (Down or across, or down while it still comes in from the side.)
        (1..=REACH).any(|d| fits(0, d) || fits(0, -d) || fits(d, 0) || fits(-d, 0)) || (1..=24).any(|x| (1..=REACH / 2).any(|y| fits(x, y) || fits(-x, y) || fits(x, -y) || fits(-x, -y)))
    }

    fn look(&mut self, lively: &[Rect]) {
        let n = self.past.len();
        let inside = |x: usize, y: usize| lively.iter().any(|r| x + T > r.0 && x < r.0 + r.2 && y + T > r.1 && y < r.1 + r.3);
        // All of it, and what glows by design: how much light each of the
        // frames has there.
        let whole = (0, 0, self.w, self.h);
        let light = |f: &Vec<u8>, r: &Rect| {
            let row = |y: usize| f[(y * self.w + r.0) * 3..(y * self.w + (r.0 + r.2).min(self.w)) * 3].iter().map(|v| *v as u32).sum::<u32>() as u64;
            (r.1..(r.1 + r.3).min(self.h)).map(row).sum::<u64>() as f32 + 1.0
        };
        let lights: Vec<(Rect, Vec<f32>)> = lively.iter().chain([&whole]).map(|r| (*r, self.past.iter().map(|f| light(f, r)).collect())).collect();
        for k in 1..=LAST {
            if n < k + 2 {
                return;
            }
            let (a, z) = (n - 2 - k, n - 1);
            let mut hit: Vec<(usize, usize)> = vec![];
            let mut both = 0;
            let from = self.n + 1 - (n - 1 - a) as u64;
            let finger = self.fingers.iter().any(|f| *f >= from && *f <= self.n);
            let called = (a + 1..=z).any(|i| self.asked_at(i, 1));
            let soon = (a + 1..=z).any(|i| self.asked_at(i, 4));
            for y in (0..self.h).step_by(T) {
                for x in (0..self.w).step_by(T) {
                    if self.stood(x, y, k + 1) || inside(x, y) || self.diff(&self.past[a], &self.past[z], x, y) > SAME {
                        continue;
                    }
                    if !(a + 1..z).all(|m| self.diff(&self.past[a], &self.past[m], x, y) > OTHER) {
                        continue;
                    }
                    // Flown over in every one of the frames it was different in.
                    if (from..from + (z - a - 1) as u64).all(|f| self.flew.iter().any(|(n, r)| *n == f && x + T > r.0 && x < r.0 + r.2 && y + T > r.1 && y < r.1 + r.3)) {
                        continue;
                    }
                    // Over plain ground something may just be passing.
                    let plain = self.busy(&self.past[a], x, y) < 40.0;
                    // (Only what was on its way can be called back: what
                    // stood still and jumped, just then too, flashed.)
                    let back = called && (self.stirs(a, x, y) || self.there_and_back(a, z));
                    if (plain || back) && (self.passing(&self.past[a + 1], &self.past[a], &self.past[a], x, y) || self.passing(&self.past[z - 1], &self.past[z], &self.past[z], x, y)) {
                        continue;
                    }
                    if self.moving(a, z, x, y, back || finger) {
                        continue;
                    }
                    // On its way already when it was called back: what it had
                    // uncovered is covered again.
                    if called && self.stirs(a, x, y) {
                        both += 1;
                        continue;
                    }
                    // Or what had only just begun to fade in: turned back
                    // while it was faint (bright words make about 40), or
                    // going up and down again a step at a time.
                    let far: Vec<f32> = (a + 1..z).map(|m| self.diff(&self.past[a], &self.past[m], x, y)).collect();
                    let hump = matches!(far[..], [up, top, down] if up < 0.7 * top && down < 0.7 * top);
                    if called && (hump || far.iter().all(|d| *d < 5.0 * OTHER)) {
                        both += 1;
                        continue;
                    }
                    // Both ways for the asking: two requests a few frames
                    // apart (what arrives shows up to four later).
                    if self.there_and_back(a, z) {
                        both += 1;
                        continue;
                    }
                    hit.push((x, y));
                }
            }
            self.excused += usize::from(both >= 3);
            // Between things that cross at speed, before (or set off just
            // then) and after, something went by: a spot no bigger than a few
            // words, or a thin strip of bare card or panel. (More of it while a
            // finger or a request has things go against each other.)
            let low = hit.iter().map(|t| t.1).min().unwrap_or(0);
            let busy = hit.iter().all(|t| (self.asked_at(a + 1, 1) || self.stirs(a, t.0, t.1)) && self.stirs(z, t.0, t.1));
            let thin = hit.len() < 24 && hit.iter().all(|t| t.1 <= low + T && self.busy(&self.past[a], t.0, t.1) < 12.0);
            // (Or it came with a dropdown and moved off a bare spot at once;
            // or it was a line in what set off for something asked a little
            // before: a card fades before its room folds.)
            let off = hit.len() < 8 && hit.iter().all(|t| (self.asked_at(a + 1, 6) || self.busy(&self.past[a], t.0, t.1) < 12.0) && self.stirs(z, t.0, t.1));
            if hit.len() >= 3 && (busy || finger || off) && (hit.len() < if finger || soon { 13 } else { 8 } || thin) {
                self.excused += 1;
                hit.clear();
            }
            let f = self.find(&hit, self.n + 1 - z as u64 + a as u64, k, "there and back");
            // (Here and there a bit of what a finger takes along one way and
            // something else the other, all over it.)
            // (Or a line that it had just brought in at the edge.)
            let f = f.filter(|f| !finger || f.tiles * 12 * T * T > f.at.2 * f.at.3 && f.at.3 > T);
            self.found.extend(f);
            // Its light as a whole.
            // (What was called back half-way may have grown and shrunk; it
            // may not have gone.)
            let held = if called { (0.3, 3.0) } else if k == 1 { (0.94, 1.06) } else { (0.8, 1.25) };
            for (i, (r, light)) in lights.iter().enumerate() {
                let (low, high) = if called || i == lively.len() { held } else { (0.75, 1.3) };
                let (la, lz) = (light[a], light[z]);
                let mids = &light[a + 1..z];
                let blinks = mids.iter().all(|m| *m < low * la.min(lz)) || mids.iter().all(|m| *m > high * la.max(lz));
                // (A dropdown opened over another and closed again at once.)
                if blinks && *r != whole && self.there_and_back(a, z) {
                    self.excused += 1;
                } else if blinks {
                    self.found.push(Flash { frame: self.n + 1 - z as u64 + a as u64, frames: k, what: if *r == whole { "all of it blinks" } else { "its light blinks" }, at: *r, tiles: 0 });
                }
            }
        }
    }
}

/// Edges on the move. One jitters if, with nobody asking for anything, it
/// turns back and then back again within a few frames, or steps out from
/// where it rested and is there again. (To turn round once, smoothly, is no
/// jitter: a card that is still being uncovered while the list it is in
/// scrolls. That what is laid out goes one way only is tested where it is
/// laid out, ui/flow.rs.)
#[derive(Default)]
pub struct Edges {
    /// Where each was on the last frames, newest last.
    seen: std::collections::HashMap<String, Vec<f32>>,
    asked: u64,
    finger: u64,
    n: u64,
    pub found: Vec<Flash>,
}

impl Edges {
    /// This frame's edges by name; `asked`: something was asked for since
    /// the last one (whatever turns, turns for that).
    /// `finger`: one takes them along, while they may be on a way of their own.
    pub fn push(&mut self, asked: bool, finger: bool, edges: impl Iterator<Item = (String, f32)>) {
        self.n += 1;
        if asked {
            self.asked = self.n;
        }
        if finger {
            self.finger = self.n;
        }
        let finger = self.finger > 0 && self.n < self.finger + 7;
        let mut next = std::collections::HashMap::new();
        for (name, v) in edges {
            let mut past = self.seen.remove(&name).unwrap_or_default();
            past.push(v);
            if past.len() > 7 {
                past.remove(0);
            }
            // (An answer shows a frame after it was asked for, at most two.)
            let quiet = (self.n - self.asked).saturating_sub(1).min(7) as usize;
            let own = &past[past.len().saturating_sub(quiet)..];
            if if finger { own.len() == 7 && turns(own) > 3 } else { jitters(own) } {
                self.found.push(Flash { frame: self.n - 1, frames: 1, what: "an edge jitters", at: (v as usize, own[own.len() - 2] as usize, 0, 0), tiles: 0 });
                eprintln!("flicker: {name}: {own:?}");
                past.clear();
            }
            next.insert(name, past);
        }
        self.seen = next;
    }
}

/// How often that turns round.
fn turns(at: &[f32]) -> usize {
    let moves: Vec<f32> = at.windows(2).map(|w| w[1] - w[0]).filter(|s| *s != 0.0).collect();
    moves.windows(2).filter(|w| w[0] * w[1] < 0.0).count()
}

fn jitters(at: &[f32]) -> bool {
    let steps: Vec<f32> = at.windows(2).map(|w| w[1] - w[0]).collect();
    let n = steps.len();
    if n < 3 || steps[n - 1] == 0.0 {
        return false;
    }
    // The last step turns; so did one up to four before it.
    let moves: Vec<(usize, f32)> = steps.iter().copied().enumerate().filter(|s| s.1 != 0.0).collect();
    let turns: Vec<usize> = moves.windows(2).filter(|w| w[0].1 * w[1].1 < 0.0).map(|w| w[1].0).collect();
    let twice = turns.len() > 1 && turns[turns.len() - 1] == n - 1 && n - 1 - turns[turns.len() - 2] <= 4;
    // At rest, away for up to three frames, and there again.
    let back = (1..=3).any(|k| n > k + 1 && steps[n - 2 - k] == 0.0 && at[n] == at[n - 1 - k] && steps[n - 1 - k] != 0.0);
    twice || back
}

/// The notifications' ring and the margin beside it, in a panel whose corner
/// is at (x, y): its dots' light swells and fades, and never drops. And the
/// number in it, that counts.
pub fn ring(x: i32, y: i32) -> (Rect, Rect) {
    let at = |dx: i32, dy: i32, w: usize, h: usize| ((x + dx).max(0) as usize, (y + dy).max(0) as usize, w, h);
    (at(0, 22, 96, 96), at(34, 50, 36, 32))
}

/// What glows and turns by design in a dropdown whose corner is at (x, y),
/// and is only held to not blinking: the notifications' ring (it swells and
/// takes an arrival's dot) and the margin that dot flies up in; a settings
/// page's toy with its number, the media deck's disc and level line.
pub fn lively(panel: &str, x: i32, y: i32) -> Vec<Rect> {
    let at = |dx: i32, dy: i32, w: usize, h: usize| ((x + dx).max(0) as usize, (y + dy).max(0) as usize, w, h);
    match panel {
        "Notif" => vec![at(0, 14, 100, 100), at(0, 114, 28, 560)],
        // (From the dial's top to the matrix's foot, or its number's.)
        page => vec![at(0, 74, 392, match page { "Light" => 414, "Sound" => 352, _ => 322 }), at(16, 620, 520, 70)],
    }
}

/// Where a view says something flies over the rest of it.
pub fn flying(view: &dyn crate::view::View) -> impl Iterator<Item = Rect> + '_ {
    view.hits().iter().filter(|h| h.id == "flying").map(|h| (h.x.max(0.0) as usize, h.y.max(0.0) as usize, h.w.ceil() as usize + 1, h.h.ceil() as usize + 1))
}

/// The edges of a surface that must not turn back: the dropdown's lower one,
/// each card's, and the gaps between cards.
pub fn edges(name: &str, view: &dyn crate::view::View) -> Vec<(String, f32)> {
    let mut edges = vec![];
    if let Some(r) = view.input().filter(|_| name == "dotshell-panel").and_then(|r| r.first().copied()) {
        edges.push((format!("{name} bottom"), (r.1 + r.3) as f32));
    }
    let mut cards: Vec<_> = view.hits().iter().filter(|h| h.id.starts_with("card:")).collect();
    cards.sort_by(|a, b| a.y.total_cmp(&b.y));
    // (Where the list's window cuts a card, that is not the card's edge.)
    let cut = view.hits().iter().find(|h| h.id == "list").map_or(f32::MAX, |h| h.y + h.h);
    for (i, h) in cards.iter().enumerate() {
        edges.push((format!("{name} {} top", h.id), h.y));
        if h.y + h.h < cut {
            edges.push((format!("{name} {} bottom", h.id), h.y + h.h));
        }
        if let Some(o) = cards.get(i + 1) {
            edges.push((format!("{name} {} to {}", h.id, o.id), o.y - h.y - h.h));
        }
    }
    edges
}

/// A view's frames looked over in a test: fails on the first flicker, and
/// on a surface that changes size while it is up.
#[cfg(test)]
#[derive(Default)]
pub struct Guard {
    pixels: Checker,
    edges: Edges,
    seed: u32,
    /// Something takes the list along with the next frame (Checker::finger).
    pub finger: bool,
}

#[cfg(test)]
impl Guard {
    /// One for each run of random numbers: one, or DOTSHELL_SEEDS=<from>-<to>.
    pub fn each() -> impl Iterator<Item = Guard> {
        let many = std::env::var("DOTSHELL_SEEDS").ok().and_then(|s| s.split_once('-').and_then(|(a, b)| Some(a.parse().ok()?..b.parse().ok()?)));
        many.unwrap_or(0..1).map(|seed: u32| {
            eprintln!("seed {seed}");
            Guard { seed: seed.wrapping_mul(7919), ..Default::default() }
        })
    }
    pub fn look(&mut self, pm: &crate::gfx::Canvas, name: &str, view: &dyn crate::view::View, lively: &[Rect], asked: bool) {
        flying(view).for_each(|r| self.pixels.flies(r));
        if asked {
            self.pixels.asked();
        }
        if self.finger {
            self.pixels.finger();
        }
        // Over a dark desktop.
        let mut px = pm.pixmap().unwrap().data().to_vec();
        for p in px.chunks_exact_mut(4) {
            let clear = 255 - p[3] as u32;
            for (c, under) in [24, 24, 37, 255].into_iter().enumerate() {
                p[c] += (under * clear / 255) as u8;
            }
        }
        self.pixels.push(&px, pm.width() as usize, pm.height() as usize, lively);
        self.edges.push(asked, self.finger, edges(name, view).into_iter());
        if let (false, Ok(dir)) = (self.pixels.found.is_empty(), std::env::var("DOTSHELL_FLICKER_SEEN")) {
            self.pixels.strip(&format!("{dir}/{name}.png"));
        }
        assert!(self.pixels.found.is_empty() && self.edges.found.is_empty(), "{:?} {:?}", self.pixels.found, self.edges.found);
    }
    /// Holds the ring there to not dropping its light, as of this frame.
    pub fn ring(&mut self, at: (Rect, Rect)) {
        self.pixels.glows(at);
        assert!(self.pixels.found.is_empty(), "{:?}", self.pixels.found);
    }
    /// Something flies over the rest there in the next frame.
    pub fn flies(&mut self, over: Rect) {
        self.pixels.flies(over);
    }
    /// The next of a fixed run of random numbers, below `n`.
    pub fn dice(&mut self, n: u32) -> u32 {
        self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.seed >> 16) % n
    }
    /// So many words, never the same line twice.
    pub fn words(&mut self, n: u32) -> String {
        const W: [&str; 20] = ["amber", "birch", "cobalt", "drift", "ember", "fjord", "grove", "harbor", "jasper", "kelp", "lumen", "maple", "onyx", "quartz", "ridge", "sable", "tundra", "velvet", "willow", "zephyr"];
        (0..n).map(|_| W[self.dice(20) as usize]).collect::<Vec<_>>().join(" ")
    }
}

/// `--shot flicker <raw>`: checks raw RGBA frames (a file or a fifo).
/// DOTSHELL_FLICKER=<w>x<h>[:<x>,<y>,<w>,<h>] is the frames' size and the
/// part looked at; DOTSHELL_FLICKER_LIVELY=<x>,<y>,<w>,<h>[;...] what glows by
/// design, in the frames' coordinates. DOTSHELL_FLICKER_SEEN=<dir> gets the
/// frames round each find, and DOTSHELL_FLICKER_BREAK=blank|jump:<frame>[,...]
/// spoils some on the way in, to see them caught.
///
/// A screen recording does too, at the rate the screen has and without loss
/// (what is asked for is not known then: what turns round for it is a find):
///
///   ffmpeg -i rec.mkv -f rawvideo -pix_fmt rgba - | DOTSHELL_FLICKER=... dotshell --shot flicker /dev/stdin
pub fn run(raw: &str) -> i32 {
    use std::io::Read;
    let size = std::env::var("DOTSHELL_FLICKER").unwrap_or_else(|_| "1920x1080".into());
    let (size, part) = size.split_once(':').unwrap_or((&size, ""));
    let nums = |s: &str, c: char| s.split(c).filter_map(|v| v.parse::<usize>().ok()).collect::<Vec<_>>();
    let wh = nums(size, 'x');
    let &[w, h] = wh.as_slice() else { return 1 };
    let p = nums(part, ',');
    let &[cx, cy, cw, ch] = (if p.len() == 4 { p.as_slice() } else { &[0, 0, w, h] }) else { return 1 };
    let lively: Vec<Rect> = std::env::var("DOTSHELL_FLICKER_LIVELY").unwrap_or_default().split(';').filter_map(|r| match nums(r, ',')[..] {
        [x, y, w, h] => Some((x.saturating_sub(cx), y.saturating_sub(cy), w, h)),
        _ => None,
    }).collect();
    let spoil = spoilt();
    let seen = std::env::var("DOTSHELL_FLICKER_SEEN");
    let Ok(mut f) = std::fs::File::open(raw) else { return 1 };
    let mut c = Checker::default();
    let mut frame = vec![0u8; w * h * 4];
    let mut crop = Vec::with_capacity(cw * ch * 4);
    while f.read_exact(&mut frame).is_ok() {
        crop.clear();
        for y in cy..(cy + ch).min(h) {
            crop.extend_from_slice(&frame[(y * w + cx) * 4..(y * w + cx + cw) * 4]);
        }
        if spoil.1.contains(&c.n) {
            broken(&mut crop, cw, &spoil.0);
        }
        let had = c.found.len();
        c.push(&crop, cw, ch, &lively);
        if let (true, Ok(dir)) = (c.found.len() > had, &seen) {
            c.strip(&format!("{dir}/{:05}.png", c.n - 1));
        }
    }
    println!("{} frames, {} flashes", c.n, c.found.len());
    for f in &c.found {
        println!("{}", line(f));
    }
    i32::from(!c.found.is_empty())
}

pub fn line(f: &Flash) -> String {
    let (x, y, w, h) = f.at;
    format!("frame {} ({} ms), {} frames, at {x},{y} {w}x{h}, {} tiles: {}", f.frame, f.frame * 1000 / 60, f.frames, f.tiles, f.what)
}

/// DOTSHELL_FLICKER_BREAK=blank|jump:<n>[,<n>...]: how, and when.
pub fn spoilt() -> (String, Vec<u64>) {
    let s = std::env::var("DOTSHELL_FLICKER_BREAK").unwrap_or_default();
    s.split_once(':').map_or_else(Default::default, |(how, at)| (how.into(), at.split(',').filter_map(|n| n.parse().ok()).collect()))
}

/// A frame spoiled on purpose: gone, or all of it 6 px lower.
pub fn broken(px: &mut [u8], w: usize, how: &str) {
    match how {
        "blank" => px.fill(0),
        "jump" => {
            let row = w * 4;
            let n = px.len();
            px.copy_within(0..n - 6 * row, 6 * row);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A header that stays, and lines of "text" `y` down.
    fn frame(y: usize) -> Vec<u8> {
        let (w, h) = (160, 200);
        let mut px = vec![20u8; w * h * 4];
        for yy in 6..40 {
            for x in (8..150).filter(|x| (x * 5 + yy * 3) % 7 < 3) {
                px[(yy * w + x) * 4..(yy * w + x) * 4 + 3].fill(200);
            }
        }
        for line in 0..4 {
            for yy in y + line * 24..y + line * 24 + 9 {
                for x in 16..140 {
                    if (x * 7 + yy * (line + 3)) % 5 < 2 && yy < h {
                        px[(yy * w + x) * 4..(yy * w + x) * 4 + 3].fill(220);
                    }
                }
            }
        }
        px
    }

    fn check(frames: impl Iterator<Item = Vec<u8>>) -> Vec<Flash> {
        let mut c = Checker::default();
        frames.for_each(|f| c.push(&f, 160, 200, &[]));
        c.found
    }

    #[test]
    fn an_edge_that_wobbles_jitters_and_one_that_turns_does_not() {
        for ok in [&[5., 5., 7., 10., 12., 13., 13.][..], &[5., 9., 12., 14., 13., 11., 8.], &[5., 5., 5., 5., 9., 12., 14.], &[9., 12., 12., 10., 7., 7., 6.]] {
            assert!((1..=ok.len()).all(|n| !jitters(&ok[..n])), "{ok:?}");
        }
        for bad in [&[5., 5., 6., 5.][..], &[5., 5., 11., 11., 5.], &[5., 7., 9., 8., 11.], &[20., 14., 15., 11.], &[5., 6., 5., 6.]] {
            assert!(jitters(bad), "{bad:?}");
        }
    }

    #[test]
    fn what_moves_is_no_flicker_and_a_spoiled_frame_is() {
        assert_eq!(check((0..60).map(|k| frame(48 + k * 3 / 2))), []);
        assert_eq!(check((0..8).map(|k| frame(110 - k * 8))), []);
        for how in ["blank", "jump"] {
            for (y, step) in [(60, 0), (48, 2)] {
                let found = check((0..30).map(|k| {
                    let mut f = frame(y + k * step);
                    if k == 12 {
                        broken(&mut f, 160, how);
                    }
                    f
                }));
                assert!(found.iter().any(|f| f.frame == 12 && f.frames == 1), "{how}: {found:?}");
            }
        }
    }

    /// A click is no excuse for what stood still.
    #[test]
    fn a_frame_spoiled_as_something_is_asked_for_is_found_too() {
        for how in ["blank", "jump"] {
            let mut c = Checker::default();
            for k in 0..20 {
                let mut f = frame(60);
                if k == 12 {
                    c.asked();
                    broken(&mut f, 160, how);
                }
                c.push(&f, 160, 200, &[]);
            }
            assert!(c.found.iter().any(|f| f.frame == 12 && f.tiles > 0), "{how}: {:?}", c.found);
        }
    }

    /// Nor are two requests, or a finger on it.
    #[test]
    fn a_jump_is_found_whatever_was_asked_for() {
        let mut c = Checker::default();
        for k in 0..20 {
            let mut f = frame(60);
            if k > 6 && k < 14 {
                c.finger();
            }
            if [8, 10, 12, 13].contains(&k) {
                c.asked();
                c.turned(k % 4 == 0);
            }
            if k == 12 {
                broken(&mut f, 160, "jump");
            }
            c.push(&f, 160, 200, &[]);
        }
        assert!(c.found.iter().any(|f| f.frame == 12 && f.tiles > 0), "{:?}", c.found);
    }

    /// A lower edge on its way down and called back, into a row of tiles it
    /// was not in before; out of the blue it is a jump.
    #[test]
    fn an_edge_called_back_is_no_jump() {
        for (way, found) in [([176, 184, 191, 197, 191, 184], 0), ([191, 191, 191, 197, 191, 191], 1)] {
            let mut c = Checker::default();
            for k in 0..20 {
                let edge = way[k.clamp(6, 11) - 6];
                let px: Vec<u8> = (0..240 * 160).flat_map(|i| {
                    let v = match (i / 160).cmp(&edge) {
                        std::cmp::Ordering::Less => 18,
                        std::cmp::Ordering::Equal => 55,
                        std::cmp::Ordering::Greater => 26,
                    };
                    [v, v, v, 255]
                }).collect();
                if [6, 9].contains(&k) {
                    c.asked();
                }
                c.push(&px, 160, 240, &[]);
            }
            assert_eq!(c.found.iter().filter(|f| f.what == "it jumps").count(), found, "{way:?} {:?}", c.found);
        }
    }

    /// One thing goes, and what comes in its place is two frames late.
    #[test]
    fn a_hole_between_two_different_things_is_found() {
        let flat = |v: u8| vec![v; 160 * 200 * 4];
        // (Asked to come twice, or closed first and then something came, it is
        // what was asked for; and where a surface lies it is no hole.)
        for (hole, asks, solid, found) in [(0, 1, false, 0), (2, 1, false, 1), (5, 1, false, 1), (2, 2, false, 0), (2, 1, true, 0)] {
            let mut c = Checker { ground: Some(vec![20; 160 * 200 * 3]), ..Default::default() };
            for k in 0..30 {
                if (10..10 + asks).contains(&k) {
                    c.asked();
                    c.turned(true);
                }
                c.solid = vec![solid; 10 * 13];
                let px = if k < 10 { flat(60) } else if k < 10 + hole { flat(20) } else { frame(48).iter().map(|v| v + 25).collect() };
                c.push(&px, 160, 200, &[]);
            }
            c.found.retain(|f| f.what.starts_with("a hole"));
            assert_eq!((c.found.len(), c.found.first().map_or(0, |f| f.frames)), (found, hole * found), "{hole} {asks}");
        }
    }

    /// A dot that swells and fades; cut off on its way it is found.
    #[test]
    fn a_glow_that_drops_is_found() {
        for cut in [None, Some(20), Some(35), Some(44)] {
            let mut c = Checker::default();
            for k in 0..60 {
                let mut px = vec![20u8; 160 * 200 * 4];
                let k = if cut.is_some_and(|c| k >= c) { 0 } else { k.min(54) };
                let v = 90.0 + 80.0 * (0.5 - 0.5 * (k as f32 / 54.0 * std::f32::consts::TAU).cos());
                for y in 43..53 {
                    px[(y * 160 + 43) * 4..(y * 160 + 53) * 4].fill(v as u8);
                }
                c.push(&px, 160, 200, &[]);
                c.glows(((32, 32, 72, 72), (60, 60, 8, 8)));
            }
            assert_eq!(c.found.iter().filter(|f| f.what.starts_with("a glow")).map(|f| f.frame).collect::<Vec<_>>(), cut.into_iter().collect::<Vec<u64>>());
        }
    }

    /// Words that are others at once are listed, words that move are not.
    #[test]
    fn another_picture_at_once_is_listed() {
        let run = |f: &dyn Fn(usize) -> Vec<u8>| {
            let mut c = Checker::default();
            (0..30).for_each(|k| c.push(&f(k), 160, 200, &[]));
            c.pops.iter().map(|f| f.frame).collect::<Vec<_>>()
        };
        assert_eq!(run(&|k| frame(48 + k * 3 / 2)), Vec::<u64>::new());
        assert_eq!(run(&|k| if k < 12 { frame(60) } else { frame(60).iter().map(|v| v / 2).collect() }), [12]);
    }
}
