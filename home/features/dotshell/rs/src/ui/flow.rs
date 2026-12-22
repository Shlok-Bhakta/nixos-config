// A column of things that come, go, grow and trade places while everything
// under them follows: the notification panel's cards and the toasts. The
// whole column is one layout on its way to another, on one clock: every top,
// every height and the column's own end are the same share of the way there.
// So nothing overlaps or turns back on its way, whatever cuts in: asked for
// something else half-way, all of it starts again from where it is.
//
// Only what an item does by itself (fading, sliding in and out) has clocks
// of its own.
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

    /// What it counts from has moved: the same way, so much further on.
    pub fn shift(&mut self, by: f32) {
        self.from += by;
        self.to += by;
    }

    /// Where it is going (or is).
    pub fn end(&self) -> f32 {
        self.to
    }

    pub fn busy(&self, now: Instant) -> bool {
        self.run.is_some_and(|(at, ms, _)| now < at + ms)
    }
}

/// How an item comes in. (Its room opens on the column's clock.)
#[derive(Clone, PartialEq, Debug)]
pub enum Enter<K> {
    /// Covers this one, which goes, from the right on, and has its place
    /// from the start. (It is solid all the while: what two cards say
    /// never mixes.)
    Over(K),
    /// Lay under this one, which goes: there at once.
    Under(K),
    /// Slides in from the right.
    Arrive,
    /// Fades in where it stands, after so many ms.
    Appear(u64),
    /// Out from behind the one above, the nth to do so.
    Fan(u32),
}

/// How an item goes.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Leave {
    /// Off to the right, or on the way it was being dragged.
    Slide,
    /// Back behind the one above.
    Tuck,
    /// Everything goes: the nth to fade, each where it stands (at this
    /// height in the column), while the room they had folds as one.
    Sweep(u32, f32),
}

/// How long the column takes to settle: when something in it changes height,
/// folds away, comes, goes, or all of it goes (that and leaving after a wait,
/// so that what goes is seen going).
pub const RESIZE: (u64, u64) = (0, 200);
pub const TUCK: (u64, u64) = (0, 160);
pub const GAP: (u64, u64) = (0, 180);
pub const FOLD: (u64, u64) = (80, 160);
pub const FOLD_ALL: (u64, u64) = (160, 240);
/// A click on something that moved this recently is not meant for it.
const SETTLE: Duration = Duration::from_millis(200);

/// Something on its way from one place to another, on the column's clock,
/// both in whole pixels.
#[derive(Clone, Copy, Debug)]
struct Way(f32, f32);

/// How far edges with these distances to go have come, in whole pixels.
/// Rounded each by itself, two that move while the distance between them
/// changes would flutter by a pixel against each other. So the one with the
/// shortest way is rounded, and each longer one is that and a rounded rest:
/// no edge ever turns back, and no distance between two either.
struct Steps {
    /// (how far to go, how far it has come), shortest first, one way and
    /// the other.
    on: Vec<(f32, f32)>,
}

impl Steps {
    fn new(ways: impl Iterator<Item = f32>, e: f32) -> Steps {
        let mut all: Vec<f32> = ways.collect();
        all.sort_by(|a, b| a.abs().total_cmp(&b.abs()));
        let (mut down, mut up) = ((0.0, 0.0), (0.0, 0.0));
        let on = all
            .into_iter()
            .map(|d| {
                let last = if d >= 0.0 { &mut down } else { &mut up };
                *last = (d, last.1 + ((d - last.0) * e).round());
                *last
            })
            .collect();
        Steps { on }
    }
    fn at(&self, way: f32) -> f32 {
        self.on.iter().find(|s| s.0 == way).map_or(0.0, |s| s.1)
    }
}

/// The column as it is on its way: every top, height, height with what is
/// behind it, and the end, in whole pixels.
struct Laid {
    y: Vec<f32>,
    tall: Vec<f32>,
    whole: Vec<f32>,
    end: f32,
}

