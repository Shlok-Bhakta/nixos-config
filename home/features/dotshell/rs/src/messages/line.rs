// Where a message is written: a Pen, and the emoji it is offered for ":skull".
use super::codes;
use crate::theme::*;
use crate::ui::pen::{Did, Pen};
use crate::ui::text::Style;
use crate::ui::{rrect, rrect_border, Ui};
use crate::view::{keys, Key};

/// So many are offered at once.
const MOST: usize = 6;
const ROW: f32 = 30.0;
const W: f32 = 250.0;

#[derive(Default)]
pub struct Line {
    pub pen: Pen,
    /// The one chosen of those offered.
    sel: usize,
    /// Nothing is offered for the colon here: it was turned down.
    off: Option<usize>,
}

impl Line {
    pub fn at_end(text: &str) -> Line {
        Line { pen: Pen::at_end(text), ..Default::default() }
    }

    /// The emoji offered for what is being written, best first.
    pub fn offered(&self) -> Vec<(&'static str, String)> {
        match codes::call(self.pen.text(), self.pen.at()) {
            Some((colon, name)) if self.off != Some(colon) && self.pen.selected().is_empty() => codes::find(name, MOST),
            _ => vec![],
        }
    }

    /// Where the colon of it is.
    pub fn colon(&self) -> usize {
        codes::call(self.pen.text(), self.pen.at()).map_or(0, |c| c.0)
    }

    pub fn pick(&mut self, i: usize) {
        if let Some(e) = self.offered().get(i) {
            // (Followed by a space, as after any word.)
            let (colon, at) = (self.colon(), self.pen.at());
            let space = if self.pen.text()[at..].starts_with(char::is_whitespace) { "" } else { " " };
            self.pen.swap(colon, at, &format!("{}{space}", e.0));
        }
        self.sel = 0;
    }

    pub fn key(&mut self, k: &Key) -> Did {
        let n = if k.ctrl || k.alt || k.logo || k.shift { 0 } else { self.offered().len() };
        if n > 0 {
            let sel = self.sel.min(n - 1);
            match k.code {
                keys::UP => self.sel = (sel + n - 1) % n,
                keys::DOWN => self.sel = (sel + 1) % n,
                keys::ENTER | keys::KPENTER | keys::TAB => self.pick(sel),
                keys::ESC => self.off = Some(self.colon()),
                _ => return self.write(k),
            }
            return Did::Yes;
        }
        self.write(k)
    }

    fn write(&mut self, k: &Key) -> Did {
        let was = self.pen.text().len();
        let did = self.pen.key(k);
        if self.pen.text().len() != was {
            self.sel = 0;
        }
        // ":skull:" is one as soon as it is closed.
        let (text, at) = (self.pen.text(), self.pen.at());
        if k.ch == Some(':') && did == Did::Yes && text[..at].ends_with(':') {
            let one = codes::call(text, at - 1).filter(|c| self.off != Some(c.0)).and_then(|(colon, name)| Some((colon, codes::exact(name)?)));
            if let Some((colon, e)) = one {
                self.pen.swap(colon, at, e);
            }
        }
        if codes::call(self.pen.text(), self.pen.at()).map(|c| c.0) != self.off {
            self.off = None;
        }
        did
    }

    /// What is offered, on a card that ends at `bottom`; each to be clicked
    /// ("code0"). `x` is where the colon is, and it stays within `room`.
    pub fn offer(&self, ui: &mut Ui, x: f32, bottom: f32, room: (f32, f32)) {
        let list = self.offered();
        if list.is_empty() {
            return;
        }
        let sel = self.sel.min(list.len() - 1);
        let h = list.len() as f32 * ROW + 8.0;
        let w = W.min(room.1 - room.0);
        let (x, y) = (x.min(room.1 - w).max(room.0).round(), (bottom - h).round());
        ui.paint(|pm, _| {
            rrect(pm, x, y, w, h, 12.0, MANTLE);
            rrect_border(pm, x, y, w, h, 12.0, SURFACE2);
        });
        ui.hit(x, y, w, h, "held");
        for (i, (e, name)) in list.iter().enumerate() {
            let ry = y + 4.0 + i as f32 * ROW;
            let hov = ui.hovered(x + 4.0, ry, w - 8.0, ROW);
            if i == sel || hov {
                ui.paint(|pm, _| rrect(pm, x + 4.0, ry, w - 8.0, ROW, 9.0, if i == sel { MAUVE.a(0.2) } else { TEXT.a(0.05) }));
            }
            ui.label(x + 14.0, ry + 4.0, e, Style::new(16.0, TEXT), None);
            ui.label(x + 44.0, ry + 6.0, &format!(":{name}:"), Style::new(13.0, if i == sel { TEXT } else { SUBTEXT0 }), Some(w - 56.0));
            ui.hit(x + 4.0, ry, w - 8.0, ROW, format!("code{i}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(l: &mut Line, s: &str) {
        for c in s.chars() {
            l.key(&Key { ch: Some(c), ..Default::default() });
        }
    }
    fn press(l: &mut Line, code: u32) -> Did {
        l.key(&Key { code, ..Default::default() })
    }

    #[test]
    fn a_colon_and_a_name_make_an_emoji() {
        let mut l = Line::default();
        typed(&mut l, "dead :skul");
        assert_eq!(l.offered()[0].0, "💀");
        assert_eq!(press(&mut l, keys::ENTER), Did::Yes);
        assert_eq!(l.pen.text(), "dead 💀 ");
        // Closed by hand: the same, and it can be had back as it was typed.
        typed(&mut l, ":fire:");
        assert_eq!(l.pen.text(), "dead 💀 🔥");
        l.key(&Key { code: keys::Z, ctrl: true, ..Default::default() });
        assert_eq!(l.pen.text(), "dead 💀 :fire:");
        // The second one, by its row.
        let mut l = Line::default();
        typed(&mut l, ":he");
        let second = l.offered()[1].0;
        press(&mut l, keys::DOWN);
        press(&mut l, keys::TAB);
        assert_eq!(l.pen.text(), format!("{second} "));
    }

    #[test]
    fn it_is_out_of_the_way_when_not_wanted() {
        let mut l = Line::default();
        typed(&mut l, "a :skull");
        assert_eq!(press(&mut l, keys::ESC), Did::Yes);
        assert!(l.offered().is_empty());
        assert_eq!(press(&mut l, keys::ENTER), Did::No);
        typed(&mut l, "s:");
        assert_eq!(l.pen.text(), "a :skulls:");
        // The next one is offered again.
        typed(&mut l, " :sk");
        assert!(!l.offered().is_empty());
        let mut l = Line::default();
        typed(&mut l, "at 3:30");
        assert!(l.offered().is_empty());
        typed(&mut l, " or 4:00: ok");
        assert_eq!(l.pen.text(), "at 3:30 or 4:00: ok");
    }
}
