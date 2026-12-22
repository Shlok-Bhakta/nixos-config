// What a GPU canvas holds: the drawing calls, recorded, for gpu.rs to play
// back. Recording is cheap and keeps the CPU's geometry decisions (pixel
// snapping, bloom regions, glyph placement) so the GPU draws the same thing.
use crate::ui::draw::Rgba;
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use tiny_skia::{Path, Pixmap, PixmapPaint, Transform};

static NEXT: AtomicU64 = AtomicU64::new(1);

/// The hasher for digests and cache keys. Every animated frame's commands
/// are hashed (the unchanged-frame check), and SipHash showed in profiles:
/// this is FxHash's multiply-rotate over 64-bit words, which is a bijection
/// in each word (one changed word always changes the hash), finished with
/// murmur3's mixer so every bit of the result depends on every input bit.
#[derive(Default, Clone, Copy)]
pub struct Quick(u64);

impl Quick {
    #[inline]
    fn add(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

impl Hasher for Quick {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut c = bytes.chunks_exact(8);
        for w in &mut c {
            self.add(u64::from_le_bytes(w.try_into().unwrap()));
        }
        let r = c.remainder();
        if !r.is_empty() {
            let mut w = [0u8; 8];
            w[..r.len()].copy_from_slice(r);
            self.add(u64::from_le_bytes(w) ^ (r.len() as u64) << 59);
        }
    }
    #[inline]
    fn write_u8(&mut self, v: u8) {
        self.add(v as u64)
    }
    #[inline]
    fn write_u16(&mut self, v: u16) {
        self.add(v as u64)
    }
    #[inline]
    fn write_u32(&mut self, v: u32) {
        self.add(v as u64)
    }
    #[inline]
    fn write_u64(&mut self, v: u64) {
        self.add(v)
    }
    #[inline]
    fn write_usize(&mut self, v: usize) {
        self.add(v as u64)
    }
    fn finish(&self) -> u64 {
        let mut h = self.0;
        h ^= h >> 33;
        h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
        h ^= h >> 33;
        h = h.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
        h ^ (h >> 33)
    }
}

fn next() -> u64 {
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// One canvas's commands. `id` stays with the canvas; `gen` changes with
/// every change, so (id, gen) names one picture (the texture cache's key).
#[derive(Clone)]
pub struct ListData {
    pub id: u64,
    pub gen: u64,
    pub w: u32,
    pub h: u32,
    pub cmds: Vec<Cmd>,
    /// Holds light that adds (halos): drawn straight onto another canvas it
    /// would add to what is there, so it always goes through a texture.
    pub additive: bool,
}

/// A coverage mask for a path, rasterised once by tiny-skia (exactly as the
/// CPU renderer covers it) and placed at (x, y).
pub struct MaskImg {
    pub key: u64,
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
}

/// A decoded picture. `data` is only carried until the GPU has it.
#[derive(Clone)]
pub struct Img {
    pub key: u64,
    pub w: u32,
    pub h: u32,
    pub data: Option<Rc<Pixmap>>,
}

/// One glyph, placed as cosmic-text places it for the CPU.
#[derive(Clone)]
pub struct Glyph {
    pub key: cosmic_text::CacheKey,
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    /// Straight RGB of a mask glyph (its alpha is the mask, as on the CPU).
    pub color: [u8; 3],
    /// An RGBA colour glyph (emoji) rather than a mask.
    pub colored: bool,
    /// The bitmap, when the atlas doesn't hold it yet.
    pub data: Option<Rc<[u8]>>,
}

#[derive(Clone)]
pub enum Cmd {
    /// Every pixel this colour.
    Fill(Rgba),
    /// Whole pixels, no antialiasing (x, y, w, h).
    Rect([i32; 4], Rgba),
    /// Antialiased rounded rectangle (x, y, w, h, r).
    RRect([f32; 5], Rgba),
    /// Its 1px border inside.
    Border([f32; 5], Rgba),
    Mask(Rc<MaskImg>, Rgba),
    /// Round dots of one size and colour: top-left corners.
    Dots(Rc<[(f32, f32)]>, f32, Rgba),
    /// `src` (drawn at ox, oy) blurred with sigma and laid over `k` times
    /// (fractions allowed: the last copy at the remainder).
    Bloom { src: Rc<ListData>, ox: i32, oy: i32, sigma: f32, k: f32 },
    /// An added Gaussian of light at (x, y).
    Halo { x: f32, y: f32, c: Rgba, k: f32, sigma: f32 },
    /// Disks (centre, radius, colour) with a linear 1px edge (phase.rs).
    Disks(Rc<[(f32, f32, f32, Rgba)]>),
    /// `clip`: only what lands inside (x0, y0, x1, y1), in this list's pixels.
    Layer { src: Rc<ListData>, x: i32, y: i32, t: [f32; 6], opacity: f32, smooth: bool, clip: Option<[i32; 4]> },
    Image { img: Img, x: i32, y: i32, t: [f32; 6], opacity: f32, smooth: bool, clip: Option<[f32; 5]> },
    /// Rows of `src` (source row, destination row, opacity) laid at x.
    Rows { src: Rc<ListData>, x: i32, rows: Rc<[(i32, i32, f32)]> },
    Glyphs(Rc<[Glyph]>),
}

pub struct List {
    pub d: Rc<ListData>,
}

fn tf(t: Transform) -> [f32; 6] {
    [t.sx, t.ky, t.kx, t.sy, t.tx, t.ty]
}

impl List {
    pub fn new(w: u32, h: u32) -> List {
        List { d: Rc::new(ListData { id: next(), gen: next(), w, h, cmds: vec![], additive: false }) }
    }

    pub fn w(&self) -> u32 {
        self.d.w
    }
    pub fn h(&self) -> u32 {
        self.d.h
    }

    fn data(&mut self) -> &mut ListData {
        let d = Rc::make_mut(&mut self.d);
        d.gen = next();
        d
    }

    pub fn clear(&mut self) {
        let d = self.data();
        d.cmds.clear();
        d.additive = false;
    }

    pub fn push(&mut self, c: Cmd) {
        let d = self.data();
        if matches!(c, Cmd::Halo { .. }) {
            d.additive = true;
        }
        d.cmds.push(c);
    }

    pub fn layer(&mut self, src: &List, x: i32, y: i32, pp: &PixmapPaint, t: Transform) {
        self.layer_clipped(src, x, y, pp, t, None);
    }

    /// As layer(), showing only what lands inside `clip` (x0, y0, x1, y1).
    pub fn layer_clipped(&mut self, src: &List, x: i32, y: i32, pp: &PixmapPaint, t: Transform, clip: Option<[i32; 4]>) {
        if pp.opacity <= 0.0 || src.d.cmds.is_empty() || clip.is_some_and(|c| c[0] >= c[2] || c[1] >= c[3]) {
            return;
        }
        let smooth = pp.quality != tiny_skia::FilterQuality::Nearest;
        self.push(Cmd::Layer { src: src.d.clone(), x, y, t: tf(t), opacity: pp.opacity, smooth, clip });
    }

    pub fn image(&mut self, img: &impl super::Picture, x: i32, y: i32, pp: &PixmapPaint, t: Transform, clip: Option<(f32, f32, f32, f32, f32)>) {
        if pp.opacity <= 0.0 {
            return;
        }
        let smooth = pp.quality != tiny_skia::FilterQuality::Nearest;
        let (key, img) = (img.key(), img.pixels());
        let data = (!super::gpu::has_image(key)).then(|| Rc::new(img.clone()));
        let img = Img { key, w: img.width(), h: img.height(), data };
        let clip = clip.map(|c| [c.0, c.1, c.2, c.3, c.4]);
        self.push(Cmd::Image { img, x, y, t: tf(t), opacity: pp.opacity, smooth, clip });
    }

    pub fn rows(&mut self, src: &List, x: i32, rows: Vec<(i32, i32, f32)>) {
        if rows.is_empty() {
            return;
        }
        self.push(Cmd::Rows { src: src.d.clone(), x, rows: rows.into() });
    }

    /// A path filled (stroke None) or stroked, as a mask tiny-skia covers.
    pub fn path(&mut self, p: &Path, stroke: Option<f32>, c: Rgba) {
        if let Some(m) = path_mask(p, stroke) {
            self.push(Cmd::Mask(m, c));
        }
    }

    /// What this list draws, as a number: an unchanged frame is not sent.
    pub fn digest(&self) -> u64 {
        digest(&self.d)
    }
}

/// What a list draws, as a number.
pub fn digest(d: &ListData) -> u64 {
    let mut h = Quick::default();
    (d.w, d.h).hash(&mut h);
    for c in &d.cmds {
        hash_cmd(c, &mut h);
    }
    h.finish()
}

fn hf(h: &mut impl Hasher, v: &[f32]) {
    for f in v {
        f.to_bits().hash(h);
    }
}

fn hc(h: &mut impl Hasher, c: Rgba) {
    (c.0, c.1, c.2, c.3.to_bits()).hash(h);
}

fn hash_cmd(c: &Cmd, h: &mut impl Hasher) {
    std::mem::discriminant(c).hash(h);
    match c {
        Cmd::Fill(c) => hc(h, *c),
        Cmd::Rect(r, c) => {
            r.hash(h);
            hc(h, *c)
        }
        Cmd::RRect(r, c) | Cmd::Border(r, c) => {
            hf(h, r);
            hc(h, *c)
        }
        Cmd::Mask(m, c) => {
            (m.key, m.x, m.y).hash(h);
            hc(h, *c)
        }
        Cmd::Dots(cells, s, c) => {
            for p in cells.iter() {
                hf(h, &[p.0, p.1]);
            }
            hf(h, &[*s]);
            hc(h, *c)
        }
        Cmd::Bloom { src, ox, oy, sigma, k } => {
            (src.id, src.gen, ox, oy).hash(h);
            hf(h, &[*sigma, *k])
        }
        Cmd::Halo { x, y, c, k, sigma } => {
            hf(h, &[*x, *y, *k, *sigma]);
            hc(h, *c)
        }
        Cmd::Disks(d) => {
            for p in d.iter() {
                hf(h, &[p.0, p.1, p.2]);
                hc(h, p.3);
            }
        }
        Cmd::Layer { src, x, y, t, opacity, smooth, clip } => {
            (src.id, src.gen, x, y, smooth, clip).hash(h);
            hf(h, t);
            hf(h, &[*opacity])
        }
        Cmd::Image { img, x, y, t, opacity, smooth, clip } => {
            (img.key, x, y, smooth).hash(h);
            hf(h, t);
            hf(h, &[*opacity]);
            if let Some(c) = clip {
                hf(h, c);
            }
        }
        Cmd::Rows { src, x, rows } => {
            (src.id, src.gen, x).hash(h);
            for r in rows.iter() {
                (r.0, r.1, r.2.to_bits()).hash(h);
            }
        }
        Cmd::Glyphs(g) => {
            for g in g.iter() {
                (g.key, g.x, g.y, g.color).hash(h);
            }
        }
    }
}

/// The key of pixels that have no number of their own (`Pic` has): where they
/// live, their size and a sample of them. Good for one that stays, like the
/// lock's wallpaper; where pictures come and go, a new one in the place of
/// another can look the same to it.
pub fn sampled_key(p: &Pixmap) -> u64 {
    let mut h = Quick::default();
    (p.data().as_ptr() as usize, p.width(), p.height()).hash(&mut h);
    let d = p.data();
    let step = (d.len() / 4 / 97).max(1) * 4;
    let mut i = 0;
    while i + 4 <= d.len() {
        d[i..i + 4].hash(&mut h);
        i += step;
    }
    h.finish()
}

thread_local! {
    static MASKS: RefCell<HashMap<u64, Rc<MaskImg>>> = RefCell::new(HashMap::new());
}

fn path_mask(p: &Path, stroke: Option<f32>) -> Option<Rc<MaskImg>> {
    let mut h = Quick::default();
    for pt in p.points() {
        hf(&mut h, &[pt.x, pt.y]);
    }
    for v in p.verbs() {
        (*v as u8).hash(&mut h);
    }
    stroke.map(f32::to_bits).hash(&mut h);
    let key = h.finish();
    if let Some(m) = MASKS.with(|m| m.borrow().get(&key).cloned()) {
        return Some(m);
    }
    let b = p.bounds();
    let pad = stroke.unwrap_or(0.0) / 2.0 + 2.0;
    let (x0, y0) = ((b.left() - pad).floor() as i32, (b.top() - pad).floor() as i32);
    let (x1, y1) = ((b.right() + pad).ceil() as i32, (b.bottom() + pad).ceil() as i32);
    let (w, h) = ((x1 - x0).max(1) as u32, (y1 - y0).max(1) as u32);
    // Drawn in white by the same calls the CPU makes; the alpha is the coverage.
    let mut pm = Pixmap::new(w, h)?;
    let t = Transform::from_translate(-x0 as f32, -y0 as f32);
    let paint = crate::ui::paint(Rgba(255, 255, 255, 1.0));
    match stroke {
        None => pm.fill_path(p, &paint, tiny_skia::FillRule::Winding, t, None),
        Some(width) => pm.stroke_path(p, &paint, &tiny_skia::Stroke { width, ..Default::default() }, t, None),
    }
    let data = pm.data().chunks_exact(4).map(|px| px[3]).collect();
    let m = Rc::new(MaskImg { key, x: x0, y: y0, w, h, data });
    MASKS.with(|ms| {
        let mut ms = ms.borrow_mut();
        if ms.len() > 128 {
            ms.clear();
        }
        ms.insert(key, m.clone());
    });
    Some(m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx::Pic;

    #[test]
    fn a_picture_in_the_place_of_another_is_not_taken_for_it() {
        let pp = PixmapPaint::default();
        let frame = |p: &Pic| {
            let mut l = List::new(240, 150);
            l.image(p, 0, 0, &pp, Transform::identity(), None);
            l.digest()
        };
        let a = Pic::new(Pixmap::new(240, 150).unwrap());
        let (at, was) = (a.data().as_ptr(), frame(&a));
        // The same one, drawn again or handed on, is the same.
        assert_eq!(was, frame(&a));
        assert_eq!(was, frame(&a.clone()));
        // One dot apart, and where the first was (the pixels are moved, so
        // that this does not hang on what the allocator does).
        let mut px = a.into_inner();
        px.data_mut()[4 * 1001] = 9;
        let b = Pic::new(px);
        assert_eq!(at, b.data().as_ptr());
        assert_ne!(was, frame(&b));
    }
}
