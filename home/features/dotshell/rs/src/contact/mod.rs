// Contact Print: a screenshot you can pick up. `dotshell msg shot` freezes
// the screens under a lattice of dots; drag a box, or click a window. On
// (or with Print once more, for all of the screen) the picture is on the clipboard as a PNG, before anything moves,
// and a small print of it flies to the bottom right corner: drag it into any
// app, click it to save it as a file, or leave it, and in six seconds it is
// gone with nothing kept.
//
//   capture.rs  the screens' pictures (wlr-screencopy) and the surfaces that
//               show them, frozen; from the message to the pictures' end
//   select.rs   the lattice, the box, the windows
//   loupe.rs    or one pixel of it, and its colour (`dotshell msg pick`)
//   print.rs    the flight and the print
//   hand.rs     what is given away: the clipboard, a drag, a file
//
// The lock ends all of it but the clipboard: what you copied you can still
// paste when you are back.
pub mod capture;
pub mod file;
pub mod hand;
pub mod loupe;
pub mod print;
pub mod select;
#[cfg(test)]
mod tests;

use crate::app::{App, Kind};
use crate::bench;
use crate::gfx::Canvas;
use crate::osd::paint::{stamp, Masks};
use crate::ui::draw::Rgba;
use crate::words;
pub use print::{shrink, FlightView, Print, PrintView, Saved};
#[allow(unused_imports)] // (the tour's)
pub use select::{lattice, Field, Rect, Scrim, Sel, SelectView, To, What};
use std::collections::HashMap;
use smithay_client_toolkit::reexports::calloop::timer::{TimeoutAction, Timer};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Contact {
    /// The screens are frozen.
    pub sel: Option<Sel>,
    /// What each screen's lattice looked like last.
    pub scrims: HashMap<String, Scrim>,
    pub print: Option<Print>,
}

/// What its views ask for.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// The button is down on this screen: a print may come soon.
    Ready(String),
    Cancel,
    /// The loupe: the pointer has moved; so many pixels to the right and
    /// down; it is this one.
    Look,
    Step(i32, i32),
    Pick,
    /// These pixels of this screen (x, y, width, height).
    Take { monitor: String, cut: [u32; 4] },
    /// The pointer pulls the print, from here on its card.
    Drag(f32, f32),
    Save,
    /// It is thrown away: a film's file (take/) goes to the trash, a picture
    /// off the clipboard.
    Toss,
    /// The pencil (bench/); and from the table, done or as before.
    Mark,
    Done,
    Back,
    /// From there too: its words are wanted (words/); these are, on the
    /// clipboard; and where a code leads is opened.
    Words,
    Copy(String),
    Follow(String),
}

/// The shell's 3 px dots, centred on (x, y).
pub fn put(cv: &mut Canvas, mask: &Masks, dots: &[(f32, f32, Rgba)]) {
    match cv {
        Canvas::Cpu(pm) => dots.iter().for_each(|&(x, y, c)| stamp(pm, mask, x, y, c)),
        #[cfg(feature = "gpu")]
        Canvas::Gpu(l) => {
            if !dots.is_empty() {
                l.push(crate::gfx::list::Cmd::Disks(dots.iter().map(|&(x, y, c)| (x, y, 1.5, c)).collect()));
            }
        }
    }
}

impl Contact {
    /// Whether this surface has nothing to draw yet.
    pub fn waits(&self, kind: Kind, now: Instant) -> bool {
        match kind {
            Kind::Flight => self.print.is_none(),
            Kind::Print => !self.print.as_ref().is_some_and(|p| p.landed(now) || p.away()),
            _ => false,
        }
    }

    /// The picture is taken: the lattices go, but for that screen's, which
    /// the print takes along. `full`: a fullscreen window has that screen,
    /// and no print comes in front of it: its
    /// lattice says that the picture is taken. (Unless it is to be marked,
    /// which you asked for.)
    pub fn take(&mut self, monitor: &str, cut: [u32; 4], now: Instant, photo: impl FnOnce(u32, u32) -> tiny_skia::Pixmap) {
        let Some(sel) = self.sel.as_mut() else { return };
        let Some(f) = sel.field(monitor) else { return };
        let (size, place, full, k) = (f.size, f.place(cut), f.full, f.px.0 as f32 / f.size.0.max(1.0));
        if full && sel.to == To::Print {
            return sel.took(monitor, cut, now);
        }
        sel.leave(Some(monitor), now);
        let scrim = self.scrims.get(monitor).cloned().unwrap_or_default();
        let mut p = Print::new(monitor, size, place, scrim, photo);
        (p.px, p.k, p.above) = ((cut[2], cut[3]), k, full);
        self.print = Some(p);
    }
}

