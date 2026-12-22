// Clip Strip: hold Super, tap V twice, and a strip of film slides in with
// the clip before the newest one in its gate. V goes older, Shift+V newer;
// letting go of Super pastes what is in the gate into the window you are in.
// V once and let go is the clipboard list, as ever.
//
//   film.rs   the strip, and how it moves
//   load.rs   the clips themselves, from cliphist, only those in sight
//   hand.rs   what is given away: the clipboard, the keys pressed for you
//
// The keys are Hyprland's business (hyprland.lua): it posts `custom>>clip
// <word> [<ms>]` on the event socket, the time being the key's own:
//   ready         V went down with Super: the history is read, nothing shows
//   older, newer  another V, or Shift+V
//   paste         Super is up, after more than one V
//   off           Escape or another key, a click
//   held          once a second for as long as Super is down
// The surface takes no focus and no pointer: the window you paste into never
// loses either.
//
// However this ends, nothing is left over from it. The strip goes with a
// paste, with `off`, with the launcher, the key list and the countdown, on
// another workspace, when Hyprland's config is read again, at once for a
// screenshot and a lock, and by itself when it has heard no word for three
// seconds (LOST). Nothing is pasted then but by a `paste` that is itself no
// older than a second: one that waited while this program hung is dropped.
//
// Clips may be passwords. They are in memory while the strip is up (and the
// one pasted for as long as it is on the clipboard), and nowhere else: no
// log, no file, no error message has a word of them.
mod film;
pub mod hand;
mod load;
#[cfg(test)]
mod tests;

use crate::app::{App, Kind};
use crate::launcher::service::Clip;
pub use film::FilmView;
use load::{Got, Loader};
use smithay_client_toolkit::reexports::calloop::{
    channel,
    timer::{TimeoutAction, Timer},
    RegistrationToken,
};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tiny_skia::Pixmap;

/// Not a word from Hyprland for so long, which has one every second: Super
/// is up and nobody said so.
const LOST: Duration = Duration::from_secs(3);
/// So long after the key a paste is no longer what was meant.
const STALE: u32 = 1000;
/// A clip that is not read by then after Super is up is not pasted.
const OWED: Duration = Duration::from_millis(600);
/// Later than this after the key, nobody expects it any more (ms).
const LATE: u32 = 1200;
/// The compositor answers at once, unless this program was held up.
const FRESH: Duration = Duration::from_millis(50);
/// Frames read on either side of the gate: the two in sight, and one.
const NEAR: usize = 3;

/// How the strip is there, or goes.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Phase {
    #[default]
    Off,
    Up,
    /// Backed out: it fades.
    Left,
    /// Pasted: the frame in the gate falls to grains.
    Given,
    /// Copied, but there is nowhere to paste it: all of the holes light up.
    Kept,
}

/// A clip that has been read.
#[derive(Clone)]
pub struct Frame {
    pub data: Arc<Vec<u8>>,
    /// A picture's type, as its bytes have it.
    pub mime: Option<&'static str>,
    /// The picture, at the frame's size. (It comes after the bytes.)
    pub pic: Option<Arc<Pixmap>>,
    /// There is no picture to be had from it.
    pub blind: bool,
}

/// What the strip shows.
#[derive(Default)]
pub struct Reel {
    pub phase: Phase,
    pub clips: Vec<Clip>,
    /// The clip in the gate; 0 is the newest.
    pub gate: usize,
    pub frames: HashMap<String, Frame>,
    /// How often the film ran into its end, and which one (1: the oldest).
    pub bumps: (u32, i32),
    /// Counts the times it came up, so that one is told from the next.
    pub round: u32,
    /// Where the window that gets the clip is from here (its middle).
    pub toward: (f32, f32),
    /// The round, the gate and the bumps last drawn, for the trace.
    pub drawn: (u32, usize, u32),
}

