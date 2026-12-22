// Motion. Everything moves on Hyprland's own window curve (myBezier in
// hyprland.lua: quick, with a little overshoot), so the shell moves like the
// compositor does. Tweens are keyed values that ease towards whatever they
// were last asked for; a surface asks for frames while any is moving.
use std::collections::HashMap;
use std::time::Instant;

/// cubic-bezier(0.05, 0.9, 0.1, 1.05): Hyprland's myBezier.
pub fn hypr(t: f32) -> f32 {
    bezier(0.05, 0.9, 0.1, 1.05, t)
}

/// A CSS-style cubic bezier from (0,0) to (1,1), solved for x = t.
pub fn bezier(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let f = |p: f32, a: f32, b: f32| {
        let q = 1.0 - p;
        3.0 * q * q * p * a + 3.0 * q * p * p * b + p * p * p
    };
    // Find the curve parameter whose x is t (bisection: x is monotonic).
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if f(mid, x1, x2) < t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    f((lo + hi) / 2.0, y1, y2)
}

/// 0..1 since `since`, over `ms`.
pub fn t(since: Instant, now: Instant, ms: u64) -> f32 {
    if ms == 0 {
        return 1.0;
    }
    (now.saturating_duration_since(since).as_secs_f32() * 1000.0 / ms as f32).clamp(0.0, 1.0)
}

/// A wobble that dies away: 0 at the ends, `cycles` swings in between.
pub fn wiggle(p: f32, cycles: f32) -> f32 {
    if p <= 0.0 || p >= 1.0 {
        return 0.0;
    }
    (p * cycles * std::f32::consts::TAU).sin() * (1.0 - p) * (1.0 - p)
}

#[derive(Clone, Copy)]
struct Tw {
    from: f32,
    to: f32,
    at: Instant,
    ms: u64,
    /// Light and colour: no rush at first, and no overshoot.
    soft: bool,
}

impl Tw {
    fn value(&self, now: Instant) -> f32 {
        let t = t(self.at, now, self.ms);
        self.from + (self.to - self.from) * if self.soft { crate::view::out_cubic(t) } else { hypr(t) }
    }
    fn done(&self, now: Instant) -> bool {
        t(self.at, now, self.ms) >= 1.0
    }
}

#[derive(Default)]
pub struct Tweens {
    map: HashMap<String, Tw>,
}

impl Tweens {
    /// The value for `key` easing to `target` over `ms`; the first ask jumps.
    pub fn get(&mut self, key: &str, target: f32, now: Instant, ms: u64) -> f32 {
        self.ease(key, target, now, ms, false)
    }
    /// The same for light and colour.
    pub fn soft(&mut self, key: &str, target: f32, now: Instant, ms: u64) -> f32 {
        self.ease(key, target, now, ms, true)
    }
    fn ease(&mut self, key: &str, target: f32, now: Instant, ms: u64, soft: bool) -> f32 {
        match self.map.get_mut(key) {
            None => {
                self.map.insert(key.to_string(), Tw { from: target, to: target, at: now, ms, soft });
                target
            }
            Some(tw) => {
                if (tw.to - target).abs() > f32::EPSILON {
                    let from = tw.value(now);
                    *tw = Tw { from, to: target, at: now, ms, soft };
                }
                tw.value(now)
            }
        }
    }

    /// Any value still on its way.
    pub fn busy(&self, now: Instant) -> bool {
        self.map.values().any(|tw| !tw.done(now))
    }
}

/// Values that go together from where they are to where they were last sent,
/// after a wait, easing out with no overshoot (light and colour: `hypr`'s
/// little overshoot is for things that move). Sent somewhere else on the
/// way, they carry on from what they are then.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Fade<const N: usize> {
    from: [f32; N],
    to: [f32; N],
    at: Instant,
    wait: u32,
    ms: u32,
}

impl<const N: usize> Fade<N> {
    /// At rest.
    pub fn at(v: [f32; N], now: Instant) -> Self {
        Fade { from: v, to: v, at: now, wait: 0, ms: 0 }
    }
    pub fn get(&self, now: Instant) -> [f32; N] {
        let t = now.saturating_duration_since(self.at).as_secs_f32() * 1000.0 - self.wait as f32;
        if t >= self.ms as f32 {
            return self.to;
        }
        let k = crate::view::out_cubic(t / self.ms as f32);
        std::array::from_fn(|i| self.from[i] + (self.to[i] - self.from[i]) * k)
    }
    /// Off to `to`, `wait` ms from now, over `ms`; if that is where it is
    /// going already, nothing changes.
    pub fn send(&mut self, to: [f32; N], now: Instant, wait: u32, ms: u32) {
        if to != self.to {
            *self = Fade { from: self.get(now), to, at: now, wait, ms };
        }
    }
    pub fn busy(&self, now: Instant) -> bool {
        self.from != self.to && now.saturating_duration_since(self.at).as_secs_f32() * 1000.0 < (self.wait + self.ms) as f32
    }
}

#[cfg(test)]
mod fade_tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn carries_on_from_where_it_is() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut f = Fade::at([0.0], t0);
        assert!(!f.busy(t0));
        f.send([1.0], t0, 50, 100);
        assert_eq!(f.get(at(50)), [0.0]);
        assert!(f.busy(at(149)) && !f.busy(at(150)));
        let half = f.get(at(80))[0];
        assert!(half > 0.0 && half < 1.0);
        // Asked again for the same: it goes on as it was.
        f.send([1.0], at(80), 0, 500);
        assert_eq!(f.get(at(150)), [1.0]);
        f.send([0.0], at(80), 0, 100);
        assert_eq!(f.get(at(80)), [half]);
        assert_eq!(f.get(at(180)), [0.0]);
    }
}
