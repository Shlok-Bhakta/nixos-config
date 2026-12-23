// The marks on a print, in the screenshot's own pixels: what the table shows
// (mod.rs) and what goes on the clipboard come from the same few lines, so
// they cannot differ. Any part of the marked picture can be asked for by
// itself, and is worked out from the screenshot and the marks each time:
// undoing a mark is leaving it out.
//
// A line is wax: a little thin where the paper has its grain. The grain
// belongs to the picture, not to the line or the frame, so nothing in it
// moves while one draws.
use crate::theme::*;
use crate::ui::draw::Rgba;
use std::sync::OnceLock;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tool {
    Pencil,
    Arrow,
    Box,
    Hide,
}

pub const TOOLS: [Tool; 4] = [Tool::Pencil, Tool::Arrow, Tool::Box, Tool::Hide];
pub const INKS: [Rgba; 3] = [RED, YELLOW, BLUE];

/// Left, top, right, bottom, in pixels.
pub type Part = [i32; 4];

#[derive(Clone, PartialEq, Debug)]
pub struct Mark {
    pub tool: Tool,
    pub ink: usize,
    /// How wide its line is.
    pub wide: f32,
    /// Where the pencil went; of the others the two ends.
    pub at: Vec<(f32, f32)>,
}

/// A piece of line, round at both ends.
type Seg = ((f32, f32), (f32, f32));

/// The picture under it all: RGBA, solid.
#[derive(Clone, Copy)]
pub struct Paper<'a> {
    pub px: &'a [u8],
    pub w: i32,
    pub h: i32,
}

/// The line's width for a picture this large, `k` pixels to one of the
/// shell's: a small one is looked at closely.
pub fn width((w, h): (u32, u32), k: f32) -> f32 {
    k * (((w as f32).hypot(h as f32) / k).sqrt() / 7.0).clamp(2.0, 6.5)
}

impl Mark {
    /// The pointer is here now. A pencil's point is noted once it is a little
    /// further on; until then the line's end moves along.
    pub fn go(&mut self, to: (f32, f32)) {
        let n = self.at.len();
        if self.tool != Tool::Pencil || n < 2 {
            self.at.truncate(1);
            return self.at.push(to);
        }
        let (a, b) = (self.at[n - 2], self.at[n - 1]);
        if (b.0 - a.0).hypot(b.1 - a.1) < self.wide * 0.6 {
            self.at[n - 1] = to;
        } else {
            self.at.push(to);
        }
    }

    /// There is something of it to be seen.
    pub fn any(&self) -> bool {
        let Some((a, b)) = self.at.first().zip(self.at.last()) else { return false };
        // (A dot is a mark.)
        self.tool == Tool::Pencil || (a.0 - b.0).abs().max((a.1 - b.1).abs()) >= self.wide
    }

    /// The pixels a box of dots covers: whole ones, the picture's edge at most.
    pub fn hidden(&self, p: &Paper) -> Option<Part> {
        let (a, b) = self.at.first().zip(self.at.last()).filter(|_| self.tool == Tool::Hide && self.any())?;
        let r = [a.0.min(b.0).floor() as i32, a.1.min(b.1).floor() as i32, a.0.max(b.0).ceil() as i32, a.1.max(b.1).ceil() as i32];
        let r = [r[0].max(0), r[1].max(0), r[2].min(p.w), r[3].min(p.h)];
        (r[0] < r[2] && r[1] < r[3]).then_some(r)
    }

    /// Its line, in pieces.
    fn segs(&self) -> Vec<Seg> {
        let (Some(&a), Some(&b)) = (self.at.first(), self.at.last()) else { return vec![] };
        match self.tool {
            Tool::Hide => vec![],
            _ if !self.any() => vec![],
            Tool::Box => {
                let (c, d) = ((b.0, a.1), (a.0, b.1));
                vec![(a, c), (c, b), (b, d), (d, a)]
            }
            Tool::Arrow => {
                let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                let long = dx.hypot(dy);
                let head = (self.wide * 4.5).min(long * 0.6);
                let wing = |by: f32| {
                    let (s, c) = by.sin_cos();
                    (b.0 - head * (dx * c - dy * s) / long, b.1 - head * (dx * s + dy * c) / long)
                };
                vec![(a, b), (b, wing(0.52)), (b, wing(-0.52))]
            }
            Tool::Pencil => smooth(&self.at),
        }
    }
}

