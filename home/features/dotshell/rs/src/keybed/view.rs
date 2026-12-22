// The keyboard in dots, and how it moves. Every dot is always there, on one
// grid; what changes is its colour and how lit it is, so nothing is ever laid
// out anew. A dot's light has two parts: the whole bed coming or going
// (`level`, from whatever it had reached), and its own colour (`ink`, a
// Fade). A window that goes to another workspace takes its dots along
// (`Hop`): they leave the grid where they were and land on it as what is
// drawn there afterwards, to the pixel.
use super::{key_of, Map};
use crate::gfx::Canvas;
use crate::osd::paint::{stamp, Masks};
use crate::pilot::Light;
use crate::theme::*;
use crate::ui::anim::Fade;
use crate::ui::draw::Rgba;
use crate::ui::Hit;
use crate::view::{out_cubic, Cx, Spec, View};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::time::{Duration, Instant};

/// The bar's dot.
const PITCH: i32 = 4;
const R: f32 = 1.5;
/// A key in dots, about as wide for its height as the screen under the bar,
/// and the way to the next one.
const KW: i32 = 17;
const KH: i32 = 9;
const STEP: (i32, i32) = (20, 12);
/// The rows as the ThinkPad has them: the keys, and how far in the row
/// begins (0, half, three quarters, one and a quarter of a key).
const ROWS: [(&str, i32); 4] = [("1234567890", 0), ("QWERTYUIOP", 10), ("ASDFGHJKL", 15), ("ZXCVBNM", 25)];
const KEYS: usize = 36;
/// Round the keys: room for the marks at a key's corners, and some air.
const EDGE: i32 = 24;
pub const W: i32 = (10 + 9 * STEP.0 + KW) * PITCH - 1 + 2 * EDGE;
pub const H: i32 = (3 * STEP.1 + KH) * PITCH - 1 + 2 * EDGE;
/// Above the screen's edge.
const FOOT: i32 = 28;

/// It comes in a wave from the Super key: so long until the last dot
/// starts, and for each to light.
const WAVE: f32 = 80.0;
const LIT: f32 = 60.0;
const GO: f32 = 100.0;
/// A dot that changes, and a window on its way to another key.
const SOFT: u32 = 120;
const HOP: u32 = 200;
/// A Hop's window that is no more.
const CLOSED: usize = usize::MAX;
/// The ring round a key you arrive at: how far, in dots, and how quickly;
/// each dot it passes glows for a moment.
const REACH: f32 = 36.0;
const RING: f32 = 120.0;
const PASS: f32 = 60.0;

type Ink = [f32; 4];

fn ink(c: Rgba, a: f32) -> Ink {
    [c.0 as f32, c.1 as f32, c.2 as f32, a]
}
fn mix(a: Ink, b: Ink, k: f32) -> Ink {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * k)
}

/// The key's ground, its letter, and where no workspace is.
fn ghost() -> Ink {
    ink(TEXT, 0.085)
}
fn letter() -> Ink {
    ink(TEXT, 0.42)
}
fn dark() -> Ink {
    ink(TEXT, 0.035)
}

struct Dot {
    /// Its top left on the surface.
    x: i32,
    y: i32,
    key: usize,
    /// On the key: 0..KW, 0..KH; one off it for the marks at the corners.
    at: (i32, i32),
    /// When the wave gets to it, in ms.
    wait: f32,
    ink: Fade<4>,
    /// How lit it was when the bed last turned round.
    base: f32,
    /// The window it shows (an index into `Bed::names`).
    of: Option<usize>,
}

/// One dot of a window that is under way.
struct Flyer {
    pos: Fade<2>,
    ink: Fade<4>,
    /// As Dot's.
    base: f32,
    to: usize,
    /// There is another one for the same place: it fades on its way.
    spare: bool,
}

struct Hop {
    /// Its name's index, or CLOSED: then it only fades.
    window: usize,
    at: Instant,
    dots: Vec<Flyer>,
}

struct Ring {
    /// The middle of its key, in dots.
    at: (f32, f32),
    since: Instant,
}

/// A Pilot Light: the workspace, and the window it is for.
#[derive(Clone, PartialEq)]
struct Lit {
    space: i64,
    light: Light,
    window: String,
}

/// A key's place in dots, and its workspace.
struct Place {
    ch: char,
    x: i32,
    y: i32,
    space: Option<i64>,
}

