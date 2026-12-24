// Take: a few seconds of film you can pick up. `dotshell msg take` freezes
// the screens as a screenshot does (contact/), its box a piece of film with
// red marks. On release the screen is live again and that part of it is
// filmed, dots round it, until the key comes once more or the time in the
// bar is clicked. The film is in ~/Videos from then on, and a print of it
// lands where the screenshots' do: drag it into any app, click it to have it
// on the clipboard, hold it down to throw it away.
//
//   reel.rs   what a recording goes through, as a table
//   child.rs  the recorder, and the file it makes
//   marks.rs  the dots round what is filmed
//
// Nothing of ours is in the film that is not on the desktop anyway: the
// recorder starts once the compositor has let go of the frozen screens, and
// the dots' surfaces end where the film begins. The bar says that something
// is filmed for as long as there is a recorder.
pub mod child;
pub mod marks;
pub mod reel;
#[cfg(test)]
mod tests;

use crate::app::{App, Kind};
use crate::contact::{self, hand, Print};
pub use child::RATE;
use marks::{LampView, Marks, MarksView};
use reel::{Do, Ev, How, Phase, Reel};
use smithay_client_toolkit::reexports::{
    calloop::{
        channel,
        timer::{TimeoutAction, Timer},
    },
    client::{
        protocol::wl_callback::{self, WlCallback},
        Connection, Dispatch, Proxy, QueueHandle,
    },
};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// A film ends by itself after this: one that long has been forgotten.
const MOST: Duration = Duration::from_secs(15 * 60);
/// Without this much room on the disk none begins, and one that runs ends.
const ROOM: u64 = 600 << 20;
/// A recorder that has no picture by then will not have one: the first one
/// has another to take over from it, the other may only be slow (one that
/// cannot is gone at once, and says so).
fn start(how: How) -> Duration {
    Duration::from_millis(if how == How::Gpu { 900 } else { 2500 })
}
/// Two presses in this are one.
const TWICE: Duration = Duration::from_millis(500);
/// How long it may take over the end of its file, until it is told again,
/// and then until it is made to.
const STOP: Duration = Duration::from_millis(1500);

/// A film that is ready, and something else has the screen.
struct Late {
    reel: Reel,
    film: PathBuf,
    frames: Vec<tiny_skia::Pixmap>,
    broke: bool,
}

#[derive(Default)]
pub struct Take {
    pub reel: Option<Reel>,
    pub marks: Option<Marks>,
    /// The recorder's file.
    pub raw: PathBuf,
    /// The pictures a film plays, until its print is there.
    plays: Option<(PathBuf, Vec<tiny_skia::Pixmap>)>,
    /// A film whose print is still to come.
    late: Option<Late>,
    /// When the last one was told to end.
    ended: Option<Instant>,
    /// Why it ended, if not by you.
    why: Option<&'static str>,
    ids: u32,
}

/// What the default output plays, by the name that can be listened to. None:
/// nothing can be, and then the recorder is asked for no sound at all: it
/// would have the default source's, a microphone.
pub fn hears(s: &crate::audio::Sound) -> Option<String> {
    s.sinks.iter().find(|k| k.active)?.monitor.clone()
}

/// Who listens to what has changed. The recorder can only have been led to
/// an output's monitor; should anything have put it elsewhere, it ends there
/// and then, and nothing it heard is in the film.
pub fn ears(app: &mut App) {
    let Some(pid) = child::pid(app) else { return };
    let hears = app.st.sound.ears.contains(&pid);
    let Some(r) = app.st.take.reel.as_mut().filter(|r| hears && !r.mic) else { return };
    r.heard();
    child::hush(&app.st.take.raw);
    child::signal(app, libc::SIGKILL);
    app.dirty_all();
}

