// The tour's screenshots: contact/ as the shell runs it, without a
// compositor. The screen as it is drawn is what is frozen; the surfaces are
// configured, seen and closed as app.rs has them.
use super::tour::Hung;
use crate::bench;
use crate::bench::film::eyes::{Kid, Seen};
use crate::bench::film::Film;
use crate::bench::marks::{Made, Marks, Raw};
use crate::bench::on::On;
use crate::bench::table::{Table, TableView};
use crate::contact::print::Works;
use crate::contact::{shrink, Ask, Field, FlightView, Print, PrintView, Rect, Saved, Sel, SelectView, To};
use crate::gfx::Canvas;
use crate::state::State;
use crate::ui::flow::Glide;
use crate::ui::text::Text;
use crate::view::{Cx, Out, Pointer};
use crate::words::{self, lay, Reading};
use smithay_client_toolkit::reexports::calloop::channel::Channel;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tiny_skia::{PixmapPaint, Transform};

type With = (crate::gfx::Backend, u64);

#[derive(Default)]
pub struct Shoot {
    /// Asked for; begins when nothing of it is in the way.
    want: bool,
    /// The picture, and what is over it.
    frozen: Option<Canvas>,
    pub select: Option<Hung>,
    pub flight: Option<Hung>,
    pub print: Option<Hung>,
    pub table: Option<Hung>,
    /// The screenshot, and as it is with its marks.
    raw: Option<Raw>,
    marked: Option<Raw>,
    /// It takes so many ms to read (DOTSHELL_TOUR_READ: as long as it does),
    /// and what it will have read by when.
    pub reads: u64,
    reading: Option<(Instant, Vec<lay::Word>)>,
    /// In the pointer's hand, and where it is held.
    icon: Option<(Canvas, (i32, i32))>,
    /// What the print is dropped on takes it.
    pub takes: bool,
    pub aims: Vec<Rect>,
    /// `dotshell msg take` (shot/take.rs).
    pub filmer: super::take::Filmer,
    film: bool,
    /// A film to be cut in place of what is filmed (DOTSHELL_TOUR_FILM=<mp4>),
    /// and until when the new one is written.
    writes: Option<Instant>,
    sees: Option<Channel<Seen>>,
    waits: bool,
    /// Something stands there now, or no longer does.
    pub swapped: bool,
}

pub fn cx<'a>(st: &'a mut State, text: &'a mut Text, out: &'a mut Vec<Out>, now: Instant) -> Cx<'a> {
    Cx { st, text, out, now, screen_w: 1920.0, screen_h: 1080.0 }
}

impl Shoot {
    /// `dotshell msg shot`, or `take`. The pixels it takes at once, if any.
    pub fn ask(&mut self, st: &mut State, now: Instant, film: bool) -> Option<Ask> {
        if let Some(s) = st.contact.sel.as_mut().filter(|s| !s.over) {
            if s.film == film && film {
                return s.whole().map(|(monitor, cut)| Ask::Take { monitor, cut });
            }
            (s.film, self.film) = (film, film);
            self.select.iter_mut().for_each(|h| h.dirty = true);
        }
        if self.want || st.contact.sel.is_some() || self.icon.is_some() {
            return None;
        }
        (self.want, self.film) = (true, film);
        self.send_off(st, now);
        None
    }

    /// It waits for the screen as it is.
    pub fn ready(&self) -> bool {
        self.want && self.flight.is_none() && self.print.is_none()
    }

    pub fn freeze(&mut self, st: &mut State, text: &mut Text, now: Instant, f: u64, with: With, screen: Canvas) {
        self.want = false;
        let size = (screen.width(), screen.height());
        self.frozen = Some(screen);
        let field = Field { monitor: "DEMO".into(), size: (size.0 as f32, size.1 as f32), px: size, aims: self.aims.clone(), full: false, lattice: Glide::still(0.0) };
        let mut sel = Sel::new(vec![field], "DEMO".into());
        sel.film = self.film;
        st.contact.sel = Some(sel);
        st.contact.scrims.clear();
        self.select = Some(Hung::open(Box::new(SelectView::new("DEMO".into())), &mut cx(st, text, &mut vec![], now), f, with));
    }

    /// The print goes, for the launcher or another shot.
    pub fn send_off(&mut self, st: &mut State, now: Instant) {
        if let Some(p) = st.contact.print.as_mut() {
            p.leave(now, true);
        }
        if let Some(t) = st.bench.as_mut().filter(|t| t.open) {
            t.shut(now);
        }
        self.reading = None;
        self.table.iter_mut().for_each(|h| h.dirty = true);
    }

