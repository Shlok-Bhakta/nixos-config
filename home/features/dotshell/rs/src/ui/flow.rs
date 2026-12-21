// A column of things that come, go, grow and trade places while everything
// under them follows: the notification panel's cards and the toasts. Every
// item owns the height of its slot, and an item's place is the sum of the
// slots above it; so the last item's end is the column's height, and a
// card's bottom edge and its contents cannot run on different clocks.
//
// Nothing here ever jumps: a value asked to go elsewhere on its way starts
// again from where it is.
use crate::view::out_cubic;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Curve {
    /// Quick, then settling; never past its end.
    Out,
    /// Gathering speed: things that leave.
    In,
    /// As fast as it was let go.
    Even,
}

/// A value on its way to another.
#[derive(Clone, Copy, Debug)]
pub struct Glide {
    from: f32,
    to: f32,
    /// None: it has arrived.
    run: Option<(Instant, Duration, Curve)>,
}

impl Glide {
    pub fn still(v: f32) -> Glide {
        Glide { from: v, to: v, run: None }
    }

    /// Off to `to` from wherever it is now, after `delay`.
    pub fn go(&mut self, to: f32, now: Instant, delay: u64, ms: u64, curve: Curve) {
        let at = self.get(now);
        *self = Glide { from: at, to, run: (at != to).then(|| (now + Duration::from_millis(delay), Duration::from_millis(ms.max(1)), curve)) };
    }

    /// As go(), unless it is already headed there.
    pub fn toward(&mut self, to: f32, now: Instant, ms: u64) {
        if self.to != to {
            self.go(to, now, 0, ms, Curve::Out);
        }
    }

    pub fn get(&self, now: Instant) -> f32 {
        let Some((at, ms, curve)) = self.run else { return self.to };
        let t = (now.saturating_duration_since(at).as_secs_f32() / ms.as_secs_f32()).min(1.0);
        if t >= 1.0 {
            return self.to;
        }
        let e = match curve {
            Curve::Out => out_cubic(t),
            Curve::In => t * t * t,
            Curve::Even => t,
        };
        self.from + (self.to - self.from) * e
    }

    /// Where it is going (or is).
    pub fn end(&self) -> f32 {
        self.to
    }

    pub fn busy(&self, now: Instant) -> bool {
        self.run.is_some_and(|(at, ms, _)| now < at + ms)
    }
}

/// How an item comes in.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Enter {
    /// Its gap opens and it slides in from the right.
    Arrive,
    /// Fades in where it stands, its room opening after so many ms, over so
    /// many: on the clock of what it takes over from.
    Appear(u64, u64),
    /// Out from behind the one above, the nth to do so.
    Fan(u32),
}

/// How an item goes.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Leave {
    /// Off to the right, or on the way it was being dragged.
    Slide,
    /// Back behind the one above, over so many ms.
    Tuck(u64),
    /// Everything goes: the nth to fade, each where it stands (at this
    /// height in the column), while the room they had folds as one.
    Sweep(u32, f32),
}

pub const RESIZE_MS: u64 = 200;
pub const GAP_MS: u64 = 180;
/// When the room of one that slid off starts to close, and for how long.
pub const FOLD: (u64, u64) = (80, 160);
/// The same for all of them at once (Leave::Sweep).
pub const FOLD_ALL: (u64, u64) = (160, 240);
/// A click on something that moved this recently is not meant for it.
const SETTLE: Duration = Duration::from_millis(200);

pub struct Item<K, T> {
    pub key: K,
    pub val: T,
    /// Its slot's height, spacing included.
    h: Glide,
    /// Pushed sideways this far.
    x: Glide,
    a: Glide,
    /// Still this far from its place (after trading places).
    dy: Glide,
    leaving: Option<Leave>,
    /// It lines up with its slot's end while that opens: it comes from
    /// behind the one above.
    under: bool,
    shifted: Option<Instant>,
}

impl<K, T> Item<K, T> {
    pub fn going(&self) -> bool {
        self.leaving.is_some()
    }
    /// On its way out with all the others.
    pub fn swept(&self) -> bool {
        matches!(self.leaving, Some(Leave::Sweep(..)))
    }
    /// Its place was given to another less than SETTLE ago.
    pub fn unsettled(&self, now: Instant) -> bool {
        self.shifted.is_some_and(|t| now.saturating_duration_since(t) < SETTLE)
    }
    fn busy(&self, now: Instant) -> bool {
        self.h.busy(now) || self.x.busy(now) || self.a.busy(now) || self.dy.busy(now)
    }
}

/// Where an item is right now.
#[derive(Clone, Copy, Debug)]
pub struct Spot {
    pub x: f32,
    pub y: f32,
    /// The slot's height.
    pub h: f32,
    pub alpha: f32,
    pub under: bool,
}