impl Reel {
    /// Comes up on the clip before the newest, or where the taps lead that
    /// came before the history did. False if there is nothing to go back to.
    pub fn show(&mut self, clips: Vec<Clip>, frames: HashMap<String, Frame>, taps: &[i32]) -> bool {
        if clips.len() < 2 {
            return false;
        }
        // (One by one: at an end a tap is a nudge, and not owed.)
        self.gate = taps.iter().fold(0, |g, by| (g + *by as isize).clamp(0, clips.len() as isize - 1)) as usize;
        self.clips = clips;
        self.frames = frames;
        self.bumps = (0, 0);
        self.round = self.round.wrapping_add(1);
        self.phase = Phase::Up;
        true
    }

    /// One frame older (1) or newer (-1), or a nudge at the end of the film.
    pub fn step(&mut self, by: i32) {
        if self.phase != Phase::Up {
            return;
        }
        match self.gate.checked_add_signed(by as isize).filter(|g| *g < self.clips.len()) {
            Some(g) => self.gate = g,
            None => self.bumps = (self.bumps.0.wrapping_add(1), by),
        }
    }

    pub fn leave(&mut self, how: Phase) {
        if self.phase == Phase::Up {
            self.phase = how;
        }
    }

    pub fn in_gate(&self) -> Option<&str> {
        self.clips.get(self.gate).map(|c| c.id.as_str())
    }

    pub fn now(&self) -> (u32, usize, u32) {
        (self.round, self.gate, self.bumps.0)
    }

    pub fn clear(&mut self) {
        *self = Reel { round: self.round, ..Default::default() };
    }
}

/// The clips to have with this one in the gate: that first, then outwards.
pub fn near(clips: &[Clip], gate: usize) -> Vec<String> {
    let at = std::iter::once(Some(gate)).chain((1..=NEAR).flat_map(|d| [gate.checked_add(d), gate.checked_sub(d)]));
    at.flatten().filter_map(|i| clips.get(i)).map(|c| c.id.clone()).collect()
}

/// The window that had the keyboard as the strip came.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Target {
    pub address: String,
    pub class: String,
    /// Its middle on the desktop.
    middle: (f32, f32),
}

/// A hold of Super with V, from the first tap to the last word of it.
#[derive(Default)]
pub struct Hold {
    /// Tells one hold's timers and clips from the next one's.
    n: u32,
    on: bool,
    /// The taps after the first, until the strip is there.
    taps: Vec<i32>,
    /// The history and the clips read, until then.
    clips: Option<Vec<Clip>>,
    early: HashMap<String, Frame>,
    loader: Option<Loader>,
    feed: Option<RegistrationToken>,
    lost: Option<RegistrationToken>,
    target: Option<Target>,
    /// Super is up (then, by the key's clock) and the clip is not read yet.
    owed: Option<u32>,
    /// For the trace: when the tap was that the next frame shows.
    tapped: Option<u32>,
}

/// CLOCK_MONOTONIC in ms, as the keys' times are.
fn clock() -> u32 {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t) };
    (t.tv_sec as u64 * 1000 + t.tv_nsec as u64 / 1_000_000) as u32
}

/// How long ago a key was, if it tells the time as we do.
fn since(key: u32) -> Option<u32> {
    Some(clock().wrapping_sub(key)).filter(|ms| key != 0 && *ms < 60_000)
}

fn trace(what: &str, key: u32) {
    if let Some(ms) = std::env::var_os("DOTSHELL_TRACE").and_then(|_| since(key)) {
        eprintln!("clip: {what} {ms} ms after the key");
    }
}

/// Hyprland's `custom` events that are for this.
pub fn event(app: &mut App, arg: &str) {
    let mut words = arg.split_whitespace();
    if words.next() != Some("clip") {
        return;
    }
    let word = words.next().unwrap_or("");
    let key = words.next().and_then(|w| w.parse().ok()).unwrap_or(0);
    match word {
        "ready" => ready(app),
        "older" => tap(app, 1, key),
        "newer" => tap(app, -1, key),
        "held" if app.hold.on => wait(app),
        "paste" => paste(app, key),
        "off" => leave(app),
        _ => {}
    }
}