pub struct Item<K, T> {
    pub key: K,
    pub val: T,
    y: Way,
    /// Its own height, and what is behind it (a stack's edges).
    tall: Way,
    edge: Way,
    /// The space it keeps under it, at rest.
    gap: f32,
    /// Pushed sideways this far.
    x: Glide,
    a: Glide,
    leaving: Option<Leave>,
    /// Going, it lies with the one that has its place now, and whether on
    /// top of that.
    with: Option<(K, bool)>,
    /// It lines up with its slot's end while that opens: it comes from
    /// behind the one above.
    under: bool,
    /// Its alpha says how much of it, from the right, there is instead.
    wipe: bool,
    /// Its slot is still opening for the first time.
    coming: bool,
    shifted: Option<Instant>,
}

/// An item as it should be, its heights in whole pixels.
pub struct Want<K, T> {
    pub key: K,
    pub val: T,
    pub tall: f32,
    pub edge: f32,
    pub gap: f32,
}

impl<K, T> Item<K, T> {
    pub fn going(&self) -> bool {
        self.leaving.is_some()
    }
    /// On its way out with all the others.
    pub fn swept(&self) -> bool {
        matches!(self.leaving, Some(Leave::Sweep(..)))
    }
    /// It moved less than SETTLE ago.
    pub fn unsettled(&self, now: Instant) -> bool {
        self.shifted.is_some_and(|t| now.saturating_duration_since(t) < SETTLE)
    }
    fn fading(&self, now: Instant) -> bool {
        self.x.busy(now) || self.a.busy(now)
    }
}

/// Where an item is right now, in whole pixels.
#[derive(Clone, Copy, Debug)]
pub struct Spot {
    pub x: f32,
    pub y: f32,
    /// Its height, and with what is behind it.
    pub tall: f32,
    pub whole: f32,
    /// How much of that there is room for (coming or going, not all).
    pub room: f32,
    pub alpha: f32,
    /// Not faded: this much of it is there, from the right.
    pub wipe: bool,
    pub under: bool,
    /// Its height is changing.
    pub growing: bool,
}

pub struct Flow<K, T> {
    pub items: Vec<Item<K, T>>,
    /// Where the column ends (the last one's space under it included).
    end: Way,
    /// The clock: 0 before it, 1 after.
    clock: Glide,
    begun: bool,
    /// The item that stands still on screen while the view is scrolled.
    pub base: Option<K>,
    /// How far down the column the view begins, and how much of it shows.
    pub view: (f32, f32),
    /// What `base` gives way by on the way: at an end of the column it
    /// cannot quite stay where it is.
    give: f32,
    /// How many times it set off.
    pub runs: u32,
}

impl<K, T> Default for Flow<K, T> {
    fn default() -> Self {
        Flow { items: vec![], end: Way(0.0, 0.0), clock: Glide::still(1.0), begun: false, base: None, view: (0.0, f32::MAX), give: 0.0, runs: 0 }
    }
}

