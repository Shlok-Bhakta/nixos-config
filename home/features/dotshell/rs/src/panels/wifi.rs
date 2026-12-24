// The Wi-Fi page's own: every network nearby (a new secured one asks for its
// password right under its row), and in the details the VPNs and the traffic.
use super::kit::{self, Row, FG, GOLD, LILAC, MUT, STEP};
use super::phase::{icon, label};
use super::settings::{order, Part};
use super::Panel;
use crate::art;
use crate::gfx::Canvas;
use crate::join::Secret;
use crate::net::Ask;
use crate::state::State;
use crate::ui::dots::{icon_sized, icon_sized_size};
use crate::ui::flow::{Curve, Glide};
use crate::ui::text::Style;
use crate::ui::{fill, rrect, rrect_border, Ui};
use crate::view::{keys, Cx, Key, Out};
use std::time::{Duration, Instant};
use tiny_skia::{PixmapPaint, Transform};

#[derive(Default)]
pub struct Wifi {
    /// The network whose password is being typed, and what has been typed.
    asking: Option<(String, String)>,
    /// The password lines under their networks: how long what was typed
    /// is, and how far each has opened (or has left to fold).
    lines: Vec<(String, usize, Glide)>,
    /// The networks as shown, and whether someone is on them.
    order: Vec<String>,
    held: bool,
    /// One is being joined.
    joining: bool,
    /// When the last one that would not be joined said so.
    failed: Option<Instant>,
}

/// Both speeds in one unit, megabytes once either is past 100 KB/s.
fn rate(bytes: f64, mega: bool) -> String {
    if mega {
        format!("{:.*} MB/s", if bytes >= 1e7 { 0 } else { 1 }, bytes / 1e6)
    } else {
        format!("{:.0} KB/s", bytes / 1e3)
    }
}

/// The password line: a lock, the typed dots, a caret.
fn password(ui: &mut Ui, x: f32, y: f32, w: f32, typed: usize) {
    let (lw, lh) = icon_sized_size(art::LOCK, 2.0, 1.0);
    ui.paint(|pm, _| {
        rrect(pm, x, y, w, kit::ROW, kit::ROW_R, FG.a(0.06));
        rrect_border(pm, x, y, w, kit::ROW, kit::ROW_R, GOLD.a(0.45));
        icon_sized(pm, x + kit::INSET, y + (kit::ROW - lh) / 2.0, art::LOCK, 2.0, 1.0, MUT, 0.0);
    });
    let tx = x + kit::INSET + 18.0_f32.max(lw + 6.0);
    let dots = "•".repeat(typed.min(32));
    let (s, c) = if typed == 0 { ("Password", MUT) } else { (dots.as_str(), FG) };
    let (tw, _) = ui.label(tx, y + 10.0, s, Style::new(14.0, c).phase(false), Some(w - 60.0));
    let cx = if typed == 0 { tx - 3.0 } else { tx + tw + 2.0 };
    ui.paint(|pm, _| fill(pm, cx, y + 11.0, 1.5, kit::ROW - 22.0, GOLD));
}

impl Part for Wifi {
    fn list(&mut self, ui: &mut Ui, st: &State) {
        let now = ui.now;
        self.joining = st.net.joining.is_some();
        // One that would not have us: its password again, and it says so in
        // red. (Only as it happens, and not over another being typed.)
        let refused = st.net.refused.as_ref().filter(|r| now < r.at + Duration::from_millis(kit::FAIL_MS));
        if let Some(r) = refused.filter(|r| self.failed != Some(r.at)) {
            self.failed = Some(r.at);
            if r.ask && self.asking.is_none() {
                self.asking = Some((r.ssid.clone(), String::new()));
            }
        }
        // The line being typed opens; any other folds.
        for l in self.lines.iter_mut() {
            let typed = self.asking.as_ref().filter(|a| a.0 == l.0).map(|a| a.1.chars().count());
            l.1 = typed.unwrap_or(l.1);
            l.2.toward(if typed.is_some() { 1.0 } else { 0.0 }, now, 160);
        }
        self.lines.retain(|l| l.2.end() > 0.0 || l.2.busy(now));
        if let Some((ssid, typed)) = self.asking.as_ref().filter(|a| self.lines.iter().all(|l| l.0 != a.0)) {
            let mut open = Glide::still(0.0);
            open.go(1.0, now, 0, 160, Curve::Out);
            self.lines.push((ssid.clone(), typed.chars().count(), open));
        }
        let held = self.held || self.asking.is_some();
        for i in order(&mut self.order, st.net.networks.iter().map(|n| n.ssid.as_str()), held) {
            let n = &st.net.networks[i];
            // Being joined: a light goes round where its mark was.
            let joining = st.net.joining.as_ref() == Some(&n.ssid);
            let k = ui.ease(&format!("join:{}", n.ssid), if joining { 1.0 } else { 0.0 }, kit::HOVER_MS).clamp(0.0, 1.0);
            let mark = if n.active { GOLD } else if n.known { FG } else { LILAC };
            let signal = format!("{}%", n.signal);
            let row = Row { id: &format!("net:{}", n.ssid), mark: Some((mark.a(1.0 - k), n.active && k == 0.0)), name: &n.ssid, sub: if n.secure || joining { "" } else { "Open" }, value: if joining { "Connecting…" } else { &signal }, on: n.active, ..Default::default() };
            let (x, y, w, h) = kit::row(ui, &row);
            if k > 0.0 {
                kit::ring(ui, x + kit::INSET + 4.0, y + kit::ROW / 2.0, GOLD, k);
            }
            if let Some(r) = refused.filter(|r| r.ssid == n.ssid) {
                kit::failed(ui, x, y, w, h, r.at);
            }
            for (_, typed, open) in self.lines.iter().filter(|l| l.0 == n.ssid) {
                let (x, y, w, room) = (ui.x, ui.y + ui.spacing, ui.w, (STEP * open.get(now)).round());
                if let Some(mut c) = Canvas::new(w as u32, kit::ROW as u32).filter(|_| ui.pm.is_some()) {
                    let mut sub = Ui::new(Some(&mut c), ui.text, 0.0, 0.0, w, None);
                    password(&mut sub, 0.0, 0.0, w, *typed);
                    ui.paint(|pm, _| pm.draw_canvas_clipped(&c, &PixmapPaint::default(), Transform::from_translate(x, y), [x as i32, y as i32, (x + w) as i32, (y + room) as i32]));
                }
                ui.hit(x, y, w, (room - ui.spacing).max(0.0), "pw");
                ui.advance(room);
            }
        }
    }

