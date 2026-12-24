// What the timer's window shows and does, apart from being one: the
// hourglass, the time left in LEDs, and under it a timer to set or the
// rounds of focus. Small, only the glass and the time.
use super::glass::{self, Sand};
use crate::gfx::Canvas;
use crate::theme::*;
use crate::timer::{self, Kept, Kind};
use crate::ui::draw::{dots, Rgba};
use crate::ui::text::{Style, Text};
use crate::ui::{rrect, rrect_border, Hit};
use crate::view::{keys, Key};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tab {
    Timer,
    Focus,
}

/// What is left to the window.
#[derive(Clone, PartialEq, Debug)]
pub enum Do {
    /// `dotshell msg timer` this.
    Say(String),
    Small,
    Large,
}

pub const SMALL: (u32, u32) = (212, 72);
/// Turning the glass over takes this long.
const TURN: u64 = 620;
const CHIPS: [i64; 8] = [1, 3, 5, 10, 15, 30, 45, 60];
/// The column everything but the glass is in.
const COL: f32 = 376.0;

pub struct Face {
    pub small: bool,
    pub kept: Kept,
    pub tab: Tab,
    /// The length written, as it is typed ("25", "1:30"); and its name.
    pub typed: String,
    pub label: String,
    /// What stands there is gone with the first figure typed.
    fresh: bool,
    /// It ran out while the window was open: the sand stays down, lit.
    pub over: Option<(String, Rgba)>,
    turned: Option<Instant>,
    pub at: Option<(f32, f32)>,
    pub hits: Vec<Hit>,
    pub out: Vec<Do>,
}

/// "24:59", "1:04:59".
pub fn clock(secs: i64) -> String {
    let (h, m, s) = (secs / 3600, secs % 3600 / 60, secs % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m:02}:{s:02}") }
}

fn time(t: i64) -> String {
    let m = crate::when::local(t);
    let h = if CLOCK24 { m.hour } else if m.hour % 12 == 0 { 12 } else { m.hour % 12 };
    format!("{h}:{:02}", m.min)
}

/// How wide such a clock is, in LEDs.
fn columns(s: &str) -> usize {
    s.chars().map(|c| if c == ':' { 1 } else { 5 }).sum::<usize>() + s.chars().count().saturating_sub(1) * 2
}

/// Digits in LEDs `pitch` apart, their middle at `cx`.
fn digits(cv: &mut Canvas, cx: f32, y: f32, pitch: f32, s: &str, c: Rgba, glow: f32) {
    let led = (pitch * 0.76).round().max(2.0);
    let mut x = (cx - (columns(s) as f32 * pitch - (pitch - led)) / 2.0).round();
    let mut lit = vec![];
    for ch in s.chars() {
        if ch == ':' {
            lit.extend([(x, y + 2.0 * pitch), (x, y + 4.0 * pitch)]);
            x += 3.0 * pitch;
            continue;
        }
        for (j, row) in crate::art::small_glyph(ch).iter().enumerate() {
            lit.extend(row.chars().enumerate().filter(|c| c.1 == '#').map(|(i, _)| (x + i as f32 * pitch, y + j as f32 * pitch)));
        }
        x += 7.0 * pitch;
    }
    dots(cv, &lit, led, c, glow, 1);
}

impl Face {
    pub fn new(kept: Kept, small: bool) -> Face {
        let tab = match kept.current.as_ref().map(|t| t.kind) {
            Some(Kind::Plain) | None => Tab::Timer,
            Some(_) => Tab::Focus,
        };
        Face { small, kept, tab, typed: "5".into(), label: String::new(), fresh: true, over: None, turned: None, at: None, hits: vec![], out: vec![] }
    }

    /// The shell has it otherwise now.
    pub fn changed(&mut self, kept: Kept, wall: f64, now: Instant) {
        let was = std::mem::replace(&mut self.kept, kept);
        let same = |a: &timer::Timer, b: &timer::Timer| a.kind == b.kind && (a.start == b.start || a.paused.is_some());
        match (&was.current, &self.kept.current) {
            (_, Some(t)) if !was.current.as_ref().is_some_and(|w| same(w, t)) => {
                self.turned = Some(now);
                self.over = None;
                self.tab = if t.kind == Kind::Plain { Tab::Timer } else { Tab::Focus };
            }
            (Some(t), None) if t.paused.is_none() && wall + 0.5 >= t.end as f64 => self.over = Some((t.name(), t.color())),
            _ => {}
        }
    }

