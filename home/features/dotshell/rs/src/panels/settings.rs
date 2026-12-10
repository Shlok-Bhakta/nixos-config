// The settings dropdown: everything the bar's right side used to open, in
// one place. Quick toggles along the top, what's playing (when something
// is), then a row of rings, one per page, each showing its level (signal,
// volume, charge, load, the phone's charge, the day's food) and opening its
// page below. The pages are the old dropdowns, unchanged; their ids are
// prefixed here so they can share one card.
use super::{body, bt, music, phone, sound, sys, wifi, Panel};
use crate::art;
use crate::machine::Profile;
use crate::state::State;
use crate::theme::*;
use crate::ui::dots::{icon_sized_size, icon_slots, ring_with};
use crate::ui::draw::Rgba;
use crate::ui::text::Style;
use crate::ui::{rrect, rrect_border, Hit, Ui};
use crate::view::{Cx, Key, Out};
use std::time::Instant;

/// The pages, in tab order, by the names `dotshell msg panel` and the rest
/// of the shell know them.
pub const PAGES: [&str; 7] = ["Wifi", "Bt", "Sound", "Power", "Sys", "Phone", "Body"];

type Parts = Vec<(&'static str, Box<dyn Panel>)>;

/// A page's dropdowns, each under its id prefix. (A page can stack several;
/// Wi-Fi and Bluetooth together outgrew a 1080p screen, so each is one.)
fn build(page: &str, st: &mut State) -> Parts {
    match page {
        "Wifi" => vec![("w", Box::new(wifi::Wifi::new(st)) as Box<dyn Panel>)],
        "Bt" => vec![("b", Box::new(bt::Bt::new(st)))],
        "Sound" => vec![("s", Box::new(sound::Sound::new(st)))],
        "Power" => vec![("p", Box::new(sys::Sys::power(st)))],
        "Sys" => vec![("y", Box::new(sys::Sys::system(st)))],
        "Phone" => vec![("f", Box::new(phone::Phone::new(st)))],
        _ => vec![("d", Box::new(body::Body::new(st)))],
    }
}

pub struct Settings {
    /// Pages built so far (a page is built the first time it shows).
    pages: Vec<(&'static str, Parts)>,
    music: music::Music,
    /// The page drawn last, for animating().
    shown: &'static str,
}

impl Settings {
    pub fn new(st: &mut State, page: &'static str) -> Settings {
        crate::machine::peek_profile(st);
        let mut s = Settings { pages: vec![], music: music::Music::new(st), shown: page };
        s.ensure(page, st);
        s
    }

    fn ensure(&mut self, page: &'static str, st: &mut State) {
        if !self.pages.iter().any(|p| p.0 == page) {
            let parts = build(page, st);
            self.pages.push((page, parts));
        }
    }

    fn parts(&mut self, page: &str) -> Option<&mut Parts> {
        self.pages.iter_mut().find(|p| p.0 == page).map(|p| &mut p.1)
    }

    fn switch(&mut self, page: &str, cx: &mut Cx) {
        let Some(page) = PAGES.iter().copied().find(|p| *p == page) else { return };
        self.ensure(page, cx.st);
        if let Some(o) = cx.st.open.as_mut() {
            o.panel = page.to_string();
        }
        cx.st.page = page.to_string();
        if page == "Phone" {
            cx.out.push(Out::Phone(crate::phone::Ask::Refresh));
        }
    }
}

/// The page showing: the open one.
fn current(st: &State) -> &'static str {
    st.open.as_ref().and_then(|o| PAGES.iter().copied().find(|p| *p == o.panel)).unwrap_or("Wifi")
}

/// Pages worth a tab: the phone's and the body's only when there's data
/// (as their rings on the bar were), or when one is showing anyway.
fn tabs_of(st: &State, cur: &str) -> Vec<&'static str> {
    PAGES
        .iter()
        .copied()
        .filter(|p| match *p {
            "Bt" => st.bar.bt_present || cur == "Bt",
            "Phone" => st.bar.phone.is_some() || cur == "Phone",
            "Body" => (st.bar.plate.is_some() && st.bar.walk.is_some()) || cur == "Body",
            _ => true,
        })
        .collect()
}

