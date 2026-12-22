// Its signs, in the bar's dots.
use crate::art;
use crate::gfx::Canvas;
use crate::ui::dots::{icon_sized, icon_sized_size, LED_DOT, LED_GAP};
use crate::ui::draw::Rgba;

pub const PENCIL: &[&str] = &["....##.", "...####", "..#.##.", ".#.#.#.", "#...#..", "#..#...", "###...."];
pub const LETTER: &[&str] = &[".###.", "#...#", "#...#", "#####", "#...#", "#...#", "#...#"];
pub const ARROW: &[&str] = &["..#####", ".....##", "....#.#", "...#..#", "..#...#", ".#.....", "#......"];
pub const BOX: &[&str] = &["#######", "#.....#", "#.....#", "#.....#", "#.....#", "#.....#", "#######"];
pub const HIDE: &[&str] = &["#.#.#.#", ".#.#.#.", "#.#.#.#", ".#.#.#.", "#.#.#.#", ".#.#.#.", "#.#.#.#"];
pub const UNDO: &[&str] = &["..#....", ".#.....", "#####..", ".#...#.", "..#...#", "......#", "...###."];
pub const REDO: &[&str] = &["....#..", ".....#.", "..#####", ".#...#.", "#...#..", "#......", ".###..."];
pub const AWAY: &[&str] = art::CLOSE;
pub const DONE: &[&str] = art::CHECK;
/// An ink, chosen and not.
pub const INK: &[&str] = &[".###.", "#####", "#####", "#####", ".###."];
pub const DOT: &[&str] = &["##", "##"];

/// How wide it is.
pub fn wide(rows: &[&str]) -> f32 {
    icon_sized_size(rows, LED_DOT, LED_GAP).0
}

/// In the middle of x, y, w, h, on whole pixels.
pub fn draw(cv: &mut Canvas, rows: &[&str], (x, y, w, h): (f32, f32, f32, f32), c: Rgba) {
    let (iw, ih) = icon_sized_size(rows, LED_DOT, LED_GAP);
    icon_sized(cv, x + ((w - iw) / 2.0).floor(), y + ((h - ih) / 2.0).floor(), rows, LED_DOT, LED_GAP, c, 0.0);
}
