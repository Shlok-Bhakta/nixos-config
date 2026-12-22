// The strip: five frames of film, the newest clip to the right, as the past
// is to the left on the day ruler. Its holes are the shell's dots; those
// over and under the middle are lit, and that is the gate. What moves is one
// number, the frame that is in the middle, which goes to where the taps have
// sent it from wherever it is; nothing waits for anything.
//
// The surface has its size from the start: the film, and above it the room
// the grains need as they go.
use super::{Frame, Phase};
use crate::gfx::{Canvas, Pic};
use crate::osd::paint::{stamp, Masks};
use crate::theme::*;
use crate::ui::anim::Fade;
use crate::ui::draw::Rgba;
use crate::ui::flow::{Curve, Glide};
use crate::ui::text::{Style, Text};
use crate::ui::Hit;
use crate::view::{Cx, Spec, View};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::collections::{HashMap, HashSet};
use std::time::Instant;
use tiny_skia::{Pixmap, PixmapPaint, Transform};

/// A frame, and the way to the next one.
pub const FW: i32 = 208;
pub const FH: i32 = 132;
const STEP: i32 = FW + 8;
/// The film: five of them, and the holes' edge above and below.
const EDGE: i32 = 20;
pub const W: i32 = 5 * STEP;
const FILM: i32 = FH + 2 * EDGE;
/// The grains' room.
const AIR: i32 = 88;
pub const H: i32 = FILM + AIR;
/// Above the screen's edge, as the keyboard and the OSD have it.
const FOOT: i32 = 28;
/// The gate's middle, above that edge.
pub const MIDDLE: f32 = (FOOT + FILM / 2) as f32;

/// The holes: the shell's dot, so far apart (a frame is a whole number of
/// them, so the film at rest always looks the same).
const R: f32 = 1.5;
const HOLES: i32 = 12;

const TAP: u64 = 120;
const COME: u32 = 90;
const GO: u32 = 110;
/// The holes are alight for this long before, if it was only copied.
const KEPT: u32 = 160;
/// The gate's frame is grains after this; and those are gone after that.
const BREAK: f32 = 50.0;
const GRAINS: f32 = 160.0;
/// How far, in dots across and down, it breaks: 40.
const ACROSS: i32 = 8;
const DOWN: i32 = 5;
/// At the end of the film: so far, there and back.
const NUDGE: f32 = 9.0;
/// A clip that was read late comes in.
const SOFT: u64 = 100;
/// The light a frame has less, beside the gate.
const DIM: f32 = 0.58;

/// What is on a frame, drawn once.
struct Cel {
    pic: Pic,
    /// How much of its light it loses beside the gate: a picture has more.
    dim: f32,
    /// It was not there when its frame came into sight.
    since: Option<Instant>,
}

struct Grain {
    x: f32,
    y: f32,
    /// How far it gets, and when it starts (ms).
    far: (f32, f32),
    wait: f32,
    c: Rgba,
}

pub struct FilmView {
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
    burst: Option<Instant>,
    kept: Option<Instant>,
    grains: Vec<Grain>,
    busy: bool,
    gone: bool,
    mask: Masks,
    out: Vec<(f32, f32, Rgba)>,
    /// For the flicker checker: the film while it runs, the grains.
    flying: Vec<Hit>,
}

impl Default for FilmView {
    fn default() -> FilmView {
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
            burst: None,
            kept: None,
            grains: vec![],
            busy: false,
            gone: false,
            mask: Masks::new((R * 4.0) as u16),
            out: vec![],
            flying: vec![],
        }
    }
}

