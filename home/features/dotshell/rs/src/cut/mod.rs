// Cutaway: hold Alt, tap Tab, and the windows you were in come up as frames
// of film, the last one in the gate. Tab goes older, Shift+Tab newer; let go
// of Alt and you are there. It is the Clip Strip's film (film.rs).
//
//   face.rs   what a window's frame looks like
//   pics.rs   the pictures of the windows, from the compositor
//
// What happens is all Hyprland's (hyprland.lua): it has the list and the
// gate, and switches by itself as Alt goes up, whether this program runs or
// not. It says so on the event socket, windows by their stable ids, and this
// shows what it is told and decides nothing:
//   ready <gate> <id>...        Tab went down with Alt: these windows, the
//                               last used first, and which is in the gate
//   older, newer <gate> <ms>    another Tab, or Shift+Tab; the gate it was
//                               already means the film's end
//   list <gate> <id>...         a window closed
//   land <id> <ms>              Alt is up and this window has the focus
//   off                         Escape or another key, a click; or Alt is up
//                               and nothing came of it
//   held                        once a second for as long as Alt is down
//
// A quick Alt+Tab shows nothing: the film comes 120 ms after the first Tab
// (HOLD), and until then nothing is asked of Hyprland either. The surface
// takes no focus and no pointer.
//
// The pictures are of what is on the windows, so they are in memory while the
// film is up, small, and nowhere else: no log, no file. It goes as the Clip
// Strip goes, but for a change of workspace, which is how it lands.
mod face;
mod pics;
#[cfg(test)]
mod tests;

use crate::app::{App, Kind};
use crate::clip::{clock, since};
use crate::film::{self, Named, Phase};
use crate::pilot::{Light, Pilot};
pub use face::{FilmView, Windows, FH, FW};
#[cfg_attr(not(test), allow(unused_imports))]
pub use pics::small;
use pics::Taker;
use smithay_client_toolkit::reexports::calloop::{
    channel,
    timer::{TimeoutAction, Timer},
    RegistrationToken,
};
use std::sync::Arc;
use std::time::Duration;
use tiny_skia::Pixmap;

/// Alt is held for so long, from the first Tab on, before anything shows.
/// Meant to be longer than Alt+Tab as one stroke, and no longer than it has
/// to be. (Nobody's strokes have been timed for it: a guess to be tried.)
const HOLD: Duration = Duration::from_millis(120);
/// Not a word from Hyprland for so long, which has one every second.
const LOST: Duration = Duration::from_secs(3);
/// So long after the key nobody is looking for where it went any more (ms).
const LATE: u32 = 1000;

/// A window, as its frame needs it.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Window {
    /// Hyprland's stable id, in hex, which is also its handle's identifier.
    pub id: String,
    pub class: String,
    /// Its workspace's key, if that has one.
    pub key: Option<char>,
    pub light: Option<Light>,
    /// It covers its screen.
    pub full: bool,
    /// Its middle on the desktop.
    pub middle: (f32, f32),
}

impl Named for Window {
    fn id(&self) -> &str {
        &self.id
    }
}

/// A window's picture at the frame's size; None if there is none to be had.
pub type Shot = Option<Arc<Pixmap>>;
pub type Reel = film::Reel<Window, Shot>;

/// A hold of Alt with Tab, from the first tap to the last word of it.
#[derive(Default)]
pub struct Hold {
    /// Tells one hold's timers and pictures from the next one's.
    n: u32,
    on: bool,
    /// What Hyprland said last: the windows, and the one in the gate.
    ids: Vec<String>,
    gate: String,
    come: Option<RegistrationToken>,
    lost: Option<RegistrationToken>,
    /// The screen it is on: left, top, width, height.
    screen: (i32, i32, i32, i32),
    /// Pictures that wait for the others in sight.
    had: Vec<(String, Shot)>,
    /// For the trace: when the tap was that the next frame shows.
    tapped: Option<u32>,
    /// Stays from the first use on.
    taker: Option<Taker>,
}

fn trace(what: &str, key: u32) {
    if let Some(ms) = std::env::var_os("DOTSHELL_TRACE").and_then(|_| since(key)) {
        eprintln!("cut: {what} {ms} ms after the key");
    }
}

/// Hyprland's `custom` events that are for this.
pub fn event(app: &mut App, arg: &str) {
    let words: Vec<&str> = arg.split_whitespace().collect();
    // (The compositor says when the session locks. This is for one that
    // does not.)
    if app.cut.on && crate::idle::locked() {
        return off(app);
    }
    let ms = |w: &str| w.parse().unwrap_or(0);
    let all = |w: &[&str]| w.iter().map(|w| w.to_string()).collect::<Vec<_>>();
    match words[..] {
        ["cut", "ready", gate, ref ids @ ..] => ready(app, gate, all(ids)),
        ["cut", way @ ("older" | "newer"), gate, key] => tap(app, if way == "older" { 1 } else { -1 }, gate, ms(key)),
        ["cut", "list", gate, ref ids @ ..] => list(app, gate, all(ids)),
        ["cut", "held"] if app.cut.on => wait(app),
        ["cut", "land", id, key] => land(app, id, ms(key)),
        ["cut", "off"] => leave(app),
        _ => {}
    }
}

