// What a window's frame looks like: a picture of it as it is now, whole and
// in its own shape; until there is one, or if there is none to be had, its
// application's icon in dots. In a corner, the key of the workspace it is on,
// in the dots Keybed and the bar have it in, and in Pilot Lights' colour if
// one is lit for this window. In the gate its picture has the edge Hyprland
// gives the window with the focus, which it is about to be.
use super::{Reel, Shot, Window};
use crate::film::{blank, done, Look, Stock, DIM, R};
use crate::gfx::{Canvas, Pic};
use crate::launcher::apps::{EMBLEM_N, PALETTE};
use crate::launcher::{app_of, emblem_cells};
use crate::state::State;
use crate::theme::*;
use crate::ui::draw::Rgba;
use crate::ui::text::Text;
use tiny_skia::{Pixmap, PixmapPaint, Transform};

/// A frame: larger than a clip's, and a screen's shape.
pub const FW: i32 = 256;
pub const FH: i32 = 160;
/// The dots of the key and the icon are this far apart, as Keybed's.
const PITCH: f32 = 4.0;

pub struct Windows;
pub type FilmView = crate::film::FilmView<Windows>;

impl Stock for Windows {
    type Item = Window;
    type Frame = Shot;
    const FW: i32 = FW;
    const FH: i32 = FH;
    const NAME: &'static str = "dotshell-cut";
    /// (Where one came to is said within 150 ms.)
    const GRAINS: f32 = 150.0;

    fn reel(st: &State) -> &Reel {
        &st.cut
    }
    fn reel_mut(st: &mut State) -> &mut Reel {
        &mut st.cut
    }
    fn stage(_: &State, _: &Window, shot: Option<&Shot>) -> u8 {
        1 + matches!(shot, Some(Some(_))) as u8
    }
    fn look(st: &State, _: &mut Text, w: &Window, shot: Option<&Shot>) -> Option<Look> {
        let key = w.key.and_then(|k| key(k, w.light.map_or(TEXT, |l| l.color()))).map(|p| (p, if w.light.is_some() { 0.15 } else { 0.4 }));
        match shot {
            Some(Some(p)) => Some(Look { pic: face(key.as_ref(), |pm| lay(pm, p))?, dim: dim(p), key, edge: Some(place(p)) }),
            _ => Some(Look { pic: face(key.as_ref(), |pm| icon(st, pm, w))?, dim: DIM, key, edge: None }),
        }
    }
}

/// (The key's corner is cut out of it: the film's own black.)
fn face(key: Option<&(Pic, f32)>, on: impl FnOnce(&mut Canvas)) -> Option<Pic> {
    let mut pm = blank(FW, FH)?;
    on(&mut pm);
    if let Some((k, _)) = key {
        corner(&mut pm, k.width() as f32, k.height() as f32);
    }
    done(pm)
}

/// A white page beside the gate would outshine a terminal in it; a terminal
/// that lost as much could not be seen beside it.
fn dim(p: &Pixmap) -> f32 {
    let (mut sum, mut n) = (0u32, 0u32);
    for c in p.pixels().iter().step_by(7) {
        sum += (c.red() as u32 * 2 + c.green() as u32 * 5 + c.blue() as u32) / 8;
        n += 1;
    }
    0.24 + 0.48 * sum as f32 / (n.max(1) * 255) as f32
}

/// (On the frame's own ground a window as dark would have no edges.)
fn lay(pm: &mut Canvas, p: &Pixmap) {
    crate::ui::rrect(pm, 0.0, 0.0, FW as f32, FH as f32, 5.0, MANTLE);
    let [x, y, w, h] = place(p);
    pm.draw_image_clipped(p, &PixmapPaint::default(), Transform::from_translate(x, y), (x, y, w, h, 5.0));
    crate::ui::rrect_border(pm, x, y, w, h, 5.0, TEXT.a(0.09));
}

/// Where a picture is on its frame: in the middle.
fn place(p: &Pixmap) -> [f32; 4] {
    let (w, h) = (p.width() as i32, p.height() as i32);
    [((FW - w) / 2) as f32, ((FH - h) / 2) as f32, w as f32, h as f32]
}

fn corner(pm: &mut Canvas, w: f32, h: f32) {
    crate::ui::rrect(pm, -8.0, pm.height() as f32 - h, w + 8.0, h + 8.0, 5.0, CRUST);
}

fn dot(pm: &mut Canvas, x: f32, y: f32, r: f32, c: Rgba) {
    crate::ui::rrect(pm, x - r, y - r, 2.0 * r, 2.0 * r, r, c);
}

/// The application's icon as the launcher has it, in the middle.
fn icon(st: &State, pm: &mut Canvas, w: &Window) {
    let list = &st.launcher.apps;
    let cells = match app_of(list, &w.class) {
        Some(i) => emblem_cells(&list[i]),
        None => std::sync::Arc::new(crate::launcher::apps::identicon(&w.class, EMBLEM_N, 10)),
    };
    let from = |side: i32| (side as f32 - (EMBLEM_N - 1) as f32 * PITCH) / 2.0;
    for (i, &(f, c)) in cells.iter().enumerate().filter(|(_, d)| d.1 >= 0) {
        let (x, y) = ((i % EMBLEM_N) as f32 * PITCH, (i / EMBLEM_N) as f32 * PITCH);
        dot(pm, from(FW) + x, from(FH) + y, R, PALETTE[c as usize].a(0.45 + 0.55 * f));
    }
}

/// The workspace's key, by itself: a picture would take its light along.
fn key(k: char, c: Rgba) -> Option<Pic> {
    let rows = crate::art::small_glyph(k);
    let wide = (rows[0].len() - 1) as f32 * PITCH + 2.0 * R;
    let high = 6.0 * PITCH + 2.0 * R;
    let mut pm = Canvas::Cpu(Pixmap::new((wide + 16.0) as u32, (high + 14.0) as u32)?);
    corner(&mut pm, wide + 16.0, high + 14.0);
    for (y, row) in rows.iter().enumerate() {
        for (x, _) in row.bytes().enumerate().filter(|(_, b)| *b == b'#') {
            dot(&mut pm, 8.0 + R + x as f32 * PITCH, 8.0 + R + y as f32 * PITCH, R, c);
        }
    }
    done(pm)
}
