// Header and composer live in the phone pane. Only the history gets its own
// clip and scroll offset. A partially visible message can be taller than the pane.
use super::{stamp, Phone};
use crate::{
    art,
    panels::phase::{icon, label, FG, GOLD, INK, LILAC, MUT},
    phone::{Ask, Convo},
    state::State,
    theme::RED,
    ui::{fill, rrect, rrect_border, text::Style, Ui},
};
use crate::gfx::Canvas;

const HEAD: f32 = 39.;
const FIELD: f32 = 42.;
const GAP: f32 = 10.;
const STAMP: f32 = 25.;
const NAME: f32 = 18.;

impl Phone {
    pub(super) fn convo(&mut self, ui: &mut Ui, st: &State) {
        let p = &st.phone;
        let Some(c) = p.convo.as_ref() else { return };
        let thread = p.threads.iter().find(|t| t.thread == c.thread);
        let name = thread.map_or(c.thread.as_str(), |t| t.name.as_str());
        let (x, y, w) = (ui.x, ui.y, ui.w);
        let h = ui
            .pm
            .as_ref()
            .map_or(super::super::settings::CHAT_HEIGHT, |pm| pm.height() as f32);
        let fy = y + h - FIELD;
        let top = y + HEAD + 5.;
        let room = fy - GAP - top;
        icon(ui, x + 13., y + 16., art::BACK, 3., GOLD, 1.);
        ui.hit(x, y, 34., HEAD, "back");
        label(ui, x + 36., y + 5., w - 83., name, 17., FG, true);
        if crate::imsg::on() || st.imsg.up {
            let hot = ui.hovered(x + w - 39., y, 39., HEAD);
            icon(
                ui,
                x + w - 17.,
                y + 16.,
                art::OPEN,
                3.,
                if hot { GOLD } else { MUT },
                0.,
            );
            ui.hit(x + w - 39., y, 39., HEAD, "openapp");
        }
        ui.paint(|pm, _| fill(pm, x, y + HEAD - 1., w, 1., FG.a(0.1)));
        ui.hit(x, top, w, room, "msgs");
        if ui.pm.is_some() {
            let mut history = Canvas::new(w as u32, room as u32).unwrap();
            let mut body = Ui::new(Some(&mut history), ui.text, 0., 0., w, None);
            self.history(&mut body, c, st, room);
            ui.paint(|pm, _| crate::cards::lay(pm, &history, x, top, 1.));
            if self.back > 0. {
                let (bx, by) = (x + w - 37., fy - GAP - 37.);
                ui.paint(|pm, _| rrect(pm, bx, by, 32., 32., 16., LILAC));
                icon(ui, bx + 16., by + 16., art::DOWN, 2.7, INK, 0.);
                ui.hit(bx, by, 32., 32., "newest");
            }
        }
        if let Some(t) = thread.filter(|t| !t.repliable) {
            let why = if t.why.is_empty() {
                "Replies to this group go from the phone"
            } else {
                &t.why
            };
            ui.label(
                x,
                fy + 3.,
                why,
                Style::new(13., MUT).phase(false).lines(2),
                Some(w),
            );
        } else {
            self.composer(ui, c, x, fy, w);
        }
        ui.y = y + h;
    }

    fn history(&mut self, ui: &mut Ui, c: &Convo, st: &State, room: f32) {
        let w = ui.w;
        let group = crate::imsg::group(&c.thread);
        let body = Style::new(14., FG).phase(false).line(19.).lines(512);
        let limit = (w * 0.83).floor() - 24.;
        let mut bottom = room - 2.;
        let mut shown = vec![];
        // Walk backwards just far enough to fill the clip. Scroll in pixels,
        // independent of the height and wrapping of individual messages.
        for (i, m) in c.messages.iter().enumerate().rev() {
            let (tw, th) = ui.measure(&m.body, body, Some(limit));
            let height = th.max(19.) + 16.;
            let stamp = m.when > 0 && (i == 0 || m.when - c.messages[i - 1].when > 3600);
            bottom -= height;
            // In a group, whose it is: over the first of several.
            let before = i.checked_sub(1).map(|i| &c.messages[i]);
            let named = group && !m.outgoing && (stamp || before.is_none_or(|b| b.outgoing || b.from.key != m.from.key));
            shown.push((m, bottom, tw.min(limit) + 24., height, stamp, named));
            if named {
                bottom -= NAME
            }
            if stamp {
                bottom -= STAMP
            }
            if bottom + self.back <= 0. {
                break;
            }
            if i > 0 {
                bottom -= 7.;
            }
        }
        self.back = self.back.min((2. - bottom).max(0.));
        if shown.is_empty() {
            let msg = if c.loading {
                ""
            } else if c.missing || !c.error.is_empty() {
                "Couldn’t load messages"
            } else {
                "No messages yet"
            };
            let style = Style::new(14., MUT).phase(false);
            let width = ui.measure(msg, style, None).0;
            ui.label((w - width) / 2., room / 2. - 10., msg, style, None);
        }
        for (m, y, bw, bh, dated, named) in shown {
            let y = y + self.back;
            if y + bh < 0. || y - STAMP - NAME > room {
                continue;
            }
            let over = if named { NAME } else { 0. };
            if named {
                label(ui, 4., y - NAME, limit, &m.from.name, 12., crate::messages::robot::tint(&m.from.key), false);
            }
            if dated {
                let s = stamp(m.when, crate::when::now(st));
                let style = Style::new(12., MUT).phase(false);
                let tw = ui.measure(&s, style, None).0;
                ui.label((w - tw) / 2., y - over - STAMP + 3., &s, style, None);
            }
            let x = if m.outgoing { w - bw } else { 0. };
            let tint = if m.outgoing {
                LILAC.a(0.20)
            } else {
                FG.a(0.075)
            };
            ui.paint(|pm, _| rrect(pm, x, y, bw, bh, 12., tint));
            ui.label(x + 12., y + 8., &m.body, body, Some(limit));
        }
    }

