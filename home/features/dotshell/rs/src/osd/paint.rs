// Putting the dust on the canvas, cheaply. A frame's dots are collected
// first (into a kept list); then the light under them goes down, a halo per
// glowing dot, then the dots. On the CPU the halo is a table of integer
// adds and each dot is stamped from a coverage mask rasterised once (the
// shell's own round dot, at quarter-pixel offsets, as the bloom sprites
// are) rather than filling a path per dot: no blur pass, nothing allocated.
// On the GPU halos are its own Halo commands and the dots go out as one
// batch per colour and alpha.
//
// A halo is not the shell's bloom (a Gaussian blur of the dots), but for a
// lone dot it is the same light: the same Gaussian, scaled so it carries
// what the blurred dot would. Blurring a thousand moving dots a frame is
// what this saves.
use super::cone::{H, W};
use crate::gfx::Canvas;
#[cfg(feature = "gpu")]
use crate::ui::draw::halo;
use crate::ui::draw::Rgba;

/// Dust fades out this close to the surface's top and sides, so its edge
/// never shows (the bottom is the screen's edge).
const EDGE: f32 = 36.0;
/// A glow of g px is a halo of sigma g * SIGMA.
const SIGMA: f32 = 0.6;
/// A little more light than the blurred dot would carry: the concept's
/// glow is softer and wider than the shell's.
const GAIN: f32 = 1.3;

#[derive(Clone, Copy)]
struct Ink {
    /// Top-left corner.
    x: f32,
    y: f32,
    size: f32,
    c: Rgba,
    glow: f32,
}

/// A halo's falloff on the pixel grid, x256 (ui::draw::halo's light, as a
/// table: a dot's glow is centred on the nearest pixel, which a blur this
/// soft cannot show, and costs a multiply-add per channel and pixel).
struct Kernel {
    sigma: f32,
    reach: i32,
    w: Vec<u16>,
}

impl Kernel {
    fn new(sigma: f32) -> Kernel {
        let reach = (sigma * 2.6).ceil() as i32;
        let side = (2 * reach + 1) as usize;
        let mut w = vec![0u16; side * side];
        for dy in -reach..=reach {
            for dx in -reach..=reach {
                let d2 = (dx * dx + dy * dy) as f32;
                if d2 < (sigma * 2.6).powi(2) {
                    w[((dy + reach) as usize) * side + (dx + reach) as usize] = ((-d2 / (2.0 * sigma * sigma)).exp() * 256.0) as u16;
                }
            }
        }
        Kernel { sigma, reach, w }
    }

    /// Light added round (x, y), `k` strong (as halo's k).
    fn add(&self, pm: &mut tiny_skia::Pixmap, x: f32, y: f32, c: Rgba, k: f32) {
        let kk = (k.min(4.0) * 256.0) as u32;
        if kk == 0 {
            return;
        }
        // Colour x k, 8.8 fixed point, as halo has it.
        let (r, g, b, a) = ((c.0 as u32 * kk) >> 8, (c.1 as u32 * kk) >> 8, (c.2 as u32 * kk) >> 8, (255 * kk) >> 8);
        let (w, h) = (pm.width() as i32, pm.height() as i32);
        let (cx, cy) = (x.floor() as i32, y.floor() as i32);
        let side = (2 * self.reach + 1) as usize;
        let data = pm.data_mut();
        for dy in -self.reach..=self.reach {
            let py = cy + dy;
            if py < 0 || py >= h {
                continue;
            }
            let x0 = (cx - self.reach).max(0);
            let x1 = (cx + self.reach).min(w - 1);
            if x1 < x0 {
                continue;
            }
            let n = (x1 - x0 + 1) as usize;
            let from = (dy + self.reach) as usize * side + (x0 - cx + self.reach) as usize;
            let at = (py * w + x0) as usize * 4;
            for (d, &f) in data[at..at + n * 4].chunks_exact_mut(4).zip(&self.w[from..from + n]) {
                let f = f as u32;
                let al = (d[3] as u32 + ((a * f) >> 8)).min(255);
                d[3] = al as u8;
                d[0] = (d[0] as u32 + ((r * f) >> 8)).min(al) as u8;
                d[1] = (d[1] as u32 + ((g * f) >> 8)).min(al) as u8;
                d[2] = (d[2] as u32 + ((b * f) >> 8)).min(al) as u8;
            }
        }
    }
}

/// One dot's coverage at one quarter-pixel offset.
struct Mask {
    side: usize,
    cov: Vec<u8>,
}

#[derive(Default)]
pub struct Painter {
    inks: Vec<Ink>,
    /// Per dot size (2, 3, 4 px): 16 offsets each, made on first use.
    masks: Vec<Vec<Mask>>,
    /// The CPU's halos, per sigma.
    kernels: Vec<Kernel>,
    /// Per colour, alpha and size: the dots of one GPU batch.
    #[cfg(feature = "gpu")]
    batches: Vec<(u64, Vec<(f32, f32)>)>,
}

fn fade(x: f32, y: f32) -> f32 {
    let d = x.min(W - x).min(y);
    if d >= EDGE {
        return 1.0;
    }
    let u = (d / EDGE).max(0.0);
    u * u * (3.0 - 2.0 * u)
}

impl Painter {
    /// A dot centred on (x, y); `a` is its alpha, `glow` its bloom in px.
    pub fn dot(&mut self, x: f32, y: f32, size: f32, c: Rgba, a: f32, glow: f32) {
        let a = a.min(1.0) * fade(x, y);
        if a <= 0.004 || y > H + size {
            return;
        }
        self.inks.push(Ink { x: x - size / 2.0, y: y - size / 2.0, size, c: c.a(a), glow });
    }

