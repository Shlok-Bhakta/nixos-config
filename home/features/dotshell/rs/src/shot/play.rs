// `dotshell --play <script> <outdir>`: the bar and its blind used by a script,
// with no Wayland and in no time (the clock is made up). For looking for trouble.
use super::*;
use crate::blind::{sky, view::BlindView};
use crate::view::{keys, Key, Out, Pointer, BTN_LEFT};

struct Play {
    st: State,
    text: Text,
    outs: Vec<Out>,
    bar: crate::bar::BarView,
    view: Option<BlindView>,
    /// What the shell asked for later, and the note under the bar.
    wake: Vec<Instant>,
    tip: Option<crate::tip::TipView>,
    bar_pm: Canvas,
    pm: Option<Canvas>,
    t0: Instant,
    t: Instant,
    base: i64,
    w: u32,
    h: u32,
    at: (f32, f32),
    /// Held: the surface that hears the pointer (true: the bar).
    held: Option<bool>,
    on: Option<bool>,
    minute: String,
    frames: [u32; 2],
    worst: f64,
    last: f64,
    dir: String,
    all: bool,
    trace: bool,
}

const TOP: f32 = crate::bar::STRIP as f32;

impl Play {
    fn new(w: u32, h: u32, dir: &str) -> Play {
        let mut st = State::demo();
        crate::calendar::demo(&mut st);
        let base = crate::when::now(&st);
        st.fixed_now = Some(base);
        let t = Instant::now();
        Play { st, text: Text::default(), outs: vec![], bar: crate::bar::BarView::new("DEMO".into()), view: None, wake: vec![], tip: None, bar_pm: Canvas::new(w, crate::bar::HEIGHT).unwrap(), pm: None, t0: t, t, base, w, h, at: (0.0, 0.0), held: None, on: None, minute: String::new(), frames: [0; 2], worst: 0.0, last: 0.0, dir: dir.into(), all: true, trace: false }
    }
    fn clock(&mut self) {
        let now = self.base + (self.t - self.t0).as_secs() as i64;
        self.st.fixed_now = Some(now);
        let l = crate::when::local(now);
        let s = format!("{:02}:{:02}", (l.hour + 11) % 12 + 1, l.min);
        if s != self.minute {
            self.minute = s.clone();
            self.st.bar.time = s;
            self.st.bar.soon = self.st.calendar.soon(now);
            self.all = true;
        }
    }
    fn toggle(&mut self, pick: Option<i32>) {
        let (now, today) = (self.t, sky::day_of(crate::when::now(&self.st)));
        if self.view.is_some() {
            let b = &mut self.st.blind;
            match pick {
                Some(n) => b.pick(n, now),
                None if b.stage > 0 => b.set_stage(0, now),
                None => b.set_stage(crate::blind::RULER, now),
            }
        } else {
            self.st.blind.floor = crate::blind::view::floor_for(self.h as f32);
            self.st.blind.begin("DEMO", today, pick, now);
            self.st.blind.first = Some(sky::Now::of(&self.st).first);
            self.view = Some(BlindView::new("DEMO"));
        }
        self.all = true;
    }
    fn heard(&mut self) {
        for o in std::mem::take(&mut self.outs) {
            match o {
                Out::Panel(n, _) if n == "Clock" => self.toggle(None),
                Out::Changed => self.all = true,
                Out::Panel(n, _) => println!("  [out] panel {n}"),
                Out::Say(s) => println!("  [out] says {s}"),
                Out::Wake(ms) => self.wake.push(self.t + Duration::from_millis(ms)),
                Out::Tip(Some((s, x, _))) => {
                    println!("  [tip] at {x}: {}", s.replace('\n', " / "));
                    self.tip = Some(crate::tip::TipView::new(s, x, None));
                }
                Out::Tip(None) => {
                    println!("  [tip] gone");
                    self.tip = None;
                }
                Out::Hypr(s) => println!("  [out] hypr {s}"),
                Out::ClosePanel | Out::Away => println!("  [out] closes what is open"),
                _ => println!("  [out] something else"),
            }
        }
    }
    fn frame(&mut self) {
        self.clock();
        let now = self.t;
        let woken = self.wake.iter().any(|w| *w <= now);
        self.wake.retain(|w| *w > now);
        let all = std::mem::take(&mut self.all) || woken;
        if self.st.blind.gone() {
            self.st.blind.reset();
            self.view = None;
            self.pm = None;
        }
        if all {
            self.bar.invalidate();
        }
        let bar_due = all || self.st.blind.bar_busy(now) || self.bar.animating(now);
        let blind_due = all || self.st.blind.busy(now) || self.view.as_ref().is_some_and(|v| v.animating(now));
        let mut cx = Cx { st: &mut self.st, text: &mut self.text, out: &mut self.outs, now, screen_w: self.w as f32, screen_h: self.h as f32 };
        let took = Instant::now();
        if bar_due {
            self.bar.size(&mut cx);
            self.bar_pm.clear();
            self.bar.draw(&mut cx, &mut self.bar_pm);
            self.frames[0] += 1;
        }
        if let Some(v) = self.view.as_mut() {
            let (_, h) = v.size(&mut cx);
            let fresh = self.pm.as_ref().map(|c| c.height()) != Some(h);
            if fresh {
                self.pm = Canvas::new(self.w, h);
            }
            if let Some(pm) = self.pm.as_mut().filter(|_| blind_due || fresh) {
                pm.clear();
                v.draw(&mut cx, pm);
                self.frames[1] += 1;
            }
        }
        self.last = took.elapsed().as_secs_f64() * 1000.0;
        self.worst = self.worst.max(self.last);
        self.heard();
        if self.trace {
            self.state("  ~");
        }
    }
    fn run(&mut self, ms: u64) {
        let end = self.t + Duration::from_millis(ms);
        while self.t < end {
            self.t = (self.t + Duration::from_millis(16)).min(end);
            self.frame();
        }
    }
    /// What the real thing does with every input: the view hears it, and both are drawn afresh.
    fn hear(&mut self, bar: bool, p: Pointer) {
        let mut cx = Cx { st: &mut self.st, text: &mut self.text, out: &mut self.outs, now: self.t, screen_w: self.w as f32, screen_h: self.h as f32 };
        if bar {
            self.bar.pointer(&mut cx, &p);
        } else if let Some(v) = self.view.as_mut() {
            v.pointer(&mut cx, &p);
        }
        self.all = true;
        self.heard();
    }
    fn over(&self, x: f32, y: f32) -> Option<bool> {
        if let Some(h) = self.held {
            return Some(h);
        }
        if y < TOP {
            return Some(true);
        }
        let area = self.view.as_ref()?.input();
        let (x, y) = (x as i32, (y - TOP) as i32);
        area.is_none_or(|a| a.iter().any(|r| x >= r.0 && y >= r.1 && x < r.0 + r.2 && y < r.1 + r.3)).then_some(false)
    }
    fn to(&mut self, x: f32, y: f32) {
        self.at = (x, y);
        let on = self.over(x, y);
        if on != self.on {
            if let Some(o) = self.on {
                self.hear(o, Pointer::Leave);
            }
            self.on = on;
            if let Some(o) = on {
                self.hear(o, Pointer::Enter(x, if o { y } else { y - TOP }));
            }
        } else if let Some(o) = on {
            self.hear(o, Pointer::Motion(x, if o { y } else { y - TOP }));
        }
        self.run(16);
    }
    fn button(&mut self, down: bool, button: u32) {
        let (x, y) = self.at;
        self.on = self.over(x, y);
        let Some(o) = self.on else { return println!("  (nothing of the shell's is there: the click goes to the window under it)") };
        let y = if o { y } else { y - TOP };
        self.held = down.then_some(o);
        self.hear(o, if down { Pointer::Press { x, y, button } } else { Pointer::Release { x, y, button } });
        self.run(16);
    }
    fn key(&mut self, k: &Key) {
        // (As in the shell: it has the keys while it is down.)
        if self.st.blind.stage == 0 {
            return println!("  (the blind does not have the keyboard)");
        }
        let mut cx = Cx { st: &mut self.st, text: &mut self.text, out: &mut self.outs, now: self.t, screen_w: self.w as f32, screen_h: self.h as f32 };
        if let Some(v) = self.view.as_mut() {
            v.key(&mut cx, k);
        }
        self.all = true;
        self.heard();
    }
    fn state(&self, pre: &str) {
        let b = &self.st.blind;
        let d = |n: i32| { let (y, m, d) = sky::ymd(n); format!("{y}-{:02}-{d:02}", m + 1) };
        let l = crate::when::local(crate::when::now(&self.st));
        println!(
            "{pre} t={} clock={}-{:02}-{:02} {:02}:{:02} stage={} hem={:.1} open={:.2} sel={} scroll={:.0} side={:.2} drag={} thread={} frames(bar,blind)={:?} took={:.1}ms slowest={:.1}ms",
            (self.t - self.t0).as_millis(), l.year, l.month + 1, l.day, l.hour, l.min,
            ["up", "ruler", "day", "week", "month"][b.stage], b.hem, b.open, d(b.sel), b.scroll, b.side, b.drag.is_some(), b.thread.held(), self.frames, self.last, self.worst
        );
    }
    fn picture(&mut self, name: &str) {
        let Some(mut s) = Canvas::new(self.w, self.h) else { return };
        desktop(&mut s);
        let (pp, id) = (tiny_skia::PixmapPaint::default(), tiny_skia::Transform::identity());
        if let Some(b) = &self.pm {
            s.draw_canvas(0, TOP as i32, b, &pp, id);
        }
        s.draw_canvas(0, 0, &self.bar_pm, &pp, id);
        if let Some(v) = &mut self.tip {
            // (Long there: its coming is not what is looked at.)
            let mut cx = Cx { st: &mut self.st, text: &mut self.text, out: &mut vec![], now: self.t, screen_w: self.w as f32, screen_h: self.h as f32 };
            for ms in [0, 600] {
                cx.now = self.t + Duration::from_millis(ms);
                let (w, h) = v.size(&mut cx);
                let Some(mut pm) = Canvas::new(w, h) else { return };
                v.draw(&mut cx, &mut pm);
                if ms > 0 {
                    s.draw_canvas(v.spec().margin.3, TOP as i32 + v.spec().margin.0, &pm, &pp, id);
                }
            }
        }
        save(&mut s, &format!("{}/{name}.png", self.dir));
    }
}

