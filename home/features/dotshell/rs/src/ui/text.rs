// Proportional text (the dropdowns' names and notes, notification bodies, the
// launcher), shaped and rasterised by cosmic-text, blended into a pixmap.
// Colour emoji come through as colour glyphs.
use super::draw::Rgba;
use cosmic_text::{Attrs, Buffer, Color, Ellipsize, Family, FontSystem, Metrics, Shaping, SwashCache, Weight, Wrap};
use crate::gfx::Canvas;
#[cfg(feature = "gpu")]
use std::rc::Rc;

pub const FONT: &str = "CaskaydiaCove Nerd Font";

struct Set {
    fs: FontSystem,
    cache: SwashCache,
    /// Shaped layouts by text and style: shaping is most of a label's cost,
    /// and the same labels come back frame after frame.
    layouts: std::collections::HashMap<LayoutKey, Buffer>,
}

/// What shaping depends on (colour is applied when drawing, so it is not here).
#[derive(Clone, PartialEq, Eq, Hash)]
struct LayoutKey {
    text: String,
    size: u32,
    bold: bool,
    phase: bool,
    lines: usize,
    line: u32,
    snap: bool,
    center: bool,
    max_w: Option<u32>,
}

impl LayoutKey {
    fn new(s: &str, st: Style, max_w: Option<f32>) -> LayoutKey {
        LayoutKey { text: s.to_string(), size: st.size.to_bits(), bold: st.bold, phase: st.phase, lines: st.lines, line: st.line.to_bits(), snap: st.snap, center: st.center, max_w: max_w.map(f32::to_bits) }
    }
}

#[derive(Clone, Copy)]
pub struct Style {
    pub size: f32,
    pub color: Rgba,
    pub bold: bool,
    phase: bool,
    /// Wrap to this many lines at most (1 = single line, elided).
    pub lines: usize,
    /// Line height in px; 0 = 1.3 x size.
    pub line: f32,
    /// Whole-pixel advances, as Qt lays text out with hinting on (default).
    pub snap: bool,
    /// Each line centred in the width given (Text.AlignHCenter).
    pub center: bool,
}

impl Style {
    pub fn new(size: f32, color: Rgba) -> Style {
        Style { size, color, bold: false, phase: false, lines: 1, line: 0.0, snap: true, center: false }
    }
    pub fn phase(mut self, bold: bool) -> Self {
        self.phase = true;
        self.snap = false;
        self.bold = bold;
        self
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
    pub fn center(mut self) -> Style {
        self.center = true;
        self
    }
}

/// The fonts, and what has been laid out in them. Read when first written
/// with: one that is only a placeholder (`mem::take`) costs nothing.
#[derive(Default)]
pub struct Text(Option<Box<Set>>);

impl Text {
    fn set(&mut self) -> &mut Set {
        self.0.get_or_insert_with(Default::default)
    }
    /// The fonts read ahead (some 30 ms, once), so that what is opened first
    /// does not wait for them.
    pub fn warm(&mut self) {
        if self.0.is_none() {
            self.measure("Ag 0", Style::new(17.0, Rgba(0, 0, 0, 1.0)), None);
        }
    }
    pub fn measure(&mut self, s: &str, st: Style, max_w: Option<f32>) -> (f32, f32) {
        self.set().measure(s, st, max_w)
    }
    pub fn line_start(&mut self, s: &str, st: Style, max_w: Option<f32>, n: usize) -> Option<usize> {
        self.set().line_start(s, st, max_w, n)
    }
    pub fn rows(&mut self, s: &str, st: Style, max_w: Option<f32>) -> Vec<Row> {
        self.set().rows(s, st, max_w)
    }
    pub fn draw(&mut self, pm: &mut Canvas, x: f32, y: f32, s: &str, st: Style, max_w: Option<f32>) -> (f32, f32) {
        self.set().draw(pm, x, y, s, st, max_w)
    }
    pub fn spans(&mut self, pm: Option<&mut Canvas>, x: f32, y: f32, spans: &[Span], size: f32, max_w: Option<f32>) -> (f32, f32) {
        self.set().spans(pm, x, y, spans, size, max_w)
    }
    #[allow(clippy::too_many_arguments)]
    pub fn block(&mut self, pm: Option<&mut Canvas>, x: f32, y: f32, s: &str, st: Style, w: f32, h: f32, leading: f32, lines: usize, center: bool, anywhere: bool) -> (f32, f32) {
        self.set().block(pm, x, y, s, st, w, h, leading, lines, center, anywhere)
    }
    pub fn emoji(&mut self, pm: Option<&mut Canvas>, x: f32, y: f32, s: &str, size: f32) -> (f32, f32) {
        self.set().emoji(pm, x, y, s, size)
    }
}

impl Default for Set {
    fn default() -> Self {
        let mut fs = FontSystem::new();
        fs.db_mut().load_font_data(include_bytes!("../../assets/SpaceGrotesk-Medium.ttf").to_vec());
        fs.db_mut().load_font_data(include_bytes!("../../assets/SpaceGrotesk-SemiBold.ttf").to_vec());
        // Extra font folders (colon-separated), e.g. for --shot on a machine
        // without the shell's fonts installed.
        if let Ok(dirs) = std::env::var("DOTSHELL_FONT_DIRS") {
            for d in dirs.split(':').filter(|d| !d.is_empty()) {
                fs.db_mut().load_fonts_dir(d);
            }
        }
        Set { fs, cache: SwashCache::new(), layouts: Default::default() }
    }
}

impl Set {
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
        if st.phase {
            attrs = Attrs::new().family(Family::Name("Space Grotesk")).weight(if st.bold { Weight::SEMIBOLD } else { Weight::MEDIUM });
        }
        if st.snap {
            // The font is monospaced, 1200/2048 em wide: spacing it out to the
            // whole pixel before wrapping keeps lines inside their width.
            let adv = st.size * 1200.0 / 2048.0;
            attrs = attrs.letter_spacing((adv.round() - adv) / st.size);
        }
        b.set_text(s, &attrs, Shaping::Advanced, if st.center { Some(cosmic_text::Align::Center) } else { None });
        b.shape_until_scroll(&mut self.fs, false);
        b
    }

