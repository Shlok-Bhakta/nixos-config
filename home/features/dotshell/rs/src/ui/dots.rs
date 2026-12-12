// The dot-matrix widgets every surface shares: dot text, dot icons, rings,
// grids and meters, drawn exactly as dotshell's Dot*.qml did.
use crate::art;
use crate::theme::*;
use crate::ui::draw::{dots, Rgba};
use tiny_skia::Pixmap;

pub fn js_round(v: f32) -> f32 {
    (v + 0.5).floor()
}

// ---- widgets: each has a size and draws at an origin ---------------------

pub fn text_w(s: &str) -> f32 {
    let n = s.chars().count() as f32;
    if n == 0.0 { 0.0 } else { (n * 7.0 - 2.0) * 3.0 - 1.0 }
}
pub const TEXT_H: f32 = 8.0 * 3.0 - 1.0;

pub fn text(pm: &mut Pixmap, ox: f32, oy: f32, s: &str, c: Rgba, glow: f32, passes: u32) {
    let pitch = 3.0;
    let mut cells = vec![];
    for (i, ch) in s.to_uppercase().chars().enumerate() {
        let rows = art::glyph(ch);
        for (y, row) in rows.iter().enumerate() {
            for x in 0..7 {
                if row >> x & 1 == 1 {
                    cells.push((ox + (i as f32 * 7.0 + x as f32 - 1.0) * pitch, oy + y as f32 * pitch));
                }
            }
        }
    }
    dots(pm, &cells, 2.0, c, glow, passes);
}

/// `slots` recolours lettered cells: (letter, colour, glow).
pub fn icon(pm: &mut Pixmap, ox: f32, oy: f32, rows: &[&str], c: Rgba, glow: f32, slots: &[(char, Rgba, f32)]) {
    icon_slots(pm, ox, oy, rows, 2.0, 1.0, c, glow, slots);
}

/// A dot icon at any dot size, `slots` recolouring lettered cells.
#[allow(clippy::too_many_arguments)]
pub fn icon_slots(pm: &mut Pixmap, ox: f32, oy: f32, rows: &[&str], dot: f32, gap: f32, c: Rgba, glow: f32, slots: &[(char, Rgba, f32)]) {
    let pitch = dot + gap;
    let mut keys: Vec<char> = vec![];
    for r in rows {
        for k in r.chars() {
            if k != '.' && !keys.contains(&k) {
                keys.push(k);
            }
        }
    }
    for k in keys {
        let mut cells = vec![];
        for (y, r) in rows.iter().enumerate() {
            for (x, ch) in r.chars().enumerate() {
                if ch == k {
                    cells.push((ox + x as f32 * pitch, oy + y as f32 * pitch));
                }
            }
        }
        let (col, g) = slots.iter().find(|s| s.0 == k).map(|s| (s.1, s.2)).unwrap_or((c, glow));
        dots(pm, &cells, dot, col, g, 1);
    }
}

// ---- the bar's LED text: the 5x7 font in 3px dots, 1px apart ---------------
// (4px dots 2px apart read as thick; at 3px there is room for seven rows.)

pub const LED_DOT: f32 = 3.0;
pub const LED_GAP: f32 = 1.0;
pub const LED_ROWS: usize = 7;
pub const LED_H: f32 = LED_ROWS as f32 * (LED_DOT + LED_GAP) - LED_GAP;

/// Each character's glyph and the column it starts at; one column between.
fn led_layout(s: &str) -> (Vec<(usize, &'static [&'static str])>, usize) {
    let mut out = vec![];
    let mut col = 0;
    for (i, ch) in s.chars().enumerate() {
        if i > 0 {
            col += 1;
        }
        let g = art::small_glyph(ch);
        out.push((col, g));
        col += g[0].len();
    }
    (out, col)
}

pub fn led_text_w(s: &str) -> f32 {
    let cols = led_layout(s).1;
    if cols == 0 { 0.0 } else { cols as f32 * (LED_DOT + LED_GAP) - LED_GAP }
}

pub fn led_text(pm: &mut Pixmap, ox: f32, oy: f32, s: &str, c: Rgba, glow: f32, passes: u32) {
    let pitch = LED_DOT + LED_GAP;
    let mut cells = vec![];
    for (col, g) in led_layout(s).0 {
        for (y, row) in g.iter().enumerate() {
            for (x, k) in row.chars().enumerate() {
                if k == '#' {
                    cells.push((ox + (col + x) as f32 * pitch, oy + y as f32 * pitch));
                }
            }
        }
    }
    dots(pm, &cells, LED_DOT, c, glow, passes);
}

