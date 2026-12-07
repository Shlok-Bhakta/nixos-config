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
    /// Showing how the phone is reached instead (the link page).
    linking: bool,
    /// The reply being typed in an open conversation.
    draft: String,
    /// How many of the newest messages the conversation is scrolled back past.
    back: usize,
    /// The dropdown's height on its last page, which a conversation keeps.
    height: f32,
    /// Showing every conversation, scrolled `skip` rows down.
    all: bool,
    skip: usize,
}

impl Phone {
    pub fn new(_: &mut State) -> Phone {
        // (DOTSHELL_SHOT_LINK: --shot draws the link page.)
        Phone { ringing: None, linking: std::env::var_os("DOTSHELL_SHOT_LINK").is_some(), draft: String::new(), back: 0, height: 0.0, all: false, skip: 0 }
    }

    /// How the phone is reached: the Wi-Fi link's path, the tailnet device to
    /// dial, pairing requests and paired peers, and Bluetooth.
    fn reach(&mut self, ui: &mut Ui, st: &State) {
        let p = &st.phone;
        let r = &p.reach;
        let x = ui.x;
        // A way back where the title would be, then how the phone is reached
        // now, as the same two glyphs the main page shows.
        let y = ui.next(0.0);
        let (bw, bh) = icon_sized_size(art::BACK, 2.0, 1.0);
        let h = TEXT_H.max(bh);
        button(ui, "link", x + 2.0, y + ((h - bh) / 2.0).round(), art::BACK, 2.0, 1.0, SUBTEXT0);
        ui.paint(|pm, _| text(pm, x + 2.0 + bw + 12.0, y + ((h - TEXT_H) / 2.0).round(), "LINK", TEXT, GLOW, 1));
        links(ui, y, h, p.wifi, p.near, false);
        ui.advance(h);

        // The whole thing off, for when the phone isn't wanted: saves the
        // daemon, the Bluetooth chatter and the polling.
        let (rx, ry, rw, rh) = list_row(ui, "", "Phone link", "", false, false, 34.0);
        ui.toggle("power", rx + rw - 11.0 - 34.0, ry + (rh - 18.0) / 2.0, true, MAUVE);

        section(ui, 10.0, "TAILSCALE", &[], OVERLAY1, &[]);
        if r.tailnet.is_empty() {
            list_row(ui, "", "No iPhone on the tailnet", "", false, false, 0.0);
        }
        for (i, t) in r.tailnet.iter().enumerate() {
            let chosen = t.label == r.chosen;
            let (rx, ry, rw, rh) = list_row(ui, &format!("ts{i}"), &t.label, "", chosen, true, 0.0);
            // Reachable or not, as a bead; the chosen one gets a check beside it.
            let bx = rx + rw - 11.0 - 7.0;
            bead(ui, bx, ry + (rh - 7.0) / 2.0, t.online);
            if chosen {
                let (iw, ih) = icon_sized_size(art::CHECK, 2.0, 1.0);
                ui.paint(|pm, _| icon_sized(pm, bx - 10.0 - iw, ry + (rh - ih) / 2.0, art::CHECK, 2.0, 1.0, GREEN, GLOW));
            }
        }

        if !r.pending.is_empty() {
            section(ui, 10.0, "WANTS TO PAIR", &[], PEACH, &[]);
            for (i, d) in r.pending.iter().enumerate() {
                let (rx, ry, rw, rh) = list_row(ui, &format!("accept{i}"), &d.name, "", false, true, 14.0);
                let (iw, ih) = icon_sized_size(art::CHECK, 2.0, 1.0);
                ui.paint(|pm, _| icon_sized(pm, rx + rw - 11.0 - iw, ry + (rh - ih) / 2.0, art::CHECK, 2.0, 1.0, PEACH, GLOW));
            }
        }
        if !r.paired.is_empty() {
            section(ui, 10.0, "PAIRED", &[], OVERLAY1, &[]);
            for (i, d) in r.paired.iter().enumerate() {
                let (rx, ry, rw, rh) = list_row(ui, "", &d.name, "", false, false, 14.0);
                ui.icon_button(&format!("forget{i}"), rx + rw - 11.0 - 14.0, ry + (rh - 14.0) / 2.0, art::CLOSE, OVERLAY1);
            }
        }

        section(ui, 10.0, "BLUETOOTH", &[], OVERLAY1, &[]);
        if r.bt_bonded {
            let name = if r.bt_name.is_empty() { "Paired" } else { r.bt_name.as_str() };
            let (rx, ry, rw, rh) = list_row(ui, "", name, "", false, false, 7.0);
            bead(ui, rx + rw - 11.0 - 7.0, ry + (rh - 7.0) / 2.0, p.near);
            let (rx, ry, rw, rh) = list_row(ui, "", "Phone audio on laptop", "", false, false, 34.0);
            ui.toggle("audio", rx + rw - 11.0 - 34.0, ry + (rh - 18.0) / 2.0, r.audio_here, MAUVE);
        }
        if let Some((code, _)) = &r.bt_code {
            let (rx, ry, rw, rh) = list_row(ui, "", &format!("Same code on the phone? {code}"), "", true, false, 50.0);
            let by = ry + (rh - 14.0) / 2.0;
            ui.icon_button("btno", rx + rw - 11.0 - 14.0, by, art::CLOSE, RED);
            ui.icon_button("btyes", rx + rw - 11.0 - 14.0 - 28.0, by, art::CHECK, GREEN);
        }
        if !r.bt_step.is_empty() {
            list_row(ui, "", &r.bt_step, "", false, false, 0.0);
        }
        if !r.bt_bonded && r.bt_code.is_none() {
            if r.bt_devices.is_empty() {
                list_row(ui, "btscan", "Pair over Bluetooth", "", false, true, 0.0);
            }
            for (i, d) in r.bt_devices.iter().enumerate().take(5) {
                list_row(ui, &format!("btpair{i}"), &d.name, "", false, true, 0.0);
            }
        }
    }
}

