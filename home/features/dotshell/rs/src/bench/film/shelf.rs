// Other films for the strip: the plus at its end, and the last ones that Take
// or the bench made, which it takes out of their folder.
//
// Nothing else that lies there is read, or even asked for: a film is known by
// its name, which nobody else gives one.
use super::eyes::{Kid, Seen};
use super::{Film, Grip};
use crate::contact::Rect;
use crate::gfx::{Canvas, Pic};
use crate::take::child;
use crate::theme::*;
use crate::ui::draw::dots;
use crate::ui::dots::{led_text, led_text_w, LED_DOT, LED_GAP};
use crate::ui::flow::Glide;
use crate::ui::{rrect, rrect_border};
use crate::view::{keys, Key};
use smithay_client_toolkit::reexports::calloop::channel::Sender;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Instant, SystemTime};
use tiny_skia::{IntSize, Pixmap};

const PLUS: &[&str] = &["...#...", "...#...", "...#...", "#######", "...#...", "...#...", "...#..."];
/// The empty frame with the plus, and what is between that and the strip.
const FRAME: f32 = 34.0;
const BESIDE: f32 = 10.0;
/// All it takes of the strip's place.
pub const ROOM: f32 = FRAME + BESIDE;

/// So many of them, and how large each is seen.
const MOST: usize = 5;
const PRINT: (u32, u32) = (96, 54);
const CELL: f32 = 112.0;
const PAD: f32 = 7.0;
/// How long it is, under it.
const TIME: f32 = 30.0;
const COMES: u64 = 140;
/// So many seconds the plus's dots take from one run to the next.
const RUNS: f32 = 1.1;

struct Print {
    path: PathBuf,
    /// A picture of it, since when, and how many sixtieths it is long.
    px: Option<(Pic, Instant)>,
    long: Option<u32>,
}

pub struct Shelf {
    id: u32,
    kid: Kid,
    /// It is to be there.
    pub open: bool,
    up: Glide,
    films: Vec<Print>,
    /// The one that is meant.
    at: Option<usize>,
    /// The strip with the plus, and that one's own place.
    pub all: Rect,
}

impl Default for Shelf {
    fn default() -> Shelf {
        Shelf { id: 0, kid: Kid::default(), open: false, up: Glide::still(0.0), films: vec![], at: None, all: [0.0; 4] }
    }
}

/// A name that Take gave a film, or the bench one that was cut:
/// 2026-12-22-160512_dotshell.mp4, -cut.mp4, -cut-2.mp4.
pub fn ours(p: &Path) -> bool {
    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let Some(mut rest) = name.strip_suffix(".mp4") else { return false };
    loop {
        let n = rest.trim_end_matches(|c: char| c.is_ascii_digit());
        let cut = if n.len() < rest.len() { n.strip_suffix("-cut-") } else { rest.strip_suffix("-cut") };
        match cut {
            Some(r) => rest = r,
            None => return child::ours(Path::new(&format!("{rest}.mkv"))),
        }
    }
}

/// The last ones in there, the newest last; not `but`.
pub fn last(dir: &Path, but: &Path) -> Vec<PathBuf> {
    let there = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let mut v: Vec<(SystemTime, PathBuf)> = there
        .filter(|e| ours(Path::new(&e.file_name())) && e.file_type().is_ok_and(|t| t.is_file()) && e.path() != but)
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    v.sort();
    v.split_off(v.len().saturating_sub(MOST)).into_iter().map(|f| f.1).collect()
}

/// One of its pictures, and how long it is. (Not the first: many begin alike,
/// or dark.)
fn glance(film: &Path, kid: &Kid) -> Option<(Pixmap, u32)> {
    let ((w, h), mut said, mut px) = (PRINT, String::new(), vec![]);
    let mut c = child::tool("ffprobe");
    c.args(["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0"]).arg(film).stderr(Stdio::null());
    kid.start(&mut c)?.read_to_string(&mut said).ok()?;
    let long = said.trim().parse::<f64>().ok()?;
    let mut c = child::tool("ffmpeg");
    c.args(["-nostdin", "-v", "error", "-ss", &format!("{:.3}", long / 3.0), "-i"]).arg(film);
    c.args(["-map", "0:v:0", "-frames:v", "1", "-vf", &format!("scale={w}:{h}:force_original_aspect_ratio=decrease:flags=area,format=rgba,pad={w}:{h}:-1:-1:black"), "-f", "rawvideo", "-pix_fmt", "rgba", "-"]).stderr(Stdio::null());
    kid.start(&mut c)?.read_to_end(&mut px).ok()?;
    kid.stop();
    let long = (long * super::RATE as f64).round() as u32;
    Some((Pixmap::from_vec(px, IntSize::from_wh(w, h)?)?, long))
}

