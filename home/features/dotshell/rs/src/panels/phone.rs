// The Phone page's own: how the phone is reached, a call if there is one,
// what it has been saying, and an open conversation. Everything here comes
// from phone.rs.
mod chat;
use super::kit::{self, press, Row, DIM, FG, GHOST, GOLD, LILAC, MUT, ROW_R};
use super::phase::{icon, label};
use super::settings::Part;
use super::Panel;
use crate::art;
use crate::phone::Ask;
use crate::state::State;
use crate::theme::*;
use crate::ui::dots::{grid, icon_sized_size, meter, text_sized, text_sized_w, Cell};
use crate::ui::text::Style;
use crate::ui::{rrect, rrect_border, Ui};
use crate::view::{Cx, Out};
use std::time::Instant;

pub struct Phone {
    /// Since when the card has been breathing.
    ringing: Option<Instant>,
    /// Showing how the phone is reached instead (the link page).
    linking: bool,
    /// The reply being typed in an open conversation.
    draft: String,
    /// Distance in pixels from the latest message.
    back: f32,
}

impl Phone {
    pub fn new(_: &mut State) -> Phone {
        // (DOTSHELL_SHOT_LINK: --shot draws the link page.)
        Phone { ringing: None, linking: std::env::var_os("DOTSHELL_SHOT_LINK").is_some(), draft: String::new(), back: 0. }
    }

    /// How the phone is reached: the Wi-Fi link's path, the tailnet device to
    /// dial, pairing requests and paired peers, and Bluetooth.
    fn reach(&mut self, ui: &mut Ui, st: &State) {
        let p = &st.phone;
        let r = &p.reach;
        // A way back, then how the phone is reached now, as the same two
        // glyphs the page before shows.
        let y = ui.next(0.0);
        press(ui, "link", ui.x + kit::INSET + 6.0, y + 15.0, art::BACK, 2.6, MUT, false);
        label(ui, ui.x + kit::INSET + 24.0, y + 5.0, 150.0, "Link", 15.0, FG, true);
        links(ui, y + 15.0, p.wifi, p.near, false);
        ui.advance(34.0);

        // The whole thing off, for when the phone isn't wanted: saves the
        // daemon, the Bluetooth chatter and the polling.
        kit::switch(ui, "power", "Phone link", true);

        kit::heading(ui, 12.0, "Tailscale", "");
        if r.tailnet.is_empty() {
            kit::row(ui, &Row { name: "No iPhone on the tailnet", ..Default::default() });
        }
        for (i, t) in r.tailnet.iter().enumerate() {
            // Reachable or not, by its mark.
            kit::row(ui, &Row { id: &format!("ts{i}"), mark: Some(bead(t.online)), name: &t.label, on: t.label == r.chosen, ..Default::default() });
        }

        if !r.pending.is_empty() {
            kit::heading(ui, 12.0, "Wants to pair", "");
            for (i, d) in r.pending.iter().enumerate() {
                kit::row_icon(ui, &Row { id: &format!("accept{i}"), name: &d.name, ..Default::default() }, art::CHECK, GOLD);
            }
        }
        if !r.paired.is_empty() {
            kit::heading(ui, 12.0, "Paired", "");
            for (i, d) in r.paired.iter().enumerate() {
                let (x, y, w, h) = kit::row(ui, &Row { name: &d.name, tail: 26.0, ..Default::default() });
                press(ui, &format!("forget{i}"), x + w - kit::INSET - 7.0, y + h / 2.0, art::CLOSE, 2.6, MUT, true);
            }
        }

        kit::heading(ui, 12.0, "Bluetooth", "");
        if r.bt_bonded {
            let name = if r.bt_name.is_empty() { "Paired" } else { r.bt_name.as_str() };
            kit::row(ui, &Row { mark: Some(bead(p.near)), name, ..Default::default() });
            kit::switch(ui, "audio", "Phone audio on laptop", r.audio_here);
        }
        if let Some((code, _)) = &r.bt_code {
            let (x, y, w, h) = kit::row(ui, &Row { name: &format!("Same code on the phone? {code}"), tail: 60.0, ..Default::default() });
            press(ui, "btno", x + w - kit::INSET - 7.0, y + h / 2.0, art::CLOSE, 2.6, MUT, true);
            press(ui, "btyes", x + w - kit::INSET - 41.0, y + h / 2.0, art::CHECK, 2.6, GOLD, false);
        }
        if !r.bt_step.is_empty() {
            kit::row(ui, &Row { name: &r.bt_step, ..Default::default() });
        }
        if !r.bt_bonded && r.bt_code.is_none() {
            if r.bt_devices.is_empty() {
                kit::row(ui, &Row { id: "btscan", name: "Pair over Bluetooth", ..Default::default() });
            }
            for (i, d) in r.bt_devices.iter().enumerate().take(5) {
                kit::row(ui, &Row { id: &format!("btpair{i}"), name: &d.name, ..Default::default() });
            }
        }
    }
}

