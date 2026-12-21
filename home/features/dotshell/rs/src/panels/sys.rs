// SysPanel.qml, as two pages of the settings dropdown. Power: battery and
// its history, the power profile (on the ThinkPad), backlight. System:
// uptime, processor, memory and the wall of systemd services. 380px between
// the margins: 32 dots of 8 + 4, or 63 of 4 + 2.
use super::kit::{section, section_gap, R};
use super::Panel;
use crate::machine::{self, Profile};
use crate::state::State;
use crate::theme::*;
use crate::ui::dots::{core_cells, grid, meter, meter_w, text, Cell, TEXT_H};
use crate::ui::draw::Rgba;
use crate::ui::text::Style;
use crate::ui::{rrect, rrect_border, Ui};
use crate::view::Cx;
use crate::when;

pub struct Sys {
    /// The power page rather than the system one.
    power: bool,
}

impl Sys {
    pub fn power(st: &mut State) -> Sys {
        machine::opened(st);
        Sys { power: true }
    }
    pub fn system(st: &mut State) -> Sys {
        machine::opened(st);
        Sys { power: false }
    }
}

fn span(seconds: f64) -> String {
    let m = (seconds / 60.0).floor() as i64;
    let (h, d) = (m / 60, m / 60 / 24);
    if d > 0 {
        format!("{d}D {}H", h % 24)
    } else if h >= 10 {
        format!("{h}H")
    } else if h > 0 {
        format!("{h}H {}M", m % 60)
    } else {
        format!("{m}M")
    }
}

fn gb(kb: f64) -> f64 {
    kb / 1048576.0
}

/// Columns filled from the bottom, the top dot of each brighter. A negative
/// value leaves its column dark.
fn bars(values: &[f32], cols: usize, rows: usize, tint: Rgba) -> Vec<Cell> {
    let mut out = vec![Cell::Ghost; cols * rows];
    let body = tint.a(0.45);
    let skip = cols as i64 - values.len() as i64;
    for c in skip.max(0) as usize..cols {
        let v = values[(c as i64 - skip) as usize];
        if v < 0.0 {
            continue;
        }
        let h = (when::js_round(v as f64 * rows as f64) as i64).clamp(1, rows as i64) as usize;
        for k in 1..=h {
            out[(rows - k) * cols + c] = Cell::Lit(if k == h { tint } else { body });
        }
    }
    out
}

const GHOST: Rgba = TEXT.a(0.07);

fn dots_grid(ui: &mut Ui, cols: usize, cells: Vec<Cell>, dot: f32, gap: f32, glow: f32) {
    let y = ui.next(0.0);
    let x = ui.x;
    let rows = (cells.len() + cols - 1) / cols;
    ui.paint(|pm, _| grid(pm, x, y, cols, &cells, dot, gap, glow, GHOST));
    ui.advance(rows as f32 * (dot + gap) - gap);
}

/// The profile picker: four segments in a well, the chosen one lit in its
/// colour (dimmer while the switch is going), the light sliding between them.
fn profiles(ui: &mut Ui, on: Option<Profile>, busy: bool) {
    const H: f32 = 30.0;
    const PAD: f32 = 3.0;
    const GAP: f32 = 2.0;
    let y = ui.next(0.0);
    let (x, w) = (ui.x, ui.w);
    let n = Profile::ALL.len() as f32;
    let cw = ((w - 2.0 * PAD - (n - 1.0) * GAP) / n).floor();
    let cell_x = |i: usize| x + PAD + i as f32 * (cw + GAP);
    ui.paint(|pm, _| rrect(pm, x, y, w, H, 10.0, TEXT.a(0.05)));
    if let Some(p) = on {
        let i = Profile::ALL.iter().position(|q| *q == p).unwrap_or(0);
        let lx = ui.ease("profile:x", cell_x(i), 180);
        let (tint, a) = (p.tint(), if busy { 0.08 } else { 0.16 });
        ui.paint(|pm, _| {
            rrect(pm, lx, y + PAD, cw, H - 2.0 * PAD, 7.0, tint.a(a));
            rrect_border(pm, lx, y + PAD, cw, H - 2.0 * PAD, 7.0, tint.a(if busy { 0.2 } else { 0.35 }));
        });
    }
    for (i, p) in Profile::ALL.into_iter().enumerate() {
        let cx = cell_x(i);
        let chosen = on == Some(p);
        let hot = !chosen && !busy && ui.hovered(cx, y, cw, H);
        let lit = ui.ease(&format!("hover:profile:{}", p.name()), if hot { 1.0 } else { 0.0 }, 90).clamp(0.0, 1.0);
        if lit > 0.0 {
            ui.paint(|pm, _| rrect(pm, cx, y + PAD, cw, H - 2.0 * PAD, 7.0, TEXT.a(0.05 * lit)));
        }
        let c = if chosen { p.tint() } else if hot { TEXT } else { SUBTEXT0 };
        let style = Style::new(12.0, c).lines(1);
        let (lw, _) = ui.measure(p.label(), style, Some(cw - 4.0));
        ui.label((cx + (cw - lw) / 2.0).round(), y + (H - 18.0) / 2.0 + 1.0, p.label(), style, Some(cw - 4.0));
        ui.hit(cx, y, cw, H, format!("profile:{}", p.name()));
    }
    ui.advance(H);
}