pub struct Flow<K, T> {
    pub items: Vec<Item<K, T>>,
    begun: bool,
}

impl<K, T> Default for Flow<K, T> {
    fn default() -> Self {
        Flow { items: vec![], begun: false }
    }
}

impl<K: Clone + PartialEq, T> Flow<K, T> {
    /// The column as it should be: (key, value, slot height), top to bottom.
    /// New ones come in as `enter` says, missing ones go as `leave` says
    /// (those already leaving go on as they were), the rest glide. The first
    /// time everything is simply there, unless `arrive`. `hold`: the item
    /// the view keeps still on screen, if it scrolls.
    pub fn sync(&mut self, want: Vec<(K, T, f32)>, now: Instant, arrive: bool, hold: Option<&K>, enter: impl Fn(&K) -> Enter, leave: impl Fn(&K, &T) -> Leave) {
        let first = !std::mem::replace(&mut self.begun, true) && !arrive;
        let tops = self.tops(now);
        let was: Vec<(K, f32)> = self.items.iter().map(|i| i.key.clone()).zip(tops).collect();
        let ends: Vec<(K, f32)> = self.ends();
        let mut old: Vec<Option<Item<K, T>>> = std::mem::take(&mut self.items).into_iter().map(Some).collect();
        let mut next: Vec<Item<K, T>> = Vec::with_capacity(want.len() + 2);
        // What stood above each one that is on its way out, nearest first.
        let order: Vec<K> = was.iter().map(|w| w.0.clone()).collect();
        for (key, val, h) in want {
            match old.iter_mut().find(|o| o.as_ref().is_some_and(|i| i.key == key)).and_then(Option::take) {
                Some(mut i) => {
                    i.val = val;
                    if i.leaving.take().is_some() {
                        // Back again before it was gone.
                        i.a.go(1.0, now, 0, 140, Curve::Out);
                        i.x.go(0.0, now, 0, 160, Curve::Out);
                    }
                    i.h.toward(h, now, RESIZE_MS);
                    next.push(i);
                }
                None => {
                    let mut i = Item { key, val, h: Glide::still(h), x: Glide::still(0.0), a: Glide::still(1.0), dy: Glide::still(0.0), leaving: None, under: false, shifted: None };
                    if !first {
                        i.h = Glide::still(0.0);
                        i.a = Glide::still(0.0);
                        match enter(&i.key) {
                            Enter::Arrive => {
                                i.h.go(h, now, 0, GAP_MS, Curve::Out);
                                i.a.go(1.0, now, 40, 140, Curve::Out);
                                i.x = Glide::still(24.0);
                                i.x.go(0.0, now, 0, GAP_MS, Curve::Out);
                            }
                            Enter::Fan(n) => {
                                let wait = 20 * n.min(5) as u64;
                                i.under = true;
                                i.h.go(h, now, wait, RESIZE_MS - wait, Curve::Out);
                                i.a.go(1.0, now, wait, 90, Curve::Out);
                            }
                            Enter::Appear(wait, ms) => {
                                i.h.go(h, now, wait, ms, Curve::Out);
                                i.a.go(1.0, now, wait + 40, ms - 40, Curve::Out);
                            }
                        }
                    }
                    next.push(i);
                }
            }
        }
        // Those on their way out stay under what they were under (and under
        // what has just come in there: it may be what they tuck behind).
        for n in 0..old.len() {
            let Some(mut i) = old[n].take() else { continue };
            if i.leaving.is_none() {
                let how = leave(&i.key, &i.val);
                i.go(how, now);
            }
            if !i.busy(now) {
                continue;
            }
            let mut at = order[..n].iter().rev().find_map(|k| next.iter().position(|o| o.key == *k)).map_or(0, |p| p + 1);
            while next.get(at).is_some_and(|o| !order.contains(&o.key)) {
                at += 1;
            }
            next.insert(at, i);
        }
        self.items = next;
        // Whoever stands elsewhere now (trading places) glides from where
        // it was.
        let tops = self.tops(now);
        for (i, top) in self.items.iter_mut().zip(tops) {
            if let Some((_, y)) = was.iter().find(|w| w.0 == i.key) {
                if (y - top).abs() > 0.5 {
                    let dy = i.dy.get(now) + y - top;
                    i.dy = Glide::still(dy);
                    i.dy.go(0.0, now, 0, RESIZE_MS, Curve::Out);
                }
            }
        }
        // Who is about to be somewhere else on screen.
        let after = self.ends();
        let moved = |k: &K| {
            let y = |v: &[(K, f32)]| v.iter().find(|e| e.0 == *k).map(|e| e.1);
            Some(y(&after)? - y(&ends)?)
        };
        let held = hold.and_then(moved).unwrap_or(0.0);
        for i in &mut self.items {
            if moved(&i.key).is_some_and(|d| (d - held).abs() > 3.0) {
                i.shifted = Some(now);
            }
        }
    }

