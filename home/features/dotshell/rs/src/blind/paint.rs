// The blind's ink: the bar's dense dots (3 px, on a 4 px grid, their
// top-left corners at 4k + 1 so they sit crisp on whole pixels) for all that
// is light: plans, rain, the weather, now. And the pen for all that is words.
use super::sky::{Day, Falls, Now, Plan, Wx, DAWN, NIGHT};
use crate::gfx::Canvas;
use crate::theme::*;
use crate::ui::dots::{icon_slots, icon_sized_size, led_text, led_text_w};
use crate::ui::draw::{dots, dots_k, Rgba};
use crate::ui::text::{Style, Text};

pub const PIT: f32 = 4.0;
/// The dot's size.
pub const DOT: f32 = 3.0;

/// To the grid: the nearest multiple of 4.
pub fn g4(v: f32) -> f32 {
    (v / PIT).round() * PIT
}

/// A day across the curtain, 5 AM to 5 AM, every hour a whole number of grid
/// columns; one scale for all of it, the bar and every day. Left of it the
/// dates and their weather, right of it the column with the chosen day.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Axis {
    pub x0: f32,
    pub pxh: f32,
}

impl Axis {
    pub fn ruler(w: f32) -> Axis {
        let x0 = if w >= 1700.0 { 232.0 } else { g4((w * 0.15).clamp(120.0, 196.0)) };
        // (The column has a good quarter, and what the hours leave over.)
        let col = (w * 0.266).clamp(360.0, 560.0).min(w * 0.45);
        Axis { x0, pxh: PIT * ((w - col - AIR - x0) / (PIT * 24.0)).floor().max(1.0) }
    }
    /// Minute of the day to x.
    pub fn x(&self, m: f32) -> f32 {
        self.x0 + (m - DAWN as f32) / 60.0 * self.pxh
    }
    /// And back.
    pub fn m(&self, x: f32) -> f32 {
        DAWN as f32 + (x - self.x0) / self.pxh * 60.0
    }
    pub fn end(&self) -> f32 {
        self.x0 + 24.0 * self.pxh
    }
    /// Where the column begins.
    pub fn col(&self) -> f32 {
        self.end() + AIR
    }
    /// Midnight.
    pub fn night(&self) -> f32 {
        self.x(NIGHT as f32)
    }
}

/// Between the last hour and the column.
const AIR: f32 = 24.0;

// ---- ink ---------------------------------------------------------------------------

/// The curtain's own colours, over Catppuccin's.
pub const CLOTH: Rgba = Rgba::hex(0x171723);
/// After midnight.
pub const DARK: Rgba = Rgba::hex(0x11111b);
/// The chosen day and its column.
pub const LIT: Rgba = Rgba::hex(0x26273a);
/// What matters most, what is over, and what is hardly there.
pub const HIGH: Rgba = Rgba::hex(0xf5f7ff);
pub const DIM: Rgba = Rgba::hex(0x7a7f98);
pub const FAINT: Rgba = Rgba::hex(0x3d3f56);

/// Space Grotesk, set by its baseline; without a canvas it only measures.
pub struct Pen<'a> {
    pub cv: Option<&'a mut Canvas>,
    t: &'a mut Text,
}

