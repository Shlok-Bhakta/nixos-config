// A film on the bench: the picture at the playhead, and under it the film
// itself, as a strip of its own pictures between the rows of holes.
//
// The strip is cut into pieces (pieces.rs). The one that the playhead is in
// is the one that is meant: it is bright, and has a grip at either end. What
// the pointer has hold of changes the pieces as it goes, from how they were
// when it took hold; let go of, that is one step. Between any two ways the
// strip can lie the pieces glide, from wherever they are.
//
//   pieces.rs  what the clip is made of, in numbers
//   reel.rs    what there is in a film's file
//   eyes.rs    ffmpeg, looking into it
//   graph.rs   the pieces as ffmpeg is told them
//   shelf.rs   other films to go on it: the plus at its end
//   strip.rs   how the strip is drawn, and what is where on it
//   heard.rs   its sound, while it plays
//   write.rs   done: the new film
pub mod eyes;
pub mod graph;
pub mod heard;
pub mod pieces;
pub mod reel;
pub mod shelf;
pub mod strip;
#[cfg(test)]
mod tests;
pub mod write;

use super::steps::Steps;
use crate::art;
use crate::contact::{shrink, Rect};
use crate::gfx::{Canvas, Pic};
use crate::theme::*;
use crate::ui::draw::{fill_rect, Rgba};
use crate::view::{keys, Key};
use heard::Clock;
use eyes::{Kid, Play, Seen, Sharp};
use pieces::{At, Look, Piece, RATE};
use reel::Reel;
use smithay_client_toolkit::reexports::calloop::channel::{self, Channel, Sender};
use crate::ui::flow::{Curve, Glide};
use std::path::PathBuf;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};
use shelf::Shelf;
use strip::{Spot, Strip};
use tiny_skia::{FilterQuality, Pixmap, PixmapPaint, Transform};

pub const SCISSORS: &[&str] = &["#.....#", ".#...#.", "..#.#..", "...#...", "###.###", "#.#.#.#", "###.###"];

/// Two that lie over each other a little.
const CROSS: &[&str] = &["#####..", "#...#..", "#.#####", "#.#.#.#", "#####.#", "..#...#", "..#####"];

/// Its signs, in the row under it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sign {
    Play,
    Split,
    Cross,
    Remove,
    /// Only where there is something to be heard.
    Mute,
}

const SPEAKER: &[&str] = &["..#....", ".##.#..", "###..#.", ".##.#..", "..#...."];
pub const MUTED: &[&str] = &["..#....", ".##.#.#", "###..#.", ".##.#.#", "..#...."];
/// As loud as it can be made, and what one step is.
const LOUD: u32 = 200;
const STEP: u32 = 10;
/// Steps no further apart than this are one.
const ONCE: Duration = Duration::from_secs(1);

const SIGNS: [Sign; 4] = [Sign::Play, Sign::Split, Sign::Cross, Sign::Remove];
/// One comes up over the other in so many, if nobody says otherwise; and one
/// must be pulled this far over it to say so.
const OVER: u32 = RATE / 2;
const PULLED: f32 = 14.0;

/// What the print keeps of its film being cut: the films, as they are, and
/// what has been done.
#[derive(Clone)]
pub struct Cut {
    pub reels: Vec<Arc<Reel>>,
    pub steps: Steps<Vec<Piece>>,
    /// It could not be written: Done is to try again.
    pub due: bool,
}

impl Cut {
    /// The films that are in it. (Others were, and may be again.)
    pub fn uses(&self) -> impl Iterator<Item = &Arc<Reel>> {
        let last = self.steps.made().last();
        self.reels.iter().enumerate().filter(move |(of, _)| last.map_or(*of == 0, |p| p.iter().any(|p| p.of == *of))).map(|r| r.1)
    }
}

/// Others that have been read, and before which piece they go.
type Read = (Option<u32>, Vec<Arc<Reel>>);

/// Others that are being read.
struct Asked {
    id: u32,
    kid: Kid,
    /// So many of them at most will come.
    most: usize,
    since: Instant,
    /// They have been read, but not some that were asked for before them.
    came: Option<Read>,
}

/// A new film that is to be written.
#[derive(Clone, Debug, PartialEq)]
pub struct Order {
    pub reels: Vec<Arc<Reel>>,
    pub pieces: Vec<Piece>,
}

/// So many bytes of large pictures are kept, those next to the playhead;
/// and the small ones are so large.
const KEPT: usize = 64 << 20;
const SMALL: (u32, u32) = (320, 180);
/// The picture that is there stays, rather than a small one that is nearer,
/// if it is not further off than this.
const CLOSE: u32 = RATE / 10;

/// Of the first film so many small pictures are kept, of all the others
/// together so many as well, but of none more than half of that; and there
/// are no more films than this.
const SMALLS: usize = 120;
const MANY: usize = 24;

struct Small {
    /// Which of its pictures they are.
    which: Vec<u32>,
    px: Vec<Option<(Pic, Instant)>>,
    /// As large as in the strip.
    thumbs: Vec<Option<Pic>>,
}

struct Playing {
    by: Play,
    from: u32,
    /// So many have come, and since when they are shown.
    n: u32,
    since: Option<Instant>,
    /// When one was last asked for, and how far apart that is (seconds):
    /// what is drawn now is seen about when the next one is asked for, and
    /// until the one after that. The sound should fall in the middle of it.
    asked: Option<Instant>,
    apart: f64,
}

impl Playing {
    fn paced(&mut self, now: Instant) {
        if let Some(t) = self.asked.replace(now) {
            let d = now.saturating_duration_since(t).as_secs_f64().min(APART);
            self.apart += (d - self.apart) / 8.0;
        }
    }
}

/// They are taken to be no further apart than this.
const APART: f64 = 0.06;

