// Where surfaces draw. A Canvas is either a tiny-skia pixmap (the CPU
// renderer, as dotshell always drew) or a list of commands the GPU renderer
// (gfx/gpu) plays back with Vulkan. Which one is decided once per process
// (DOTSHELL_RENDER=cpu|gpu); views and the ui kit draw the same calls into
// either. The CPU arm of every call is the code that was here before, so the
// CPU renderer's pixels do not change.
// A static musl binary can't dlopen, and the GPU renderer dlopens libvulkan
// and (through wayland-backend's client_system) libwayland-client.
#[cfg(all(feature = "gpu", target_env = "musl"))]
compile_error!("the GPU renderer needs dlopen (libwayland-client, libvulkan): build musl with --no-default-features");
#[cfg(feature = "gpu")]
pub mod damage;
#[cfg(feature = "gpu")]
pub mod gpu;
#[cfg(feature = "gpu")]
pub mod list;
#[cfg(feature = "gpu")]
pub mod probe;
#[cfg(feature = "gpu")]
pub mod vk;

use crate::ui::draw::Rgba;
use std::cell::Cell;
use tiny_skia::{FillRule, Path, Pixmap, PixmapPaint, Stroke, Transform};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[cfg_attr(not(feature = "gpu"), allow(dead_code))]
pub enum Backend {
    Cpu,
    Gpu,
}

thread_local! {
    static MODE: Cell<Backend> = const { Cell::new(Backend::Cpu) };
}

/// What new canvases are made of.
pub fn backend() -> Backend {
    MODE.with(|m| m.get())
}

#[cfg_attr(not(feature = "gpu"), allow(dead_code))]
pub fn set_backend(b: Backend) {
    MODE.with(|m| m.set(b));
}

/// The renderer DOTSHELL_RENDER asks for (gpu unless it says cpu, or the
/// build has no GPU renderer).
#[cfg_attr(not(feature = "gpu"), allow(dead_code))]
pub fn wanted() -> Backend {
    let v = std::env::var("DOTSHELL_RENDER").unwrap_or_default();
    if v.eq_ignore_ascii_case("cpu") || !cfg!(feature = "gpu") {
        Backend::Cpu
    } else {
        Backend::Gpu
    }
}

/// A finished picture: pixels that do not change any more, with a number of
/// their own, which is how the GPU's copy of them is found again.
#[derive(Clone)]
pub struct Pic {
    px: Pixmap,
    #[cfg(feature = "gpu")]
    key: u64,
}

impl Pic {
    pub fn new(px: Pixmap) -> Pic {
        #[cfg(feature = "gpu")]
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Pic {
            px,
            #[cfg(feature = "gpu")]
            key: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        }
    }

    /// It will not be drawn again: the GPU's copy of it goes. (They are kept
    /// until a large surface closes, which is long for a picture that is new
    /// with every frame.)
    pub fn forget(self) {
        #[cfg(feature = "gpu")]
        gpu::with(|g| g.forget(self.key));
    }

    #[cfg(all(test, feature = "gpu"))]
    pub fn into_inner(self) -> Pixmap {
        self.px
    }
}

impl std::ops::Deref for Pic {
    type Target = Pixmap;
    fn deref(&self) -> &Pixmap {
        &self.px
    }
}

/// What can be laid on a canvas as it is.
pub trait Picture {
    fn pixels(&self) -> &Pixmap;
    #[cfg(feature = "gpu")]
    fn key(&self) -> u64;
}

impl Picture for Pic {
    fn pixels(&self) -> &Pixmap {
        &self.px
    }
    #[cfg(feature = "gpu")]
    fn key(&self) -> u64 {
        self.key
    }
}

/// (For the lock's wallpaper, which stays: a picture that is let go of for
/// another has to be a `Pic`.)
impl Picture for Pixmap {
    fn pixels(&self) -> &Pixmap {
        self
    }
    #[cfg(feature = "gpu")]
    fn key(&self) -> u64 {
        list::sampled_key(self)
    }
}

pub enum Canvas {
    Cpu(Pixmap),
    #[cfg(feature = "gpu")]
    Gpu(list::List),
}

impl Canvas {
    /// A transparent canvas of the current backend.
    pub fn new(w: u32, h: u32) -> Option<Canvas> {
        match backend() {
            Backend::Cpu => Pixmap::new(w, h).map(Canvas::Cpu),
            #[cfg(feature = "gpu")]
            Backend::Gpu => (w > 0 && h > 0).then(|| Canvas::Gpu(list::List::new(w, h))),
            #[cfg(not(feature = "gpu"))]
            Backend::Gpu => Pixmap::new(w, h).map(Canvas::Cpu),
        }
    }