    fn composer(&self, ui: &mut Ui, c: &Convo, x: f32, y: f32, w: f32) {
        let ready = !c.sending && !self.draft.trim().is_empty();
        ui.paint(|pm, _| {
            rrect(pm, x, y, w, FIELD, 11., FG.a(0.055));
            rrect_border(
                pm,
                x,
                y,
                w,
                FIELD,
                11.,
                if c.error.is_empty() {
                    LILAC.a(0.35)
                } else {
                    RED.a(0.65)
                },
            );
        });
        ui.hit(x, y, w, FIELD, "draft");
        let style = Style::new(14., FG).phase(false);
        let text_width = w - 66.;
        let mut caret = Some(0.);
        if c.sending {
            label(
                ui,
                x + 14.,
                y + 12.,
                text_width,
                "Sending…",
                14.,
                MUT,
                false,
            );
            caret = None;
        } else if self.draft.is_empty() {
            if c.error.is_empty() {
                label(ui, x + 18., y + 12., text_width, "Message", 14., MUT, false);
            } else {
                label(ui, x + 14., y + 12., text_width, &c.error, 14., RED, false);
                caret = None;
            }
        } else {
            // Shape just the visible tail, including wide glyphs and emoji.
            let mut start = self.draft.char_indices().rev().nth(95).map_or(0, |p| p.0);
            while start < self.draft.len()
                && ui.measure(&self.draft[start..], style, None).0 > text_width
            {
                start += self.draft[start..].chars().next().unwrap().len_utf8();
            }
            caret = Some(
                ui.label(x + 14., y + 12., &self.draft[start..], style, None)
                    .0,
            );
        }
        if let Some(tw) = caret {
            ui.paint(|pm, _| fill(pm, x + 14. + tw, y + 11., 1.5, 20., GOLD));
        }
        let bx = x + w - 36.;
        ui.paint(|pm, _| {
            rrect(
                pm,
                bx,
                y + 6.,
                30.,
                30.,
                15.,
                if ready { GOLD } else { FG.a(0.09) },
            )
        });
        icon(
            ui,
            bx + 15.,
            y + 21.,
            art::UP,
            2.6,
            if ready { INK } else { MUT },
            0.,
        );
        if ready {
            ui.hit(bx - 4., y + 2., 38., 38., "send");
        }
    }

    pub(super) fn reply(&mut self, st: &State) -> Option<Ask> {
        let c = st.phone.convo.as_ref()?;
        let text = self.draft.trim();
        if text.is_empty()
            || c.sending
            || st
                .phone
                .threads
                .iter()
                .any(|t| t.thread == c.thread && !t.repliable)
        {
            return None;
        }
        let reply = Ask::Reply(text.to_string());
        self.draft.clear();
        self.back = 0.;
        Some(reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::Panel;
    use crate::phone::Message;
    use crate::ui::text::Text;
    #[test]
    fn tall_messages_cannot_push_the_composer_out_of_the_chat() {
        let mut state = State::demo();
        let mut text = Text::default();
        let mut phone = Phone::new(&mut state);
        state.phone.threads[0].repliable = true;
        let mut chat = Convo {
            thread: state.phone.threads[0].thread.clone(),
            ..Convo::default()
        };
        chat.messages.push(Message {
            body: "A long message that wraps to several screens. ".repeat(65),
            when: 1000,
            ..Message::default()
        });
        chat.messages.push(Message {
            body: "Is that everything for tomorrow?".into(),
            when: 6000,
            ..Message::default()
        });
        state.phone.convo = Some(chat);
        phone.draft = "Almost!".into();
        for back in [0., 54., 1200., 99999.] {
            phone.back = back;
            let mut pm = Canvas::new(380, 383).unwrap();
            let mut ui = Ui::new(Some(&mut pm), &mut text, 0., 0., 380., None);
            phone.ui(&mut ui, &state);
            assert_eq!(ui.y, 383.);
            let hit = |id: &str| ui.hits.iter().find(|r| r.id == id).unwrap();
            let field = hit("draft");
            assert_eq!((field.y, field.y + field.h), (341., 383.));
            assert!(hit("msgs").y + hit("msgs").h < field.y);
            assert!(hit("back").y + hit("back").h <= hit("msgs").y);
            assert!(hit("send").y + hit("send").h <= 383.);
            if back > 0. {
                assert!(hit("newest").y < field.y);
            }
        }
        state.phone.threads[0].repliable = false;
        assert!(phone.reply(&state).is_none());
        assert_eq!(phone.draft, "Almost!");
    }
}