/// What the pointer has hold of, and how all was when it took it.
struct Hold {
    was: Vec<Piece>,
    what: Grip,
    /// Where the pointer took it, and the strip's scale and start then.
    x: f32,
    scale: f32,
    origin: f32,
    moved: bool,
    /// Where it is now.
    at: f32,
    /// A piece lies over the one beside it: which comes up over the one
    /// before, and in how many.
    over: Vec<(usize, u32)>,
    /// The playhead was there.
    from: u32,
    /// Up and down: where it was taken, and is.
    y: (f32, f32),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Grip {
    /// The playhead.
    Head,
    /// An end of a piece.
    End(usize, bool),
    /// How long it takes out of black, or into it.
    Fade(usize, bool),
    /// How loud a piece is.
    Loud(usize),
    /// A piece itself.
    Piece(usize),
    /// The plus at its end.
    More,
    /// The large picture: pulled, it goes to and fro as the playhead does.
    Picture,
}

pub struct Film {
    pub id: u32,
    lies: bool,
    /// As large as it is seen, in the screen's pixels.
    shown: (u32, u32),
    pub reels: Vec<Arc<Reel>>,
    small: Vec<Small>,
    /// How loud each film is, once that is known.
    waves: Vec<Vec<u8>>,
    /// There is something to be heard, and room for it to be seen.
    pub loud: bool,
    /// How much of that room is there, and how high that makes it all.
    lane: Glide,
    tall: f32,
    /// Others that are being read; and what has been, until the pointer lets go.
    asked_for: Vec<Asked>,
    read: Vec<Read>,
    pub shelf: Shelf,
    /// Something is held over it, and would go before this one.
    drop: Option<usize>,
    kids: Vec<Kid>,
    pub steps: Steps<Vec<Piece>>,
    before: Steps<Vec<Piece>>,
    due: bool,
    /// As they are, with what the pointer is doing.
    pub now: Vec<Piece>,
    pub head: u32,
    /// The playhead last went back.
    back: bool,
    ids: u32,
    tx: Sender<Seen>,
    rx: Option<Channel<Seen>>,
    sharp: Vec<(At, Pic)>,
    eye: Sharp,
    asked: Option<At>,
    /// It was asked for these and they never came.
    blank: Vec<At>,
    /// The one that was drawn last of those.
    last: Option<At>,
    play: Option<Playing>,
    /// The last one played, for as long as nothing has changed.
    still: Option<(u32, Pic)>,
    /// What was seen before something changed, until there is what is to be
    /// seen now. (There is no picture yet of a film that has just come.)
    former: Option<Pic>,
    hold: Option<Hold>,
    over: Option<Grip>,
    strip: Strip,
    /// (For the tour: nothing is shown before it is there.)
    pub patient: bool,
    trace: bool,
    asked_at: Instant,
}

/// What is said of those that are no films: the first two by name.
fn nameless(names: &[String]) -> Option<(&'static str, String)> {
    let more = names.len().saturating_sub(2);
    let first = names.iter().take(2).cloned().collect::<Vec<_>>().join(", ");
    (!names.is_empty()).then(|| ("Not a film", if more > 0 { format!("{first} and {more} more") } else { first }))
}

/// The letter for the plus.
const A: u32 = 30;

impl Film {
    /// `shown` large in the screen's pixels. `had`: it was here before.
    pub fn new(first: PathBuf, shown: (i32, i32), had: Option<Cut>, loud: bool) -> Film {
        static IDS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
        let (tx, rx) = channel::channel();
        let mut f = Film {
            id: IDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            lies: false,
            shown: (shown.0 as u32, shown.1 as u32),
            reels: vec![],
            small: vec![],
            waves: vec![],
            loud,
            lane: Glide::still(f32::from(u8::from(loud))),
            tall: strip::foot(loud),
            asked_for: vec![],
            read: vec![],
            shelf: Shelf::default(),
            drop: None,
            kids: vec![],
            steps: Steps::default(),
            before: Steps::default(),
            due: false,
            now: vec![],
            head: 0,
            back: false,
            ids: 1,
            eye: Sharp::new(tx.clone()),
            tx,
            rx: Some(rx),
            sharp: vec![],
            asked: None,
            blank: vec![],
            last: None,
            play: None,
            still: None,
            former: None,
            hold: None,
            over: None,
            strip: Strip::new(),
            patient: false,
            trace: std::env::var_os("DOTSHELL_TRACE").is_some(),
            asked_at: Instant::now(),
        };
        f.strip.lane(f.lane.end());
        match had {
            Some(c) => {
                f.ids = c.steps.every().iter().flatten().map(|p| p.id).max().unwrap_or(0) + 1;
                (f.steps, f.before, f.due) = (c.steps.clone(), c.steps, c.due);
                c.reels.into_iter().for_each(|r| f.add(r));
                f.settled();
            }
            None => {
                let (kid, tx) = (Kid::default(), f.tx.clone());
                f.kids.push(kid.clone());
                let _ = std::thread::Builder::new().name("reel".into()).spawn(move || {
                    let _ = tx.send(Seen::Film(Reel::ask(&first, &kid).map(Arc::new)));
                });
            }
        }
        f
    }

    /// Where what its threads see comes out.
    pub fn listen(&mut self) -> Option<Channel<Seen>> {
        self.rx.take()
    }

    /// Another film to take pieces from.
    fn add(&mut self, r: Arc<Reel>) {
        let of = self.reels.len();
        // (The more there are the less room each has on the strip.)
        let most = if of == 0 { SMALLS } else { (SMALLS / of).clamp(SMALLS / 6, SMALLS / 2) };
        let (_, which) = eyes::some(&r, most);
        let kid = Kid::default();
        eyes::small(r.clone(), of, most, eyes::within(r.size, SMALL), kid.clone(), self.tx.clone());
        self.kids.push(kid);
        self.waves.push(vec![]);
        if r.sound {
            let kid = Kid::default();
            eyes::wave(r.clone(), of, kid.clone(), self.tx.clone());
            self.kids.push(kid);
        }
        self.small.push(Small { px: vec![None; which.len()], thumbs: vec![None; which.len()], which });
        self.reels.push(r);
    }

