// Toasts.qml. New notifications drop in under the top-right corner of the
// focused monitor for a few seconds; critical ones stay until clicked.
// notifs.rs owns the clocks and cards.rs the cards; this keeps the surface
// open only while there is something to show.
use crate::app::{App, Kind};
use crate::cards::{carry_out, Card, Deck};
use crate::gfx::Canvas;
use crate::ui::Hit;
use crate::view::{Cx, Pointer, Spec, View};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::time::{Duration, Instant};

const WIDTH: f32 = 400.0;
const SPACING: f32 = 8.0;
/// Clear room on the left, for one that is dragged off that way.
const SLACK: f32 = 320.0;
/// Under the bar, and in from the screen's edge.
const MARGIN: (i32, i32) = (6, 8);

pub struct Toasts {
    pointer: Option<(f32, f32)>,
    hits: Vec<Hit>,
    deck: Deck,
    /// Each toast's frame as drawn: (id, x, y, w, h).
    frames: Vec<(u32, f32, f32, f32, f32)>,
    /// The last frame drawn was of a move: one more, at rest.
    moving: bool,
}

impl Toasts {
    pub fn new() -> Toasts {
        Toasts { pointer: None, hits: vec![], deck: Deck::new(WIDTH, SPACING, true), frames: vec![], moving: false }
    }

    fn hover(&self, cx: &mut Cx) {
        let id = self.pointer.and_then(|(px, py)| self.frames.iter().find(|f| px >= f.1 && px < f.1 + f.3 && py >= f.2 && py < f.2 + f.4).map(|f| f.0));
        cx.st.notifs.hover(id, cx.now);
    }
}

impl View for Toasts {
    fn spec(&self) -> Spec {
        Spec {
            layer: Layer::Overlay,
            anchor: Anchor::TOP | Anchor::RIGHT,
            exclusive: 0,
            keyboard: KeyboardInteractivity::None,
            namespace: "dotshell-toasts",
            margin: (MARGIN.0, MARGIN.1, 0, 0),
        }
    }

    /// All the room they could want, once: the surface stays as it is while
    /// the toasts move about in it. What they leave clear is clear, and
    /// takes no clicks (input()).
    fn size(&mut self, cx: &mut Cx) -> (u32, u32) {
        ((SLACK + WIDTH) as u32, (cx.screen_h as i32 - crate::bar::STRIP as i32 - 2 * MARGIN.0).max(200) as u32)
    }

    fn draw(&mut self, cx: &mut Cx, pm: &mut Canvas) {
        let nf = &cx.st.notifs;
        // No age on a toast: it has only just come (the panel's cards keep theirs).
        let faces = nf.toasts.iter().filter_map(|id| nf.get(*id)).map(|n| vec![Card { n: n.clone(), age: String::new(), fresh: false }]).collect();
        self.deck.sync(cx.text, faces, None, &[], cx.now);
        let view = pm.height() as f32;
        self.hits = self.deck.draw(cx.text, pm, SLACK, 0.0, view, self.pointer, cx.now);
        self.moving = self.deck.busy(cx.now);
        self.frames = self.deck.frames(cx.now).into_iter().map(|f| (f.0, f.1 + SLACK, f.2, f.3, f.4)).collect();
        // Toasts move under a still pointer as others come and go.
        self.hover(cx);
    }

    fn input(&self) -> Option<Vec<(i32, i32, i32, i32)>> {
        Some(self.frames.iter().map(|f| (f.1 as i32, f.2 as i32, f.3.ceil() as i32, f.4.ceil() as i32)).collect())
    }

    fn clickable(&self, x: f32, y: f32) -> bool {
        self.hits.iter().rev().find(|h| h.contains(x, y)).is_some_and(|h| !self.deck.inert(&h.id))
    }

    fn pointer(&mut self, cx: &mut Cx, ev: &Pointer) {
        match *ev {
            Pointer::Enter(x, y) | Pointer::Motion(x, y) => self.pointer = Some((x, y)),
            Pointer::Leave => self.pointer = None,
            _ => {}
        }
        self.hover(cx);
        let hit = match *ev {
            Pointer::Press { x, y, .. } | Pointer::Release { x, y, .. } | Pointer::Pan { x, y, .. } => self.hits.iter().rev().find(|h| h.contains(x, y)).map(|h| h.id.clone()),
            _ => None,
        };
        let acts = self.deck.pointer(ev, hit.as_deref(), cx.now).unwrap_or_default();
        if carry_out(&mut cx.st.notifs, &acts) {
            cx.out.push(crate::view::Out::Changed);
        }
    }

    fn animating(&self, now: Instant) -> bool {
        self.deck.busy(now) || self.moving
    }

    fn hits(&self) -> &[Hit] {
        &self.hits
    }
}

