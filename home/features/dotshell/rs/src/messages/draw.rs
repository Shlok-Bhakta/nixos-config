// How the Messages window looks: the conversations down the side, one of them
// beside it, a line to type in; and a picture by itself over all of it.
use super::album::Shot;
use super::reach::{words, Said};
use super::robot::{face, tint};
use super::{now, short_when, Among, Focus, Page};
use crate::gfx::Canvas;
use crate::imsg;
use crate::phone::{Convo, Message, Sent, Thread};
use crate::theme::*;
use crate::ui::draw::Rgba;
use crate::ui::pen::Pen;
use crate::ui::text::{Row, Style, Text};
use crate::ui::{dots, fill, rrect, rrect_border, Hit, Ui};

/// The conversation list's width.
pub const SIDE: f32 = 320.0;
pub const ROW: f32 = 62.0;
/// Where the list starts (under the title and the search line).
pub const LIST_TOP: f32 = 142.0;
const FIELD: f32 = 40.0;
const PAD: f32 = 16.0;
const HEAD: f32 = 64.0;

const GAP: f32 = 3.0;
/// Between one person's and the next one's.
const TURN: f32 = 11.0;
const STAMP: f32 = 28.0;
const NAME: f32 = 19.0;
const FACE: f32 = 28.0;
/// Under one that did not get there.
const FAILED: f32 = 18.0;
/// A picture's height is known before it is there, so that nothing moves
/// when it comes.
const SHOT: f32 = 220.0;
const TILE: f32 = 150.0;
const ENCL: f32 = 72.0;
const FILE: (f32, f32) = (240.0, 44.0);

pub fn picture(s: &Sent) -> bool {
    s.mime.starts_with("image/")
}

/// A line's letters, and its lines when there are several.
fn written(f: Focus) -> Style {
    match f {
        Focus::Search => Style::new(13.0, TEXT),
        Focus::Draft => Style::new(14.0, TEXT).line(LINE).lines(2000),
    }
}
const LINE: f32 = 18.0;
/// So many of them at the most, then it scrolls.
const LINES: usize = 8;

/// Such a line laid out in a box this wide.
pub fn rows(text: &mut Text, s: &str, f: Focus, w: f32) -> Vec<Row> {
    text.rows(s, written(f), (f == Focus::Draft).then_some(w - crate::ui::pen::CARET))
}

/// One message, as it will stand: its parts from the top.
struct Block {
    i: usize,
    h: f32,
    stamp: bool,
    /// Whose it is, said over the first of several.
    name: bool,
    /// Their picture, beside the last of several.
    face: bool,
    text: Option<(f32, f32)>,
    /// Each with its place, from the message's own edge and top.
    sent: Vec<(usize, f32, f32, f32, f32)>,
    sent_w: f32,
}

impl Page {
    pub(super) fn draw(&mut self, pm: &mut Canvas) {
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        self.hold();
        self.boxes.clear();
        self.said.clear();
        if self.slim {
            self.hits = match self.open.clone() {
                Some(s) => self.alone(pm, w, h, &s),
                None => self.beside(pm, w, h),
            };
            self.draw_menu(pm, w, h);
            return;
        }
        fill(pm, 0.0, 0.0, SIDE, h, MANTLE);
        fill(pm, SIDE, 0.0, w - SIDE, h, BASE);
        fill(pm, SIDE, 0.0, 1.0, h, CRUST);
        let mut hits = self.side(pm, h);
        hits.extend(self.beside(pm, w, h));
        if let Some(s) = self.open.clone() {
            hits = self.alone(pm, w, h, &s);
        }
        self.hits = hits;
        if self.over {
            let x = self.from().0;
            rrect_border(pm, x + 5.0, 5.0, w - x - 10.0, h - 10.0, 14.0, MAUVE.a(0.7));
        }
        self.draw_menu(pm, w, h);
    }

    /// Where the conversation begins, from the left and from the top; and
    /// what is left free beside it.
    fn from(&self) -> (f32, f32, f32) {
        if self.slim { (0.0, 46.0, 2.0) } else { (SIDE + 1.0, HEAD, 24.0) }
    }