fn look(id: u32, but: PathBuf, kid: Kid, tx: Sender<Seen>) {
    let _ = std::thread::Builder::new().name("shelf".into()).spawn(move || {
        let films = child::folder().map(|d| last(&d, &but)).unwrap_or_default();
        if tx.send(Seen::Shelf(id, films.clone())).is_err() {
            return;
        }
        // (The newest first.)
        for (i, f) in films.iter().enumerate().rev() {
            if kid.is_over() {
                return;
            }
            if let Some((px, long)) = glance(f, &kid) {
                if tx.send(Seen::Glance { id, i, px, long }).is_err() {
                    return;
                }
            }
        }
    });
}

impl Shelf {
    /// It is there: its folder has been seen.
    pub fn stands(&mut self, id: u32, films: Vec<PathBuf>, now: Instant) {
        if id != self.id || !self.open {
            return;
        }
        self.clear();
        self.at = films.len().checked_sub(1);
        self.films = films.into_iter().map(|path| Print { path, px: None, long: None }).collect();
        self.up.toward(1.0, now, COMES);
    }

    pub fn glance(&mut self, id: u32, i: usize, px: Pixmap, long: u32, now: Instant) {
        if let Some(f) = self.films.get_mut(i).filter(|_| id == self.id) {
            (f.px, f.long) = (Some((Pic::new(px), now)), Some(long));
        }
    }

    pub fn shut(&mut self, now: Instant) {
        self.kid.over();
        self.open = false;
        self.up.toward(0.0, now, COMES);
    }

    /// (The GPU's copies.)
    pub fn clear(&mut self) {
        self.at = None;
        self.films.drain(..).filter_map(|f| f.px).for_each(|p| p.0.forget());
    }

    pub fn busy(&self, now: Instant) -> bool {
        self.up.busy(now) || self.films.iter().any(|f| f.px.as_ref().is_some_and(|p| now.saturating_duration_since(p.1).as_millis() < COMES as u128))
    }

    /// Something that is asked for has not come yet. (For the tour.)
    pub fn waits(&self) -> bool {
        self.open && (self.up.end() == 0.0 || self.films.iter().any(|f| f.px.is_none()))
    }

    /// The plate, as wide as what is on it: over the strip's end.
    fn plate(&self) -> Rect {
        let [_, t, r, _] = self.all;
        let n = self.films.len().max(1) as f32;
        let r = r - ROOM;
        [r - n * CELL - 2.0 * PAD, t - 4.0, r, t - 4.0 + PRINT.1 as f32 + TIME + 2.0 * PAD]
    }

    fn cell(&self, i: usize) -> Rect {
        let [l, t, _, b] = self.plate();
        let x = l + PAD + i as f32 * CELL;
        [x, t, x + CELL, b]
    }

    fn one(&self, x: f32, y: f32) -> Option<usize> {
        (0..self.films.len()).find(|i| within(self.cell(*i), x, y))
    }

    pub fn over(&mut self, x: f32, y: f32) {
        self.at = self.one(x, y).or(self.at);
    }

    /// The plus's own place.
    fn frame(&self, tall: f32) -> Rect {
        let [_, _, r, b] = self.all;
        [r - FRAME, b - tall, r, b]
    }
}

fn within(r: Rect, x: f32, y: f32) -> bool {
    x >= r[0] && x < r[2] && y >= r[1] && y < r[3]
}

impl Film {
    /// The plus is there, over all of the strip's height.
    pub(super) fn plus(&self, x: f32, y: f32) -> bool {
        let [l, t, r, b] = self.shelf.frame(self.strip.high());
        within([l - 4.0, t - 6.0, r + 12.0, b + 6.0], x, y)
    }

    /// The plus: the last films are taken out, or put away again.
    pub fn shelve(&mut self, now: Instant) {
        if self.shelf.open {
            return self.shelf.shut(now);
        }
        let Some(first) = self.reels.first().map(|r| r.path.clone()) else { return };
        self.stop(now);
        self.settle(now);
        self.shelf.id += 1;
        (self.shelf.open, self.shelf.kid) = (true, Kid::default());
        // (Those that are on their way out are not the ones that are asked for.)
        self.shelf.at = None;
        self.kids.push(self.shelf.kid.clone());
        look(self.shelf.id, first, self.shelf.kid.clone(), self.tx.clone());
    }

    /// The pointer is pressed while they are out: on one of them, or they go.
    pub(super) fn picks(&mut self, x: f32, y: f32, now: Instant) {
        if let Some(i) = self.shelf.one(x, y) {
            self.shelf.at = Some(i);
            self.takes_out(now);
        }
        // (Between two of them is nowhere.)
        if self.shelf.films.is_empty() || !within(self.shelf.plate(), x, y) {
            self.shelf.shut(now);
        }
    }

    fn takes_out(&mut self, now: Instant) {
        let one = self.shelf.at.and_then(|i| self.shelf.films.get(i)).map(|f| f.path.clone());
        self.shelf.shut(now);
        if let Some(f) = one {
            self.bring(vec![f], None);
        }
    }

