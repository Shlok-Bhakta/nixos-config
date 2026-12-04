// `dotshell --shot <what> <out.png>` draws one surface offscreen from demo
// data (State::demo), with no Wayland: for comparing against Quickshell's
// screenshots in artifacts/refs. <what>: bar, panel:<Name>, launcher:<mode>,
// toasts, lock.
use crate::state::{Open, State};
use crate::ui::text::Text;
use crate::view::{Cx, View};
use std::time::{Duration, Instant};
use tiny_skia::Pixmap;

pub fn run(what: &str, out: &str) -> i32 {
    let mut st = State::demo();
    let mut text = Text::default();
    let mut view: Box<dyn View> = match what.split_once(':') {
        None if what == "bar" => Box::new(crate::bar::BarView::new("DEMO".into())),
        Some(("panel", name)) => {
            st.open = Some(Open { panel: name.into(), monitor: "DEMO".into(), x: 1700.0, fresh: false });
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
    let mut cx = Cx { st: &mut st, text: &mut text, out: &mut outs, now, monitor: "DEMO", screen_w: 1920.0 };
    let (w, h) = view.size(&mut cx);
    // 0 is "stretch": a surface over the whole monitor.
    let h = if h == 0 { 1080 } else { h };
    let Some(mut pm) = Pixmap::new(if w == 0 { 1920 } else { w }, h.max(1)) else { return 1 };
    view.draw(&mut cx, &mut pm);
    match pm.save_png(out) {
        Ok(_) => 0,
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}
