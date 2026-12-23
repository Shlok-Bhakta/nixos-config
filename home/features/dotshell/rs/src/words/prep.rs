// A screenshot as the reader (words.rs) likes its pages: black on white,
// large and even. What it is trained on are scans of print; a terminal is
// thin light letters on dark, some of them dim, some red, some selected.
//
// Every pixel is measured against the ground next to it (flat colour over or
// under it), whichever of the two is the lighter, and how far it is off that
// is its ink; ink counts in proportion to the blackest near it, so that dim
// words are as black as the others. Then it is enlarged.

/// So many pixels of one colour in a row are ground, or in the middle of a
/// thick letter, which has the same ground nearer by. (Not fewer: the bars of
/// a heading's letters are as long, and it was read as hollow ones.)
const RUN: usize = 28;
/// This much apart is the same colour.
const SAME: i16 = 3;
/// How far the blackest near a pixel may be from it, and the least it counts
/// for: a page with nothing on it stays white.
const NEAR: (usize, usize) = (30, 8);
const FLOOR: u8 = 40;
/// White round it all.
pub const RIM: usize = 20;

/// In grey, white with black letters.
pub struct Page {
    pub px: Vec<u8>,
    pub w: usize,
    pub h: usize,
    /// So many of its pixels are one of the picture's.
    pub times: usize,
}

/// `rgba` is w x h, `k` pixels to one of the shell's.
pub fn page(rgba: &[u8], (w, h): (usize, usize), k: f32) -> Page {
    let ink = ink(rgba, w, h);
    let times = if k < 1.25 { 3 } else if k < 2.5 { 2 } else { 1 };
    enlarge(&ink, w, h, times)
}

/// Which pixels are ground.
fn flat(rgba: &[u8], w: usize, h: usize) -> Vec<bool> {
    let same = |a: usize, b: usize| (0..3).all(|c| (rgba[a * 4 + c] as i16 - rgba[b * 4 + c] as i16).abs() <= SAME);
    let mut out = vec![false; w * h];
    for y in 0..h {
        let mut from = 0;
        for x in 1..=w {
            if x < w && same(y * w + x - 1, y * w + x) {
                continue;
            }
            if x - from >= RUN.min(w) {
                for i in y * w + from..y * w + x {
                    out[i] = y == 0 || y + 1 == h || same(i - w, i) || same(i, i + w);
                }
            }
            from = x;
        }
    }
    out
}

/// The colour there is most of.
fn most(rgba: &[u8]) -> [u8; 3] {
    let mut n = vec![0u32; 1 << 15];
    for p in rgba.chunks_exact(4) {
        n[(p[0] as usize >> 3) << 10 | (p[1] as usize >> 3) << 5 | p[2] as usize >> 3] += 1;
    }
    let i = (0..n.len()).max_by_key(|i| n[*i]).unwrap_or(0);
    [i >> 10, i >> 5 & 31, i & 31].map(|v| (v * 8 + 4) as u8)
}

/// How far each pixel is off its ground, 0-255, with the blackest near it as
/// 255.
fn ink(rgba: &[u8], w: usize, h: usize) -> Vec<u8> {
    let flat = flat(rgba, w, h);
    let all = most(rgba);
    let color = |i: usize| [rgba[i * 4], rgba[i * 4 + 1], rgba[i * 4 + 2]];
    // The next row with ground in it, below: from the bottom up. The one
    // above is found on the way down.
    const NONE: u32 = u32::MAX;
    let mut below = vec![NONE; w * h];
    for y in (0..h).rev() {
        for x in 0..w {
            let i = y * w + x;
            below[i] = if flat[i] { y as u32 } else if y + 1 < h { below[i + w] } else { NONE };
        }
    }
    let mut above = vec![NONE; w];
    let mut ink = vec![0u8; w * h];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if flat[i] {
                above[x] = y as u32;
            }
            let (up, down) = (above[x], below[i]);
            let at = match (up, down) {
                (NONE, NONE) => None,
                (u, NONE) => Some(u),
                (NONE, d) => Some(d),
                (u, d) => Some(if y as u32 - u <= d - y as u32 { u } else { d }),
            };
            let (p, g) = (color(i), at.map_or(all, |r| color(r as usize * w + x)));
            ink[i] = (0..3).map(|c| p[c].abs_diff(g[c])).max().unwrap_or(0);
        }
    }
    let peak = widest(&ink, w, h, NEAR);
    ink.iter_mut().zip(peak).for_each(|(v, m)| *v = (*v as u32 * 255 / m.max(FLOOR) as u32).min(255) as u8);
    ink
}

/// The largest value within `rx` and `ry` of each. (By windows of twice the
/// size each time; two that overlap make up the last.)
fn widest(v: &[u8], w: usize, h: usize, (rx, ry): (usize, usize)) -> Vec<u8> {
    let pass = |v: &[u8], lines: usize, step: usize, r: usize| -> Vec<u8> {
        // `lines` steps of `step` values: as rows of `step`, or one row.
        let n = 2 * r + 1;
        let pad = r * step;
        let mut a = vec![0u8; pad + lines * step + pad];
        a[pad..pad + lines * step].copy_from_slice(v);
        let mut size = 1;
        while size * 2 <= n {
            let by = size * step;
            for i in 0..a.len() - by {
                a[i] = a[i].max(a[i + by]);
            }
            size *= 2;
        }
        let rest = (n - size) * step;
        (0..lines * step).map(|i| a[i].max(a[i + rest])).collect()
    };
    let mut rows = Vec::with_capacity(w * h);
    for row in v.chunks_exact(w) {
        rows.extend(pass(row, w, 1, rx));
    }
    pass(&rows, h, w, ry)
}