/// Something is there that is looked at instead, or must not be drawn over.
fn barred(app: &App) -> bool {
    crate::idle::locked() || app.asked.is_some() || app.shot.is_some() || app.wins.iter().any(|w| matches!(w.kind, Kind::Launcher | Kind::Sheet | Kind::Idle))
}

/// The first V: whatever comes next, the history will be wanted.
fn ready(app: &mut App) {
    leave(app);
    if crate::idle::locked() {
        return;
    }
    // Its key is no workspace, and what comes has its place.
    crate::keybed::leave(app);
    app.hold.n = app.hold.n.wrapping_add(1);
    app.hold.on = true;
    app.strip.ready(&app.seat, &app.qh);
    let n = app.hold.n;
    let (tx, rx) = channel::channel::<Got>();
    let feed = app.lp.insert_source(rx, move |ev, _, app: &mut App| {
        if let (channel::Event::Msg(g), true) = (ev, app.hold.n == n && app.hold.loader.is_some()) {
            got(app, g);
        }
    });
    app.hold.feed = feed.ok();
    app.hold.loader = Some(Loader::start(move |g| tx.send(g).is_ok()));
    wait(app);
}

/// Another V, or Shift+V.
fn tap(app: &mut App, by: i32, key: u32) {
    if !app.hold.on || app.hold.owed.is_some() {
        return;
    }
    wait(app);
    app.hold.tapped = Some(key);
    if app.st.reel.phase == Phase::Up {
        app.st.reel.step(by);
        want(app);
        return app.dirty_kind(Kind::Strip);
    }
    app.hold.taps.push(by);
    come(app);
}

/// Something of the clips has been read.
fn got(app: &mut App, g: Got) {
    let up = app.st.reel.phase == Phase::Up;
    let gate = app.st.reel.in_gate().filter(|_| up).map(String::from);
    let frames = if up { &mut app.st.reel.frames } else { &mut app.hold.early };
    match g {
        Got::List(clips) => {
            app.hold.clips = Some(clips);
            want(app);
            come(app);
        }
        Got::Data(id, frame) => {
            let gate = gate.is_some_and(|g| g == id);
            frames.insert(id, frame);
            if let Some(key) = app.hold.owed.take_if(|_| gate) {
                give(app, key);
            }
        }
        Got::Pic(id, pic) => {
            if let Some(f) = frames.get_mut(&id) {
                f.blind = pic.is_none();
                f.pic = pic;
            }
        }
    }
    app.dirty_kind(Kind::Strip);
}

/// Has the clips read that are in sight or next to it, and lets go of others.
fn want(app: &mut App) {
    let up = app.st.reel.phase == Phase::Up;
    let ids = match &app.hold.clips {
        _ if up => near(&app.st.reel.clips, app.st.reel.gate),
        Some(clips) => near(clips, 1),
        None => return,
    };
    let frames = if up { &mut app.st.reel.frames } else { &mut app.hold.early };
    frames.retain(|id, _| ids.contains(id));
    let ids = ids.into_iter().filter(|id| !frames.contains_key(id)).collect();
    if let Some(l) = &app.hold.loader {
        l.want(ids);
    }
}

/// The strip comes up, if a second V asks for it and there is something to
/// go back to. (If not, letting go is the list.)
fn come(app: &mut App) {
    if app.hold.taps.is_empty() || !app.strip.can() || !app.hold.clips.as_ref().is_some_and(|c| c.len() > 1) || barred(app) {
        return;
    }
    let focused = app.st.bar.focused.clone();
    let Some(out) = app.output_named(&focused).or_else(|| app.outputs.outputs().next()) else { return };
    let at = app.outputs.info(&out).and_then(|i| Some((i.logical_position?, i.logical_size?)));
    app.hold.target = target();
    let (clips, frames) = (app.hold.clips.take().unwrap_or_default(), std::mem::take(&mut app.hold.early));
    app.st.reel.show(clips, frames, &std::mem::take(&mut app.hold.taps));
    app.st.reel.toward = match (&app.hold.target, at) {
        (Some(t), Some(((x, y), (w, h)))) => (t.middle.0 - (x + w / 2) as f32, t.middle.1 - (y + h) as f32 + film::MIDDLE),
        _ => (0.0, -1.0),
    };
    want(app);
    crate::osd::let_go(app);
    // (It may still be fading from the last time; then it comes back.)
    if !app.wins.iter().any(|w| w.kind == Kind::Strip) {
        app.open(Kind::Strip, out, Box::new(FilmView::default()));
    }
    app.dirty_kind(Kind::Strip);
}

