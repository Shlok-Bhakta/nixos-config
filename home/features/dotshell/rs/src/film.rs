// Film: five frames of it, the newest to the right, as the past is to the
// left on the day ruler. Its holes are the shell's dots; those over and under
// the middle are lit, and that is the gate. What moves is one number, the
// frame that is in the middle, which goes to where the taps have sent it from
// wherever it is; nothing waits for anything.
//
// The windows last used come on it (cut/, Cutaway). What is on a frame, and
// how large it is, is theirs (Stock); how the film stands is a Reel.
//
// The surface has its size from the start: the film, and above it the room
// the grains need as they go.
use crate::app::{App, Kind};
use crate::gfx::{Canvas, Pic};
use crate::osd::paint::{stamp, Masks};
use crate::state::State;
use crate::theme::*;
use crate::ui::anim::Fade;
use crate::ui::draw::Rgba;
use crate::ui::flow::{Curve, Glide};
use crate::ui::text::Text;
use crate::ui::Hit;
use crate::view::{Cx, Spec, View};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};
use tiny_skia::Pixmap;

/// CLOCK_MONOTONIC in ms, as the keys' times are.
pub fn clock() -> u32 {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t) };
    (t.tv_sec as u64 * 1000 + t.tv_nsec as u64 / 1_000_000) as u32
}

/// How long ago a key was, if it tells the time as we do.
pub fn since(key: u32) -> Option<u32> {
    Some(clock().wrapping_sub(key)).filter(|ms| key != 0 && *ms < 60_000)
}

/// The holes' edge above and below the frames.
const EDGE: i32 = 20;
/// The grains' room.
const AIR: i32 = 88;
/// Above the screen's edge, as the keyboard and the OSD have it.
const FOOT: i32 = 28;

/// The holes: the shell's dot, so far apart (a frame and its way to the next
/// is a whole number of them, so the film at rest always looks the same).
pub const R: f32 = 1.5;
const HOLES: i32 = 12;

const TAP: u64 = 120;
/// How long it moves for a tap, and as it comes.
pub const MOVES: Duration = Duration::from_millis(TAP);
pub const COMES: Duration = Duration::from_millis(TAP + 40);
/// What there is to see comes in within this.
pub const SOFTLY: Duration = Duration::from_millis(SOFT);
const COME: u32 = 90;
const GO: u32 = 110;
/// The holes are alight for this long before, if it was only copied.
const KEPT: u32 = 160;
/// The gate's frame is grains after this.
const BREAK: f32 = 50.0;
/// How far, in dots across and down, it breaks: 40.
const ACROSS: i32 = 8;
const DOWN: i32 = 5;
/// At the end of the film: so far, there and back.
const NUDGE: f32 = 9.0;
/// What there is to see of a frame later comes in.
const SOFT: u64 = 100;
/// The light a frame has less, beside the gate.
pub const DIM: f32 = 0.58;
/// Frames looked after on either side of the gate: the two in sight, and one.
const NEAR: usize = 3;

/// How the film is there, or goes.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Phase {
    #[default]
    Off,
    Up,
    /// Backed out: it fades.
    Left,
    /// Pasted, or gone to: the frame in the gate falls to grains.
    Given,
    /// Copied, but there is nowhere to paste it: all of the holes light up.
    Kept,
}

/// What a frame is of.
pub trait Named {
    fn id(&self) -> &str;
}

/// What a film shows: `C` is what its frames are of, `F` what has come of
/// each since.
pub struct Reel<C, F> {
    pub phase: Phase,
    pub clips: Vec<C>,
    /// The one in the gate; 0 is the newest.
    pub gate: usize,
    pub frames: HashMap<String, F>,
    /// How often the film ran into its end, and which one (1: the oldest).
    pub bumps: (u32, i32),
    /// Counts the times it came up, so that one is told from the next.
    pub round: u32,
    /// Where what the gate's frame goes to is from here (its middle).
    pub toward: (f32, f32),
    /// The round, the gate and the bumps last drawn, for the trace.
    pub drawn: (u32, usize, u32),
    /// The frames cut out of it since it came up, and where each was then.
    pub cuts: Vec<(usize, String)>,
}

impl<C, F> Default for Reel<C, F> {
    fn default() -> Self {
        Reel { phase: Phase::Off, clips: vec![], gate: 0, frames: HashMap::new(), bumps: (0, 0), round: 0, toward: (0.0, 0.0), drawn: (0, 0, 0), cuts: vec![] }
    }
}

