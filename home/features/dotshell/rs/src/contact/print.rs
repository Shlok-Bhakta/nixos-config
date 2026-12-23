// The print: the picture just taken, small, in the bottom right corner. It
// gets there as dots, one grid of them in the picture's colours, spread over
// where the picture was cut out and drawing together into the print (260
// ms); then the photo comes up over them until no gap is left (180 ms). It
// waits with eight dots under it, one going out every 750 ms, and leaves as
// dust. Clicked, it is a file; held down, the dots turn red one after the
// other, and with the last it is dust, and nowhere to be pasted from either.
//
// How it looks is a function of the time and of a few glides, and two
// surfaces draw it: one as large as the screen while it flies, and a small
// one from when it has landed, which has the pointer. Where one takes over
// from the other they draw the same.
//
// The print of a film (take/) is a piece of film: rows of holes over and
// under the picture, of which the eight count down. Under the pointer it
// plays. It has its file already: clicked, that is on the clipboard; held
// down, its holes turn red as the dots do, and its file goes to the trash.
//
// With the pointer on it, it has a sign at its left edge. A screenshot's is a
// pencil, and it flies back out to be marked and read (bench/). A film's is
// scissors: it is cut there, and while the new film is written its eight
// holes say how far that is.
use super::select::{Rect, Scrim};
use super::{put, Ask};
use crate::bench::film::{eyes::Kid, Cut, SCISSORS};
use crate::bench::{marks::ink::Mark, signs, steps::Steps};
use crate::gfx::{Canvas, Pic};
use crate::osd::paint::Masks;
use crate::theme::*;
use crate::hints;
use crate::ui::draw::Rgba;
use crate::ui::flow::{Curve, Glide};
use crate::ui::{rrect, rrect_border};
use crate::view::{out_cubic, Cx, Out, Pointer, Spec, View, BTN_LEFT};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::time::{Duration, Instant};
use tiny_skia::{Pixmap, PixmapPaint, Transform};

/// The photo is no larger than this, and its card no smaller than the eight
/// dots need.
const MOST: (f32, f32) = (240.0, 150.0);
const LEAST: (f32, f32) = (76.0, 28.0);
const PAD: f32 = 8.0;
/// From the card to the screen's edges, and the air its dust has on the
/// other two sides.
const EDGE: f32 = 16.0;
const AIR: f32 = 32.0;
/// The shell's dot.
const P: f32 = 4.0;
const LAMPS: u32 = 8;
const LAMP_STEP: f32 = 8.0;

/// What a print has at its edge for the pointer: the dots, their colour, and
/// what a click there asks for. A screenshot can be marked.
/// (and what it is called.)
type Sign = (&'static [&'static str], Rgba, Ask, &'static str);
const PICTURE: &[Sign] = &[(signs::PENCIL, RED, Ask::Mark, "Draw, or copy text")];
/// A film can be cut.
const FILM: &[Sign] = &[(SCISSORS, LAVENDER, Ask::Mark, "Cut it")];

/// It has landed, and it is a photo.
pub const LAND: f32 = 260.0;
pub const SHARP: f32 = 440.0;
/// The last dot sets off this much after the first.
const LATE: f32 = 50.0;
/// The lattice it leaves behind.
const FADE: f32 = 100.0;
const LAMP: Duration = Duration::from_millis(750);
const DUST: u64 = 200;
/// Something else wants the screen.
const QUICK: u64 = 70;
/// How long it says that it was saved.
const SAID: Duration = Duration::from_millis(450);
/// Further than this with the button down is a drag.
const GRIP: f32 = 6.0;
/// A film's holes: so far from the card's edge and from the picture.
const HEM: f32 = 5.0;
/// Under the pointer a picture of it stays this long, and the last one so
/// much longer before it begins again. With fewer than a few it stays still.
const FRAME: Duration = Duration::from_millis(1000 / crate::take::RATE as u64);
const REST: Duration = Duration::from_millis(600);
const FEW: usize = 4;
/// A sign at its edge, and how it comes out from under the card.
const TAB: (f32, f32) = (31.0, 35.0);
const PEEK: u64 = 120;
/// Going back out it is so much quicker than coming in.
const HASTE: f32 = 1.4;
/// The picture itself is there, or gone, this early in the flight.
pub const TAKES: f32 = 100.0;
/// Held down: a click until then, and thrown away after this much more.
const CLICK: u64 = 350;
const TOSS: u64 = 450;

/// What can be done with a picture's, and as much of it as a small one has
/// room for.
const ALL: &str = "Drag, click to save, hold to delete";
const SHORT: &str = "Hold to delete";

/// What makes a print one of a film.
pub struct Film {
    /// Its start, `take::RATE` a second.
    pub frames: Vec<Pic>,
    /// Plays since then, and how far it was.
    plays: Option<Instant>,
    played: Duration,
    /// Its pieces, if it has been cut; and the new film in the making.
    pub cut: Option<Cut>,
    /// It has sound.
    pub sound: bool,
    pub works: Option<Works>,
    /// The bench was put away by something else, with cuts on it: it stays
    /// until somebody comes back to it.
    pub stays: bool,
}

/// A film that is being written, and how far that is.
pub struct Works {
    pub id: u32,
    pub far: f32,
    pub kid: Kid,
}

struct Grain {
    from: (f32, f32),
    to: (f32, f32),
    c: Rgba,
    wait: f32,
    /// Where it drifts as dust, and how early.
    drift: (f32, f32),
    early: f32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Saved {
    No,
    Yes(Instant),
    Failed,
}

impl Film {
    /// How far it has played. (It goes on from where it was.)
    fn at(&self, now: Instant) -> Duration {
        self.played + self.plays.map_or(Duration::ZERO, |t| now.saturating_duration_since(t))
    }