/// `n` times as large and turned to black on white, with a rim. (Cubic: the
/// letters' edges stay edges.)
fn enlarge(ink: &[u8], w: usize, h: usize, n: usize) -> Page {
    let (pw, ph) = (w * n + 2 * RIM, h * n + 2 * RIM);
    let mut px = vec![255u8; pw * ph];
    if n == 1 {
        for (row, to) in ink.chunks_exact(w).zip(px.chunks_exact_mut(pw).skip(RIM)) {
            row.iter().zip(&mut to[RIM..]).for_each(|(v, o)| *o = 255 - v);
        }
        return Page { px, w: pw, h: ph, times: n };
    }
    let cubic = |t: f32| {
        let t = t.abs();
        if t < 1.0 { (1.5 * t - 2.5) * t * t + 1.0 } else if t < 2.0 { ((-0.5 * t + 2.5) * t - 4.0) * t + 2.0 } else { 0.0 }
    };
    // For each of the n places in a pixel: where its four begin, and weights.
    let taps: Vec<(isize, [f32; 4])> = (0..n)
        .map(|i| {
            let at = (i as f32 + 0.5) / n as f32 - 0.5;
            let from = at.floor() as isize - 1;
            (from, std::array::from_fn(|j| cubic(at - (from + j as isize) as f32)))
        })
        .collect();
    let wide: Vec<Vec<f32>> = ink
        .chunks_exact(w)
        .map(|row| {
            let of = |x: isize| row[x.clamp(0, w as isize - 1) as usize] as f32;
            (0..w * n).map(|x| { let (f, k) = taps[x % n]; let a = (x / n) as isize + f; k[0] * of(a) + k[1] * of(a + 1) + k[2] * of(a + 2) + k[3] * of(a + 3) }).collect()
        })
        .collect();
    for y in 0..h * n {
        let (f, k) = taps[y % n];
        let r: [&Vec<f32>; 4] = std::array::from_fn(|j| &wide[((y / n) as isize + f + j as isize).clamp(0, h as isize - 1) as usize]);
        let to = &mut px[(y + RIM) * pw + RIM..][..w * n];
        for (x, o) in to.iter_mut().enumerate() {
            let v = k[0] * r[0][x] + k[1] * r[1][x] + k[2] * r[2][x] + k[3] * r[3][x];
            *o = (255.5 - v).clamp(0.0, 255.0) as u8;
        }
    }
    Page { px, w: pw, h: ph, times: n }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dim_words_on_any_ground_are_black_on_white() {
        let (w, h) = (120usize, 40usize);
        let mut px = vec![0u8; w * h * 4];
        for (i, p) in px.chunks_exact_mut(4).enumerate() {
            let (x, y) = (i % w, i / w);
            // Dark on the left, a light plate on the right; a letter's stem
            // on each, one of them dim.
            let c = match (x < 60, y > 12 && y < 26 && (x == 30 || x == 90)) {
                (true, false) => [30, 30, 46],
                (true, true) => [108, 112, 134],
                (false, false) => [249, 226, 175],
                (false, true) => [17, 17, 27],
            };
            p.copy_from_slice(&[c[0], c[1], c[2], 255]);
        }
        let p = page(&px, (w, h), 1.0);
        assert_eq!((p.w, p.h, p.times), (w * 3 + 40, h * 3 + 40, 3));
        let at = |x: usize, y: usize| p.px[(y * 3 + 1 + RIM) * p.w + x * 3 + 1 + RIM];
        assert!(at(30, 20) < 20 && at(90, 20) < 20, "{} {}", at(30, 20), at(90, 20));
        assert!([5, 20, 50, 70, 80, 110].iter().all(|x| at(*x, 20) > 240));
        // Where nothing is, nothing becomes of it.
        let p = page(&[7, 8, 9, 255].repeat(25), (5, 5), 1.5);
        assert!(p.times == 2 && p.px.iter().all(|v| *v == 255));
    }

    #[test]
    fn the_largest_near_is_what_a_slow_search_finds() {
        let (w, h) = (37usize, 11usize);
        let v: Vec<u8> = (0..w * h).map(|i| (i * 7919 % 251) as u8 / if i % 5 == 0 { 1 } else { 4 }).collect();
        let got = widest(&v, w, h, (6, 2));
        for y in 0..h {
            for x in 0..w {
                let want = (y.saturating_sub(2)..(y + 3).min(h)).flat_map(|r| (x.saturating_sub(6)..(x + 7).min(w)).map(move |c| (r, c))).map(|(r, c)| v[r * w + c]).max().unwrap();
                assert_eq!(got[y * w + x], want, "{x} {y}");
            }
        }
    }
}