    /// Puts the frame's dots down and starts the next.
    pub fn flush(&mut self, cv: &mut Canvas) {
        // Light first, so the dots sit crisp on their own glow.
        for k in &self.inks {
            if k.glow <= 0.0 {
                continue;
            }
            // Quantised, so the falloff tables are few and reused.
            let sigma = ((k.glow * SIGMA).max(1.0) * 2.0).round() / 2.0;
            let area = k.size * k.size * std::f32::consts::FRAC_PI_4;
            let strength = GAIN * k.c.3 * area / (std::f32::consts::TAU * sigma * sigma);
            let r = k.size / 2.0;
            match cv {
                Canvas::Cpu(pm) => {
                    let at = match self.kernels.iter().position(|q| q.sigma == sigma) {
                        Some(i) => i,
                        None => {
                            self.kernels.push(Kernel::new(sigma));
                            self.kernels.len() - 1
                        }
                    };
                    self.kernels[at].add(pm, k.x + r, k.y + r, k.c, strength);
                }
                #[cfg(feature = "gpu")]
                Canvas::Gpu(_) => halo(cv, k.x + r, k.y + r, k.c.a(1.0), strength, sigma),
            }
        }
        match cv {
            Canvas::Cpu(pm) => {
                if self.masks.is_empty() {
                    self.masks = (2..=4).map(|s| masks(s as f32)).collect();
                }
                for k in &self.inks {
                    let set = &self.masks[(k.size.round() as usize).clamp(2, 4) - 2];
                    stamp(pm, set, k.x, k.y, k.c);
                }
            }
            #[cfg(feature = "gpu")]
            Canvas::Gpu(_) => self.batch(cv),
        }
        self.inks.clear();
    }

    /// The GPU's dots, one batch per look (alpha in 1/64ths).
    #[cfg(feature = "gpu")]
    fn batch(&mut self, cv: &mut Canvas) {
        for b in &mut self.batches {
            b.1.clear();
        }
        for k in &self.inks {
            let a = (k.c.3 * 64.0).round().min(64.0) as u64;
            let key = (k.c.0 as u64) << 32 | (k.c.1 as u64) << 24 | (k.c.2 as u64) << 16 | a << 8 | k.size.round() as u64;
            let at = match self.batches.iter().position(|b| b.0 == key) {
                Some(i) => i,
                None => {
                    self.batches.push((key, Vec::new()));
                    self.batches.len() - 1
                }
            };
            self.batches[at].1.push((k.x, k.y));
        }
        for (key, cells) in &self.batches {
            if cells.is_empty() {
                continue;
            }
            let c = Rgba((key >> 32) as u8, (key >> 24) as u8, (key >> 16) as u8, ((key >> 8) & 0xff) as f32 / 64.0);
            crate::ui::draw::dots(cv, cells, (key & 0xff) as f32, c, 0.0, 0);
        }
        // Looks that went unused a while (a dissolve's fading alphas) are dropped.
        if self.batches.len() > 256 {
            self.batches.retain(|b| !b.1.is_empty());
        }
    }
}

/// A size's 16 masks: the shell's round dot (as ui::draw paints it) at
/// each quarter-pixel offset.
fn masks(size: f32) -> Vec<Mask> {
    let side = size as usize + 2;
    let mut out = Vec::with_capacity(16);
    for q in 0..16 {
        let (fx, fy) = ((q % 4) as f32 / 4.0, (q / 4) as f32 / 4.0);
        let mut cov = vec![0u8; side * side];
        if let (Some(mut pm), Some(path)) = (tiny_skia::Pixmap::new(side as u32, side as u32), crate::ui::rrect_path(fx, fy, size, size, size / 2.0)) {
            pm.fill_path(&path, &crate::ui::paint(Rgba(255, 255, 255, 1.0)), tiny_skia::FillRule::Winding, tiny_skia::Transform::identity(), None);
            for (c, p) in cov.iter_mut().zip(pm.pixels()) {
                *c = p.alpha();
            }
        }
        out.push(Mask { side, cov });
    }
    out
}

/// One dot, source-over, straight into the pixels (premultiplied).
fn stamp(pm: &mut tiny_skia::Pixmap, set: &[Mask], x: f32, y: f32, c: Rgba) {
    let (mut ix, mut iy) = (x.floor() as i32, y.floor() as i32);
    let mut fx = ((x - ix as f32) * 4.0).round() as usize;
    let mut fy = ((y - iy as f32) * 4.0).round() as usize;
    if fx == 4 {
        (ix, fx) = (ix + 1, 0);
    }
    if fy == 4 {
        (iy, fy) = (iy + 1, 0);
    }
    let m = &set[fy * 4 + fx];
    let (w, h) = (pm.width() as i32, pm.height() as i32);
    let a = (c.3.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    let data = pm.data_mut();
    for v in 0..m.side as i32 {
        let py = iy + v;
        if py < 0 || py >= h {
            continue;
        }
        for u in 0..m.side as i32 {
            let px = ix + u;
            if px < 0 || px >= w {
                continue;
            }
            let sa = (m.cov[v as usize * m.side + u as usize] as u32 * a + 127) / 255;
            if sa == 0 {
                continue;
            }
            let i = (py * w + px) as usize * 4;
            let inv = 255 - sa;
            let d = &mut data[i..i + 4];
            d[0] = ((c.0 as u32 * sa + d[0] as u32 * inv + 127) / 255) as u8;
            d[1] = ((c.1 as u32 * sa + d[1] as u32 * inv + 127) / 255) as u8;
            d[2] = ((c.2 as u32 * sa + d[2] as u32 * inv + 127) / 255) as u8;
            d[3] = ((255 * sa + d[3] as u32 * inv + 127) / 255) as u8;
        }
    }
}