    /// Which picture, and for how long still.
    fn shows(&self, now: Instant) -> (usize, Duration) {
        let n = self.frames.len();
        if n < FEW {
            return (0, Duration::MAX);
        }
        let all = FRAME * n as u32 + REST;
        let at = Duration::from_nanos((self.at(now).as_nanos() % all.as_nanos()) as u64);
        let i = ((at.as_nanos() / FRAME.as_nanos()) as usize).min(n - 1);
        (i, if i + 1 < n { FRAME * (i as u32 + 1) - at } else { all - at })
    }
}

pub struct Print {
    pub monitor: String,
    /// On the screen.
    pub card: Rect,
    photo_at: (f32, f32),
    photo: Pic,
    grains: Vec<Grain>,
    /// The lattice as it was let go of, which fades while the print flies.
    pub scrim: Scrim,
    /// It set off. None: it lies ready under the frozen picture.
    pub born: Option<Instant>,
    /// The small surface has it.
    settled: bool,
    /// 1: gone, as dust; there is no way back from it once `ended`.
    dust: Glide,
    ended: bool,
    /// 0: in the pointer's hand.
    there: Glide,
    pub lifted: bool,
    pub hover: bool,
    /// The countdown: what it had used when it last stopped.
    used: Duration,
    since: Option<Instant>,
    pub saved: Saved,
    pressed: Option<(f32, f32)>,
    /// How far it is to being thrown away.
    toss: Glide,
    tossed: bool,
    pub film: Option<Film>,
    /// The screenshot's own pixels: how many, and how many to one of the
    /// shell's.
    pub px: (u32, u32),
    pub k: f32,
    /// Over a fullscreen window: you asked for it.
    pub above: bool,
    /// What is drawn on it.
    pub steps: Steps<Mark>,
    /// On its way back out of its corner since then, from so far in its
    /// flight; or out.
    out: Option<(Instant, f32)>,
    /// The table is not ready for the picture.
    pub held: bool,
    /// 1: its signs are out; and the one under the pointer.
    peek: Glide,
    sign: Option<usize>,
}

/// A number for a grain, 0-1, the same every time.
fn chance(n: u32) -> f32 {
    let mut h = n.wrapping_mul(0x9E37_79B9) ^ 0x5bd1_e995;
    h ^= h >> 15;
    h = h.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 13;
    (h & 0xffff) as f32 / 65535.0
}

impl Print {
    /// Of a picture `size` large (as the shell counts) cut out at `from` on a
    /// screen: `shrink` makes the photo in the size it is asked for.
    pub fn new(monitor: &str, screen: (f32, f32), from: Rect, scrim: Scrim, shrink: impl FnOnce(u32, u32) -> Pixmap) -> Print {
        Print::make(monitor, screen, from, scrim, false, shrink)
    }

    /// Of a film, by `frames` of it in the size that photo() says.
    pub fn film(monitor: &str, screen: (f32, f32), from: Rect, frames: Vec<Pixmap>) -> Option<Print> {
        let first = frames.first()?.clone();
        let mut p = Print::make(monitor, screen, from, Scrim::default(), true, |_, _| first);
        p.film = Some(Film { frames: frames.into_iter().map(Pic::new).collect(), plays: None, played: Duration::ZERO, cut: None, works: None, stays: false, sound: false });
        Some(p)
    }

    /// The pictures it plays, which come after it.
    pub fn plays(&mut self, frames: Vec<Pixmap>, now: Instant) {
        if let Some(f) = self.film.as_mut().filter(|_| frames.len() >= FEW) {
            f.frames = frames.into_iter().map(Pic::new).collect();
            // (From the start, which is what it shows.)
            f.played = Duration::ZERO;
            f.plays = f.plays.map(|_| now);
        }
    }

    /// Its film is still being made.
    pub fn works(&self) -> bool {
        self.film.as_ref().is_some_and(|f| f.works.is_some())
    }

    /// It could not be made: what the print shows is in no file. The film it
    /// is from is not that, and is neither given away for it nor thrown away.
    pub fn owes(&self) -> bool {
        self.film.as_ref().is_some_and(|f| f.works.is_none() && f.cut.as_ref().is_some_and(|c| c.due))
    }

    /// Something was done to it that is in no file, nor on the clipboard.
    pub fn holds(&self) -> bool {
        !self.steps.made().is_empty() || self.works() || self.owes() || self.film.as_ref().is_some_and(|f| f.stays)
    }

    /// It is made, or could not be.
    pub fn worked(&mut self, made: bool) {
        let Some(f) = self.film.as_mut() else { return };
        f.works = None;
        self.used = Duration::ZERO;
        self.since = None;
        f.cut.iter_mut().for_each(|c| c.due = !made);
        self.saved = if made { Saved::No } else { Saved::Failed };
    }

    /// It could not be thrown away: it is as it was, and says so.
    pub fn kept(&mut self, now: Instant) {
        self.saved = Saved::Failed;
        self.tossed = false;
        self.toss.go(0.0, now, 0, 120, Curve::Out);
        self.pressed = None;
    }

    /// How large the photo of something so large is.
    pub fn photo((w, h): (f32, f32)) -> (f32, f32) {
        let k = (MOST.0 / w).min(MOST.1 / h).min(1.0);
        ((w * k).round().max(3.0), (h * k).round().max(3.0))
    }