    fn lay(&mut self, st: &mut State, text: &mut Text, now: Instant, f: u64, with: With, from: Option<Rect>) {
        let Some(p) = st.contact.print.as_ref() else { return };
        let film = p.film.as_ref().and_then(|f| Some((std::path::PathBuf::from(std::env::var_os("DOTSHELL_TOUR_FILM")?), f.cut.clone())));
        if p.film.is_some() && film.is_none() {
            return;
        }
        let loud = p.film.as_ref().is_some_and(|f| f.sound);
        let foot = if film.is_some() { bench::film::strip::foot(loud) } else { 0.0 };
        let mut t = Table::new((1920.0, 1080.0), p.px, p.k, false, from, foot, |shown| match film {
            Some((path, had)) => {
                let mut f = Film::new(path, shown, had, loud);
                f.patient = true;
                (self.sees, self.waits) = (f.listen(), true);
                On::Film(Box::new(f))
            }
            None => On::Marks(Box::new(Marks::new(p.px, p.k, shown, p.steps.clone()))),
        });
        if let Some(r) = self.raw.as_ref().filter(|_| p.film.is_none()) {
            t.on.lay(r.clone(), t.grows());
        }
        let v = TableView::new(&t);
        st.bench = Some(t);
        self.table = Some(Hung::open(Box::new(v), &mut cx(st, text, &mut vec![], now), f, with));
    }

    /// bench::done and back.
    pub fn goes_back(&mut self, st: &mut State, keep: bool, now: Instant) {
        self.sets_off(st, now);
        match bench::goes_back(st, keep, now) {
            Some(Made::Marked(px, size)) => self.marked = Some((Arc::new(px), size)),
            Some(Made::Bare) => self.marked = self.raw.clone(),
            Some(Made::Film(o)) if !o.pieces.is_empty() => {
                if let Some(f) = st.contact.print.as_mut().and_then(|p| p.film.as_mut()) {
                    f.works = Some(Works { id: 0, far: 0.0, kid: Kid::default() });
                    self.writes = Some(now);
                }
            }
            _ => {}
        }
        if let Some(h) = self.print.as_mut() {
            (h.sent, h.dirty) = (false, true);
        }
        self.table.iter_mut().for_each(|h| h.dirty = true);
    }

    fn sets_off(&mut self, st: &mut State, now: Instant) {
        if bench::takes(st, now) {
            self.table.iter_mut().chain(&mut self.print).for_each(|h| h.dirty = true);
        }
        if bench::sets_off(st, now) {
            self.uncover(st);
            self.table.iter_mut().chain(&mut self.print).for_each(|h| h.dirty = true);
        }
    }

    fn read(&mut self, st: &mut State, now: Instant) {
        let (Some(p), Some((px, size))) = (st.contact.print.as_mut().filter(|p| !p.leaving() && !p.away()), self.raw.clone()) else { return };
        p.read = Some(Reading::new(now));
        let began = Instant::now();
        let (words, ms) = if std::env::var_os("DOTSHELL_TOUR_READ").is_some() {
            let words = words::at_once(&px, size, p.steps.made(), p.k);
            (words, began.elapsed().as_millis() as u64)
        } else {
            // (Lines of words where there may be none.)
            let (w, h) = (size.0 as f32, size.1 as f32);
            (lay::words(&(0..30).map(|i| format!("5\t1\t1\t1\t{}\t1\t{}\t{}\t{}\t{}\t90\tx\n", i / 6, w * (0.06 + 0.15 * (i % 6) as f32), h * (0.1 + 0.17 * (i / 6) as f32), w * 0.11, h * 0.06)).collect::<String>(), 1.0, 0.0, h), self.reads)
        };
        self.reading = Some((now + Duration::from_millis(ms), words));
    }

    pub fn cancel(&mut self, st: &mut State, now: Instant) {
        if let Some(s) = st.contact.sel.as_mut().filter(|s| !s.over) {
            s.leave(None, now);
            self.flight = None;
        }
    }

    pub fn purge(&mut self, st: &mut State) {
        st.contact = Default::default();
        st.bench = None;
        self.filmer.purge(st);
        *self = Shoot { aims: std::mem::take(&mut self.aims), takes: self.takes, reads: self.reads, ..Default::default() };
    }