/// A box was let go of, or a window clicked: these pixels of this screen.
pub fn begin(app: &mut App, monitor: &str, cut: [u32; 4]) {
    let now = Instant::now();
    let found = app.st.contact.sel.as_ref().and_then(|s| s.field(monitor)).map(|f| (f.px, f.size));
    let asked = app.st.contact.sel.as_ref().is_some_and(|s| s.sound);
    let sound = hears(&app.st.sound).filter(|_| asked);
    let deaf = asked && sound.is_none();
    let at = app.output_named(monitor).and_then(|o| app.outputs.info(&o)?.logical_position);
    // The screens are live again, all of them, whatever comes of it.
    if let Some(s) = app.st.contact.sel.as_mut() {
        s.leave(None, now);
    }
    app.dirty_kind(Kind::Select);
    let (Some((px, size)), Some(at)) = (found, at) else { return };
    if app.st.take.reel.is_some() {
        return;
    }
    let Some(dir) = child::folder().filter(|d| std::fs::create_dir_all(d).is_ok()) else { return say(app, false, "Not recorded", "There is no folder for videos.") };
    if child::room(&dir).is_none_or(|r| r < ROOM) {
        return say(app, false, "Not recorded", "The disk is full.");
    }
    let (area, even) = reel::fit(cut, px, size);
    let place = [area[0] as f32, area[1] as f32, (area[0] + area[2]) as f32, (area[1] + area[3]) as f32];
    let t = &mut app.st.take;
    t.ids += 1;
    t.why = None;
    t.raw = child::fresh(&dir);
    let area = [area[0] + at.0, area[1] + at.1, area[2], area[3]];
    t.reel = Some(Reel { id: t.ids, monitor: monitor.into(), area, px: even, k: px.0 as f32 / size.0.max(1.0), sound, deaf, mic: false, place, size, phase: Phase::Clearing, how: None, since: None, until: None });
    app.close_kind(Kind::Marks);
    app.st.take.marks = Some(Marks::new(place, now));
    if let Some(out) = app.output_named(monitor) {
        let sides = marks::sides(place, size);
        if sides.is_empty() {
            look(app);
            app.open(Kind::Marks, out.clone(), Box::new(LampView::new()));
        }
        for side in sides {
            app.open(Kind::Marks, out.clone(), Box::new(MarksView::new(side)));
        }
    }
}

/// A window went fullscreen or back, or you are somewhere else: may be the
/// bar is covered, and its sign.
pub fn look(app: &mut App) {
    let Some(r) = app.st.take.reel.as_ref().filter(|r| marks::sides(r.place, r.size).is_empty()) else { return };
    // (If nobody can say, it may be.)
    let covered = contact::capture::windows().iter().find(|w| w.0 == r.monitor).is_none_or(|w| w.2);
    if let Some(m) = app.st.take.marks.as_mut() {
        m.covered(covered, Instant::now());
    }
    app.dirty_kind(Kind::Marks);
}

/// After every round of drawing: whether the frozen screens are gone, and
/// the dots.
pub fn sweep(app: &mut App) {
    if app.st.take.marks.as_ref().is_some_and(|m| m.gone(Instant::now())) {
        app.st.take.marks = None;
        app.close_kind(Kind::Marks);
    }
    let Some(id) = app.st.take.reel.as_ref().filter(|r| r.phase == Phase::Clearing).map(|r| r.id) else { return };
    if app.shot.is_some() || app.wins.iter().any(|w| w.kind == Kind::Select) {
        return;
    }
    // Their surfaces are destroyed; once the compositor has heard that, no
    // picture it makes has them.
    match app.shm.wl_shm().backend().upgrade() {
        Some(b) => {
            Connection::from_backend(b).display().sync(&app.qh, Cleared(id));
            app.flush();
        }
        None => happens(app, id, Ev::End),
    }
}

/// The compositor has done all that was asked of it before.
pub struct Cleared(u32);

impl Dispatch<WlCallback, Cleared> for App {
    fn event(app: &mut Self, _: &WlCallback, _: wl_callback::Event, what: &Cleared, _: &Connection, _: &QueueHandle<Self>) {
        happens(app, what.0, Ev::Clear);
    }
}

/// `dotshell msg take` while something is filmed, or a click on the bar.
/// False: nothing is, nor was just now (a key pressed twice in its haste
/// asks for no other film).
pub fn end(app: &mut App) -> bool {
    let Some(id) = app.st.take.reel.as_ref().map(|r| r.id) else {
        return app.st.take.ended.is_some_and(|t| t.elapsed() < TWICE);
    };
    app.st.take.ended = Some(Instant::now());
    happens(app, id, Ev::End);
    true
}

/// The session locks.
pub fn lock(app: &mut App) {
    end(app);
}

/// A screen is no more.
pub fn screen_gone(app: &mut App, monitor: &str) {
    if app.st.take.reel.as_ref().is_some_and(|r| r.monitor == monitor) {
        end(app);
    }
}