/// A hand's points as a line without its tremble. Where the pencil is, the
/// line ends; only its last two points still move.
fn smooth(p: &[(f32, f32)]) -> Vec<Seg> {
    let n = p.len();
    if n < 3 {
        return vec![(p[0], p[n - 1])];
    }
    let mid = |a: (f32, f32), b: (f32, f32)| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    let soft = |i: usize| if i == 0 || i == n - 1 { p[i] } else { mid(p[i], mid(p[i - 1], p[i + 1])) };
    let mut out = Vec::with_capacity(n * 3);
    let mut from = p[0];
    let mut last = soft(0);
    for i in 1..n {
        let next = soft(i);
        let to = if i == n - 1 { next } else { mid(last, next) };
        // From the middle of one leg to the middle of the next, bent towards
        // the point between them.
        let steps = (((to.0 - from.0).hypot(to.1 - from.1) / 3.0).ceil() as i32).clamp(1, 12);
        let start = from;
        for s in 1..=steps {
            let t = s as f32 / steps as f32;
            let u = 1.0 - t;
            let at = (u * u * start.0 + 2.0 * u * t * last.0 + t * t * to.0, u * u * start.1 + 2.0 * u * t * last.1 + t * t * to.1);
            out.push((from, at));
            from = at;
        }
        last = next;
    }
    out
}

/// So far a line's edge may reach past half its width: its grain, a dark rim
/// (it is seen on a white page too), the soft edge.
const REACH: f32 = 3.0;

fn around(s: &Seg, by: f32) -> Part {
    let ((ax, ay), (bx, by_)) = *s;
    [(ax.min(bx) - by).floor() as i32, (ay.min(by_) - by).floor() as i32, (ax.max(bx) + by).ceil() as i32 + 1, (ay.max(by_) + by).ceil() as i32 + 1]
}

/// What looks different once `was` is `now`, in parts that are not much
/// larger than that.
pub fn changed(was: Option<&Mark>, now: Option<&Mark>, p: &Paper) -> Vec<Part> {
    let mut out = vec![];
    let (a, b) = (was.map(Mark::segs).unwrap_or_default(), now.map(Mark::segs).unwrap_or_default());
    let alike = matches!((was, now), (Some(a), Some(b)) if a.ink == b.ink && a.wide == b.wide);
    let same = if alike { a.iter().zip(&b).take_while(|(x, y)| x == y).count() } else { 0 };
    let wide = was.or(now).map_or(0.0, |m| m.wide) / 2.0 + REACH;
    for s in a[same..].iter().chain(&b[same..]) {
        // (A long slanting one's box would be mostly nothing.)
        let ((x, y), (u, v)) = *s;
        let n = ((u - x).abs().max((v - y).abs()) / 64.0).ceil().max(1.0);
        for i in 0..n as i32 {
            let at = |k: f32| (x + (u - x) * k / n, y + (v - y) * k / n);
            out.push(around(&(at(i as f32), at(i as f32 + 1.0)), wide));
        }
    }
    let (h, k) = (was.and_then(|m| m.hidden(p)), now.and_then(|m| m.hidden(p)));
    match (h, k) {
        // The dots stay where they are: between its edges and where those were.
        (Some(a), Some(b)) if a != b && meets(a, b) && ground(p, a) == ground(p, b) => {
            let (low, high): (Part, Part) = (std::array::from_fn(|i| a[i].min(b[i])), std::array::from_fn(|i| a[i].max(b[i])));
            let strips = [[low[0], low[1], high[0], high[3]], [low[2], low[1], high[2], high[3]], [low[0], low[1], high[2], high[1]], [low[0], low[3], high[2], high[3]]];
            out.extend(strips.into_iter().filter(|s| s[0] < s[2] && s[1] < s[3]));
        }
        // (Its colour is that of all of it.)
        _ if h != k => out.extend(h.into_iter().chain(k)),
        _ => {}
    }
    out
}

/// The paper's grain: 0-1, the same for a pixel for ever.
fn grain(x: i32, y: i32) -> f32 {
    const N: usize = 64;
    static G: OnceLock<Vec<f32>> = OnceLock::new();
    let g = G.get_or_init(|| {
        let raw: Vec<f32> = (0..N * N).map(|i| chance(i as u32)).collect();
        let at = |x: usize, y: usize| raw[(y % N) * N + x % N];
        // Softened a little, or it is dust on the line and not wax.
        (0..N * N)
            .map(|i| {
                let (x, y) = (i % N, i / N);
                let v = at(x, y) * 0.4 + (at(x + 1, y) + at(x + N - 1, y) + at(x, y + 1) + at(x, y + N - 1)) * 0.15;
                ((v - 0.5) * 1.6 + 0.5).clamp(0.0, 1.0)
            })
            .collect()
    });
    g[(y.rem_euclid(N as i32) as usize) * N + x.rem_euclid(N as i32) as usize]
}