    fn make(monitor: &str, screen: (f32, f32), from: Rect, scrim: Scrim, film: bool, shrink: impl FnOnce(u32, u32) -> Pixmap) -> Print {
        let (w, h) = (from[2] - from[0], from[3] - from[1]);
        let (pw, ph) = Print::photo((w, h));
        let photo = Pic::new(shrink(pw as u32, ph as u32));
        let (iw, ih) = (pw.max(LEAST.0), ph.max(LEAST.1));
        let (over, under) = if film { (HEM + 3.0 + HEM, HEM + 3.0 + HEM) } else { (PAD, PAD + 3.0 + PAD) };
        let (cw, ch) = (iw + 2.0 * PAD, over + ih + under);
        let (x, y) = (screen.0 - EDGE - cw, screen.1 - EDGE - ch);
        let photo_at = (x + PAD + ((iw - pw) / 2.0).floor(), y + over + ((ih - ph) / 2.0).floor());
        let (cols, rows) = ((((pw + 1.0) / P) as u32).max(1), (((ph + 1.0) / P) as u32).max(1));
        let (gx, gy) = (photo_at.0 + ((pw + 1.0 - cols as f32 * P) / 2.0).floor(), photo_at.1 + ((ph + 1.0 - rows as f32 * P) / 2.0).floor());
        let far = (screen.0.powi(2) + screen.1.powi(2)).sqrt();
        let mut grains = Vec::with_capacity((cols * rows) as usize);
        for r in 0..rows {
            for c in 0..cols {
                let n = r * cols + c;
                let f = ((c as f32 + 0.5) / cols as f32, (r as f32 + 0.5) / rows as f32);
                let start = (from[0] + f.0 * w, from[1] + f.1 * h);
                let to = (gx + c as f32 * P + 1.5, gy + r as f32 * P + 1.5);
                // Those nearest the corner set off first, so they never cross.
                let near = 1.0 - ((x - start.0).hypot(y - start.1) / far).min(1.0);
                grains.push(Grain {
                    from: start,
                    to,
                    c: average(&photo, (to.0 - photo_at.0 - 1.5, to.1 - photo_at.1 - 1.5)),
                    wait: (1.0 - near) * LATE,
                    drift: ((chance(n) - 0.65) * 26.0, -4.0 - chance(n ^ 0x55aa) * 22.0),
                    early: chance(n ^ 0x1234),
                });
            }
        }
        Print {
            monitor: monitor.into(),
            card: [x, y, x + cw, y + ch],
            photo_at,
            photo,
            grains,
            scrim,
            born: None,
            settled: false,
            dust: Glide::still(0.0),
            ended: false,
            there: Glide::still(1.0),
            lifted: false,
            hover: false,
            used: Duration::ZERO,
            since: None,
            saved: Saved::No,
            pressed: None,
            toss: Glide::still(0.0),
            tossed: false,
            film: None,
            px: (w as u32, h as u32),
            k: 1.0,
            above: false,
            steps: Steps::default(),
            out: None,
            held: false,
            peek: Glide::still(0.0),
            sign: None,
        }
    }

    /// It goes to the table before it has ever been in its corner.
    pub fn start_out(&mut self, now: Instant) {
        self.out = Some((now, 0.0));
    }

    pub fn photo_size(&self) -> (u32, u32) {
        (self.photo.width(), self.photo.height())
    }

    /// In its corner, without having flown there.
    pub fn settle(&mut self) {
        self.settled = true;
        self.born = self.born.and_then(|b| b.checked_sub(Duration::from_millis(SHARP as u64)));
    }

    /// Off to the table, whose place for it is `at`.
    pub fn go_out(&mut self, at: Rect, now: Instant) {
        let t = self.t(now).min(SHARP);
        self.spread(at);
        self.out = Some((now, t));
        self.hover = false;
        self.pressed = None;
        self.peek.toward(0.0, now, PEEK);
    }

    /// It is out, or on its way there.
    pub fn away(&self) -> bool {
        self.out.is_some()
    }

    /// The table has the picture now: it goes on from where it waited.
    pub fn go_on(&mut self, now: Instant) {
        let t = self.t(now);
        self.held = false;
        self.out = self.out.map(|_| (now, t));
    }

    /// It sets out now: what was before was the wait for the first frame.
    pub fn sets_out(&mut self, now: Instant) {
        self.out = self.out.map(|(_, from)| (now, from));
    }

    /// It is all the way out, from this moment.
    pub fn be_out(&mut self, now: Instant) {
        self.held = false;
        self.out = Some((now, 0.0));
    }

    /// Back to its corner from `at` (or from where it is, if it was not all
    /// the way out), with another photo if it has changed.
    pub fn come_back(&mut self, at: Rect, photo: Option<Pixmap>, now: Instant) {
        let t = self.t(now);
        if let Some(p) = photo {
            self.photo = Pic::new(p);
            if let Some(f) = self.film.as_mut() {
                f.frames = vec![self.photo.clone()];
            }
        }
        self.spread(at);
        self.out = None;
        self.born = now.checked_sub(Duration::from_secs_f32(t / 1000.0)).or(Some(now));
        self.settled = false;
        self.used = Duration::ZERO;
        self.since = None;
        self.saved = Saved::No;
        self.hover = false;
    }