/// "s/mute", "drag:s/volume" -> ("s", "mute"), ("s", "drag:volume").
fn unwrap(id: &str) -> Option<(&str, String)> {
    match id.strip_prefix("drag:") {
        Some(rest) => rest.split_once('/').map(|(p, r)| (p, format!("drag:{r}"))),
        None => id.split_once('/').map(|(p, r)| (p, r.to_string())),
    }
}

fn wrap(hits: &mut [Hit], prefix: &str) {
    for h in hits {
        h.id = match h.id.strip_prefix("drag:") {
            Some(rest) => format!("drag:{prefix}/{rest}"),
            None => format!("{prefix}/{}", h.id),
        };
    }
}

/// Runs a part's layout, prefixing the ids it registered.
fn part_ui(ui: &mut Ui, st: &State, prefix: &str, panel: &mut dyn Panel) {
    let start = ui.hits.len();
    panel.ui(ui, st);
    wrap(&mut ui.hits[start..], prefix);
}

// ---- quick toggles --------------------------------------------------------------

struct Tile {
    id: &'static str,
    icon: &'static [&'static str],
    label: String,
    on: bool,
    tint: Rgba,
}

const TILE_H: f32 = 62.0;
const TILE_GAP: f32 = 6.0;

fn tiles_of(st: &State) -> Vec<Tile> {
    let mut out = vec![];
    let n = &st.net;
    // Short fixed names: a network's name doesn't fit 70px (its page has it).
    out.push(Tile { id: "wifi", icon: art::WIFI, label: "Wi-Fi".into(), on: n.wifi_on, tint: BLUE });
    if st.bar.bt_present {
        out.push(Tile { id: "bt", icon: art::BT, label: "Bluetooth".into(), on: st.bt.on || st.bar.bt_on, tint: BLUE });
    }
    out.push(Tile { id: "awake", icon: art::CUP, label: "Awake".into(), on: st.bar.awake, tint: FLAMINGO });
    out.push(Tile { id: "quiet", icon: art::MOON, label: "Quiet".into(), on: st.notifs.quiet, tint: MAUVE });
    let m = &st.machine;
    if m.profiles {
        // Lit off balanced, in the profile's colour.
        let p = m.profile_want.or(m.profile);
        let label = match p {
            Some(Profile::Saver) => "Saver",
            Some(Profile::Balanced) => "Balanced",
            // (Its cap: "Turbo lite" doesn't fit 70px of the monospace UI font.)
            Some(Profile::TurboLite) => "Turbo 2.9",
            Some(Profile::Performance) => "Turbo",
            None => "Profile",
        }
        .to_string();
        out.push(Tile { id: "profile", icon: art::BOLT, label, on: p.map_or(false, |p| p != Profile::Balanced), tint: p.map_or(MAUVE, |p| p.tint()) });
    }
    out
}

