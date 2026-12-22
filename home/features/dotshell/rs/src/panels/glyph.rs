// The glyph matrix: one round dot screen, 27 dots across and clipped to a
// circle like a Phone (3)'s, that every settings page lights its own way.
// A page is a "toy" that answers one question; every lit dot is a unit of
// it. Toys are pure functions of the data and the time, so the screen can
// breathe while the dropdown is open and stop the moment it closes.
use super::phase::{mix, pt, Dot, DIM, FG, GOLD, LILAC};
use crate::theme::{PEACH, RED};
use crate::ui::draw::{halo, Rgba};
use std::f32::consts::{PI, TAU};
use crate::gfx::Canvas;

pub const N: usize = 27;
const C: f32 = 13.0;
/// Pixels from one dot's centre to the next.
pub const PITCH: f32 = 10.0;
/// The screen's radius in dots.
pub const REACH: f32 = 13.45;
/// The screen's radius in pixels, out to the edge of its outer dots.
pub const RADIUS: f32 = REACH * PITCH + 4.0;
/// A lit dot's radius: about 72% of the pitch across, as Nothing's LEDs.
const LED: f32 = 3.6;
/// An unlit dot: the screen is there, barely.
const GLASS: Rgba = Rgba(52, 48, 74, 1.0);

pub fn inside(i: usize, j: usize) -> bool {
    let (u, v) = (i as f32 - C, j as f32 - C);
    u * u + v * v <= REACH * REACH
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Px {
    pub c: Rgba,
    /// 0 off, 1 fully lit (a little over 1 flashes towards white).
    pub v: f32,
    /// How much it blooms: 0 none, 1 an accent.
    pub g: f32,
}
const OFF: Px = Px { c: Rgba(0, 0, 0, 0.0), v: 0.0, g: 0.0 };

#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub px: Vec<Px>,
}

impl Default for Frame {
    fn default() -> Self {
        Frame { px: vec![OFF; N * N] }
    }
}

/// A stable 0-1 number per cell (or anything), for dissolves and sparkle.
pub fn hash(a: u32, b: u32) -> f32 {
    let mut h = a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    (h & 0xFFFF) as f32 / 65535.0
}

pub fn hash_str(s: &str) -> f32 {
    let mut h: u32 = 2166136261;
    for b in s.bytes() {
        h = (h ^ b as u32).wrapping_mul(16777619);
    }
    hash(h, 7)
}

impl Frame {
    /// Lights cell (i, j), counted from the top left. A brighter ask wins.
    pub fn set(&mut self, i: i32, j: i32, c: Rgba, v: f32, g: f32) {
        if i < 0 || j < 0 || i >= N as i32 || j >= N as i32 || v <= 0.0 {
            return;
        }
        let (i, j) = (i as usize, j as usize);
        if !inside(i, j) {
            return;
        }
        let p = &mut self.px[j * N + i];
        if v >= p.v {
            *p = Px { c, v: v.min(1.6), g: g.max(p.g) };
        } else {
            p.g = p.g.max(g * v / p.v.max(0.01));
        }
    }
    /// Cuts a cell out: not even the glass shows.
    pub fn clear(&mut self, i: i32, j: i32) {
        if i >= 0 && j >= 0 && i < N as i32 && j < N as i32 {
            self.px[j as usize * N + i as usize] = Px { v: -1.0, ..OFF };
        }
    }
    pub fn get(&self, i: i32, j: i32) -> Px {
        if i < 0 || j < 0 || i >= N as i32 || j >= N as i32 {
            return OFF;
        }
        self.px[j as usize * N + i as usize]
    }
    /// At (u, w) in dots from the centre (w down), the nearest cell.
    pub fn dot(&mut self, u: f32, w: f32, c: Rgba, v: f32, g: f32) {
        self.set((C + u).round() as i32, (C + w).round() as i32, c, v, g)
    }
}

// ---- drawing ------------------------------------------------------------------

/// Where cell (i, j) is drawn, around a centre.
pub fn at(ox: f32, oy: f32, i: usize, j: usize) -> (f32, f32) {
    (ox + (i as f32 - C) * PITCH, oy + (j as f32 - C) * PITCH)
}