fn chance(n: u32) -> f32 {
    let mut h = n.wrapping_mul(0x9E37_79B9) ^ 0x2c1b_3c6d;
    h ^= h >> 15;
    h = h.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 13;
    h = h.wrapping_mul(0xc2b2_ae35);
    h ^= h >> 16;
    (h & 0xffff) as f32 / 65535.0
}

/// `part` of the picture with the marks on it, RGBA, row by row.
pub fn develop(p: &Paper, marks: &[Mark], part: Part) -> Vec<u8> {
    let [l, t, r, b] = part;
    let (w, h) = ((r - l) as usize, (b - t) as usize);
    let mut out = Vec::with_capacity(w * h * 4);
    for y in t..b {
        out.extend_from_slice(&p.px[((y * p.w + l) * 4) as usize..][..w * 4]);
    }
    let mut cover: Vec<f32> = vec![];
    for m in marks {
        if m.tool == Tool::Hide {
            if let Some(hole) = m.hidden(p).filter(|h| meets(*h, part)) {
                hide(p, hole, part, &mut out);
            }
            continue;
        }
        let reach = m.wide / 2.0 + REACH;
        let near: Vec<Seg> = m.segs().into_iter().filter(|s| meets(around(s, reach), part)).collect();
        if near.is_empty() {
            continue;
        }
        // How far each pixel is from the line, where it is near: the whole
        // mark is one layer of wax, also where it crosses itself.
        cover.clear();
        cover.resize(w * h, f32::MAX);
        for s in &near {
            let a = around(s, reach);
            let ((ax, ay), (bx, by)) = *s;
            let (dx, dy) = (bx - ax, by - ay);
            let long = (dx * dx + dy * dy).max(1e-6);
            for y in a[1].max(t)..a[3].min(b) {
                for x in a[0].max(l)..a[2].min(r) {
                    let (px, py) = (x as f32 + 0.5 - ax, y as f32 + 0.5 - ay);
                    let k = ((px * dx + py * dy) / long).clamp(0.0, 1.0);
                    let d = (px - k * dx).powi(2) + (py - k * dy).powi(2);
                    let c = &mut cover[(y - t) as usize * w + (x - l) as usize];
                    *c = c.min(d);
                }
            }
        }
        let ink = INKS[m.ink % INKS.len()];
        for (i, d2) in cover.iter().enumerate().filter(|c| *c.1 < reach * reach) {
            let (x, y) = (l + (i % w) as i32, t + (i / w) as i32);
            let (d, g) = (d2.sqrt(), grain(x, y));
            let half = m.wide / 2.0 - (1.0 - g) * 0.9 * (m.wide / 4.0).min(1.0);
            let wax = (half + 0.5 - d).clamp(0.0, 1.0) * (1.0 - 0.3 * (1.0 - g) * (1.0 - g));
            let rim = (m.wide / 2.0 + 1.6 - d).clamp(0.0, 1.6) / 1.6 * 0.42;
            let at = &mut out[i * 4..i * 4 + 4];
            for (c, (ink, dark)) in at.iter_mut().zip([(ink.0, CRUST.0), (ink.1, CRUST.1), (ink.2, CRUST.2)]) {
                let under = *c as f32 + (dark as f32 - *c as f32) * rim;
                *c = (under + (ink as f32 - under) * wax + 0.5) as u8;
            }
        }
    }
    out
}

fn meets(a: Part, b: Part) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

/// From one hiding dot to the next.
const CELL: i32 = 12;

/// What is in `hole` is gone, and dots are there in its place, as far as
/// `part` has it.
///
/// Nothing of what was written there can be got back from them, whoever tries
/// and whatever they compare them with: where the dots are and which of them
/// are bright is the same in every picture ever hidden, and their colour is
/// the one that most of the box had, its ground, in eight steps for each of
/// red, green and blue. Any two texts on the same ground give the same dots.
/// (Dots or squares in the mean colour of what is under each, as is usual,
/// can be matched against guesses until one fits.)
fn hide(p: &Paper, hole: Part, part: Part, out: &mut [u8]) {
    let ground = ground(p, hole);
    let bright = (ground[0] as u32 * 3 + ground[1] as u32 * 6 + ground[2] as u32) / 10;
    let to = if bright < 128 { TEXT } else { CRUST };
    let mix = |k: f32| [0, 1, 2].map(|c| (ground[c] as f32 + ([to.0, to.1, to.2][c] as f32 - ground[c] as f32) * k + 0.5) as u8);
    let (under, r) = (mix(0.06), CELL as f32 * 0.36);
    let w = part[2] - part[0];
    for y in hole[1].max(part[1])..hole[3].min(part[3]) {
        for x in hole[0].max(part[0])..hole[2].min(part[2]) {
            let (cx, cy) = (x.div_euclid(CELL), y.div_euclid(CELL));
            let d = (x as f32 + 0.5 - (cx as f32 + 0.5) * CELL as f32).hypot(y as f32 + 0.5 - (cy as f32 + 0.5) * CELL as f32);
            let dot = mix([0.16, 0.28, 0.42][(chance((cx as u32) << 16 ^ cy as u32 ^ 0x5bd1) * 2.99) as usize]);
            let k = (r + 0.5 - d).clamp(0.0, 1.0);
            let i = (((y - part[1]) * w + x - part[0]) * 4) as usize;
            for c in 0..3 {
                out[i + c] = (under[c] as f32 + (dot[c] as f32 - under[c] as f32) * k + 0.5) as u8;
            }
        }
    }
}

