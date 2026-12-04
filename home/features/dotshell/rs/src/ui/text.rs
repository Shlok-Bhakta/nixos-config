// Proportional text (the dropdowns' names and notes, notification bodies, the
// launcher), shaped and rasterised by cosmic-text, blended into a pixmap.
// Colour emoji come through as colour glyphs.
use super::draw::Rgba;
use cosmic_text::{Attrs, Buffer, Color, Ellipsize, Family, FontSystem, Metrics, Shaping, SwashCache, Weight, Wrap};
use tiny_skia::Pixmap;

pub const FONT: &str = "CaskaydiaCove Nerd Font";

pub struct Text {
    fs: FontSystem,
    cache: SwashCache,
}

#[derive(Clone, Copy)]
pub struct Style {
    pub size: f32,
    pub color: Rgba,
    pub bold: bool,
    /// Wrap to this many lines at most (1 = single line, elided).
    pub lines: usize,
    /// Line height in px; 0 = 1.3 x size.
    pub line: f32,
    /// Whole-pixel advances, as Qt lays text out with hinting on.
    pub snap: bool,
}

impl Style {
    pub fn new(size: f32, color: Rgba) -> Style {
        Style { size, color, bold: false, lines: 1, line: 0.0, snap: false }
    }
    pub fn lines(mut self, n: usize) -> Style {
        self.lines = n;
        self
    }
    /// Lines this tall, as Qt spaces them (the font's ascent + descent).
    pub fn line(mut self, px: f32) -> Style {
        self.line = px;
        self
    }
    pub fn snap(mut self) -> Style {
        self.snap = true;
        self
    }
    pub fn bold(mut self) -> Style {
        self.bold = true;
        self
    }
}

impl Default for Text {
    fn default() -> Self {
        let mut fs = FontSystem::new();
        // Extra font folders (colon-separated), e.g. for --shot on a machine
        // without the shell's fonts installed.
        if let Ok(dirs) = std::env::var("DOTSHELL_FONT_DIRS") {
            for d in dirs.split(':').filter(|d| !d.is_empty()) {
                fs.db_mut().load_fonts_dir(d);
            }
        }
        Text { fs, cache: SwashCache::new() }
    }
}

impl Text {
    fn buffer(&mut self, s: &str, st: Style, max_w: Option<f32>) -> Buffer {
        let line = if st.line > 0.0 { st.line } else { (st.size * 1.3).round() };
        let mut b = Buffer::new(&mut self.fs, Metrics::new(st.size, line));
        b.set_wrap(if st.lines > 1 { Wrap::WordOrGlyph } else { Wrap::None });
        b.set_ellipsize(if st.lines > 1 {
            Ellipsize::End(cosmic_text::EllipsizeHeightLimit::Lines(st.lines))
        } else {
            Ellipsize::End(cosmic_text::EllipsizeHeightLimit::Lines(1))
        });
        b.set_size(max_w, if st.lines > 0 { Some(line * st.lines as f32) } else { None });
        let mut attrs = Attrs::new().family(Family::Name(FONT)).weight(if st.bold { Weight::BOLD } else { Weight::NORMAL });
        if st.snap {
            // The font is monospaced, 1200/2048 em wide: spacing it out to the
            // whole pixel before wrapping keeps lines inside their width.
            let adv = st.size * 1200.0 / 2048.0;
            attrs = attrs.letter_spacing((adv.round() - adv) / st.size);
        }
        b.set_text(s, &attrs, Shaping::Advanced, None);
        b.shape_until_scroll(&mut self.fs, false);
        b
    }

    /// Width and height the text takes.
    pub fn measure(&mut self, s: &str, st: Style, max_w: Option<f32>) -> (f32, f32) {
        let b = self.buffer(s, st, max_w);
        let mut w: f32 = 0.0;
        let mut h: f32 = 0.0;
        for run in b.layout_runs() {
            w = w.max(run.line_w);
            h = run.line_top + run.line_height;
        }
        (w.ceil(), h.ceil())
    }

    /// Draws with its top-left at (x, y); returns the size drawn.
    pub fn draw(&mut self, pm: &mut Pixmap, x: f32, y: f32, s: &str, st: Style, max_w: Option<f32>) -> (f32, f32) {
        if s.is_empty() {
            return (0.0, 0.0);
        }
        let mut b = self.buffer(s, st, max_w);
        let (pw, ph) = (pm.width() as i32, pm.height() as i32);
        let data = pm.data_mut();
        let base = Color::rgba(st.color.0, st.color.1, st.color.2, (st.color.3 * 255.0) as u8);
        let (ox, oy) = (x.round() as i32, y.round() as i32);
        b.draw(&mut self.fs, &mut self.cache, base, |gx, gy, w, h, c| {
            let a = c.a() as u32;
            if a == 0 {
                return;
            }
            for yy in 0..h as i32 {
                for xx in 0..w as i32 {
                    let (px, py) = (ox + gx + xx, oy + gy + yy);
                    if px < 0 || py < 0 || px >= pw || py >= ph {
                        continue;
                    }
                    let i = ((py * pw + px) * 4) as usize;
                    // Source over, premultiplied destination.
                    let inv = 255 - a;
                    data[i] = ((c.r() as u32 * a + data[i] as u32 * inv) / 255) as u8;
                    data[i + 1] = ((c.g() as u32 * a + data[i + 1] as u32 * inv) / 255) as u8;
                    data[i + 2] = ((c.b() as u32 * a + data[i + 2] as u32 * inv) / 255) as u8;
                    data[i + 3] = (a + data[i + 3] as u32 * inv / 255) as u8;
                }
            }
        });
        let mut w: f32 = 0.0;
        let mut h: f32 = 0.0;
        for run in b.layout_runs() {
            w = w.max(run.line_w);
            h = run.line_top + run.line_height;
        }
        (w.ceil(), h.ceil())
    }
}
