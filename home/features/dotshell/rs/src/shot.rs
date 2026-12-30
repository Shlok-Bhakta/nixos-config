// `dotshell --shot <what> <out.png>` draws one surface offscreen from demo
// data (State::demo), with no Wayland: for comparing against Quickshell's
// screenshots in artifacts/refs. <what>: bar, bar:privacy, bar:busy (keep-
// awake on, charging, capturing), panel:<Name> (Notif, Settings or a
// settings page: Wifi, Sound, Power, Sys, Phone, Body; "panel:Sound-" leaves
// the music card out), blind:<ruler|day|week|cal|pull> (the clock's blind
// on a 1920x1080 screen under its bar; "cal:unfold" and "cal:week" open the
// chosen day or its week, "cal:next" turns to next month ("cal:next2" two
// on, "cal:prev" back one); "<stage>:up" rolls it up as a click on the
// bar's ruler or clock does, so frames show the bar turning back; all of
// these happen 2.5 s in; "pull" is the hem held between notches, for
// DOTSHELL_BENCH),
// launcher:<mode>, launcher:<mode>:<typed text>, cheats, toasts, lock,
// lock:typed, lock:wrong, osd:<volume|muted|loud|mic|brightness|keyboard>[:<steps>],
// idle, idle:<w>x<h> (see idle_match), tip:privacy. An OSD shot is the cone summoned by one change,
// settled; <steps> are more changes after it, comma-separated up, down
// (five points each) and mute (a toggle), the first a second after the
// summon, then 0.22 s apart ("osd:volume:up,up,up"). With "+t<ms>" or
// DOTSHELL_FRAMES its time counts from the summon and the hold runs out
// 1.2 s after the last change (the dust gone 0.3 s after that). A "+timer" suffix starts the demo timer first; "+flash"
// adds the flash a timer's end gives the bar; "+cal" loads demo calendars
// (calendar.rs), and "+day" or "+day<n>" also opens the blind's calendar on
// a day of December. "+charging" plugs the demo in; "+t<ms>", "+from<Page>"
// and DOTSHELL_FRAMES are for motion (see run()). "+level<n>" sets the
// demo brightness and volume to n percent, "+ram<n>" its memory to n GB;
// "+at<hhmm>" makes it that time of day (before "+timer");
// "+mute" and "+unmute" settle, then flip the mute (frames count from the
// flip); "+caffeinate" turns keep-awake on, "+super" super caffeinate.
use crate::state::{Open, State};
use crate::ui::text::Text;
use crate::view::{Cx, View};
use std::time::{Duration, Instant};
use crate::gfx::Canvas;

pub mod cut;
pub mod flicker;
mod contact;
mod take;
mod tour;
pub mod play;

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

