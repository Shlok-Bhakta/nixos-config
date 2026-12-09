// MusicPanel.qml: what is playing, where in it (drag to seek), and the
// three transport buttons. The settings dropdown shows it as a two-row card
// (card()); the full layout is ui().
use super::Panel;
use crate::art;
use crate::media::Ask;
use crate::state::State;
use crate::theme::*;
use crate::ui::dots::{icon_sized, icon_sized_size, meter, meter_w, text, text_w, TEXT_H};
use crate::ui::text::Style;
use crate::ui::Ui;
use crate::view::{Cx, Out};

pub struct Music {
    /// The seek meter's width, for turning a drag into a fraction.
    seek_w: f32,
}

impl Music {
    pub fn new(_: &mut State) -> Music {
        Music { seek_w: 1.0 }
    }
}

fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0).floor() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

const SEEK_DOT: f32 = 6.0;
const SEEK_GAP: f32 = 3.0;

impl Music {
    /// The settings dropdown's card: title and artist with the transport on
    /// their right, then the seek meter between elapsed and length. Same ids
    /// as the dropdown.
    pub fn card(&mut self, ui: &mut Ui, st: &State) {
        let m = &st.media;
        let y = ui.next(0.0);
        let (x, w, h) = (ui.x, ui.w, 36.0);
        let play = if m.playing { art::PAUSE } else { art::PLAY };
        let (sw, _) = icon_sized_size(art::PREV, 2.0, 1.0);
        let (pw, _) = icon_sized_size(play, 3.0, 1.0);
        let tw = sw + 22.0 + pw + 22.0 + sw;
        let mut bx = x + w - 6.0 - tw;
        for (id, rows, dot, c) in [("prev", art::PREV, 2.0, SUBTEXT1), ("play", play, 3.0, TEXT), ("next", art::NEXT, 2.0, SUBTEXT1)] {
            let (iw, ih) = icon_sized_size(rows, dot, 1.0);
            let (ix, iy) = (bx, y + ((h - ih) / 2.0).round());
            let hot = ui.hovered(ix - 10.0, iy - 10.0, iw + 20.0, ih + 20.0);
            ui.paint(|pm, _| icon_sized(pm, ix, iy, rows, dot, 1.0, c, if hot { GLOW + 2.0 } else { GLOW }));
            ui.hit(ix - 10.0, iy - 10.0, iw + 20.0, ih + 20.0, id);
            bx += iw + 22.0;
        }
        let room = w - tw - 24.0;
        let title = if m.title.is_empty() { "Nothing playing" } else { m.title.as_str() };
        ui.label(x + 2.0, y, title, Style::new(14.0, TEXT).lines(1), Some(room));
        let by = [m.artist.as_str(), m.album.as_str()].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" · ");
        ui.label(x + 2.0, y + 19.0, &by, Style::new(12.0, SUBTEXT0).lines(1), Some(room));
        ui.advance(h);

        let y = ui.next(-2.0);
        let (l, r) = (clock(m.position), clock(m.length));
        let small = Style::new(11.0, OVERLAY1).lines(1);
        let (lw, _) = ui.measure(&l, small, None);
        let (rw, _) = ui.measure(&r, small, None);
        let track = w - 4.0 - lw - rw - 24.0;
        let (dot, gap) = (4.0, 2.0);
        let total = ((track + gap) / (dot + gap)).floor().max(3.0) as usize;
        let mw = meter_w(total, dot, gap);
        let mx = (x + 2.0 + lw + 12.0 + (track - mw) / 2.0).round();
        let my = y + 5.0;
        let level = if m.length > 0.0 { (m.position / m.length) as f32 } else { 0.0 };
        ui.label(x + 2.0, y, &l, small, None);
        ui.label(x + w - 2.0 - rw, y, &r, small, None);
        ui.paint(|pm, _| meter(pm, mx, my, level, total, dot, gap, GREEN));
        self.seek_w = mw;
        ui.hit(mx - 8.0, my - 8.0, mw + 16.0, dot + 16.0, "drag:seek");
        ui.advance(14.0);
    }
}

impl Panel for Music {
    fn width(&self) -> f32 {
        420.0
    }

