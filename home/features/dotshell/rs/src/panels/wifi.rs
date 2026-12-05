// WifiPanel.qml: the radio, nearby networks, VPNs, and traffic while open.
// A new secured network asks for its password right under its row (Net.qml
// opened nmtui in a terminal for this).
use super::Panel;
use crate::art;
use crate::net::Ask;
use crate::state::State;
use crate::theme::*;
use crate::ui::dots::{icon_sized, icon_sized_size, meter, meter_w, text, text_w, TEXT_H};
use crate::ui::text::Style;
use crate::ui::{rrect, rrect_border, Ui};
use crate::view::{keys, Cx, Key, Out};

pub struct Wifi {
    /// The SSID whose password is being typed, and what has been typed.
    asking: Option<(String, String)>,
}

impl Wifi {
    pub fn new(_: &mut State) -> Wifi {
        Wifi { asking: None }
    }
}

/// Both speeds in one unit, megabytes once either is past 100 KB/s.
fn rate(bytes: f64, mega: bool) -> String {
    if mega {
        format!("{:.*}", if bytes >= 1e7 { 0 } else { 1 }, bytes / 1e6)
    } else {
        (bytes / 1e3).round().to_string()
    }
}

/// ListRow's trailing row: items laid right to left, 12 apart, centred.
pub(super) struct Trail {
    x: f32,
    y: f32,
    h: f32,
}

impl Trail {
    pub(super) fn new(row: (f32, f32, f32, f32)) -> Trail {
        Trail { x: row.0 + row.2 - 11.0 + 12.0, y: row.1, h: row.3 }
    }
    /// Takes room for a w x h item; returns its top-left.
    pub(super) fn take(&mut self, w: f32, h: f32) -> (f32, f32) {
        self.x -= 12.0 + w;
        (self.x, self.y + (self.h - h) / 2.0)
    }
}

pub(super) fn check(ui: &mut Ui, t: &mut Trail) {
    let (w, h) = icon_sized_size(art::CHECK, 2.0, 1.0);
    let (x, y) = t.take(w, h);
    ui.paint(|pm, _| icon_sized(pm, x, y, art::CHECK, 2.0, 1.0, GREEN, GLOW));
}

pub(super) fn small_meter(ui: &mut Ui, t: &mut Trail, level: f32, c: crate::ui::draw::Rgba) {
    let (x, y) = t.take(meter_w(5, 5.0, 2.0), 5.0);
    ui.paint(|pm, _| meter(pm, x, y, level, 5, 5.0, 2.0, c));
}

/// A centred dot note where a list would be.
pub(super) fn empty(ui: &mut Ui, s: &str) {
    let y = ui.next(10.0);
    let x = (ui.x + (ui.w - text_w(s)) / 2.0).round();
    let s = s.to_string();
    ui.paint(|pm, _| text(pm, x, y, &s, OVERLAY1, GLOW, 1));
    ui.advance(TEXT_H + 6.0);
}

impl Wifi {
    /// The password line: a lock, the typed dots, a caret.
    fn password(&self, ui: &mut Ui, typed: &str) {
        let y = ui.next(0.0);
        let (x, w, h) = (ui.x, ui.w, 36.0);
        ui.paint(|pm, _| {
            rrect(pm, x, y, w, h, 8.0, TEXT.a(0.05));
            rrect_border(pm, x, y, w, h, 8.0, MAUVE.a(0.4));
        });
        let (lw, lh) = icon_sized_size(art::LOCK, 2.0, 1.0);
        ui.paint(|pm, _| icon_sized(pm, x + 11.0, y + (h - lh) / 2.0, art::LOCK, 2.0, 1.0, OVERLAY1, 0.0));
        let tx = x + 11.0 + lw + 10.0;
        let ty = y + (h - 18.0) / 2.0 + 1.0;
        let (tw, _) = if typed.is_empty() {
            ui.label(tx, ty, "Password", Style::new(14.0, OVERLAY1), None);
            (0.0, 0.0)
        } else {
            let dots: String = "•".repeat(typed.chars().count().min(32));
            ui.label(tx, ty, &dots, Style::new(14.0, TEXT), Some(w - lw - 40.0))
        };
        let cx = tx + tw + 1.0;
        ui.paint(|pm, _| crate::ui::fill(pm, cx, y + 10.0, 2.0, h - 20.0, MAUVE));
        ui.hit(x, y, w, h, "pw");
        ui.advance(h);
    }
}

impl Panel for Wifi {
    fn width(&self) -> f32 {
        400.0
    }

