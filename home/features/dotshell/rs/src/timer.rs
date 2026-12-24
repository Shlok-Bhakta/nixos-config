// Timers: one at a time, either a plain countdown or pomodoro rounds (25
// minutes on, 5 off, until stopped). Nothing runs for a timer. The clock's
// check every couple of seconds looks at it, and the bar redraws only when a
// dot drains or the minute changes. A one-shot wakes the shell at the exact
// end. The end time is kept in $XDG_RUNTIME_DIR, so a restarted shell picks
// the timer up again.
use crate::app::App;
use crate::state::State;
use crate::theme::*;
use crate::ui::draw::Rgba;
use smithay_client_toolkit::reexports::calloop::timer::{TimeoutAction, Timer as Wake};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Plain,
    /// Pomodoro, with the round number.
    Focus(u32),
    Break(u32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Timer {
    /// Seconds since the epoch.
    pub start: i64,
    pub end: i64,
    pub label: String,
    pub kind: Kind,
}

#[derive(Default)]
pub struct Timers {
    pub current: Option<Timer>,
    /// When the last one ended: the bar flashes for a moment.
    pub flash: Option<Instant>,
    /// The end a one-shot is already set for.
    armed: Option<i64>,
    /// The last plain timer to end, for its notification's buttons.
    last: Option<(i64, String)>,
    next_id: u32,
}

/// The bar's row: this many dots drain over the timer's length.
pub const DOTS: usize = 8;
pub const FOCUS: i64 = 25 * 60;
pub const BREAK: i64 = 5 * 60;
pub const FLASH_MS: u64 = 1500;
/// Our notifications' ids: inside the dialog range, clear of the dialogs.
const ID_BASE: u32 = 0xC000_0000;

/// What the bar shows of a running timer.
#[derive(Clone, PartialEq, Debug)]
pub struct Look {
    pub lit: usize,
    pub text: String,
    pub color: Rgba,
}

impl Timer {
    pub fn color(&self) -> Rgba {
        match self.kind {
            Kind::Plain => PEACH,
            Kind::Focus(_) => RED,
            Kind::Break(_) => GREEN,
        }
    }
    pub fn left(&self, now: i64) -> i64 {
        (self.end - now).max(0)
    }
    pub fn total(&self) -> i64 {
        (self.end - self.start).max(1)
    }
    /// Lit dots out of `n`: the last one goes out at the end.
    pub fn lit(&self, now: i64, n: usize) -> usize {
        let left = self.left(now);
        ((left * n as i64 + self.total() - 1) / self.total()).clamp(0, n as i64) as usize
    }
    pub fn look(&self, now: i64) -> Look {
        Look { lit: self.lit(now, DOTS), text: minutes(self.left(now)), color: self.color() }
    }
    pub fn name(&self) -> String {
        match self.kind {
            Kind::Plain if self.label.is_empty() => "Timer".into(),
            Kind::Plain => self.label.clone(),
            Kind::Focus(n) => format!("Focus {n}"),
            Kind::Break(n) => format!("Break {n}"),
        }
    }
}

/// Minutes left, rounded up ("25M"); past 99 minutes, hours ("2H").
pub fn minutes(left: i64) -> String {
    let m = (left + 59) / 60;
    if m < 100 {
        format!("{m}M")
    } else {
        format!("{}H", (m + 30) / 60)
    }
}

/// "25 min", "1 h 30 min", "90 s".
pub fn spoken(secs: i64) -> String {
    let (h, m, s) = (secs / 3600, secs % 3600 / 60, secs % 60);
    let mut parts = vec![];
    if h > 0 {
        parts.push(format!("{h} h"));
    }
    if m > 0 {
        parts.push(format!("{m} min"));
    }
    if s > 0 || parts.is_empty() {
        parts.push(format!("{s} s"));
    }
    parts.join(" ")
}

/// "25m", "25", "1h30", "1.5h", "90s", "1:30" (minutes:seconds), in seconds.
/// A bare number is minutes. At most a day.
pub fn parse_duration(s: &str) -> Option<i64> {
    let s = s.trim().to_lowercase();
    if s.is_empty() {
        return None;
    }
    if let Some((m, sec)) = s.split_once(':') {
        let (m, sec): (i64, i64) = (m.parse().ok()?, sec.parse().ok()?);
        return Some(m * 60 + sec).filter(|&t| t > 0 && sec < 60 && t <= 86400);
    }
    let mut total = 0.0f64;
    let mut num = String::new();
    let mut unit = String::new();
    let mut last_unit = 0.0;
    let mut flush = |num: &mut String, unit: &mut String, last: &mut f64| -> Option<()> {
        if num.is_empty() {
            return if unit.is_empty() { Some(()) } else { None };
        }
        let v: f64 = num.parse().ok()?;
        let k = match unit.as_str() {
            // After hours a bare number is minutes ("1h30"), after minutes seconds.
            "" => if *last == 3600.0 { 60.0 } else if *last == 60.0 { 1.0 } else { 60.0 },
            "h" | "hr" | "hrs" | "hour" | "hours" => 3600.0,
            "m" | "min" | "mins" | "minute" | "minutes" => 60.0,
            "s" | "sec" | "secs" | "second" | "seconds" => 1.0,
            _ => return None,
        };
        total += v * k;
        *last = k;
        num.clear();
        unit.clear();
        Some(())
    };
    for c in s.chars() {
        if c.is_ascii_digit() || c == '.' {
            if !unit.is_empty() {
                flush(&mut num, &mut unit, &mut last_unit)?;
            }
            num.push(c);
        } else if c.is_ascii_alphabetic() {
            if num.is_empty() {
                return None;
            }
            unit.push(c);
        } else if c != ' ' {
            return None;
        }
    }
    flush(&mut num, &mut unit, &mut last_unit)?;
    let t = total.round() as i64;
    (t > 0 && t <= 86400).then_some(t)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    Start(i64, String),
    Pomodoro,
    Stop,
}

/// What the launcher (or `dotshell msg timer`) was asked: "t 25m", "timer
/// 10m tea", "timer tea 10m", "pomo", "timer stop".
pub fn parse_command(text: &str) -> Option<Cmd> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let (first, rest) = words.split_first()?;
    let first = first.to_lowercase();
    if matches!(first.as_str(), "pomo" | "pomodoro") && rest.is_empty() {
        return Some(Cmd::Pomodoro);
    }
    if !matches!(first.as_str(), "t" | "timer") || rest.is_empty() {
        return None;
    }
    if rest.len() == 1 {
        match rest[0].to_lowercase().as_str() {
            "stop" | "cancel" | "off" | "end" => return Some(Cmd::Stop),
            "pomo" | "pomodoro" => return Some(Cmd::Pomodoro),
            _ => {}
        }
    }
    // The first word that reads as a length is the length; the rest is the label.
    let at = rest.iter().position(|w| parse_duration(w).is_some())?;
    let secs = parse_duration(rest[at])?;
    let label: Vec<&str> = rest.iter().enumerate().filter(|(i, _)| *i != at).map(|(_, w)| *w).collect();
    Some(Cmd::Start(secs, label.join(" ")))
}

