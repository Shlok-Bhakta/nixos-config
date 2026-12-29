// Where a monitor can stand: against the laptop or another one, with enough of
// their edges shared for the pointer to get across.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// At least so much of an edge is shared.
const SHARED: i32 = 160;
/// Nearly in line is in line.
const NEAR: i32 = 90;
/// Put there by eye, it may be less: the pointer still gets across.
const LEAST: i32 = 40;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Side {
    Left,
    Right,
    Above,
    Below,
}

impl Rect {
    pub fn at(self, x: i32, y: i32) -> Rect {
        Rect { x, y, ..self }
    }

    pub fn meets(&self, o: &Rect) -> bool {
        self.x < o.x + o.w && o.x < self.x + self.w && self.y < o.y + o.h && o.y < self.y + self.h
    }

    fn off(&self, o: &Rect) -> i64 {
        let (dx, dy) = ((self.x - o.x) as i64, (self.y - o.y) as i64);
        dx * dx + dy * dy
    }

    /// Against that side of `o`, in the middle of it.
    pub fn on(self, side: Side, o: &Rect) -> Rect {
        let (mx, my) = (o.x + (o.w - self.w) / 2, o.y + (o.h - self.h) / 2);
        match side {
            Side::Left => self.at(o.x - self.w, my),
            Side::Right => self.at(o.x + o.w, my),
            Side::Above => self.at(mx, o.y - self.h),
            Side::Below => self.at(mx, o.y + o.h),
        }
    }

    /// The side of `o` it stands against, if it does.
    pub fn against(&self, o: &Rect) -> Option<Side> {
        let (rows, cols) = (self.y < o.y + o.h && o.y < self.y + self.h, self.x < o.x + o.w && o.x < self.x + self.w);
        match () {
            _ if rows && self.x == o.x + o.w => Some(Side::Right),
            _ if rows && self.x + self.w == o.x => Some(Side::Left),
            _ if cols && self.y == o.y + o.h => Some(Side::Below),
            _ if cols && self.y + self.h == o.y => Some(Side::Above),
            _ => None,
        }
    }

    /// Against that side of `o`, with what is `mine` along it level with
    /// what is `theirs` along `o`.
    pub fn level(self, mine: i32, side: Side, o: &Rect, theirs: i32) -> Rect {
        let r = self.on(side, o);
        let to = |at: i32, len: i32, edge: i32| (at + theirs - mine).clamp(at - len + LEAST, at + edge - LEAST);
        match side {
            Side::Left | Side::Right => r.at(r.x, to(o.y, self.h, o.h)),
            _ => r.at(to(o.x, self.w, o.w), r.y),
        }
    }

    /// Which side of `o` it is on.
    pub fn side(&self, o: &Rect) -> Side {
        // (By how far it is out there for its size.)
        let dx = (self.x * 2 + self.w - o.x * 2 - o.w) as f32 / (self.w + o.w).max(1) as f32;
        let dy = (self.y * 2 + self.h - o.y * 2 - o.h) as f32 / (self.h + o.h).max(1) as f32;
        match (dx.abs() >= dy.abs(), dx < 0.0, dy < 0.0) {
            (true, true, _) => Side::Left,
            (true, false, _) => Side::Right,
            (false, _, true) => Side::Above,
            (false, _, false) => Side::Below,
        }
    }
}

/// Along an edge: in line with one of its ends or its middle if nearly so, and
/// never past where they share too little.
fn along(at: i32, len: i32, from: i32, edge: i32) -> i32 {
    let least = SHARED.min(len).min(edge);
    let at = at.clamp(from - len + least, from + edge - least);
    [from, from + (edge - len) / 2, from + edge - len].into_iter().min_by_key(|l| (l - at).abs()).filter(|l| (l - at).abs() <= NEAR).unwrap_or(at)
}

/// The place nearest to where it was let go that touches one of the others and
/// covers none.
pub fn beside(want: Rect, others: &[Rect]) -> Rect {
    let mut best: Option<Rect> = None;
    for o in others {
        for side in [Side::Right, Side::Left, Side::Above, Side::Below] {
            let r = want.on(side, o);
            let r = match side {
                Side::Left | Side::Right => r.at(r.x, along(want.y, want.h, o.y, o.h)),
                _ => r.at(along(want.x, want.w, o.x, o.w), r.y),
            };
            if others.iter().any(|o| r.meets(o)) {
                continue;
            }
            if best.is_none_or(|b| r.off(&want) < b.off(&want)) {
                best = Some(r);
            }
        }
    }
    best.unwrap_or(want)
}

/// `was` with another size, against the same side of `o`, with the middle of it
/// where it was.
pub fn resized(was: Rect, size: Rect, o: Rect) -> Rect {
    let r = size.on(was.side(&o), &o);
    match was.side(&o) {
        Side::Left | Side::Right => r.at(r.x, was.y + (was.h - size.h) / 2),
        _ => r.at(was.x + (was.w - size.w) / 2, r.y),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const L: Rect = Rect { x: 0, y: 0, w: 1920, h: 1080 };
    const M: Rect = Rect { x: 0, y: 0, w: 2560, h: 1440 };

    #[test]
    fn it_stands_against_the_nearest_side() {
        assert_eq!(beside(M.at(1700, -200), &[L]), M.at(1920, -180), "nearly in the middle is in the middle");
        assert_eq!(beside(M.at(-2300, 400), &[L]), M.at(-2560, 400));
        assert_eq!(beside(M.at(300, -1300), &[L]), M.at(300, -1440));
        assert_eq!(beside(M.at(20, 1000), &[L]), M.at(0, 1080));
        // Not so far along that the pointer could not get there.
        assert_eq!(beside(M.at(3800, 1100), &[L]).y, 1080 - SHARED);
        assert_eq!(beside(L.at(2000, -1500), &[L]), L.at(1920 - SHARED, -1080));
        // Dropped on the laptop itself it still ends up beside it.
        assert!(!beside(M.at(-100, -50), &[L]).meets(&L));
    }

    #[test]
    fn two_never_cover_each_other() {
        let first = L.at(1920, 0);
        let second = beside(L.at(1900, 40), &[L, first]);
        assert!(!second.meets(&L) && !second.meets(&first), "{second:?}");
        assert_eq!(beside(L.at(3700, 40), &[L, first]), L.at(3840, 0));
    }

    #[test]
    fn it_knows_its_side() {
        for (r, s) in [(M.at(1920, -180), Side::Right), (M.at(-2560, 500), Side::Left), (M.at(-300, -1440), Side::Above), (M.at(700, 1080), Side::Below)] {
            assert_eq!(r.side(&L), s);
        }
    }
}
