// What every page, details view, card and toast is made of. One column with
// MARGIN each side; what has a ground of its own (a row, a button) fills it,
// what has none (headings, graphs, numbers) lines up INSET further in, with
// the words in the rows.
use super::phase::{icon, label};
use crate::art;
use crate::gfx::Canvas;
use crate::theme::*;
use crate::ui::dots::{grid, icon_sized, icon_sized_size, meter, Cell};
use crate::ui::draw::Rgba;
use crate::ui::text::{Style, Text};
use crate::ui::{fill, rrect, rrect_border, Ui};
use tiny_skia::{PixmapPaint, Transform};

pub use super::phase::{mix, DIM, FG, GOLD, LILAC, MUT};

/// How round things are: a row or a card in a panel, a panel or a toast.
pub const ROW_R: f32 = 8.0;
pub const PANEL_R: f32 = 12.0;
/// The panel's and a toast's own colour.
pub const GLASS: Rgba = Rgba::hex(0x12111c);
/// A hover comes on over so long.
pub const HOVER_MS: u64 = 120;
/// A wheel's notch goes over this long.
pub const NOTCH_MS: u64 = 100;
/// A row, and from one to the next.
pub const ROW: f32 = 38.0;
pub const STEP: f32 = ROW + 2.0;
/// From a row's edge to its words; and a column's width between them: 60
/// dots of 4 + 2, or 30 of 9 + 3.
pub const INSET: f32 = 11.0;
pub const INNER: f32 = 358.0;
/// A graph's dots before and after its values.
pub const GHOST: Rgba = FG.a(0.08);

/// The fill under something the pointer is on, as far as it has come (0-1).
pub fn lit(pm: &mut Canvas, x: f32, y: f32, w: f32, h: f32, r: f32, k: f32) {
    if k > 0.01 {
        rrect(pm, x, y, w, h, r, FG.a(0.06 * k));
    }
}

/// What the keyboard is on: a gold line round it.
pub fn focus(pm: &mut Canvas, x: f32, y: f32, w: f32, h: f32, r: f32) {
    rrect_border(pm, x, y, w, h, r, GOLD.a(0.9));
}

/// Under the pointer, and how far its hover has come on.
pub fn hover(ui: &mut Ui, id: &str, x: f32, y: f32, w: f32, h: f32) -> (bool, f32) {
    let hot = ui.hovered(x, y, w, h);
    let k = ui.ease(&format!("hover:{id}"), if hot { 1.0 } else { 0.0 }, HOVER_MS);
    (hot, k.clamp(0.0, 1.0))
}

/// Something that is on or off, drawn at (x, y) for either: one goes over
/// into the other in place. (What both have stays as it is meanwhile.)
pub fn cross(ui: &mut Ui, key: &str, on: bool, (x, y, w, h): (f32, f32, f32, f32), f: &mut dyn FnMut(&mut Ui, f32, f32, bool)) {
    let k = ui.ease(&format!("on:{key}"), if on { 1.0 } else { 0.0 }, HOVER_MS).clamp(0.0, 1.0);
    if ui.pm.is_none() || k <= 0.0 || k >= 1.0 {
        return f(ui, x, y, on);
    }
    let (x0, y0) = (x.floor(), y.floor());
    for (on, a) in [(false, 2.0 - 2.0 * k), (true, 2.0 * k)] {
        let Some(mut c) = Canvas::new(w.ceil() as u32 + 1, h.ceil() as u32 + 1) else { return };
        let mut sub = Ui::new(Some(&mut c), ui.text, 0.0, 0.0, w, None);
        sub.now = ui.now;
        f(&mut sub, x - x0, y - y0, on);
        ui.paint(|pm, _| crate::cards::lay(pm, &c, x0, y0, a));
    }
}

/// A button: its word on a faint fill; gold while on.
#[allow(clippy::too_many_arguments)]
pub fn pill(pm: &mut Canvas, text: &mut Text, x: f32, y: f32, w: f32, h: f32, s: &str, k: f32, on: bool) {
    let c = if on { GOLD } else { mix(MUT, FG, k) };
    rrect(pm, x, y, w, h, ROW_R, c.a(0.07 + 0.08 * k));
    if on {
        rrect_border(pm, x, y, w, h, ROW_R, c.a(0.45));
    }
    let st = Style::new(14.0, c).phase(on).center();
    let lh = text.measure(s, st, Some(w)).1;
    text.draw(pm, x, y + ((h - lh) / 2.0).round(), s, st, Some(w));
}

