// Toasts.qml. New notifications drop in under the top-right corner of the
// focused monitor for a few seconds; critical ones stay until clicked.
// notifs.rs owns the clocks and cards.rs the cards; this keeps the surface
// open only while there is something to show, and hands its corner over to a
// dropdown or the blind and back without a hole between them.
use crate::app::{App, Kind};
use crate::blind::{HEM, STRIP};
use crate::cards::{carry_out, Card, Deck};
use crate::gfx::Canvas;
use crate::state::State;
use crate::ui::flow::Glide;
use crate::ui::Hit;
use crate::view::{Cx, Pointer, Spec, View};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::time::{Duration, Instant};
use tiny_skia::{PixmapPaint, Transform};

const WIDTH: f32 = 400.0;
const SPACING: f32 = 8.0;
/// Clear room on the left, for one that is dragged off that way.
const SLACK: f32 = 320.0;
/// Under the bar, and in from the screen's edge.
const MARGIN: (i32, i32) = (6, 8);

/// How long they take to go from beside or below what covers them, and to
/// come back as the blind goes up.
const PART_MS: u64 = 120;

/// What hides their corner.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Cover {
    #[default]
    None,
    /// A dropdown is asked for, but nothing of it is on screen yet: they
    /// stay as they are until it is.
    Coming,
    /// Its card has been shown, from this x to that one and down to there
    /// (from the screen's left edge and the bar's foot). It is over them, and
    /// clear in places, so what it covers is cut out of them.
    Card { from: f32, to: f32, foot: f32 },
    /// The blind on its way down to the calendar.
    Blind,
}

pub struct Toasts {
    pointer: Option<(f32, f32)>,
    hits: Vec<Hit>,
    deck: Deck,
    /// Each toast's frame as drawn: (id, x, y, w, h).
    frames: Vec<(u32, f32, f32, f32, f32)>,
    /// How much of them there is; covered they go, all together.
    there: Glide,
    /// The blind's hem when it began to cover them, and when last drawn.
    hem: Option<(f32, f32)>,
    covered: bool,
    /// How far down they stand, under the blind while that is not all the way
    /// down; with its hem, or where that is going to be (`back`).
    down: f32,
    rides: bool,
    /// The last frame drawn was of a move: one more, at rest.
    moving: bool,
    /// It had nothing in it, and nothing is on its way.
    bare: bool,
}

impl Toasts {
    /// New ones come in from the side.
    pub fn new() -> Toasts {
        Toasts { pointer: None, hits: vec![], deck: Deck::new(WIDTH, SPACING, true), frames: vec![], there: Glide::still(1.0), hem: None, covered: false, down: 0.0, rides: true, moving: false, bare: false }
    }

    /// They were there before something covered them: they stand where they
    /// stood, at once in the place of a dropdown, or fading in as the blind
    /// goes up.
    fn back(fade: bool) -> Toasts {
        let mut t = Toasts::new();
        t.deck.here();
        t.there = Glide::still(if fade { 0.0 } else { 1.0 });
        t.rides = !fade;
        t
    }

    /// What of the surface is under the cover (left, top, right, foot).
    fn cut(&mut self, cx: &mut Cx) -> Option<(f32, f32, f32, f32)> {
        let up = MARGIN.0 as f32;
        match cx.st.notifs.cover {
            Cover::Card { from, to, foot } => {
                let x0 = cx.screen_w - MARGIN.1 as f32 - SLACK - WIDTH;
                Some((from - x0, 0.0, to - x0, foot - up))
            }
            Cover::Blind => {
                cx.st.blind.step(cx.now);
                let hem = cx.st.blind.hem;
                let (first, last) = self.hem.unwrap_or((hem, hem));
                self.hem = Some((first, hem));
                // (As far as it was when last seen: it may be a frame behind,
                // and between the two nothing would be.)
                Some((0.0, first - up, SLACK + WIDTH, last.min(hem) - up))
            }
            _ => None,
        }
    }

