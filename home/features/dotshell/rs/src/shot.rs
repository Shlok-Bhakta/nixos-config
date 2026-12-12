// `dotshell --shot <what> <out.png>` draws one surface offscreen from demo
// data (State::demo), with no Wayland: for comparing against Quickshell's
// screenshots in artifacts/refs. <what>: bar, bar:privacy, bar:busy (keep-
// awake on, charging, capturing), panel:<Name> (Clock, Notif, Settings or a
// settings page: Wifi, Sound, Power, Sys, Phone, Body; "panel:Sound-" leaves
// the music card out),
// launcher:<mode>, launcher:<mode>:<typed text>, cheats, toasts, lock,
// lock:typed, osd:<volume|muted|loud|mic|brightness|keyboard>, idle,
// tip:privacy. A "+timer" suffix starts the demo timer first; "+flash"
// adds the flash a timer's end gives the bar; "+cal" loads demo calendars
// (calendar.rs), and "+day" or "+day<n>" also opens the clock dropdown on
// a day of December.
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
    let (what, flash) = what.strip_suffix("+flash").map_or((what, false), |w| (w, true));
    // "+day" opens on Wednesday 9 December (a moved 1:1, a long place, three
    // calendars); "+day19" on another day of the demo's December.
    let (what, day) = match what.rsplit_once("+day") {
        Some((w, n)) if n.bytes().all(|b| b.is_ascii_digit()) => (w, Some(n.parse().unwrap_or(9))),
        _ => (what, None),
    };
    let (what, cal) = what.strip_suffix("+cal").map_or((what, day.is_some()), |w| (w, true));
    if cal {
        crate::calendar::demo(&mut st);
    }
    if let Some(d) = day {
        st.calendar.pick = Some((2026, 11, d));
    }
    let what = match what.strip_suffix("+timer") {
        Some(w) => {
            crate::timer::demo(&mut st);
            w
        }
        None => what,
    };
    if flash {
        // A quarter second into the flash at the frame that is kept.
        st.timer.flash = Some(Instant::now() + Duration::from_secs(6) - Duration::from_millis(250));
    }
    let mut typed = None;
    let mut view: Box<dyn View> = match what.split_once(':') {
        None if what == "cheats" => Box::new(crate::cheats::CheatsView::new(crate::cheats::demo())),
        None if what == "bar" => {
            // Some unread notifications, so the bell's beads show.
            use crate::theme::{BLUE, GREEN, PEACH};
            st.bar.beads = vec![None, None, None, Some((BLUE, false)), Some((GREEN, false)), Some((PEACH, false))];
            Box::new(crate::bar::BarView::new("DEMO".into()))
        }
        Some(("bar", "privacy")) => {
            // Microphone, camera and screen all captured.
            st.bar.privacy = [true, true, true];
            Box::new(crate::bar::BarView::new("DEMO".into()))
        }
        Some(("bar", "busy")) => {
            use crate::theme::{BLUE, GREEN, PEACH};
            st.bar.beads = vec![None, None, None, Some((BLUE, false)), Some((GREEN, false)), Some((PEACH, false))];
            st.bar.privacy = [true, false, true];
            st.bar.awake = true;
            st.bar.charging = true;
            Box::new(crate::bar::BarView::new("DEMO".into()))
        }
        Some(("bar", "low")) => {
            st.bar.battery = 0.12;
            Box::new(crate::bar::BarView::new("DEMO".into()))
        }
        Some(("osd", kind)) => {
            use crate::osd::{shot_view, What};
            let (w, level, muted) = match kind {
                "volume" => (What::Volume, 0.64, false),
                "muted" => (What::Volume, 0.64, true),
                "loud" => (What::Volume, 1.3, false),
                "mic" => (What::Mic, 0.78, true),
                "brightness" => (What::Brightness, 0.7, false),
                "keyboard" => (What::Keyboard, 0.5, false),
                _ => {
                    eprintln!("no osd {kind}");
                    return 1;
                }
            };
            shot_view(&mut st, w, level, muted)
        }
        // The note under the privacy dots on hover.
        Some(("tip", "privacy")) => {
            st.privacy.pw = crate::pw::Capture { mic: vec!["Firefox".into()], camera: vec![], screen: vec!["Helium".into()] };
            st.privacy.direct = vec!["Helium".into()];
            Box::new(crate::tip::TipView::new(st.privacy.tip(), 960.0, None))
        }
        None if what == "idle" => crate::idle::shot_view(&mut st, 5, 3.2),
        None if what == "toasts" => {
            st.notifs.demo_toasts();
            Box::new(crate::toasts::Toasts::new())
        }
        Some(("panel", name)) => {
            let (name, quiet) = name.strip_suffix('-').map_or((name, false), |n| (n, true));
            if quiet {
                st.media.has = false;
                st.bar.media = false;
            }
            let Some(name) = crate::panels::resolve(name, &st) else {
                eprintln!("no panel {name}");
                return 1;
            };
            let name = name.as_str();
            // Under their own bar icon (settings pages under the settings button).
            let x = match name {
                "Notif" => 1700.0,
                _ => icon_x(&mut st, &mut text, name).unwrap_or(1700.0),
            };
            st.open = Some(Open { panel: name.into(), monitor: "DEMO".into(), x, fresh: false });
            if name == "Notif" && !quiet { st.notifs.demo_toasts(); }
            let w = match name { "Clock" if day.is_some() => 1361., "Clock" => 628., "Notif" => 412., _ => 680. };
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
            let (mode, t) = mode.split_once(':').map_or((mode, None), |(m, t)| (m, Some(t)));
            typed = t;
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
    // Text typed into the launcher, as if pasted (prefixes switch lists).
    if let Some(t) = typed {
        view.draw(&mut cx, &mut Pixmap::new(1, 1).unwrap());
        view.paste(&mut cx, t);
    }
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