/// What was asked of it did not work: it flashes red, and that fades.
pub const FAIL_MS: u64 = 900;
pub fn failed(ui: &mut Ui, x: f32, y: f32, w: f32, h: f32, at: std::time::Instant) {
    let t = crate::ui::anim::t(at, ui.now, FAIL_MS);
    let k = (1.0 - t).min(15.0 * t);
    ui.paint(|pm, _| {
        rrect(pm, x, y, w, h, ROW_R, RED.a(0.35 * k));
        rrect_border(pm, x, y, w, h, ROW_R, RED.a(k));
    });
}

/// A pill on a page, 34 high.
pub const PILL: f32 = 34.0;
pub fn button(ui: &mut Ui, x: f32, y: f32, w: f32, s: &str, id: &str, on: bool) {
    let (_, k) = hover(ui, id, x, y, w, PILL);
    cross(ui, id, on, (x, y, w, PILL), &mut |ui, x, y, on| {
        ui.paint(|pm, text| pill(pm, text, x, y, w, PILL, s, k, on));
    });
    ui.hit(x, y, w, PILL, id);
}

/// An icon to click, centred at (x, y): brighter under the pointer, or red
/// if what it does cannot be taken back.
#[allow(clippy::too_many_arguments)]
pub fn press(ui: &mut Ui, id: &str, x: f32, y: f32, rows: &[&str], pitch: f32, c: Rgba, danger: bool) {
    let (w, h) = icon_sized_size(rows, pitch * 0.78, pitch * 0.22);
    let (w, h) = ((w + 16.0).max(30.0), (h + 16.0).max(30.0));
    let (_, k) = hover(ui, id, x - w / 2.0, y - h / 2.0, w, h);
    icon(ui, x, y, rows, pitch, mix(c, if danger { RED } else { FG }, k), 0.0);
    ui.hit(x - w / 2.0, y - h / 2.0, w, h, id);
}

/// How deep the soft edge of a list's window is.
const SOFT: i32 = 10;

/// Lays a list's window on `pm` at (x, y): where there is more of it above
/// or below (so many pixels) its last few rows there go soft, instead of a
/// line through what is written. No deeper than what is hidden, so that
/// nothing jumps as the scrolling begins or ends.
pub fn soft(pm: &mut Canvas, list: &Canvas, x: f32, y: f32, above: f32, below: f32) {
    let (x, y, h) = (x.round() as i32, y.round() as i32, list.height() as i32);
    let deep = |v: f32| (v.round() as i32).clamp(0, SOFT.min(h / 2));
    let (a, b) = (deep(above), deep(below));
    let (from, to) = (y + a, y + h - b);
    pm.draw_canvas_clipped(list, &PixmapPaint::default(), Transform::from_translate(x as f32, y as f32), [x, from, x + list.width() as i32, to]);
    if a + b > 0 {
        let edge = |r: f32| {
            let r = r as i32;
            if r < a {
                (r as f32 + 0.5) / a as f32
            } else if r >= h - b {
                ((h - r) as f32 - 0.5) / b as f32
            } else {
                0.0
            }
        };
        pm.lay_rows(list, x, y, &edge, 0.0);
    }
}

/// How far a list is scrolled: `off` of `total`, `view` of it in sight.
pub fn thumb(pm: &mut Canvas, x: f32, y: f32, view: f32, total: f32, off: f32, k: f32) {
    if total > view + 0.5 && k > 0.0 {
        rrect(pm, x, y + off * view / total, 3.0, view * view / total, 1.5, LILAC.a(0.55 * k));
    }
}

/// A line in a list: a mark (its colour, and whether it glows), a name, a
/// word beside it, and a value at the right. The one chosen has its name in
/// gold and a check. Without an id it is only read.
#[derive(Default)]
pub struct Row<'a> {
    pub id: &'a str,
    pub mark: Option<(Rgba, bool)>,
    /// A small picture in its place.
    pub glyph: Option<&'a [&'a str]>,
    pub name: &'a str,
    pub sub: &'a str,
    pub value: &'a str,
    pub on: bool,
    /// The value's colour, where it is no ordinary one.
    pub tone: Option<Rgba>,
    /// Room kept at the right for what the caller puts there.
    pub tail: f32,
}