impl<C: Named, F> Reel<C, F> {
    /// Comes up with this one in the gate.
    pub fn wind(&mut self, clips: Vec<C>, frames: HashMap<String, F>, gate: usize) {
        self.gate = gate;
        self.clips = clips;
        self.frames = frames;
        self.bumps = (0, 0);
        self.cuts.clear();
        self.round = self.round.wrapping_add(1);
        self.phase = Phase::Up;
    }

    /// One frame older (1) or newer (-1), or a nudge at the end of the film.
    pub fn step(&mut self, by: i32) {
        if self.phase != Phase::Up {
            return;
        }
        match self.gate.checked_add_signed(by as isize).filter(|g| *g < self.clips.len()) {
            Some(g) => self.gate = g,
            None => self.bumps = (self.bumps.0.wrapping_add(1), by),
        }
    }

    /// One is cut out, and the film joined again: the gate keeps its frame,
    /// or gets the next older one, or the newer at the end.
    pub fn splice(&mut self, id: &str) {
        let Some(i) = self.clips.iter().position(|c| c.id() == id).filter(|_| self.phase == Phase::Up) else { return };
        self.clips.remove(i);
        self.frames.remove(id);
        self.cuts.push((i, id.to_string()));
        if i < self.gate || self.gate >= self.clips.len() {
            self.gate = self.gate.saturating_sub(1);
        }
    }

    pub fn leave(&mut self, how: Phase) {
        if self.phase == Phase::Up {
            self.phase = how;
        }
    }

    pub fn in_gate(&self) -> Option<&str> {
        self.clips.get(self.gate).map(|c| c.id())
    }

    pub fn now(&self) -> (u32, usize, u32) {
        (self.round, self.gate, self.bumps.0)
    }

    pub fn clear(&mut self) {
        *self = Reel { round: self.round, ..Default::default() };
    }
}

/// Those to have with this one in the gate: that first, then outwards.
pub fn near<C: Named>(clips: &[C], gate: usize) -> Vec<String> {
    let at = std::iter::once(Some(gate)).chain((1..=NEAR).flat_map(|d| [gate.checked_add(d), gate.checked_sub(d)]));
    at.flatten().filter_map(|i| clips.get(i)).map(|c| c.id().to_string()).collect()
}

impl<C: Named, F> Reel<C, F> {
    /// What to ask for next: what is in sight and not there yet; if all of
    /// that is, what is about to be.
    pub fn wanted(&self, had: &[(String, F)]) -> Vec<String> {
        let all = near(&self.clips, self.gate);
        let new = |ids: &[String]| ids.iter().filter(|id| !self.frames.contains_key(*id) && !had.iter().any(|h| h.0 == **id)).cloned().collect::<Vec<_>>();
        // (The gate's, and two on either side: those are the first.)
        let sight = |id: &String| self.clips.iter().position(|c| c.id() == id).is_some_and(|i| i.abs_diff(self.gate) < NEAR);
        let n = all.iter().take_while(|id| sight(id)).count();
        let first = new(&all[..n]);
        if first.is_empty() { new(&all[n..]) } else { first }
    }

    /// One has come. The gate's is shown at once, the others when all in
    /// sight are there: they come in as one. True if they do now.
    pub fn came(&mut self, had: &mut Vec<(String, F)>, id: String, frame: F) -> bool {
        if self.in_gate() == Some(&id) {
            self.frames.insert(id, frame);
        } else if self.clips.iter().any(|c| c.id() == id) {
            had.push((id, frame));
        }
        let left = self.wanted(had);
        let whole = !left.iter().any(|id| self.clips.iter().position(|c| c.id() == id).is_some_and(|i| i.abs_diff(self.gate) < NEAR));
        if whole {
            self.frames.extend(had.drain(..));
        }
        whole
    }
}

/// A frame as it is seen.
pub struct Look {
    pub pic: Pic,
    /// How much of its light it loses beside the gate: a picture has more.
    pub dim: f32,
    /// What is in its lower left corner, over all else, and how much that
    /// loses: it is to be read whatever the picture is.
    pub key: Option<(Pic, f32)>,
    /// Where on it the edge is that lights up in the gate (x, y, w, h).
    pub edge: Option<[f32; 4]>,
}