pub fn handle(app: &mut App, ask: Ask) {
    match ask {
        Ask::Ready(monitor) => {
            if app.st.contact.sel.as_ref().and_then(|s| s.field(&monitor)).is_some_and(|f| !f.full) && app.st.contact.sel.as_ref().is_some_and(|s| s.to != To::Mark) {
                open_flight(app, &monitor);
            }
        }
        Ask::Cancel => cancel(app),
        Ask::Look => peek(app, None),
        Ask::Step(x, y) => peek(app, Some((x, y))),
        Ask::Pick => pick(app),
        Ask::Take { monitor, cut } => take(app, &monitor, cut),
        Ask::Drag(x, y) => hand::lift(app, (x, y)),
        Ask::Save => hand::save(app),
        Ask::Toss => crate::take::toss(app),
        Ask::Mark => bench::mark(app),
        Ask::Words => words::ask(app, words::What::Words),
        Ask::Copy(text) if !crate::idle::locked() => {
            app.copy(text);
            app.flush();
        }
        Ask::Follow(link) if !crate::idle::locked() => bench::follow(app, &link),
        Ask::Copy(_) | Ask::Follow(_) => {}
        Ask::Done => bench::done(app),
        Ask::Back => {
            bench::back(app);
            app.st.contact.print.iter_mut().filter_map(|p| p.film.as_mut()).for_each(|f| f.stays = false);
        }
    }
}

/// The loupe is where the pointer is, or so many pixels from where it was.
pub fn peek(app: &mut App, by: Option<(i32, i32)>) {
    let Some(s) = app.st.contact.sel.as_mut().filter(|s| !s.over) else { return };
    let under = s.under();
    let pointer = s.pointed();
    let Some((was, l)) = s.loupe.as_mut().map(|l| (l.at.clone(), l)) else { return };
    l.stepped = if by.is_some() { l.stepped.or(pointer) } else { None };
    let Some((m, mut at)) = (if by.is_some() { was.or(under) } else { under }) else { return };
    let Some(px) = s.fields.iter().find(|f| f.monitor == m).map(|f| f.px) else { return };
    if let Some((x, y)) = by {
        let go = |v: u32, by: i32, n: u32| (v as i32 + by).clamp(0, n as i32 - 1) as u32;
        at = (go(at.0, x, px.0), go(at.1, y, px.1));
    }
    let patch = loupe::Loupe::patch(at, px);
    // (The picture is not there yet: it is looked at once it is.)
    let Some(rgba) = app.shot.as_mut().filter(|s| s.shown).and_then(|s| s.cut(&m, patch)) else { return };
    l.sees(at, patch, &rgba, Instant::now());
    l.at = Some((m, at));
    app.dirty_kind(Kind::Select);
}

/// The colour in the middle of the loupe is on the clipboard.
fn pick(app: &mut App) {
    if crate::idle::locked() {
        return purge(app);
    }
    if let Some(c) = app.st.contact.sel.as_mut().and_then(|s| s.picked(Instant::now())) {
        app.copy(loupe::hex(c));
        app.flush();
        app.dirty_kind(Kind::Select);
    }
}

/// The surface the print flies on, under the frozen picture until then. (It
/// is asked for as the button goes down, so that it is there on release.)
fn open_flight(app: &mut App, monitor: &str) {
    if app.wins.iter().any(|w| w.kind == Kind::Flight && w.monitor == monitor) {
        return;
    }
    app.close_kind(Kind::Flight);
    if let Some(out) = app.output_named(monitor) {
        let above = app.st.contact.print.as_ref().is_some_and(|p| p.above);
        app.open(Kind::Flight, out, Box::new(FlightView::new(above)));
    }
}

/// The key for the pencil: whether there is a print it could be meant for.
pub fn mark(app: &mut App) -> bool {
    let now = Instant::now();
    let Some(p) = app.st.contact.print.as_ref().filter(|p| !p.leaving() && !crate::idle::locked()) else { return false };
    if p.landed(now) {
        handle(app, Ask::Mark);
    } else {
        // (Once it has got to its corner.)
        let _ = app.lp.insert_source(Timer::from_duration(Duration::from_millis(500)), |_, _, app: &mut App| {
            handle(app, Ask::Mark);
            TimeoutAction::Drop
        });
    }
    true
}

fn take(app: &mut App, monitor: &str, cut: [u32; 4]) {
    let now = Instant::now();
    if app.st.contact.sel.as_ref().is_none_or(|s| s.over) {
        return;
    }
    if crate::idle::locked() {
        return purge(app);
    }
    if app.st.contact.sel.as_ref().is_some_and(|s| s.film) {
        return crate::take::begin(app, monitor, cut);
    }
    let Some(rgba) = app.shot.as_mut().and_then(|s| s.cut(monitor, cut)) else { return cancel(app) };
    let to = app.st.contact.sel.as_ref().map_or(To::Print, |s| s.to);
    // On the clipboard before anything else happens. (One that is to be
    // marked is not there until it is, nor in the clipboard's history: there
    // may be something on it to hide.)
    let size = (cut[2], cut[3]);
    let rgba = std::sync::Arc::new(rgba);
    let png = hand::encode(rgba.clone(), size);
    if to == To::Print {
        app.copy_picture(png.clone());
        app.flush();
    }
    app.st.contact.take(monitor, cut, now, |w, h| shrink(&rgba, size, (w, h)));
    (app.png, app.negative) = (None, None);
    let place = app.st.contact.sel.as_ref().and_then(|s| s.field(monitor)).map(|f| f.place(cut));
    match place.filter(|_| app.st.contact.print.is_some()) {
        Some(from) if to == To::Mark => {
            app.png = Some(hand::Goods::Picture(png.clone()));
            app.negative = Some(png);
            app.close_kind(Kind::Flight);
            bench::begin(app, from, (rgba, size));
            corner(app, monitor);
        }
        Some(_) => {
            drop(rgba);
            send(app, hand::Goods::Picture(png), monitor);
        }
        None => {}
    }
    app.dirty_all();
}