fn wall() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

fn file() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var("XDG_RUNTIME_DIR").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/tmp".into())).join("dotshell-timer")
}

fn save(t: &Option<Timer>) {
    // (A test's timers are not the shell's.)
    if cfg!(test) {
        return;
    }
    match t {
        None => {
            let _ = std::fs::remove_file(file());
        }
        Some(t) => {
            let (k, n) = match t.kind {
                Kind::Plain => ('p', 0),
                Kind::Focus(n) => ('f', n),
                Kind::Break(n) => ('b', n),
            };
            let tmp = file().with_extension("tmp");
            if std::fs::write(&tmp, format!("{} {} {k} {n}\t{}\n", t.start, t.end, t.label.replace('\n', " "))).is_ok() {
                let _ = std::fs::rename(tmp, file());
            }
        }
    }
}

/// The timer a previous shell left running. One that ended in the last few
/// minutes is kept, so the first check still says it ended.
pub fn load(st: &mut State) {
    let Ok(text) = std::fs::read_to_string(file()) else { return };
    let (head, label) = text.trim_end_matches('\n').split_once('\t').unwrap_or((text.trim(), ""));
    let f: Vec<&str> = head.split(' ').collect();
    let (Some(start), Some(end)) = (f.first().and_then(|v| v.parse().ok()), f.get(1).and_then(|v| v.parse().ok())) else { return };
    let n: u32 = f.get(3).and_then(|v| v.parse().ok()).unwrap_or(1);
    let kind = match f.get(2).copied() {
        Some("f") => Kind::Focus(n),
        Some("b") => Kind::Break(n),
        _ => Kind::Plain,
    };
    if crate::when::now(st) - end > 300 {
        save(&None);
        return;
    }
    st.timer.current = Some(Timer { start, end, label: label.to_string(), kind });
    show(st);
}

