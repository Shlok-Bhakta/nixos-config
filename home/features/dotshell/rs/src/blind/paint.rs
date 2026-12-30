// The blind's weave: the bar's dense dots (3 px, on a 4 px grid, their
// top-left corners at 4k + 1 so they sit crisp on whole pixels), laid over
// any rectangle in any colour; the days' skies, plans and rain woven into
// it; and the LED fonts the shell writes with.
use super::sky::{Day, Falls, Now, Plan};
use crate::gfx::Canvas;
use crate::theme::*;
use crate::ui::chip::{mini, mini_w};
use crate::ui::dots::{icon_slots, icon_sized_size, led_text, led_text_w, text_sized, text_sized_w};
use crate::ui::draw::{dots, dots_k, Rgba};

pub const PIT: f32 = 4.0;
/// The dot's size.
pub const DOT: f32 = 3.0;

/// To the grid: the nearest multiple of 4.
pub fn g4(v: f32) -> f32 {
    (v / PIT).round() * PIT
}

/// Today's hours across a stretch of the screen, up to midnight, every hour a
/// whole number of grid columns. From 6 AM: the night is over, and the day has
/// the room. While it is still night, all 24.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Axis {
    pub x0: f32,
    pub pxh: f32,
    /// The hour at x0.
    pub first: i32,
}

impl Axis {
    /// One scale for all of it, the bar and every day: from an eighth in (and never
    /// less than the dates and their weather take), clear of the bar's status
    /// icons at the right.
    pub fn ruler(w: f32, now: &Now) -> Axis {
        Axis::over(g4((w / 8.0).max(240.0f32.min(w / 4.0))), w - 168.0, now.first)
    }
    fn over(x0: f32, x1: f32, first: i32) -> Axis {
        Axis { x0, pxh: PIT * ((x1 - x0) / (PIT * (24 - first) as f32)).floor().max(1.0), first }
    }
    /// Minute of the day to x.
    pub fn x(&self, m: f32) -> f32 {
        self.x0 + (m - self.from() as f32) / 60.0 * self.pxh
    }
    /// And back.
    pub fn m(&self, x: f32) -> f32 {
        self.from() as f32 + (x - self.x0) / self.pxh * 60.0
    }
    /// The first minute shown.
    pub fn from(&self) -> i32 {
        self.first * 60
    }
    pub fn end(&self) -> f32 {
        self.x0 + (24 - self.first) as f32 * self.pxh
    }
}

// ---- the weave ---------------------------------------------------------------------

/// The grid cells whose dots fit inside [x, x+w) x [y, y+h): columns and rows.
fn cells(x: f32, y: f32, w: f32, h: f32, cw: f32, ch: f32) -> (i32, i32, i32, i32) {
    let q0 = (x / PIT).ceil().max(0.0) as i32;
    let r0 = (y / PIT).ceil().max(0.0) as i32;
    let q1 = ((x + w) / PIT).floor().min((cw / PIT).floor()) as i32;
    let r1 = ((y + h) / PIT).floor().min((ch / PIT).floor()) as i32;
    (q0, r0, q1, r1)
}

/// How much of each pixel a dot covers, as ui::draw paints one.
fn coverage() -> [u8; 9] {
    thread_local! {
        static COV: std::cell::OnceCell<[u8; 9]> = const { std::cell::OnceCell::new() };
    }
    COV.with(|c| {
        *c.get_or_init(|| {
            let mut cv = Canvas::Cpu(tiny_skia::Pixmap::new(3, 3).unwrap());
            dots(&mut cv, &[(0.0, 0.0)], DOT, Rgba(255, 255, 255, 1.0), 0.0, 0);
            let mut out = [0u8; 9];
            if let Some(pm) = cv.pixmap() {
                for (o, p) in out.iter_mut().zip(pm.pixels()) {
                    *o = p.alpha();
                }
            }
            out
        })
    })
}