/// Reachable, or not: a mark that glows or a faint one.
fn bead(on: bool) -> (crate::ui::draw::Rgba, bool) {
    if on { (GOLD, true) } else { (DIM, false) }
}

/// When a message was sent, for the line over it: "3:04 PM" today,
/// "Yesterday 3:04 PM", the weekday within a week, else the date.
pub(crate) fn stamp(t: i64, now: i64) -> String {
    let m = crate::when::local(t);
    let n = crate::when::local(now);
    let (h, ap) = (if m.hour % 12 == 0 { 12 } else { m.hour % 12 }, if m.hour < 12 { "AM" } else { "PM" });
    let clock = format!("{h}:{:02} {ap}", m.min);
    let days = crate::when::days_between(crate::when::make(m.year, m.month, m.day, 12), crate::when::make(n.year, n.month, n.day, 12));
    const WD: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    const MO: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    match days {
        0 => clock,
        1 => format!("Yesterday {clock}"),
        2..=6 => format!("{} {clock}", WD[m.wday as usize]),
        _ => format!("{} {} {clock}", MO[m.month as usize], m.day),
    }
}

/// The Wi-Fi link and Bluetooth as glyphs at the right of a line centred at
/// `y`: lit when up, faint when not. With `open`, they lead to the link page.
fn links(ui: &mut Ui, y: f32, wifi: bool, near: bool, open: bool) {
    let c = |on: bool| if on { GOLD } else { DIM };
    let mut x = ui.x + ui.w - kit::INSET;
    let from = x - if open { 98.0 } else { 58.0 };
    let (_, k) = if open { kit::hover(ui, "link", from, y - 17.0, x + kit::INSET - from, 34.0) } else { (false, 0.0) };
    if open {
        let (x0, w) = (from, x + kit::INSET - from);
        ui.paint(|pm, _| kit::lit(pm, x0, y - 17.0, w, 34.0, ROW_R, k));
        icon(ui, x - 9.0, y, art::GEAR, 2.6, kit::mix(MUT, FG, k), 0.0);
        ui.hit(x0, y - 17.0, w, 34.0, "link");
        x -= 34.0;
    }
    icon(ui, x - 6.0, y, art::BT, 2.6, c(near), if near { 1.0 } else { 0.0 });
    icon(ui, x - 34.0, y, super::phase::WIFI, 2.2, c(wifi), if wifi { 1.0 } else { 0.0 });
}

/// The breath over a ringing card: up to 0.7 and back, 650 ms each way, eased in and out.
fn breath(since: Instant, now: Instant) -> f32 {
    let t = now.saturating_duration_since(since).as_secs_f32() % 1.3;
    0.35 - 0.35 * (t / 1.3 * std::f32::consts::TAU).cos()
}

impl Phone {
    /// Switched off: the phone, faint, and the switch.
    fn switched_off(&mut self, ui: &mut Ui) {
        let y = ui.next(0.0);
        icon(ui, ui.x + kit::INSET + 8.0, y + 17.0, art::PHONE, 3.4, DIM, 0.0);
        label(ui, ui.x + kit::INSET + 28.0, y + 7.0, 200.0, "Off", 15.0, MUT, false);
        ui.advance(38.0);
        kit::switch(ui, "power", "Phone link", false);
    }

