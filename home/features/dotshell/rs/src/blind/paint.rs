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

/// The hour a day begins with, as it is shown at this time.
pub fn first(now: &Now) -> i32 {
    if now.min < 360 { 0 } else { 6 }
}

impl Axis {
    /// The bar, the day and the week: from an eighth in, clear of the bar's
    /// status icons at the right.
    pub fn ruler(w: f32, now: &Now) -> Axis {
        let x0 = g4(w / 8.0);
        Axis::over(x0, w - 168.0, first(now))
    }
    /// The calendar's slats, left of the pocket.
    pub fn month(w: f32, now: &Now) -> Axis {
        let x0 = g4(w * 0.10625);
        Axis::over(x0, pocket_x(w) - 28.0, first(now))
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

/// Where the calendar's pocket (the chosen day) starts, and its width.
pub fn pocket_x(w: f32) -> f32 {
    g4(w - 536.0)
}
pub const POCKET_W: f32 = 520.0;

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

/// The sky at minute m of a day: twilight peach, sunny yellow, weekends
/// mauve, daylight white, nights lavender; all faint.
pub fn sky_at(d: &Day, m: f32) -> (Rgba, f32) {
    let (sr, ss) = (d.sun.0 as f32, d.sun.1 as f32);
    let day = m >= sr && m <= ss;
    if (m - sr).abs() < 30.0 || (m - ss).abs() < 30.0 {
        return (PEACH, 0.17);
    }
    if day && d.wx.as_ref().is_some_and(|w| w.sunny()) {
        return (YELLOW, 0.16);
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
/// over before the hours shown begin waits at their edge.
pub fn span(p: &Plan, ax: &Axis) -> Option<(f32, f32)> {
    if p.to <= ax.from() {
        return Some((ax.x0, PIT));
    }
    let xa = g4(ax.x(p.from as f32)).max(ax.x0);
    let xb = g4(ax.x(p.to as f32)).min(ax.end());
    (xb - xa >= PIT).then_some((xa, (xb - xa - PIT).max(PIT)))
}

/// The day's plans lit along the axis, rows r0..r1 of the band at `by`;
/// those over and done dim. `glow`: their bloom (0 for none).
#[allow(clippy::too_many_arguments)]
pub fn blocks(cv: &mut Canvas, d: &Day, ax: &Axis, by: f32, r0: f32, r1: f32, dim: f32, now: &Now, glow: f32) {
    for p in &d.timed {
        let Some((x, w)) = span(p, ax) else { continue };
        let past = now.past(d.n, p.to);
        lit(cv, x, by + r0 * PIT, w, (r1 - r0) * PIT, p.color.a(if past { 0.3 } else { 0.95 } * dim), if past { 0.0 } else { glow });
    }
}

/// Rain woven over a wet day's band: every sixth dot on the diagonals.
pub fn rain_cells(cv: &mut Canvas, ax: &Axis, by: f32, rows: i32) {
    let mut b = Batch::default();
    let (c0, c1) = ((ax.x0 / PIT) as i32, (ax.end() / PIT) as i32);
    let r0 = (by / PIT).ceil() as i32;
    for r in 0..rows {
        for c in c0..c1 {
            if (c + r) % 6 == 0 {
                b.add(c as f32 * PIT + 2.5, (r0 + r) as f32 * PIT + 2.5, SKY.a(0.28), 0.0);
            }
        }
    }
    b.draw(cv);
}

/// Snow over a day's band: loose flakes, and what has settled along its foot.
pub fn snow_cells(cv: &mut Canvas, ax: &Axis, seed: i32, by: f32, rows: i32) {
    let mut b = Batch::default();
    let (c0, c1) = ((ax.x0 / PIT) as i32, (ax.end() / PIT) as i32);
    let r0 = (by / PIT).ceil() as i32;
    let mut put = |c: i32, r: i32, a: f32| b.add(c as f32 * PIT + 2.5, (r0 + r) as f32 * PIT + 2.5, TEXT.a(a), 0.0);
    for c in c0..c1 {
        for r in 0..rows - 1 {
            if hash((c * 57 + r * 131 + seed % 977) as f32) < 0.035 {
                put(c, r, 0.4);
            }
        }
        // Drifts: a few columns long, one dot deep, two in a taller band.
        let deep = hash((c / 5) as f32 * 1.7 + (seed % 977) as f32) + 0.25 * hash(c as f32 * 9.1);
        if deep > 0.55 {
            put(c, rows - 1, 0.62);
        }
        if rows > 9 && deep > 0.95 {
            put(c, rows - 2, 0.62);
        }
    }
    b.draw(cv);
}

/// What falls on a day, at rest over its band.
pub fn falls_cells(cv: &mut Canvas, d: &Day, ax: &Axis, by: f32, rows: i32) {
    match d.falls() {
        Some(Falls::Rain) => rain_cells(cv, ax, by, rows),
        Some(Falls::Snow) => snow_cells(cv, ax, d.n, by, rows),
        None => {}
    }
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
