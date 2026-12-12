// NotifPanel.qml: Quiet, the day ribbon, every notification held, and the
// count with a clear-all. Opening the panel is reading it (notifs.rs follows
// the open dropdown).
use super::Panel;
use crate::art;
use crate::notifs::{local_hm, now_ms, tint, FOLD_MS, SLIDE_MS};
use crate::state::State;
use crate::theme::*;
use crate::toasts::{card, card_height, lay, parse_hit};
use crate::ui::dots::{grid, Cell};
use super::phase::{icon, label, FG, GOLD, MUT, LILAC};
use crate::ui::{Hit, Ui};
use crate::view::Cx;
use std::time::{Duration, Instant};
use tiny_skia::Pixmap;

pub struct NotifPanel {
    /// How far the list is scrolled.
    scroll: f32,
    /// Until when a card is leaving.
    until: Option<Instant>,
}

impl NotifPanel {
    pub fn new(_: &mut State) -> NotifPanel {
        NotifPanel { scroll: 0.0, until: None }
    }
}

const LIST_MAX: f32 = 520.0;
const GAP: f32 = 10.0;

/// Day ribbon: a column per hour of today, a row per quarter hour. A slot
/// takes the colour of the app that spoke most in it, red if any arrival was
/// critical; the slot we are in is mauve until something lands.
fn ribbon(st: &State) -> Vec<Cell> {
    let now = st.notifs.demo_now.unwrap_or((now_ms() / 1000) as i64);
    let slot_of = |t: i64| {
        let (h, m) = local_hm(t);
        (h * 4 + m / 15) as usize
    };
    let slot = slot_of(now);
    // Per slot: (critical arrivals, [(app, count)] in first-seen order).
    let mut slots: Vec<Option<(u32, Vec<(&str, u32)>)>> = vec![None; 96];
    for e in &st.notifs.log {
        let s = slot_of(e.t).min(95);
        let (crit, apps) = slots[s].get_or_insert((0, vec![]));
        *crit += e.critical as u32;
        match apps.iter_mut().find(|a| a.0 == e.app) {
            Some(a) => a.1 += 1,
            None => apps.push((&e.app, 1)),
        }
    }
    (0..96)
        .map(|i| {
            let s = i % 24 * 4 + i / 24;
            match &slots[s] {
                Some((c, _)) if *c > 0 => Cell::Lit(RED),
                Some((_, apps)) => {
                    let mut top: Option<(&str, u32)> = None;
                    for a in apps {
                        if top.map_or(true, |t| a.1 > t.1) {
                            top = Some(*a);
                        }
                    }
                    Cell::Lit(tint(top.map_or("", |t| t.0)))
                }
                None if s == slot => Cell::Lit(MAUVE),
                None if s < slot => Cell::Lit(TEXT.a(0.16)),
                None => Cell::Ghost,
            }
        })
        .collect()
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
        label(ui, x+4., y+4., 226., "Notifications", 21., FG, true);
        label(ui, right-91., y+10., 52., "Quiet", 14., if nf.quiet { GOLD } else { MUT }, false);
        ui.toggle("quiet", right-38., y+10., nf.quiet, GOLD);
        ui.advance(40.);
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
        let mut view = if ui.pm.is_some() { Pixmap::new(w.ceil() as u32, vis.ceil().max(1.0) as u32) } else { None };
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
        let cells = ribbon(st);
        ui.paint(|pm, _| grid(pm, x+4., y+4., 24, &cells, 4., 2., 0.8, TEXT.a(0.07)));
        if list.is_empty() {
            label(ui, right-48., y+6., 48., "Today", 14., MUT, false);
        } else {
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
        self.until.map_or(false, |u| u > now)
    }
}