impl<K: Clone + PartialEq, T> Flow<K, T> {
    /// The column as it should be, top to bottom. New ones come in as
    /// `enter` says, missing ones go as `leave` says (those already leaving
    /// go on as they were), and if anything's place changes for it the
    /// column settles over `(wait, ms)`: without the wait if it is moving
    /// already. The first time everything is simply there, unless `arrive`.
    /// `hold`: what the view keeps still on screen, if it scrolls: the first
    /// of these that is still there.
    pub fn sync(&mut self, want: Vec<Want<K, T>>, now: Instant, arrive: bool, hold: &[K], enter: impl Fn(&K) -> Enter<K>, leave: impl Fn(&K, &T) -> Leave, settle: (u64, u64)) {
        let first = !std::mem::replace(&mut self.begun, true) && !arrive;
        let moving = self.clock.busy(now);
        // Where it all is now, should it have to start again from there.
        let l = self.laid(now);
        let here: Vec<(K, [f32; 3])> = self.items.iter().enumerate().map(|(n, i)| (i.key.clone(), [l.y[self.host(i).unwrap_or(n)], l.tall[n], l.whole[n] - l.tall[n]])).collect();
        // Those that still come from behind another: how far they stick out.
        let peep: Vec<(K, f32)> = self.items.iter().zip(self.spots(now, 0.0)).filter(|(i, s)| s.under && i.coming && s.room < s.whole).map(|(i, s)| (i.key.clone(), s.room - s.whole)).collect();
        // Where each one ends on screen now, the space under it included.
        let ended: Vec<(K, f32)> = self.items.iter().zip(self.spots(now, 0.0)).map(|(i, s)| (i.key.clone(), if s.room < 1.0 { s.y } else { s.y + s.room + i.gap })).collect();
        if !moving {
            self.items.iter_mut().for_each(|i| i.coming = false);
        }
        let ends: Vec<(K, f32)> = self.items.iter().filter(|i| !i.going()).map(|i| (i.key.clone(), i.y.1)).collect();
        // What stood above each one that is on its way out, nearest first.
        let order: Vec<K> = self.items.iter().map(|i| i.key.clone()).collect();
        let mut old: Vec<Option<Item<K, T>>> = std::mem::take(&mut self.items).into_iter().map(Some).collect();
        // (Faded away it is gone, whatever else still moves: should it come
        // back it comes anew.)
        old.iter_mut().filter(|o| o.as_ref().is_some_and(|i| i.going() && i.a.end() == 0.0 && !i.a.busy(now))).for_each(|o| *o = None);
        let mut next: Vec<Item<K, T>> = Vec::with_capacity(want.len() + 2);
        // (key, where to, height, edge) for all that stays.
        let mut to = vec![];
        let mut y = 0.0;
        // Where one that comes in opens: at the end of what is above it now.
        let mut open = 0.0f32;
        // Those whose place goes to another: (it, the other, it is over that).
        let mut swaps: Vec<(K, K, bool)> = vec![];
        for w in want {
            let at = (y, w.tall, w.edge);
            y += w.tall + w.edge + w.gap;
            match old.iter_mut().find(|o| o.as_ref().is_some_and(|i| i.key == w.key)).and_then(Option::take) {
                Some(mut i) => {
                    i.val = w.val;
                    i.gap = w.gap;
                    if i.leaving.take().is_some() {
                        // (One that lies with another has all the room it wants.)
                        i.coming = i.with.take().is_none();
                        // Back again before it was gone.
                        i.a.go(1.0, now, 0, 140, Curve::Out);
                        i.x.go(0.0, now, 0, 160, Curve::Out);
                    }
                    open = open.max(ended.iter().find(|o| o.0 == i.key).map_or(0.0, |o| o.1));
                    next.push(i);
                }
                None => {
                    let still = |v| Way(v, v);
                    let mut i = Item { key: w.key, val: w.val, y: still(if first { at.0 } else { open }), tall: still(w.tall), edge: still(w.edge), gap: w.gap, x: Glide::still(0.0), a: Glide::still(1.0), leaving: None, with: None, under: false, wipe: false, coming: !first, shifted: None };
                    if !first {
                        i.a = Glide::still(0.0);
                        let how = enter(&i.key);
                        if let Enter::Over(k) | Enter::Under(k) = &how {
                            if let Some((_, h)) = here.iter().find(|h| h.0 == *k) {
                                (i.y.0, i.tall.0, i.edge.0) = (h[0], h[1], h[2]);
                                i.coming = false;
                            }
                            swaps.push((k.clone(), i.key.clone(), matches!(how, Enter::Under(_))));
                        }
                        match how {
                            Enter::Over(_) => {
                                i.wipe = true;
                                i.a.go(1.0, now, 0, GAP.1, Curve::Out);
                            }
                            Enter::Under(_) => i.a = Glide::still(1.0),
                            Enter::Arrive => {
                                i.a.go(1.0, now, 40, 140, Curve::Out);
                                i.x = Glide::still(24.0);
                                i.x.go(0.0, now, 0, GAP.1, Curve::Out);
                            }
                            Enter::Fan(n) => {
                                i.under = true;
                                i.a.go(1.0, now, 20 * n.min(5) as u64, 90, Curve::Out);
                            }
                            Enter::Appear(wait) => i.a.go(1.0, now, wait + 40, 160, Curve::Out),
                        }
                    }
                    next.push(i);
                }
            }
            to.push(at);
        }
        let end = y;
        let mut to: Vec<Option<(f32, f32, f32)>> = to.into_iter().map(Some).collect();
        // Those on their way out stay under what they were under (and under
        // what has just come in there: it may be what they tuck behind).
        for n in 0..old.len() {
            let Some(mut i) = old[n].take() else { continue };
            if i.leaving.is_none() {
                let how = leave(&i.key, &i.val);
                i.go(how, now);
                if let Some((_, to, over)) = swaps.iter().find(|s| s.0 == i.key) {
                    i.with = Some((to.clone(), *over));
                    if !over {
                        // Covered before it goes.
                        i.under = false;
                        i.a.go(0.0, now, GAP.1, 1, Curve::Even);
                    }
                }
            }
            if !i.fading(now) && !moving {
                continue;
            }
            let mut at = order[..n].iter().rev().find_map(|k| next.iter().position(|o| o.key == *k)).map_or(0, |p| p + 1);
            while next.get(at).is_some_and(|o| !order.contains(&o.key)) {
                at += 1;
            }
            next.insert(at, i);
            to.insert(at, None);
        }
        self.items = next;
        // Where all of it goes. What leaves folds away to the end of what
        // stays above it.
        let mut above = 0.0;
        let to: Vec<(f32, f32, f32)> = self
            .items
            .iter()
            .zip(to)
            .map(|(i, t)| match t {
                Some(t) => {
                    above = t.0 + t.1 + t.2 + i.gap;
                    t
                }
                None => (above, i.tall.1, i.edge.1),
            })
            .collect();
        let same = self.end.1 == end && self.items.iter().zip(&to).all(|(i, t)| (i.y.1, i.tall.1, i.edge.1) == *t);
        if first {
            self.end = Way(end, end);
            self.items.iter_mut().zip(&to).for_each(|(i, t)| (i.y, i.tall, i.edge) = (Way(t.0, t.0), Way(t.1, t.1), Way(t.2, t.2)));
        } else if !same {
            for (i, t) in self.items.iter_mut().zip(&to) {
                if let Some((_, h)) = here.iter().find(|h| h.0 == i.key) {
                    (i.y.0, i.tall.0, i.edge.0) = (h[0], h[1], h[2]);
                }
                // (One that also grows from here on goes on from where it is
                // seen: lined up with an end that moves as its own height
                // does, it would shake by a pixel.)
                if let Some((_, up)) = peep.iter().find(|p| p.0 == i.key).filter(|_| i.tall.0 != t.1) {
                    i.y.0 += up;
                    (i.coming, i.under) = (false, false);
                }
                (i.y.1, i.tall.1, i.edge.1) = *t;
            }
            self.end = Way(l.end, end);
            self.runs += 1;
            self.clock = Glide::still(0.0);
            self.clock.go(1.0, now, if moving { 0 } else { settle.0 }, settle.1, Curve::Out);
        }
        // Who is about to be somewhere else on screen.
        let moved = |k: &K, to: f32| ends.iter().find(|e| e.0 == *k).map(|e| to - e.1);
        // (Mid-way it stays the one it was: from another everything else would
        // be rounded anew.)
        if !same || !moving {
            self.base = hold.iter().find(|k| self.items.iter().any(|i| !i.going() && i.key == **k)).cloned();
            self.give = 0.0;
            if self.base.is_some() {
                let to = self.view.0 + self.stillness();
                self.give = (to - to.clamp(0.0, (end - self.view.1).max(0.0))).round();
            }
        }
        let held = self.base.as_ref().and_then(|k| self.items.iter().find(|i| i.key == *k)).and_then(|i| moved(&i.key, i.y.1)).unwrap_or(0.0);
        for i in self.items.iter_mut().filter(|i| !i.going()) {
            if moved(&i.key, i.y.1).is_some_and(|d| (d - held).abs() > 3.0) {
                i.shifted = Some(now);
            }
        }
    }