    /// The pointer over one of them. While it has the print, the surfaces
    /// hear nothing (a drag has the pointer to itself).
    pub fn pointer(&mut self, c: &mut Cx, select: bool, e: Pointer) {
        if self.icon.is_some() {
            if matches!(e, Pointer::Release { .. }) {
                self.icon = None;
                if self.takes {
                    self.end(c.st);
                } else if let Some(p) = c.st.contact.print.as_mut() {
                    p.lift(false, c.now);
                }
            }
            return;
        }
        // (The table has the whole screen, and the lattice before that.)
        if let Some(h) = if select && self.table.is_some() { self.table.as_mut() } else if select { self.select.as_mut() } else { self.print.as_mut() } {
            h.pointer(c, e);
        }
    }

    pub fn handle(&mut self, st: &mut State, text: &mut Text, now: Instant, f: u64, with: With, ask: Ask) {
        let mut outs = vec![];
        match ask {
            // (Not in the tour.)
            Ask::Look | Ask::Step(..) | Ask::Pick => {}
            Ask::Ready(_) if st.contact.sel.as_ref().is_some_and(|s| s.to == To::Mark) => {}
            Ask::Ready(_) => self.flight = Some(Hung::open(Box::new(FlightView::new(false)), &mut cx(st, text, &mut outs, now), f, with)),
            Ask::Cancel => self.cancel(st, now),
            Ask::Take { cut, .. } if self.film => {
                if let Some(c) = &self.frozen {
                    self.filmer.begin(st, text, now, f, with, cut, c);
                }
            }
            Ask::Take { monitor, cut } => {
                let Some(pic) = self.frozen.as_ref().and_then(|c| c.pixmap()) else { return };
                let (x, y, w, h) = (cut[0] as usize, cut[1] as usize, cut[2] as usize, cut[3] as usize);
                let row = pic.width() as usize * 4;
                let rgba: Vec<u8> = (y..y + h).flat_map(|v| pic.data()[v * row + x * 4..][..w * 4].iter().copied()).collect();
                let to = st.contact.sel.as_ref().map_or(To::Print, |s| s.to);
                let from = st.contact.sel.as_ref().and_then(|s| s.field(&monitor)).map(|f| f.place(cut));
                st.contact.take(&monitor, cut, now, |pw, ph| shrink(&rgba, (cut[2], cut[3]), (pw, ph)));
                if let Some(p) = st.contact.print.as_ref() {
                    let v = PrintView::new(p);
                    self.print = Some(Hung::open(Box::new(v), &mut cx(st, text, &mut outs, now), f, with));
                }
                self.raw = Some((Arc::new(rgba), (cut[2], cut[3])));
                self.marked = self.raw.clone();
                match to {
                    To::Print => {}
                    To::Mark => {
                        self.flight = None;
                        st.contact.print.as_mut().map(|p| p.start_out(now));
                        self.lay(st, text, now, f, with, from);
                    }
                    To::Words => self.read(st, now),
                }
            }
            Ask::Mark => {
                if st.contact.print.as_ref().is_some_and(|p| !p.leaving() && !p.away()) {
                    self.reading = None;
                    st.contact.print.as_mut().map(|p| p.read = None);
                    self.lay(st, text, now, f, with, None);
                }
            }
            Ask::Words => self.read(st, now),
            Ask::Done => self.goes_back(st, true, now),
            Ask::Back => self.goes_back(st, false, now),
            Ask::Drag(x, y) => {
                let Some(p) = st.contact.print.as_mut() else { return };
                self.icon = p.icon((x, y)).map(|(pm, at)| (Canvas::Cpu(pm), at));
                p.lift(true, now);
            }
            Ask::Toss => self.send_off(st, now),
            Ask::Save => {
                if let Some(p) = st.contact.print.as_mut() {
                    p.saved = Saved::Yes(now);
                }
            }
        }
    }

    fn end(&mut self, st: &mut State) {
        st.contact.print = None;
        st.contact.scrims.clear();
        st.bench = None;
        (self.flight, self.print, self.table) = (None, None, None);
        (self.raw, self.marked, self.reading) = (None, None, None);
        self.swapped = true;
    }

    fn uncover(&mut self, st: &mut State) {
        (self.select, self.frozen) = (None, None);
        st.contact.sel = None;
    }

