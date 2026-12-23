// What is on the Clip Strip's frames: a clip as text, or as a picture. The film
// they are on is film.rs.
use super::{Frame, Reel};
use crate::contact::loupe;
use crate::film::{blank, done, Look, Stock, DIM};
use crate::gfx::{Canvas, Pic};
use crate::launcher::service::Clip;
use crate::state::State;
use crate::theme::*;
use crate::ui::dots::{led_text, led_text_w, LED_H};
use crate::ui::draw::Rgba;
use crate::ui::rrect;
use crate::ui::text::{Style, Text};
use tiny_skia::{PixmapPaint, Transform};

/// A frame.
pub const FW: i32 = 208;
pub const FH: i32 = 132;

pub struct Strip;
pub type FilmView = crate::film::FilmView<Strip>;

impl Stock for Strip {
    type Item = Clip;
    type Frame = Frame;
    const FW: i32 = FW;
    const FH: i32 = FH;
    const NAME: &'static str = "dotshell-clip";
    const GRAINS: f32 = 160.0;

    fn reel(st: &State) -> &Reel {
        &st.reel
    }
    fn reel_mut(st: &mut State) -> &mut Reel {
        &mut st.reel
    }
    /// (A picture that is still in the making is nothing to see.)
    fn stage(_: &State, _: &Clip, f: Option<&Frame>) -> u8 {
        f.is_some_and(|f| f.mime.is_none() || f.pic.is_some() || f.blind) as u8
    }
    fn look(_: &State, text: &mut Text, clip: &Clip, f: Option<&Frame>) -> Option<Look> {
        Some(Look { pic: cel(text, &clip.text, f?)?, dim: dim(f?), key: None, edge: None })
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

/// Text on the film's own ground, or a picture, which would outshine the text
/// in the gate.
fn dim(f: &Frame) -> f32 {
    if f.pic.is_some() { 0.74 } else { DIM }
}

/// What a clip looks like, once there is something to see of it.
fn cel(text: &mut Text, preview: &str, f: &Frame) -> Option<Pic> {
    let mut pm = blank(FW, FH)?;
    match (&f.pic, std::str::from_utf8(&f.data)) {
        (Some(p), _) => {
            let (x, y) = ((FW - p.width() as i32) / 2, (FH - p.height() as i32) / 2);
            pm.draw_image_clipped(p.as_ref(), &PixmapPaint::default(), Transform::from_translate(x as f32, y as f32), (0.0, 0.0, FW as f32, FH as f32, 5.0));
        }
        // A colour is seen as one.
        (None, Ok(s)) if loupe::parse(s).is_some() => {
            let c = loupe::parse(s)?;
            loupe::field(&mut pm, [8.0, 8.0, FW as f32 - 8.0, FH as f32 - 8.0], c);
            let says = s.trim().to_uppercase();
            let (w, y) = (led_text_w(&says) + 20.0, ((FH as f32 - LED_H) / 2.0).round());
            rrect(&mut pm, ((FW as f32 - w) / 2.0).round(), y - 8.0, w, LED_H + 16.0, 8.0, CRUST.a(0.94));
            led_text(&mut pm, ((FW as f32 - w) / 2.0).round() + 10.0, y, &says, TEXT, 0.0, 0);
        }
        (None, Ok(s)) => write(text, &mut pm, &tidy(s), TEXT),
        // Neither a picture nor text: what cliphist has to say of it.
        (None, Err(_)) => write(text, &mut pm, preview.trim_start_matches("[[ ").trim_end_matches(" ]]"), SUBTEXT0),
    }
    done(pm)
}
