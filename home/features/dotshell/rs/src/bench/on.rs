// What lies on the bench: a screenshot to be marked, or a film to be cut.
// The table asks it for its signs and hands it what the pointer and the keys
// do; this passes that on to whichever it is.
use super::film::{self, Film};
use super::marks::{self, Made, Marks, Raw};
use crate::contact::{Ask, Rect};
use crate::gfx::Canvas;
use crate::osd::paint::Masks;
use crate::ui::draw::Rgba;
use crate::ui::text::Text;
use crate::view::Key;
use smithay_client_toolkit::reexports::protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::Shape;
use std::time::Instant;
use tiny_skia::Pixmap;

pub enum On {
    Marks(Box<Marks>),
    Film(Box<Film>),
}

/// One of its signs.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sign {
    Marks(marks::Sign),
    Film(film::Sign),
}

impl Sign {
    /// It shows with a plate behind it that the pointer is there, or that it
    /// is the one.
    pub fn plate(self) -> bool {
        match self {
            Sign::Marks(s) => s.plate(),
            Sign::Film(_) => true,
        }
    }

    /// The first of its kind.
    pub fn begins(self) -> bool {
        matches!(self, Sign::Marks(s) if s.begins())
    }

    pub fn name(self) -> String {
        match self {
            Sign::Marks(s) => format!("{s:?}"),
            Sign::Film(s) => format!("{s:?}"),
        }
    }
}

impl On {
    pub fn marks(&self) -> Option<&Marks> {
        match self {
            On::Marks(m) => Some(m),
            _ => None,
        }
    }

    pub fn marks_mut(&mut self) -> Option<&mut Marks> {
        match self {
            On::Marks(m) => Some(m),
            _ => None,
        }
    }

    pub fn film_mut(&mut self) -> Option<&mut Film> {
        match self {
            On::Film(f) => Some(f),
            _ => None,
        }
    }

    pub fn lay(&mut self, raw: Raw, grows: bool) {
        if let On::Marks(m) = self {
            m.lay(raw, grows);
        }
    }

    pub fn laid(&self) -> bool {
        match self {
            On::Marks(m) => m.laid(),
            On::Film(f) => f.laid(),
        }
    }

    pub fn lies(&mut self) {
        if let On::Marks(m) = self {
            m.lies();
        }
    }

    /// The room it needs under the picture for itself.
    pub fn foot(&self) -> f32 {
        match self {
            On::Marks(_) => 0.0,
            On::Film(f) => f.tall(),
        }
    }

    pub fn signs(&self) -> Vec<Sign> {
        match self {
            On::Marks(_) => marks::SIGNS.map(Sign::Marks).to_vec(),
            On::Film(f) => f.signs().into_iter().map(Sign::Film).collect(),
        }
    }

