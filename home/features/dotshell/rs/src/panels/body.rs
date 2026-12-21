// The Body page's own: the day's steps by the hour on its main page, and in
// the details today's food and how the last four weeks went.
use super::kit::{self, DIM, FG, GHOST, GOLD, LILAC, MUT};
use super::phase::label;
use super::settings::Part;
use super::Panel;
use crate::body::{self, STEP_GOAL};
use crate::state::State;
use crate::theme::*;
use crate::ui::dots::{grid, meter, text_sized, Cell};
use crate::ui::draw::Rgba;
use crate::ui::text::Style;
use crate::ui::Ui;
use crate::when;

pub struct Body;

impl Body {
    pub fn new(st: &mut State) -> Body {
        body::refresh(st, 60);
        Body
    }
}

/// The meals keep a colour each.
const MEALS: [(&str, Rgba); 4] = [("breakfast", YELLOW), ("lunch", PEACH), ("dinner", MAUVE), ("snack", PINK)];

fn round(v: f64) -> String {
    (when::js_round(v) as i64).to_string()
}

/// A value at the column's right edge.
fn value(ui: &mut Ui, y: f32, s: &str, c: Rgba) {
    let st = Style::new(14.0, c).phase(false);
    let w = ui.measure(s, st, None).0;
    ui.label(ui.x + ui.w - kit::INSET - w, y, s, st, None);
}

impl Part for Body {
    /// The day hour by hour, midnight at the left. Hours still to come are
    /// left out rather than shown empty.
    fn list(&mut self, ui: &mut Ui, st: &State) {
        let b = &st.body;
        let (cols, rows) = (24usize, 6usize);
        let mut cells = vec![Cell::Ghost; cols * rows];
        let most = b.hours.iter().cloned().fold(1.0, f64::max);
        let now = if st.fixed_now.is_some() { 17 } else { when::local(when::now(st)).hour as usize };
        for c in 0..cols {
            let h = if b.hours[c] > 0.0 { (when::js_round(rows as f64 * b.hours[c] / most) as usize).clamp(1, rows) } else { 0 };
            for k in 1..=h {
                cells[(rows - k) * cols + c] = Cell::Lit(if k == h { LILAC } else { LILAC.a(0.45) });
            }
            if c > now {
                (0..rows - 1).for_each(|r| cells[r * cols + c] = Cell::Hole);
            }
        }
        let (x, y) = (ui.x + kit::INSET + 2.0, ui.next(0.0));
        ui.paint(|pm, _| grid(pm, x, y, cols, &cells, 9.0, 6.0, GLOW, GHOST));
        ui.advance(rows as f32 * 15.0 - 6.0);
    }
}

impl Panel for Body {
    fn ui(&mut self, ui: &mut Ui, st: &State) {
        let b = &st.body;
        let (have, want) = b.of("kcal");
        let over = have > want && want > 0.0;
        let x = ui.x + kit::INSET;

        // Calories: the number, then the day as a strip that fills meal by meal.
        let plan: String = b.plan.chars().take(1).flat_map(char::to_uppercase).chain(b.plan.chars().skip(1)).collect();
        kit::heading(ui, 0.0, "Today", &plan);
        let y = ui.next(4.0);
        let n = round(have);
        ui.paint(|pm, _| text_sized(pm, x, y, &n, 4.0, 2.0, FG, GLOW, 1));
        value(ui, y + 28.0, &if over { format!("{} over", round(have - want)) } else { format!("{} left", round(want - have)) }, if over { RED } else { MUT });
        ui.advance(46.0);

        // Each column is a slice of the target; past it, red.
        let (cols, rows) = (60usize, 4usize);
        let mut strip = vec![Cell::Ghost; cols];
        let per = want.max(1.0) / cols as f64;
        let (mut c, mut carry) = (0usize, 0.0);
        for (m, tint) in MEALS {
            carry += b.meal(m);
            while carry >= per * 0.5 && c < cols {
                strip[c] = Cell::Lit(tint);
                c += 1;
                carry -= per;
            }
        }
        if over {
            let past = (when::js_round((have - want) / per) as usize).min(cols);
            strip[cols - past..].fill(Cell::Lit(RED));
        }
        ui.next(8.0);
        kit::dots(ui, cols, &strip.repeat(rows), 4.0, 2.0);

        // Which colour is which meal.
        let y = ui.next(6.0);
        let mut mx = x;
        for (m, tint) in MEALS {
            ui.paint(|pm, _| grid(pm, mx, y + 7.0, 1, &[Cell::Lit(tint)], 5.0, 2.0, GLOW, GHOST));
            let (w, _) = ui.label(mx + 11.0, y, &round(b.meal(m)), Style::new(14.0, MUT).phase(false), None);
            mx += 11.0 + w + 16.0;
        }
        ui.advance(24.0);

        // The rest of the plate, each against its own target.
        ui.next(2.0);
        for (name, key) in [("Protein", "protein"), ("Carbs", "carbs"), ("Fat", "fat"), ("Fiber", "fiber")] {
            let (have, want) = b.of(key);
            let y = ui.next(0.0);
            let met = have >= want && want > 0.0;
            let level = if want > 0.0 { (have / want) as f32 } else { 0.0 };
            label(ui, x, y, 80.0, name, 14.0, MUT, false);
            ui.paint(|pm, _| meter(pm, x + 82.0, y + 7.0, level, 28, 5.0, 3.0, if met { GOLD } else { LILAC }));
            value(ui, y, &round(have), if met { GOLD } else { FG });
            ui.advance(24.0);
        }

        // One column a day, today at the right. Calories: gold within a
        // tenth of the target, bright over, dim under. Protein and steps:
        // brighter the nearer the goal, gold once met.
        kit::heading(ui, 16.0, "4 weeks", "");
        let target = |k: &str| b.target.get(k).copied().unwrap_or(0.0).max(1.0);
        let (kcal, protein) = (target("kcal"), target("protein"));
        let near = |v: f64| Cell::Lit(if v >= 1.0 { GOLD } else { LILAC.a((0.2 + 0.7 * v) as f32) });
        for (i, name) in ["Calories", "Protein", "Steps"].into_iter().enumerate() {
            let cells: Vec<Cell> = b
                .days
                .iter()
                .map(|d| match i {
                    2 if d.steps > 0.0 => near(d.steps / STEP_GOAL),
                    2 => Cell::Ghost,
                    _ if !d.logged => Cell::Ghost,
                    1 => near(d.protein / protein),
                    _ if d.kcal > 1.1 * kcal => Cell::Lit(FG),
                    _ if d.kcal < 0.9 * kcal => Cell::Lit(LILAC),
                    _ => Cell::Lit(GOLD),
                })
                .collect();
            let y = ui.next(0.0);
            label(ui, x, y, 80.0, name, 14.0, MUT, false);
            ui.paint(|pm, _| grid(pm, x + 82.0, y + 6.0, body::SPAN, &cells, 6.0, 4.0, GLOW, DIM.a(0.4)));
            ui.advance(24.0);
        }
    }
}
