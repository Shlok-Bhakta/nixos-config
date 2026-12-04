// BodyPanel.qml: today's food and steps, and how the last four weeks went.
use super::kit::{right, section, R};
use super::Panel;
use crate::body::{self, STEP_GOAL};
use crate::state::State;
use crate::theme::*;
use crate::ui::dots::{grid, meter, text, text_sized, text_w, Cell, TEXT_H};
use crate::ui::draw::Rgba;
use crate::ui::Ui;
use crate::when;

pub struct Body;

impl Body {
    pub fn new(st: &mut State) -> Body {
        body::refresh(st, 60);
        Body
    }
}

const MEALS: [(&str, Rgba); 4] = [("breakfast", YELLOW), ("lunch", PEACH), ("dinner", MAUVE), ("snack", PINK)];
const GHOST: Rgba = TEXT.a(0.07);

fn round(v: f64) -> String {
    (when::js_round(v) as i64).to_string()
}

impl Panel for Body {
    fn ui(&mut self, ui: &mut Ui, st: &State) {
        let b = &st.body;
        let (have, want) = b.of("kcal");
        let over = have > want && want > 0.0;
        let x = ui.x;

        section(ui, 0.0, "TODAY", &[], TEXT, &[R::Text(b.plan.clone(), OVERLAY1, 0.0)]);

        // Calories: the number, then the day as a strip that fills meal by meal.
        let y = ui.next(0.0);
        let big_h = 8.0 * 6.0 - 2.0;
        let n = round(have);
        ui.paint(|pm, _| text_sized(pm, x, y, &n, 4.0, 2.0, if over { RED } else { PEACH }, GLOW, 1));
        let note = if over { format!("{} OVER", round(have - want)) } else { format!("{} LEFT", round(want - have)) };
        right(ui, y + big_h - TEXT_H, TEXT_H, 12.0, &[R::Text(note, if over { RED } else { SUBTEXT0 }, 0.0)]);
        ui.advance(big_h);

        // Each column is a slice of the target; past it, red.
        let (cols, rows) = (63usize, 4usize);
        let mut cells = vec![Cell::Ghost; cols * rows];
        let per = want.max(1.0) / cols as f64;
        let (mut c, mut carry) = (0usize, 0.0);
        for (m, tint) in MEALS {
            carry += b.meal(m);
            while carry >= per * 0.5 && c < cols {
                for r in 0..rows {
                    cells[r * cols + c] = Cell::Lit(tint);
                }
                c += 1;
                carry -= per;
            }
        }
        if over {
            let from = cols - (when::js_round((have - want) / per) as usize).min(cols);
            for k in from..cols {
                for r in 0..rows {
                    cells[r * cols + k] = Cell::Lit(RED);
                }
            }
        }
        let y = ui.next(0.0);
        ui.paint(|pm, _| grid(pm, x, y, cols, &cells, 4.0, 2.0, GLOW, GHOST));
        ui.advance(rows as f32 * 6.0 - 2.0);

        // Which colour is which meal.
        let y = ui.next(0.0);
        ui.paint(|pm, _| {
            let mut mx = x;
            for (m, tint) in MEALS {
                grid(pm, mx, y + ((TEXT_H - 4.0) / 2.0).round(), 1, &[Cell::Lit(tint)], 4.0, 2.0, GLOW, GHOST);
                let s = round(b.meal(m));
                text(pm, mx + 4.0 + 6.0, y, &s, SUBTEXT0, 0.0, 1);
                mx += 4.0 + 6.0 + text_w(&s) + 14.0;
            }
        });
        ui.advance(TEXT_H);

        // The rest of the plate, each against its own target.
        for (label, key, tint) in [("PROT", "protein", BLUE), ("CARB", "carbs", YELLOW), ("FAT", "fat", PEACH), ("FIBR", "fiber", GREEN)] {
            let (have, want) = b.of(key);
            let y = ui.next(0.0);
            let level = if want > 0.0 { (have / want) as f32 } else { 0.0 };
            ui.paint(|pm, _| {
                text(pm, x, y, label, OVERLAY1, 0.0, 1);
                meter(pm, x + 88.0 + 12.0, y + ((TEXT_H - 5.0) / 2.0).round(), level, 24, 5.0, 3.0, tint);
            });
            right(ui, y, TEXT_H, 12.0, &[R::Text(round(have), if have >= want && want > 0.0 { tint } else { SUBTEXT0 }, 0.0)]);
            ui.advance(TEXT_H);
        }

        section(ui, 4.0, "STEPS", &[], OVERLAY1, &[R::text(round(b.steps()), TEAL)]);
        // The day hour by hour, midnight at the left.
        let (cols, rows) = (24usize, 6usize);
        let mut cells = vec![Cell::Ghost; cols * rows];
        let most = b.hours.iter().cloned().fold(1.0, f64::max);
        let now = if st.fixed_now.is_some() { 17 } else { when::local(when::now(st)).hour as usize };
        for c in 0..cols {
            if b.hours[c] <= 0.0 {
                continue;
            }
            let h = (when::js_round(rows as f64 * b.hours[c] / most) as usize).max(1);
            for k in 1..=h.min(rows) {
                cells[(rows - k) * cols + c] = Cell::Lit(TEAL.a(if k == h { 1.0 } else { 0.45 }));
            }
        }
        // Hours still to come are left out rather than shown empty.
        for c in now + 1..cols {
            for r in 0..rows - 1 {
                cells[r * cols + c] = Cell::Hole;
            }
        }
        let y = ui.next(0.0);
        ui.paint(|pm, _| grid(pm, x, y, cols, &cells, 8.0, 4.0, GLOW, GHOST));
        ui.advance(rows as f32 * 12.0 - 4.0);

        section(ui, 4.0, "4 WEEKS", &[], OVERLAY1, &[]);
        // One column a day, today at the right. Calories: green within a
        // tenth of the target, peach over, blue under. Protein and steps:
        // brighter the nearer the goal, full once met.
        let target_kcal = b.target.get("kcal").copied().unwrap_or(0.0).max(1.0);
        let target_protein = b.target.get("protein").copied().unwrap_or(0.0).max(1.0);
        for (i, label) in ["KCAL", "PROT", "STEP"].iter().enumerate() {
            let cells: Vec<Cell> = b
                .days
                .iter()
                .map(|d| {
                    if i == 2 {
                        return if d.steps > 0.0 { Cell::Lit(TEAL.a((0.2 + 0.8 * d.steps / STEP_GOAL).min(1.0) as f32)) } else { Cell::Ghost };
                    }
                    if !d.logged {
                        return Cell::Ghost;
                    }
                    if i == 1 {
                        return Cell::Lit(BLUE.a((0.2 + 0.8 * d.protein / target_protein).min(1.0) as f32));
                    }
                    let ratio = d.kcal / target_kcal;
                    Cell::Lit(if ratio > 1.1 { PEACH } else if ratio < 0.9 { BLUE } else { GREEN })
                })
                .collect();
            let y = ui.next(0.0);
            let n = body::SPAN;
            ui.paint(|pm, _| {
                text(pm, x, y, label, OVERLAY1, 0.0, 1);
                grid(pm, x + 96.0, y + ((TEXT_H - 6.0) / 2.0).round(), n, &cells, 6.0, 4.0, GLOW, GHOST);
            });
            ui.advance(TEXT_H);
        }
    }
}