    /// How far a view goes down the column for that to stand still.
    fn stillness(&self) -> f32 {
        self.base.as_ref().and_then(|k| self.items.iter().find(|i| !i.going() && i.key == *k)).map_or(0.0, |i| i.y.1 - i.y.0 - self.give)
    }

    /// How far of that it has gone.
    pub fn slid(&self, now: Instant) -> f32 {
        -self.steps(now).at(-self.stillness())
    }

    /// Where everything is on its way, seen from what stands still on
    /// screen: the column's top, or the item a scrolled view is held by.
    fn laid(&self, now: Instant) -> Laid {
        let e = self.clock.get(now);
        let still = self.stillness();
        let way = |w: Way| w.1 - w.0 - still;
        let (steps, edges) = (self.steps(now), Item::edges);
        // (Told from the column's top, which a view pushed against that end
        // shows without a move.)
        let top = steps.at(-still);
        let at = |w: Way| w.0 + steps.at(way(w)) - top;
        let alone = |w: Way| w.0 + (way(w) * e).round() - top;
        let mut l = Laid { y: vec![], tall: vec![], whole: vec![], end: at(self.end) };
        for i in &self.items {
            let [y, b, w] = if i.going() { edges(i).map(alone) } else { edges(i).map(at) };
            l.y.push(y);
            l.tall.push(b - y);
            l.whole.push(w - y);
        }
        l
    }