fn code(s: &str) -> Option<Key> {
    let mut k = Key::default();
    let mut s = s;
    while let Some((m, r)) = s.split_once('+').filter(|x| !x.1.is_empty()) {
        match m {
            "ctrl" => k.ctrl = true,
            "shift" => k.shift = true,
            "alt" => k.alt = true,
            _ => return None,
        }
        s = r;
    }
    const L: [u32; 26] = [30, 48, 46, 32, 18, 33, 34, 35, 23, 36, 37, 38, 50, 49, 24, 25, 16, 19, 31, 20, 22, 47, 17, 45, 21, 44];
    k.code = match s {
        "esc" => keys::ESC,
        "enter" => keys::ENTER,
        "space" => keys::SPACE,
        "tab" => keys::TAB,
        "left" => keys::LEFT,
        "right" => keys::RIGHT,
        "up" => keys::UP,
        "down" => keys::DOWN,
        "home" => keys::HOME,
        "end" => keys::END,
        "pageup" => keys::PAGEUP,
        "pagedown" => keys::PAGEDOWN,
        _ => {
            let c = s.chars().next()?;
            k.ch = Some(if k.shift { c.to_ascii_uppercase() } else { c });
            if c.is_ascii_lowercase() { L[(c as u8 - b'a') as usize] } else { 0x1_0000 | c as u32 }
        }
    };
    Some(k)
}