impl Place {
    /// Its middle, in dots.
    fn at(&self) -> (f32, f32) {
        (self.x as f32 + (KW - 1) as f32 / 2.0, self.y as f32 + (KH - 1) as f32 / 2.0)
    }
}

fn places() -> Vec<Place> {
    let of = |ch: char| (1..=31).find(|n| key_of(*n) == Some(ch));
    ROWS.iter().enumerate().flat_map(|(r, (keys, inset))| keys.chars().enumerate().map(move |(i, ch)| Place { ch, x: inset + i as i32 * STEP.0, y: r as i32 * STEP.1, space: of(ch) })).collect()
}

pub struct BedView {
    keys: Vec<Place>,
    dots: Vec<Dot>,
    names: Vec<String>,
    hops: Vec<Hop>,
    rings: Vec<Ring>,
    /// Whether it is coming (or there), since when, and the card under it.
    open: bool,
    turned: Option<Instant>,
    card: Fade<1>,
    map: Option<Map>,
    lights: Vec<Lit>,
    /// When all that moves has arrived.
    until: Option<Instant>,
    busy: bool,
    gone: bool,
    mask: Masks,
    /// The frame's dots, kept between frames.
    out: Vec<(f32, f32, Rgba)>,
    /// Where windows are flying over the keys, and rings run (for the flicker
    /// checker: both are there and gone again, that is what they are for).
    flying: Vec<Hit>,
}

impl Default for BedView {
    fn default() -> BedView {
        let now = Instant::now();
        let keys = places();
        let mut dots = Vec::with_capacity(KEYS * (KW * KH + 12) as usize);
        for (key, p) in keys.iter().enumerate() {
            let marks = [(-1, -1), (0, -1), (1, -1), (-1, 0), (-1, 1)];
            let corners = marks.iter().flat_map(|&(x, y)| [(x, y), (KW - 1 - x, y), (x, KH - 1 - y), (KW - 1 - x, KH - 1 - y)]);
            for at in (0..KH).flat_map(|y| (0..KW).map(move |x| (x, y))).chain(corners) {
                let (x, y) = (p.x + at.0, p.y + at.1);
                // From the Super key, left of and below the last row.
                let far = |x: i32, y: i32| ((x - 5) as f32).hypot(((KH + 3 * STEP.1 + 6) - y) as f32);
                let wait = WAVE * (far(x, y) / far(10 + 9 * STEP.0 + KW, 0)).min(1.0);
                dots.push(Dot { x: EDGE + x * PITCH, y: EDGE + y * PITCH, key, at, wait, ink: Fade::at([0.0; 4], now), base: 0.0, of: None });
            }
        }
        BedView {
            keys,
            dots,
            names: vec![],
            hops: vec![],
            rings: vec![],
            open: false,
            turned: None,
            card: Fade::at([0.0], now),
            map: None,
            lights: vec![],
            until: None,
            busy: false,
            gone: false,
            mask: Masks::new((R * 4.0) as u16),
            out: vec![],
            flying: vec![],
        }
    }
}

/// How lit a dot is: coming, from what it was and when the wave gets there;
/// or going, all of it at once.
fn level(open: bool, ms: f32, base: f32, wait: f32) -> f32 {
    if open {
        base + (1.0 - base) * out_cubic((ms - wait) / LIT)
    } else {
        base * (1.0 - out_cubic(ms / GO))
    }
}

/// The dots a window covers on its key: one between it and the next, and
/// one round them all.
fn covers(at: [f32; 4]) -> (std::ops::Range<i32>, std::ops::Range<i32>) {
    let side = |a: f32, b: f32, n: i32| {
        let place = |v: f32| (v.clamp(0.0, 1.0) * (n - 1) as f32).round() as i32 + 1;
        let from = place(a).min(n - 2);
        from..(place(b) - 1).clamp(from + 1, n - 1)
    };
    (side(at[0], at[2], KW), side(at[1], at[3], KH))
}

