// Caffeinate's button, wherever it is drawn (the bar's cup, the Power page's
// pill). A click turns keep-awake on or off. Held down while plugged in, it
// swaps to super caffeinate, which keeps the laptop on with its lid shut, or
// back from it. What each does is in dbus.rs.
use crate::bar::Data;
use crate::dbus::{Ask, Awake};
use crate::ui::draw::Rgba;
use crate::view::{Cx, Out};
use std::time::Instant;

/// Held this long, it swaps.
const HOLD_MS: f32 = 600.0;

/// How far along a hold is, 0 to 1.
pub fn held(d: &Data, now: Instant) -> f32 {
    d.hold.map_or(0.0, |at| (now.saturating_duration_since(at).as_secs_f32() * 1000.0 / HOLD_MS).min(1.0))
}

/// How purple it is, 0 to 1: super, or on the way to or from it.
pub fn purple(d: &Data, now: Instant) -> f32 {
    let k = held(d, now);
    if lid(d) { 1.0 - k } else { k }
}

/// How fast it follows that (ms): closely while held, and let go of too
/// soon it goes back gently.
pub fn ease(d: &Data) -> u64 {
    if d.hold.is_some() { 60 } else { 300 }
}

/// Super, or just asked to be.
fn lid(d: &Data) -> bool {
    d.wish.unwrap_or(d.lid)
}

/// Between two colours.
pub fn mix(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Rgba(m(a.0, b.0), m(a.1, b.1), m(a.2, b.2), a.3 + (b.3 - a.3) * t)
}

/// A press. True when holding it will do something (plugged in).
pub fn press(d: &mut Data, now: Instant) -> bool {
    d.hold = d.plugged.then_some(now);
    d.hold.is_some()
}

/// Each frame of a hold: once it is long enough, what it swaps to.
pub fn ripe(d: &mut Data, now: Instant) -> Option<Awake> {
    if held(d, now) < 1.0 {
        return None;
    }
    d.hold = None;
    let to = !lid(d);
    d.wish = Some(to);
    Some(if to { Awake::Super } else { Awake::On })
}

/// Let go. A click, unless the hold already swapped it, or the charger was
/// pulled out meanwhile (`holding`: what press said).
pub fn release(d: &mut Data, holding: bool) -> Option<Awake> {
    let early = d.hold.take().is_some();
    if holding && !early {
        return None;
    }
    Some(if d.awake { Awake::Off } else { Awake::On })
}

pub fn ask(cx: &mut Cx, to: Awake) {
    cx.out.push(Out::Bus(Ask::Awake(to)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn click_toggles_and_hold_swaps() {
        let t0 = Instant::now();
        let at = |ms| t0 + Duration::from_millis(ms);
        let mut d = Data { plugged: true, ..Default::default() };
        // A click: on.
        assert!(press(&mut d, t0));
        assert_eq!(ripe(&mut d, at(200)), None);
        assert_eq!(release(&mut d, true), Some(Awake::On));
        // Held: super, once, and letting go after does nothing more.
        press(&mut d, t0);
        assert_eq!(ripe(&mut d, at(650)), Some(Awake::Super));
        // It stays purple until the answer is there.
        assert_eq!(purple(&d, at(650)), 1.0);
        assert_eq!(ripe(&mut d, at(700)), None);
        assert_eq!(release(&mut d, true), None);
        // From super: held goes back to plain, a click turns it off.
        (d.awake, d.lid, d.wish) = (true, true, None);
        press(&mut d, t0);
        assert_eq!(ripe(&mut d, at(650)), Some(Awake::On));
        assert_eq!(purple(&d, at(650)), 0.0);
        press(&mut d, t0);
        assert_eq!(release(&mut d, true), Some(Awake::Off));
        // Unplugged before letting go: that was still a hold.
        d = Data { plugged: true, ..Default::default() };
        press(&mut d, t0);
        assert_eq!(ripe(&mut d, at(650)), Some(Awake::Super));
        d.plugged = false;
        assert_eq!(release(&mut d, true), None);
        // On battery a hold is only a click.
        d = Data::default();
        assert!(!press(&mut d, t0));
        assert_eq!(ripe(&mut d, at(5000)), None);
        assert_eq!(release(&mut d, false), Some(Awake::On));
    }
}