    /// Something has been seen. False: it is no film.
    pub fn takes(&mut self, seen: Seen, now: Instant) -> bool {
        match seen {
            Seen::Film(None) => return false,
            Seen::Film(Some(r)) => {
                self.add(r);
                self.settled();
            }
            Seen::Small { of, i, px } => {
                if let Some(s) = self.small.get_mut(of).and_then(|s| s.px.get_mut(i)) {
                    *s = Some((Pic::new(px), now));
                }
            }
            Seen::Sharp { of, k, px } => {
                if self.trace && self.picture().is_some_and(|l| l.at == (of, k)) {
                    eprintln!("bench: picture {k} there {:.1} ms after it was asked for", self.asked_at.elapsed().as_secs_f64() * 1000.0);
                }
                self.keep((of, k), px);
            }
            Seen::Wave { of, peaks } => {
                if let Some(w) = self.waves.get_mut(of) {
                    *w = peaks;
                }
            }
            // (Called off, when it was on its way already.)
            Seen::Others { by, .. } if !self.waits_for(by) => {}
            Seen::Others { before, mut reels, by, .. } => {
                self.asked_for.iter_mut().filter(|a| a.id == by).for_each(|a| a.came = Some((before, std::mem::take(&mut reels))));
                // (In the order they were asked for, whichever is read first.)
                while self.asked_for.first().is_some_and(|a| a.came.is_some()) {
                    self.read.extend(self.asked_for.remove(0).came.filter(|c| !c.1.is_empty()));
                }
                self.puts(now);
            }
            Seen::Shelf(id, films) => self.shelf.stands(id, films, now),
            Seen::Glance { id, i, px, long } => self.shelf.glance(id, i, px, long, now),
            Seen::Rests(of, k, by_itself) => {
                if by_itself && self.sharp.iter().all(|s| s.0 != (of, k)) {
                    self.blank.push((of, k));
                }
                self.asked = self.asked.filter(|a| *a != (of, k));
            }
        }
        self.lies |= self.picture().is_some_and(|l| self.has(l.at));
        self.want(now);
        true
    }

    // ---- Other films ----

    /// Those that have a piece on the strip.
    fn used(&self) -> impl Iterator<Item = &Arc<Reel>> {
        self.reels.iter().enumerate().filter(|(of, _)| self.now.iter().any(|p| p.of == *of)).map(|r| r.1)
    }

    /// So many more there may be, with those that are on their way. (One whose
    /// pieces are all gone does not count.)
    fn room_for(&self) -> usize {
        let read: usize = self.read.iter().map(|r| r.1.len()).sum();
        MANY.saturating_sub(self.used().count() + read + self.asked_for.iter().map(|a| a.most).sum::<usize>())
    }

    /// They are read, and then they go before that piece, or to the end.
    pub fn bring(&mut self, films: Vec<PathBuf>, before: Option<u32>) {
        let room = self.room_for();
        if self.reels.is_empty() || films.is_empty() {
            return;
        }
        // (The shelf would lie over what comes.)
        if self.shelf.open {
            self.shelf.shut(Instant::now());
        }
        let by = self.ids;
        self.ids += 1;
        let (kid, tx) = (Kid::default(), self.tx.clone());
        self.kids.push(kid.clone());
        self.asked_for.push(Asked { id: by, kid: kid.clone(), most: films.len().min(room), since: Instant::now(), came: None });
        // (One that is there already needs no other room.)
        let known: Vec<PathBuf> = self.used().map(|r| r.path.clone()).collect();
        let _ = std::thread::Builder::new().name("others".into()).spawn(move || {
            let (mut reels, mut new, mut none, mut many) = (vec![], 0, vec![], false);
            for f in &films {
                if kid.is_over() {
                    return;
                }
                match Reel::others(f, &kid) {
                    _ if kid.is_over() => return,
                    Some(_) if new >= room && !known.contains(f) => {
                        many = true;
                        break;
                    }
                    Some(r) => {
                        new += usize::from(!known.contains(f));
                        reels.push(Arc::new(r));
                    }
                    None => none.push(f.file_name().unwrap_or(f.as_os_str()).to_string_lossy().into_owned()),
                }
            }
            let not = if many { Some(("Too many", format!("{MANY} films is the most."))) } else { nameless(&none) };
            let _ = tx.send(Seen::Others { before, reels, by, not });
        });
    }

    /// Some are on their way: they are to be part of it.
    pub fn reads(&self) -> bool {
        !self.asked_for.is_empty() || !self.read.is_empty()
    }

    /// That asking has not been called off.
    pub fn waits_for(&self, by: u32) -> bool {
        self.asked_for.iter().any(|a| a.id == by)
    }

    /// Those that are on their way are not wanted any more. False: there are
    /// none.
    pub fn calls_off(&mut self) -> bool {
        let some = self.reads();
        self.asked_for.drain(..).for_each(|a| a.kid.over());
        self.read.clear();
        some
    }

    /// Before which piece another goes that is given where the playhead is:
    /// after the one that is in.
    pub fn after(&self) -> Option<u32> {
        self.now.get(self.chosen_piece() + 1).map(|p| p.id)
    }

    /// What has been read takes its place, once the pointer has let go. Each
    /// time that is one step.
    fn puts(&mut self, now: Instant) {
        if self.hold.is_some() {
            return;
        }
        for (before, reels) in std::mem::take(&mut self.read) {
            let mut new = vec![];
            for r in reels {
                // (One that is here already is the same one.)
                let of = self.reels.iter().position(|h| (&h.path, h.stamp) == (&r.path, r.stamp) && h.other == r.other);
                let of = of.unwrap_or_else(|| {
                    self.add(r.clone());
                    self.reels.len() - 1
                });
                new.push(Piece::whole(self.ids, of, r.long));
                self.ids += 1;
            }
            self.change(now, |f| {
                let at = before.and_then(|id| f.now.iter().position(|p| p.id == id)).unwrap_or(f.now.len());
                pieces::put(&mut f.now, at, new);
                f.head = pieces::starts(&f.now)[at];
                true
            });
        }
    }

    /// Something that could go on the strip is held over it there; None: not
    /// any more.
    pub fn held_over(&mut self, at: Option<(f32, f32)>, now: Instant) {
        if at.is_some() && self.shelf.open {
            self.shelf.shut(now);
        }
        self.drop = at.filter(|_| !self.reels.is_empty()).map(|(x, y)| self.between(x, y, now));
    }

    /// It is let go of: before which piece that is.
    pub fn dropped(&mut self) -> Option<u32> {
        self.drop.take().and_then(|i| self.now.get(i)).map(|p| p.id)
    }

    /// How high it is with what is under the pieces, by now.
    pub fn grows(&mut self, now: Instant) {
        // (A key may have ended the hold they waited for.)
        self.puts(now);
        let k = self.lane.get(now);
        self.strip.lane(k);
        self.tall = strip::under(k);
    }

    pub fn tall(&self) -> f32 {
        self.tall
    }

    /// How much of its room a sign has.
    pub fn room(&self, s: Sign) -> f32 {
        if s == Sign::Mute { ((self.tall - strip::foot(false)) / (strip::foot(true) - strip::foot(false))).clamp(0.0, 1.0) } else { 1.0 }
    }

