// The bar's small writing (the date, what is soon): five rows of the same
// dots on the same grid as all else, so beside the clock it is quieter without
// being of another kind. Narrow: most letters are three dots wide.
use crate::gfx::Canvas;
use crate::ui::dots::{LED_DOT, LED_GAP};
use crate::ui::draw::{dots, Rgba};

const PITCH: f32 = LED_DOT + LED_GAP;
pub const H: f32 = 5.0 * PITCH - LED_GAP;

fn glyph(c: char) -> [&'static str; 5] {
    match c.to_ascii_uppercase() {
        '0' => ["###", "#.#", "#.#", "#.#", "###"],
        '1' => [".#.", "##.", ".#.", ".#.", "###"],
        '2' => ["###", "..#", "###", "#..", "###"],
        '3' => ["###", "..#", ".##", "..#", "###"],
        '4' => ["#.#", "#.#", "###", "..#", "..#"],
        '5' => ["###", "#..", "###", "..#", "###"],
        '6' => ["###", "#..", "###", "#.#", "###"],
        '7' => ["###", "..#", "..#", ".#.", ".#."],
        '8' => ["###", "#.#", "###", "#.#", "###"],
        '9' => ["###", "#.#", "###", "..#", "###"],
        'A' => [".#.", "#.#", "###", "#.#", "#.#"],
        'B' => ["##.", "#.#", "##.", "#.#", "##."],
        'C' => [".##", "#..", "#..", "#..", ".##"],
        'D' => ["##.", "#.#", "#.#", "#.#", "##."],
        'E' => ["###", "#..", "##.", "#..", "###"],
        'F' => ["###", "#..", "##.", "#..", "#.."],
        'G' => [".###", "#...", "#.##", "#..#", ".###"],
        'H' => ["#.#", "#.#", "###", "#.#", "#.#"],
        'I' => ["#", "#", "#", "#", "#"],
        'J' => ["..#", "..#", "..#", "#.#", ".#."],
        'K' => ["#..#", "#.#.", "##..", "#.#.", "#..#"],
        'L' => ["#..", "#..", "#..", "#..", "###"],
        'M' => ["#...#", "##.##", "#.#.#", "#...#", "#...#"],
        'N' => ["#..#", "##.#", "#.##", "#..#", "#..#"],
        'O' => [".##.", "#..#", "#..#", "#..#", ".##."],
        'P' => ["##.", "#.#", "##.", "#..", "#.."],
        'Q' => [".##.", "#..#", "#..#", "#.#.", ".#.#"],
        'R' => ["##.", "#.#", "##.", "#.#", "#.#"],
        'S' => [".##", "#..", ".#.", "..#", "##."],
        'T' => ["###", ".#.", ".#.", ".#.", ".#."],
        'U' => ["#.#", "#.#", "#.#", "#.#", "###"],
        'V' => ["#.#", "#.#", "#.#", "#.#", ".#."],
        'W' => ["#...#", "#...#", "#.#.#", "##.##", "#...#"],
        'X' => ["#.#", "#.#", ".#.", "#.#", "#.#"],
        'Y' => ["#.#", "#.#", ".#.", ".#.", ".#."],
        'Z' => ["###", "..#", ".#.", "#..", "###"],
        ' ' => ["..", "..", "..", "..", ".."],
        ':' => [".", "#", ".", "#", "."],
        '.' => [".", ".", ".", ".", "#"],
        '-' => ["..", "..", "##", "..", ".."],
        '/' => ["..#", "..#", ".#.", "#..", "#.."],
        '+' => ["...", ".#.", "###", ".#.", "..."],
        '&' => [".#..", "#.#.", ".#..", "#.##", ".##."],
        '!' => ["#", "#", "#", ".", "#"],
        '?' => ["##.", "..#", ".#.", "...", ".#."],
        '#' => ["#.#", "###", "#.#", "###", "#.#"],
        '\'' => ["#", "#", ".", ".", "."],
        ',' => ["..", "..", "..", ".#", "#."],
        '(' => [".#", "#.", "#.", "#.", ".#"],
        ')' => ["#.", ".#", ".#", ".#", "#."],
        _ => ["", "", "", "", ""],
    }
}

/// In whole dots, the last one's gap not counted.
fn cols(s: &str) -> usize {
    let w: usize = s.chars().map(|c| glyph(c)[0].len()).filter(|w| *w > 0).map(|w| w + 1).sum();
    w.saturating_sub(1)
}

pub fn width(s: &str) -> f32 {
    (cols(s) as f32 * PITCH - LED_GAP).max(0.0)
}

pub fn draw(pm: &mut Canvas, x: f32, y: f32, s: &str, c: Rgba, glow: f32) {
    let (mut at, mut cells) = (0, vec![]);
    for g in s.chars().map(glyph).filter(|g| !g[0].is_empty()) {
        for (r, row) in g.iter().enumerate() {
            cells.extend(row.chars().enumerate().filter(|(_, k)| *k == '#').map(|(q, _)| (x + (at + q) as f32 * PITCH, y + r as f32 * PITCH)));
        }
        at += g[0].len() + 1;
    }
    dots(pm, &cells, LED_DOT, c, glow, if glow > 0.0 { 1 } else { 0 });
}

/// A name in the fewest letters that still say it: whole words, as many as go
/// into `most`. (What is left out is in the tip.)
pub fn short(s: &str, most: usize) -> String {
    let mut out = String::new();
    let plain: String = s.chars().map(|c| crate::art::plain(c)).filter(|c| !glyph(*c)[0].is_empty()).collect();
    for w in plain.split_whitespace() {
        if !out.is_empty() && out.chars().count() + 1 + w.chars().count() > most {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend(w.chars().take(most));
    }
    // (Nothing hangs on after the last word: "Lunch &", "Review -".)
    out.trim_end_matches(|c: char| !c.is_alphanumeric() && c != ')' && c != '!' && c != '?').to_uppercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_glyph_is_whole() {
        for c in "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ :.-/+&!?#',()".chars() {
            let g = glyph(c);
            assert!(!g[0].is_empty() && g.iter().all(|r| r.len() == g[0].len()), "{c:?}");
            assert!(c == ' ' || g.iter().any(|r| r.contains('#')), "{c:?}");
        }
        assert_eq!(width("TUE 29"), 22.0 * PITCH - LED_GAP);
        assert_eq!(width(""), 0.0);
    }

    #[test]
    fn a_long_name_is_cut_between_words() {
        for (s, want) in [
            ("1:1", "1:1"),
            ("Design review", "DESIGN REVIEW"),
            ("Quarterly business review with everybody", "QUARTERLY"),
            ("Lunch & learn: compilers", "LUNCH & LEARN:"),
            ("Donaudampfschifffahrtsgesellschaft", "DONAUDAMPFSCHI"),
            ("🎂 Café", "CAFE"),
            ("Tea - with cake and more", "TEA - WITH"),
        ] {
            let got = short(s, 14);
            assert_eq!(got, want.trim_end_matches(':'), "{s}");
        }
    }
}
