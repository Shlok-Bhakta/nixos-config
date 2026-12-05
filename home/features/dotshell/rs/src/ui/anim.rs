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
}

impl Tw {
    fn value(&self, now: Instant) -> f32 {
        self.from + (self.to - self.from) * hypr(t(self.at, now, self.ms))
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
        match self.map.get_mut(key) {
            None => {
                self.map.insert(key.to_string(), Tw { from: target, to: target, at: now, ms });
                target
            }
            Some(tw) => {
                if (tw.to - target).abs() > f32::EPSILON {
                    let from = tw.value(now);
                    *tw = Tw { from, to: target, at: now, ms };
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