    /// The large picture has another size from now on.
    pub fn sized(&mut self, (w, h): (i32, i32), now: Instant) {
        if self.shown == (w as u32, h as u32) || self.lane.busy(now) {
            return;
        }
        self.shown = (w as u32, h as u32);
        // (What there is stays until it is there as large as it is seen.)
        self.asked = None;
        self.blank.clear();
        let stays: Vec<At> = self.picture().iter().flat_map(|l| [Some(l.at), l.over.map(|o| o.0), self.last]).flatten().collect();
        let (is, not) = std::mem::take(&mut self.sharp).into_iter().partition(|s| stays.contains(&s.0));
        self.sharp = is;
        not.into_iter().for_each(|s: (At, Pic)| s.1.forget());
        self.want(now);
    }

    /// As large as one of its pictures is seen.
    fn size(&self, of: usize) -> (u32, u32) {
        eyes::within(self.reels[of].size, self.shown)
    }

    fn keep(&mut self, at: At, px: Pixmap) {
        let old = self.sharp.iter().position(|s| s.0 == at);
        if old.is_some_and(|i| (self.sharp[i].1.width(), self.sharp[i].1.height()) == self.size(at.0) || (px.width(), px.height()) != self.size(at.0)) {
            return;
        }
        if let Some(i) = old {
            self.sharp.swap_remove(i).1.forget();
        }
        self.sharp.push((at, Pic::new(px)));
        let most = (KEPT / (self.shown.0 * self.shown.1 * 4).max(1) as usize).clamp(4, 60);
        let (Some(l), last) = (self.picture(), self.last) else { return };
        while self.sharp.len() > most {
            // The furthest from where one looks goes.
            // (Not what one looks at, of which there may be two, nor what was drawn last.)
            let far = |a: &At| if *a == l.at || Some(*a) == last || l.over.is_some_and(|o| o.0 == *a) { 0 } else if a.0 == l.at.0 { a.1.abs_diff(l.at.1) } else { u32::MAX };
            let Some(i) = (0..self.sharp.len()).max_by_key(|i| far(&self.sharp[*i].0)) else { return };
            self.sharp.swap_remove(i).1.forget();
        }
    }

    /// Which one is to be seen: the playhead's; or, while a fade is pulled,
    /// the one where that has all its light.
    fn seen(&self) -> u32 {
        let Some(Hold { what: Grip::Fade(i, right), .. }) = self.hold else { return self.head };
        let (s, p) = (pieces::starts(&self.now)[i], self.now[i]);
        s + if right { p.long() - 1 - p.outs } else { p.ins.min(p.long() - 1) }
    }

    /// What is to be seen now, by its films' own pictures.
    fn picture(&self) -> Option<Look> {
        let l = pieces::look(&self.now, self.seen())?;
        let own = |(of, n): At| (of, self.reels[of].picture(n));
        Some(Look { at: own(l.at), over: l.over.map(|(a, k)| (own(a), k)), ..l })
    }

    fn has(&self, at: At) -> bool {
        self.sharp.iter().any(|s| s.0 == at && (s.1.width(), s.1.height()) == self.size(at.0)) || self.blank.contains(&at)
    }

    /// Has the eye look for what is missing: first what is to be seen, then
    /// what one comes to next.
    fn want(&mut self, now: Instant) {
        if self.play.is_some() {
            return;
        }
        let Some(l) = self.picture() else { return };
        let mut at = [Some(l.at), l.over.map(|o| o.0)].into_iter().flatten().find(|a| !self.has(*a));
        if at.is_none() {
            let (of, k) = l.at;
            let most = self.reels[of].count() - 1;
            let next = |j: u32| if self.back { k.checked_sub(j) } else { Some(k + j).filter(|k| *k <= most) };
            // (With so few kept there is no room for more than those.)
            at = (1..=2).filter_map(next).map(|k| (of, k)).find(|a| !self.has(*a));
        }
        let Some((of, k)) = at.filter(|a| self.asked != Some(*a)) else { return };
        self.asked = Some((of, k));
        self.asked_at = now;
        let size = self.size(of);
        self.eye.ask(&self.reels[of], (of, k), size, self.back);
    }

    /// Whether a picture that will come is still to come.
    pub fn waits(&self) -> bool {
        !self.lies || self.asked.is_some() || self.reads() || self.shelf.waits() || self.small.iter().any(|s| s.px.iter().any(|p| p.is_none()))
    }

    /// Its first picture has come; it has one to show from then on.
    pub fn laid(&self) -> bool {
        self.lies
    }

    // ---- What was done, and what is ----

    fn whole(&self) -> Vec<Piece> {
        self.reels.first().map(|r| vec![Piece::whole(0, 0, r.long)]).unwrap_or_default()
    }

    /// The pieces are what the steps say.
    fn settled(&mut self) {
        self.now = self.steps.made().last().cloned().unwrap_or_else(|| self.whole());
        self.head = self.head.min(pieces::long(&self.now));
        self.passes();
    }

    /// The last one played is no longer what is to be seen.
    fn passes(&mut self) {
        if let Some((_, p)) = self.still.take() {
            self.former.replace(p).into_iter().for_each(Pic::forget);
        }
    }

    /// That was one step, if it changed anything.
    fn step(&mut self) {
        let was = self.steps.made().last().cloned().unwrap_or_else(|| self.whole());
        if self.now != was {
            self.steps.add(self.now.clone());
        }
        self.passes();
        self.strip.more = false;
    }

    /// The piece that is meant: the one the playhead is in.
    pub fn chosen_piece(&self) -> usize {
        pieces::at(&self.now, self.head)
    }

    fn go(&mut self, n: u32, now: Instant) {
        self.stop(now);
        let n = n.min(pieces::long(&self.now));
        if n != self.head {
            self.back = n < self.head;
            self.head = n;
            self.passes();
            // (What never came is asked for once more.)
            self.blank.clear();
        }
        self.want(now);
    }

    fn change(&mut self, now: Instant, f: impl FnOnce(&mut Self) -> bool) {
        self.stop(now);
        self.settle(now);
        let (from, was) = (self.spots(now), self.now.clone());
        if f(self) {
            self.head = self.head.min(pieces::long(&self.now));
            self.step();
            self.strip.glide(from, &self.now, &was, now);
            self.hears(now);
        }
        self.want(now);
    }