/// A ring `d` across of `count` dots `p` wide, `level` of them lit, with the
/// icon inside in 3px dots 1px apart (no bloom, so it stays crisp). The
/// settings dropdown's tabs.
#[allow(clippy::too_many_arguments)]
pub fn ring_with(pm: &mut Pixmap, ox: f32, oy: f32, d: f32, count: usize, p: f32, level: f32, c: Rgba, rows: &[&str], icon_c: Rgba) {
    let r = d / 2.0 - p / 2.0;
    let lit = js_round(level.clamp(0.0, 1.0) * count as f32) as usize;
    let unlit = Rgba(204, 214, 245, 0.24);
    let (mut on, mut off) = (vec![], vec![]);
    for k in 0..count {
        let a = 2.0 * std::f32::consts::PI * k as f32 / count as f32;
        let at = (ox + js_round(d / 2.0 + r * a.sin() - p / 2.0), oy + js_round(d / 2.0 - r * a.cos() - p / 2.0));
        if k < lit { on.push(at) } else { off.push(at) }
    }
    dots(pm, &off, p, unlit, 0.0, 0);
    dots(pm, &on, p, c, GLOW, 1);
    // Lettered cells in the icon take the icon's colour too.
    let (w, h) = icon_sized_size(rows, 3.0, 1.0);
    icon_slots(pm, ox + js_round((d - w) / 2.0), oy + js_round((d - h) / 2.0), rows, 3.0, 1.0, icon_c, 0.0, &[]);
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Cell {
    Lit(Rgba),
    Ghost,
    Hole,
}

pub fn grid(pm: &mut Pixmap, ox: f32, oy: f32, cols: usize, cells: &[Cell], dot: f32, gap: f32, glow: f32, ghost: Rgba) {
    let pitch = dot + gap;
    let at = |i: usize| (ox + (i % cols) as f32 * pitch, oy + (i / cols) as f32 * pitch);
    let faint: Vec<_> = cells.iter().enumerate().filter(|(_, c)| **c == Cell::Ghost).map(|(i, _)| at(i)).collect();
    dots(pm, &faint, dot, ghost, 0.0, 0);
    let mut colours: Vec<Rgba> = vec![];
    for c in cells {
        if let Cell::Lit(col) = c {
            if !colours.contains(col) {
                colours.push(*col);
            }
        }
    }
    for col in colours {
        let lit: Vec<_> = cells.iter().enumerate().filter(|(_, c)| **c == Cell::Lit(col)).map(|(i, _)| at(i)).collect();
        dots(pm, &lit, dot, col, glow, 1);
    }
}

pub fn core_cells(levels: &[u8]) -> (usize, Vec<Cell>) {
    let share = ((levels.len() + 63) / 64).max(1);
    let count = (levels.len() + share - 1) / share;
    let tints = [None, Some(MAUVE.a(0.35)), Some(MAUVE.a(0.6)), Some(MAUVE), Some(PEACH), Some(RED)];
    let cols = ((count + 1) / 2).clamp(1, 16);
    let mut out = vec![];
    for i in 0..count {
        let m = *levels[i * share..((i + 1) * share).min(levels.len())].iter().max().unwrap_or(&0);
        out.push(match tints[m.min(5) as usize] {
            Some(c) => Cell::Lit(c),
            None => Cell::Ghost,
        });
    }
    while out.len() % cols != 0 {
        out.push(Cell::Hole);
    }
    (cols, out)
}


/// A row of dots, `level` of them lit (DotMeter.qml).
pub fn meter(pm: &mut Pixmap, ox: f32, oy: f32, level: f32, total: usize, dot: f32, gap: f32, c: Rgba) {
    let lit = js_round(level.clamp(0.0, 1.0) * total as f32) as usize;
    let at = |i: usize| (ox + i as f32 * (dot + gap), oy);
    let off: Vec<_> = (lit..total).map(at).collect();
    let on: Vec<_> = (0..lit).map(at).collect();
    dots(pm, &off, dot, Rgba(204, 214, 245, 0.14), 0.0, 0);
    dots(pm, &on, dot, c, GLOW, 1);
}

pub fn meter_w(total: usize, dot: f32, gap: f32) -> f32 {
    total as f32 * (dot + gap) - gap
}

/// Dot text at any dot size (DotText.qml's dot/gap).
pub fn text_sized(pm: &mut Pixmap, ox: f32, oy: f32, s: &str, dot: f32, gap: f32, c: Rgba, glow: f32, passes: u32) {
    let pitch = dot + gap;
    let mut cells = vec![];
    for (i, ch) in s.to_uppercase().chars().enumerate() {
        for (y, row) in art::glyph(ch).iter().enumerate() {
            for x in 0..7 {
                if row >> x & 1 == 1 {
                    cells.push((ox + (i as f32 * 7.0 + x as f32 - 1.0) * pitch, oy + y as f32 * pitch));
                }
            }
        }
    }
    dots(pm, &cells, dot, c, glow, passes);
}

pub fn text_sized_w(s: &str, dot: f32, gap: f32) -> f32 {
    let n = s.chars().count() as f32;
    if n == 0.0 { 0.0 } else { (n * 7.0 - 2.0) * (dot + gap) - gap }
}

/// A dot icon at any dot size.
pub fn icon_sized(pm: &mut Pixmap, ox: f32, oy: f32, rows: &[&str], dot: f32, gap: f32, c: Rgba, glow: f32) {
    let pitch = dot + gap;
    let mut cells = vec![];
    for (y, r) in rows.iter().enumerate() {
        for (x, ch) in r.chars().enumerate() {
            if ch != '.' {
                cells.push((ox + x as f32 * pitch, oy + y as f32 * pitch));
            }
        }
    }
    dots(pm, &cells, dot, c, glow, 1);
}

pub fn icon_sized_size(rows: &[&str], dot: f32, gap: f32) -> (f32, f32) {
    let pitch = dot + gap;
    (rows.first().map_or(0, |r| r.len()) as f32 * pitch - gap, rows.len() as f32 * pitch - gap)
}
