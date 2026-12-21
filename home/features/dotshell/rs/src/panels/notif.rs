// The notification panel: today as a ring of hours round the count, Quiet,
// and every notification held. Opening it is reading it (notifs.rs follows
// the open dropdown). At rest nothing in it moves and it asks for no frames.
use super::phase::{icon, label, FG, GOLD, LILAC, MUT};
use super::Panel;
use crate::art;
use crate::cards::{click, parse_hit, Deck, Face};
use crate::gfx::Canvas;
use crate::notifs::{local_hm, now_ms};
use crate::state::State;
use crate::theme::*;
use crate::ui::flow::Glide;
use crate::ui::text::Style;
use crate::ui::{Hit, Ui};
use crate::view::Cx;
use std::time::Instant;

pub struct NotifPanel {
    deck: Deck,
    /// How far the list is scrolled.
    scroll: f32,
    /// When it first showed: the ring comes on from there.
    boot: Option<Instant>,
    /// The number in the ring, on its way to what is so.
    count: Glide,
    /// The ring's swells, each from its moment on.
    pulses: Vec<Instant>,
    /// Arrivals counted so far, to swell for each.
    seen: usize,
}

impl NotifPanel {
    pub fn new(_: &mut State) -> NotifPanel {
        NotifPanel { deck: Deck::new(W - 2.0 * PAD, GAP, false), scroll: 0.0, boot: None, count: Glide::still(0.0), pulses: vec![], seen: 0 }
    }
}

const W: f32 = 412.0;
const PAD: f32 = 16.0;
const LIST_MAX: f32 = 520.0;
const GAP: f32 = 10.0;
/// The ring's box, and from it to the list.
const HEAD: f32 = 2.0 * (RING_R + 6.0);
const UNDER: f32 = 14.0;
/// "All caught up", where the list was.
const EMPTY: f32 = 44.0;
const BOOT_MS: u64 = 600;
const PULSE_MS: u64 = 900;

/// Today an hour at a time, as Life in Dots and Away Time count it: per
/// hour of the day, how many arrived and whether any was critical; the
/// hour we are in; and the newest arrival's hour.
struct Day {
    count: [u32; 24],
    critical: [bool; 24],
    now: usize,
    newest: Option<usize>,
}

fn day(st: &State) -> Day {
    let now = st.notifs.demo_now.unwrap_or((now_ms() / 1000) as i64);
    let hour = |t: i64| (local_hm(t).0.clamp(0, 23)) as usize;
    let mut d = Day { count: [0; 24], critical: [false; 24], now: hour(now), newest: None };
    let mut last = i64::MIN;
    for e in &st.notifs.log {
        let h = hour(e.t);
        d.count[h] += 1;
        d.critical[h] |= e.critical;
        if e.t >= last {
            last = e.t;
            d.newest = Some(h);
        }
    }
    d
}

const RING_R: f32 = 30.0;

/// The ring's centre for a header starting at (x, y).
fn ring_at(x: f32, y: f32) -> (f32, f32) {
    (x + HEAD / 2.0, y + HEAD / 2.0)
}

/// The ring: 24 dots round the unread count, midnight at the top. An hour
/// that brought notifications is lit, bigger the more it brought (red if
/// one was critical); quiet hours gone by are dim, hours to come hollow;
/// the hour we are in is gold, and the newest arrival's hour swells with
/// `pulse` (0-1). `show` (0-1) brings the dots on clockwise.
fn ring(pm: &mut Canvas, cx: f32, cy: f32, d: &Day, unread: f32, show: f32, pulse: f32) {
    use super::phase::{draw, pt, DIM, INK};
    use crate::ui::draw::halo;
    let mut back = vec![];
    let mut front = vec![];
    for h in 0..24 {
        if h as f32 / 24.0 > show * 1.05 {
            continue;
        }
        let a = h as f32 / 24.0 * std::f32::consts::TAU;
        let (x, y) = (cx + a.sin() * RING_R, cy - a.cos() * RING_R);
        let n = d.count[h];
        let newest = d.newest == Some(h);
        if n > 0 {
            let c = if d.critical[h] { RED } else if h == d.now { GOLD } else { LILAC };
            let r = (1.6 + 0.4 * (n.min(4) as f32)).min(3.2);
            let glow = if newest { 0.45 + 0.55 * pulse } else { 0.3 };
            halo(pm, x, y, c, glow, 3.4 + if newest { 2.2 * pulse } else { 0.0 });
            front.push(pt(x, y, (r + if newest { 0.6 * pulse } else { 0.0 }).min(3.2), c));
        } else if h == d.now {
            halo(pm, x, y, GOLD, 0.35 + 0.3 * pulse, 4.0);
            front.push(pt(x, y, 2.6, GOLD));
        } else if h < d.now {
            back.push(pt(x, y, 1.6, DIM));
        } else {
            back.push(pt(x, y, 2.1, DIM.a(0.9)));
            back.push(pt(x, y, 1.2, INK));
        }
    }
    draw(pm, 0.0, 0.0, &back);
    draw(pm, 0.0, 0.0, &front);
    // The count, in the dot face, in the middle.
    let shown = unread.round() as usize;
    let s = if shown > 99 { "99".to_string() } else { shown.to_string() };
    let (dot, gap) = (2.6, 0.8);
    let w = crate::ui::dots::text_sized_w(&s, dot, gap);
    let c = if shown > 0 { FG } else { DIM };
    crate::ui::dots::text_sized(pm, cx - w / 2.0, cy - 7.0 * (dot + gap) / 2.0 + 0.5, &s, dot, gap, c, if shown > 0 { 2.0 } else { 0.0 }, 1);
}