    /// One person, or two of several.
    fn faces(&self, pm: &mut Canvas, x: f32, y: f32, d: f32, t: &Thread, ground: Rgba) {
        let photo = |k: &str| self.album.faces.get(k);
        match t.who.as_slice() {
            [] => face(pm, x, y, d, &t.thread, None),
            [one] => face(pm, x, y, d, &one.key, photo(&one.key)),
            [a, b, ..] => {
                let s = (d * 0.68).round();
                face(pm, x + d - s, y, s, &b.key, photo(&b.key));
                rrect(pm, x - 2.0, y + d - s - 2.0, s + 4.0, s + 4.0, (s + 4.0) / 2.0, ground);
                face(pm, x, y + d - s, s, &a.key, photo(&a.key));
            }
        }
    }

    fn side(&mut self, pm: &mut Canvas, h: f32) -> Vec<Hit> {
        let now = now();
        let shown = self.shown();
        self.rows = shown.iter().map(|t| t.thread.clone()).collect();
        let visible = ((h - LIST_TOP) / ROW).floor().max(1.0) as usize;
        self.skip = self.skip.min(shown.len().saturating_sub(visible));
        let (up, skip, focus) = (self.st.up, self.skip, self.focus);
        let mut text = std::mem::take(&mut self.text);
        let mut ui = Ui::new(Some(pm), &mut text, 0.0, 0.0, SIDE, self.at);

        ui.paint(|pm, _| dots::text(pm, PAD + 2.0, 24.0, "MESSAGES", TEXT, GLOW, 1));
        // Reachable: a green bead; the Mac away: a hollow one.
        let (bx, by) = (SIDE - PAD - 8.0, 30.0);
        ui.paint(|pm, _| if up { rrect(pm, bx, by, 8.0, 8.0, 4.0, GREEN) } else { rrect_border(pm, bx, by, 8.0, 8.0, 4.0, OVERLAY1) });
        let (sx, sy, sw) = (PAD, 62.0, SIDE - 2.0 * PAD);
        ui.paint(|pm, _| {
            rrect(pm, sx, sy, sw, 34.0, 10.0, TEXT.a(0.05));
            rrect_border(pm, sx, sy, sw, 34.0, 10.0, if focus == Focus::Search { MAUVE.a(0.45) } else { TEXT.a(0.07) });
        });
        if self.search.is_empty() {
            ui.label(sx + 14.0, sy + 8.0, "Search people and messages", Style::new(13.0, OVERLAY0), None);
        }
        let area = (sx + 12.0, sy + 8.0, sw - 24.0, 17.0);
        self.boxes.push((Focus::Search, area));
        let (on, line, search) = (focus == Focus::Search, &mut self.line, &self.search);
        ui.paint(|pm, text| {
            if on {
                line.pen.draw(pm, text, area, written(Focus::Search), false, true, MAUVE);
            } else {
                text.draw(pm, area.0, area.1, search, written(Focus::Search), Some(area.2));
            }
        });
        ui.hit(sx, sy, sw, 34.0, "search");
        // (What is searched for is looked for among all of them.)
        let among = if self.search.is_empty() { self.among } else { Among::All };
        let mut ax = sx;
        for (i, (a, name)) in Among::EACH.iter().enumerate() {
            let on = *a == among;
            let aw = ui.measure(name, Style::new(12.5, TEXT), None).0.ceil() + 24.0;
            let hov = ui.hovered(ax, 104.0, aw, 26.0);
            ui.paint(|pm, _| rrect(pm, ax, 104.0, aw, 26.0, 13.0, if on { MAUVE.a(0.2) } else { TEXT.a(if hov { 0.06 } else { 0.0 }) }));
            ui.label(ax + 12.0, 108.5, name, Style::new(12.5, if on { MAUVE } else { SUBTEXT0 }), None);
            ui.hit(ax, 104.0, aw, 26.0, format!("among{i}"));
            ax += aw + 4.0;
        }

        if !self.set {
            ui.label(PAD, LIST_TOP + 8.0, "iMessage isn't set up on this machine (~/.local/state/dotshell/bluebubbles.json).", Style::new(12.0, OVERLAY1).lines(4), Some(SIDE - 2.0 * PAD));
        } else if shown.is_empty() {
            let msg = if !up && self.st.threads.is_empty() { "Can't reach the Mac" } else if !self.search.is_empty() { "Nothing matches" } else if among == Among::Groups { "No groups" } else { "No conversations" };
            ui.label(PAD + 2.0, LIST_TOP + 8.0, msg, Style::new(13.0, OVERLAY1), None);
        }
        for (i, t) in shown.iter().enumerate().skip(skip).take(visible + 1) {
            let y = LIST_TOP + (i - skip) as f32 * ROW;
            let (rx, rw) = (8.0, SIDE - 16.0);
            let sel = t.thread == self.chat;
            let hov = ui.hovered(rx, y, rw, ROW - 4.0);
            let ground = if sel { SURFACE0.a(0.75) } else { TEXT.a(if hov { 0.04 } else { 0.0 }) };
            ui.paint(|pm, _| {
                rrect(pm, rx, y, rw, ROW - 4.0, 12.0, ground);
                self.faces(pm, rx + 10.0, y + 11.0, 36.0, t, if sel { SURFACE0 } else { MANTLE });
            });
            let when = short_when(t.when, now);
            let small = Style::new(11.0, if t.unread { BLUE } else { OVERLAY1 });
            let ww = if when.is_empty() { 0.0 } else { ui.measure(&when, small, None).0 };
            let nx = rx + 56.0;
            let room = rw - 56.0 - 14.0;
            let mut ns = Style::new(14.0, TEXT);
            ns.bold = t.unread;
            ui.label(nx, y + 10.0, &t.name, ns, Some(room - ww - 8.0));
            ui.label(rx + rw - 14.0 - ww, y + 12.0, &when, small, None);
            let (lost, why) = (self.errors.contains_key(&t.thread), self.errors.get(&t.thread));
            let flat = if let Some(why) = why { if imsg::unsure(why) { "May not have gone" } else { "Not sent" }.into() } else { t.preview.replace('\n', " ") };
            ui.label(nx, y + 31.0, &flat, Style::new(12.5, if lost { RED } else if t.unread { SUBTEXT1 } else { SUBTEXT0 }), Some(room - if t.unread { 16.0 } else { 0.0 }));
            if t.unread {
                ui.paint(|pm, _| rrect(pm, rx + rw - 22.0, y + 35.0, 8.0, 8.0, 4.0, BLUE));
            }
            ui.hit(rx, y, rw, ROW - 4.0, format!("chat{i}"));
        }
        if shown.len() > skip + visible {
            // More below: a short rule at the foot of the list.
            ui.paint(|pm, _| fill(pm, SIDE / 2.0 - 16.0, h - 6.0, 32.0, 2.0, OVERLAY0.a(0.5)));
        }
        let hits = std::mem::take(&mut ui.hits);
        drop(ui);
        self.text = text;
        hits
    }