    pub fn width(&self) -> u32 {
        match self {
            Canvas::Cpu(p) => p.width(),
            #[cfg(feature = "gpu")]
            Canvas::Gpu(l) => l.w(),
        }
    }

    pub fn height(&self) -> u32 {
        match self {
            Canvas::Cpu(p) => p.height(),
            #[cfg(feature = "gpu")]
            Canvas::Gpu(l) => l.h(),
        }
    }

    /// The pixels, on the CPU renderer.
    pub fn pixmap(&self) -> Option<&Pixmap> {
        match self {
            Canvas::Cpu(p) => Some(p),
            #[cfg(feature = "gpu")]
            Canvas::Gpu(_) => None,
        }
    }

    pub fn pixmap_mut(&mut self) -> Option<&mut Pixmap> {
        match self {
            Canvas::Cpu(p) => Some(p),
            #[cfg(feature = "gpu")]
            Canvas::Gpu(_) => None,
        }
    }

    /// Everything transparent again.
    pub fn clear(&mut self) {
        match self {
            Canvas::Cpu(p) => p.fill(tiny_skia::Color::TRANSPARENT),
            #[cfg(feature = "gpu")]
            Canvas::Gpu(l) => l.clear(),
        }
    }

    /// Every pixel this colour (opaque fills: the lock's crust).
    pub fn fill(&mut self, c: Rgba) {
        match self {
            Canvas::Cpu(p) => p.fill(tiny_skia::Color::from_rgba8(c.0, c.1, c.2, (c.3 * 255.0).round() as u8)),
            #[cfg(feature = "gpu")]
            Canvas::Gpu(l) => {
                l.clear();
                l.push(list::Cmd::Fill(c));
            }
        }
    }

    /// An antialiased path, filled (nonzero).
    pub fn fill_path(&mut self, p: &Path, c: Rgba) {
        match self {
            Canvas::Cpu(pm) => pm.fill_path(p, &crate::ui::paint(c), FillRule::Winding, Transform::identity(), None),
            #[cfg(feature = "gpu")]
            Canvas::Gpu(l) => l.path(p, None, c),
        }
    }

    /// An antialiased path, stroked `width` wide.
    pub fn stroke_path(&mut self, p: &Path, c: Rgba, width: f32) {
        match self {
            Canvas::Cpu(pm) => {
                let s = Stroke { width, ..Default::default() };
                pm.stroke_path(p, &crate::ui::paint(c), &s, Transform::identity(), None)
            }
            #[cfg(feature = "gpu")]
            Canvas::Gpu(l) => l.path(p, Some(width), c),
        }
    }

    /// Another canvas laid on this one, as tiny-skia's draw_pixmap does it
    /// (offset in whole pixels, then the transform; opacity and filter from `pp`).
    pub fn draw_canvas(&mut self, x: i32, y: i32, src: &Canvas, pp: &PixmapPaint, t: Transform) {
        match (self, src) {
            (Canvas::Cpu(pm), Canvas::Cpu(s)) => pm.draw_pixmap(x, y, s.as_ref(), pp, t, None),
            #[cfg(feature = "gpu")]
            (Canvas::Gpu(l), Canvas::Gpu(s)) => l.layer(s, x, y, pp, t),
            #[cfg(feature = "gpu")]
            (Canvas::Gpu(l), Canvas::Cpu(s)) => l.image(s, x, y, pp, t, None),
            #[cfg(feature = "gpu")]
            (Canvas::Cpu(_), Canvas::Gpu(_)) => {}
        }
    }

    /// As draw_canvas at (0, 0), showing only what lands inside `clip`
    /// (x0, y0, x1, y1): a cached layer shown through a window that moves
    /// (the blind's hem, the bar's ruler opening), with no copy made.
    pub fn draw_canvas_clipped(&mut self, src: &Canvas, pp: &PixmapPaint, t: Transform, clip: [i32; 4]) {
        if clip[0] >= clip[2] || clip[1] >= clip[3] || pp.opacity <= 0.0 {
            return;
        }
        match (self, src) {
            (Canvas::Cpu(pm), Canvas::Cpu(s)) => {
                // A layer laid at whole pixels as it is: blended row by row
                // (several times quicker than tiny-skia's pattern pipeline,
                // and these are screen-sized).
                let whole = t.sx == 1.0 && t.sy == 1.0 && t.kx == 0.0 && t.ky == 0.0 && t.tx.fract() == 0.0 && t.ty.fract() == 0.0;
                if whole && pp.blend_mode == tiny_skia::BlendMode::SourceOver {
                    return over_rows(pm, s, t.tx as i32, t.ty as i32, clip, pp.opacity);
                }
                // What draw_pixmap does, over the clip rectangle instead of the whole source.
                let Some(rect) = tiny_skia::Rect::from_ltrb(clip[0] as f32, clip[1] as f32, clip[2] as f32, clip[3] as f32) else { return };
                let paint = tiny_skia::Paint {
                    shader: tiny_skia::Pattern::new(s.as_ref(), tiny_skia::SpreadMode::Pad, pp.quality, pp.opacity, t),
                    blend_mode: pp.blend_mode,
                    anti_alias: false,
                    ..Default::default()
                };
                pm.fill_rect(rect, &paint, Transform::identity(), None);
            }
            #[cfg(feature = "gpu")]
            (Canvas::Gpu(l), Canvas::Gpu(s)) => l.layer_clipped(s, 0, 0, pp, t, Some(clip)),
            #[cfg(feature = "gpu")]
            _ => {}
        }
    }