    /// What is set, in seconds.
    pub fn length(&self) -> i64 {
        match self.tab {
            Tab::Timer => timer::parse_duration(self.typed.trim_end_matches(':')).unwrap_or(0),
            Tab::Focus => self.kept.plan.focus * 60,
        }
    }

    fn turning(&self, now: Instant) -> f32 {
        let Some(t) = self.turned else { return 0.0 };
        let p = crate::ui::anim::t(t, now, TURN);
        if p >= 1.0 { 0.0 } else { (p * p * (3.0 - 2.0 * p)).max(0.001) }
    }

    /// The glass now (`wall`: seconds since the epoch).
    fn sand(&self, s: glass::Size, wall: f64, now: Instant) -> Sand {
        let n = s.grains();
        let turn = self.turning(now);
        let Some(t) = &self.kept.current else {
            // Ready to be turned over; what ran out is still lit.
            let color = self.over.as_ref().map_or(SURFACE2, |o| o.1);
            return Sand { down: n, falling: None, turn: 0.0, color };
        };
        if turn > 0.0 {
            return Sand { down: n, falling: None, turn, color: t.color() };
        }
        let down = n - t.lit(wall as i64, n);
        match t.paused {
            Some(_) => Sand { down, falling: None, turn: 0.0, color: OVERLAY1 },
            None => Sand { down, falling: Some(wall.fract() as f32).map(|k| k * k), turn: 0.0, color: t.color() },
        }
    }

    /// When it looks different by itself (None: not until something happens).
    pub fn next(&self, wall: f64, now: Instant, front: bool) -> Option<Duration> {
        if self.turning(now) > 0.0 {
            return Some(Duration::from_millis(16));
        }
        self.kept.current.as_ref().filter(|t| t.paused.is_none())?;
        let to_second = 1.0 - wall.fract();
        // The grain is seen to fall while somebody looks; else it blinks by.
        let step = if front && !self.small { 0.07 } else { 1.0 };
        Some(Duration::from_secs_f64(to_second.min(step).max(0.01) + 0.002))
    }

    // ---- doing ------------------------------------------------------------------

    pub fn hit_at(&self, x: f32, y: f32) -> Option<&Hit> {
        self.hits.iter().rev().find(|h| h.contains(x, y))
    }

    fn say(&mut self, s: impl Into<String>) {
        self.out.push(Do::Say(s.into()));
    }

    pub fn start(&mut self) {
        match self.tab {
            Tab::Focus => self.say("pomodoro"),
            Tab::Timer => {
                let secs = self.length();
                if secs > 0 {
                    // (The length first: a name may be a number.)
                    self.say(format!("{secs}s {}", self.label.trim()));
                }
            }
        }
    }

    /// So many minutes more or less of what is set.
    pub fn turn(&mut self, id: &str, by: i64) {
        if self.kept.current.is_some() {
            return;
        }
        if let Some(part) = id.strip_prefix("plan:").map(|p| p.trim_end_matches(['+', '-'])) {
            let p = &self.kept.plan;
            let (was, step) = match part {
                "focus" => (p.focus, 5),
                "break" => (p.rest, 1),
                "long" => (p.long, 5),
                _ => (p.every, 1),
            };
            // (To the next five: 25, 30; and one by one under that.)
            let step = if was + by.signum() * step < step { 1 } else { step };
            let to = if by > 0 { (was / step + 1) * step } else { (was - 1) / step * step };
            return self.say(format!("plan {part} {}", to.max(1)));
        }
        if id == "time" || id == "glass" {
            match self.tab {
                Tab::Focus => self.turn("plan:focus", by),
                Tab::Timer => {
                    let m = self.length() / 60;
                    self.typed = (m + by).clamp(1, 1440).to_string();
                    self.fresh = true;
                    self.over = None;
                }
            }
        }
    }

    pub fn click(&mut self, id: &str) {
        match id {
            "start" => self.start(),
            "pause" => self.say("toggle"),
            "stop" => self.say("stop"),
            "add" => self.say("add 5m"),
            "skip" => self.say("skip"),
            "small" => self.out.push(Do::Small),
            "large" => self.out.push(Do::Large),
            "sound" => self.say(if self.kept.sound { "sound off" } else { "sound on" }),
            "quiet" => self.say(if self.kept.plan.quiet { "quiet off" } else { "quiet on" }),
            "tab:timer" if self.kept.current.is_none() => (self.tab, self.over) = (Tab::Timer, None),
            "tab:focus" if self.kept.current.is_none() => (self.tab, self.over) = (Tab::Focus, None),
            _ => {
                if let Some(m) = id.strip_prefix("chip:") {
                    (self.typed, self.fresh, self.over) = (m.into(), true, None);
                } else if id.starts_with("plan:") {
                    self.turn(id, if id.ends_with('+') { 1 } else { -1 });
                }
            }
        }
    }