    /// (What leaves is rounded by itself: it may be gone before the rest is
    /// there, and must not move that.)
    fn steps(&self, now: Instant) -> Steps {
        let still = self.stillness();
        let all = self.items.iter().filter(|i| !i.going()).flat_map(Item::edges).chain([Way(0.0, 0.0), self.end]);
        Steps::new(all.map(|w| w.1 - w.0 - still), self.clock.get(now))
    }

    /// The column's height now.
    pub fn height(&self, now: Instant) -> f32 {
        self.laid(now).end
    }

    /// Where everything is, to hold a scrolled view by.
    pub fn tops(&self, now: Instant) -> Vec<f32> {
        self.laid(now).y
    }

    /// Where everything is in a window that begins `off` down the column.
    /// (To the pixel.)
    pub fn spots(&self, now: Instant, off: f32) -> Vec<Spot> {
        // (Once for all of them: rounded each by itself, those above the
        // window and those in it would go different ways at a half.)
        let off = off.round();
        let busy = self.clock.busy(now);
        let l = self.laid(now);
        let (tops, end) = (l.y.iter().map(|y| (y - off).round()).collect::<Vec<_>>(), (l.end - off).round());
        self.items
            .iter()
            .enumerate()
            .map(|(n, i)| {
                let (y, tall, whole) = (tops[n], l.tall[n], l.whole[n]);
                // Up to what comes next: of those that were under it and will
                // be (not swept away: they stay where they are), whoever is
                // nearest. One that comes in waits only for those that make
                // way for it.
                let under = |o: &Item<K, T>| match o.going() {
                    true => i.going() && !o.swept() && o.with.is_none() && o.y.0 > i.y.0,
                    false => o.y.0 >= i.y.0 && (i.going() || o.y.1 >= o.y.0),
                };
                let next = (n + 1..self.items.len()).filter(|k| under(&self.items[*k])).map(|k| tops[k]).fold(end, f32::min);
                let (y, room) = match i.leaving {
                    Some(Leave::Sweep(_, at)) => ((at - off).round(), whole),
                    None if !i.coming || !busy => (y, whole),
                    _ => (y, (next - i.gap - y).clamp(0.0, whole)),
                };
                // With the one that has its place, and no taller than that.
                let (y, room) = self.host(i).map_or((y, room), |h| (tops[h], whole.min(l.whole[h])));
                Spot { x: i.x.get(now), y, tall, whole, room, alpha: i.a.get(now), wipe: i.wipe, under: i.under && busy, growing: busy && i.tall.0 != i.tall.1 }
            })
            .collect()
    }

