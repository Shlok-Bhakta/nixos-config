// Drawing and layout for every surface. Surfaces are drawn whole whenever
// something they show changes (immediate mode); the expensive part, the dot
// bloom, is cached per widget look where it repeats.
pub mod anim;
pub mod chip;
pub mod dots;
pub mod draw;
pub mod flow;
pub mod pen;
pub mod text;

use draw::Rgba;
use text::{Style, Text};
pub use crate::gfx::Canvas;
use tiny_skia::{FillRule, Paint, PathBuilder, PixmapPaint, Rect, Stroke, Transform};

// ---- shapes --------------------------------------------------------------------

pub fn rrect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    let mut pb = PathBuilder::new();
    if r <= 0.0 {
        pb.push_rect(Rect::from_xywh(x, y, w, h)?);
        return pb.finish();
    }
    // Circular corners from cubic arcs.
    let k = 0.552_284_8 * r;
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

pub fn paint(c: Rgba) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(c.0, c.1, c.2, (c.3 * 255.0).round() as u8);
    p.anti_alias = true;
    p
}

pub fn rrect(cv: &mut Canvas, x: f32, y: f32, w: f32, h: f32, r: f32, c: Rgba) {
    let pm = match cv {
        Canvas::Cpu(pm) => pm,
        #[cfg(feature = "gpu")]
        Canvas::Gpu(l) => {
            if w > 0.0 && h > 0.0 {
                l.push(crate::gfx::list::Cmd::RRect([x, y, w, h, r.min(w / 2.0).min(h / 2.0).max(0.0)], c));
            }
            return;
        }
    };
    if let Some(p) = rrect_path(x, y, w, h, r) {
        pm.fill_path(&p, &paint(c), FillRule::Winding, Transform::identity(), None);
    }
}

/// A 1px border inside the rectangle, as QML's Rectangle border draws it.
pub fn rrect_border(cv: &mut Canvas, x: f32, y: f32, w: f32, h: f32, r: f32, c: Rgba) {
    let pm = match cv {
        Canvas::Cpu(pm) => pm,
        #[cfg(feature = "gpu")]
        Canvas::Gpu(l) => {
            if w > 1.0 && h > 1.0 {
                // The stroke's centre line: inset half a pixel.
                let r = (r - 0.5).max(0.0).min((w - 1.0) / 2.0).min((h - 1.0) / 2.0);
                l.push(crate::gfx::list::Cmd::Border([x + 0.5, y + 0.5, w - 1.0, h - 1.0, r], c));
            }
            return;
        }
    };
    if let Some(p) = rrect_path(x + 0.5, y + 0.5, w - 1.0, h - 1.0, (r - 0.5).max(0.0)) {
        let s = Stroke { width: 1.0, ..Default::default() };
        pm.stroke_path(&p, &paint(c), &s, Transform::identity(), None);
    }
}

pub fn fill(pm: &mut Canvas, x: f32, y: f32, w: f32, h: f32, c: Rgba) {
    draw::fill_rect(pm, x, y, w, h, c);
}

/// An image scaled to cover (w, h), clipped to a rounded rectangle.
pub fn image(pm: &mut Canvas, img: &crate::gfx::Pic, x: f32, y: f32, w: f32, h: f32, r: f32, opacity: f32) {
    let s = (w / img.width() as f32).max(h / img.height() as f32);
    let (iw, ih) = (img.width() as f32 * s, img.height() as f32 * s);
    let t = Transform::from_row(s, 0.0, 0.0, s, x + (w - iw) / 2.0, y + (h - ih) / 2.0);
    let pp = PixmapPaint { opacity, quality: tiny_skia::FilterQuality::Bicubic, ..Default::default() };
    pm.draw_image_clipped(img, &pp, t, (x, y, w, h, r));
}

// ---- panel layout kit ------------------------------------------------------------

/// Something clickable drawn this frame.
#[derive(Clone, Debug)]
pub struct Hit {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub id: String,
}