/// A swell: up and back down once.
fn swell(since: Instant, now: Instant) -> f32 {
    let t = crate::ui::anim::t(since, now, PULSE_MS);
    if now < since { 0.0 } else { 0.5 - 0.5 * (t * std::f32::consts::TAU).cos() }
}

impl NotifPanel {
    fn pulsing(&self, now: Instant) -> bool {
        self.pulses.iter().any(|p| now < *p + std::time::Duration::from_millis(PULSE_MS))
    }
}

impl Panel for NotifPanel {
    fn width(&self) -> f32 {
        W
    }

    fn room(&self) -> f32 {
        2.0 * PAD + HEAD + UNDER + LIST_MAX
    }

    fn height(&mut self, cx: &mut Cx) -> f32 {
        let (now, nf) = (cx.now, &cx.st.notifs);
        let faces: Vec<Face> = nf.list().into_iter().map(|n| Face { n: n.clone(), age: nf.age(n.id) }).collect();
        let held = faces.len();
        self.deck.sync(cx.text, faces, Some(EMPTY + GAP), now, None);
        if self.boot.is_none() {
            // Two swells as it opens, then it rests.
            self.boot = Some(now);
            self.seen = nf.log.len();
            self.pulses = [0, PULSE_MS].map(|m| now + std::time::Duration::from_millis(m)).to_vec();
        } else if nf.log.len() > self.seen {
            self.pulses = vec![now];
        }
        self.seen = nf.log.len();
        self.count.toward(held as f32, now, if self.pulsing(now) && self.count.end() == 0.0 { BOOT_MS } else { 300 });
        2.0 * PAD + HEAD + UNDER + self.deck.height(now).min(LIST_MAX)
    }

    fn ui(&mut self, ui: &mut Ui, st: &State) {
        let nf = &st.notifs;
        let (x, right, now) = (ui.x, ui.x + ui.w, ui.now);
        // The ring itself is live()'s.
        let y = ui.next(0.);
        let mid = y + HEAD / 2.0;
        let (_, k) = super::settings::hover(ui, "quiet", right - 86., mid - 18., 90., 36.);
        ui.toggle("quiet", right - 34., mid - 9., nf.quiet, GOLD);
        label(ui, right - 82., mid - 9.5, 44., "Quiet", 14., if nf.quiet { GOLD } else { super::phase::mix(MUT, FG, k) }, false);
        ui.hit(right - 86., mid - 18., 90., 36., "quiet");
        if nf.clearable() {
            let (_, k) = super::settings::hover(ui, "clear", right - 180., mid - 18., 80., 36.);
            ui.label(right - 172., mid - 9.5, "Clear all", Style::new(14., super::phase::mix(MUT, FG, k)).phase(false), None);
            ui.hit(right - 180., mid - 18., 80., 36., "clear");
        }
        ui.advance(HEAD + UNDER);
        // The cards, through a window that scrolls once they outgrow it. It
        // is as wide as the panel, so what slides off goes at its edge.
        let y0 = ui.y;
        let total = self.deck.height(now);
        let vis = total.min(LIST_MAX).round();
        self.scroll = self.scroll.clamp(0.0, (total - vis).max(0.0));
        ui.hit(x, y0, ui.w, vis, "list");
        let ox = x - PAD;
        let pointer = ui.pointer.map(|(px, py)| (px - ox, py - y0)).filter(|p| p.1 >= 0.0 && p.1 < vis);
        if let (true, Some(mut v)) = (ui.pm.is_some(), Canvas::new(W as u32, vis.max(1.0) as u32)) {
            let hits = self.deck.draw(ui.text, &mut v, PAD, -self.scroll, vis, pointer, now);
            // Hits only where the window shows them.
            for h in hits {
                let (t, b) = (h.y.max(0.0), (h.y + h.h).min(vis));
                if b > t {
                    ui.hits.push(Hit { x: h.x + ox, y: t + y0, h: b - t, ..h });
                }
            }
            ui.paint(|pm, _| crate::cards::lay(pm, &v, ox, y0, 1.0));
        }
        if let Some(a) = self.deck.empty(now) {
            let y = y0;
            icon(ui, x + 24., y + EMPTY / 2., art::BELL, 3., LILAC.a(a), a);
            label(ui, x + 54., y + EMPTY / 2. - 11., 280., "All caught up", 16., FG.a(a), true);
        }
        ui.advance(vis);
    }

