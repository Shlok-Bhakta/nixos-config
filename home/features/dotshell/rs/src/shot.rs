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
// a day of December. "+charging" plugs the demo in; "+t<ms>", "+from<Page>"
// and DOTSHELL_FRAMES are for motion (see run()). "+level<n>" sets the
// demo brightness and volume to n percent, "+ram<n>" its memory to n GB;
// "+mute" and "+unmute" settle, then flip the mute (frames count from the
// flip); "+caffeinate" turns keep-awake on.
use crate::state::{Open, State};
use crate::ui::text::Text;
use crate::view::{Cx, View};
use std::time::{Duration, Instant};
use crate::gfx::Canvas;

/// Where a dropdown's icon sits on the demo bar.
fn icon_x(st: &mut State, text: &mut Text, name: &str) -> Option<f32> {
    let mut bar = crate::bar::BarView::new("DEMO".into());
    let mut outs = vec![];
    let mut cx = Cx { st, text, out: &mut outs, now: Instant::now(), screen_w: 1920.0, screen_h: 1080.0 };
    let mut pm = Canvas::new(1920, crate::bar::HEIGHT)?;
    bar.draw(&mut cx, &mut pm);
    bar.icon_of(name)
}

/// Writes a canvas as a PNG (a GPU canvas is rendered offscreen and read back).
pub fn save(cv: &mut Canvas, out: &str) -> i32 {
    let res = match cv {
        Canvas::Cpu(pm) => pm.save_png(out),
        #[cfg(feature = "gpu")]
        Canvas::Gpu(l) => match crate::gfx::gpu::read_back(l) {
            Some(pm) => pm.save_png(out),
            None => {
                eprintln!("the GPU could not draw it");
                return 1;
            }
        },
    };
    match res {
        Ok(_) => 0,
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

/// One frame as the shell would put it on screen, for DOTSHELL_BENCH: the
/// CPU renderer's pixels into a buffer, or the GPU's frame drawn and done.
fn present(cv: &mut Canvas, buf: &mut Vec<u8>) {
    match cv {
        Canvas::Cpu(pm) => {
            buf.resize(pm.data().len(), 0);
            for (d, s) in buf.chunks_exact_mut(4).zip(pm.data().chunks_exact(4)) {
                d[0] = s[2];
                d[1] = s[1];
                d[2] = s[0];
                d[3] = s[3];
            }
        }
        #[cfg(feature = "gpu")]
        Canvas::Gpu(l) => crate::gfx::gpu::bench_frame(l),
    }
}

pub fn run(what: &str, out: &str) -> i32 {
    // DOTSHELL_RENDER=gpu draws with the GPU renderer, offscreen; the CPU
    // renderer otherwise.
    #[cfg(feature = "gpu")]
    if std::env::var("DOTSHELL_RENDER").is_ok_and(|v| v.eq_ignore_ascii_case("gpu")) {
        if let Err(e) = crate::gfx::gpu::init_headless() {
            eprintln!("dotshell: no GPU ({e})");
            return 1;
        }
        crate::gfx::set_backend(crate::gfx::Backend::Gpu);
    }
    if what == "lock" || what == "lock:typed" {
        return crate::lock::face::shot(what, out);
    }
    let mut st = State::demo();
    let mut text = Text::default();
    // Motion: "+t<ms>" draws that long after the dropdown opened (a fresh
    // open, so the boot and reveal run); "+from<Page>" opens on another
    // settings page first and turns to this one, t counting from the turn.
    // DOTSHELL_FRAMES=<n>:<ms> writes n frames, ms apart, as out_000.png...
    let (what, at_ms) = match what.rsplit_once("+t") {
        Some((w, n)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => (w, n.parse::<u64>().ok()),
        _ => (what, None),
    };
    let (what, from) = match what.rsplit_once("+from") {
        Some((w, p)) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphabetic()) => (w, Some(p.to_string())),
        _ => (what, None),
    };
    let frames = std::env::var("DOTSHELL_FRAMES").ok().and_then(|v| {
        let (n, step) = v.split_once(':')?;
        Some((n.parse::<u32>().ok()?, step.parse::<u64>().ok()?))
    });
    let timed = at_ms.is_some() || from.is_some() || frames.is_some();
    // "+charging": plugged in (the battery's bubbles, the bar's breath).
    let (what, charging) = what.strip_suffix("+charging").map_or((what, false), |w| (w, true));
    if charging {
        st.bar.charging = true;
    }
    // "+mute"/"+unmute": settle one way, then flip, as a click would.
    let (what, flip) = match what.strip_suffix("+unmute") {
        Some(w) => (w, Some(false)),
        None => what.strip_suffix("+mute").map_or((what, None), |w| (w, Some(true))),
    };
    if let Some(m) = flip {
        st.bar.muted = !m;
        st.sound.muted = !m;
    }
    let timed = timed || flip.is_some();
    let (what, pct) = match what.rsplit_once("+level") {
        Some((w, n)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => (w, n.parse::<f32>().ok()),
        _ => (what, None),
    };
    if let Some(p) = pct {
        st.bar.brightness = p / 100.;
        st.bar.volume = p / 100.;
        st.sound.volume = p / 100.;
    }
    let (what, ram) = match what.rsplit_once("+ram") {
        Some((w, n)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => (w, n.parse::<f64>().ok()),
        _ => (what, None),
    };
    if let Some(gb) = ram {
        // meminfo counts kB; apps stays the demo's 4.6 GB, within any total.
        st.machine.mem.total = gb * 1048576.;
        st.machine.mem.apps = st.machine.mem.apps.min(st.machine.mem.total * 0.8);
    }
    // "+caffeinate": keep-awake on (the bar's cup, the Power page's pill).
    let (what, awake) = what.strip_suffix("+caffeinate").map_or((what, false), |w| (w, true));
    if awake {
        st.bar.awake = true;
    }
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
    let mut turn_to: Option<String> = None;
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
            let target = crate::panels::resolve(name, &st);
            let name = from.as_deref().unwrap_or(name);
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
            if from.is_some() {
                turn_to = target.clone();
            }
            match crate::panels::make(name, &mut st, timed) {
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
        view.draw(&mut cx, &mut Canvas::new(1, 1).unwrap());
        view.paste(&mut cx, t);
    }
    let (w, h) = view.size(&mut cx);
    // 0 is "stretch": a surface over the whole monitor.
    let h = if h == 0 { 1080 } else { h };
    let Some(mut pm) = Canvas::new(if w == 0 { 1920 } else { w }, h.max(1)) else { return 1 };
    let first = Instant::now();
    view.draw(&mut cx, &mut pm);
    if timed {
        let mut base = cx.now;
        if let Some(m) = flip {
            // Settle as it was, then flip.
            cx.now += Duration::from_millis(1500);
            pm.clear();
            view.draw(&mut cx, &mut pm);
            cx.st.bar.muted = m;
            cx.st.sound.muted = m;
            view.invalidate();
            base = cx.now;
        }
        if let Some(page) = turn_to {
            // Settle on the first page, then turn.
            cx.now += Duration::from_millis(1500);
            pm.clear();
            view.draw(&mut cx, &mut pm);
            if let Some(o) = cx.st.open.as_mut() {
                o.panel = page.clone();
            }
            cx.st.page = page;
            view.invalidate();
            base = cx.now;
        }
        let (n, step) = frames.unwrap_or((1, 0));
        let start = base + Duration::from_millis(at_ms.unwrap_or(0));
        // Frames in between, as a compositor would ask for them.
        let mut t = cx.now;
        let stem = out.strip_suffix(".png").unwrap_or(out);
        for k in 0..n {
            let at = start + Duration::from_millis(step * k as u64);
            while t + Duration::from_millis(16) < at {
                t += Duration::from_millis(16);
                cx.now = t;
                pm.clear();
                view.draw(&mut cx, &mut pm);
            }
            t = at;
            cx.now = at;
            pm.clear();
            view.draw(&mut cx, &mut pm);
            if frames.is_some() {
                if save(&mut pm, &format!("{stem}_{k:03}.png")) != 0 {
                    return 1;
                }
            }
        }
        if frames.is_some() {
            return 0;
        }
    } else {
        // Some views (the launcher) start their opening animation at their first
        // frame; draw again once it has finished.
        cx.now += Duration::from_secs(1);
        pm.clear();
        view.draw(&mut cx, &mut pm);
    }
    // DOTSHELL_BENCH=n: draw n more times and report (first frame apart).
    if let Some(n) = std::env::var("DOTSHELL_BENCH").ok().and_then(|v| v.parse::<u32>().ok()) {
        let ms0 = first.elapsed().as_secs_f64() * 1000.0;
        let t = Instant::now();
        // DOTSHELL_BENCH_STALE=1: as if the state changed every frame (the
        // whole card laid out again), not only time (the live layer).
        let stale = std::env::var("DOTSHELL_BENCH_STALE").is_ok();
        // With the frame put out as the shell would (DOTSHELL_BENCH_PRESENT=0: drawing only).
        let put = std::env::var("DOTSHELL_BENCH_PRESENT").map_or(true, |v| v != "0");
        let mut buf = vec![];
        #[cfg(feature = "gpu")]
        crate::gfx::gpu::take_stats();
        let cpu0 = cpu_time();
        for _ in 0..n {
            cx.now += Duration::from_millis(16);
            if stale {
                view.invalidate();
            }
            pm.clear();
            view.draw(&mut cx, &mut pm);
            if put {
                present(&mut pm, &mut buf);
            }
        }
        let n = n.max(1) as f64;
        let wall = t.elapsed().as_secs_f64() * 1000.0 / n;
        let cpu = (cpu_time() - cpu0) * 1000.0 / n;
        eprintln!("{what}: first {ms0:.1} ms, then {wall:.2} ms a frame ({cpu:.2} ms CPU)");
        #[cfg(feature = "gpu")]
        if matches!(pm, Canvas::Gpu(_)) {
            eprintln!("  {}", crate::gfx::gpu::take_stats().line());
        }
    }
    save(&mut pm, out)
}

/// CPU time this process has used, in seconds (all threads: the GPU
/// driver's work counts).
fn cpu_time() -> f64 {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &mut ts) };
    ts.tv_sec as f64 + ts.tv_nsec as f64 * 1e-9
}