/// The weave over a rectangle: a dot in every grid cell inside it. On the
/// CPU the dots are stamped straight into the pixels (a big rectangle is
/// tens of thousands of dots: no paths); on the GPU they go as one list.
pub fn fab(cv: &mut Canvas, x: f32, y: f32, w: f32, h: f32, c: Rgba) {
    if c.3 <= 0.004 || w < DOT || h < DOT {
        return;
    }
    let (cw, ch) = (cv.width() as f32, cv.height() as f32);
    let (q0, r0, q1, r1) = cells(x, y, w, h, cw, ch);
    if q0 >= q1 || r0 >= r1 {
        return;
    }
    match cv {
        Canvas::Cpu(pm) => {
            let cov = coverage();
            let stride = pm.width() as usize * 4;
            let data = pm.data_mut();
            let a = c.3.clamp(0.0, 1.0);
            for r in r0..r1 {
                for q in q0..q1 {
                    let (px, py) = ((q * 4 + 1) as usize, (r * 4 + 1) as usize);
                    for (k, &cv) in cov.iter().enumerate() {
                        if cv == 0 {
                            continue;
                        }
                        let sa = a * cv as f32 / 255.0;
                        let i = (py + k / 3) * stride + (px + k % 3) * 4;
                        let p = &mut data[i..i + 4];
                        let keep = 1.0 - sa;
                        p[0] = (c.0 as f32 * sa + p[0] as f32 * keep + 0.5) as u8;
                        p[1] = (c.1 as f32 * sa + p[1] as f32 * keep + 0.5) as u8;
                        p[2] = (c.2 as f32 * sa + p[2] as f32 * keep + 0.5) as u8;
                        p[3] = (255.0 * sa + p[3] as f32 * keep + 0.5) as u8;
                    }
                }
            }
        }
        #[cfg(feature = "gpu")]
        Canvas::Gpu(l) => {
            let mut v = Vec::with_capacity(((q1 - q0) * (r1 - r0)) as usize);
            for r in r0..r1 {
                for q in q0..q1 {
                    v.push(((q * 4 + 1) as f32, (r * 4 + 1) as f32));
                }
            }
            l.push(crate::gfx::list::Cmd::Dots(v.into(), DOT, c));
        }
    }
}

/// The weave lit: the same dots in one call with their bloom (a plan, the
/// hem's current notch), for what is drawn once and kept.
pub fn lit(cv: &mut Canvas, x: f32, y: f32, w: f32, h: f32, c: Rgba, glow: f32) {
    let (q0, r0, q1, r1) = cells(x, y, w, h, cv.width() as f32, cv.height() as f32);
    let mut v = Vec::with_capacity(((q1 - q0).max(0) * (r1 - r0).max(0)) as usize);
    for r in r0..r1 {
        for q in q0..q1 {
            v.push(((q * 4 + 1) as f32, (r * 4 + 1) as f32));
        }
    }
    if glow > 0.0 {
        dots_k(cv, &v, DOT, c, 2.4, glow);
    } else {
        dots(cv, &v, DOT, c, 0.0, 0);
    }
}

/// Dots gathered by colour so each colour is one call (one path, one bloom).
/// One colour and bloom's dots.
type Run = (Rgba, f32, Vec<(f32, f32)>);

#[derive(Default)]
pub struct Batch {
    by: Vec<Run>,
}

impl Batch {
    /// A dot centred on (x, y) of the grid's size.
    pub fn add(&mut self, x: f32, y: f32, c: Rgba, glow: f32) {
        if c.3 <= 0.01 {
            return;
        }
        let at = (x - DOT / 2.0, y - DOT / 2.0);
        match self.by.iter_mut().find(|b| b.0 == c && b.1 == glow) {
            Some(b) => b.2.push(at),
            None => self.by.push((c, glow, vec![at])),
        }
    }
    pub fn draw(self, cv: &mut Canvas) {
        for (c, glow, v) in self.by {
            if glow > 0.0 { dots_k(cv, &v, DOT, c, 2.4, glow) } else { dots(cv, &v, DOT, c, 0.0, 0) }
        }
    }
}

