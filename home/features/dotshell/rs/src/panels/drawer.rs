// What opens under a row of a list, to type in or to press: one at a time,
// the rest of the list goes down for it and up again after.
use super::kit::{self, FG, MUT};
use crate::gfx::Canvas;
use crate::theme::RED;
use crate::ui::draw::Rgba;
use crate::ui::flow::{Curve, Glide};
use crate::ui::text::Style;
use crate::ui::{rrect, rrect_border, Hit, Ui};
use std::time::Instant;
use tiny_skia::{PixmapPaint, Transform};

const MS: u64 = 160;

/// The drawers of a list that are open, or on their way shut, by their row:
/// how tall each has been, and how much of it there is.
#[derive(Default)]
pub struct Drawers(Vec<(String, f32, Glide)>);

impl Drawers {
    /// This one is to be open, that tall; the others shut.
    pub fn keep(&mut self, open: Option<(&str, f32)>, now: Instant) {
        for (row, tall, g) in self.0.iter_mut() {
            let to = open.filter(|o| o.0 == row).map_or(0.0, |o| o.1);
            *tall = tall.max(to);
            g.toward(to, now, MS);
        }
        self.0.retain(|l| l.2.end() > 0.0 || l.2.busy(now));
        if let Some((row, tall)) = open.filter(|o| self.0.iter().all(|l| l.0 != o.0)) {
            let mut g = Glide::still(0.0);
            g.go(tall, now, 0, MS, Curve::Out);
            self.0.push((row.into(), tall, g));
        }
    }

    pub fn has(&self, row: &str) -> bool {
        self.0.iter().any(|l| l.0 == row)
    }

    pub fn busy(&self, now: Instant) -> bool {
        self.0.iter().any(|l| l.2.busy(now))
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// Under the row just drawn: as much of what `f` draws as there is room
    /// for so far.
    pub fn draw(&self, ui: &mut Ui, row: &str, f: &mut dyn FnMut(&mut Ui)) {
        let Some((_, tall, g)) = self.0.iter().find(|l| l.0 == row) else { return };
        let (x, y, w, room) = (ui.x, ui.y + ui.spacing, ui.w, g.get(ui.now).round());
        if let Some(mut c) = Canvas::new(w as u32, tall.ceil() as u32).filter(|_| ui.pm.is_some()) {
            let mut sub = Ui::new(Some(&mut c), ui.text, 0.0, 0.0, w, ui.pointer.map(|(px, py)| (px - x, py - y)).filter(|p| p.1 >= 0.0 && p.1 < room));
            sub.now = ui.now;
            sub.anim = ui.anim.as_deref_mut();
            f(&mut sub);
            let hits = std::mem::take(&mut sub.hits);
            ui.paint(|pm, _| pm.draw_canvas_clipped(&c, &PixmapPaint::default(), Transform::from_translate(x, y), [x as i32, y as i32, (x + w) as i32, (y + room) as i32]));
            ui.hits.extend(hits.into_iter().map(|h| Hit { x: h.x + x, y: h.y + y, h: h.h.min(room - h.y), ..h }).filter(|h| h.h > 0.0));
        }
        ui.advance(room);
    }
}

/// How tall a line of buttons is, with the space under it.
pub const LINE: f32 = kit::STEP;

/// Buttons side by side, across the drawer: what each says, its id, and
/// whether it cannot be taken back.
pub fn buttons(ui: &mut Ui, y: f32, all: &[(&str, &str, bool)]) {
    let n = all.len() as f32;
    let w = ((ui.w - 6.0 * (n - 1.0)) / n).floor();
    for (i, (s, id, danger)) in all.iter().enumerate() {
        let x = ui.x + i as f32 * (w + 6.0);
        // (The last ends where the rows do.)
        let w = if i + 1 == all.len() { ui.x + ui.w - x } else { w };
        let (_, k) = kit::hover(ui, id, x, y, w, kit::PILL);
        let red = ui.ease(&format!("red:{id}"), if *danger { 1.0 } else { 0.0 }, kit::HOVER_MS).clamp(0.0, 1.0);
        ui.paint(|pm, text| {
            let c = kit::mix(kit::mix(MUT, FG, k), RED, red);
            rrect(pm, x, y, w, kit::PILL, kit::ROW_R, c.a(0.07 + 0.08 * k.max(red)));
            let st = Style::new(14.0, c).phase(false).center();
            let lh = text.measure(s, st, Some(w)).1;
            text.draw(pm, x, y + ((kit::PILL - lh) / 2.0).round(), s, st, Some(w));
        });
        ui.hit(x, y, w, kit::PILL, *id);
    }
}

/// A line with something in it to type or to read: its frame and icon.
/// Returns where the words begin.
pub fn field(ui: &mut Ui, y: f32, rows: &[&str], edge: Rgba) -> f32 {
    use crate::ui::dots::{icon_sized, icon_sized_size};
    let (x, w) = (ui.x, ui.w);
    let (lw, lh) = icon_sized_size(rows, 2.0, 1.0);
    ui.paint(|pm, _| {
        rrect(pm, x, y, w, kit::ROW, kit::ROW_R, FG.a(0.06));
        rrect_border(pm, x, y, w, kit::ROW, kit::ROW_R, edge);
        icon_sized(pm, x + kit::INSET, y + ((kit::ROW - lh) / 2.0).round(), rows, 2.0, 1.0, MUT, 0.0);
    });
    x + kit::INSET + 18.0_f32.max(lw + 6.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn one_opens_as_the_other_shuts() {
        let (mut d, t) = (Drawers::default(), Instant::now());
        let at = |ms: u64| t + Duration::from_millis(ms);
        d.keep(Some(("a", 40.0)), t);
        d.keep(Some(("a", 40.0)), at(200));
        assert!(!d.busy(at(200)) && d.0[0].2.get(at(200)) == 40.0);
        d.keep(Some(("b", 80.0)), at(200));
        assert!(d.has("a") && d.has("b") && d.busy(at(210)));
        d.keep(Some(("b", 80.0)), at(400));
        assert!(!d.has("a") && d.has("b"));
        // Taller while it is open: from where it is.
        d.keep(Some(("b", 120.0)), at(400));
        assert!((80.0..120.0).contains(&d.0[0].2.get(at(410))));
        d.keep(None, at(600));
        d.keep(None, at(800));
        assert!(!d.has("b"));
    }
}
