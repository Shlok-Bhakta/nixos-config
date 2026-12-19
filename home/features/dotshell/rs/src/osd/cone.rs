// The dust and what it builds: a speaker cone of dot rings in the bottom
// edge, its icon at the heart and the value in LED digits above. Every dot
// is a grain of dust with a place (a slot) it flies to, springs on, or has
// lost; a change lays the slots out again and hands the grains round. This
// is the concept sprint's Dust Cone (c-dust-cone.html) step for step, on
// the OSD's own surface: the bottom edge is y = H, the centre x = W / 2.
//
// Time is fixed steps of STEP (the springs are stiff); the view runs as
// many as the frame needs. Nothing here allocates per step or per frame:
// grains, slots and scratch lists are kept and reused.
use super::paint::Painter;
use crate::theme::*;
use crate::ui::draw::Rgba;
use std::collections::HashMap;
use std::f32::consts::PI;

/// The surface: room for the boost rings, the number over them and the
/// dust that comes in from its edges.
pub const W: f32 = 760.0;
pub const H: f32 = 300.0;
const CX: f32 = W / 2.0;
const CY: f32 = H;
/// The first ring's radius, the step between rings, how many, and which
/// one is 100%.
const R0: f32 = 58.0;
const RP: f32 = 5.0;
const NR: usize = 30;
const R100: usize = 20;
/// The cone's mouth: rings are thrown from here.
const MOUTH: f32 = 50.0;
/// The cone's four arcs and its surround.
const CONE: [f32; 5] = [29.0, 34.0, 39.0, 44.0, 51.0];
const NRAY: usize = 13;
pub const STEP: f32 = 1.0 / 120.0;
/// The digits' height (the bar's 5x7 font in 3px dots, 1px apart).
const DIGITS_H: f32 = 27.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ch {
    Vol,
    Bri,
    Mic,
    Kbd,
}

/// What the cone shows: the channel, its level in percent (the volume to
/// 150) and whether it is muted (the volume) or closed (the microphone).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Reading {
    pub ch: Ch,
    pub pct: i32,
    pub muted: bool,
}

impl Reading {
    /// 0-1 past 100% volume: the dust runs hot.
    fn hot(&self) -> f32 {
        if self.ch == Ch::Vol && !self.muted && self.pct > 100 {
            ((self.pct - 100) as f32 / 50.0).min(1.0)
        } else {
            0.0
        }
    }
    fn slumped(&self) -> bool {
        self.ch == Ch::Vol && self.muted
    }
    fn mute_state(&self) -> bool {
        self.muted && matches!(self.ch, Ch::Vol | Ch::Mic)
    }
    /// Rings out to the level (the volume's, the keyboard light's).
    fn rings(&self) -> usize {
        match self.ch {
            Ch::Vol if !self.muted => ((self.pct as f32 / 100.0 * R100 as f32) - 1e-4).ceil().max(0.0) as usize,
            Ch::Kbd => (self.pct as f32 / 100.0 * R100 as f32).round() as usize,
            _ => 0,
        }
        .min(NR)
    }
}