    /// A picture (decoded pixels: art, icons, the wallpaper) laid on.
    pub fn draw_image(&mut self, x: i32, y: i32, img: &impl Picture, pp: &PixmapPaint, t: Transform) {
        match self {
            Canvas::Cpu(pm) => pm.draw_pixmap(x, y, img.pixels().as_ref(), pp, t, None),
            #[cfg(feature = "gpu")]
            Canvas::Gpu(l) => l.image(img, x, y, pp, t, None),
        }
    }

    /// A picture clipped to a rounded rectangle (x, y, w, h, r).
    pub fn draw_image_clipped(&mut self, img: &impl Picture, pp: &PixmapPaint, t: Transform, clip: (f32, f32, f32, f32, f32)) {
        match self {
            Canvas::Cpu(pm) => {
                let (x, y, w, h, r) = clip;
                let mask = crate::ui::rrect_path(x, y, w, h, r).and_then(|p| {
                    let mut m = tiny_skia::Mask::new(pm.width(), pm.height())?;
                    m.fill_path(&p, FillRule::Winding, true, Transform::identity());
                    Some(m)
                });
                pm.draw_pixmap(0, 0, img.pixels().as_ref(), pp, t, mask.as_ref());
            }
            #[cfg(feature = "gpu")]
            Canvas::Gpu(l) => l.image(img, 0, 0, pp, t, Some(clip)),
        }
    }

    /// A picture as it is with its left top at (x, y), and of it what is in
    /// `part` of the canvas (left, top, right, bottom).
    pub fn draw_part(&mut self, img: &Pic, x: i32, y: i32, part: [i32; 4], opacity: f32) {
        if opacity <= 0.0 || part[0] >= part[2] || part[1] >= part[3] {
            return;
        }
        match self {
            Canvas::Cpu(pm) => over_rows(pm, img, x, y, part, opacity),
            #[cfg(feature = "gpu")]
            Canvas::Gpu(l) => {
                let pp = PixmapPaint { opacity, ..Default::default() };
                let [x0, y0, x1, y1] = part.map(|v| v as f32);
                l.image(img, 0, 0, &pp, Transform::from_translate(x as f32, y as f32), Some((x0, y0, x1 - x0, y1 - y0, 0.0)));
            }
        }
    }

    /// Becomes a copy of `src` (same size).
    pub fn copy_from(&mut self, src: &Canvas) {
        match (self, src) {
            (Canvas::Cpu(pm), Canvas::Cpu(s)) => pm.data_mut().copy_from_slice(s.data()),
            #[cfg(feature = "gpu")]
            (Canvas::Gpu(l), Canvas::Gpu(s)) => {
                l.clear();
                l.layer(s, 0, 0, &PixmapPaint::default(), Transform::identity());
            }
            #[cfg(feature = "gpu")]
            _ => {}
        }
    }

    /// A copy to draw more on (on the GPU: a new list that starts with this one).
    pub fn snapshot(&self) -> Canvas {
        match self {
            Canvas::Cpu(p) => Canvas::Cpu(p.clone()),
            #[cfg(feature = "gpu")]
            Canvas::Gpu(s) => {
                let mut l = list::List::new(s.w(), s.h());
                l.layer(s, 0, 0, &PixmapPaint::default(), Transform::identity());
                Canvas::Gpu(l)
            }
        }
    }