/// A clip as it can be read on a frame: without the indent all of it has,
/// and no more than fits.
fn tidy(s: &str) -> String {
    let lines: Vec<String> = s.chars().take(2000).collect::<String>().lines().map(|l| l.trim_end().replace('\t', "  ").chars().filter(|c| !c.is_control()).collect()).collect();
    let from = lines.iter().position(|l| !l.is_empty()).unwrap_or(lines.len());
    let lines = &lines[from..];
    let indent = |l: &String| l.len() - l.trim_start_matches(' ').len();
    let all = lines.iter().filter(|l| !l.is_empty()).map(indent).min().unwrap_or(0);
    if lines.is_empty() {
        // Nothing but spaces: that is seen as such.
        return s.chars().take(200).filter_map(|c| match c { '\n' => Some('⏎'), '\r' => None, _ => Some('·') }).collect();
    }
    lines.iter().take(12).map(|l| l.get(all..).unwrap_or("")).collect::<Vec<_>>().join("\n").trim_end().to_string()
}

/// So many cells of the font a text takes.
fn cells(s: &str) -> usize {
    s.chars().map(|c| if c as u32 >= 0x1100 && c != '…' && c != '⏎' { 2 } else { 1 }).sum()
}

/// A line broken between words, as many cells wide as there are. (The text
/// engine's own breaking can leave the space at the start of the next line.
/// A word longer than a line is still left to it.)
pub fn broken(line: &str, room: usize) -> Vec<String> {
    let body = line.trim_start_matches(' ');
    let mut out: Vec<String> = vec![];
    let mut now = line[..line.len() - body.len()].to_string();
    let mut first = true;
    for word in body.split(' ') {
        if !first && cells(&now) + 1 + cells(word) > room {
            out.push(std::mem::take(&mut now).trim_end().to_string());
            first = true;
        }
        if first && word.is_empty() {
            continue;
        }
        if !first {
            now.push(' ');
        }
        now.push_str(word);
        first = false;
    }
    if !first || out.is_empty() {
        out.push(now);
    }
    out
}

/// Text on a frame: as large as it goes for a word or a line, small from a
/// few lines on, and never part of a line.
fn write(text: &mut Text, pm: &mut Canvas, s: &str, c: Rgba) {
    const IN: f32 = 12.0;
    let w = FW as f32 - 2.0 * IN;
    let word = s.split_whitespace().take(40).map(|w| w.chars().count()).max().unwrap_or(0) as f32;
    for (size, most) in [(21.0f32, 2usize), (15.0, 4), (12.0, 6)] {
        let (st, line, last) = (Style::new(size, c), (size * 1.16 * 1.12).round(), size == 12.0);
        // (How high it is, up to one line too many.)
        let mut high = |s: &str| text.block(None, 0.0, 0.0, s, st, w, 0.0, 1.12, most + 1, false, false).1;
        let room = line * most as f32 + 1.0;
        // A few lines small are code or a list more often than not: those
        // are cut at the frame's edge, which keeps their shape, not wrapped.
        let long = (w / (size * 0.6)) as usize;
        let shape = last && s.lines().count() > 2;
        let fit = |l: &str| if shape && l.chars().count() > long { vec![l.chars().take(long - 1).chain(['…']).collect()] } else { broken(l, long) };
        let clipped: Vec<String> = s.lines().take(most + 1).flat_map(fit).take(most + 1).collect();
        let lines: Vec<&str> = clipped.iter().map(|l| l.as_str()).collect();
        // (A word is not cut to have it large.)
        if !last && (lines.len() > most || word * size * 0.6 > w || high(s) > room) {
            continue;
        }
        // As many of its lines as there is room for, the last with a sign
        // that there are more; if the first alone is too long, that is cut.
        let cut = |n: usize| {
            if n == lines.len() {
                return lines.join("\n");
            }
            let mut end = lines[n - 1].to_string();
            while cells(&end) <= long && cells(&end) + 2 > long {
                end.pop();
            }
            end.push_str(if end.is_empty() { "…" } else { " …" });
            [&lines[..n - 1], &[&end]].concat().join("\n")
        };
        let n = (1..=lines.len().min(most)).rev().find(|n| *n == 1 || high(&cut(*n)) <= room).unwrap_or(1);
        let s = if high(&cut(n)) > room { lines[0].to_string() } else { cut(n) };
        let tall = high(&s).min(line * most as f32);
        let y = if last { IN } else { ((FH as f32 - tall) / 2.0).round() };
        text.block(Some(pm), IN, y, &s, st, w, 0.0, 1.12, most, false, false);
        return;
    }
}