/// The window that has the keyboard, from Hyprland.
fn target() -> Option<Target> {
    parse(&serde_json::from_str(&crate::sources::hypr("j/activewindow")?).ok()?)
}

fn parse(w: &serde_json::Value) -> Option<Target> {
    let address = w["address"].as_str().filter(|a| a.strip_prefix("0x").is_some_and(|a| !a.is_empty() && a.bytes().all(|b| b.is_ascii_hexdigit())))?.to_string();
    let n = |k: &str, i: usize| w[k][i].as_f64().unwrap_or(0.0) as f32;
    Some(Target { address, class: w["class"].as_str().unwrap_or("").to_string(), middle: (n("at", 0) + n("size", 0) / 2.0, n("at", 1) + n("size", 1) / 2.0) })
}

/// What pastes there: a terminal keeps Ctrl+V for the program in it.
fn chord(class: &str) -> &'static str {
    const TERMINALS: [&str; 18] = ["ghostty", "kitty", "foot", "footclient", "alacritty", "wezterm", "konsole", "terminal", "terminator", "tilix", "ptyxis", "console", "kgx", "rio", "contour", "blackbox", "termite", "st"];
    // "com.mitchellh.ghostty", "org.wezfurlong.wezterm", "gnome-terminal-server"
    let class = class.to_lowercase();
    let terminal = class.split(['.', '-', '_', ' ']).any(|w| TERMINALS.contains(&w));
    if terminal { "CTRL SHIFT" } else { "CTRL" }
}

/// Super is up. The clip in the gate now is the one that is pasted, or none.
fn paste(app: &mut App, key: u32) {
    if !app.hold.on {
        return;
    }
    // It lay in the socket while this program hung.
    if since(key).is_none_or(|ms| ms > STALE) {
        return leave(app);
    }
    if app.st.reel.phase != Phase::Up {
        // No strip: too little history, or it is not read yet; or something
        // else is up. (The list has its own way with that.)
        leave(app);
        if !crate::idle::locked() && app.asked.is_none() && app.shot.is_none() {
            app.command(&["launcher", "mode", "clip"].map(String::from));
        }
        return;
    }
    if app.st.reel.in_gate().is_some_and(|id| app.st.reel.frames.contains_key(id)) {
        return give(app, key);
    }
    // Its bytes are on their way; nothing else is pasted in their place.
    app.hold.owed = Some(key);
    let n = app.hold.n;
    let _ = app.lp.insert_source(Timer::from_duration(OWED), move |_, _, app: &mut App| {
        if app.hold.n == n && app.hold.owed.is_some() {
            leave(app);
        }
        TimeoutAction::Drop
    });
}

/// The clip goes on the clipboard; once the compositor has it, the window is
/// told to paste (landed).
fn give(app: &mut App, key: u32) {
    // (It may have been waited for, and the screen locked meanwhile.)
    if barred(app) {
        return leave(app);
    }
    let frame = app.st.reel.in_gate().and_then(|id| app.st.reel.frames.get(id)).map(|f| (f.data.clone(), f.mime));
    let Some((data, mime)) = frame else { return leave(app) };
    if !app.strip.copy(&app.qh, data, mime) {
        return leave(app);
    }
    let n = app.hold.n;
    app.strip.tell(&app.shm, &app.qh, hand::Landed { n, key, sure: false, asked: Instant::now() });
}

