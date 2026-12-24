// A text comes twice: from the Mac (imsg.rs), and from the iPhone when that is
// near. The Mac's is the one that is shown. The phone's waits a little, and is
// let go once the Mac has told of the same one; what the Mac never hears of (a
// text the phone does not pass on, or a Mac that sleeps) is shown after all.
use super::Heard;
use crate::app::App;
use crate::notify::Notif;
use smithay_client_toolkit::reexports::calloop::timer::{TimeoutAction, Timer};
use std::time::{Duration, Instant};

/// So long it may take the Mac.
const WAIT: Duration = Duration::from_secs(8);
/// The Mac may have been first, by this many seconds.
const BEFORE: i64 = 90;

#[derive(Default)]
pub struct Twice {
    held: Vec<(Instant, i64, Notif)>,
}

/// The Mac told of this one, no longer ago than that.
fn told(heard: &[Heard], n: &Notif, at: i64) -> bool {
    heard.iter().rev().any(|h| h.at >= at - BEFORE && super::same(&h.text, &n.body) && super::named(&n.summary)(&h.who))
}

/// The phone's notification of a message.
pub fn phone(app: &mut App, n: Notif) {
    let at = crate::when::now(&app.st);
    if !super::on() || !app.st.imsg.up {
        return app.st.notifs.incoming(n, Instant::now());
    }
    app.st.twice.held.push((Instant::now(), at, n));
    settle(app, false);
    if !app.st.twice.held.is_empty() {
        let _ = app.lp.insert_source(Timer::from_duration(WAIT + Duration::from_millis(50)), |_, _, app: &mut App| {
            settle(app, true);
            TimeoutAction::Drop
        });
    }
}

/// Read on the phone meanwhile: nothing to show any more.
pub fn closed(app: &mut App, id: u32) {
    app.st.twice.held.retain(|h| h.2.id != id);
}

/// Lets go of those the Mac has told of, and shows those it had its time for.
pub fn settle(app: &mut App, late: bool) {
    let st = &mut app.st;
    if st.twice.held.is_empty() {
        return;
    }
    let now = Instant::now();
    let (mut gone, mut shown) = (vec![], vec![]);
    let heard = &st.imsg.heard;
    st.twice.held.retain(|(since, at, n)| {
        if told(heard, n, *at) {
            gone.push(n.id);
        } else if late && now.duration_since(*since) >= WAIT {
            shown.push(n.clone());
        } else {
            return true;
        }
        false
    });
    for id in gone {
        // (Its sender keeps it until it hears of it.)
        let _ = app.services.notify.try_send(crate::notify::Ask::Closed(id, crate::notifs::EXPIRED));
    }
    if !shown.is_empty() {
        shown.into_iter().for_each(|n| app.st.notifs.incoming(n, now));
        app.dirty_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::phone::Who;

    #[test]
    fn the_same_text_is_known_by_who_and_what_and_when() {
        let robin = Who { key: "5555550101".into(), name: "Robin Vale".into() };
        let heard = [Heard { who: robin, text: "ok".into(), chat: "c".into(), at: 1000 }];
        let n = |title: &str, body: &str| Notif { summary: title.into(), body: body.into(), ..Default::default() };
        assert!(told(&heard, &n("Robin Vale", "ok"), 1003));
        assert!(told(&heard, &n("+1 (555) 555-0101", "ok"), 1003));
        assert!(!told(&heard, &n("Robin Vale", "no"), 1003));
        assert!(!told(&heard, &n("Sam Okafor", "ok"), 1003));
        assert!(!told(&heard, &n("Robin Vale", "ok"), 1000 + BEFORE + 1), "this is another ok");
    }
}