/// The bar's row, from the state.
fn show(st: &mut State) {
    let now = crate::when::now(st);
    st.bar.timer = st.timer.current.as_ref().map(|t| t.look(now));
}

pub fn start(st: &mut State, secs: i64, label: &str, kind: Kind) {
    let now = crate::when::now(st);
    st.timer.current = Some(Timer { start: now, end: now + secs.max(1), label: label.trim().to_string(), kind });
    st.timer.armed = None;
    save(&st.timer.current);
    show(st);
}

pub fn stop(st: &mut State) {
    st.timer.current = None;
    st.timer.armed = None;
    save(&None);
    show(st);
}

/// More time on the running timer.
pub fn add(st: &mut State, secs: i64) {
    if let Some(t) = st.timer.current.as_mut() {
        t.end += secs;
        st.timer.armed = None;
    }
    save(&st.timer.current);
    show(st);
}

/// The timer ends at this moment instead, started now if none runs; None:
/// there is no timer. (The thread on the clock's ruler, blind/thread.rs.)
pub fn until(st: &mut State, end: Option<i64>) {
    let now = crate::when::now(st);
    match (st.timer.current.as_mut(), end.filter(|e| *e > now)) {
        (Some(t), Some(end)) if t.end == end => return,
        (Some(t), Some(end)) => t.end = end,
        (None, Some(end)) => st.timer.current = Some(Timer { start: now, end, label: String::new(), kind: Kind::Plain }),
        (Some(_), None) => return stop(st),
        (None, None) => return,
    }
    st.timer.armed = None;
    save(&st.timer.current);
    show(st);
}

pub fn run(st: &mut State, c: &Cmd) {
    match c {
        Cmd::Start(secs, label) => start(st, *secs, label, Kind::Plain),
        Cmd::Pomodoro => start(st, FOCUS, "", Kind::Focus(1)),
        Cmd::Stop => stop(st),
    }
}

/// `dotshell msg timer 25m tea | pomodoro | stop | add 5m`.
pub fn command(st: &mut State, words: &[&str]) -> Result<(), String> {
    if let ["add", d] = words {
        let secs = parse_duration(d).ok_or("bad length")?;
        add(st, secs);
        return Ok(());
    }
    let line = format!("timer {}", words.join(" "));
    let c = parse_command(&line).ok_or("timer <length> [label] | pomodoro | stop | add <length>")?;
    run(st, &c);
    Ok(())
}

/// The clock's regular check (and the one-shot at the end).
pub fn tick(app: &mut App) {
    let Some(t) = app.st.timer.current.clone() else { return };
    let now = crate::when::now(&app.st);
    if now >= t.end {
        if ring(&mut app.st) {
            app.dirty_all();
        }
        return;
    }
    let look = Some(t.look(now));
    if app.st.bar.timer != look {
        app.st.bar.timer = look;
        app.dirty_all();
    }
    // The last few seconds: wake at the end itself, not at the next check.
    let left = t.end as f64 - wall();
    if left < 3.0 && app.st.timer.armed != Some(t.end) {
        app.st.timer.armed = Some(t.end);
        let wait = Duration::from_millis((left.max(0.0) * 1000.0) as u64 + 20);
        let _ = app.lp.insert_source(Wake::from_duration(wait), |_, _, app: &mut App| {
            tick(app);
            TimeoutAction::Drop
        });
    }
}

/// Ends the timer if it has run out. (Not while its end is being pulled
/// somewhere else.)
pub fn ring(st: &mut State) -> bool {
    let now = crate::when::now(st);
    let over = st.timer.current.clone().filter(|t| now >= t.end && !st.blind.thread.moves(t));
    if let Some(t) = &over {
        finish(st, t);
    }
    over.is_some()
}