/// The screen at (ox, oy) (its centre). `show(i, j)` is each cell's 0-1
/// presence (the boot sweep); `bloom` scales every halo (the breath).
pub fn paint(pm: &mut Canvas, ox: f32, oy: f32, f: &Frame, show: &dyn Fn(usize, usize) -> f32, bloom: f32) {
    let mut glass = Vec::with_capacity(N * N);
    let mut lit = Vec::with_capacity(N * N);
    for j in 0..N {
        for i in 0..N {
            if !inside(i, j) {
                continue;
            }
            let s = show(i, j);
            if s <= 0.0 {
                continue;
            }
            let p = f.px[j * N + i];
            let (x, y) = at(ox, oy, i, j);
            if p.v < 0.0 {
                continue;
            }
            if p.v < 0.05 {
                glass.push(pt(x, y, 1.3, GLASS.a(0.9 * s)));
                continue;
            }
            let v = p.v * s;
            let body = if v > 1.0 { mix(p.c, FG, (v - 1.0) * 1.6) } else { mix(GLASS, p.c, v.max(0.18)) };
            lit.push((x, y, body, v, p.g, s));
        }
    }
    super::phase::draw(pm, 0.0, 0.0, &glass);
    // Light first, so the dots sit crisp on their own glow.
    for &(x, y, c, v, g, _) in &lit {
        if g > 0.0 {
            // Quantised sigma, so the falloff tables are few and reused.
            let sigma = ((3.4 + 2.2 * g.min(1.5)) * 2.0).round() / 2.0;
            halo(pm, x, y, c, (0.19 + 0.3 * g) * v.min(1.3) * bloom, sigma);
        }
    }
    // (Hardly there yet it is hardly seen, not a dark dot at once.)
    let disks: Vec<Dot> = lit.iter().map(|&(x, y, c, v, _, s)| pt(x, y, LED * (0.8 + 0.2 * v.min(1.0)), c.a(c.3 * (4.0 * s).min(1.0)))).collect();
    super::phase::draw(pm, 0.0, 0.0, &disks);
}

/// The boot: dots come on from the centre outward with a little scatter,
/// each flashing a touch bright as it lands. `p` is 0-1 through it.
pub fn boot(p: f32, i: usize, j: usize) -> f32 {
    if p >= 1.0 {
        return 1.0;
    }
    let d = ((i as f32 - C).hypot(j as f32 - C) / REACH).min(1.0);
    let at = d * 0.62 + hash(i as u32, j as u32 + 101) * 0.22;
    let k = ((p - at) / 0.16).clamp(0.0, 1.0);
    // A brief overshoot: lands at 1.25, settles to 1.
    k + 0.25 * (k * PI).sin() * (1.0 - k)
}

/// A page turn: each cell crosses from the old toy to the new at its own
/// moment, through dark, like pixels dissolving. `p` is 0-1.
pub fn dissolve(old: &Frame, new: &Frame, p: f32) -> Frame {
    let mut out = new.clone();
    for j in 0..N {
        for i in 0..N {
            let k = j * N + i;
            let at = hash(i as u32 + 7, j as u32) * 0.65;
            let s = ((p - at) / 0.35).clamp(0.0, 1.0);
            let (a, b) = (old.px[k], new.px[k]);
            out.px[k] = if s < 0.5 {
                Px { v: a.v * (1.0 - 2.0 * s), ..a }
            } else {
                Px { v: b.v * (2.0 * s - 1.0), ..b }
            };
        }
    }
    out
}

// ---- type: the 5x7 face on the matrix itself ------------------------------------

/// The cells of `s` in the 5x7 face, centred on column `cu` (dots from the
/// centre), top row `top`.
pub fn numeral_cells(s: &str, cu: f32, top: i32) -> Vec<(i32, i32)> {
    let glyphs: Vec<_> = s.chars().map(crate::art::small_glyph).collect();
    let w: usize = glyphs.iter().map(|g| g[0].len()).sum::<usize>() + glyphs.len().saturating_sub(1);
    let mut x = (C + cu - (w as f32 - 1.0) / 2.0).round() as i32;
    let mut out = vec![];
    for g in glyphs {
        for (r, row) in g.iter().enumerate() {
            for (c, k) in row.chars().enumerate() {
                if k == '#' {
                    out.push((x + c as i32, top + r as i32));
                }
            }
        }
        x += g[0].len() as i32 + 1;
    }
    out
}