    fn beside(&mut self, pm: &mut Canvas, w: f32, h: f32) -> Vec<Hit> {
        let slim = self.slim;
        let (x0, head, edge) = self.from();
        let mw = w - x0;
        let Some(t) = self.thread() else {
            let msg = if self.set { "PICK A CONVERSATION" } else { "MESSAGES" };
            dots::text(pm, x0 + ((mw - dots::text_w(msg)) / 2.0).round(), (h / 2.0 - 12.0).round(), msg, OVERLAY0, 0.0, 1);
            return vec![];
        };
        let convo = self.convo().cloned();
        if slim {
            self.faces(pm, 32.0, 4.0, 32.0, &t, BASE);
        } else {
            self.faces(pm, x0 + 22.0, 12.0, 40.0, &t, BASE);
        }
        // As high as what is written, to a point.
        let (fx, fw) = if slim { (0.0, mw) } else { (x0 + 22.0, mw - 44.0) };
        let draft = self.drafts.get(&self.chat).cloned().unwrap_or_default();
        let most = (((h - 340.0) / LINE) as usize).clamp(1, LINES);
        let tall = rows(&mut self.text, &draft, Focus::Draft, fw - 14.0 - FIELD).len().clamp(1, most) as f32 * LINE;
        let field = tall + FIELD - LINE;
        let fy = h - if slim { 1.0 } else { 18.0 } - field;
        let (top, mut hits) = (head + 1.0, vec![]);
        // Over the line: a picture to go with it, and why the last did not.
        let error = self.errors.get(&self.chat).cloned().unwrap_or_default();
        let encl = self.encl.get(&self.chat).map(|e| (e.1.width() as f32, e.1.height() as f32)).map(|(w, h)| ((ENCL * w / h).round().clamp(30.0, 220.0), ENCL));
        let over = encl.map_or(0.0, |e| e.1 + 10.0) + if error.is_empty() { 0.0 } else { 20.0 };
        let room = fy - 14.0 - over - top;
        if let Some(mut layer) = Canvas::new(mw.max(1.0) as u32, room.max(1.0) as u32) {
            if let Some(c) = &convo {
                hits = self.history(&mut layer, c, &t, mw, room);
            }
            crate::cards::lay(pm, &layer, x0, top, 1.0);
        }
        for h in &mut hits {
            // (Only as far as it shows.)
            let (a, b) = (h.y.max(0.0), (h.y + h.h).min(room));
            (h.x, h.y, h.h) = (h.x + x0, a + top, (b - a).max(0.0));
        }
        let mut text = std::mem::take(&mut self.text);
        let mut ui = Ui::new(Some(pm), &mut text, x0, 0.0, mw, self.at);
        if slim {
            // The way back, and the way to the whole window.
            for (id, x, w, rows) in [("back", 0.0, 28.0, crate::art::BACK), ("openapp", mw - 34.0, 34.0, crate::art::OPEN)] {
                let c = if ui.hovered(x, 0.0, w, head) { TEXT } else { OVERLAY1 };
                sign(&mut ui, x, 0.0, w, 40.0, rows, c);
                ui.hit(x, 0.0, w, head, id);
            }
            ui.label(74.0, 2.0, &t.name, Style::new(15.0, TEXT), Some(mw - 114.0));
            ui.label(74.0, 22.0, &about(&t), Style::new(11.5, OVERLAY1), Some(mw - 114.0));
        } else {
            ui.label(x0 + 74.0, 11.0, &t.name, Style::new(17.0, TEXT), Some(mw - 100.0));
            ui.label(x0 + 74.0, 36.0, &about(&t), Style::new(12.0, OVERLAY1), Some(mw - 100.0));
        }
        ui.paint(|pm, _| fill(pm, x0, head, mw, 1.0, SURFACE0.a(0.6)));
        ui.hit(x0, top, mw, room, "msgs");
        ui.hits.append(&mut hits);
        if self.back > 0.0 {
            let (dw, dh) = (32.0, 24.0);
            let (dx, dy) = (x0 + mw - edge - dw, top + room - dh - 4.0);
            ui.paint(|pm, _| rrect(pm, dx, dy, dw, dh, 12.0, SURFACE0));
            sign(&mut ui, dx, dy, dw, dh, &["..#..", "..#..", "#.#.#", ".###.", "..#.."], TEXT);
            ui.hit(dx, dy, dw, dh, "newest");
        }

        // ---- the reply line ----
        let focus = self.focus;
        let sending = self.going.contains(&self.chat);
        if !error.is_empty() {
            ui.label(fx + 4.0, fy - 23.0, &error, Style::new(12.0, RED), Some(fw - 8.0));
        }
        if let (Some((ew, eh)), Some(e)) = (encl, self.encl.get(&self.chat)) {
            let ey = fy - 10.0 - over + 10.0 - 4.0;
            ui.paint(|pm, _| {
                crate::ui::image(pm, &e.1, fx, ey, ew, eh, 10.0, 1.0);
                rrect_border(pm, fx, ey, ew, eh, 10.0, TEXT.a(0.15));
                rrect(pm, fx + ew + 8.0, ey, 24.0, 24.0, 12.0, SURFACE0);
            });
            sign(&mut ui, fx + ew + 8.0, ey, 24.0, 24.0, crate::art::CLOSE, TEXT);
            ui.hit(fx + ew + 8.0, ey, 24.0, 24.0, "drop");
        }
        ui.paint(|pm, _| {
            rrect(pm, fx, fy, fw, field, 12.0, TEXT.a(0.05));
            rrect_border(pm, fx, fy, fw, field, 12.0, if !error.is_empty() { RED.a(0.5) } else if focus == Focus::Draft { MAUVE.a(0.45) } else { TEXT.a(0.07) });
        });
        let area = (fx + 14.0, fy + (FIELD - LINE) / 2.0, fw - 14.0 - FIELD, tall);
        self.boxes.push((Focus::Draft, area));
        if draft.is_empty() {
            let what = if sending { "Sending…" } else if t.service == "iMessage" { "iMessage" } else { "Text message" };
            ui.label(fx + 18.0, area.1, what, Style::new(14.0, if sending { OVERLAY1 } else { OVERLAY0 }).line(LINE), None);
        }
        let line = &mut self.line;
        let mut colon = 0.0;
        ui.paint(|pm, text| {
            if focus == Focus::Draft {
                line.pen.draw(pm, text, area, written(focus), true, true, MAUVE);
                colon = crate::ui::text::caret(&rows(text, &draft, focus, area.2), line.colon()).1;
            } else {
                Pen::at_end(&draft).draw(pm, text, area, written(Focus::Draft), true, false, MAUVE);
            }
        });
        ui.hit(fx, fy, fw, field, "draft");
        if !draft.trim().is_empty() || encl.is_some() {
            // A paper plane at the end of the line, for the mouse.
            let (cx, fy) = (fx + fw - FIELD, fy + field - FIELD);
            let c = if ui.hovered(cx, fy, FIELD, FIELD) { TEXT } else { MAUVE };
            sign(&mut ui, cx, fy, FIELD, FIELD, &["#......", "###....", ".#####.", "..#####", ".#####.", "###....", "#......"], c);
            ui.hit(cx, fy, FIELD, FIELD, "send");
        }
        if focus == Focus::Draft {
            self.line.offer(&mut ui, area.0 + colon - 14.0, fy - 6.0, (fx, fx + fw));
        }
        let hits = std::mem::take(&mut ui.hits);
        drop(ui);
        self.text = text;
        hits
    }