/// Something happened to the recording `id`.
pub fn happens(app: &mut App, id: u32, ev: Ev) {
    let now = Instant::now();
    let Some(r) = app.st.take.reel.as_mut().filter(|r| r.id == id) else { return };
    match r.step(ev, now) {
        Do::Nothing => {}
        Do::Start(how) => {
            if let Err(e) = child::start(app, how) {
                eprintln!("dotshell: no recorder ({how:?}): {e}");
                return happens(app, id, Ev::Exit);
            }
            sign(app);
            let _ = app.services.bus.try_send(crate::dbus::Ask::Film(true));
            let phase = Phase::Starting(how);
            after(app, start(how), id, move |app| {
                if app.st.take.reel.as_ref().is_some_and(|r| r.phase == phase) {
                    happens(app, id, Ev::Slow);
                }
            });
        }
        Do::Show => {
            if let Some(m) = app.st.take.marks.as_mut() {
                m.on(now);
            }
            app.dirty_kind(Kind::Marks);
            tick(app, id);
        }
        Do::Stop => {
            // (They go when the recorder has gone.)
            if let Some(m) = app.st.take.marks.as_mut() {
                m.off(now);
            }
            app.dirty_kind(Kind::Marks);
            child::signal(app, libc::SIGINT);
            sign(app);
            after(app, STOP, id, move |app| {
                child::signal(app, libc::SIGTERM);
                after(app, STOP, id, move |app| happens(app, id, Ev::Slow));
            });
        }
        Do::Kill => child::signal(app, libc::SIGKILL),
        Do::Drop => {
            over(app, now);
            child::discard(&app.st.take.raw);
        }
        Do::Fail => {
            over(app, now);
            child::discard(&app.st.take.raw);
            say(app, false, "Not recorded", "No recorder would start.");
        }
        Do::Finish { broke } => {
            let Some(r) = over(app, now) else { return };
            if r.mic {
                app.st.take.why = Some("It would have heard a microphone.");
            }
            develop(app, r, broke);
        }
    }
}

/// Later, if that recording is still going on.
fn after(app: &mut App, wait: Duration, id: u32, then: impl FnOnce(&mut App) + 'static) {
    let mut then = Some(then);
    let _ = app.lp.insert_source(Timer::from_duration(wait), move |_, _, app: &mut App| {
        if let Some(f) = then.take().filter(|_| app.st.take.reel.as_ref().is_some_and(|r| r.id == id)) {
            f(app);
        }
        TimeoutAction::Drop
    });
}

/// Once a second while it films: the bar's time, and whether it may go on.
fn tick(app: &mut App, id: u32) {
    let now = Instant::now();
    let Some(r) = app.st.take.reel.as_ref().filter(|r| r.phase == Phase::Filming) else { return };
    let long = r.long(now);
    let full = app.st.take.raw.parent().and_then(child::room).is_some_and(|r| r < ROOM);
    // (Said when it has ended: not in its last pictures.)
    app.st.take.why = if full { Some("The disk is nearly full.") } else { (long >= MOST).then_some("15 minutes is the most.") };
    // (A lock that nobody told us of, too.)
    if long >= MOST || full || crate::idle::locked() {
        return happens(app, id, Ev::End);
    }
    sign(app);
    after(app, Duration::from_millis(1002 - long.subsec_millis() as u64), id, move |app| tick(app, id));
}

/// The bar's sign says what is so, for as long as there is a recorder: it is
/// faint while that has no picture yet, and while it ends.
fn sign(app: &mut App) {
    let now = Instant::now();
    app.st.bar.hears = app.st.take.reel.as_ref().is_some_and(|r| r.sound.is_some() && r.phase != Phase::Clearing);
    app.st.bar.film = app.st.take.reel.as_ref().filter(|r| r.phase != Phase::Clearing).map(|r| {
        let s = r.long(now).as_secs();
        (format!("{}:{:02}", s / 60, s % 60), r.phase != Phase::Filming)
    });
    crate::privacy::apply(app);
}

fn fade(app: &mut App, now: Instant) {
    if let Some(m) = app.st.take.marks.as_mut() {
        m.go(now);
    }
    app.dirty_kind(Kind::Marks);
}