    /// The shaped layout for this text, from the cache when it has been seen.
    fn layout(&mut self, s: &str, st: Style, max_w: Option<f32>) -> LayoutKey {
        let key = LayoutKey::new(s, st, max_w);
        if !self.layouts.contains_key(&key) {
            if self.layouts.len() > 600 {
                self.layouts.clear();
            }
            let b = self.buffer(s, st, max_w);
            self.layouts.insert(key.clone(), b);
        }
        key
    }

    /// Width and height the text takes.
    pub fn measure(&mut self, s: &str, st: Style, max_w: Option<f32>) -> (f32, f32) {
        let key = self.layout(s, st, max_w);
        let b = &self.layouts[&key];
        let mut w: f32 = 0.0;
        let mut h: f32 = 0.0;
        for run in b.layout_runs() {
            w = w.max(run.line_w);
            h = run.line_top + run.line_height;
        }
        (w.ceil(), h.ceil())
    }

    /// Where in `s` its nth line (from 0) starts once wrapped, if it has one.
    pub fn line_start(&mut self, s: &str, st: Style, max_w: Option<f32>, n: usize) -> Option<usize> {
        let key = self.layout(s, st, max_w);
        let run = self.layouts[&key].layout_runs().nth(n)?;
        let before: usize = s.split('\n').take(run.line_i).map(|l| l.len() + 1).sum();
        Some(before + run.glyphs.iter().map(|g| g.start).min().unwrap_or(0))
    }

    /// The lines `s` is laid out in, with where in them each letter is.
    /// (There is always one, if only for the caret.)
    pub fn rows(&mut self, s: &str, st: Style, max_w: Option<f32>) -> Vec<Row> {
        let key = self.layout(s, st, max_w);
        let starts: Vec<usize> = std::iter::once(0).chain(s.match_indices('\n').map(|(i, _)| i + 1)).collect();
        let line = if st.line > 0.0 { st.line } else { (st.size * 1.3).round() };
        let mut rows: Vec<Row> = vec![];
        for run in self.layouts[&key].layout_runs() {
            let base = starts.get(run.line_i).copied().unwrap_or(s.len());
            let mut stops: Vec<(usize, f32)> = run.glyphs.iter().map(|g| (base + g.start, g.x)).collect();
            stops.dedup_by_key(|s| s.0);
            stops.push(run.glyphs.last().map_or((base, 0.0), |g| (base + g.end, g.x + g.w)));
            rows.push(Row { top: run.line_top, h: run.line_height, stops });
        }
        if rows.is_empty() || (s.ends_with('\n') && rows.last().is_some_and(|r| r.stops[0].0 != s.len())) {
            rows.push(Row { top: rows.last().map_or(0.0, |r| r.top + r.h), h: line, stops: vec![(s.len(), 0.0)] });
        }
        rows
    }