    /// Message `i` of `c`, measured.
    fn block(&mut self, ui: &mut Ui, c: &Convo, i: usize, group: bool, most: f32) -> Block {
        let m = &c.messages[i];
        let stamp = |i: usize| c.messages[i].when > 0 && (i == 0 || c.messages[i].when - c.messages[i - 1].when > 3600);
        let same = |a: &Message, b: &Message| a.outgoing == b.outgoing && a.from.key == b.from.key;
        let begins = stamp(i) || i == 0 || !same(m, &c.messages[i - 1]);
        let ends = c.messages.get(i + 1).map_or(true, |n| !same(m, n) || stamp(i + 1));
        let name = group && !m.outgoing && begins && !m.from.name.is_empty();
        let mut b = Block { i, h: 0.0, stamp: stamp(i), name, face: group && !m.outgoing && ends, text: None, sent: vec![], sent_w: 0.0 };
        let pictures = m.sent.iter().filter(|s| picture(s)).count();
        let mut y = 0.0;
        let mut col = 0;
        for (k, s) in m.sent.iter().enumerate() {
            let (x, w, h) = if !picture(s) {
                (0.0, FILE.0, FILE.1)
            } else if pictures == 1 {
                let w = match self.album.shot(s) {
                    Shot::Here(p, _) => (SHOT * p.width() as f32 / p.height() as f32).round().clamp(110f32.min(most), most),
                    _ => SHOT,
                };
                (0.0, w, SHOT)
            } else {
                self.album.shot(s);
                col += 1;
                (if col % 2 == 1 { 0.0 } else { TILE + 4.0 }, TILE, TILE)
            };
            b.sent.push((k, x, y, w, h));
            b.sent_w = b.sent_w.max(x + w);
            // (Two pictures side by side; a last odd one by itself.)
            let more = picture(s) && pictures > 1 && col % 2 == 1 && m.sent.get(k + 1).is_some_and(picture);
            if !more {
                y += h + 4.0;
                col = 0;
            }
        }
        if !m.wordless || m.sent.is_empty() {
            let (tw, th) = ui.measure(&m.body, body(), Some(most - 28.0));
            b.text = Some((tw, th));
            y += th + 16.0;
        } else {
            y -= 4.0;
        }
        b.h = y + if m.failed { FAILED } else { 0.0 } + if b.name { NAME } else { 0.0 } + if b.stamp { STAMP } else if i > 0 { if begins { TURN } else { GAP } } else { 0.0 };
        b
    }

