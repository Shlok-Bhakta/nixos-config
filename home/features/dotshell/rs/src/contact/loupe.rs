// The Loupe: what a photographer looks at a contact print through.
// `dotshell msg pick` freezes the screens as a screenshot does, without the
// lattice; round the pointer the screen's own pixels are large enough to
// tell apart, and under them is what colour the one in the middle has. A
// click copies that ("#cba6f7"), and it runs out over all of the others.
//
// What is seen comes from the picture the compositor gave (capture.rs), not
// from what is shown of it: no lattice, scale or blend is in a colour.
use super::Rect;
use crate::gfx::{Canvas, Pic};
use crate::theme::*;
use crate::ui::draw::Rgba;
use crate::ui::flow::{Curve, Glide};
use crate::ui::text::{Style, Text};
use crate::ui::{rrect, rrect_border};
use crate::view::out_cubic;
use std::time::Instant;
use tiny_skia::{FilterQuality, Pixmap, PixmapPaint, Transform};

/// So many pixels to each side of the one in the middle.
pub const FAR: i32 = 6;
pub const SIDE: i32 = 2 * FAR + 1;
/// How large one of them is, and the round glass they are seen in.
const PIXEL: f32 = 12.0;
const GLASS: f32 = 74.0;
/// The ring round it, in the colour.
const RING: f32 = 7.0;
/// The colour runs out from the middle, so many ms to a pixel; and all goes.
const RUNS: f32 = 15.0;
pub const LEAVES: (u64, u64) = (190, 110);
/// The pointer rests on a colour that has a name.
const RESTS: u64 = 110;

const MOCHA: [(&str, u32); 26] = [
    ("Rosewater", 0xf5e0dc),
    ("Flamingo", 0xf2cdcd),
    ("Pink", 0xf5c2e7),
    ("Mauve", 0xcba6f7),
    ("Red", 0xf38ba8),
    ("Maroon", 0xeba0ac),
    ("Peach", 0xfab387),
    ("Yellow", 0xf9e2af),
    ("Green", 0xa6e3a1),
    ("Teal", 0x94e2d5),
    ("Sky", 0x89dceb),
    ("Sapphire", 0x74c7ec),
    ("Blue", 0x89b4fa),
    ("Lavender", 0xb4befe),
    ("Text", 0xcdd6f4),
    ("Subtext 1", 0xbac2de),
    ("Subtext 0", 0xa6adc8),
    ("Overlay 2", 0x9399b2),
    ("Overlay 1", 0x7f849c),
    ("Overlay 0", 0x6c7086),
    ("Surface 2", 0x585b70),
    ("Surface 1", 0x45475a),
    ("Surface 0", 0x313244),
    ("Base", 0x1e1e2e),
    ("Mantle", 0x181825),
    ("Crust", 0x11111b),
];

pub type Colour = [u8; 3];

pub fn hex(c: Colour) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

/// A text that is a colour and no more: "#cba6f7", as it is copied here.
pub fn parse(s: &str) -> Option<Colour> {
    let h = s.trim().strip_prefix('#').filter(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let [_, r, g, b] = u32::from_str_radix(h, 16).ok()?.to_be_bytes();
    Some([r, g, b])
}

/// A place in a colour: how the clipboard's history shows one.
pub fn field(cv: &mut Canvas, [l, t, r, b]: Rect, c: Colour) {
    rrect(cv, l, t, r - l, b - t, 5.0, ink(c));
    // (A dark one is no hole.)
    if c.iter().all(|v| *v < 0x38) {
        rrect_border(cv, l, t, r - l, b - t, 5.0, SURFACE2);
    }
}

/// What Mocha calls it, if it is one of hers.
pub fn name(c: Colour) -> Option<&'static str> {
    let v = u32::from_be_bytes([0, c[0], c[1], c[2]]);
    MOCHA.iter().find(|m| m.1 == v).map(|m| m.0)
}