    /// Where each item will come to rest (those leaving take no room).
    fn ends(&self) -> Vec<(K, f32)> {
        let mut y = 0.0;
        self.items
            .iter()
            .filter(|i| i.leaving.is_none())
            .map(|i| {
                let top = y;
                y += i.h.end();
                (i.key.clone(), top)
            })
            .collect()
    }

    fn tops(&self, now: Instant) -> Vec<f32> {
        let mut y = 0.0;
        self.items
            .iter()
            .map(|i| {
                let top = match i.leaving {
                    Some(Leave::Sweep(_, at)) => at,
                    _ => y + i.dy.get(now),
                };
                y += i.h.get(now);
                top
            })
            .collect()
    }

    /// The column's height now.
    pub fn height(&self, now: Instant) -> f32 {
        self.items.iter().map(|i| i.h.get(now)).sum()
    }

    /// Where everything is.
    pub fn spots(&self, now: Instant) -> Vec<Spot> {
        self.tops(now)
            .into_iter()
            .zip(&self.items)
            .map(|(y, i)| Spot { x: i.x.get(now), y, h: i.h.get(now), alpha: i.a.get(now), under: i.under && i.h.busy(now) })
            .collect()
    }

    /// Those `goes` picks leave together (Leave::Sweep), seen through a
    /// window from `top` to `top + view`. What it does not show takes no
    /// room from here on, so its edge follows the fold from the start; the
    /// window is to be at 0 after this.
    pub fn sweep(&mut self, top: f32, view: f32, now: Instant, goes: impl Fn(&T) -> bool) {
        let tops = self.tops(now);
        let mut n = 0;
        for (i, y) in self.items.iter_mut().zip(tops) {
            if i.leaving.is_some() || !goes(&i.val) {
                continue;
            }
            let h = i.h.get(now);
            let shown = ((y + h).min(top + view) - y.max(top)).max(0.0);
            i.h = Glide::still(shown);
            if shown == 0.0 {
                i.a = Glide::still(0.0);
            }
            i.go(Leave::Sweep(n, y - top), now);
            n += (shown > 0.0) as u32;
        }
    }

    pub fn busy(&self, now: Instant) -> bool {
        self.items.iter().any(|i| i.busy(now))
    }

    fn stays(&mut self, key: &K) -> Option<&mut Item<K, T>> {
        self.items.iter_mut().find(|i| i.leaving.is_none() && i.key == *key)
    }

    /// A finger (or the pointer) holds it `x` from its place, that faded.
    pub fn drag(&mut self, key: &K, x: f32, alpha: f32) {
        if let Some(i) = self.stays(key) {
            i.x = Glide::still(x);
            i.a = Glide::still(alpha);
        }
    }

    /// Let go of, and staying: back to its place.
    pub fn settle(&mut self, key: &K, now: Instant) {
        if let Some(i) = self.stays(key) {
            i.x.go(0.0, now, 0, 160, Curve::Out);
            i.a.go(1.0, now, 0, 160, Curve::Out);
        }
    }

    /// Where an item comes to rest, and how tall its slot is there.
    pub fn rest(&self, key: &K) -> Option<(f32, f32)> {
        let y = self.ends().into_iter().find(|e| e.0 == *key)?.1;
        Some((y, self.items.iter().find(|i| i.leaving.is_none() && i.key == *key)?.h.end()))
    }

    /// The column's height at rest.
    pub fn end(&self) -> f32 {
        self.items.iter().filter(|i| i.leaving.is_none()).map(|i| i.h.end()).sum()
    }
}