    /// Whether they are out and the key was for them.
    pub fn shelf_key(&mut self, k: &Key, now: Instant) -> bool {
        if !self.shelf.open || k.ctrl {
            return false;
        }
        let (n, at) = (self.shelf.films.len(), self.shelf.at);
        match k.code {
            keys::ESC | super::A => self.shelf.shut(now),
            keys::ENTER | keys::KPENTER | keys::SPACE if self.shelf.up.end() == 0.0 => {}
            keys::ENTER | keys::KPENTER | keys::SPACE => self.takes_out(now),
            keys::LEFT => self.shelf.at = at.map(|i| i.saturating_sub(1)),
            keys::RIGHT => self.shelf.at = at.map(|i| (i + 1).min(n.saturating_sub(1))),
            keys::HOME => self.shelf.at = at.map(|_| 0),
            keys::END => self.shelf.at = at.map(|_| n.saturating_sub(1)),
            // (Any other is for the strip, which they are in the way of.)
            _ => {
                self.shelf.shut(now);
                return false;
            }
        }
        true
    }

    pub(super) fn draw_shelf(&mut self, cv: &mut Canvas, now: Instant, a: f32) {
        // The plus, in an empty frame.
        let [l, t, r, b] = self.shelf.frame(self.strip.high());
        let on = self.shelf.open || self.reads() || self.grips() == Some(Grip::More);
        rrect(cv, l, t, r - l, b - t, 3.0, CRUST.a(a));
        rrect_border(cv, l, t, r - l, b - t, 3.0, if on { LAVENDER } else { SURFACE2 }.a(a * if on { 1.0 } else { 0.8 }));
        match self.asked_for.first() {
            // One is being read: that runs outward, for as long as it does.
            Some(q) => {
                let (w, pitch) = (crate::bench::signs::wide(PLUS), LED_DOT + LED_GAP);
                let (x, y) = (l + ((r - l - w) / 2.0).floor(), t + ((b - t - w) / 2.0).floor());
                let run = now.saturating_duration_since(q.since).as_secs_f32() / RUNS;
                for ring in 0..=3 {
                    let [n, m, f] = [3 - ring, 3 + ring, 3].map(|v| v as f32 * pitch);
                    let k = 0.5 + 0.5 * ((run - ring as f32 * 0.2) * std::f32::consts::TAU).cos();
                    let cells = [(x + n, y + f), (x + m, y + f), (x + f, y + n), (x + f, y + m)];
                    dots(cv, &cells[..if ring == 0 { 1 } else { 4 }], LED_DOT, LAVENDER.a(a * (0.3 + 0.7 * k)), 0.0, 1);
                }
            }
            None => crate::bench::signs::draw(cv, PLUS, (l, t, r - l, b - t), if on { TEXT } else { OVERLAY1 }.a(a)),
        }

        let up = self.shelf.up.get(now);
        if up <= 0.0 {
            if !self.shelf.open {
                self.shelf.clear();
            }
            return;
        }
        let a = a * up;
        let [l, t, r, b] = self.shelf.plate();
        let down = ((1.0 - up) * 6.0).round();
        rrect(cv, l, t + down, r - l, b - t, 8.0, CRUST.a(0.97 * a));
        rrect_border(cv, l, t + down, r - l, b - t, 8.0, SURFACE2.a(a));
        let middle = |cv: &mut Canvas, text: &str, [l, t, r, _]: Rect, c| led_text(cv, ((l + r - led_text_w(text)) / 2.0).round(), t, text, c, 0.0, 1);
        if self.shelf.films.is_empty() {
            return middle(cv, "NONE", [l, (t + b - 27.0) / 2.0 + down, r, b], OVERLAY1.a(a));
        }
        for (i, f) in self.shelf.films.iter().enumerate() {
            let [l, t, r, _] = self.shelf.cell(i);
            let (x, y) = (((l + r - PRINT.0 as f32) / 2.0).round(), t + down + PAD);
            let (w, h) = (PRINT.0 as f32, PRINT.1 as f32);
            rrect(cv, x, y, w, h, 2.0, BASE.a(a));
            if let Some((p, since)) = &f.px {
                let k = (now.saturating_duration_since(*since).as_secs_f32() * 1000.0 / COMES as f32).min(1.0);
                let (x, y) = (x as i32, y as i32);
                cv.draw_part(p, x, y, [x, y, x + PRINT.0 as i32, y + PRINT.1 as i32], a * k);
            }
            let meant = self.shelf.at == Some(i);
            for d in 0..if meant { 2 } else { 1 } {
                let d = d as f32;
                rrect_border(cv, x - d, y - d, w + 2.0 * d, h + 2.0 * d, 2.0 + d, if meant { LAVENDER } else { SURFACE2 }.a(a));
            }
            if let Some(n) = f.long {
                let s = n / super::RATE;
                middle(cv, &format!("{}:{:02}", s / 60, s % 60), [l, y + h + 6.0, r, 0.0], if meant { TEXT } else { OVERLAY1 }.a(a));
            }
        }
    }
}
