// PhonePanel.qml: the iPhone's charge and signal, a call if there is one,
// then what it has been saying. Everything here comes from phone.rs.
use super::kit::{list_row, section, R};
use super::Panel;
use crate::art;
use crate::phone::Ask;
use crate::state::State;
use crate::theme::*;
use crate::ui::dots::{grid, icon_sized, icon_sized_size, meter, text, text_sized, text_sized_w, text_w, Cell, TEXT_H};
use crate::ui::text::Style;
use crate::ui::{rrect, rrect_border, Ui};
use crate::view::{Cx, Out};
use std::time::Instant;

pub struct Phone {
    /// Since when the card has been breathing.
    ringing: Option<Instant>,
}

impl Phone {
    pub fn new(_: &mut State) -> Phone {
        Phone { ringing: None }
    }
}

/// IconButton.qml at any dot size: brighter under the pointer.
fn button(ui: &mut Ui, id: &str, x: f32, y: f32, rows: &'static [&'static str], dot: f32, gap: f32, c: crate::ui::draw::Rgba) {
    let (w, h) = icon_sized_size(rows, dot, gap);
    let hot = ui.hovered(x - 8.0, y - 8.0, w + 16.0, h + 16.0);
    ui.paint(|pm, _| icon_sized(pm, x, y, rows, dot, gap, c, if hot { GLOW + 2.0 } else { GLOW }));
    ui.hit(x - 8.0, y - 8.0, w + 16.0, h + 16.0, id);
}

/// The breath over a ringing card: up to 0.7 and back, 650 ms each way, eased in and out.
fn breath(since: Instant) -> f32 {
    let t = since.elapsed().as_millis() % 1300;
    let p = (t % 650) as f32 / 650.0;
    let e = -((std::f32::consts::PI * p).cos() - 1.0) / 2.0;
    0.7 * if t < 650 { e } else { 1.0 - e }
}

impl Panel for Phone {
    fn ui(&mut self, ui: &mut Ui, st: &State) {
        let p = &st.phone;
        let x = ui.x;
        let ringing = p.ringing();
        if ringing != self.ringing.is_some() {
            self.ringing = ringing.then(Instant::now);
        }

        let mut carrier = vec![];
        if !p.carrier.is_empty() {
            carrier.push(R::Text(p.carrier.chars().take(8).collect(), OVERLAY1, 0.0));
        }
        section(ui, 0.0, "", art::PHONE, TEXT, &carrier);

        // Away: say so and stop.
        if !p.near && !p.wifi {
            let y = ui.next(10.0);
            let cx = x + ((ui.w - text_w("OUT OF REACH")) / 2.0).round();
            ui.paint(|pm, _| text(pm, cx, y, "OUT OF REACH", OVERLAY1, GLOW, 1));
            ui.advance(TEXT_H);
            if !p.reason.is_empty() {
                let y = ui.next(0.0);
                let st = Style::new(12.0, OVERLAY1);
                let (lw, _) = ui.measure(&p.reason, st, None);
                let w = ui.w;
                let h = ui.measure(&p.reason, st.lines(4), Some(w)).1;
                // One line sits centred; a longer reason wraps from the left.
                let lx = if lw <= w { x + ((w - lw) / 2.0).round() } else { x };
                ui.label(lx, y, &p.reason, st.lines(4), Some(w));
                ui.advance(h + 6.0);
            }
        }

        // Charge as a number and a row of dots; signal as five rising bars.
        if p.near {
            let y = ui.next(0.0);
            let big_h: f32 = 8.0 * 6.0 - 2.0;
            let n = if p.battery < 0.0 { "--".to_string() } else { ((p.battery * 100.0 + 0.5).floor() as i32).to_string() };
            let c = if p.battery >= 0.0 && p.battery <= 0.2 { RED } else { GREEN };
            let mc = if p.battery <= 0.2 { RED } else { GREEN };
            let nw = text_sized_w(&n, 4.0, 2.0);
            let mut bars = vec![];
            for r in 0..5 {
                for c in 0..5 {
                    bars.push(if 4 - r > c { Cell::Hole } else if c < p.signal { Cell::Lit(SKY) } else { Cell::Ghost });
                }
            }
            let right = x + ui.w;
            let level = p.battery.max(0.0);
            ui.paint(|pm, _| {
                text_sized(pm, x, y, &n, 4.0, 2.0, c, GLOW, 1);
                meter(pm, x + nw + 14.0, y + ((big_h - 5.0) / 2.0).round(), level, 20, 5.0, 3.0, mc);
                grid(pm, right - 28.0, y + big_h - 28.0, 5, &bars, 4.0, 2.0, GLOW, TEXT.a(0.07));
            });
            ui.advance(big_h);
        }

        // A call: who, and what to do about it. Ringing, the card breathes and
        // offers the handset; once talking, where the sound goes and the hang-up.
        if let Some(call) = p.call() {
            let talking = call.connected;
            let y = ui.next(4.0);
            let (w, h) = (ui.w, 64.0);
            let tint = if ringing { GREEN } else { TEXT };
            let glow = self.ringing.map(breath);
            ui.paint(|pm, _| {
                rrect(pm, x, y, w, h, 10.0, tint.a(if ringing { 0.1 } else { 0.05 }));
                rrect_border(pm, x, y, w, h, 10.0, tint.a(0.25));
                if let Some(o) = glow {
                    rrect_border(pm, x, y, w, h, 10.0, GREEN.a(o));
                }
            });
            // Buttons from the right edge in.
            let mut bx = x + w - 16.0;
            let mut place = |rows: &'static [&'static str], dot: f32, gap: f32| {
                let (bw, bh) = icon_sized_size(rows, dot, gap);
                bx -= bw;
                let at = (bx, y + ((h - bh) / 2.0).round());
                bx -= 18.0;
                at
            };
            let mut buttons = vec![];
            let hang = place(art::HANGUP, 3.0, 1.0);
            buttons.push(("hangup", art::HANGUP, 3.0, 1.0, RED, hang));
            if talking {
                let ph = place(art::PHONE, 2.0, 1.0);
                buttons.push(("there", art::PHONE, 2.0, 1.0, SUBTEXT0, ph));
                let lp = place(art::LAPTOP, 2.0, 1.0);
                buttons.push(("here", art::LAPTOP, 2.0, 1.0, SUBTEXT0, lp));
            }
            if ringing {
                let hs = place(art::HANDSET, 3.0, 1.0);
                buttons.push(("answer", art::HANDSET, 3.0, 1.0, GREEN, hs));
            }
            for (id, rows, d, g, c, (bx, by)) in buttons {
                button(ui, id, bx, by, rows, d, g, c);
            }
            let who = [&call.name, &call.number].into_iter().find(|s| !s.is_empty()).cloned().unwrap_or_else(|| "Unknown caller".into());
            // Dialling out and not yet answered: the name waits, dimmed.
            let dim = if call.outgoing && !call.connected { 0.6 } else { 1.0 };
            let tw = (bx + 18.0 - 18.0 - (x + 14.0)).max(1.0);
            ui.label(x + 14.0, y + (h - 22.0) / 2.0, &who, Style::new(17.0, TEXT.a(dim)), Some(tw));
            ui.advance(h);
        }

