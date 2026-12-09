// Bar dot-size study (branch bar-dots-study): alternative looks for the bar,
// picked with DOTSHELL_BAR_LOOK=<name> (default "current", which is exactly
// what the bar draws today). Only for `--shot bar` mockups.
use crate::art;
use std::sync::OnceLock;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Font {
    /// art::glyph, 5 wide x 8 tall, 2 columns between letters.
    Classic,
    /// A 3x5 LED-clock font, 1 column between letters, a 1-wide colon.
    Small,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ghost {
    None,
    /// Dim off-LEDs in each glyph's own cell (and each icon's box).
    Cells,
    /// One dim LED band across the whole strip, everything snapped to it.
    Band,
}

#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub name: &'static str,
    pub strip: u32,
    pub font: Font,
    /// Text and bar-icon dots.
    pub dot: f32,
    pub gap: f32,
    /// 5-row icons drawn for the coarse grid (else art::*).
    pub low_icons: bool,
    /// Corner radius as a share of the dot (0.3 today, 0.5 round).
    pub radius: f32,
    pub ghost: Ghost,
    /// Ring: diameter, dot count, dot size; the icon inside: dot, gap
    /// (gap 0 = today's solid squares).
    pub ring_d: f32,
    pub ring_n: usize,
    pub ring_dot: f32,
    pub in_dot: f32,
    pub in_gap: f32,
    /// Bloom on the icon inside a ring (none today).
    pub in_glow: f32,
    /// Cores grid and bead dots.
    pub grid_dot: f32,
    pub grid_gap: f32,
    /// Space between status items.
    pub spacing: f32,
    /// Leave the phone and body rings to their dropdowns.
    pub trim: bool,
}

pub const CURRENT: Look = Look {
    name: "current",
    strip: 32,
    font: Font::Classic,
    dot: 2.0,
    gap: 1.0,
    low_icons: false,
    radius: 0.3,
    ghost: Ghost::None,
    ring_d: 24.0,
    ring_n: 20,
    ring_dot: 2.0,
    in_dot: 2.0,
    in_gap: 0.0,
    in_glow: 0.0,
    grid_dot: 3.0,
    grid_gap: 1.0,
    spacing: 14.0,
    trim: false,
};

/// 3x5 glyphs: 3px dots, 2px gaps, the same 23px as today's text.
const SMALL: Look = Look { name: "small", strip: 32, font: Font::Small, dot: 3.0, gap: 2.0, low_icons: true, ring_d: 26.0, ring_n: 13, ring_dot: 3.0, in_dot: 2.0, in_gap: 1.0, grid_dot: 3.0, grid_gap: 2.0, ..CURRENT };
/// 3x5 at the launcher and panel headers' own 4px dot, 2px gap.
const SMALL4: Look = Look { name: "small4", strip: 36, font: Font::Small, dot: 4.0, gap: 2.0, low_icons: true, ring_d: 30.0, ring_n: 14, ring_dot: 3.0, in_dot: 2.0, in_gap: 1.0, grid_dot: 4.0, grid_gap: 2.0, spacing: 16.0, ..CURRENT };

pub const LED: Look = Look { name: "led", radius: 0.5, ring_d: 32.0, ring_n: 16, in_dot: 3.0, in_gap: 1.0, ..SMALL4 };

pub fn all() -> Vec<Look> {
    vec![
        CURRENT,
        // Same glyphs, a real 2px gap: dots show, but the 8-row font wants 30px.
        Look { name: "gap", strip: 36, dot: 2.0, gap: 2.0, ring_d: 28.0, ring_n: 16, ring_dot: 3.0, in_dot: 2.0, in_gap: 1.0, grid_dot: 3.0, grid_gap: 2.0, ..CURRENT },
        // Same glyphs, launcher-sized 3px dots: needs a much taller bar.
        Look { name: "tall", strip: 46, dot: 3.0, gap: 2.0, ring_d: 36.0, ring_n: 18, ring_dot: 3.0, in_dot: 2.0, in_gap: 1.0, grid_dot: 4.0, grid_gap: 2.0, spacing: 16.0, ..CURRENT },
        SMALL,
        // That, with round dots and dim off-LEDs in each glyph cell.
        Look { name: "small-ghost", radius: 0.5, ghost: Ghost::Cells, ..SMALL },
        // That, as one LED panel: an off-LED band the whole width.
        Look { name: "panel", radius: 0.5, ghost: Ghost::Band, ..SMALL },
        SMALL4,
        Look { name: "small4-round", radius: 0.5, ..SMALL4 },
        // The recommendation: small4-round with 32px rings, so the icon inside
        // can be 3px dots and still have air around it.
        LED,
        Look { name: "led-trim", trim: true, ..LED },
        // Its rings with sparse 2px icon dots and a bloom (too faint).
        Look { name: "led-in22", in_dot: 2.0, in_gap: 2.0, in_glow: 3.0, ..LED },
    ]
}