    /// (Only where it shows.)
    fn typing(&self, st: &State) -> bool {
        let n = &st.net;
        n.wifi_on && self.asking.as_ref().is_some_and(|a| n.networks.iter().any(|n| n.ssid == a.0))
    }

    fn hold(&mut self, on: bool) {
        self.held = on;
    }

    fn away(&mut self) {
        self.asking = None;
        self.lines.clear();
    }

    fn sight(&self, _: &State) -> Option<(f32, f32)> {
        let (ssid, _) = self.asking.as_ref()?;
        let i = self.order.iter().position(|n| n == ssid)?;
        Some((STEP * i as f32, STEP + kit::ROW))
    }
}

impl Panel for Wifi {
    fn ui(&mut self, ui: &mut Ui, st: &State) {
        let n = &st.net;
        for (i, v) in n.vpns.iter().enumerate() {
            kit::row(ui, &Row { id: &format!("vpn{i}"), name: &v.name, sub: &v.kind, on: v.active, ..Default::default() });
        }
        if !n.vpns.is_empty() {
            kit::rule(ui);
        }
        let mega = n.down.max(n.up) >= 1e5;
        let (x, y) = (ui.x + kit::INSET, ui.next(6.0));
        for (dx, rows, v, c) in [(0.0, art::DOWN, n.down, LILAC), (kit::INNER / 2.0, art::UP, n.up, GOLD)] {
            icon(ui, x + dx + 7.0, y + 11.0, rows, 3.0, c, 1.0);
            label(ui, x + dx + 24.0, y, 140.0, &rate(v, mega), 17.0, FG, true);
        }
        ui.advance(24.0);
    }

    fn click(&mut self, id: &str, cx: &mut Cx) {
        if id == "pw" {
            return;
        }
        self.asking = None;
        let n = &cx.st.net;
        let nth = |s: &str| id.strip_prefix(s).and_then(|i| i.parse::<usize>().ok());
        if id == "wifi" {
            cx.out.push(Out::Net(Ask::ToggleWifi));
        } else if let Some(net) = id.strip_prefix("net:").and_then(|s| n.networks.iter().find(|n| n.ssid == s)) {
            if net.active || n.joining.as_ref() == Some(&net.ssid) {
                return;
            }
            if net.known || !net.secure {
                cx.out.push(Out::Net(Ask::Connect(net.ssid.clone(), None)));
            } else if net.enterprise {
                // More than a password: nmtui asks.
                cx.out.push(Out::Spawn(vec!["ghostty".into(), "-e".into(), "nmtui-connect".into(), net.ssid.clone()]));
            } else {
                self.asking = Some((net.ssid.clone(), String::new()));
            }
        } else if let Some(v) = nth("vpn").and_then(|i| n.vpns.get(i)) {
            cx.out.push(Out::Net(Ask::ToggleVpn(v.name.clone())));
        }
    }

    fn animating(&self, now: Instant) -> bool {
        self.joining || self.lines.iter().any(|l| l.2.busy(now)) || self.failed.is_some_and(|at| now < at + Duration::from_millis(kit::FAIL_MS))
    }

    fn paste(&mut self, text: &str, cx: &mut Cx) {
        let typing = self.typing(cx.st);
        if let Some((_, typed)) = self.asking.as_mut().filter(|_| typing) {
            typed.extend(text.chars().filter(|c| !c.is_control()));
        }
    }

    fn key(&mut self, k: &Key, cx: &mut Cx) -> bool {
        let Some((ssid, typed)) = self.asking.as_mut() else { return false };
        match k.code {
            keys::ESC => self.asking = None,
            keys::ENTER | keys::KPENTER => {
                if !typed.is_empty() {
                    cx.out.push(Out::Net(Ask::Connect(ssid.clone(), Some(Secret(std::mem::take(typed))))));
                    self.asking = None;
                }
            }
            keys::BACKSPACE => {
                if k.ctrl {
                    typed.clear();
                } else {
                    typed.pop();
                }
            }
            _ => match k.ch {
                Some(c) if !c.is_control() && !k.ctrl && !k.logo => typed.push(c),
                // Whatever else a key does here, not while typing.
                _ => return !k.ctrl && !k.logo || matches!(k.code, keys::UP | keys::DOWN | keys::LEFT | keys::RIGHT | keys::TAB),
            },
        }
        cx.out.push(Out::Changed);
        true
    }
}