/// What was drawn on the CPU, as a picture.
#[allow(irrefutable_let_patterns)]
fn done(pm: Canvas) -> Option<Pic> {
    let Canvas::Cpu(p) = pm else { return None };
    Some(Pic::new(p))
}

/// An empty frame.
fn blank() -> Option<Canvas> {
    let mut pm = Canvas::Cpu(Pixmap::new(FW as u32, FH as u32)?);
    // (Solid to its corners: they are the film's.)
    pm.fill(CRUST);
    crate::ui::rrect(&mut pm, 0.0, 0.0, FW as f32, FH as f32, 5.0, BASE);
    Some(pm)
}

/// The film with nothing on it.
fn bare() -> Option<Pic> {
    let mut pm = Canvas::Cpu(Pixmap::new(W as u32, FILM as u32)?);
    crate::ui::rrect(&mut pm, 0.0, 0.0, W as f32, FILM as f32, 14.0, CRUST);
    crate::ui::rrect_border(&mut pm, 0.5, 0.5, W as f32 - 1.0, FILM as f32 - 1.0, 13.5, TEXT.a(0.09));
    done(pm)
}

/// Text on the film's own ground, or a picture, which would outshine the text
/// in the gate.
fn dim(f: &Frame) -> f32 {
    if f.pic.is_some() { 0.74 } else { DIM }
}

/// What a clip looks like, once there is something to see of it.
fn cel(text: &mut Text, preview: &str, f: &Frame) -> Option<Pic> {
    if f.mime.is_some() && f.pic.is_none() && !f.blind {
        return None;
    }
    let mut pm = blank()?;
    match (&f.pic, std::str::from_utf8(&f.data)) {
        (Some(p), _) => {
            let (x, y) = ((FW - p.width() as i32) / 2, (FH - p.height() as i32) / 2);
            pm.draw_image_clipped(p.as_ref(), &PixmapPaint::default(), Transform::from_translate(x as f32, y as f32), (0.0, 0.0, FW as f32, FH as f32, 5.0));
        }
        (None, Ok(s)) => write(text, &mut pm, &tidy(s), TEXT),
        // Neither a picture nor text: what cliphist has to say of it.
        (None, Err(_)) => write(text, &mut pm, preview.trim_start_matches("[[ ").trim_end_matches(" ]]"), SUBTEXT0),
    }
    done(pm)
}

/// A picture with its left top at (x, y), and of it what is in `part` of the
/// surface (left, top, right, bottom).
fn lay(pm: &mut Canvas, src: &Pic, x: i32, y: i32, part: [i32; 4], opacity: f32) {
    pm.draw_part(src, x, y, [part[0].max(0), part[1], part[2].min(W), part[3]], opacity.min(1.0));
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
    let (cw, ch) = (FW / ACROSS, FH / DOWN);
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

impl FilmView {
    /// What has been asked for since the last frame.
    fn follow(&mut self, cx: &mut Cx) {
        let (now, reel) = (cx.now, &cx.st.reel);
        if self.round != Some(reel.round) {
            // (Seen fading still: it is another film, at the light it had.)
            self.round = Some(reel.round);
            self.phase = Phase::Off;
            (self.gate, self.bumps) = (reel.gate, reel.bumps.0);
            self.cels.clear();
            self.bare.clear();
            self.grains.clear();
            (self.burst, self.kept, self.gone) = (None, None, false);
            self.nudge = Glide::still(0.0);
            // In from the frame before, as the tap would have moved it.
            self.pos = Glide::still(reel.gate as f32 - 1.0);
            self.pos.go(reel.gate as f32, now, 0, TAP + 40, Curve::Out);
            self.lit = Glide::still(reel.gate as f32);
        }
        if self.gate != reel.gate {
            self.gate = reel.gate;
            self.pos.go(reel.gate as f32, now, 0, TAP, Curve::Out);
            // (The light is there first, and says what letting go would paste.)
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
                if let Some(p) = reel.in_gate().and_then(|id| self.cels.get(id)).map(|c| &c.pic) {
                    self.grains = grains(p, (x as f32, (AIR + EDGE) as f32), reel.toward);
                }
            }
        }
    }

    /// Where a frame's left is now, in whole pixels.
    fn left(&self, i: usize, now: Instant) -> i32 {
        (W - FW) / 2 - i as i32 * STEP + self.run(now)
    }
    fn run(&self, now: Instant) -> i32 {
        (self.pos.get(now) * STEP as f32 + self.nudge.get(now)).round() as i32
    }
}