pub fn look() -> &'static Look {
    static L: OnceLock<Look> = OnceLock::new();
    L.get_or_init(|| {
        let want = std::env::var("DOTSHELL_BAR_LOOK").unwrap_or_default();
        all().into_iter().find(|l| l.name == want).unwrap_or(CURRENT)
    })
}

// ---- glyphs ---------------------------------------------------------------

/// A glyph as rows of '#'/'.' and its width in cells.
pub fn glyph(font: Font, ch: char) -> Vec<String> {
    match font {
        Font::Classic => art::glyph(ch).iter().map(|row| (1..6).map(|x| if row >> x & 1 == 1 { '#' } else { '.' }).collect()).collect(),
        Font::Small => small(ch).iter().map(|s| s.to_string()).collect(),
    }
}

/// Columns between letters.
pub fn spacing(font: Font) -> usize {
    match font {
        Font::Classic => 2,
        Font::Small => 1,
    }
}

pub fn rows(font: Font) -> usize {
    match font {
        Font::Classic => 8,
        Font::Small => 5,
    }
}

fn small(c: char) -> &'static [&'static str] {
    match c.to_ascii_uppercase() {
        '0' => &["###", "#.#", "#.#", "#.#", "###"],
        '1' => &[".#.", "##.", ".#.", ".#.", "###"],
        '2' => &["###", "..#", "###", "#..", "###"],
        '3' => &["###", "..#", ".##", "..#", "###"],
        '4' => &["#.#", "#.#", "###", "..#", "..#"],
        '5' => &["###", "#..", "###", "..#", "###"],
        '6' => &["###", "#..", "###", "#.#", "###"],
        '7' => &["###", "..#", "..#", ".#.", ".#."],
        '8' => &["###", "#.#", "###", "#.#", "###"],
        '9' => &["###", "#.#", "###", "..#", "###"],
        ':' => &[".", "#", ".", "#", "."],
        ' ' => &["..", "..", "..", "..", ".."],
        '-' => &["...", "...", "###", "...", "..."],
        'A' => &[".#.", "#.#", "###", "#.#", "#.#"],
        'M' => &["#...#", "##.##", "#.#.#", "#...#", "#...#"],
        'P' => &["##.", "#.#", "##.", "#..", "#.."],
        _ => &["###", "#.#", "#.#", "#.#", "###"],
    }
}

// ---- 5-row icons for the coarse grid --------------------------------------

pub const NOTE: &[&str] = &[".####", ".#..#", ".#..#", "##.##", "##.##"];
pub const CUP: &[&str] = &[".#.#..", "#####.", "####.#", "#####.", ".###.."];
pub const BT: &[&str] = &["..##.", "#.#.#", ".###.", "#.#.#", "..##."];
pub const BELL: &[&str] = &["..#..", ".###.", ".###.", "#####", "..#.."];
pub const WIFI: &[&str] = &[".aaaaa.", "a.....a", "..bbb..", ".b...b.", "...c..."];
pub const WIRED: &[&str] = &[".###.", "#####", "#...#", "#.#.#", "#####"];
pub const OFFLINE: &[&str] = &["#...#", ".#.#.", "..#..", ".#.#.", "#...#"];
// Inside rings.
pub const SUN: &[&str] = &["#.#.#", ".###.", "##.##", ".###.", "#.#.#"];
pub const SPEAKER: &[&str] = &["..#..", ".##.#", "###.#", ".##.#", "..#.."];
pub const BATTERY: &[&str] = &["####.", "#####", "####."];
pub const BOLT: &[&str] = &["..#", ".#.", "###", ".#.", "#.."];
pub const FORK: &[&str] = &["#.#.#", "#.#.#", "#####", "..#..", "..#.."];
pub const FOOT: &[&str] = &["##.", "##.", "...", ".##", ".##"];
pub const PHONE: &[&str] = &["###", "#.#", "#.#", "###", "###"];

/// The coarse-grid version of a bar icon, when the look wants one.
pub fn icon_for(rows: &'static [&'static str]) -> &'static [&'static str] {
    if !look().low_icons {
        return rows;
    }
    let pairs: [(&[&str], &[&str]); 14] = [
        (art::NOTE, NOTE),
        (art::CUP, CUP),
        (art::BT, BT),
        (art::BELL, BELL),
        (art::WIFI, WIFI),
        (art::WIRED, WIRED),
        (art::OFFLINE, OFFLINE),
        (art::SUN, SUN),
        (art::SPEAKER, SPEAKER),
        (art::BATTERY, BATTERY),
        (art::BOLT, BOLT),
        (art::FORK, FORK),
        (art::FOOT, FOOT),
        (art::PHONE, PHONE),
    ];
    pairs.iter().find(|(a, _)| *a == rows).map_or(rows, |p| p.1)
}