    fn ui(&mut self, ui: &mut Ui, st: &State) {
        let n = &st.net;
        let right = ui.x + ui.w;
        let (y, h) = ui.section("", art::WIFI, TEXT, false);
        ui.toggle("wifi", right - 34.0, y + (h - 18.0) / 2.0, n.wifi_on, MAUVE);
        if n.wifi_on {
            for (i, net) in n.networks.iter().enumerate() {
                let row = ui.row(&format!("net{i}"), &net.ssid, "", net.active, true);
                let mut t = Trail::new(row);
                small_meter(ui, &mut t, net.signal as f32 / 100.0, MAUVE);
                let (bx, by) = t.take(14.0, 14.0);
                if net.secure {
                    let (lw, lh) = icon_sized_size(art::LOCK, 2.0, 1.0);
                    ui.paint(|pm, _| icon_sized(pm, bx + (14.0 - lw) / 2.0, by + (14.0 - lh) / 2.0, art::LOCK, 2.0, 1.0, OVERLAY1, 0.0));
                }
                if net.active {
                    check(ui, &mut t);
                }
                if let Some((ssid, typed)) = &self.asking {
                    if *ssid == net.ssid {
                        let typed = typed.clone();
                        self.password(ui, &typed);
                    }
                }
            }
            if n.networks.is_empty() {
                empty(ui, if n.wired { "WIRED" } else { "NO NETWORKS" });
            }
        }
        if !n.vpns.is_empty() {
            ui.divider(4.0);
            ui.section("", art::SHIELD, if n.vpn_on { GREEN } else { TEXT }, false);
            for (i, v) in n.vpns.iter().enumerate() {
                let row = ui.row(&format!("vpn{i}"), &v.name, &v.kind, v.active, true);
                if v.active {
                    check(ui, &mut Trail::new(row));
                }
            }
        }

        let mega = n.down.max(n.up) >= 1e5;
        let (down, up) = (rate(n.down, mega), rate(n.up, mega));
        let unit = if mega { "MB/S" } else { "KB/S" };
        let y = ui.footer();
        let x = ui.x + 4.0;
        let (iw, ih) = icon_sized_size(art::DOWN, 2.0, 1.0);
        let iy = y + (TEXT_H - ih) / 2.0;
        let right = ui.x + ui.w - 4.0;
        ui.paint(|pm, _| {
            icon_sized(pm, x, iy, art::DOWN, 2.0, 1.0, SKY, GLOW);
            let x = x + iw + 10.0;
            text(pm, x, y, &down, SKY, GLOW, 1);
            let x = x + text_w(&down) + 10.0 + 6.0 + 10.0;
            icon_sized(pm, x, iy, art::UP, 2.0, 1.0, PEACH, GLOW);
            text(pm, x + iw + 10.0, y, &up, PEACH, GLOW, 1);
            text(pm, right - text_w(unit), y, unit, OVERLAY1, GLOW, 1);
        });
        ui.advance(TEXT_H);
    }

    fn click(&mut self, id: &str, cx: &mut Cx) {
        if id == "pw" {
            return;
        }
        self.asking = None;
        let n = &cx.st.net;
        if id == "wifi" {
            cx.out.push(Out::Net(Ask::ToggleWifi));
        } else if let Some(net) = id.strip_prefix("net").and_then(|i| i.parse::<usize>().ok()).and_then(|i| n.networks.get(i)) {
            if net.active {
                return;
            }
            if net.known || !net.secure {
                cx.out.push(Out::Net(Ask::Connect(net.ssid.clone(), None)));
            } else if net.enterprise {
                // More than a password: nmtui asks, as Net.qml did for every new network.
                cx.out.push(Out::Spawn(vec!["ghostty".into(), "-e".into(), "nmtui-connect".into(), net.ssid.clone()]));
            } else {
                self.asking = Some((net.ssid.clone(), String::new()));
            }
        } else if let Some(v) = id.strip_prefix("vpn").and_then(|i| i.parse::<usize>().ok()).and_then(|i| n.vpns.get(i)) {
            cx.out.push(Out::Net(Ask::ToggleVpn(v.name.clone())));
        }
    }

    fn paste(&mut self, text: &str, _cx: &mut Cx) {
        if let Some((_, typed)) = self.asking.as_mut() {
            typed.extend(text.chars().filter(|c| !c.is_control()));
        }
    }

    fn key(&mut self, k: &Key, cx: &mut Cx) -> bool {
        let Some((ssid, typed)) = self.asking.as_mut() else { return false };
        match k.code {
            keys::ESC => self.asking = None,
            keys::ENTER | keys::KPENTER => {
                if !typed.is_empty() {
                    cx.out.push(Out::Net(Ask::Connect(ssid.clone(), Some(std::mem::take(typed)))));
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
                _ => return false,
            },
        }
        cx.out.push(Out::Changed);
        true
    }
}