    /// Its grains, between that place on the screen and its corner.
    fn spread(&mut self, from: Rect) {
        let (pw, ph) = (self.photo.width() as f32, self.photo.height() as f32);
        let (cols, rows) = ((((pw + 1.0) / P) as u32).max(1), (((ph + 1.0) / P) as u32).max(1));
        for (n, g) in self.grains.iter_mut().enumerate() {
            let f = (((n as u32 % cols) as f32 + 0.5) / cols as f32, ((n as u32 / cols) as f32 + 0.5) / rows as f32);
            g.from = (from[0] + f.0 * (from[2] - from[0]), from[1] + f.1 * (from[3] - from[1]));
            g.c = average(&self.photo, (g.to.0 - self.photo_at.0 - 1.5, g.to.1 - self.photo_at.1 - 1.5));
        }
    }

    pub fn dust(&self, now: Instant) -> f32 {
        self.dust.get(now)
    }

    /// How much of the picture has left where it flies from.
    pub fn gone(&self, now: Instant) -> f32 {
        let t = (self.t(now) / TAKES).min(1.0);
        t * t * (3.0 - 2.0 * t)
    }

    /// Since it set off, in ms.
    pub fn t(&self, now: Instant) -> f32 {
        if let Some((at, from)) = self.out {
            let least = if self.held { TAKES.min(from) } else { 0.0 };
            return (from - now.saturating_duration_since(at).as_secs_f32() * 1000.0 * HASTE).max(least);
        }
        self.born.map_or(0.0, |b| now.saturating_duration_since(b).as_secs_f32() * 1000.0)
    }

    /// All of it is in its corner: the small surface can have it, and what it
    /// has it keeps to the last grain. (One that goes in mid-flight does so
    /// where it flies.)
    pub fn landed(&self, now: Instant) -> bool {
        self.out.is_none() && (self.settled || self.t(now) >= LAND && self.dust.end() == 0.0)
    }

    pub fn leaving(&self) -> bool {
        self.dust.end() > 0.0
    }

    /// Nothing of it is left.
    pub fn over(&self, now: Instant) -> bool {
        self.dust.get(now) >= 1.0
    }

    /// Off as dust. `quick`: something else is coming.
    pub fn leave(&mut self, now: Instant, quick: bool) {
        self.ended = true;
        self.blow(now, if quick { QUICK } else { DUST });
    }

    fn blow(&mut self, now: Instant, all: u64) {
        let left = 1.0 - self.dust.get(now);
        // (One that is on its way already goes no slower for it.)
        if self.dust.end() == 0.0 || all < DUST {
            self.dust.go(1.0, now, 0, (all as f32 * left) as u64, Curve::Even);
        }
    }

    /// The pointer has it, or it is back.
    pub fn lift(&mut self, up: bool, now: Instant) {
        self.lifted = up;
        self.peek.toward(0.0, now, PEEK);
        // (Nothing is under the pointer while it carries it.)
        if let Some(f) = self.film.as_mut() {
            f.played = f.at(now);
            f.plays = None;
        }
        self.there.toward(if up { 0.0 } else { 1.0 }, now, if up { 60 } else { 160 });
        if !up {
            self.used = Duration::ZERO;
            self.hover = false;
        }
    }

    /// Runs its clock: which dots are lit, and that it goes with the last.
    fn tick(&mut self, now: Instant) {
        if let Saved::Yes(at) = self.saved {
            if now >= at + SAID && self.dust.end() == 0.0 {
                self.leave(now, false);
            }
            return;
        }
        let stays = self.film.as_ref().is_some_and(|f| f.stays);
        let run = !stays && !self.works() && !self.away() && self.t(now) >= SHARP && !self.hover && !self.lifted && self.pressed.is_none() && self.dust.end() == 0.0;
        match (run, self.since) {
            (true, None) => self.since = Some(now),
            (false, Some(s)) => {
                self.used += now.saturating_duration_since(s);
                self.since = None;
            }
            _ => {}
        }
        if run && self.spent(now) >= self.lamp() * LAMPS {
            self.blow(now, DUST);
        }
    }

    /// How long each of its eight burns: with marks on it that were given up,
    /// and can still be had back, much longer.
    fn lamp(&self) -> Duration {
        let more = self.steps.more() || self.film.as_ref().is_some_and(|f| f.cut.as_ref().is_some_and(|c| c.steps.more()));
        if more { LAMP * 5 } else { LAMP }
    }

    fn spent(&self, now: Instant) -> Duration {
        self.used + self.since.map_or(Duration::ZERO, |s| now.saturating_duration_since(s))
    }

    /// How many of the eight are still lit.
    pub fn lit(&self, now: Instant) -> u32 {
        LAMPS - ((self.spent(now).as_millis() / self.lamp().as_millis()) as u32).min(LAMPS)
    }

    /// When it looks another way next, if nothing happens.
    fn next(&self, now: Instant) -> Option<Duration> {
        if let Saved::Yes(at) = self.saved {
            return Some((at + SAID).saturating_duration_since(now));
        }
        if let Some(f) = self.film.as_ref().filter(|f| f.plays.is_some() && f.frames.len() >= FEW) {
            return Some(f.shows(now).1);
        }
        self.since?;
        let spent = self.spent(now);
        Some(self.lamp() * (spent.as_millis() / self.lamp().as_millis()) as u32 + self.lamp() - spent)
    }

    fn enter(&mut self, on: bool, now: Instant) {
        self.hover = on;
        self.sign = self.sign.filter(|_| on);
        if !self.signs().is_empty() {
            self.peek.toward(if on && !self.ended { 1.0 } else { 0.0 }, now, PEEK);
        }
        if let Some(f) = self.film.as_mut() {
            f.played = f.at(now);
            f.plays = on.then_some(now);
        }
        // Caught as it went by itself: it stays.
        if on && self.dust.end() > 0.0 && !self.ended {
            self.dust.go(0.0, now, 0, 120, Curve::Out);
            self.used = Duration::ZERO;
            self.since = None;
        }
    }

