// What was said can be had: selected with the mouse as text is anywhere,
// copied, and its links opened; and a small menu for the other button.
use super::{draw, web, Focus, Page};
use crate::theme::*;
use crate::ui::draw::Rgba;
use crate::ui::pen::{light, Pen};
use crate::ui::text::{index, Style, Text};
use crate::ui::{fill, rrect, rrect_border, Ui};
use crate::gfx::Canvas;
use std::ops::Range;

/// A message's words, where they are in the window.
pub struct Said {
    pub handle: String,
    pub body: String,
    pub links: Vec<(Range<usize>, String)>,
    pub at: (f32, f32),
    /// As wide as its lines may be.
    pub most: f32,
}

/// Some of the words of one of them.
pub struct Taken {
    pub handle: String,
    pub pen: Pen,
}

/// What can be done with what was pressed on.
pub struct Menu {
    at: (f32, f32),
    items: Vec<(&'static str, Do)>,
}

#[cfg(test)]
impl Menu {
    pub fn saves(&self) -> bool {
        self.items.iter().any(|i| matches!(i.1, Do::Keep(_)))
    }
}

#[derive(Clone, PartialEq, Debug)]
enum Do {
    Copy(String),
    Open(String),
    Cut,
    Paste,
    All,
    /// The picture, looked at, copied or kept.
    Look(String),
    Photo(String),
    Keep(String),
}

const MENU_W: f32 = 160.0;
const ITEM: f32 = 30.0;

impl Page {
    /// Which of the texts this hit is ("say3", or a link in it, "url3:0").
    fn said_of(&self, id: &str) -> Option<(usize, Option<usize>)> {
        if let Some(n) = id.strip_prefix("say") {
            return Some((n.parse().ok()?, None));
        }
        let (n, k) = id.strip_prefix("url")?.split_once(':')?;
        Some((n.parse().ok()?, k.parse().ok()))
    }

    #[cfg(test)]
    pub(super) fn said_text(&self, id: &str) -> String {
        self.said_of(id).map(|(n, _)| self.said[n].body.clone()).unwrap_or_default()
    }

    fn letter(&mut self, n: usize, x: f32, y: f32) -> usize {
        let s = &self.said[n];
        let rows = self.text.rows(&s.body, draw::body(), Some(s.most));
        index(&rows, x - s.at.0, y - s.at.1)
    }

    /// The button goes down on what was said.
    pub(super) fn grasp(&mut self, id: &str, x: f32, y: f32, extend: bool) -> bool {
        let Some((n, _)) = self.said_of(id).filter(|s| s.0 < self.said.len()) else { return false };
        let times = self.times(x, y);
        let at = self.letter(n, x, y);
        let (handle, body) = (self.said[n].handle.clone(), self.said[n].body.clone());
        let mut taken = match self.taken.take() {
            Some(t) if t.handle == handle && t.pen.text() == body => t,
            _ => Taken { handle, pen: Pen::at_end(&body) },
        };
        match times {
            1 => taken.pen.put(at, extend),
            2 => taken.pen.word(at),
            _ => taken.pen.line(at),
        }
        (self.taken, self.drag, self.dirty) = (Some(taken), times == 1, true);
        true
    }

    pub(super) fn stretch(&mut self, x: f32, y: f32) {
        let Some(n) = self.taken.as_ref().and_then(|t| self.said.iter().position(|s| s.handle == t.handle)) else { return };
        let at = self.letter(n, x, y);
        if let Some(t) = self.taken.as_mut().filter(|t| self.drag && t.pen.at() != at) {
            t.pen.put(at, true);
            self.dirty = true;
        }
    }

    /// And up again: on a link, with nothing selected, that is a click.
    pub(super) fn let_go(&mut self, x: f32, y: f32) {
        if !std::mem::take(&mut self.drag) || self.taken.as_ref().map_or(true, |t| !t.pen.selected().is_empty()) {
            return;
        }
        self.taken = None;
        self.dirty = true;
        if let Some((n, Some(k))) = self.hit_at(x, y).and_then(|id| self.said_of(&id)) {
            self.url = self.said.get(n).and_then(|s| s.links.get(k)).map(|l| l.1.clone());
        }
    }