pub fn row_at(ui: &mut Ui, x: f32, y: f32, w: f32, r: &Row) {
    if !r.id.is_empty() {
        let (_, k) = hover(ui, r.id, x, y, w, ROW);
        ui.paint(|pm, _| lit(pm, x, y, w, ROW, ROW_R, k));
        ui.hit(x, y, w, ROW, r.id);
    }
    let mut said = |ui: &mut Ui, x: f32, y: f32, on: bool| words(ui, x, y, w, &Row { on, ..*r });
    if r.id.is_empty() {
        return said(ui, x, y, r.on);
    }
    cross(ui, r.id, r.on, (x, y, w, ROW), &mut said);
}

/// What a row says.
fn words(ui: &mut Ui, x: f32, y: f32, w: f32, r: &Row) {
    let mut nx = x + INSET;
    if let Some((c, glow)) = r.mark {
        ui.paint(|pm, _| {
            if glow {
                crate::ui::draw::halo(pm, nx + 4.0, y + ROW / 2.0, c, 0.5, 4.5);
            }
            super::phase::draw(pm, 0.0, 0.0, &[super::phase::pt(nx + 4.0, y + ROW / 2.0, 3.6, c)]);
        });
        nx += 18.0;
    }
    if let Some(rows) = r.glyph {
        let (gw, gh) = icon_sized_size(rows, 2.0, 1.0);
        ui.paint(|pm, _| icon_sized(pm, nx, y + ((ROW - gh) / 2.0).round(), rows, 2.0, 1.0, MUT, 0.0));
        nx += gw + 10.0;
    }
    let mut right = x + w - INSET - r.tail;
    if !r.value.is_empty() {
        let st = Style::new(14.0, r.tone.unwrap_or(MUT)).phase(false);
        let vw = ui.measure(r.value, st, None).0;
        ui.label(right - vw, y + 10.0, r.value, st, None);
        right -= vw + 10.0;
    }
    let (cw, ch) = icon_sized_size(art::CHECK, 2.0, 1.0);
    let after = if r.on { cw + 10.0 } else { 0.0 } + if r.sub.is_empty() { 0.0 } else { 56.0 };
    let st = Style::new(15.0, if r.on { GOLD } else { FG }).phase(r.on);
    let (nw, _) = ui.label(nx, y + 9.0, r.name, st, Some((right - nx - after).max(40.0)));
    let mut sx = (nx + nw + 9.0).round();
    if r.on {
        ui.paint(|pm, _| icon_sized(pm, sx, y + ((ROW - ch) / 2.0).round(), art::CHECK, 2.0, 1.0, GREEN, GLOW));
        sx += cw + 10.0;
    }
    if !r.sub.is_empty() {
        label(ui, sx, y + 10.0, (right - sx).max(1.0), r.sub, 14.0, MUT, false);
    }
}

/// Something is on its way: a light going round a ring of eight dots.
pub fn ring(ui: &mut Ui, cx: f32, cy: f32, c: Rgba, k: f32) {
    static FROM: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    let at = ui.now.saturating_duration_since(*FROM.get_or_init(|| ui.now)).as_secs_f32() / 0.9 * 8.0;
    const PLACES: [(f32, f32); 8] = [(-1.0, -1.0), (0.0, -1.0), (1.0, -1.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0), (-1.0, 1.0), (-1.0, 0.0)];
    ui.paint(|pm, _| {
        for (i, (dx, dy)) in PLACES.iter().enumerate() {
            let behind = (at - i as f32).rem_euclid(8.0) / 8.0;
            let a = 0.14 + 0.86 * (1.0 - behind).powf(1.8);
            super::phase::draw(pm, 0.0, 0.0, &[super::phase::pt(cx + dx * 4.0, cy + dy * 4.0, 1.5, c.a(c.3 * a * k))]);
        }
    });
}

/// The next row of a column. Returns where it is.
pub fn row(ui: &mut Ui, r: &Row) -> (f32, f32, f32, f32) {
    let (x, y, w) = (ui.x, ui.next(0.0), ui.w);
    row_at(ui, x, y, w, r);
    ui.advance(ROW);
    (x, y, w, ROW)
}