    /// (One that is still being made has none.)
    fn signs(&self) -> &'static [Sign] {
        match &self.film {
            None => PICTURE,
            Some(f) if f.works.is_none() => FILM,
            _ => &[],
        }
    }

    /// Where its signs are when they are out, from the card's corner.
    fn tabs(&self) -> Vec<(f32, f32)> {
        let (n, by) = (self.signs().len(), TAB.1 + 2.0);
        let y = ((self.card[3] - self.card[1]) / 2.0).floor() - (n as f32 * by / 2.0).floor() + 1.0;
        (0..n).map(|i| (-TAB.0, y + i as f32 * by)).collect()
    }

    /// The sign at this place, from the card's corner.
    fn tab_at(&self, x: f32, y: f32) -> Option<usize> {
        if self.peek.end() < 1.0 {
            return None;
        }
        self.tabs().iter().position(|t| x >= t.0 && x < t.0 + TAB.0 && y >= t.1 - 1.0 && y < t.1 + TAB.1 + 1.0)
    }

    /// What can be done with it, or with the sign the pointer is at.
    fn says(&self) -> Option<&'static str> {
        if !self.hover || self.ended || self.lifted || self.pressed.is_some() || self.works() {
            return None;
        }
        if let Some(s) = self.sign.and_then(|i| self.signs().get(i)) {
            return Some(s.3);
        }
        match (self.saved, &self.film) {
            (Saved::Yes(_), _) => None,
            (Saved::Failed, _) => Some("Click to try again"),
            (Saved::No, None) => Some(ALL),
            (Saved::No, Some(_)) => Some("Drag it out, hold to delete"),
        }
    }

    pub fn busy(&self, now: Instant) -> bool {
        self.peek.busy(now)
            || self.away() && self.t(now) > 0.0
            || self.born.is_some() && !self.away() && self.t(now) < SHARP || self.dust.busy(now) || self.there.busy(now) || self.toss.busy(now)
    }

    /// The button is down on it, or no longer. True: that was a click.
    fn hold(&mut self, down: bool, now: Instant) -> bool {
        if self.tossed {
            return false;
        }
        if down {
            // (A picture that is a file by now is on its way out as it is.)
            if self.film.is_some() || !matches!(self.saved, Saved::Yes(_)) {
                self.toss.go(1.0, now, CLICK, TOSS, Curve::Even);
            }
            return false;
        }
        let click = self.toss.get(now) <= 0.0;
        self.toss.go(0.0, now, 0, 120, Curve::Out);
        click
    }

    /// It has been held down to the end: once.
    fn tossed(&mut self, now: Instant) -> bool {
        let done = self.pressed.is_some() && !self.tossed && self.toss.end() == 1.0 && self.toss.get(now) >= 1.0;
        self.tossed |= done;
        done
    }

    /// What it shows now.
    fn picture(&self, now: Instant) -> &Pic {
        // (One that was cut may begin in black, which would say nothing: until
        // it plays it shows what the bench gave it.)
        let film = self.film.as_ref().filter(|f| f.cut.is_none() || !f.at(now).is_zero());
        film.and_then(|f| f.frames.get(f.shows(now).0)).unwrap_or(&self.photo)
    }

    /// All of it but the lattice, with the screen's (dx, dy) at the canvas's
    /// top left.
    pub fn draw(&self, cv: &mut Canvas, mask: &Masks, now: Instant, (dx, dy): (f32, f32)) {
        let (t, dust) = (self.t(now), self.dust.get(now));
        let there = self.there.get(now);
        if there <= 0.0 || dust >= 1.0 {
            return;
        }
        // The plate is whole before the last dots are on it.
        let come = ((t - 90.0) / (LAND - 110.0)).clamp(0.0, 1.0);
        let plate = come * come * (3.0 - 2.0 * come) * (1.0 - dust) * there;
        let [x, y, r, b] = self.card;
        let (x, y, w, h) = (x - dx, y - dy, r - x, b - y);
        let peek = self.peek.get(now);
        if plate > 0.0 && peek > 0.0 {
            for (i, ((tx, ty), (rows, c, ..))) in self.tabs().into_iter().zip(self.signs()).enumerate() {
                // (Out from under the card, and as wide as there is of it.)
                let (tx, ty) = (x + tx + ((1.0 - peek) * TAB.0).round(), y + ty);
                let lit = self.sign == Some(i);
                rrect(cv, tx, ty, TAB.0 + 12.0, TAB.1, 8.0, if lit { SURFACE0 } else { CRUST }.a(plate));
                rrect_border(cv, tx, ty, TAB.0 + 12.0, TAB.1, 8.0, SURFACE0.a(plate));
                signs::draw(cv, rows, (tx + 1.0, ty, TAB.0, TAB.1), c.a(plate * if lit { 1.0 } else { 0.8 }));
            }
        }
        if plate > 0.0 {
            rrect(cv, x, y, w, h, self.round(), CRUST.a(plate));
            rrect_border(cv, x, y, w, h, self.round(), SURFACE0.a(plate));
        }
        let up = ((t - LAND) / (SHARP - LAND)).clamp(0.0, 1.0);
        // As dust the photo is off its dots at once.
        let photo = up * (1.0 - dust * 2.5).max(0.0) * there;
        if photo < 1.0 {
            let away = out_cubic(dust);
            let dots: Vec<_> = self
                .grains
                .iter()
                .filter_map(|g| {
                    let k = out_cubic((t - g.wait) / (LAND - LATE));
                    let a = (t / 60.0).min(1.0) * (1.0 - (dust * 1.6 - g.early * 0.6).clamp(0.0, 1.0)) * there;
                    let x = g.from.0 + (g.to.0 - g.from.0) * k + g.drift.0 * away - dx;
                    let y = g.from.1 + (g.to.1 - g.from.1) * k + g.drift.1 * away - dy;
                    (a > 0.004).then_some((x, y, g.c.a(a)))
                })
                .collect();
            put(cv, mask, &dots);
        }
        if photo > 0.0 {
            cv.draw_image((self.photo_at.0 - dx) as i32, (self.photo_at.1 - dy) as i32, self.picture(now), &PixmapPaint { opacity: photo, ..Default::default() }, Transform::identity());
        }
        if plate > 0.0 {
            let lit = self.lit(now);
            let works = self.film.as_ref().and_then(|f| f.works.as_ref()).map(|w| (w.far * LAMPS as f32) as u32);
            let x0 = x + ((w - (LAMPS as f32 - 1.0) * LAMP_STEP - 3.0) / 2.0).floor();
            let y0 = y + h - if self.film.is_some() { HEM } else { PAD } - 3.0;
            put(cv, mask, &self.holes(now, (x, y, w, h), plate));
            let dots: Vec<_> = (0..LAMPS)
                .map(|i| {
                    let c = match self.saved {
                        _ if works.is_some_and(|w| i < w) => LAVENDER,
                        _ if works.is_some() => TEXT.a(0.14),
                        Saved::Yes(_) => GREEN,
                        Saved::Failed => RED.a(if i < lit { 1.0 } else { 0.25 }),
                        Saved::No if i < lit => TEXT.a(0.85),
                        Saved::No => TEXT.a(0.14),
                    };
                    let c = self.reddened(c, (x0 + i as f32 * LAMP_STEP - x) / w, now);
                    (x0 + i as f32 * LAMP_STEP + 1.5, y0 + 1.5, c.a(c.3 * plate))
                })
                .collect();
            put(cv, mask, &dots);
        }
    }

    /// Film is cut square.
    fn round(&self) -> f32 {
        if self.film.is_some() { 3.0 } else { 10.0 }
    }

    /// A film's holes, but for the eight that count.
    fn holes(&self, now: Instant, (x, y, w, h): (f32, f32, f32, f32), k: f32) -> Vec<(f32, f32, Rgba)> {
        if self.film.is_none() {
            return vec![];
        }
        let mid = ((w - (LAMPS as f32 - 1.0) * LAMP_STEP - 3.0) / 2.0).floor();
        let more = ((mid - 3.0) / LAMP_STEP) as i32;
        let mut dots = vec![];
        for i in -more..LAMPS as i32 + more {
            let at = mid + i as f32 * LAMP_STEP;
            let c = self.reddened(TEXT.a(0.32), at / w, now);
            dots.push((x + at + 1.5, y + HEM + 1.5, c.a(c.3 * k)));
            if !(0..LAMPS as i32).contains(&i) {
                dots.push((x + at + 1.5, y + h - HEM - 1.5, c.a(c.3 * k)));
            }
        }
        dots
    }

    /// Held down, from the left on the dots and holes are red.
    fn reddened(&self, c: Rgba, at: f32, now: Instant) -> Rgba {
        if self.tossed || self.toss.get(now) > at.clamp(0.01, 0.99) { RED } else { c }
    }

    /// The card alone, as the pointer carries it, and where the pointer
    /// has hold of it.
    pub fn icon(&self, grip: (f32, f32)) -> Option<(Pixmap, (i32, i32))> {
        let (w, h) = ((self.card[2] - self.card[0]) as u32, (self.card[3] - self.card[1]) as u32);
        let mut cv = Canvas::Cpu(Pixmap::new(w, h)?);
        rrect(&mut cv, 0.0, 0.0, w as f32, h as f32, self.round(), CRUST);
        rrect_border(&mut cv, 0.0, 0.0, w as f32, h as f32, self.round(), SURFACE0);
        if self.film.is_some() {
            // (The eight are holes as the others, for once.)
            let (w, h) = (w as f32, h as f32);
            let mut dots = self.holes(Instant::now(), (0.0, 0.0, w, h), 1.0);
            let x0 = ((w - (LAMPS as f32 - 1.0) * LAMP_STEP - 3.0) / 2.0).floor();
            dots.extend((0..LAMPS).map(|i| (x0 + i as f32 * LAMP_STEP + 1.5, h - HEM - 1.5, TEXT.a(0.32))));
            dots.iter_mut().for_each(|d| d.2 = if self.tossed { RED } else { TEXT.a(0.32) });
            put(&mut cv, &Masks::new(6), &dots);
        }
        let at = ((self.photo_at.0 - self.card[0]) as i32, (self.photo_at.1 - self.card[1]) as i32);
        cv.draw_image(at.0, at.1, self.picture(Instant::now()), &PixmapPaint::default(), Transform::identity());
        #[allow(irrefutable_let_patterns)] // (Without the GPU there is no other.)
        let Canvas::Cpu(pm) = cv else { return None };
        Some((pm, (-grip.0.round() as i32, -grip.1.round() as i32)))
    }
}

