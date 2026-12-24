// The bench: a print taken out of its corner to be worked on, and put back.
//
// It flies out to the middle of its screen, which is dim for as long; the
// bench has the keyboard and the pointer until it is done or left, by whatever
// (Escape, another workspace, the lock), and then at once no longer. Done, what
// has become of it is what one pastes, and the print flies back as that.
//
//   table.rs  the place: the surface, the row of signs, the keys
//   steps.rs  what was done there, to be undone
//   on.rs     what lies on it, whichever it is
//   marks/    a screenshot to be marked. With the pointer on a print its
//             pencil brings it here, or E in the lattice
//   film/     a film to be cut, which its print's scissors bring here
//   signs.rs  the signs' dots
pub mod film;
pub mod marks;
pub mod on;
pub mod signs;
pub mod steps;
pub mod table;
#[cfg(test)]
mod tests;

use crate::app::{App, Kind};
use crate::contact::hand::{Goods, Png};
use crate::contact::{capture, Rect};
use crate::state::State;
use crate::words::What;
use smithay_client_toolkit::reexports::calloop::channel;
use smithay_client_toolkit::reexports::calloop::timer::{TimeoutAction, Timer};
use film::Film;
use marks::{Made, Marks, Raw};
use on::On;
use std::sync::Arc;
use std::time::{Duration, Instant};
use table::{Table, TableView};

/// The table's first frame, seen or not.
const HIDDEN: Duration = Duration::from_millis(120);

/// The pencil: the print in its corner is to be marked. Or the scissors.
pub fn mark(app: &mut App) {
    let Some(p) = app.st.contact.print.as_ref().filter(|p| !p.leaving() && !p.away() && !p.lifted && !p.works()) else { return };
    let monitor = p.monitor.clone();
    if p.film.is_some() {
        return cut(app, &monitor);
    }
    let Some(png) = app.negative.clone().or_else(|| match &app.png {
        Some(Goods::Picture(p)) => Some(p.clone()),
        _ => None,
    }) else { return };
    app.negative = Some(png.clone());
    if !open(app, &monitor, None) {
        return;
    }
    // The picture as it was, from its PNG.
    let (tx, rx) = channel::channel::<Option<Raw>>();
    let of = png.clone();
    let _ = std::thread::Builder::new().name("lay".into()).spawn(move || {
        let _ = tx.send(png.get().and_then(|d| crate::contact::hand::decode(&d)).map(|(px, size)| (Arc::new(px), size)));
    });
    let _ = app.lp.insert_source(rx, move |ev, _, app: &mut App| {
        if let channel::Event::Msg(raw) = ev {
            laid(app, &of, raw);
        }
    });
}

fn cut(app: &mut App, monitor: &str) {
    let had = app.st.contact.print.as_ref().and_then(|p| p.film.as_ref()?.cut.clone());
    // (Or something has come to it that is.)
    let loud = app.st.contact.print.as_ref().is_some_and(|p| p.film.as_ref().is_some_and(|f| f.sound)) || had.as_ref().is_some_and(|c| c.uses().any(|r| r.sound));
    let gone = had.as_ref().and_then(|c| c.uses().find(|r| !r.there())).map(|r| film::write::gone(&r.path));
    let Some(Goods::File(film)) = app.png.clone() else { return };
    let lie = |shown| On::Film(Box::new(Film::new(film, shown, had, loud)));
    if !open_with(app, monitor, None, film::strip::foot(loud), lie) {
        return;
    }
    if let Some(g) = gone {
        crate::take::say(app, false, "Not there", &g);
    }
    let Some(f) = app.st.bench.as_mut().and_then(|t| t.on.film_mut()) else { return };
    let (id, Some(rx)) = (f.id, f.listen()) else { return };
    let _ = app.lp.insert_source(rx, move |ev, _, app: &mut App| {
        let channel::Event::Msg(seen) = ev else { return };
        let now = Instant::now();
        // (Another's by now, or one that is on its way out.)
        let Some(t) = app.st.bench.as_mut().filter(|t| t.open) else { return };
        let was = t.on.laid();
        let Some(f) = t.on.film_mut().filter(|f| f.id == id) else { return };
        let not = if let film::eyes::Seen::Others { not, by, .. } = &seen { not.clone().filter(|_| f.waits_for(*by)) } else { None };
        if !f.takes(seen, now) {
            back(app);
            return crate::take::say(app, false, "Not a film", "It can't be cut.");
        }
        if !was && t.on.laid() && t.seen {
            app.st.contact.print.iter_mut().for_each(|p| p.go_on(now));
        }
        app.dirty_kind(Kind::Table);
        if let Some((what, more)) = not {
            crate::take::say(app, false, what, &more);
        }
    });
}