    pub fn key(&mut self, k: &Key) {
        if k.ctrl || k.alt || k.logo {
            return;
        }
        let running = self.kept.current.is_some();
        match k.code {
            keys::ENTER | keys::KPENTER if !running => return self.start(),
            keys::ENTER | keys::KPENTER => return self.say("toggle"),
            keys::TAB if !running => {
                return self.click(if self.tab == Tab::Timer { "tab:focus" } else { "tab:timer" });
            }
            keys::UP => return self.turn("time", 1),
            keys::DOWN => return self.turn("time", -1),
            _ => {}
        }
        if running {
            match k.ch {
                Some(' ') => self.say("toggle"),
                Some('+') => self.say("add 5m"),
                _ => {}
            }
            return;
        }
        if self.tab == Tab::Focus {
            if k.ch == Some(' ') {
                self.start();
            }
            return;
        }
        self.over = None;
        match k.ch {
            _ if k.code == keys::BACKSPACE => {
                if self.label.pop().is_none() {
                    self.typed.pop();
                    self.fresh = false;
                }
            }
            // Figures are the length, until it has a name.
            Some(c) if self.label.is_empty() && (c.is_ascii_digit() || c == ':') => {
                if c != ':' && std::mem::take(&mut self.fresh) {
                    self.typed.clear();
                }
                self.fresh = false;
                if self.typed.len() >= 5 || c == ':' && (self.typed.is_empty() || self.typed.contains(':')) {
                    return;
                }
                self.typed.push(c);
            }
            Some(' ') if self.label.is_empty() => self.start(),
            Some(c) if self.label.chars().count() < 32 => self.label.push(c),
            _ => {}
        }
    }
}

// ---- drawing --------------------------------------------------------------------

impl Face {
    pub fn draw(&mut self, cv: &mut Canvas, text: &mut Text, wall: f64, now: Instant) {
        self.hits.clear();
        cv.fill(BASE);
        if self.small { self.draw_small(cv, wall, now) } else { self.draw_large(cv, text, wall, now) }
    }

    fn over(&self, x: f32, y: f32, w: f32, h: f32) -> bool {
        self.at.is_some_and(|(px, py)| px >= x && px < x + w && py >= y && py < y + h)
    }

    fn hit(&mut self, id: &str, x: f32, y: f32, w: f32, h: f32) {
        self.hits.push(Hit { id: id.into(), x, y, w, h });
    }

    /// The time shown, and its colour.
    fn shown(&self, wall: f64) -> (String, Rgba) {
        match &self.kept.current {
            Some(t) => (clock(t.left(wall as i64)), if t.paused.is_some() { OVERLAY1 } else { t.color() }),
            None if self.over.is_some() => (clock(0), self.over.as_ref().map_or(TEXT, |o| o.1)),
            None => (clock(self.length()), if self.length() > 0 { TEXT } else { OVERLAY0 }),
        }
    }

    fn draw_small(&mut self, cv: &mut Canvas, wall: f64, now: Instant) {
        let (w, h) = (cv.width() as f32, cv.height() as f32);
        // (Anywhere else it is taken hold of.)
        self.hit("move", 0.0, 0.0, w, h);
        glass::draw(cv, 32.0, h / 2.0, 4.0, glass::TINY, &self.sand(glass::TINY, wall, now));
        let (s, c) = self.shown(wall);
        let pitch = if s.len() > 5 { 3.0 } else { 4.0 };
        digits(cv, 112.0, ((h - 7.0 * pitch) / 2.0).round(), pitch, &s, c, 3.0);
        let paused = self.kept.current.as_ref().is_some_and(|t| t.paused.is_some());
        let first = if self.kept.current.is_none() { ("start", GO) } else if paused { ("pause", GO) } else { ("pause", PAUSE) };
        for (k, (id, icon)) in [first, ("large", GROW)].into_iter().enumerate() {
            let (x, y) = (w - 38.0, 5.0 + k as f32 * 31.0);
            let over = self.over(x, y, 32.0, 31.0);
            icon_at(cv, x + 16.0, y + 15.5, icon, 3.0, if over { TEXT } else { OVERLAY1 });
            self.hit(id, x, y, 32.0, 31.0);
        }
    }