/// Which dot goes where when a block turns into another: each to about the
/// same place in it. All of both have a part, so some share one: the ones
/// after the first `to.len()` are spare.
fn pair(from: &[[f32; 2]], to: &[[f32; 2]]) -> Vec<(usize, usize)> {
    let in_box = |v: &[[f32; 2]]| {
        let side = |k: usize| v.iter().map(|p| p[k]).fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p), b.max(p)));
        let s = [side(0), side(1)];
        v.iter().map(|p| std::array::from_fn(|k| if s[k].1 > s[k].0 { (p[k] - s[k].0) / (s[k].1 - s[k].0) } else { 0.5 })).collect::<Vec<[f32; 2]>>()
    };
    let (a, b) = (in_box(from), in_box(to));
    let next_to = |p: &[f32; 2], v: &[[f32; 2]]| {
        let far = |q: &[f32; 2]| (p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2);
        (0..v.len()).min_by(|i, j| far(&v[*i]).total_cmp(&far(&v[*j]))).unwrap_or(0)
    };
    let mut out: Vec<_> = b.iter().enumerate().map(|(j, q)| (next_to(q, &a), j)).collect();
    let used: std::collections::HashSet<_> = out.iter().map(|p| p.0).collect();
    out.extend(a.iter().enumerate().filter(|(i, _)| !used.contains(i)).map(|(i, p)| (i, next_to(p, &b))));
    out
}

impl BedView {
    fn name(&mut self, window: &str) -> usize {
        self.names.iter().position(|n| n == window).unwrap_or_else(|| {
            self.names.push(window.to_string());
            self.names.len() - 1
        })
    }

    /// What every dot should show, and the window it does so for.
    fn plan(&mut self, map: &Map, lights: &[Lit]) -> Vec<(Ink, Option<usize>)> {
        let per = self.dots.len() / KEYS;
        let mut out = Vec::with_capacity(self.dots.len());
        for k in 0..KEYS {
            let (ch, space) = (self.keys[k].ch, self.keys[k].space);
            let from = out.len();
            let blocks: &[super::Block] = space.and_then(|s| map.spaces.get(&s)).map_or(&[], |b| b);
            let light = lights.iter().find(|l| Some(l.space) == space);
            out.resize(from + per, (if space.is_some() { ghost() } else { dark() }, None));
            let mark = if space == Some(map.here) { Some((YELLOW, 1.0)) } else { light.map(|l| (l.light.color(), 1.0)).or(space.filter(|s| map.shown.contains(s)).map(|_| (YELLOW, 0.4))) };
            for (o, d) in out[from..].iter_mut().zip(&self.dots[from..]).skip((KW * KH) as usize) {
                debug_assert!(d.key == k);
                o.0 = mark.map_or(ink(YELLOW, 0.0), |(c, a)| ink(c, a));
            }
            let on = |x: i32, y: i32| (0..KW).contains(&x) && (0..KH).contains(&y);
            for b in blocks {
                let of = self.name(&b.window);
                let (xs, ys) = covers(b.at);
                // The one its number on the bar is lit for.
                let c = light.filter(|l| l.window == b.window).map_or(b.color, |l| l.light.color());
                // What lies over another has a dark line round it.
                for y in ys.start - 1..ys.end + 1 {
                    for x in xs.start - 1..xs.end + 1 {
                        if on(x, y) {
                            let inside = xs.contains(&x) && ys.contains(&y);
                            out[from + (y * KW + x) as usize] = if inside { (ink(c, 0.88), Some(of)) } else { (ghost(), None) };
                        }
                    }
                }
            }
            // (A plan has none: it would be in pieces, and the keys round it
            // say which one it is.)
            if space.is_some() && blocks.is_empty() {
                for (y, row) in crate::art::small_glyph(ch).iter().enumerate() {
                    let x0 = (KW - row.len() as i32) / 2;
                    for (x, _) in row.chars().enumerate().filter(|(_, c)| *c == '#') {
                        out[from + ((y as i32 + 1) * KW + x0 + x as i32) as usize].0 = letter();
                    }
                }
            }
        }
        out
    }

    fn ms(&self, now: Instant) -> f32 {
        self.turned.map_or(0.0, |t| now.saturating_duration_since(t).as_secs_f32() * 1000.0)
    }

    /// It is asked to come, or to go: from what each dot has reached.
    fn turn(&mut self, open: bool, now: Instant) {
        let (was, ms) = (self.open, self.ms(now));
        for d in &mut self.dots {
            d.base = level(was, ms, d.base, d.wait);
        }
        let dots = &self.dots;
        for f in self.hops.iter_mut().flat_map(|h| &mut h.dots) {
            f.base = level(was, ms, f.base, dots[f.to].wait);
        }
        self.open = open;
        self.turned = Some(now);
        self.card.send([if open { 1.0 } else { 0.0 }], now, 0, if open { LIT as u32 } else { GO as u32 });
        self.last(now, if open { (WAVE + LIT) as u64 } else { GO as u64 });
    }