    /// The phone at a glance: battery, a call, alerts, files. (Its messages
    /// are on the page this is the settings of.)
    fn home(&mut self, ui: &mut Ui, st: &State) {
        let p = &st.phone;
        let x = ui.x + kit::INSET;
        let ringing = p.ringing();
        if ringing != self.ringing.is_some() {
            self.ringing = ringing.then_some(ui.now);
        }

        // The phone and its carrier on the left; on the right, how it is
        // linked (Wi-Fi, Bluetooth) and the way to the link page.
        let y = ui.next(0.0);
        icon(ui, x + 8.0, y + 17.0, art::PHONE, 3.4, FG, 1.0);
        label(ui, x + 28.0, y + 7.0, 200.0, &p.carrier, 15.0, FG, false);
        links(ui, y + 17.0, p.wifi, p.near, true);
        ui.advance(38.0);

        // Away: say so and stop.
        if !p.near && !p.wifi {
            let y = ui.next(10.0);
            let st = Style::new(15.0, MUT).center();
            ui.label(x, y, "Out of reach", st, Some(kit::INNER));
            ui.advance(24.0);
            if !p.reason.is_empty() {
                let y = ui.next(0.0);
                let st = Style::new(14.0, MUT).phase(false).lines(4).center();
                let h = ui.label(x, y, &p.reason, st, Some(kit::INNER)).1;
                ui.advance(h + 6.0);
            }
        }

        // A switch to flip on the phone, in its words: that's the fix.
        if !p.hint.is_empty() {
            let y = ui.next(6.0);
            let (bx, w) = (ui.x, ui.w);
            let st = Style::new(14.0, GOLD).phase(false).lines(3);
            let h = ui.measure(&p.hint, st, Some(kit::INNER)).1 + 20.0;
            ui.paint(|pm, _| {
                rrect(pm, bx, y, w, h, ROW_R, GOLD.a(0.07));
                rrect_border(pm, bx, y, w, h, ROW_R, GOLD.a(0.25));
            });
            ui.label(x, y + 10.0, &p.hint, st, Some(kit::INNER));
            ui.advance(h);
        }

        // Charge as a number and a row of dots; signal as five rising bars.
        if p.near {
            let y = ui.next(10.0);
            let n = if p.battery < 0.0 { "--".to_string() } else { format!("{:.0}", p.battery * 100.0) };
            let low = (0.0..=0.2).contains(&p.battery);
            let nw = text_sized_w(&n, 4.0, 2.0);
            let bars: Vec<Cell> = (0..25).map(|i| (4 - i / 5, i % 5)).map(|(up, c)| if up > c { Cell::Hole } else if (c as i32) < p.signal as i32 { Cell::Lit(FG) } else { Cell::Ghost }).collect();
            let level = p.battery.max(0.0);
            ui.paint(|pm, _| {
                text_sized(pm, x, y, &n, 4.0, 2.0, if low { RED } else { FG }, GLOW, 1);
                meter(pm, x + nw + 14.0, y + 21.0, level, 20, 5.0, 3.0, if low { RED } else { LILAC });
                grid(pm, x + kit::INNER - 28.0, y + 18.0, 5, &bars, 4.0, 2.0, GLOW, GHOST);
            });
            ui.advance(54.0);
        }

        // A call: who, and what to do about it. Ringing, the card breathes and
        // offers the handset; once talking, where the sound goes and the hang-up.
        if let Some(call) = p.call() {
            let talking = call.connected;
            let y = ui.next(6.0);
            let (bx, w, h) = (ui.x, ui.w, 64.0);
            let tint = if ringing { GOLD } else { FG };
            let glow = self.ringing.map_or(0.0, |s| breath(s, ui.now));
            ui.paint(|pm, _| {
                rrect(pm, bx, y, w, h, ROW_R, tint.a(0.06));
                rrect_border(pm, bx, y, w, h, ROW_R, tint.a(0.2 + glow));
            });
            // Buttons from the right edge in.
            let mut buttons = vec![("hangup", art::HANGUP, 3.4, RED)];
            if talking {
                buttons.extend([("there", art::PHONE, 2.8, MUT), ("here", art::LAPTOP, 2.8, MUT)]);
            }
            if ringing {
                buttons.push(("answer", art::HANDSET, 3.4, GOLD));
            }
            let mut right = bx + w - 16.0;
            for (id, rows, pitch, c) in buttons {
                let bw = icon_sized_size(rows, pitch * 0.78, pitch * 0.22).0;
                press(ui, id, (right - bw / 2.0).round(), y + h / 2.0, rows, pitch, c, false);
                right -= bw + 22.0;
            }
            let who = [&call.name, &call.number].into_iter().find(|s| !s.is_empty()).map_or("Unknown caller", |s| s.as_str());
            // Dialling out and not yet answered: the name waits, dimmed.
            let c = if call.outgoing && !talking { MUT } else { FG };
            label(ui, x + 3.0, y + 21.0, (right - x - 3.0).max(1.0), who, 17.0, c, true);
            ui.advance(h);
        }

        kit::switch(ui, "mute", "iPhone notifications here", !st.notifs.phoneless);

        if !p.alerts.is_empty() {
            kit::rule(ui);
            for (i, a) in p.alerts.iter().enumerate() {
                let (x, y, w, h) = kit::row(ui, &Row { mark: Some((LILAC, false)), name: &a.title, sub: &a.body, tail: 26.0, ..Default::default() });
                press(ui, &format!("dismiss{i}"), x + w - kit::INSET - 7.0, y + h / 2.0, art::CLOSE, 2.6, MUT, true);
            }
        }

        if !p.files.is_empty() {
            kit::rule(ui);
            for (i, f) in p.files.iter().enumerate() {
                kit::row_icon(ui, &Row { id: &format!("file{i}"), name: &f.filename, ..Default::default() }, art::INBOX, MUT);
            }
        }

        // The phone's screen in a window (dotmirror), whenever it is reachable.
        let mirror = p.near || p.wifi || p.reach.tailnet.iter().any(|t| t.online && t.label == p.reach.chosen);
        if mirror {
            kit::rule(ui);
            kit::row_icon(ui, &Row { id: "mirror", name: "Phone screen", ..Default::default() }, art::PHONE, MUT);
        }
        // Over the Wi-Fi link: hand the phone this computer's clipboard.
        if p.wifi {
            kit::row_icon(ui, &Row { id: "share", name: "Send clipboard to phone", ..Default::default() }, art::CLIP, MUT);
        }
    }
}