fn finish(st: &mut State, t: &Timer) {
    let at = {
        let tm = crate::when::local(t.end);
        let h = if crate::theme::CLOCK24 { tm.hour } else if tm.hour % 12 == 0 { 12 } else { tm.hour % 12 };
        format!("{h}:{:02}", tm.min)
    };
    let (summary, body, critical, actions) = match t.kind {
        Kind::Plain => {
            stop(st);
            st.timer.last = Some((t.total(), t.label.clone()));
            let what = if t.label.is_empty() { "Timer".to_string() } else { t.label.clone() };
            (format!("{what} is done"), format!("{} · {at}", spoken(t.total())), true, vec![("again".to_string(), "Again".to_string()), ("snooze".to_string(), "+5 min".to_string())])
        }
        Kind::Focus(n) => {
            start(st, BREAK, "", Kind::Break(n));
            ("Break time".to_string(), format!("{} off", spoken(BREAK)), false, vec![("stop".into(), "Stop".into())])
        }
        Kind::Break(n) => {
            start(st, FOCUS, "", Kind::Focus(n + 1));
            (format!("Focus round {}", n + 1), format!("{} on", spoken(FOCUS)), false, vec![("stop".into(), "Stop".into())])
        }
    };
    crate::chime::ring(if critical { 3 } else { 1 });
    st.timer.next_id = st.timer.next_id.wrapping_add(1);
    let n = crate::notify::Notif {
        id: ID_BASE | (st.timer.next_id & 0x3fff_ffff),
        app: "Timer".into(),
        summary,
        body,
        actions,
        critical,
        resident: false,
        transient: false,
        timeout: if critical { 0 } else { 8000 },
        tag: Some("dotshell-timer".into()),
        ..Default::default()
    };
    st.notifs.incoming(n, Instant::now());
    st.timer.flash = Some(Instant::now());
}

/// A notification of ours.
pub fn ours(id: u32) -> bool {
    id & ID_BASE == ID_BASE
}

/// A button on one of our notifications.
pub fn action(st: &mut State, key: &str) {
    match key {
        "again" => {
            if let Some((secs, label)) = st.timer.last.clone() {
                start(st, secs, &label, Kind::Plain);
            }
        }
        "snooze" => {
            let label = st.timer.last.as_ref().map(|l| l.1.clone()).unwrap_or_default();
            start(st, 5 * 60, &label, Kind::Plain);
        }
        "stop" => stop(st),
        _ => {}
    }
}

/// The flash after an end: 0-1 brightness, three soft pulses; None once over.
pub fn flash(at: Option<Instant>, now: Instant) -> Option<f32> {
    let p = crate::ui::anim::t(at?, now, FLASH_MS);
    if p >= 1.0 {
        return None;
    }
    Some((p * 3.0 * std::f32::consts::PI).sin().abs() * (1.0 - p * 0.5))
}

/// --shot: a tea timer 17 minutes into 25.
pub fn demo(st: &mut State) {
    let now = crate::when::now(st);
    st.timer.current = Some(Timer { start: now - 8 * 60 - 20, end: now + 16 * 60 + 40, label: "tea".into(), kind: Kind::Plain });
    show(st);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations() {
        assert_eq!(parse_duration("25m"), Some(1500));
        assert_eq!(parse_duration("25"), Some(1500));
        assert_eq!(parse_duration("1h30"), Some(5400));
        assert_eq!(parse_duration("1h30m"), Some(5400));
        assert_eq!(parse_duration("1.5h"), Some(5400));
        assert_eq!(parse_duration("90s"), Some(90));
        assert_eq!(parse_duration("2m30"), Some(150));
        assert_eq!(parse_duration("1:30"), Some(90));
        assert_eq!(parse_duration("10 min"), Some(600));
        assert_eq!(parse_duration("tea"), None);
        assert_eq!(parse_duration("m"), None);
        assert_eq!(parse_duration("0"), None);
        assert_eq!(parse_duration("25x"), None);
    }

    #[test]
    fn commands() {
        assert_eq!(parse_command("t 25m"), Some(Cmd::Start(1500, String::new())));
        assert_eq!(parse_command("timer 10m tea"), Some(Cmd::Start(600, "tea".into())));
        assert_eq!(parse_command("timer green tea 3m"), Some(Cmd::Start(180, "green tea".into())));
        assert_eq!(parse_command("pomo"), Some(Cmd::Pomodoro));
        assert_eq!(parse_command("timer stop"), Some(Cmd::Stop));
        assert_eq!(parse_command("t"), None);
        assert_eq!(parse_command("thunar"), None);
        assert_eq!(parse_command("t tea"), None);
    }

    #[test]
    fn draining() {
        let t = Timer { start: 0, end: 800, label: String::new(), kind: Kind::Plain };
        assert_eq!(t.lit(0, 8), 8);
        assert_eq!(t.lit(1, 8), 8);
        assert_eq!(t.lit(100, 8), 7);
        assert_eq!(t.lit(799, 8), 1);
        assert_eq!(t.lit(800, 8), 0);
        assert_eq!(minutes(0), "0M");
        assert_eq!(minutes(1), "1M");
        assert_eq!(minutes(1500), "25M");
        assert_eq!(minutes(1501), "26M");
        assert_eq!(minutes(7200), "2H");
    }
}