    fn last(&mut self, now: Instant, ms: u64) {
        self.until = self.until.max(Some(now + Duration::from_millis(ms)));
    }

    /// Other windows, another workspace, another light.
    fn change(&mut self, map: &Map, lights: &[Lit], now: Instant) {
        let first = self.map.is_none();
        let plan = self.plan(map, lights);
        // Windows that went to another key take their dots along.
        let home = |m: &Map, w: &str| m.spaces.iter().find(|(_, b)| b.iter().any(|b| b.window == w)).map(|(s, _)| *s);
        let mut hops = std::mem::take(&mut self.hops);
        // Those that leave the grid now, and did not fly already.
        let mut off = vec![];
        if let Some(old) = self.map.as_ref().filter(|_| !first) {
            for (window, name) in self.names.iter().enumerate() {
                let (Some(a), Some(b)) = (home(old, name), home(map, name)) else { continue };
                let to: Vec<usize> = (0..plan.len()).filter(|i| plan[*i].1 == Some(window)).collect();
                if a == b || to.is_empty() {
                    continue;
                }
                let ms = self.ms(now);
                let lit = |base, wait| level(self.open, ms, base, wait);
                // From the grid, or from where they are if they still fly.
                let from: Vec<([f32; 2], Ink, f32)> = match hops.iter().position(|h| h.window == window) {
                    Some(i) => hops.swap_remove(i).dots.iter().filter(|f| !f.spare).map(|f| (f.pos.get(now), f.ink.get(now), lit(f.base, self.dots[f.to].wait))).collect(),
                    None => {
                        off.push(window);
                        self.dots.iter().filter(|d| d.of == Some(window)).map(|d| ([d.x as f32, d.y as f32], d.ink.get(now), lit(d.base, d.wait))).collect()
                    }
                };
                if from.is_empty() {
                    continue;
                }
                let dots = pair(&from.iter().map(|f| f.0).collect::<Vec<_>>(), &to.iter().map(|i| [self.dots[*i].x as f32, self.dots[*i].y as f32]).collect::<Vec<_>>()).into_iter().enumerate().map(|(n, (i, j))| {
                    let ((at, c, lit), spare, to) = (from[i], n >= to.len(), to[j]);
                    let (mut pos, mut col) = (Fade::at(at, now), Fade::at(c, now));
                    pos.send([self.dots[to].x as f32, self.dots[to].y as f32], now, 0, HOP);
                    if spare {
                        col.send([c[0], c[1], c[2], 0.0], now, 0, HOP);
                    } else {
                        col.send(plan[to].0, now, 0, SOFT);
                    }
                    // (Lit as the grid is from here on.)
                    let base = if self.open { let w = out_cubic((ms - self.dots[to].wait) / LIT); if w < 1.0 { ((lit - w) / (1.0 - w)).clamp(0.0, 1.0) } else { 1.0 } } else { let w = 1.0 - out_cubic(ms / GO); if w > 0.0 { (lit / w).min(1.0) } else { 0.0 } };
                    Flyer { pos, ink: col, base, to, spare }
                }).collect();
                hops.push(Hop { window, at: now, dots });
            }
        }
        // One that is closed, or whose place there changes, on the way.
        for h in hops.iter_mut().filter(|h| h.window != CLOSED) {
            let to: Vec<usize> = (0..plan.len()).filter(|i| plan[*i].1 == Some(h.window)).collect();
            if to.is_empty() {
                for f in &mut h.dots {
                    let c = f.ink.get(now);
                    f.ink.send([c[0], c[1], c[2], 0.0], now, 0, SOFT);
                }
                (h.window, h.at) = (CLOSED, now);
                continue;
            }
            if h.at != now {
                let left = HOP.saturating_sub(now.saturating_duration_since(h.at).as_millis() as u32);
                let (spare, mut own): (Vec<_>, Vec<_>) = std::mem::take(&mut h.dots).into_iter().partition(|f| f.spare);
                let same = own.len() == to.len() && own.iter().all(|f| to.contains(&f.to));
                if !same {
                    // Its block there has another shape now.
                    let at = |i: &usize| [self.dots[*i].x as f32, self.dots[*i].y as f32];
                    let ends = to.iter().map(at).collect::<Vec<_>>();
                    own = pair(&own.iter().map(|f| f.pos.get(now)).collect::<Vec<_>>(), &ends).into_iter().enumerate().map(|(n, (i, j))| {
                        let mut f = Flyer { to: to[j], spare: n >= to.len(), ..own[i] };
                        f.pos.send(ends[j], now, 0, left);
                        if f.spare {
                            let c = f.ink.get(now);
                            f.ink.send([c[0], c[1], c[2], 0.0], now, 0, left);
                        }
                        f
                    }).collect();
                }
                for f in own.iter_mut().filter(|f| !f.spare) {
                    f.ink.send(plan[f.to].0, now, 0, SOFT.min(left));
                }
                own.extend(spare);
                h.dots = own;
            }
        }
        for (d, (c, of)) in self.dots.iter_mut().zip(&plan) {
            let flies = |w: &Option<usize>| w.is_some_and(|w| hops.iter().any(|h| h.window == w));
            // Its dots are under way: there is nothing here until they land,
            // or since they left.
            let to = if flies(of) { ghost() } else { *c };
            if first {
                d.ink = Fade::at(to, now);
            } else if d.of.is_some_and(|w| off.contains(&w)) {
                // (They took its light with them.)
                d.ink = Fade::at(ghost(), now);
                d.ink.send(to, now, 0, SOFT);
            } else {
                d.ink.send(to, now, 0, SOFT);
            }
            d.of = *of;
        }
        if !hops.is_empty() {
            self.last(now, HOP as u64);
        }
        self.hops = hops;
        if !first {
            self.last(now, SOFT as u64);
        }
        // You came to another workspace: a ring from its key.
        if let Some(p) = self.keys.iter().find(|p| p.space == Some(map.here)).filter(|_| self.map.as_ref().is_some_and(|m| m.here != map.here)) {
            self.rings.push(Ring { at: p.at(), since: now });
            self.last(now, (RING + PASS) as u64);
        }
        self.map = Some(map.clone());
        self.lights = lights.to_vec();
    }