    /// There is a lane for what is heard while anything on the strip can be.
    fn hears(&mut self, now: Instant) {
        let loud = self.used().any(|r| r.sound);
        if loud != std::mem::replace(&mut self.loud, loud) {
            self.lane.go(f32::from(u8::from(loud)), now, 0, strip::SETTLE, Curve::Out);
        }
    }

    // ---- Playing ----

    pub fn plays(&self) -> bool {
        self.play.is_some()
    }

    fn start(&mut self, now: Instant) {
        self.settle(now);
        if self.reels.is_empty() {
            return;
        }
        if self.head >= pieces::long(&self.now) {
            self.head = 0;
            self.passes();
        }
        self.eye.rest();
        self.asked = None;
        self.back = false;
        self.play = Some(Playing { by: Play::new(&self.reels, &self.now, self.head, self.shown, self.loud && !self.patient), from: self.head, n: 0, since: None, asked: None, apart: 1.0 / RATE as f64 });
    }

    fn stop(&mut self, now: Instant) {
        if self.play.take().is_some() {
            self.want(now);
        }
    }

    /// The picture that is due.
    fn turn(&mut self, now: Instant) {
        let Some(p) = self.play.as_mut() else { return };
        p.paced(now);
        let mut came = None;
        let mut over = false;
        loop {
            // (By what is heard, if something is: the first picture stands
            // until that begins. If it can't, or ends early, by the clock.)
            let own = p.since.map_or(0, |t| (now.saturating_duration_since(t).as_secs_f64() * RATE as f64 + 0.01) as u32);
            let due = match p.by.heard.as_ref().map(|h| h.at(now)) {
                Some(Clock::Waits) => {
                    p.since = p.since.map(|_| now);
                    0
                }
                Some(Clock::At(t, s)) => {
                    let s = s + now.saturating_duration_since(t).as_secs_f64();
                    p.since = p.since.and_then(|_| now.checked_sub(Duration::from_secs_f64(s)));
                    ((s + p.apart * 1.5) * RATE as f64) as u32
                }
                _ => own,
            };
            if p.n > due {
                break;
            }
            let next = if self.patient { p.by.pics.recv().map_err(|_| mpsc::TryRecvError::Disconnected) } else { p.by.pics.try_recv() };
            match next {
                Ok(px) => {
                    p.since.get_or_insert(now);
                    p.n += 1;
                    came = Some(px);
                }
                Err(mpsc::TryRecvError::Empty) => {
                    // It is late: the clock waits for it.
                    if p.since.is_some() && !matches!(p.by.heard.as_ref().map(|h| h.at(now)), Some(Clock::At(..))) {
                        p.since = now.checked_sub(eyes::time(p.n));
                    }
                    break;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    over = true;
                    break;
                }
            }
        }
        if let Some(px) = came {
            self.head = p.from + p.n - 1;
            if let Some((_, old)) = self.still.replace((self.head, Pic::new(px))) {
                old.forget();
            }
        }
        if over {
            let end = pieces::long(&self.now);
            if p.n > 0 && self.head + 1 >= end {
                self.head = end;
                self.still.iter_mut().for_each(|s| s.0 = end);
            }
            self.stop(now);
        }
    }

    // ---- What it is asked to do ----

    pub fn does(&mut self, s: Sign, now: Instant) {
        // (It is still being looked at.)
        if self.reels.is_empty() {
            return;
        }
        match s {
            Sign::Play if self.play.is_some() => self.stop(now),
            Sign::Play => self.start(now),
            Sign::Split => {
                let id = self.ids;
                self.ids += 1;
                self.change(now, |f| pieces::split(&mut f.now, f.head, id));
            }
            Sign::Cross => self.change(now, |f| {
                let Some(i) = f.joint() else { return false };
                let (left, right) = (f.now[i - 1].long(), f.now[i].long());
                f.now[i].over = if f.now[i].over > 0 { 0 } else { OVER.min(left / 2).min(right / 2) };
                pieces::tidy(&mut f.now);
                // (Where it begins: that is what one looks at next.)
                f.head = pieces::starts(&f.now)[i];
                true
            }),
            Sign::Mute if !self.loud => {}
            Sign::Mute => self.change(now, |f| {
                let i = f.chosen_piece();
                f.now[i].mute = !f.now[i].mute;
                true
            }),
            Sign::Remove => self.change(now, |f| {
                let i = f.chosen_piece();
                let at = pieces::starts(&f.now)[i];
                pieces::remove(&mut f.now, i) && {
                    f.head = at;
                    true
                }
            }),
        }
    }

    /// Between which two the playhead is nearest: the second one of them.
    fn joint(&self) -> Option<usize> {
        let s = pieces::starts(&self.now);
        (1..self.now.len()).min_by_key(|i| (s[*i] + self.now[*i].over / 2).abs_diff(self.head))
    }

    /// Space; the arrows, a second with Shift; Home and End; S, X, Delete, I
    /// and O (where those letters are).
    pub fn key(&mut self, k: &Key, now: Instant) {
        const S: u32 = 31;
        const X: u32 = 45;
        const M: u32 = 50;
        const LESS: u32 = 12;
        const MORE: u32 = 13;
        const I: u32 = 23;
        const O: u32 = 24;
        if self.shelf_key(k, now) {
            return;
        }
        if self.reels.is_empty() {
            return;
        }
        let by = if k.shift { RATE } else { 1 };
        // (Only letters come with a code that is theirs: kbd.rs.)
        let code = match k.ch {
            Some('-') => LESS,
            Some('=' | '+') => MORE,
            _ => k.code,
        };
        match code {
            keys::SPACE => self.does(Sign::Play, now),
            keys::LEFT => self.go(self.head.min(pieces::long(&self.now).max(1) - 1 + u32::from(k.shift)).saturating_sub(by), now),
            keys::RIGHT => self.go((self.head + by).min(pieces::long(&self.now)), now),
            keys::HOME => self.go(0, now),
            keys::END => self.go(pieces::long(&self.now), now),
            S => self.does(Sign::Split, now),
            X => self.does(Sign::Cross, now),
            M => self.does(Sign::Mute, now),
            A => self.shelve(now),
            LESS | MORE if self.loud => {
                // (Held down or pressed again at once, it is one step.)
                let id = self.now[self.chosen_piece()].id;
                if self.strip.more && self.strip.said.is_some_and(|s| s.0 == id && now.saturating_duration_since(s.1) < ONCE) {
                    self.steps.undo();
                }
                self.change(now, |f| {
                    let i = f.chosen_piece();
                    let p = &mut f.now[i];
                    // (Muted, from where it was.)
                    (p.loud, p.mute) = (if code == LESS { p.loud.saturating_sub(STEP) } else { (p.loud + STEP).min(LOUD) }, false);
                    true
                });
                (self.strip.said, self.strip.more) = (Some((id, now)), true);
            }
            keys::DELETE | keys::BACKSPACE => self.does(Sign::Remove, now),
            I | O => self.change(now, |f| {
                let i = f.chosen_piece();
                let (at, p) = (pieces::starts(&f.now)[i], f.now[i]);
                if k.code == I && f.head >= at + p.long() {
                    return false;
                }
                // (At the very end one sees the last one still.)
                let j = (f.head - at).min(p.long() - 1);
                // (The picture one sees is the first one, or the last.)
                if k.code == I {
                    pieces::trim(&mut f.now, i, false, (p.a + j) as i64, f.reels[p.of].long);
                    f.head = pieces::starts(&f.now)[i];
                } else {
                    pieces::trim(&mut f.now, i, true, (p.a + j + 1) as i64, f.reels[p.of].long);
                    f.head = pieces::starts(&f.now)[i] + f.now[i].long() - 1;
                }
                true
            }),
            _ => {}
        }
    }