/// Something is there that is looked at instead, or must not be drawn over.
fn barred(app: &App) -> bool {
    crate::idle::locked() || app.asked.is_some() || app.shot.is_some() || app.wins.iter().any(|w| matches!(w.kind, Kind::Launcher | Kind::Sheet | Kind::Idle | Kind::Select))
}

/// The first Tab. Nothing is done yet but to wait.
fn ready(app: &mut App, gate: &str, ids: Vec<String>) {
    leave(app);
    if crate::idle::locked() {
        return;
    }
    // A dropdown has the keyboard for itself, and would keep it; the bench too.
    app.close_kind(Kind::Panel);
    crate::bench::back(app);
    app.roll_up();
    crate::keybed::leave(app);
    app.cut.on = true;
    app.cut.gate = gate.into();
    app.cut.ids = ids;
    app.cut.tapped = Some(clock());
    let t = app.lp.insert_source(Timer::from_duration(HOLD), |_, _, app: &mut App| {
        app.cut.come = None;
        come(app);
        TimeoutAction::Drop
    });
    app.cut.come = t.ok();
    wait(app);
}

/// Alt is still down: the film comes up.
fn come(app: &mut App) {
    if !app.cut.on || barred(app) {
        return;
    }
    let focused = app.st.bar.focused.clone();
    let Some(out) = app.output_named(&focused).or_else(|| app.outputs.outputs().next()) else { return };
    let windows = crate::sources::hypr("j/clients").and_then(|t| serde_json::from_str(&t).ok()).map(|v| read(&v, &app.cut.ids, &app.st.pilot)).unwrap_or_default();
    // (One it does not know: rather no film than one without the window
    // that Alt leads to.)
    let Some(gate) = windows.iter().position(|w| w.id == app.cut.gate) else { return };
    if let Some(i) = app.outputs.info(&out) {
        let (at, size) = (i.logical_position.unwrap_or_default(), i.logical_size.unwrap_or((1920, 1080)));
        app.cut.screen = (at.0, at.1, size.0, size.1);
    }
    app.st.cut.wind(windows, Default::default(), gate);
    crate::osd::let_go(app);
    // (It may still be fading from the last time; then it comes back.)
    if !app.wins.iter().any(|w| w.kind == Kind::Cut) {
        app.open(Kind::Cut, out, Box::new(FilmView::default()));
    }
    want(app, film::COMES, Some(app.cut.gate.clone()));
    app.dirty_kind(Kind::Cut);
}

/// These windows, in this order, from Hyprland's list of all of them.
fn read(clients: &serde_json::Value, ids: &[String], pilot: &Pilot) -> Vec<Window> {
    let all: Vec<&serde_json::Value> = clients.as_array().into_iter().flatten().collect();
    let one = |id: &String| {
        let w = all.iter().find(|w| w["stableId"].as_str() == Some(id))?;
        let n = |k: &str, i: usize| w[k][i].as_f64().unwrap_or(0.0) as f32;
        Some(Window {
            id: id.clone(),
            class: w["class"].as_str().unwrap_or("").into(),
            key: crate::keybed::key_of(crate::sources::id_of(&w["workspace"])),
            light: w["address"].as_str().and_then(|a| pilot.light(a.trim_start_matches("0x"))),
            // (1 is maximised: the bar is still there.)
            full: w["fullscreen"].as_i64().is_some_and(|f| f >= 2),
            middle: (n("at", 0) + n("size", 0) / 2.0, n("at", 1) + n("size", 1) / 2.0),
        })
    };
    ids.iter().filter_map(one).collect()
}

/// Another Tab, or Shift+Tab, and where that led.
fn tap(app: &mut App, by: i32, gate: &str, key: u32) {
    if !app.cut.on {
        return;
    }
    wait(app);
    app.cut.gate = gate.into();
    if app.st.cut.phase != Phase::Up {
        return;
    }
    app.cut.tapped = Some(key);
    if app.st.cut.in_gate() == Some(gate) {
        // The end of the film.
        app.st.cut.bumps = (app.st.cut.bumps.0.wrapping_add(1), by);
    } else {
        aim(app, film::MOVES);
    }
    app.dirty_kind(Kind::Cut);
}

/// The gate goes to where Hyprland has it, and the film moves for so long.
fn aim(app: &mut App, moves: Duration) {
    // (What there is by now is shown as it passes.)
    app.st.cut.frames.extend(app.cut.had.drain(..));
    match app.st.cut.clips.iter().position(|w| w.id == app.cut.gate) {
        Some(g) => app.st.cut.gate = g,
        // (Never yet: but it does not show one window and mean another.)
        None => return leave(app),
    }
    want(app, moves, None);
}