    pub fn rows(&self, s: Sign) -> &'static [&'static str] {
        match (self, s) {
            (On::Film(f), Sign::Film(s)) => f.sign(s),
            (_, Sign::Marks(s)) => s.rows(),
            _ => &[],
        }
    }

    /// What a sign is, and the key that does the same.
    pub fn says(&self, s: Sign) -> (&'static str, &'static str) {
        match (self, s) {
            (_, Sign::Marks(s)) => s.says(),
            (On::Film(f), Sign::Film(s)) => f.says(s),
            _ => ("", ""),
        }
    }

    pub fn chosen(&self, s: Sign) -> bool {
        matches!((self, s), (On::Marks(m), Sign::Marks(s)) if m.chosen(s))
    }

    pub fn color(&self, s: Sign, over: bool) -> Rgba {
        match (self, s) {
            (On::Marks(m), Sign::Marks(s)) => m.color(s, over),
            (On::Film(f), Sign::Film(s)) => f.color(s, over),
            _ => crate::theme::OVERLAY1,
        }
    }

    /// How much of its room this one has: one may only be on its way.
    pub fn room(&self, s: Sign) -> f32 {
        match (self, s) {
            (On::Film(f), Sign::Film(s)) => f.room(s),
            _ => 1.0,
        }
    }

    /// What is under it may need more room than before, by now.
    pub fn grows(&mut self, now: Instant) {
        if let On::Film(f) = self {
            f.grows(now);
        }
    }

    pub fn sized(&mut self, size: (i32, i32), now: Instant) {
        if let On::Film(f) = self {
            f.sized(size, now);
        }
    }

    /// It has something open of its own, that Escape and Enter are for first.
    pub fn first(&mut self, k: &Key, now: Instant) -> bool {
        match self {
            On::Marks(m) => m.first(k),
            On::Film(f) => f.shelf_key(k, now),
        }
    }

    /// The same for another button of the pointer.
    pub fn shuts(&mut self, now: Instant) -> bool {
        let Some(f) = self.film_mut().filter(|f| f.shelf.open) else { return false };
        f.shelf.shut(now);
        true
    }

    /// That is called off. False: there is nothing.
    pub fn calls_off(&mut self) -> bool {
        self.film_mut().is_some_and(|f| f.calls_off())
    }

    /// It can't be done yet: something is still being read for it.
    pub fn reads(&self) -> bool {
        matches!(self, On::Film(f) if f.reads())
    }

    pub fn does(&mut self, s: Sign, now: Instant) {
        match (self, s) {
            (On::Marks(m), Sign::Marks(s)) => m.does(s),
            (On::Film(f), Sign::Film(s)) => f.does(s, now),
            _ => {}
        }
    }

    pub fn key(&mut self, k: &Key, now: Instant) {
        match self {
            On::Marks(m) => {
                if let Some(s) = m.key(k) {
                    m.does(s);
                }
            }
            On::Film(f) => f.key(k, now),
        }
    }

    /// The button is down on the picture, there in the screen's pixels; `x`
    /// as the shell counts.
    pub fn press(&mut self, at: (f32, f32), x: f32, now: Instant) {
        match self {
            On::Marks(m) => m.press(at),
            On::Film(f) => f.press_picture(x, now),
        }
    }

    /// Or on what it has under the picture, as the shell counts. False: there
    /// is nothing there.
    pub fn press_foot(&mut self, x: f32, y: f32, now: Instant) -> bool {
        self.film_mut().is_some_and(|f| f.press(x, y, now))
    }

    /// The pointer has hold of nothing and is there: on the picture, in the
    /// screen's pixels, and on the screen. None: it is over something else.
    pub fn hover(&mut self, at: Option<((f32, f32), (f32, f32))>, now: Instant) {
        match self {
            On::Marks(m) => m.hover(at.map(|a| a.0)),
            On::Film(f) => f.hover(at.map(|a| a.1), now),
        }
    }

    /// The pointer is at one of its signs.
    pub fn nears(&mut self, s: Sign) {
        if let (On::Marks(m), Sign::Marks(s)) = (self, s) {
            m.nears(s);
        }
    }

    /// What it wants done, by now.
    pub fn asks(&mut self) -> Option<Ask> {
        self.marks_mut()?.says.ask.take()
    }

    /// The pointer pulls: there on the picture, in the screen's pixels, and
    /// there on the screen. False: it has hold of nothing.
    pub fn pull(&mut self, at: (f32, f32), (x, y): (f32, f32), now: Instant) -> bool {
        match self {
            On::Marks(m) => m.pull(at),
            On::Film(f) => f.pull_to(x, y, now),
        }
    }

    pub fn settle(&mut self, now: Instant) {
        match self {
            On::Marks(m) => m.settle(),
            On::Film(f) => f.release(now),
        }
    }

    /// What the pointer looks like. `within`: it is over the picture.
    pub fn points(&self, within: bool) -> Option<Shape> {
        match self {
            On::Marks(m) if m.says.over() && !m.held() => Some(Shape::Pointer),
            On::Marks(m) => (m.held() || within).then_some(if m.says.on { Shape::Text } else { Shape::Crosshair }),
            On::Film(f) => f.grips().map(|g| match g {
                film::Grip::More => Shape::Pointer,
                film::Grip::Head | film::Grip::Picture => Shape::ColResize,
                film::Grip::Loud(_) => Shape::NsResize,
                film::Grip::End(..) => Shape::EwResize,
                film::Grip::Fade(_, false) => Shape::NeswResize,
                film::Grip::Fade(_, true) => Shape::NwseResize,
                film::Grip::Piece(_) if f.held() => Shape::Grabbing,
                film::Grip::Piece(_) => Shape::Grab,
            }),
        }
    }

    /// It is not as it came.
    pub fn marked(&self) -> bool {
        match self {
            On::Marks(m) => m.marked(),
            On::Film(f) => f.marked(),
        }
    }

    pub fn undoes(&self) -> (bool, bool) {
        match self {
            On::Marks(m) => m.undoes(),
            On::Film(f) => f.undoes(),
        }
    }

    pub fn undo(&mut self, now: Instant) {
        match self {
            On::Marks(m) => m.undo(),
            On::Film(f) => f.undo(now),
        }
    }

    pub fn redo(&mut self, now: Instant) {
        match self {
            On::Marks(m) => m.redo(),
            On::Film(f) => f.redo(now),
        }
    }

    /// What has become of it, or as it came.
    pub fn ends(&mut self, keep: bool, now: Instant) -> Made {
        match self {
            On::Marks(m) if keep => m.make(),
            On::Marks(m) => m.forget(),
            On::Film(f) if keep => f.make(now).map_or(Made::Same, Made::Film),
            On::Film(f) => {
                f.forget(now);
                Made::Same
            }
        }
    }

    /// The print's photo of that, if it is another.
    pub fn photo(&self, made: &Made, size: (u32, u32)) -> Option<Pixmap> {
        match self {
            On::Marks(m) => m.photo(made, size),
            On::Film(f) => (*made != Made::Same).then(|| f.photo(size)).flatten(),
        }
    }

    /// `says`: how much is seen of what a picture says.
    pub fn draw(&mut self, cv: &mut Canvas, at: Rect, a: f32, still: bool, says: Option<(f32, &mut Text)>, now: Instant) {
        match self {
            On::Marks(m) => m.draw(cv, at, a, still, says, now),
            On::Film(f) => f.draw(cv, at, a, now),
        }
    }

    /// What it has under the picture, in `area`; `row` is where the signs
    /// are.
    pub fn draw_foot(&mut self, cv: &mut Canvas, mask: &Masks, now: Instant, area: Rect, row: (f32, f32), a: f32) {
        if let On::Film(f) = self {
            f.stands(area);
            f.foot(cv, mask, now, row, a);
        }
    }

    pub fn busy(&self, now: Instant) -> bool {
        match self {
            On::Marks(m) => m.says.busy(now),
            On::Film(f) => f.busy(now),
        }
    }
}
