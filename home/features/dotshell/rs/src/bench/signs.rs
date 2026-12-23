// Its signs, in the bar's dots.
use crate::art;
use crate::gfx::Canvas;
use crate::theme::CRUST;
use crate::ui::dots::{icon_sized, icon_sized_size, LED_DOT, LED_GAP};
use crate::ui::draw::Rgba;
use crate::ui::rrect;

pub const PENCIL: &[&str] = &["....##.", "...####", "..#.##.", ".#.#.#.", "#...#..", "#..#...", "###...."];
pub const TEXT: &[&str] = &["#######", "#..#..#", "...#...", "...#...", "...#...", "...#...", "..###.."];
pub const ARROW: &[&str] = &["..#####", ".....##", "....#.#", "...#..#", "..#...#", ".#.....", "#......"];
pub const BOX: &[&str] = &["#######", "#.....#", "#.....#", "#.....#", "#.....#", "#.....#", "#######"];
pub const HIDE: &[&str] = &["#.#.#.#", ".#.#.#.", "#.#.#.#", ".#.#.#.", "#.#.#.#", ".#.#.#.", "#.#.#.#"];
pub const UNDO: &[&str] = &["..#....", ".#.....", "#####..", ".#...#.", "..#...#", "......#", "...###."];
pub const REDO: &[&str] = &["....#..", ".....#.", "..#####", ".#...#.", "#...#..", "#......", ".###..."];
pub const KEYS: &[&str] = &[".###.", "#...#", "....#", "..##.", "..#..", ".....", "..#.."];
pub const AWAY: &[&str] = art::CLOSE;
pub const DONE: &[&str] = art::CHECK;
/// The room for an ink.
pub const INK: &[&str] = &["#####"];

/// An ink in the middle of that place: a ring round it, and it is the one.
pub fn ink(cv: &mut Canvas, (x, y, w, h): (f32, f32, f32, f32), c: Rgba, chosen: bool, over: bool) {
    let (x, y) = ((x + w / 2.0).round(), (y + h / 2.0).round());
    let mut round = |r: f32, c: Rgba| rrect(cv, x - r, y - r, 2.0 * r, 2.0 * r, r, c);
    if chosen {
        round(11.0, c);
        round(9.0, CRUST.a(c.3));
    }
    round(if chosen || over { 7.0 } else { 6.0 }, c);
}

/// How wide it is.
pub fn wide(rows: &[&str]) -> f32 {
    icon_sized_size(rows, LED_DOT, LED_GAP).0
}

/// In the middle of x, y, w, h, on whole pixels.
pub fn draw(cv: &mut Canvas, rows: &[&str], (x, y, w, h): (f32, f32, f32, f32), c: Rgba) {
    let (iw, ih) = icon_sized_size(rows, LED_DOT, LED_GAP);
    icon_sized(cv, x + ((w - iw) / 2.0).floor(), y + ((h - ih) / 2.0).floor(), rows, LED_DOT, LED_GAP, c, 0.0);
}
