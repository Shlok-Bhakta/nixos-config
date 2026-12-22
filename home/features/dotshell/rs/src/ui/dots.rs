// The dot-matrix widgets every surface shares: dot text, dot icons, rings,
// grids and meters, drawn exactly as dotshell's Dot*.qml did.
use crate::art;
use crate::theme::*;
use crate::ui::draw::{dots, Rgba};
use crate::gfx::Canvas;

pub fn js_round(v: f32) -> f32 {
    (v + 0.5).floor()
}

// ---- widgets: each has a size and draws at an origin ---------------------

pub fn text_w(s: &str) -> f32 {
    let n = s.chars().count() as f32;
    if n == 0.0 { 0.0 } else { (n * 7.0 - 2.0) * 3.0 - 1.0 }
}
pub const TEXT_H: f32 = 8.0 * 3.0 - 1.0;

pub fn text(pm: &mut Canvas, ox: f32, oy: f32, s: &str, c: Rgba, glow: f32, passes: u32) {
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
pub fn icon(pm: &mut Canvas, ox: f32, oy: f32, rows: &[&str], c: Rgba, glow: f32, slots: &[(char, Rgba, f32)]) {
    icon_slots(pm, ox, oy, rows, 2.0, 1.0, c, glow, slots);
}

/// A dot icon at any dot size, `slots` recolouring lettered cells.
#[allow(clippy::too_many_arguments)]
pub fn icon_slots(pm: &mut Canvas, ox: f32, oy: f32, rows: &[&str], dot: f32, gap: f32, c: Rgba, glow: f32, slots: &[(char, Rgba, f32)]) {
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

pub fn led_text(pm: &mut Canvas, ox: f32, oy: f32, s: &str, c: Rgba, glow: f32, passes: u32) {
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

/// As led_text, each row in its own colour: rows of one colour next to each
/// other are drawn as one, so a text all in one is led_text's to the pixel.
pub fn led_rows(pm: &mut Canvas, ox: f32, oy: f32, s: &str, rows: &[Rgba; LED_ROWS], glow: f32, passes: u32) {
    let pitch = LED_DOT + LED_GAP;
    let glyphs = led_layout(s).0;
    let mut y = 0;
    while y < LED_ROWS {
        let c = rows[y];
        // (In led_text's order: glyph by glyph.)
        let end = (y..LED_ROWS).find(|k| rows[*k] != c).unwrap_or(LED_ROWS);
        let mut cells = vec![];
        for (col, g) in &glyphs {
            for (k, row) in g.iter().enumerate().take(end).skip(y) {
                cells.extend(row.chars().enumerate().filter(|(_, m)| *m == '#').map(|(x, _)| (ox + (col + x) as f32 * pitch, oy + k as f32 * pitch)));
            }
        }
        dots(pm, &cells, LED_DOT, c, glow, passes);
        y = end;
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Cell {
    Lit(Rgba),
    Ghost,
    Hole,
}

pub fn grid(pm: &mut Canvas, ox: f32, oy: f32, cols: usize, cells: &[Cell], dot: f32, gap: f32, glow: f32, ghost: Rgba) {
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
    use crate::panels::kit::{GOLD, LILAC};
    let tints = [None, Some(LILAC.a(0.35)), Some(LILAC.a(0.6)), Some(LILAC), Some(GOLD), Some(GOLD)];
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
pub fn meter(pm: &mut Canvas, ox: f32, oy: f32, level: f32, total: usize, dot: f32, gap: f32, c: Rgba) {
    let lit = js_round(level.clamp(0.0, 1.0) * total as f32) as usize;
    let at = |i: usize| (ox + i as f32 * (dot + gap), oy);
    let off: Vec<_> = (lit..total).map(at).collect();
    let on: Vec<_> = (0..lit).map(at).collect();
    dots(pm, &off, dot, Rgba(204, 214, 245, 0.14), 0.0, 0);
    dots(pm, &on, dot, c, GLOW, 1);
}

/// Dot text at any dot size (DotText.qml's dot/gap).
pub fn text_sized(pm: &mut Canvas, ox: f32, oy: f32, s: &str, dot: f32, gap: f32, c: Rgba, glow: f32, passes: u32) {
    dots(pm, &text_cells(ox, oy, s, dot, gap), dot, c, glow, passes);
}

/// Where text_sized puts its dots (each one's top left), glyph by glyph.
pub fn text_cells(ox: f32, oy: f32, s: &str, dot: f32, gap: f32) -> Vec<(f32, f32)> {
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
    cells
}

pub fn text_sized_w(s: &str, dot: f32, gap: f32) -> f32 {
    let n = s.chars().count() as f32;
    if n == 0.0 { 0.0 } else { (n * 7.0 - 2.0) * (dot + gap) - gap }
}

/// A dot icon at any dot size.
pub fn icon_sized(pm: &mut Canvas, ox: f32, oy: f32, rows: &[&str], dot: f32, gap: f32, c: Rgba, glow: f32) {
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