    fn click(&mut self, id: &str, cx: &mut Cx) {
        let nf = &mut cx.st.notifs;
        match id {
            "quiet" => nf.quiet = !nf.quiet,
            "clear" => {
                self.deck.sweep(self.scroll, LIST_MAX, cx.now, |n| n.id >= crate::notifs::DIALOG);
                self.scroll = 0.0;
                nf.clear();
            }
            id if id.starts_with("dismiss:") => {
                if let Ok(n) = id[8..].parse() {
                    nf.dismiss(n);
                }
            }
            _ => match parse_hit(id) {
                Some((n, None)) => click(nf, n),
                Some((n, Some(b))) => nf.press(n, b),
                None => {}
            },
        }
    }

    fn scroll(&mut self, id: &str, dir: i32, _: &mut Cx) {
        if id == "list" || id.starts_with("dismiss:") || parse_hit(id).is_some() {
            self.scroll -= dir as f32 * 60.0;
        }
    }

    fn animating(&self, now: Instant) -> bool {
        self.deck.flow.busy(now)
    }

    fn alive(&self, now: Instant) -> bool {
        self.pulsing(now) || self.count.busy(now)
    }

    fn live(&mut self, ui: &mut Ui, st: &State) {
        let (cx, cy) = ring_at(ui.x, ui.y);
        let now = ui.now;
        let show = crate::view::out_cubic(self.boot.map_or(0.0, |b| crate::ui::anim::t(b, now, BOOT_MS)));
        let pulse = self.pulses.iter().map(|p| swell(*p, now)).fold(0.0, f32::max);
        let (d, count) = (day(st), self.count.get(now));
        ui.paint(|pm, _| ring(pm, cx, cy, &d, count, show, pulse));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notifs::{Notifs, DIALOG};
    use crate::notify::{Ask, Notif};
    use crate::panels::make;
    use crate::state::Open;
    use crate::ui::text::Text;
    use crate::view::{Out, Pointer, View, BTN_LEFT};
    use std::time::Duration;

    /// The panel as the app runs it, a frame at a time.
    struct Desk {
        st: State,
        text: Text,
        view: Box<dyn View>,
        now: Instant,
        pm: Canvas,
        told: Vec<Ask>,
    }

    fn note(id: u32, app: &str) -> Notif {
        Notif { id, app: app.into(), summary: format!("note {id}"), body: "a line of it".into(), timeout: -1, ..Default::default() }
    }

    impl Desk {
        fn new(notes: Vec<Notif>) -> Desk {
            let mut st = State { notifs: Notifs::demo(), ..Default::default() };
            let now = Instant::now();
            for n in notes {
                st.notifs.incoming(n, now);
            }
            st.open = Some(Open { panel: "Notif".into(), monitor: String::new(), x: 1700.0, fresh: true });
            let view = make("Notif", &mut st, true).unwrap();
            let mut d = Desk { st, text: Text::default(), view, now, pm: Canvas::new(1, 1).unwrap(), told: vec![] };
            d.run(20);
            d
        }
        fn cx<R>(&mut self, f: impl FnOnce(&mut dyn View, &mut Cx) -> R) -> R {
            let mut out: Vec<Out> = vec![];
            f(self.view.as_mut(), &mut Cx { st: &mut self.st, text: &mut self.text, out: &mut out, now: self.now, screen_w: 1920.0, screen_h: 1080.0 })
        }
        /// One turn of the loop and a frame.
        fn frame(&mut self) {
            self.now += Duration::from_millis(16);
            self.told.extend(crate::toasts::pump(&mut self.st, self.now).1);
            let (w, h) = self.cx(|v, cx| v.size(cx));
            let mut pm = Canvas::new(w, h).unwrap();
            self.cx(|v, cx| {
                v.invalidate();
                v.draw(cx, &mut pm)
            });
            self.pm = pm;
        }
        fn run(&mut self, frames: u32) {
            (0..frames).for_each(|_| self.frame());
        }
        fn press(&mut self, id: &str) {
            let (x, y, w, h) = self.view.hit_rect(id).unwrap_or_else(|| panic!("no {id}"));
            let (x, y, button) = (x + w / 2.0, y + h / 2.0, BTN_LEFT);
            self.cx(|v, cx| {
                v.pointer(cx, &Pointer::Motion(x, y));
                v.pointer(cx, &Pointer::Press { x, y, button });
                v.pointer(cx, &Pointer::Release { x, y, button });
            });
        }
        fn card(&self) -> (i32, i32, i32, i32) {
            self.view.input().unwrap()[0]
        }
    }

    #[test]
    fn the_surface_stays_while_the_card_glides() {
        let mut d = Desk::new((1..=3).map(|i| note(i, "Mail")).collect());
        let size = (d.pm.width(), d.pm.height());
        let mut h = d.card().3;
        // First open fits at once.
        let first = h;
        d.run(1);
        assert_eq!(d.card().3, first);
        for k in 0..60 {
            match k {
                2 => d.st.notifs.incoming(note(9, "Chat"), d.now),
                7 => d.st.notifs.dismiss(2),
                12 => d.press("clear"),
                _ => {}
            }
            d.frame();
            assert_eq!((d.pm.width(), d.pm.height()), size);
            let c = d.card();
            assert!((c.3 - h).abs() < 110, "frame {k}: {h} to {}", c.3);
            // The header does not move, and nothing at all shows below.
            assert_eq!((c.0, c.1), (0, 14));
            h = c.3;
            let px = d.pm.pixmap().unwrap();
            let below = ((c.1 + c.3 + 1) * size.0 as i32 * 4) as usize;
            assert!(px.data()[below..].iter().all(|b| *b == 0), "frame {k}");
        }
        assert!(h < first);
        // Clear all fits what it leaves without a bounce past it.
        d.run(5);
        assert_eq!(d.card().3, h);
    }

    #[test]
    fn at_rest_it_asks_for_no_frames() {
        let mut d = Desk::new(vec![note(1, "Mail")]);
        d.run(200);
        assert!(!d.view.animating(d.now));
        d.st.notifs.incoming(note(2, "Mail"), d.now);
        d.frame();
        assert!(d.view.animating(d.now));
        d.run(80);
        assert!(!d.view.animating(d.now));
    }

    #[test]
    fn every_close_and_action_is_told_once_even_if_the_panel_goes_midway() {
        let mut act = note(1, "Chat");
        act.actions = vec![("open".into(), "Open".into())];
        let mut d = Desk::new(vec![act, note(2, "Mail"), note(3, "Mail")]);
        d.run(20);
        d.press("act:1:0");
        // Nobody waits for the card to finish leaving.
        d.frame();
        assert_eq!(d.told, [Ask::Action(1, "open".into()), Ask::Closed(1, 2)]);
        d.run(20);
        d.press("dismiss:2");
        d.run(3);
        assert!(d.view.animating(d.now));
        // Gone midway: a new panel, everything already said.
        d.st.open = None;
        d.told.extend(crate::toasts::pump(&mut d.st, d.now).1);
        d.view = make("Notif", &mut d.st, false).unwrap();
        d.run(30);
        assert_eq!(d.told.len(), 3);
        assert_eq!(d.told[2], Ask::Closed(2, 2));
        assert!(d.st.notifs.get(3).is_some());
    }

    #[test]
    fn clear_all_leaves_a_waiting_dialog_be() {
        let ask = DIALOG | 1;
        let mut d = Desk::new(vec![note(1, "Mail"), note(ask, "Tether"), note(2, "Mail")]);
        d.run(20);
        d.press("clear");
        d.run(40);
        assert!(d.told.iter().all(|a| !matches!(a, Ask::Closed(id, _) if *id == ask)));
        assert_eq!(d.told.len(), 2);
        assert_eq!(d.st.notifs.list().len(), 1);
        // Nothing left that it would clear.
        assert!(d.view.hit_rect("clear").is_none());
    }
}