/// How a change came: which way, and whether it flipped a mute.
#[derive(Clone, Copy, Default, Debug)]
pub struct Ev {
    pub dir: i32,
    pub toggled: bool,
    pub unmute: bool,
    /// A ring thrown out from the mouth (a step up), or sucked back in.
    pub out: bool,
    pub back: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum G {
    Cone,
    Icon,
    Num,
    Ring,
    Pile,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Place {
    /// On a circle round the cone's centre (r, cos, sin).
    Arc,
    /// In the number, which rides above the rings: (x, y) from its corner.
    Num,
    Fix,
}

/// Where a grain belongs.
#[derive(Clone, Copy, Debug)]
struct Slot {
    g: G,
    key: u32,
    place: Place,
    x: f32,
    y: f32,
    r: f32,
    c: f32,
    s: f32,
    ang: f32,
    /// Cone arc, ring, ray length.
    n: u8,
    k: u8,
    ray: u8,
    /// The pile's grains: shade, and whether on its crest.
    tone: f32,
    top: bool,
}

impl Slot {
    fn new(g: G, key: u32, place: Place) -> Slot {
        Slot { g, key, place, x: 0., y: 0., r: 0., c: 0., s: 0., ang: 0., n: 0, k: 0, ray: 0, tone: 0., top: false }
    }
    fn arc(g: G, key: u32, r: f32, (c, s, ang): (f32, f32, f32)) -> Slot {
        Slot { r, c, s, ang, ..Slot::new(g, key, Place::Arc) }
    }
    fn fix(g: G, key: u32, x: f32, y: f32) -> Slot {
        Slot { x, y, ..Slot::new(g, key, Place::Fix) }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Mode {
    /// Flying a curve: in to its slot, into the mouth, or thrown out.
    Fly,
    /// Swirling in the mouth until the thump.
    Wait,
    /// On its slot, on a spring.
    Bound,
    /// Dropping into the pile.
    Fall,
    /// Loose: drifting, fading.
    Free,
    /// Sucked into the mouth, gone.
    Die,
    /// Loose dust a fresh summon takes back (for one hand-out).
    Held,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Leg {
    In,
    Mouth,
    Out,
}

#[derive(Clone, Copy)]
struct Grain {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    a: f32,
    seed: f32,
    /// Its own look while loose: colour, size, glow.
    dc: Rgba,
    ds: f32,
    dg: f32,
    /// 0-1 from its loose look to its slot's.
    lit: f32,
    /// Its spring.
    k: f32,
    mode: Mode,
    leg: Leg,
    /// The flight: from, clock, length, sideways swirl, eased out (else in-out).
    x0: f32,
    y0: f32,
    tt: f32,
    dur: f32,
    curl: f32,
    out3: bool,
    /// Its place in the mouth.
    mx: f32,
    my: f32,
    slot: u16,
    delay: f32,
    life: f32,
    life0: f32,
    a0: f32,
    ember: bool,
    mic: bool,
    spark: f32,
    rise: f32,
    dead: bool,
}

const NONE: u16 = u16::MAX;

#[derive(Clone, Copy)]
struct Pulse {
    r: f32,
    v: f32,
    a: f32,
    out: bool,
}

/// What every grain's look depends on this frame.
#[derive(Clone, Copy)]
struct Frame {
    hot: f32,
    ch: Ch,
    pp: f32,
    max_k: i32,
    cone: Rgba,
    icon: Rgba,
    text: Rgba,
    seal: f32,
}

/// A grain's look: colour (alpha apart), size, glow, alpha, offset.
#[derive(Clone, Copy)]
struct Look {
    c: Rgba,
    size: f32,
    glow: f32,
    a: f32,
    dx: f32,
    dy: f32,
}

#[derive(Clone, Copy, PartialEq)]
enum How {
    Summon,
    Unmute,
    Mute,
    Morph,
}

const DUST: [Rgba; 6] = [LAVENDER, SUBTEXT0, MAUVE, SUBTEXT1, LAVENDER, OVERLAY1];

const MUTE_ICON: &[&str] = &["..#....", ".##.#.#", "###..#.", ".##.#.#", "..#...."];
const KBD_ICON: &[&str] = &["#.#.#.#", ".......", ".#.#.#.", ".......", ".#####."];
const MIC_OFF: &[&str] = &["#.###..", ".####..", "#.#.#.#", "#..#..#", ".####..", "...#.#.", "..###.#"];

pub struct Cone {
    /// Seconds since the first change.
    pub t: f32,
    /// When the cone lets go (the hold after the last change runs out).
    pub release_at: f32,
    m: Reading,
    ch: Ch,
    /// How far the rings reach (in rings), the panel's reach, the pump.
    reach: f32,
    rv: f32,
    pr: f32,
    prv: f32,
    p: f32,
    pv: f32,
    vis: f32,
    seal: f32,
    flash: f32,
    pulses: Vec<Pulse>,
    thrown: bool,
    throw_at: f32,
    released: bool,
    num_w: f32,
    mic_t: f32,
    pile_top: f32,
    parts: Vec<Grain>,
    slots: Vec<Slot>,
    old: Vec<Slot>,
    rings: Vec<Vec<(f32, f32, f32)>>,
    rays: Vec<(f32, f32, f32)>,
    arcs: Vec<Vec<(f32, f32, f32)>>,
    seed: u32,
    lm: Frame,
    // Scratch, kept between hand-outs.
    spare: Vec<usize>,
    taken: Vec<bool>,
    keys: HashMap<u32, u16>,
    open: Vec<u16>,
}

/// Points round the upper half circle, about `step` px apart.
fn arc_pts(r: f32, step: f32) -> Vec<(f32, f32, f32)> {
    let n = (PI * r / step).round() as usize;
    (0..n).map(|i| PI + (i as f32 + 0.5) / n as f32 * PI).map(|t| (t.cos(), t.sin(), t)).collect()
}

fn clamp(v: f32, a: f32, b: f32) -> f32 {
    v.max(a).min(b)
}
fn smooth(u: f32) -> f32 {
    let u = clamp(u, 0., 1.);
    u * u * (3. - 2. * u)
}
fn ease_out3(u: f32) -> f32 {
    1. - (1. - clamp(u, 0., 1.)).powi(3)
}
fn ease_io(u: f32) -> f32 {
    let u = clamp(u, 0., 1.);
    if u < 0.5 { 2. * u * u } else { 1. - 2. * (1. - u) * (1. - u) }
}
/// A steady pseudo-random 0-1 from two numbers (the pile's shape, jitter).
fn hash(i: f32, j: f32) -> f32 {
    let s = ((i as f64 * 127.1 + j as f64 * 311.7).sin() * 43758.5453) as f32;
    s - s.floor()
}
/// Between two colours in eighths (few distinct colours, few dot batches).
fn mix(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let t = (clamp(t, 0., 1.) * 8.).round() / 8.;
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Rgba(l(a.0, b.0), l(a.1, b.1), l(a.2, b.2), 1.0)
}
fn spring(x: &mut f32, v: &mut f32, target: f32, k: f32, z: f32, dt: f32) {
    let c = 2. * z * k.sqrt();
    *v += (k * (target - *x) - c * *v) * dt;
    *x += *v * dt;
}

/// The icon for a reading: its rows and an id for its slots' keys.
fn icon_of(m: &Reading) -> (u32, &'static [&'static str]) {
    match m.ch {
        Ch::Vol if m.muted => (1, MUTE_ICON),
        Ch::Vol => (2, crate::art::bar::SPEAKER),
        Ch::Bri => (3, crate::art::bar::SUN),
        Ch::Mic if m.muted => (4, MIC_OFF),
        Ch::Mic => (5, crate::art::MIC),
        Ch::Kbd => (6, KBD_ICON),
    }
}

/// The words under the icon: the level, or what a switch is at.
fn text_of(m: &Reading, buf: &mut String) {
    use std::fmt::Write;
    buf.clear();
    let s = match m.ch {
        Ch::Vol if m.muted => "MUTE",
        Ch::Mic if m.muted => "OFF",
        Ch::Mic => "LIVE",
        Ch::Kbd if m.pct <= 0 => "OFF",
        Ch::Kbd if m.pct >= 99 => "HIGH",
        Ch::Kbd if m.pct <= 50 => "LOW",
        Ch::Kbd => "MID",
        _ => {
            let _ = write!(buf, "{}", m.pct.max(0));
            return;
        }
    };
    buf.push_str(s);
}

/// The LED font's dot centres for `s` from its top-left corner, and its width.
fn text_cells(s: &str, mut f: impl FnMut(usize, f32, f32)) -> f32 {
    let mut col = 0;
    let mut j = 0;
    for (i, ch) in s.chars().enumerate() {
        if i > 0 {
            col += 1;
        }
        let g = crate::art::small_glyph(ch);
        for (y, row) in g.iter().enumerate() {
            for (x, k) in row.bytes().enumerate() {
                if k == b'#' {
                    f(j, (col + x) as f32 * 4. + 1.5, y as f32 * 4. + 1.5);
                    j += 1;
                }
            }
        }
        col += g[0].len();
    }
    col as f32 * 4. - 1.
}

fn icon_cells(rows: &[&str], mut f: impl FnMut(usize, f32, f32)) -> (f32, f32) {
    let mut j = 0;
    for (y, r) in rows.iter().enumerate() {
        for (x, k) in r.bytes().enumerate() {
            if k != b'.' {
                f(j, x as f32 * 4. + 1.5, y as f32 * 4. + 1.5);
                j += 1;
            }
        }
    }
    (rows[0].len() as f32 * 4. - 1., rows.len() as f32 * 4. - 1.)
}

fn key(g: u32, a: u32, b: u32) -> u32 {
    g << 24 | (a & 0xfff) << 12 | (b & 0xfff)
}

fn text_key(s: &str) -> u32 {
    s.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32))
}

impl Cone {
    pub fn new() -> Cone {
        let rays = (0..NRAY).map(|i| PI + (i as f32 + 0.5) / NRAY as f32 * PI).map(|t| (t.cos(), t.sin(), t)).collect();
        Cone {
            t: 0.,
            release_at: f32::MAX,
            m: Reading { ch: Ch::Vol, pct: 0, muted: false },
            ch: Ch::Vol,
            reach: 0.,
            rv: 0.,
            pr: 0.,
            prv: 0.,
            p: 0.,
            pv: 0.,
            vis: 0.,
            seal: 0.,
            flash: 0.,
            pulses: Vec::with_capacity(16),
            thrown: true,
            throw_at: -1.,
            released: true,
            num_w: 0.,
            mic_t: 0.,
            pile_top: H - 3.,
            parts: Vec::with_capacity(2048),
            slots: Vec::with_capacity(2048),
            old: Vec::with_capacity(2048),
            rings: (0..NR).map(|k| arc_pts(R0 + k as f32 * RP, 5.4)).collect(),
            rays,
            arcs: CONE.iter().map(|&r| arc_pts(r, 5.)).collect(),
            seed: 7,
            lm: Frame { hot: 0., ch: Ch::Vol, pp: 0., max_k: -1, cone: LAVENDER, icon: TEXT, text: TEXT, seal: 0. },
            spare: Vec::with_capacity(2048),
            taken: Vec::with_capacity(2048),
            keys: HashMap::with_capacity(2048),
            open: Vec::with_capacity(2048),
        }
    }

    fn rnd(&mut self) -> f32 {
        self.seed = self.seed.wrapping_add(0x6D2B_79F5);
        let s = self.seed;
        let mut t = (s ^ (s >> 15)).wrapping_mul(1 | s);
        t = (t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t))) ^ t;
        ((t ^ (t >> 14)) as f64 / 4294967296.0) as f32
    }
    fn rr(&mut self, a: f32, b: f32) -> f32 {
        a + self.rnd() * (b - a)
    }

    // ---- where the dots go ----------------------------------------------------

    fn num_y(&self) -> f32 {
        (CY - (R0 + self.reach.max(0.) * RP) - 16. - DIGITS_H).round()
    }