impl Phone {
    /// A conversation: who, the messages as bubbles (newest at the bottom,
    /// the wheel goes back through the rest), and a reply line. It keeps the
    /// height the dropdown had, so opening one doesn't make the panel jump.
    fn convo(&mut self, ui: &mut Ui, st: &State) {
        let p = &st.phone;
        let Some(c) = &p.convo else { return };
        let x = ui.x;
        let w = ui.w;
        let t = p.threads.iter().find(|t| t.thread == c.thread);
        let name = t.map_or(c.thread.as_str(), |t| t.name.as_str());
        let y0 = ui.y;

        let y = ui.next(0.0);
        let (bw, bh) = icon_sized_size(art::BACK, 2.0, 1.0);
        let h = 22.0f32.max(bh);
        button(ui, "back", x + 2.0, y + ((h - bh) / 2.0).round(), art::BACK, 2.0, 1.0, SUBTEXT0);
        ui.label(x + 2.0 + bw + 14.0, y + (h - 20.0) / 2.0, name, Style::new(16.0, TEXT), Some(w - bw - 30.0));
        ui.advance(h);

        // Room for bubbles: what's left of the height the dropdown had, after
        // the header above and the reply line below.
        const FIELD: f32 = 38.0;
        let head = ui.y - y0;
        let room = (self.height - head - 4.0 - 10.0 - FIELD).clamp(260.0, 900.0);
        const BUBBLE: f32 = 280.0;
        const GAP: f32 = 6.0;
        const STAMP: f32 = 22.0;
        let st_body = Style::new(13.0, TEXT).lines(12);
        let n = c.messages.len();
        self.back = self.back.min(n.saturating_sub(1));
        let last = n - self.back.min(n);
        // A time over a bubble when it's the first, or an hour after the one before.
        let stamped = |i: usize| c.messages[i].when > 0 && (i == 0 || c.messages[i].when - c.messages[i - 1].when > 3600);
        let mut shown = vec![];
        let mut used = 0.0;
        for i in (0..last).rev() {
            let m = &c.messages[i];
            let (tw, th) = ui.measure(&m.body, st_body, Some(BUBBLE - 24.0));
            let bh = th + 14.0;
            let extra = if stamped(i) { STAMP } else { 0.0 };
            if used + bh + GAP + extra > room && !shown.is_empty() {
                break;
            }
            used += bh + GAP + extra;
            shown.push((i, tw, bh));
        }
        shown.reverse();
        let older = shown.first().map_or(false, |s| s.0 > 0);
        let top = ui.next(4.0);
        ui.hit(x, top, w, room, "msgs");
        if shown.is_empty() {
            let cy = top + room / 2.0 - 9.0;
            let msg = if p.near { "No messages yet" } else { "Messages come over Bluetooth" };
            let mw = ui.measure(msg, Style::new(13.0, OVERLAY1), None).0;
            ui.label(x + ((w - mw) / 2.0).round(), cy, msg, Style::new(13.0, OVERLAY1), None);
        }
        // Bottom-aligned, like any chat.
        let mut by = top + room - used;
        for (i, tw, bh) in shown {
            let m = &c.messages[i];
            if stamped(i) {
                let s = stamp(m.when, crate::when::now(st));
                let sw = ui.measure(&s, Style::new(11.0, OVERLAY0), None).0;
                ui.label(x + ((w - sw) / 2.0).round(), by + 3.0, &s, Style::new(11.0, OVERLAY0), None);
                by += STAMP;
            }
            let bw = (tw + 24.0).min(BUBBLE);
            let bx = if m.outgoing { x + w - bw } else { x };
            let (bg, edge) = if m.outgoing { (MAUVE.a(0.20), MAUVE.a(0.30)) } else { (TEXT.a(0.06), TEXT.a(0.10)) };
            ui.paint(|pm, _| {
                rrect(pm, bx, by, bw, bh, 12.0, bg);
                rrect_border(pm, bx, by, bw, bh, 12.0, edge);
            });
            ui.label(bx + 12.0, by + 7.0, &m.body, st_body, Some(BUBBLE - 24.0));
            by += bh + GAP;
        }
        // More above: a faint rule says so; scrolled back: a way down.
        if older {
            ui.paint(|pm, _| crate::ui::fill(pm, x + w / 2.0 - 16.0, top, 32.0, 2.0, OVERLAY0.a(0.5)));
        }
        if self.back > 0 {
            let (dw, dh) = (28.0, 20.0);
            let (dx, dy) = (x + w - dw, top + room - dh);
            ui.paint(|pm, _| rrect(pm, dx, dy, dw, dh, 10.0, SURFACE0));
            ui.label(dx + 9.0, dy + 1.0, "↓", Style::new(13.0, TEXT), None);
            ui.hit(dx, dy, dw, dh, "newest");
        }
        ui.advance(room);

        // The reply line (an error shows in it), or why there can't be one.
        let y = ui.next(10.0);
        if t.map_or(true, |t| t.repliable) {
            ui.paint(|pm, _| {
                rrect(pm, x, y, w, FIELD, 10.0, TEXT.a(0.05));
                rrect_border(pm, x, y, w, FIELD, 10.0, if c.error.is_empty() { MAUVE.a(0.35) } else { RED.a(0.5) });
            });
            let ty = y + (FIELD - 18.0) / 2.0 + 1.0;
            let (tw, _) = if c.sending {
                ui.label(x + 12.0, ty, "Sending…", Style::new(14.0, OVERLAY1), None)
            } else if self.draft.is_empty() && !c.error.is_empty() {
                ui.label(x + 12.0, ty, &c.error, Style::new(13.0, RED).lines(1), Some(w - 24.0));
                (0.0, 0.0)
            } else if self.draft.is_empty() {
                ui.label(x + 17.0, ty, "Message", Style::new(14.0, OVERLAY0), None);
                (0.0, 0.0)
            } else {
                // The end of a long draft stays in view.
                let tail: String = { let n = self.draft.chars().count(); self.draft.chars().skip(n.saturating_sub(48)).collect() };
                ui.label(x + 12.0, ty, &tail, Style::new(14.0, TEXT), Some(w - 30.0))
            };
            if !c.sending && (self.draft.len() > 0 || c.error.is_empty()) {
                let cx = x + 12.0 + tw + 1.0;
                ui.paint(|pm, _| crate::ui::fill(pm, cx, y + 10.0, 2.0, FIELD - 20.0, MAUVE));
            }
            ui.hit(x, y, w, FIELD, "draft");
        } else {
            let why = t.map_or("", |t| t.why.as_str());
            let why = if why.is_empty() { "Replies to this group go from the phone" } else { why };
            ui.label(x, y + 2.0, why, Style::new(12.0, OVERLAY1).lines(2), Some(w));
        }
        ui.advance(FIELD);
    }
}