fn cut_view(st: &mut State, n: &str) -> Box<dyn View> {
    // cut:3 has the third window in the gate, cut:3i no pictures yet.
    let bare = n.ends_with('i');
    let (windows, shots) = cut::demo(8);
    let frames = if bare { Default::default() } else { windows.iter().map(|w| w.id.clone()).zip(shots).collect() };
    let gate = n.trim_end_matches('i').parse::<usize>().unwrap_or(2).clamp(1, 8) - 1;
    st.cut.wind(windows, frames, gate);
    st.cut.toward = (-300.0, -500.0);
    Box::new(crate::cut::FilmView::default())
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
    if what == "lock" || what == "lock:typed" || what == "lock:wrong" {
        return crate::lock::face::shot(what, out);
    }
    if let Some(size) = what.strip_prefix("idle:") {
        return idle_match(size, out);
    }
    if what == "flicker" {
        return flicker::run(out);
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
    // "+super": super caffeinate.
    let (what, lid) = what.strip_suffix("+super").map_or((what, false), |w| (w, true));
    if lid {
        (st.bar.awake, st.bar.lid, st.bar.plugged) = (true, true, true);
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
    // "+on<d>": as if today were that day of December 2026, at 10:30.
    let what = match what.rsplit_once("+on").and_then(|(w, d)| Some((w, d.parse::<i32>().ok()?))) {
        Some((w, d)) => {
            st.fixed_now = Some(crate::blind::sky::midnight(crate::blind::sky::civil(2026, 11, d)) + 630 * 60);
            w
        }
        None => what,
    };
    // "+at<hhmm>": at another time of the demo's day.
    let what = match what.rsplit_once("+at").and_then(|(w, t)| Some((w, t.parse::<i64>().ok()?))) {
        Some((w, t)) => {
            let day = crate::blind::sky::day_of(crate::when::now(&st));
            st.fixed_now = Some(crate::blind::sky::midnight(day) + (t / 100 * 60 + t % 100) * 60);
            st.bar.time = format!("{:02}:{:02}", (t / 100 + 11) % 12 + 1, t % 100);
            w
        }
        None => what,
    };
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
    if what == "tour" {
        return tour::tour(&mut st, &mut text, out);
    }
    let mut typed = None;
    let mut turn_to: Option<String> = None;
    let mut view: Box<dyn View> = match what.split_once(':') {
        Some(("pocket", s)) => Box::new(crate::pocket::PocketView::new(s)),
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
        // Workspaces with what runs there: one to five dots, then the lights.
        Some(("bar", "pilot")) => {
            use crate::pilot::{Lamp, Light};
            st.bar.ws = [1, 2, 3, 4, 5, 6, 7, 8, 10, 11, 18].iter().map(|&id| crate::bar::Ws { id, name: match id { 11 => "A".into(), 18 => "I".into(), n => n.to_string() }, monitor: "DEMO".into(), urgent: false }).collect();
            let lamp = |space, dots, light| Lamp { space, dots, light, window: String::new() };
            st.bar.lamps = (1..=5).map(|n| lamp(n + 1, n as u8, None)).collect();
            st.bar.lamps.extend([lamp(7, 0, Some(Light::Done)), lamp(8, 0, Some(Light::Failed)), lamp(10, 0, Some(Light::Waiting)), lamp(11, 1, None), lamp(18, 5, None)]);
            Box::new(crate::bar::BarView::new("DEMO".into()))
        }
        Some(("bar", "low")) => {
            st.bar.battery = 0.12;
            Box::new(crate::bar::BarView::new("DEMO".into()))
        }
        Some(("osd", kind)) => {
            use crate::osd::{shot_view, What};
            let (kind, steps) = kind.split_once(':').unwrap_or((kind, ""));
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
            match shot_view(&mut st, w, level, muted, steps, timed) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("{e}");
                    return 1;
                }
            }
        }
        // The keyboard while Super is held, with a light or two.
        None if what == "keybed" => {
            use crate::pilot::{Lamp, Light};
            st.bed.map = crate::keybed::demo();
            st.bed.held = true;
            st.bar.lamps = [(5, Light::Done, "8"), (13, Light::Failed, "a"), (14, Light::Waiting, "c")].map(|(space, l, w)| Lamp { space, dots: 0, light: Some(l), window: w.into() }).into();
            Box::new(crate::keybed::BedView::default())
        }
        // The film of windows, its gate on the nth (cut:3).
        None if what == "cut" => cut_view(&mut st, "2"),
        Some(("cut", n)) => cut_view(&mut st, n),
        // The note under the privacy dots on hover.
        Some(("tip", "recent")) => Box::new(crate::tip::TipView::new("12:41   Copied\n12:39   make did not work\n12:38   Night light on\n12:31   The VPN didn’t connect  ·  Home\n12:30   That is no longer in the clipboard’s history".into(), 960.0, None)),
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
            if name == "Notif" { st.notifs.sync(true, true, Instant::now()); }
            let w = match name { "Notif" => 412., _ => 680. };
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
        Some(("blind", how)) => return blind(&mut st, &mut text, how, out, frames, at_ms),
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

/// The clock's blind as the screen shows it: a stand-in desktop, the blind
/// under the bar, the bar over it; settled, at "+t<ms>" after the click, or
/// as frames. With DOTSHELL_BENCH, the frames the shell would draw at rest
/// (a redraw that changes nothing: a pointer move, the minute) or, for
/// "pull", with the hem held and moving between notches.
fn blind(st: &mut State, text: &mut Text, how: &str, out: &str, frames: Option<(u32, u64)>, at_ms: Option<u64>) -> i32 {
    use crate::blind::{sky, view::BlindView, CAL, DAY, RULER, WEEK};
    let (stage, extra) = how.split_once(':').unwrap_or((how, ""));
    let want = match stage {
        "ruler" => RULER,
        "day" => DAY,
        "week" => WEEK,
        "cal" | "pull" => CAL,
        _ => {
            eprintln!("no blind:{how} (ruler, day, week, cal, pull)");
            return 1;
        }
    };
    let (sw, sh) = (1920u32, 1080u32);
    let mut bar = crate::bar::BarView::new("DEMO".into());
    let mut view = BlindView::new("DEMO");
    let t0 = Instant::now();
    st.blind.floor = crate::blind::view::floor_for(sh as f32);
    let today = sky::day_of(crate::when::now(st));
    let pick = st.calendar.pick.take().map(|(y, m, d)| sky::civil(y, m, d));
    st.blind.begin("DEMO", today, pick, t0);
    st.blind.first = Some(sky::Now::of(st).first);
    if pick.is_none() {
        st.blind.set_stage(want, t0);
    }
    // What "<stage>:<extra>" does, 2.5 s in (once it has settled, so
    // frames show the change). True when it did something.
    let mut todo = Some(extra);
    let mut act = |st: &mut State, now: Instant| -> bool {
        if now < t0 + Duration::from_millis(2500) {
            return false;
        }
        let Some(x) = todo.take() else { return false };
        let turn = |x: &str, pre: &str| x.strip_prefix(pre).and_then(|n| if n.is_empty() { Some(1) } else { n.parse::<i32>().ok() });
        match x {
            "unfold" => st.blind.enter(now),
            "week" => st.blind.set_stage(WEEK, now),
            "up" => st.blind.set_stage(0, now),
            _ => match (turn(x, "next"), turn(x, "prev")) {
                (Some(n), _) => (0..n).for_each(|_| st.blind.turn(1, now)),
                (_, Some(n)) => (0..n).for_each(|_| st.blind.turn(-1, now)),
                _ => return false,
            },
        }
        true
    };
    let mut outs = vec![];
    let mut bar_pm = Canvas::new(sw, crate::bar::HEIGHT).unwrap();
    let mut blind_pm: Option<Canvas> = None;
    // One frame at `now`: each surface drawn if `all`, else only if the
    // shell would draw it then (as app.rs decides; the other keeps what it
    // showed), so frames show what the screen would.
    let mut frame = |st: &mut State, text: &mut Text, now: Instant, bar_pm: &mut Canvas, blind_pm: &mut Option<Canvas>, all: bool| {
        let bar_due = all || st.blind.bar_busy(now) || bar.animating(now);
        let blind_due = all || st.blind.busy(now) || view.animating(now);
        let mut cx = Cx { st, text, out: &mut outs, now, screen_w: sw as f32, screen_h: sh as f32 };
        if bar_due {
            bar_pm.clear();
            bar.draw(&mut cx, bar_pm);
        }
        let (_, h) = view.size(&mut cx);
        let resized = blind_pm.as_ref().map(|c| c.height()) != Some(h);
        if resized {
            *blind_pm = Canvas::new(sw, h);
        }
        if let Some(pm) = blind_pm.as_mut() {
            if blind_due || resized {
                pm.clear();
                view.draw(&mut cx, pm);
            }
        }
    };
    let compose = |bar_pm: &Canvas, blind_pm: &Option<Canvas>| -> Option<Canvas> {
        let mut screen = Canvas::new(sw, sh)?;
        desktop(&mut screen);
        if let Some(b) = blind_pm {
            screen.draw_canvas(0, crate::bar::STRIP as i32, b, &tiny_skia::PixmapPaint::default(), tiny_skia::Transform::identity());
        }
        screen.draw_canvas(0, 0, bar_pm, &tiny_skia::PixmapPaint::default(), tiny_skia::Transform::identity());
        Some(screen)
    };
    let stem = out.strip_suffix(".png").unwrap_or(out);
    let (n, step) = frames.unwrap_or((1, 0));
    let first = at_ms.unwrap_or(if frames.is_some() { 0 } else { 7000 });
    let mut t = t0;
    let ms = |m: u64| Duration::from_millis(m);
    for k in 0..n {
        let at = t0 + ms(first + step * k as u64);
        // Frames in between, as the compositor would ask for them.
        while t + ms(16) < at {
            t += ms(16);
            let all = act(st, t) || k == 0;
            frame(st, text, t, &mut bar_pm, &mut blind_pm, all);
        }
        t = at;
        let all = act(st, t) || k == 0;
        frame(st, text, t, &mut bar_pm, &mut blind_pm, all);
        if frames.is_some() {
            let Some(mut screen) = compose(&bar_pm, &blind_pm) else { return 1 };
            if save(&mut screen, &format!("{stem}_{k:03}.png")) != 0 {
                return 1;
            }
        }
    }
    if frames.is_some() {
        return 0;
    }
    if stage == "pull" {
        // Held at the hem, part way between the week and the floor.
        st.blind.grab(st.blind.hem, t);
        t += ms(16);
        st.blind.pull(st.blind.hem - 140.0, t);
        frame(st, text, t, &mut bar_pm, &mut blind_pm, true);
    }
    if let Some(n) = std::env::var("DOTSHELL_BENCH").ok().and_then(|v| v.parse::<u32>().ok()) {
        let stale = std::env::var("DOTSHELL_BENCH_STALE").is_ok();
        // DOTSHELL_BENCH_APP=1: only the surfaces the shell would draw (for
        // "pull": the blind alone, the bar has nothing new); else both, as
        // for a redraw that changes nothing.
        let app = std::env::var("DOTSHELL_BENCH_APP").is_ok_and(|v| v == "1");
        let mut buf = vec![];
        #[cfg(feature = "gpu")]
        crate::gfx::gpu::take_stats();
        let wall0 = Instant::now();
        let cpu0 = cpu_time();
        let y0 = st.blind.hem;
        for k in 0..n {
            t += ms(16);
            if stale {
                // As if a fetch came in every frame: every picture drawn afresh.
                st.calendar.fetched += 1;
            }
            if stage == "pull" {
                // To and fro over 120 px, the speed of a hand.
                let y = y0 + 60.0 * ((k as f32) * 0.15).sin();
                st.blind.pull(y + 140.0, t);
            }
            let bar_due = !app || st.blind.bar_busy(t);
            frame(st, text, t, &mut bar_pm, &mut blind_pm, !app);
            if bar_due {
                present(&mut bar_pm, &mut buf);
            }
            if let Some(pm) = blind_pm.as_mut() {
                present(pm, &mut buf);
            }
        }
        let n = n.max(1) as f64;
        let wall = wall0.elapsed().as_secs_f64() * 1000.0 / n;
        let cpu = (cpu_time() - cpu0) * 1000.0 / n;
        let h = blind_pm.as_ref().map_or(0, |c| c.height());
        eprintln!("blind:{how}: {wall:.2} ms a frame ({cpu:.2} ms CPU), bar 1920x{} + blind 1920x{h}", crate::bar::HEIGHT);
        #[cfg(feature = "gpu")]
        if matches!(bar_pm, Canvas::Gpu(_)) {
            eprintln!("  {}", crate::gfx::gpu::take_stats().line());
        }
    }
    let Some(mut screen) = compose(&bar_pm, &blind_pm) else { return 1 };
    save(&mut screen, out)
}

/// A stand-in desktop for the blind's stills: wallpaper dark and two windows.
fn desktop(cv: &mut Canvas) {
    use crate::theme::*;
    let (w, h) = (cv.width() as f32, cv.height() as f32);
    cv.fill(crate::ui::draw::Rgba(24, 24, 37, 1.0));
    crate::ui::rrect(cv, 60.0, 80.0, w * 0.42, h * 0.55, 12.0, MANTLE);
    crate::ui::rrect_border(cv, 60.0, 80.0, w * 0.42, h * 0.55, 12.0, SURFACE0);
    crate::ui::rrect(cv, w * 0.46, 150.0, w * 0.5, h * 0.75, 12.0, MANTLE);
    crate::ui::rrect_border(cv, w * 0.46, 150.0, w * 0.5, h * 0.75, 12.0, SURFACE0);
    for k in 0..14 {
        let y = 120.0 + k as f32 * 26.0;
        crate::ui::rrect(cv, 90.0, y, 120.0 + ((k * 73) % 400) as f32, 8.0, 4.0, SURFACE2.a(0.45));
        crate::ui::rrect(cv, w * 0.46 + 30.0, y + 60.0, 160.0 + ((k * 131) % 520) as f32, 8.0, 4.0, SURFACE2.a(0.4));
    }
}

/// `--shot idle:<w>x<h>`: the idle countdown at zero on a screen of that
/// size, left half, and the lock face on the same screen, right half (both
/// over the stand-in desktop), so the clock can be seen to carry on across
/// the seam. Also measures it: the countdown's last frame over plain crust
/// against the lock face with no wallpaper, over the clock's rows and the
/// padlock's, where they should not differ at all.
fn idle_match(size: &str, out: &str) -> i32 {
    use crate::lock::face::{spot, Face, Screen};
    use crate::theme::CRUST;
    use tiny_skia::{PixmapPaint, Transform};
    let Some((w, h)) = size.split_once('x').and_then(|(a, b)| Some((a.parse::<u32>().ok()?, b.parse::<u32>().ok()?))) else {
        eprintln!("idle:<w>x<h>");
        return 1;
    };
    let mut st = State::demo();
    let mut text = Text::default();
    let mut outs = vec![];
    let now = Instant::now();
    // Zero a second ago: the ring is over.
    let long_ago = now.checked_sub(Duration::from_secs(6)).unwrap_or(now);
    st.idle.start(long_ago, 5, "4:22".into(), "Fri 4 Dec".into(), false);
    let mut view = crate::idle::IdleView::default();
    let mut cx = Cx { st: &mut st, text: &mut text, out: &mut outs, now, screen_w: w as f32, screen_h: h as f32 };
    let (sw, sh) = view.size(&mut cx);
    let m = view.spec().margin;
    // Measured without its plate (shade over shade rounds a little), shown with it.
    view.bare = true;
    let (Some(mut surf), Some(mut shown)) = (Canvas::new(sw, sh), Canvas::new(sw, sh)) else { return 1 };
    view.draw(&mut cx, &mut surf);
    view.bare = false;
    view.draw(&mut cx, &mut shown);
    let pp = PixmapPaint::default();
    let face = Face::demo(0);
    // Measured: over crust, as the lock with no wallpaper.
    let (Some(mut a), Some(mut b)) = (Canvas::new(w, h), Screen::new(w, h, None, long_ago)) else { return 1 };
    a.fill(CRUST);
    a.draw_canvas(m.3, m.0, &surf, &pp, Transform::identity());
    b.paint(&face, now);
    let s = spot("4:22", "Fri 4 Dec", w as f32, h as f32, false);
    // The clock's rows (with its glow), the date's and the padlock's: at
    // zero the countdown's last frame is the lock's face.
    let rows = |a: f32, b: f32| (a.floor().max(0.0) as u32)..(b.ceil() as u32).min(h);
    let glow = 2.0 * crate::theme::HOT * s.u;
    let (clock, padlock) = (rows(s.y - glow, s.date_y + s.date_h + 6.0 * s.u), rows(s.lock.1 - 12.0 * s.u, s.lock.1 + 5.0 * (s.lock.2 + 1.0) + 12.0 * s.u));
    let (Some(pa), Some(pb)) = (a.pixmap(), b.pm.pixmap()) else { return 1 };
    let (mut worst, mut differ) = (0u8, 0usize);
    for y in clock.clone().chain(padlock.clone()) {
        let r = (y * w * 4) as usize..((y + 1) * w * 4) as usize;
        for (p, q) in pa.data()[r.clone()].iter().zip(&pb.data()[r]) {
            let d = p.abs_diff(*q);
            worst = worst.max(d);
            differ += (d > 0) as usize;
        }
    }
    eprintln!("idle:{size}: surface {sw}x{sh} at ({}, {}); clock rows {clock:?}, padlock rows {padlock:?}: {differ} channel values differ, by {worst} at most", m.3, m.0);
    // Shown: over the desktop, dimmed as Hyprland does, and the lock over it as a wallpaper.
    let Some(mut d) = Canvas::new(w, h) else { return 1 };
    desktop(&mut d);
    let wall = d.pixmap().and_then(|p| image::RgbaImage::from_raw(w, h, p.data().to_vec()));
    let Some(mut lock) = Screen::new(w, h, wall.as_ref(), long_ago) else { return 1 };
    lock.paint(&face, now);
    crate::ui::draw::fill_rect(&mut d, 0.0, 0.0, w as f32, h as f32, crate::ui::draw::Rgba(0, 0, 0, 0.4));
    d.draw_canvas(m.3, m.0, &shown, &pp, Transform::identity());
    let half = (w / 2) as i32;
    d.draw_canvas_clipped(&lock.pm, &pp, Transform::identity(), [half, 0, w as i32, h as i32]);
    crate::ui::draw::fill_rect(&mut d, half as f32, 0.0, 1.0, h as f32, crate::theme::PEACH.a(0.6));
    save(&mut d, out)
}