    /// Draws with its top-left at (x, y); returns the size drawn.
    pub fn draw(&mut self, pm: &mut Canvas, x: f32, y: f32, s: &str, st: Style, max_w: Option<f32>) -> (f32, f32) {
        if s.is_empty() {
            return (0.0, 0.0);
        }
        let key = self.layout(s, st, max_w);
        let b = self.layouts.get_mut(&key).unwrap();
        lay_glyphs(&mut self.fs, &mut self.cache, b, pm, x, y, st.color);
        let mut w: f32 = 0.0;
        let mut h: f32 = 0.0;
        for run in b.layout_runs() {
            w = w.max(run.line_w);
            h = run.line_top + run.line_height;
        }
        (w.ceil(), h.ceil())
    }
}

/// A line as it is laid out: where the letters are, and where the last ends.
pub struct Row {
    pub top: f32,
    pub h: f32,
    /// (Its place in the text, how far in it is.) Never empty.
    pub stops: Vec<(usize, f32)>,
}

impl Row {
    pub fn x(&self, at: usize) -> f32 {
        self.stops.iter().rev().find(|s| s.0 <= at).map_or(0.0, |s| s.1)
    }
}

/// On which row the caret at `at` is, and how far in. (Where a line was
/// wrapped, on the next.)
pub fn caret(rows: &[Row], at: usize) -> (usize, f32) {
    let r = rows.iter().rposition(|r| r.stops[0].0 <= at).unwrap_or(0);
    (r, rows[r].x(at))
}

/// The place in the text nearest to a point.
pub fn index(rows: &[Row], x: f32, y: f32) -> usize {
    let r = rows.iter().position(|r| y < r.top + r.h).unwrap_or(rows.len() - 1);
    // (The end of a wrapped line is already the beginning of the next.)
    let n = rows[r].stops.len();
    let wrapped = n > 1 && rows.get(r + 1).is_some_and(|next| next.stops[0].0 <= rows[r].stops[n - 1].0);
    let stops = &rows[r].stops[..if wrapped { n - 1 } else { n }];
    stops.iter().min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs())).map_or(0, |s| s.0)
}