/// The conversation open is iMessage's: shown as its own window does. (One
/// the phone link brings has words only.)
fn mac(st: &State) -> bool {
    st.phone.convo.is_some() && (crate::imsg::on() || st.imsg.up)
}

/// Whom a picture dropped on the panel is for, if someone is written to there.
pub fn writes(st: &State) -> Option<String> {
    st.phone.convo.as_ref().filter(|_| mac(st)).map(|c| c.thread.clone())
}

impl Drop for Phone {
    fn drop(&mut self) {
        crate::messages::inset::away();
    }
}

impl Part for Phone {
    fn typing(&self, st: &State) -> bool {
        st.phone.convo.is_some()
    }
}

impl Panel for Phone {
    fn ui(&mut self, ui: &mut Ui, st: &State) {
        if mac(st) {
            let h = ui.pm.as_ref().map_or(super::settings::CHAT_HEIGHT, |pm| pm.height() as f32);
            crate::messages::inset::draw(ui, st, h);
            ui.y += h;
            return;
        }
        if st.phone.convo.is_some() {
            return self.convo(ui, st);
        }
        if st.phone.off {
            self.switched_off(ui);
        } else if self.linking {
            self.reach(ui, st);
        } else {
            self.home(ui, st);
        }
    }

    fn scroll(&mut self, id: &str, dir: i32, _: &mut Cx) {
        if id == "msgs" || id == "newest" {
            // Up goes back in time.
            self.back = (self.back + dir as f32 * 54.).max(0.);
        }
    }