    fn slot_pos(&self, s: &Slot) -> (f32, f32) {
        match s.place {
            Place::Arc => (CX + s.r * s.c, CY + s.r * s.s),
            Place::Num => ((CX - self.num_w / 2.).round() + s.x, self.num_y() + s.y),
            Place::Fix => (s.x, s.y),
        }
    }

    fn ring_slots(&mut self) {
        let m = self.m;
        for k in 0..m.rings() {
            for (i, &v) in self.rings[k].iter().enumerate() {
                self.slots.push(Slot { k: k as u8, ..Slot::arc(G::Ring, key(4, k as u32, i as u32), R0 + k as f32 * RP, v) });
            }
        }
        if m.ch == Ch::Bri {
            let tg = m.pct as f32 / 100. * R100 as f32;
            for (i, &v) in self.rays.iter().enumerate() {
                let l = (tg * if i % 2 == 1 { 0.62 } else { 1. }).round() as usize;
                for k in 0..l {
                    let s = Slot::arc(G::Ring, key(5, i as u32, k as u32), R0 + k as f32 * RP, v);
                    self.slots.push(Slot { k: k as u8, ray: l as u8, ..s });
                }
            }
        }
    }

    /// A pile of `n` grains on the bottom edge, filled from the bottom up.
    fn pile_slots(&mut self, n: usize) {
        let from = self.slots.len();
        let hw0 = (33. * n as f32).sqrt();
        let rows = ((hw0 * 0.15).round() as i32).max(4);
        let mut j = 0;
        while j < rows + 6 && ((self.slots.len() - from) as f32) < n as f32 * 1.4 {
            let hw = hw0 * (1. - j as f32 / rows as f32).max(0.).powf(0.75) + 2.;
            let y = H - 3. - j as f32 * 4.4;
            let off = (j % 2) as f32 * 2.5;
            let mut x = -(hw / 5.).floor() * 5. - 5.;
            while x <= hw + 5. {
                let jf = j as f32;
                if x.abs() <= hw * (0.9 + 0.25 * hash(x, jf * 3.)) {
                    let s = Slot::fix(G::Pile, key(6, j as u32, (x + 1024.) as u32), CX + x + off + (hash(x, jf) - 0.5) * 2.6, y + (hash(jf, x * 2.) - 0.5) * 1.8);
                    self.slots.push(Slot { k: j as u8, tone: hash(jf, x), ..s });
                }
                x += 5.;
            }
            j += 1;
        }
        // Bottom up; the top row keeps its middle.
        self.slots[from..].sort_by(|a, b| a.k.cmp(&b.k).then((a.x - CX).abs().total_cmp(&(b.x - CX).abs())));
        self.slots.truncate(from + n);
        let top = self.slots[from..].last().map_or(0, |s| s.k);
        for s in &mut self.slots[from..] {
            s.top = s.k + 1 >= top;
        }
        self.pile_top = H - 3. - top as f32 * 4.4;
    }

    fn layout(&mut self, pile_n: usize) {
        std::mem::swap(&mut self.slots, &mut self.old);
        self.slots.clear();
        let m = self.m;
        let (iid, irows) = icon_of(&m);
        let mut txt = String::new();
        text_of(&m, &mut txt);
        let tk = text_key(&txt);
        if m.slumped() {
            self.pile_slots(pile_n);
            // The mute icon and MUTE sit on the pile.
            let tw = text_cells(&txt, |_, _, _| {});
            let iw = icon_cells(irows, |_, _, _| {}).0;
            let x0 = (CX - (iw + 12. + tw) / 2.).round();
            let y0 = (self.pile_top - 18. - DIGITS_H).round();
            let slots = &mut self.slots;
            icon_cells(irows, |j, x, y| slots.push(Slot::fix(G::Icon, key(2, iid, j as u32), x0 + x, y0 + 4. + y)));
            text_cells(&txt, |j, x, y| slots.push(Slot::fix(G::Num, key(3, tk, j as u32), x0 + iw + 12. + x, y0 + y)));
            return;
        }
        let slots = &mut self.slots;
        for (n, arc) in self.arcs.iter().enumerate() {
            for (i, &v) in arc.iter().enumerate() {
                slots.push(Slot { n: n as u8, ..Slot::arc(G::Cone, key(1, n as u32, i as u32), CONE[n], v) });
            }
        }
        let (iw, ih) = icon_cells(irows, |_, _, _| {});
        let (ix, iy) = ((CX - iw / 2.).round(), (CY - 15. - ih / 2. - 4.).round());
        icon_cells(irows, |j, x, y| slots.push(Slot::fix(G::Icon, key(2, iid, j as u32), ix + x, iy + y)));
        self.num_w = text_cells(&txt, |j, x, y| slots.push(Slot { x, y, ..Slot::new(G::Num, key(3, tk, j as u32), Place::Num) }));
        self.ring_slots();
    }
}

// ---- grains ------------------------------------------------------------------

/// A flight leg: a quadratic curve with a sideways swirl.
fn fly(p: &mut Grain, leg: Leg, dur: f32, curl: f32, delay: f32, out3: bool) {
    p.mode = Mode::Fly;
    p.leg = leg;
    (p.x0, p.y0) = (p.x, p.y);
    p.tt = -delay;
    p.dur = dur.max(0.05);
    p.curl = curl;
    p.out3 = out3;
}

#[derive(Clone, Copy, PartialEq)]
enum Let {
    /// Sucked back into the mouth (a ring no longer wanted).
    Die,
    /// Blown off (a reading's leftovers).
    Puff,
    /// Crumbling away at the end.
    Dissolve,
}

impl Cone {
    fn new_dust(&mut self, x: f32, y: f32, a: f32) -> usize {
        let seed = self.rnd() * 1000.;
        let dc = DUST[(self.rnd() * DUST.len() as f32) as usize % DUST.len()];
        let ds = if self.rnd() < 0.3 { 2. } else { 3. };
        let k = self.rr(700., 1050.);
        self.parts.push(Grain {
            x, y, vx: 0., vy: 0., a, seed, dc, ds, dg: 0., lit: 0., k,
            mode: Mode::Free, leg: Leg::In, x0: x, y0: y, tt: 0., dur: 1., curl: 0., out3: false,
            mx: x, my: y, slot: NONE, delay: 0., life: 1., life0: 1., a0: a,
            ember: false, mic: false, spark: 0., rise: 0., dead: false,
        });
        self.parts.len() - 1
    }

    /// Somewhere in the mouth on the way to its ring.
    fn mouth_of(&mut self, i: usize) {
        let s = self.slots[self.parts[i].slot as usize];
        let r = self.rr(24., MOUTH - 2.);
        let p = &mut self.parts[i];
        (p.mx, p.my) = (CX + r * s.c, CY + r * s.s);
    }

    fn throw_out(&mut self, i: usize, delay: f32) {
        let s = self.slots[self.parts[i].slot as usize];
        let dur = 0.13 + (s.r - MOUTH) / 820. + self.rr(0., 0.03);
        fly(&mut self.parts[i], Leg::Out, dur, 0., delay, true);
    }

    /// From afar: the cone, icon and number fly straight to their places,
    /// ring dust gathers in the mouth first, all by the thump.
    fn summon_to(&mut self, i: usize, far: bool) {
        let s = self.slots[self.parts[i].slot as usize];
        let (tx, ty) = self.slot_pos(&s);
        let p = self.parts[i];
        let d = (tx - p.x).hypot(ty - p.y);
        let budget = self.throw_at - self.t - 0.04;
        let nat = 0.22 + d / 2000. + self.rr(0., 0.12);
        let curl = if far { 0.4 } else { -0.18 };
        if s.g == G::Ring {
            self.mouth_of(i);
            fly(&mut self.parts[i], Leg::Mouth, budget.min((nat + 0.1).max(0.25)), curl, 0., false);
        } else {
            fly(&mut self.parts[i], Leg::In, (budget - 0.2).min(nat), curl, 0., false);
        }
    }