/// There is no recorder any more, and nothing says so.
fn over(app: &mut App, now: Instant) -> Option<Reel> {
    let r = app.st.take.reel.take();
    fade(app, now);
    sign(app);
    let _ = app.services.bus.try_send(crate::dbus::Ask::Film(false));
    r
}

/// The film that waits for its print has none, and that is said.
fn forgo(app: &mut App) {
    if let Some(l) = app.st.take.late.take().filter(|l| !l.broke) {
        say(app, true, "Recorded", &l.film.file_name().unwrap_or_default().to_string_lossy());
    }
}

/// The film is made fit to be given away, and has its print.
fn develop(app: &mut App, r: Reel, broke: bool) {
    // One from before that still waits for its own will not have it.
    forgo(app);
    let raw = app.st.take.raw.clone();
    let (long, how, px, sound, mic) = (r.long(Instant::now()), r.how, r.px, r.sound.is_some(), r.mic);
    let small = Print::photo((r.place[2] - r.place[0], r.place[3] - r.place[1]));
    let (tx, rx) = channel::channel();
    let _ = std::thread::Builder::new().name("film".into()).spawn(move || {
        let small = (small.0 as u32, small.1 as u32);
        let aloud = sound && child::aloud(&raw);
        let (film, first) = child::develop(&raw, Some(long), how, Some(px), sound, small);
        // (A film is without what it heard; the recorder's own file is not.)
        if mic {
            child::discard(&raw);
        }
        let _ = tx.send((film.clone(), first, aloud));
        // (These take longer; it has its print already.)
        let _ = tx.send((film.clone(), child::plays(&film, small), aloud));
    });
    let mut r = Some(r);
    let _ = app.lp.insert_source(rx, move |ev, _, app: &mut App| {
        let channel::Event::Msg((film, frames, aloud)) = ev else { return };
        match r.take() {
            Some(mut r) => {
                // (It was asked for some, and wrote none.)
                if !aloud && r.sound.take().is_some() {
                    r.deaf = true;
                }
                developed(app, r, film, frames, broke)
            }
            None => app.st.take.plays = Some((film, frames)),
        }
        thread(app);
    });
}

/// The pictures it plays are put in its print, if both are there.
fn thread(app: &mut App) {
    let Some((film, _)) = &app.st.take.plays else { return };
    if app.st.take.late.is_some() {
        return;
    }
    let its = matches!(&app.png, Some(hand::Goods::File(f)) if f == film);
    if let (Some(p), Some((_, frames)), true) = (app.st.contact.print.as_mut(), app.st.take.plays.take(), its) {
        p.plays(frames, Instant::now());
        // (Under the pointer already, it begins now.)
        app.dirty_kind(Kind::Print);
    }
}

fn developed(app: &mut App, r: Reel, film: PathBuf, frames: Vec<tiny_skia::Pixmap>, broke: bool) {
    let none = film.extension().is_some_and(|e| e == "mkv") && !child::begun(&film);
    if none {
        let _ = std::fs::remove_file(&film);
    }
    // (Nothing on the lock; it is in its folder.)
    if crate::idle::locked() {
        return;
    }
    if none {
        let why = app.st.take.why.take().unwrap_or("It ended before its first picture was saved.");
        return say(app, false, "Not recorded", why);
    }
    match app.st.take.why.take() {
        Some(why) => say(app, false, "Recording ended", why),
        _ if broke => say(app, false, "Recording broke off", "What there is of it is in the videos folder."),
        None if r.deaf => say(app, false, "Recorded without sound", "The output could not be listened to."),
        None => {}
    }
    forgo(app);
    app.st.take.late = Some(Late { reel: r, film, frames, broke });
    late(app);
}

