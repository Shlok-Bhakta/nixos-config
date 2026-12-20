// The cone and its dust: a speaker cone on the dropdowns' own dot screen
// (panels/glyph.rs: a 10 px lattice of round LEDs, unlit ones a faint
// speck of glass), as a half disc in the bottom edge. Its heart holds the
// icon, a rim of LEDs round it is the cone, and bands of LEDs out from the
// rim are the level; the value sits above in the bar's 5x7 face. The
// surface's bottom edge is the screen's.
//
// Every change is a short accent of dust, not an assembly to wait for: a
// fresh cone's LEDs land as grains flying in from just outside them (all
// down within 120 ms), a step up throws grains out of the mouth to the new
// LEDs, a step down sucks them back, a mute drops the cone into a pile of
// red sand, and the let-go crumbles every LED into grains that drift off
// (gone within 300 ms). The words show at once.
//
// All motion is scheduled, not simulated: each LED keeps when it lands and
// when it leaves, each grain its path and its clock, so a step is only
// the clock moving and a frame is a pure function of the time. Everything
// ends at a known time (`busy_until`), after which nothing moves and no
// frames are needed. Nothing allocates after the first change.
use super::paint::Painter;
use crate::theme::*;
use crate::ui::draw::Rgba;
use std::f32::consts::PI;

/// The dot screen's pitch and lit LED radius, as the dropdowns' glyph
/// matrix (glyph::PITCH, glyph's LED); an unlit LED is a speck of glass.
pub const P: f32 = 10.0;
const LED: f32 = 3.6;
const GLASS_R: f32 = 1.3;
const GLASS: Rgba = Rgba(52, 48, 74, 1.0);
const FG: Rgba = Rgba(237, 234, 246, 1.0);
/// In LEDs from the centre: the heart (the icon, on the screen's own LEDs)
/// out to HEART, the rim (the cone) to RIM, then NB bands out to REACH: a
/// ring of the level on every other band, glass between, NR rings. 100% is
/// every ring.
const HEART: f32 = 5.0;
const RIM: f32 = 6.0;
const NB: usize = 15;
const NR: usize = (NB + 1) / 2;
const REACH: i32 = RIM as i32 + NB as i32;
/// The surface: the field (REACH LEDs, 210 px, each way), the number above
/// it, and room for the dust round it.
pub const W: f32 = 540.0;
pub const H: f32 = 290.0;
/// The cone's centre, on a pixel centre, its bottom row of LEDs whole.
const CX: f32 = W / 2.0 + 0.5;
const BY: f32 = H - 5.5;
/// The words: the bar's 5x7 face in 4 px dots on half the screen's pitch,
/// so every other column sits on the screen's.
const TP: f32 = P / 2.0;
const TR: f32 = 2.0;
/// The number's bottom row: clear of the field's top LEDs.
const NUM_Y: f32 = BY - (REACH as f32 + 1.) * P;
const NRAY: usize = 9;
/// The mute's pile of sand: half-widths of its rows, bottom up.
const PILE: [i32; 5] = [9, 7, 5, 3, 1];
pub const STEP: f32 = 1.0 / 120.0;
/// Grains alive at once: every LED twice over and the words.
const MAX_GRAINS: usize = 2048;
const NONE: u8 = u8::MAX;

/// The timings, in seconds. A fresh cone: grains wait up to IN_WAIT and fly
/// up to IN_FLY. The let-go: up to OUT_WAIT, then OUT_LIFE.
const IN_WAIT: f32 = 0.045;
const IN_FLY: f32 = 0.075;
const FLASH: f32 = 0.08;
const OUT_WAIT: f32 = 0.08;
const OUT_LIFE: f32 = 0.2;
const PULSE: f32 = 0.18;
const PUMP: f32 = 0.2;
const SEAL: f32 = 0.25;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ch {
    Vol,
    Bri,
    Mic,
    Kbd,
}

/// What the cone shows: the channel, its level in percent (0-100) and
/// whether it is muted (the volume) or closed (the microphone).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Reading {
    pub ch: Ch,
    pub pct: i32,
    pub muted: bool,
}

impl Reading {
    fn slumped(&self) -> bool {
        self.ch == Ch::Vol && self.muted
    }
    fn level(&self) -> f32 {
        clamp(self.pct as f32 / 100., 0., 1.)
    }
}

/// One LED of the screen.
#[derive(Clone, Copy)]
struct Cell {
    x: f32,
    y: f32,
    /// From the centre, in LEDs, and the way out (straight up in the heart).
    d: f32,
    ux: f32,
    uy: f32,
    /// 0 at the left end of the half disc, 1 at the right.
    sweep: f32,
    /// -1 the heart, 0 the rim, 1..=NB the bands (the odd ones rings).
    band: i8,
    /// Its place on the screen: columns from the middle, rows up.
    gi: i8,
    gj: i8,
    /// The brightness ray it is on, and how far along.
    ray: u8,
    rs: u8,
    /// In the mute's pile, on its crest, and its shade.
    pile: bool,
    top: bool,
    tone: f32,
}