fn tiles(ui: &mut Ui, st: &State) {
    let list = tiles_of(st);
    let k = list.len() as f32;
    let y = ui.next(0.0);
    let tw = ((ui.w - TILE_GAP * (k - 1.0)) / k).floor();
    let x0 = (ui.x + (ui.w - (tw * k + TILE_GAP * (k - 1.0))) / 2.0).round();
    for (i, t) in list.iter().enumerate() {
        let x = x0 + i as f32 * (tw + TILE_GAP);
        let hot = ui.hovered(x, y, tw, TILE_H);
        let lit = ui.ease(&format!("hover:tile:{}", t.id), if hot { 1.0 } else { 0.0 }, 90).clamp(0.0, 1.0);
        let on = ui.ease(&format!("tile:{}", t.id), if t.on { 1.0 } else { 0.0 }, 160).clamp(0.0, 1.0);
        let tint = t.tint;
        ui.paint(|pm, _| {
            rrect(pm, x, y, tw, TILE_H, 12.0, TEXT.a(0.05 + 0.03 * lit));
            if on > 0.0 {
                rrect(pm, x, y, tw, TILE_H, 12.0, tint.a(0.16 * on));
                rrect_border(pm, x, y, tw, TILE_H, 12.0, tint.a(0.4 * on));
            }
        });
        // The icon in a 27px box (seven rows of 3px dots), the name under it.
        let (iw, ih) = icon_sized_size(t.icon, 3.0, 1.0);
        let (ix, iy) = ((x + (tw - iw) / 2.0).round(), (y + 9.0 + (27.0 - ih) / 2.0).round());
        let c = if t.on { tint } else { OVERLAY1 };
        let rows = t.icon;
        ui.paint(|pm, _| icon_slots(pm, ix, iy, rows, 3.0, 1.0, c, if t.on { GLOW } else { 0.0 }, &[]));
        let style = Style::new(11.0, if t.on { TEXT } else { SUBTEXT0 }).lines(1);
        let (lw, _) = ui.measure(&t.label, style, Some(tw - 6.0));
        ui.label((x + (tw - lw) / 2.0).round(), y + TILE_H - 9.0 - 15.0, &t.label, style, Some(tw - 6.0));
        ui.hit(x, y, tw, TILE_H, format!("tile:{}", t.id));
    }
    ui.advance(TILE_H);
}

// ---- the ring tabs ----------------------------------------------------------------

const RING: f32 = 42.0;
/// A tab: the ring with its page's name under it.
const WELL_W: f32 = 50.0;
const WELL_H: f32 = 66.0;

fn tab_name(page: &str) -> &'static str {
    match page {
        "Wifi" => "Wi-Fi",
        "Bt" => "Bluetooth",
        "Sound" => "Sound",
        "Power" => "Power",
        "Sys" => "System",
        "Phone" => "Phone",
        _ => "Body",
    }
}

/// A page's ring: level, colour, icon, icon colour.
fn ring_of(st: &State, page: &str) -> (f32, Rgba, &'static [&'static str], Rgba) {
    let b = &st.bar;
    match page {
        "Wifi" => match b.wifi {
            Some(sig) => (sig as f32 / 100.0, if b.vpn { GREEN } else { BLUE }, art::bar::WIFI, TEXT),
            None if b.wired => (1.0, if b.vpn { GREEN } else { BLUE }, art::bar::WIRED, TEXT),
            None => (0.0, BLUE, art::bar::OFFLINE, OFF),
        },
        // Lit by the connected device's charge (headphones), or whole while
        // anything is connected.
        "Bt" => {
            let on = st.bt.on || b.bt_on;
            let dev = st.bt.devices.iter().find(|d| d.connected && d.battery >= 0.0).map(|d| d.battery);
            let level = if !on { 0.0 } else { dev.unwrap_or(if b.bt_connected > 0 || st.bt.connected() > 0 { 1.0 } else { 0.0 }) };
            (level, BLUE, art::bar::BT, if on { TEXT } else { OFF })
        }
        "Sound" => (if b.muted { 0.0 } else { b.volume }, MAUVE, art::bar::SPEAKER, if b.muted { RED } else { TEXT }),
        "Power" => {
            if b.battery >= 0.0 {
                let ic = b.profile.filter(|p| *p != Profile::Balanced).map_or(TEXT, |p| p.tint());
                (b.battery, if b.battery <= 0.2 && !b.charging { RED } else { GREEN }, if b.charging { art::bar::BOLT } else { art::bar::BATTERY }, ic)
            } else {
                (b.brightness.max(0.0), YELLOW, art::bar::SUN, TEXT)
            }
        }
        "Sys" => (st.machine.load, PEACH, art::bar::CPU, TEXT),
        "Phone" => b.phone.map_or((0.0, OVERLAY1, art::bar::PHONE, OFF), |(l, c, ic)| (l, c, art::bar::PHONE, ic)),
        _ => b.plate.map_or((0.0, PEACH, art::bar::FORK, OFF), |(l, c)| (l, c, art::bar::FORK, TEXT)),
    }
}

