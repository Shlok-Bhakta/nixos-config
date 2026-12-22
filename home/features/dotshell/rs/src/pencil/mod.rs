// Grease Pencil: a print can be marked, and read. With the pointer on it two
// signs come out at its edge. The pencil: it flies back out of its corner to
// the middle of the screen, where one draws on it, points at things, boxes
// them or hides them; done, the marked picture is on the clipboard and the
// print back in its corner with the marks on it. The letter: the words in it
// are read and are on the clipboard as text. With E or T in the lattice a
// screenshot goes there straight away.
//
//   ink.rs    the marks, and the marked picture's pixels
//   table.rs  where it lies while it is marked
//   signs.rs  the tools' signs
//   words.rs  the reading, and how the print shows it
//   prep.rs   the picture as the reader likes it
//   lay.rs    the words as lines and columns
//
// The marks are the print's for as long as there is one: it can be marked
// again, and what is on it undone. The screenshot under them is kept as it
// was (App::negative), and is given to nobody.
pub mod ink;
pub mod lay;
pub mod prep;
pub mod signs;
pub mod table;
#[cfg(test)]
mod tests;
pub mod words;

use crate::app::{App, Kind};
use crate::contact::hand::{encode, Goods, Png};
use crate::contact::{capture, shrink, Rect};
use crate::state::State;
use smithay_client_toolkit::reexports::calloop::channel;
use smithay_client_toolkit::reexports::calloop::timer::{TimeoutAction, Timer};
use std::sync::Arc;
use std::time::{Duration, Instant};
use table::{Raw, Table, TableView};

/// The table's first frame, seen or not.
const HIDDEN: Duration = Duration::from_millis(120);

/// A PNG's pixels, RGBA.
pub fn decode(png: &[u8]) -> Option<(Vec<u8>, (u32, u32))> {
    let p = image::load_from_memory_with_format(png, image::ImageFormat::Png).ok()?.to_rgba8();
    let size = (p.width(), p.height());
    Some((p.into_raw(), size))
}

/// The pencil: the print in its corner is to be marked.
pub fn mark(app: &mut App) {
    let Some(p) = app.st.contact.print.as_ref().filter(|p| !p.leaving() && !p.away() && !p.lifted && p.film.is_none()) else { return };
    let monitor = p.monitor.clone();
    let Some(png) = app.negative.clone().or_else(|| match &app.png {
        Some(Goods::Picture(p)) => Some(p.clone()),
        _ => None,
    }) else { return };
    words::hush(app);
    app.negative = Some(png.clone());
    if !open(app, &monitor, None) {
        return;
    }
    // The picture as it was, from its PNG.
    let (tx, rx) = channel::channel::<Option<Raw>>();
    let of = png.clone();
    let _ = std::thread::Builder::new().name("lay".into()).spawn(move || {
        let _ = tx.send(png.get().and_then(|d| decode(&d)).map(|(px, size)| (Arc::new(px), size)));
    });
    let _ = app.lp.insert_source(rx, move |ev, _, app: &mut App| {
        if let channel::Event::Msg(raw) = ev {
            laid(app, &of, raw);
        }
    });
}

fn laid(app: &mut App, of: &Arc<Png>, raw: Option<Raw>) {
    // (Another print's by now.)
    if !app.negative.as_ref().is_some_and(|n| Arc::ptr_eq(n, of)) {
        return;
    }
    let (Some(t), Some(p)) = (app.st.pencil.as_mut().filter(|t| !t.laid()), app.st.contact.print.as_mut()) else { return };
    match raw {
        Some(raw) => {
            t.lay(raw);
            if t.seen && t.open {
                p.go_on(Instant::now());
            }
            app.dirty_kind(Kind::Table);
        }
        None => back(app),
    }
}

/// Straight from the lattice: `from` is where it was cut out, and these are
/// its pixels.
pub fn begin(app: &mut App, from: Rect, raw: Raw) {
    let Some(p) = app.st.contact.print.as_mut() else { return };
    p.start_out(Instant::now());
    let monitor = p.monitor.clone();
    if open(app, &monitor, Some(from)) {
        if let Some(t) = app.st.pencil.as_mut() {
            t.lay(raw);
        }
    } else {
        // (There is no such screen any more.)
        crate::contact::end(app);
    }
}

fn open(app: &mut App, monitor: &str, from: Option<Rect>) -> bool {
    let (Some(out), Some(p)) = (app.output_named(monitor), app.st.contact.print.as_ref()) else { return false };
    let Some(size) = app.outputs.info(&out).and_then(|i| i.logical_size) else { return false };
    let t = Table::new((size.0 as f32, size.1 as f32), p.px, p.k, p.above, p.roll.clone(), from);
    app.close_kind(Kind::Table);
    let view = TableView::new(&t);
    app.st.pencil = Some(t);
    app.open(Kind::Table, out, Box::new(view));
    let _ = app.lp.insert_source(Timer::from_duration(HIDDEN), |_, _, app: &mut App| {
        seen(app);
        TimeoutAction::Drop
    });
    true
}