    /// `src` laid at (ox, oy) row by row, each row at its own opacity
    /// `reveal(row)`, sliding up by up to `slide` px as it appears.
    pub fn lay_rows(&mut self, src: &Canvas, ox: i32, oy: i32, reveal: &dyn Fn(f32) -> f32, slide: f32) {
        match (self, src) {
            (Canvas::Cpu(d), Canvas::Cpu(s)) => lay_rows_cpu(d, s, ox, oy, reveal, slide),
            #[cfg(feature = "gpu")]
            (Canvas::Gpu(l), Canvas::Gpu(s)) => {
                let rows = (0..s.h() as i32)
                    .filter_map(|r| {
                        let a = reveal(r as f32).clamp(0., 1.);
                        if a <= 0.004 {
                            return None;
                        }
                        let sr = r - ((1. - a) * slide).round() as i32;
                        (sr >= 0 && sr < s.h() as i32).then_some((sr, oy + r, (a * 256.) as u32 as f32 / 256.))
                    })
                    .collect();
                l.rows(s, ox, rows);
            }
            #[cfg(feature = "gpu")]
            _ => {}
        }
    }
}

fn lay_rows_cpu(dst: &mut Pixmap, src: &Pixmap, ox: i32, oy: i32, reveal: &dyn Fn(f32) -> f32, slide: f32) {
    let (dw, dh) = (dst.width() as i32, dst.height() as i32);
    let (sw, sh) = (src.width() as i32, src.height() as i32);
    let s = src.data();
    let d = dst.data_mut();
    for r in 0..sh {
        let a = reveal(r as f32).clamp(0., 1.);
        if a <= 0.004 {
            continue;
        }
        let sr = r - ((1. - a) * slide).round() as i32;
        let dr = oy + r;
        if sr < 0 || sr >= sh || dr < 0 || dr >= dh {
            continue;
        }
        let k = (a * 256.) as u32;
        for c in 0..sw {
            let dc = ox + c;
            if dc < 0 || dc >= dw {
                continue;
            }
            let si = ((sr * sw + c) * 4) as usize;
            let sa = (s[si + 3] as u32 * k) >> 8;
            if sa == 0 {
                continue;
            }
            let di = ((dr * dw + dc) * 4) as usize;
            for ch in 0..4 {
                let sv = (s[si + ch] as u32 * k) >> 8;
                d[di + ch] = (sv + (d[di + ch] as u32 * (255 - sa) + 127) / 255).min(255) as u8;
            }
        }
    }
}

/// `src` laid over `dst` at (dx, dy), source-over, inside `clip`, at
/// `opacity`: opaque pixels copied, clear ones skipped, the rest blended
/// (premultiplied).
fn over_rows(dst: &mut Pixmap, src: &Pixmap, dx: i32, dy: i32, clip: [i32; 4], opacity: f32) {
    let (dw, dh) = (dst.width() as i32, dst.height() as i32);
    let (sw, sh) = (src.width() as i32, src.height() as i32);
    let x0 = clip[0].max(0).max(dx);
    let y0 = clip[1].max(0).max(dy);
    let x1 = clip[2].min(dw).min(dx + sw);
    let y1 = clip[3].min(dh).min(dy + sh);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let n = (x1 - x0) as usize * 4;
    let sdata = src.data();
    let ddata = dst.data_mut();
    if opacity < 1.0 {
        // Faded (a crossfade, the ruler coming in): every pixel scaled, then over.
        let k = (opacity.max(0.0) * 256.0) as u32;
        if k == 0 {
            return;
        }
        for y in y0..y1 {
            let si = (((y - dy) * sw + (x0 - dx)) * 4) as usize;
            let di = ((y * dw + x0) * 4) as usize;
            for (s, d) in sdata[si..si + n].chunks_exact(4).zip(ddata[di..di + n].chunks_exact_mut(4)) {
                let sa = (s[3] as u32 * k) >> 8;
                if sa == 0 {
                    continue;
                }
                let keep = 255 - sa;
                for c in 0..4 {
                    d[c] = (((s[c] as u32 * k) >> 8) + (d[c] as u32 * keep + 127) / 255).min(255) as u8;
                }
            }
        }
        return;
    }
    for y in y0..y1 {
        let si = (((y - dy) * sw + (x0 - dx)) * 4) as usize;
        let di = ((y * dw + x0) * 4) as usize;
        let (srow, drow) = (&sdata[si..si + n], &mut ddata[di..di + n]);
        // Runs of opaque pixels go over in one copy.
        let mut i = 0;
        while i < n {
            let a = srow[i + 3];
            if a == 255 {
                let mut j = i + 4;
                while j < n && srow[j + 3] == 255 {
                    j += 4;
                }
                drow[i..j].copy_from_slice(&srow[i..j]);
                i = j;
                continue;
            }
            if a != 0 {
                let k = 255 - a as u32;
                for c in i..i + 4 {
                    drow[c] = (srow[c] as u32 + (drow[c] as u32 * k + 127) / 255) as u8;
                }
            }
            i += 4;
        }
    }
}
