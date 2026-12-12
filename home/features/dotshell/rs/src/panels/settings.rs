use super::phase::*;
use super::{body, bt, phone, sound, sys, wifi, Panel};
use crate::art;
use crate::machine::Profile;
use crate::state::State;
use crate::theme::*;
use crate::ui::dots::{text_sized, text_sized_w};
use crate::ui::draw::Rgba;
use tiny_skia::{Pixmap, PixmapPaint, Transform};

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
    motion: Motion,
    details: bool,
    offset: f32,
    limit: f32,
    opened: Instant,
    grab: Option<(f32, f32, f32, bool)>,

    /// The page drawn last, for animating().
    shown: &'static str,
}

impl Settings {
    pub fn new(st: &mut State, page: &'static str) -> Settings {
        crate::machine::peek_profile(st);
        let mut s = Settings {
            pages: vec![],
            motion: Motion::default(),
            details: false,
            offset: 0.,
            limit: 0.,
            opened: Instant::now(),
            grab: None,
            shown: page,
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
const H: f32 = 412.;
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
        let hot = ui.hovered(x - 7., top, 249., step);
        let c = if on {
            GOLD
        } else if hot {
            LILAC
        } else {
            FG
        };
        ui.paint(|pm, _| {
            if hot {
                rrect(pm, x + 15., top + 1., 227., step - 2., 7., FG.a(0.055))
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
fn number(ui: &mut Ui, x: f32, y: f32, v: f32) {
    let txt = format!("{:.0}", v * 100.);
    let tw = text_sized_w(&txt, 4.5, 1.35);
    let left = x - (tw + 22.) / 2.;
    ui.paint(|pm, _| text_sized(pm, left, y, &txt, 4.5, 1.35, FG, 1.3, 1));
    label(ui, left + tw + 5., y + 18., 24., "%", 18., MUT, false);
}
fn control(ui: &mut Ui, x: f32, y: f32, w: f32, text: &str, id: &str, on: bool) {
    let hover = ui.hovered(x, y, w, 34.);
    let c = if on {
        GOLD
    } else if hover {
        FG
    } else {
        MUT
    };
    ui.paint(|pm, _| {
        rrect(pm, x, y, w, 34., 7., c.a(if hover { 0.16 } else { 0.06 }));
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
fn deck(ui: &mut Ui, s: &State, x: f32, y: f32, elapsed: f32) {
    let m = &s.media;
    let mut cloud = Vec::new();
    for k in 0..6 {
        let n = 7 + k * 6;
        for i in 0..n {
            let a = 2. * std::f32::consts::PI * i as f32 / n as f32;
            let r = 3.9 + k as f32 * 3.8;
            cloud.push(pt(
                12. + r * a.cos(),
                40. + r * a.sin(),
                1.53,
                if k < 2 {
                    GOLD
                } else {
                    LILAC.a(0.35 + 0.61 * (a + 0.8).cos().powi(4))
                },
            ))
        }
    }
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
    let p = if m.length > 0. {
        (m.position / m.length).clamp(0., 1.) as f32
    } else {
        0.
    };
    let left = x + 235.;
    let t = if m.playing {
        elapsed
    } else {
        m.position as f32
    };
    for i in 0..48 {
        let v = i as f32 / 47.;
        let amp = if m.has {
            (0.9 + 0.63 * (v * 12. + t * 2.6).cos()
                + 0.38 * (v * 109.).sin()
                + 0.4 * (v * 23. - t * 3.6).sin())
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
    ui.paint(|pm, _| draw(pm, x, y, &cloud));
    if m.length > 0. {
        ui.paint(|pm, _| {
            crate::ui::draw::dots(pm, &[(left + p * 260. - 4.8, y + 35.2)], 9.6, FG, 2.4, 1)
        });
        ui.hit(left, y + 11., 260., 56., "drag:seek");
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
impl Settings {
    fn overview(&mut self, ui: &mut Ui, s: &State, cur: &str, x: f32, y: f32) {
        let b = &s.bar;

        let bt = cur == "Bt";
        let on = if bt { s.bt.on } else { s.net.wifi_on };
        let nets: Vec<_> = s.net.networks.iter().enumerate().take(4).collect();
        let devices: Vec<_> = s.bt.devices.iter().enumerate().take(4).collect();
        let n = if bt { devices.len() } else { nets.len() };
        let pick = ui.pointer.and_then(|(px, py)| {
            let t = (px - x - 24.) / 332.;
            (t >= 0. && t < 1. && py >= y + 60. && py < y + 290.)
                .then_some((t * b.cores.len() as f32) as usize)
        });
        let value = level(s, cur);
        let cloud = match cur {
            "Light" => moon(value),
            "Sound" => wave(value),
            "Wifi" | "Bt" => {
                let active: Vec<_> = if bt {
                    devices.iter().map(|d| d.1.connected).collect()
                } else {
                    nets.iter().map(|v| v.1.active).collect()
                };
                super::phase::radio(if on { n } else { 0 }, &active, bt)
            }
            "Body" => heart((s.body.steps() / crate::body::STEP_GOAL) as f32),
            "Power" => charge(b.battery),
            "Sys" => cpu(s, pick),
            "Phone" => {
                let mut a = vec![];
                for i in 0..11 {
                    for j in 0..7 {
                        if i == 0 || i == 10 || j == 0 || j == 6 || (j == 3 && i == 8) {
                            a.push(pt(
                                18. + j as f32 * 4.,
                                23. + i as f32 * 4.,
                                1.6,
                                if s.phone.near || s.phone.wifi {
                                    GOLD
                                } else {
                                    LILAC
                                },
                            ))
                        }
                    }
                }
                a
            }
            _ => vec![],
        };
        let (shape, alpha) = self.motion.frame(ui.now, cur, cloud);
        ui.paint(|pm, _| draw(pm, x, y, shape));
        // The moving dots stay bright. Fade the destination's instruments
        // in over them as they settle, including the dial and its labels.
        let plate = if alpha < 1. {
            ui.pm.as_deref().and_then(|pm| {
                pm.clone_rect(tiny_skia::IntRect::from_xywh(
                    x as i32, y as i32, 380, H as u32,
                )?)
            })
        } else {
            None
        };
        if matches!(cur, "Light" | "Sound") {
            ui.paint(|pm, _| rim(pm, x, y, value));
        }
        match cur {
            "Light" | "Sound" => {
                if cur == "Light" && b.brightness < 0. {
                    label(
                        ui,
                        x + 93.,
                        y + 353.,
                        226.,
                        "Backlight unavailable",
                        17.,
                        MUT,
                        false,
                    );
                } else {
                    ui.hit(x + 26., y + 14., 328., 318., "drag:level");
                }
                if cur == "Sound" {
                    icon(
                        ui,
                        x + 38.,
                        y + 369.,
                        if b.muted { MUTE } else { AUDIO },
                        2.6,
                        if b.muted { RED } else { MUT },
                        0.,
                    );
                    ui.hit(x + 14., y + 349., 52., 42., "s/mute");
                }
                if cur != "Light" || b.brightness >= 0. {
                    label(ui, x + 83., y + 306., 24., "0", 14., MUT, false);
                    label(ui, x + 275., y + 306., 42., "100", 14., MUT, false);
                    number(ui, x + 190., y + 341., value);
                }
            }
            "Wifi" | "Bt" => {
                label(
                    ui,
                    x + 16.,
                    y + 12.,
                    214.,
                    if bt { "Bluetooth" } else { "Wi-Fi" },
                    21.,
                    FG,
                    true,
                );
                ui.toggle(
                    if bt { "b/power" } else { "w/wifi" },
                    x + 327.,
                    y + 17.,
                    on,
                    GOLD,
                );
                if !on || n == 0 {
                    label(
                        ui,
                        x + 172.,
                        y + 165.,
                        198.,
                        if !on {
                            "Off"
                        } else if bt {
                            "No devices"
                        } else {
                            "No networks"
                        },
                        15.,
                        MUT,
                        false,
                    )
                }
                if on {
                    for i in 0..n {
                        let cy = y + 90. + 68. * i as f32;
                        let (title, active, detail, id) = if bt {
                            let (j, d) = devices[i];
                            (
                                &d.name,
                                d.connected,
                                if d.battery >= 0. {
                                    format!("{:.0}%", 100. * d.battery)
                                } else {
                                    String::new()
                                },
                                format!("b/dev{j}"),
                            )
                        } else {
                            let (j, d) = nets[i];
                            (
                                &d.ssid,
                                d.active,
                                format!("{}%", d.signal),
                                format!("w/net{j}"),
                            )
                        };
                        if ui.hovered(x + 152., cy - 29., 215., 58.) {
                            ui.paint(|pm, _| {
                                rrect(pm, x + 152., cy - 29., 215., 58., 7., FG.a(0.065))
                            })
                        }
                        label(
                            ui,
                            x + 164.,
                            cy - if active { 19. } else { 10. },
                            151.,
                            title,
                            15.,
                            if active { GOLD } else { FG },
                            active,
                        );
                        if active {
                            label(ui, x + 164., cy + 1., 154., "Connected", 14., MUT, false)
                        }
                        right(ui, x + 361., cy - 9., &detail, MUT);
                        ui.hit(x + 150., cy - 32., 218., 64., &id);
                        let angle = [-1.02f32, -0.38, 0.36, 1.04][i];
                        let r = if bt {
                            [78., 103., 65., 90.]
                        } else {
                            [53., 65., 90., 103.]
                        }[i];
                        ui.hit(
                            x + 17. + angle.cos() * r,
                            y + 180. + angle.sin() * r,
                            24.,
                            24.,
                            id,
                        );
                    }
                }
                control(
                    ui,
                    x + 15.,
                    y + 356.,
                    350.,
                    if bt {
                        "Devices & pairing"
                    } else {
                        "All networks & VPN"
                    },
                    "details",
                    false,
                )
            }
            "Body" => {
                label(ui, x + 15., y + 13., 180., "Activity", 21., FG, true);
                right(ui, x + 364., y + 18., "Today", MUT);
                let (kcal, goal) = s.body.of("kcal");
                for (dx, name, value) in [
                    (
                        15.,
                        "Steps",
                        format!("{:.0} / {:.0}", s.body.steps(), crate::body::STEP_GOAL),
                    ),
                    (
                        205.,
                        "Calories",
                        if goal > 0. {
                            format!("{kcal:.0} / {goal:.0}")
                        } else {
                            format!("{kcal:.0}")
                        },
                    ),
                ] {
                    label(ui, x + dx, y + 293., 155., name, 14., MUT, false);
                    label(ui, x + dx, y + 314., 158., &value, 17., FG, true);
                }
                control(
                    ui,
                    x + 15.,
                    y + 356.,
                    350.,
                    "Nutrition & history",
                    "details",
                    false,
                );
            }
            "Power" => {
                label(ui, x + 15., y + 13., 170., "Battery", 21., FG, true);
                control(ui, x + 269., y + 9., 96., "Awake", "tile:awake", b.awake);
                if b.battery >= 0. {
                    number(ui, x + 97., y + 143., b.battery)
                }
                label(ui, x + 27., y + 202., 174., &time_left(s), 16., MUT, false);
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
                            y + 309.,
                            88.,
                            name,
                            &format!("mode:{i}"),
                            s.machine.profile_want.or(s.machine.profile) == Some(p),
                        )
                    }
                }
                control(
                    ui,
                    x + 15.,
                    y + 356.,
                    350.,
                    "Power history & backlight",
                    "details",
                    false,
                );
            }
            "Sys" => {
                label(ui, x + 15., y + 13., 172., "CPU threads", 21., FG, true);
                let m = &s.machine;
                let hint = pick
                    .and_then(|i| {
                        m.threads
                            .get(i)
                            .map(|l| format!("Thread {} · {:.0}%", i + 1, l * 100.))
                    })
                    .unwrap_or_else(|| format!("{} threads", b.cores.len()));
                right(ui, x + 363., y + 19., &hint, MUT);
                let n = b.cores.len().min(32);
                for i in 0..n {
                    if n <= 16 || i % 4 == 0 {
                        let tx = x + 24. + 332. * (i as f32 + 0.5) / n as f32;
                        ui.label(
                            tx - 13.,
                            y + 276.,
                            &(i + 1).to_string(),
                            crate::ui::text::Style::new(14., MUT).phase(false).center(),
                            Some(26.),
                        );
                    }
                }
                for (tx, k, v) in [
                    (14., "CPU", format!("{:.0}%", m.load * 100.)),
                    (
                        112.,
                        "Temp",
                        if m.temp < 0. {
                            "—".into()
                        } else {
                            format!("{:.0}°C", m.temp)
                        },
                    ),
                    (
                        209.,
                        "Memory",
                        format!(
                            "{:.1} / {:.0} GB",
                            m.mem.apps / 1048576.,
                            m.mem.total / 1048576.
                        ),
                    ),
                ] {
                    label(ui, x + tx, y + 300., 152., k, 14., MUT, false);
                    label(ui, x + tx, y + 320., 155., &v, 16., FG, true)
                }
                control(
                    ui,
                    x + 15.,
                    y + 356.,
                    350.,
                    "History & services",
                    "details",
                    false,
                );
            }
            "Phone" => {
                let p = &s.phone;
                label(ui, x + 59., y + 15., 158., "Phone", 21., FG, true);
                label(
                    ui,
                    x + 59.,
                    y + 42.,
                    210.,
                    if p.off {
                        "Phone link off"
                    } else if p.wifi {
                        "Wi-Fi"
                    } else if p.near {
                        "Bluetooth"
                    } else {
                        "Not connected"
                    },
                    14.,
                    MUT,
                    false,
                );
                control(ui, x + 259., y + 22., 105., "Settings", "details", false);
                label(ui, x + 16., y + 88., 148., "Messages", 17., FG, true);
                right(
                    ui,
                    x + 363.,
                    y + 90.,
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
                    label(
                        ui,
                        x + 16.,
                        y + 158.,
                        339.,
                        "No recent conversations",
                        15.,
                        MUT,
                        false,
                    )
                }
                for (i, t) in p.threads.iter().take(4).enumerate() {
                    let ty = y + 122. + i as f32 * 55.;
                    if ui.hovered(x + 12., ty, 356., 52.) {
                        ui.paint(|pm, _| rrect(pm, x + 12., ty, 356., 52., 7., FG.a(0.07)))
                    }
                    icon(
                        ui,
                        x + 34.,
                        ty + 26.,
                        art::BUBBLE,
                        3.,
                        if t.unread { GOLD } else { LILAC },
                        if t.unread { 2. } else { 0. },
                    );
                    label(ui, x + 62., ty + 4., 291., &t.name, 15., FG, true);
                    label(ui, x + 62., ty + 25., 291., &t.preview, 14., MUT, false);
                    ui.hit(x + 12., ty, 356., 52., format!("f/thread{i}"));
                }
                control(
                    ui,
                    x + 15.,
                    y + 356.,
                    350.,
                    "Open Messages",
                    "f/allchats",
                    false,
                )
            }
            _ => {}
        }
        if matches!(cur, "Light" | "Sound") {
            icon(ui, x + 339., y + 369., MORE, 3.2, MUT, 0.);
            ui.hit(
                x + 311.,
                y + 349.,
                54.,
                43.,
                if cur == "Light" {
                    "powerdetails"
                } else {
                    "details"
                },
            );
        }
        if let Some(plate) = plate {
            ui.paint(|pm, _| crate::toasts::lay(pm, &plate, x, y, 1. - alpha));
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
        ui.paint(|pm, _| {
            rrect(pm, 0., y, 412., H, 13., INK);
            fill(pm, 0., y + 15., 412., H - 15., INK);
            fill(pm, 392., y, 20., H, INK);
            rrect(pm, 0., y + H, W, 80., 13., Rgba::hex(0x191724));
            fill(pm, 0., y + H, W, 17., Rgba::hex(0x191724));
            fill(pm, 0., y + H, W, 1., TEXT.a(0.12));
        });
        rack(ui, st, cur, x + 413., y);
        let conversation = cur == "Phone" && st.phone.convo.is_some();
        if self.details || conversation {
            self.motion = Motion::default();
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
            let mut canvas = Pixmap::new(380, h as u32).unwrap();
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
                canvas.fill(tiny_skia::Color::TRANSPARENT);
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
                pm.draw_pixmap(
                    x as i32,
                    (y + header) as i32,
                    canvas.as_ref(),
                    &PixmapPaint::default(),
                    Transform::identity(),
                    None,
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
            self.overview(ui, st, cur, x, y);
        }
        deck(
            ui,
            st,
            x + 9.,
            y + H,
            ui.now.saturating_duration_since(self.opened).as_secs_f32(),
        )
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
        self.motion.settle();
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
        self.motion.active()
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
        let mut pm = Pixmap::new(680, 507).unwrap();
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
                assert_eq!(ui.y, 490.);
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