/// A window closed: these are left.
fn list(app: &mut App, gate: &str, ids: Vec<String>) {
    if !app.cut.on {
        return;
    }
    app.cut.gate = gate.into();
    app.cut.ids = ids;
    if app.st.cut.phase != Phase::Up {
        return;
    }
    let gone: Vec<String> = app.st.cut.clips.iter().filter(|w| !app.cut.ids.contains(&w.id)).map(|w| w.id.clone()).collect();
    gone.iter().for_each(|id| app.st.cut.splice(id));
    aim(app, film::COMES);
    app.dirty_kind(Kind::Cut);
}

/// Has the pictures taken that are in sight or next to it, each once, as soon
/// as the film has moved for so long; `now` at once.
fn want(app: &mut App, moves: Duration, now: Option<String>) {
    let ids = app.st.cut.wanted(&app.cut.had);
    if app.cut.taker.is_none() {
        let (tx, rx) = channel::channel::<pics::Got>();
        let feed = app.lp.insert_source(rx, |ev, _, app: &mut App| {
            if let channel::Event::Msg(g) = ev {
                got(app, g);
            }
        });
        if feed.is_ok() {
            app.cut.taker = Taker::start(move |g| drop(tx.send(g)));
        }
    }
    if let Some(t) = &app.cut.taker {
        t.want(app.cut.n, ids, moves, now);
    }
}

fn got(app: &mut App, g: pics::Got) {
    if g.n != app.cut.n || app.st.cut.phase != Phase::Up {
        return;
    }
    if app.st.cut.in_gate() == Some(&g.id) {
        trace("the gate's picture there", app.cut.tapped.unwrap_or(0));
    }
    // (Those about to be in sight once these have come in.)
    if app.st.cut.came(&mut app.cut.had, g.id, g.shot) {
        want(app, film::SOFTLY, None);
    }
    app.dirty_kind(Kind::Cut);
}

/// Alt is up, and that window has the focus.
fn land(app: &mut App, id: &str, key: u32) {
    let there = app.st.cut.clips.iter().find(|w| w.id == id).map(|w| (w.full, w.middle));
    if let (Some((false, (x, y))), Some(gate), true) = (there, app.st.cut.in_gate(), since(key).is_none_or(|ms| ms < LATE)) {
        if gate == id && app.wins.iter().any(|w| w.kind == Kind::Cut && w.sent()) {
            let (sx, sy, w, h) = app.cut.screen;
            app.st.cut.toward = (x - (sx + w / 2) as f32, y - (sy + h) as f32 + FilmView::MIDDLE);
            app.st.cut.leave(Phase::Given);
        }
    }
    trace("landed", key);
    leave(app);
}

/// For the trace: a frame that shows the last tap has been sent.
fn shown(app: &mut App) {
    if let Some(key) = app.cut.tapped.take_if(|_| app.st.cut.phase == Phase::Up && app.st.cut.drawn == app.st.cut.now() && app.wins.iter().any(|w| w.kind == Kind::Cut && w.sent())) {
        trace("a frame of the tap sent", key);
    }
}

/// The film goes, if it is there.
pub fn leave(app: &mut App) {
    let h = std::mem::take(&mut app.cut);
    app.cut.n = h.n.wrapping_add(1);
    app.cut.taker = h.taker;
    for t in [h.come, h.lost].into_iter().flatten() {
        app.lp.remove(t);
    }
    if let (true, Some(t)) = (h.on, &app.cut.taker) {
        t.want(app.cut.n, vec![], Duration::ZERO, None);
    }
    film::leave::<Windows>(app, Kind::Cut);
}

/// Off the screen at once: the session locks, or a picture is taken.
pub fn off(app: &mut App) {
    leave(app);
    app.close_kind(Kind::Cut);
    app.st.cut.clear();
}

/// Whether there is anything of it, on screen or only in memory.
pub fn any(app: &App) -> bool {
    app.cut.on || app.wins.iter().any(|w| w.kind == Kind::Cut)
}

/// After every round of drawing: once it has faded, it and its pictures go.
pub fn sweep(app: &mut App) {
    shown(app);
    if film::orphan::<Windows>(app, Kind::Cut) {
        leave(app);
    }
    film::sweep::<Windows>(app, Kind::Cut);
}

fn wait(app: &mut App) {
    if let Some(t) = app.cut.lost.take() {
        app.lp.remove(t);
    }
    let t = app.lp.insert_source(Timer::from_duration(LOST), |_, _, app: &mut App| {
        app.cut.lost = None;
        leave(app);
        TimeoutAction::Drop
    });
    app.cut.lost = t.ok();
}