#[cfg(test)]
impl FilmView {
    pub fn at(&self, now: Instant) -> f32 {
        self.pos.get(now)
    }
    /// Every frame in sight has its picture.
    pub fn whole(&self, reel: &super::Reel, now: Instant) -> bool {
        let seen = |i: &usize| (1 - FW..W).contains(&self.left(*i, now));
        (0..reel.clips.len()).filter(seen).all(|i| self.cels.contains_key(&reel.clips[i].id))
    }
    /// Where the grains end up.
    pub fn ends(&self) -> Vec<(f32, f32)> {
        self.grains.iter().map(|g| (g.x + g.far.0, g.y + g.far.1)).collect()
    }
}

impl View for FilmView {
    fn spec(&self) -> Spec {
        Spec {
            layer: Layer::Overlay,
            anchor: Anchor::BOTTOM,
            exclusive: 0,
            keyboard: KeyboardInteractivity::None,
            namespace: "dotshell-clip",
            margin: (0, 0, FOOT, 0),
        }
    }

    fn size(&mut self, _: &mut Cx) -> (u32, u32) {
        (W as u32, H as u32)
    }

    fn draw(&mut self, cx: &mut Cx, pm: &mut Canvas) {
        let now = cx.now;
        self.follow(cx);
        let reel = &cx.st.reel;
        let level = self.level.get(now)[0];
        let burst = self.burst.map(|t| now.saturating_duration_since(t).as_secs_f32() * 1000.0);
        self.gone = self.phase != Phase::Up && level <= 0.0 && burst.is_none_or(|ms| ms >= GRAINS);
        self.busy = self.level.busy(now) || self.pos.busy(now) || self.nudge.end() != 0.0 || self.nudge.busy(now) || burst.is_some() && !self.gone;
        cx.st.reel.drawn = reel.now();
        let reel = &cx.st.reel;
        self.flying.clear();
        if self.gone {
            self.busy = false;
            return;
        }
        if self.film.is_none() {
            (self.film, self.ground) = (bare(), blank().and_then(done));
        }
        let (Some(film), Some(ground)) = (&self.film, &self.ground) else { return };

        // As it comes and goes what is behind shows through all of it alike,
        // so nothing lies on anything else: the film is laid round its
        // frames, and in a frame there is as much of the film's black under
        // the picture as the two together need.
        let (y0, y1) = (AIR + EDGE, AIR + EDGE + FH);
        lay(pm, film, 0, AIR, [0, AIR, W, y0], level);
        lay(pm, film, 0, AIR, [0, y1, W, H], level);
        let (at, lit) = (self.pos.get(now), self.lit.get(now));
        // (The film runs behind the taps: what it still shows stays, too.)
        let sight = (at - 3.0).floor().max(0.0) as usize..=(at + 3.0).ceil().max(0.0) as usize;
        self.cels.retain(|id, _| reel.frames.contains_key(id) || sight.clone().any(|i| reel.clips.get(i).is_some_and(|c| c.id == *id)));
        // From the right on.
        let mut free = W;
        let mut wrote = false;
        for i in sight {
            let x = self.left(i, now);
            let Some(clip) = reel.clips.get(i).filter(|_| x < W && x + FW > 0) else { continue };
            lay(pm, film, 0, AIR, [x + FW, y0, free, y1], level);
            free = x;
            if !self.cels.contains_key(&clip.id) {
                match reel.frames.get(&clip.id).and_then(|f| cel(cx.text, &clip.text, f)) {
                    Some(pic) => {
                        wrote = true;
                        let since = self.bare.remove(&clip.id).then_some(now);
                        self.cels.insert(clip.id.clone(), Cel { pic, dim: dim(&reel.frames[&clip.id]), since });
                    }
                    None => {
                        self.bare.insert(clip.id.clone());
                    }
                }
            }
            // Darker away from the gate; the one in it goes first, to grains.
            let cel = self.cels.get(&clip.id);
            let k = cel.map_or(0.0, |c| c.since.map_or(1.0, |t| crate::view::progress(t, now, SOFT)));
            let dim = DIM + cel.map_or(0.0, |c| (c.dim - DIM) * k);
            let mut light = 1.0 - dim * smooth((i as f32 - lit).abs());
            if i == self.gate {
                light *= burst.map_or(1.0, |ms| 1.0 - smooth(ms / BREAK));
            }
            let part = [x, y0, x + FW, y1];
            let over = level * light;
            if over < 1.0 {
                let c = CRUST.a(1.0 - (1.0 - level) / (1.0 - over));
                crate::ui::fill(pm, x.max(0) as f32, y0 as f32, ((x + FW).min(W) - x.max(0)) as f32, FH as f32, c);
            }
            if k < 1.0 {
                lay(pm, ground, x, y0, part, over);
                self.busy |= cel.is_some();
            }
            if let Some(c) = cel {
                lay(pm, &c.pic, x, y0, part, over * k);
            }
        }
        lay(pm, film, 0, AIR, [0, y0, free, y1], level);
        // While it moves anyway, and nothing had to be written for this
        // picture: one of those that are to come into sight next.
        if self.busy && !wrote && self.phase == Phase::Up {
            let next = [self.gate + 3, self.gate.wrapping_sub(3), self.gate + 4];
            let next = next.iter().filter_map(|i| reel.clips.get(*i)).find(|c| !self.cels.contains_key(&c.id) && !self.bare.contains(&c.id) && reel.frames.contains_key(&c.id));
            if let Some((c, pic)) = next.and_then(|c| Some((c, cel(cx.text, &c.text, &reel.frames[&c.id])?))) {
                self.cels.insert(c.id.clone(), Cel { pic, dim: dim(&reel.frames[&c.id]), since: None });
            }
        }

        // The holes run with it, and light up as they pass the gate.
        let mut out = std::mem::take(&mut self.out);
        out.clear();
        let first = self.run(now).rem_euclid(HOLES);
        let kept = self.kept.map_or(0.0, |t| smooth(crate::view::progress(t, now, 80)));
        for k in 0..=W / HOLES {
            let x = (first + k * HOLES - HOLES / 2) as f32;
            let d = (x - W as f32 / 2.0).abs() - FW as f32 / 2.0;
            let lit = (1.0 - smooth((d + 8.0) / 12.0)).max(kept);
            // (Not into the card's round corners.)
            if !(9.0..=W as f32 - 9.0).contains(&x) {
                continue;
            }
            let (a, b) = (TEXT, MAUVE);
            let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * lit).round() as u8;
            let c = Rgba(mix(a.0, b.0), mix(a.1, b.1), mix(a.2, b.2), (0.16 + 0.78 * lit) * level);
            for y in [EDGE / 2, FILM - EDGE / 2] {
                out.push((x, (AIR + y) as f32, c));
            }
        }
        if let Some(ms) = burst {
            for g in &self.grains {
                let t = ((ms - g.wait) / (GRAINS - g.wait)).clamp(0.0, 1.0);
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
        let hit = |y: i32, h: i32| Hit { x: 0.0, y: y as f32, w: W as f32 - 1.0, h: h as f32 - 1.0, id: "flying".into() };
        if self.pos.busy(now) || self.nudge.busy(now) {
            self.flying.push(hit(AIR, FILM));
        }
        if burst.is_some() {
            self.flying.push(hit(0, H));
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
