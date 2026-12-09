// Dot painting, matching dotshell's Draw.js: rounded-square dots (corner
// radius 0.3 of the size), a Gaussian bloom in the dots' own colour under
// them, then the crisp dots on top.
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
    pb.move_to(x + r, y);
    pb.line_to(x + s - r, y);
    pb.quad_to(x + s, y, x + s, y + r);
    pb.line_to(x + s, y + s - r);
    pb.quad_to(x + s, y + s, x + s - r, y + s);
    pb.line_to(x + r, y + s);
    pb.quad_to(x, y + s, x, y + s - r);
    pb.line_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.close();
}

pub fn fill_rect(pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, c: Rgba) {
    if let Some(r) = Rect::from_xywh(x, y, w, h) {
        let mut p = paint_of(c);
        p.anti_alias = false;
        pm.fill_rect(r, &p, Transform::identity(), None);
    }
}

fn dots_path(cells: &[(f32, f32)], size: f32) -> Option<tiny_skia::Path> {
    let mut pb = PathBuilder::new();
    for &(x, y) in cells {
        rounded(&mut pb, x, y, size, size * crate::look::look().radius);
    }
    pb.finish()
}

/// Square solid cells with no rounding and no bloom (the icon inside a ring).
pub fn squares(pm: &mut Pixmap, cells: &[(f32, f32)], size: f32, c: Rgba) {
    for &(x, y) in cells {
        fill_rect(pm, x, y, size, size, c);
    }
}

/// One colour's dots: `passes` blurred copies (when glow > 0), then the dots.
pub fn dots(pm: &mut Pixmap, cells: &[(f32, f32)], size: f32, c: Rgba, glow: f32, passes: u32) {
    if cells.is_empty() {
        return;
    }
    if glow > 0.0 && passes > 0 {
        bloom(pm, cells, size, c, glow, passes);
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

fn bloom(pm: &mut Pixmap, cells: &[(f32, f32)], size: f32, c: Rgba, glow: f32, passes: u32) {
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
    let pp = PixmapPaint { opacity: 1.0, blend_mode: BlendMode::SourceOver, quality: tiny_skia::FilterQuality::Nearest };
    for _ in 0..passes {
        pm.draw_pixmap(ox, oy, tmp.as_ref(), &pp, Transform::identity(), None);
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