impl<K, T> Item<K, T> {
    fn go(&mut self, how: Leave, now: Instant) {
        self.leaving = Some(how);
        match how {
            Leave::Slide => {
                let x = self.x.get(now);
                if x.abs() > 8.0 && !self.x.busy(now) {
                    self.x.go(x + 160.0 * x.signum(), now, 0, 120, Curve::Even);
                } else {
                    self.x.go(x + 48.0, now, 0, 120, Curve::In);
                }
                self.a.go(0.0, now, 0, 120, Curve::In);
                self.h.go(0.0, now, FOLD.0, FOLD.1, Curve::Out);
            }
            Leave::Tuck(ms) => {
                self.under = true;
                self.a.go(0.0, now, 0, ms / 2, Curve::Out);
                self.h.go(0.0, now, 0, ms, Curve::Out);
            }
            Leave::Sweep(n, _) => {
                let wait = 25 * n.min(6) as u64;
                let x = self.x.get(now);
                self.x.go(x + 32.0, now, wait, 120, Curve::In);
                self.a.go(0.0, now, wait, 120, Curve::In);
                self.h.go(0.0, now, FOLD_ALL.0, FOLD_ALL.1, Curve::Out);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn a_glide_turns_round_without_a_snap_or_an_overshoot() {
        let t0 = Instant::now();
        let mut g = Glide::still(100.0);
        g.go(300.0, t0, 0, 200, Curve::Out);
        let mut last = 100.0;
        for k in 0..=5 {
            let v = g.get(t0 + ms(k * 16));
            assert!(v >= last && v <= 300.0);
            last = v;
        }
        // Mid-way it is asked back to 50: on from where it is, and never past.
        let turn = t0 + ms(80);
        let at = g.get(turn);
        g.toward(50.0, turn, 200);
        assert_eq!(g.get(turn), at);
        let mut last = at;
        for k in 0..=20 {
            let v = g.get(turn + ms(k * 16));
            assert!(v <= last && v >= 50.0, "{v}");
            last = v;
        }
        assert_eq!(last, 50.0);
        assert!(!g.busy(turn + ms(200)));
        // Asked for what it is already doing, it does not start again.
        let b = g;
        g.toward(50.0, turn + ms(400), 200);
        assert_eq!((b.from, b.to), (g.from, g.to));
        assert!(!g.busy(turn + ms(400)));
    }

    type F = Flow<u32, ()>;
    fn sync(f: &mut F, want: &[(u32, f32)], now: Instant) {
        f.sync(want.iter().map(|w| (w.0, (), w.1)).collect(), now, false, None, |_| Enter::Arrive, |_, _| Leave::Slide);
    }

    #[test]
    fn the_column_follows_without_a_jump_through_arrivals_and_exits() {
        let t0 = Instant::now();
        let mut f = F::default();
        sync(&mut f, &[(1, 80.0), (2, 100.0)], t0);
        // There at once the first time.
        assert_eq!(f.height(t0), 180.0);
        assert!(!f.busy(t0));
        // A frame at a time: arrivals, a removal and a growth, each while
        // the one before is still under way.
        let mut h = 180.0;
        let mut y2 = 80.0;
        let mut end = t0;
        for k in 0..80u64 {
            let now = t0 + ms(k * 16);
            match k {
                2 => sync(&mut f, &[(3, 90.0), (1, 80.0), (2, 100.0)], now),
                6 => sync(&mut f, &[(3, 90.0), (2, 100.0)], now),
                9 => sync(&mut f, &[(4, 60.0), (3, 90.0), (2, 160.0)], now),
                14 => sync(&mut f, &[(2, 160.0)], now),
                _ => {}
            }
            let v = f.height(now);
            assert!((v - h).abs() < 60.0, "frame {k}: {h} to {v}");
            h = v;
            let n = f.items.iter().position(|i| i.key == 2).unwrap();
            let y = f.spots(now)[n].y;
            assert!((y - y2).abs() < 60.0, "frame {k}: {y2} to {y}");
            y2 = y;
            end = now;
        }
        // Everything done: no frames, no ghosts after the next look.
        assert!(!f.busy(end));
        assert_eq!(h, 160.0);
        sync(&mut f, &[(2, 160.0)], end);
        assert_eq!(f.items.len(), 1);
    }

    #[test]
    fn trading_places_glides_and_a_ghost_keeps_its_place() {
        let t0 = Instant::now();
        let mut f = F::default();
        sync(&mut f, &[(1, 50.0), (2, 50.0), (3, 50.0)], t0);
        sync(&mut f, &[(3, 50.0), (1, 50.0), (2, 50.0)], t0);
        let at = |f: &F, k: u32, now| f.spots(now)[f.items.iter().position(|i| i.key == k).unwrap()].y;
        assert_eq!((at(&f, 3, t0), at(&f, 1, t0)), (100.0, 0.0));
        let done = t0 + ms(200);
        assert_eq!((at(&f, 3, done), at(&f, 1, done)), (0.0, 50.0));
        // 1 goes: its ghost stays between 3 and 2 while it fades.
        sync(&mut f, &[(3, 50.0), (2, 50.0)], done);
        assert_eq!(f.items.iter().map(|i| i.key).collect::<Vec<_>>(), [3, 1, 2]);
        assert!(f.items[1].going());
        // Until 200 ms on, 2 is not to be clicked; 3 never moved.
        assert!(f.items[2].unsettled(done + ms(150)) && !f.items[0].unsettled(done));
        assert!(!f.items[2].unsettled(done + ms(201)));
    }
}