    /// The pointer is changing something.
    fn changes(&self) -> bool {
        self.hold.as_ref().is_some_and(|h| h.moved && !matches!(h.what, Grip::Head | Grip::Picture))
    }

    /// It is not as it came.
    pub fn marked(&self) -> bool {
        self.changes() || self.due || self.steps.made() != self.before.made()
    }

    pub fn undoes(&self) -> (bool, bool) {
        (self.changes() || !self.steps.made().is_empty(), self.steps.more())
    }

    pub fn undo(&mut self, now: Instant) {
        self.again(now, |s| s.undo().is_some());
    }

    pub fn redo(&mut self, now: Instant) {
        self.again(now, |s| s.redo().is_some());
    }

    fn again(&mut self, now: Instant, f: impl FnOnce(&mut Steps<Vec<Piece>>) -> bool) {
        self.stop(now);
        self.settle(now);
        let (from, was) = (self.spots(now), self.now.clone());
        self.strip.more = false;
        if f(&mut self.steps) {
            self.settled();
            self.strip.glide(from, &self.now, &was, now);
            self.hears(now);
        }
        self.want(now);
    }

    /// As it came. (What was done can be had back.)
    pub fn forget(&mut self, now: Instant) {
        self.end(now);
        self.steps.back_to(&self.before);
        self.settled();
    }

    /// What has become of it: None if nothing has, or an order for the new
    /// film; an empty one, if it is the first film as it was.
    pub fn make(&mut self, now: Instant) -> Option<Order> {
        self.end(now);
        if self.reels.is_empty() || !self.due && self.steps.made() == self.before.made() {
            return None;
        }
        self.due = false;
        let whole = pieces::untouched(&self.now, self.reels[0].long);
        Some(Order { reels: self.reels.clone(), pieces: if whole { vec![] } else { self.now.clone() } })
    }

    /// Nobody looks at it any more: its children end, now.
    fn end(&mut self, now: Instant) {
        self.settle(now);
        self.play = None;
        self.eye.rest();
        self.calls_off();
        self.drop = None;
        self.shelf.shut(now);
        self.kids.iter().for_each(|k| k.over());
    }

    pub fn cut(&self) -> Option<Cut> {
        (!self.reels.is_empty()).then(|| Cut { reels: self.reels.clone(), steps: self.steps.clone(), due: self.due })
    }