/// What is on a film.
pub trait Stock: 'static {
    type Item: Named;
    type Frame;
    /// A frame's size (and 8 more to the next: a multiple of HOLES).
    const FW: i32;
    const FH: i32;
    const NAME: &'static str;
    /// The grains are gone after this (ms).
    const GRAINS: f32;

    fn reel(st: &State) -> &Reel<Self::Item, Self::Frame>;
    fn reel_mut(st: &mut State) -> &mut Reel<Self::Item, Self::Frame>;
    /// How much there is to see of it: nothing yet (0), or more than before,
    /// which then comes in over what was there.
    fn stage(st: &State, item: &Self::Item, frame: Option<&Self::Frame>) -> u8;
    fn look(st: &State, text: &mut Text, item: &Self::Item, frame: Option<&Self::Frame>) -> Option<Look>;
}

/// Its surface goes, if it is there: fading, unless it was never seen.
pub fn leave<S: Stock>(app: &mut App, kind: Kind) {
    S::reel_mut(&mut app.st).leave(Phase::Left);
    if app.wins.iter().any(|w| w.kind == kind && !w.sent()) {
        // Not on screen yet: nothing to fade.
        app.close_kind(kind);
    }
    if !app.wins.iter().any(|w| w.kind == kind) {
        S::reel_mut(&mut app.st).clear();
    }
    app.dirty_kind(kind);
}

/// Its screen was unplugged, and took it along.
pub fn orphan<S: Stock>(app: &App, kind: Kind) -> bool {
    S::reel(&app.st).phase != Phase::Off && !app.wins.iter().any(|w| w.kind == kind)
}

/// Once it has faded, it and what it showed go.
pub fn sweep<S: Stock>(app: &mut App, kind: Kind) {
    if app.wins.iter().any(|w| w.kind == kind && w.view.done()) {
        app.close_kind(kind);
        S::reel_mut(&mut app.st).clear();
    }
}

/// What is on a frame, drawn once.
struct Cel {
    look: Look,
    stage: u8,
    /// It was not there when its frame came into sight; then, what was (an
    /// empty frame, if nothing).
    since: Option<Instant>,
    under: Option<Look>,
}

/// A frame that was cut out: the way between the two it was between closes,
/// from the side away from the gate.
struct Gone {
    /// The first frame older than it.
    at: usize,
    /// The newer ones come to it, and not the older ones.
    newer: bool,
    /// What is left of its room, 1 to 0.
    room: Glide,
    look: Option<Look>,
}

struct Grain {
    x: f32,
    y: f32,
    /// How far it gets, and when it starts (ms).
    far: (f32, f32),
    wait: f32,
    c: Rgba,
}

pub struct FilmView<S: Stock> {
    round: Option<u32>,
    phase: Phase,
    /// The frame in the middle, on its way to the gate's.
    pos: Glide,
    /// Where the light is: it goes with the film, but for the coming, when it is
    /// on the frame in the middle from the first.
    lit: Glide,
    gate: usize,
    bumps: u32,
    nudge: Glide,
    level: Fade<1>,
    /// The film, and a frame, with nothing on them.
    film: Option<Pic>,
    ground: Option<Pic>,
    cels: HashMap<String, Cel>,
    /// Those that have been seen with nothing on them yet.
    bare: HashSet<String>,
    gone_by: Vec<Gone>,
    cuts: usize,
    burst: Option<Instant>,
    kept: Option<Instant>,
    grains: Vec<Grain>,
    busy: bool,
    gone: bool,
    mask: Masks,
    out: Vec<(f32, f32, Rgba)>,
    /// For the flicker checker: the film while it runs, the grains.
    flying: Vec<Hit>,
    stock: std::marker::PhantomData<S>,
}

impl<S: Stock> Default for FilmView<S> {
    fn default() -> Self {
        FilmView {
            round: None,
            phase: Phase::Off,
            pos: Glide::still(0.0),
            lit: Glide::still(0.0),
            gate: 0,
            bumps: 0,
            nudge: Glide::still(0.0),
            level: Fade::at([0.0], Instant::now()),
            film: None,
            ground: None,
            cels: HashMap::new(),
            bare: HashSet::new(),
            gone_by: vec![],
            cuts: 0,
            burst: None,
            kept: None,
            grains: vec![],
            busy: false,
            gone: false,
            mask: Masks::new((R * 4.0) as u16),
            out: vec![],
            flying: vec![],
            stock: std::marker::PhantomData,
        }
    }
}