/// There is a film on the bench that others can go to.
pub fn film_there(app: &mut App) -> Option<&mut Film> {
    app.st.bench.as_mut().filter(|t| t.open && t.seen && t.on.laid())?.on.film_mut()
}

/// Where on the strip.
pub enum Whither {
    /// After the piece the playhead is in.
    Head,
    /// Before that one, or at the end.
    Before(Option<u32>),
}

/// These came by hand, as a list of addresses.
pub fn bring(app: &mut App, list: &[u8], to: Whither) {
    let (films, not) = crate::contact::hand::paths(&String::from_utf8_lossy(list));
    let Some(f) = film_there(app) else { return };
    let before = match to {
        Whither::Head => f.after(),
        Whither::Before(id) => id,
    };
    f.bring(films, before);
    app.dirty_kind(Kind::Table);
    if let Some(n) = not {
        crate::take::say(app, false, "Not a film", &n);
    }
}

fn laid(app: &mut App, of: &Arc<Png>, raw: Option<Raw>) {
    // (Another print's by now.)
    if !app.negative.as_ref().is_some_and(|n| Arc::ptr_eq(n, of)) {
        return;
    }
    let (Some(t), Some(p)) = (app.st.bench.as_mut().filter(|t| !t.on.laid()), app.st.contact.print.as_mut()) else { return };
    match raw {
        Some(raw) => {
            t.on.lay(raw, t.grows());
            if t.seen && t.open {
                p.go_on(Instant::now());
            }
            app.dirty_kind(Kind::Table);
            crate::words::ask(app, What::Codes);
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
        if let Some(t) = app.st.bench.as_mut() {
            t.on.lay(raw, t.grows());
        }
        crate::words::ask(app, What::Codes);
    } else {
        // (There is no such screen any more.)
        crate::contact::end(app);
    }
}

fn open(app: &mut App, monitor: &str, from: Option<Rect>) -> bool {
    let Some((px, k, steps)) = app.st.contact.print.as_ref().map(|p| (p.px, p.k, p.steps.clone())) else { return false };
    open_with(app, monitor, from, 0.0, |shown| On::Marks(Box::new(Marks::new(px, k, shown, steps))))
}

fn open_with(app: &mut App, monitor: &str, from: Option<Rect>, foot: f32, on: impl FnOnce((i32, i32)) -> On) -> bool {
    let (Some(out), Some(p)) = (app.output_named(monitor), app.st.contact.print.as_ref()) else { return false };
    let Some(size) = app.outputs.info(&out).and_then(|i| i.logical_size) else { return false };
    let t = Table::new((size.0 as f32, size.1 as f32), p.px, p.k, p.above, from, foot, on);
    app.close_kind(Kind::Table);
    // (A click on the print leaves a dropdown open: this is what it led to.)
    app.close_kind(Kind::Panel);
    let view = TableView::new(&t);
    app.st.bench = Some(t);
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

/// A frame of the table's has been on screen: the first, or perhaps the first
/// with the print in it, which goes from its corner then.
pub fn shown(app: &mut App) {
    if takes(&mut app.st, Instant::now()) {
        app.dirty_kind(Kind::Print);
        app.dirty_kind(Kind::Table);
    }
    seen(app);
}

/// True: with this frame the table has the print, and both begin to move.
pub fn takes(st: &mut State, now: Instant) -> bool {
    let takes = st.bench.as_mut().is_some_and(|t| t.takes(now));
    if let Some(p) = st.contact.print.as_mut().filter(|_| takes) {
        p.sets_out(now);
    }
    takes
}

/// False: it has already.
pub fn sets_off(st: &mut State, now: Instant) -> bool {
    let (Some(t), Some(p)) = (st.bench.as_mut().filter(|t| !t.seen), st.contact.print.as_mut()) else { return false };
    t.comes(now);
    if p.born.is_none() {
        p.born = Some(now);
    } else {
        p.held = !t.on.laid();
        p.go_out(t.place(), now);
    }
    true
}

/// Done: what has become of it is what one pastes now, and the print goes back
/// as that.
pub fn done(app: &mut App) {
    seen(app);
    if crate::idle::locked() {
        return crate::contact::purge(app);
    }
    // (Then the clock: a large picture takes a while to be made, and the way
    // back would be half over.)
    let Some(work) = works(&mut app.st, true, Instant::now()) else { return };
    if let Some(made) = goes_home(&mut app.st, work, Instant::now()) {
        match made {
            Made::Film(order) => film::write::give(app, Some(order)),
            Made::Same if app.st.contact.print.as_ref().is_some_and(|p| p.film.is_some()) => film::write::give(app, None),
            // (The words you have just taken are not put away for a picture
            // that is as it was.)
            Made::Same if app.st.bench.as_ref().and_then(|t| t.on.marks()).is_some_and(|m| m.says.took) => {}
            made => marks::give(app, made),
        }
        lands(app);
    }
}

/// A code on it was clicked: where it leads is opened, by Hyprland (a browser
/// that starts with it is nobody's child here). The picture goes to its
/// corner, with what was drawn on it.
pub fn follow(app: &mut App, link: &str) {
    // (Nothing but a link gets this far, but it comes from a picture.)
    if crate::pocket::host(link).is_none() {
        return;
    }
    let marked = app.st.bench.as_ref().is_some_and(|t| t.on.marked());
    if marked { done(app) } else { back(app) }
    crate::sources::dispatch(&crate::launcher::apps::exec(&format!("xdg-open {}", crate::launcher::apps::sh_quote(link))));
}

/// Escape, or something else that wants the screen: as before. The marks made
/// just now can be had back with Ctrl+Shift+Z.
pub fn back(app: &mut App) {
    seen(app);
    let cuts = app.st.bench.as_ref().is_some_and(|t| t.open && matches!(t.on, On::Film(_)) && t.on.marked());
    if goes_back(&mut app.st, false, Instant::now()).is_some() {
        app.st.contact.print.iter_mut().filter_map(|p| p.film.as_mut()).for_each(|f| f.stays = cuts);
        lands(app);
    }
}

/// The table is shut and the print on its way to its corner, with what was
/// done just now or without. None: there is no open table.
pub fn goes_back(st: &mut State, keep: bool, now: Instant) -> Option<Made> {
    works(st, keep, now).and_then(|w| goes_home(st, w, now))
}

type Work = (Made, Option<tiny_skia::Pixmap>);

fn works(st: &mut State, keep: bool, now: Instant) -> Option<Work> {
    let (Some(t), Some(p)) = (st.bench.as_mut().filter(|t| t.open), st.contact.print.as_ref()) else { return None };
    let made = t.on.ends(keep, now);
    let photo = t.on.photo(&made, p.photo_size());
    Some((made, photo))
}

fn goes_home(st: &mut State, (made, photo): Work, now: Instant) -> Option<Made> {
    let (Some(t), Some(p)) = (st.bench.as_mut().filter(|t| t.open), st.contact.print.as_mut()) else { return None };
    match &t.on {
        On::Marks(m) => p.steps = m.steps.clone(),
        On::Film(m) => {
            if let (Some(f), Some(cut)) = (p.film.as_mut(), m.cut()) {
                f.cut = Some(cut);
            }
        }
    }
    p.come_back(t.is_at(now), photo, now);
    t.shut(now);
    Some(made)
}

fn lands(app: &mut App) {
    app.deafen(Kind::Table);
    // (Its next frame is the first in its corner: the table waits for that.)
    app.renew(Kind::Print);
    app.dirty_kind(Kind::Table);
}

/// Nobody draws or types on it any more, from this moment.
pub fn shut(app: &mut App) {
    if let Some(t) = app.st.bench.as_mut().filter(|t| t.open) {
        t.shut(Instant::now());
        app.deafen(Kind::Table);
    }
}

/// The print is in its corner and on screen there.
pub fn landed(app: &mut App) {
    let home = app.st.contact.print.as_ref().is_some_and(|p| !p.away() && p.landed(Instant::now()));
    if home && app.st.bench.as_ref().is_some_and(|t| !t.open) {
        away(app);
    }
}

/// The table is no more.
pub fn away(app: &mut App) {
    app.st.bench = None;
    app.close_kind(Kind::Table);
}

/// After every round of drawing: neither outlives the print.
pub fn sweep(app: &mut App) {
    let table = app.wins.iter().any(|w| w.kind == Kind::Table);
    if app.st.bench.is_some() && !table {
        // The compositor took it away.
        app.st.bench = None;
        if let Some(p) = app.st.contact.print.as_mut().filter(|p| p.away()) {
            p.come_back([0.0; 4], None, Instant::now());
            p.settle();
            app.renew(Kind::Print);
        }
    } else if table && (app.st.bench.is_none() || app.st.contact.print.is_none()) {
        away(app);
    }
}

/// The print is no more, or the session locks: at once.
pub fn end(app: &mut App) {
    app.negative = None;
    away(app);
}