    fn draw_large(&mut self, cv: &mut Canvas, text: &mut Text, wall: f64, now: Instant) {
        let (w, h) = (cv.width() as f32, cv.height() as f32);
        // Everything under the glass, from the digits to the switches.
        const BLOCK: f32 = 300.0;
        let beside = w >= 760.0 && w > h * 1.1;
        let head = if beside { 84.0 } else { 64.0 };
        let (room_w, room_h) = if beside { (w - COL - 200.0, h - 96.0) } else { (w - 48.0, h - head - BLOCK - 40.0) };
        let g = glass::BIG;
        let pitch = (room_h / g.rows() as f32).min(room_w / g.cols() as f32).floor().min(if beside { 22.0 } else { 15.0 });
        let glass = pitch >= 5.0;
        let gh = if glass { g.rows() as f32 * pitch } else { 0.0 };
        let all = head + BLOCK + if beside || !glass { 0.0 } else { gh + 28.0 };
        let top = ((h - all) / 2.0).max(12.0).round();
        // (Side by side they stay together, in the middle.)
        let gw = g.cols() as f32 * pitch;
        let apart = (w * 0.08).clamp(48.0, 140.0);
        let left = ((w - gw - apart - COL) / 2.0).round();
        let cx = if beside { left + gw + apart + COL / 2.0 } else { (w / 2.0).round() };

        self.tabs(cv, text, cx, top);
        // To the tiny one that floats.
        let (bx, by) = (w - 48.0, 12.0);
        let over = self.over(bx, by, 36.0, 36.0);
        if over {
            rrect(cv, bx, by, 36.0, 36.0, 8.0, SURFACE0);
        }
        icon_at(cv, bx + 18.0, by + 18.0, SHRINK, 2.0, if over { TEXT } else { SUBTEXT0 });
        self.hit("small", bx, by, 36.0, 36.0);

        let mut y = top + head;
        if glass {
            let (gx, gy) = if beside { ((left + gw / 2.0).round(), (h / 2.0).round()) } else { (cx, (y + gh / 2.0).round()) };
            glass::draw(cv, gx, gy, pitch, g, &self.sand(g, wall, now));
            self.hit("glass", gx - g.cols() as f32 * pitch / 2.0, gy - gh / 2.0, g.cols() as f32 * pitch, gh);
            if !beside {
                y += gh + 28.0;
            }
        }
        self.block(cv, text, cx, y, wall);
    }

    fn tabs(&mut self, cv: &mut Canvas, text: &mut Text, cx: f32, y: f32) {
        let (tw, th) = (112.0, 36.0);
        let running = self.kept.current.is_some();
        rrect(cv, cx - tw - 4.0, y, 2.0 * tw + 8.0, th + 8.0, 10.0, MANTLE);
        for (k, (tab, name, id)) in [(Tab::Timer, "Timer", "tab:timer"), (Tab::Focus, "Focus", "tab:focus")].into_iter().enumerate() {
            let x = cx - tw + k as f32 * tw;
            let on = self.tab == tab;
            if on {
                rrect(cv, x, y + 4.0, tw, th, 8.0, SURFACE0);
            }
            let over = !running && self.over(x, y + 4.0, tw, th);
            let c = if on { TEXT } else if running { OVERLAY0 } else if over { SUBTEXT1 } else { SUBTEXT0 };
            middle(cv, text, x + tw / 2.0, y + 4.0 + th / 2.0, name, 14.0, c);
            if !running && !on {
                self.hit(id, x, y + 4.0, tw, th);
            }
        }
    }

