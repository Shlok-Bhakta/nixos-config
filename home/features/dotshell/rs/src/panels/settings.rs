use super::phase::*;
use super::{body, bt, phone, sound, sys, wifi, Panel};
use crate::art;
use crate::machine::Profile;
use crate::state::State;
use crate::theme::*;
use crate::ui::dots::{text_sized, text_sized_w};
use crate::ui::draw::Rgba;
use super::glyph::{self, Frame};
use crate::gfx::Canvas;
use tiny_skia::{PixmapPaint, Transform};

use crate::ui::{fill, rrect, Hit, Ui};
use crate::view::{Cx, Key, Out};
use std::time::Instant;

/// The pages, in tab order, by the names `dotshell msg panel` and the rest
/// of the shell know them.
pub const PAGES: [&str; 8] = [
    "Light", "Sound", "Wifi", "Bt", "Power", "Sys", "Phone", "Body",
];

type Parts = Vec<(&'static str, Box<dyn Panel>)>;

/// A page's dropdowns, each under its id prefix. (A page can stack several;
/// Wi-Fi and Bluetooth together outgrew a 1080p screen, so each is one.)
fn build(page: &str, st: &mut State) -> Parts {
    match page {
        "Light" => vec![],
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
    details: bool,
    offset: f32,
    limit: f32,
    opened: Instant,
    grab: Option<(f32, f32, f32, bool)>,

    /// The page drawn last, for animating().
    shown: &'static str,

    /// The first frame drawn: the matrix boots, numbers count up and the
    /// rows come in from here.
    boot: Option<Instant>,
    /// The page the matrix shows, and the turn to it: when, and the matrix
    /// as it was the moment it began.
    page_now: &'static str,
    turn: Option<(&'static str, Instant, Frame)>,
    /// The matrix as last drawn.
    last: Frame,
    /// Values on their way to where the state says (levels, loads).
    eased: Vec<(&'static str, f32)>,
    loads: Vec<f32>,
    tick: Option<Instant>,
    /// The overview shows: breathe.
    live_on: bool,
}

impl Settings {
    pub fn new(st: &mut State, page: &'static str) -> Settings {
        crate::machine::peek_profile(st);
        let mut s = Settings {
            pages: vec![],
            details: false,
            offset: 0.,
            limit: 0.,
            opened: Instant::now(),
            grab: None,
            shown: page,
            boot: None,
            page_now: "",
            turn: None,
            last: Frame::default(),
            eased: vec![],
            loads: vec![],
            tick: None,
            live_on: false,
        };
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
        self.pages
            .iter_mut()
            .find(|p| p.0 == page)
            .map(|p| &mut p.1)
    }

    fn switch(&mut self, page: &str, cx: &mut Cx) {
        let Some(page) = PAGES.iter().copied().find(|p| *p == page) else {
            return;
        };
        if page == current(cx.st) && page != "Light" {
            self.details = !self.details;
            self.offset = 0.;
            return;
        }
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
    st.open
        .as_ref()
        .and_then(|o| PAGES.iter().copied().find(|p| *p == o.panel))
        .unwrap_or("Light")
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

const W: f32 = 680.;
/// The column's height, the same on every page (the music card is under it).
const H: f32 = 600.;
/// The glyph matrix's centre in the left column, and the dial around it.
const MX: f32 = 190.;
const MY: f32 = 224.;
const RIM: f32 = 158.;
/// A dial's big number: its top row clear of the matrix's last row (a
/// sun's longest ray, the outer volume ring), 13 dots below the centre.
const NUM_Y: f32 = MY + 140.;
/// The opening: the matrix boots, the rows come in, numbers count up.
const BOOT_MS: f32 = 460.;
const REVEAL_MS: f32 = 560.;
const COUNT_MS: f32 = 700.;
/// A page turn: the matrix dissolves into the next toy.
const TURN_MS: f32 = 440.;
/// Where the rows under the matrix start.
const LIST_Y: f32 = 382.;
pub(super) const CHAT_HEIGHT: f32 = H - 16. - 13.;
const ICON: &[&str] = &["###", "#.#", "#.#", "#.#", "###"];
fn time_left(s: &State) -> String {
    let m = (s.machine.battery_time / 60.).round() as i32;
    if s.bar.battery < 0. {
        "AC power".into()
    } else if m > 0 {
        format!(
            "{}h {:02}m {}",
            m / 60,
            m % 60,
            if s.bar.charging { "to full" } else { "left" }
        )
    } else if s.bar.charging {
        "Charging".into()
    } else if s.bar.battery >= 0.99 {
        "Full".into()
    } else {
        "On battery".into()
    }
}
fn active_device(s: &State) -> Option<&crate::bt::Device> {
    s.bt.devices.iter().find(|d| d.connected)
}
fn phone_label(s: &State) -> String {
    let p = &s.phone;
    if p.ringing() {
        "Incoming call"
    } else if p.call().is_some() {
        "In call"
    } else if s.imsg.up {
        "BlueBubbles"
    } else if p.off {
        "Link off"
    } else if p.near || p.wifi {
        "Connected"
    } else {
        "Phone link"
    }
    .into()
}
fn rack(ui: &mut Ui, s: &State, cur: &str, x: f32, y: f32) {
    let b = &s.bar;
    let wifi = s.net.networks.iter().find(|n| n.active);
    let dev = active_device(s);
    let pct = |v: f32| {
        if v >= 0. {
            format!("{}%", (v * 100.).round() as i32)
        } else {
            "—".into()
        }
    };
    let temp = if s.machine.temp >= 0. {
        format!("CPU · {:.0}°C", s.machine.temp)
    } else {
        "CPU".into()
    };
    let a = s.phone.unread();
    let modes = [
        ("Brightness", SUN, 3.1, String::new(), pct(b.brightness)),
        (
            "Volume",
            if b.muted { MUTE } else { AUDIO },
            2.68,
            String::new(),
            if b.muted {
                "Muted".into()
            } else {
                pct(b.volume)
            },
        ),
        (
            "Wi-Fi",
            WIFI,
            2.9,
            wifi.map(|n| n.ssid.clone()).unwrap_or_else(|| {
                if !s.net.wifi_on {
                    "Off"
                } else {
                    "Not connected"
                }
                .into()
            }),
            String::new(),
        ),
        (
            "Bluetooth",
            BT,
            2.6,
            dev.map(|d| d.name.clone())
                .unwrap_or_else(|| if s.bt.on { "Not connected" } else { "Off" }.into()),
            dev.filter(|d| d.battery >= 0.)
                .map(|d| pct(d.battery))
                .unwrap_or_default(),
        ),
        ("Battery", ICON, 3., time_left(s), pct(b.battery)),
        ("System", art::bar::CPU, 4., temp, pct(s.machine.load)),
        (
            "Phone",
            art::PHONE,
            3.45,
            phone_label(s),
            if a > 0 {
                format!("{a} new")
            } else if s.phone.battery >= 0. && s.phone.present {
                pct(s.phone.battery)
            } else {
                String::new()
            },
        ),
        (
            "Body",
            HEART,
            3.4,
            String::new(),
            b.walk.map(pct).unwrap_or_default(),
        ),
    ];
    let step = (H - 12.) / 8.;
    ui.paint(|pm, _| fill(pm, x + 5., y + 6. + step / 2., 1., step * 7., DIM));
    for (i, (name, ic, pitch, sub, value)) in modes.into_iter().enumerate() {
        let page = PAGES[i];
        let top = y + 6. + step * i as f32;
        let cy = top + step * 0.5;
        let on = page == cur;
        let (hot, k) = hover(ui, page, x - 7., top, 249., step);
        let c = if on { GOLD } else { mix(FG, LILAC, k) };
        ui.paint(|pm, _| {
            if k > 0.01 {
                rrect(pm, x + 15., top + 1., 227., step - 2., 7., FG.a(0.055 * k))
            }
            crate::ui::draw::dots(pm, &[(x - 2., cy - 7.5)], 15., Rgba::hex(0x12111c), 0., 0);
            if on {
                crate::ui::rrect_border(pm, x - 2., cy - 7.5, 15., 15., 7.5, GOLD.a(0.5))
            }
            crate::ui::draw::dots(
                pm,
                &[(x + 2., cy - 3.5)],
                7.,
                if on || hot { c } else { SURFACE2 },
                if on { 3. } else { 0. },
                1,
            );
        });
        if page == "Power" && b.battery >= 0. {
            ui.paint(|pm, _| {
                crate::bar::battery(
                    pm,
                    x + 23.,
                    cy - 10.,
                    (100. * b.battery).round() as u32,
                    b.charging,
                    if b.battery < 0.2 && !b.charging {
                        RED
                    } else {
                        c
                    },
                )
            });
        } else {
            icon(
                ui,
                x + 38.,
                cy,
                if page == "Power" { art::BOLT } else { ic },
                pitch,
                c,
                if on { 1.65 } else { 0. },
            )
        }
        label(
            ui,
            x + 64.,
            cy - if sub.is_empty() { 10. } else { 19. },
            122.,
            name,
            16.,
            c,
            true,
        );
        let small = if on { GOLD } else { MUT };
        if !sub.is_empty() {
            label(
                ui,
                x + 64.,
                cy + 1.,
                if value.is_empty() && page != "Wifi" {
                    176.
                } else {
                    120.
                },
                &sub,
                14.,
                MUT,
                false,
            )
        }
        if page == "Wifi" {
            if let Some(net) = wifi {
                for k in 0..5 {
                    let lit = k * 20 < net.signal;
                    ui.paint(|pm, _| {
                        crate::ui::draw::dots(
                            pm,
                            &[(x + 198. + k as f32 * 9., cy - 2.5)],
                            5.,
                            if lit { small } else { DIM },
                            0.,
                            0,
                        )
                    })
                }
            }
        } else {
            right(ui, x + 238., cy - 9., &value, small)
        }
        ui.hit(x - 7., top, 249., step, format!("tab:{page}"));
    }
}
fn number(ui: &mut Ui, x: f32, y: f32, v: f32, alpha: f32) {
    if alpha <= 0.01 {
        return;
    }
    let txt = format!("{:.0}", v * 100.);
    let tw = text_sized_w(&txt, 4.5, 1.35);
    let left = x - (tw + 22.) / 2.;
    ui.paint(|pm, _| text_sized(pm, left, y, &txt, 4.5, 1.35, FG.a(alpha), 1.3, 1));
    label(ui, left + tw + 5., y + 18., 24., "%", 18., MUT.a(alpha), false);
}
/// Under the pointer, and how far its hover has eased in (about 120 ms).
fn hover(ui: &mut Ui, id: &str, x: f32, y: f32, w: f32, h: f32) -> (bool, f32) {
    let hot = ui.hovered(x, y, w, h);
    let k = ui.ease(&format!("hover:{id}"), if hot { 1. } else { 0. }, 120);
    (hot, k.clamp(0., 1.))
}
fn control(ui: &mut Ui, x: f32, y: f32, w: f32, text: &str, id: &str, on: bool) {
    let (_, k) = hover(ui, id, x, y, w, 34.);
    let c = if on { GOLD } else { mix(MUT, FG, k) };
    ui.paint(|pm, _| {
        rrect(pm, x, y, w, 34., 7., c.a(0.06 + 0.1 * k));
        if on {
            crate::ui::rrect_border(pm, x, y, w, 34., 7., c.a(0.45))
        }
    });
    ui.label(
        x,
        y + 8.,
        text,
        crate::ui::text::Style::new(14., c).phase(on).center(),
        Some(w),
    );
    ui.hit(x, y, w, 34., id);
}
/// The music card's still part: what plays, the buttons.
fn deck(ui: &mut Ui, s: &State, x: f32, y: f32) {
    let m = &s.media;
    let title = if !m.has {
        "Nothing playing"
    } else if m.title.is_empty() {
        &m.app
    } else {
        &m.title
    };
    label(ui, x + 49., y + 19., 178., title, 16., FG, true);
    label(
        ui,
        x + 49.,
        y + 41.,
        178.,
        if !m.has {
            "Audio settings"
        } else if m.artist.is_empty() {
            &m.app
        } else {
            &m.artist
        },
        14.,
        MUT,
        false,
    );
    ui.hit(x - 12., y + 4., 237., 70., "outputs");
    if m.length > 0. {
        ui.hit(x + 235., y + 11., 260., 56., "drag:seek");
    }
    for (i, (ic, id)) in [
        (art::PREV, "prev"),
        (if m.playing { art::PAUSE } else { art::PLAY }, "play"),
        (art::NEXT, "next"),
    ]
    .into_iter()
    .enumerate()
    {
        let cx = x + 530. + i as f32 * 43.;
        let active = ui.hovered(cx - 19., y + 20., 38., 40.);
        if i == 1 {
            ui.paint(|pm, _| {
                rrect(
                    pm,
                    cx - 19.,
                    y + 21.,
                    38.,
                    38.,
                    19.,
                    if active {
                        GOLD
                    } else if m.has {
                        FG
                    } else {
                        DIM
                    },
                )
            })
        }
        icon(
            ui,
            cx,
            y + 40.,
            ic,
            if i == 1 { 2.7 } else { 3. },
            if i == 1 {
                INK
            } else if active {
                GOLD
            } else if m.has {
                FG
            } else {
                DIM
            },
            0.,
        );
        if m.has {
            ui.hit(cx - 19., y + 20., 38., 40., id)
        }
    }
}

/// The music card's moving part: the disc and the level line, which roll
/// while something plays, and the playhead.
fn deck_live(pm: &mut Canvas, s: &State, x: f32, y: f32, t: f32, breath: f32) {
    let m = &s.media;
    let mut cloud = Vec::new();
    // The disc turns while it plays.
    let spin = if m.playing { t * 0.9 } else { 0. };
    for k in 0..6 {
        let n = 7 + k * 6;
        for i in 0..n {
            let a = 2. * std::f32::consts::PI * i as f32 / n as f32 + spin * (1. - k as f32 * 0.08);
            let r = 3.9 + k as f32 * 3.8;
            cloud.push(pt(
                12. + r * a.cos(),
                40. + r * a.sin(),
                1.53,
                if k < 2 {
                    GOLD
                } else {
                    LILAC.a(0.35 + 0.61 * (a - spin + 0.8).cos().powi(4))
                },
            ))
        }
    }
    let p = if m.length > 0. {
        (m.position / m.length).clamp(0., 1.) as f32
    } else {
        0.
    };
    let tt = if m.playing { t } else { m.position as f32 };
    for i in 0..48 {
        let v = i as f32 / 47.;
        let amp = if m.has {
            (0.9 + 0.63 * (v * 12. + tt * 2.6).cos()
                + 0.38 * (v * 109.).sin()
                + 0.4 * (v * 23. - tt * 3.6).sin())
            .clamp(0., 2.)
        } else {
            0.
        };
        for j in -2i32..=2 {
            cloud.push(pt(
                235. + v * 260.,
                40. + j as f32 * 5.7,
                1.94 * (amp + 1. - j.abs() as f32).clamp(0., 1.),
                if m.has && v <= p { GOLD } else { DIM },
            ))
        }
    }
    draw(pm, x, y, &cloud);
    if m.length > 0. {
        let (kx, ky) = (x + 235. + p * 260., y + 40.);
        crate::ui::draw::halo(pm, kx, ky, GOLD, 0.55 * breath, 5.);
        draw(pm, 0., 0., &[pt(kx, ky, 4.8, FG)]);
    }
}

/// Eased 0-1.
fn smooth(v: f32) -> f32 {
    let v = v.clamp(0., 1.);
    v * v * (3. - 2. * v)
}
fn out(v: f32) -> f32 {
    1. - (1. - v.clamp(0., 1.)).powi(3)
}
fn ms(since: Instant, now: Instant) -> f32 {
    now.saturating_duration_since(since).as_secs_f32() * 1000.
}

/// Draws `f` into its own layer at (ox, oy) and lays it down row by row
/// (lay_rows). Fully shown, it draws straight onto the card instead.
#[allow(clippy::too_many_arguments)]
fn staged(ui: &mut Ui, ox: f32, oy: f32, w: f32, h: f32, keep: bool, reveal: &dyn Fn(f32) -> f32, f: impl FnOnce(&mut Ui, f32, f32)) {
    if reveal(0.) >= 1. && reveal(h) >= 1. {
        let start = ui.hits.len();
        f(ui, ox, oy);
        if !keep {
            ui.hits.truncate(start);
        }
        return;
    }
    let Some(mut canvas) = Canvas::new(w.ceil() as u32, h.ceil() as u32) else { return };
    let hits = {
        let mut sub = Ui::new(Some(&mut canvas), ui.text, 0., 0., w, ui.pointer.map(|(px, py)| (px - ox, py - oy)));
        sub.now = ui.now;
        sub.anim = ui.anim.as_deref_mut();
        f(&mut sub, 0., 0.);
        sub.hits
    };
    if keep {
        for mut hit in hits {
            hit.x += ox;
            hit.y += oy;
            ui.hits.push(hit);
        }
    }
    ui.paint(|pm, _| pm.lay_rows(&canvas, ox.round() as i32, oy.round() as i32, reveal, 9.));
}

/// A network's place on the radar: stable per name, nudged off its
/// neighbours.
fn blips(s: &State, pointer: Option<(f32, f32)>, x: f32, y: f32) -> Vec<glyph::Blip> {
    let mut out: Vec<glyph::Blip> = vec![];
    for (i, n) in s.net.networks.iter().take(4).enumerate() {
        let mut angle = glyph::hash_str(&n.ssid) * std::f32::consts::TAU;
        while out.iter().any(|b| {
            let d = (b.angle - angle).rem_euclid(std::f32::consts::TAU);
            d.min(std::f32::consts::TAU - d) < 0.55
        }) {
            angle += 0.6;
        }
        let ry = y + LIST_Y + 40. * i as f32;
        let hot = pointer.is_some_and(|(px, py)| px >= x && px < x + 368. && py >= ry && py < ry + 38.);
        out.push(glyph::Blip { angle, signal: n.signal as f32 / 100., known: n.known, active: n.active, hot });
    }
    out
}

/// Which thread's spoke is under the pointer.
fn spoke_at(s: &State, pointer: Option<(f32, f32)>, x: f32, y: f32) -> Option<usize> {
    let (px, py) = pointer?;
    let (u, w) = (px - x - MX, py - y - MY);
    let n = s.bar.cores.len().clamp(1, 32);
    if u.hypot(w) > glyph::RADIUS || u.hypot(w) < 18. {
        return None;
    }
    let a = (u.atan2(-w) + std::f32::consts::TAU) % std::f32::consts::TAU;
    Some(((a / std::f32::consts::TAU * n as f32).round() as usize) % n)
}

/// A row under the matrix: a marker dot, a name, and a value on the right.
#[allow(clippy::too_many_arguments)]
fn row(ui: &mut Ui, x: f32, ry: f32, mark: Rgba, glow: bool, name: &str, sub: &str, value: &str, active: bool, id: &str) {
    let (_, k) = hover(ui, id, x + 6., ry, 362., 38.);
    if k > 0.01 {
        ui.paint(|pm, _| rrect(pm, x + 6., ry, 362., 38., 7., FG.a(0.065 * k)))
    }
    ui.paint(|pm, _| {
        if glow {
            crate::ui::draw::halo(pm, x + 24., ry + 19., mark, 0.5, 4.5);
        }
        draw(pm, 0., 0., &[pt(x + 24., ry + 19., 3.6, mark)]);
    });
    let (nw, _) = ui.measure(name, crate::ui::text::Style::new(15., FG).phase(active), Some(190.));
    label(ui, x + 40., ry + 9., 190., name, 15., if active { GOLD } else { FG }, active);
    if !sub.is_empty() {
        label(ui, x + 48. + nw, ry + 10., 120., sub, 14., MUT, false);
    }
    right(ui, x + 361., ry + 10., value, MUT);
    ui.hit(x + 6., ry, 362., 38., id);
}

/// A centred label.
fn centred(ui: &mut Ui, cx: f32, y: f32, w: f32, s: &str, size: f32, c: Rgba, bold: bool) {
    ui.label(cx - w / 2., y, s, crate::ui::text::Style::new(size, c).phase(bold).center(), Some(w));
}

/// The memory row under "Memory": always MEM_DOTS dots (x 229 to 355, 9
/// apart, inside the column's right edge at 365), and how many are lit.
const MEM_DOTS: usize = 15;
fn mem_dots(used_gb: f64, total_gb: f64) -> (usize, usize) {
    let share = (used_gb / total_gb).clamp(0., 1.);
    // Any use at all shows at least one dot.
    let lit = (share * MEM_DOTS as f64).round() as usize;
    (MEM_DOTS, if used_gb > 0.05 { lit.max(1) } else { lit })
}

/// One page's still layer: titles, rows and controls around the matrix.
fn page(ui: &mut Ui, s: &State, cur: &str, x: f32, y: f32) {
    let b = &s.bar;
    let bottom = y + H - 50.;
    match cur {
        "Light" | "Sound" => {
            let light = cur == "Light";
            label(ui, x + 15., y + 13., 200., if light { "Brightness" } else { "Volume" }, 21., FG, true);
            if !light {
                let hot = ui.hovered(x + 326., y + 8., 50., 38.);
                icon(
                    ui,
                    x + 350.,
                    y + 27.,
                    if b.muted { MUTE } else { AUDIO },
                    2.6,
                    if b.muted { RED } else if hot { GOLD } else { MUT },
                    if b.muted { 1.4 } else { 0. },
                );
                ui.hit(x + 326., y + 8., 50., 38., "s/mute");
            }
            if light && b.brightness < 0. {
                centred(ui, x + MX, y + MY + 150., 260., "Backlight unavailable", 16., MUT, false);
            } else {
                ui.hit(x + MX - 164., y + MY - 158., 328., 318., "drag:level");
                // Under the dial's ends, clear of the knob when it rests there.
                let (ex, ey) = (0.675 * RIM, 0.737 * RIM);
                centred(ui, x + MX - ex, y + MY + ey + 10., 40., "0", 14., MUT, false);
                centred(ui, x + MX + ex, y + MY + ey + 10., 40., "100", 14., MUT, false);
            }
            let caption = if light {
                "Built-in display".to_string()
            } else {
                let out = s.sound.sinks.iter().find(|d| d.active).map_or("No output", |d| d.label.as_str());
                if b.muted { format!("{out} · muted") } else { out.to_string() }
            };
            centred(ui, x + MX, y + NUM_Y + 68., 300., &caption, 14., MUT, false);
            control(
                ui,
                x + 15.,
                bottom,
                350.,
                if light { "Display & backlight" } else { "Outputs & devices" },
                if light { "powerdetails" } else { "details" },
                false,
            );
        }
        "Wifi" | "Bt" => {
            let bt = cur == "Bt";
            let on = if bt { s.bt.on } else { s.net.wifi_on };
            label(ui, x + 15., y + 13., 214., if bt { "Bluetooth" } else { "Wi-Fi" }, 21., FG, true);
            ui.toggle(if bt { "b/power" } else { "w/wifi" }, x + 327., y + 19., on, GOLD);
            let n = if bt { s.bt.devices.len().min(4) } else { s.net.networks.len().min(4) };
            if !on || n == 0 {
                centred(
                    ui,
                    x + MX,
                    y + LIST_Y + 30.,
                    300.,
                    if !on { "Off" } else if bt { "No devices" } else { "No networks" },
                    15.,
                    MUT,
                    false,
                );
            } else {
                for i in 0..n {
                    let ry = y + LIST_Y + 40. * i as f32;
                    if bt {
                        let d = &s.bt.devices[i];
                        row(
                            ui,
                            x,
                            ry,
                            if d.connected { FG } else { LILAC.a(0.6) },
                            d.connected,
                            &d.name,
                            if d.connected { "Connected" } else { "" },
                            &if d.battery >= 0. { format!("{:.0}%", 100. * d.battery) } else { String::new() },
                            d.connected,
                            &format!("b/dev{i}"),
                        );
                    } else {
                        let d = &s.net.networks[i];
                        row(
                            ui,
                            x,
                            ry,
                            if d.active { GOLD } else if d.known { FG } else { LILAC },
                            d.active,
                            &d.ssid,
                            if d.active { "Connected" } else if !d.secure { "Open" } else { "" },
                            &format!("{}%", d.signal),
                            d.active,
                            &format!("w/net{i}"),
                        );
                    }
                }
                if !bt {
                    // The blips are buttons too.
                    for (i, bl) in blips(s, None, x, y).iter().enumerate() {
                        let (u, w) = glyph::blip_at(bl);
                        let (bx, by) = (x + MX + u * glyph::PITCH, y + MY + w * glyph::PITCH);
                        ui.hit(bx - 12., by - 12., 24., 24., format!("w/net{i}"));
                    }
                }
            }
            control(ui, x + 15., bottom, 350., if bt { "Devices & pairing" } else { "All networks & VPN" }, "details", false);
        }
        "Power" => {
            label(ui, x + 15., y + 13., 170., "Battery", 21., FG, true);
            // Keep-awake, named for macOS's caffeinate (as the bar's cup is).
            control(ui, x + 257., y + 9., 108., "Caffeinate", "tile:awake", b.awake);
            centred(ui, x + MX, y + LIST_Y - 2., 300., &time_left(s), 17., FG, true);
            if b.battery >= 0. {
                centred(ui, x + MX, y + LIST_Y + 23., 300., if b.charging { "Plugged in" } else { "On battery" }, 14., MUT, false);
            }
            if s.machine.profiles {
                for (i, p) in Profile::ALL.into_iter().enumerate() {
                    let name = match p {
                        Profile::Performance => "Turbo",
                        Profile::TurboLite => "Turbo 2.9",
                        _ => p.label(),
                    };
                    control(
                        ui,
                        x + 8. + 92. * i as f32,
                        y + LIST_Y + 74.,
                        88.,
                        name,
                        &format!("mode:{i}"),
                        s.machine.profile_want.or(s.machine.profile) == Some(p),
                    )
                }
            }
            control(ui, x + 15., bottom, 350., "Power history & backlight", "details", false);
        }
        "Sys" => {
            label(ui, x + 15., y + 13., 172., "Processor", 21., FG, true);
            let m = &s.machine;
            let pick = spoke_at(s, ui.pointer, x, y);
            let hint = pick
                .and_then(|i| m.threads.get(i).map(|l| format!("Thread {} · {:.0}%", i + 1, l * 100.)))
                .unwrap_or_else(|| format!("{} threads", b.cores.len()));
            right(ui, x + 363., y + 19., &hint, if pick.is_some() { GOLD } else { MUT });
            for (tx, k, v) in [
                (24., "CPU", format!("{:.0}%", m.load * 100.)),
                (128., "Temp", if m.temp < 0. { "—".into() } else { format!("{:.0}°C", m.temp) }),
                (226., "Memory", format!("{:.1} / {:.0} GB", m.mem.apps / 1048576., m.mem.total / 1048576.)),
            ] {
                label(ui, x + tx, y + LIST_Y + 4., 152., k, 14., MUT, false);
                label(ui, x + tx, y + LIST_Y + 24., 155., &v, 17., FG, true);
            }
            // Memory, as a share of a fixed row that fits under its column
            // whatever the total (a dot a gigabyte ran into the page list
            // past about 15 GB).
            let total = m.mem.total / 1048576.;
            if total > 0. {
                let (n, used) = mem_dots(m.mem.apps / 1048576., total);
                let (lit, dim): (Vec<_>, Vec<_>) = (0..n)
                    .map(|i| (i, pt(x + 229. + i as f32 * 9., y + LIST_Y + 58., 2.6, LILAC)))
                    .partition(|(i, _)| *i < used);
                let lit: Vec<_> = lit.into_iter().map(|p| p.1).collect();
                let dim: Vec<_> = dim.into_iter().map(|p| pt(p.1.x, p.1.y, 2., DIM)).collect();
                ui.paint(|pm, _| {
                    for p in &lit {
                        crate::ui::draw::halo(pm, p.x, p.y, LILAC, 0.25, 3.5);
                    }
                    draw(pm, 0., 0., &dim);
                    draw(pm, 0., 0., &lit);
                });
            }
            control(ui, x + 15., bottom, 350., "History & services", "details", false);
        }
        "Body" => {
            label(ui, x + 15., y + 13., 180., "Activity", 21., FG, true);
            right(ui, x + 364., y + 18., "Today", MUT);
            let (kcal, goal) = s.body.of("kcal");
            for (dx, name, value) in [
                (40., "Steps", format!("{:.0} / {:.0}", s.body.steps(), crate::body::STEP_GOAL)),
                (
                    214.,
                    "Calories",
                    if goal > 0. { format!("{kcal:.0} / {goal:.0}") } else { format!("{kcal:.0}") },
                ),
            ] {
                label(ui, x + dx, y + LIST_Y + 4., 155., name, 14., MUT, false);
                label(ui, x + dx, y + LIST_Y + 24., 158., &value, 17., FG, true);
            }
            control(ui, x + 15., bottom, 350., "Nutrition & history", "details", false);
        }
        "Phone" => {
            let p = &s.phone;
            label(ui, x + 15., y + 13., 158., "Phone", 21., FG, true);
            label(
                ui,
                x + 15.,
                y + 40.,
                210.,
                if p.off {
                    "Link off"
                } else if p.wifi {
                    "On Wi-Fi"
                } else if p.near {
                    "Over Bluetooth"
                } else {
                    "Not connected"
                },
                14.,
                MUT,
                false,
            );
            control(ui, x + 259., y + 14., 105., "Settings", "details", false);
            label(ui, x + 16., y + LIST_Y - 6., 148., "Messages", 14., MUT, false);
            right(
                ui,
                x + 363.,
                y + LIST_Y - 6.,
                if s.imsg.up {
                    "BlueBubbles"
                } else if crate::imsg::on() {
                    "Mac offline"
                } else {
                    "Phone"
                },
                if s.imsg.up { GOLD } else { MUT },
            );
            if p.threads.is_empty() {
                centred(ui, x + MX, y + LIST_Y + 50., 340., "No recent conversations", 15., MUT, false)
            }
            for (i, t) in p.threads.iter().take(3).enumerate() {
                let ty = y + LIST_Y + 18. + i as f32 * 48.;
                let (_, k) = hover(ui, &format!("thread{i}"), x + 6., ty, 362., 46.);
                if k > 0.01 {
                    ui.paint(|pm, _| rrect(pm, x + 6., ty, 362., 46., 7., FG.a(0.07 * k)))
                }
                icon(ui, x + 28., ty + 23., art::BUBBLE, 3., if t.unread { GOLD } else { LILAC }, if t.unread { 2. } else { 0. });
                label(ui, x + 54., ty + 3., 300., &t.name, 15., FG, true);
                label(ui, x + 54., ty + 23., 300., &t.preview, 14., MUT, false);
                ui.hit(x + 6., ty, 362., 46., format!("f/thread{i}"));
            }
            control(ui, x + 15., bottom, 350., "Open Messages", "f/allchats", false)
        }
        _ => {}
    }
}

impl Settings {
    /// A value easing towards `target` (the first ask jumps).
    fn ease(&mut self, key: &'static str, target: f32, dt: f32, tau: f32) -> f32 {
        let k = 1. - (-dt / tau).exp();
        match self.eased.iter_mut().find(|e| e.0 == key) {
            Some(e) => {
                e.1 += (target - e.1) * k;
                if (e.1 - target).abs() < 0.002 {
                    e.1 = target
                }
                e.1
            }
            None => {
                self.eased.push((key, target));
                target
            }
        }
    }

    /// The page's toy at `t` seconds since opening.
    #[allow(clippy::too_many_arguments)]
    fn toy(&mut self, s: &State, cur: &str, t: f32, dt: f32, count: f32, pointer: Option<(f32, f32)>, x: f32, y: f32) -> Frame {
        let b = &s.bar;
        match cur {
            "Light" => {
                let v = self.ease("light", b.brightness.max(0.), dt, 0.12);
                glyph::sun(v, t)
            }
            "Sound" => {
                let v = self.ease("sound", level(s, "Sound"), dt, 0.12);
                // Muting folds the rings in and slashes them, unmuting fans
                // them out: the level and the hush ease alike, the slash a
                // touch behind.
                let hush = self.ease("hush", if b.muted { 1. } else { 0. }, dt, 0.15);
                let pulse = (s.media.playing && hush < 1.).then(|| (t / 1.6).fract());
                glyph::rings(v, hush, pulse, t)
            }
            "Wifi" => glyph::radar(&blips(s, pointer, x, y), s.net.wifi_on, t),
            "Bt" => {
                let moons: Vec<_> = s
                    .bt
                    .devices
                    .iter()
                    .take(4)
                    .enumerate()
                    .map(|(i, d)| {
                        let ry = y + LIST_Y + 40. * i as f32;
                        let hot = pointer.is_some_and(|(px, py)| px >= x && px < x + 368. && py >= ry && py < ry + 38.);
                        glyph::Moon { connected: d.connected, battery: d.battery, hot }
                    })
                    .collect();
                glyph::orbit(&moons, s.bt.on, t)
            }
            "Power" => {
                let v = self.ease("battery", b.battery.max(0.), dt, 0.25);
                let n = if b.battery >= 0. { Some(format!("{}", (v * count * 100.).round() as i32)) } else { None };
                glyph::liquid(v * count, b.charging, b.battery < 0.2 && !b.charging, n.as_deref(), t)
            }
            "Sys" => {
                let n = b.cores.len().clamp(1, 32);
                self.loads.resize(n, 0.);
                let k = 1. - (-dt / 0.35).exp();
                for i in 0..n {
                    let target = s
                        .machine
                        .threads
                        .get(i)
                        .copied()
                        .unwrap_or_else(|| b.cores.get(i).copied().unwrap_or(0) as f32 / 5.);
                    self.loads[i] += (target - self.loads[i]) * if dt == 0. { 1. } else { k };
                }
                let total = self.ease("load", s.machine.load, dt, 0.35);
                let loads = self.loads.clone();
                glyph::spokes(&loads, total, spoke_at(s, pointer, x, y), t)
            }
            "Body" => {
                let v = self.ease("steps", (s.body.steps() / crate::body::STEP_GOAL) as f32, dt, 0.25);
                glyph::heart(v, t)
            }
            "Phone" => {
                let p = &s.phone;
                let v = if p.present && p.battery >= 0. { self.ease("phone", p.battery, dt, 0.25) } else { -1. };
                glyph::phone(v, p.unread(), p.ringing(), p.near || p.wifi, t)
            }
            _ => Frame::default(),
        }
    }
}


impl Panel for Settings {
    fn width(&self) -> f32 {
        W
    }
    fn prepare(&mut self, cx: &mut Cx) {
        let page = current(cx.st);
        if self.shown != page {
            self.details = false;
            self.offset = 0.;
            self.grab = None;
            self.shown = page;
        }
        self.ensure(page, cx.st)
    }
    fn ui(&mut self, ui: &mut Ui, st: &State) {
        let (x, y) = (ui.x, ui.y - 16.);
        ui.y = y + H + 64.;
        if ui.pm.is_none() {
            return;
        }
        let cur = current(st);
        let now = ui.now;
        let boot = *self.boot.get_or_insert(now);
        if cur != self.page_now {
            if !self.page_now.is_empty() {
                self.turn = Some((self.page_now, now, self.last.clone()));
            }
            self.page_now = cur;
        }
        ui.paint(|pm, _| {
            rrect(pm, 0., y, 412., H, 13., INK);
            fill(pm, 0., y + 15., 412., H - 15., INK);
            fill(pm, 392., y, 20., H, INK);
            rrect(pm, 0., y + H, W, 80., 13., Rgba::hex(0x191724));
            fill(pm, 0., y + H, W, 17., Rgba::hex(0x191724));
            fill(pm, 0., y + H, W, 1., TEXT.a(0.12));
        });
        // Opening, the rows come in top to bottom: the page list, then the page.
        let rb = ms(boot, now) / REVEAL_MS;
        let opening = move |yy: f32| smooth((rb - 0.45 * yy / H) / 0.5);
        staged(ui, x + 401., y, 268., H, true, &opening, |sub, ox, oy| rack(sub, st, cur, ox + 12., oy));
        let conversation = cur == "Phone" && st.phone.convo.is_some();
        self.live_on = !(self.details || conversation);
        if self.details || conversation {
            self.turn = None;
            let header = if conversation { 16. } else { 50. };
            if header > 16. {
                icon(ui, x + 13., y + 25., art::BACK, 2.9, GOLD, 1.);
                label(
                    ui,
                    x + 32.,
                    y + 15.,
                    225.,
                    match cur {
                        "Bt" => "Bluetooth",
                        "Wifi" => "Wi-Fi & VPN",
                        "Phone" => "Phone settings",
                        "Body" => "Activity",
                        "Power" => "Power",
                        "Sys" => "System",
                        _ => "Audio devices",
                    },
                    16.,
                    GOLD,
                    true,
                );
                ui.hit(x, y + 5., 247., 38., "return");
            }
            let h = if conversation {
                self.offset = 0.;
                CHAT_HEIGHT
            } else {
                H - header - 13.
            };
            let mut canvas = Canvas::new(380, h as u32).unwrap();
            let (off, hits) = loop {
                let off = self.offset.min(self.limit).max(0.).round();
                self.offset = off;
                let mut sub = Ui::new(
                    Some(&mut canvas),
                    ui.text,
                    0.,
                    -off,
                    380.,
                    ui.pointer.map(|(px, py)| (px - x, py - y - header)),
                );
                sub.now = ui.now;
                sub.anim = ui.anim.as_deref_mut();
                if let Some(parts) = self.parts(cur) {
                    for (prefix, p) in parts {
                        part_ui(&mut sub, st, prefix, p.as_mut());
                    }
                }
                self.limit = (sub.y + off - h).max(0.);
                if off <= self.limit.round() {
                    break (off, sub.hits);
                }
                // The list shrank. Repeat with the new bottom in the viewport.
                drop(sub);
                self.offset = self.limit.floor();
                canvas.clear();
            };
            for mut hit in hits {
                let end = (hit.y + hit.h).min(h);
                hit.y = hit.y.max(0.);
                hit.h = end - hit.y;
                if hit.h <= 0. {
                    continue;
                }
                hit.x += x;
                hit.y += y + header;
                ui.hits.push(hit);
            }
            ui.paint(|pm, _| {
                pm.draw_canvas(
                    x as i32,
                    (y + header) as i32,
                    &canvas,
                    &PixmapPaint::default(),
                    Transform::identity(),
                );
                if self.limit > 0. {
                    let thumb = h * h / (h + self.limit);
                    rrect(
                        pm,
                        x + 386.,
                        y + header + off.min(self.limit) * h / (h + self.limit),
                        3.,
                        thumb,
                        1.5,
                        LILAC.a(0.55),
                    );
                }
            });
        } else {
            self.limit = 0.;
            self.offset = 0.;
            // A page turn: the old page's words fade first, then the new
            // ones come in, row by row, as the matrix dissolves between.
            let tp = self.turn.as_ref().map_or(1., |t| ms(t.1, now) / TURN_MS);
            if let Some((old, ..)) = self.turn.as_ref().filter(|_| tp < 1.) {
                let old = *old;
                let fade = move |_: f32| 1. - smooth(tp / 0.35);
                staged(ui, x - 16., y, 392., H, false, &fade, |sub, ox, oy| page(sub, st, old, ox + 16., oy));
            }
            let reveal = move |yy: f32| opening(yy).min(smooth((tp - 0.3 - 0.35 * yy / H) / 0.35));
            staged(ui, x - 16., y, 392., H, true, &reveal, |sub, ox, oy| page(sub, st, cur, ox + 16., oy));
        }
        deck(ui, st, x + 9., y + H)
    }
    fn alive(&self) -> bool {
        self.live_on
    }
    fn live(&mut self, ui: &mut Ui, st: &State) {
        let (x, y) = (ui.x, ui.y - 16.);
        let now = ui.now;
        let boot = *self.boot.get_or_insert(now);
        let t = ms(self.opened.min(boot), now) / 1000.;
        let dt = self.tick.map_or(0., |p| ms(p, now) / 1000.).min(0.1);
        self.tick = Some(now);
        // The bloom breathes: slow, shallow.
        let breath = 1. + 0.16 * (t * std::f32::consts::TAU / 3.6).sin();
        let media_t = ms(self.opened, now) / 1000.;
        ui.paint(|pm, _| deck_live(pm, st, x + 9., y + H, media_t, breath));
        if !self.live_on {
            return;
        }
        let cur = self.page_now;
        let tp = self.turn.as_ref().map_or(1., |t| ms(t.1, now) / TURN_MS);
        // Numbers count up on opening, and again on a turn.
        let since = self.turn.as_ref().map_or(boot, |t| t.1);
        let count = out(ms(since, now) / COUNT_MS);
        let mut frame = self.toy(st, cur, t, dt, count, ui.pointer, x, y);
        if let Some((_, _, from)) = self.turn.as_ref() {
            if tp < 1. {
                frame = glyph::dissolve(from, &frame, tp);
            }
        }
        let pb = ms(boot, now) / BOOT_MS;
        ui.paint(|pm, _| glyph::paint(pm, x + MX, y + MY, &frame, &|i, j| glyph::boot(pb, i, j), breath));
        self.last = frame;
        let dial = |p: &str| matches!(p, "Light" | "Sound") && (p == "Sound" || st.bar.brightness >= 0.);
        let value = |me: &Self, p: &str| {
            let key = if p == "Light" { "light" } else { "sound" };
            me.eased.iter().find(|e| e.0 == key).map_or(level(st, p), |e| e.1)
        };
        if dial(cur) {
            let v = value(self, cur);
            // The dial sweeps in with the count, on opening and on a turn.
            ui.paint(|pm, _| rim(pm, x + MX, y + MY, RIM, v, count, breath));
            number(ui, x + MX, y + NUM_Y, v * count, 1.);
        } else if let Some((old, ..)) = self.turn.as_ref().filter(|t| tp < 1. && dial(t.0)) {
            // Turning away from a dial: it winds back and its number fades.
            let v = value(self, old);
            let show = 1. - smooth(tp / 0.5);
            ui.paint(|pm, _| rim(pm, x + MX, y + MY, RIM, v, show, breath));
            number(ui, x + MX, y + NUM_Y, v, 1. - smooth(tp / 0.3));
        }
    }
    fn click(&mut self, id: &str, cx: &mut Cx) {
        use crate::media::Ask;
        match id {
            "prev" | "play" | "next" => {
                cx.out.push(Out::Media(match id {
                    "play" => Ask::Toggle,
                    "prev" => Ask::Previous,
                    _ => Ask::Next,
                }));
                return;
            }
            "details" | "return" => {
                self.offset = 0.;
                self.details = id == "details";
                return;
            }
            "outputs" | "powerdetails" => {
                let dest = if id == "outputs" { "Sound" } else { "Power" };
                self.switch(dest, cx);
                self.shown = dest;
                self.details = true;
                self.offset = 0.;
                return;
            }
            "tile:awake" => {
                cx.out
                    .push(Out::Bus(crate::dbus::Ask::Awake(!cx.st.bar.awake)));
                return;
            }
            _ => {}
        }
        if let Some(i) = id
            .strip_prefix("mode:")
            .and_then(|s| s.parse::<usize>().ok())
        {
            if let Some(p) = Profile::ALL.get(i) {
                crate::machine::set_profile(cx.st, *p)
            }
            return;
        }
        if let Some(p) = id.strip_prefix("tab:") {
            return self.switch(p, cx);
        }
        if let Some(i) = id
            .strip_prefix("w/net")
            .and_then(|i| i.parse::<usize>().ok())
        {
            if cx
                .st
                .net
                .networks
                .get(i)
                .is_some_and(|n| !n.active && n.secure && !n.known && !n.enterprise)
            {
                self.details = true;
                self.offset = 0.;
            }
        }
        if matches!(id, "f/link" | "f/back") || id.starts_with("f/thread") {
            self.offset = 0.;
        }
        let Some((prefix, rest)) = unwrap(id) else {
            return;
        };
        if let Some(parts) = self.parts(current(cx.st)) {
            if let Some((_, p)) = parts.iter_mut().find(|(q, _)| *q == prefix) {
                p.click(&rest, cx)
            }
        }
    }
    fn scroll(&mut self, id: &str, dir: i32, cx: &mut Cx) {
        let cur = current(cx.st);
        if id == "tab:Sound" || id == "drag:level" && cur == "Sound" {
            cx.out
                .push(Out::Audio(crate::audio::Ask::Step(dir as f32 * 0.03)));
            return;
        }
        if id == "tab:Light" || id == "drag:level" && cur == "Light" {
            if cx.st.bar.brightness >= 0. {
                let v = cx.st.bar.brightness + dir as f32 * 0.03;
                crate::machine::set_brightness(cx.st, cx.out, v)
            }
            return;
        }
        if id == "drag:seek" {
            let m = &cx.st.media;
            if m.length > 0. {
                cx.out.push(Out::Media(crate::media::Ask::Seek(
                    (m.position / m.length + dir as f64 * 0.05).clamp(0., 1.),
                )))
            }
            return;
        }
        if id.starts_with("tab:") {
            return;
        }
        if self.limit > 0. && !id.starts_with("drag:") && !matches!(id, "f/msgs" | "f/newest") {
            self.offset = (self.offset - dir as f32 * 54.).clamp(0., self.limit);
            return;
        }
        if let Some(parts) = self.parts(cur) {
            for (prefix, p) in parts {
                if let Some((pre, rest)) = unwrap(id) {
                    if pre == *prefix {
                        p.scroll(&rest, dir, cx)
                    }
                } else if id.is_empty() {
                    p.scroll("", dir, cx)
                }
            }
        }
    }
    fn drag_xy(&mut self, id: &str, x: f32, y: f32, start: bool, cx: &mut Cx) {
        if id != "drag:level" {
            return;
        }
        let cur = current(cx.st);
        if start {
            self.grab = Some((
                x,
                y,
                level(cx.st, cur),
                (x - 164.).hypot(y - 158.) >= 128. && y < 275.,
            ))
        }
        let Some((sx, sy, v, arc)) = self.grab else {
            return;
        };
        let next = if arc {
            let a = (x - 164.).atan2(158. - y);
            if a.abs() > 2.85 && (level(cx.st, cur) - if a > 0. { 1. } else { 0. }).abs() > 0.5 {
                return;
            }
            0.5 + a / 4.8
        } else {
            if start {
                return;
            }
            v + ((x - sx) - (y - sy)) / 260.
        };
        let next = next.clamp(0., 1.);
        if cur == "Light" && cx.st.bar.brightness >= 0. {
            crate::machine::set_brightness(cx.st, cx.out, next)
        }
        if cur == "Sound" {
            cx.st.bar.volume = next;
            cx.out.push(Out::Audio(crate::audio::Ask::SetVolume(next)))
        }
    }
    fn drag(&mut self, id: &str, frac: f32, cx: &mut Cx) {
        if id == "drag:seek" {
            cx.st.media.position = frac as f64 * cx.st.media.length;
            cx.out
                .push(Out::Media(crate::media::Ask::Seek(frac as f64)));
            return;
        }
        let Some((prefix, rest)) = unwrap(id) else {
            return;
        };
        if let Some(parts) = self.parts(current(cx.st)) {
            if let Some((_, p)) = parts.iter_mut().find(|(q, _)| *q == prefix) {
                p.drag(&rest, frac, cx)
            }
        }
    }
    fn key(&mut self, k: &Key, cx: &mut Cx) -> bool {
        if !self.details && cx.st.phone.convo.is_none() {
            return false;
        }
        if let Some(parts) = self.parts(current(cx.st)) {
            if parts.iter_mut().any(|(_, p)| p.key(k, cx)) {
                return true;
            }
        }
        if k.code == crate::view::keys::ESC && self.details {
            self.details = false;
            cx.out.push(Out::Changed);
            return true;
        }
        false
    }
    fn paste(&mut self, t: &str, cx: &mut Cx) {
        if self.details || cx.st.phone.convo.is_some() {
            if let Some(parts) = self.parts(current(cx.st)) {
                for (_, p) in parts {
                    p.paste(t, cx)
                }
            }
        }
    }
    fn animating(&self, now: Instant) -> bool {
        let busy = |since: Option<Instant>, ms: f32| since.is_some_and(|s| now.saturating_duration_since(s).as_secs_f32() * 1000. < ms);
        busy(self.boot, REVEAL_MS.max(COUNT_MS) + 30.)
            || busy(self.turn.as_ref().map(|t| t.1), TURN_MS + 30.)
            || self.details
                && self
                    .pages
                    .iter()
                    .find(|p| p.0 == self.shown)
                    .is_some_and(|p| p.1.iter().any(|(_, q)| q.animating(now)))
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_panel_keeps_phone_and_media_through_page_turns() {
        let mut st = State::demo();
        st.phone.present = false;
        st.open = Some(crate::state::Open {
            panel: "Light".into(),
            monitor: "DEMO".into(),
            x: 1700.,
            fresh: false,
        });
        let mut panel = Settings::new(&mut st, "Light");
        let mut text = crate::ui::text::Text::default();
        let mut pm = Canvas::new(680, (H + 95.) as u32).unwrap();
        let mut out = vec![];
        let mut cx = Cx {
            st: &mut st,
            text: &mut text,
            out: &mut out,
            now: Instant::now(),
            screen_w: 1920.,
            screen_h: 1080.,
        };
        for page in PAGES {
            panel.switch(page, &mut cx);
            panel.prepare(&mut cx);
            for details in [false, true] {
                if details && page == "Light" {
                    continue;
                }
                panel.details = details;
                let mut ui = Ui::new(Some(&mut pm), cx.text, 16., 30., 648., None);
                panel.ui(&mut ui, cx.st);
                assert_eq!(ui.y, 30. - 16. + H + 64.);
                let has = |id: &str| ui.hits.iter().any(|hit| hit.id == id);
                assert!(has("tab:Phone") && has("play"), "{page}");
                if details {
                    assert!(has("return"));
                }
                if !details && page == "Phone" {
                    assert!(has("f/allchats") && has("details"));
                }
            }
        }
    }

    #[test]
    fn memory_row_fits_any_total() {
        for total in [4., 8., 14., 16., 23., 32., 64., 128., 512.] {
            let (n, lit) = mem_dots(total * 0.4, total);
            assert_eq!(n, MEM_DOTS);
            // The last dot (radius 2.6) stays inside the column.
            assert!(229. + (n - 1) as f32 * 9. + 2.6 < 365.);
            assert_eq!(lit, 6, "{total}");
        }
        assert_eq!(mem_dots(0., 16.).1, 0);
        assert_eq!(mem_dots(0.2, 64.).1, 1);
        assert_eq!(mem_dots(64., 64.).1, MEM_DOTS);
    }

    #[test]
    fn ids_round_trip() {
        let mut hits = vec![
            Hit {
                x: 0.0,
                y: 0.0,
                w: 1.0,
                h: 1.0,
                id: "mute".into(),
            },
            Hit {
                x: 0.0,
                y: 0.0,
                w: 1.0,
                h: 1.0,
                id: "drag:volume".into(),
            },
            Hit {
                x: 0.0,
                y: 0.0,
                w: 1.0,
                h: 1.0,
                id: "profile:balanced".into(),
            },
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