        if !p.threads.is_empty() {
            let mut items = vec![];
            if p.unread() > 0 {
                items.push(R::text(p.unread().to_string(), BLUE));
            }
            section(ui, 10.0, "", art::BUBBLE, OVERLAY1, &items);
            for (i, t) in p.threads.iter().enumerate() {
                let (rx, ry, rw, rh) = list_row(ui, &format!("thread{i}"), &t.name, &t.preview, false, true, if t.unread { 6.0 } else { 0.0 });
                // Unread: a blue bead, like the bell's.
                if t.unread {
                    ui.paint(|pm, _| rrect(pm, rx + rw - 11.0 - 6.0, ry + (rh - 6.0) / 2.0, 6.0, 6.0, 2.0, BLUE));
                }
            }
        }

        if !p.alerts.is_empty() {
            section(ui, 10.0, "", art::BELL, OVERLAY1, &[]);
            for (i, a) in p.alerts.iter().enumerate() {
                let (rx, ry, rw, rh) = list_row(ui, "", &a.title, &a.body, false, false, 14.0);
                let (bx, by) = (rx + rw - 11.0 - 14.0, ry + (rh - 14.0) / 2.0);
                let id = format!("dismiss{i}");
                let shown = ui.hovered(rx, ry, rw, rh);
                if shown {
                    ui.icon_button(&id, bx, by, art::CLOSE, OVERLAY1);
                } else {
                    ui.hit(bx - 8.0, by - 8.0, 30.0, 30.0, id);
                }
            }
        }

        if !p.files.is_empty() {
            section(ui, 10.0, "", art::INBOX, OVERLAY1, &[]);
            for (i, f) in p.files.iter().enumerate() {
                list_row(ui, &format!("file{i}"), &f.filename, "", false, true, 0.0);
            }
        }

        let y = ui.footer();
        let (_, sh) = icon_sized_size(art::SHARE, 2.0, 1.0);
        let (ow, oh) = icon_sized_size(art::OPEN, 2.0, 1.0);
        let h = if p.wifi { sh.max(oh) } else { oh };
        if p.wifi {
            ui.icon_button("share", x + 4.0, y + ((h - sh) / 2.0).round(), art::SHARE, SUBTEXT0);
        }
        ui.icon_button("open", x + ui.w - 4.0 - ow, y + ((h - oh) / 2.0).round(), art::OPEN, SUBTEXT0);
        ui.advance(h);
    }

    fn click(&mut self, id: &str, cx: &mut Cx) {
        let p = &cx.st.phone;
        let tether = || Out::Spawn(vec!["tether-gtk".into()]);
        let out = match id {
            "answer" => Some(Out::Phone(Ask::Answer)),
            "hangup" => Some(Out::Phone(Ask::HangUp)),
            "here" => Some(Out::Phone(Ask::Hear(true))),
            "there" => Some(Out::Phone(Ask::Hear(false))),
            "share" => Some(Out::Phone(Ask::ShareClipboard)),
            "open" => Some(tether()),
            _ if id.starts_with("thread") => Some(tether()),
            _ => {
                if let Some(a) = id.strip_prefix("dismiss").and_then(|i| i.parse::<usize>().ok()).and_then(|i| p.alerts.get(i)) {
                    Some(Out::Phone(Ask::Dismiss(a.uid.clone())))
                } else if let Some(f) = id.strip_prefix("file").and_then(|i| i.parse::<usize>().ok()).and_then(|i| p.files.get(i)) {
                    let dir = f.path.rfind('/').map_or(String::new(), |i| f.path[..i].to_string());
                    Some(Out::Spawn(vec!["xdg-open".into(), dir]))
                } else {
                    None
                }
            }
        };
        if let Some(o) = out {
            cx.out.push(o);
        }
    }

    fn animating(&self, _: Instant) -> bool {
        self.ringing.is_some()
    }
}