    /// The one that has a leaving one's place, if that is still here.
    fn host(&self, i: &Item<K, T>) -> Option<usize> {
        let (k, _) = i.with.as_ref().filter(|_| i.going())?;
        self.items.iter().position(|o| !o.going() && o.key == *k)
    }

    /// What is drawn over what, the undermost first. Those leaving are under
    /// all the rest, but one whose place another has goes with that: right
    /// under it, or over it. Of the rest, those with the longest way are the
    /// undermost: crossing the column in a few frames they pass behind what
    /// stands still, and never flash over it. As far, the higher is over.
    pub fn order(&self) -> Vec<usize> {
        let host = |i: &Item<K, T>| Some((self.host(i)?, i.with.as_ref()?.1));
        let mut order: Vec<usize> = (0..self.items.len()).rev().filter(|n| self.items[*n].going() && host(&self.items[*n]).is_none()).collect();
        let mut stay: Vec<usize> = (0..self.items.len()).rev().filter(|n| !self.items[*n].going()).collect();
        let still = self.stillness();
        stay.sort_by(|a, b| {
            let way = |n: usize| (self.items[n].y.1 - self.items[n].y.0 - still).abs();
            way(*b).total_cmp(&way(*a))
        });
        for n in stay {
            let with = |over: bool| (0..self.items.len()).rev().filter(move |g| host(&self.items[*g]) == Some((n, over)));
            order.extend(with(false).chain([n]).chain(with(true)));
        }
        order
    }

    /// Those `goes` picks leave together (Leave::Sweep), seen through a
    /// window from `top` to `top + view`. What it does not show takes no
    /// room from here on, so its edge follows the fold from the start; the
    /// window is to be at 0 after this. (The next sync folds the room.)
    pub fn sweep(&mut self, top: f32, view: f32, now: Instant, goes: impl Fn(&T) -> bool) {
        let top = top.round();
        let spots = self.spots(now, top);
        let l = self.laid(now);
        let mut n = 0;
        for (at, (i, s)) in self.items.iter_mut().zip(&spots).enumerate() {
            // What stays is seen from the window's new place.
            i.y = Way((l.y[at] - top).round(), i.y.1 - top);
            (i.tall.0, i.edge.0) = (l.tall[at], l.whole[at] - l.tall[at]);
            if i.going() || !goes(&i.val) {
                continue;
            }
            let shown = s.y + s.room > 0.0 && s.y < view;
            if !shown {
                i.a = Glide::still(0.0);
            }
            i.go(Leave::Sweep(n, s.y), now);
            n += shown as u32;
        }
        self.end = Way((l.end - top).round().min(view), -1.0);
        self.clock = Glide::still(0.0);
    }