/// Its print, once nothing is in its way: not into the picture of what is
/// being taken now, nor over a print that is still leaving. (Looked at after
/// every round of drawing: whatever is in its way is drawn as it goes.)
pub fn late(app: &mut App) {
    if app.st.take.late.is_none() {
        return;
    }
    if crate::idle::locked() {
        app.st.take.late = None;
        return;
    }
    if app.asked.is_some() || app.shot.is_some() || app.st.take.reel.is_some() || app.lift.is_some() {
        return;
    }
    // (What is being done on a table is not swept off it.)
    if app.st.bench.as_ref().is_some_and(|t| t.open) {
        return;
    }
    if let Some(p) = app.st.contact.print.as_ref().filter(|p| p.holds() && !p.leaving()) {
        // (One with a cut that is not made stays until something is done.)
        if p.film.as_ref().is_some_and(|f| f.stays) || p.owes() {
            forgo(app);
        }
        return;
    }
    if let Some(p) = &app.st.contact.print {
        if !p.leaving() {
            contact::send_off(app, true);
        }
        if app.st.contact.print.is_some() {
            return;
        }
    }
    let Some(Late { reel: r, film, frames, broke }) = app.st.take.late.take() else { return };
    // None over a fullscreen window, or on a screen that is gone.
    let full = contact::capture::windows().iter().any(|w| w.0 == r.monitor && w.2);
    let print = Print::film(&r.monitor, r.size, r.place, frames).filter(|_| !full && app.output_named(&r.monitor).is_some());
    let Some(mut print) = print else {
        if !broke {
            say(app, true, "Recorded", &film.file_name().unwrap_or_default().to_string_lossy());
        }
        return;
    };
    if broke {
        print.saved = contact::Saved::Failed;
    }
    (print.px, print.k) = (r.px, r.k);
    print.film.iter_mut().for_each(|f| f.sound = r.sound.is_some());
    contact::end(app);
    app.st.contact.print = Some(print);
    contact::send(app, hand::Goods::File(film), &r.monitor);
    thread(app);
    app.dirty_all();
}

/// A print was held down: the film goes to the trash. (A picture has no file.)
pub fn toss(app: &mut App) {
    // (Being cut: only that ends. The film it is cut from is another.)
    if let Some(w) = app.st.contact.print.as_ref().and_then(|p| p.film.as_ref()?.works.as_ref()) {
        w.kid.over();
        app.st.contact.print.iter_mut().for_each(|p| p.leave(Instant::now(), false));
        return app.dirty_kind(Kind::Print);
    }
    // (Nor is it the one that could not be made.)
    if app.st.contact.print.as_ref().is_some_and(|p| p.owes()) {
        app.st.contact.print.iter_mut().for_each(|p| p.leave(Instant::now(), false));
        return app.dirty_kind(Kind::Print);
    }
    let film = match app.png.clone() {
        Some(hand::Goods::File(film)) => film,
        Some(hand::Goods::Picture(_)) => return hand::toss(app),
        None => return,
    };
    let data = std::env::var("XDG_DATA_HOME").ok().filter(|v| !v.is_empty()).map(PathBuf::from).or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/share")));
    let t = crate::when::local(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64));
    let when = format!("{:04}-{:02}-{:02}T{:02}:{:02}:00", t.year, t.month + 1, t.day, t.hour, t.min);
    let done = data.ok_or(std::io::ErrorKind::NotFound.into()).and_then(|d| child::trash(&film, &d, &when));
    if let Some(p) = app.st.contact.print.as_mut() {
        match done {
            Ok(_) => p.leave(Instant::now(), false),
            Err(e) => {
                eprintln!("dotshell: the film was not thrown away: {e}");
                p.kept(Instant::now());
                say(app, false, "Not thrown away", "It is still in the videos folder.");
            }
        }
    }
    app.dirty_kind(Kind::Print);
}

/// What was wrong with the last one is not to be in the next one's film.
pub fn hush(app: &mut App) {
    use crate::notifs::{DIALOG, DISMISSED, TAKE};
    let old: Vec<u32> = app.st.notifs.tracked.iter().map(|n| n.id).filter(|id| (TAKE..DIALOG).contains(id)).collect();
    if !old.is_empty() {
        old.into_iter().for_each(|id| app.st.notifs.close(id, DISMISSED));
        app.dirty_all();
    }
}

/// Something is wrong, or `well`: there is just no print to say it.
pub fn say(app: &mut App, well: bool, what: &str, more: &str) {
    app.st.take.ids += 1;
    let n = crate::notify::Notif {
        id: crate::notifs::TAKE | app.st.take.ids,
        app: "dotshell".into(),
        summary: what.into(),
        body: more.into(),
        actions: vec![],
        // (Seen with Quiet on too.)
        critical: !well,
        resident: false,
        transient: true,
        timeout: 6000,
        tag: Some("take".into()),
        ..Default::default()
    };
    app.st.notifs.incoming(n, Instant::now());
    app.dirty_all();
}