impl<'a> Pen<'a> {
    pub fn new(cv: &'a mut Canvas, t: &'a mut Text) -> Pen<'a> {
        Pen { cv: Some(cv), t }
    }
    pub fn dry(t: &'a mut Text) -> Pen<'a> {
        Pen { cv: None, t }
    }
    fn style(size: f32, c: Rgba, bold: bool) -> Style {
        Style::new(size, c).phase(bold)
    }
    /// The baseline from a line's top: the font's rise and fall in the middle
    /// of its line.
    fn rise(size: f32) -> f32 {
        let line = (size * 1.3).round();
        (line - 1.276 * size) / 2.0 + 0.984 * size
    }
    pub fn w(&mut self, s: &str, size: f32, bold: bool) -> f32 {
        if s.is_empty() { 0.0 } else { self.t.measure(s, Self::style(size, TEXT, bold), None).0 }
    }
    /// Between two words.
    pub fn space(&mut self, size: f32) -> f32 {
        (size * 0.28).round()
    }
    /// `s` cut to `room` px, with the dots that say so.
    pub fn cut(&mut self, s: &str, size: f32, room: f32) -> String {
        if self.w(s, size, false) <= room {
            return s.to_string();
        }
        let ends: Vec<usize> = s.char_indices().map(|c| c.0).skip(1).collect();
        let all = |k: usize| format!("{}…", s[..ends[k]].trim_end_matches([' ', ',', '-', ':', '(']));
        // (The most that fits, by halves.)
        let (mut a, mut b) = (0, ends.len());
        while b > a + 1 {
            let k = (a + b) / 2;
            if self.w(&all(k), size, false) <= room { a = k } else { b = k }
        }
        if ends.is_empty() { s.to_string() } else { all(a) }
    }
    /// Written from x on; how wide it is.
    pub fn put(&mut self, x: f32, base: f32, s: &str, size: f32, c: Rgba, bold: bool) -> f32 {
        if s.is_empty() {
            return 0.0;
        }
        let y = (base - Self::rise(size)).round();
        match self.cv.as_deref_mut() {
            Some(cv) => self.t.draw(cv, x.round(), y, s, Self::style(size, c, bold), None).0,
            None => self.w(s, size, bold),
        }
    }
    /// Up to x.
    pub fn right(&mut self, x: f32, base: f32, s: &str, size: f32, c: Rgba, bold: bool) -> f32 {
        let w = self.w(s, size, bold);
        self.put(x - w, base, s, size, c, bold)
    }
    /// Either side of x.
    pub fn mid(&mut self, x: f32, base: f32, s: &str, size: f32, c: Rgba, bold: bool) -> f32 {
        let w = self.w(s, size, bold);
        self.put(x - w / 2.0, base, s, size, c, bold)
    }
    /// In lines `step` apart and `room` wide, at most `lines` of them: how
    /// many there are.
    #[allow(clippy::too_many_arguments)]
    pub fn para(&mut self, x: f32, base: f32, s: &str, size: f32, c: Rgba, room: f32, lines: usize, step: f32) -> usize {
        let mut rows: Vec<String> = vec![];
        for word in s.split_whitespace() {
            let n = rows.len();
            match rows.last_mut() {
                Some(l) if n == lines || self.w(&format!("{l} {word}"), size, false) <= room => {
                    l.push(' ');
                    l.push_str(word);
                }
                _ => rows.push(word.to_string()),
            }
        }
        for (k, l) in rows.iter().enumerate() {
            let l = self.cut(l, size, room);
            self.put(x, base + k as f32 * step, &l, size, c, false);
        }
        rows.len()
    }
    /// Something drawn besides words, if there is something to draw on.
    pub fn on(&mut self, f: impl FnOnce(&mut Canvas)) {
        if let Some(cv) = self.cv.as_deref_mut() {
            f(cv)
        }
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

/// The bar's LED font (3 px dots): 27 px tall.
pub fn d3(cv: &mut Canvas, x: f32, y: f32, s: &str, c: Rgba, glow: f32) -> f32 {
    led_text(cv, x, y, s, c, glow, 1);
    led_text_w(s)
}

/// A weather icon at a dot size (its raindrops sky blue); returns its size.
pub fn wx_icon(cv: &mut Canvas, x: f32, y: f32, rows: &[&str], dot: f32, c: Rgba) -> (f32, f32) {
    icon_slots(cv, x, y, rows, dot, 1.0, c, 0.0, &[('a', SKY.a(c.3), 0.0)]);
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

/// Where a plan sits on the axis, on the grid, a column short at its end so
/// plans back to back stay apart. One that takes no time (homework due at
/// 11:59 PM) is a mark two columns wide.
pub fn span(p: &Plan, ax: &Axis) -> (f32, f32) {
    let xa = g4(ax.x(p.from as f32)).clamp(ax.x0, ax.end() - 2.0 * PIT);
    if p.moment() || p.to - p.from < 8 {
        return (xa, 2.0 * PIT);
    }
    let xb = g4(ax.x(p.to as f32)).min(ax.end());
    (xa, (xb - xa - PIT).max(PIT))
}

/// Plans at the same time lie side by side across the band: each one's lane
/// and how many there are where it is (never more than fit, `most`).
pub fn lanes(d: &Day, ax: &Axis, most: usize) -> Vec<(usize, usize)> {
    let at: Vec<(f32, f32)> = d.timed.iter().map(|p| span(p, ax)).map(|(x, w)| (x, x + w)).collect();
    let mut lane = vec![0usize; at.len()];
    let mut out = vec![(0, 1); at.len()];
    let (mut from, mut foot, mut ends) = (0, f32::MIN, Vec::<f32>::new());
    let close = |from: usize, to: usize, n: usize, lane: &[usize], out: &mut [(usize, usize)]| {
        for i in from..to {
            out[i] = (lane[i].min(most - 1), n.clamp(1, most));
        }
    };
    for (i, &(a, b)) in at.iter().enumerate() {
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

/// How a plan is told: over and done, next (in the next quarter of an hour),
/// due, or as any other.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Told {
    Over,
    Next,
    Due,
    Plain,
}

pub fn told(p: &Plan, n: i32, now: &Now) -> Told {
    // (By the clock of the world: on the night it is set back an hour comes
    // twice.)
    let gone = p.end.max(p.start).div_euclid(60) <= now.t.div_euclid(60);
    if n < now.day || n == now.day && gone {
        Told::Over
    } else if p.moment() {
        Told::Due
    } else if n == now.day && (1..=15).contains(&p.wait(now)) {
        Told::Next
    } else {
        Told::Plain
    }
}

/// A plan's light.
pub fn light(t: Told) -> Rgba {
    match t {
        Told::Over => ROSEWATER.a(0.34),
        Told::Next => PEACH,
        Told::Due => RED,
        Told::Plain => ROSEWATER,
    }
}

/// The day's plans as light, in `rows` rows of dots from `y` on; one not said
/// yes to is hollow, something due is a diamond. `loose`: what hangs on into
/// today, by its number.
#[allow(clippy::too_many_arguments)]
pub fn marks(cv: &mut Canvas, d: &Day, ax: &Axis, y: f32, rows: usize, now: &Now, loose: &[u64]) {
    for (p, l) in d.timed.iter().zip(lanes(d, ax, most(rows))) {
        let (x, w) = span(p, ax);
        let (a, b) = lane_rows(0.0, rows as f32, l);
        let (y, h) = (y + a * PIT, (b - a) * PIT);
        let c = if loose.contains(&super::loose::key(p)) { YELLOW } else { light(told(p, d.n, now)) };
        if p.moment() {
            diamond(cv, x, y + ((h / PIT - 1.0) / 2.0).floor() * PIT, 2, c);
            continue;
        }
        crate::ui::draw::fill_rect(cv, x, y, w, h, c.a(0.16 * c.3));
        if p.unsure && w >= 3.0 * PIT && h >= 3.0 * PIT {
            for (x, y, w, h) in [(x, y, w, PIT), (x, y + h - PIT, w, PIT), (x, y + PIT, PIT, h - 2.0 * PIT), (x + w - PIT, y + PIT, PIT, h - 2.0 * PIT)] {
                lit(cv, x, y, w, h, c, 0.0);
            }
        } else {
            lit(cv, x, y, w, h, c, 0.0);
        }
    }
}

/// How many plans at once a band of `rows` can show beside each other.
pub fn most(rows: usize) -> usize {
    ((rows + 1) / 2).clamp(1, 3)
}

/// A diamond of dots round the cell at (x, y), `r` out to its points.
pub fn diamond(cv: &mut Canvas, x: f32, y: f32, r: i32, c: Rgba) {
    let (x, y) = (g4(x) + 1.0, g4(y) + 1.0);
    let mut v = vec![];
    for j in -r..=r {
        for i in -r..=r {
            if i.abs() + j.abs() <= r {
                v.push((x + i as f32 * PIT, y + j as f32 * PIT));
            }
        }
    }
    dots(cv, &v, DOT, c, 0.0, 0);
}

/// What falls, over the hours it falls in: rain as slanting strings of small
/// drops (closer where it is all but certain), snow as loose flakes.
pub fn falls(cv: &mut Canvas, d: &Day, ax: &Axis, y: f32, rows: i32, dim: f32) {
    let snow = d.falls() == Some(Falls::Snow);
    let (c0, c1) = ((ax.x0 / PIT) as i32, (ax.end() / PIT) as i32);
    let r0 = (y / PIT).ceil() as i32;
    let (mut rain, mut flakes) = (vec![], vec![]);
    if let Some(wx) = &d.wx {
        // (Without a word about each hour, the whole day.)
        let known = wx.codes.iter().any(|c| c.is_some());
        for c in c0..c1 {
            let h = Wx::slot(ax.m(c as f32 * PIT + 2.0) as i32);
            if !(if known { wx.falls_in(h) } else { wx.wet() }) {
                continue;
            }
            let sure = wx.chance[h] >= 75;
            let white = wx.codes[h].map_or(snow, super::sky::snowy);
            for r in 0..rows {
                let at = (c as f32 * PIT + 1.5, (r0 + r) as f32 * PIT + 1.5);
                if white {
                    if hash((c * 57 + r * 131 + d.n % 977) as f32) < if sure { 0.09 } else { 0.045 } {
                        flakes.push(at);
                    }
                } else if (c + r) % 6 == 0 || sure && (c + r) % 6 == 3 {
                    rain.push(at);
                }
            }
        }
    }
    if snow {
        // It has settled along the foot: where it snows, and on Christmas Eve
        // and Christmas Day wherever you are.
        for c in c0..c1 {
            if hash((c / 5) as f32 * 1.7 + (d.n % 977) as f32) + 0.25 * hash(c as f32 * 9.1) > 0.62 {
                flakes.push((c as f32 * PIT + 1.5, (r0 + rows - 1) as f32 * PIT + 1.5));
            }
        }
    }
    dots(cv, &rain, 2.0, SKY.a(0.55 * dim), 0.0, 0);
    dots(cv, &flakes, 2.4, TEXT.a(0.5 * dim), 0.0, 0);
}

/// A steady 0-1 for a number: the same scatter every time.
pub fn hash(v: f32) -> f32 {
    ((v.sin() * 43_758.547).fract()).abs()
}

/// Between two colours, in 24 steps (so gradients share colours and batch).
pub fn mix(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let t = (t.clamp(0.0, 1.0) * 24.0).round() / 24.0;
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Rgba(l(a.0, b.0), l(a.1, b.1), l(a.2, b.2), a.3 + (b.3 - a.3) * t)
}
