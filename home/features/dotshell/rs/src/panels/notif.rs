// The notification panel: today as a ring of hours round the count, Quiet,
// and every notification held. Opening it is reading it (notifs.rs follows
// the open dropdown). At rest nothing in it moves and it asks for no frames.
use super::kit::{self, FG, GOLD, LILAC, MUT};
use super::Panel;
use crate::art;
use crate::cards::{self, carry_out, Card, Deck, Key as CardKey};
use crate::gfx::Canvas;
use crate::notifs::{local_hm, now_ms};
use crate::state::State;
use crate::theme::*;
use crate::ui::draw::Rgba;
use crate::ui::flow::{Curve, Glide};
use crate::ui::text::Style;
use crate::ui::{Hit, Ui};
use crate::view::{keys, Cx, Key, Pointer};
use std::time::{Duration, Instant};

pub struct NotifPanel {
    deck: Deck,
    /// How far the list is scrolled, and what is left of the way there
    /// (keys and the wheel glide it; a finger has it at once).
    scroll: f32,
    push: Glide,
    /// How far the scroll thumb has come on (there is more than shows).
    thumb: Glide,
    /// It is neither at the top nor at the end.
    free: bool,
    /// Where the cards stood in the window when last drawn, topmost in
    /// sight first: scrolled, the first that is still there stays put.
    stood: Vec<(CardKey, f32)>,
    /// The card just opened or folded: that one stays put.
    hold: Option<CardKey>,
    /// How far the list was scrolled for that so far.
    slid: f32,
    /// The card the keyboard went to is brought into sight until then.
    reveal: Option<Instant>,
    /// Where that ends the list goes by itself: nothing is held until
    /// something else changes.
    led: bool,
    /// The keyboard is on the header: on one of HEADER.
    head: Option<usize>,
    /// When it first showed: the ring comes on from there.
    boot: Option<Instant>,
    /// The number in the ring, on its way to what is so.
    count: Glide,
    /// The ring's swells: each from its moment on, in its hour. They run
    /// to their end whatever comes meanwhile.
    pulses: Vec<(Instant, usize)>,
    /// The hours' dots as they are on their way to what the day is now.
    hours: Option<([Hour; 24], [Hour; 24], Glide)>,
    /// How far `Clear all` is there, and how far Quiet is on.
    clear: Option<Glide>,
    /// 0 all, 1 private, 2 quiet; and the word beside it, going over.
    quiet: Option<Glide>,
    word: Option<(u8, u8, Glide)>,
    /// Arrivals counted so far, to swell for each, and what flies to the
    /// ring: a dot of this colour from this place in the list, since then.
    seen: usize,
    flies: Vec<(Rgba, (f32, f32), Instant)>,
    /// All was cleared: the bell swings from then on.
    swing: Option<Instant>,
}

impl NotifPanel {
    pub fn new(_: &mut State) -> NotifPanel {
        NotifPanel {
            deck: Deck::new(W - 2.0 * PAD, GAP, false),
            scroll: 0.0,
            push: Glide::still(0.0),
            thumb: Glide::still(0.0),
            free: false,
            stood: vec![],
            hold: None,
            slid: 0.0,
            reveal: None,
            led: false,
            head: None,
            boot: None,
            count: Glide::still(0.0),
            pulses: vec![],
            hours: None,
            clear: None,
            quiet: None,
            word: None,
            seen: 0,
            flies: vec![],
            swing: None,
        }
    }
}

const W: f32 = 412.0;
const PAD: f32 = 16.0;
const LIST_MAX: f32 = 520.0;
const GAP: f32 = 10.0;
/// The ring's box, and from it to the list.
const COUNT_MS: u64 = 300;
const HEAD: f32 = 2.0 * (RING_R + 6.0);
const UNDER: f32 = 14.0;
/// "All caught up", where the list was.
const EMPTY: f32 = 44.0;
const BOOT_MS: u64 = 600;
const PULSE_MS: u64 = 900;
/// An arrival's dot is this long on its way to the ring; the bell swings
/// this long.
const FLY_MS: u64 = 300;
/// Landed it goes as the hour it landed on swells.
const LAND_MS: u64 = 200;
const SWING_MS: u64 = 700;
/// What the keyboard finds in the header.
const HEADER: [&str; 2] = ["clear", "quiet"];
/// The switch at its right, with its word.
const ROOM: f32 = 122.0;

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

/// How an hour's dot looks at rest: its size and colour, its glow and how
/// far that goes. (A hollow one is dark in the middle and does not glow.)
#[derive(Clone, Copy, PartialEq, Debug)]
struct Hour {
    r: f32,
    c: Rgba,
    glow: f32,
    far: f32,
    /// How much of a swell it takes part in.
    swells: f32,
    hollow: bool,
}

impl Hour {
    /// Midnight's first: an hour that brought notifications is lit, bigger
    /// the more it brought (red if one was critical), and the newest
    /// arrival's a little brighter; quiet hours gone by are dim, hours to
    /// come hollow; the hour we are in is gold.
    fn all(d: &Day) -> [Hour; 24] {
        use super::phase::DIM;
        std::array::from_fn(|h| {
            let n = d.count[h];
            let dot = |r, c, glow, far| Hour { r, c, glow, far, swells: 1.0, hollow: false };
            if n > 0 {
                let c = if d.critical[h] { RED } else if h == d.now { GOLD } else { LILAC };
                dot((1.6 + 0.4 * (n.min(4) as f32)).min(3.2), c, if d.newest == Some(h) { 0.45 } else { 0.3 }, 3.4)
            } else if h == d.now {
                Hour { swells: 0.45, ..dot(2.6, GOLD, 0.35, 4.0) }
            } else if h < d.now {
                dot(1.6, DIM, 0.0, 3.4)
            } else {
                Hour { r: 2.1, c: DIM.a(0.9), glow: 0.0, far: 3.4, swells: 0.0, hollow: true }
            }
        })
    }

    /// This far on the way to another.
    fn to(self, o: Hour, k: f32) -> Hour {
        if self.hollow != o.hollow || k >= 1.0 {
            return o;
        }
        let v = |a: f32, b: f32| a + (b - a) * k;
        Hour { r: v(self.r, o.r), c: kit::mix(self.c, o.c, k), glow: v(self.glow, o.glow), far: v(self.far, o.far), swells: v(self.swells, o.swells), hollow: o.hollow }
    }
}

/// The ring's centre for a header starting at (x, y).
fn ring_at(x: f32, y: f32) -> (f32, f32) {
    (x + HEAD / 2.0, y + HEAD / 2.0)
}