    /// Under the ruler and the days, never on them.
    fn below(&mut self, cx: &mut Cx, tall: f32) -> f32 {
        let monitor = cx.st.bar.focused.clone();
        let b = &mut cx.st.blind;
        if !b.on(&monitor) {
            self.rides = true;
            return 0.0;
        }
        b.step(cx.now);
        let foot = |hem: f32| (hem * (STRIP + HEM) / STRIP).min(hem + HEM);
        let (is, goes) = (foot(b.hem), foot(b.stop(b.stage)));
        self.rides |= is <= goes + 1.0;
        (if self.rides { is } else { goes }).min(tall - 200.0).max(0.0).round()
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
        let now = cx.now;
        let cut = self.cut(cx);
        let stood = self.down;
        if cx.st.notifs.cover == Cover::None {
            self.down = self.below(cx, pm.height() as f32);
        }
        let nf = &cx.st.notifs;
        // (A dropdown's place they take at once, however far gone they were;
        // from under the blind they fade back.)
        if self.covered && nf.cover == Cover::None && self.hem.is_none() {
            self.there = Glide::still(1.0);
        }
        self.covered = nf.cover != Cover::None;
        // No age on a toast: it has only just come (the panel's cards keep theirs).
        // (Covered, they are the picture they were.)
        if !self.covered {
            self.hem = None;
            let faces = nf.toasts.iter().filter_map(|id| nf.get(*id)).map(|n| vec![Card { n: nf.shown(n), age: String::new(), fresh: false }]).collect();
            self.deck.sync(cx.text, faces, None, &[], now);
        }
        self.there.toward(if self.covered && nf.cover != Cover::Coming { 0.0 } else { 1.0 }, now, PART_MS);
        let there = self.there.get(now);
        let (w, h) = (pm.width() as f32, pm.height() as f32);
        if there >= 1.0 && cut.is_none() {
            self.hits = self.deck.draw(cx.text, pm, SLACK, -self.down, h, self.pointer, now);
        } else if let Some(mut all) = Canvas::new(pm.width(), pm.height()).filter(|_| there > 0.0) {
            self.hits = self.deck.draw(cx.text, &mut all, SLACK, -self.down, h, self.pointer, now);
            // What is above, below, left and right of the cover.
            let (l, t, r, b) = cut.map_or((0.0, 0.0, 0.0, 0.0), |c| (c.0.clamp(0.0, w), c.1.clamp(0.0, h), c.2.clamp(0.0, w), c.3.clamp(0.0, h)));
            for (x0, y0, x1, y1) in [(0.0, 0.0, w, t), (0.0, b.max(t), w, h), (0.0, t, l, b), (r.max(l), t, w, b)] {
                let (x0, y0, x1, y1): (f32, f32, f32, f32) = (x0.round(), y0.round(), x1.round(), y1.round());
                if x1 > x0 && y1 > y0 {
                    let pp = PixmapPaint { opacity: there, ..Default::default() };
                    pm.draw_canvas_clipped(&all, &pp, Transform::identity(), [x0 as i32, y0 as i32, x1 as i32, y1 as i32]);
                }
            }
        }
        self.frames = self.deck.frames(now).into_iter().map(|f| (f.0, f.1 + SLACK, f.2 + self.down, f.3, f.4)).collect();
        // (Gone from sight, what still moves in them does not count.)
        let gone = there <= 0.0 && self.there.end() <= 0.0;
        self.moving = !gone && (self.deck.busy(now) || self.there.busy(now) || self.down != stood);
        self.bare = !self.moving && (self.frames.is_empty() || there <= 0.0);
        if self.covered {
            // Nothing of what is only on its way out takes the pointer.
            self.frames.clear();
            self.hits.clear();
        }
        // Toasts move under a still pointer as others come and go.
        self.hover(cx);
    }

    fn input(&self) -> Option<Vec<(i32, i32, i32, i32)>> {
        Some(self.frames.iter().map(|f| (f.1 as i32, f.2 as i32, f.3.ceil() as i32, f.4.ceil() as i32)).collect())
    }

    fn clickable(&self, x: f32, y: f32) -> bool {
        self.hits.iter().rev().find(|h| h.contains(x, y)).is_some_and(|h| !self.deck.inert(&h.id))
    }

    fn done(&self) -> bool {
        self.bare
    }

    fn pointer(&mut self, cx: &mut Cx, ev: &Pointer) {
        if self.covered && *ev != Pointer::Leave {
            return;
        }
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
        self.deck.busy(now) || self.there.busy(now) || self.moving
    }

    fn hits(&self) -> &[Hit] {
        &self.hits
    }
}

/// Whether something hides them: a dropdown on this screen's right side
/// would sit under them, as would the clock's blind pulled down to the
/// calendar (its pocket).
fn covered(st: &State) -> bool {
    let focused = &st.bar.focused;
    st.open.as_ref().map_or(false, |o| o.monitor == *focused) || st.blind.covers(focused)
}

