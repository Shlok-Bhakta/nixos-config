// The tour's screenshots: contact/ as the shell runs it, without a
// compositor. The screen as it is drawn is what is frozen; the surfaces are
// configured, seen and closed as app.rs has them.
use super::tour::Hung;
use crate::contact::{shrink, Ask, Field, FlightView, Print, PrintView, Rect, Saved, Sel, SelectView};
use crate::gfx::Canvas;
use crate::state::State;
use crate::ui::flow::Glide;
use crate::ui::text::Text;
use crate::view::{Cx, Out, Pointer};
use std::time::Instant;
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
    /// In the pointer's hand, and where it is held.
    icon: Option<(Canvas, (i32, i32))>,
    /// What the print is dropped on takes it.
    pub takes: bool,
    pub aims: Vec<Rect>,
    /// `dotshell msg take` (shot/take.rs).
    pub filmer: super::take::Filmer,
    film: bool,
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
    }

    pub fn cancel(&mut self, st: &mut State, now: Instant) {
        if let Some(s) = st.contact.sel.as_mut().filter(|s| !s.over) {
            s.leave(None, now);
            self.flight = None;
        }
    }

    pub fn purge(&mut self, st: &mut State) {
        st.contact = Default::default();
        self.filmer.purge(st);
        *self = Shoot { aims: std::mem::take(&mut self.aims), takes: self.takes, ..Default::default() };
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
        if let Some(h) = if select { self.select.as_mut() } else { self.print.as_mut() } {
            h.pointer(c, e);
        }
    }

    pub fn handle(&mut self, st: &mut State, text: &mut Text, now: Instant, f: u64, with: With, ask: Ask) {
        let mut outs = vec![];
        match ask {
            Ask::Ready(_) => self.flight = Some(Hung::open(Box::new(FlightView::new()), &mut cx(st, text, &mut outs, now), f, with)),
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
                st.contact.take(&monitor, cut, now, |pw, ph| shrink(&rgba, (cut[2], cut[3]), (pw, ph)));
                if let Some(p) = st.contact.print.as_ref() {
                    let v = PrintView::new(p);
                    self.print = Some(Hung::open(Box::new(v), &mut cx(st, text, &mut outs, now), f, with));
                }
            }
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
        (self.flight, self.print) = (None, None);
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
        if self.print.as_ref().is_some_and(|h| h.sent) {
            self.flight = None;
        }
    }

    /// App::render, and contact::sweep after it.
    #[allow(clippy::too_many_arguments)]
    pub fn render(&mut self, st: &mut State, text: &mut Text, outs: &mut Vec<Out>, now: Instant, f: u64, ms: u64, dirty: bool, mut cost: Option<&mut std::io::BufWriter<std::fs::File>>) {
        use crate::app::Kind;
        if let Some((p, v)) = self.filmer.turn(st, now, ms, self.select.is_some()) {
            st.contact.print = Some(p);
            let with = (crate::gfx::backend(), 1);
            self.flight = Some(Hung::open(Box::new(FlightView::new()), &mut cx(st, text, outs, now), f, with));
            self.print = Some(Hung::open(Box::new(v), &mut cx(st, text, outs, now), f, with));
        }
        self.filmer.render(st, text, outs, now, f, ms, cost.as_deref_mut());
        for (h, kind) in [(self.select.as_mut(), Kind::Select), (self.flight.as_mut(), Kind::Flight), (self.print.as_mut(), Kind::Print)] {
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
        [&self.flight, &self.print].into_iter().flatten().filter_map(|h| Some((h.pm.as_ref()?, h.origin().0, h.origin().1))).collect()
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
        st.contact.print.as_ref().is_some_and(|p: &Print| p.born.is_some() && !p.landed(now))
    }
}