    /// Windows that have arrived are part of the grid again.
    fn land(&mut self, now: Instant) {
        let (dots, soft) = (&mut self.dots, Duration::from_millis(HOP as u64));
        self.hops.retain(|h| {
            // (`until` is theirs too: the last frame of all is at rest.)
            if now < h.at + soft {
                return true;
            }
            for f in h.dots.iter().filter(|f| !f.spare) {
                let d = &mut dots[f.to];
                if d.of == Some(h.window) {
                    d.ink = f.ink;
                }
            }
            false
        });
        self.rings.retain(|r| now < r.since + Duration::from_millis((RING + PASS) as u64));
    }

    /// How much a ring lights a dot (0-1).
    fn glow(&self, d: &Dot, now: Instant) -> f32 {
        self.rings.iter().map(|r| {
            let p = &self.keys[d.key];
            let far = ((p.x + d.at.0) as f32 - r.at.0).hypot((p.y + d.at.1) as f32 - r.at.1);
            // (Not on the key itself, nor the marks at the others' corners:
            // those come and go meanwhile.)
            let mark = !(0..KW).contains(&d.at.0) || !(0..KH).contains(&d.at.1);
            if far >= REACH || mark || p.at() == r.at {
                return 0.0;
            }
            let t = (now.saturating_duration_since(r.since).as_secs_f32() * 1000.0 - RING * far / REACH) / PASS;
            if !(0.0..1.0).contains(&t) {
                return 0.0;
            }
            // Up in a third of it, then down; weaker the further it is.
            let up = if t < 0.3 { t / 0.3 } else { 1.0 - (t - 0.3) / 0.7 };
            up * up * (3.0 - 2.0 * up) * (1.0 - far / REACH).sqrt()
        }).fold(0.0, f32::max)
    }
}

impl View for BedView {
    fn spec(&self) -> Spec {
        Spec {
            layer: Layer::Overlay,
            anchor: Anchor::BOTTOM,
            exclusive: 0,
            keyboard: KeyboardInteractivity::None,
            namespace: "dotshell-keybed",
            margin: (0, 0, FOOT, 0),
        }
    }

    fn size(&mut self, _: &mut Cx) -> (u32, u32) {
        (W as u32, H as u32)
    }

