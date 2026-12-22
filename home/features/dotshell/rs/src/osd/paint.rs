// Putting the cone's LEDs and dust on the canvas, cheaply. A frame's dots
// are collected first (into a kept list); then the light under them goes
// down, a halo per glowing dot, then the dots, as the dropdowns' dot
// screen draws (glyph::paint: halos, then disks with a 1 px edge).
//
// On the CPU a halo is a table of integer adds and each dot is stamped from
// a coverage mask made once per radius (in quarter pixels) and quarter-pixel
// offset: no paths, no blur, nothing allocated once the masks are made. On
// the GPU halos are Halo commands and every dot goes out in one Disks
// command, whatever its colour.
use super::cone::{H, W};
use crate::gfx::Canvas;
#[cfg(feature = "gpu")]
use crate::ui::draw::halo;
use crate::ui::draw::Rgba;

/// Dust fades out this close to the surface's top and sides, so its edge
/// never shows (the bottom is the screen's edge).
const EDGE: f32 = 20.0;

#[derive(Clone, Copy)]
struct Ink {
    /// Centre and radius.
    x: f32,
    y: f32,
    r: f32,
    c: Rgba,
    /// Its halo: sigma and strength (as ui::draw::halo's), none at 0.
    sigma: f32,
    k: f32,
}

/// A halo's falloff on the pixel grid, x256 (ui::draw::halo's light, as a
/// table: centred on the nearest pixel, a multiply-add per channel and pixel).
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
                if f == 0 {
                    continue;
                }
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

/// One radius's dot at the 16 quarter-pixel offsets: coverage round a
/// centre at (c0 + fx / 4, c0 + fy / 4) in a side x side square.
pub struct Masks {
    q: u16,
    c0: i32,
    side: usize,
    cov: Vec<u8>,
}

impl Masks {
    pub fn new(q: u16) -> Masks {
        let r = q as f32 / 4.0;
        let c0 = (r + 2.0).ceil() as i32;
        let side = (2 * c0 + 1) as usize;
        let mut cov = vec![0u8; 16 * side * side];
        for o in 0..16 {
            let (cx, cy) = (c0 as f32 + (o % 4) as f32 / 4.0, c0 as f32 + (o / 4) as f32 / 4.0);
            for v in 0..side {
                for u in 0..side {
                    // As phase::draw: a linear 1 px edge round r.
                    let d = (u as f32 + 0.5 - cx).hypot(v as f32 + 0.5 - cy);
                    let a = (r + 0.5 - d).clamp(0.0, 1.0);
                    cov[o * side * side + v * side + u] = (a * 255.0 + 0.5) as u8;
                }
            }
        }
        Masks { q, c0, side, cov }
    }
}

#[derive(Default)]
pub struct Painter {
    inks: Vec<Ink>,
    /// Per radius (in quarter pixels), made on first use.
    masks: Vec<Masks>,
    /// The CPU's halos, per sigma.
    kernels: Vec<Kernel>,
    /// The GPU's dots, kept between frames.
    #[cfg(feature = "gpu")]
    disks: Vec<(f32, f32, f32, Rgba)>,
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
    /// A dot of radius `r` centred on (x, y), `c` with its alpha; a halo of
    /// `sigma` and strength `k` under it when k > 0.
    pub fn dot(&mut self, x: f32, y: f32, r: f32, c: Rgba, sigma: f32, k: f32) {
        let a = c.3.min(1.0) * fade(x, y);
        if a <= 0.004 || r < 0.25 || y > H + r || x < -r || x > W + r {
            return;
        }
        self.inks.push(Ink { x, y, r, c: c.a(a), sigma, k });
    }

    /// Puts the frame's dots down and starts the next.
    pub fn flush(&mut self, cv: &mut Canvas) {
        // Light first, so the dots sit crisp on their own glow.
        for i in 0..self.inks.len() {
            let n = self.inks[i];
            if n.k <= 0.0 || n.sigma <= 0.0 {
                continue;
            }
            match cv {
                Canvas::Cpu(pm) => {
                    let at = match self.kernels.iter().position(|q| q.sigma == n.sigma) {
                        Some(i) => i,
                        None => {
                            self.kernels.push(Kernel::new(n.sigma));
                            self.kernels.len() - 1
                        }
                    };
                    self.kernels[at].add(pm, n.x, n.y, n.c, n.k * n.c.3);
                }
                #[cfg(feature = "gpu")]
                Canvas::Gpu(_) => halo(cv, n.x, n.y, n.c.a(1.0), n.k * n.c.3, n.sigma),
            }
        }
        match cv {
            Canvas::Cpu(pm) => {
                for n in &self.inks {
                    let q = (n.r * 4.0).round() as u16;
                    let at = match self.masks.iter().position(|m| m.q == q) {
                        Some(i) => i,
                        None => {
                            self.masks.push(Masks::new(q));
                            self.masks.len() - 1
                        }
                    };
                    stamp(pm, &self.masks[at], n.x, n.y, n.c);
                }
            }
            #[cfg(feature = "gpu")]
            Canvas::Gpu(l) => {
                self.disks.clear();
                self.disks.extend(self.inks.iter().map(|n| (n.x, n.y, n.r, n.c)));
                if !self.disks.is_empty() {
                    l.push(crate::gfx::list::Cmd::Disks(self.disks.as_slice().into()));
                }
            }
        }
        self.inks.clear();
    }
}

/// One dot, source-over, straight into the pixels (premultiplied).
pub fn stamp(pm: &mut tiny_skia::Pixmap, m: &Masks, x: f32, y: f32, c: Rgba) {
    let (mut ix, mut iy) = (x.floor() as i32, y.floor() as i32);
    let mut fx = ((x - ix as f32) * 4.0).round() as usize;
    let mut fy = ((y - iy as f32) * 4.0).round() as usize;
    if fx == 4 {
        (ix, fx) = (ix + 1, 0);
    }
    if fy == 4 {
        (iy, fy) = (iy + 1, 0);
    }
    let cov = &m.cov[(fy * 4 + fx) * m.side * m.side..][..m.side * m.side];
    let (ox, oy) = (ix - m.c0, iy - m.c0);
    let (w, h) = (pm.width() as i32, pm.height() as i32);
    let a = (c.3.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    let data = pm.data_mut();
    for v in 0..m.side as i32 {
        let py = oy + v;
        if py < 0 || py >= h {
            continue;
        }
        for u in 0..m.side as i32 {
            let px = ox + u;
            if px < 0 || px >= w {
                continue;
            }
            let sa = (cov[v as usize * m.side + u as usize] as u32 * a + 127) / 255;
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