/// Whether there are any to show just now.
pub fn wanted(st: &State) -> bool {
    !st.notifs.toasts.is_empty() && !covered(st)
}

/// What a turn of the event loop comes to.
pub struct Turn {
    pub changed: bool,
    /// What to tell the server.
    pub asks: Vec<crate::notify::Ask>,
    /// The toasts' surface is to open, with this. (It goes when it has
    /// drawn a frame with nothing in it: View::done.)
    pub open: Option<Toasts>,
}

/// Notifications after a turn of the event loop: they follow the open
/// dropdown and the clock. `up`: their surface is there; `card`: the open
/// dropdown's card (from x, to x, foot), once it has been on screen.
pub fn turn(st: &mut State, now: Instant, up: bool, card: Option<(f32, f32, f32)>) -> Turn {
    let watching = st.open.as_ref().map_or(false, |o| o.panel == "Notif");
    let covered = covered(st);
    let was = st.notifs.cover;
    let cover = match card {
        _ if !covered => Cover::None,
        _ if st.open.is_none() => Cover::Blind,
        Some((from, to, foot)) => Cover::Card { from, to, foot },
        // (One that takes the place of another: that one is still there.)
        None if was != Cover::None => was,
        None => Cover::Coming,
    };
    let nf = &mut st.notifs;
    let mut changed = nf.sync(watching, covered, now);
    // (Where a card ends matters only while there is something to cut.)
    changed |= up && cover != was;
    nf.cover = cover;
    changed |= nf.reap(now);
    let beads = nf.beads();
    if st.bar.beads != beads || st.bar.still != nf.still() {
        st.bar.beads = beads;
        st.bar.still = nf.still();
        changed = true;
    }
    let asks = nf.outbox.drain(..).collect();
    let open = (!up && wanted(st)).then(|| match was {
        Cover::None => Toasts::new(),
        was => Toasts::back(was == Cover::Blind),
    });
    Turn { changed, asks, open }
}