fn ring_angle(u: f32, w: f32) -> f32 {
    // Clockwise from the top, 0..TAU.
    (u.atan2(-w) + TAU) % TAU
}

// ---- the toys -----------------------------------------------------------------------

/// Brightness: "how bright is the screen?" A sun whose disc and rays grow
/// with the level; the rays shimmer.
pub fn sun(level: f32, t: f32) -> Frame {
    let mut f = Frame::default();
    let level = level.clamp(0.0, 1.0);
    let core = 2.2 + 3.2 * level;
    for j in 0..N as i32 {
        for i in 0..N as i32 {
            let (u, w) = (i as f32 - C, j as f32 - C);
            let d = u.hypot(w);
            if d <= core {
                // Brighter at the heart; a slow boil across the face.
                let boil = 0.06 * (t * 1.3 + u * 0.9 + w * 0.7).sin();
                f.set(i, j, mix(GOLD, Rgba::hex(0xfff3d6), 1.0 - d / core), 0.88 + 0.12 * (1.0 - d / core) + boil, 0.9);
            } else if d <= core + 0.75 {
                f.set(i, j, GOLD, 0.42, 0.4);
            }
        }
    }
    // Twelve rays of spaced single dots, long and short in turn, reaching
    // further the brighter it is.
    let room = REACH - core - 2.0;
    for k in 0..12 {
        let a = k as f32 / 12.0 * TAU;
        let long = k % 2 == 0;
        let reach = room * level * if long { 1.0 } else { 0.62 };
        let mut r = core + 2.0;
        let mut s = 0;
        while r <= core + 2.0 + reach + 0.01 {
            let shimmer = 0.62 + 0.38 * (t * 3.4 + k as f32 * 2.3 + s as f32 * 1.1).sin().powi(2);
            let c = mix(GOLD, PEACH, (s as f32 / 4.0).min(1.0) * 0.55);
            f.dot(a.sin() * r, -a.cos() * r, c, shimmer, 0.55 + 0.5 * shimmer);
            r += 2.0;
            s += 1;
        }
    }
    f
}