    /// Lets a grain go, keeping the look it had. `old`: its slot is in the
    /// layout just replaced.
    fn release(&mut self, i: usize, how: Let, old: bool) {
        let p = self.parts[i];
        let s = (p.slot != NONE).then(|| if old { self.old[p.slot as usize] } else { self.slots[p.slot as usize] });
        let lk = self.look(&p, s.as_ref());
        let p = &mut self.parts[i];
        (p.dc, p.ds, p.dg, p.a, p.a0) = (lk.c, lk.size, lk.glow.min(2.), lk.a, lk.a);
        (p.x, p.y) = (p.x + lk.dx, p.y + lk.dy);
        (p.slot, p.lit, p.mode, p.delay) = (NONE, 0., Mode::Free, 0.);
        let (dx, dy) = (p.x - CX, p.y - CY);
        let d = dx.hypot(dy).max(1.);
        match how {
            Let::Die => {
                let dur = self.rr(0.16, 0.24);
                let p = &mut self.parts[i];
                (p.mode, p.x0, p.y0, p.tt, p.dur) = (Mode::Die, p.x, p.y, 0., dur);
                (p.mx, p.my) = (CX + dx / d * (MOUTH + 2.), CY + dy / d * (MOUTH + 2.));
            }
            Let::Puff => {
                let (v, side, up, life) = (self.rr(40., 140.), self.rr(-40., 40.), self.rr(60., 200.), self.rr(0.3, 0.55));
                let red = self.ch == Ch::Vol;
                let p = &mut self.parts[i];
                (p.vx, p.vy, p.life, p.life0) = (dx / d * v + side, -up, life, life);
                if red && p.dc != TEXT {
                    p.dc = mix(p.dc, RED, 0.5);
                }
            }
            Let::Dissolve => {
                // The outside lets go first, the cone last; it drifts up and away.
                let (late, v, side, up, life) = (self.rr(0., 0.08), self.rr(40., 140.), self.rr(-25., 25.), self.rr(40., 110.), self.rr(0.85, 1.35));
                let p = &mut self.parts[i];
                p.delay = clamp(1. - (d - 40.) / 180., 0., 1.) * 0.45 + late;
                (p.vx, p.vy, p.life, p.life0) = (dx / d * v + side, dy / d * v - up, life, life);
            }
        }
    }

    /// Hands the grains round a new layout: grains whose slot is still
    /// there keep it, the rest go to the open slots group by group (spread
    /// evenly, in angle or x order, so nothing crosses), new dust fills what
    /// is left, and what nobody needs is let go.
    fn retarget(&mut self, how: How, pile_n: usize) {
        self.layout(pile_n);
        self.keys.clear();
        for (i, s) in self.slots.iter().enumerate() {
            self.keys.insert(s.key, i as u16);
        }
        self.taken.clear();
        self.taken.resize(self.slots.len(), false);
        let mut spare = std::mem::take(&mut self.spare);
        spare.clear();
        for i in 0..self.parts.len() {
            let p = self.parts[i];
            if p.slot == NONE || matches!(p.mode, Mode::Die | Mode::Free) {
                continue;
            }
            match self.keys.get(&self.old[p.slot as usize].key) {
                Some(&si) if !self.taken[si as usize] => {
                    self.parts[i].slot = si;
                    self.taken[si as usize] = true;
                    if how == How::Unmute && self.slots[si as usize].g == G::Ring {
                        self.mouth_of(i);
                        fly(&mut self.parts[i], Leg::Mouth, 0.3, -0.2, 0., false);
                    }
                }
                _ => spare.push(i),
            }
        }
        // A fresh summon also catches dust still drifting away.
        if how == How::Summon {
            for i in 0..self.parts.len() {
                let p = &mut self.parts[i];
                if p.mode == Mode::Free && !p.ember && p.life > 0.25 {
                    p.mode = Mode::Held;
                    spare.push(i);
                }
            }
        }
        let mut open = std::mem::take(&mut self.open);
        for g in [G::Icon, G::Num, G::Pile, G::Cone, G::Ring] {
            open.clear();
            open.extend((0..self.slots.len() as u16).filter(|&s| self.slots[s as usize].g == g && !self.taken[s as usize]));
            if open.is_empty() {
                continue;
            }
            if g == G::Pile {
                self.fill_pile(&open, &mut spare);
            } else {
                self.hand_out(g, how, &mut open, &mut spare);
            }
            for &s in open.iter() {
                if !self.taken[s as usize] {
                    self.taken[s as usize] = true;
                    self.new_for(s, g, how);
                }
            }
        }
        self.open = open;
        // Dust nobody needs: ring dust is sucked back in, the rest puffs away.
        for &i in &spare {
            let p = self.parts[i];
            if p.mode == Mode::Held {
                self.parts[i].mode = Mode::Free;
            } else if p.slot != NONE && self.old[p.slot as usize].g == G::Ring && how != How::Mute {
                self.release(i, Let::Die, true);
            } else {
                self.release(i, Let::Puff, true);
            }
        }
        self.spare = spare;
    }

    /// The pile, greedily: the low grains near the middle land first and
    /// fill its bottom.
    fn fill_pile(&mut self, open: &[u16], spare: &mut Vec<usize>) {
        for &s in open {
            let sl = self.slots[s as usize];
            let best = spare.iter().enumerate().min_by(|a, b| {
                let c = |i: usize| (self.parts[i].x - sl.x).abs() + 0.7 * (H - self.parts[i].y);
                c(*a.1).total_cmp(&c(*b.1))
            });
            let Some((at, &i)) = best else { break };
            spare.swap_remove(at);
            self.taken[s as usize] = true;
            let (delay, vy) = (self.rr(0., 0.06), self.rr(0., 60.));
            let p = &mut self.parts[i];
            p.slot = s;
            p.mode = Mode::Fall;
            p.delay = delay + (H - p.y) / 2600.;
            (p.vx, p.vy, p.lit) = (0., -vy, 0.);
            p.dc = mix(p.dc, RED, 0.6);
        }
    }

    /// Spare grains to a group's open slots, same group first, in order.
    fn hand_out(&mut self, g: G, how: How, open: &mut [u16], spare: &mut Vec<usize>) {
        let mine = |c: &Cone, i: usize| c.parts[i].slot != NONE && c.parts[i].mode != Mode::Held && c.old[c.parts[i].slot as usize].g == g;
        spare.sort_by_key(|&i| !mine(self, i));
        let n = open.len().min(spare.len());
        if n == 0 {
            return;
        }
        let along = matches!(g, G::Num | G::Icon);
        let slot_key = |c: &Cone, s: u16| {
            let sl = &c.slots[s as usize];
            match (along, sl.place) {
                (true, _) => c.slot_pos(sl).0,
                (false, Place::Arc) => sl.ang,
                _ => {
                    let (x, y) = c.slot_pos(sl);
                    (y - CY).atan2(x - CX)
                }
            }
        };
        let part_key = |c: &Cone, i: usize| {
            let p = &c.parts[i];
            if along { p.x } else { (p.y - CY).atan2(p.x - CX) }
        };
        open.sort_by(|a, b| slot_key(self, *a).total_cmp(&slot_key(self, *b)));
        let used = &mut spare[..n];
        used.sort_by(|a, b| part_key(self, *a).total_cmp(&part_key(self, *b)));
        let ns = open.len();
        for j in 0..n {
            let i = spare[j];
            let s = open[j * ns / n];
            self.taken[s as usize] = true;
            let held = self.parts[i].mode == Mode::Held;
            let p = &mut self.parts[i];
            p.slot = s;
            p.lit = p.lit.min(0.5);
            if matches!(how, How::Summon | How::Unmute) || held {
                self.summon_to(i, false);
            } else if g == G::Ring && !self.thrown {
                self.mouth_of(i);
                fly(&mut self.parts[i], Leg::Mouth, 0.2, 0., 0., false);
            } else if how == How::Mute {
                // The label falls with the cone, lands on the pile, then hops up into MUTE.
                let (rise, delay, vy) = (self.rr(0.17, 0.24), self.rr(0., 0.03), self.rr(0., 40.));
                let p = &mut self.parts[i];
                (p.mode, p.rise, p.delay, p.vx, p.vy, p.lit) = (Mode::Fall, rise, delay, 0., -vy, 0.);
                p.dc = mix(p.dc, RED, 0.6);
            } else {
                p.mode = Mode::Bound;
            }
        }
        spare.drain(..n);
    }