/// The mean of a grid cell of the photo.
fn average(p: &Pixmap, at: (f32, f32)) -> Rgba {
    let (w, h) = (p.width() as i32, p.height() as i32);
    let (mut s, mut n) = ([0u32; 3], 0);
    for y in (at.1 as i32).max(0)..(at.1 as i32 + P as i32).min(h) {
        for x in (at.0 as i32).max(0)..(at.0 as i32 + P as i32).min(w) {
            let i = ((y * w + x) * 4) as usize;
            (0..3).for_each(|c| s[c] += p.data()[i + c] as u32);
            n += 1;
        }
    }
    let n = n.max(1);
    Rgba((s[0] / n) as u8, (s[1] / n) as u8, (s[2] / n) as u8, 1.0)
}

/// `rgba` (w x h, solid) as a photo of another size, each pixel the mean of
/// what it covers.
pub fn shrink(rgba: &[u8], (w, h): (u32, u32), (pw, ph): (u32, u32)) -> Pixmap {
    let mut out = Pixmap::new(pw.max(1), ph.max(1)).expect("a photo");
    let span = |i: u32, n: u32, of: u32| {
        let (a, b) = ((i as u64 * of as u64 / n as u64) as u32, ((i as u64 + 1) * of as u64).div_ceil(n as u64) as u32);
        (a, b.clamp(a + 1, of.max(a + 1)))
    };
    let mut row = vec![[0u32; 3]; pw as usize];
    for y in 0..ph {
        let (y0, y1) = span(y, ph, h);
        row.iter_mut().for_each(|c| *c = [0; 3]);
        for sy in y0..y1.min(h) {
            let line = &rgba[(sy * w * 4) as usize..][..(w * 4) as usize];
            for x in 0..pw {
                let (x0, x1) = span(x, pw, w);
                for p in line[(x0 * 4) as usize..(x1.min(w) * 4) as usize].chunks_exact(4) {
                    (0..3).for_each(|c| row[x as usize][c] += p[c] as u32);
                }
            }
        }
        for x in 0..pw {
            let (x0, x1) = span(x, pw, w);
            let n = ((x1.min(w) - x0) * (y1.min(h) - y0)).max(1);
            let i = ((y * pw + x) * 4) as usize;
            let c = row[x as usize];
            out.data_mut()[i..i + 4].copy_from_slice(&[((c[0] + n / 2) / n) as u8, ((c[1] + n / 2) / n) as u8, ((c[2] + n / 2) / n) as u8, 255]);
        }
    }
    out
}

