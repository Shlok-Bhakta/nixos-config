// A QR code in the picture: what it says is taken in place of the words, or
// as their last line where it is a small part of what was taken. Who
// looks for one is this program once more, for that and no longer
// (`dotshell --codes`): a picture is anybody's, and one that is too much for
// the library is not to be the end of the shell.
use super::{held, lay::Word, talk, Leash};
use rxing::common::HybridBinarizer;
use rxing::multi::{qrcode::QRCodeMultiReader, MultipleBarcodeReader};
use rxing::{BinaryBitmap, DecodeHints, Luma8LuminanceSource, Point};
use serde_json::json;
use std::io::{Read, Write};
use std::process::Command;
use std::sync::Mutex;

/// Any smaller part of the picture, and it is the words that are wanted too.
const PART: f32 = 1.0 / 8.0;

/// Whether they are what the picture was taken for.
pub fn all(codes: &[Word], (w, h): (u32, u32)) -> bool {
    codes.iter().any(|c| (c.at[2] - c.at[0]) * (c.at[3] - c.at[1]) >= w as f32 * h as f32 * PART)
}

/// The codes in a picture, from the top. Blocks.
pub(super) fn codes(program: &std::ffi::OsStr, rgba: &[u8], (w, h): (u32, u32), leash: &Mutex<Leash>) -> Vec<Word> {
    let mut c = Command::new(program);
    c.arg("--codes");
    let grey: Vec<u8> = rgba.chunks_exact(4).map(|p| ((p[0] as u32 * 77 + p[1] as u32 * 150 + p[2] as u32 * 29) >> 8) as u8).collect();
    let Ok(out) = talk(c, &[format!("{w} {h}\n").as_bytes(), &grey], leash) else { return vec![] };
    let said: Vec<([f32; 4], String)> = serde_json::from_slice(&out).unwrap_or_default();
    // (A code may hold what no picture of words can: a key that a terminal obeys.)
    let plain = |t: String| t.chars().filter(|c| !hidden(*c)).collect::<String>().trim().to_string();
    let mut all: Vec<_> = said.into_iter().map(|(at, t)| (at, plain(t))).filter(|c| !c.1.is_empty()).collect();
    all.sort_by(|a, b| a.0[1].total_cmp(&b.0[1]));
    if held(leash).off {
        return vec![];
    }
    all.into_iter().enumerate().map(|(n, (at, text))| Word::alone(at, text, n as u32)).collect()
}

/// Nobody sees it, and it makes the text another one than it seems. (The joiner
/// of emoji, U+200D, is not one of them.)
fn hidden(c: char) -> bool {
    c.is_control() && !matches!(c, '\n' | '\t') || matches!(c, '\u{ad}' | '\u{61c}' | '\u{200b}' | '\u{200c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}' | '\u{e0000}'..='\u{e007f}')
}

/// What is there, dark on light or (as on this owner's screen) light on dark.
pub fn find(grey: &[u8], (w, h): (usize, usize)) -> Vec<([f32; 4], String)> {
    if w == 0 || h == 0 || grey.len() != w * h {
        return vec![];
    }
    let hints = DecodeHints { TryHarder: Some(true), ..Default::default() };
    let mut found = vec![];
    for turn in [0u8, 255] {
        let Ok(luma) = Luma8LuminanceSource::new(grey.iter().map(|v| v ^ turn).collect(), w as u32, h as u32) else { return vec![] };
        let all = QRCodeMultiReader::new().decode_multiple_with_hints(&mut BinaryBitmap::new(HybridBinarizer::new(luma)), &hints).unwrap_or_default();
        for c in all.iter().filter(|c| !c.getText().is_empty()) {
            let one = (square(c.getPoints()), c.getText().to_string());
            if !found.contains(&one) {
                found.push(one);
            }
        }
    }
    found
}

/// All of a code, from the middles of its corners: they are three and a half
/// squares in, which is about a sixth of the way between them.
fn square(points: &[Point]) -> [f32; 4] {
    let of = |f: fn(&Point) -> f32| points.iter().take(3).map(f).fold((f32::MAX, f32::MIN), |a, v| (a.0.min(v), a.1.max(v)));
    let ((l, r), (t, b)) = (of(|p| p.x), of(|p| p.y));
    let out = (r - l).max(b - t) / 6.0;
    [l - out, t - out, r + out, b + out]
}

/// `dotshell --codes`: a picture in, its codes out.
pub fn run() -> i32 {
    let mut b = vec![];
    if std::io::stdin().take(256 << 20).read_to_end(&mut b).is_err() {
        return 1;
    }
    let Some(end) = b.iter().position(|c| *c == b'\n') else { return 1 };
    let size: Vec<usize> = String::from_utf8_lossy(&b[..end]).split(' ').filter_map(|n| n.parse().ok()).collect();
    let &[w, h] = size.as_slice() else { return 1 };
    let all: Vec<_> = find(&b[end + 1..], (w, h)).into_iter().map(|(at, text)| json!([at, text])).collect();
    std::io::stdout().write_all(json!(all).to_string().as_bytes()).is_err() as i32
}
