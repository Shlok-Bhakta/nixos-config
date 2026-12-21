// The System page's own, in its details: the threads one by one, memory as a
// map, and the wall of systemd services.
use super::kit::{self, Row, FG, GHOST, GOLD, LILAC, MUT};
use super::phase::label;
use super::settings::Part;
use super::Panel;
use crate::machine::Unit;
use crate::state::State;
use crate::theme::*;
use crate::ui::dots::{core_cells, grid, Cell};
use crate::ui::Ui;

pub struct Sys;

fn span(seconds: f64) -> String {
    let m = (seconds / 60.0).floor() as i64;
    let (h, d) = (m / 60, m / 60 / 24);
    if d > 0 {
        format!("{d}d {}h", h % 24)
    } else if h > 0 {
        format!("{h}h {:02}m", m % 60)
    } else {
        format!("{m}m")
    }
}

fn gb(kb: f64) -> f64 {
    kb / 1048576.0
}

/// The services that failed, by name.
pub(super) fn failed(units: &[Unit]) -> Vec<&str> {
    units.iter().filter(|u| u.active == "failed").map(|u| u.name.strip_suffix(".service").unwrap_or(&u.name)).collect()
}

/// A failed service's row.
pub(super) fn broken<'a>(id: &'a str, name: &'a str, value: &'a str) -> Row<'a> {
    Row { id, mark: Some((RED, true)), name, value, ..Default::default() }
}

impl Part for Sys {}

impl Panel for Sys {
    fn ui(&mut self, ui: &mut Ui, st: &State) {
        let m = &st.machine;
        kit::heading(ui, 0.0, "Up", &span(m.uptime));

        if !st.bar.cores.is_empty() {
            let (cols, cells) = core_cells(&st.bar.cores);
            let y = ui.next(8.0);
            let (x, w) = (ui.x + kit::INSET, cols as f32 * 12.0 - 4.0);
            let h = (cells.len().div_ceil(cols) as f32 * 12.0 - 4.0).max(20.0);
            label(ui, x, y + (h - 19.0) / 2.0, 100.0, "Threads", 14.0, MUT, false);
            ui.paint(|pm, _| grid(pm, x + kit::INNER - w, y, cols, &cells, 8.0, 4.0, GLOW, GHOST));
            ui.advance(h);
        }

        // Every dot is one part of memory: programs, then cache, then free;
        // swap in use gets a row of its own.
        let mem = m.mem;
        kit::heading(ui, 18.0, "Memory", &format!("{:.1} / {:.0} GB", gb(mem.apps), gb(mem.total)));
        let (cols, n) = (30usize, 180usize);
        let part = |kb: f64, of: f64, n: usize| if of > 0.0 { (kb / of * n as f64).round() as usize } else { 0 };
        let (apps, held) = (part(mem.apps, mem.total, n), part(mem.apps + mem.cache, mem.total, n));
        let mut cells: Vec<Cell> = (0..n).map(|i| if i < apps { Cell::Lit(LILAC) } else if i < held { Cell::Lit(LILAC.a(0.35)) } else { Cell::Ghost }).collect();
        if mem.swap_used > 0.0 {
            let swap = part(mem.swap_used, mem.swap_total, cols).max(1);
            cells.extend((0..cols).map(|i| if i < swap { Cell::Lit(GOLD) } else { Cell::Ghost }));
        }
        kit::dots(ui, cols, &cells, 8.0, 4.0);

        // The wall: one dot per service, lit while it runs, faint when
        // stopped or done, gold while starting, red when it failed.
        if m.units.is_empty() {
            return;
        }
        let on = m.units.iter().filter(|u| u.sub == "running").count();
        kit::heading(ui, 18.0, "Services", &format!("{on} on"));
        let wall: Vec<Cell> = m
            .units
            .iter()
            .map(|u| match (u.sub.as_str(), u.active.as_str()) {
                ("running", _) => Cell::Lit(FG.a(0.45)),
                (_, "failed") => Cell::Lit(RED),
                (_, "inactive" | "active") => Cell::Ghost,
                _ => Cell::Lit(GOLD),
            })
            .collect();
        kit::dots(ui, 60, &wall, 4.0, 2.0);
        let failed = failed(&m.units);
        if !failed.is_empty() {
            ui.next(6.0);
        }
        for name in failed {
            kit::row(ui, &broken("", name, "Failed"));
        }
    }
}