/// Volume: "how loud?" Five rings out from the speaker at the centre,
/// a fifth each, lit up to the level (the last by arc, clockwise from the
/// top, its leading dot gold); muted, they go dark and a red slash crosses
/// the middle. While something plays, a pulse rides outward.
///
/// `hush` is how far into the mute it is (0 sounding, 1 muted), eased by
/// the caller like the level: muting, the caller's level winds back in (the
/// unmute's fan-out, reversed) while the lit dots dim and the speaker
/// reddens; then the slash draws in, top left to bottom right. Unmuting
/// plays it backwards: the slash withdraws as the rings fan out.
pub fn rings(level: f32, hush: f32, pulse: Option<f32>, t: f32) -> Frame {
    let mut f = Frame::default();
    let level = level.clamp(0.0, 1.0);
    let hush = hush.clamp(0.0, 1.0);
    const RINGS: usize = 5;
    let radius = |k: usize| 3.0 + 2.45 * k as f32;
    let lv = level * RINGS as f32;
    let full = lv.floor() as usize;
    let part = lv - full as f32;
    let reach = radius(full.min(RINGS - 1)) + 0.6;
    // The leading dot: the lit cell furthest round the partial ring (or the
    // last full one).
    let (lead_k, lead_a) = if part > 0.02 || full == 0 { (full, part * TAU) } else { (full - 1, TAU) };
    let mut lead: Option<(i32, i32, f32)> = None;
    for j in 0..N as i32 {
        for i in 0..N as i32 {
            let (u, w) = (i as f32 - C, j as f32 - C);
            let d = u.hypot(w);
            let Some(k) = (0..RINGS).find(|&k| (d - radius(k)).abs() < 0.5) else { continue };
            let a = ring_angle(u, w);
            let lit = hush < 1.0 && (k < full || (k == full && a < part * TAU));
            if !lit {
                f.set(i, j, LILAC, 0.2, 0.0);
                continue;
            }
            if k == lead_k && a <= lead_a && lead.map_or(true, |l| a > l.2) {
                lead = Some((i, j, a));
            }
            let mut v = 0.74 + 0.05 * k as f32;
            let mut g = 0.3;
            if let Some(p) = pulse {
                // One soft band moving out from the centre to the level.
                let at = p * (reach + 2.5);
                let b = (-((d - at) * (d - at)) / 1.4).exp();
                v += 0.4 * b;
                g += 0.8 * b;
            }
            // Going quiet, what is still lit dims towards the unlit glass.
            f.set(i, j, LILAC, v + (0.2 - v) * hush, g * (1.0 - hush));
        }
    }
    if let Some((i, j, _)) = lead {
        f.set(i, j, GOLD, 1.25 - 0.9 * hush, 1.5 * (1.0 - hush));
    }
    // The speaker.
    let c = mix(FG, RED, hush);
    for (u, w) in [(0, 0), (-1, 0), (1, 0), (0, -1), (0, 1)] {
        f.dot(u as f32, w as f32, c, if (u, w) == (0, 0) { 1.0 } else { 0.7 }, 0.6);
    }
    // The slash: from a third of the way in, its dots land one after
    // another, each with a little flash.
    let draw = ((hush - 0.3) / 0.7).clamp(0.0, 1.0);
    let slash: Vec<i32> = (-6i32..=6).filter(|s| s.abs() > 1).collect();
    for (n, &s) in slash.iter().enumerate() {
        let at = n as f32 / slash.len() as f32;
        let k = ((draw * 1.25 - at) / 0.25).clamp(0.0, 1.0);
        if k > 0.0 {
            f.dot(s as f32, s as f32, RED, 0.9 * k + 0.3 * (k * PI).sin(), 0.7 * k);
        }
    }
    let _ = t;
    f
}

/// A network on the radar.
pub struct Blip {
    /// Where it sits (stable per name), radians clockwise from the top.
    pub angle: f32,
    /// 0-1 signal.
    pub signal: f32,
    pub known: bool,
    pub active: bool,
    pub hot: bool,
}

/// Where a blip sits in dots from the centre: the weaker, the further out.
pub fn blip_at(b: &Blip) -> (f32, f32) {
    let r = 2.6 + (1.0 - b.signal.clamp(0.0, 1.0)) * 10.0;
    (b.angle.sin() * r, -b.angle.cos() * r)
}

/// Wi-Fi: "what can I reach, and how well?" You at the centre, range rings
/// at thirds; each network a blip, nearer the stronger. Known ones are
/// bigger, the connected one gold and glowing. A sweep turns and lights
/// each blip as it passes.
pub fn radar(blips: &[Blip], on: bool, t: f32) -> Frame {
    let mut f = Frame::default();
    let sweep = (t * TAU / 4.8) % TAU;
    for j in 0..N as i32 {
        for i in 0..N as i32 {
            let (u, w) = (i as f32 - C, j as f32 - C);
            let d = u.hypot(w);
            if !on {
                continue;
            }
            // The range rings, dotted.
            if [4.4, 8.8, 13.1].iter().any(|r| (d - r).abs() < 0.5) && (i + j) % 2 == 0 {
                f.set(i, j, LILAC, 0.22, 0.0);
            }
            // The sweep: a line of dots, and a thin fading wake.
            if d > 1.2 {
                let behind = (sweep - ring_angle(u, w) + TAU) % TAU;
                let across = behind * d;
                if across < 0.55 {
                    f.set(i, j, LILAC, 0.62, 0.5);
                } else if behind < 0.75 && (i + j) % 2 == 0 {
                    let k = (1.0 - behind / 0.75).powi(2);
                    f.set(i, j, LILAC, 0.1 + 0.3 * k, 0.1 * k);
                }
            }
        }
    }
    f.dot(0.0, 0.0, FG, 0.95, 0.5);
    if !on {
        return f;
    }
    for b in blips {
        let (u, w) = blip_at(b);
        let since = (sweep - b.angle + TAU) % TAU;
        let ping = (-since * 2.4).exp();
        if b.active {
            f.dot(u, w, GOLD, 1.0 + 0.25 * ping, 1.3 + ping);
            for (du, dw) in [(1., 0.), (-1., 0.), (0., 1.), (0., -1.)] {
                f.dot(u + du, w + dw, GOLD, 0.7 + 0.3 * ping, 0.8);
            }
        } else if b.known {
            let c = if b.hot { GOLD } else { FG };
            f.dot(u, w, c, 0.85 + 0.3 * ping, 0.5 + ping);
            for (du, dw) in [(1., 0.), (-1., 0.), (0., 1.), (0., -1.)] {
                f.dot(u + du, w + dw, c, 0.3 + 0.35 * ping, 0.0);
            }
        } else {
            f.dot(u, w, if b.hot { GOLD } else { LILAC }, 0.6 + 0.4 * ping, 0.3 + ping);
        }
    }
    f
}

