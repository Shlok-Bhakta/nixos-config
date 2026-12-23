// What a clip is made of: pieces of films, one after the other, in numbers
// and nothing else. All of it counts in sixtieths of a second, which is what
// a film from Take has at most and what is written: `n` is one of what comes
// out, a and b are of the film a piece is from.

/// So many a second.
pub const RATE: u32 = 60;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Piece {
    /// The same for as long as it is that piece, wherever it goes.
    pub id: u32,
    /// Which film, and of it from a up to b.
    pub of: usize,
    pub a: u32,
    pub b: u32,
    /// Out of black and into it, over so many.
    pub ins: u32,
    pub outs: u32,
    /// It comes up over the last so many of the one before.
    pub over: u32,
    /// How loud it is, in hundredths of what it was; and if at all.
    pub loud: u32,
    pub mute: bool,
}

/// One picture of a film: which, and when in it.
pub type At = (usize, u32);

/// What is to be seen at a moment: of a film, so much of it (the rest is
/// black), and what comes up over that and how far it is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look {
    pub at: At,
    pub light: f32,
    pub over: Option<(At, f32)>,
}

impl Piece {
    pub fn whole(id: u32, of: usize, long: u32) -> Piece {
        Piece { id, of, a: 0, b: long, ins: 0, outs: 0, over: 0, loud: 100, mute: false }
    }

    pub fn long(&self) -> u32 {
        self.b - self.a
    }

    /// In hundredths, as it is heard.
    pub fn volume(&self) -> u32 {
        if self.mute { 0 } else { self.loud }
    }

    /// How much of its own light it has at its jth.
    fn light(&self, j: u32) -> f32 {
        let left = self.long() - j.min(self.long());
        let i = if j < self.ins { j as f32 / self.ins as f32 } else { 1.0 };
        // (Black is its last one, as it is the first of what comes out of it.)
        let o = if left <= self.outs { (left as f32 - 1.0).max(0.0) / self.outs as f32 } else { 1.0 };
        i.min(o)
    }
}

/// Where each begins; and, last, where all of it ends.
pub fn starts(p: &[Piece]) -> Vec<u32> {
    let mut at = 0;
    let mut v = Vec::with_capacity(p.len() + 1);
    for q in p {
        v.push(at - q.over.min(at));
        at = v[v.len() - 1] + q.long();
    }
    v.push(at);
    v
}

pub fn long(p: &[Piece]) -> u32 {
    *starts(p).last().unwrap_or(&0)
}

/// Which piece has `n`: the last one there. (The end is the last one's.)
pub fn at(p: &[Piece], n: u32) -> usize {
    starts(p)[..p.len()].iter().rposition(|s| *s <= n).unwrap_or(0)
}

pub fn look(p: &[Piece], n: u32) -> Option<Look> {
    let s = starts(p);
    let n = n.min(s.last()?.checked_sub(1)?);
    let i = at(p, n);
    let of = |i: usize| {
        let j = n - s[i];
        ((p[i].of, p[i].a + j), p[i].light(j))
    };
    let (top, light) = of(i);
    if n - s[i] < p[i].over {
        let (under, light) = of(i - 1);
        return Some(Look { at: under, light, over: Some((top, (n - s[i]) as f32 / p[i].over as f32)) });
    }
    Some(Look { at: top, light, over: None })
}

/// Fades that no longer fit are shortened, and those that make no sense go:
/// a piece that another comes up over does not go black there as well.
pub fn tidy(p: &mut [Piece]) {
    for i in 0..p.len() {
        if i == 0 {
            p[0].over = 0;
        } else {
            // (What one gives to its left it no longer has for its right.)
            let left = p[i - 1].long().saturating_sub(p[i - 1].over);
            p[i].over = p[i].over.min(left.saturating_sub(1)).min(p[i].long().saturating_sub(1));
            if p[i].over > 0 {
                p[i].ins = 0;
                p[i - 1].outs = 0;
            }
        }
    }
    for i in 0..p.len() {
        let taken = p[i].over + p.get(i + 1).map_or(0, |q| q.over);
        let q = &mut p[i];
        q.ins = q.ins.min(q.long());
        q.outs = q.outs.min((q.long() - 1).saturating_sub(q.ins.max(taken)));
    }
}

/// In two at `n`, if that is not between two already. `id`: the second one's.
pub fn split(p: &mut Vec<Piece>, n: u32, id: u32) -> bool {
    let s = starts(p);
    let i = at(p, n);
    let Some(q) = p.get(i).copied() else { return false };
    let j = n.saturating_sub(s[i]);
    // (Nor where two are over each other: neither is there alone; nor in a
    // fade, of which a half would be a whole one.)
    if j == 0 || j >= q.long() || j <= q.over && q.over > 0 || j < q.ins || j + q.outs >= q.long() {
        return false;
    }
    p[i].b = q.a + j;
    p[i].outs = 0;
    p.insert(i + 1, Piece { id, a: q.a + j, ins: 0, over: 0, ..q });
    tidy(p);
    true
}

/// It goes, and the rest closes up. The last one stays.
pub fn remove(p: &mut Vec<Piece>, i: usize) -> bool {
    if p.len() < 2 || i >= p.len() {
        return false;
    }
    p.remove(i);
    // (What came up over it came up over that, not over what is there now.)
    if let Some(q) = p.get_mut(i) {
        q.over = 0;
    }
    tidy(p);
    true
}

/// Others come in before the ith, or after the last.
pub fn put(p: &mut Vec<Piece>, i: usize, new: Vec<Piece>) {
    let i = i.min(p.len());
    if let Some(next) = p.get_mut(i) {
        next.over = 0;
    }
    p.splice(i..i, new);
    tidy(p);
}

/// To another place among the others.
pub fn shift(p: &mut Vec<Piece>, from: usize, to: usize) {
    if from == to || from >= p.len() {
        return;
    }
    let q = p.remove(from);
    if let Some(next) = p.get_mut(from) {
        next.over = 0;
    }
    let to = to.min(p.len());
    p.insert(to, Piece { over: 0, ..q });
    if let Some(next) = p.get_mut(to + 1) {
        next.over = 0;
    }
    tidy(p);
}

/// Its left end moves to `a` of its film, or its right one to `b`; `most` is
/// how much of that there is. One stays at least.
pub fn trim(p: &mut [Piece], i: usize, right: bool, to: i64, most: u32) {
    let q = &mut p[i];
    if right {
        q.b = to.clamp(q.a as i64 + 1, most.max(q.a + 1) as i64) as u32;
    } else {
        q.a = to.clamp(0, q.b as i64 - 1) as u32;
    }
    tidy(p);
}

/// One film as it was, from its first to its last?
pub fn untouched(p: &[Piece], long: u32) -> bool {
    matches!(p, [q] if q.of == 0 && (q.a, q.b, q.ins, q.outs, q.volume()) == (0, long, 0, 0, 100))
}