    /// The conversation in a canvas of its own, from the bottom up as far as
    /// it shows.
    fn history(&mut self, pm: &mut Canvas, c: &Convo, t: &Thread, w: f32, room: f32) -> Vec<Hit> {
        let now = now();
        let mut text = std::mem::take(&mut self.text);
        let at = self.at.map(|(x, y)| (x - self.from().0, y - self.from().1 - 1.0));
        let edge = self.from().2;
        let mut ui = Ui::new(Some(pm), &mut text, 0.0, 0.0, w, at);
        let group = imsg::group(&t.thread);
        let left = if group { edge + FACE + 8.0 } else { edge };
        let most = (w * if self.slim { 0.8 } else { 0.62 }).clamp(240.0, 560.0).min(w - left - edge).max(40.0);
        const FOOT: f32 = 8.0;
        let mut y = room - FOOT;
        let mut blocks = vec![];
        for i in (0..c.messages.len()).rev() {
            let b = self.block(&mut ui, c, i, group, most);
            y -= b.h;
            blocks.push((y, b));
            // One more than shows, so that there is somewhere to scroll to.
            if y + self.back < 0.0 {
                break;
            }
        }
        // (All of it was walked: this is as far back as it goes.)
        if y + self.back > 12.0 {
            self.back = (12.0 - y).max(0.0);
        }
        if blocks.is_empty() {
            let msg = if c.loading { "" } else if c.missing { "Couldn't load messages" } else if t.thread.starts_with(imsg::NEW) { "Say hello" } else { "No messages yet" };
            let tw = ui.measure(msg, Style::new(13.0, OVERLAY1), None).0;
            ui.label(((w - tw) / 2.0).round(), room / 2.0, msg, Style::new(13.0, OVERLAY1), None);
        }
        for (y, b) in &blocks {
            let m = &c.messages[b.i];
            let mut bottom = (y + b.h + self.back).round();
            if bottom < 0.0 || bottom - b.h > room {
                continue;
            }
            let mut y = (y + self.back).round();
            if m.failed {
                bottom -= FAILED;
                let s = Style::new(11.0, RED);
                let sw = ui.measure("Not delivered", s, None).0;
                ui.label(w - edge - 4.0 - sw, bottom + 3.0, "Not delivered", s, None);
            }
            if b.stamp {
                let s = crate::panels::phone::stamp(m.when, now);
                let sw = ui.measure(&s, Style::new(11.0, OVERLAY0), None).0;
                ui.label(((w - sw) / 2.0).round(), y + 9.0, &s, Style::new(11.0, OVERLAY0), None);
            }
            if b.name {
                y = bottom - b.sent.iter().map(|s| s.2 + s.4 + 4.0).fold(0.0, f32::max) - b.text.map_or(-4.0, |t| t.1 + 16.0) - NAME;
                ui.label(left + 4.0, y + 1.0, &m.from.name, Style::new(11.5, tint(&m.from.key)), Some(most));
            }
            if b.face {
                ui.paint(|pm, _| face(pm, edge, bottom - FACE, FACE, &m.from.key, self.album.faces.get(&m.from.key)));
            }
            let th = b.text.map_or(0.0, |t| t.1 + 16.0);
            let above = b.sent.iter().map(|s| s.2 + s.4).fold(0.0, f32::max) + if b.text.is_some() { 4.0 } else { 0.0 };
            if !b.sent.is_empty() {
                let (x, y) = (if m.outgoing { w - edge - b.sent_w } else { left }, bottom - th - above);
                for &(k, sx, sy, sw, sh) in &b.sent {
                    self.part(&mut ui, &m.sent[k], x + sx, y + sy, sw, sh);
                }
            }
            if let Some((tw, _)) = b.text {
                let bw = (tw + 28.0).min(most);
                let (x, y) = (if m.outgoing { w - edge - bw } else { left }, bottom - th);
                let (bg, edge) = if m.outgoing { (MAUVE.a(0.22), MAUVE.a(0.32)) } else { (TEXT.a(0.06), TEXT.a(0.10)) };
                ui.paint(|pm, _| {
                    rrect(pm, x, y, bw, th, 14.0, bg);
                    rrect_border(pm, x, y, bw, th, 14.0, edge);
                });
                let mut s = Said::new(&m.handle, &m.body, most - 28.0);
                let (ox, oy, _) = self.from();
                s.at = (ox + x + 14.0, oy + 1.0 + y + 8.0);
                let taken = self.taken.as_ref().filter(|t| t.handle == m.handle).map(|t| t.pen.range());
                words(&mut ui, self.said.len(), &s, (x + 14.0, y + 8.0), (bw - 28.0, th - 16.0), taken);
                self.said.push(s);
            }
            if !m.marks.is_empty() {
                // Beside it, where there is always room: nothing moves for one.
                let bw = b.text.map_or(b.sent_w, |t| (t.0 + 28.0).min(most));
                let s = marks(&m.marks);
                let mw = ui.measure(&s, Style::new(12.0, SUBTEXT0), None).0.ceil() + 14.0;
                let (x, y) = (if m.outgoing { (w - edge - bw - 6.0 - mw).max(4.0) } else { (left + bw + 6.0).min(w - mw - 4.0) }, bottom - 29.0);
                ui.paint(|pm, _| rrect(pm, x, y, mw, 23.0, 11.5, if m.marks.iter().any(|k| k.0.is_empty()) { MAUVE.a(0.22) } else { SURFACE0 }));
                ui.label(x + 7.0, y + 3.0, &s, Style::new(12.0, SUBTEXT0), None);
            }
        }
        let hits = std::mem::take(&mut ui.hits);
        drop(ui);
        self.text = text;
        hits
    }

