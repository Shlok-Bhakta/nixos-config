// Small LED pieces: the small 5x7 font at any dot size, a chip (a mode
// name in a lit pill) and a keycap (a key's legend in an outlined cap).
use crate::art;
use crate::theme::*;
use crate::ui::draw::{dots, Rgba};
use crate::ui::{rrect, rrect_border};
use crate::gfx::Canvas;

/// The few legends the font lacks: arrows for the arrow keys.
fn glyph(c: char) -> &'static [&'static str] {
    match c {
        '←' => &["..#..", ".#...", "#####", ".#...", "..#.."],
        '→' => &["..#..", "...#.", "#####", "...#.", "..#.."],
        '↑' => &[".#.", "###", "#.#", ".#.", ".#."],
        '↓' => &[".#.", ".#.", "#.#", "###", ".#."],
        '`' => &["#.", ".#", "..", "..", ".."],
        // A dot and a dash on the letters' middle (not folded to . and -).
        '·' => &[".", ".", ".", "#", ".", ".", "."],
        '–' => &["....", "....", "....", "####", "....", "....", "...."],
        _ => art::small_glyph(c),
    }
}

fn layout(s: &str) -> (Vec<(usize, &'static [&'static str])>, usize) {
    let mut out = vec![];
    let mut col = 0;
    for (i, ch) in s.chars().enumerate() {
        if i > 0 {
            col += 1;
        }
        let g = glyph(ch);
        out.push((col, g));
        col += g[0].chars().count();
    }
    (out, col)
}

/// Width of `s` in the 3x5 font with `dot` px dots `gap` apart.
pub fn mini_w(s: &str, dot: f32, gap: f32) -> f32 {
    let cols = layout(s).1;
    if cols == 0 { 0.0 } else { cols as f32 * (dot + gap) - gap }
}

#[allow(clippy::too_many_arguments)]
pub fn mini(pm: &mut Canvas, ox: f32, oy: f32, s: &str, dot: f32, gap: f32, c: Rgba, glow: f32) {
    let pitch = dot + gap;
    let mut cells = vec![];
    for (col, g) in layout(s).0 {
        for (y, row) in g.iter().enumerate() {
            for (x, k) in row.chars().enumerate() {
                if k == '#' {
                    cells.push((ox + (col + x) as f32 * pitch, oy + y as f32 * pitch));
                }
            }
        }
    }
    dots(pm, &cells, dot, c, glow, 1);
}

/// Height of `s` in the small font: its tallest glyph (letters are 7 rows,
/// the arrows 5).
pub fn mini_h(s: &str, dot: f32, gap: f32) -> f32 {
    let rows = s.chars().map(|ch| glyph(ch).len()).max().unwrap_or(0);
    if rows == 0 { 0.0 } else { rows as f32 * (dot + gap) - gap }
}

/// 2px dots 1px apart: letters 20px tall.
pub const CAP_DOT: f32 = 2.0;
pub const CAP_GAP: f32 = 1.0;
/// A keycap: 3px over the legend, 2px under it, then the 3px lip.
pub const CAP_H: f32 = 28.0;

pub fn keycap_w(s: &str) -> f32 {
    (mini_w(s, CAP_DOT, CAP_GAP) + 12.0).max(CAP_H)
}

/// A key: its legend centred in an outlined cap, a shade lighter at the
/// bottom like a real keycap's lip.
pub fn keycap(pm: &mut Canvas, x: f32, y: f32, s: &str, c: Rgba) -> f32 {
    let w = keycap_w(s);
    rrect(pm, x, y, w, CAP_H, 5.0, SURFACE0.a(0.9));
    rrect(pm, x, y, w, CAP_H - 3.0, 5.0, BASE);
    rrect_border(pm, x, y, w, CAP_H, 5.0, TEXT.a(0.16));
    let tw = mini_w(s, CAP_DOT, CAP_GAP);
    // Shorter legends (the arrows) sit in the middle of the face.
    let th = mini_h(s, CAP_DOT, CAP_GAP);
    mini(pm, x + ((w - tw) / 2.0).round(), y + 3.0 + ((20.0 - th) / 2.0).round(), s, CAP_DOT, CAP_GAP, c, 0.0);
    w
}

pub fn chip_w(s: &str) -> f32 {
    mini_w(s, CAP_DOT, CAP_GAP) + 16.0
}

/// A mode's name lit in its colour on a faint pill of the same, centred on
/// `cy`, with 5px of pill above and below the legend.
pub fn chip(pm: &mut Canvas, x: f32, cy: f32, s: &str, c: Rgba) -> f32 {
    let w = chip_w(s);
    let h = mini_h(s, CAP_DOT, CAP_GAP) + 10.0;
    let y = (cy - h / 2.0).round();
    rrect(pm, x, y, w, h, 7.0, c.a(0.14));
    rrect_border(pm, x, y, w, h, 7.0, c.a(0.45));
    mini(pm, x + 8.0, y + 5.0, s, CAP_DOT, CAP_GAP, c, GLOW);
    w
}