    /// New dust for a slot nobody reached.
    fn new_for(&mut self, s: u16, g: G, how: How) {
        match how {
            How::Summon | How::Unmute => {
                // In from the surface's edges and beyond (faded in as it comes).
                let (x, y) = (self.rr(-40., W + 40.), self.rr(-40., H - 5.));
                let i = self.new_dust(x, y, 0.);
                self.parts[i].slot = s;
                self.summon_to(i, true);
            }
            _ if g == G::Ring => {
                let i = self.new_dust(0., 0., 0.6);
                self.parts[i].slot = s;
                self.mouth_of(i);
                let p = &mut self.parts[i];
                (p.x, p.y) = (p.mx, p.my);
                if self.thrown {
                    p.lit = 1.;
                    let d = self.rr(0., 0.02);
                    self.throw_out(i, d);
                } else {
                    p.mode = Mode::Wait;
                }
            }
            How::Mute => {
                let (x, y, dur) = (self.rr(0., W), self.rr(0., H - 5.), self.rr(0.35, 0.55));
                let i = self.new_dust(x, y, 0.);
                self.parts[i].slot = s;
                fly(&mut self.parts[i], Leg::In, dur, 0.3, 0., false);
            }
            How::Morph => {
                // Borrowed from the reading already there.
                let from = self.parts.iter().find(|q| q.slot != NONE && q.slot != s && self.slots[q.slot as usize].g == g).map(|q| (q.x, q.y));
                let (x, y) = match from {
                    Some(at) => at,
                    None => (CX + self.rr(-30., 30.), CY - 40.),
                };
                let i = self.new_dust(x, y, 0.5);
                self.parts[i].slot = s;
                self.parts[i].mode = Mode::Bound;
            }
        }
    }
}

// ---- what the keys do ----------------------------------------------------------

impl Cone {
    fn target(&self) -> f32 {
        if !self.thrown {
            return 0.;
        }
        let m = self.m;
        match m.ch {
            Ch::Vol if m.muted => 0.,
            Ch::Vol | Ch::Bri => m.pct as f32 / 100. * R100 as f32,
            Ch::Mic if m.muted => 0.,
            Ch::Mic => 13.,
            Ch::Kbd => m.rings() as f32,
        }
    }

    /// A change: the first one summons the dust; later ones pump the cone
    /// and throw (or suck back) a ring; a mute slumps it into a pile.
    pub fn kick(&mut self, ev: Ev, m: Reading) {
        self.m = m;
        self.frame_state();
        let fresh = self.released;
        self.released = false;
        self.flash = 1.;
        if fresh {
            self.ch = m.ch;
            (self.reach, self.rv, self.pr, self.prv, self.seal) = (0., 0., 0., 0., 0.);
            self.pulses.clear();
            if m.slumped() {
                self.thrown = true;
                self.retarget(How::Mute, 300);
            } else {
                self.thrown = false;
                self.throw_at = self.t + 0.72;
                self.retarget(How::Summon, 300);
            }
            return;
        }
        self.ch = m.ch;
        if ev.toggled && m.slumped() {
            // Mute: everything slumps into a pile of red sand.
            let n = self.parts.iter().filter(|p| p.slot != NONE && self.slots[p.slot as usize].g != G::Icon).count();
            self.pv -= 30.;
            self.pulses.clear();
            self.retarget(How::Mute, ((n as f32 * 0.7).round() as usize).clamp(140, 460));
            return;
        }
        if ev.unmute {
            // The pile leaps back up into the cone, which throws its rings again.
            self.thrown = false;
            self.throw_at = self.t + 0.42;
            (self.reach, self.rv, self.pr, self.prv) = (0., 0., 0., 0.);
            self.retarget(How::Unmute, 300);
            return;
        }
        self.retarget(How::Morph, 300);
        if !self.thrown {
            return;
        }
        self.pv += match ev.dir.signum() {
            1 => 15.,
            -1 => -9.,
            _ => 0.,
        };
        if ev.out {
            self.pulses.push(Pulse { r: MOUTH + 2., v: 640., a: 1., out: true });
        }
        if ev.back {
            self.pulses.push(Pulse { r: R0 + self.reach * RP, v: -520., a: 0.9, out: false });
        }
        if ev.toggled && m.ch == Ch::Mic {
            self.pv += if m.muted { -20. } else { 20. };
        }
    }

    pub fn step(&mut self) {
        let dt = STEP;
        self.t += dt;
        let t = self.t;
        let show = t < self.release_at;
        let m = self.m;
        // The throw: the cone thumps, and the gathered dust flies out as rings.
        if !self.thrown && t >= self.throw_at {
            self.thrown = true;
            self.pv += 24.;
            self.flash = 1.;
            self.pulses.push(Pulse { r: MOUTH + 2., v: 640., a: 1.1, out: true });
            for i in 0..self.parts.len() {
                let p = self.parts[i];
                if p.slot == NONE || self.slots[p.slot as usize].g != G::Ring {
                    continue;
                }
                if p.mode == Mode::Wait || (p.mode == Mode::Fly && p.leg == Leg::Mouth) {
                    if p.mode == Mode::Fly {
                        (self.parts[i].x, self.parts[i].y) = (p.mx, p.my);
                    }
                    self.parts[i].lit = 1.;
                    // Ring after ring.
                    let d = self.slots[p.slot as usize].k as f32 * 0.013 + self.rr(0., 0.02);
                    self.throw_out(i, d);
                }
            }
        }
        // Let go: the cone crumbles back into dust.
        if !show && !self.released {
            self.released = true;
            self.frame_state();
            for i in 0..self.parts.len() {
                if self.parts[i].slot != NONE {
                    self.release(i, Let::Dissolve, false);
                }
            }
        }
        let on = if show && self.thrown && !m.slumped() { 1. } else { 0. };
        self.vis += clamp(on - self.vis, -dt / 0.35, dt / 0.25);
        let target = self.target();
        spring(&mut self.reach, &mut self.rv, target, 240., 0.48, dt);
        spring(&mut self.pr, &mut self.prv, if self.thrown { NR as f32 } else { 0. }, 70., 1., dt);
        spring(&mut self.p, &mut self.pv, 0., 900., 0.16, dt);
        let front = R0 + self.reach.max(0.) * RP;
        for p in &mut self.pulses {
            p.r += p.v * dt;
            p.a -= dt * 0.7;
            if p.out && p.r > front + 4. {
                p.a -= dt * 8.;
            }
            if !p.out && p.r < 54. {
                p.a -= dt * 9.;
            }
        }
        self.pulses.retain(|p| p.a > 0.);
        let sealed = if m.ch == Ch::Mic && m.muted && show { 1. } else { 0. };
        self.seal += clamp(sealed - self.seal, -dt / 0.4, dt / 0.55);
        let hot = m.hot();
        if hot > 0. && show {
            self.pv += (self.rnd() - 0.5) * hot * 1400. * dt;
        }
        self.flash *= (-dt * 7.).exp();
        if m.ch == Ch::Mic && !m.muted && show && self.thrown {
            self.draw_in(dt);
        }
        if hot > 0. && show && self.rnd() < hot * 22. * dt {
            self.ember();
        }
        for i in 0..self.parts.len() {
            self.move_grain(i, dt);
        }
        self.parts.retain(|p| !p.dead && !(p.mode == Mode::Free && p.life <= 0.));
    }

