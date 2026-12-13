// NotifPanel.qml: Quiet, the day ribbon, every notification held, and the
// count with a clear-all. Opening the panel is reading it (notifs.rs follows
// the open dropdown).
use super::Panel;
use crate::art;
use crate::notifs::{local_hm, now_ms, FOLD_MS, SLIDE_MS};
use crate::state::State;
use crate::theme::*;
use crate::toasts::{card, card_height, lay, parse_hit};
use super::phase::{icon, label, FG, GOLD, MUT, LILAC};
use crate::ui::{Hit, Ui};
use crate::view::Cx;
use std::time::{Duration, Instant};
use crate::gfx::Canvas;

pub struct NotifPanel {
    /// How far the list is scrolled.
    scroll: f32,
    /// Until when a card is leaving.
    until: Option<Instant>,
    /// The day ring's centre, and when it first showed.
    ring: Option<(f32, f32)>,
    boot: Option<Instant>,
}

impl NotifPanel {
    pub fn new(_: &mut State) -> NotifPanel {
        NotifPanel { scroll: 0.0, until: None, ring: None, boot: None }
    }
}

const LIST_MAX: f32 = 520.0;
const GAP: f32 = 10.0;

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

fn hour_name(h: usize) -> String {
    match h {
        0 => "midnight".into(),
        12 => "noon".into(),
        h if h < 12 => format!("{h} AM"),
        h => format!("{} PM", h - 12),
    }
}

const RING_R: f32 = 38.0;

/// The ring's centre for a header starting at (x, y).
fn ring_at(x: f32, y: f32) -> (f32, f32) {
    (x + 4. + RING_R + 6., y + 4. + RING_R + 6.)
}

/// The ring: 24 dots round the unread count, midnight at the top. An hour
/// that brought notifications is lit, bigger the more it brought (red if
/// one was critical); quiet hours gone by are dim, hours to come hollow;
/// the hour we are in is gold, and the newest arrival's hour pulses.
/// `show` (0-1) brings the dots on clockwise and counts the number up.
fn ring(pm: &mut Canvas, cx: f32, cy: f32, d: &Day, unread: usize, show: f32, pulse: f32) {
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
            let r = 2.4 + 0.55 * (n.min(4) as f32);
            let glow = if newest { 0.45 + 0.55 * pulse } else { 0.3 };
            halo(pm, x, y, c, glow, 4.0 + if newest { 2.5 * pulse } else { 0.0 });
            front.push(pt(x, y, r + if newest { 0.6 * pulse } else { 0.0 }, c));
        } else if h == d.now {
            halo(pm, x, y, GOLD, 0.35 + 0.3 * pulse, 4.0);
            front.push(pt(x, y, 2.8, GOLD));
        } else if h < d.now {
            back.push(pt(x, y, 1.9, DIM));
        } else {
            back.push(pt(x, y, 2.3, DIM.a(0.9)));
            back.push(pt(x, y, 1.3, INK));
        }
    }
    draw(pm, 0.0, 0.0, &back);
    draw(pm, 0.0, 0.0, &front);
    // The count, in the dot face, in the middle.
    let shown = ((unread as f32) * show.min(1.0)).round() as usize;
    let s = if shown > 99 { "99".to_string() } else { shown.to_string() };
    let (dot, gap) = (3.2, 1.0);
    let w = crate::ui::dots::text_sized_w(&s, dot, gap);
    let c = if unread > 0 { FG } else { DIM };
    crate::ui::dots::text_sized(pm, cx - w / 2.0, cy - 7.0 * (dot + gap) / 2.0 + 0.5, &s, dot, gap, c, if unread > 0 { 2.0 } else { 0.0 }, 1);
}

impl Panel for NotifPanel {
    fn width(&self) -> f32 {
        412.0
    }