    fn block(&mut self, cv: &mut Canvas, text: &mut Text, cx: f32, y: f32, wall: f64) {
        let (s, c) = self.shown(wall);
        let pitch = if s.len() > 5 { 7.0 } else { 9.0 };
        digits(cv, cx, y + (63.0 - 7.0 * pitch) / 2.0, pitch, &s, c, 4.0);
        self.hit("time", cx - COL / 2.0, y - 6.0, COL, 72.0);
        let y = y + 82.0;
        let current = self.kept.current.clone();
        let blank = self.label.is_empty();
        let (line, c) = match (&current, self.tab) {
            (Some(t), _) if t.paused.is_some() => (format!("{} · paused", t.name()), SUBTEXT0),
            (Some(t), _) => (format!("{} · ends {}", t.name(), time(t.end)), SUBTEXT1),
            (None, _) if self.over.is_some() => (format!("{} is done", self.over.as_ref().map_or("", |o| &o.0)), TEXT),
            (None, Tab::Timer) if blank => ("Type a length, then a name".into(), OVERLAY1),
            (None, Tab::Timer) => (self.label.clone(), TEXT),
            (None, Tab::Focus) => match self.kept.today(wall as i64) {
                0 => ("No rounds yet today".into(), OVERLAY1),
                1 => ("1 round today".into(), SUBTEXT1),
                n => (format!("{n} rounds today"), SUBTEXT1),
            },
        };
        let lw = middle(cv, text, cx, y + 10.0, &line, 15.0, c);
        if current.is_none() && self.tab == Tab::Timer && !blank && self.over.is_none() {
            rrect(cv, cx + lw / 2.0 + 2.0, y + 1.0, 2.0, 18.0, 1.0, PEACH);
        }
        let y = y + 38.0;
        match (&current, self.tab) {
            (Some(t), Tab::Focus) => self.rounds(cv, cx, y + 20.0, t),
            (Some(_), _) => {}
            (None, Tab::Timer) => self.chips(cv, text, cx, y),
            (None, Tab::Focus) => self.plan(cv, text, cx, y),
        }
        let y = y + 64.0;
        match &current {
            None => {
                let name = if self.tab == Tab::Focus { "Start focusing" } else { "Start" };
                let c = if self.tab == Tab::Focus { RED } else { PEACH };
                if self.length() > 0 {
                    self.button(cv, text, "start", cx - 92.0, y, 184.0, name, c, true);
                }
            }
            Some(t) => {
                let go = if t.paused.is_some() { "Resume" } else { "Pause" };
                let (id, more) = if t.kind == Kind::Plain { ("add", "+5 min") } else { ("skip", "Skip") };
                self.button(cv, text, "pause", cx - 184.0, y, 116.0, go, t.color(), true);
                self.button(cv, text, id, cx - 58.0, y, 116.0, more, SUBTEXT1, false);
                self.button(cv, text, "stop", cx + 68.0, y, 116.0, "Stop", SUBTEXT1, false);
            }
        }
        let y = y + 68.0;
        if self.tab == Tab::Focus {
            self.switch(cv, text, "sound", cx - 184.0, y, 140.0, "Sound", self.kept.sound);
            self.switch(cv, text, "quiet", cx - 4.0, y, 188.0, "Hold notifications", self.kept.plan.quiet);
        } else {
            self.switch(cv, text, "sound", cx - 70.0, y, 140.0, "Sound", self.kept.sound);
        }
    }

    fn chips(&mut self, cv: &mut Canvas, text: &mut Text, cx: f32, y: f32) {
        let (cw, gap) = (40.0, 7.0);
        let x0 = cx - (CHIPS.len() as f32 * (cw + gap) - gap) / 2.0;
        for (k, m) in CHIPS.iter().enumerate() {
            let x = x0 + k as f32 * (cw + gap);
            let on = self.length() == m * 60;
            let over = self.over(x, y, cw, 36.0);
            rrect(cv, x, y, cw, 36.0, 9.0, if on { PEACH.a(0.18) } else if over { SURFACE0 } else { MANTLE });
            middle(cv, text, x + cw / 2.0, y + 18.0, &m.to_string(), 14.0, if on { PEACH } else { SUBTEXT1 });
            self.hit(&format!("chip:{m}"), x, y, cw, 36.0);
        }
    }

    /// The rounds' lengths, each with less and more.
    fn plan(&mut self, cv: &mut Canvas, text: &mut Text, cx: f32, y: f32) {
        let p = self.kept.plan.clone();
        let (cw, gap) = (88.0, 8.0);
        let x0 = cx - (4.0 * (cw + gap) - gap) / 2.0;
        for (k, (id, name, n)) in [("focus", "Focus", p.focus), ("break", "Break", p.rest), ("long", "Long break", p.long), ("every", "After rounds", p.every)].into_iter().enumerate() {
            let x = x0 + k as f32 * (cw + gap);
            rrect(cv, x, y, cw, 32.0, 9.0, MANTLE);
            middle(cv, text, x + cw / 2.0, y + 16.0, &n.to_string(), 15.0, TEXT);
            middle(cv, text, x + cw / 2.0, y + 42.0, name, 12.0, SUBTEXT0);
            for (sign, bx) in [("-", x), ("+", x + cw - 28.0)] {
                let over = self.over(bx, y, 28.0, 32.0);
                if over {
                    rrect(cv, bx, y, 28.0, 32.0, 9.0, SURFACE0);
                }
                middle(cv, text, bx + 14.0, y + 16.0, if sign == "-" { "−" } else { "+" }, 16.0, if over { TEXT } else { OVERLAY1 });
                self.hit(&format!("plan:{id}{sign}"), bx, y, 28.0, 32.0);
            }
        }
    }