    fn ui(&mut self, ui: &mut Ui, st: &State) {
        let m = &st.media;
        let short: String = m.title.chars().take(18).collect();
        ui.section(if short.is_empty() { "NOTHING PLAYING" } else { &short }, &[], TEXT, false);

        let long = if m.title.chars().count() > 18 { m.title.as_str() } else { "" };
        let line = [long, m.artist.as_str(), m.album.as_str()].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" · ");
        if !line.is_empty() {
            let y = ui.next(-4.0);
            let (x, w) = (ui.x + 2.0, ui.w - 2.0);
            ui.label(x, y, &line, Style::new(14.0, SUBTEXT0), Some(w));
            // Qt sizes a Text by the font's ascent plus descent: 16px at 14px.
            ui.advance(16.0);
        }

        // Elapsed, the seek meter in the room between, length.
        let y = ui.next(6.0);
        let (l, r) = (clock(m.position), clock(m.length));
        let (lw, rw) = (text_w(&l), text_w(&r));
        let track = ui.w - lw - rw - 20.0;
        let pitch = SEEK_DOT + SEEK_GAP;
        let total = (((track + SEEK_GAP) / pitch).floor() as usize).clamp(3, 19);
        let mw = meter_w(total, SEEK_DOT, SEEK_GAP);
        let mx = ui.x + lw + 10.0 + (track - mw) / 2.0;
        let my = y + (TEXT_H - SEEK_DOT) / 2.0;
        let level = if m.length > 0.0 { (m.position / m.length) as f32 } else { 0.0 };
        let (x0, right) = (ui.x, ui.x + ui.w);
        ui.paint(|pm, _| {
            text(pm, x0, y, &l, OVERLAY1, GLOW, 1);
            meter(pm, mx, my, level, total, SEEK_DOT, SEEK_GAP, GREEN);
            text(pm, right - rw, y, &r, OVERLAY1, GLOW, 1);
        });
        self.seek_w = mw;
        ui.hit(mx - 8.0, my - 8.0, mw + 16.0, SEEK_DOT + 16.0, "drag:seek");
        ui.advance(TEXT_H);

        // Previous, play/pause, next: centred, 34 apart.
        let y = ui.next(8.0);
        let play = if m.playing { art::PAUSE } else { art::PLAY };
        let (sw, sh) = icon_sized_size(art::PREV, 2.0, 1.0);
        let (pw, ph) = icon_sized_size(play, 3.0, 1.0);
        let h = sh.max(ph);
        let mut x = ui.x + ((ui.w - (sw + 34.0 + pw + 34.0 + sw)) / 2.0).round();
        for (id, rows, dot, c) in [("prev", art::PREV, 2.0, SUBTEXT1), ("play", play, 3.0, TEXT), ("next", art::NEXT, 2.0, SUBTEXT1)] {
            let (w, ih) = icon_sized_size(rows, dot, 1.0);
            let iy = y + (h - ih) / 2.0;
            let ix = x;
            ui.paint(|pm, _| icon_sized(pm, ix, iy, rows, dot, 1.0, c, GLOW));
            ui.hit(ix - 10.0, iy - 10.0, w + 20.0, ih + 20.0, id);
            x += w + 34.0;
        }
        ui.advance(h + 2.0);
    }

    fn click(&mut self, id: &str, cx: &mut Cx) {
        let ask = match id {
            // (The card's buttons share the dropdown's ids.)
            "prev" => Ask::Previous,
            "play" => Ask::Toggle,
            "next" => Ask::Next,
            _ => return,
        };
        cx.out.push(Out::Media(ask));
    }

    fn drag(&mut self, id: &str, frac: f32, cx: &mut Cx) {
        if id != "drag:seek" {
            return;
        }
        // The hit reaches 8px past the dots; a dot counts once its gap is reached.
        let at = frac * (self.seek_w + 16.0) - 8.0;
        let v = ((at + SEEK_GAP) / self.seek_w).clamp(0.0, 1.0) as f64;
        let m = &mut cx.st.media;
        if m.length > 0.0 {
            m.position = v * m.length;
        }
        cx.out.push(Out::Media(Ask::Seek(v)));
    }

    fn scroll(&mut self, id: &str, dir: i32, cx: &mut Cx) {
        let m = &cx.st.media;
        if id == "drag:seek" && m.length > 0.0 {
            let v = (m.position / m.length + dir as f64 * 0.05).clamp(0.0, 1.0);
            cx.out.push(Out::Media(Ask::Seek(v)));
        }
    }
}