    /// The print's photo of it: its first picture that is not dark.
    pub fn photo(&self, size: (u32, u32)) -> Option<Pixmap> {
        let p = self.now.first()?;
        let n = (p.a + p.ins).min(p.b - 1);
        let k = self.reels[p.of].picture(n);
        let of = self.sharp.iter().find(|s| s.0 == (p.of, k)).map(|s| &s.1).or_else(|| self.near(p.of, n))?;
        // (One of another shape lies in the first one's, with black.)
        let (w, h) = eyes::within((of.width(), of.height()), size);
        let small = shrink(of.data(), (of.width(), of.height()), (w, h));
        if (w, h) == size {
            return Some(small);
        }
        let mut out = Pixmap::new(size.0, size.1)?;
        out.fill(tiny_skia::Color::BLACK);
        out.draw_pixmap(((size.0 - w) / 2) as i32, ((size.1 - h) / 2) as i32, small.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        Some(out)
    }

    // ---- The pointer on the strip ----

    pub fn held(&self) -> bool {
        self.hold.is_some()
    }

    /// Over it, there.
    pub fn hover(&mut self, at: Option<(f32, f32)>, now: Instant) {
        self.over = at.filter(|_| !self.shelf.open).and_then(|(x, y)| self.grip(x, y, now));
        if let Some((x, y)) = at.filter(|_| self.shelf.open) {
            self.shelf.over(x, y);
            self.over = self.plus(x, y).then_some(Grip::More);
        }
    }

    /// What a press there would take hold of; and what it has hold of.
    pub fn grips(&self) -> Option<Grip> {
        self.hold.as_ref().map(|h| h.what).or(self.over)
    }

    pub fn press(&mut self, x: f32, y: f32, now: Instant) -> bool {
        if self.shelf.open {
            self.picks(x, y, now);
            return true;
        }
        let Some(g) = self.grip(x, y, now) else { return false };
        if g == Grip::More {
            self.shelve(now);
            return true;
        }
        self.take(g, x, now);
        self.hold.iter_mut().for_each(|h| h.y = (y, y));
        true
    }

    /// The large picture is pressed.
    pub fn press_picture(&mut self, x: f32, now: Instant) {
        if !self.reels.is_empty() {
            self.take(Grip::Picture, x, now);
        }
    }

    /// The pointer lets go. A click on the picture plays, or stops.
    pub fn release(&mut self, now: Instant) {
        let clicked = self.hold.as_ref().is_some_and(|h| h.what == Grip::Picture && !h.moved);
        self.settle(now);
        self.puts(now);
        if clicked {
            self.does(Sign::Play, now);
        }
    }

    fn take(&mut self, what: Grip, x: f32, now: Instant) {
        self.settle(now);
        if what != Grip::Picture {
            self.stop(now);
        }
        let spots = self.spots(now);
        let (scale, origin) = self.strip.fits(&self.now);
        match what {
            Grip::Picture | Grip::More => {}
            Grip::Head => self.go(self.strip.when(&self.now, &spots, x), now),
            Grip::End(i, right) => {
                let s = pieces::starts(&self.now);
                self.go(if right { s[i] + self.now[i].long() - 1 } else { s[i] }, now);
            }
            // (What it is about is to be seen, if it is not.)
            Grip::Fade(i, _) if i != self.chosen_piece() => self.go(pieces::starts(&self.now)[i] + self.now[i].over, now),
            Grip::Fade(..) => {}
            Grip::Loud(_) | Grip::Piece(_) => self.go(self.strip.when(&self.now, &spots, x), now),
        }
        self.hold = Some(Hold { was: self.now.clone(), what, x, scale, origin, moved: false, at: x, over: vec![], from: self.head, y: (0.0, 0.0) });
        self.want(now);
    }

    /// The pointer pulls it there. False: it has hold of nothing.
    pub fn pull_to(&mut self, x: f32, y: f32, now: Instant) -> bool {
        self.hold.iter_mut().for_each(|h| h.y.1 = y);
        self.pull(x, now)
    }

    pub fn pull(&mut self, x: f32, now: Instant) -> bool {
        let Some(h) = self.hold.as_mut() else { return false };
        let by = x - h.x;
        // (A click is not a pull.)
        let up = h.y.0 - h.y.1;
        let far = if matches!(h.what, Grip::Loud(_)) { up } else { by };
        if !h.moved && h.what != Grip::Head && far.abs() < 4.0 {
            return true;
        }
        (h.moved, h.at) = (true, x);
        let (what, was, scale, from) = (h.what, h.was.clone(), h.scale, h.from);
        match what {
            Grip::More => {}
            Grip::Picture => {
                // (As far as on the strip, but from where it is.)
                self.stop(now);
                self.go((from as f32 + by / scale).round().max(0.0) as u32, now);
            }
            Grip::Head => {
                let spots = self.spots(now);
                self.go(self.strip.when(&self.now, &spots, x), now);
            }
            Grip::End(i, right) => {
                let p = was[i];
                let from = if right { p.b } else { p.a };
                let to = from as i64 + self.strip.far(by, x, right, scale) as i64;
                self.now = was;
                pieces::trim(&mut self.now, i, right, to, self.reels[p.of].long);
                let s = pieces::starts(&self.now);
                let head = if right { s[i] + self.now[i].long() - 1 } else { s[i] };
                self.back = head < self.head || !right && self.now[i].a < from;
                self.head = head;
                self.passes();
                self.want(now);
            }
            Grip::Fade(i, right) => {
                self.now = was;
                let p = &mut self.now[i];
                let (all, other) = (p.long().saturating_sub(1), if right { p.ins } else { p.outs });
                let by = if right { -by } else { by } / scale;
                let n = |v: u32| (v as f32 + by).round().clamp(0.0, all.saturating_sub(other) as f32) as u32;
                if right {
                    p.outs = n(p.outs);
                } else {
                    p.ins = n(p.ins);
                }
                pieces::tidy(&mut self.now);
                self.passes();
                self.want(now);
            }
            Grip::Loud(i) => {
                // (Two to a pixel, and in fives.)
                self.now = was;
                let n = ((self.now[i].volume() as f32 + up * 2.0) / 5.0).round().clamp(0.0, LOUD as f32 / 5.0) as u32 * 5;
                (self.now[i].loud, self.now[i].mute) = (n, false);
            }
            Grip::Piece(i) => {
                let id = was[i].id;
                let from = self.spots(now);
                let to = self.strip.lifts(&was, i, by);
                // Not past the other's middle: it lies over that, and one
                // comes up over the other. (The other way, there is less of
                // it.)
                let pulls = |j: usize, by: f32| {
                    let had = was.get(j).filter(|_| j > 0)?.over;
                    let n = (had as f32 + by / scale).round().max(0.0) as u32;
                    (by.abs() >= PULLED && n != had).then_some((j, n))
                };
                let over = if to == i { [pulls(i, -by), pulls(i + 1, by)].into_iter().flatten().collect() } else { vec![] };
                self.hold.iter_mut().for_each(|h| h.over = over.clone());
                let mut next = was;
                pieces::shift(&mut next, i, to);
                if next.iter().map(|p| p.id).ne(self.now.iter().map(|p| p.id)) {
                    let was = std::mem::replace(&mut self.now, next);
                    self.strip.glide(from, &self.now, &was, now);
                    let at = self.now.iter().position(|p| p.id == id).unwrap_or(0);
                    self.head = pieces::starts(&self.now)[at];
                    self.passes();
                    self.want(now);
                }
            }
        }
        true
    }

    /// It is let go of: that was a step.
    pub fn settle(&mut self, now: Instant) {
        let Some(h) = self.hold.take() else { return };
        self.want(now);
        if matches!(h.what, Grip::Head | Grip::Picture) || !h.moved {
            return;
        }
        if let Grip::Loud(i) = h.what {
            self.strip.said = self.now.get(i).map(|p| (p.id, now));
        }
        let from = self.strip.held(&self.now, &h, now);
        self.strip.lift = None;
        let was = self.now.clone();
        for (i, n) in &h.over {
            self.now[*i].over = *n;
            pieces::tidy(&mut self.now);
            self.head = pieces::starts(&self.now)[*i];
        }
        self.head = self.head.min(pieces::long(&self.now));
        self.step();
        self.want(now);
        self.strip.glide(from, &self.now, &was, now);
    }

    // ---- How it is seen ----

    /// Where the pieces are now.
    fn spots(&self, now: Instant) -> Vec<Spot> {
        match &self.hold {
            Some(h) if h.moved => self.strip.held(&self.now, h, now),
            _ => self.strip.spots(&self.now, now),
        }
    }

    /// The small picture nearest to that, if it is there.
    fn near(&self, of: usize, n: u32) -> Option<&Pic> {
        let (r, s) = (&self.reels[of], self.small.get(of)?);
        let there = s.which.iter().zip(&s.px).filter_map(|(k, p)| Some((r.slot(*k).abs_diff(n), &p.as_ref()?.0)));
        there.min_by_key(|t| t.0).map(|t| t.1)
    }

    /// The best there is of this one: itself; the one that was there, if that
    /// is close; a small one from nearby; whatever is nearest.
    fn best(&self, at: At, n: u32) -> Option<(At, &Pic)> {
        let get = |a: At| self.sharp.iter().find(|s| s.0 == a).map(|s| (s.0, &s.1));
        let r = &self.reels[at.0];
        get(at)
            .or_else(|| self.last.filter(|l| l.0 == at.0 && r.slot(l.1).abs_diff(n) <= CLOSE).and_then(get))
            .or_else(|| self.near(at.0, n).map(|p| (at, p)))
            .or_else(|| self.sharp.iter().filter(|s| s.0 .0 == at.0).min_by_key(|s| s.0 .1.abs_diff(at.1)).map(|s| (s.0, &s.1)))
    }

    /// The picture, at `at` in the canvas's pixels.
    pub fn draw(&mut self, cv: &mut Canvas, at: Rect, a: f32, now: Instant) {
        self.turn(now);
        let lay = |cv: &mut Canvas, p: &Pic, a: f32| {
            let [x, y, r, b] = at.map(f32::round);
            let k = ((r - x) / p.width() as f32).min((b - y) / p.height() as f32);
            // (To the pixel, where it is as large as it is seen.)
            let k = if (k - 1.0).abs() < 0.003 { 1.0 } else { k };
            let (w, h) = (p.width() as f32 * k, p.height() as f32 * k);
            let (dx, dy) = (((r - x - w) / 2.0).round(), ((b - y - h) / 2.0).round());
            let quality = if k == 1.0 { FilterQuality::Nearest } else { FilterQuality::Bilinear };
            // Black only beside it: under it, it would darken what it comes over.
            if w + 1.5 < r - x || h + 1.5 < b - y {
                let (l, t) = (x + dx, y + dy);
                let (e, f) = ((l + w).round().min(r), (t + h).round().min(b));
                for [x, y, r, b] in [[x, y, r, t], [x, f, r, b], [x, t, l, f], [e, t, r, f]] {
                    if r > x && b > y {
                        fill_rect(cv, x, y, r - x, b - y, Rgba(0, 0, 0, a));
                    }
                }
            }
            cv.draw_image(0, 0, p, &PixmapPaint { opacity: a, quality, ..Default::default() }, Transform::from_row(k, 0.0, 0.0, k, x + dx, y + dy));
        };
        if let Some((_, p)) = self.still.as_ref().filter(|s| s.0 == self.seen() || self.play.is_some()) {
            return lay(cv, p, a);
        }
        let (Some(l), Some(n)) = (self.picture(), pieces::look(&self.now, self.seen())) else { return };
        let Some((drawn, p)) = self.best(l.at, n.at.1) else {
            // Nothing of that film is there yet: what was there stands. (If
            // none will come it is black.)
            if self.blank.contains(&l.at) {
                let [x, y, r, b] = at.map(f32::round);
                return fill_rect(cv, x, y, r - x, b - y, Rgba(0, 0, 0, a));
            }
            let was = || self.last.and_then(|k| self.sharp.iter().find(|s| s.0 == k)).map(|s| &s.1);
            if let Some(p) = self.former.as_ref().or_else(was) {
                lay(cv, p, a);
            }
            return;
        };
        lay(cv, p, a);
        if l.light < 1.0 {
            let [x, y, r, b] = at.map(f32::round);
            fill_rect(cv, x, y, r - x, b - y, Rgba(0, 0, 0, a * (1.0 - l.light)));
        }
        if let (Some((o, k)), Some((m, _))) = (l.over, n.over) {
            if let Some((_, p)) = self.best(o, m.1) {
                lay(cv, p, a * k);
            }
        }
        self.last = Some(drawn);
        self.former.take().into_iter().for_each(Pic::forget);
    }

    pub fn busy(&self, now: Instant) -> bool {
        self.play.is_some() || self.reads() || self.strip.busy(now) || self.lane.busy(now) || self.shelf.busy(now) || self.small.iter().any(|s| s.px.iter().flatten().any(|p| now.saturating_duration_since(p.1).as_millis() < strip::COMES as u128))
    }

    pub fn signs(&self) -> Vec<Sign> {
        SIGNS.into_iter().chain((self.loud || self.tall > strip::foot(false)).then_some(Sign::Mute)).collect()
    }

    pub fn sign(&self, s: Sign) -> &'static [&'static str] {
        match s {
            Sign::Play if self.plays() => art::PAUSE,
            Sign::Play => art::PLAY,
            Sign::Split => SCISSORS,
            Sign::Cross => CROSS,
            Sign::Remove => art::TRASH,
            Sign::Mute if self.now.get(self.chosen_piece()).is_some_and(|p| p.volume() == 0) => MUTED,
            Sign::Mute => SPEAKER,
        }
    }