    /// The live microphone draws green dust in towards the cone.
    fn draw_in(&mut self, dt: f32) {
        self.mic_t -= dt;
        if self.mic_t > 0. {
            return;
        }
        self.mic_t += 0.34;
        let r14 = R0 + 14. * RP;
        for j in (0..self.rings[14].len()).step_by(2) {
            let v = self.rings[14][j];
            let r = r14 + self.rr(-3., 3.);
            let i = self.new_dust(CX + r * v.0, CY + r * v.1, 0.);
            let p = &mut self.parts[i];
            (p.mode, p.mic, p.x0, p.y0, p.tt, p.dur, p.a0) = (Mode::Die, true, p.x, p.y, 0., 0.62, 0.85);
            (p.dc, p.ds, p.dg) = (GREEN, 3., 3.);
            (p.mx, p.my) = (CX + (MOUTH + 1.) * v.0, CY + (MOUTH + 1.) * v.1);
        }
    }

    /// A spark spat off a hot ring.
    fn ember(&mut self) {
        let hot = |c: &Cone, p: &Grain| p.mode == Mode::Bound && p.slot != NONE && c.slots[p.slot as usize].g == G::Ring && c.slots[p.slot as usize].k as usize >= R100;
        let n = self.parts.iter().filter(|p| hot(self, p)).count();
        if n == 0 {
            return;
        }
        let pick = ((self.rnd() * n as f32) as usize).min(n - 1);
        let Some(h) = self.parts.iter().filter(|p| hot(self, p)).nth(pick).copied() else { return };
        let (vx, vy) = (self.rr(-30., 30.), -self.rr(70., 170.));
        let i = self.new_dust(h.x, h.y, 1.);
        let q = &mut self.parts[i];
        (q.mode, q.ember, q.delay, q.vx, q.vy, q.life, q.life0, q.a0) = (Mode::Free, true, 0., vx, vy, 0.8, 0.8, 1.);
        (q.dc, q.ds, q.dg) = (PEACH, 2., 6.);
    }

    fn move_grain(&mut self, i: usize, dt: f32) {
        let t = self.t;
        let mut p = self.parts[i];
        let slot = (p.slot != NONE).then(|| self.slots[p.slot as usize]);
        match p.mode {
            Mode::Fly => {
                p.tt += dt;
                if p.tt >= 0. {
                    let u = clamp(p.tt / p.dur, 0., 1.);
                    let e = if p.out3 { ease_out3(u) } else { ease_io(u) };
                    let (tx, ty) = match (p.leg, slot) {
                        (Leg::Mouth, _) | (_, None) => (p.mx, p.my),
                        (_, Some(s)) => self.slot_pos(&s),
                    };
                    let (ddx, ddy) = (tx - p.x0, ty - p.y0);
                    let (qx, qy) = ((p.x0 + tx) / 2. - ddy * p.curl, (p.y0 + ty) / 2. + ddx * p.curl);
                    let nx = (1. - e) * (1. - e) * p.x0 + 2. * (1. - e) * e * qx + e * e * tx;
                    let ny = (1. - e) * (1. - e) * p.y0 + 2. * (1. - e) * e * qy + e * e * ty;
                    (p.vx, p.vy, p.x, p.y) = ((nx - p.x) / dt, (ny - p.y) / dt, nx, ny);
                    if p.leg != Leg::Out {
                        let to = if p.leg == Leg::Mouth { 0.55 } else { 0.8 };
                        p.a += (to - p.a) * (1. - (-dt * 9.).exp());
                    }
                    if u >= 1. {
                        if p.leg == Leg::Mouth {
                            p.mode = Mode::Wait;
                        } else {
                            p.mode = Mode::Bound;
                            (p.vx, p.vy, p.lit) = (p.vx * 0.12, p.vy * 0.12, 1.);
                            p.spark = if p.leg == Leg::Out { 0.7 } else { 1. };
                        }
                    }
                }
            }
            Mode::Wait => {
                // Swirling in the mouth, waiting for the thump.
                let w = t * 5. + p.seed;
                (p.x, p.y, p.vx, p.vy) = (p.mx + w.sin() * 2.5, p.my + (w * 1.3).cos() * 2., 0., 0.);
            }
            Mode::Bound => {
                if let Some(s) = slot {
                    let (tx, ty) = self.slot_pos(&s);
                    let num = s.g == G::Num;
                    let k = if num { 1600. } else { p.k };
                    let c = 2. * k.sqrt() * if num { 0.9 } else { 0.82 };
                    p.vx += (k * (tx - p.x) - c * p.vx) * dt;
                    p.vy += (k * (ty - p.y) - c * p.vy) * dt;
                    p.x += p.vx * dt;
                    p.y += p.vy * dt;
                }
                p.lit = (p.lit + dt * 6.).min(1.);
                p.spark = (p.spark - dt * 3.5).max(0.);
            }
            Mode::Fall => {
                if p.delay > 0. {
                    p.delay -= dt;
                    p.x += (hash(p.seed, t * 40.) - 0.5) * 1.2;
                } else {
                    p.vy += 2600. * dt;
                    p.y += p.vy * dt;
                    if p.rise > 0. {
                        p.rise -= dt;
                        if p.rise <= 0. || p.y > H - 8. {
                            p.y = p.y.min(H - 8.);
                            (p.mode, p.rise, p.vy) = (Mode::Bound, 0., -300.);
                        }
                    } else if let Some(s) = slot {
                        p.x += (s.x - p.x) * (1. - (-dt * 7.).exp());
                        if p.y >= s.y {
                            p.y = s.y;
                            if p.vy > 160. {
                                p.vy *= -0.28;
                            } else {
                                (p.mode, p.vx, p.vy) = (Mode::Bound, 0., 0.);
                            }
                        }
                    }
                }
            }
            Mode::Free | Mode::Held => {
                if p.delay > 0. {
                    p.delay -= dt;
                } else {
                    if !p.ember {
                        let ax = (p.y * 0.012 + t * 1.7 + p.seed).sin() * 150.;
                        let ay = (p.x * 0.010 + t * 1.3 + p.seed * 0.7).cos() * 100. - 45.;
                        p.vx += ax * dt;
                        p.vy += ay * dt;
                    }
                    let f = (-1.3 * dt).exp();
                    p.vx *= f;
                    p.vy *= f;
                    p.x += p.vx * dt;
                    p.y += p.vy * dt;
                    p.life -= dt;
                    p.a = p.a0 * (p.life / p.life0).max(0.).powf(1.3);
                }
            }
            Mode::Die => {
                p.tt += dt;
                let u = clamp(p.tt / p.dur, 0., 1.);
                let e = if p.mic { u * u } else { ease_out3(u) };
                let (nx, ny) = (p.x0 + (p.mx - p.x0) * e, p.y0 + (p.my - p.y0) * e);
                (p.vx, p.vy, p.x, p.y) = ((nx - p.x) / dt, (ny - p.y) / dt, nx, ny);
                p.a = if p.mic { p.a0 * (u * 4.).min(1.) * (1. - smooth((u - 0.7) / 0.3)) } else { p.a0 * (1. - u).powf(1.5) };
                p.dead = u >= 1.;
            }
        }
        self.parts[i] = p;
    }

