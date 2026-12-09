// The dot-matrix widgets every surface shares: dot text, dot icons, rings,
// grids and meters, drawn exactly as dotshell's Dot*.qml did.
use crate::art;
use crate::theme::*;
use crate::ui::draw::{dots, squares, Rgba};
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
                    cells.push((ox + x as f32 * 3.0, oy + y as f32 * 3.0));
                }
            }
        }
        let (col, g) = slots.iter().find(|s| s.0 == k).map(|s| (s.1, s.2)).unwrap_or((c, glow));
        dots(pm, &cells, 2.0, col, g, 1);
    }
}

/// A ring of `count` dots (today's bar: 24 wide, 20 dots of 2px, the icon
/// in solid 2px squares) `p` across, `d` wide, with the icon inside drawn
/// in `in_dot` dots `in_gap` apart (gap 0: solid squares, as the bar has them).
#[allow(clippy::too_many_arguments)]
pub fn ring_with(pm: &mut Pixmap, ox: f32, oy: f32, level: f32, c: Rgba, rows: &[&str], icon_c: Rgba, d: f32, count: usize, p: f32, in_dot: f32, in_gap: f32, in_glow: f32) {
    let r = d / 2.0 - p / 2.0;
    let lit = js_round(level.clamp(0.0, 1.0) * count as f32) as i32;
    let unlit = Rgba(204, 214, 245, 0.24);
    let (mut on, mut off) = (vec![], vec![]);
    for k in 0..count {
        let a = 2.0 * std::f32::consts::PI * k as f32 / count as f32;
        let at = (ox + js_round(d / 2.0 + r * a.sin() - p / 2.0), oy + js_round(d / 2.0 - r * a.cos() - p / 2.0));
        if (k as i32) < lit { on.push(at) } else { off.push(at) }
    }
    dots(pm, &off, p, unlit, 0.0, 0);
    dots(pm, &on, p, c, GLOW, 1);
    let pitch = in_dot + in_gap;
    let w = rows[0].len() as f32 * pitch - in_gap;
    let h = rows.len() as f32 * pitch - in_gap;
    let mut cells = vec![];
    for (y, row) in rows.iter().enumerate() {
        for (x, ch) in row.chars().enumerate() {
            if ch != '.' {
                cells.push((ox + js_round((d - w) / 2.0) + x as f32 * pitch, oy + js_round((d - h) / 2.0) + y as f32 * pitch));
            }
        }
    }
    if in_gap == 0.0 {
        squares(pm, &cells, in_dot, icon_c);
    } else {
        dots(pm, &cells, in_dot, icon_c, in_glow, 1);
    }
}

// ---- the bar study's text: any font, dot and gap, optional off-LEDs ---------------

use crate::look::{self, Font};

pub fn led_text_w(s: &str, font: Font, dot: f32, gap: f32) -> f32 {
    let mut cols = 0usize;
    for (i, ch) in s.to_uppercase().chars().enumerate() {
        if i > 0 {
            cols += look::spacing(font);
        }
        cols += look::glyph(font, ch)[0].len();
    }
    if cols == 0 { 0.0 } else { cols as f32 * (dot + gap) - gap }
}

pub fn led_text_h(font: Font, dot: f32, gap: f32) -> f32 {
    look::rows(font) as f32 * (dot + gap) - gap
}

/// Text in `font`; with `ghost`, the unlit dots of each glyph cell show dim.
#[allow(clippy::too_many_arguments)]
pub fn led_text(pm: &mut Pixmap, ox: f32, oy: f32, s: &str, font: Font, dot: f32, gap: f32, c: Rgba, glow: f32, passes: u32, ghost: Option<Rgba>) {
    let pitch = dot + gap;
    let (mut on, mut off) = (vec![], vec![]);
    let mut col = 0usize;
    for (i, ch) in s.to_uppercase().chars().enumerate() {
        if i > 0 {
            col += look::spacing(font);
        }
        let g = look::glyph(font, ch);
        for (y, row) in g.iter().enumerate() {
            for (x, k) in row.chars().enumerate() {
                let at = (ox + (col + x) as f32 * pitch, oy + y as f32 * pitch);
                if k == '#' { on.push(at) } else { off.push(at) }
            }
        }
        col += g[0].len();
    }
    if let Some(gc) = ghost {
        dots(pm, &off, dot, gc, 0.0, 0);
    }
    dots(pm, &on, dot, c, glow, passes);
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