/// There is a print of this: on its way.
pub fn send(app: &mut App, goods: hand::Goods, monitor: &str) {
    app.png = Some(goods);
    open_flight(app, monitor);
    corner(app, monitor);
    capture::covers_wait(app);
}

/// The surface it has in its corner.
fn corner(app: &mut App, monitor: &str) {
    if let (Some(out), Some(p)) = (app.output_named(monitor), app.st.contact.print.as_ref()) {
        let view = PrintView::new(p);
        app.close_kind(Kind::Print);
        app.open(Kind::Print, out, Box::new(view));
        app.grab_print();
    }
}

/// Escape, another button, or something else that wants the screen.
pub fn cancel(app: &mut App) {
    if let Some(s) = app.st.contact.sel.as_mut().filter(|s| !s.over) {
        s.leave(None, Instant::now());
        app.close_kind(Kind::Flight);
        app.dirty_kind(Kind::Select);
    }
}

/// The flight's first frame is there, under the frozen picture that shows
/// the same: that goes, and the print sets off.
pub fn set_off(app: &mut App) {
    let Some(p) = app.st.contact.print.as_mut().filter(|p| p.born.is_none()) else { return };
    p.born = Some(Instant::now());
    let monitor = p.monitor.clone();
    capture::uncover(app, &monitor);
    app.dirty_kind(Kind::Flight);
}

/// Something is looked at instead of the print, or another comes.
pub fn send_off(app: &mut App, quick: bool) {
    let Some(p) = app.st.contact.print.as_mut() else { return };
    p.leave(Instant::now(), quick);
    bench::shut(app);
    let Some(p) = app.st.contact.print.as_ref() else { return };
    if p.born.is_none() {
        // Nobody has seen it.
        end(app);
    }
    app.dirty_kind(Kind::Flight);
    app.dirty_kind(Kind::Print);
    app.dirty_kind(Kind::Table);
}

/// The print is no more.
pub fn end(app: &mut App) {
    let unborn = app.st.contact.print.take().filter(|p| p.born.is_none());
    if let Some(p) = unborn {
        capture::uncover(app, &p.monitor);
    }
    app.png = None;
    bench::end(app);
    app.close_kind(Kind::Flight);
    app.close_kind(Kind::Print);
    app.st.contact.scrims.clear();
}

/// After every round of drawing: what has faded goes.
pub fn sweep(app: &mut App) {
    let gone: Vec<String> = app.wins.iter().filter(|w| w.kind == Kind::Select && w.view.done()).map(|w| w.monitor.clone()).collect();
    gone.iter().for_each(|m| capture::uncover(app, m));
    capture::lets_go(app);
    crate::take::sweep(app);
    let now = Instant::now();
    if app.st.contact.print.as_ref().is_some_and(|p| p.over(now) && !p.lifted) {
        end(app);
    }
    bench::sweep(app);
    crate::take::late(app);
    capture::go(app);
}

/// A window went fullscreen, or you are somewhere else: no print in front of
/// a fullscreen window.
pub fn look(app: &mut App) {
    let Some(monitor) = app.st.contact.print.as_ref().filter(|p| !p.leaving() && !p.above).map(|p| p.monitor.clone()) else { return };
    if capture::windows().iter().any(|w| w.0 == monitor && w.2) {
        send_off(app, true);
    }
}

/// The session locks: the frozen screens go, and the print.
pub fn purge(app: &mut App) {
    capture::call_off(app);
    bench::end(app);
    app.st.contact = Contact::default();
    for k in [Kind::Select, Kind::Flight, Kind::Print] {
        app.close_kind(k);
    }
    hand::purge(app);
}

/// A screen is no more, and what was on it.
pub fn screen_gone(app: &mut App, monitor: &str) {
    capture::uncover(app, monitor);
    if app.st.contact.print.as_ref().is_some_and(|p| p.monitor == monitor) {
        if app.lift.is_some() {
            // (It is in the pointer's hand, on another by now: that goes on,
            // but there is nowhere to come back to.)
            app.st.contact.print.as_mut().map(|p| p.leave(Instant::now(), true));
        } else {
            end(app);
        }
    }
}