fn tabs(ui: &mut Ui, st: &State, cur: &str) {
    let list = tabs_of(st, cur);
    let y = ui.next(2.0);
    let slot = ui.w / list.len() as f32;
    for (i, p) in list.iter().enumerate() {
        let cx = ui.x + slot * (i as f32 + 0.5);
        let wx = (cx - WELL_W / 2.0).round();
        let chosen = *p == cur;
        let hot = !chosen && ui.hovered(cx - slot / 2.0, y, slot, WELL_H);
        let lit = ui.ease(&format!("hover:tab:{p}"), if hot { 1.0 } else { 0.0 }, 90).clamp(0.0, 1.0);
        let (level, c, icon, ic) = ring_of(st, p);
        let level = ui.ease(&format!("ring:{p}"), level, 400).clamp(0.0, 1.0);
        ui.paint(|pm, _| {
            if chosen {
                rrect(pm, wx, y, WELL_W, WELL_H, 14.0, c.a(0.12));
                rrect_border(pm, wx, y, WELL_W, WELL_H, 14.0, c.a(0.35));
            } else if lit > 0.0 {
                rrect(pm, wx, y, WELL_W, WELL_H, 14.0, TEXT.a(0.05 * lit));
            }
            let o = ((WELL_W - RING) / 2.0).round();
            ring_with(pm, wx + o, y + o, RING, 16, 4.0, level, c, icon, ic);
        });
        let style = Style::new(11.0, if chosen { TEXT } else { OVERLAY1 }).lines(1);
        let name = tab_name(p);
        let (lw, _) = ui.measure(name, style, Some(slot));
        ui.label((cx - lw / 2.0).round(), y + RING + 7.0, name, style, Some(slot));
        ui.hit(cx - slot / 2.0, y, slot, WELL_H, format!("tab:{p}"));
    }
    ui.advance(WELL_H);
}

impl Panel for Settings {
    fn ui(&mut self, ui: &mut Ui, st: &State) {
        let cur = current(st);
        self.shown = cur;
        tiles(ui, st);
        if st.media.has {
            ui.divider(4.0);
            let start = ui.hits.len();
            self.music.card(ui, st);
            wrap(&mut ui.hits[start..], "m");
        }
        tabs(ui, st, cur);
        ui.divider(2.0);
        if let Some(parts) = self.parts(cur) {
            for (i, (prefix, panel)) in parts.iter_mut().enumerate() {
                if i > 0 {
                    ui.divider(6.0);
                }
                part_ui(ui, st, prefix, panel.as_mut());
            }
        }
    }

    fn click(&mut self, id: &str, cx: &mut Cx) {
        if let Some(t) = id.strip_prefix("tile:") {
            match t {
                "wifi" => cx.out.push(Out::Net(crate::net::Ask::ToggleWifi)),
                "bt" => cx.out.push(Out::Bt(crate::bt::Ask::TogglePower)),
                "awake" => cx.out.push(Out::Bus(crate::dbus::Ask::Awake(!cx.st.bar.awake))),
                "quiet" => cx.st.notifs.quiet = !cx.st.notifs.quiet,
                "profile" => {
                    // On to the next one, round the four.
                    let m = &cx.st.machine;
                    let now = m.profile_want.or(m.profile).unwrap_or(Profile::Balanced);
                    let i = Profile::ALL.iter().position(|p| *p == now).unwrap_or(0);
                    crate::machine::set_profile(cx.st, Profile::ALL[(i + 1) % Profile::ALL.len()]);
                }
                _ => {}
            }
            return;
        }
        if let Some(p) = id.strip_prefix("tab:") {
            return self.switch(p, cx);
        }
        let Some((prefix, rest)) = unwrap(id) else { return };
        if prefix == "m" {
            return self.music.click(&rest, cx);
        }
        let cur = current(cx.st);
        if let Some(parts) = self.parts(cur) {
            if let Some((_, p)) = parts.iter_mut().find(|(q, _)| *q == prefix) {
                p.click(&rest, cx);
            }
        }
    }