/// A Bluetooth device in orbit.
pub struct Moon {
    pub connected: bool,
    /// 0-1, or below 0 when it does not say.
    pub battery: f32,
    pub hot: bool,
}

/// Bluetooth: "what's connected, and how charged?" This machine at the
/// centre, each device on its own orbit, drifting; trailing it, a short arc
/// of five dots, its battery in fifths.
pub fn orbit(moons: &[Moon], on: bool, t: f32) -> Frame {
    let mut f = Frame::default();
    // The host: a small plus.
    let host = if on { LILAC } else { DIM };
    for (u, w) in [(0, 0), (-1, 0), (1, 0), (0, -1), (0, 1)] {
        f.dot(u as f32, w as f32, host, if (u, w) == (0, 0) { 1.0 } else { 0.65 }, 0.5);
    }
    if !on {
        return f;
    }
    for (i, m) in moons.iter().enumerate().take(4) {
        let r = [4.6, 7.4, 10.1, 12.6][i];
        // The orbit, faint and dotted.
        for s in 0..((TAU * r / 2.0) as i32) {
            let a = s as f32 * 2.0 / r;
            f.dot(a.sin() * r, -a.cos() * r, LILAC, if m.connected { 0.2 } else { 0.13 }, 0.0);
        }
        // Inner orbits go round faster; a dot steps on about once a second.
        let a = i as f32 * 2.1 + 0.6 + t * 0.9 / r;
        let c = if m.hot { GOLD } else if m.connected { FG } else { LILAC };
        let (u, w) = (a.sin() * r, -a.cos() * r);
        if m.connected {
            f.dot(u, w, c, 1.0, 1.2);
            for (du, dw) in [(1., 0.), (-1., 0.), (0., 1.), (0., -1.)] {
                f.dot(u + du, w + dw, c, 0.72, 0.5);
            }
        } else {
            f.dot(u, w, c, 0.6, 0.2);
        }
        if m.battery >= 0.0 {
            let n = (m.battery * 5.0).round() as i32;
            let low = m.battery < 0.2;
            for k in 0..5 {
                let b = a - (k as f32 * 1.7 + 2.6) / r;
                let lit = k < n;
                let col = if low { RED } else if lit { GOLD } else { LILAC };
                f.dot(b.sin() * r, -b.cos() * r, col, if lit { 0.85 } else { 0.25 }, if lit { 0.5 } else { 0.0 });
            }
        }
    }
    f
}

/// The fill line for `level` of the screen's dots: the row (fractional,
/// from the top) above which `1 - level` of them lie.
fn surface(level: f32) -> f32 {
    let mut rows = [0usize; N];
    let mut total = 0;
    for (j, row) in rows.iter_mut().enumerate() {
        *row = (0..N).filter(|&i| inside(i, j)).count();
        total += *row;
    }
    let want = level.clamp(0.0, 1.0) * total as f32;
    let mut acc = 0.0;
    for j in (0..N).rev() {
        let n = rows[j] as f32;
        if acc + n >= want {
            let frac = if n > 0.0 { (want - acc) / n } else { 0.0 };
            return j as f32 + 1.0 - frac;
        }
        acc += n;
    }
    0.0
}