    /// The rounds until the long break: those done, and this one.
    fn rounds(&mut self, cv: &mut Canvas, cx: f32, y: f32, t: &timer::Timer) {
        let every = self.kept.plan.every.max(1) as u32;
        let (n, on) = match t.kind {
            Kind::Focus(n) => ((n - 1) % every, true),
            Kind::Break(n) | Kind::Long(n) => ((n - 1) % every + 1, false),
            Kind::Plain => return,
        };
        let x0 = cx - (every as f32 * 20.0 - 10.0) / 2.0;
        for k in 0..every {
            let at = [((x0 + k as f32 * 20.0).round(), y - 5.0)];
            let (c, glow) = if k < n { (RED, 0.0) } else if k == n && on { (RED, 6.0) } else { (SURFACE2, 0.0) };
            dots(cv, &at, 10.0, c, glow, 2);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn button(&mut self, cv: &mut Canvas, text: &mut Text, id: &str, x: f32, y: f32, w: f32, name: &str, c: Rgba, first: bool) {
        let over = self.over(x, y, w, 44.0);
        rrect(cv, x, y, w, 44.0, 11.0, if first { c.a(if over { 0.32 } else { 0.2 }) } else if over { SURFACE0 } else { MANTLE });
        if first {
            rrect_border(cv, x, y, w, 44.0, 11.0, c.a(0.5));
        }
        middle(cv, text, x + w / 2.0, y + 22.0, name, 15.0, if first { TEXT } else { SUBTEXT1 });
        self.hit(id, x, y, w, 44.0);
    }

    #[allow(clippy::too_many_arguments)]
    fn switch(&mut self, cv: &mut Canvas, text: &mut Text, id: &str, x: f32, y: f32, w: f32, name: &str, on: bool) {
        let over = self.over(x, y, w, 32.0);
        let (_, th) = text.measure(name, Style::new(13.0, TEXT), None);
        text.draw(cv, x, (y + 16.0 - th / 2.0).round(), name, Style::new(13.0, if over { TEXT } else { SUBTEXT1 }), None);
        let sx = x + w - 36.0;
        rrect(cv, sx, y + 6.0, 36.0, 20.0, 10.0, if on { GREEN.a(0.35) } else { SURFACE0 });
        let k = if on { sx + 18.0 } else { sx + 2.0 };
        dots(cv, &[(k, y + 8.0)], 16.0, if on { GREEN } else { OVERLAY1 }, 0.0, 0);
        self.hit(id, x, y, w, 32.0);
    }
}

/// Words with their middle at (cx, cy); how wide they are.
fn middle(cv: &mut Canvas, text: &mut Text, cx: f32, cy: f32, s: &str, size: f32, c: Rgba) -> f32 {
    let st = Style::new(size, c);
    let (w, h) = text.measure(s, st, None);
    text.draw(cv, (cx - w / 2.0).round(), (cy - h / 2.0).round(), s, st, None);
    w
}

const PAUSE: &[&str] = &["##.##", "##.##", "##.##", "##.##", "##.##"];
const GO: &[&str] = &["#....", "###..", "#####", "###..", "#...."];
const GROW: &[&str] = &["..###", "....#", "#...#", "#....", "###.."];
const SHRINK: &[&str] = &["#######", "#.....#", "#.....#", "#..####", "#..####", "#######"];

fn icon_at(cv: &mut Canvas, cx: f32, cy: f32, rows: &[&str], dot: f32, c: Rgba) {
    let (w, h) = (rows[0].len() as f32 * (dot + 1.0) - 1.0, rows.len() as f32 * (dot + 1.0) - 1.0);
    crate::ui::dots::icon_slots(cv, (cx - w / 2.0).round(), (cy - h / 2.0).round(), rows, dot, 1.0, c, 0.0, &[]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timer::Timer;

    const NOW: i64 = 1_766_600_000;

    fn kept(current: Option<Timer>) -> Kept {
        let mut k = Kept::default();
        (k.current, k.sound) = (current, true);
        k
    }
    fn timer(kind: Kind, label: &str, gone: i64, total: i64) -> Timer {
        Timer { start: NOW - gone, end: NOW - gone + total, label: label.into(), kind, paused: None }
    }
    fn typed(f: &mut Face, s: &str) {
        for c in s.chars() {
            f.key(&Key { code: 0, ch: Some(c), ctrl: false, shift: false, alt: false, logo: false });
        }
    }
    fn enter(f: &mut Face) -> Vec<Do> {
        f.key(&Key { code: keys::ENTER, ch: None, ctrl: false, shift: false, alt: false, logo: false });
        std::mem::take(&mut f.out)
    }
    fn say(s: &str) -> Vec<Do> {
        vec![Do::Say(s.into())]
    }

    #[test]
    fn a_length_and_a_name_are_typed() {
        let mut f = Face::new(kept(None), false);
        typed(&mut f, "12");
        assert_eq!(f.length(), 720);
        typed(&mut f, "green tea");
        assert_eq!(enter(&mut f), say("720s green tea"));
        assert_eq!(timer::parse_command("timer 720s green tea"), Some(timer::Cmd::Start(720, "green tea".into())));
        let mut f = Face::new(kept(None), false);
        typed(&mut f, "1:3");
        assert_eq!(f.length(), 63);
        typed(&mut f, "0 ");
        assert_eq!(std::mem::take(&mut f.out), say("90s "));
        // A figure after a chip begins anew.
        f.click("chip:45");
        assert_eq!(f.length(), 2700);
        typed(&mut f, "7");
        assert_eq!(f.length(), 420);
        f.turn("time", 1);
        assert_eq!(f.length(), 480);
        f.typed.clear();
        assert!(enter(&mut f).is_empty(), "nothing is no length");
    }

    #[test]
    fn the_rounds_lengths_go_by_fives() {
        let mut f = Face::new(kept(None), false);
        f.click("tab:focus");
        let go = |f: &mut Face, id: &str| {
            f.click(id);
            f.out.pop()
        };
        assert_eq!(go(&mut f, "plan:focus+"), Some(Do::Say("plan focus 30".into())));
        assert_eq!(go(&mut f, "plan:focus-"), Some(Do::Say("plan focus 20".into())));
        assert_eq!(go(&mut f, "plan:break-"), Some(Do::Say("plan break 4".into())));
        f.kept.plan.focus = 5;
        assert_eq!(go(&mut f, "plan:focus-"), Some(Do::Say("plan focus 4".into())));
        f.kept.plan.focus = 1;
        assert_eq!(go(&mut f, "plan:focus-"), Some(Do::Say("plan focus 1".into())));
        assert_eq!(enter(&mut f), say("pomodoro"));
    }

    #[test]
    fn the_glass_is_turned_over_once_for_each() {
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let mut f = Face::new(kept(None), false);
        assert_eq!(f.next(NOW as f64, t0, true), None, "it sleeps without a timer");
        let tea = timer(Kind::Plain, "tea", 0, 60);
        f.changed(kept(Some(tea.clone())), NOW as f64, t0);
        assert!(f.turning(ms(300)) > 0.0 && f.turning(ms(700)) == 0.0);
        // More time, or a pause, is the same timer.
        let more = Timer { end: tea.end + 300, ..tea.clone() };
        f.changed(kept(Some(more.clone())), NOW as f64, ms(1000));
        assert_eq!(f.turning(ms(1100)), 0.0);
        let held = Timer { paused: Some(200), ..more.clone() };
        f.changed(kept(Some(held)), NOW as f64, ms(1200));
        assert_eq!((f.turning(ms(1300)), f.next(NOW as f64, ms(1300), true)), (0.0, None));
        // It ran out, or was stopped.
        f.changed(kept(Some(more.clone())), NOW as f64, ms(1400));
        f.changed(kept(None), more.end as f64, ms(1500));
        assert_eq!(f.over.as_ref().map(|o| o.0.as_str()), Some("tea"));
        f.changed(kept(Some(tea.clone())), NOW as f64, ms(1600));
        f.changed(kept(None), NOW as f64 + 5.0, ms(1700));
        assert_eq!(f.over, None);
    }

    /// (See ape.rs.)
    #[test]
    fn whatever_is_pressed_it_goes_on() {
        use crate::ape::{key, many, Dice};
        for seed in many() {
            let mut dice = Dice::new(seed);
            let mut now = Instant::now();
            let some = |dice: &mut Dice| kept((dice.of(3) > 0).then(|| timer(if dice.of(2) == 0 { Kind::Plain } else { Kind::Focus(1) }, "tea", dice.of(4000) as i64 - 200, 1 + dice.of(3600) as i64)));
            let mut f = Face::new(some(&mut dice), dice.of(3) == 0);
            let mut text = Text::default();
            for _ in 0..80 {
                now += Duration::from_millis(dice.of(900) as u64);
                let id = f.hits.get(dice.of(f.hits.len().max(1))).map(|h| h.id.clone()).unwrap_or_default();
                match dice.of(8) {
                    0..=1 => f.click(&id),
                    2 => f.turn(&id, dice.of(9) as i64 - 4),
                    3 => {
                        let k = some(&mut dice);
                        f.changed(k, NOW as f64 + dice.of(9000) as f64, now);
                    }
                    4 => f.small = !f.small,
                    5 => f.at = (dice.of(2) == 0).then(|| (dice.part() * 460.0, dice.part() * 720.0)),
                    _ => f.key(&key(&mut dice)),
                }
                let (w, h) = *dice.one(&[(460, 720), (260, 300), (200, 90), (1900, 1000), (1, 1)]);
                f.draw(&mut Canvas::Cpu(tiny_skia::Pixmap::new(w, h).unwrap()), &mut text, NOW as f64 + dice.of(9000) as f64, now);
                f.next(NOW as f64, now, true);
            }
        }
    }

    /// Everything that can be clicked lies in the window, at any size.
    #[test]
    fn it_fits_the_window_it_gets() {
        let mut text = Text::default();
        for (w, h) in [(420, 420), (460, 720), (960, 540), (1880, 1000), (620, 1000)] {
            for (tab, t) in [(Tab::Timer, None), (Tab::Focus, None), (Tab::Timer, Some(timer(Kind::Plain, "tea", 60, 5000))), (Tab::Focus, Some(timer(Kind::Focus(2), "", 60, 1500)))] {
                let mut f = Face::new(kept(t), false);
                f.tab = tab;
                let mut cv = Canvas::new(w, h).unwrap();
                f.draw(&mut cv, &mut text, NOW as f64, Instant::now());
                for b in &f.hits {
                    assert!(b.x >= 0.0 && b.y >= 0.0 && b.x + b.w <= w as f32 && b.y + b.h <= h as f32, "{w}x{h}: {} {} {}", b.id, b.x, b.y);
                }
            }
        }
    }

    /// DOTSHELL_LOOK=<dir>: how it looks.
    #[test]
    fn a_look_at_the_timer() {
        let Some(dir) = std::env::var_os("DOTSHELL_LOOK").map(std::path::PathBuf::from) else { return };
        let mut text = Text::default();
        let mut shot = |f: &mut Face, (w, h): (u32, u32), wall: f64, now: Instant, name: &str| {
            let mut cv = Canvas::new(w, h).unwrap();
            f.draw(&mut cv, &mut text, wall, now);
            cv.pixmap().unwrap().save_png(dir.join(format!("timer-{name}.png"))).unwrap();
        };
        let t0 = Instant::now();
        let big = (460, 720);
        let mut f = Face::new(kept(None), false);
        typed(&mut f, "25");
        shot(&mut f, big, NOW as f64, t0, "set");
        let mut f = Face::new(kept(Some(timer(Kind::Plain, "Green tea", 500, 1500))), false);
        shot(&mut f, big, NOW as f64 + 0.7, t0, "runs");
        shot(&mut f, (940, 1000), NOW as f64 + 0.7, t0, "half");
        shot(&mut f, (1880, 1000), NOW as f64 + 0.5, t0, "wide");
        let mut f = Face::new(kept(None), false);
        f.tab = Tab::Focus;
        shot(&mut f, big, NOW as f64, t0, "focus");
        f.changed(kept(Some(timer(Kind::Focus(3), "", 0, 1500))), NOW as f64, t0);
        shot(&mut f, big, NOW as f64, t0 + Duration::from_millis(230), "turning");
        f.changed(kept(Some(timer(Kind::Focus(3), "", 900, 1500))), NOW as f64, t0);
        shot(&mut f, big, NOW as f64 + 0.4, t0 + Duration::from_secs(9), "focusing");
        for (t, name) in [(Some(timer(Kind::Focus(3), "", 700, 1500)), "small"), (Some(timer(Kind::Break(3), "", 200, 300)), "small-break"), (None, "small-none")] {
            let mut f = Face::new(kept(t), true);
            f.at = Some((200.0, 20.0));
            shot(&mut f, SMALL, NOW as f64 + 0.5, t0, name);
        }
    }
}