/// The ring: 24 dots round the unread count, midnight at the top. Each hour
/// swells with its own `pulse` (0-1). `show` (0-1) brings the dots on
/// clockwise.
fn ring(pm: &mut Canvas, cx: f32, cy: f32, hours: &[Hour; 24], unread: f32, show: f32, pulse: impl Fn(usize) -> f32) {
    use super::phase::{draw, pt, DIM, INK};
    use crate::ui::draw::halo;
    let mut back = vec![];
    let mut front = vec![];
    for (h, o) in hours.iter().enumerate() {
        if h as f32 / 24.0 > show * 1.05 {
            continue;
        }
        let a = h as f32 / 24.0 * std::f32::consts::TAU;
        let (x, y) = (cx + a.sin() * RING_R, cy - a.cos() * RING_R);
        if o.hollow {
            back.extend([pt(x, y, o.r, o.c), pt(x, y, 1.2, INK)]);
        } else if o.glow <= 0.0 {
            back.push(pt(x, y, o.r, o.c));
        } else {
            let p = o.swells * pulse(h);
            halo(pm, x, y, o.c, o.glow + (1.0 - o.glow) * p, o.far + 2.2 * p);
            front.push(pt(x, y, (o.r + 0.6 * p).min(3.2), o.c));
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
        self.pulses.iter().any(|p| now < p.0 + Duration::from_millis(PULSE_MS))
    }

    fn flying(&self, now: Instant) -> bool {
        self.flies.iter().any(|f| now < f.2 + Duration::from_millis(FLY_MS + LAND_MS))
    }

    /// How far the list is scrolled as it is seen, on a whole pixel.
    fn off(&self, now: Instant) -> f32 {
        (self.scroll + self.push.get(now)).clamp(0.0, self.way(now)).round()
    }

    /// How far it can be scrolled. (While it grows that may be a few pixels
    /// further than it is long yet: less than anyone sees, and what is held
    /// need not give way for them.)
    fn way(&self, now: Instant) -> f32 {
        let tall = self.deck.height(now);
        ((tall + 8.0).min(tall.max(self.deck.end())) - LIST_MAX).max(0.0)
    }

    /// How much of the list shows.
    fn view(&self, now: Instant) -> f32 {
        self.deck.height(now).min(LIST_MAX).round()
    }

    /// The list's place this frame: scrolled, what stood in the window
    /// stands there still, whatever came, went or grew above it.
    fn anchor(&mut self, now: Instant) {
        if self.deck.flow.busy(now) && self.deck.flow.base.is_some() {
            // (Where there is no way to go yet it gives way, for good: to
            // catch up once there is would take it there and back.)
            let way = if self.reveal.is_some() { f32::MAX } else { self.way(now) };
            self.scroll = self.scroll.clamp(0.0, way);
            // (That one, until all of it rests.)
            self.hold = self.deck.flow.base.clone();
        }
        if self.reveal.is_some_and(|t| now >= t) {
            self.reveal = None;
        }
        if self.reveal.is_some() {
            if let Some((y, h)) = self.deck.focused().and_then(|k| self.deck.flow.rest(k)) {
                let view = self.deck.end().min(LIST_MAX);
                let to = self.scroll.min(y).max((y + h - view).min(y));
                if (to - self.scroll).abs() > 0.5 {
                    let now_at = self.scroll + self.push.get(now);
                    self.scroll = to;
                    self.push = Glide::still(now_at - to);
                    self.push.go(0.0, now, 0, 160, Curve::Out);
                }
            }
        }
        let most = (self.deck.height(now).max(self.deck.end()) - LIST_MAX).max(0.0);
        // (Not for something that goes again at once.)
        let more = if self.deck.end() > LIST_MAX { 1.0 } else { 0.0 };
        if self.thumb.end() != more {
            self.thumb.go(more, now, if more > 0.0 { 160 } else { 0 }, kit::HOVER_MS, Curve::Out);
        }
        self.free = self.scroll > 0.0 && self.scroll < most;
        self.scroll = self.scroll.clamp(0.0, most);
        if !self.deck.flow.busy(now) {
            self.hold = None;
        }
    }

    /// The list goes by `d`: at once with a finger, over `ms` for a notch.
    fn scroll_by(&mut self, d: f32, now: Instant, ms: u64) {
        let most = (self.deck.height(now) - LIST_MAX).max(0.0);
        let shown = (self.scroll + self.push.get(now)).clamp(0.0, most);
        // (In parts of a pixel that add up without a rest.)
        let to = if ms > 0 { self.scroll } else { shown } + (d * 64.0).round() / 64.0;
        self.scroll = to.clamp(0.0, most);
        self.push = Glide::still(if ms > 0 { shown - self.scroll } else { 0.0 });
        self.push.go(0.0, now, 0, ms, Curve::Out);
        self.stood.clear();
        // (Whoever scrolls has the say, not the card the keyboard is on.)
        self.reveal = None;
    }

    /// Does what the cards want done.
    fn act(&mut self, acts: Vec<cards::Act>, cx: &mut Cx) {
        for a in &acts {
            if let cards::Act::Scroll(d) = a {
                self.scroll_by(*d, cx.now, 0);
            }
        }
        carry_out(&mut cx.st.notifs, &acts);
        cx.out.push(crate::view::Out::Changed);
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
        let faces = |s: Vec<&crate::notify::Notif>| s.into_iter().map(|n| Card { n: n.clone(), age: nf.age(n.id), fresh: nf.fresh.contains(&n.id) }).collect();
        let list: Vec<Vec<Card>> = cards::stacks(nf.list()).into_iter().map(faces).collect();
        let newest = list.iter().flatten().max_by_key(|c| nf.when(c.n.id)).map(|c| (cards::key(&c.n), cards::dot(&c.n)));
        // (A list that is all in sight, or pushed against an end, hangs from
        // its top.)
        let held = self.free && self.deck.end().max(self.deck.height(now)) > LIST_MAX;
        let hold: Vec<CardKey> = if held && self.scroll > 0.0 || self.hold.is_some() { self.hold.iter().chain(self.stood.iter().map(|s| &s.0)).cloned().collect() } else { vec![] };
        // (As far as it has come, and on from there for what is new. While a
        // card is brought into sight that alone says how far.)
        self.led = self.reveal.is_some() || self.led && self.deck.flow.busy(now);
        if !self.led {
            self.scroll = (self.scroll + self.deck.flow.slid(now) - self.slid).max(0.0);
        }
        let hold = if self.reveal.is_some() { vec![] } else { hold };
        self.deck.window(self.scroll, LIST_MAX);
        let runs = self.deck.flow.runs;
        self.deck.sync(cx.text, list, Some(EMPTY), &hold, now);
        self.led &= self.reveal.is_some() || self.deck.flow.runs == runs;
        self.slid = self.deck.flow.slid(now);
        self.anchor(now);
        if self.boot.is_none() {
            // Two swells as it opens, then it rests.
            self.boot = Some(now);
            self.seen = nf.log.len();
            let d = day(cx.st);
            let hours = d.newest.into_iter().chain((d.newest != Some(d.now)).then_some(d.now));
            self.pulses = hours.flat_map(|h| [0, PULSE_MS].map(|m| (now + Duration::from_millis(m), h))).collect();
            self.count.toward(nf.fresh.len() as f32, now, BOOT_MS);
        } else if nf.log.len() > self.seen {
            // A dot of its colour goes from the new card to the hour it is,
            // which swells as it lands.
            // (What swells goes on: this one takes over from it.)
            self.pulses.retain(|p| now < p.0 + Duration::from_millis(PULSE_MS));
            if let Some(h) = day(cx.st).newest {
                self.pulses.push((now + Duration::from_millis(FLY_MS - 60), h));
            }
            if let Some((k, (dx, dy, c))) = newest {
                let y = self.deck.flow.rest(&k).map_or(0.0, |r| r.0) - self.scroll;
                self.flies.push((c, (dx, (y + dy).clamp(0.0, LIST_MAX)), now));
            }
        }
        self.flies.retain(|f| now < f.2 + Duration::from_millis(FLY_MS + LAND_MS));
        self.seen = nf.log.len();
        self.count.toward(nf.fresh.len() as f32, now, COUNT_MS);
        2.0 * PAD + HEAD + UNDER + self.view(now)
    }

    fn ui(&mut self, ui: &mut Ui, st: &State) {
        let nf = &st.notifs;
        let (x, right, now) = (ui.x, ui.x + ui.w, ui.now);
        // The ring itself is live()'s.
        let y = ui.next(0.);
        let mid = y + HEAD / 2.0;
        let on = |id: &str| self.head.is_some_and(|h| HEADER[h] == id);
        let (_, k) = kit::hover(ui, "quiet", right - ROOM, mid - 17., ROOM, 34.);
        // A switch with a place between on and off.
        let still = nf.still();
        let q = self.quiet.get_or_insert(Glide::still(still as f32));
        q.toward(still as f32, now, 160);
        let at = q.get(now);
        let lit = at.min(1.0);
        ui.paint(|pm, _| {
            let (x, y) = (right - 50., mid - 9.);
            crate::ui::rrect(pm, x, y, 50.0, 18.0, 6.0, FG.a(0.08));
            crate::ui::rrect(pm, x + 2.0 + 16.0 * at, y + 2.0, 14.0, 14.0, 4.0, kit::mix(kit::mix(kit::DIM, FG, 0.25), GOLD, lit));
        });
        // The word goes before the next one comes.
        let (was, is, over) = self.word.get_or_insert((still, still, Glide::still(1.0)));
        if *is != still {
            (*was, *is) = (*is, still);
            *over = Glide::still(0.0);
            over.go(1.0, now, 0, 200, Curve::Even);
        }
        let t = over.get(now);
        for (n, a) in [(*was, 1.0 - 2.0 * t), (*is, 2.0 * t - 1.0)].into_iter().filter(|w| w.1 > 0.0) {
            let (s, c) = [("Quiet", kit::mix(MUT, FG, k)), ("Private", GOLD), ("Quiet", GOLD)][n as usize % 3];
            ui.paint(|pm, text| {
                let Some(mut c2) = Canvas::new(60, 24) else { return };
                let st = Style::new(14., c).phase(false);
                let w = text.measure(s, st, None).0;
                text.draw(&mut c2, 60.0 - w.ceil(), 0.0, s, st, None);
                cards::lay(pm, &c2, right - 58. - 60., mid - 9.5, a);
            });
        }
        ui.hit(right - ROOM, mid - 17., ROOM, 34., "quiet");
        if on("quiet") {
            ui.paint(|pm, _| kit::focus(pm, right - ROOM, mid - 17., ROOM, 34., kit::ROW_R));
        }
        let clear = self.clear.get_or_insert(Glide::still(if nf.clearable() { 1.0 } else { 0.0 }));
        clear.toward(if nf.clearable() { 1.0 } else { 0.0 }, now, 120);
        let there = clear.get(now);
        if there > 0.0 {
            let (_, k) = kit::hover(ui, "clear", right - ROOM - 84., mid - 17., 76., 34.);
            ui.paint(|pm, text| {
                let Some(mut c) = Canvas::new(76, 34) else { return };
                text.draw(&mut c, 0.0, 7.5, "Clear all", Style::new(14., kit::mix(MUT, FG, k)).phase(false).center(), Some(76.));
                if on("clear") {
                    kit::focus(&mut c, 0.0, 0.0, 76., 34., kit::ROW_R);
                }
                cards::lay(pm, &c, right - ROOM - 84., mid - 17., there);
            });
        }
        if nf.clearable() {
            ui.hit(right - ROOM - 84., mid - 17., 76., 34., "clear");
        }
        ui.advance(HEAD + UNDER);
        // The cards, through a window that scrolls once they outgrow it. It
        // is as wide as the panel, so what slides off goes at its edge.
        let y0 = ui.y;
        let vis = self.view(now);
        let total = self.deck.height(now);
        let off = self.off(now);
        ui.hit(x - PAD, y0, W, vis, "list");
        let ox = x - PAD;
        let pointer = ui.pointer.map(|(px, py)| (px - ox, py - y0)).filter(|p| p.1 >= 0.0 && p.1 < vis);
        if let (true, Some(mut v)) = (ui.pm.is_some(), Canvas::new(W as u32, vis.max(1.0) as u32)) {
            let hits = self.deck.draw(ui.text, &mut v, PAD, off, vis, pointer, now);
            // Hits only where the window shows them.
            for h in hits {
                let (t, b) = (h.y.max(0.0), (h.y + h.h).min(vis));
                if b > t {
                    ui.hits.push(Hit { x: h.x + ox, y: t + y0, h: b - t, ..h });
                }
            }
            kit::thumb(&mut v, W - 9.0, 0.0, vis, total, off, self.thumb.get(now));
            ui.paint(|pm, _| kit::soft(pm, &v, ox, y0, off, total - vis - off));
        }
        self.stood = self.deck.tops(now).into_iter().map(|(k, y)| (k, y - self.scroll)).collect();
        // Those above the window last: they are no measure of what shows.
        let n = self.stood.iter().position(|s| s.1 >= 0.0).unwrap_or(0);
        self.stood.rotate_left(n);
        if let Some(a) = self.deck.empty(now) {
            // (Its bell is live()'s: it may swing.)
            // (Text takes no alpha of its own.)
            ui.paint(|pm, text| {
                let Some(mut c) = Canvas::new(280, 24) else { return };
                text.draw(&mut c, 0.0, 0.0, "All caught up", Style::new(16., FG).phase(true), None);
                cards::lay(pm, &c, x + 54., y0 + EMPTY / 2. - 11., a);
            });
        }
        ui.advance(vis);
    }

    fn click(&mut self, id: &str, cx: &mut Cx) {
        let nf = &mut cx.st.notifs;
        match id {
            "quiet" => nf.hush(),
            "clear" if nf.clearable() => {
                let shown = self.off(cx.now);
                self.deck.sweep(shown, LIST_MAX, cx.now, |n| n.id >= crate::notifs::DIALOG);
                self.scroll = 0.0;
                self.push = Glide::still(0.0);
                self.stood.clear();
                nf.clear();
                if nf.list().is_empty() {
                    self.swing = Some(cx.now + Duration::from_millis(COUNT_MS + 100));
                }
                self.head = self.head.map(|_| 1);
            }
            _ => {}
        }
    }

    fn pointer(&mut self, ev: &Pointer, id: Option<&str>, cx: &mut Cx) -> bool {
        if matches!(ev, Pointer::Press { .. }) {
            self.head = None;
            self.reveal = None;
        }
        // Whatever opens or folds under the pointer stays under it.
        if let (Pointer::Release { .. }, Some((n, _))) = (ev, id.and_then(cards::part)) {
            self.hold = cx.st.notifs.get(n).map(cards::key);
        }
        let Some(acts) = self.deck.pointer(ev, id, cx.now) else { return false };
        self.act(acts, cx);
        true
    }

    fn inert(&self, id: &str) -> bool {
        id == "list" || self.deck.inert(id)
    }

    fn scroll(&mut self, id: &str, dir: i32, cx: &mut Cx) {
        if id == "list" || cards::part(id).is_some() {
            self.scroll_by(dir as f32 * -60.0, cx.now, kit::NOTCH_MS);
        }
    }

    fn key(&mut self, k: &Key, cx: &mut Cx) -> bool {
        if let Some(h) = self.head {
            let clear = cx.st.notifs.clearable();
            match k.code {
                keys::LEFT | keys::RIGHT | keys::TAB => self.head = Some(if clear && h == 1 { 0 } else { 1 }),
                keys::ENTER | keys::KPENTER => self.click(HEADER[h], cx),
                keys::ESC => self.head = None,
                keys::DOWN => {
                    self.head = None;
                    self.deck.key(k);
                }
                _ => return false,
            }
            return true;
        }
        self.hold = self.deck.focused().cloned();
        match self.deck.key(k) {
            Some(acts) => {
                self.reveal = Some(cx.now + Duration::from_millis(240));
                self.act(acts, cx);
                true
            }
            // Up from the first card, or with no card to go to.
            None if matches!(k.code, keys::UP | keys::DOWN | keys::TAB) => {
                self.deck.blur();
                self.head = Some(if cx.st.notifs.clearable() { 0 } else { 1 });
                true
            }
            None => false,
        }
    }

    fn animating(&self, now: Instant) -> bool {
        let label = |g: &Option<Glide>| g.is_some_and(|g| g.busy(now));
        self.deck.busy(now) || self.push.busy(now) || self.thumb.busy(now) || label(&self.clear) || label(&self.quiet) || self.word.as_ref().is_some_and(|w| w.2.busy(now))
    }

    fn alive(&self, now: Instant) -> bool {
        self.pulsing(now) || self.count.busy(now) || self.flying(now) || self.hours.as_ref().is_some_and(|h| h.2.busy(now)) || self.swing.is_some_and(|s| now < s + Duration::from_millis(SWING_MS))
    }

    fn live(&mut self, ui: &mut Ui, st: &State) {
        let (cx, cy) = ring_at(ui.x, ui.y);
        let now = ui.now;
        let show = crate::view::out_cubic(self.boot.map_or(0.0, |b| crate::ui::anim::t(b, now, BOOT_MS)));
        let pulse = |h: usize| self.pulses.iter().filter(|p| p.1 == h).map(|p| swell(p.0, now)).fold(0.0, f32::max);
        let (d, count) = (day(st), self.count.get(now));
        // An hour that brought something new is so once that has landed.
        let is = Hour::all(&d);
        let (from, to, way) = self.hours.get_or_insert((is, is, Glide::still(1.0)));
        if *to != is {
            let k = way.get(now);
            *from = std::array::from_fn(|h| from[h].to(to[h], k));
            *to = is;
            *way = Glide::still(0.0);
            way.go(1.0, now, if self.flies.is_empty() { 0 } else { FLY_MS - 60 }, 160, Curve::Out);
        }
        let k = way.get(now);
        let hours: [Hour; 24] = std::array::from_fn(|h| from[h].to(to[h], k));
        let list = ui.y + HEAD + UNDER;
        let a = d.now as f32 / 24.0 * std::f32::consts::TAU;
        let hour = (cx + a.sin() * RING_R, cy - a.cos() * RING_R);
        let x0 = ui.x;
        ui.paint(|pm, _| {
            ring(pm, cx, cy, &hours, count, show, pulse);
            for (c, (fx, fy), since) in &self.flies {
                let t = crate::ui::anim::t(*since, now, FLY_MS);
                // Out of its card, and into the hour.
                let a = crate::ui::anim::t(*since, now, 60).min(1.0 - crate::ui::anim::t(*since + Duration::from_millis(FLY_MS), now, LAND_MS));
                if a <= 0.0 {
                    continue;
                }
                // Off slowly, up and over, and in.
                let e = t * t * (3.0 - 2.0 * t);
                let (x1, y1) = (x0 + fx, list + fy);
                let (x, y) = (x1 + (hour.0 - x1) * e - 22.0 * (e * std::f32::consts::PI).sin(), y1 + (hour.1 - y1) * e);
                crate::ui::draw::halo(pm, x, y, *c, 0.5 * a, 4.0);
                super::phase::draw(pm, 0.0, 0.0, &[super::phase::pt(x, y, 2.6, c.a(a))]);
            }
            if let Some(a) = self.deck.empty(now) {
                let t = self.swing.filter(|s| now >= *s).map_or(1.0, |s| crate::ui::anim::t(s, now, SWING_MS));
                bell(pm, x0 + 24.0, list + EMPTY / 2.0, crate::ui::anim::wiggle(t, 2.0) * 0.6, LILAC.a(a));
            }
        });
    }
}

/// The bell, hanging from its top and swung this far (radians).
fn bell(pm: &mut Canvas, x: f32, y: f32, swing: f32, c: Rgba) {
    let (sin, cos) = swing.sin_cos();
    let mut dots = vec![];
    for (j, row) in art::BELL.iter().enumerate() {
        for (i, ch) in row.chars().enumerate() {
            if ch == '#' {
                let (u, v) = ((i as f32 - 3.0) * 3.0, j as f32 * 3.0);
                dots.push(super::phase::pt(x + u * cos - v * sin, y - 9.0 + u * sin + v * cos, 1.25, c));
            }
        }
    }
    crate::ui::draw::halo(pm, x, y, c, 0.25, 7.0);
    super::phase::draw(pm, 0.0, 0.0, &dots);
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
            self.told.extend(crate::toasts::turn(&mut self.st, self.now, false, None).asks);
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
            let (x, y, w, h) = self.at(id).unwrap_or_else(|| panic!("no {id}"));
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

    impl Desk {
        fn at(&self, id: &str) -> Option<(f32, f32, f32, f32)> {
            crate::panels::find_hit(self.view.hits(), id)
        }
        fn mid(&self, id: &str) -> (f32, f32) {
            let (x, y, w, h) = self.at(id).unwrap_or_else(|| panic!("no {id}"));
            (x + w / 2.0, y + h / 2.0)
        }
        /// Press on `id`, move by (dx, dy) over so many frames, let go.
        fn drag(&mut self, id: &str, dx: f32, dy: f32, frames: u32) {
            let (x, y) = self.mid(id);
            self.cx(|v, cx| {
                v.pointer(cx, &Pointer::Motion(x, y));
                v.pointer(cx, &Pointer::Press { x, y, button: BTN_LEFT })
            });
            for k in 1..=frames {
                let t = k as f32 / frames as f32;
                self.cx(|v, cx| v.pointer(cx, &Pointer::Motion(x + dx * t, y + dy * t)));
                self.frame();
            }
            self.cx(|v, cx| v.pointer(cx, &Pointer::Release { x: x + dx, y: y + dy, button: BTN_LEFT }));
        }
        fn key(&mut self, code: u32) {
            self.cx(|v, cx| v.key(cx, &Key { code, ch: None, ctrl: false, shift: false, alt: false, logo: false }));
            self.run(20);
        }
        fn has(&self, id: &str) -> bool {
            self.at(id).is_some()
        }
        /// The cards shown, top to bottom.
        fn cards(&self, of: &[u32]) -> Vec<u32> {
            let mut v: Vec<(i32, u32)> = of.iter().filter_map(|id| Some((self.at(&format!("card:{id}"))?.1 as i32, *id))).filter(|(_, id)| self.has(&format!("card:{id}"))).collect();
            v.sort();
            v.into_iter().map(|c| c.1).collect()
        }
    }

    fn long(id: u32, app: &str) -> Notif {
        Notif { body: "a good many words that go on and on over the edge of it, ".repeat(6), ..note(id, app) }
    }
    fn acting(id: u32, app: &str) -> Notif {
        Notif { actions: vec![("default".into(), "".into()), ("open".into(), "Open".into())], ..note(id, app) }
    }

    #[test]
    fn nothing_flickers_whatever_cuts_in() {
        use crate::shot::flicker::{lively, Guard};
        for mut g in Guard::each() {
        let mut d = Desk::new(vec![]);
        let (mut id, mut next, mut glides) = (0, 0, 0i32);
        let mut fingers = (0u32, 0.0f32);
        for f in 0..450 {
            // Something every 1 to 14 frames: most of it lands mid-motion.
            let asked = f >= next && f < 420;
            // (After a key the view glides while the list still settles: two
            // ways at once, for the asking.)
            glides = if asked { 0 } else { glides - 1 };
            if asked {
                next = f + 1 + g.dice(14);
                let pick = |d: &Desk, g: &mut Guard, what: &str| {
                    let all: Vec<String> = d.view.hits().iter().filter(|h| h.id.starts_with(what)).map(|h| h.id.clone()).collect();
                    (!all.is_empty()).then(|| all[g.dice(all.len() as u32) as usize].clone())
                };
                let what = ["in", "in", "in", "in", "stack:", "stack:", "more:", "dismiss:", "dismiss:", "key", "key", "wheel", "clear", "again", "again", "fingers", "fingers"][g.dice(17) as usize];
                match what {
                    "in" => {
                        id += 1;
                        let app = ["Mail", "Chat", "News", "Phone"][g.dice(4) as usize];
                        let long = [1, 6, 40][g.dice(3) as usize];
                        let n = Notif { summary: g.words(2), body: g.words(long), critical: g.dice(9) == 0, ..note(id, app) };
                        d.st.notifs.incoming(n, d.now);
                    }
                    // One that is there says something else.
                    "again" => {
                        if let Some(n) = d.st.notifs.list().first().map(|n| (*n).clone()) {
                            let long = [1, 6, 40][g.dice(3) as usize];
                            d.st.notifs.incoming(Notif { body: g.words(long), ..n }, d.now);
                        }
                    }
                    "key" => {
                        glides = 12;
                        let code = [keys::DOWN, keys::UP, keys::RIGHT, keys::LEFT, keys::DELETE][g.dice(5) as usize];
                        d.cx(|v, cx| v.key(cx, &Key { code, ch: None, ctrl: false, shift: false, alt: false, logo: false }));
                    }
                    // Two fingers, a few frames on end from here.
                    "fingers" => fingers = (1 + g.dice(12), [-14.0, -3.0, 5.0, 20.0][g.dice(4) as usize]),
                    "wheel" => {
                        glides = 8;
                        let dir = if g.dice(2) == 0 { 1 } else { -1 };
                        d.cx(|v, cx| v.pointer(cx, &Pointer::Scroll { x: 200.0, y: 300.0, dir }));
                    }
                    what => {
                        if let Some(hit) = pick(&d, &mut g, what) {
                            d.press(&hit);
                        }
                    }
                }
            }
            g.finger = fingers.0 > 0 || glides > 0;
            if fingers.0 > 0 {
                fingers.0 -= 1;
                let lift = fingers.0 == 0;
                d.cx(|v, cx| v.pointer(cx, &Pointer::Pan { x: 200.0, y: 300.0, dx: 0.0, dy: if lift { 0.0 } else { fingers.1 }, lift }));
            }
            d.frame();
            g.look(&d.pm, "dotshell-panel", d.view.as_ref(), &lively("Notif", 0, 0), asked);
            g.ring(crate::shot::flicker::ring(0, 0));
        }
        assert!(id > 5);
        }
    }

    impl Desk {
        /// The mean light (0-255) of a part of the panel.
        fn light(&self, x: u32, y: u32, w: u32, h: u32) -> f32 {
            let px = self.pm.pixmap().unwrap();
            let sum: u32 = (y..y + h).flat_map(|y| (x..x + w).map(move |x| (x, y))).map(|(x, y)| px.pixel(x, y).unwrap()).map(|p| p.red() as u32 + p.green() as u32 + p.blue() as u32).sum();
            sum as f32 / (3 * w * h) as f32
        }
    }

    /// Where the hour of the demo's now has its dot (16:21).
    const HOUR: (u32, u32, u32, u32) = (14, 69, 24, 24);

    #[test]
    fn an_arrival_does_not_cut_a_swell_off() {
        // Whatever moment of the one before it comes at.
        for wait in (4..60).step_by(7) {
            let mut d = Desk::new(vec![]);
            d.st.notifs.incoming(note(1, "Mail"), d.now);
            d.run(120);
            d.st.notifs.incoming(note(2, "Mail"), d.now);
            d.run(wait);
            d.st.notifs.incoming(note(3, "Chat"), d.now);
            let mut last = d.light(HOUR.0, HOUR.1, HOUR.2, HOUR.3);
            let (first, mut most) = (last, last);
            for k in 0..100 {
                d.frame();
                let l = d.light(HOUR.0, HOUR.1, HOUR.2, HOUR.3);
                assert!(l > last - 7.0, "{wait}, frame {k}: {last} to {l}");
                (last, most) = (l, most.max(l));
            }
            assert!(most > 1.15 * last, "{first} {most} {last}");
        }
    }

    #[test]
    fn clear_all_goes_with_its_words_and_leaves_no_two_things_in_one_place() {
        let mut d = Desk::new((1..=3).map(|i| note(i, &format!("App {i}"))).collect());
        d.run(200);
        let label = |d: &Desk| d.light(224, 54, 66, 24);
        let (whole, y) = (label(&d), d.at("card:3").unwrap().1 as u32);
        d.press("clear");
        let mut fades = vec![];
        for _ in 0..12 {
            d.frame();
            fades.push(label(&d));
        }
        // (It lights up under the pointer first.)
        let none = *fades.last().unwrap();
        let steps = fades.iter().filter(|l| **l > none + 0.05 * (whole - none)).count();
        assert!((4..=8).contains(&steps) && fades.windows(2).skip(1).all(|w| w[1] <= w[0] + 0.01), "{fades:?}");
        // The top card's own words and "All caught up", by when each is seen.
        let mut d = Desk::new(vec![note(1, "Mail")]);
        d.run(200);
        d.press("clear");
        let mut seen = vec![];
        for _ in 0..30 {
            d.frame();
            seen.push((d.light(300, y + 4, 90, 30) > 21.2, d.light(70, y + 12, 100, 22) > 24.0));
        }
        let bare = d.light(300, y + 4, 90, 30);
        assert!(bare < 21.2, "{bare}");
        let gone = seen.iter().rposition(|s| s.0).unwrap();
        let there = seen[gone..].iter().position(|s| s.1).unwrap();
        assert!(seen[gone + 1..].iter().any(|s| s.1) && there <= 4, "{seen:?}");
    }

    /// What a card says anew covers what it said, within the time it takes
    /// to be as tall as that; its buttons come up from under its edge.
    #[test]
    fn a_card_goes_over_into_what_it_says_now() {
        let with = |n: u32| {
            let mut d = Desk::new(vec![note(1, "Mail")]);
            d.run(200);
            let mut n1 = long(1, "Mail");
            n1.actions = vec![("a".into(), "Answer".into())];
            d.st.notifs.incoming(n1, d.now);
            d.run(n);
            d
        };
        let row = |d: &Desk, y: u32| (64..370).map(|x| d.pm.pixmap().unwrap().pixel(x, y).unwrap().red()).collect::<Vec<_>>();
        let (was, is) = (with(0), with(60));
        let y = was.at("card:1").unwrap().1 as u32;
        // The line of its first words, frame by frame: this much of the new
        // from the right, the rest is the old, and no pixel is a mix. (Bar
        // the faintest: words drawn over nothing first are a hair thinner.)
        let words: Vec<u32> = (y + 50..y + 68).collect();
        let mut from = 306;
        for n in 1..=13 {
            let d = with(n);
            let new = |x: usize| words.iter().all(|y| row(&d, *y)[x].abs_diff(row(&is, *y)[x]) < 40);
            let old = |x: usize| words.iter().all(|y| row(&d, *y)[x].abs_diff(row(&was, *y)[x]) < 40);
            let at = (0..306).rev().take_while(|x| new(*x)).last().unwrap_or(306);
            assert!((0..at).all(old), "frame {n}: mixed left of {at}");
            assert!(at <= from, "frame {n}: {from} to {at}");
            if n == 1 {
                assert!(at > 250, "at once: {at}");
            }
            from = at;
            // A button only where it will be, or not yet.
            let (b, end) = (d.at("act:1:0"), is.at("act:1:0").unwrap());
            assert!(b.is_none_or(|b| b.1 == end.1), "{b:?} {end:?}");
        }
        assert_eq!(from, 0);
    }

    #[test]
    fn a_plain_click_never_dismisses() {
        let mut d = Desk::new(vec![note(1, "Mail"), acting(2, "Chat"), long(3, "News")]);
        // Nothing to do on it: nothing done, and no hand over it.
        d.press("card:1");
        d.run(20);
        assert!(d.told.is_empty() && d.has("card:1"));
        let (x, y) = d.mid("card:1");
        assert!(!d.view.clickable(x, y));
        // Cut off: it opens, and folds again.
        let h = d.at("card:3").unwrap().3;
        d.press("card:3");
        d.run(20);
        assert!(d.at("card:3").unwrap().3 > h + 40.0);
        d.press("card:3");
        d.run(20);
        assert_eq!(d.at("card:3").unwrap().3, h);
        // Its default action, once.
        d.press("card:2");
        d.run(20);
        assert_eq!(d.told, [Ask::Action(2, "default".into()), Ask::Closed(2, 2)]);
        // The right button does nothing, the middle one dismisses.
        let (x, y) = d.mid("card:3");
        for (button, left) in [(0x111, 2), (crate::view::BTN_MIDDLE, 1)] {
            d.cx(|v, cx| {
                v.pointer(cx, &Pointer::Press { x, y, button });
                v.pointer(cx, &Pointer::Release { x, y, button });
            });
            d.run(20);
            assert_eq!(d.st.notifs.list().len(), left);
        }
    }

    #[test]
    fn a_drag_is_not_a_click_and_a_scroll_is_neither() {
        let mut d = Desk::new((1..=9).map(|i| acting(i, &format!("App {i}"))).collect());
        // A little way and slowly: it comes back.
        d.drag("card:9", 60.0, 4.0, 30);
        d.run(20);
        assert!(d.told.is_empty());
        assert_eq!(d.at("card:9").unwrap().0, PAD);
        // A button is no handle.
        d.drag("act:9:0", 200.0, 0.0, 10);
        d.run(20);
        assert!(d.told.is_empty());
        // Up: the list goes along, and nothing is clicked.
        let y = d.at("card:8").unwrap().1;
        d.drag("card:8", 3.0, -70.0, 12);
        d.run(20);
        assert!(d.told.is_empty());
        assert!((y - 70.0 - d.at("card:8").unwrap().1).abs() < 1.5);
        // Past a third of its width, or a flick: gone, either way.
        d.drag("card:8", -160.0, 0.0, 40);
        d.run(20);
        assert_eq!(d.told, [Ask::Closed(8, 2)]);
        d.drag("card:7", 60.0, 0.0, 4);
        d.run(20);
        assert_eq!(d.told[1..], [Ask::Closed(7, 2)]);
    }

    #[test]
    fn two_fingers_take_a_card_aside_or_leave_it() {
        let mut d = Desk::new(vec![note(1, "Mail"), note(2, "Chat")]);
        let (x, y) = d.mid("card:1");
        let swipe = |d: &mut Desk, dx: f32, dy: f32, n: u32| {
            for _ in 0..n {
                d.cx(|v, cx| v.pointer(cx, &Pointer::Pan { x, y, dx, dy, lift: false }));
                d.frame();
            }
            d.cx(|v, cx| v.pointer(cx, &Pointer::Pan { x, y, dx: 0.0, dy: 0.0, lift: true }));
            d.run(20);
        };
        swipe(&mut d, 1.0, -9.0, 20);
        swipe(&mut d, 3.0, 0.0, 20);
        assert!(d.told.is_empty());
        swipe(&mut d, 14.0, 1.0, 14);
        assert_eq!(d.told, [Ask::Closed(1, 2)]);
    }

    #[test]
    fn the_list_goes_with_two_fingers_to_the_pixel() {
        let mut d = Desk::new((1..=12).map(|i| note(i, &format!("App {i}"))).collect());
        let (x, y) = d.mid("card:9");
        let top = |d: &Desk| d.at("card:8").unwrap().1;
        let from = top(&d);
        let pan = |d: &mut Desk, dx: f32, dy: f32, lift: bool| {
            d.cx(|v, cx| v.pointer(cx, &Pointer::Pan { x, y, dx, dy, lift }));
            d.frame();
        };
        for _ in 0..6 {
            pan(&mut d, 0.4, -1.5, false);
        }
        assert_eq!(top(&d), from - 9.0);
        pan(&mut d, 0.0, -10.4, false);
        assert_eq!(top(&d), from - 19.0);
        pan(&mut d, 0.0, 0.0, true);
        // Aside it is the card that goes.
        let was = top(&d);
        for _ in 0..10 {
            pan(&mut d, 3.0, -1.0, false);
        }
        assert_eq!(top(&d), was);
        assert!(d.view.hits().iter().any(|h| h.id.starts_with("card:") && h.x > PAD));
        pan(&mut d, 0.0, 0.0, true);
    }

    #[test]
    fn a_notch_glides() {
        let mut d = Desk::new((1..=12).map(|i| note(i, &format!("App {i}"))).collect());
        let (x, y) = d.mid("card:9");
        let top = |d: &Desk| d.at("card:8").unwrap().1;
        let from = top(&d);
        d.cx(|v, cx| v.pointer(cx, &Pointer::Scroll { x, y, dir: -1 }));
        let mut last = from;
        for k in 0..5 {
            d.frame();
            assert!(top(&d) < last && last - top(&d) < 34.0, "{k}: {last} to {}", top(&d));
            last = top(&d);
        }
        d.run(4);
        assert_eq!(top(&d), from - 60.0);
        // Against the end it stops there, and turns at once.
        (0..40).for_each(|_| d.cx(|v, cx| v.pointer(cx, &Pointer::Scroll { x, y, dir: -1 })));
        d.run(20);
        let end = d.at("card:2").unwrap().1;
        d.cx(|v, cx| v.pointer(cx, &Pointer::Scroll { x, y, dir: 1 }));
        d.run(3);
        assert!(d.at("card:2").unwrap().1 > end + 20.0);
    }

    #[test]
    fn a_card_is_not_left_aside_when_the_pointer_goes() {
        let mut d = Desk::new(vec![note(1, "Mail"), note(2, "Chat")]);
        let (x, y) = d.mid("card:1");
        for _ in 0..10 {
            d.cx(|v, cx| v.pointer(cx, &Pointer::Pan { x, y, dx: 6.0, dy: 0.0, lift: false }));
            d.frame();
        }
        assert!(d.at("card:1").unwrap().0 > PAD + 20.0);
        d.cx(|v, cx| v.pointer(cx, &Pointer::Leave));
        d.run(20);
        assert_eq!(d.at("card:1").unwrap().0, PAD);
        assert!(d.told.is_empty());
    }

    #[test]
    fn a_key_does_nothing_to_a_card_that_does_not_look_chosen() {
        for code in [keys::DELETE, keys::ENTER, keys::RIGHT, keys::DOWN] {
            let mut d = Desk::new(vec![note(1, "A"), acting(2, "B"), note(3, "C"), note(4, "C")]);
            let shown = [1, 2, 3, 4];
            // On 2; then a click elsewhere, on one that does nothing.
            d.key(keys::DOWN);
            d.key(keys::DOWN);
            d.press("card:1");
            d.run(20);
            let off = d.pm.pixmap().unwrap().data().to_vec();
            d.key(code);
            assert!(d.told.is_empty() && d.cards(&shown) == [4, 2, 1], "{code}");
            assert!(d.pm.pixmap().unwrap().data() != off, "{code}: nothing to see");
            // Now that it shows, it is meant.
            d.key(keys::DELETE);
            assert_eq!(d.told, [Ask::Closed(2, 2)], "{code}");
        }
    }

    #[test]
    fn the_windows_edge_goes_soft_only_where_there_is_more() {
        let mut d = Desk::new((1..=12).map(|i| note(i, &format!("App {i}"))).collect());
        d.run(200);
        // How sharp the step is from the last row of the window to under it,
        // and at its top.
        let (_, y, _, h) = d.at("list").unwrap();
        let light = |d: &Desk, y: f32| d.light(PAD as u32 + 20, y as u32, 300, 1);
        let under = light(&d, y + h + 3.0);
        assert!((light(&d, y + h - 1.0) - under).abs() < 2.0);
        let (first, over) = (light(&d, y + 6.0), light(&d, y - 3.0));
        assert!((first - over).abs() > 4.0, "{first} {over}");
        // A pixel at a time: no row changes much at once.
        let (x, my) = d.mid("card:9");
        let mut last = light(&d, y);
        for k in 0..60 {
            d.cx(|v, cx| v.pointer(cx, &Pointer::Pan { x, y: my, dx: 0.0, dy: -1.0, lift: false }));
            d.frame();
            let l = light(&d, y);
            assert!((l - last).abs() < 14.0, "{k}: {last} to {l}");
            last = l;
        }
        assert!((light(&d, y) - over).abs() < 2.0);
    }

    #[test]
    fn stacks_by_app_newest_first_with_what_is_urgent_loose_on_top() {
        let crit = Notif { critical: true, ..note(3, "Chat") };
        let ask = DIALOG | 1;
        let mut st = Notifs::demo();
        for n in [note(1, "Mail"), note(2, "Chat"), crit, note(4, "Chat"), note(ask, "Chat"), note(5, "Mail"), note(6, "News")] {
            st.incoming(n, Instant::now());
        }
        let ids = |st: &Notifs| cards::stacks(st.list()).into_iter().map(|s| s.iter().map(|n| n.id).collect::<Vec<_>>()).collect::<Vec<_>>();
        assert_eq!(ids(&st), [vec![3], vec![ask], vec![6], vec![5, 1], vec![4, 2]]);
        // Something new brings its stack up.
        std::thread::sleep(Duration::from_millis(2));
        st.incoming(note(7, "Chat"), Instant::now());
        assert_eq!(ids(&st), [vec![3], vec![ask], vec![7, 4, 2], vec![6], vec![5, 1]]);
    }

    #[test]
    fn a_stack_opens_stays_open_and_goes_whole() {
        let mut d = Desk::new(vec![note(1, "Chat"), note(2, "Chat"), note(3, "Mail")]);
        let all = [1, 2, 3, 4, 5];
        assert_eq!(d.cards(&all), [3, 2]);
        d.press("stack:2");
        d.run(20);
        assert_eq!(d.cards(&all), [3, 2, 1]);
        // One more comes: still open, the new one on top.
        d.st.notifs.incoming(note(4, "Chat"), d.now);
        d.run(30);
        assert_eq!(d.cards(&all), [4, 2, 1, 3]);
        // Open, an X takes one; folded, all.
        d.press("dismiss:2");
        d.run(20);
        assert_eq!(d.told, [Ask::Closed(2, 2)]);
        d.press("stack:4");
        d.run(20);
        assert_eq!(d.cards(&all), [4, 3]);
        d.press("dismiss:4");
        d.run(20);
        assert_eq!(d.told[1..], [Ask::Closed(4, 2), Ask::Closed(1, 2)]);
        assert_eq!(d.cards(&all), [3]);
    }

    #[test]
    fn the_keyboard_moves_on_to_the_neighbour() {
        let mut d = Desk::new(vec![note(1, "A"), acting(2, "B"), note(3, "C"), note(4, "C")]);
        let shown = [1, 2, 3, 4];
        assert_eq!(d.cards(&shown), [4, 2, 1]);
        d.key(keys::DOWN);
        d.key(keys::DOWN);
        // Card 2, its button, back.
        d.key(keys::TAB);
        d.key(keys::ESC);
        d.key(keys::DELETE);
        assert_eq!(d.told, [Ask::Closed(2, 2)]);
        // On to 1, the last; from there back up to the stack.
        d.key(keys::DELETE);
        assert_eq!(d.told[1..], [Ask::Closed(1, 2)]);
        d.key(keys::RIGHT);
        assert_eq!(d.cards(&shown), [4, 3]);
        d.key(keys::DOWN);
        d.key(keys::LEFT);
        assert_eq!(d.cards(&shown), [4]);
        // Its top card has the keyboard again: Delete takes all of it.
        d.key(keys::DELETE);
        assert_eq!(d.st.notifs.list().len(), 0);
        assert_eq!(d.told.len(), 4);
    }

    #[test]
    fn what_was_unread_stays_marked_until_it_closes() {
        let mut nf = Notifs::demo();
        let t = Instant::now();
        nf.incoming(note(1, "A"), t);
        nf.sync(true, true, t);
        nf.sync(false, false, t);
        nf.incoming(note(2, "A"), t);
        nf.incoming(note(3, "A"), t);
        nf.sync(true, true, t);
        // The bar has nothing left to say; the panel knows which were new.
        assert!(nf.beads().iter().all(Option::is_none));
        nf.incoming(note(4, "A"), t);
        let mut f: Vec<u32> = nf.fresh.iter().copied().collect();
        f.sort();
        assert_eq!(f, [2, 3, 4]);
        nf.dismiss(3);
        assert_eq!(nf.fresh.len(), 2);
        nf.sync(false, false, t);
        assert!(nf.fresh.is_empty() && nf.beads().iter().all(Option::is_none));
    }

    #[test]
    fn a_scrolled_list_stays_where_it_is() {
        let mut d = Desk::new((1..=12).map(|i| note(i, &format!("App {i}"))).collect());
        d.drag("card:10", 0.0, -150.0, 10);
        d.run(20);
        let y = d.at("card:8").unwrap().1;
        for k in 0..30 {
            if k == 2 {
                d.st.notifs.incoming(note(20, "New"), d.now);
            }
            d.frame();
            let now = d.at("card:8").unwrap().1;
            assert!((now - y).abs() <= 1.0, "frame {k}: {y} to {now}");
        }
    }

    /// Pushed down while there was no way to scroll yet, it is not brought
    /// back once there is.
    #[test]
    fn the_card_in_hand_never_goes_down_and_up_again() {
        let mut d = Desk::new(vec![long(1, "Mail"), note(2, "Chat")]);
        let more = d.view.hits().iter().find(|h| h.id.starts_with("more:")).unwrap().id.clone();
        d.press(&more);
        let mut tops = vec![];
        for k in 0..60 {
            if (1..5).contains(&k) {
                d.st.notifs.incoming(long(20 + k, &format!("App {k}")), d.now);
            }
            d.frame();
            tops.extend(d.at("card:1").map(|r| r.1));
        }
        assert!(tops.windows(2).all(|w| w[1] >= w[0]) && tops[tops.len() - 1] > tops[0] + 50.0, "{tops:?}");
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
    fn a_button_that_changed_under_the_press_does_nothing() {
        let call = |key: &str, label: &str| Notif { actions: vec![(key.into(), label.into())], ..note(1, "Phone") };
        let mut d = Desk::new(vec![call("decline", "Decline")]);
        d.run(20);
        let (x, y) = d.mid("act:1:0");
        d.cx(|v, cx| v.pointer(cx, &Pointer::Press { x, y, button: BTN_LEFT }));
        d.st.notifs.incoming(call("accept", "Accept"), d.now);
        // Let go before it is drawn, or after.
        let mut e = Desk::new(vec![call("decline", "Decline")]);
        e.run(20);
        e.cx(|v, cx| v.pointer(cx, &Pointer::Press { x, y, button: BTN_LEFT }));
        e.st.notifs.incoming(call("accept", "Accept"), e.now);
        e.run(20);
        // The same action by another name, and one that a click on the card did.
        let mut same = Desk::new(vec![call("answer", "Decline")]);
        same.run(20);
        same.cx(|v, cx| v.pointer(cx, &Pointer::Press { x, y, button: BTN_LEFT }));
        same.st.notifs.incoming(call("answer", "Accept"), same.now);
        let mut gone = Desk::new(vec![call("default", "")]);
        gone.run(20);
        let (cx0, cy0) = gone.mid("card:1");
        gone.cx(|v, cx| v.pointer(cx, &Pointer::Press { x: cx0, y: cy0, button: BTN_LEFT }));
        gone.st.notifs.incoming(note(1, "Phone"), gone.now);
        gone.cx(|v, cx| v.pointer(cx, &Pointer::Release { x: cx0, y: cy0, button: BTN_LEFT }));
        gone.run(20);
        assert!(!gone.told.iter().any(|t| matches!(t, Ask::Action(..))), "{:?}", gone.told);
        for d in [&mut d, &mut e, &mut same] {
            d.cx(|v, cx| v.pointer(cx, &Pointer::Release { x, y, button: BTN_LEFT }));
            d.run(20);
            assert!(!d.told.iter().any(|t| matches!(t, Ask::Action(..))), "{:?}", d.told);
        }
        // Pressed anew, it is what it says.
        e.press("act:1:0");
        e.frame();
        assert!(e.told.contains(&Ask::Action(1, "accept".into())));
    }

    #[test]
    fn every_close_and_action_is_told_once_even_if_the_panel_goes_midway() {
        let mut act = note(1, "Chat");
        act.actions = vec![("open".into(), "Open".into())];
        let mut d = Desk::new(vec![act, note(2, "Mail"), note(3, "News")]);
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
        d.told.extend(crate::toasts::turn(&mut d.st, d.now, false, None).asks);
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
        assert!(d.at("clear").is_none());
    }
}
