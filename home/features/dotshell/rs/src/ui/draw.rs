// Dot painting: round dots, like the boot splash's, a Gaussian bloom in the
// dots' own colour under them, then the crisp dots on top.
use crate::gfx::Canvas;
#[cfg(feature = "gpu")]
use crate::gfx::list::Cmd;
use tiny_skia::{
    BlendMode, Color, FillRule, Paint, PathBuilder, Pixmap, PixmapPaint, PremultipliedColorU8,
    Rect, Transform,
};

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rgba(pub u8, pub u8, pub u8, pub f32);

impl Rgba {
    pub const fn hex(v: u32) -> Rgba {
        Rgba((v >> 16) as u8, (v >> 8) as u8, v as u8, 1.0)
    }
    pub const fn a(self, alpha: f32) -> Rgba {
        Rgba(self.0, self.1, self.2, alpha)
    }
    fn color(self) -> Color {
        Color::from_rgba8(self.0, self.1, self.2, (self.3 * 255.0).round() as u8)
    }
}

fn paint_of(c: Rgba) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(c.color());
    p.anti_alias = true;
    p
}

fn rounded(pb: &mut PathBuilder, x: f32, y: f32, s: f32, r: f32) {
    if r <= 0.0 {
        pb.push_rect(Rect::from_xywh(x, y, s, s).unwrap());
        return;
    }
    // Quarter circles (cubic, kappa), so a radius of half the side is a
    // true circle rather than a squircle.
    let k = 0.552_284_8 * r;
    pb.move_to(x + r, y);
    pb.line_to(x + s - r, y);
    pb.cubic_to(x + s - r + k, y, x + s, y + r - k, x + s, y + r);
    pb.line_to(x + s, y + s - r);
    pb.cubic_to(x + s, y + s - r + k, x + s - r + k, y + s, x + s - r, y + s);
    pb.line_to(x + r, y + s);
    pb.cubic_to(x + r - k, y + s, x, y + s - r + k, x, y + s - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
}

pub fn fill_rect(cv: &mut Canvas, x: f32, y: f32, w: f32, h: f32, c: Rgba) {
    let pm = match cv {
        Canvas::Cpu(pm) => pm,
        #[cfg(feature = "gpu")]
        Canvas::Gpu(l) => {
            // tiny-skia's unantialiased rect (Rect::round: its saturate_round,
            // floor + 0.5 truncated), at least 1px.
            if Rect::from_xywh(x, y, w, h).is_some() {
                let r = |v: f32| (v.floor() + 0.5) as i32;
                l.push(Cmd::Rect([r(x), r(y), r(w).max(1), r(h).max(1)], c));
            }
            return;
        }
    };
    if let Some(r) = Rect::from_xywh(x, y, w, h) {
        let mut p = paint_of(c);
        p.anti_alias = false;
        pm.fill_rect(r, &p, Transform::identity(), None);
    }
}

fn dots_path(cells: &[(f32, f32)], size: f32) -> Option<tiny_skia::Path> {
    let mut pb = PathBuilder::new();
    for &(x, y) in cells {
        rounded(&mut pb, x, y, size, size * 0.5);
    }
    pb.finish()
}

/// One colour's dots: `passes` blurred copies (when glow > 0), then the dots.
pub fn dots(pm: &mut Canvas, cells: &[(f32, f32)], size: f32, c: Rgba, glow: f32, passes: u32) {
    dots_k(pm, cells, size, c, glow, passes as f32)
}

thread_local! {
    static BLOOM: std::cell::Cell<f32> = const { std::cell::Cell::new(1.0) };
}

/// Runs `f` with every bloom drawn at `k` times its strength (the bar's
/// dimmer neon), then puts it back.
pub fn with_bloom<R>(k: f32, f: impl FnOnce() -> R) -> R {
    let was = BLOOM.with(|b| b.replace(k));
    let r = f();
    BLOOM.with(|b| b.set(was));
    r
}

/// As dots(), with the bloom's strength in passes, fractions allowed: 0.7
/// is one copy at 70%, 1.4 one whole copy and another at 40%.
pub fn dots_k(cv: &mut Canvas, cells: &[(f32, f32)], size: f32, c: Rgba, glow: f32, k: f32) {
    if cells.is_empty() {
        return;
    }
    let k = k * BLOOM.with(|b| b.get());
    let pm = match cv {
        Canvas::Cpu(pm) => pm,
        #[cfg(feature = "gpu")]
        Canvas::Gpu(l) => {
            if glow > 0.0 && k > 0.01 {
                bloom_gpu(l, cells, size, c, glow, k);
            }
            l.push(Cmd::Dots(cells.into(), size, c));
            return;
        }
    };
    if glow > 0.0 && k > 0.01 {
        bloom(pm, cells, size, c, glow, k);
    }
    if let Some(path) = dots_path(cells, size) {
        pm.fill_path(&path, &paint_of(c), FillRule::Winding, Transform::identity(), None);
    }
}

// Canvas shadowBlur b is a Gaussian with sigma b / 2.
/// The bloom of one dot, cached per size, colour, glow and quarter-pixel
/// offset. Blur is linear and dots never overlap, so stamping these and
/// adding them up is the blur of the whole set, at a fraction of the work.
fn glow_sprite(size: f32, c: Rgba, glow: f32, fx: u8, fy: u8) -> Option<Pixmap> {
    use std::cell::RefCell;
    use std::collections::HashMap;
    type Key = (u32, u32, u32, u8, u8);
    thread_local! {
        static CACHE: RefCell<HashMap<Key, Pixmap>> = RefCell::new(HashMap::new());
    }
    let key = (size.to_bits(), u32::from_be_bytes([c.0, c.1, c.2, (c.3 * 255.0) as u8]), glow.to_bits(), fx, fy);
    CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(p) = cache.get(&key) {
            return Some(p.clone());
        }
        if cache.len() > 768 {
            cache.clear();
        }
        let sigma = glow / 2.0;
        let pad = (sigma * 3.0).ceil() + 1.0;
        let side = (size + 2.0 * pad + 1.0).ceil() as u32;
        let mut sp = Pixmap::new(side, side)?;
        let (ox, oy) = (pad + fx as f32 / 4.0, pad + fy as f32 / 4.0);
        if let Some(path) = dots_path(&[(ox, oy)], size) {
            sp.fill_path(&path, &paint_of(c), FillRule::Winding, Transform::identity(), None);
        }
        blur(&mut sp, sigma);
        cache.insert(key, sp.clone());
        Some(sp)
    })
}