/// A shaped buffer's glyphs onto the canvas, top-left at (x, y) rounded.
fn lay_glyphs(fs: &mut FontSystem, cache: &mut SwashCache, b: &mut Buffer, cv: &mut Canvas, x: f32, y: f32, color: Rgba) {
    let base = Color::rgba(color.0, color.1, color.2, (color.3 * 255.0) as u8);
    let (ox, oy) = (x.round() as i32, y.round() as i32);
    let pm = match cv {
        Canvas::Cpu(pm) => pm,
        #[cfg(feature = "gpu")]
        Canvas::Gpu(l) => {
            // Where Buffer::draw puts each glyph's bitmap; the GPU draws the
            // same bitmaps from its atlas.
            let mut out = vec![];
            for run in b.layout_runs() {
                for glyph in run.glyphs {
                    let pg = glyph.physical((0., run.line_y), 1.0);
                    let c = glyph.color_opt.unwrap_or(base);
                    let Some(img) = cache.get_image(fs, pg.cache_key) else { continue };
                    let colored = match img.content {
                        cosmic_text::SwashContent::Mask => false,
                        cosmic_text::SwashContent::Color => true,
                        // Buffer::draw skips these too.
                        cosmic_text::SwashContent::SubpixelMask => continue,
                    };
                    let (w, h) = (img.placement.width, img.placement.height);
                    if w == 0 || h == 0 {
                        continue;
                    }
                    // The bitmap goes along (small): the atlas may have been
                    // started over by the time a cached list is drawn again.
                    let data = Some(Rc::from(img.data.as_slice()));
                    out.push(crate::gfx::list::Glyph {
                        key: pg.cache_key,
                        x: ox + pg.x + img.placement.left,
                        y: oy + pg.y - img.placement.top,
                        w,
                        h,
                        color: [c.r(), c.g(), c.b()],
                        colored,
                        data,
                    });
                }
            }
            if !out.is_empty() {
                l.push(crate::gfx::list::Cmd::Glyphs(out.into()));
            }
            return;
        }
    };
    let (pw, ph) = (pm.width() as i32, pm.height() as i32);
    let data = pm.data_mut();
    b.draw(fs, cache, base, |gx, gy, w, h, c| {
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
}

// ---- the launcher's text: coloured runs, wrapped blocks ---------------------------

/// A run of text in its own colour and weight.
pub struct Span<'a> {
    pub text: &'a str,
    pub color: Rgba,
    pub bold: bool,
}

impl Set {
    fn blend(&mut self, b: &mut Buffer, pm: &mut Canvas, x: f32, y: f32, color: Rgba) {
        lay_glyphs(&mut self.fs, &mut self.cache, b, pm, x, y, color);
    }

    fn extent(b: &Buffer) -> (f32, f32) {
        let (mut w, mut h): (f32, f32) = (0.0, 0.0);
        for run in b.layout_runs() {
            w = w.max(run.line_w);
            h = run.line_top + run.line_height;
        }
        (w.ceil(), h.ceil())
    }

    /// Coloured runs on one line, elided at `max_w`. Measures only without a pixmap.
    pub fn spans(&mut self, pm: Option<&mut Canvas>, x: f32, y: f32, spans: &[Span], size: f32, max_w: Option<f32>) -> (f32, f32) {
        let line = (size * 1.3).round();
        let mut b = Buffer::new(&mut self.fs, Metrics::new(size, line));
        b.set_wrap(Wrap::None);
        b.set_ellipsize(Ellipsize::End(cosmic_text::EllipsizeHeightLimit::Lines(1)));
        b.set_size(max_w, Some(line));
        let attrs = Attrs::new().family(Family::Name(FONT));
        let runs = spans.iter().map(|s| {
            let a = attrs.clone().color(Color::rgba(s.color.0, s.color.1, s.color.2, (s.color.3 * 255.0) as u8)).weight(if s.bold { Weight::BOLD } else { Weight::NORMAL });
            (s.text, a)
        });
        b.set_rich_text(runs, &attrs, Shaping::Advanced, None);
        b.shape_until_scroll(&mut self.fs, false);
        if let Some(pm) = pm {
            let c = spans.first().map_or(Rgba(255, 255, 255, 1.0), |s| s.color);
            self.blend(&mut b, pm, x, y, c);
        }
        Self::extent(&b)
    }

    /// Text wrapped into `w` (at any character when `anywhere`), each line
    /// `leading` times the usual height, at most `lines` lines (0: as many as
    /// fit in `h`), the last elided; centred lines when `center`.
    #[allow(clippy::too_many_arguments)]
    pub fn block(&mut self, pm: Option<&mut Canvas>, x: f32, y: f32, s: &str, st: Style, w: f32, h: f32, leading: f32, lines: usize, center: bool, anywhere: bool) -> (f32, f32) {
        // Qt's natural line for the font is about 1.16 of its size.
        let line = (st.size * 1.16 * leading).round();
        let mut b = Buffer::new(&mut self.fs, Metrics::new(st.size, line));
        b.set_wrap(if anywhere { Wrap::Glyph } else { Wrap::WordOrGlyph });
        let n = if lines > 0 { lines } else { ((h / line).floor() as usize).max(1) };
        b.set_ellipsize(Ellipsize::End(cosmic_text::EllipsizeHeightLimit::Lines(n)));
        b.set_size(Some(w), Some(line * n as f32));
        let attrs = Attrs::new().family(Family::Name(FONT));
        b.set_text(s, &attrs, Shaping::Advanced, if center { Some(cosmic_text::Align::Center) } else { None });
        b.shape_until_scroll(&mut self.fs, false);
        if let Some(pm) = pm {
            self.blend(&mut b, pm, x, y, st.color);
        }
        Self::extent(&b)
    }

    /// An emoji at `size`, in the colour emoji font as Qt picks it for a
    /// Text with no family. Measures only without a pixmap.
    pub fn emoji(&mut self, pm: Option<&mut Canvas>, x: f32, y: f32, s: &str, size: f32) -> (f32, f32) {
        // Qt sizes the bitmap strike by its ppem (109 of its 128 rows).
        let line = size.round();
        let mut b = Buffer::new(&mut self.fs, Metrics::new(size * 109.0 / 128.0, line));
        b.set_wrap(Wrap::None);
        b.set_size(None, Some(line));
        b.set_text(s, &Attrs::new().family(Family::Name("Noto Color Emoji")), Shaping::Advanced, None);
        b.shape_until_scroll(&mut self.fs, false);
        if let Some(pm) = pm {
            self.blend(&mut b, pm, x, y, Rgba(205, 214, 244, 1.0));
        }
        Self::extent(&b)
    }
}