/// Battery: "how full?" The screen fills from the bottom like liquid to the
/// charge, by count of dots; its surface rolls gently and one gold dot
/// marks it. The percentage sits in the middle, lit above the liquid and
/// cut out of it below. Charging, bubbles rise.
pub fn liquid(level: f32, charging: bool, low: bool, number: Option<&str>, t: f32) -> Frame {
    let mut f = Frame::default();
    let s = surface(level);
    let body = if low { RED } else { LILAC };
    let wave = |i: f32| s + 0.55 * (i * 0.47 + t * 1.6).sin() + 0.25 * (i * 0.93 - t * 2.3).sin();
    let mut top = [N as i32; N];
    for i in 0..N as i32 {
        let ys = wave(i as f32);
        for j in 0..N as i32 {
            if j as f32 + 0.5 >= ys {
                top[i as usize] = top[i as usize].min(j);
                let depth = (j as f32 - ys).max(0.0);
                f.set(i, j, body, 0.6 + 0.2 * (-depth * 0.35).exp(), 0.25);
            }
        }
    }
    // The surface, a touch brighter, and "now" at its middle.
    for i in 0..N as i32 {
        let j = top[i as usize];
        if j < N as i32 && f.get(i, j).v > 0.0 {
            f.set(i, j, mix(body, FG, 0.45), 0.95, 0.55);
        }
    }
    let mid = top[C as usize];
    if level > 0.0 {
        f.set(C as i32, mid, if low { RED } else { GOLD }, 1.15, 1.4);
    }
    if charging {
        for k in 0..7 {
            let col = (hash(k, 3) * 18.0 - 9.0).round();
            let floor = (REACH * REACH - col * col).max(0.0).sqrt() + C;
            let ceil = top[(C + col) as usize] as f32 + 1.0;
            if floor <= ceil {
                continue;
            }
            let p = (t * (0.28 + 0.12 * hash(k, 9)) + hash(k, 5)).fract();
            let j = floor - p * (floor - ceil);
            f.dot(col, j - C, GOLD, 1.2 - p * 0.3, 1.2);
            f.dot(col, j - C + 1.0, GOLD, 0.5 - p * 0.2, 0.3);
        }
    }
    if let Some(n) = number {
        for (i, j) in numeral_cells(n, 0.0, C as i32 - 4) {
            if j >= top[i.clamp(0, N as i32 - 1) as usize] {
                f.clear(i, j);
            } else {
                f.set(i, j, FG, 0.95, 0.45);
            }
        }
    }
    f
}

/// Processor: "is it working hard, and on what?" One spoke per thread out
/// from a core whose brightness is the total; a spoke's length is that
/// thread's load in elevenths. The busiest one's tip is gold.
pub fn spokes(loads: &[f32], total: f32, pick: Option<usize>, t: f32) -> Frame {
    let mut f = Frame::default();
    let n = loads.len().clamp(1, 32);
    let r0 = (n as f32 * 1.15 / TAU).max(2.4);
    let steps = ((REACH - 0.6 - r0).floor() as usize).max(4);
    let busiest = loads.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map(|b| b.0);
    for (i, &load) in loads.iter().enumerate().take(n) {
        let a = i as f32 / n as f32 * TAU;
        let lit = load.clamp(0.0, 1.0) * steps as f32;
        for s in 0..steps {
            let r = r0 + s as f32 + 0.6;
            let (u, w) = (a.sin() * r, -a.cos() * r);
            let on = (s as f32) < lit;
            if !on {
                f.dot(u, w, LILAC, 0.22, 0.0);
                continue;
            }
            let tip = s + 1 >= lit.ceil() as usize;
            let hot = Some(i) == busiest && load > 0.04;
            let c = if Some(i) == pick {
                FG
            } else if tip && hot {
                GOLD
            } else {
                mix(Rgba::hex(0x8f78d8), LILAC, s as f32 / steps as f32)
            };
            let flick = if tip { 0.08 * (t * 5.0 + i as f32 * 1.7).sin() } else { 0.0 };
            f.dot(u, w, c, 0.8 + 0.2 * (s as f32 / steps as f32) + flick, if tip && hot { 1.3 } else { 0.3 });
        }
    }
    let core = 0.35 + 0.65 * total.clamp(0.0, 1.0);
    for (u, w) in [(0, 0), (-1, 0), (1, 0), (0, -1), (0, 1)] {
        f.dot(u as f32, w as f32, GOLD, core * if (u, w) == (0, 0) { 1.0 } else { 0.75 }, 0.4 + core);
    }
    f
}

