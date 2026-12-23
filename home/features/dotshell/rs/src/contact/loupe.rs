// The Loupe: what a photographer looks at a contact print through.
// `dotshell msg pick` freezes the screens as a screenshot does, without the
// lattice; round the pointer the screen's own pixels are dots large enough to
// tell apart, and under them is what colour the one in the middle has. A
// click copies that ("#cba6f7"), and it runs out over all of the others.
//
// What is seen comes from the picture the compositor gave (capture.rs), not
// from what is shown of it: no lattice, scale or blend is in a colour.
use super::{put, Rect};
use crate::gfx::Canvas;
use crate::osd::paint::Masks;
use crate::theme::*;
use crate::ui::dots::{led_text, led_text_w, LED_H};
use crate::ui::draw::Rgba;
use crate::ui::flow::{Curve, Glide};
use crate::ui::{rrect, rrect_border};
use std::time::Instant;

/// So many pixels to each side of the one in the middle.
pub const FAR: i32 = 6;
pub const SIDE: i32 = 2 * FAR + 1;
/// From one of its dots to the next, and how large they are.
const PITCH: f32 = 11.0;
const DOT: f32 = 9.0;
/// The glass, and the light round it.
const GLASS: f32 = 78.0;
const LAMP: f32 = 84.0;
const LIGHTS: u32 = 88;
/// The colour runs out from the middle, so many ms to a pixel; and all goes.
const RUNS: f32 = 15.0;
pub const LEAVES: (u64, u64) = (190, 110);
/// The pointer rests on a colour that has a name.
const RESTS: u64 = 110;

const MOCHA: [(&str, u32); 26] = [
    ("ROSEWATER", 0xf5e0dc),
    ("FLAMINGO", 0xf2cdcd),
    ("PINK", 0xf5c2e7),
    ("MAUVE", 0xcba6f7),
    ("RED", 0xf38ba8),
    ("MAROON", 0xeba0ac),
    ("PEACH", 0xfab387),
    ("YELLOW", 0xf9e2af),
    ("GREEN", 0xa6e3a1),
    ("TEAL", 0x94e2d5),
    ("SKY", 0x89dceb),
    ("SAPPHIRE", 0x74c7ec),
    ("BLUE", 0x89b4fa),
    ("LAVENDER", 0xb4befe),
    ("TEXT", 0xcdd6f4),
    ("SUBTEXT1", 0xbac2de),
    ("SUBTEXT0", 0xa6adc8),
    ("OVERLAY2", 0x9399b2),
    ("OVERLAY1", 0x7f849c),
    ("OVERLAY0", 0x6c7086),
    ("SURFACE2", 0x585b70),
    ("SURFACE1", 0x45475a),
    ("SURFACE0", 0x313244),
    ("BASE", 0x1e1e2e),
    ("MANTLE", 0x181825),
    ("CRUST", 0x11111b),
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

/// A place full of dots in a colour, as the loupe has them: how the
/// clipboard's history shows one.
pub fn field(cv: &mut Canvas, [l, t, r, b]: Rect, dot: f32, c: Colour) {
    let pitch = dot + 2.0;
    let of = |from: f32, to: f32| {
        let n = ((to - from + 2.0) / pitch).floor();
        (n as i32, from + ((to - from - n * pitch + 2.0) / 2.0).round())
    };
    let ((cols, x), (rows, y)) = (of(l, r), of(t, b));
    // (A dark one is no hole.)
    if c.iter().all(|v| *v < 0x38) {
        rrect(cv, l, t, r - l, b - t, 5.0, SURFACE2);
    }
    for i in 0..cols * rows {
        rrect(cv, x + (i % cols) as f32 * pitch, y + (i / cols) as f32 * pitch, dot, dot, dot / 2.0, ink(c));
    }
}

/// What Mocha calls it, if it is one of hers.
pub fn name(c: Colour) -> Option<&'static str> {
    let v = u32::from_be_bytes([0, c[0], c[1], c[2]]);
    MOCHA.iter().find(|m| m.1 == v).map(|m| m.0)
}