    fn draw(&mut self, cx: &mut Cx, pm: &mut Canvas) {
        let now = cx.now;
        self.land(now);
        let lights: Vec<Lit> = cx.st.bar.lamps.iter().filter_map(|l| Some(Lit { space: l.space, light: l.light?, window: l.window.clone() })).collect();
        if self.map.as_ref() != Some(&cx.st.bed.map) || self.lights != lights {
            let map = cx.st.bed.map.clone();
            self.change(&map, &lights, now);
        }
        if cx.st.bed.held != self.open {
            self.turn(cx.st.bed.held, now);
        }
        let ms = self.ms(now);
        let card = self.card.get(now)[0];
        self.gone = !self.open && ms >= GO;
        self.busy = self.until.is_some_and(|t| now < t);
        if self.gone {
            return;
        }
        let (w, h) = (pm.width() as f32, pm.height() as f32);
        crate::ui::rrect(pm, 0.0, 0.0, w, h, 14.0, CRUST.a(0.96 * card));
        crate::ui::rrect_border(pm, 0.5, 0.5, w - 1.0, h - 1.0, 13.5, TEXT.a(0.09 * card));
        self.out.clear();
        let put = |out: &mut Vec<_>, x: f32, y: f32, c: Ink, k: f32| {
            let a = c[3] * k;
            if a > 0.004 {
                out.push((x + R, y + R, Rgba(c[0].round() as u8, c[1].round() as u8, c[2].round() as u8, a.min(1.0))));
            }
        };
        let mut out = std::mem::take(&mut self.out);
        for d in &self.dots {
            let k = level(self.open, ms, d.base, d.wait);
            let mut c = d.ink.get(now);
            let g = if self.rings.is_empty() { 0.0 } else { self.glow(d, now) };
            if g > 0.0 {
                c = mix(c, ink(YELLOW, c[3].max(0.75)), 0.8 * g);
            }
            put(&mut out, d.x as f32, d.y as f32, c, k);
        }
        self.flying.clear();
        for h in &self.hops {
            let mut over = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
            for f in &h.dots {
                let [x, y] = f.pos.get(now);
                over = [over[0].min(x), over[1].min(y), over[2].max(x + 2.0 * R), over[3].max(y + 2.0 * R)];
                put(&mut out, x, y, f.ink.get(now), level(self.open, ms, f.base, self.dots[f.to].wait));
            }
            self.flying.push(Hit { x: over[0], y: over[1], w: over[2] - over[0], h: over[3] - over[1], id: "flying".into() });
        }
        for r in &self.rings {
            let of = |v: f32| EDGE as f32 + (v - REACH) * PITCH as f32;
            let side = 2.0 * REACH * PITCH as f32;
            let (x, y) = (of(r.at.0), of(r.at.1));
            self.flying.push(Hit { x: x.max(0.0), y: y.max(0.0), w: side + x.min(0.0), h: side + y.min(0.0), id: "flying".into() });
        }
        match pm {
            Canvas::Cpu(p) => out.iter().for_each(|&(x, y, c)| stamp(p, &self.mask, x, y, c)),
            #[cfg(feature = "gpu")]
            Canvas::Gpu(l) => l.push(crate::gfx::list::Cmd::Disks(out.iter().map(|&(x, y, c)| (x, y, R, c)).collect())),
        }
        self.out = out;
    }

    fn input(&self) -> Option<Vec<(i32, i32, i32, i32)>> {
        // Never in the way of the pointer.
        Some(vec![])
    }

    fn animating(&self, _: Instant) -> bool {
        self.busy
    }

    fn hits(&self) -> &[Hit] {
        &self.flying
    }