    fn ui(&mut self, ui: &mut Ui, st: &State) {
        let nf = &st.notifs;
        let right = ui.x + ui.w;
        let x = ui.x;
        let y = ui.next(0.);
        // The header: today's ring with the unread count (drawn by live()),
        // then the words.
        self.ring = Some(ring_at(x, y));
        let d = day(st);
        let today: u32 = d.count.iter().sum();
        let tx = x + 4. + 2. * (RING_R + 6.) + 18.;
        label(ui, tx, y + 14., 200., "Notifications", 21., FG, true);
        let busiest = (0..24).max_by_key(|&h| (d.count[h], h)).filter(|&h| d.count[h] > 1);
        let mut apps: Vec<&str> = st.notifs.log.iter().map(|e| e.app.as_str()).collect();
        apps.sort_unstable();
        apps.dedup();
        let from = if apps.len() == 1 { "1 app".to_string() } else { format!("{} apps", apps.len()) };
        let sub = match (today, busiest) {
            (0, _) => "Nothing yet today".to_string(),
            (n, Some(h)) => format!("{n} today · {from} · peak {}", hour_name(h)),
            (n, None) => format!("{n} today · {from}"),
        };
        label(ui, tx, y + 44., 230., &sub, 14., MUT, false);
        label(ui, right-91., y+16., 52., "Quiet", 14., if nf.quiet { GOLD } else { MUT }, false);
        ui.toggle("quiet", right-38., y+16., nf.quiet, GOLD);
        ui.advance(2. * (RING_R + 6.) + 10.);
        ui.divider(0.);
        let list = nf.list();
        if list.is_empty() {
            self.scroll = 0.0;
            let y=ui.next(4.);
            icon(ui,x+24.,y+19.,art::BELL,3.,LILAC,1.);
            label(ui,x+54.,y+8.,280.,"All caught up",16.,FG,true);
            ui.advance(39.);
        }
        // The cards, in a window at most 520 tall that scrolls.
        let now = Instant::now();
        let y0 = ui.next(0.0);
        let (x0, w) = (ui.x, ui.w);
        let mut tops = vec![];
        let mut total = 0.0;
        for (i, n) in list.iter().enumerate() {
            if i > 0 {
                total += GAP;
            }
            let (_, fold) = nf.exit(n.id, now);
            let h = card_height(ui.text, n, w) * fold;
            tops.push((total, h));
            total += h;
        }
        let vis = total.min(LIST_MAX);
        self.scroll = self.scroll.clamp(0.0, (total - vis).max(0.0));
        ui.hit(x0, y0, w, vis, "list");
        let mut until = None;
        let mut view = if ui.pm.is_some() { Canvas::new(w.ceil() as u32, vis.ceil().max(1.0) as u32) } else { None };
        for (n, (top, h)) in list.iter().zip(tops) {
            let cy = top - self.scroll;
            if cy + h < 0.0 || cy > vis {
                continue;
            }
            let (shift, fold) = nf.exit(n.id, now);
            until = until.max(nf.anim_end(n.id));
            let pointer = ui.pointer.map(|(px, py)| (px - x0 - shift, py - y0 - cy));
            if view.is_none() { continue; }
            let age = nf.age(n.id);
            let (img, hits) = card(ui.text, n, &age, w, fold, true, pointer);
            if let (Some(v), Some(img)) = (view.as_mut(), img) {
                lay(v, &img, shift, cy, fold);
            }
            // Hits only where the window shows them.
            for mut ht in hits {
                ht.x += x0 + shift;
                ht.y += y0 + cy;
                let (t, b) = (ht.y.max(y0), (ht.y + ht.h).min(y0 + vis));
                let r = (ht.x + ht.w).min(x0 + w);
                if b > t && r > ht.x {
                    ui.hits.push(Hit { y: t, h: b - t, w: r - ht.x, ..ht });
                }
            }
        }
        self.until = until.max(self.until.filter(|u| *u > now));
        if let Some(v) = view {
            ui.paint(|pm, _| lay(pm, &v, x0, y0, 1.0));
        }
        ui.advance(vis);

        let y = ui.footer();
        if !list.is_empty() {
            let hot = ui.hovered(right-132., y-2., 132., 36.);
            let style = crate::ui::text::Style::new(14., if hot { GOLD } else { MUT }).phase(false);
            let text = format!("Clear all ({})", list.len());
            let width = ui.measure(&text,style,None).0;
            ui.label(right-width-4., y+6., &text, style,None);
            ui.hit(right-132., y-2., 132., 36., "clear");
        }
        ui.advance(30.);
    }

    fn click(&mut self, id: &str, cx: &mut Cx) {
        let nf = &mut cx.st.notifs;
        match id {
            "quiet" => nf.quiet = !nf.quiet,
            "clear" => nf.clear(),
            id if id.starts_with("dismiss:") => {
                if let Ok(n) = id[8..].parse() {
                    nf.dismiss(n, cx.now);
                    self.until = Some(cx.now + Duration::from_millis(SLIDE_MS + FOLD_MS));
                }
            }
            _ => {
                match parse_hit(id) {
                    Some((n, None)) => nf.click(n, cx.now),
                    Some((n, Some(b))) => nf.press(n, b, cx.now),
                    None => return,
                }
                self.until = self.until.max(Some(cx.now + Duration::from_millis(SLIDE_MS + FOLD_MS)));
            }
        }
    }

    fn scroll(&mut self, id: &str, dir: i32, _: &mut Cx) {
        if id == "list" || id.starts_with("dismiss:") || parse_hit(id).is_some() {
            self.scroll -= dir as f32 * 60.0;
        }
    }

    fn animating(&self, now: Instant) -> bool {
        self.until.map_or(false, |u| u > now) || self.boot.is_some_and(|b| now.saturating_duration_since(b).as_millis() < 700)
    }

    fn alive(&self) -> bool {
        true
    }

    fn live(&mut self, ui: &mut Ui, st: &State) {
        // From this pass's own origin: ui() also runs to measure the panel
        // from a different origin, so a remembered centre can be stale.
        if self.ring.is_none() {
            return;
        }
        let (cx, cy) = ring_at(ui.x, ui.y);
        let now = ui.now;
        let boot = *self.boot.get_or_insert(now);
        let t = now.saturating_duration_since(boot).as_secs_f32();
        let show = 1. - (1. - (t / 0.6).clamp(0., 1.)).powi(3);
        let pulse = 0.5 - 0.5 * (t * std::f32::consts::TAU / 1.8).cos();
        let d = day(st);
        let unread = st.notifs.list().len();
        ui.paint(|pm, _| ring(pm, cx, cy, &d, unread, show, pulse));
    }
}