/// After every turn of the event loop: follow the open dropdown, let time
/// pass for the toasts, send closes and actions to the server, keep the
/// bar's beads current, and open the toasts surface on the focused monitor
/// once it has something to show. Returns how long the loop may sleep.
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
    let have = app.wins.iter().position(|w| w.kind == Kind::Toasts);
    let card = app.wins.iter().find(|w| w.kind == Kind::Panel && w.monitor == focused).and_then(crate::app::Win::card);
    let Turn { changed, asks, open } = turn(&mut app.st, now, have.is_some(), card);
    for a in asks {
        use crate::notify::Ask;
        match a {
            // A timer's buttons; its notifications never reach the bus.
            Ask::Action(id, key) if crate::timer::ours(id) => {
                crate::timer::action(&mut app.st, &key);
                app.dirty_all();
            }
            Ask::Closed(id, _) if crate::timer::ours(id) || crate::warn::ours(id) || crate::displays::ours(id) || crate::sticks::ours(id) => {}
            Ask::Action(id, key) if crate::sticks::ours(id) => {
                let out = crate::sticks::action(&mut app.st, id, &key);
                app.handle(out, None);
                app.dirty_all();
            }
            Ask::Action(id, key) if crate::displays::ours(id) => crate::displays::action(app, &key),
            Ask::Action(id, key) if crate::warn::ours(id) => {
                if let Some(out) = crate::warn::action(&mut app.st, id, &key) {
                    app.handle(out, None);
                }
                app.dirty_all();
            }
            Ask::Fill(code) => {
                // (In the panel, where the pointer has been a while: as it is now.)
                let panel = app.wins.iter().any(|w| w.kind == crate::app::Kind::Panel);
                let aim = if panel { app.st.pilot.typed_in(std::time::Instant::now()) } else { app.st.pilot.aim.clone() };
                app.handle(vec![crate::view::Out::ClosePanel], None);
                crate::imsg::fill(code, aim);
            }
            Ask::Copy(code) => {
                let said = format!("Copied {code}");
                app.handle(vec![crate::view::Out::Copy(code), crate::view::Out::Say(said)], None);
            }
            // Our dialogs answer their asker, not the bus.
            Ask::Action(id, key) if id >= crate::notifs::DIALOG => app.answer(id, if key == "accept" { 0 } else { 1 }),
            Ask::Chat(n) => {
                // (If it cannot be told where it belongs, Messages opens with none.)
                let chat = n.chat.clone().or_else(|| crate::imsg::meant(&app.st.imsg, &n.summary, &n.body)).unwrap_or_else(|| crate::imsg::NONE.into());
                app.handle(vec![crate::view::Out::ClosePanel], None);
                crate::sources::spawn(&[&crate::words::me().to_string_lossy(), "messages", &chat]);
            }
            Ask::Closed(id, why) if id >= crate::notifs::DIALOG => app.answer(id, if why == crate::notifs::EXPIRED { 2 } else { 3 }),
            a => {
                let _ = app.services.notify.try_send(a);
            }
        }
    }

    let target = app.output_named(&focused).or_else(|| app.outputs.outputs().next());
    match (open, have, target) {
        (Some(view), _, Some(out)) => app.open(Kind::Toasts, out, Box::new(view)),
        // Focus moved to another monitor: the toasts follow it, as they are.
        (None, Some(i), Some(out)) if app.wins[i].output != out => {
            let w = app.wins.remove(i);
            app.open(Kind::Toasts, out, w.view);
        }
        _ => {}
    }
    app.nobody_follows();
    if changed {
        app.dirty_all();
    }
    let toast = app.st.notifs.next_wake().map(|t| t.saturating_duration_since(now));
    [toast, next_dialog].into_iter().flatten().min()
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
        /// Their surface, while there is one.
        view: Option<Toasts>,
        /// The open dropdown's card, once it has shown.
        card: Option<(f32, f32, f32)>,
        now: Instant,
        told: Vec<Ask>,
        pm: Canvas,
    }

    impl Corner {
        fn new(n: u32) -> Corner {
            let mut c = Corner { st: State::default(), text: Text::default(), view: None, card: None, now: Instant::now(), told: vec![], pm: Canvas::new(1, 1).unwrap() };
            for id in 1..=n {
                let n = Notif { id, app: "Mail".into(), summary: format!("note {id}"), timeout: 1000 * (id as i32).pow(3), ..Default::default() };
                c.st.notifs.incoming(n, c.now);
            }
            c.run(20);
            c
        }
        fn cx(&mut self, f: impl FnOnce(&mut Toasts, &mut Cx)) {
            let mut out = vec![];
            let Some(mut v) = self.view.take() else { return };
            f(&mut v, &mut Cx { st: &mut self.st, text: &mut self.text, out: &mut out, now: self.now, screen_w: 1920.0, screen_h: 1080.0 });
            self.view = Some(v);
        }
        fn run(&mut self, frames: u32) {
            for _ in 0..frames {
                self.now += Duration::from_millis(16);
                let t = turn(&mut self.st, self.now, self.view.is_some(), self.card);
                self.told.extend(t.asks);
                self.view = self.view.take().or(t.open);
                let mut pm = Canvas::new(720, 1080 - crate::bar::STRIP as u32 - 12).unwrap();
                self.cx(|v, cx| {
                    let (w, h) = v.size(cx);
                    pm = Canvas::new(w, h).unwrap();
                    v.draw(cx, &mut pm)
                });
                self.pm = pm;
                if self.view.as_ref().is_some_and(|v| v.done()) {
                    self.view = None;
                    self.st.notifs.hover(None, self.now);
                }
            }
        }
        fn at(&self, id: &str) -> (f32, f32) {
            let (x, y, w, h) = crate::panels::find_hit(self.view.as_ref().unwrap().hits(), id).unwrap();
            (x + w / 2.0, y + h / 2.0)
        }
    }

    #[test]
    fn they_stand_under_the_ruler() {
        let mut c = Corner::new(0);
        c.st.notifs.incoming(Notif { id: 9, app: "Mail".into(), summary: "stays".into(), critical: true, ..Default::default() }, c.now);
        c.run(40);
        let top = |c: &Corner| c.view.as_ref().unwrap().frames[0].2;
        assert_eq!(top(&c), 0.0);
        c.st.bar.focused = "A".into();
        c.st.blind.monitor = Some("A".into());
        c.st.blind.floor = 1000.0;
        let foot = |c: &Corner, k: usize| c.st.blind.stop(k) + crate::blind::HEM;
        let (ruler, day) = (foot(&c, crate::blind::RULER), foot(&c, crate::blind::DAY));
        assert!(ruler == 92.0 && day > 300.0);
        for (stage, foot) in [(crate::blind::RULER, ruler), (crate::blind::DAY, day), (crate::blind::RULER, ruler), (0, 0.0)] {
            c.st.blind.set_stage(stage, c.now);
            let mut was = top(&c);
            for _ in 0..60 {
                c.run(1);
                let is = top(&c);
                assert!((is - was).abs() < 80.0 && is >= c.st.blind.hem.min(foot) - 1.0, "{was} to {is}, hem {}", c.st.blind.hem);
                was = is;
            }
            assert_eq!(was, foot);
        }
        // Up from the calendar they are where it will end, not all the way down.
        c.st.blind.monitor = Some("A".into());
        c.st.blind.set_stage(crate::blind::CAL, c.now);
        c.run(60);
        assert!(c.view.is_none());
        c.st.blind.set_stage(crate::blind::RULER, c.now);
        c.run(2);
        assert_eq!(top(&c), ruler);
        c.run(60);
        assert_eq!(top(&c), ruler);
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
            let none = Toasts::new();
            g.look(&c.pm, "dotshell-toasts", c.view.as_ref().unwrap_or(&none), &[], asked);
        }
        assert!(had.is_empty() && c.view.is_none());
        }
    }

    #[test]
    fn expiry_leaves_visibly_and_the_rest_glide_up() {
        let mut c = Corner::new(3);
        // Newest on top; the first to go is the last.
        let y = c.at("card:2").1;
        c.run(45);
        assert!(c.st.notifs.toasts.len() == 2 && c.view.as_ref().unwrap().animating(c.now));
        // Expired as a toast, but still held: nobody is told it closed.
        assert!(c.told.is_empty() && c.st.notifs.get(1).is_some());
        // Its room is still there to fold; what is above it does not move.
        assert_eq!(c.at("card:2").1, y);
        c.run(20);
        assert!(!c.view.as_ref().unwrap().animating(c.now));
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

    /// How much of a card's worth of screen is lit there: its words.
    fn lit(pm: &Canvas) -> usize {
        pm.pixmap().unwrap().pixels().iter().filter(|p| p.alpha() > 0).count()
    }

    /// The last one goes as visibly as any: its surface stays for that.
    #[test]
    fn the_last_one_is_seen_leaving_too() {
        for close in [false, true] {
            let mut c = Corner::new(1);
            if close {
                c.run(10);
                c.st.notifs.close(1, crate::notifs::CLOSED);
            } else {
                while !c.st.notifs.toasts.is_empty() {
                    c.run(1);
                }
            }
            let whole = lit(&c.pm);
            let mut seen = vec![];
            while c.view.is_some() {
                c.run(1);
                seen.push(lit(&c.pm));
                assert!(seen.len() < 40, "its surface never goes");
            }
            assert!(whole > 20_000 && seen.len() >= 7, "{whole} {seen:?}");
            assert_eq!(seen.last(), Some(&0));
        }
    }

    /// Another dropdown in the place of one: they do not show in between.
    #[test]
    fn they_stay_away_from_one_dropdown_to_the_next() {
        let mut c = Corner::new(0);
        c.st.notifs.incoming(Notif { id: 1, app: "Mail".into(), summary: "note".into(), critical: true, ..Default::default() }, c.now);
        c.run(20);
        open(&mut c, "Sound");
        c.card = Some((1400.0, 1812.0, 90.0));
        c.run(4);
        let before = lit(&c.pm);
        // The next has been asked for, and is not there yet.
        open(&mut c, "Notif");
        c.card = None;
        for _ in 0..12 {
            c.run(1);
            assert!(c.view.is_none() || lit(&c.pm) <= before);
        }
        assert!(c.view.is_none());
    }

    /// A dropdown closed again before they had gone, or while one was still
    /// moving in them: they stand there at once then too.
    #[test]
    fn a_dropdown_closed_at_once_gives_their_place_back_too() {
        for frames in 1..14 {
            let mut c = Corner::new(0);
            for id in 1..=2 {
                c.st.notifs.incoming(Notif { id, app: "Mail".into(), summary: "note".into(), timeout: 60_000, ..Default::default() }, c.now);
            }
            c.run(20);
            c.st.notifs.incoming(Notif { id: 3, app: "Mail".into(), summary: "note".into(), timeout: 60_000, ..Default::default() }, c.now);
            c.run(2);
            open(&mut c, "Sound");
            c.card = Some((1400.0, 1812.0, 90.0));
            c.run(frames);
            (c.st.open, c.card) = (None, None);
            c.run(1);
            let full = c.pm.pixmap().unwrap().pixels().iter().filter(|p| p.alpha() > 250).count();
            assert!(full > 40_000, "{frames}: {full}");
        }
    }

    fn open(c: &mut Corner, panel: &str) {
        c.st.bar.focused = "DEMO".into();
        c.st.open = Some(crate::state::Open { panel: panel.into(), monitor: "DEMO".into(), x: 1700.0, fresh: false });
    }

    /// Their place is never bare: they are there until the dropdown is, and
    /// again as soon as it is asked to go.
    #[test]
    fn a_dropdown_takes_their_place_and_gives_it_back() {
        let mut c = Corner::new(0);
        c.st.bar.focused = "DEMO".into();
        for (id, critical) in [(1, true), (2, false)] {
            c.st.notifs.incoming(Notif { id, app: "Mail".into(), summary: "note".into(), critical, timeout: 1000, ..Default::default() }, c.now);
        }
        c.run(20);
        let whole = c.pm.pixmap().unwrap().data().to_vec();
        open(&mut c, "Notif");
        // It takes four frames to show; reading them has them gone.
        for _ in 0..4 {
            c.run(1);
            assert_eq!(c.st.notifs.toasts, [1]);
            assert!(c.pm.pixmap().unwrap().data() == whole, "they changed before it was there");
            assert_eq!(c.view.as_ref().unwrap().input(), Some(vec![]));
        }
        // It hangs over the first of them, and a bit of the second's side.
        c.card = Some((1400.0, 1812.0, 90.0));
        c.run(1);
        let at = |c: &Corner, x: u32, y: u32| c.pm.pixmap().unwrap().pixel(x - (1920 - 8 - 720), y - 6).unwrap().alpha();
        assert!(at(&c, 1600, 40) == 0 && at(&c, 1860, 40) > 200 && at(&c, 1600, 100) > 200);
        c.run(4);
        assert!((1..200).contains(&at(&c, 1860, 40)));
        c.run(8);
        assert!(c.view.is_none());
        // Closed: what is still there to show stands there at once.
        (c.st.open, c.card) = (None, None);
        c.run(1);
        assert_eq!(c.at("card:1").0, SLACK + WIDTH / 2.0);
        assert!(at(&c, 1860, 40) > 250 && !c.view.as_ref().unwrap().animating(c.now));
        // One that comes after that comes in as ever.
        c.st.notifs.incoming(Notif { id: 3, app: "Mail".into(), summary: "new".into(), ..Default::default() }, c.now);
        c.run(2);
        assert!(c.view.as_ref().unwrap().animating(c.now));
    }

    /// Whose message it is shows: their picture, or their robot.
    #[test]
    fn a_message_comes_with_a_face() {
        let mut c = Corner::new(0);
        let mut pm = tiny_skia::Pixmap::new(64, 64).unwrap();
        pm.fill(tiny_skia::Color::from_rgba8(240, 160, 90, 255));
        let photo = Some(crate::gfx::Pic::new(pm));
        for (id, name, key, photo) in [(1, "Robin Vale", "5555550101", None), (2, "Sam Okafor", "5555550102", photo)] {
            let from = Some(crate::imsg::Sender { key: key.into(), photo });
            c.st.notifs.incoming(Notif { id, app: "Messages".into(), summary: name.into(), body: "see you at six then".into(), from, actions: vec![("default".into(), "".into()), ("reply".into(), "Reply".into())], timeout: 9000, ..Default::default() }, c.now);
        }
        c.st.notifs.incoming(Notif { id: 3, app: "Mail".into(), summary: "A letter".into(), body: "from no one we know".into(), timeout: 9000, ..Default::default() }, c.now);
        c.run(60);
        if let (Some(d), Some(pm)) = (std::env::var_os("DOTSHELL_LOOK"), c.pm.pixmap()) {
            pm.save_png(std::path::PathBuf::from(d).join("toasts.png")).unwrap();
        }
        // (Newest first; the photo is the middle one's.)
        let (_, x, y, ..) = *c.view.as_ref().unwrap().frames.iter().find(|f| f.0 == 2).unwrap();
        let p = c.pm.pixmap().unwrap().pixel((x + 27.0) as u32, (y + 30.0) as u32).unwrap().demultiply();
        assert!(p.red() > 200 && p.blue() < 130, "{p:?}");
    }

}