/// The bloom over the same region the CPU uses: the dots drawn into their
/// own small list, blurred and laid over on the GPU.
#[cfg(feature = "gpu")]
fn bloom_gpu(l: &mut crate::gfx::list::List, cells: &[(f32, f32)], size: f32, c: Rgba, glow: f32, k: f32) {
    let sigma = glow / 2.0;
    let pad = (sigma * 3.0).ceil() as i32 + 1;
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for &(x, y) in cells {
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x + size);
        y1 = y1.max(y + size);
    }
    let ox = x0.floor() as i32 - pad;
    let oy = y0.floor() as i32 - pad;
    let w = (x1.ceil() as i32 - ox + pad + 2).max(1) as u32;
    let h = (y1.ceil() as i32 - oy + pad + 2).max(1) as u32;
    let mut sub = crate::gfx::list::List::new(w, h);
    // Where the CPU's cached sprites put each glow: whole pixel, then the
    // fraction in quarters (wrapping a fraction past 7/8 to 0).
    let q = |v: f32| v.floor() + (((v - v.floor()) * 4.0).round() as u8 % 4) as f32 / 4.0;
    let local: Vec<(f32, f32)> = cells.iter().map(|&(x, y)| (q(x) - ox as f32, q(y) - oy as f32)).collect();
    sub.push(Cmd::Dots(local.into(), size, c));
    l.push(Cmd::Bloom { src: sub.d, ox, oy, sigma, k });
}

fn bloom(pm: &mut Pixmap, cells: &[(f32, f32)], size: f32, c: Rgba, glow: f32, k: f32) {
    let sigma = glow / 2.0;
    let pad = (sigma * 3.0).ceil() as i32 + 1;
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for &(x, y) in cells {
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x + size);
        y1 = y1.max(y + size);
    }
    let ox = x0.floor() as i32 - pad;
    let oy = y0.floor() as i32 - pad;
    let w = (x1.ceil() as i32 - ox + pad + 2) as u32;
    let h = (y1.ceil() as i32 - oy + pad + 2) as u32;
    let Some(mut tmp) = Pixmap::new(w, h) else { return };
    let add = PixmapPaint { opacity: 1.0, blend_mode: BlendMode::Plus, quality: tiny_skia::FilterQuality::Nearest };
    for &(x, y) in cells {
        let (fx, fy) = (((x - x.floor()) * 4.0).round() as u8 % 4, ((y - y.floor()) * 4.0).round() as u8 % 4);
        let Some(sp) = glow_sprite(size, c, glow, fx, fy) else { continue };
        // The sprite's dot sits `pad` in from its corner.
        tmp.draw_pixmap(x.floor() as i32 - ox - pad, y.floor() as i32 - oy - pad, sp.as_ref(), &add, Transform::identity(), None);
    }
    let mut left = k;
    while left > 0.01 {
        let pp = PixmapPaint { opacity: left.min(1.0), blend_mode: BlendMode::SourceOver, quality: tiny_skia::FilterQuality::Nearest };
        pm.draw_pixmap(ox, oy, tmp.as_ref(), &pp, Transform::identity(), None);
        left -= 1.0;
    }
}

