// The hourglass: LEDs, each a grain of sand or an empty place of the glass.
// Where the grains lie follows from how many have fallen; nothing is kept
// between frames. Turned over when a timer starts.
use crate::gfx::Canvas;
use crate::theme::*;
use crate::ui::draw::{dots, Rgba};

/// Half its width, and how deep a bulb is, in LEDs (the neck apart).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    pub half: i32,
    pub deep: i32,
    /// So deep the sand lies at the start.
    full: i32,
}

pub const BIG: Size = Size { half: 7, deep: 11, full: 9 };
pub const TINY: Size = Size { half: 3, deep: 5, full: 4 };

/// Unlit: there, barely.
const EMPTY: Rgba = Rgba(49, 50, 68, 1.0);

impl Size {
    /// How wide the glass is `d` LEDs from its neck, from the middle.
    fn wide(self, d: i32) -> i32 {
        // (Its shoulders are round.)
        d.min(self.half) - (d == self.deep && self.half > 3) as i32
    }
    /// One bulb's places, by distance from the neck and from the middle.
    fn bulb(self) -> impl Iterator<Item = (i32, i32)> {
        (1..=self.deep).flat_map(move |d| (-self.wide(d)..=self.wide(d)).map(move |x| (d, x)))
    }
    pub fn grains(self) -> usize {
        self.bulb().filter(|c| c.0 <= self.full).count()
    }
    /// The LEDs' rows, the caps with them, and columns.
    pub fn rows(self) -> i32 {
        2 * self.deep + 3
    }
    pub fn cols(self) -> i32 {
        2 * self.half + 1
    }
    /// The places the sand has above the neck, the first to go first: from
    /// the top, and a dip in the middle.
    fn above(self) -> Vec<(i32, i32)> {
        self.sorted(self.bulb().filter(|c| c.0 <= self.full).collect(), 0.35)
    }
    /// Those it comes to lie in under it, the first first: a heap.
    fn below(self) -> Vec<(i32, i32)> {
        let mut v = self.sorted(self.bulb().collect(), 0.55);
        v.truncate(self.grains());
        v
    }
    fn sorted(self, mut v: Vec<(i32, i32)>, steep: f32) -> Vec<(i32, i32)> {
        let key = |c: &(i32, i32)| c.0 as f32 + (self.half - c.1.abs()) as f32 * steep;
        v.sort_by(|a, b| key(b).total_cmp(&key(a)).then(a.1.abs().cmp(&b.1.abs())).then(a.1.cmp(&b.1)));
        v
    }
}

/// How it stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sand {
    /// So many grains are down.
    pub down: usize,
    /// One on its way: how far, 0-1.
    pub falling: Option<f32>,
    /// Being turned over: 0-1.
    pub turn: f32,
    pub color: Rgba,
}

/// Every LED: its column and row (the neck in the middle), lit or not.
fn cells(s: Size, sand: &Sand) -> Vec<(i32, i32, bool)> {
    let mut v = vec![];
    let above = s.above();
    let mut top: Vec<_> = above.iter().skip(sand.down).copied().collect();
    let mut low: Vec<_> = s.below().into_iter().take(sand.down).collect();
    top.sort();
    low.sort();
    for (d, x) in s.bulb() {
        v.push((x, -d, top.binary_search(&(d, x)).is_ok()));
        v.push((x, d, low.binary_search(&(d, x)).is_ok()));
    }
    // The grain on its way, from the neck to the heap.
    let heap = low.iter().filter(|c| c.1 == 0).map(|c| c.0).min().unwrap_or(s.deep + 1);
    let at = sand.falling.map(|k| (k.clamp(0.0, 0.999) * heap as f32) as i32);
    v.push((0, 0, at == Some(0) || sand.turn == 0.0 && sand.falling.is_some()));
    if let Some(c) = at.and_then(|at| v.iter_mut().find(|c| c.0 == 0 && c.1 == at)) {
        c.2 = true;
    }
    v
}

/// Draws it with its middle at (cx, cy), an LED every `pitch`.
pub fn draw(cv: &mut Canvas, cx: f32, cy: f32, pitch: f32, s: Size, sand: &Sand) {
    let led = (pitch * 0.72).max(2.0);
    let (sin, cos) = if sand.turn > 0.0 { (sand.turn * std::f32::consts::PI).sin_cos() } else { (0.0, 1.0) };
    let put = |v: &mut Vec<(f32, f32)>, x: i32, y: i32| {
        let (x, y) = (x as f32 * pitch, y as f32 * pitch);
        let (x, y) = (cx + x * cos - y * sin - led / 2.0, cy + x * sin + y * cos - led / 2.0);
        // (At rest every LED is as sharp as the next.)
        v.push(if sand.turn > 0.0 { (x, y) } else { (x.round(), y.round()) });
    };
    let (mut empty, mut lit, mut cap) = (vec![], vec![], vec![]);
    for (x, y, on) in cells(s, sand) {
        put(if on { &mut lit } else { &mut empty }, x, y);
    }
    for x in -s.half..=s.half {
        put(&mut cap, x, -s.deep - 1);
        put(&mut cap, x, s.deep + 1);
    }
    dots(cv, &empty, led, EMPTY, 0.0, 0);
    dots(cv, &cap, led, OVERLAY1, 0.0, 0);
    dots(cv, &lit, led, sand.color, 3.0, 1);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_grain_is_lost() {
        for s in [BIG, TINY] {
            let n = s.grains();
            for down in 0..=n {
                let c = cells(s, &Sand { down, falling: None, turn: 0.0, color: PEACH });
                assert_eq!(c.iter().filter(|c| c.2).count(), n, "{down} of {n}");
                assert_eq!(c.iter().filter(|c| c.2 && c.1 > 0).count(), down);
            }
        }
    }

    #[test]
    fn sand_never_hangs_in_the_air() {
        for s in [BIG, TINY] {
            for down in 0..=s.grains() {
                let c = cells(s, &Sand { down, falling: None, turn: 0.0, color: PEACH });
                let lit = |x: i32, y: i32| c.iter().any(|c| (c.0, c.1) == (x, y) && c.2);
                for &(x, y, on) in c.iter().filter(|c| c.1 > 0 && c.1 < s.deep) {
                    // (Its shoulders are narrower than what is over them.)
                    assert!(!on || lit(x, y + 1) || y + 1 == s.deep, "{down}: {x} {y}");
                }
            }
        }
    }
}