    /// The other button: what there is to do here.
    pub(super) fn ask(&mut self, x: f32, y: f32) {
        self.menu = None;
        self.dirty = true;
        let Some(id) = self.hit_at(x, y)else { return };
        let mut items = vec![];
        if let Some(guid) = self.open.as_ref().map(|s| s.guid.clone()) {
            if id == "held" && self.album.bytes(&guid).is_some() {
                items.push(("Copy", Do::Photo(guid.clone())));
                items.push(("Save", Do::Keep(guid)));
            }
        } else if let Some((n, k)) = self.said_of(&id).filter(|s| s.0 < self.said.len()) {
            let s = &self.said[n];
            if let Some((_, url)) = k.and_then(|k| s.links.get(k)) {
                items.push(("Open link", Do::Open(url.clone())));
                items.push(("Copy link", Do::Copy(url.clone())));
            }
            match self.taken.as_ref().filter(|t| t.handle == s.handle && !t.pen.selected().is_empty()) {
                Some(t) => items.push(("Copy", Do::Copy(t.pen.selected().into()))),
                None => items.push(("Copy message", Do::Copy(s.body.clone()))),
            }
        } else if let Some(guid) = id.strip_prefix("sent:").filter(|g| matches!(self.album.shots.get(*g), Some(super::Shot::Here(..)))) {
            items.push(("Open", Do::Look(guid.into())));
            items.push(("Copy", Do::Photo(guid.into())));
            items.push(("Save", Do::Keep(guid.into())));
        } else if matches!(id.as_str(), "draft" | "search") {
            self.focus = if id == "draft" { Focus::Draft } else { Focus::Search };
            self.taken = None;
            if self.hold() {
                if !self.line.pen.selected().is_empty() {
                    items.push(("Cut", Do::Cut));
                    items.push(("Copy", Do::Copy(self.line.pen.selected().into())));
                }
                if !self.slim {
                    items.push(("Paste", Do::Paste));
                }
                if !self.line.pen.text().is_empty() {
                    items.push(("Select all", Do::All));
                }
            }
        }
        if !items.is_empty() {
            self.menu = Some(Menu { at: (x, y), items });
        }
    }

    /// Pressed while the menu is there: one of it, or beside it.
    pub(super) fn chosen(&mut self, id: &str) {
        self.dirty = true;
        let Some(menu) = self.menu.take() else { return };
        let Some((_, what)) = id.strip_prefix("menu").and_then(|n| n.parse::<usize>().ok()).and_then(|n| menu.items.get(n)) else { return };
        match what.clone() {
            Do::Copy(s) => self.copy = Some(s),
            Do::Open(url) => self.url = Some(url),
            Do::Paste => self.paste = true,
            Do::Cut => {
                if self.hold() {
                    let did = self.line.pen.key(&crate::view::Key { code: crate::view::keys::X, ctrl: true, ..Default::default() });
                    self.did(did);
                }
            }
            Do::All => {
                if self.hold() {
                    self.line.pen.all();
                }
            }
            Do::Look(guid) => self.click(&format!("sent:{guid}")),
            Do::Photo(guid) => self.photo = self.album.bytes(&guid),
            Do::Keep(guid) => {
                let s = self.convo().into_iter().flat_map(|c| &c.messages).flat_map(|m| &m.sent).find(|s| s.guid == guid).cloned();
                if let Some(s) = s {
                    self.album.keep(&s);
                }
            }
        }
    }

