// `dotshell --shot <what> <out.png>` draws one surface offscreen from demo
// data (State::demo), with no Wayland: for comparing against Quickshell's
// screenshots in artifacts/refs. <what>: bar, panel:<Name>, launcher:<mode>,
// toasts, lock, lock:typed.
use crate::state::{Open, State};
use crate::ui::text::Text;
use crate::view::{Cx, View};
use std::time::{Duration, Instant};
use tiny_skia::Pixmap;

/// Where a dropdown's icon sits on the demo bar.
fn icon_x(st: &mut State, text: &mut Text, name: &str) -> Option<f32> {
    let mut bar = crate::bar::BarView::new("DEMO".into());
    let mut outs = vec![];
    let mut cx = Cx { st, text, out: &mut outs, now: Instant::now(), screen_w: 1920.0, screen_h: 1080.0 };
    let mut pm = Pixmap::new(1920, crate::bar::HEIGHT)?;
    bar.draw(&mut cx, &mut pm);
    bar.icon_of(name)
}

pub fn run(what: &str, out: &str) -> i32 {
    if what == "lock" || what == "lock:typed" {
        return crate::lock::face::shot(what, out);
    }
    let mut st = State::demo();
    let mut text = Text::default();
    let mut view: Box<dyn View> = match what.split_once(':') {
        None if what == "bar" => {
            // Some unread notifications, so the bell's beads show.
            use crate::theme::{BLUE, GREEN, PEACH};
            st.bar.beads = vec![None, None, None, Some((BLUE, false)), Some((GREEN, false)), Some((PEACH, false))];
            Box::new(crate::bar::BarView::new("DEMO".into()))
        }
        None if what == "toasts" => {
            st.notifs.demo_toasts();
            Box::new(crate::toasts::Toasts::new())
        }
        Some(("panel", name)) => {
            // These open under their own bar icon, as in the references.
            let x = match name {
                "Clock" | "Sys" | "Body" | "Phone" => icon_x(&mut st, &mut text, name).unwrap_or(1700.0),
                _ => 1700.0,
            };
            st.open = Some(Open { panel: name.into(), monitor: "DEMO".into(), x, fresh: false });
            let w = if name == "Clock" { 1361.0 } else { 412.0 };
            eprintln!("panel left edge: {}", (x - w / 2.0).clamp(8.0, 1920.0 - w - 8.0).round());
            match crate::panels::make(name, &mut st, false) {
                Some(v) => v,
                None => {
                    eprintln!("no panel {name}");
                    return 1;
                }
            }
        }
        Some(("launcher", mode)) => {
            st.launcher.mode = crate::launcher::Mode::parse(mode).unwrap_or_default();
            Box::new(crate::launcher::LauncherView::new())
        }
        _ => {
            eprintln!("unknown target {what}");
            return 1;
        }
    };
    let mut outs = vec![];
    // Far enough in the future that opening animations have finished.
    let now = Instant::now() + Duration::from_secs(5);
    let mut cx = Cx { st: &mut st, text: &mut text, out: &mut outs, now, screen_w: 1920.0, screen_h: 1080.0 };
    let (w, h) = view.size(&mut cx);
    // 0 is "stretch": a surface over the whole monitor.
    let h = if h == 0 { 1080 } else { h };
    let Some(mut pm) = Pixmap::new(if w == 0 { 1920 } else { w }, h.max(1)) else { return 1 };
    let first = Instant::now();
    view.draw(&mut cx, &mut pm);
    // Some views (the launcher) start their opening animation at their first
    // frame; draw again once it has finished.
    cx.now += Duration::from_secs(1);
    pm.fill(tiny_skia::Color::TRANSPARENT);
    view.draw(&mut cx, &mut pm);
    // DOTSHELL_BENCH=n: draw n more times and report (first frame apart).
    if let Some(n) = std::env::var("DOTSHELL_BENCH").ok().and_then(|v| v.parse::<u32>().ok()) {
        let ms0 = first.elapsed().as_secs_f64() * 1000.0;
        let t = Instant::now();
        for _ in 0..n {
            pm.fill(tiny_skia::Color::TRANSPARENT);
            view.draw(&mut cx, &mut pm);
        }
        eprintln!("{what}: first {ms0:.1} ms, then {:.2} ms a frame", t.elapsed().as_secs_f64() * 1000.0 / n.max(1) as f64);
    }
    match pm.save_png(out) {
        Ok(_) => 0,
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}