/// What was drawn on the CPU, as a picture.
#[allow(irrefutable_let_patterns)]
pub fn done(pm: Canvas) -> Option<Pic> {
    let Canvas::Cpu(p) = pm else { return None };
    Some(Pic::new(p))
}

/// An empty frame.
pub fn blank(w: i32, h: i32) -> Option<Canvas> {
    let mut pm = Canvas::Cpu(Pixmap::new(w as u32, h as u32)?);
    // (Solid to its corners: they are the film's.)
    pm.fill(CRUST);
    crate::ui::rrect(&mut pm, 0.0, 0.0, w as f32, h as f32, 5.0, BASE);
    Some(pm)
}

/// The film with nothing on it.
fn bare(w: i32, h: i32) -> Option<Pic> {
    let mut pm = Canvas::Cpu(Pixmap::new(w as u32, h as u32)?);
    crate::ui::rrect(&mut pm, 0.0, 0.0, w as f32, h as f32, 14.0, CRUST);
    crate::ui::rrect_border(&mut pm, 0.5, 0.5, w as f32 - 1.0, h as f32 - 1.0, 13.5, TEXT.a(0.09));
    done(pm)
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A fixed number from 0 to 1 for the nth grain.
fn chance(n: usize, of: u32) -> f32 {
    let h = (n as u32 + 1).wrapping_mul(2654435761).rotate_left(of * 7) ^ of.wrapping_mul(0x9e37_79b9);
    (h.wrapping_mul(2246822519) >> 16) as f32 / 65535.0
}

/// The grains a frame breaks into, each the brightest thing of its place.
fn grains(pic: &Pixmap, (x, y): (f32, f32), toward: (f32, f32)) -> Vec<Grain> {
    let (cw, ch) = (pic.width() as i32 / ACROSS, pic.height() as i32 / DOWN);
    let len = toward.0.hypot(toward.1).max(1.0);
    let way = (toward.0 / len, toward.1 / len);
    (0..ACROSS * DOWN)
        .map(|n| {
            let (l, t) = ((n % ACROSS) * cw, (n / ACROSS) * ch);
            let px = (t..t + ch).step_by(2).flat_map(|y| (l..l + cw).step_by(2).map(move |x| (x, y)));
            let at = |(x, y): (i32, i32)| pic.pixel(x as u32, y as u32).map_or((0, 0, 0), |p| (p.red(), p.green(), p.blue()));
            let best = px.map(at).max_by_key(|p| p.0 as u32 + p.1 as u32 + p.2 as u32).unwrap_or_default();
            // (Where there was nothing, the frame itself.)
            let c = if best.0.max(best.1).max(best.2) < 90 { OVERLAY0 } else { Rgba(best.0, best.1, best.2, 1.0) };
            let n = n as usize;
            let (far, aside) = (62.0 + 42.0 * chance(n, 1), 16.0 * (chance(n, 2) - 0.5));
            Grain {
                x: x + l as f32 + cw as f32 * (0.3 + 0.4 * chance(n, 3)),
                y: y + t as f32 + ch as f32 * (0.3 + 0.4 * chance(n, 4)),
                far: (way.0 * far - way.1 * aside, way.1 * far + way.0 * aside),
                wait: 30.0 * chance(n, 5),
                c,
            }
        })
        .collect()
}

/// One place on the film as it is drawn: from the left to the right, and
/// where the left of what is on it is.
struct Place {
    from: i32,
    to: i32,
    x: i32,
    what: What,
}

enum What {
    Frame(usize),
    Gone(usize),
}

impl<S: Stock> FilmView<S> {
    /// The way to the next frame.
    const STEP: i32 = S::FW + 8;
    /// Five of them.
    pub const W: i32 = 5 * Self::STEP;
    const FILM: i32 = S::FH + 2 * EDGE;
    pub const H: i32 = Self::FILM + AIR;
    /// The gate's middle, above the screen's edge.
    pub const MIDDLE: f32 = (FOOT + Self::FILM / 2) as f32;

    /// A picture with its left top at (x, y), and of it what is in `part` of
    /// the surface (left, top, right, bottom).
    fn lay(pm: &mut Canvas, src: &Pic, x: i32, y: i32, part: [i32; 4], opacity: f32) {
        pm.draw_part(src, x, y, [part[0].max(0), part[1], part[2].min(Self::W), part[3]], opacity.min(1.0));
    }

    /// What has been asked for since the last frame.
    fn follow(&mut self, cx: &mut Cx) {
        let (now, reel) = (cx.now, S::reel(cx.st));
        if self.round != Some(reel.round) {
            // (Seen fading still: it is another film, at the light it had.)
            self.round = Some(reel.round);
            self.phase = Phase::Off;
            (self.gate, self.bumps) = (reel.gate, reel.bumps.0);
            self.cels.clear();
            self.bare.clear();
            self.grains.clear();
            self.gone_by.clear();
            self.cuts = reel.cuts.len();
            (self.burst, self.kept, self.gone) = (None, None, false);
            self.nudge = Glide::still(0.0);
            // In from the frame before, as the tap would have moved it.
            self.pos = Glide::still(reel.gate as f32 - 1.0);
            self.pos.go(reel.gate as f32, now, 0, TAP + 40, Curve::Out);
            self.lit = Glide::still(reel.gate as f32);
        }
        for (i, id) in &reel.cuts[self.cuts.min(reel.cuts.len())..] {
            self.cut(*i, id, now);
        }
        self.cuts = reel.cuts.len();
        if self.gate != reel.gate {
            self.gate = reel.gate;
            self.pos.go(reel.gate as f32, now, 0, TAP, Curve::Out);
            // (The light is there first, and says what letting go would do.)
            self.lit.go(reel.gate as f32, now, 0, TAP / 2, Curve::Out);
        }
        if self.bumps != reel.bumps.0 {
            self.bumps = reel.bumps.0;
            self.nudge.go(NUDGE * reel.bumps.1 as f32, now, 0, 50, Curve::Out);
        } else if self.nudge.end() != 0.0 && !self.nudge.busy(now) {
            self.nudge.go(0.0, now, 0, TAP, Curve::Out);
        }
        if self.phase != reel.phase {
            self.phase = reel.phase;
            let (to, wait, ms) = match reel.phase {
                Phase::Up => (1.0, 0, COME),
                Phase::Kept => (0.0, KEPT, GO),
                _ => (0.0, 0, GO),
            };
            self.level.send([to], now, wait, ms);
            self.kept = (reel.phase == Phase::Kept).then_some(now);
            if reel.phase == Phase::Given {
                self.burst = Some(now);
                let x = self.left(self.gate, now);
                if let Some(p) = reel.in_gate().and_then(|id| self.cels.get(id)).map(|c| &c.look.pic) {
                    self.grains = grains(p, (x as f32, (AIR + EDGE) as f32), reel.toward);
                }
            }
        }
    }

    /// The nth frame is not there any more. What is in the gate stays where
    /// it is; what lay beyond the one that went comes up to it.
    fn cut(&mut self, i: usize, id: &str, now: Instant) {
        let newer = i < self.gate;
        if newer {
            self.gate -= 1;
            self.pos.shift(-1.0);
            self.lit.shift(-1.0);
        }
        self.gone_by.iter_mut().filter(|g| g.at > i).for_each(|g| g.at -= 1);
        let mut room = Glide::still(1.0);
        room.go(0.0, now, 0, TAP + 40, Curve::Out);
        self.bare.remove(id);
        self.gone_by.push(Gone { at: i, newer, room, look: self.cels.remove(id).map(|c| c.look) });
    }

    /// Where a frame's left is now, in whole pixels.
    fn left(&self, i: usize, now: Instant) -> i32 {
        self.place(i as i32, now) + self.gone_by.iter().map(|g| g.moves(i as i32, now, Self::STEP)).sum::<i32>()
    }
    /// The same with no frame missing.
    fn place(&self, i: i32, now: Instant) -> i32 {
        (Self::W - S::FW) / 2 - i * Self::STEP + self.run(now)
    }
    fn run(&self, now: Instant) -> i32 {
        (self.pos.get(now) * Self::STEP as f32 + self.nudge.get(now)).round() as i32
    }

    /// Everything on the film that is in sight, from the right on.
    fn places(&self, sight: std::ops::RangeInclusive<usize>, now: Instant) -> Vec<Place> {
        let frame = |i: usize| {
            let x = self.left(i, now);
            Place { from: x, to: x + S::FW, x, what: What::Frame(i) }
        };
        let mut out: Vec<Place> = sight.map(frame).collect();
        for (n, g) in self.gone_by.iter().enumerate() {
            // Where it lay: beyond the one that stays, and those that went
            // from there before it. (Newer than the newest: -1.)
            let i = g.at as i32 - g.newer as i32;
            let before = self.gone_by.iter().enumerate().filter(|(m, o)| *m != n && (o.at != g.at || *m < n));
            let x = self.place(i, now) + before.map(|(_, o)| o.moves(i, now, Self::STEP)).sum::<i32>();
            // As much of it as what comes in its place leaves to be seen.
            let way = (g.room.get(now) * Self::STEP as f32).round() as i32;
            let (from, to) = if g.newer { (x, x + S::FW.min(way - 8)) } else { (x + S::FW - S::FW.min(way - 8), x + S::FW) };
            out.push(Place { from, to, x, what: What::Gone(n) });
        }
        if !self.gone_by.is_empty() {
            out.retain(|p| p.from < p.to);
            out.sort_by_key(|p| -p.from);
        }
        out.retain(|p| p.from < Self::W && p.to > 0);
        out
    }
}

impl Gone {
    /// How far a frame is from its place still.
    fn moves(&self, i: i32, now: Instant, step: i32) -> i32 {
        let way = (self.room.get(now) * step as f32).round() as i32;
        match self.newer {
            true if i < self.at as i32 => way,
            false if i >= self.at as i32 => -way,
            _ => 0,
        }
    }
}

#[cfg(test)]
impl<S: Stock> FilmView<S> {
    pub fn at(&self, now: Instant) -> f32 {
        self.pos.get(now)
    }
    /// Every frame in sight has its picture.
    pub fn whole(&self, reel: &Reel<S::Item, S::Frame>, now: Instant) -> bool {
        let seen = |i: &usize| (1 - S::FW..Self::W).contains(&self.left(*i, now));
        (0..reel.clips.len()).filter(seen).all(|i| self.cels.contains_key(reel.clips[i].id()))
    }
    /// Where a frame is, as long as any of it is in sight.
    pub fn seen_at(&self, reel: &Reel<S::Item, S::Frame>, id: &str, now: Instant) -> Option<i32> {
        reel.clips.iter().position(|c| c.id() == id).map(|i| self.left(i, now)).filter(|x| (1 - S::FW..Self::W).contains(x))
    }
    /// Where the grains end up.
    pub fn ends(&self) -> Vec<(f32, f32)> {
        self.grains.iter().map(|g| (g.x + g.far.0, g.y + g.far.1)).collect()
    }
}

impl<S: Stock> View for FilmView<S> {
    fn spec(&self) -> Spec {
        Spec {
            layer: Layer::Overlay,
            anchor: Anchor::BOTTOM,
            exclusive: 0,
            keyboard: KeyboardInteractivity::None,
            namespace: S::NAME,
            margin: (0, 0, FOOT, 0),
        }
    }

    fn size(&mut self, _: &mut Cx) -> (u32, u32) {
        (Self::W as u32, Self::H as u32)
    }

    fn draw(&mut self, cx: &mut Cx, pm: &mut Canvas) {
        let now = cx.now;
        self.follow(cx);
        self.gone_by.retain(|g| g.room.busy(now));
        let level = self.level.get(now)[0];
        let burst = self.burst.map(|t| now.saturating_duration_since(t).as_secs_f32() * 1000.0);
        self.gone = self.phase != Phase::Up && level <= 0.0 && burst.is_none_or(|ms| ms >= S::GRAINS);
        self.busy = self.level.busy(now) || self.pos.busy(now) || self.nudge.end() != 0.0 || self.nudge.busy(now) || !self.gone_by.is_empty() || burst.is_some() && !self.gone;
        let reel = S::reel_mut(cx.st);
        reel.drawn = reel.now();
        let st = &*cx.st;
        let reel = S::reel(st);
        self.flying.clear();
        if self.gone {
            self.busy = false;
            return;
        }
        if self.film.is_none() {
            (self.film, self.ground) = (bare(Self::W, Self::FILM), blank(S::FW, S::FH).and_then(done));
        }

        // (The film runs behind the taps: what it still shows stays, too.)
        let (at, lit) = (self.pos.get(now), self.lit.get(now));
        let more = 3.0 + self.gone_by.len() as f32;
        let sight = (at - more).floor().max(0.0) as usize..=(at + more).ceil().max(0.0) as usize;
        self.cels.retain(|id, _| reel.frames.contains_key(id) || sight.clone().any(|i| reel.clips.get(i).is_some_and(|c| c.id() == id)));
        let mut wrote = false;
        let mut places = self.places(sight, now);
        places.retain(|p| !matches!(p.what, What::Frame(i) if i >= reel.clips.len()));
        for p in &places {
            let What::Frame(i) = p.what else { continue };
            wrote |= self.develop(st, cx.text, &reel.clips[i], true, now);
        }

        let (Some(film), Some(ground)) = (&self.film, &self.ground) else { return };
        // As it comes and goes what is behind shows through all of it alike,
        // so nothing lies on anything else: the film is laid round its
        // frames, and in a frame there is as much of the film's black under
        // the picture as the two together need.
        let (y0, y1) = (AIR + EDGE, AIR + EDGE + S::FH);
        Self::lay(pm, film, 0, AIR, [0, AIR, Self::W, y0], level);
        Self::lay(pm, film, 0, AIR, [0, y1, Self::W, Self::H], level);
        // From the right on.
        let mut free = Self::W;
        for p in &places {
            Self::lay(pm, film, 0, AIR, [p.to, y0, free, y1], level);
            free = p.from;
            // Darker away from the gate; the one in it goes first, to grains.
            let (look, under, k, i, mut light) = match p.what {
                What::Frame(i) => {
                    let cel = self.cels.get(reel.clips[i].id());
                    let k = cel.map_or(0.0, |c| c.since.map_or(1.0, |t| crate::view::progress(t, now, SOFT)));
                    (cel.map(|c| &c.look), cel.and_then(|c| c.under.as_ref()), k, i as f32, 1.0)
                }
                What::Gone(n) => {
                    let g = &self.gone_by[n];
                    let i = if g.newer { g.at as f32 - 1.0 } else { g.at as f32 };
                    (g.look.as_ref(), None, g.look.is_some() as u8 as f32, i, g.room.get(now))
                }
            };
            let below = under.map_or(DIM, |u| u.dim);
            let dim = below + look.map_or(0.0, |c| (c.dim - below) * k);
            let beside = smooth((i - lit).abs());
            if matches!(p.what, What::Frame(i) if i == self.gate) {
                light *= burst.map_or(1.0, |ms| 1.0 - smooth(ms / BREAK));
            }
            let whole = level * light;
            light *= 1.0 - dim * beside;
            let part = [p.from, y0, p.to, y1];
            let over = level * light;
            if over < 1.0 {
                let c = CRUST.a(1.0 - (1.0 - level) / (1.0 - over));
                crate::ui::fill(pm, p.from.max(0) as f32, y0 as f32, (p.to.min(Self::W) - p.from.max(0)) as f32, S::FH as f32, c);
            }
            if k < 1.0 {
                // (As much less as the picture over it adds: what is the same
                // on both stays as light as it is.)
                Self::lay(pm, under.map_or(ground, |u| &u.pic), p.x, y0, part, over * (1.0 - k) / (1.0 - over * k));
                self.busy |= look.is_some();
            }
            let Some(c) = look else { continue };
            Self::lay(pm, &c.pic, p.x, y0, part, over * k);
            let come = if under.is_some() { 1.0 } else { k };
            if let (Some([x, y, w, h]), What::Frame(_), true) = (c.edge, &p.what, beside < 1.0) {
                let (x, y, c) = (p.x as f32 + x, y0 as f32 + y, MAUVE.a(whole * (1.0 - beside) * k));
                crate::ui::rrect_border(pm, x, y, w, h, 5.0, c);
                crate::ui::rrect_border(pm, x + 1.0, y + 1.0, w - 2.0, h - 2.0, 4.0, c);
            }
            if let Some((key, dim)) = &c.key {
                let y = y1 - key.height() as i32;
                Self::lay(pm, key, p.x, y, [p.from.max(p.x), y, p.to.min(p.x + key.width() as i32), y1], whole * (1.0 - dim * beside) * come);
            }
        }
        Self::lay(pm, film, 0, AIR, [0, y0, free, y1], level);

        // The holes run with it, and light up as they pass the gate.
        let mut out = std::mem::take(&mut self.out);
        out.clear();
        let first = self.run(now).rem_euclid(HOLES);
        let kept = self.kept.map_or(0.0, |t| smooth(crate::view::progress(t, now, 80)));
        for k in 0..=Self::W / HOLES {
            let x = (first + k * HOLES - HOLES / 2) as f32;
            let d = (x - Self::W as f32 / 2.0).abs() - S::FW as f32 / 2.0;
            let lit = (1.0 - smooth((d + 8.0) / 12.0)).max(kept);
            // (Not into the card's round corners.)
            if !(9.0..=Self::W as f32 - 9.0).contains(&x) {
                continue;
            }
            let (a, b) = (TEXT, MAUVE);
            let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * lit).round() as u8;
            let c = Rgba(mix(a.0, b.0), mix(a.1, b.1), mix(a.2, b.2), (0.16 + 0.78 * lit) * level);
            for y in [EDGE / 2, Self::FILM - EDGE / 2] {
                out.push((x, (AIR + y) as f32, c));
            }
        }
        if let Some(ms) = burst {
            for g in &self.grains {
                let t = ((ms - g.wait) / (S::GRAINS - g.wait)).clamp(0.0, 1.0);
                // Slowly at first, as things fall.
                let k = t * t * 0.45 + t * 0.55;
                let a = (ms / 30.0).min(1.0) * (1.0 - smooth((t - 0.6) / 0.4));
                if a > 0.004 {
                    out.push((g.x + g.far.0 * k, g.y + g.far.1 * k, g.c.a(a)));
                }
            }
        }
        match pm {
            Canvas::Cpu(p) => out.iter().for_each(|&(x, y, c)| stamp(p, &self.mask, x, y, c)),
            #[cfg(feature = "gpu")]
            Canvas::Gpu(l) => l.push(crate::gfx::list::Cmd::Disks(out.iter().map(|&(x, y, c)| (x, y, R, c)).collect())),
        }
        self.out = out;

        // While it moves anyway, and nothing had to be written for this
        // picture: one of those that are to come into sight next.
        if self.busy && !wrote && self.phase == Phase::Up {
            let next = [self.gate + 3, self.gate.wrapping_sub(3), self.gate + 4];
            for c in next.iter().filter_map(|i| reel.clips.get(*i)) {
                if reel.frames.contains_key(c.id()) && self.develop(st, cx.text, c, false, now) {
                    break;
                }
            }
        }
        let hit = |y: i32, h: i32| Hit { x: 0.0, y: y as f32, w: Self::W as f32 - 1.0, h: h as f32 - 1.0, id: "flying".into() };
        if self.pos.busy(now) || self.nudge.busy(now) || !self.gone_by.is_empty() {
            self.flying.push(hit(AIR, Self::FILM));
        }
        if burst.is_some() {
            self.flying.push(hit(0, Self::H));
        }
    }

    fn input(&self) -> Option<Vec<(i32, i32, i32, i32)>> {
        // Never in the way of the pointer.
        Some(vec![])
    }

    fn animating(&self, _: Instant) -> bool {
        self.busy
    }

    fn hits(&self) -> &[Hit] {
        &self.flying
    }

    fn done(&self) -> bool {
        self.gone
    }
}

impl<S: Stock> FilmView<S> {
    /// Draws what is on a frame, if there is more to see of it than there
    /// was. True if it had to be drawn.
    fn develop(&mut self, st: &State, text: &mut Text, item: &S::Item, seen: bool, now: Instant) -> bool {
        let (id, frame) = (item.id(), S::reel(st).frames.get(item.id()));
        let had = self.cels.get(id);
        // (What is still coming in comes in first.)
        if had.is_some_and(|c| c.since.is_some_and(|t| crate::view::progress(t, now, SOFT) < 1.0)) {
            return false;
        }
        let stage = S::stage(st, item, frame);
        if stage <= had.map_or(0, |c| c.stage) {
            if had.is_none() && seen {
                self.bare.insert(id.to_string());
            }
            return false;
        }
        let Some(look) = S::look(st, text, item, frame) else { return false };
        let under = self.cels.remove(id).map(|c| c.look);
        let late = self.bare.remove(id) || under.is_some() && seen;
        self.cels.insert(id.to_string(), Cel { look, stage, since: late.then_some(now), under });
        true
    }
}