    pub fn says(&self, s: Sign) -> (&'static str, &'static str) {
        match s {
            Sign::Play if self.plays() => ("Pause", "Space"),
            Sign::Play => ("Play", "Space"),
            Sign::Split => ("Split here", "S"),
            Sign::Cross => ("Crossfade", "X"),
            Sign::Remove => ("Remove piece", "Del"),
            Sign::Mute if self.now.get(self.chosen_piece()).is_some_and(|p| p.volume() == 0) => ("Unmute piece", "M"),
            Sign::Mute => ("Mute piece", "M"),
        }
    }

    pub fn color(&self, s: Sign, over: bool) -> Rgba {
        let can = match s {
            Sign::Play | Sign::Mute => true,
            Sign::Split => {
                let mut p = self.now.clone();
                pieces::split(&mut p, self.head, 0)
            }
            Sign::Cross | Sign::Remove => self.now.len() > 1,
        };
        match s {
            _ if !can => SURFACE2.a(0.6),
            Sign::Remove if over => RED,
            _ if over => TEXT,
            _ => OVERLAY1,
        }
    }
}

impl Drop for Film {
    fn drop(&mut self) {
        self.kids.iter().for_each(|k| k.over());
        // (The GPU's copies.)
        self.sharp.drain(..).for_each(|s| s.1.forget());
        self.shelf.clear();
        self.still.take().into_iter().for_each(|s| s.1.forget());
        self.former.take().into_iter().for_each(Pic::forget);
        for s in self.small.drain(..) {
            s.px.into_iter().flatten().for_each(|p| p.0.forget());
            s.thumbs.into_iter().flatten().for_each(Pic::forget);
        }
    }
}