/// The colour there is most of, coarsely. (Asked for with every tile drawn: of
/// a large hole some of the pixels say it too.)
fn ground(p: &Paper, hole: Part) -> [u8; 3] {
    let mut n = [0u32; 512];
    let all = (hole[2] - hole[0]) as usize * (hole[3] - hole[1]) as usize;
    let some = (1..).step_by(2).find(|s| all / (s * s) <= 1 << 14).unwrap_or(1);
    for y in (hole[1]..hole[3]).step_by(some) {
        for q in p.px[((y * p.w + hole[0]) * 4) as usize..][..((hole[2] - hole[0]) * 4) as usize].chunks_exact(4).step_by(some) {
            n[(q[0] as usize >> 5) << 6 | (q[1] as usize >> 5) << 3 | q[2] as usize >> 5] += 1;
        }
    }
    let most = (0..512).max_by_key(|i| (n[*i], 512 - *i)).unwrap_or(0);
    // (The middle of its step, and greyer: a step off in one of the three
    // makes a dark grey blue.)
    let c = [most >> 6, most >> 3 & 7, most & 7].map(|v| v * 32 + 16);
    let grey = (c[0] + c[1] + c[2]) / 3;
    c.map(|v| ((v * 2 + grey * 3) / 5) as u8)
}

/// A word there has been scribbled over, or a good part of it: the pencil has
/// been over a third of a few letters beside each other. (Under it, round it
/// or across one letter is something else.)
pub fn struck(at: [f32; 4], marks: &[Mark]) -> bool {
    const LETTER: usize = 6;
    let ([l, t, r, b], lines) = (at, marks.iter().filter(|m| m.tool == Tool::Pencil));
    let near = [l as i32 - 9, t as i32 - 9, r as i32 + 10, b as i32 + 10];
    let lines: Vec<(Seg, f32)> = lines.flat_map(|m| m.segs().into_iter().map(|s| (s, m.wide / 2.0))).filter(|(s, w)| meets(around(s, *w), near)).collect();
    if lines.is_empty() || r <= l || b <= t {
        return false;
    }
    let inked = |x: f32, y: f32| lines.iter().any(|(((ax, ay), (bx, by)), w)| {
        let (dx, dy) = (bx - ax, by - ay);
        let k = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0.0, 1.0);
        (x - ax - k * dx).hypot(y - ay - k * dy) <= *w
    });
    // (A letter is about half as wide as it is high.)
    let n = ((r - l) / ((b - t) * 0.5)).round().max(1.0) as usize;
    let mut run = 0;
    (0..n).any(|i| {
        let hit = (0..LETTER * LETTER * 2).filter(|j| {
            let (u, v) = ((j % LETTER) as f32 + 0.5, (j / LETTER) as f32 + 0.5);
            inked(l + (r - l) * (i as f32 + u / LETTER as f32) / n as f32, t + (b - t) * v / (2 * LETTER) as f32)
        });
        run = if hit.count() * 3 >= LETTER * LETTER * 2 { run + 1 } else { 0 };
        run >= n.min(3)
    })
}

/// The picture for a reader: without the lines over its words, and with
/// nothing where something is hidden.
pub fn legible(px: &mut [u8], (w, h): (u32, u32), marks: &[Mark]) {
    let (w, h) = (w as i32, h as i32);
    for m in marks {
        let p = Paper { px, w, h };
        let Some(r) = m.hidden(&p) else { continue };
        let c = ground(&p, r);
        for y in r[1]..r[3] {
            for q in px[((y * w + r[0]) * 4) as usize..][..((r[2] - r[0]) * 4) as usize].chunks_exact_mut(4) {
                q[..3].copy_from_slice(&c);
            }
        }
    }
}