    /// A picture or a file among the messages.
    fn part(&mut self, ui: &mut Ui, s: &Sent, x: f32, y: f32, w: f32, h: f32) {
        let hov = ui.hovered(x, y, w, h);
        ui.hit(x, y, w, h, format!("sent:{}", s.guid));
        if picture(s) {
            let shot = self.album.shots.get(&s.guid);
            if let Some(Shot::Here(p, _)) = shot {
                ui.paint(|pm, _| {
                    crate::ui::image(pm, p, x, y, w, h, 14.0, 1.0);
                    rrect_border(pm, x, y, w, h, 14.0, TEXT.a(if hov { 0.35 } else { 0.10 }));
                });
                return;
            }
            // A sheet of dots where it is going to be.
            ui.paint(|pm, _| {
                rrect(pm, x, y, w, h, 14.0, TEXT.a(0.04));
                let (nx, ny) = (((w - 24.0) / 12.0) as usize, ((h - 24.0) / 12.0) as usize);
                let (ox, oy) = ((x + (w - nx as f32 * 12.0 + 10.0) / 2.0).round(), (y + (h - ny as f32 * 12.0 + 10.0) / 2.0).round());
                for j in 0..ny {
                    for i in 0..nx {
                        fill(pm, ox + i as f32 * 12.0, oy + j as f32 * 12.0, 2.0, 2.0, TEXT.a(0.09));
                    }
                }
            });
            if let Some(Shot::Gone(why)) = shot {
                let tw = ui.measure(why, Style::new(12.0, SUBTEXT0), Some(w - 16.0)).0;
                let (tx, ty) = ((x + (w - tw) / 2.0).round(), (y + h / 2.0 - 9.0).round());
                ui.paint(|pm, _| rrect(pm, tx - 9.0, ty - 5.0, tw + 18.0, 27.0, 9.0, SURFACE0));
                ui.label(tx, ty, why, Style::new(12.0, SUBTEXT0), Some(w - 16.0));
            }
            return;
        }
        let kind = s.mime.split('/').next().unwrap_or("");
        let (rows, c): (&[&str], Rgba) = match kind {
            "video" | "audio" => (&["#..", "##.", "###", "##.", "#.."], MAUVE),
            _ => (&["####.", "#..##", "#...#", "#...#", "#####"], BLUE),
        };
        ui.paint(|pm, _| {
            rrect(pm, x, y, w, h, 14.0, TEXT.a(if hov { 0.10 } else { 0.06 }));
            rrect_border(pm, x, y, w, h, 14.0, TEXT.a(0.10));
            rrect(pm, x + 8.0, y + 8.0, 28.0, 28.0, 14.0, c.a(0.18));
            let (iw, ih) = dots::icon_sized_size(rows, 2.0, 1.0);
            dots::icon_sized(pm, (x + 22.0 - iw / 2.0).round(), (y + 22.0 - ih / 2.0).round(), rows, 2.0, 1.0, c, 0.0);
        });
        let name = match kind {
            "video" => "Video",
            "audio" => "Audio message",
            _ if s.name.is_empty() => "Attachment",
            _ => &s.name,
        };
        let sub = match self.album.files.get(&s.guid).map(|f| f.as_str()) {
            Some("") => "Loading…".to_string(),
            Some(what) => what.to_string(),
            None => size(s.bytes),
        };
        ui.label(x + 46.0, y + 5.0, name, Style::new(13.0, TEXT), Some(w - 60.0));
        ui.label(x + 46.0, y + 23.0, &sub, Style::new(11.0, OVERLAY1), Some(w - 60.0));
    }