    /// The frame before has been on screen (CompositorHandler::frame).
    pub fn seen(&mut self, st: &mut State, now: Instant) {
        if self.flight.as_ref().is_some_and(|h| h.sent) {
            if let Some(p) = st.contact.print.as_mut().filter(|p| p.born.is_none()) {
                p.born = Some(now);
                self.uncover(st);
                self.flight.iter_mut().for_each(|h| h.dirty = true);
            }
        }
        if self.table.as_ref().is_some_and(|h| h.sent) {
            self.sets_off(st, now);
        }
        if self.print.as_ref().is_some_and(|h| h.sent) {
            self.flight = None;
            if st.bench.as_ref().is_some_and(|t| !t.open) && st.contact.print.as_ref().is_some_and(|p| !p.away() && p.landed(now)) {
                (self.table, st.bench) = (None, None);
                self.swapped = true;
            }
        }
        if self.reading.as_ref().is_some_and(|r| r.0 <= now) {
            if let (Some((_, words)), Some(p)) = (self.reading.take(), st.contact.print.as_mut()) {
                let (at, size) = (p.sharp(now), p.px);
                p.read.iter_mut().for_each(|r| r.found(&words, size, at));
                self.print.iter_mut().for_each(|h| h.dirty = true);
            }
        }
    }

    /// What the films' eyes have seen, all of it that is on its way: the tour
    /// is to be the same every time.
    fn looks(&mut self, st: &mut State, now: Instant) {
        if let Some(w) = self.writes {
            let far = now.saturating_duration_since(w).as_secs_f32() / 1.4;
            if let Some(p) = st.contact.print.as_mut() {
                p.film.iter_mut().filter_map(|f| f.works.as_mut()).for_each(|w| w.far = far);
                if far >= 1.0 {
                    p.worked(true);
                    self.writes = None;
                }
            }
            self.print.iter_mut().for_each(|h| h.dirty = true);
        }
        let (Some(t), Some(rx)) = (st.bench.as_mut().filter(|t| t.open), self.sees.as_ref()) else { return };
        let was = t.on.laid();
        while let Some(f) = t.on.film_mut().filter(|f| f.waits()) {
            let Ok(seen) = rx.recv() else { break };
            f.takes(seen, now);
            self.table.iter_mut().for_each(|h| h.dirty = true);
        }
        if !was && t.on.laid() && t.seen {
            st.contact.print.iter_mut().for_each(|p| p.go_on(now));
        }
    }

    /// App::render, and contact::sweep after it.
    #[allow(clippy::too_many_arguments)]
    pub fn render(&mut self, st: &mut State, text: &mut Text, outs: &mut Vec<Out>, now: Instant, f: u64, ms: u64, dirty: bool, mut cost: Option<&mut std::io::BufWriter<std::fs::File>>) {
        use crate::app::Kind;
        if let Some((p, v)) = self.filmer.turn(st, now, ms, self.select.is_some()) {
            st.contact.print = Some(p);
            let with = (crate::gfx::backend(), 1);
            self.flight = Some(Hung::open(Box::new(FlightView::new(false)), &mut cx(st, text, outs, now), f, with));
            self.print = Some(Hung::open(Box::new(v), &mut cx(st, text, outs, now), f, with));
        }
        self.filmer.render(st, text, outs, now, f, ms, cost.as_deref_mut());
        self.looks(st, now);
        for (h, kind) in [(self.select.as_mut(), Kind::Select), (self.flight.as_mut(), Kind::Flight), (self.print.as_mut(), Kind::Print), (self.table.as_mut(), Kind::Table)] {
            let Some(h) = h else { continue };
            h.dirty |= dirty;
            if !st.contact.waits(kind, now) {
                h.render(&mut cx(st, text, outs, now), f, ms, cost.as_deref_mut());
            }
        }
        if self.select.as_ref().is_some_and(|h| h.view.done()) {
            self.uncover(st);
        }
        if st.contact.print.as_ref().is_some_and(|p| p.over(now) && !p.lifted) {
            self.end(st);
        }
    }

    /// Under the toasts: the flight and the print. Over everything: the
    /// frozen picture with its lattice, and what the pointer holds.
    pub fn low(&self) -> Vec<(&Canvas, i32, i32)> {
        [&self.flight, &self.print, &self.table].into_iter().flatten().filter_map(|h| Some((h.pm.as_ref()?, h.origin().0, h.origin().1))).collect()
    }
    pub fn high(&self) -> Vec<(&Canvas, i32, i32)> {
        let lattice = self.select.as_ref().and_then(|h| h.pm.as_ref());
        self.frozen.iter().chain(lattice).map(|c| (c, 0, 0)).chain(self.filmer.shown()).collect()
    }
    pub fn held(&self, screen: &mut Canvas, x: f32, y: f32) {
        if let Some((c, at)) = &self.icon {
            screen.draw_canvas(x.round() as i32 + at.0, y.round() as i32 + at.1, c, &PixmapPaint::default(), Transform::identity());
        }
    }

    pub fn flying(&self, st: &State, now: Instant) -> bool {
        st.contact.print.as_ref().is_some_and(|p: &Print| p.born.is_some() && !p.landed(now)) || st.bench.is_some()
    }
}
