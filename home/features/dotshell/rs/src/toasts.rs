// Toasts.qml. New notifications drop in under the top-right corner of the
// focused monitor for a few seconds; critical ones stay until clicked.
// notifs.rs owns the clocks and cards.rs the cards; this keeps the surface
// open only while there is something to show.
use crate::app::{App, Kind};
use crate::cards::{click, parse_hit, Deck, Face};
use crate::gfx::Canvas;
use crate::ui::Hit;
use crate::view::{Cx, Pointer, Spec, View, BTN_LEFT};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::time::{Duration, Instant};

const WIDTH: f32 = 400.0;
const SPACING: f32 = 8.0;
/// Under the bar, and in from the screen's edge.
const MARGIN: (i32, i32) = (6, 8);

pub struct Toasts {
    pointer: Option<(f32, f32)>,
    pressed: Option<String>,
    hits: Vec<Hit>,
    deck: Deck,
    /// Each toast's frame as drawn: (id, x, y, w, h).
    frames: Vec<(u32, f32, f32, f32, f32)>,
    /// The last frame drawn was of a move: one more, at rest.
    moving: bool,
}

impl Toasts {
    pub fn new() -> Toasts {
        Toasts { pointer: None, pressed: None, hits: vec![], deck: Deck::new(WIDTH, SPACING, true), frames: vec![], moving: false }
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
        (WIDTH as u32, (cx.screen_h as i32 - crate::bar::STRIP as i32 - 2 * MARGIN.0).max(200) as u32)
    }

    fn draw(&mut self, cx: &mut Cx, pm: &mut Canvas) {
        let nf = &cx.st.notifs;
        // No age on a toast: it has only just come (the panel's cards keep theirs).
        let faces = nf.toasts.iter().filter_map(|id| nf.get(*id)).map(|n| Face { n: n.clone(), age: String::new() }).collect();
        self.deck.sync(cx.text, faces, None, cx.now, None);
        self.moving = self.deck.flow.busy(cx.now);
        let view = pm.height() as f32;
        self.hits = self.deck.draw(cx.text, pm, 0.0, 0.0, view, self.pointer, cx.now);
        self.frames = self.deck.frames(cx.now);
        // Toasts move under a still pointer as others come and go.
        self.hover(cx);
    }

    fn input(&self) -> Option<Vec<(i32, i32, i32, i32)>> {
        Some(self.frames.iter().map(|f| (f.1 as i32, f.2 as i32, f.3.ceil() as i32, f.4.ceil() as i32)).collect())
    }

    fn clickable(&self, x: f32, y: f32) -> bool {
        self.hits.iter().any(|h| h.contains(x, y))
    }

    fn pointer(&mut self, cx: &mut Cx, ev: &Pointer) {
        let at = |s: &Self, x: f32, y: f32| s.hits.iter().rev().find(|h| h.contains(x, y)).map(|h| h.id.clone());
        match *ev {
            Pointer::Enter(x, y) | Pointer::Motion(x, y) => {
                self.pointer = Some((x, y));
                self.hover(cx);
            }
            Pointer::Leave => {
                self.pointer = None;
                self.pressed = None;
                self.hover(cx);
            }
            Pointer::Press { x, y, button } if button == BTN_LEFT => self.pressed = at(self, x, y).filter(|id| parse_hit(id).is_some_and(|(n, _)| !self.deck.unsettled(n, cx.now))),
            Pointer::Release { x, y, button } if button == BTN_LEFT => {
                let (Some(id), Some(p)) = (at(self, x, y), self.pressed.take()) else { return };
                if id != p {
                    return;
                }
                match parse_hit(&id) {
                    Some((n, None)) => click(&mut cx.st.notifs, n),
                    Some((n, Some(b))) => cx.st.notifs.press(n, b),
                    None => return,
                }
                cx.out.push(crate::view::Out::Changed);
            }
            _ => {}
        }
    }

    fn animating(&self, now: Instant) -> bool {
        self.deck.flow.busy(now) || self.moving
    }

    fn hit_rect(&self, id: &str) -> Option<(f32, f32, f32, f32)> {
        crate::panels::find_hit(&self.hits, id)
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