/// The compositor has the clip: every window that asks now gets it.
pub fn landed(app: &mut App, l: &hand::Landed) {
    if app.hold.n != l.n || !app.hold.on {
        return;
    }
    // Only into the window it was meant for, and only if that one still has
    // the keyboard. Otherwise it is on the clipboard, and that is all.
    let fresh = l.sure && l.asked.elapsed() < FRESH;
    let there = |app: &App, t: &Target| since(l.key).is_some_and(|ms| ms < LATE) && !barred(app) && !app.has_keys() && (fresh || target().is_some_and(|now| now.address == t.address));
    let to = app.hold.target.take().filter(|t| there(app, t));
    if let (false, Some(_)) = (fresh, &to) {
        // (That took a moment. Last of all: is it still there?)
        app.hold.target = to;
        return app.strip.tell(&app.shm, &app.qh, hand::Landed { n: l.n, key: l.key, sure: true, asked: Instant::now() });
    }
    // Somebody else has copied something since: that is not what was meant.
    if !app.strip.holds() || crate::idle::locked() {
        return leave(app);
    }
    if let Some(t) = to {
        // (Its own modifiers, not the ones that are down: Super was a moment
        // ago, Shift may still be.)
        crate::sources::dispatch(&format!("hl.dsp.send_shortcut({{ mods = \"{}\", key = \"V\", window = \"address:{}\" }})", chord(&t.class), t.address));
        trace("pasted", l.key);
        app.st.reel.leave(Phase::Given);
    }
    app.st.reel.leave(Phase::Kept);
    leave(app);
}

/// For the trace: a frame that shows the last tap has been sent.
fn shown(app: &mut App) {
    if let Some(key) = app.hold.tapped.take_if(|_| app.st.reel.drawn == app.st.reel.now() && app.wins.iter().any(|w| w.kind == Kind::Strip && w.sent())) {
        trace("a frame of the tap sent", key);
    }
}

/// The strip goes (if it is there), and nothing is pasted any more.
pub fn leave(app: &mut App) {
    let h = std::mem::take(&mut app.hold);
    app.hold.n = h.n;
    for t in [h.feed, h.lost].into_iter().flatten() {
        app.lp.remove(t);
    }
    app.st.reel.leave(Phase::Left);
    if app.wins.iter().any(|w| w.kind == Kind::Strip && !w.sent()) {
        // Not on screen yet: nothing to fade.
        app.close_kind(Kind::Strip);
    }
    if !app.wins.iter().any(|w| w.kind == Kind::Strip) {
        app.st.reel.clear();
    }
    app.strip.idle();
    app.dirty_kind(Kind::Strip);
}

/// Off the screen at once: the session locks, or a picture is taken.
pub fn off(app: &mut App) {
    leave(app);
    app.close_kind(Kind::Strip);
    app.st.reel.clear();
}

/// Whether there is anything of it, on screen or only in memory.
pub fn any(app: &App) -> bool {
    app.hold.on || app.wins.iter().any(|w| w.kind == Kind::Strip)
}

/// After every round of drawing: once it has faded, it and its clips go.
pub fn sweep(app: &mut App) {
    shown(app);
    // Its screen was unplugged, and took it along.
    if app.st.reel.phase != Phase::Off && !app.wins.iter().any(|w| w.kind == Kind::Strip) {
        leave(app);
    }
    if app.wins.iter().any(|w| w.kind == Kind::Strip && w.view.done()) {
        app.close_kind(Kind::Strip);
        app.st.reel.clear();
    }
}

fn wait(app: &mut App) {
    if let Some(t) = app.hold.lost.take() {
        app.lp.remove(t);
    }
    let t = app.lp.insert_source(Timer::from_duration(LOST), |_, _, app: &mut App| {
        app.hold.lost = None;
        leave(app);
        TimeoutAction::Drop
    });
    app.hold.lost = t.ok();
}
