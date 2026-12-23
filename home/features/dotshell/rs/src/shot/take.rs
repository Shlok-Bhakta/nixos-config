// The tour's recordings: take/ as the shell runs it, with a recorder that
// is no program but a few waits as long as a real one's.
use super::contact::cx;
use super::tour::Hung;
use crate::contact::{shrink, Print, PrintView};
use crate::gfx::Canvas;
use crate::state::State;
use crate::take::marks::{sides, Marks, MarksView};
use crate::take::reel::{fit, Do, Ev, How, Phase, Reel};
use crate::ui::text::Text;
use crate::view::Out;
use std::time::Instant;
use tiny_skia::Pixmap;

type With = (crate::gfx::Backend, u64);

#[derive(Default)]
pub struct Filmer {
    /// What the recorder says, and when.
    says: Vec<(u64, Ev)>,
    sides: Vec<Hung>,
    cut: [u32; 4],
    frames: Vec<Pixmap>,
    snapped: u64,
    /// The film is being made ready until then.
    made: Option<u64>,
}

/// From its start to its first picture, from the end to its exit, and then
/// to a print.
const BEGINS: u64 = 270;
const ENDS: u64 = 60;
const MADE: u64 = 150;

fn photo(cut: [u32; 4], screen: &Canvas) -> Option<Pixmap> {
    let pic = screen.pixmap()?;
    let [x, y, w, h] = cut.map(|v| v as usize);
    let row = pic.width() as usize * 4;
    let rgba: Vec<u8> = (y..y + h).flat_map(|v| pic.data()[v * row + x * 4..][..w * 4].iter().copied()).collect();
    let (pw, ph) = Print::photo((w as f32, h as f32));
    Some(shrink(&rgba, (cut[2], cut[3]), (pw as u32, ph as u32)))
}

impl Filmer {
    #[allow(clippy::too_many_arguments)]
    pub fn begin(&mut self, st: &mut State, text: &mut Text, now: Instant, f: u64, with: With, cut: [u32; 4], screen: &Canvas) {
        let size = (screen.width() as f32, screen.height() as f32);
        let sound = crate::take::hears(&st.sound).filter(|_| st.contact.sel.as_ref().is_some_and(|s| s.sound));
        if let Some(s) = st.contact.sel.as_mut() {
            s.leave(None, now);
        }
        let (a, px) = fit(cut, (screen.width(), screen.height()), size);
        let place = [a[0] as f32, a[1] as f32, (a[0] + a[2]) as f32, (a[1] + a[3]) as f32];
        self.cut = [a[0] as u32, a[1] as u32, px.0, px.1];
        self.frames = photo(self.cut, screen).into_iter().collect();
        st.take.reel = Some(Reel { id: 1, monitor: "DEMO".into(), area: a, px, k: 1.0, sound, deaf: false, mic: false, place, size, phase: Phase::Clearing, how: None, since: None, until: None });
        st.take.marks = Some(Marks::new(place, now));
        self.sides = sides(place, size).into_iter().map(|s| Hung::open(Box::new(MarksView::new(s)), &mut cx(st, text, &mut vec![], now), f, with)).collect();
    }

    /// The key, or the bar. False: nothing is filmed.
    pub fn end(&mut self, st: &mut State, now: Instant, ms: u64) -> bool {
        let on = st.take.reel.is_some();
        if on {
            self.happens(st, now, ms, Ev::End);
        }
        on
    }

    fn happens(&mut self, st: &mut State, now: Instant, ms: u64, ev: Ev) {
        let Some(r) = st.take.reel.as_mut() else { return };
        match r.step(ev, now) {
            Do::Start(How::Gpu) => self.says.push((ms + BEGINS, Ev::Picture)),
            Do::Show => st.take.marks.iter_mut().for_each(|m| m.on(now)),
            Do::Stop => {
                st.take.marks.iter_mut().for_each(|m| m.off(now));
                self.says = vec![(ms + ENDS, Ev::Exit)];
            }
            Do::Drop => {
                st.take.marks.iter_mut().for_each(|m| m.go(now));
                st.take.reel = None;
                self.says.clear();
            }
            Do::Finish { .. } => {
                st.take.marks.iter_mut().for_each(|m| m.go(now));
                self.made = Some(ms + MADE);
            }
            _ => {}
        }
        self.sides.iter_mut().for_each(|h| h.dirty = true);
    }

    /// Its turn of the loop. A print, if one is ready now.
    pub fn turn(&mut self, st: &mut State, now: Instant, ms: u64, frozen: bool) -> Option<(Print, PrintView)> {
        if !frozen && st.take.reel.as_ref().is_some_and(|r| r.phase == Phase::Clearing) {
            self.happens(st, now, ms, Ev::Clear);
        }
        for (_, ev) in self.says.extract_if(.., |s| s.0 <= ms).collect::<Vec<_>>() {
            self.happens(st, now, ms, ev);
        }
        // (take::sign)
        st.bar.film = st.take.reel.as_ref().filter(|r| r.phase != Phase::Clearing && self.made.is_none()).map(|r| {
            let s = r.long(now).as_secs();
            (format!("{}:{:02}", s / 60, s % 60), r.phase != Phase::Filming)
        });
        st.bar.privacy[2] = st.bar.film.is_some();
        st.bar.hears = st.bar.film.is_some() && st.take.reel.as_ref().is_some_and(|r| r.sound.is_some());
        if st.take.marks.as_ref().is_some_and(|m| m.gone(now)) {
            st.take.marks = None;
            self.sides.clear();
        }
        self.made.take_if(|t| *t <= ms)?;
        let r = st.take.reel.take()?;
        let mut p = Print::film("DEMO", r.size, r.place, std::mem::take(&mut self.frames))?;
        p.film.iter_mut().for_each(|f| f.sound = r.sound.is_some());
        let v = PrintView::new(&p);
        Some((p, v))
    }

    /// The screen while it is filmed.
    pub fn picture(&mut self, st: &State, ms: u64, screen: &Canvas) {
        if ms >= self.snapped + 125 && self.frames.len() < 32 && st.take.reel.as_ref().is_some_and(|r| r.phase == Phase::Filming) {
            self.snapped = ms;
            self.frames.extend(photo(self.cut, &screen.snapshot()));
        }
    }

    pub fn purge(&mut self, st: &mut State) {
        st.take = Default::default();
        (st.bar.film, st.bar.hears, st.bar.privacy[2]) = (None, false, false);
        *self = Filmer::default();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render(&mut self, st: &mut State, text: &mut Text, outs: &mut Vec<Out>, now: Instant, f: u64, ms: u64, mut cost: Option<&mut std::io::BufWriter<std::fs::File>>) {
        for h in &mut self.sides {
            h.render(&mut cx(st, text, outs, now), f, ms, cost.as_deref_mut());
        }
    }

    pub fn shown(&self) -> impl Iterator<Item = (&Canvas, i32, i32)> {
        self.sides.iter().filter_map(|h| Some((h.pm.as_ref()?, h.origin().0, h.origin().1)))
    }
}