impl Hit {
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

/// A column being laid out top to bottom. Run once with no pixmap to measure,
/// then again to draw; the same code does both.
pub struct Ui<'a> {
    pub pm: Option<&'a mut Canvas>,
    pub text: &'a mut Text,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub spacing: f32,
    pub hits: Vec<Hit>,
    pub pointer: Option<(f32, f32)>,
    /// Hover fades and switch slides; without it values jump (measuring).
    pub anim: Option<&'a mut anim::Tweens>,
    pub now: std::time::Instant,
    first: bool,
}

impl<'a> Ui<'a> {
    pub fn new(pm: Option<&'a mut Canvas>, text: &'a mut Text, x: f32, y: f32, w: f32, pointer: Option<(f32, f32)>) -> Ui<'a> {
        Ui { pm, text, x, y, w, spacing: 10.0, hits: vec![], pointer, anim: None, now: std::time::Instant::now(), first: true }
    }

    /// The same as `ease`, for light and colour.
    pub fn soft(&mut self, key: &str, target: f32, ms: u64) -> f32 {
        let now = self.now;
        match self.anim.as_deref_mut() {
            Some(a) => a.soft(key, target, now, ms),
            None => target,
        }
    }
    /// `target` reached over `ms` on Hyprland's curve, kept under `key`.
    pub fn ease(&mut self, key: &str, target: f32, ms: u64) -> f32 {
        let now = self.now;
        match self.anim.as_deref_mut() {
            Some(a) => a.get(key, target, now, ms),
            None => target,
        }
    }

    /// Starts the next item: adds the spacing unless it is the first.
    pub fn next(&mut self, top_margin: f32) -> f32 {
        if !self.first {
            self.y += self.spacing;
        }
        self.first = false;
        self.y += top_margin;
        self.y
    }

    pub fn advance(&mut self, h: f32) {
        self.y += h;
    }

    pub fn hit(&mut self, x: f32, y: f32, w: f32, h: f32, id: impl Into<String>) {
        self.hits.push(Hit { x, y, w, h, id: id.into() });
    }

    pub fn hovered(&self, x: f32, y: f32, w: f32, h: f32) -> bool {
        self.pointer.map_or(false, |(px, py)| px >= x && px < x + w && py >= y && py < y + h)
    }

    /// Runs `f` on the pixmap when drawing.
    pub fn paint(&mut self, f: impl FnOnce(&mut Canvas, &mut Text)) {
        if let Some(pm) = self.pm.as_deref_mut() {
            f(pm, self.text);
        }
    }

    pub fn label(&mut self, x: f32, y: f32, s: &str, st: Style, max_w: Option<f32>) -> (f32, f32) {
        match self.pm.as_deref_mut() {
            Some(pm) => self.text.draw(pm, x, y, s, st, max_w),
            None => self.text.measure(s, st, max_w),
        }
    }

    pub fn measure(&mut self, s: &str, st: Style, max_w: Option<f32>) -> (f32, f32) {
        self.text.measure(s, st, max_w)
    }

    /// A switch at (x, y), 34 x 18: gold while on.
    pub fn toggle(&mut self, id: &str, x: f32, y: f32, on: bool) {
        use crate::panels::kit::{mix, DIM, FG, GOLD};
        // The knob slides over, overshooting a hair, and takes the colour as it goes.
        let k = self.ease(&format!("toggle:{id}"), if on { 1.0 } else { 0.0 }, 160);
        let c = mix(mix(DIM, FG, 0.25), GOLD, k);
        self.paint(|pm, _| {
            rrect(pm, x, y, 34.0, 18.0, 6.0, FG.a(0.08));
            rrect(pm, x + 2.0 + 16.0 * k, y + 2.0, 14.0, 14.0, 4.0, c);
        });
        self.hit(x - 6.0, y - 6.0, 46.0, 30.0, id);
    }
}