impl Sys {
    fn power_ui(&mut self, ui: &mut Ui, st: &State) {
        let m = &st.machine;
        let (battery, charging, brightness) = (st.bar.battery, st.bar.charging, st.bar.brightness);
        let mut top = 0.0;
        if battery >= 0.0 {
            let mut items = vec![];
            if m.battery_time > 0.0 {
                // Till full while charging, till empty otherwise.
                items.push(R::text(span(m.battery_time), if charging { GREEN.a(0.7) } else { OVERLAY1 }));
            }
            items.push(R::text(format!("{}%", when::js_round(battery as f64 * 100.0)), if battery <= 0.2 && !charging { RED } else { GREEN }));
            // The estimate and the percentage well apart (they are two readings).
            section_gap(ui, top, "BATTERY", &[], TEXT, &items, 20.0);
            let series = if m.battery_history.is_empty() { vec![] } else { m.battery_series(60, when::now(st)) };
            dots_grid(ui, 60, bars(&series, 60, 7, GREEN), 4.0, 2.0, GLOW);
            top = 4.0;
        }

        if m.profiles {
            let note = match (m.profile_want, m.profile) {
                (Some(_), _) => R::text("SWITCHING", OVERLAY1),
                _ if m.profile_failed => R::text("FAILED", RED),
                (None, Some(p)) => R::text(p.note(), p.tint()),
                (None, None) => R::text("UNKNOWN", OVERLAY1),
            };
            section(ui, top, "PROFILE", &[], OVERLAY1, &[note]);
            profiles(ui, m.profile_want.or(m.profile), m.profile_want.is_some());
            top = 4.0;
        }

        if brightness >= 0.0 {
            section(ui, top, "BRIGHTNESS", &[], OVERLAY1, &[R::text(when::js_round(brightness as f64 * 100.0).to_string(), YELLOW)]);
            let y = ui.next(0.0);
            let x = ui.x;
            ui.paint(|pm, _| meter(pm, x, y, brightness, 32, 8.0, 4.0, YELLOW));
            ui.hit(x - 8.0, y - 8.0, meter_w(32, 8.0, 4.0) + 16.0, 8.0 + 16.0, "drag:brightness");
            ui.advance(8.0);
        }
    }
}