/// Whether there is still something to see once no toast is left: the last
/// ones on their way out.
pub fn lingering(view: &dyn View, now: Instant) -> bool {
    view.animating(now)
}

/// Notifications after a turn of the event loop: they follow the open
/// dropdown and the clock. True if anything changed, and what to tell the
/// server.
pub fn pump(st: &mut crate::state::State, now: Instant) -> (bool, Vec<crate::notify::Ask>) {
    let focused = &st.bar.focused;
    let watching = st.open.as_ref().map_or(false, |o| o.panel == "Notif");
    // A dropdown on this screen's right side would sit under the toasts,
    // as would the clock's blind pulled down to the calendar (its pocket).
    let covered = st.open.as_ref().map_or(false, |o| o.monitor == *focused) || st.blind.covers(focused);
    let nf = &mut st.notifs;
    let mut changed = nf.sync(watching, covered, now);
    changed |= nf.reap(now);
    let beads = nf.beads();
    if st.bar.beads != beads || st.bar.quiet != nf.quiet {
        st.bar.beads = beads;
        st.bar.quiet = nf.quiet;
        changed = true;
    }
    (changed, nf.outbox.drain(..).collect())
}

/// After every turn of the event loop: follow the open dropdown, let time
/// pass for the toasts, send closes and actions to the server, keep the
/// bar's beads current, and show the toasts surface on the focused monitor
/// only while it has something to show. Returns how long the loop may sleep.
pub fn tick(app: &mut App) -> Option<Duration> {
    let now = Instant::now();
    // Dialogs past their time close as expired (and answer 2, below).
    let late: Vec<u32> = app.dialogs.iter().filter(|(_, (_, at))| *at <= now).map(|(id, _)| *id).collect();
    for id in late {
        if app.st.notifs.get(id).is_some() {
            app.st.notifs.close(id, crate::notifs::EXPIRED);
        } else {
            app.answer(id, 2);
        }
    }
    let next_dialog = app.dialogs.values().map(|(_, at)| at.saturating_duration_since(now)).min();
    let focused = app.st.bar.focused.clone();
    let covered = app.st.open.as_ref().map_or(false, |o| o.monitor == focused) || app.st.blind.covers(&focused);
    let (changed, outbox) = pump(&mut app.st, now);
    for a in outbox {
        use crate::notify::Ask;
        match a {
            // A timer's buttons; its notifications never reach the bus.
            Ask::Action(id, key) if crate::timer::ours(id) => {
                crate::timer::action(&mut app.st, &key);
                app.dirty_all();
            }
            Ask::Closed(id, _) if crate::timer::ours(id) => {}
            // Our dialogs answer their asker, not the bus.
            Ask::Action(id, key) if id >= crate::notifs::DIALOG => app.answer(id, if key == "accept" { 0 } else { 1 }),
            Ask::Closed(id, why) if id >= crate::notifs::DIALOG => app.answer(id, if why == crate::notifs::EXPIRED { 2 } else { 3 }),
            a => {
                let _ = app.services.notify.try_send(a);
            }
        }
    }

    let have = app.wins.iter().position(|w| w.kind == Kind::Toasts);
    // The last one out still has to be seen leaving.
    let last = have.is_some_and(|i| app.st.notifs.toasts.is_empty() && lingering(app.wins[i].view.as_ref(), now));
    let show = (!app.st.notifs.toasts.is_empty() || last) && !covered;
    let target = app.output_named(&focused).or_else(|| app.outputs.outputs().next());
    match (show, have, target) {
        (true, None, Some(out)) => app.open(Kind::Toasts, out, Box::new(Toasts::new())),
        // Focus moved to another monitor: the toasts follow it, as they are.
        (true, Some(i), Some(out)) if app.wins[i].output != out => {
            let w = app.wins.remove(i);
            app.open(Kind::Toasts, out, w.view);
        }
        (false, Some(_), _) => {
            app.close_kind(Kind::Toasts);
            app.st.notifs.hover(None, now);
        }
        _ => {}
    }
    if changed {
        app.dirty_all();
    }
    let toast = app.st.notifs.next_wake().map(|t| t.saturating_duration_since(now));
    // (Its last frame wakes nobody: look again until the surface can go.)
    let last = last.then(|| Duration::from_millis(30));
    [toast, next_dialog, last].into_iter().flatten().min()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notify::{Ask, Notif};
    use crate::state::State;
    use crate::ui::text::Text;
    use crate::view::{BTN_LEFT, BTN_MIDDLE};

    struct Corner {
        st: State,
        text: Text,
        view: Toasts,
        now: Instant,
        told: Vec<Ask>,
        pm: Canvas,
    }

    impl Corner {
        fn new(n: u32) -> Corner {
            let mut c = Corner { st: State::default(), text: Text::default(), view: Toasts::new(), now: Instant::now(), told: vec![], pm: Canvas::new(1, 1).unwrap() };
            for id in 1..=n {
                let n = Notif { id, app: "Mail".into(), summary: format!("note {id}"), timeout: 1000 * (id as i32).pow(3), ..Default::default() };
                c.st.notifs.incoming(n, c.now);
            }
            c.run(20);
            c
        }
        fn cx(&mut self, f: impl FnOnce(&mut Toasts, &mut Cx)) {
            let mut out = vec![];
            f(&mut self.view, &mut Cx { st: &mut self.st, text: &mut self.text, out: &mut out, now: self.now, screen_w: 1920.0, screen_h: 1080.0 })
        }
        fn run(&mut self, frames: u32) {
            for _ in 0..frames {
                self.now += Duration::from_millis(16);
                self.told.extend(pump(&mut self.st, self.now).1);
                let mut pm = Canvas::new(1, 1).unwrap();
                self.cx(|v, cx| {
                    let (w, h) = v.size(cx);
                    pm = Canvas::new(w, h).unwrap();
                    v.draw(cx, &mut pm)
                });
                self.pm = pm;
            }
        }
        fn at(&self, id: &str) -> (f32, f32) {
            let (x, y, w, h) = crate::panels::find_hit(self.view.hits(), id).unwrap();
            (x + w / 2.0, y + h / 2.0)
        }
    }

    #[test]
    fn nothing_flickers_as_they_come_and_go() {
        for mut g in crate::shot::flicker::Guard::each() {
        let mut c = Corner::new(0);
        let (mut id, mut next, mut had) = (100, 0, vec![]);
        for f in 0..500 {
            let mut asked = f >= next && f < 380;
            if asked {
                next = f + 1 + g.dice(22);
                if g.dice(3) > 0 || c.st.notifs.toasts.is_empty() {
                    id += 1;
                    let long = [1, 6, 40][g.dice(3) as usize];
                    let n = Notif { id, app: "Mail".into(), summary: g.words(2), body: g.words(long), timeout: 300 + 100 * g.dice(12) as i32, ..Default::default() };
                    c.st.notifs.incoming(n, c.now);
                } else {
                    let one = c.st.notifs.toasts[g.dice(c.st.notifs.toasts.len() as u32) as usize];
                    c.st.notifs.dismiss(one);
                }
            }
            c.run(1);
            // (One whose time is up asks too.)
            asked |= had != c.st.notifs.toasts;
            had = c.st.notifs.toasts.clone();
            g.look(&c.pm, "dotshell-toasts", &c.view, &[], asked);
        }
        assert!(had.is_empty() && !c.view.animating(c.now));
        }
    }

    #[test]
    fn expiry_leaves_visibly_and_the_rest_glide_up() {
        let mut c = Corner::new(3);
        // Newest on top; the first to go is the last.
        let y = c.at("card:2").1;
        c.run(45);
        assert!(c.st.notifs.toasts.len() == 2 && c.view.animating(c.now));
        // Expired as a toast, but still held: nobody is told it closed.
        assert!(c.told.is_empty() && c.st.notifs.get(1).is_some());
        // Its room is still there to fold; what is above it does not move.
        assert_eq!(c.at("card:2").1, y);
        c.run(20);
        assert!(!c.view.animating(c.now));
    }

    #[test]
    fn hovering_holds_it_and_the_x_or_a_drag_dismisses() {
        let mut c = Corner::new(2);
        let (x, y) = c.at("card:1");
        c.cx(|v, cx| v.pointer(cx, &Pointer::Motion(x, y)));
        c.run(100);
        assert_eq!(c.st.notifs.toasts, [2, 1]);
        // A plain click on one with nothing to do does nothing.
        c.cx(|v, cx| {
            v.pointer(cx, &Pointer::Press { x, y, button: BTN_LEFT });
            v.pointer(cx, &Pointer::Release { x, y, button: BTN_LEFT });
        });
        c.run(5);
        assert!(c.told.is_empty());
        c.cx(|v, cx| v.pointer(cx, &Pointer::Press { x, y, button: BTN_LEFT }));
        for k in 1..=10 {
            c.cx(|v, cx| v.pointer(cx, &Pointer::Motion(x + 20.0 * k as f32, y)));
            c.run(1);
        }
        c.cx(|v, cx| v.pointer(cx, &Pointer::Release { x: x + 200.0, y, button: BTN_LEFT }));
        c.run(20);
        assert_eq!(c.told, [Ask::Closed(1, 2)]);
        let (x, y) = c.at("card:2");
        c.cx(|v, cx| {
            v.pointer(cx, &Pointer::Press { x, y, button: BTN_MIDDLE });
        });
        c.run(20);
        assert_eq!(c.told[1..], [Ask::Closed(2, 2)]);
    }
}