/// The whole screen while the print flies over it.
pub struct FlightView {
    mask: Masks,
    busy: bool,
    above: bool,
}

impl FlightView {
    pub fn new(above: bool) -> FlightView {
        FlightView { mask: Masks::new(6), busy: false, above }
    }
}

impl View for FlightView {
    fn spec(&self) -> Spec {
        Spec { layer: if self.above { Layer::Overlay } else { Layer::Top }, anchor: Anchor::all(), exclusive: -1, keyboard: KeyboardInteractivity::None, namespace: "dotshell-print", margin: (0, 0, 0, 0) }
    }

    fn size(&mut self, _: &mut Cx) -> (u32, u32) {
        (0, 0)
    }

    fn draw(&mut self, cx: &mut Cx, cv: &mut Canvas) {
        let Some(p) = cx.st.contact.print.as_mut() else { return };
        p.tick(cx.now);
        let k = 1.0 - (p.t(cx.now) / FADE).min(1.0);
        if k <= 0.0 {
            // (As large as the screen.)
            p.scrim = Scrim::default();
        }
        p.scrim.draw(cv, &self.mask, k * k * (3.0 - 2.0 * k) * (1.0 - p.dust.get(cx.now)));
        p.draw(cv, &self.mask, cx.now, (0.0, 0.0));
        self.busy = p.busy(cx.now);
    }

    fn input(&self) -> Option<Vec<(i32, i32, i32, i32)>> {
        Some(vec![])
    }

    fn animating(&self, _: Instant) -> bool {
        self.busy
    }
}

/// The print in its corner.
pub struct PrintView {
    mask: Masks,
    size: (f32, f32),
    above: bool,
    /// Its signs, as they take the pointer; nothing does while it is away.
    tabs: Vec<(i32, i32, i32, i32)>,
    away: bool,
    busy: bool,
    /// The next look that has been asked for.
    woken: Option<Instant>,
    /// The button went down on this sign.
    tapped: Option<usize>,
    tip: hints::Tip<&'static str>,
}

impl PrintView {
    pub fn new(p: &Print) -> PrintView {
        PrintView { mask: Masks::new(6), size: (p.card[2] - p.card[0], p.card[3] - p.card[1]), above: p.above, tabs: vec![], away: p.away(), busy: true, woken: None, tapped: None, tip: hints::Tip::default() }
    }

    fn on(&self, x: f32, y: f32) -> bool {
        x >= AIR && y >= AIR && x < AIR + self.size.0 && y < AIR + self.size.1
    }
}

impl View for PrintView {
    fn spec(&self) -> Spec {
        // (Under the toasts and the volume, which are in the overlay layer,
        // and under a fullscreen window.)
        Spec { layer: if self.above { Layer::Overlay } else { Layer::Top }, anchor: Anchor::BOTTOM | Anchor::RIGHT, exclusive: -1, keyboard: KeyboardInteractivity::None, namespace: "dotshell-print", margin: (0, 0, 0, 0) }
    }

    fn size(&mut self, _: &mut Cx) -> (u32, u32) {
        ((self.size.0 + AIR + EDGE) as u32, (self.size.1 + AIR + EDGE) as u32)
    }