/// An LED's look: colour, how lit (over 1 flashes white) and its glow.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Lit {
    c: Rgba,
    v: f32,
    g: f32,
}

/// An LED's state: its look, whether the picture wants it lit, when it
/// lands (lit from then) and when it leaves (lit until then).
#[derive(Clone, Copy)]
struct Rt {
    look: Lit,
    on: bool,
    appear: f32,
    vanish: f32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Path {
    /// In to an LED, easing out; it lights as the grain lands.
    Fly,
    /// Back into the mouth, fading.
    Suck,
    /// Loose, drifting off and fading.
    Drift,
    /// Dropping under gravity, onto the pile or off the bottom.
    Fall,
}

#[derive(Clone, Copy)]
struct Grain {
    path: Path,
    t0: f32,
    dur: f32,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    vx: f32,
    vy: f32,
    look: Lit,
}

/// A dot of the words.
#[derive(Clone, Copy)]
struct TDot {
    x: f32,
    y: f32,
    c: Rgba,
    appear: f32,
    vanish: f32,
}

#[derive(Clone, Copy)]
struct Pulse {
    t0: f32,
    /// Where the wave starts (in LEDs) and which way it runs.
    w0: f32,
    dir: f32,
}

pub struct Cone {
    /// Seconds since the first change.
    pub t: f32,
    /// When the cone lets go (the hold after the last change runs out).
    pub release_at: f32,
    m: Reading,
    released: bool,
    cells: Vec<Cell>,
    rt: Vec<Rt>,
    ray_len: [u8; NRAY],
    grains: Vec<Grain>,
    text: Vec<TDot>,
    text_key: u32,
    label: String,
    pulses: [Option<Pulse>; 4],
    /// The rim's last pump, the microphone's seal closing.
    pump: f32,
    seal_t: f32,
    /// The glass: from vis0 to vis1 over vis_dur from vis_t.
    vis0: f32,
    vis1: f32,
    vis_t: f32,
    vis_dur: f32,
    /// Nothing moves from here on.
    busy_until: f32,
    seed: u32,
    // Scratch, kept between changes.
    born: Vec<u16>,
    gone: Vec<u16>,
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
/// A steady pseudo-random 0-1 from two numbers (the pile's shades).
fn hash(i: f32, j: f32) -> f32 {
    let s = ((i as f64 * 127.1 + j as f64 * 311.7).sin() * 43758.5453) as f32;
    s - s.floor()
}
fn mix(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let t = clamp(t, 0., 1.);
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Rgba(l(a.0, b.0), l(a.1, b.1), l(a.2, b.2), 1.0)
}

/// The mute's icon, in the words on the pile.
const MUTE_ICON: &[&str] = &["..#....", ".##.#.#", "###..#.", ".##.#.#", "..#...."];
/// The heart's icons, on the screen's own LEDs: at most five wide at the
/// top row, seven below it, sitting on the bottom edge.
/// (Muted, the microphone is the same, in red: the seal and OFF say it.)
const KBD_ICON: &[&str] = &["#.#.#.#", "#.#.#.#", ".#####."];
const MIC: &[&str] = &[".###.", ".###.", "#.#.#", ".###.", "..#.."];

/// The heart's icon for a reading.
fn icon_of(m: &Reading) -> &'static [&'static str] {
    match m.ch {
        Ch::Vol => crate::art::bar::SPEAKER,
        Ch::Bri => crate::art::bar::SUN,
        Ch::Mic => MIC,
        Ch::Kbd => KBD_ICON,
    }
}

/// The icon's colour, and the words'.
fn ink_of(m: &Reading) -> Rgba {
    match m.ch {
        _ if m.muted => RED,
        Ch::Vol => TEXT,
        Ch::Bri => YELLOW,
        Ch::Mic => GREEN,
        Ch::Kbd => SKY,
    }
}

/// The words: the level, or what a switch is at.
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
            let _ = write!(buf, "{}", m.pct.clamp(0, 100));
            return;
        }
    };
    buf.push_str(s);
}

/// The 5x7 face's columns for `s`, calling `f(col, row)` for each dot.
fn text_cols(s: &str, mut f: impl FnMut(usize, usize)) -> usize {
    let mut col = 0;
    for (i, ch) in s.chars().enumerate() {
        if i > 0 {
            col += 1;
        }
        let g = crate::art::small_glyph(ch);
        for (y, row) in g.iter().enumerate() {
            for (x, k) in row.bytes().enumerate() {
                if k == b'#' {
                    f(col + x, y);
                }
            }
        }
        col += g[0].len();
    }
    col
}

/// The x of the first of `cols` columns centred on the cone, on the half lattice.
fn left_of(cols: usize) -> f32 {
    CX + ((-(cols as f32 - 1.) * TP / 2.) / TP).round() * TP
}

