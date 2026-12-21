// Pieces the Sys, Body and Phone dropdowns share: a Section with
// things on its right, ListRow with something trailing, the hairline rule.
use crate::theme::*;
use crate::ui::dots::{self, icon_sized_size, text_sized, text_sized_w, TEXT_H};
use crate::ui::draw::Rgba;
use crate::ui::text::Style;
use crate::ui::{rrect, Ui};

/// Something laid in a row: dot text or a dot icon.
pub enum R {
    /// Text, colour, glow.
    Text(String, Rgba, f32),
    /// Rows, dot, gap, colour, lettered tints.
    Icon(&'static [&'static str], f32, f32, Rgba, Vec<(char, Rgba, f32)>),
}

impl R {
    pub fn text(s: impl Into<String>, c: Rgba) -> R {
        R::Text(s.into(), c, GLOW)
    }
    pub fn size(&self) -> (f32, f32) {
        match self {
            R::Text(s, ..) => (text_sized_w(&s.to_uppercase(), 2.0, 1.0), TEXT_H),
            R::Icon(rows, d, g, ..) => icon_sized_size(rows, *d, *g),
        }
    }
    pub fn draw(&self, ui: &mut Ui, x: f32, y: f32) {
        match self {
            R::Text(s, c, g) => {
                let (s, c, g) = (s.clone(), *c, *g);
                ui.paint(|pm, _| text_sized(pm, x, y, &s, 2.0, 1.0, c, g, 1));
            }
            R::Icon(rows, d, gap, c, tints) => {
                let (rows, d, gap, c) = (*rows, *d, *gap, *c);
                if d == 2.0 && gap == 1.0 {
                    let tints = tints.clone();
                    ui.paint(|pm, _| dots::icon(pm, x, y, rows, c, GLOW, &tints));
                } else {
                    ui.paint(|pm, _| dots::icon_sized(pm, x, y, rows, d, gap, c, GLOW));
                }
            }
        }
    }
}

/// Lays `items` right-aligned in a row of height `h` at y, `spacing` apart,
/// each centred vertically. Returns where the first starts.
pub fn right(ui: &mut Ui, y: f32, h: f32, spacing: f32, items: &[R]) -> f32 {
    let total: f32 = items.iter().map(|i| i.size().0).sum::<f32>() + spacing * (items.len().max(1) - 1) as f32;
    let start = ui.x + ui.w - total;
    let mut x = start;
    for it in items {
        let (w, ih) = it.size();
        it.draw(ui, x, y + ((h - ih) / 2.0).round());
        x += w + spacing;
    }
    start
}

/// Section.qml: a dot title (or a 3px dot icon) on the left, `items` on the
/// right. `top` is its top margin. Returns the row's top and height.
pub fn section(ui: &mut Ui, top: f32, title: &str, icon: &'static [&'static str], color: Rgba, items: &[R]) -> (f32, f32) {
    section_gap(ui, top, title, icon, color, items, 12.0)
}

/// As section(), with `gap` px between the items on the right.
pub fn section_gap(ui: &mut Ui, top: f32, title: &str, icon: &'static [&'static str], color: Rgba, items: &[R], gap: f32) -> (f32, f32) {
    let left = if icon.is_empty() { R::text(title, color) } else { R::Icon(icon, 3.0, 1.0, color, vec![]) };
    let lh = left.size().1;
    let h = items.iter().map(|i| i.size().1).fold(lh, f32::max);
    let y = ui.next(top);
    let x = ui.x;
    if icon.is_empty() {
        // Sentence case, but an initialism stays one ("CPU", not "Cpu").
        let mut section = title.to_ascii_lowercase();
        if title == "CPU" {
            section = title.to_string();
        } else if let Some(first) = section.get_mut(..1) {
            first.make_ascii_uppercase();
        }
        ui.label(x, y + (h - 21.) / 2., &section, Style::new(16., color).phase(true), Some(ui.w));
    } else {
        left.draw(ui, x, y + ((h - lh) / 2.0).round());
    }
    right(ui, y, h, gap, items);
    ui.advance(h);
    (y, h)
}

/// ListRow.qml with `trailing` px of controls on the right (laid out by the
/// caller in the returned rectangle).
pub fn list_row(ui: &mut Ui, id: &str, name: &str, note: &str, on: bool, clickable: bool, trailing: f32) -> (f32, f32, f32, f32) {
    let y = ui.next(0.0);
    let (x, w, h) = (ui.x, ui.w, 36.0);
    let hot = ui.hovered(x, y, w, h) && clickable;
    let lit = ui.ease(&format!("hover:{id}:{y}"), if hot { 1.0 } else { 0.0 }, 90).clamp(0.0, 1.0);
    let bg = if on { MAUVE.a(0.14) } else { TEXT.a(0.05 * lit) };
    ui.paint(|pm, _| rrect(pm, x, y, w, h, 8.0, bg));
    let ny = y + (h - 18.0) / 2.0 + 1.0;
    let (nw, _) = ui.label(x + 11.0, ny, name, Style::new(14.0, TEXT).phase(on), Some(190.0));
    if !note.is_empty() {
        // name, note (filling), the trailing row: 10 apart, 11 in from each side.
        let room = w - 22.0 - nw - 20.0 - trailing;
        // (Placed by eye against Quickshell's: its text boxes centre differently.)
        ui.label(x + 11.0 + nw + 9.0, ny, note, Style::new(13.0, SUBTEXT0).phase(false), Some(room.max(1.0)));
    }
    if clickable {
        ui.hit(x, y, w, h, id);
    }
    ui.advance(h);
    (x, y, w, h)
}