/// A row that is a switch: all of it flips it.
pub fn switch(ui: &mut Ui, id: &str, name: &str, on: bool) {
    let (x, y, w, h) = row(ui, &Row { id, name, tail: 44.0, ..Default::default() });
    ui.toggle(id, x + w - INSET - 34.0, y + (h - 18.0) / 2.0, on);
}

/// A row with an icon at its right, for what it does.
pub fn row_icon(ui: &mut Ui, r: &Row, rows: &[&str], c: Rgba) {
    let (iw, ih) = icon_sized_size(rows, 2.0, 1.0);
    let (x, y, w, h) = row(ui, &Row { tail: iw + 10.0, ..*r });
    ui.paint(|pm, _| icon_sized(pm, x + w - INSET - iw, y + ((h - ih) / 2.0).round(), rows, 2.0, 1.0, c, 0.0));
}

/// What comes next, in a word, and how much of it there is. `top` is the
/// space over it.
pub fn heading(ui: &mut Ui, top: f32, title: &str, value: &str) {
    let y = ui.next(top);
    label(ui, ui.x + INSET, y, 200.0, title, 14.0, MUT, false);
    let st = Style::new(14.0, FG).phase(false);
    let w = ui.measure(value, st, None).0;
    ui.label(ui.x + ui.w - INSET - w, y, value, st, None);
    ui.advance(24.0);
}

/// A hairline between two kinds of things.
pub fn rule(ui: &mut Ui) {
    let y = ui.next(8.0);
    let (x, w) = (ui.x + INSET, ui.w - 2.0 * INSET);
    ui.paint(|pm, _| fill(pm, x, y, w, 1.0, FG.a(0.1)));
    ui.advance(9.0);
}

/// A level to drag, the width of the column.
pub fn slider(ui: &mut Ui, id: &str, level: f32) {
    let (x, y) = (ui.x + INSET, ui.next(6.0));
    ui.paint(|pm, _| meter(pm, x, y, level, 30, 9.0, 3.0, GOLD));
    ui.hit(x, y - 10.0, INNER, 29.0, format!("drag:{id}"));
    ui.advance(17.0);
}

/// Columns filled from the bottom, the top dot of each brighter. A negative
/// value leaves its column dark.
pub fn columns(values: &[f32], cols: usize, rows: usize, tint: Rgba) -> Vec<Cell> {
    let mut out = vec![Cell::Ghost; cols * rows];
    for (c, v) in values.iter().rev().take(cols).enumerate().map(|(i, v)| (cols - 1 - i, *v)) {
        if v < 0.0 {
            continue;
        }
        let h = ((v * rows as f32).round() as usize).clamp(1, rows);
        for k in 1..=h {
            out[(rows - k) * cols + c] = Cell::Lit(if k == h { tint } else { tint.a(0.45) });
        }
    }
    out
}

/// A grid of dots under a heading.
pub fn dots(ui: &mut Ui, cols: usize, cells: &[Cell], dot: f32, gap: f32) {
    let (x, y) = (ui.x + INSET, ui.next(0.0));
    ui.paint(|pm, _| grid(pm, x, y, cols, cells, dot, gap, GLOW, GHOST));
    ui.advance(cells.len().div_ceil(cols) as f32 * (dot + gap) - gap);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_hang_right_and_stand_on_the_floor() {
        let c = columns(&[0.0, -1.0, 1.0], 4, 3, LILAC);
        let at = |x: usize, y: usize| c[y * 4 + x];
        // Fewer values than columns: the newest is at the right.
        assert!((0..3).all(|y| at(0, y) == Cell::Ghost && at(2, y) == Cell::Ghost));
        assert_eq!((at(1, 1), at(1, 2)), (Cell::Ghost, Cell::Lit(LILAC)));
        assert_eq!((at(3, 0), at(3, 2)), (Cell::Lit(LILAC), Cell::Lit(LILAC.a(0.45))));
        // More values than columns: the oldest fall off.
        assert_eq!(columns(&[1.0, 0.0], 1, 1, LILAC), [Cell::Lit(LILAC)]);
    }
}