    pub fn busy(&self, now: Instant) -> bool {
        self.clock.busy(now) || self.items.iter().any(|i| i.fading(now))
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

    /// Where an item comes to rest, and how tall it is there.
    pub fn rest(&self, key: &K) -> Option<(f32, f32)> {
        self.items.iter().find(|i| i.leaving.is_none() && i.key == *key).map(|i| (i.y.1, i.tall.1 + i.edge.1))
    }

    /// The column's height at rest.
    pub fn end(&self) -> f32 {
        self.end.1
    }
}

impl<K, T> Item<K, T> {
    /// Its top, the card's lower edge, and that of all of it.
    fn edges(&self) -> [Way; 3] {
        let (a, b) = (Way(self.y.0, self.y.1), Way(self.y.0 + self.tall.0, self.y.1 + self.tall.1));
        [a, b, Way(b.0 + self.edge.0, b.1 + self.edge.1)]
    }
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
            }
            Leave::Tuck => {
                self.under = true;
                self.a.go(0.0, now, 0, 90, Curve::Out);
            }
            Leave::Sweep(n, _) => {
                let wait = 25 * n.min(6) as u64;
                let x = self.x.get(now);
                self.x.go(x + 32.0, now, wait, 120, Curve::In);
                self.a.go(0.0, now, wait, 120, Curve::In);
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
        f.sync(want.iter().map(|w| Want { key: w.0, val: (), tall: w.1, edge: 0.0, gap: 0.0 }).collect(), now, false, &[], |_| Enter::Arrive, |_, _| Leave::Slide, RESIZE);
    }

    /// Scrolled by halves of a pixel, all of them go the same way: no gap is
    /// now one more, now one less.
    #[test]
    fn a_slow_scroll_leaves_the_gaps_as_they_are() {
        let (t0, mut f) = (Instant::now(), F::default());
        sync(&mut f, &[(1, 90.0), (2, 90.0), (3, 90.0)], t0);
        for k in 0..200 {
            let s = f.spots(t0 + ms(2000), k as f32 / 2.0);
            assert!(s.windows(2).all(|w| w[1].y - w[0].y == 90.0), "{k}: {:?}", s.iter().map(|s| s.y).collect::<Vec<_>>());
        }
    }