impl Panel for Sys {
    fn ui(&mut self, ui: &mut Ui, st: &State) {
        if self.power {
            return self.power_ui(ui, st);
        }
        let m = &st.machine;
        let failed: Vec<&machine::Unit> = m.units.iter().filter(|u| u.active == "failed").collect();

        // The uptime under the page's own "System" heading (no second one).
        section(ui, 0.0, "", &[], TEXT, &[R::text(format!("UP {}", span(m.uptime)), OVERLAY1)]);

        let mut cpu = vec![];
        if m.temp >= 0.0 {
            cpu.push(R::text(format!("{}°", when::js_round(m.temp as f64)), OVERLAY1));
        }
        cpu.push(R::text(format!("{}%", when::js_round(m.load as f64 * 100.0)), MAUVE));
        section(ui, 4.0, "CPU", &[], OVERLAY1, &cpu);
        dots_grid(ui, machine::SPAN, bars(&m.history, machine::SPAN, 7, MAUVE), 4.0, 2.0, GLOW);
        // Now, thread by thread (the grid the bar used to carry).
        if !st.bar.cores.is_empty() {
            let (cols, cells) = core_cells(&st.bar.cores);
            let y = ui.next(0.0);
            let x = ui.x;
            let rows = cells.len() / cols;
            ui.paint(|pm, _| {
                text(pm, x, y + ((rows as f32 * 12.0 - 4.0 - TEXT_H) / 2.0).round(), "THREADS", OVERLAY1, 0.0, 1);
                grid(pm, x + 380.0 - (cols as f32 * 12.0 - 4.0), y, cols, &cells, 8.0, 4.0, GLOW, GHOST);
            });
            ui.advance(rows as f32 * 12.0 - 4.0);
        }

        let mem = m.mem;
        section(ui, 4.0, "MEMORY", &[], OVERLAY1, &[R::text(format!("{:.1} / {}", gb(mem.apps), when::js_round(gb(mem.total))), SUBTEXT1)]);
        // The map: every dot is 1/192 of memory. Programs, then cache, then
        // free; swap in use gets a row of its own.
        let (n, cols) = (192.0, 32);
        let apps = if mem.total > 0.0 { when::js_round(mem.apps / mem.total * n) } else { 0.0 } as usize;
        let held = if mem.total > 0.0 { when::js_round((mem.apps + mem.cache) / mem.total * n) } else { 0.0 } as usize;
        let mut cells: Vec<Cell> = (0..192).map(|i| if i < apps { Cell::Lit(MAUVE) } else if i < held { Cell::Lit(OVERLAY0) } else { Cell::Ghost }).collect();
        if mem.swap_used > 0.0 {
            let swap = (when::js_round(mem.swap_used / mem.swap_total * cols as f64) as usize).max(1);
            cells.extend((0..cols).map(|i| if i < swap { Cell::Lit(PEACH) } else { Cell::Ghost }));
        }
        dots_grid(ui, cols, cells, 8.0, 4.0, GLOW);

        // The wall: one dot per systemd service, green while it runs, faint
        // when stopped or done, yellow while starting, red when it failed.
        // Failed ones sit on a second grid so only they bloom.
        if !m.units.is_empty() {
            let on = m.units.iter().filter(|u| u.sub == "running").count();
            section(ui, 4.0, "SERVICES", &[], OVERLAY1, &[R::text(format!("{on} ON"), OVERLAY1)]);
            let wall: Vec<Cell> = m
                .units
                .iter()
                .map(|u| {
                    if u.sub == "running" {
                        Cell::Lit(GREEN.a(0.5))
                    } else if u.active == "failed" {
                        Cell::Hole
                    } else if u.active == "inactive" || u.active == "active" {
                        Cell::Ghost
                    } else {
                        Cell::Lit(YELLOW)
                    }
                })
                .collect();
            let red: Vec<Cell> = m.units.iter().map(|u| if u.active == "failed" { Cell::Lit(RED) } else { Cell::Hole }).collect();
            let y = ui.next(0.0);
            let x = ui.x;
            let rows = (wall.len() + 62) / 63;
            ui.paint(|pm, _| {
                grid(pm, x, y, 63, &wall, 4.0, 2.0, 0.0, GHOST);
                grid(pm, x, y, 63, &red, 4.0, 2.0, HOT, GHOST);
            });
            ui.advance(rows as f32 * 6.0 - 2.0);

            // 18 characters fit on a line; a longer name gets its own.
            let mut names: Vec<String> = failed.iter().map(|u| u.name.strip_suffix(".service").unwrap_or(&u.name).to_string()).collect();
            let lines: Vec<String> = if names.is_empty() {
                vec!["NONE FAILED".into()]
            } else {
                let head = format!("{} FAILED:", names.len());
                let mut lines = if format!("{head} {}", names[0]).chars().count() <= 18 { vec![format!("{head} {}", names.remove(0))] } else { vec![head] };
                for n in names.iter().take(3) {
                    lines.push(n.chars().take(18).collect());
                }
                if names.len() > 3 {
                    lines.push(format!("+{} MORE", names.len() - 3));
                }
                lines
            };
            let y = ui.footer();
            let x = ui.x + 4.0;
            let c = if failed.is_empty() { OVERLAY1 } else { RED };
            ui.paint(|pm, _| {
                for (i, l) in lines.iter().enumerate() {
                    text(pm, x, y + i as f32 * (TEXT_H + 6.0), l, c, GLOW, 1);
                }
            });
            ui.advance(lines.len() as f32 * (TEXT_H + 6.0) - 6.0);
        }
    }

    fn click(&mut self, id: &str, cx: &mut Cx) {
        if let Some(p) = id.strip_prefix("profile:").and_then(Profile::parse) {
            machine::set_profile(cx.st, p);
        }
    }

    fn drag(&mut self, id: &str, frac: f32, cx: &mut Cx) {
        if id == "drag:brightness" {
            // The hit reaches 8px past the dots each side.
            let w = meter_w(32, 8.0, 4.0);
            let v = ((frac * (w + 16.0) - 8.0 + 4.0) / w).clamp(0.0, 1.0);
            machine::set_brightness(cx.st, cx.out, v);
        }
    }

    fn scroll(&mut self, id: &str, dir: i32, cx: &mut Cx) {
        if id == "drag:brightness" {
            let v = (cx.st.bar.brightness + dir as f32 * 0.05).clamp(0.0, 1.0);
            machine::set_brightness(cx.st, cx.out, v);
        }
    }
}