    fn draw(&mut self, cx: &mut Cx, cv: &mut Canvas) {
        let now = cx.now;
        let Some(p) = cx.st.contact.print.as_mut() else { return };
        self.away = p.away();
        if self.away {
            self.busy = false;
            if cx.st.bench.as_ref().is_some_and(|t| t.waits()) {
                // The table is to have it, and has not shown it yet.
                let out = p.out.take();
                p.draw(cv, &self.mask, now, (p.card[0] - AIR, p.card[1] - AIR));
                p.out = out;
            }
            return;
        }
        p.settled = true;
        p.tick(now);
        if p.tossed(now) {
            cx.out.push(Out::Contact(Ask::Toss));
        }
        p.draw(cv, &self.mask, now, (p.card[0] - AIR, p.card[1] - AIR));
        let tabs = if p.peek.end() > 0.0 { p.tabs() } else { vec![] };
        self.tabs = tabs.into_iter().map(|t| ((AIR + t.0) as i32, (AIR + t.1) as i32 - 1, TAB.0 as i32, TAB.1 as i32 + 2)).collect();
        // What it is good for, over the lower end of its picture.
        if let Some(ms) = self.tip.over(p.says(), now) {
            cx.out.push(Out::Wake(ms));
        }
        if let Some((what, a)) = self.tip.shows(now) {
            let (w, h) = self.size;
            let mut say = |what| hints::note(cv, cx.text, (what, ""), (AIR + w / 2.0, AIR + h - 17.0 - hints::NOTE), (AIR + 4.0, AIR + w - 4.0), 12.5, a);
            if !say(what) && what == ALL {
                say(SHORT);
            }
        }
        self.busy = p.busy(now) || self.tip.busy(now);
        // Still but for the next of its eight dots: one redraw, then.
        // (Asked for before, it comes; unless something is due sooner.)
        self.woken = self.woken.filter(|w| *w > now);
        if let Some(d) = p.next(now).filter(|_| !self.busy) {
            if self.woken.is_none_or(|w| w > now + d) {
                self.woken = Some(now + d);
                cx.out.push(Out::Wake(d.as_millis() as u64 + 1));
            }
        }
    }

    fn animating(&self, _: Instant) -> bool {
        self.busy
    }

    fn input(&self) -> Option<Vec<(i32, i32, i32, i32)>> {
        if self.away {
            return Some(vec![]);
        }
        let mut all = vec![(AIR as i32, AIR as i32, self.size.0 as i32, self.size.1 as i32)];
        all.extend(&self.tabs);
        Some(all)
    }

    fn clickable(&self, x: f32, y: f32) -> bool {
        self.on(x, y) || self.tabs.iter().any(|t| x >= t.0 as f32 && y >= t.1 as f32 && x < (t.0 + t.2) as f32 && y < (t.1 + t.3) as f32)
    }

    fn pointer(&mut self, cx: &mut Cx, ev: &Pointer) {
        let now = cx.now;
        let Some(p) = cx.st.contact.print.as_mut().filter(|p| !p.lifted && !p.away()) else { return };
        if let Pointer::Enter(x, y) | Pointer::Motion(x, y) = *ev {
            p.sign = p.tab_at(x - AIR, y - AIR).filter(|_| p.pressed.is_none());
        }
        match *ev {
            Pointer::Enter(x, y) => p.enter(self.on(x, y) || p.sign.is_some(), now),
            // On a sign, or pulled off one: that moves nothing.
            Pointer::Motion(..) if p.sign.is_some() => {
                if !p.hover {
                    p.enter(true, now);
                }
            }
            Pointer::Press { button: BTN_LEFT, .. } if p.sign.is_some() => {
                self.tapped = p.sign.filter(|_| !p.ended);
            }
            Pointer::Release { button: BTN_LEFT, .. } if self.tapped.is_some() => {
                let sign = self.tapped.take();
                if let Some((_, _, ask, _)) = sign.filter(|_| sign == p.sign && !p.ended).and_then(|i| p.signs().get(i)) {
                    cx.out.push(Out::Contact(ask.clone()));
                }
            }
            Pointer::Motion(x, y) => {
                if self.on(x, y) != p.hover {
                    p.enter(self.on(x, y), now);
                }
                if let Some(at) = p.pressed.filter(|at| (at.0 - x).hypot(at.1 - y) > GRIP) {
                    p.pressed = None;
                    p.hold(false, now);
                    if !p.ended {
                        cx.out.push(Out::Contact(Ask::Drag(at.0 - AIR, at.1 - AIR)));
                    }
                }
            }
            Pointer::Leave => {
                self.tapped = None;
                p.pressed = None;
                p.hold(false, now);
                p.enter(false, now);
            }
            Pointer::Press { x, y, button: BTN_LEFT } if !p.ended && self.on(x, y) => {
                p.pressed = Some((x, y));
                p.hold(true, now);
            }
            Pointer::Press { button: 0x111, .. } => p.leave(now, false),
            Pointer::Release { button: BTN_LEFT, .. } => {
                // (Held to the end, and not drawn since.)
                if p.tossed(now) {
                    cx.out.push(Out::Contact(Ask::Toss));
                }
                let held = p.pressed.take().is_some();
                if held && p.hold(false, now) && !p.ended && !matches!(p.saved, Saved::Yes(_)) {
                    cx.out.push(Out::Contact(Ask::Save));
                }
            }
            _ => {}
        }
    }
}

/// (Only so the dust's edge can be checked: no grain ends outside the small
/// surface.)
#[cfg(test)]
pub fn reach(p: &Print) -> (f32, f32) {
    let left = p.grains.iter().map(|g| p.card[0] - (g.to.0 + g.drift.0 - 1.5)).fold(f32::MIN, f32::max);
    let up = p.grains.iter().map(|g| p.card[1] - (g.to.1 + g.drift.1 - 1.5)).fold(f32::MIN, f32::max);
    (left, up)
}