    /// Nothing moves and nothing will until the next change (or the let-go):
    /// no frames are needed. Snaps everything onto its rest.
    pub fn settle(&mut self) -> bool {
        if self.empty() {
            return true;
        }
        let show = self.t < self.release_at;
        let m = self.m;
        if !self.thrown || !self.pulses.is_empty() || (!show && !self.released) {
            return false;
        }
        // The hot hum and the live microphone's draw move as long as they show.
        if show && (m.hot() > 0. || (m.ch == Ch::Mic && !m.muted)) {
            return false;
        }
        let vis = if show && !m.slumped() { 1. } else { 0. };
        let seal = if m.ch == Ch::Mic && m.muted && show { 1. } else { 0. };
        let target = self.target();
        // Within what can be seen: the panel's last ring is out at NR - 1,
        // the number moves in whole pixels, a hundredth of a pump is a
        // twentieth of a pixel.
        let still = (self.vis - vis).abs() < 1e-3
            && (self.seal - seal).abs() < 1e-3
            && (self.reach - target).abs() < 0.02
            && self.rv.abs() < 0.1
            && self.pr > (NR - 1) as f32 + 0.01
            && self.p.abs() < 0.01
            && self.pv.abs() < 0.5
            && self.flash < 0.03;
        if !still {
            return false;
        }
        for p in &self.parts {
            if p.mode != Mode::Bound || p.lit < 1. || p.spark > 0. || p.slot == NONE {
                return false;
            }
            let (x, y) = self.slot_pos(&self.slots[p.slot as usize]);
            if (p.x - x).abs() > 0.05 || (p.y - y).abs() > 0.05 || p.vx.abs() > 1. || p.vy.abs() > 1. {
                return false;
            }
        }
        (self.vis, self.seal, self.reach, self.rv, self.pr, self.prv, self.p, self.pv, self.flash) = (vis, seal, target, 0., NR as f32, 0., 0., 0., 0.);
        for i in 0..self.parts.len() {
            let (x, y) = self.slot_pos(&self.slots[self.parts[i].slot as usize]);
            let p = &mut self.parts[i];
            (p.x, p.y, p.vx, p.vy) = (x, y, 0., 0.);
        }
        true
    }

    /// Gone: let go and every grain faded.
    fn empty(&self) -> bool {
        self.released && self.parts.is_empty() && self.vis <= 0.004
    }
}

// ---- how each dot looks right now ------------------------------------------------

impl Cone {
    fn pulse_at(&self, r: f32) -> (f32, f32) {
        let (mut g, mut d) = (0., 0.);
        for p in &self.pulses {
            let e = (-((r - p.r) / 7.).powi(2)).exp() * p.a;
            g += e;
            d += e * if p.out { 3.2 } else { -3.2 };
        }
        (g, d)
    }

    fn frame_state(&mut self) {
        let m = self.m;
        let hot = m.hot();
        let ch = self.ch;
        let max_k = self.parts.iter().filter(|p| p.slot != NONE).map(|p| &self.slots[p.slot as usize]).filter(|s| s.g == G::Ring).map(|s| s.k as i32).max().unwrap_or(-1);
        let mute = m.mute_state();
        self.lm = Frame {
            hot,
            ch,
            pp: clamp(self.p, -2.2, 2.2),
            max_k,
            cone: match ch {
                Ch::Bri => YELLOW,
                Ch::Mic if m.muted => OVERLAY0,
                Ch::Mic => GREEN,
                Ch::Kbd => SKY,
                Ch::Vol if hot > 0. => mix(LAVENDER, PEACH, hot),
                Ch::Vol => LAVENDER,
            },
            icon: match ch {
                _ if mute => RED,
                Ch::Bri => YELLOW,
                Ch::Mic => GREEN,
                Ch::Kbd => SKY,
                Ch::Vol if hot > 0. => PEACH,
                Ch::Vol => TEXT,
            },
            text: match ch {
                _ if mute => RED,
                Ch::Vol if hot > 0. => mix(PEACH, RED, hot),
                Ch::Vol => TEXT,
                Ch::Bri => YELLOW,
                Ch::Mic => GREEN,
                Ch::Kbd => SKY,
            },
            seal: ease_out3((self.seal - 0.25) / 0.75),
        };
    }

    fn slot_look(&self, p: &Grain, s: &Slot) -> Look {
        let l = &self.lm;
        let lk = |c, size, glow, a, dx, dy| Look { c, size, glow, a, dx, dy };
        match s.g {
            G::Cone if s.n == 4 => {
                // The surround: the microphone's seal closes it in red from both ends.
                let closed = l.seal > 0.01 && (s.ang - 1.5 * PI).abs() >= (1. - l.seal) * PI / 2. - 0.001;
                if closed { lk(RED, 3., 5., 0.95, 0., 0.) } else { lk(SURFACE2, 3., 0., 0.6, 0., 0.) }
            }
            G::Cone => {
                let n = s.n as f32;
                let sc = 0.08 * l.pp * (1. - n * 0.2) * s.r;
                let dim = if l.ch == Ch::Bri { 0.35 + 0.65 * self.m.pct as f32 / 100. } else { 1. };
                let a = clamp(0.66 - n * 0.08 + 0.18 * l.pp, 0.1, 0.95) * dim;
                lk(l.cone, 3., if l.pp > 0.8 { 3. } else { 0. }, a, sc * s.c, sc * s.s)
            }
            G::Icon => lk(l.icon, 3., if l.hot > 0. { 6. } else { 3. }, 1., 0., 0.),
            G::Num => lk(l.text, 3., if l.hot > 0. { 8. } else { 3. }, 1., 0., 0.),
            G::Pile => {
                let c = if s.tone < 0.18 {
                    mix(RED, PEACH, 0.4)
                } else if s.tone > 0.85 {
                    mix(RED, MAUVE, 0.3)
                } else {
                    RED
                };
                lk(c, if s.tone < 0.3 { 2. } else { 3. }, if s.top { 3. } else { 0. }, if s.top { 0.9 } else { 0.28 + 0.55 * s.tone }, 0., 0.)
            }
            G::Ring => {
                let k = s.k as i32;
                let (g, dr) = self.pulse_at(s.r);
                let (dx, dy) = (dr * s.c, dr * s.s);
                match l.ch {
                    Ch::Bri => {
                        let ray = s.ray as i32;
                        let f = (k + 1) as f32 / ray.max(1) as f32;
                        if k == ray - 1 { lk(YELLOW, 4., 5., 1., dx, dy) } else { lk(mix(PEACH, YELLOW, f), 3., 2., 0.3 + 0.55 * f + g * 0.5, dx, dy) }
                    }
                    Ch::Kbd => {
                        let edge = k == 9 || k == l.max_k;
                        lk(if k < 10 { SKY } else { BLUE }, 3., if edge { 4. } else { 2. }, if edge { 0.95 } else { 0.5 } + g * 0.7, dx, dy)
                    }
                    _ => {
                        let boost = k >= R100 as i32;
                        let front = k == l.max_k;
                        let c = if boost { mix(PEACH, RED, (k - R100 as i32) as f32 / (NR - R100 - 1) as f32) } else { mix(MAUVE, LAVENDER, k as f32 / R100 as f32) };
                        let crest = (l.max_k - k) % 3 == 0;
                        let base = if crest { 0.42 } else { 0.15 };
                        let mut a = if front { 1. } else { base + 0.38 * ((k + 1) as f32 / (l.max_k + 1).max(1) as f32).powi(2) };
                        a += g * 0.8 + if front { self.flash * 0.3 } else { 0. };
                        let (mut jx, mut jy) = (0., 0.);
                        if boost && l.hot > 0. {
                            let tick = (self.t * 30.).floor();
                            jx = (hash(p.seed, tick) - 0.5) * l.hot * 1.6;
                            jy = (hash(p.seed * 3., tick) - 0.5) * l.hot * 1.6;
                        }
                        let glow = match (boost, front) {
                            (true, true) => 8.,
                            (true, false) => 5.,
                            (false, true) => 4.,
                            _ => 2.,
                        };
                        lk(c, if front { 4. } else { 3. }, glow, a, dx + jx, dy + jy)
                    }
                }
            }
        }
    }