/// When a message was sent, for the line over it: "3:04 PM" today,
/// "Yesterday 3:04 PM", the weekday within a week, else the date.
fn stamp(t: i64, now: i64) -> String {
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

/// The Wi-Fi link and Bluetooth as glyphs at the right of a row: lit when
/// up, faint when not. With `open`, they lead to the link page.
fn links(ui: &mut Ui, y: f32, h: f32, wifi: bool, near: bool, open: bool) {
    let w_on = if wifi { GREEN } else { OVERLAY0.a(0.6) };
    let b_on = if near { BLUE } else { OVERLAY0.a(0.6) };
    let mut items = vec![
        R::Icon(art::WIFI, 2.0, 1.0, w_on, vec![('a', w_on, GLOW), ('b', w_on, GLOW), ('c', w_on, GLOW)]),
        R::Icon(art::BT, 2.0, 1.0, b_on, vec![]),
    ];
    if open {
        items.push(R::Icon(art::GEAR, 2.0, 1.0, SUBTEXT0, vec![]));
    }
    let start = super::kit::right(ui, y, h, 12.0, &items);
    if open {
        let (x1, w) = (start - 8.0, ui.x + ui.w - start + 16.0);
        ui.hit(x1, y - 6.0, w, h + 12.0, "link");
    }
}

/// A round status bead: lit green when reachable, a hollow ring when not.
fn bead(ui: &mut Ui, x: f32, y: f32, on: bool) {
    ui.paint(|pm, _| {
        if on {
            crate::ui::draw::dots(pm, &[(x, y)], 7.0, GREEN, GLOW, 1);
        } else {
            rrect_border(pm, x, y, 7.0, 7.0, 3.5, OVERLAY0);
        }
    });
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

/// Conversations on the main page; the rest are a row away.
const SHOWN: usize = 6;

impl Phone {
    /// Conversations, newest first: `max` of them from `from`, and (with
    /// `more`) a row for the rest.
    fn chats(&mut self, ui: &mut Ui, st: &State, from: usize, max: usize, more: bool) {
        let p = &st.phone;
        if p.threads.is_empty() {
            return;
        }
        let mut items = vec![];
        if p.unread() > 0 {
            items.push(R::text(p.unread().to_string(), BLUE));
        }
        section(ui, 10.0, "", art::BUBBLE, OVERLAY1, &items);
        let from = from.min(p.threads.len().saturating_sub(max));
        for (i, t) in p.threads.iter().enumerate().skip(from).take(max) {
            let (rx, ry, rw, rh) = list_row(ui, &format!("thread{i}"), &t.name, &t.preview, false, true, if t.unread { 6.0 } else { 0.0 });
            // Unread: a blue bead, like the bell's.
            if t.unread {
                ui.paint(|pm, _| rrect(pm, rx + rw - 11.0 - 6.0, ry + (rh - 6.0) / 2.0, 6.0, 6.0, 2.0, BLUE));
            }
        }
        if more && p.threads.len() > max {
            let more = p.threads.len() - max;
            list_row(ui, "allchats", &format!("{more} more conversations"), "", false, true, 0.0);
        }
    }

    /// Every conversation, the wheel going down the list.
    fn all_chats(&mut self, ui: &mut Ui, st: &State) {
        let x = ui.x;
        let y = ui.next(0.0);
        let (bw, bh) = icon_sized_size(art::BACK, 2.0, 1.0);
        let h = TEXT_H.max(bh);
        button(ui, "back", x + 2.0, y + ((h - bh) / 2.0).round(), art::BACK, 2.0, 1.0, SUBTEXT0);
        ui.paint(|pm, _| text(pm, x + 2.0 + bw + 12.0, y + ((h - TEXT_H) / 2.0).round(), "MESSAGES", TEXT, GLOW, 1));
        ui.advance(h);
        // As many rows as the dropdown's height holds.
        let rows = (((self.height - h - 40.0) / 52.0).floor() as usize).clamp(6, 14);
        self.skip = self.skip.min(st.phone.threads.len().saturating_sub(rows));
        self.chats(ui, st, self.skip, rows, false);
    }

    /// Switched off: the phone, faint, and the switch.
    fn switched_off(&mut self, ui: &mut Ui, _st: &State) {
        let x = ui.x;
        let y = ui.next(0.0);
        let (pw, ph) = icon_sized_size(art::PHONE, 3.0, 1.0);
        ui.paint(|pm, _| icon_sized(pm, x, y, art::PHONE, 3.0, 1.0, OVERLAY0, 0.0));
        ui.paint(|pm, _| text(pm, x + pw + 12.0, y + ((ph - TEXT_H) / 2.0).round(), "OFF", OVERLAY1, 0.0, 1));
        ui.advance(ph);
        let (rx, ry, rw, rh) = list_row(ui, "", "Phone link", "", false, false, 34.0);
        ui.toggle("power", rx + rw - 11.0 - 34.0, ry + (rh - 18.0) / 2.0, false, MAUVE);
        // iMessage comes from the Mac, phone or not.
        self.chats(ui, _st, 0, SHOWN, true);
    }

    /// The phone at a glance: battery, a call, messages, alerts, files.
    fn home(&mut self, ui: &mut Ui, st: &State) {
        let p = &st.phone;
        let x = ui.x;
        let ringing = p.ringing();
        if ringing != self.ringing.is_some() {
            self.ringing = ringing.then(Instant::now);
        }

        // The phone and its carrier on the left; on the right, how it is
        // linked (Wi-Fi, Bluetooth) and the way to the link page.
        let y = ui.next(0.0);
        let (pw, ph) = icon_sized_size(art::PHONE, 3.0, 1.0);
        ui.paint(|pm, _| icon_sized(pm, x, y, art::PHONE, 3.0, 1.0, TEXT, GLOW));
        if !p.carrier.is_empty() {
            let c: String = p.carrier.chars().take(10).collect();
            ui.paint(|pm, _| text(pm, x + pw + 12.0, y + ((ph - TEXT_H) / 2.0).round(), &c.to_uppercase(), OVERLAY1, 0.0, 1));
        }
        links(ui, y, ph, p.wifi, p.near, true);
        ui.advance(ph);

        // Away: say so and stop.
        if !p.near && !p.wifi {
            let y = ui.next(10.0);
            let cx = x + ((ui.w - text_w("OUT OF REACH")) / 2.0).round();
            ui.paint(|pm, _| text(pm, cx, y, "OUT OF REACH", OVERLAY1, GLOW, 1));
            ui.advance(TEXT_H);
            if !p.reason.is_empty() {
                let y = ui.next(0.0);
                // Wrapped, each line centred.
                let st = Style::new(12.0, OVERLAY1).lines(4).center();
                let w = ui.w;
                let h = ui.measure(&p.reason, st, Some(w)).1;
                ui.label(x, y, &p.reason, st, Some(w));
                ui.advance(h + 6.0);
            }
        }

        // A switch to flip on the phone, in its words: that's the fix.
        if !p.hint.is_empty() {
            let y = ui.next(0.0);
            let w = ui.w;
            let st = Style::new(12.0, PEACH).lines(3);
            let h = ui.measure(&p.hint, st, Some(w - 24.0)).1 + 16.0;
            ui.paint(|pm, _| {
                rrect(pm, x, y, w, h, 10.0, PEACH.a(0.08));
                rrect_border(pm, x, y, w, h, 10.0, PEACH.a(0.25));
            });
            ui.label(x + 12.0, y + 8.0, &p.hint, st, Some(w - 24.0));
            ui.advance(h);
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

        self.chats(ui, st, 0, SHOWN, true);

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

        // The phone's screen in a window (dotmirror), whenever it is reachable.
        if p.near || p.wifi || p.reach.tailnet.iter().any(|t| t.online && t.label == p.reach.chosen) {
            let (lw, lh) = icon_sized_size(art::PHONE, 2.0, 1.0);
            let (rx, ry, rw, rh) = list_row(ui, "mirror", "Phone screen", "", false, true, lw);
            ui.paint(|pm, _| icon_sized(pm, rx + rw - 11.0 - lw, ry + ((rh - lh) / 2.0).round(), art::PHONE, 2.0, 1.0, SUBTEXT0, GLOW));
        }

        // Over the Wi-Fi link: hand the phone this computer's clipboard.
        if p.wifi {
            let (cw, ch) = icon_sized_size(art::CLIP, 2.0, 1.0);
            let (rx, ry, rw, rh) = list_row(ui, "share", "Send clipboard to phone", "", false, true, cw);
            ui.paint(|pm, _| icon_sized(pm, rx + rw - 11.0 - cw, ry + ((rh - ch) / 2.0).round(), art::CLIP, 2.0, 1.0, SUBTEXT0, GLOW));
        }
    }

}

impl Panel for Phone {
    fn ui(&mut self, ui: &mut Ui, st: &State) {
        if st.phone.convo.is_some() {
            return self.convo(ui, st);
        }
        let y0 = ui.y;
        if self.all {
            // Keeps the height it opened at; not measured.
            return self.all_chats(ui, st);
        }
        if st.phone.off {
            self.switched_off(ui, st);
        } else if self.linking {
            self.reach(ui, st);
        } else {
            self.home(ui, st);
        }
        // A conversation opens at this height.
        self.height = ui.y - y0;
    }

    fn scroll(&mut self, id: &str, dir: i32, _: &mut Cx) {
        if id == "msgs" || id == "newest" {
            // Up goes back in time.
            self.back = if dir > 0 { self.back + 1 } else { self.back.saturating_sub(1) };
        } else if self.all && id.starts_with("thread") {
            self.skip = if dir > 0 { self.skip.saturating_sub(1) } else { self.skip + 1 };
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
                if p.convo.is_some() {
                    Some(Out::Phone(Ask::Open(String::new())))
                } else {
                    self.all = false;
                    None
                }
            }
            "allchats" => {
                self.all = true;
                self.skip = 0;
                None
            }
            "draft" => None,
            "mirror" => {
                // Over the network with the pairing record saved at setup;
                // otherwise dotmirror finds the phone through usbmuxd (USB).
                let mut cmd = vec!["dotmirror".to_string()];
                let pairing = crate::when::state_path("iphone.plist").filter(|p| p.exists());
                if let (Some(pf), Some(t)) = (pairing, r.tailnet.iter().find(|t| t.online && t.label == r.chosen)) {
                    cmd.extend(["--host".into(), t.ip.clone(), "--pairing".into(), pf.to_string_lossy().into_owned()]);
                }
                cx.out.push(Out::ClosePanel);
                Some(Out::Spawn(cmd))
            }
            "newest" => {
                self.back = 0;
                None
            }
            _ if pick("thread").is_some() => {
                self.back = 0;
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
            "here" => Some(Out::Phone(Ask::Hear(true))),
            "there" => Some(Out::Phone(Ask::Hear(false))),
            "share" => Some(Out::Phone(Ask::ShareClipboard)),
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

    fn paste(&mut self, text: &str, cx: &mut Cx) {
        if cx.st.phone.convo.is_some() {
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
        match k.code {
            keys::ESC => {
                self.draft.clear();
                cx.out.push(Out::Phone(Ask::Open(String::new())));
            }
            keys::ENTER | keys::KPENTER => {
                let body = self.draft.trim().to_string();
                if !body.is_empty() && !cx.st.phone.convo.as_ref().map_or(true, |c| c.sending) {
                    self.draft.clear();
                    cx.out.push(Out::Phone(Ask::Reply(body)));
                }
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