pub fn run(script: &str, dir: &str) -> i32 {
    let _ = std::fs::create_dir_all(dir);
    let Ok(text) = std::fs::read_to_string(script) else { eprintln!("no {script}"); return 1 };
    let mut p = Play::new(1920, 1080, dir);
    let (mut tint, mut own) = (0, false);
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let a: Vec<&str> = line.split_whitespace().collect();
        let n = |i: usize| a.get(i).and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
        println!("> {line}");
        match a[0] {
            // before anything else: a fresh one
            "screen" => { p = Play::new(n(1) as u32, n(2) as u32, dir); own = false; }
            "date" => {
                let d: Vec<i32> = a[1].split('-').filter_map(|s| s.parse().ok()).collect();
                let (hh, mm) = a.get(2).and_then(|s| s.split_once(':')).map_or((10, 30), |(h, m)| (h.parse().unwrap_or(0), m.parse().unwrap_or(0)));
                let at = crate::when::make(d[0], d[1] - 1, d[2], hh) + mm * 60;
                p.base = at - (p.t - p.t0).as_secs() as i64;
                p.st.fixed_now = Some(at);
                let own = own.then(|| (std::mem::take(&mut p.st.calendar.cals), std::mem::take(&mut p.st.calendar.events)));
                crate::calendar::demo(&mut p.st);
                if let Some((c, e)) = own { p.st.calendar.cals = c; p.st.calendar.events = e; }
                crate::weather::demo(&mut p.st);
                p.all = true;
            }
            "ics" => {
                if !std::mem::replace(&mut own, true) { p.st.calendar.cals.clear(); p.st.calendar.events.clear(); }
                let Ok(t) = std::fs::read_to_string(a[1]) else { eprintln!("no {}", a[1]); return 1 };
                crate::calendar::put(&mut p.st, a.get(2).unwrap_or(&"Mine"), &t, tint);
                tint += 5;
                p.all = true;
            }
            "nocal" => { own = true; p.st.calendar.cals.clear(); p.st.calendar.events.clear(); p.all = true; }
            "stale" => { for c in p.st.calendar.cals.iter_mut() { c.good = 1; c.misses = 99; } p.all = true; }
            "wx" => {
                let w = &mut p.st.weather;
                match a[1] {
                    "none" => { w.hourly.clear(); w.daily.clear(); w.status = crate::weather::Status::Loading }
                    "failed" => { w.hourly.clear(); w.daily.clear(); w.status = crate::weather::Status::Failed }
                    // wx <code> [rain%]: all of it like that
                    c => {
                        let c = c.parse().unwrap_or(0);
                        for h in w.hourly.iter_mut() { h.code = c; h.rain = n(2) as f64; }
                        for d in w.daily.iter_mut() { d.code = c; }
                        w.now_code = c;
                    }
                }
                p.all = true;
            }
            "timer" => { if a.get(1) == Some(&"none") { p.st.timer.current = None } else { crate::timer::demo(&mut p.st) } p.all = true; }
            "open" => p.toggle(a.get(1).and_then(|s| { let d: Vec<i32> = s.split('-').filter_map(|s| s.parse().ok()).collect(); (d.len() == 3).then(|| sky::civil(d[0], d[1] - 1, d[2])) })),
            "stage" => { let t = p.t; p.st.blind.set_stage(n(1) as usize, t); p.all = true; }
            "wait" => p.run(n(1) as u64),
            // the clock leaps (asleep, or just for midnight to come)
            "leap" => { p.base += n(1) as i64; p.run(16); }
            "key" => for s in &a[1..] { let Some(k) = code(s) else { println!("  ?key {s}"); continue }; p.key(&k); p.run(48); },
            // hold <key> <ms>: with the repeats the shell makes (600 ms, then 25 a second)
            "hold" => {
                let Some(k) = code(a[1]) else { continue };
                let end = p.t + Duration::from_millis(n(2) as u64);
                p.key(&k);
                let quiet = matches!(k.code, 1 | 28);
                let mut next = p.t + Duration::from_millis(600);
                while p.t < end {
                    p.run(8);
                    if !quiet && p.t >= next { p.key(&k); next += Duration::from_millis(40); }
                }
            }
            "move" => p.to(n(1), n(2)),
            // glide <x> <y> <ms>
            "glide" => {
                let (x0, y0, k) = (p.at.0, p.at.1, (n(3) / 16.0).max(1.0) as i32);
                for i in 1..=k { let f = i as f32 / k as f32; p.to(x0 + (n(1) - x0) * f, y0 + (n(2) - y0) * f); }
            }
            "down" => p.button(true, BTN_LEFT),
            "up" => p.button(false, BTN_LEFT),
            "click" => { p.to(n(1), n(2)); p.button(true, BTN_LEFT); p.run(48); p.button(false, BTN_LEFT); }
            "rclick" => { p.to(n(1), n(2)); p.button(true, 0x111); p.run(48); p.button(false, 0x111); }
            // scroll <dir> [events] [ms apart]: +1 is up; what a wheel or a touchpad sends
            "scroll" => for _ in 0..(n(2) as u32).max(1) {
                let (x, y) = p.at;
                if let Some(o) = p.over(x, y) { p.hear(o, Pointer::Scroll { x, y: if o { y } else { y - TOP }, dir: n(1) as i32 }); }
                p.run((n(3) as u64).max(16));
            },
            // pan <dx> <dy> [events] [ms apart]: two fingers, which come off at the end
            "pan" => {
                let (x, y) = p.at;
                let Some(o) = p.over(x, y) else { continue };
                let k = n(3).max(1.0);
                for _ in 0..k as u32 {
                    p.hear(o, Pointer::Pan { x, y: if o { y } else { y - TOP }, dx: n(1) / k, dy: n(2) / k, lift: false });
                    p.run((n(4) as u64).max(16));
                }
                p.hear(o, Pointer::Pan { x, y: if o { y } else { y - TOP }, dx: 0.0, dy: 0.0, lift: true });
            }
            // set <what> <value>: the bar's facts
            "set" => {
                let b = &mut p.st.bar;
                match a[1] {
                    "awake" => (b.awake, b.lid, b.plugged) = (n(2) > 0.0, n(2) > 1.0, n(2) > 1.0),
                    "battery" => b.battery = n(2),
                    "charging" => b.charging = n(2) > 0.0,
                    "left" => p.st.machine.battery_time = n(2) as f64,
                    "muted" => b.muted = n(2) > 0.0,
                    "wifi" => b.wifi = (n(2) > 0.0).then_some(n(2) as i32),
                    "privacy" => b.privacy = [n(2), n(3), n(4)].map(|v| v > 0.0),
                    "stick" => b.stick = n(2) as u8,
                    "still" => b.still = n(2) as u8,
                    "spaces" => b.ws = (1..=n(2) as i64).map(|i| crate::bar::Ws { id: i, name: i.to_string(), monitor: "DEMO".into(), urgent: false }).collect(),
                    "on" => b.active = vec![("DEMO".into(), n(2) as i64)],
                    // lamp <workspace> <dots> [done|waits|failed]
                    "lamp" => {
                        use crate::pilot::{Lamp, Light};
                        let light = match a.get(4) { Some(&"done") => Some(Light::Done), Some(&"waits") => Some(Light::Waiting), Some(&"failed") => Some(Light::Failed), _ => None };
                        b.lamps.push(Lamp { space: n(2) as i64, dots: n(3) as u8, light, window: "1".into() });
                    }
                    "beads" => b.beads = (0..6).map(|i| (i >= 6 - n(2) as usize).then_some((crate::theme::PINK, false))).collect(),
                    "gaps" => p.st.gaps_out = [n(2) as i32; 4],
                    _ => println!("  ?"),
                }
                p.all = true;
            }
            "tick" => { p.all = true; p.run(16); }
            "fetched" => { p.st.calendar.fetched += 60; p.all = true; p.run(16); }
            "trace" => p.trace = a.get(1) != Some(&"off"),
            "state" => p.state("  ="),
            "zero" => { p.frames = [0; 2]; p.worst = 0.0; }
            "shot" => p.picture(a[1]),
            // film <name> <frames> <ms apart>
            "film" => for i in 0..n(2) as u32 { p.picture(&format!("{}_{i:03}", a[1])); p.run(n(3) as u64); },
            _ => println!("  ?"),
        }
    }
    p.state("end");
    0
}