    fn scroll(&mut self, id: &str, dir: i32, cx: &mut Cx) {
        // The wheel on a ring turns what it shows, as on the bar it came from.
        match id {
            "tab:Sound" => return cx.out.push(Out::Audio(crate::audio::Ask::Step(dir as f32 * 0.05))),
            "tab:Power" if cx.st.bar.brightness >= 0.0 => {
                let v = cx.st.bar.brightness + dir as f32 * 0.05;
                return crate::machine::set_brightness(cx.st, cx.out, v);
            }
            _ => {}
        }
        let cur = current(cx.st);
        match unwrap(id) {
            Some(("m", rest)) => self.music.scroll(&rest, dir, cx),
            Some((prefix, rest)) => {
                if let Some(parts) = self.parts(cur) {
                    if let Some((_, p)) = parts.iter_mut().find(|(q, _)| *q == prefix) {
                        p.scroll(&rest, dir, cx);
                    }
                }
            }
            // Off any control: the page's own ("" id), as its dropdown got it.
            None if id.is_empty() => {
                if let Some(parts) = self.parts(cur) {
                    for (_, p) in parts.iter_mut() {
                        p.scroll("", dir, cx);
                    }
                }
            }
            None => {}
        }
    }

    fn drag(&mut self, id: &str, frac: f32, cx: &mut Cx) {
        let Some((prefix, rest)) = unwrap(id) else { return };
        if prefix == "m" {
            return self.music.drag(&rest, frac, cx);
        }
        let cur = current(cx.st);
        if let Some(parts) = self.parts(cur) {
            if let Some((_, p)) = parts.iter_mut().find(|(q, _)| *q == prefix) {
                p.drag(&rest, frac, cx);
            }
        }
    }

    fn key(&mut self, k: &Key, cx: &mut Cx) -> bool {
        let cur = current(cx.st);
        let Some(parts) = self.parts(cur) else { return false };
        parts.iter_mut().any(|(_, p)| p.key(k, cx))
    }

    fn paste(&mut self, text: &str, cx: &mut Cx) {
        let cur = current(cx.st);
        if let Some(parts) = self.parts(cur) {
            for (_, p) in parts.iter_mut() {
                p.paste(text, cx);
            }
        }
    }

    fn animating(&self, now: Instant) -> bool {
        self.music.animating(now) || self.pages.iter().find(|p| p.0 == self.shown).map_or(false, |p| p.1.iter().any(|(_, q)| q.animating(now)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip() {
        let mut hits = vec![
            Hit { x: 0.0, y: 0.0, w: 1.0, h: 1.0, id: "mute".into() },
            Hit { x: 0.0, y: 0.0, w: 1.0, h: 1.0, id: "drag:volume".into() },
            Hit { x: 0.0, y: 0.0, w: 1.0, h: 1.0, id: "profile:balanced".into() },
        ];
        wrap(&mut hits, "s");
        assert_eq!(hits[0].id, "s/mute");
        assert_eq!(hits[1].id, "drag:s/volume");
        assert_eq!(unwrap(&hits[0].id), Some(("s", "mute".into())));
        assert_eq!(unwrap(&hits[1].id), Some(("s", "drag:volume".into())));
        assert_eq!(unwrap(&hits[2].id), Some(("s", "profile:balanced".into())));
        assert_eq!(unwrap("tile:wifi"), None);
    }
}