/// The table is on screen, with nothing on it yet (or with what the frozen
/// screen under it shows): the print sets off for it.
pub fn seen(app: &mut App) {
    let Some(p) = app.st.contact.print.as_ref() else { return };
    let (monitor, frozen) = (p.monitor.clone(), p.born.is_none());
    if !sets_off(&mut app.st, Instant::now()) {
        return;
    }
    if frozen {
        capture::uncover(app, &monitor);
    }
    app.dirty_kind(Kind::Table);
    app.dirty_kind(Kind::Print);
}

/// False: it has already.
pub fn sets_off(st: &mut State, now: Instant) -> bool {
    let (Some(t), Some(p)) = (st.pencil.as_mut().filter(|t| !t.seen), st.contact.print.as_mut()) else { return false };
    t.comes(now);
    if p.born.is_none() {
        p.born = Some(now);
    } else {
        p.held = !t.laid();
        p.go_out(t.place(), now);
    }
    true
}

/// Done: the marked picture is what one pastes now, and the print goes back
/// with the marks on it.
pub fn done(app: &mut App) {
    seen(app);
    if crate::idle::locked() {
        return crate::contact::purge(app);
    }
    let Some(end) = goes_back(&mut app.st, true, Instant::now()) else { return };
    match end {
        Back::Same => {}
        // (All of it undone: that is the screenshot itself.)
        Back::Bare => app.png = app.negative.clone().map(Goods::Picture),
        Back::Marked(px, size) => app.png = Some(Goods::Picture(encode(Arc::new(px), size))),
    }
    if let Some(Goods::Picture(png)) = app.png.clone() {
        app.copy_picture(png);
        app.flush();
    }
    lands(app);
}

/// Escape, or something else that wants the screen: as before. The marks made
/// just now can be had back with Ctrl+Shift+Z.
pub fn back(app: &mut App) {
    seen(app);
    if goes_back(&mut app.st, false, Instant::now()).is_some() {
        lands(app);
    }
}

/// What the print has on it now.
#[derive(Debug, PartialEq)]
pub enum Back {
    Same,
    Bare,
    Marked(Vec<u8>, (u32, u32)),
}

/// The table is shut and the print on its way to its corner, with the marks
/// of just now or without. None: there is no open table.
pub fn goes_back(st: &mut State, keep: bool, now: Instant) -> Option<Back> {
    let (Some(t), Some(p)) = (st.pencil.as_mut().filter(|t| t.open), st.contact.print.as_mut()) else { return None };
    let mut end = Back::Same;
    let mut photo = None;
    if keep {
        t.settle();
        if let Some(px) = t.changed().then(|| t.develop()).flatten() {
            photo = Some(shrink(&px, t.size(), p.photo_size()));
            end = if t.roll.shown().is_empty() { Back::Bare } else { Back::Marked(px, t.size()) };
        }
    } else {
        t.forget();
    }
    p.roll = t.roll.clone();
    p.come_back(t.is_at(now), photo, now);
    t.shut(now);
    Some(end)
}

fn lands(app: &mut App) {
    app.deafen(Kind::Table);
    // (Its next frame is the first in its corner: the table waits for that.)
    app.renew(Kind::Print);
    app.dirty_kind(Kind::Table);
}

/// Nobody draws or types on it any more, from this moment.
pub fn shut(app: &mut App) {
    if let Some(t) = app.st.pencil.as_mut().filter(|t| t.open) {
        t.shut(Instant::now());
        app.deafen(Kind::Table);
    }
}

/// The print is in its corner and on screen there.
pub fn landed(app: &mut App) {
    let home = app.st.contact.print.as_ref().is_some_and(|p| !p.away() && p.landed(Instant::now()));
    if home && app.st.pencil.as_ref().is_some_and(|t| !t.open) {
        away(app);
    }
}

/// The table is no more.
pub fn away(app: &mut App) {
    app.st.pencil = None;
    app.close_kind(Kind::Table);
}

/// After every round of drawing: neither outlives the print.
pub fn sweep(app: &mut App) {
    let there = app.st.contact.print.as_ref().is_some_and(|p| !p.leaving());
    if !there && app.reader.is_some() {
        words::hush(app);
    }
    let table = app.wins.iter().any(|w| w.kind == Kind::Table);
    if app.st.pencil.is_some() && !table {
        // The compositor took it away.
        app.st.pencil = None;
        if let Some(p) = app.st.contact.print.as_mut().filter(|p| p.away()) {
            p.come_back([0.0; 4], None, Instant::now());
            p.settle();
            app.renew(Kind::Print);
        }
    } else if table && (app.st.pencil.is_none() || app.st.contact.print.is_none()) {
        away(app);
    }
}

/// The print is no more, or the session locks: at once.
pub fn end(app: &mut App) {
    app.reader = None;
    app.negative = None;
    away(app);
}

/// One line about what is not possible.
fn say(app: &mut App, what: &str, more: &str) {
    crate::take::say(app, false, what, more);
}