// ---- type ----------------------------------------------------------------------

/// The small font in 2 px dots (names, times): 20 px tall.
pub fn d2(cv: &mut Canvas, x: f32, y: f32, s: &str, c: Rgba, glow: f32) -> f32 {
    mini(cv, x, y, s, 2.0, 1.0, c, glow);
    d2w(s)
}
pub fn d2w(s: &str) -> f32 {
    mini_w(s, 2.0, 1.0)
}
pub const D2H: f32 = 20.0;

/// The bar's LED font (3 px dots): 27 px tall.
pub fn d3(cv: &mut Canvas, x: f32, y: f32, s: &str, c: Rgba, glow: f32) -> f32 {
    led_text(cv, x, y, s, c, glow, 1);
    led_text_w(s)
}

/// The big font, 8 rows of 3 px dots: 31 px tall.
pub fn big(cv: &mut Canvas, x: f32, y: f32, s: &str, c: Rgba, glow: f32) -> f32 {
    text_sized(cv, x, y, s, 3.0, 1.0, c, glow, 1);
    big_w(s)
}
pub fn big_w(s: &str) -> f32 {
    text_sized_w(s, 3.0, 1.0)
}

/// A weather icon at a dot size (its raindrops sky blue); returns its size.
pub fn wx_icon(cv: &mut Canvas, x: f32, y: f32, rows: &[&str], dot: f32, c: Rgba, glow: f32) -> (f32, f32) {
    icon_slots(cv, x, y, rows, dot, 1.0, c, glow, &[('a', SKY, glow)]);
    icon_sized_size(rows, dot, 1.0)
}
pub fn icon_size(rows: &[&str], dot: f32) -> (f32, f32) {
    icon_sized_size(rows, dot, 1.0)
}

/// A day's weather colour: yellow sun, else soft white.
pub fn wx_color(code: i32) -> Rgba {
    if code <= 1 { YELLOW } else { SUBTEXT1 }
}

// ---- days ----------------------------------------------------------------------

/// Dawn and dusk on the cloth: a blush. (Peach is for now and what is next.)
const BLUSH: Rgba = Rgba::hex(0xeba0ac);

/// The sky at minute m of a day: blushing at dawn and dusk, sunny yellow,
/// weekends mauve, daylight white, nights lavender; all faint.
pub fn sky_at(d: &Day, m: f32) -> (Rgba, f32) {
    let (sr, ss) = (d.sun.0 as f32, d.sun.1 as f32);
    let day = m >= sr && m <= ss;
    if (m - sr).abs() < 30.0 || (m - ss).abs() < 30.0 {
        return (BLUSH, 0.15);
    }
    if day && d.wx.as_ref().is_some_and(|w| w.codes[(m / 60.0) as usize % 24].unwrap_or(w.code) <= 1) {
        return (YELLOW, 0.15);
    }
    if super::sky::weekend(d.n) {
        return (MAUVE, if day { 0.11 } else { 0.06 });
    }
    if day { (TEXT, 0.085) } else { (LAVENDER, 0.05) }
}

/// A day's sky woven along the axis in runs of one look; the hours gone by
/// today are dimmer.
pub fn sky_runs(cv: &mut Canvas, d: &Day, ax: &Axis, y: f32, h: f32, dim: f32, now: &Now) {
    let mut run: Option<(f32, Rgba)> = None;
    let mut x = ax.x0;
    let end = ax.end();
    while x <= end {
        let c = if x < end {
            let m = ax.m(x + 2.0);
            let (c, a) = sky_at(d, m);
            let k = if d.n == now.day && (m as i32) < now.min { 0.6 } else { 1.0 } * dim;
            Some(c.a((a * k * 1000.0).round() / 1000.0))
        } else {
            None
        };
        match (run, c) {
            (Some((x0, rc)), c) if c != Some(rc) => {
                fab(cv, x0, y, x - x0, h, rc);
                run = c.map(|c| (x, c));
            }
            (None, Some(c)) => run = Some((x, c)),
            _ => {}
        }
        x += PIT;
    }
}