    /// What is held but cannot stay, for the column ends there, goes to where
    /// it can be on the way, as everything else does: none of it turns back.
    #[test]
    fn what_gives_way_at_the_end_does_so_on_the_way() {
        let (t0, mut f) = (Instant::now(), F::default());
        let go = |f: &mut F, want: &[u32], now| f.sync(want.iter().map(|k| Want { key: *k, val: (), tall: 90.0, edge: 0.0, gap: 0.0 }).collect(), now, false, &[4], |_| Enter::Arrive, |_, _| Leave::Slide, RESIZE);
        go(&mut f, &[1, 2, 3, 4, 5], t0);
        f.view = (240.0, 200.0);
        go(&mut f, &[9, 1, 2, 3, 4], t0);
        let mut seen: Vec<Vec<f32>> = vec![];
        for k in 0..20 {
            let now = t0 + ms(k * 16);
            let off = 240.0 + f.slid(now);
            seen.push([2, 3, 4].iter().map(|k| f.items.iter().position(|i| i.key == *k).map(|n| f.tops(now)[n] - off).unwrap()).collect());
        }
        let last = seen[seen.len() - 1].clone();
        assert_eq!(last, [-70.0, 20.0, 110.0]);
        for w in seen.windows(2) {
            assert!(w[0].iter().zip(&w[1]).all(|(a, b)| b >= a && b - a < 40.0), "{seen:?}");
        }
        // (And it began at once, not when there was no more way.)
        assert!(seen[4][2] > 70.0, "{seen:?}");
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
            let y = f.spots(now, 0.0)[n].y;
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
    fn no_edge_and_no_distance_ever_turns_back_by_itself() {
        let mut seed = 7u32;
        let mut dice = |n: u32| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 16) % n
        };
        for round in 0..400 {
            let mut now = Instant::now();
            let mut f = Flow::<u32, u32>::default();
            // (key, height, edge, gap)
            let mut list: Vec<(u32, f32, f32, f32)> = vec![];
            let (mut id, mut next) = (0, 0);
            let mut held: Vec<u32> = vec![];
            // Everything on screen by name: where, which way it last went.
            let mut seen = std::collections::HashMap::<(u32, u32), (f32, f32)>::new();
            for frame in 0..160 {
                now += ms(16);
                let asked = frame == next;
                if asked {
                    next += 1 + dice(16);
                    match dice(5) {
                        0 | 1 => {
                            id += 1;
                            list.insert(dice(list.len() as u32 + 1) as usize, (id, 60.0 + dice(140) as f32, 9.0 * dice(2) as f32, 4.0 + 6.0 * dice(2) as f32));
                        }
                        2 if !list.is_empty() => _ = list.remove(dice(list.len() as u32) as usize),
                        3 if !list.is_empty() => {
                            let at = dice(list.len() as u32) as usize;
                            (list[at].1, list[at].2) = (60.0 + dice(200) as f32, 9.0 - list[at].2);
                        }
                        _ if !list.is_empty() => {
                            let one = list.remove(dice(list.len() as u32) as usize);
                            list.insert(0, one);
                        }
                        _ => {}
                    }
                    held = if dice(2) == 0 { list.iter().skip(dice(4) as usize).map(|i| i.0).collect() } else { vec![] };
                }
                let base = f.base;
                let was: Vec<_> = f.items.iter().zip(f.laid(now).y).filter(|(i, _)| !i.going() || i.a.get(now) > 0.0).map(|(i, y)| (i.key, y)).collect();
                let want = list.iter().map(|w| Want { key: w.0, val: 0, tall: w.1, edge: w.2, gap: w.3 }).collect();
                f.sync(want, now, true, &held, |_| Enter::Arrive, |_, _| Leave::Slide, [RESIZE, TUCK, GAP, FOLD, FOLD_ALL][round % 5]);
                // Starting again moves nothing.
                for (i, y) in f.items.iter().zip(f.laid(now).y) {
                    assert!(was.iter().find(|w| w.0 == i.key).is_none_or(|w| w.1 == y), "{round}.{frame}: {} jumps", i.key);
                }
                // Seen from the one the view is held by.
                let off = f.base.and_then(|k| f.items.iter().position(|i| i.key == k && !i.going())).map_or(0.0, |n| f.tops(now)[n]);
                let l = f.laid(now);
                let mut edges = vec![((0, 1), l.end - off), ((0, 2), l.end)];
                let stay: Vec<usize> = (0..f.items.len()).filter(|n| !f.items[*n].going()).collect();
                for &n in &stay {
                    let k = f.items[n].key;
                    edges.extend([((k, 2), l.y[n] - off), ((k, 3), l.y[n] + l.tall[n] - off), ((k, 4), l.y[n] + l.whole[n] - off), ((k, 5), l.tall[n])]);
                    // And from the column's top and its end, which a view may
                    // be pushed against.
                    edges.extend([((k, 6), l.y[n]), ((k, 7), l.y[n] - l.end)]);
                }
                for w in stay.windows(2) {
                    edges.push(((f.items[w[0]].key, 1000 + f.items[w[1]].key), l.y[w[1]] - l.y[w[0]] - l.tall[w[0]]));
                }
                let mut then = std::collections::HashMap::new();
                for (name, v) in edges {
                    let (last, way) = seen.get(&name).copied().filter(|_| !asked && f.base == base).unwrap_or((v, 0.0));
                    assert!(way * (v - last) >= 0.0, "{round}.{frame}: {name:?} from {last} to {v}");
                    then.insert(name, (v, if v == last { way } else { v - last }));
                }
                seen = then;
            }
        }
    }

    #[test]
    fn trading_places_glides_and_a_ghost_keeps_its_place() {
        let t0 = Instant::now();
        let mut f = F::default();
        sync(&mut f, &[(1, 50.0), (2, 50.0), (3, 50.0)], t0);
        sync(&mut f, &[(3, 50.0), (1, 50.0), (2, 50.0)], t0);
        let at = |f: &F, k: u32, now| f.spots(now, 0.0)[f.items.iter().position(|i| i.key == k).unwrap()].y;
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