    /// A picture by itself.
    fn alone(&mut self, pm: &mut Canvas, w: f32, h: f32, s: &Sent) -> Vec<Hit> {
        let what = self.album.files.get(&s.guid).cloned();
        let all = self.pictures();
        let place = all.iter().position(|p| p.guid == s.guid).map_or(0, |i| i + 1);
        let mut text = std::mem::take(&mut self.text);
        fill(pm, 0.0, 0.0, w, h, CRUST.a(0.94));
        let mut ui = Ui::new(Some(pm), &mut text, 0.0, 0.0, w, self.at);
        ui.hit(0.0, 0.0, w, h, "shut");
        let (aw, ah) = (w - 48.0, h - 48.0 - 40.0);
        if let Some(p) = self.album.large(&s.guid) {
            // (The small one stands in at the size the large one will have.)
            let k = (aw / p.width() as f32).min(ah / p.height() as f32);
            let (iw, ih) = ((p.width() as f32 * k).round(), (p.height() as f32 * k).round());
            let (ix, iy) = (((w - iw) / 2.0).round(), (24.0 + (ah - ih) / 2.0).round());
            ui.paint(|pm, _| crate::ui::image(pm, p, ix, iy, iw, ih, 10.0, 1.0));
            ui.hit(ix, iy, iw, ih, "held");
        }
        let y = h - 44.0;
        if all.len() > 1 {
            ui.label(24.0, y + 6.0, &format!("{place} of {}", all.len()), Style::new(13.0, OVERLAY1), None);
        }
        let say = what.as_deref().unwrap_or("Save");
        let sw = ui.measure(say, Style::new(13.0, TEXT), None).0;
        let bx = ((w - sw - 32.0) / 2.0).round();
        let hov = ui.hovered(bx, y, sw + 32.0, 30.0);
        ui.paint(|pm, _| rrect(pm, bx, y, sw + 32.0, 30.0, 15.0, if hov && what.is_none() { SURFACE2 } else { SURFACE0 }));
        ui.label(bx + 16.0, y + 6.0, say, Style::new(13.0, TEXT), None);
        ui.hit(bx, y, sw + 32.0, 30.0, if what.is_none() { "keep" } else { "held" });
        let hits = std::mem::take(&mut ui.hits);
        drop(ui);
        self.text = text;
        hits
    }
}