/// Where a plan sits on the axis, on the grid, a column short at its end so
/// plans back to back stay apart; None if there is nothing of it. One that is
/// over before the hours shown begin waits at their edge; one that takes no
/// time (homework due at 11:59 PM) is a mark two columns wide.
pub fn span(p: &Plan, ax: &Axis) -> Option<(f32, f32)> {
    if p.to <= ax.from() {
        // (The tail of last night's plan is last night's.)
        return p.first.then_some((ax.x0, PIT));
    }
    let xa = g4(ax.x(p.from as f32)).max(ax.x0);
    if p.moment() || p.to - p.from < 8 {
        return Some((xa.min(ax.end() - 2.0 * PIT), 2.0 * PIT));
    }
    let xb = g4(ax.x(p.to as f32)).min(ax.end());
    Some((xa.min(ax.end() - 2.0 * PIT), (xb - xa - PIT).max(PIT)))
}

/// Plans at the same time lie side by side across the band: each one's lane
/// and how many there are where it is (never more than fit, `most`).
pub fn lanes(d: &Day, ax: &Axis, most: usize) -> Vec<(usize, usize)> {
    let at: Vec<Option<(f32, f32)>> = d.timed.iter().map(|p| span(p, ax).map(|(x, w)| (x, x + w))).collect();
    let mut lane = vec![0usize; at.len()];
    let mut out = vec![(0, 1); at.len()];
    let (mut from, mut foot, mut ends) = (0, f32::MIN, Vec::<f32>::new());
    let close = |from: usize, to: usize, n: usize, lane: &[usize], out: &mut [(usize, usize)]| {
        for i in from..to {
            out[i] = (lane[i].min(most - 1), n.clamp(1, most));
        }
    };
    for (i, s) in at.iter().enumerate() {
        let Some((a, b)) = *s else { continue };
        if a >= foot {
            // Nothing of what came before is still on: a new bunch.
            close(from, i, ends.len(), &lane, &mut out);
            (from, foot) = (i, f32::MIN);
            ends.clear();
        }
        lane[i] = ends.iter().position(|e| a >= *e).unwrap_or(ends.len());
        if lane[i] == ends.len() { ends.push(b) } else { ends[lane[i]] = b }
        foot = foot.max(b);
    }
    close(from, at.len(), ends.len(), &lane, &mut out);
    out
}

/// A lane's rows among `r0..r1`: an empty row between two.
pub fn lane_rows(r0: f32, r1: f32, (k, n): (usize, usize)) -> (f32, f32) {
    if n < 2 {
        return (r0, r1);
    }
    let each = (r1 - r0 + 1.0) / n as f32;
    let a = r0 + (k as f32 * each).round();
    (a, (r0 + ((k + 1) as f32 * each).round() - 1.0).max(a + 1.0))
}

/// The day's plans lit along the axis, rows r0..r1 of the band at `by`;
/// those over and done dim, those one has not said yes to hollow.
/// `glow`: their bloom (0 for none).
#[allow(clippy::too_many_arguments)]
pub fn blocks(cv: &mut Canvas, d: &Day, ax: &Axis, by: f32, r0: f32, r1: f32, dim: f32, now: &Now, glow: f32) {
    let most = (((r1 - r0) + 1.0) / 3.0).floor().max(1.0) as usize;
    for (p, l) in d.timed.iter().zip(lanes(d, ax, most)) {
        let Some((x, w)) = span(p, ax) else { continue };
        let past = now.past(d.n, p.to);
        let (a, b) = lane_rows(r0, r1, l);
        let (y, h) = (by + a * PIT, (b - a) * PIT);
        let c = p.color.a(if past { 0.36 } else { 0.95 } * dim);
        let glow = if past { 0.0 } else { glow };
        if p.unsure && w >= 3.0 * PIT && h >= 3.0 * PIT {
            fab(cv, x, y, w, h, p.color.a(0.16 * dim));
            for (x, y, w, h) in [(x, y, w, PIT), (x, y + h - PIT, w, PIT), (x, y + PIT, PIT, h - 2.0 * PIT), (x + w - PIT, y + PIT, PIT, h - 2.0 * PIT)] {
                lit(cv, x, y, w, h, c, 0.0);
            }
        } else {
            lit(cv, x, y, w, h, c, glow);
        }
    }
}