    fn click(&mut self, id: &str, cx: &mut Cx) {
        let p = &cx.st.phone;
        let r = &p.reach;
        let pick = |prefix: &str| id.strip_prefix(prefix).and_then(|i| i.parse::<usize>().ok());
        let out = match id {
            "link" => {
                self.linking = !self.linking;
                if self.linking {
                    Some(Out::Phone(Ask::Refresh))
                } else {
                    None
                }
            }
            "btscan" => Some(Out::Phone(Ask::BtScan)),
            "back" => {
                self.draft.clear();
                Some(Out::Phone(Ask::Open(String::new())))
            }
            // The Messages app: every conversation, or this one, in a window.
            "allchats" | "openapp" => {
                let exe = std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| "dotshell".into());
                let mut cmd = vec![exe, "messages".to_string()];
                if id == "openapp" {
                    if let Some(c) = &p.convo {
                        cmd.push(c.thread.clone());
                    }
                }
                cx.out.push(Out::ClosePanel);
                Some(Out::Spawn(cmd))
            }
            "draft" => None,
            "mute" => {
                cx.out.push(Out::Say(cx.st.notifs.mute_phone().into()));
                None
            }
            "mirror" => {
                // dotmirror takes the cable if there is one, else finds the
                // phone on Wi-Fi; the tailnet address is where to try when
                // Bonjour doesn't see it (away from home).
                let mut cmd = vec!["dotmirror".to_string()];
                if let Some(t) = r.tailnet.iter().find(|t| t.online && t.label == r.chosen) {
                    cmd.extend(["--host".into(), t.ip.clone()]);
                }
                cx.out.extend([Out::ClosePanel, Out::Opening("the phone’s screen".into())]);
                Some(Out::Spawn(cmd))
            }
            "send" => self.reply(cx.st).map(Out::Phone),
            "newest" => {
                self.back = 0.;
                None
            }
            _ if pick("thread").is_some() => {
                self.back = 0.;
                p.threads.get(pick("thread").unwrap()).map(|t| Out::Phone(Ask::Open(t.thread.clone())))
            }
            "audio" => Some(Out::Phone(Ask::PhoneAudio(!r.audio_here))),
            "power" => {
                self.linking = false;
                Some(Out::Phone(Ask::Power(p.off)))
            }
            "btyes" => Some(Out::Phone(Ask::BtConfirm(true))),
            "btno" => Some(Out::Phone(Ask::BtConfirm(false))),
            _ if pick("ts").is_some() => r.tailnet.get(pick("ts").unwrap()).map(|t| Out::Phone(Ask::Choose(if t.label == r.chosen { String::new() } else { t.label.clone() }))),
            _ if pick("accept").is_some() => r.pending.get(pick("accept").unwrap()).map(|d| Out::Phone(Ask::Accept(d.fingerprint.clone()))),
            _ if pick("forget").is_some() => r.paired.get(pick("forget").unwrap()).map(|d| Out::Phone(Ask::Forget(d.fingerprint.clone()))),
            _ if pick("btpair").is_some() => r.bt_devices.get(pick("btpair").unwrap()).map(|d| Out::Phone(Ask::BtPair(d.address.clone()))),
            "answer" => Some(Out::Phone(Ask::Answer)),
            "hangup" => Some(Out::Phone(Ask::HangUp)),
            "here" | "there" => {
                let here = id == "here";
                cx.out.push(Out::Say(if here { "Moving the call here" } else { "Moving the call to the phone" }.into()));
                Some(Out::Phone(Ask::Hear(here)))
            }
            "share" => {
                cx.out.push(Out::Say("Sending the clipboard to the phone".into()));
                Some(Out::Phone(Ask::ShareClipboard))
            }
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

    fn picture(&mut self, data: Vec<u8>, cx: &mut Cx) {
        if mac(cx.st) {
            crate::messages::inset::picture(data, cx);
        }
    }

    fn within(&mut self, ev: &crate::view::Pointer, id: Option<&str>, cx: &mut Cx) -> bool {
        mac(cx.st) && crate::messages::inset::pointer(ev, id, cx)
    }

    fn paste(&mut self, text: &str, cx: &mut Cx) {
        if mac(cx.st) {
            crate::messages::inset::paste(text, cx);
        } else if cx.st.phone.convo.is_some() {
            self.draft.extend(text.chars().filter(|c| !c.is_control()));
        }
    }

    fn key(&mut self, k: &crate::view::Key, cx: &mut Cx) -> bool {
        use crate::view::keys;
        // Typing goes to the reply while a conversation is open.
        if cx.st.phone.convo.is_none() {
            if k.code == keys::ESC && self.linking {
                self.linking = false;
                cx.out.push(Out::Changed);
                return true;
            }
            return false;
        }
        if mac(cx.st) {
            crate::messages::inset::key(k, cx);
            cx.out.push(Out::Changed);
            return true;
        }
        match k.code {
            keys::ESC => {
                self.draft.clear();
                cx.out.push(Out::Phone(Ask::Open(String::new())));
            }
            keys::ENTER | keys::KPENTER => {
                if let Some(ask) = self.reply(cx.st) { cx.out.push(Out::Phone(ask)); }
            }
            keys::BACKSPACE => {
                if k.ctrl {
                    // A word at a time.
                    let t = self.draft.trim_end().len();
                    let cut = self.draft[..t].rfind(' ').map_or(0, |i| i + 1);
                    self.draft.truncate(cut);
                } else {
                    self.draft.pop();
                }
            }
            _ => match k.ch {
                Some(c) if !c.is_control() && !k.ctrl && !k.logo => self.draft.push(c),
                _ => return false,
            },
        }
        cx.out.push(Out::Changed);
        true
    }
}