// Separable Gaussian over premultiplied RGBA.
pub fn blur(pm: &mut Pixmap, sigma: f32) {
    let r = (sigma * 3.0).ceil() as i32;
    let kernel: Vec<f32> = {
        let k: Vec<f32> = (-r..=r).map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp()).collect();
        let s: f32 = k.iter().sum();
        k.into_iter().map(|v| v / s).collect()
    };
    let (w, h) = (pm.width() as i32, pm.height() as i32);
    let src: Vec<[f32; 4]> = pm.pixels().iter().map(|p| [p.red() as f32, p.green() as f32, p.blue() as f32, p.alpha() as f32]).collect();
    let mut mid = vec![[0f32; 4]; src.len()];
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0f32; 4];
            for (i, k) in kernel.iter().enumerate() {
                let sx = x + i as i32 - r;
                if sx < 0 || sx >= w {
                    continue;
                }
                let p = src[(y * w + sx) as usize];
                for c in 0..4 {
                    acc[c] += p[c] * k;
                }
            }
            mid[(y * w + x) as usize] = acc;
        }
    }
    let px = pm.pixels_mut();
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0f32; 4];
            for (i, k) in kernel.iter().enumerate() {
                let sy = y + i as i32 - r;
                if sy < 0 || sy >= h {
                    continue;
                }
                let p = mid[(sy * w + x) as usize];
                for c in 0..4 {
                    acc[c] += p[c] * k;
                }
            }
            let a = acc[3].round().clamp(0.0, 255.0) as u8;
            let ch = |v: f32| (v.round().clamp(0.0, 255.0) as u8).min(a);
            px[(y * w + x) as usize] = PremultipliedColorU8::from_rgba(ch(acc[0]), ch(acc[1]), ch(acc[2]), a).unwrap();
        }
    }
}

/// Neon halo: a soft Gaussian of `c` around (cx, cy), added to what is
/// there (light adds up, as LEDs do). `k` scales it; sigma is in pixels.
/// Table-driven integer adds: no allocation, no blur pass.
pub fn halo(cv: &mut Canvas, cx: f32, cy: f32, c: Rgba, k: f32, sigma: f32) {
    use std::cell::RefCell;
    let pm = match cv {
        Canvas::Cpu(pm) => pm,
        #[cfg(feature = "gpu")]
        Canvas::Gpu(l) => {
            let k = k * c.3;
            if k > 0.01 {
                l.push(Cmd::Halo { x: cx, y: cy, c, k: k.min(4.0), sigma });
            }
            return;
        }
    };
    thread_local! {
        // Per sigma: the falloff by squared distance (in quarter pixels), x256.
        static LUT: RefCell<Vec<(u32, Vec<u16>)>> = const { RefCell::new(Vec::new()) };
    }
    let k = k * c.3;
    if k <= 0.01 {
        return;
    }
    // Out to where it falls under ~3%.
    let reach = (sigma * 2.6).ceil();
    let r2max = reach * reach;
    LUT.with(|l| {
        let mut l = l.borrow_mut();
        let key = sigma.to_bits();
        let at = match l.iter().position(|e| e.0 == key) {
            Some(i) => i,
            None => {
                if l.len() > 32 {
                    l.clear();
                }
                let n = (r2max * 4.0) as usize + 2;
                l.push((key, (0..n).map(|i| ((-(i as f32 / 4.0) / (2.0 * sigma * sigma)).exp() * 256.0) as u16).collect()));
                l.len() - 1
            }
        };
        let lut = &l[at].1;
        let (w, h) = (pm.width() as i32, pm.height() as i32);
        let data = pm.data_mut();
        let kk = (k.min(4.0) * 256.0) as u32;
        // Colour x k, 8.8 fixed point.
        let (r, g, b, a) = (c.0 as u32 * kk >> 8, c.1 as u32 * kk >> 8, c.2 as u32 * kk >> 8, 255 * kk >> 8);
        let y0 = ((cy - reach) as i32).max(0);
        let y1 = ((cy + reach) as i32).min(h - 1);
        let x0 = ((cx - reach) as i32).max(0);
        let x1 = ((cx + reach) as i32).min(w - 1);
        for iy in y0..=y1 {
            let dy = iy as f32 + 0.5 - cy;
            let dy2 = dy * dy;
            if dy2 >= r2max {
                continue;
            }
            let row = (iy * w) as usize * 4;
            for ix in x0..=x1 {
                let dx = ix as f32 + 0.5 - cx;
                let d2 = dx * dx + dy2;
                if d2 >= r2max {
                    continue;
                }
                let f = lut[(d2 * 4.0) as usize] as u32;
                let i = row + ix as usize * 4;
                let px = &mut data[i..i + 4];
                let al = (px[3] as u32 + (a * f >> 8)).min(255);
                px[3] = al as u8;
                px[0] = (px[0] as u32 + (r * f >> 8)).min(al) as u8;
                px[1] = (px[1] as u32 + (g * f >> 8)).min(al) as u8;
                px[2] = (px[2] as u32 + (b * f >> 8)).min(al) as u8;
            }
        }
    });
}