    fn done(&self) -> bool {
        self.gone
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pilot::Lamp;
    use crate::shot::flicker::Guard;
    use crate::state::State;

    /// The keyboard as the shell draws it, a frame at a time.
    struct Desk {
        st: State,
        text: crate::ui::text::Text,
        bed: BedView,
        pm: Canvas,
        now: Instant,
        frames: u32,
    }

    impl Desk {
        fn new() -> Desk {
            let mut st = State::demo();
            st.bed.map = crate::keybed::demo();
            st.bed.held = true;
            Desk { st, text: Default::default(), bed: BedView::default(), pm: Canvas::new(W as u32, H as u32).unwrap(), now: Instant::now(), frames: 0 }
        }
        fn frame(&mut self, asked: bool) {
            self.now += Duration::from_micros(16_667);
            if asked || self.bed.animating(self.now) {
                let mut outs = vec![];
                let mut cx = Cx { st: &mut self.st, text: &mut self.text, out: &mut outs, now: self.now, screen_w: 1920.0, screen_h: 1080.0 };
                self.pm.clear();
                self.bed.draw(&mut cx, &mut self.pm);
                self.frames += 1;
            }
        }
        fn rest(&mut self) -> u32 {
            let n = self.frames;
            (0..60).for_each(|_| self.frame(false));
            self.frames - n
        }
        fn light(&self) -> u64 {
            self.pm.pixmap().unwrap().data().iter().map(|v| *v as u64).sum()
        }
    }

    #[test]
    fn keys_are_where_the_hands_know_them() {
        let p = places();
        assert_eq!(p.len(), KEYS);
        let at = |c: char| p.iter().find(|p| p.ch == c).map(|p| (p.x, p.y)).unwrap();
        // The staggering, and what is no workspace.
        assert!(at('Q').0 - at('1').0 == 10 && at('A').0 - at('Q').0 == 5 && at('Z').0 - at('A').0 == 10);
        let dark: String = p.iter().filter(|p| p.space.is_none()).map(|p| p.ch).collect();
        assert_eq!(dark, "HJKLV");
        assert_eq!(p.iter().filter_map(|p| p.space).collect::<std::collections::HashSet<_>>().len(), 31);
        // Everything is on the surface.
        assert!(BedView::default().dots.iter().all(|d| d.x >= 0 && d.y >= 0 && d.x + 3 <= W && d.y + 3 <= H));
    }

    #[test]
    fn a_plan_is_the_screen_small() {
        assert_eq!(covers([0.0, 0.0, 1.0, 1.0]), (1..16, 1..8));
        // Halves alike, with a dot between them, gaps and borders or not.
        assert_eq!(covers([0.0, 0.0, 0.5, 1.0]).0, 1..8);
        assert_eq!(covers([0.503, 0.0, 0.997, 1.0]).0, 9..16);
        assert_eq!((covers([0.0, 0.0, 1.0, 0.5]).1, covers([0.0, 0.5, 1.0, 1.0]).1), (1..4, 5..8));
        // However small, and off the screen, there is something of it.
        for at in [[0.999, 0.999, 1.0, 1.0], [2.0, 2.0, 3.0, 3.0], [-2.0, -1.0, -1.0, -0.5], [0.4, 0.4, 0.4, 0.4]] {
            let (x, y) = covers(at);
            assert!(!x.is_empty() && !y.is_empty() && x.start >= 1 && x.end <= 16 && y.start >= 1 && y.end <= 8, "{at:?}: {x:?} {y:?}");
        }
    }

    #[test]
    fn comes_goes_and_rests() {
        let mut d = Desk::new();
        d.frame(true);
        let came = d.rest();
        assert!((8..=10).contains(&came), "{came} frames to come");
        let full = d.light();
        // Nothing is drawn while it is only there; drawn again it is the same.
        assert_eq!(d.rest(), 0);
        d.frame(true);
        assert_eq!((d.light(), d.rest()), (full, 0));
        // The light only grows as it comes, and only fades as it goes, from
        // wherever it was; then there is nothing, and the surface may go.
        let mut e = Desk::new();
        let mut was = 0;
        for k in 0..5 {
            e.frame(k == 0);
            assert!(e.light() >= was, "frame {k}");
            was = e.light();
        }
        assert!(was < full);
        e.st.bed.held = false;
        for k in 0..7 {
            assert!(!e.bed.done(), "frame {k}");
            e.frame(k == 0);
            // (Asked to go, it is as far as it had come until then.)
            assert!(k == 0 || e.light() <= was, "frame {k}");
            was = e.light();
        }
        assert!(e.bed.done() && was == 0 && e.rest() == 0);
    }

    /// A window that went to another key is, once there, what is drawn when
    /// the keyboard comes up with it there.
    #[test]
    fn a_window_that_hops_lands_on_the_grid() {
        let mut d = Desk::new();
        d.frame(true);
        d.rest();
        let whole = |d: &Desk| d.pm.pixmap().unwrap().data().to_vec();
        for to in [24, 11, 2, 1] {
            d.st.bed.map.demo_move(to);
            d.st.bed.map.here = to;
            d.frame(true);
            assert!(!d.bed.hops.is_empty());
            assert!((10..=13).contains(&d.rest()), "a hop is short");
            assert!(d.bed.hops.is_empty() && d.bed.rings.is_empty());
            let mut fresh = Desk::new();
            fresh.st.bed.map = d.st.bed.map.clone();
            fresh.frame(true);
            fresh.rest();
            assert!(whole(&d) == whole(&fresh), "to {to}");
        }
    }

    /// Sent on in mid-flight, and with other things changing meanwhile, a
    /// window stays a block: its dots keep their order across and down.
    #[test]
    fn a_window_under_way_keeps_its_shape() {
        let mut d = Desk::new();
        d.frame(true);
        d.rest();
        let mut seen = 0;
        for k in 0..60 {
            let asked = k % 3 == 0 && k < 30;
            if asked {
                match k % 9 {
                    0 => d.st.bed.map.here = 5,
                    // (On the key it is on its way to: it makes room.)
                    3 => d.st.bed.map.demo_open(format!("{:x}", 100 + k), [1, 2, 3][k / 9 % 3], SKY),
                    _ => {
                        d.st.bed.map.here = [1, 2, 3, 6][k / 9 % 4];
                        let to = [2, 3, 6, 21][k / 9 % 4];
                        d.st.bed.map.demo_move(to);
                        d.st.bed.map.here = to;
                    }
                }
            }
            d.frame(asked);
            for h in d.bed.hops.iter().filter(|h| h.window != CLOSED) {
                let own: Vec<_> = h.dots.iter().filter(|f| !f.spare).collect();
                let ends: std::collections::HashSet<_> = own.iter().map(|f| f.to).collect();
                assert_eq!(ends.len(), own.len(), "one for each place");
                for (a, b) in own.iter().flat_map(|a| own.iter().map(move |b| (a, b))) {
                    let (p, q) = (a.pos.get(d.now), b.pos.get(d.now));
                    let (e, f) = (&d.bed.dots[a.to], &d.bed.dots[b.to]);
                    for (p, q, e, f) in [(p[0], q[0], e.x, f.x), (p[1], q[1], e.y, f.y)] {
                        assert!(e >= f || p <= q + 2.0 * PITCH as f32, "frame {k}: {p} {q} for {e} {f}");
                    }
                }
                seen += 1;
            }
        }
        assert!(seen > 20, "{seen}");
        d.rest();
        assert!(d.bed.hops.is_empty());
    }

    /// The ring: each dot lights once and fades, never by a leap, and the
    /// next one can start while it runs.
    #[test]
    fn a_ring_passes_once() {
        let mut d = Desk::new();
        d.frame(true);
        d.rest();
        let from = d.now;
        for (start, keys) in [(0, vec![(0, 6)]), (1000, vec![(0, 7), (50, 21)])] {
            for (at, here) in &keys {
                d.st.bed.map.here = *here;
                d.now = from + Duration::from_millis(start + at);
                d.bed.change(&d.st.bed.map.clone(), &[], d.now);
            }
            for dot in d.bed.dots.iter() {
                let glow: Vec<f32> = (0..=250).map(|ms| d.bed.glow(dot, from + Duration::from_millis(start + ms))).collect();
                assert!(glow[250] == 0.0 && glow.windows(2).all(|w| (w[1] - w[0]).abs() < 0.1), "{glow:?}");
                let tops = glow.windows(3).filter(|w| w[1] > w[0] && w[1] >= w[2]).count();
                assert!(tops <= keys.len(), "{glow:?}");
            }
            d.bed.rings.clear();
        }
    }

    /// Super pressed and let go, keys, windows and lights at any moment of
    /// each other's motion.
    #[test]
    fn nothing_flickers() {
        for mut g in Guard::each() {
            let mut d = Desk::new();
            let (mut wait, mut n) = (12, 100);
            for f in 0..320 {
                let asked = wait == 0 || f == 0;
                if wait == 0 {
                    wait = if g.dice(6) == 0 { 30 } else { g.dice(12) };
                    let id = 1 + g.dice(31) as i64;
                    match g.dice(9) {
                        0 | 1 => d.st.bed.held = !d.st.bed.held,
                        2 | 3 => d.st.bed.map.here = id,
                        4 | 5 => {
                            d.st.bed.map.demo_move(id);
                            d.st.bed.map.here = id;
                        }
                        6 => {
                            n += 1;
                            d.st.bed.map.demo_open(format!("{n:x}"), id, SKY);
                        }
                        7 => d.st.bed.map.demo_close(),
                        _ => d.st.bar.lamps = vec![Lamp { space: id, dots: 0, light: Some(Light::Done), window: String::new() }],
                    }
                } else {
                    wait -= 1;
                }
                d.frame(asked);
                g.look(&d.pm, "keybed", &d.bed, &[], asked);
            }
        }
    }
}