/// As a style sheet has it: hue, and how much of the colour and of light.
pub fn hsl(c: Colour) -> (u32, u32, u32) {
    let [r, g, b] = c.map(|v| v as f32 / 255.0);
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    let (light, span) = ((most + least) / 2.0, most - least);
    if span == 0.0 {
        return (0, 0, (light * 100.0).round() as u32);
    }
    let hue = match most {
        m if m == r => ((g - b) / span).rem_euclid(6.0),
        m if m == g => (b - r) / span + 2.0,
        _ => (r - g) / span + 4.0,
    };
    let full = span / (1.0 - (2.0 * light - 1.0).abs());
    ((hue * 60.0).round() as u32 % 360, (full * 100.0).round() as u32, (light * 100.0).round() as u32)
}

/// What can be read on it: dark or light.
pub fn on(c: Colour) -> Rgba {
    let [r, g, b] = c.map(|v| (v as f32 / 255.0).powf(2.2));
    if 0.2126 * r + 0.7152 * g + 0.0722 * b > 0.18 { CRUST } else { TEXT }
}

pub fn ink(c: Colour) -> Rgba {
    Rgba(c[0], c[1], c[2], 1.0)
}

#[derive(Default)]
pub struct Loupe {
    /// The screen, and the pixel of it that is in the middle.
    pub at: Option<(String, (u32, u32))>,
    /// Those round it, row by row. None: the screen has ended.
    pub cells: Vec<Option<Colour>>,
    called: Option<(&'static str, Glide)>,
    /// Where the pointer was as an arrow moved it: a click's tremble does
    /// not take it back there.
    pub stepped: Option<(f32, f32)>,
    /// It is this one.
    pub taken: Option<(Colour, Instant)>,
}

impl Loupe {
    /// What to cut out of a screen `px` large to see round `at`.
    pub fn patch(at: (u32, u32), px: (u32, u32)) -> [u32; 4] {
        let one = |v: u32, n: u32| {
            let from = v.saturating_sub(FAR as u32);
            (from, (v + FAR as u32 + 1).min(n) - from)
        };
        let ((x, w), (y, h)) = (one(at.0, px.0), one(at.1, px.1));
        [x, y, w, h]
    }

    /// `rgba` is what `patch` said.
    pub fn sees(&mut self, at: (u32, u32), patch: [u32; 4], rgba: &[u8], now: Instant) {
        let [x, y, w, h] = patch.map(|v| v as i32);
        self.cells = (0..SIDE * SIDE)
            .map(|i| {
                let (u, v) = (at.0 as i32 + i % SIDE - FAR - x, at.1 as i32 + i / SIDE - FAR - y);
                let p = rgba.get(((v * w + u) * 4) as usize..)?;
                (u >= 0 && v >= 0 && u < w && v < h).then(|| [p[0], p[1], p[2]])
            })
            .collect();
        let called = self.colour().and_then(name);
        if called != self.called.map(|c| c.0) {
            self.called = called.map(|n| {
                let mut g = Glide::still(0.0);
                g.go(1.0, now, RESTS, 90, Curve::Out);
                (n, g)
            });
        }
    }

    /// The one in the middle.
    pub fn colour(&self) -> Option<Colour> {
        self.cells.get((SIDE * SIDE / 2) as usize).copied().flatten()
    }

    pub fn busy(&self, now: Instant) -> bool {
        self.taken.is_some() || self.called.is_some_and(|c| c.1.busy(now))
    }