/// What falls, woven over the hours it falls in: rain as every sixth dot on
/// the diagonals (every third where it is all but certain), snow as loose
/// flakes. `dim`: with its day.
pub fn falls_cells(cv: &mut Canvas, d: &Day, ax: &Axis, by: f32, rows: i32, dim: f32) {
    let snow = d.falls() == Some(Falls::Snow);
    let mut b = Batch::default();
    let (c0, c1) = ((ax.x0 / PIT) as i32, (ax.end() / PIT) as i32);
    let r0 = (by / PIT).ceil() as i32;
    let Some(wx) = &d.wx else { return drifts(cv, d, ax, by, rows, dim) };
    // (Without a word about each hour, the whole day.)
    let known = wx.codes.iter().any(|c| c.is_some());
    for c in c0..c1 {
        let h = (ax.m(c as f32 * PIT + 2.0) / 60.0).clamp(0.0, 23.0) as usize;
        if !(if known { wx.falls_in(h) } else { wx.wet() }) {
            continue;
        }
        let sure = wx.chance[h] >= 75;
        let white = wx.codes[h].map_or(snow, super::sky::snowy);
        for r in 0..rows {
            let on = if white { hash((c * 57 + r * 131 + d.n % 977) as f32) < if sure { 0.09 } else { 0.045 } } else { (c + r) % 6 == 0 || sure && (c + r) % 6 == 3 };
            if on {
                b.add(c as f32 * PIT + 2.5, (r0 + r) as f32 * PIT + 2.5, if white { TEXT.a(0.4 * dim) } else { SKY.a(0.3 * dim) }, 0.0);
            }
        }
    }
    b.draw(cv);
    drifts(cv, d, ax, by, rows, dim);
}

/// Snow that has settled along a band's foot: where it snows, and on
/// Christmas Eve and Christmas Day wherever you are.
fn drifts(cv: &mut Canvas, d: &Day, ax: &Axis, by: f32, rows: i32, dim: f32) {
    if d.falls() != Some(Falls::Snow) {
        return;
    }
    let mut b = Batch::default();
    let (c0, c1) = ((ax.x0 / PIT) as i32, (ax.end() / PIT) as i32);
    let r0 = (by / PIT).ceil() as i32;
    let seed = (d.n % 977) as f32;
    for c in c0..c1 {
        // A few columns long, one dot deep, two in a taller band.
        let deep = hash((c / 5) as f32 * 1.7 + seed) + 0.25 * hash(c as f32 * 9.1);
        for (r, need) in [(rows - 1, 0.55), (rows - 2, if rows > 9 { 0.95 } else { 9.0 })] {
            if deep > need {
                b.add(c as f32 * PIT + 2.5, (r0 + r) as f32 * PIT + 2.5, TEXT.a(0.5 * dim), 0.0);
            }
        }
    }
    b.draw(cv);
}

/// A steady 0-1 for a number: the same scatter every time.
pub fn hash(v: f32) -> f32 {
    ((v.sin() * 43_758.547).fract()).abs()
}

/// "Now": a bright column of dots across a band.
pub fn now_column(cv: &mut Canvas, ax: &Axis, now: &Now, y0: f32, y1: f32) {
    let x = g4(ax.x(now.min as f32));
    lit(cv, x, y0, PIT, y1 - y0, TEXT, 1.0);
}

/// Between two colours, in 24 steps (so gradients share colours and batch).
pub fn mix(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let t = (t.clamp(0.0, 1.0) * 24.0).round() / 24.0;
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Rgba(l(a.0, b.0), l(a.1, b.1), l(a.2, b.2), a.3 + (b.3 - a.3) * t)
}