fn ink(c: Colour) -> Rgba {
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
    pub fn draw(&self, cv: &mut Canvas, mask: &Masks, size: (f32, f32), scale: (f32, f32), k: f32, now: Instant) {
        let (Some((_, at)), Some(mid)) = (&self.at, self.colour()) else { return };
        if k <= 0.0 {
            return;
        }
        let (x, y) = (((at.0 as f32 + 0.5) / scale.0).floor() + 0.5, ((at.1 as f32 + 0.5) / scale.1).floor() + 0.5);
        let ran = self.taken.map_or(-1.0, |t| now.saturating_duration_since(t.1).as_secs_f32() * 1000.0 / RUNS);
        rrect(cv, x - GLASS, y - GLASS, 2.0 * GLASS, 2.0 * GLASS, GLASS, CRUST.a(k));
        for (i, c) in self.cells.iter().enumerate() {
            let (u, v) = ((i as i32 % SIDE - FAR) as f32, (i as i32 / SIDE - FAR) as f32);
            let far = u.hypot(v);
            let Some(c) = c.filter(|_| far < FAR as f32 + 0.4) else { continue };
            // (They come from the middle, too.)
            let r = DOT / 2.0 * (k * 2.0 - far / FAR as f32).clamp(0.0, 1.0);
            if r < 0.4 {
                continue;
            }
            let m = (ran - far).clamp(0.0, 1.0);
            let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * m).round() as u8;
            let c = Rgba(mix(c[0], mid[0]), mix(c[1], mid[1]), mix(c[2], mid[2]), k);
            rrect(cv, x + u * PITCH - r, y + v * PITCH - r, 2.0 * r, 2.0 * r, r, c);
        }
        // Which one it is: light in dark, so it shows on any.
        if self.taken.is_none() {
            let e = PITCH / 2.0 + 1.0;
            rrect_border(cv, x - e - 1.0, y - e - 1.0, 2.0 * e + 2.0, 2.0 * e + 2.0, 5.0, CRUST.a(k));
            rrect_border(cv, x - e, y - e, 2.0 * e, 2.0 * e, 4.0, TEXT.a(k));
        }
        // The lamp round it has its colour; a dark one's is seen by its edge.
        let ground: Vec<_> = (0..LIGHTS)
            .map(|i| {
                let a = i as f32 / LIGHTS as f32 * std::f32::consts::TAU;
                (x + a.sin() * LAMP, y - a.cos() * LAMP, ink(mid).a(k))
            })
            .collect();
        rrect_border(cv, x - LAMP - 3.0, y - LAMP - 3.0, 2.0 * LAMP + 6.0, 2.0 * LAMP + 6.0, LAMP + 3.0, CRUST.a(0.8 * k));
        rrect_border(cv, x - GLASS - 1.0, y - GLASS - 1.0, 2.0 * GLASS + 2.0, 2.0 * GLASS + 2.0, GLASS + 1.0, SURFACE2.a(k));
        put(cv, mask, &ground);
        // And what it is: under the glass, or over it where the screen ends.
        let called = self.called.map(|(n, g)| (n, if self.taken.is_some() { g.end() } else { g.get(now) })).filter(|c| c.1 > 0.0);
        let h = LED_H + 16.0;
        let place = |w: f32, row: f32| -> Rect {
            let below = y + LAMP + 12.0 + 2.0 * h + 6.0 <= size.1;
            let l = (x - w / 2.0).round().clamp(8.0, (size.0 - w - 8.0).max(8.0));
            let t = if below { y + LAMP + 12.0 + row * (h + 6.0) } else { y - LAMP - 12.0 - h - row * (h + 6.0) };
            [l, t.floor(), w, h]
        };
        let mut say = |s: &str, row: f32, c: Rgba, a: f32| {
            let [l, t, w, h] = place(led_text_w(s) + 20.0, row);
            rrect(cv, l, t, w, h, 8.0, CRUST.a(0.94 * a));
            led_text(cv, l + 10.0, t + 8.0, s, c.a(a), 0.0, 0);
        };
        say(&hex(mid).to_uppercase(), 0.0, if self.taken.is_some() { GREEN } else { TEXT }, k);
        if let Some((n, a)) = called {
            say(n, 1.0, SUBTEXT0, a * k);
        }
    }
}