/// The lub-dub of a resting heart, 0-1, about 66 beats a minute.
pub fn beat(t: f32) -> f32 {
    let p = (t / 0.9).fract();
    (-((p - 0.06) / 0.045).powi(2)).exp() + 0.55 * (-((p - 0.24) / 0.055).powi(2)).exp()
}

/// Activity: "have I moved enough today?" A heart filled from the bottom to
/// the share of the step goal, one dot per part; the fill's top row is
/// gold. It beats.
pub fn heart(progress: f32, t: f32) -> Frame {
    let mut f = Frame::default();
    let b = beat(t);
    let scale = 10.6 * (1.0 + 0.075 * b);
    let mut cells = vec![];
    for j in 0..N as i32 {
        for i in 0..N as i32 {
            let x = (i as f32 - C) / scale;
            // x² + (1.2y - √|x|)² ≤ 1: lobes to 1.31, tip at -0.83; centred.
            let y = -(j as f32 - C) / scale + 0.24;
            if x * x + (1.2 * y - x.abs().sqrt()).powi(2) <= 1.0 {
                cells.push((i, j));
            }
        }
    }
    // Bottom first.
    cells.sort_by_key(|&(i, j)| (-j, (i - C as i32).abs()));
    let lit = (progress.clamp(0.0, 1.0) * cells.len() as f32).round() as usize;
    let top = cells.get(lit.saturating_sub(1)).map_or(N as i32, |c| c.1);
    for (k, &(i, j)) in cells.iter().enumerate() {
        if k < lit {
            let edge = j == top;
            let warm = ((j - top) as f32 / 14.0).clamp(0.0, 1.0);
            f.set(i, j, if edge { GOLD } else { mix(Rgba::hex(0xe7b6f0), LILAC, warm) }, 0.78 + 0.3 * b, if edge { 0.8 + b } else { 0.2 + 0.7 * b });
        } else {
            f.set(i, j, LILAC, 0.2 + 0.1 * b, 0.0);
        }
    }
    f
}