    pub(super) fn draw_menu(&mut self, pm: &mut Canvas, w: f32, h: f32) {
        let Some(m) = &self.menu else { return };
        let mh = m.items.len() as f32 * ITEM + 8.0;
        let (x, y) = (m.at.0.min(w - MENU_W - 4.0).max(0.0).round(), if m.at.1 + mh + 4.0 > h { (m.at.1 - mh).max(0.0) } else { m.at.1 }.round());
        let mut text = std::mem::take(&mut self.text);
        let mut ui = Ui::new(Some(pm), &mut text, 0.0, 0.0, w, self.at);
        ui.hit(0.0, 0.0, w, h, "nomenu");
        ui.paint(|pm, _| {
            rrect(pm, x, y, MENU_W, mh, 12.0, MANTLE);
            rrect_border(pm, x, y, MENU_W, mh, 12.0, SURFACE2);
        });
        for (i, (name, _)) in m.items.iter().enumerate() {
            let iy = y + 4.0 + i as f32 * ITEM;
            if ui.hovered(x + 4.0, iy, MENU_W - 8.0, ITEM) {
                ui.paint(|pm, _| rrect(pm, x + 4.0, iy, MENU_W - 8.0, ITEM, 9.0, MAUVE.a(0.2)));
            }
            ui.label(x + 14.0, iy + 6.0, name, Style::new(13.0, TEXT), None);
            ui.hit(x + 4.0, iy, MENU_W - 8.0, ITEM, format!("menu{i}"));
        }
        // (Nothing under it is there to be pressed meanwhile.)
        let hits = std::mem::take(&mut ui.hits);
        drop(ui);
        (self.hits, self.text) = (hits, text);
    }
}

/// A message's words: links in blue with a line under them, what is taken of
/// them lit. Its hits are the text's ("say3") and each link's ("url3:0").
pub fn words(ui: &mut Ui, n: usize, s: &Said, (x, y): (f32, f32), size: (f32, f32), taken: Option<(usize, usize)>) {
    let rows = ui.text.rows(&s.body, draw::body(), Some(s.most));
    ui.hit(x, y, size.0, size.1, format!("say{n}"));
    if let Some(some) = taken.filter(|t| t.0 != t.1) {
        ui.paint(|pm, _| light(pm, &rows, some, x, y, LAVENDER));
    }
    if s.links.is_empty() {
        ui.label(x, y, &s.body, draw::body(), Some(s.most));
        return;
    }
    // Line by line, each stretch in its own colour.
    for r in &rows {
        let (from, to) = (r.stops[0].0, r.stops[r.stops.len() - 1].0);
        let mut at = from;
        let mut parts: Vec<(usize, usize, Option<usize>)> = vec![];
        for (k, (l, _)) in s.links.iter().enumerate() {
            let (a, b) = (l.start.clamp(from, to), l.end.clamp(from, to));
            if a < b {
                parts.push((at, a, None));
                parts.push((a, b, Some(k)));
                at = b;
            }
        }
        parts.push((at, to, None));
        for (a, b, link) in parts.into_iter().filter(|p| p.0 < p.1) {
            // (To the edges of the line, for what leans over them.)
            let (x0, x1) = (r.x(a).floor(), if b == to { r.x(b).ceil() + 2.0 } else { r.x(b).floor() });
            let hov = link.is_some_and(|_| ui.hovered(x + x0, y + r.top, x1 - x0, r.h));
            let c: Rgba = if link.is_some() { BLUE } else { TEXT };
            let mut st = draw::body();
            st.color = c;
            ui.paint(|pm, text: &mut Text| {
                let Some(mut layer) = Canvas::new((x1 - x0).max(1.0) as u32, r.h.ceil() as u32) else { return };
                text.draw(&mut layer, -x0, -r.top, &s.body, st, Some(s.most));
                if link.is_some() {
                    let end = r.x(b) - x0;
                    fill(&mut layer, 0.0, r.h - 2.0, end, 1.0, BLUE.a(if hov { 0.9 } else { 0.4 }));
                }
                crate::cards::lay(pm, &layer, x + x0, y + r.top, 1.0);
            });
            if let Some(k) = link {
                ui.hit(x + x0, y + r.top, x1 - x0, r.h, format!("url{n}:{k}"));
            }
        }
    }
}

impl Said {
    pub fn new(handle: &str, body: &str, most: f32) -> Said {
        Said { handle: handle.into(), body: body.into(), links: web::links(body), at: (0.0, 0.0), most }
    }
}