    fn look(&self, p: &Grain, s: Option<&Slot>) -> Look {
        let own = Look { c: p.dc, size: p.ds, glow: p.dg, a: p.a, dx: 0., dy: 0. };
        let Some(s) = s.filter(|_| !matches!(p.mode, Mode::Free | Mode::Die | Mode::Held)) else { return own };
        match p.mode {
            Mode::Fall => return Look { size: 3., glow: 0., a: p.a.max(0.6), ..own },
            Mode::Wait => return Look { size: 2., glow: 0., a: p.a * 0.6, ..own },
            Mode::Fly if p.leg != Leg::Out => return Look { glow: 0., ..own },
            _ => {}
        }
        let mut l = self.slot_look(p, s);
        if p.mode == Mode::Fly {
            // In flight: plain dust.
            return Look { a: (l.a * 0.75 + 0.2).min(0.8), size: 3., glow: 0., dx: 0., dy: 0., ..l };
        }
        if p.lit < 1. {
            l.a = p.a + (l.a - p.a) * p.lit;
            if p.lit < 0.4 {
                (l.c, l.glow) = (p.dc, 0.);
            }
        }
        if p.spark > 0. {
            // Each grain sparkles as it lands.
            l.a = l.a.max(p.spark);
            l.glow = l.glow.max(4. * p.spark);
        }
        l
    }

    /// The frame: the unlit panel the rings sit in, then the dust. Returns
    /// where the BOOST note goes (its left middle) and its alpha.
    pub fn paint(&mut self, pt: &mut Painter) -> Option<(f32, f32, f32)> {
        self.frame_state();
        let vis = clamp(self.vis, 0., 1.);
        if self.parts.is_empty() && vis < 0.004 {
            return None;
        }
        let pan_r = R0 + self.pr * RP;
        if vis > 0.004 {
            self.panel(pt, vis, pan_r);
        }
        for p in &self.parts {
            let s = (p.slot != NONE).then(|| &self.slots[p.slot as usize]);
            let l = self.look(p, s);
            if l.a <= 0.01 {
                continue;
            }
            let (x, y) = (p.x + l.dx, p.y + l.dy);
            let sp = p.vx.hypot(p.vy);
            if sp > 200. && p.mode != Mode::Bound && (p.seed as i32) % 2 == 0 {
                // A short streak behind fast dust.
                let n = if sp > 900. { 4 } else { 3 };
                for j in 1..=n {
                    let f = 0.008 * j as f32;
                    pt.dot(x - p.vx * f, y - p.vy * f, l.size, l.c, l.a * 0.5 * (1. - j as f32 / (n + 1) as f32), 0.);
                }
            }
            pt.dot(x, y, l.size, l.c, l.a, l.glow);
        }
        (self.lm.hot > 0. && vis > 0.1 && self.m.ch == Ch::Vol).then(|| ((CX + self.num_w / 2.).round() + 10., self.num_y() + 13., 0.85 * vis))
    }

    /// The unlit dots the rings sit in: the rest of the way to 150%, the
    /// dashed 100 ring, the boost zone faintly red; or the rest of each ray.
    fn panel(&self, pt: &mut Painter, vis: f32, pan_r: f32) {
        if self.ch == Ch::Bri {
            for (i, r) in self.rays.iter().enumerate() {
                let short = if i % 2 == 1 { 0.62 } else { 1. };
                let lit = (self.m.pct as f32 / 100. * R100 as f32 * short).round() as usize;
                let full = (R100 as f32 * short).round() as usize;
                for k in lit..full {
                    let rad = R0 + k as f32 * RP;
                    if rad > pan_r {
                        break;
                    }
                    pt.dot(CX + rad * r.0, CY + rad * r.1, 3., TEXT, 0.06 * vis, 0.);
                }
            }
            return;
        }
        let max_k = self.lm.max_k;
        for k in (max_k + 1) as usize..NR {
            let r = R0 + k as f32 * RP;
            if r > pan_r {
                break;
            }
            let boost = self.ch == Ch::Vol && k >= R100;
            let hundred = self.ch == Ch::Vol && k == R100;
            let (g, _) = self.pulse_at(r);
            let base = if hundred { 0.17 } else if boost { 0.085 } else { 0.055 };
            let lift = if g > 0.02 && k as i32 <= max_k + 2 { g * 0.25 } else { 0. };
            let a = base * vis + lift;
            let c = if boost && !hundred { RED } else { TEXT };
            for (i, q) in self.rings[k].iter().enumerate() {
                if hundred && i % 2 == 1 {
                    continue;
                }
                pt.dot(CX + r * q.0, CY + r * q.1, 3., c, a, 0.);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(c: &mut Cone, secs: f32) {
        for _ in 0..(secs / STEP) as usize {
            c.step();
            assert!(c.parts.len() < 3000, "{} grains", c.parts.len());
            assert!(c.parts.iter().all(|p| p.slot == NONE || (p.slot as usize) < c.slots.len()));
        }
    }

    #[test]
    fn every_change_settles_then_drifts_off() {
        let r = |ch, pct, muted| Reading { ch, pct, muted };
        let up = Ev { dir: 1, out: true, ..Ev::default() };
        let down = Ev { dir: -1, back: true, ..Ev::default() };
        let flip = Ev { toggled: true, ..Ev::default() };
        let unmute = Ev { toggled: true, unmute: true, ..Ev::default() };
        let mut c = Cone::new();
        for (ev, m) in [
            (up, r(Ch::Vol, 64, false)),
            (up, r(Ch::Vol, 69, false)),
            (down, r(Ch::Vol, 64, false)),
            (flip, r(Ch::Vol, 64, true)),
            (unmute, r(Ch::Vol, 64, false)),
            (up, r(Ch::Vol, 135, false)),
            (up, r(Ch::Bri, 70, false)),
            (down, r(Ch::Bri, 65, false)),
            (flip, r(Ch::Mic, 80, true)),
            (flip, r(Ch::Mic, 80, false)),
            (up, r(Ch::Kbd, 50, false)),
            (up, r(Ch::Kbd, 100, false)),
        ] {
            c.kick(ev, m);
            run(&mut c, 0.3);
        }
        run(&mut c, 3.0);
        assert!(c.settle(), "still moving after 3 s");
        c.release_at = c.t;
        // Gone before the surface closes.
        run(&mut c, super::super::GONE as f32 / 1000.);
        assert!(c.empty(), "{} grains left", c.parts.len());
    }
}
