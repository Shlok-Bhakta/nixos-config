// What a recording goes through, from the button let go of to its end, with
// nothing in it that touches the world: something happens, and it says what
// is to be done about it. Every way it can end is a line here.
use crate::contact::Rect;
use std::time::Instant;

/// Which recorder: straight on the GPU, or one that needs none.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum How {
    Gpu,
    Cpu,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Phase {
    /// The frozen screens are on their way out.
    Clearing,
    /// The recorder runs, and has no picture yet.
    Starting(How),
    Filming,
    /// It has been told to end.
    Ending,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ev {
    /// The compositor has nothing of ours over the screens any more.
    Clear,
    /// The recorder has its first picture.
    Picture,
    /// It is no more.
    Exit,
    /// It is to end: the key, the bar, the lock, a screen gone, no room.
    End,
    /// It has taken too long over what it was to do.
    Slow,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Do {
    Nothing,
    Start(How),
    /// The film is running.
    Show,
    /// The recorder is to finish its file.
    Stop,
    Kill,
    /// It never filmed, and nobody is to miss it.
    Drop,
    /// There is a film. `broke`: the recorder ended by itself.
    Finish { broke: bool },
    /// No recorder can.
    Fail,
}

pub struct Reel {
    pub id: u32,
    pub monitor: String,
    /// What is filmed, as the compositor counts over all screens, whole.
    pub area: [i32; 4],
    /// In the screen's own pixels, both even; and how many of those are one
    /// of the shell's.
    pub px: (u32, u32),
    pub k: f32,
    /// Where it hears what plays, if it does: an output's monitor.
    pub sound: Option<String>,
    /// It was to have sound, and has none.
    pub deaf: bool,
    /// The recorder there is now listens to a microphone, and is being ended:
    /// no film has what it heard.
    pub mic: bool,
    /// On its screen, and how large that is.
    pub place: Rect,
    pub size: (f32, f32),
    pub phase: Phase,
    /// What films it, once something does.
    pub how: Option<How>,
    /// The first picture.
    pub since: Option<Instant>,
    /// When it was told to end.
    pub until: Option<Instant>,
}

impl Reel {
    pub fn step(&mut self, ev: Ev, now: Instant) -> Do {
        use Phase::*;
        let (to, what) = match (self.phase, ev) {
            (Clearing, Ev::Clear) => (Starting(How::Gpu), Do::Start(How::Gpu)),
            (Clearing, Ev::End) => (Ending, Do::Drop),
            (Starting(h), Ev::Picture) => {
                // (Said before it was ended, and read after.)
                if self.mic {
                    self.sound = None;
                }
                self.how = Some(h);
                self.since = Some(now);
                (Filming, Do::Show)
            }
            // Before it filmed anything. Perhaps for its sound: then it is
            // one without.
            (Starting(h), Ev::Exit) if self.sound.is_some() && (self.mic || h == How::Cpu) => {
                (self.sound, self.deaf, self.mic) = (None, true, false);
                (Starting(How::Gpu), Do::Start(How::Gpu))
            }
            (Starting(How::Gpu), Ev::Exit) => (Starting(How::Cpu), Do::Start(How::Cpu)),
            (Starting(How::Cpu), Ev::Exit) => (Ending, Do::Fail),
            (Starting(h), Ev::Slow) => (Starting(h), Do::Kill),
            (Starting(_) | Filming, Ev::End) => {
                self.until = Some(now);
                (Ending, Do::Stop)
            }
            (Filming, Ev::Exit) => {
                self.until = Some(now);
                (Ending, Do::Finish { broke: true })
            }
            (Ending, Ev::Exit) if self.since.is_some() => (Ending, Do::Finish { broke: false }),
            (Ending, Ev::Exit) => (Ending, Do::Drop),
            (Ending, Ev::Slow) => (Ending, Do::Kill),
            (p, _) => (p, Do::Nothing),
        };
        self.phase = to;
        what
    }

    /// What the recorder writes has a microphone in it. (Before its first
    /// picture there may be another to begin again, without sound.)
    pub fn heard(&mut self) {
        (self.deaf, self.mic) = (true, true);
        if !matches!(self.phase, Phase::Starting(_)) {
            self.sound = None;
        }
    }

    /// Something is being filmed, as far as anyone can tell.
    pub fn runs(&self) -> bool {
        self.since.is_some()
    }

    /// How long it has filmed, or did.
    pub fn long(&self, now: Instant) -> std::time::Duration {
        self.since.map_or(std::time::Duration::ZERO, |s| self.until.unwrap_or(now).saturating_duration_since(s))
    }
}

/// Encoders take no less than this, in pixels.
pub const LEAST: i32 = 64;

/// What to ask a recorder for, so that it films the pixels `cut` (x, y,
/// width, height) of a screen: they are told in the compositor's units, whole
/// ones, and a film's sides are even. Comes with its size in pixels.
pub fn fit(cut: [u32; 4], px: (u32, u32), size: (f32, f32)) -> ([i32; 4], (u32, u32)) {
    let one = |at: u32, n: u32, px: u32, size: f32| {
        let k = px as f32 / size;
        let all = size.floor() as i32;
        let real = |n: i32| (n as f32 * k).round() as i32;
        let good = |n: &i32| real(*n) % 2 == 0 && real(*n) >= LEAST;
        // (A hair less or more is a rounding error, not a pixel.)
        let from = (at as f32 / k + 0.01).floor() as i32;
        let to = (((at + n) as f32 / k - 0.01).ceil() as i32).min(all);
        let n = (1..=to - from).rev().find(good).or_else(|| (to - from..=all).find(good)).unwrap_or(all.max(1));
        // One too small grows on both sides.
        let from = (from - (n - (to - from)).max(0) / 2).clamp(0, (all - n).max(0));
        (from, n, real(n) as u32)
    };
    let (x, w, pw) = one(cut[0], cut[2], px.0, size.0);
    let (y, h, ph) = one(cut[1], cut[3], px.1, size.1);
    ([x, y, w, h], (pw, ph))
}