/// What was put on a message: each once, at most three, and how many if more
/// than are shown.
fn marks(all: &[(String, String)]) -> String {
    let mut each: Vec<&str> = vec![];
    for (_, e) in all {
        if !each.contains(&e.as_str()) && each.len() < 3 {
            each.push(e);
        }
    }
    let s = each.join(" ");
    if all.len() > each.len() { format!("{s} {}", all.len()) } else { s }
}

/// A sign in the middle of its button: of dots, as a letter sits where its
/// font has it. (Of an odd number of dots, in an even button: whole pixels.)
fn sign(ui: &mut Ui, x: f32, y: f32, w: f32, h: f32, rows: &[&str], c: Rgba) {
    let (sw, sh) = dots::icon_sized_size(rows, 2.0, 1.0);
    ui.paint(|pm, _| dots::icon_sized(pm, x + (w - sw) / 2.0, y + (h - sh) / 2.0, rows, 2.0, 1.0, c, 0.0));
}

pub fn body() -> Style {
    Style::new(14.0, TEXT).lines(200)
}

/// Under the name: who is in it, or the number and how it goes.
fn about(t: &Thread) -> String {
    if imsg::group(&t.thread) {
        let who: Vec<&str> = t.who.iter().map(|w| w.name.as_str()).collect();
        return if who.len() > 6 { format!("{} and {} more", who[..6].join(", "), who.len() - 6) } else { who.join(", ") };
    }
    let addr = t.thread.strip_prefix(imsg::NEW).or(t.thread.rsplit(';').next()).unwrap_or("");
    let addr = imsg::pretty(addr);
    let how = if t.service == "SMS" { "Text message" } else { t.service.as_str() };
    [addr.as_str(), how].iter().filter(|s| !s.is_empty() && **s != t.name).copied().collect::<Vec<_>>().join(" · ")
}

fn size(b: u64) -> String {
    match b {
        0 => String::new(),
        1..=999_999 => format!("{} KB", (b / 1000).max(1)),
        _ => format!("{:.1} MB", b as f64 / 1e6),
    }
}