    /// Over a screen `size` large with `scale` pixels to one of the shell's,
    /// `k` of it.
    pub fn draw(&self, cv: &mut Canvas, text: &mut Text, size: (f32, f32), scale: (f32, f32), k: f32, now: Instant) {
        let (Some((_, at)), Some(mid)) = (&self.at, self.colour()) else { return };
        if k <= 0.0 {
            return;
        }
        let (x, y) = (((at.0 as f32 + 0.5) / scale.0).floor() + 0.5, ((at.1 as f32 + 0.5) / scale.1).floor() + 0.5);
        let ran = self.taken.map_or(-1.0, |t| now.saturating_duration_since(t.1).as_secs_f32() * 1000.0 / RUNS);
        // (It opens from the middle.)
        let up = out_cubic(k);
        let round = |cv: &mut Canvas, r: f32, c: Rgba| rrect(cv, x - r, y - r, 2.0 * r, 2.0 * r, r, c.a(k));
        let glass = GLASS * (0.6 + 0.4 * up);
        // The ring has the colour, with a dark and a light edge: it is seen
        // on any ground, whatever colour that is.
        round(cv, glass + RING + 2.0, CRUST);
        round(cv, glass + RING + 1.0, SURFACE2);
        round(cv, glass + RING, ink(mid));
        round(cv, glass + 1.0, CRUST);
        let mut px = Vec::with_capacity(self.cells.len() * 4);
        for (i, c) in self.cells.iter().enumerate() {
            let far = ((i as i32 % SIDE - FAR) as f32).hypot((i as i32 / SIDE - FAR) as f32);
            let m = (ran - far).clamp(0.0, 1.0);
            // (Where the screen ends is nothing, and the colour runs over it.)
            let c = c.unwrap_or([CRUST.0, CRUST.1, CRUST.2]);
            px.extend((0..3).map(|n| (c[n] as f32 + (mid[n] as f32 - c[n] as f32) * m).round() as u8).chain([255]));
        }
        if let Some(p) = tiny_skia::IntSize::from_wh(SIDE as u32, SIDE as u32).and_then(|s| Pixmap::from_vec(px, s)) {
            let half = SIDE as f32 * PIXEL / 2.0;
            let pp = PixmapPaint { opacity: k, quality: FilterQuality::Nearest, ..Default::default() };
            let t = Transform::from_row(PIXEL, 0.0, 0.0, PIXEL, x - half, y - half);
            cv.draw_image_clipped(&Pic::new(p), &pp, t, (x - glass, y - glass, 2.0 * glass, 2.0 * glass, glass));
        }
        // Which one it is: light in dark, so it shows on any.
        if self.taken.is_none() {
            let e = PIXEL / 2.0;
            for (e, c) in [(e + 2.0, CRUST), (e + 1.0, TEXT)] {
                rrect_border(cv, x - e, y - e, 2.0 * e, 2.0 * e, 2.0, c.a(k));
            }
        }
        // And what it is: under the glass, or over it where the screen ends.
        let called = self.called.map(|(n, g)| (n, if self.taken.is_some() { g.end() } else { g.get(now) })).filter(|c| c.1 > 0.0);
        let h = 30.0;
        let mut say = |s: &str, row: f32, wide: f32, c: Rgba, a: f32| {
            let (tw, th) = text.measure(s, Style::new(15.0, c), None);
            let w = (tw + 24.0).max(wide);
            let below = y + GLASS + RING + 12.0 + 2.0 * h + 6.0 <= size.1;
            let l = (x - w / 2.0).round().clamp(8.0, (size.0 - w - 8.0).max(8.0));
            let t = if below { y + GLASS + RING + 12.0 + row * (h + 6.0) } else { y - GLASS - RING - 12.0 - h - row * (h + 6.0) }.floor();
            rrect(cv, l, t, w, h, 8.0, CRUST.a(0.94 * a));
            text.draw(cv, l + ((w - tw) / 2.0).round(), t + ((h - th) / 2.0).round(), s, Style::new(15.0, c.a(a)), None);
        };
        // (As it is copied; and one is as wide as the other.)
        say(&hex(mid), 0.0, 96.0, if self.taken.is_some() { GREEN } else { TEXT }, k);
        if let Some((n, a)) = called {
            say(n, 1.0, 0.0, SUBTEXT0, a * k);
        }
    }
}