impl Cone {
    pub fn new() -> Cone {
        let side = (2 * REACH + 1) as usize;
        let mut cells = Vec::with_capacity(side * REACH as usize);
        let mut at = vec![u16::MAX; side * REACH as usize];
        for j in 0..REACH {
            for i in -REACH..=REACH {
                let d = (i as f32).hypot(j as f32);
                if d >= REACH as f32 {
                    continue;
                }
                let band = if d < HEART {
                    -1
                } else if d < RIM {
                    0
                } else {
                    1 + (d - RIM) as i8
                };
                let (gi, gj) = (i as i8, j as i8);
                let (ux, uy) = if d < HEART { (0., -1.) } else { (i as f32 / d, -j as f32 / d) };
                let pile = j < PILE.len() as i32 && i.abs() <= PILE[j as usize];
                let top = pile && (j == PILE.len() as i32 - 1 || i.abs() == PILE[j as usize]);
                at[j as usize * side + (i + REACH) as usize] = cells.len() as u16;
                cells.push(Cell {
                    x: CX + i as f32 * P,
                    y: BY - j as f32 * P,
                    d,
                    ux,
                    uy,
                    sweep: 1. - (j as f32).atan2(i as f32) / PI,
                    band,
                    gi,
                    gj,
                    ray: NONE,
                    rs: 0,
                    pile,
                    top,
                    tone: hash(i as f32, j as f32),
                });
            }
        }
        // The brightness rays: lines out from the rim, snapped to the screen.
        let mut ray_len = [0u8; NRAY];
        for (r, len) in ray_len.iter_mut().enumerate() {
            let a = (r as f32 + 0.5) / NRAY as f32 * PI;
            let n = if r % 2 == 0 { NB } else { (NB as f32 * 0.62).round() as usize };
            let mut s = 0u8;
            for k in 0..n {
                let dist = RIM + k as f32 + 0.5;
                let (i, j) = ((-a.cos() * dist).round() as i32, (a.sin() * dist).round() as i32);
                if j < 0 || j >= REACH || i.abs() > REACH {
                    continue;
                }
                let ci = at[j as usize * side + (i + REACH) as usize];
                if ci == u16::MAX || cells[ci as usize].ray != NONE || cells[ci as usize].band < 1 {
                    continue;
                }
                (cells[ci as usize].ray, cells[ci as usize].rs) = (r as u8, s);
                s += 1;
            }
            *len = s;
        }
        let off = Rt { look: Lit { c: GLASS, v: 0., g: 0. }, on: false, appear: 0., vanish: f32::MIN };
        Cone {
            t: 0.,
            release_at: f32::MAX,
            m: Reading { ch: Ch::Vol, pct: 0, muted: false },
            released: true,
            rt: vec![off; cells.len()],
            born: Vec::with_capacity(cells.len()),
            gone: Vec::with_capacity(cells.len()),
            cells,
            ray_len,
            grains: Vec::with_capacity(MAX_GRAINS),
            text: Vec::with_capacity(128),
            text_key: 0,
            label: String::with_capacity(8),
            pulses: [None; 4],
            pump: f32::MIN,
            seal_t: f32::MIN,
            vis0: 0.,
            vis1: 0.,
            vis_t: 0.,
            vis_dur: 1.,
            busy_until: 0.,
            seed: 7,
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
    fn busy(&mut self, until: f32) {
        self.busy_until = self.busy_until.max(until);
    }
    fn grain(&mut self, g: Grain) {
        // Full (it never is in use): the LED just goes without its dust.
        if self.grains.len() < MAX_GRAINS {
            self.busy(g.t0 + g.dur);
            self.grains.push(g);
        }
    }

    // ---- the picture --------------------------------------------------------------

    /// What LED `c` shows for `m`, if it is lit.
    fn picture(&self, m: &Reading, c: &Cell) -> Option<Lit> {
        let lv = |c, v, g| Some(Lit { c, v, g });
        if m.slumped() {
            if !c.pile {
                return None;
            }
            let col = if c.tone < 0.18 {
                mix(RED, PEACH, 0.4)
            } else if c.tone > 0.85 {
                mix(RED, MAUVE, 0.3)
            } else {
                RED
            };
            return if c.top { lv(col, 0.95, 0.5) } else { lv(col, 0.4 + 0.4 * c.tone, 0.) };
        }
        if c.band < 0 {
            // The icon, sitting on the bottom edge, centred.
            let rows = icon_of(m);
            let (w, h) = (rows[0].len() as i32, rows.len() as i32);
            let (x, y) = (c.gi as i32 + w / 2, h - 1 - c.gj as i32);
            let on = x >= 0 && x < w && y >= 0 && rows[y as usize].as_bytes()[x as usize] != b'.';
            return on.then(|| Lit { c: ink_of(m), v: 1., g: 0.35 });
        }
        if c.band == 0 {
            return match m.ch {
                Ch::Vol => lv(LAVENDER, 0.42, 0.),
                Ch::Bri => lv(YELLOW, 0.25 + 0.45 * m.level(), 0.),
                Ch::Mic if m.muted => lv(RED, 0.95, 0.6),
                Ch::Mic => lv(GREEN, 0.8, 0.4),
                Ch::Kbd => lv(SKY, 0.42, 0.),
            };
        }
        if m.ch == Ch::Bri {
            if c.ray == NONE {
                return None;
            }
            let lit = (m.level() * self.ray_len[c.ray as usize] as f32).round() as u8;
            if c.rs >= lit {
                return None;
            }
            if c.rs + 1 == lit {
                return lv(YELLOW, 1., 1.);
            }
            let f = (c.rs + 1) as f32 / lit as f32;
            return lv(mix(PEACH, YELLOW, f), 0.3 + 0.5 * f, 0.);
        }
        // The rest are rings, on every other band.
        if c.band % 2 == 0 {
            return None;
        }
        let k = (c.band - 1) as usize / 2;
        match m.ch {
            Ch::Vol => {
                // Whole rings to the level; the next grows up from both
                // ends and closes over the top.
                let reach = m.level() * NR as f32;
                let full = reach.floor() as usize;
                let frac = reach - full as f32;
                if !(k < full || (k == full && (c.sweep - 0.5).abs() >= 0.5 * (1. - frac))) {
                    return None;
                }
                let outer = if frac > 0. { full } else { full.saturating_sub(1) };
                if k == outer || (frac > 0. && k + 1 == outer) {
                    return lv(LAVENDER, 1., 0.9);
                }
                let f = (k + 1) as f32 / (outer + 1) as f32;
                lv(mix(MAUVE, LAVENDER, f), 0.4 + 0.35 * f, 0.)
            }
            // The live microphone: green dust round the cone, thinning out.
            Ch::Mic => (!m.muted && k < 5).then(|| Lit { c: GREEN, v: 0.85 - 0.12 * k as f32, g: if k == 0 { 0.4 } else { 0. } }),
            Ch::Kbd => {
                let lit = (m.level() * NR as f32).round() as usize;
                if k >= lit {
                    return None;
                }
                let edge = k == 3 || k + 1 == lit;
                lv(if k < 4 { SKY } else { BLUE }, if edge { 0.95 } else { 0.5 }, if edge { 0.7 } else { 0. })
            }
            Ch::Bri => None,
        }
    }

    /// Whether an unlit LED shows its glass: the scale the level runs on.
    fn glassy(&self, c: &Cell) -> bool {
        match self.m.ch {
            _ if self.m.slumped() => false,
            Ch::Bri => c.ray != NONE,
            _ => c.band >= 1,
        }
    }

    fn vis(&self, t: f32) -> f32 {
        self.vis0 + (self.vis1 - self.vis0) * smooth((t - self.vis_t) / self.vis_dur)
    }

    fn fade_glass(&mut self, on: bool, dur: f32) {
        let to = if on { 1. } else { 0. };
        if self.vis1 == to {
            return;
        }
        let t = self.t;
        (self.vis0, self.vis1, self.vis_t, self.vis_dur) = (self.vis(t), to, t, dur);
        self.busy(t + dur);
    }

    /// The words for the reading: the number above the field and the icon
    /// in its heart, or the mute's icon and word on its pile.
    fn words(&mut self, fresh: bool) {
        let m = self.m;
        let t = self.t;
        let mut label = std::mem::take(&mut self.label);
        text_of(&m, &mut label);
        let c = ink_of(&m);
        let key = label.bytes().fold(m.slumped() as u32 * 2 + 1, |h, b| h.wrapping_mul(31).wrapping_add(b as u32)).wrapping_mul(31).wrapping_add(c.0 as u32);
        if key != self.text_key || fresh {
            self.text_key = key;
            self.text.clear();
            let tcols = text_cols(&label, |_, _| {});
            // On the pile the mute's icon goes before the word.
            let icols = if m.slumped() { MUTE_ICON[0].len() + 2 } else { 0 };
            // A fresh cone's words come on left to right, within 40 ms;
            // a change shows at once, with a flash.
            let when = |col: usize| if fresh { t + 0.01 + 0.03 * col as f32 / (icols + tcols) as f32 } else { t };
            let text = &mut self.text;
            let x0 = left_of(icols + tcols);
            // Above the pile, or above the field.
            let bottom = if m.slumped() { BY - (PILE.len() as f32 - 1.) * P - 3. * TP } else { NUM_Y };
            let ytop = bottom - 6. * TP;
            if m.slumped() {
                for (y, r) in MUTE_ICON.iter().enumerate() {
                    for (x, k) in r.bytes().enumerate() {
                        if k != b'.' {
                            text.push(TDot { x: x0 + x as f32 * TP, y: ytop + (y + 1) as f32 * TP, c, appear: when(x), vanish: f32::MAX });
                        }
                    }
                }
            }
            let xt = x0 + icols as f32 * TP;
            text_cols(&label, |x, y| text.push(TDot { x: xt + x as f32 * TP, y: ytop + y as f32 * TP, c, appear: when(icols + x), vanish: f32::MAX }));
            self.busy(when(icols + tcols) + FLASH);
        }
        self.label = label;
    }

    // ---- what the keys do -----------------------------------------------------------

    /// A change: a fresh cone lands; a later one throws LEDs out of the
    /// mouth or sucks them back, slumps into the pile or leaps out of it.
    pub fn kick(&mut self, m: Reading) {
        let t = self.t;
        let old = self.m;
        let fresh = self.released;
        self.released = false;
        self.m = m;
        let slump = !fresh && m.slumped() && !old.slumped();
        let rise = !fresh && old.slumped() && !m.slumped();
        // Dust done with makes room (and, for a fresh cone, dust of a
        // let-go not yet begun goes with it).
        self.grains.retain(|g| t < g.t0 + g.dur && (!fresh || g.t0 <= t));
        self.fade_glass(!m.slumped(), if m.slumped() { 0.12 } else { 0.08 });
        self.born.clear();
        self.gone.clear();
        for i in 0..self.cells.len() {
            let new = self.picture(&m, &self.cells[i]);
            let rt = &mut self.rt[i];
            match (rt.on, new) {
                (true, Some(l)) => rt.look = l,
                (false, Some(l)) => {
                    (rt.on, rt.look, rt.vanish) = (true, l, f32::MIN);
                    self.born.push(i as u16);
                }
                (true, None) => {
                    // Not landed yet: it never shows.
                    rt.on = false;
                    rt.vanish = if rt.appear > t { f32::MIN } else { t };
                    if rt.appear <= t {
                        self.gone.push(i as u16);
                    }
                }
                (false, None) => {}
            }
        }
        // Left to right, so the dust's paths don't cross.
        let cells = &self.cells;
        self.born.sort_by(|a, b| cells[*a as usize].x.total_cmp(&cells[*b as usize].x));
        self.gone.sort_by(|a, b| cells[*a as usize].x.total_cmp(&cells[*b as usize].x));
        let (born, mut gone) = (std::mem::take(&mut self.born), std::mem::take(&mut self.gone));
        if fresh {
            self.land(&born);
        } else if slump {
            self.slump(&born, &mut gone);
        } else if rise {
            self.leap(&born, &gone);
        } else {
            self.step_to(&born, &gone, old.ch != m.ch);
        }
        (self.born, self.gone) = (born, gone);
        if !fresh {
            // The cone pumps, and a wave runs out (or in) over the screen.
            self.pump = t;
            self.busy(t + PUMP);
            if old.ch == m.ch && old.pct != m.pct && !m.slumped() {
                let dir = (m.pct - old.pct).signum() as f32;
                let w0 = if dir > 0. { RIM } else { RIM + old.level() * NB as f32 + 1. };
                if let Some(p) = self.pulses.iter_mut().find(|p| p.map_or(true, |p| t - p.t0 > PULSE)) {
                    *p = Some(Pulse { t0: t, w0, dir });
                }
                self.busy(t + PULSE);
            }
        }
        if m.ch == Ch::Mic && m.muted && (fresh || old.ch != Ch::Mic || !old.muted) {
            // The seal closes round the cone, once it has landed.
            self.seal_t = t + if fresh { IN_WAIT } else { 0. };
            self.busy(self.seal_t + SEAL);
        }
        if m.ch == Ch::Mic && !m.muted && (fresh || old.ch != Ch::Mic || old.muted) {
            self.draw_in();
        }
        self.words(fresh);
    }

    /// A fresh cone: every LED lands as a grain from just outside it, the
    /// inside first, all within IN_WAIT + IN_FLY.
    fn land(&mut self, born: &[u16]) {
        let t = self.t;
        for &i in born {
            let c = self.cells[i as usize];
            let wait = clamp((c.d - HEART) / (REACH as f32 - HEART), 0., 1.) * (IN_WAIT - 0.015) + self.rr(0., 0.015);
            let fly = self.rr(IN_FLY - 0.025, IN_FLY);
            let (out, side) = (self.rr(24., 56.), self.rr(-14., 14.));
            let (x0, y0) = (c.x + c.ux * out - c.uy * side, c.y + c.uy * out + c.ux * side);
            self.rt[i as usize].appear = t + wait + fly;
            let look = self.rt[i as usize].look;
            self.grain(Grain { path: Path::Fly, t0: t + wait, dur: fly, x0, y0, x1: c.x, y1: c.y, vx: 0., vy: 0., look });
            self.busy(t + wait + fly + FLASH);
        }
    }

    /// A step: new LEDs are thrown out of the mouth, lost ones sucked back
    /// (or, for another kind, blown off).
    fn step_to(&mut self, born: &[u16], gone: &[u16], other: bool) {
        let t = self.t;
        for &i in born {
            let c = self.cells[i as usize];
            let (x0, y0) = (CX + c.ux * HEART * P, BY + c.uy * HEART * P);
            let fly = 0.03 + (c.d - HEART).max(0.) * P / 2000.;
            self.rt[i as usize].appear = t + fly;
            let look = self.rt[i as usize].look;
            self.grain(Grain { path: Path::Fly, t0: t, dur: fly, x0, y0, x1: c.x, y1: c.y, vx: 0., vy: 0., look });
            self.busy(t + fly + FLASH);
        }
        for &i in gone {
            let c = self.cells[i as usize];
            let look = self.rt[i as usize].look;
            if other {
                self.puff(c.x, c.y, c.ux, c.uy, look, t, 0.15);
            } else {
                let dur = 0.05 + (c.d - HEART).max(0.) * P / 2400.;
                self.grain(Grain { path: Path::Suck, t0: t, dur, x0: c.x, y0: c.y, x1: CX + c.ux * HEART * P, y1: BY + c.uy * HEART * P, vx: 0., vy: 0., look });
            }
        }
    }

    /// The mute: the cone drops into a pile of red sand. Each LED of the
    /// pile is filled by one of the LEDs nearest it falling; the rest of the
    /// cone falls away off the bottom.
    fn slump(&mut self, born: &[u16], gone: &mut [u16]) {
        let t = self.t;
        let cells = &self.cells;
        gone.sort_by(|a, b| cells[*a as usize].d.total_cmp(&cells[*b as usize].d));
        let (nb, k) = (born.len(), born.len().min(gone.len()));
        gone[..k].sort_by(|a, b| cells[*a as usize].x.total_cmp(&cells[*b as usize].x));
        let red = |l: Lit| Lit { c: mix(l.c, RED, 0.6), v: 0.8, g: 0. };
        for (j, &i) in born.iter().enumerate() {
            let c = self.cells[i as usize];
            let look = self.rt[i as usize].look;
            if k == 0 {
                // Nothing to fall: sand from above.
                self.rt[i as usize].appear = t + 0.08;
                self.grain(Grain { path: Path::Fly, t0: t, dur: 0.08, x0: c.x, y0: c.y - 50., x1: c.x, y1: c.y, vx: 0., vy: 0., look });
                self.busy(t + 0.08 + FLASH);
                continue;
            }
            let si = gone[j * k / nb] as usize;
            let s = self.cells[si];
            let (wait, vy) = (self.rr(0., 0.02), -self.rr(0., 60.));
            let dur = fall_time(vy, c.y - s.y);
            self.rt[i as usize].appear = t + wait + dur;
            self.grain(Grain { path: Path::Fall, t0: t + wait, dur, x0: s.x, y0: s.y, x1: c.x, y1: c.y, vx: 0., vy, look: red(self.rt[si].look) });
            self.busy(t + wait + dur + FLASH);
        }
        for &i in &gone[k..] {
            let c = self.cells[i as usize];
            let (wait, vy, x1) = (self.rr(0., 0.02), -self.rr(0., 60.), c.x + self.rr(-6., 6.));
            let dur = fall_time(vy, H + 8. - c.y);
            self.grain(Grain { path: Path::Fall, t0: t + wait, dur, x0: c.x, y0: c.y, x1, y1: H + 8., vx: 0., vy, look: red(self.rt[i as usize].look) });
        }
    }

    /// The unmute: the pile leaps back up into the cone.
    fn leap(&mut self, born: &[u16], gone: &[u16]) {
        let t = self.t;
        let ng = gone.len();
        for (j, &i) in born.iter().enumerate() {
            let c = self.cells[i as usize];
            let (x0, y0) = match ng {
                0 => (CX + c.ux * HEART * P, BY + c.uy * HEART * P),
                _ => {
                    let s = self.cells[gone[j * ng / born.len()] as usize];
                    (s.x, s.y)
                }
            };
            let fly = 0.05 + (c.x - x0).hypot(c.y - y0) / 2600.;
            self.rt[i as usize].appear = t + fly;
            let look = self.rt[i as usize].look;
            self.grain(Grain { path: Path::Fly, t0: t, dur: fly, x0, y0, x1: c.x, y1: c.y, vx: 0., vy: 0., look });
            self.busy(t + fly + FLASH);
        }
        if born.is_empty() {
            for &i in gone {
                let c = self.cells[i as usize];
                let look = self.rt[i as usize].look;
                self.puff(c.x, c.y, c.ux, c.uy, look, t, 0.15);
            }
        }
    }

    /// A grain blown off from (x, y), outwards and up.
    fn puff(&mut self, x: f32, y: f32, ux: f32, uy: f32, look: Lit, t0: f32, life: f32) {
        let (v, side, up) = (self.rr(70., 190.), self.rr(-30., 30.), self.rr(60., 150.));
        let dur = self.rr(life * 0.7, life);
        self.grain(Grain { path: Path::Drift, t0, dur, x0: x, y0: y, x1: 0., y1: 0., vx: ux * v - uy * side, vy: uy * v - up, look });
    }

    /// The live microphone draws a ring of green dust in to the cone.
    fn draw_in(&mut self) {
        let t = self.t + IN_WAIT;
        let look = Lit { c: GREEN, v: 0.9, g: 0. };
        for k in 0..18 {
            let a = (k as f32 + 0.5) / 18. * PI;
            let (ux, uy) = (-a.cos(), -a.sin());
            let r0 = (REACH as f32 - 0.5) * P + self.rr(-4., 4.);
            self.grain(Grain { path: Path::Suck, t0: t, dur: 0.22, x0: CX + ux * r0, y0: BY + uy * r0, x1: CX + ux * (HEART + 0.5) * P, y1: BY + uy * (HEART + 0.5) * P, vx: 0., vy: 0., look });
        }
    }

    /// The let-go: every LED crumbles into a grain that drifts off, the
    /// outside first, and the words with them.
    fn release(&mut self) {
        let t = self.t;
        self.released = true;
        self.grains.retain(|g| t < g.t0 + g.dur);
        self.fade_glass(false, 0.15);
        for i in 0..self.cells.len() {
            let rt = self.rt[i];
            if !rt.on {
                continue;
            }
            self.rt[i].on = false;
            if rt.appear > t {
                self.rt[i].vanish = f32::MIN;
                continue;
            }
            let c = self.cells[i];
            let wait = (1. - c.d / REACH as f32) * (OUT_WAIT - 0.02) + self.rr(0., 0.02);
            self.rt[i].vanish = t + wait;
            self.puff(c.x, c.y, c.ux, c.uy, rt.look, t + wait, OUT_LIFE);
        }
        for k in 0..self.text.len() {
            let d = self.text[k];
            let wait = self.rr(0., 0.03);
            self.text[k].vanish = t + wait;
            let look = Lit { c: d.c, v: 1., g: 0. };
            let (vx, vy) = (self.rr(-40., 40.), -self.rr(50., 120.));
            let dur = self.rr(0.12, 0.17);
            self.grain(Grain { path: Path::Drift, t0: t + wait, dur, x0: d.x, y0: d.y, x1: -1., y1: 0., vx, vy, look });
        }
        self.pulses = [None; 4];
    }

    pub fn step(&mut self) {
        self.t += STEP;
        self.check_release();
    }

    /// Lets go once the hold is out, to within a step: the clock stops up
    /// to a step short of the frame's time (and the timer's wake can land a
    /// rounding short of the hold), and no frame would follow.
    fn check_release(&mut self) {
        if !self.released && self.t + STEP >= self.release_at {
            self.release();
        }
    }

    /// Nothing moves and nothing will until the next change (or the
    /// let-go): no frames are needed.
    pub fn settle(&mut self) -> bool {
        self.check_release();
        self.t >= self.busy_until
    }

    /// Gone: let go and every grain faded.
    pub fn empty(&self) -> bool {
        self.released && self.t >= self.busy_until
    }

    // ---- the frame --------------------------------------------------------------------

    pub fn paint(&mut self, pt: &mut Painter) {
        let t = self.t;
        self.grains.retain(|g| t < g.t0 + g.dur);
        if self.empty() {
            return;
        }
        let vis = self.vis(t);
        let pump = (1. - (t - self.pump) / PUMP).max(0.).powi(2);
        let seal = ease_out3((t - self.seal_t) / SEAL);
        for i in 0..self.cells.len() {
            let (c, rt) = (&self.cells[i], &self.rt[i]);
            let lit = if rt.on { t >= rt.appear } else { t < rt.vanish };
            let lift = self.lift(c.d, t);
            if !lit {
                if vis > 0.004 && self.glassy(c) {
                    pt.dot(c.x, c.y, GLASS_R + lift * 0.8, GLASS.a((0.9 + lift) * vis), 0., 0.);
                }
                continue;
            }
            let mut l = rt.look;
            if c.band == 0 && !self.m.slumped() {
                l.v += 0.5 * pump;
                if self.m.ch == Ch::Mic && self.m.muted && (c.sweep - 0.5).abs() < (1. - seal) * 0.5 {
                    l = Lit { c: OVERLAY0, v: 0.45, g: 0. };
                }
            }
            l.v += 0.45 * lift;
            if l.g > 0. {
                l.g += lift;
            }
            if rt.on {
                // Each LED sparkles as it lands (no light of its own: a
                // halo per landing LED is more than the frame should cost).
                let k = 1. - clamp((t - rt.appear) / FLASH, 0., 1.);
                l.v += 0.25 * k;
                if l.g > 0. {
                    l.g += 0.3 * k;
                }
            }
            led(pt, c.x, c.y, l, 1., 1.);
        }
        for g in &self.grains {
            let tau = t - g.t0;
            if tau < 0. {
                continue;
            }
            let u = clamp(tau / g.dur, 0., 1.);
            match g.path {
                Path::Fly => {
                    let e = ease_out3(u);
                    let (x, y) = (g.x0 + (g.x1 - g.x0) * e, g.y0 + (g.y1 - g.y0) * e);
                    led(pt, x, y, Lit { g: 0., ..g.look }, 0.35 + 0.55 * u, 0.65 + 0.25 * u);
                }
                Path::Suck => {
                    let e = u * u;
                    let (x, y) = (g.x0 + (g.x1 - g.x0) * e, g.y0 + (g.y1 - g.y0) * e);
                    led(pt, x, y, Lit { g: 0., ..g.look }, (1. - u).powf(1.5) * 0.9, 0.85 - 0.35 * u);
                }
                Path::Drift => {
                    // Slowing as it goes.
                    let s = tau * (1. - 0.4 * u);
                    let (x, y) = (g.x0 + g.vx * s, g.y0 + g.vy * s);
                    let small = if g.x1 < 0. { 0.55 } else { 1. };
                    led(pt, x, y, Lit { g: g.look.g * (1. - u), ..g.look }, (1. - u).powf(1.3), (1. - 0.4 * u) * small);
                }
                Path::Fall => {
                    let y = (g.y0 + g.vy * tau + 0.5 * GRAV * tau * tau).min(g.y1);
                    let x = g.x0 + (g.x1 - g.x0) * smooth(u);
                    let a = if g.y1 > H { 1. - smooth((u - 0.6) / 0.4) } else { 1. };
                    led(pt, x, y, g.look, a, 0.85);
                }
            }
        }
        for d in &self.text {
            if t < d.appear || t >= d.vanish {
                continue;
            }
            let k = 1. - clamp((t - d.appear) / FLASH, 0., 1.);
            let c = if k > 0. { mix(d.c, FG, 0.5 * k) } else { d.c };
            pt.dot(d.x, d.y, TR, c, 3.0, 0.22 + 0.3 * k);
        }
    }

    /// The pump's wave over LEDs `d` out, 0-1.
    fn lift(&self, d: f32, t: f32) -> f32 {
        let mut g = 0.;
        for p in self.pulses.iter().flatten() {
            let tau = t - p.t0;
            if !(0. ..PULSE).contains(&tau) {
                continue;
            }
            let w = p.w0 + p.dir * tau * 110.;
            g += (-((d - w) / 1.2).powi(2)).exp() * (1. - tau / PULSE);
        }
        g.min(1.)
    }

    /// How many LEDs a frame lights at most, for the test.
    #[cfg(test)]
    fn budget(&self) -> usize {
        self.cells.len() + self.text.len()
    }
}

/// Gravity for the slump, px/s^2.
const GRAV: f32 = 12000.;

/// How long a fall of `dy` takes from vertical speed `vy`.
fn fall_time(vy: f32, dy: f32) -> f32 {
    let dy = dy.max(0.);
    ((-vy + (vy * vy + 2. * GRAV * dy).sqrt()) / GRAV).max(0.02)
}

/// One LED as the dot screen draws it: lit `v` mixes from glass to its
/// colour (past 1 towards white) and grows to its full size; `a` fades it,
/// `size` scales it.
fn led(pt: &mut Painter, x: f32, y: f32, l: Lit, a: f32, size: f32) {
    let v = l.v;
    let body = if v > 1. { mix(l.c, FG, (v - 1.) * 1.6) } else { mix(GLASS, l.c, v.max(0.18)) };
    let r = LED * (0.8 + 0.2 * v.min(1.)) * size;
    let (sigma, k) = if l.g > 0. { (((3.4 + 2.2 * l.g.min(1.5)) * 2.).round() / 2., (0.19 + 0.3 * l.g) * v.min(1.3)) } else { (0., 0.) };
    pt.dot(x, y, r, body.a(a), sigma, k);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(c: &mut Cone, secs: f32) {
        for _ in 0..(secs / STEP).round() as usize {
            c.step();
            assert!(c.grains.len() < MAX_GRAINS, "{} grains", c.grains.len());
        }
    }

    fn landed(c: &Cone) -> bool {
        c.rt.iter().all(|r| !r.on || r.appear <= c.t) && c.text.iter().all(|d| d.appear <= c.t)
    }

    #[test]
    fn every_change_is_quick_then_gone() {
        let r = |ch, pct, muted| Reading { ch, pct, muted };
        let mut c = Cone::new();
        // Fewer, bigger dots: the whole screen and the words.
        assert!(c.budget() < 760, "{} LEDs", c.budget());
        for m in [
            r(Ch::Vol, 64, false),
            r(Ch::Vol, 69, false),
            r(Ch::Vol, 64, false),
            r(Ch::Vol, 64, true),
            r(Ch::Vol, 64, false),
            r(Ch::Vol, 100, false),
            r(Ch::Bri, 70, false),
            r(Ch::Bri, 65, false),
            r(Ch::Mic, 80, true),
            r(Ch::Mic, 80, false),
            r(Ch::Kbd, 50, false),
            r(Ch::Kbd, 100, false),
        ] {
            c.release_at = f32::MAX;
            c.kick(m);
            // Readable within 120 ms.
            run(&mut c, 0.125);
            assert!(landed(&c), "{m:?} not landed at 120 ms");
            // And still by 300 ms (no frames while it holds).
            run(&mut c, 0.175);
            assert!(c.settle(), "{m:?} still moving at 300 ms");
        }
        // The let-go: gone within 300 ms.
        c.release_at = c.t;
        run(&mut c, 0.3);
        assert!(c.empty(), "{} grains left", c.grains.len());
        assert!(c.settle());
        // A fresh press after it lands again.
        c.release_at = f32::MAX;
        c.kick(r(Ch::Vol, 30, false));
        run(&mut c, 0.125);
        assert!(landed(&c));
    }
}
