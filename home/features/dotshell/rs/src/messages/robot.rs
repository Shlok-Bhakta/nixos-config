// Someone's picture: the one in the contacts, or else a small robot in dots,
// always the same one for the same person.
use crate::gfx::{Canvas, Pic};
use crate::theme::*;
use crate::ui::dots::icon_sized;
use crate::ui::draw::Rgba;
use crate::ui::rrect;

/// A head: `h` is metal, `e` the eyes, `m` the mouth, `a` what lights up on
/// top. (Eyes and mouth are holes in it: at this size that is what makes a
/// face of so few dots.)
const COLS: usize = 7;
type Rows = [[u8; COLS]; 7];

const TINTS: [Rgba; 9] = [MAUVE, BLUE, GREEN, PEACH, PINK, TEAL, YELLOW, SKY, LAVENDER];

const TOPS: [&[u8; COLS]; 6] = [b"...a...", b".a...a.", b"..a.a..", b"..aaa..", b".....a.", b".a....."];
/// Two rows of eyes.
const EYES: [[&[u8; COLS]; 2]; 7] = [
    [b"..e.e..", b"......."],
    [b"..e.e..", b"..e.e.."],
    [b".e...e.", b"......."],
    [b".e...e.", b".e...e."],
    [b".ee.ee.", b"......."],
    [b"..eee..", b"......."],
    [b".ee.ee.", b"..e.e.."],
];
const MOUTHS: [&[u8; COLS]; 5] = [b"..mmm..", b"...m...", b".m.m.m.", b".mmmmm.", b"..m.m.."];

fn hash(key: &str) -> u64 {
    // FNV-1a, and stirred: numbers differ in their last digits only.
    let h = key.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    let h = (h ^ h >> 33).wrapping_mul(0xff51afd7ed558ccd);
    h ^ h >> 33
}

pub fn tint(key: &str) -> Rgba {
    TINTS[(hash(key) % TINTS.len() as u64) as usize]
}

fn build(key: &str) -> Rows {
    let mut h = hash(key) / TINTS.len() as u64;
    let mut pick = |n: usize| {
        let i = (h % n as u64) as usize;
        h /= n as u64;
        i
    };
    let (top, eyes, mouth, brow, chin, ears) = (TOPS[pick(6)], EYES[pick(7)], MOUTHS[pick(5)], pick(2) == 0, pick(2) == 0, pick(3) != 0);
    let (full, round, slim) = (*b"hhhhhhh", *b".hhhhh.", *b".hhhhh.");
    let mut r: Rows = [*top, if brow { round } else { full }, full, full, full, full, if chin { round } else { full }];
    if !ears {
        // (A narrow one, with nothing but the row of the eyes standing out.)
        (r[4], r[5]) = (slim, slim);
    }
    for (y, over) in [(2, eyes[0]), (3, eyes[1]), (5, mouth)] {
        for (d, s) in r[y].iter_mut().zip(over).filter(|(_, s)| **s != b'.') {
            *d = *s;
        }
    }
    r
}

/// A round picture `d` across: the photo, or the robot.
pub fn face(pm: &mut Canvas, x: f32, y: f32, d: f32, key: &str, photo: Option<&Pic>) {
    if let Some(p) = photo {
        return crate::ui::image(pm, p, x, y, d, d, d / 2.0, 1.0);
    }
    let c = tint(key);
    rrect(pm, x, y, d, d, d / 2.0, c.a(0.15));
    // The dots as big as will go in whole pixels, so that all are alike.
    let (dot, gap) = if d >= 34.0 { (3.0, 1.0) } else { (2.0, 1.0) };
    let side = COLS as f32 * (dot + gap) - gap;
    let (ox, oy) = ((x + (d - side) / 2.0).round(), (y + (d - side) / 2.0 - 1.0).round());
    let rows = build(key);
    for (which, c) in [(b'h', c.a(0.9)), (b'a', TEXT)] {
        let lit: Vec<String> = rows.iter().map(|r| r.iter().map(|b| if *b == which { '#' } else { '.' }).collect()).collect();
        let lit: Vec<&str> = lit.iter().map(|s| s.as_str()).collect();
        icon_sized(pm, ox, oy, &lit, dot, gap, c, 0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everyone_has_a_robot_of_their_own() {
        assert_eq!(build("5550100"), build("5550100"));
        let all: std::collections::HashSet<(Rows, [u8; 3])> = (0..60).map(|i| format!("55501{i:05}")).map(|k| (build(&k), [tint(&k).0, tint(&k).1, tint(&k).2])).collect();
        assert!(all.len() >= 57, "{}", all.len());
        for (r, _) in &all {
            assert!(r[2..4].concat().contains(&b'e') && r[5].contains(&b'm') && r[0].contains(&b'a'));
        }
        if let Some(d) = std::env::var_os("DOTSHELL_LOOK") {
            let mut cv = Canvas::Cpu(tiny_skia::Pixmap::new(480, 200).unwrap());
            cv.fill(MANTLE);
            for i in 0..36 {
                let d = if i < 24 { 36.0 } else { 26.0 };
                face(&mut cv, 8.0 + (i % 12) as f32 * 39.0, 8.0 + (i / 12) as f32 * 44.0, d, &format!("55501{i:05}"), None);
            }
            cv.pixmap().unwrap().save_png(std::path::PathBuf::from(d).join("robots.png")).unwrap();
        }
    }
}