/// Phone: "is my phone OK, and is anyone waiting?" Its outline, filled from
/// the bottom to its charge; unread messages as a gold count on its screen.
/// Ringing, waves leave its sides.
pub fn phone(battery: f32, unread: usize, ringing: bool, linked: bool, t: f32) -> Frame {
    let mut f = Frame::default();
    let (hw, top, bot) = (5i32, -10i32, 10i32);
    let ink = if linked { FG } else { LILAC };
    for j in top..=bot {
        for i in -hw..=hw {
            let edge = i.abs() == hw || j == top || j == bot;
            let corner = i.abs() == hw && (j == top || j == bot);
            if edge && !corner {
                f.dot(i as f32, j as f32, ink, if linked { 0.75 } else { 0.4 }, 0.2);
            }
        }
    }
    // The earpiece.
    for i in -1..=1 {
        f.dot(i as f32, (top + 2) as f32, ink, 0.5, 0.0);
    }
    if battery >= 0.0 {
        let inner = (bot - 1 - (top + 4) + 1) as f32;
        let lvl = battery.clamp(0.0, 1.0) * inner;
        let low = battery < 0.2;
        for i in -hw + 1..hw {
            let ys = (bot - 1) as f32 + 1.0 - lvl + 0.3 * (i as f32 * 0.8 + t * 1.8).sin();
            for j in top + 4..bot {
                if j as f32 + 0.5 >= ys {
                    f.dot(i as f32, j as f32, if low { RED } else { LILAC }, 0.62, 0.2);
                }
            }
        }
        let sy = ((bot - 1) as f32 + 1.0 - lvl).round().clamp((top + 4) as f32, (bot - 1) as f32);
        if lvl > 0.0 {
            f.dot(0.0, sy, if low { RED } else { GOLD }, 1.1, 1.2);
        }
    }
    if unread > 0 {
        let s = if unread > 9 { "9+".to_string() } else { unread.to_string() };
        for (i, j) in numeral_cells(&s, 0.0, C as i32 + top + 4) {
            f.set(i, j, GOLD, 1.0, 0.9);
        }
    }
    if ringing {
        let p = (t / 1.1).fract();
        for j in 0..N as i32 {
            for i in 0..N as i32 {
                let (u, w) = (i as f32 - C, j as f32 - C);
                if u.abs() <= hw as f32 + 1.0 {
                    continue;
                }
                let d = u.hypot(w * 0.8);
                let at = 6.5 + p * 7.0;
                let b = (-((d - at) * (d - at)) / 0.5).exp() * (1.0 - p);
                if b > 0.1 {
                    f.set(i, j, GOLD, b, b);
                }
            }
        }
    }
    f
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lit(f: &Frame) -> usize {
        f.px.iter().filter(|p| p.v > 0.3).count()
    }

    #[test]
    fn the_screen_is_round() {
        let n = (0..N * N).filter(|k| inside(k % N, k / N)).count();
        assert!((540..600).contains(&n), "{n}");
        assert!(!inside(0, 0) && inside(13, 0) && inside(13, 13));
    }

    #[test]
    fn liquid_fills_by_count() {
        let total = (0..N * N).filter(|k| inside(k % N, k / N)).count() as f32;
        for level in [0.2f32, 0.5, 0.81] {
            let f = liquid(level, false, false, None, 0.0);
            let share = f.px.iter().filter(|p| p.v > 0.0).count() as f32 / total;
            assert!((share - level).abs() < 0.06, "{level}: {share}");
        }
    }

    #[test]
    fn louder_lights_more_and_mute_lights_little() {
        assert!(lit(&rings(0.8, 0.0, None, 0.0)) > lit(&rings(0.3, 0.0, None, 0.0)));
        assert!(lit(&rings(0.8, 1.0, None, 0.0)) < 20);
        assert!(lit(&rings(0.0, 1.0, None, 0.0)) < 20);
    }

    /// Muting dims, then slashes; halfway, the slash is part drawn.
    #[test]
    fn mute_slash_draws_in() {
        let red = |f: &Frame| f.px.iter().filter(|p| p.v > 0.3 && p.c == RED).count();
        assert_eq!(red(&rings(0.6, 0.0, None, 0.0)), 0);
        let half = red(&rings(0.3, 0.6, None, 0.0));
        let done = red(&rings(0.0, 1.0, None, 0.0));
        assert!(half > 0 && half < done, "{half} {done}");
        assert_eq!(done, 10 + 5);
    }

    #[test]
    fn brighter_sun_is_bigger() {
        assert!(lit(&sun(0.9, 0.0)) > lit(&sun(0.2, 0.0)) + 40);
    }

    #[test]
    fn busier_spokes_are_longer() {
        let a = lit(&spokes(&[0.1; 8], 0.1, None, 0.0));
        let b = lit(&spokes(&[0.9; 8], 0.9, None, 0.0));
        assert!(b > a + 40, "{a} {b}");
    }

    #[test]
    fn dissolve_ends_where_it_goes() {
        let (a, b) = (sun(0.5, 0.0), heart(0.5, 0.0));
        assert_eq!(dissolve(&a, &b, 1.0), b);
        let mid = dissolve(&a, &b, 0.5);
        assert!(mid != a && mid != b);
    }

    #[test]
    fn boot_reaches_everything() {
        for j in 0..N {
            for i in 0..N {
                assert!(boot(1.0, i, j) >= 1.0);
                assert!(boot(0.999, i, j) > 0.99 || !inside(i, j) || boot(0.999, i, j) > 0.9);
            }
        }
        assert_eq!(boot(0.0, 0, 13), 0.0);
    }
}
