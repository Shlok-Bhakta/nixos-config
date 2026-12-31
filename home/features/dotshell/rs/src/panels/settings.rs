// Settings: eight pages, each with its toy in a matrix of dots, what the page
// is about under it, and behind a button what it takes less often. The page
// list at the right and the music under it are the same on all of them.
use super::kit;
use super::phase::*;
use super::{body, bt, phone, sound, sys, wifi, Panel};
use crate::art;
use crate::machine::Profile;
use crate::state::State;
use crate::theme::*;
use crate::ui::dots::{grid, text_sized, text_sized_w};
use crate::ui::draw::Rgba;
use crate::ui::flow::{Curve, Glide};
use super::glyph::{self, Frame};
use crate::gfx::Canvas;

use crate::ui::{fill, rrect, Hit, Ui};
use crate::view::{keys, Cx, Key, Out, Pointer, BTN_LEFT};
use std::time::Instant;

/// The pages, in tab order, by the names `dotshell msg panel` and the rest
/// of the shell know them.
pub const PAGES: [&str; 8] = [
    "Light", "Sound", "Wifi", "Bt", "Power", "Sys", "Phone", "Body",
];

/// What a page keeps to itself: as a Panel its details, and these.
pub(super) trait Part: Panel {
    /// What it has under the toy on its main page.
    fn list(&mut self, _ui: &mut Ui, _st: &State) {}
    /// Something beside the page's switch, centred on (ui.x, ui.y).
    fn corner(&mut self, _ui: &mut Ui, _st: &State) {}
    /// Letters go to it.
    fn typing(&self, _st: &State) -> bool {
        false
    }
    /// Someone is on its list: the order it is in stays.
    fn hold(&mut self, _on: bool) {}
    /// The page is turned, or its details open: nothing is being typed.
    fn away(&mut self) {}
    /// What of its list is to be in sight now: where, and how tall.
    fn sight(&self, _st: &State) -> Option<(f32, f32)> {
        None
    }
}

/// The order to show `items` in, by index: as they come, or while `held` as
/// they were (`was`: their names, top to bottom), new ones under those.
pub(super) fn order<'a>(was: &mut Vec<String>, items: impl Iterator<Item = &'a str>, held: bool) -> Vec<usize> {
    let names: Vec<&str> = items.collect();
    let mut all: Vec<usize> = (0..names.len()).collect();
    if held {
        all.sort_by_key(|i| was.iter().position(|w| w == names[*i]).unwrap_or(usize::MAX));
    }
    *was = all.iter().map(|i| names[*i].to_string()).collect();
    all
}

/// A page's own part, and the prefix its ids go by.
fn build(page: &str, st: &mut State) -> Option<(&'static str, Box<dyn Part>)> {
    if matches!(page, "Power" | "Sys") {
        crate::machine::opened(st);
    }
    Some(match page {
        "Wifi" => ("w", Box::new(wifi::Wifi::default())),
        "Bt" => ("b", Box::new(bt::Bt::default())),
        "Sound" => ("s", Box::new(sound::Sound)),
        "Sys" => ("y", Box::new(sys::Sys)),
        "Phone" => ("f", Box::new(phone::Phone::new(st))),
        "Body" => ("d", Box::new(body::Body::new(st))),
        _ => return None,
    })
}

/// The page has something behind it.
fn detailed(page: &str) -> bool {
    matches!(page, "Sound" | "Wifi" | "Sys" | "Phone" | "Body")
}

/// A page as built (the first time it shows).
struct Page {
    name: &'static str,
    part: Option<(&'static str, Box<dyn Part>)>,
    /// Its list on the main page and its details, each where it was left.
    list: Scroll,
    inside: Scroll,
    /// The list as last drawn: switched off, it goes from there.
    last: Option<Shown>,
    /// How far it is there: what goes goes first, evenly.
    there: Option<Glide>,
}

/// What scrolls, as it is in its window.
struct Shown {
    canvas: Canvas,
    at: (f32, f32),
    total: f32,
    off: f32,
}

impl Shown {
    fn lay(&self, pm: &mut Canvas, a: f32) {
        let ((x, y), w, h) = (self.at, self.canvas.width() as f32, self.canvas.height() as f32);
        crate::cards::lay(pm, &self.canvas, x, y, a);
        kit::thumb(pm, x + w + 7., y, h, self.total, self.off, a);
    }
}

/// How far something is scrolled, and how far it goes; and the window it
/// showed through last (top, height).
#[derive(Clone, Copy)]
struct Scroll {
    off: f32,
    /// What is left of the way there.
    push: Glide,
    limit: f32,
    window: (f32, f32),
}

impl Default for Scroll {
    fn default() -> Scroll {
        Scroll { off: 0., push: Glide::still(0.), limit: 0., window: (0., 0.) }
    }
}

impl Scroll {
    /// How far it is now, on a whole pixel.
    fn at(&self, now: Instant) -> f32 {
        (self.off + self.push.get(now)).clamp(0., self.limit).round()
    }
    /// With a finger: at once.
    fn follow(&mut self, d: f32) {
        self.push = Glide::still(0.);
        self.off = (self.off + d).clamp(0., self.limit);
    }
    /// A notch, or a key.
    fn by(&mut self, d: f32, now: Instant) {
        let shown = self.at(now);
        self.off = (self.off + d).clamp(0., self.limit);
        self.push = Glide::still(shown - self.off);
        self.push.go(0., now, 0, kit::NOTCH_MS, Curve::Out);
    }
    /// Enough to have this much of it in sight.
    fn show(&mut self, y: f32, h: f32) {
        self.follow(0.);
        self.off = self.off.min(y).max(y + h - self.window.1).max(0.);
    }
}

/// Where the keyboard can go.
#[derive(Clone, Debug)]
struct Stop {
    id: String,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    /// Over what scrolls, in it (y is where it is in there), or under it.
    zone: u8,
}

pub struct Settings {
    pages: Vec<Page>,
    /// Looking behind the page.
    details: bool,
    /// The way there: 0 on the page, 1 behind it. Straight on, so that
    /// going back goes back the way it came.
    inside: Glide,
    /// The words up now (which page, and whether what is behind it), and how
    /// far they have come (rows()): others wait until these have gone the
    /// way they came, from wherever they were.
    said: (&'static str, bool),
    words: Glide,
    /// Those as last drawn, to go out by.
    picture: Option<Canvas>,
    grab: Option<(f32, f32, f32, bool)>,
    /// Two fingers are on the touchpad, and whether for what scrolls: as it
    /// was under them when they began.
    fingers: Option<bool>,

    /// What the keyboard is on (only after a key), what it can go to, and
    /// what it was on before the details opened.
    focus: Option<String>,
    /// The pointer has not moved since: what it happens to be on does not
    /// light up beside that.
    aside: bool,
    stops: Vec<Stop>,
    before: Option<String>,

    /// The page drawn last, for animating().
    shown: &'static str,

    /// The first frame drawn: the matrix boots, numbers count up and the
    /// rows come in from here.
    boot: Option<Instant>,
    /// The page the matrix shows, and the turn to it: when, and the matrix
    /// as it was the moment it began.
    page_now: &'static str,
    turn: Option<(Instant, Frame)>,
    /// How far the matrix is down from its usual place, and how much of the
    /// dial round it there is.
    down: Glide,
    sweep: Glide,
    /// The page whose toy that is, and whether it is switched on.
    on: (&'static str, bool),
    /// The matrix as last drawn.
    last: Frame,
    /// Values on their way to where the state says (levels, loads).
    eased: Vec<(&'static str, f32)>,
    loads: Vec<f32>,
    tick: Option<Instant>,
    /// The number on the dial counts up from here.
    counted: Option<Instant>,
    /// A profile that did not take is still showing it.
    failing: bool,
    joining: bool,
}

impl Settings {
    pub fn new(st: &mut State, page: &'static str) -> Settings {
        crate::machine::peek_profile(st);
        let mut s = Settings {
            pages: vec![],
            details: false,
            inside: Glide::still(0.),
            said: ("", false),
            words: Glide::still(0.),
            picture: None,
            sweep: Glide::still(0.),
            grab: None,
            fingers: None,
            focus: None,
            aside: false,
            stops: vec![],
            before: None,
            shown: page,
            boot: None,
            page_now: "",
            turn: None,
            down: Glide::still(lower(page)),
            last: Frame::default(),
            on: ("", true),
            eased: vec![],
            loads: vec![],
            tick: None,
            counted: None,
            failing: false,
            joining: false,
        };
        s.ensure(page, st);
        s
    }

    fn ensure(&mut self, page: &'static str, st: &mut State) {
        if !self.pages.iter().any(|p| p.name == page) {
            let part = build(page, st);
            self.pages.push(Page { name: page, part, list: Default::default(), inside: Default::default(), last: None, there: None });
        }
    }

    fn at(&mut self, page: &str) -> Option<&mut Page> {
        self.pages.iter_mut().find(|p| p.name == page)
    }

    fn part(&mut self, page: &str) -> Option<&mut Box<dyn Part>> {
        self.at(page)?.part.as_mut().map(|p| &mut p.1)
    }

    /// What scrolls now: the list on the page, or the view behind it.
    fn scrolled(&mut self, page: &str) -> Option<&mut Scroll> {
        let details = self.details;
        self.at(page).map(|p| if details { &mut p.inside } else { &mut p.list })
    }

    /// Whoever was typing is not any more.
    fn away(&mut self) {
        self.pages.iter_mut().filter_map(|p| p.part.as_mut()).for_each(|p| p.1.away());
    }

    /// Behind the page, or back. By the keyboard it finds its place again.
    fn go(&mut self, details: bool) {
        if details != self.details {
            self.details = details;
            self.away();
            self.focus = if details {
                self.before = self.focus.take();
                None
            } else {
                self.before.take()
            };
        }
    }

    fn switch(&mut self, page: &str, cx: &mut Cx) {
        let Some(page) = PAGES.iter().copied().find(|p| *p == page) else {
            return;
        };
        if page == current(cx.st) {
            return self.go(!self.details && detailed(page));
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

/// What the keyboard is on: as if under the pointer, and the line round it.
fn on(pm: &mut Canvas, x: f32, y: f32, w: f32, h: f32) {
    kit::lit(pm, x, y, w, h, kit::ROW_R, 1.);
    kit::focus(pm, x, y, w, h, kit::ROW_R);
}

/// Draws what scrolls through a window: a column `w` wide, its hits cut to
/// what shows and its places for the keyboard all noted. To be laid down.
#[allow(clippy::too_many_arguments)]
fn window(ui: &mut Ui, (x, y, w, h): (f32, f32, f32, f32), scroll: &mut Scroll, stops: &mut Vec<Stop>, focus: Option<&str>, prefix: &str, f: &mut dyn FnMut(&mut Ui)) -> Option<Shown> {
    let mut canvas = Canvas::new(w as u32, h as u32)?;
    let (off, hits) = loop {
        let off = scroll.at(ui.now);
        let pointer = ui.pointer.map(|(px, py)| (px - x, py - y)).filter(|p| p.1 >= 0. && p.1 < h);
        let mut sub = Ui::new(Some(&mut canvas), ui.text, 0., -off, w, pointer);
        sub.spacing = kit::STEP - kit::ROW;
        sub.now = ui.now;
        sub.anim = ui.anim.as_deref_mut();
        f(&mut sub);
        scroll.limit = (sub.y + off - h).max(0.).round();
        scroll.window = (y, h);
        wrap(&mut sub.hits, prefix);
        if off <= scroll.limit {
            let hits = std::mem::take(&mut sub.hits);
            if let Some(r) = focus.and_then(|f| hits.iter().find(|r| r.id == f)).cloned() {
                sub.paint(|pm, _| on(pm, r.x, r.y, r.w, r.h));
            }
            break (off, hits);
        }
        // The list shrank. Repeat with the new bottom in the window.
        scroll.follow(0.);
        canvas.clear();
    };
    for mut hit in hits {
        stops.push(Stop { id: hit.id.clone(), x: x + hit.x, y: hit.y + off, w: hit.w, h: hit.h, zone: 1 });
        let end = (hit.y + hit.h).min(h);
        hit.y = hit.y.max(0.);
        hit.h = end - hit.y;
        if hit.h > 0. {
            hit.x += x;
            hit.y += y;
            ui.hits.push(hit);
        }
    }
    Some(Shown { canvas, at: (x, y), total: h + scroll.limit, off })
}

const W: f32 = 680.;
/// The column's height, the same on every page (the music card is under it).
const H: f32 = 600.;
/// The whole card, music and all.
const CARD: f32 = H + 80.;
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
/// Its words: out, and the next in. (In details and out it is quicker.)
const OUT_MS: f32 = 110.;
const IN_MS: f32 = 260.;
/// Where the rows under the matrix start.
const LIST_Y: f32 = 382.;
/// In details and out again; and the matrix is gone this far on the way.
const INSIDE_MS: f32 = 220.;
const GONE: f32 = 0.6;
/// The button at a page's foot, and what ends over it (four rows).
const FOOT: f32 = H - 16. - kit::PILL;
const OVER_FOOT: f32 = LIST_Y + 4. * kit::STEP - 2.;
/// A page's column.
const COL: f32 = 380.;
/// Its left and right edges for what has no ground of its own.
const LEFT: f32 = kit::INSET;
const RIGHT: f32 = COL - kit::INSET;
/// How long a profile that did not take shows it.

/// How far down a page has its matrix: with nothing under it, in the middle.
fn lower(page: &str) -> f32 {
    if page == "Light" { 62. } else { 0. }
}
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
    } else if p.wifi {
        "On Wi-Fi"
    } else if p.near {
        "Over Bluetooth"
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
            wifi.map(|n| n.ssid.clone()).filter(|_| s.net.joining.is_none()).unwrap_or_else(|| {
                if s.net.joining.is_some() {
                    "Connecting…"
                } else if !s.net.wifi_on {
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
        let on = page == cur;
        let (hot, k) = kit::hover(ui, page, x - 7., top, 249., step);
        let (x0, top0) = (x, top);
        kit::cross(ui, page, on, (x - 12., top - 4., 262., step + 8.), &mut |ui, x, top, on| {
            let (x, top) = (x + 12., top + 4.);
            let cy = top + step * 0.5;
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
                if s.net.joining.is_some() {
                    super::kit::ring(ui, x + 225., cy, GOLD, 1.);
                } else if let Some(net) = wifi {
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
        });
        ui.hit(x0 - 7., top0, 249., step, format!("tab:{page}"));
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
    ui.paint(|pm, text| {
        let Some(mut c) = Canvas::new(24, 24) else { return };
        text.draw(&mut c, 0., 0., "%", crate::ui::text::Style::new(18., MUT), None);
        crate::cards::lay(pm, &c, left + tw + 5., y + 18., alpha);
    });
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

/// How much of a row there is, `yy` down a page whose words have come this
/// far: top to bottom, and going, the other way.
fn rows(w: f32, yy: f32) -> f32 {
    smooth((w - 0.45 * yy / H) / 0.55)
}
fn dial(page: &str) -> bool {
    matches!(page, "Light" | "Sound")
}

/// Draws `f` into its own layer at (ox, oy) and lays it down row by row
/// (lay_rows). Fully shown, it draws straight onto the card instead.
#[allow(clippy::too_many_arguments)]
fn staged(ui: &mut Ui, ox: f32, oy: f32, w: f32, h: f32, reveal: &dyn Fn(f32) -> f32, f: impl FnOnce(&mut Ui, f32, f32)) {
    if reveal(0.) >= 1. && reveal(h) >= 1. {
        return f(ui, ox, oy);
    }
    let Some(mut canvas) = Canvas::new(w.ceil() as u32, h.ceil() as u32) else { return };
    let hits = {
        let mut sub = Ui::new(Some(&mut canvas), ui.text, 0., 0., w, ui.pointer.map(|(px, py)| (px - ox, py - oy)));
        sub.now = ui.now;
        sub.anim = ui.anim.as_deref_mut();
        f(&mut sub, 0., 0.);
        sub.hits
    };
    for mut hit in hits {
        hit.x += ox;
        hit.y += oy;
        ui.hits.push(hit);
    }
    // (No slide with it: rows a pixel apart in it make the words waver.)
    ui.paint(|pm, _| pm.lay_rows(&canvas, ox.round() as i32, oy.round() as i32, reveal, 0.));
}

/// A network's place on the radar: stable per name, nudged off its
/// neighbours.
fn blips(s: &State, hot: Option<&str>) -> Vec<glyph::Blip> {
    let mut out: Vec<glyph::Blip> = vec![];
    for n in s.net.networks.iter().take(4) {
        let mut angle = glyph::hash_str(&n.ssid) * std::f32::consts::TAU;
        while out.iter().any(|b| {
            let d = (b.angle - angle).rem_euclid(std::f32::consts::TAU);
            d.min(std::f32::consts::TAU - d) < 0.55
        }) {
            angle += 0.6;
        }
        out.push(glyph::Blip { angle, signal: n.signal as f32 / 100., known: n.known, active: n.active, hot: hot.and_then(|h| h.strip_prefix("w/net:")) == Some(&n.ssid) });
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

/// A centred label.
fn centred(ui: &mut Ui, cx: f32, y: f32, w: f32, s: &str, size: f32, c: Rgba, bold: bool) {
    ui.label(cx - w / 2., y, s, crate::ui::text::Style::new(size, c).phase(bold).center(), Some(w));
}

/// The memory row under "Memory": always MEM_DOTS dots, 9 apart, inside the
/// column's right edge, and how many are lit.
const MEM_DOTS: usize = 15;
const MEM_X: f32 = 237.;
fn mem_dots(used_gb: f64, total_gb: f64) -> (usize, usize) {
    let share = (used_gb / total_gb).clamp(0., 1.);
    // Any use at all shows at least one dot.
    let lit = (share * MEM_DOTS as f64).round() as usize;
    (MEM_DOTS, if used_gb > 0.05 { lit.max(1) } else { lit })
}

/// Three readings side by side, each under its word.
fn reading(ui: &mut Ui, x: f32, y: f32, w: f32, name: &str, value: &str) {
    label(ui, x, y, w, name, 14., MUT, false);
    label(ui, x, y + 20., w, value, 17., FG, true);
}

/// The last while as columns of dots, across the page.
fn graph(ui: &mut Ui, x: f32, y: f32, values: &[f32]) {
    let cells = kit::columns(values, 60, 7, LILAC);
    ui.paint(|pm, _| grid(pm, x + LEFT, y, 60, &cells, 4., 2., GLOW, kit::GHOST));
}

impl Settings {
    /// One page's still layer: rows and controls around the matrix.
    fn page(&mut self, ui: &mut Ui, s: &State, cur: &str, x: f32, y: f32) {
        let b = &s.bar;
        let foot = y + FOOT;
        let mid = y + 28.;
        let more = |ui: &mut Ui, s: &str| kit::button(ui, x, foot, COL, s, "details", false);
        // How far a list that is switched on and off has come.
        let mut listed = 1.;
        match cur {
            "Light" => {
                if b.brightness < 0. {
                    centred(ui, x + MX, y + MY + lower(cur) + 150., 260., "Backlight unavailable", 16., MUT, false);
                } else {
                    ui.hit(x + MX - 164., y + MY + lower(cur) - 158., 328., 318., "drag:level");
                }
            }
            "Sound" => {
                let c = if b.muted { RED } else { MUT };
                kit::press(ui, "s/mute", x + RIGHT - 14., mid, if b.muted { MUTE } else { AUDIO }, 2.6, c, false);
                ui.hit(x + MX - 164., y + MY - 158., 328., 318., "drag:level");
                if s.sound.sinks.is_empty() {
                    centred(ui, x + MX, y + 434., 300., "No output", 15., MUT, false);
                }
                more(ui, "Microphone & apps");
            }
            "Wifi" | "Bt" => {
                let bt = cur == "Bt";
                let on = if bt { s.bt.on } else { s.net.wifi_on };
                let none = if bt { s.bt.devices.is_empty() } else { s.net.networks.is_empty() };
                // First what was there goes, then what is there comes.
                let to = if on && !none { 1. } else { 0. };
                let now = ui.now;
                let k = self.at(cur).map_or(to, |p| {
                    let g = p.there.get_or_insert(Glide::still(to));
                    if g.end() != to {
                        g.go(to, now, 0, 200, Curve::Even);
                    }
                    g.get(now)
                });
                listed = (2. * k - 1.).clamp(0., 1.);
                if !on || none {
                    let stuck = bt && !on && s.bt.stuck.is_some();
                    let why = if stuck { "Press the Bluetooth key on your keyboard" } else if !on { "Off" } else if bt { "No devices" } else if s.net.wired { "Wired" } else { "No networks" };
                    ui.paint(|pm, text| {
                        let Some(mut c) = Canvas::new(360, 24) else { return };
                        text.draw(&mut c, 0., 0., why, crate::ui::text::Style::new(15., if stuck { RED } else { MUT }).phase(false).center(), Some(360.));
                        crate::cards::lay(pm, &c, x + MX - 180., y + LIST_Y + 30., (1. - 2. * k).clamp(0., 1.));
                    });
                } else if !bt {
                    // The blips are buttons too.
                    for (n, bl) in s.net.networks.iter().zip(&blips(s, None)) {
                        let (u, w) = glyph::blip_at(bl);
                        let (bx, by) = (x + MX + u * glyph::PITCH, y + MY + w * glyph::PITCH);
                        ui.hit(bx - 12., by - 12., 24., 24., format!("w/net:{}", n.ssid));
                    }
                }
                ui.toggle(if bt { "b/power" } else { "w/wifi" }, x + RIGHT - 34., mid - 9., if bt { s.bt.switch() } else { on });
                if !bt {
                    more(ui, if s.net.vpns.is_empty() { "Traffic" } else { "VPN & traffic" });
                }
            }
            "Power" => {
                // Keep-awake, named for macOS's caffeinate (as the bar's cup is).
                // Held down (plugged in) it fills purple: super caffeinate.
                let (bx, by) = (x + COL - 108., mid - 17.);
                kit::button(ui, bx, by, 108., "Caffeinate", "tile:awake", b.awake);
                let k = ui.soft("purple", crate::coffee::purple(b, ui.now), crate::coffee::ease(b)).clamp(0., 1.);
                if k > 0. {
                    // (One picture over the other: words cannot be drawn faint.)
                    ui.paint(|pm, text| {
                        let Some(mut c) = Canvas::new(108, kit::PILL as u32) else { return };
                        rrect(&mut c, 0., 0., 108., kit::PILL, kit::ROW_R, Rgba::hex(0x12111c));
                        rrect(&mut c, 0., 0., 108., kit::PILL, kit::ROW_R, MAUVE.a(0.16));
                        crate::ui::rrect_border(&mut c, 0., 0., 108., kit::PILL, kit::ROW_R, MAUVE.a(0.6));
                        text.draw(&mut c, 0., 8., "Caffeinate", crate::ui::text::Style::new(14., MAUVE).phase(true).center(), Some(108.));
                        crate::cards::lay(pm, &c, bx, by, k);
                    });
                }
                let status = time_left(s);
                centred(ui, x + MX, y + LIST_Y + 4., 300., &status, 17., FG, true);
                // On battery or plugged in, only under "Full": an estimate
                // ("left", "to full"), "Charging" and "On battery" say it already.
                // Over the button: what holding it does, in the same place.
                let over = b.plugged && ui.hovered(bx, by, 108., kit::PILL);
                let k = ui.soft("holds", if over { 1. } else { 0. }, 200).clamp(0., 1.);
                let under = if status != "Full" { "" } else if b.charging { "Plugged in" } else { "On battery" };
                let holds = if b.lid { "Hold to let it sleep again" } else { "Hold to stay on with the lid shut" };
                if k <= 0. && !under.is_empty() {
                    centred(ui, x + MX, y + LIST_Y + 29., 300., under, 14., MUT, false);
                }
                for (what, k) in [(under, if k > 0. { 1. - 2. * k } else { 0. }), (holds, 2. * k - 1.)].into_iter().filter(|w| w.1 > 0. && !w.0.is_empty()) {
                    ui.paint(|pm, text| {
                        let Some(mut c) = Canvas::new(300, 24) else { return };
                        text.draw(&mut c, 0., 0., what, crate::ui::text::Style::new(14., MUT).phase(false).center(), Some(300.));
                        crate::cards::lay(pm, &c, x + MX - 150., y + LIST_Y + 29., k);
                    });
                }
                if b.battery >= 0. && !s.machine.battery_history.is_empty() {
                    graph(ui, x, y + 456., &s.machine.battery_series(60, crate::when::now(s)));
                }
                if s.machine.profiles {
                    self.profiles(ui, s, x, foot);
                }
            }
            "Sys" => {
                let m = &s.machine;
                // The thread under the pointer (the star shows how many).
                let pick = spoke_at(s, ui.pointer, x, y);
                if let Some(hint) = pick.and_then(|i| m.threads.get(i).map(|l| format!("Thread {} · {:.0}%", i + 1, l * 100.))) {
                    right(ui, x + RIGHT, mid - 9., &hint, GOLD);
                }
                let ry = y + LIST_Y + 4.;
                reading(ui, x + LEFT, ry, 90., "CPU", &format!("{:.0}%", m.load * 100.));
                reading(ui, x + 124., ry, 90., "Temp", &if m.temp < 0. { "—".into() } else { format!("{:.0}°C", m.temp) });
                reading(ui, x + MEM_X, ry, 150., "Memory", &format!("{:.1} / {:.0} GB", m.mem.apps / 1048576., m.mem.total / 1048576.));
                // Memory, as a share of a fixed row that fits under its column
                // whatever the total (a dot a gigabyte ran into the page list
                // past about 15 GB).
                let total = m.mem.total / 1048576.;
                if total > 0. {
                    let (n, used) = mem_dots(m.mem.apps / 1048576., total);
                    ui.paint(|pm, _| {
                        let at = |i: usize| x + MEM_X + 3. + i as f32 * 9.;
                        for i in 0..used {
                            crate::ui::draw::halo(pm, at(i), ry + 54., LILAC, 0.25, 3.5);
                        }
                        let row: Vec<_> = (0..n).map(|i| if i < used { pt(at(i), ry + 54., 2.6, LILAC) } else { pt(at(i), ry + 54., 2., DIM) }).collect();
                        draw(pm, 0., 0., &row);
                    });
                }
                graph(ui, x, y + 456., &m.history);
                // Something broke: which, and on to the rest of it.
                if let [first, rest @ ..] = sys::failed(&m.units).as_slice() {
                    let n = if rest.is_empty() { "Failed".to_string() } else { format!("{} failed", rest.len() + 1) };
                    kit::row_at(ui, x, foot - 6. - kit::ROW, COL, &sys::broken("failed", first, &n));
                }
                more(ui, "Threads & services");
            }
            "Body" => {
                let (kcal, goal) = s.body.of("kcal");
                let ry = y + LIST_Y + 4.;
                reading(ui, x + LEFT, ry, 170., "Steps", &format!("{:.0} / {:.0}", s.body.steps(), crate::body::STEP_GOAL));
                reading(ui, x + 214., ry, 150., "Calories", &if goal > 0. { format!("{kcal:.0} / {goal:.0}") } else { format!("{kcal:.0}") });
                more(ui, "Nutrition & history");
            }
            "Phone" => {
                let p = &s.phone;
                kit::button(ui, x + COL - 104., mid - 17., 104., "Settings", "details", false);
                // Where messages come from, headed, only when not the phone itself.
                if s.imsg.up || crate::imsg::on() {
                    label(ui, x + LEFT, y + LIST_Y - 8., 148., "Messages", 14., MUT, false);
                    right(ui, x + RIGHT, y + LIST_Y - 8., if s.imsg.up { "BlueBubbles" } else { "Mac offline" }, if s.imsg.up { GOLD } else { MUT });
                }
                if p.threads.is_empty() {
                    centred(ui, x + MX, y + LIST_Y + 50., 340., "No recent conversations", 15., MUT, false)
                }
                for (i, t) in p.threads.iter().take(3).enumerate() {
                    let ty = y + LIST_Y + 18. + i as f32 * 48.;
                    let id = format!("f/thread{i}");
                    let (_, k) = kit::hover(ui, &id, x, ty, COL, 46.);
                    ui.paint(|pm, _| kit::lit(pm, x, ty, COL, 46., kit::ROW_R, k));
                    icon(ui, x + LEFT + 10., ty + 23., art::BUBBLE, 3., if t.unread { GOLD } else { LILAC }, if t.unread { 2. } else { 0. });
                    label(ui, x + LEFT + 34., ty + 3., RIGHT - LEFT - 34., &t.name, 15., FG, true);
                    label(ui, x + LEFT + 34., ty + 23., RIGHT - LEFT - 34., &t.preview, 14., MUT, false);
                    ui.hit(x, ty, COL, 46., id);
                }
                kit::button(ui, x, foot, COL, "Open Messages", "f/allchats", false)
            }
            _ => {}
        }
        // The page's own: beside the switch, and under the matrix.
        let focus = self.focus.clone();
        let mut stops = std::mem::take(&mut self.stops);
        if let Some(Page { part: Some((prefix, part)), list, last, .. }) = self.at(cur) {
            let start = ui.hits.len();
            let (ux, uy) = (ui.x, ui.y);
            (ui.x, ui.y) = (x + RIGHT - 58., mid);
            part.corner(ui, s);
            (ui.x, ui.y) = (ux, uy);
            wrap(&mut ui.hits[start..], prefix);
            let area = match cur {
                "Sound" => Some((424., 424. + 3. * kit::STEP - 2.)),
                "Wifi" if s.net.wifi_on => Some((LIST_Y, OVER_FOOT)),
                "Bt" if s.bt.on => Some((LIST_Y, H - 20.)),
                "Body" => Some((448., FOOT - 10.)),
                _ => None,
            };
            if let Some((from, to)) = area {
                let over = ui.pointer.is_some_and(|(px, py)| px >= x && px < x + COL && py >= y + from && py < y + to);
                part.hold(over || focus.as_ref().is_some_and(|f| ["w/", "b/dev:", "b/more:", "b/join", "b/forget"].iter().any(|p| f.starts_with(p))));
                // (While it opens, so does the room for it.)
                if let Some((y, h)) = part.sight(s).filter(|_| part.animating(ui.now)) {
                    list.show(y, h);
                }
                *last = window(ui, (x, y + from, COL, to - from), list, &mut stops, focus.as_deref(), prefix, &mut |ui| part.list(ui, s));
            }
            if let Some(w) = last.as_ref().filter(|_| listed > 0.) {
                ui.paint(|pm, _| w.lay(pm, listed));
            }
        }
        self.stops = stops;
    }

    /// The four power profiles, each pill its name's width, the same padding
    /// in all and 8 between, across the page. Dim while one is being
    /// switched to; the one that did not take flashes red.
    fn profiles(&mut self, ui: &mut Ui, s: &State, x: f32, y: f32) {
        let m = &s.machine;
        let tw: Vec<f32> = Profile::ALL.iter().map(|p| ui.measure(p.label(), crate::ui::text::Style::new(14., FG), None).0).collect();
        let pad = ((COL - 3. * 8. - tw.iter().sum::<f32>()) / 8.).max(10.);
        let mut px = x;
        let dim = ui.ease("switching", if m.profile_want.is_some() { 1. } else { 0. }, kit::HOVER_MS).clamp(0., 1.);
        for (i, p) in Profile::ALL.into_iter().enumerate() {
            let w = (tw[i] + 2. * pad).round();
            // (The last ends where the column does.)
            let w = if i == 3 { x + COL - px } else { w };
            kit::button(ui, px, y, w, p.label(), &format!("mode:{i}"), m.profile_want.or(m.profile) == Some(p));
            if dim > 0. {
                ui.paint(|pm, _| rrect(pm, px, y, w, kit::PILL, kit::ROW_R, INK.a(0.45 * dim)));
            }
            if let Some((_, at)) = m.profile_failed.filter(|f| f.0 == p) {
                kit::failed(ui, px, y, w, kit::PILL, at);
            }
            px += w + 8.;
        }
    }

    /// The view behind a page: the way back and what the page's part has.
    fn behind(&mut self, ui: &mut Ui, st: &State, cur: &str, x: f32, y: f32) {
        let conversation = cur == "Phone" && st.phone.convo.is_some();
        if !conversation {
            let (_, k) = kit::hover(ui, "return", x, y + 8., 247., 38.);
            ui.paint(|pm, _| kit::lit(pm, x, y + 8., 247., 38., kit::ROW_R, k));
            icon(ui, x + LEFT + 5., y + 27., art::BACK, 2.9, GOLD, 1.);
            let title = match cur {
                "Wifi" if st.net.vpns.is_empty() => "Traffic",
                "Wifi" => "VPN & traffic",
                "Phone" => "Phone settings",
                "Body" => "Body",
                "Sys" => "System",
                _ => "Microphone & apps",
            };
            label(ui, x + LEFT + 24., y + 17., 210., title, 16., GOLD, true);
            ui.hit(x, y + 8., 247., 38., "return");
        }
        let head = if conversation { 16. } else { 56. };
        let focus = self.focus.clone();
        let mut stops = std::mem::take(&mut self.stops);
        if let Some(Page { part: Some((prefix, part)), inside, .. }) = self.at(cur) {
            let mut whole = Scroll::default();
            let scroll = if conversation { &mut whole } else { inside };
            if let Some(w) = window(ui, (x, y + head, COL, if conversation { CHAT_HEIGHT } else { H - head - 13. }), scroll, &mut stops, focus.as_deref(), prefix, &mut |ui| part.ui(ui, st)) {
                ui.paint(|pm, _| w.lay(pm, 1.));
            }
        }
        self.stops = stops;
    }

    /// Where the keyboard may go, from what was drawn: the scrolled things
    /// already in `stops`, and the rest of the hits.
    fn note_stops(&mut self, hits: &[Hit]) {
        let cur = self.page_now;
        let top = self.scrolled(cur).map_or(0., |s| s.window.0);
        for h in hits {
            if !self.stops.iter().any(|s| s.id == h.id) {
                self.stops.push(Stop { id: h.id.clone(), x: h.x, y: h.y, w: h.w, h: h.h, zone: if h.y < top { 0 } else { 2 } });
            }
        }
        self.stops.retain(|s| !s.id.starts_with("tab:") && !matches!(s.id.as_str(), "drag:level" | "f/msgs" | "f/draft" | "w/pw" | "w/who"));
        // As a page is read: line by line.
        let line = |s: &Stop| (s.zone, ((s.y + s.h / 2.) / 14.) as i32, s.x as i32);
        self.stops.sort_by_key(line);
        if self.focus.as_ref().is_some_and(|f| !self.stops.iter().any(|s| s.id == *f)) {
            self.focus = None;
        }
    }

    /// Which row of the page's list the pointer is on.
    fn row_under(&mut self, pointer: Option<(f32, f32)>, now: Instant) -> Option<String> {
        let (px, py) = pointer?;
        let cur = self.page_now;
        let list = self.at(cur)?.list;
        let inside = py >= list.window.0 && py < list.window.0 + list.window.1;
        let y = py - list.window.0 + list.at(now);
        let s = self.stops.iter().find(|s| inside && s.zone == 1 && px >= s.x && px < s.x + s.w && y >= s.y && y < s.y + s.h)?;
        Some(s.id.clone())
    }

    /// The keyboard on to something: it is brought into sight.
    fn focus_on(&mut self, stop: &Stop) {
        self.aside = true;
        self.focus = Some(stop.id.clone());
        let (y, h, cur) = (stop.y, stop.h, self.page_now);
        if let Some(s) = self.scrolled(cur).filter(|_| stop.zone == 1) {
            s.show(y, h);
        }
    }

    /// The next stop up or down from the one the keyboard is on: on another
    /// line, the nearest there; or along the line.
    fn beside(&self, dx: i32, dy: i32) -> Option<Stop> {
        let at = self.stops.iter().find(|s| Some(&s.id) == self.focus.as_ref())?;
        let mid = |s: &Stop| (s.x + s.w / 2., s.zone as f32 * 1e5 + s.y + s.h / 2.);
        let (ax, ay) = mid(at);
        let far = |s: &&Stop| {
            let (x, y) = mid(s);
            if dy != 0 { (y - ay) * dy as f32 * 100. + (x - ax).abs() / 100. } else { (x - ax) * dx as f32 }
        };
        self.stops
            .iter()
            .filter(|s| {
                let (x, y) = mid(s);
                if dy != 0 { (y - ay) * dy as f32 > 8. } else { (y - ay).abs() <= 8. && (x - ax) * dx as f32 > 1. }
            })
            .min_by(|a, b| far(a).total_cmp(&far(b)))
            .cloned()
    }

    /// A level a step up or down: the dial's, by the wheel or a key.
    fn step(&mut self, cur: &str, dir: i32, cx: &mut Cx) {
        if cur == "Sound" {
            cx.out.push(Out::Audio(crate::audio::Ask::Step(dir as f32 * 0.03)));
        } else if cx.st.bar.brightness >= 0. {
            let v = cx.st.bar.brightness + dir as f32 * 0.03;
            crate::machine::set_brightness(cx.st, cx.out, v)
        }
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
    fn toy(&mut self, s: &State, cur: &str, now: Instant, t: f32, dt: f32, count: f32, pointer: Option<(f32, f32)>, x: f32, y: f32) -> Frame {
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
            "Wifi" => {
                let hot = self.row_under(pointer, now);
                glyph::radar(&blips(s, hot.as_deref()), s.net.wifi_on, t)
            }
            "Bt" => {
                let hot = self.row_under(pointer, now);
                let moons: Vec<_> = s
                    .bt
                    .devices
                    .iter()
                    .take(4)
                    .map(|d| glyph::Moon { connected: d.connected, battery: d.battery, hot: hot.as_ref().is_some_and(|h| h.strip_prefix("b/dev:") == Some(&d.path)) })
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
            self.away();
            self.focus = None;
            self.before = None;
            self.grab = None;
            self.shown = page;
            // Its list from the top again: what is in use is there.
            if let Some(p) = self.at(page) {
                p.there = None;
                p.list = Scroll::default();
            }
        }
        self.ensure(page, cx.st)
    }
    fn room(&self) -> f32 {
        CARD
    }
    fn ui(&mut self, ui: &mut Ui, st: &State) {
        let (x, y) = (ui.x, ui.y - 16.);
        ui.y = y + H + 64.;
        if ui.pm.is_none() {
            return;
        }
        let cur = current(st);
        let now = ui.now;
        let behind = self.details || cur == "Phone" && st.phone.convo.is_some();
        let to = if behind { 1. } else { 0. };
        let first = self.boot.is_none();
        let boot = *self.boot.get_or_insert(now);
        if first {
            self.inside = Glide::still(to);
            self.said = (cur, behind);
            self.words.go(1., now, 0, REVEAL_MS as u64, Curve::Even);
        }
        // Each goes on from where it is: a shorter way takes less.
        let head = |g: &mut Glide, to: f32, ms: f32| {
            if g.end() != to {
                let left = (to - g.get(now)).abs();
                g.go(to, now, 0, (ms * left) as u64, Curve::Even);
            }
        };
        head(&mut self.inside, to, INSIDE_MS);
        if cur != self.page_now {
            if !first {
                // (Out of sight behind something, the matrix starts dark.)
                let from = if self.inside.get(now) >= GONE { Frame::default() } else { self.last.clone() };
                self.turn = Some((now, from));
                self.down.go(lower(cur), now, 0, TURN_MS as u64, Curve::Out);
            }
            self.page_now = cur;
        }
        let round = dial(cur) && !behind && (cur == "Sound" || st.bar.brightness >= 0.);
        if self.sweep.end() != if round { 1. } else { 0. } {
            self.sweep.go(if round { 1. } else { 0. }, now, 0, if round { COUNT_MS as u64 } else { 200 }, Curve::Out);
        }
        // The words up now are the ones to be, or go first.
        let inward = self.said.0 == cur && self.said.1 != behind;
        if self.said != (cur, behind) {
            head(&mut self.words, 0., if inward { 0.4 * INSIDE_MS } else { OUT_MS });
            if self.words.get(now) <= 0. {
                // (While the last page's number is still there, that keeps
                // the count it has.)
                if self.said.0 != cur {
                    self.counted = self.turn.as_ref().map(|t| t.0);
                }
                self.said = (cur, behind);
                self.picture = None;
                self.words.go(1., now, 0, if inward { 0.6 * INSIDE_MS } else { IN_MS } as u64, Curve::Even);
            }
        } else {
            head(&mut self.words, 1., IN_MS);
        }
        ui.paint(|pm, _| {
            rrect(pm, 0., y, 412., H, 13., INK);
            fill(pm, 0., y + 15., 412., H - 15., INK);
            fill(pm, 392., y, 20., H, INK);
            rrect(pm, 0., y + H, W, 80., 13., Rgba::hex(0x191724));
            fill(pm, 0., y + H, W, 17., Rgba::hex(0x191724));
            fill(pm, 0., y + H, W, 1., TEXT.a(0.12));
        });
        self.joining = st.net.joining.is_some();
        self.failing = cur == "Power" && st.machine.profile_failed.is_some_and(|f| crate::ui::anim::t(f.1, now, kit::FAIL_MS) < 1.);
        // Opening, the page list comes in top to bottom too.
        let rb = ms(boot, now) / REVEAL_MS;
        staged(ui, x + 401., y, 268., H, &move |yy: f32| rows(rb, yy), |sub, ox, oy| rack(sub, st, cur, ox + 12., oy));
        // The words, on a picture of their own.
        let here = self.said == (cur, behind);
        self.stops.clear();
        let mut coming: Vec<Hit> = vec![];
        if let Some(mut pane) = Canvas::new(412, H as u32) {
            // (Those to come, while others go, only say where the keyboard
            // can go.)
            let pointer = ui.pointer.map(|(px, py)| (px - x + 16., py - y)).filter(|_| here && !(self.aside && self.focus.is_some()));
            let mut sub = Ui::new(Some(&mut pane), ui.text, 16., 0., COL, pointer);
            sub.now = now;
            sub.anim = ui.anim.as_deref_mut().filter(|_| here);
            if behind {
                self.behind(&mut sub, st, cur, 16., 0.);
            } else {
                self.page(&mut sub, st, cur, 16., 0.);
            }
            let mut hits = std::mem::take(&mut sub.hits);
            // Where the keyboard is goes with the words. (What scrolls has
            // drawn its own.)
            if let Some(h) = hits.iter().find(|h| Some(&h.id) == self.focus.as_ref() && !self.stops.iter().any(|s| s.id == h.id)) {
                sub.paint(|pm, _| on(pm, h.x, h.y, h.w, h.h));
            }
            for hit in hits.iter_mut() {
                hit.x += x - 16.;
                hit.y += y;
            }
            // The pointer has only what is to be seen; the keyboard need not
            // wait.
            if here {
                ui.hits.extend(hits.iter().cloned());
            }
            coming = hits;
            self.stops.iter_mut().for_each(|s| s.x += x - 16.);
            if let Some(s) = self.scrolled(cur) {
                s.window.0 += y;
            }
            if here {
                self.picture = Some(pane);
            }
        }
        let w = self.words.get(now);
        if let Some(p) = self.picture.as_ref() {
            ui.paint(|pm, _| pm.lay_rows(p, (x - 16.) as i32, y as i32, &move |yy: f32| rows(w, yy), 0.));
        }
        let below = ui.hits.len();
        deck(ui, st, x + 9., y + H);
        self.note_stops(&[&coming, &ui.hits[below..]].concat());
        // (Not one of the words.)
        if let Some(h) = ui.hits[below..].iter().find(|h| Some(&h.id) == self.focus.as_ref()).cloned() {
            ui.paint(|pm, _| on(pm, h.x, h.y, h.w, h.h));
        }
    }
    fn alive(&self, now: Instant) -> bool {
        // The toys and the deck, but not behind a page.
        self.inside.end() < 1. || self.sweep.busy(now)
    }
    fn live(&mut self, ui: &mut Ui, st: &State) {
        let (x, y) = (ui.x, ui.y - 16.);
        let now = ui.now;
        let boot = *self.boot.get_or_insert(now);
        let t = ms(boot, now) / 1000.;
        let dt = self.tick.map_or(0., |p| ms(p, now) / 1000.).min(0.1);
        self.tick = Some(now);
        // The bloom breathes: slow, shallow.
        let breath = 1. + 0.16 * (t * std::f32::consts::TAU / 3.6).sin();
        ui.paint(|pm, _| deck_live(pm, st, x + 9., y + H, t, breath));
        let ip = self.inside.get(now);
        let cur = self.page_now;
        // Switched on or off, its toy goes over as from one page to another.
        let on = (cur, match cur { "Wifi" => st.net.wifi_on, "Bt" => st.bt.on, _ => true });
        if std::mem::replace(&mut self.on, on) == (cur, !on.1) {
            self.turn = Some((now, self.last.clone()));
        }
        let tp = self.turn.as_ref().map_or(1., |t| ms(t.0, now) / TURN_MS);
        // Numbers count up on opening, and again on a turn.
        let count = out(ms(self.turn.as_ref().map_or(boot, |t| t.0), now) / COUNT_MS);
        let my = y + MY + self.down.get(now).round();
        // Going behind, the matrix goes out from its rim in, as it came.
        if ip < GONE {
            let mut frame = self.toy(st, cur, now, t, dt, count, ui.pointer, x, y);
            if let Some((_, from)) = self.turn.as_ref().filter(|_| tp < 1.) {
                frame = glyph::dissolve(from, &frame, tp);
            }
            let (pb, there) = (ms(boot, now) / BOOT_MS, if ip > 0. { 1. - ip / GONE } else { 1. });
            // (The last dots shrink away, the first come out of nothing:
            // turned back just then, none is there for a frame.)
            let few = there * there;
            ui.paint(|pm, _| glyph::paint(pm, x + MX, my, &frame, &|i, j| glyph::boot(pb, i, j).min(if there < 1. { few * glyph::boot(there, i, j).min(1.) } else { 2. }), breath));
            self.last = frame;
        }
        // The dial sweeps in with the count and winds back; from one to the
        // other its knob goes over.
        let sweep = self.sweep.get(now);
        if dial(cur) {
            let v = level(st, cur);
            self.ease("rim", v, dt, 0.12);
        }
        if sweep > 0. {
            let v = self.eased.iter().find(|e| e.0 == "rim").map_or(0., |e| e.1);
            ui.paint(|pm, _| rim(pm, x + MX, my, RIM, v, sweep, breath));
        }
        // The number is words: it comes and goes with them.
        let (said, inside) = self.said;
        if dial(said) && !inside && (said == "Sound" || st.bar.brightness >= 0.) {
            let key = if said == "Light" { "light" } else { "sound" };
            let v = self.eased.iter().find(|e| e.0 == key).map_or(level(st, said), |e| e.1);
            number(ui, x + MX, my + NUM_Y - MY, v * out(ms(self.counted.unwrap_or(boot), now) / COUNT_MS), rows(self.words.get(now), NUM_Y));
        }
    }
    fn pointer(&mut self, ev: &Pointer, id: Option<&str>, cx: &mut Cx) -> bool {
        if let Pointer::Enter(..) | Pointer::Motion(..) = ev {
            self.aside = false;
        }
        // Two fingers: what there is to scroll goes with them. (Not over a
        // level, or the conversation: those take it by the notch.)
        if let Pointer::Pan { dy, lift, .. } = *ev {
            let lists = *self.fingers.get_or_insert(!id.is_some_and(|i| ["drag:", "tab:", "f/msgs", "f/newest"].iter().any(|p| i.starts_with(p))));
            if lift {
                self.fingers = None;
            }
            if let (true, Some(s)) = (lists, self.scrolled(current(cx.st))) {
                s.follow(-dy);
                cx.out.push(Out::Changed);
                return true;
            }
        }
        // Whoever points no longer goes by the keyboard.
        if let Pointer::Press { button: BTN_LEFT, .. } = ev {
            self.focus = None;
            self.before = None;
        }
        false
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
            "details" | "failed" => return self.go(true),
            "return" => return self.go(false),
            // Where it plays.
            "outputs" => {
                if current(cx.st) == "Sound" {
                    self.go(false);
                } else {
                    self.switch("Sound", cx);
                }
                return;
            }
            "tile:awake" => {
                use crate::dbus::Awake;
                crate::coffee::ask(cx, if cx.st.bar.awake { Awake::Off } else { Awake::On });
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
        let Some((prefix, rest)) = unwrap(id) else {
            return;
        };
        if let Some(page) = self.at(current(cx.st)) {
            // The phone's settings, its link page and back: each from the top.
            if matches!(id, "f/link" | "f/power") {
                page.inside = Scroll::default();
            }
            if let Some((_, p)) = page.part.as_mut().filter(|p| p.0 == prefix) {
                p.click(&rest, cx)
            }
        }
    }
    fn scroll(&mut self, id: &str, dir: i32, cx: &mut Cx) {
        let cur = current(cx.st);
        if id == "tab:Sound" || id == "drag:level" && cur == "Sound" {
            return self.step("Sound", dir, cx);
        }
        if id == "tab:Light" || id == "drag:level" && cur == "Light" {
            return self.step("Light", dir, cx);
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
        // A level under the pointer, or the conversation, which scrolls
        // itself; anything else scrolls what there is to scroll.
        if let Some((prefix, rest)) = unwrap(id).filter(|_| id.starts_with("drag:") || matches!(id, "f/msgs" | "f/newest")) {
            if let Some((_, p)) = self.at(cur).and_then(|p| p.part.as_mut()).filter(|p| p.0 == prefix) {
                p.scroll(&rest, dir, cx);
            }
        } else if let Some(s) = self.scrolled(cur) {
            s.by(dir as f32 * -54., cx.now);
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
        if let Some((_, p)) = self.at(current(cx.st)).and_then(|p| p.part.as_mut()).filter(|p| p.0 == prefix) {
            p.drag(&rest, frac, cx)
        }
    }
    fn key(&mut self, k: &Key, cx: &mut Cx) -> bool {
        let cur = current(cx.st);
        // What is being typed has the keys first.
        let typing = self.part(cur).is_some_and(|p| p.typing(cx.st));
        if typing && self.part(cur).is_some_and(|p| p.key(k, cx)) {
            return true;
        }
        if typing && cx.st.phone.convo.is_some() && cur == "Phone" {
            return false;
        }
        let dial = !self.details && matches!(cur, "Light" | "Sound");
        match k.code {
            // Back a step: Escape is out of all of it.
            keys::BACKSPACE if self.focus.is_some() => self.focus = None,
            keys::BACKSPACE if self.part(cur).is_some_and(|p| p.key(k, cx)) => {}
            keys::BACKSPACE if self.details => self.go(false),
            keys::TAB => {
                let n = self.stops.len();
                if n > 0 {
                    let at = self.stops.iter().position(|s| Some(&s.id) == self.focus.as_ref());
                    let i = match at {
                        Some(i) => (i + if k.shift { n - 1 } else { 1 }) % n,
                        None if k.shift => n - 1,
                        // (The way back is known: Backspace.)
                        None => usize::from(n > 1 && self.stops[0].id == "return"),
                    };
                    self.focus_on(&self.stops[i].clone());
                }
            }
            keys::UP | keys::DOWN => {
                let d = if k.code == keys::UP { -1 } else { 1 };
                if self.focus.is_some() {
                    match self.beside(0, d) {
                        Some(s) => self.focus_on(&s),
                        // Up off the first: back to turning pages.
                        None if d < 0 => self.focus = None,
                        None => {}
                    }
                } else if self.details {
                    if let Some(s) = self.stops.iter().find(|s| s.zone == 1).cloned() {
                        self.focus_on(&s);
                    } else if let Some(s) = self.scrolled(cur) {
                        s.by(54. * d as f32, cx.now);
                    }
                } else {
                    let i = PAGES.iter().position(|p| *p == cur).unwrap_or(0) as i32 + d;
                    if let Some(p) = usize::try_from(i).ok().and_then(|i| PAGES.get(i)) {
                        self.switch(p, cx);
                    }
                }
            }
            keys::LEFT | keys::RIGHT => {
                let d = if k.code == keys::LEFT { -1 } else { 1 };
                let on = self.focus.clone().unwrap_or_default();
                if on.starts_with("drag:") {
                    self.scroll(&on, d, cx);
                } else if let Some(s) = self.beside(d, 0) {
                    self.focus_on(&s);
                } else if dial {
                    self.step(cur, d, cx);
                }
            }
            keys::ENTER | keys::KPENTER | keys::SPACE => {
                let page = match cur {
                    _ if self.details => None,
                    _ if k.code != keys::SPACE => detailed(cur).then_some("details"),
                    "Sound" => Some("s/mute"),
                    "Wifi" => Some("w/wifi"),
                    "Bt" => Some("b/power"),
                    "Power" => Some("tile:awake"),
                    _ => None,
                };
                if let Some(id) = self.focus.clone().or(page.map(String::from)).filter(|i| !i.starts_with("drag:")) {
                    self.click(&id, cx);
                }
            }
            _ => return false,
        }
        cx.out.push(Out::Changed);
        true
    }
    fn paste(&mut self, t: &str, cx: &mut Cx) {
        if let Some(p) = self.part(current(cx.st)) {
            p.paste(t, cx)
        }
    }
    fn picture(&mut self, data: Vec<u8>, cx: &mut Cx) {
        if let Some(p) = self.part(current(cx.st)) {
            p.picture(data, cx)
        }
    }
    fn within(&mut self, ev: &Pointer, id: Option<&str>, cx: &mut Cx) -> bool {
        let id = id.and_then(unwrap).filter(|i| i.0 == "f").map(|i| i.1);
        self.part(current(cx.st)).is_some_and(|p| p.within(ev, id.as_deref(), cx))
    }
    fn inert(&self, id: &str) -> bool {
        matches!(id, "f/chat" | "f/msgs" | "f/held" | "f/draft")
    }
    fn animating(&self, now: Instant) -> bool {
        let busy = |since: Option<Instant>, ms: f32| since.is_some_and(|s| now.saturating_duration_since(s).as_secs_f32() * 1000. < ms);
        busy(self.boot, REVEAL_MS)
            || [&self.inside, &self.words, &self.down].iter().any(|g| g.busy(now))
            || self.said != (self.page_now, self.inside.end() > 0.)
            || self.failing
            || self.joining
            || self.pages.iter().any(|p| p.name == self.shown && (p.list.push.busy(now) || p.inside.push.busy(now) || p.there.is_some_and(|g| g.busy(now))))
            // (The phone rings only behind its page.)
            || self.pages.iter().find(|p| p.name == self.shown && (self.details || p.name != "Phone")).and_then(|p| p.part.as_ref()).is_some_and(|p| p.1.animating(now))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Open;
    use crate::ui::text::Text;
    use crate::view::View;
    use std::time::Duration;

    /// The dropdown as the app runs it, a frame at a time.
    struct Desk {
        st: State,
        text: Text,
        view: Box<dyn View>,
        now: Instant,
        pm: Canvas,
        told: Vec<Out>,
    }

    impl Desk {
        fn new(page: &'static str) -> Desk {
            let mut st = State::demo();
            st.open = Some(Open { panel: page.into(), monitor: "DEMO".into(), x: 1700., fresh: true });
            let view = crate::panels::make(page, &mut st, true).unwrap();
            let mut d = Desk { st, text: Text::default(), view, now: Instant::now(), pm: Canvas::new(1, 1).unwrap(), told: vec![] };
            d.run(70);
            d
        }
        fn cx<R>(&mut self, f: impl FnOnce(&mut dyn View, &mut Cx) -> R) -> R {
            f(self.view.as_mut(), &mut Cx { st: &mut self.st, text: &mut self.text, out: &mut self.told, now: self.now, screen_w: 1920., screen_h: 1080. })
        }
        fn frame(&mut self) {
            self.now += Duration::from_millis(16);
            let (w, h) = self.cx(|v, cx| v.size(cx));
            let mut pm = Canvas::new(w, h).unwrap();
            self.cx(|v, cx| v.draw(cx, &mut pm));
            self.pm = pm;
        }
        fn run(&mut self, frames: u32) {
            (0..frames).for_each(|_| self.frame());
        }
        /// Frames until nothing is on its way but the toys (at most 100).
        fn settle(&mut self) {
            self.run(60);
        }
        fn press(&mut self, id: &str) {
            let (x, y, w, h) = crate::panels::find_hit(self.view.hits(), id).unwrap_or_else(|| panic!("no {id}"));
            let (x, y, button) = (x + w / 2., y + h / 2., BTN_LEFT);
            self.cx(|v, cx| {
                v.pointer(cx, &Pointer::Motion(x, y));
                v.pointer(cx, &Pointer::Press { x, y, button });
                v.pointer(cx, &Pointer::Release { x, y, button });
            });
        }
        fn key(&mut self, code: u32) {
            self.cx(|v, cx| v.key(cx, &Key { code, ch: None, ctrl: false, shift: false, alt: false, logo: false }));
            self.frame();
        }
        fn has(&self, id: &str) -> bool {
            self.view.hits().iter().any(|h| h.id == id)
        }
        /// The keyboard is on this: it is lit there, and Enter would press it.
        fn focus_is(&mut self, id: &str) -> bool {
            let Some((x, y, w)) = self.view.hits().iter().rfind(|h| h.id == id).map(|h| (h.x, h.y, h.w)) else { return false };
            let px = self.pm.pixmap().unwrap();
            let p = px.pixel((x + w / 2.) as u32, y as u32).unwrap();
            p.red() > 200 && p.blue() < 170
        }
        fn page(&self) -> &str {
            &self.st.open.as_ref().unwrap().panel
        }
        /// What was asked for since the last look, as it prints.
        fn asked(&mut self) -> Vec<String> {
            std::mem::take(&mut self.told).into_iter().filter(|o| !matches!(o, Out::Changed)).map(|o| format!("{o:?}")).collect()
        }
        /// How much gold line (the keyboard's) there is.
        fn focus(&self) -> usize {
            self.pm.pixmap().unwrap().pixels().chunks(680).filter(|r| r.windows(24).any(|w| w.iter().all(|p| p.red() > 200 && p.green() > 180 && p.blue() < 170))).count()
        }
    }

    impl Desk {
        /// The mean light (0-255) of a part of the dropdown.
        fn light(&self, x: u32, y: u32, w: u32, h: u32) -> f32 {
            let px = self.pm.pixmap().unwrap();
            let sum: u32 = (y..y + h).flat_map(|y| (x..x + w).map(move |x| (x, y))).map(|(x, y)| px.pixel(x, y).unwrap()).map(|p| p.red() as u32 + p.green() as u32 + p.blue() as u32).sum();
            sum as f32 / (3 * w * h) as f32
        }
    }

    /// The line round what the keyboard is on is of that page: it waits for
    /// its words, and goes with them.
    #[test]
    fn the_keyboards_place_comes_and_goes_with_the_words() {
        let mut d = Desk::new("Sound");
        d.key(keys::TAB);
        while !d.focus_is("details") {
            d.key(keys::TAB);
        }
        d.settle();
        let whole = d.focus();
        assert!(whole > 0);
        d.key(keys::ENTER);
        d.settle();
        // Back: at first only the words from behind the page are there.
        d.key(keys::BACKSPACE);
        let mut n = 0;
        while !d.has("details") {
            assert_eq!(d.focus(), 0, "frame {n}");
            d.frame();
            n += 1;
        }
        assert!(n >= 3);
        d.settle();
        assert_eq!(d.focus(), whole);
    }

    #[test]
    fn a_number_still_there_does_not_start_again() {
        let mut d = Desk::new("Sound");
        d.settle();
        // Which columns its digits are in: other digits, other columns.
        let digits = |d: &Desk| {
            let col: Vec<f32> = (160..232).map(|x| (376..422).map(|y| d.light(x, y, 1, 1)).fold(0., f32::max)).collect();
            let most = col.iter().copied().fold(0., f32::max);
            col.iter().map(|v| if *v > most / 2. { '#' } else { '.' }).collect::<String>()
        };
        let whole = digits(&d);
        // (After that it is gone, and what comes back counts up.)
        for frames in 1..5 {
            d.press("tab:Wifi");
            d.run(frames);
            d.press("tab:Sound");
            for k in 0..40 {
                d.frame();
                // (A dot's soft edge may be in or out.)
                let is = digits(&d);
                let off = is.bytes().zip(whole.bytes()).filter(|(a, b)| a != b).count();
                assert!(off < 5, "{frames}: frame {k}\n{is}\n{whole}");
            }
        }
    }

    /// The % goes with its number, not at once after it.
    #[test]
    fn the_percent_sign_fades_with_the_digits() {
        let mut d = Desk::new("Sound");
        d.settle();
        let sign = |d: &Desk| d.light(MX as u32 + 48, 398, 18, 20);
        d.press("tab:Sys");
        let mut seen = vec![sign(&d)];
        for _ in 0..12 {
            d.frame();
            seen.push(sign(&d));
        }
        let all = seen[0] - seen[12];
        assert!(all > 5., "{seen:?}");
        let most = seen.windows(2).map(|w| w[0] - w[1]).fold(0., f32::max);
        assert!(most < 0.5 * all, "{seen:?}");
    }

    /// Turned back when only its middle would be there, the matrix is not.
    #[test]
    fn no_dot_is_there_for_a_frame() {
        let mut d = Desk::new("Sys");
        // (Its middle dot, where the details have nothing.)
        let middle = |d: &Desk| d.light(MX as u32 + 14, MY as u32 + 12, 4, 4);
        assert!(middle(&d) > 60.);
        d.press("details");
        d.settle();
        let dark = middle(&d);
        assert!(dark < 20., "{dark}");
        for frames in 1..12 {
            d.key(keys::BACKSPACE);
            d.run(frames);
            let mut seen = vec![middle(&d) - dark];
            d.key(keys::ENTER);
            for _ in 0..12 {
                seen.push(middle(&d) - dark);
                d.frame();
            }
            d.settle();
            // It is 70 bright; it never gets there, or goes, in a frame or two.
            let most = seen.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0., f32::max);
            assert!(most < 30., "{frames}: {seen:?}");
        }
    }

    #[test]
    fn the_profiles_dim_and_light_up_without_a_jump() {
        let mut d = Desk::new("Power");
        d.settle();
        let pills = |d: &Desk| d.light(20, FOOT as u32 + 15, 360, 32);
        let whole = pills(&d);
        d.st.machine.profile_want = Some(Profile::Performance);
        d.cx(|v, _| v.invalidate());
        let mut seen = vec![whole];
        for _ in 0..12 {
            d.frame();
            seen.push(pills(&d));
        }
        let all = whole - seen[12];
        assert!(all > 1., "{seen:?}");
        let most = seen.windows(2).map(|w| w[0] - w[1]).fold(0., f32::max);
        assert!(most < 0.75 * all, "{seen:?}");
    }

    /// While the last page's words go, the next one's controls are not to be
    /// clicked unseen; the keyboard may go to them already.
    #[test]
    fn a_page_to_come_takes_no_clicks() {
        let mut d = Desk::new("Sound");
        d.settle();
        let mute = crate::panels::find_hit(d.view.hits(), "s/mute").unwrap();
        d.press("tab:Wifi");
        d.asked();
        let mut n = 0;
        loop {
            d.frame();
            if d.has("w/wifi") {
                break;
            }
            assert!(!d.has("s/mute") && !d.has("w/net:Lanternhouse 5G"));
            let (x, y, button) = (mute.0 + mute.2 / 2., mute.1 + mute.3 / 2., BTN_LEFT);
            d.cx(|v, cx| {
                v.pointer(cx, &Pointer::Press { x, y, button });
                v.pointer(cx, &Pointer::Release { x, y, button });
            });
            n += 1;
        }
        assert!(n >= 4 && d.asked().is_empty());
        // Space, right after the turn, is this page's switch.
        d.press("tab:Bt");
        d.key(keys::SPACE);
        assert_eq!(d.asked(), ["Bt(TogglePower)"]);
    }

    /// Everything that could be done on a page or behind it before the pages
    /// were laid out anew, and where it is now (CONTROLS.md).
    #[test]
    fn nothing_that_could_be_done_is_out_of_reach() {
        for (page, main, behind) in [
            ("Light", &["drag:level"][..], &[][..]),
            ("Sound", &["drag:level", "s/mute", "s/sink0", "s/sink1", "s/sink2", "details"], &["s/micmute", "drag:s/mic", "s/source0", "s/source1", "s/sink3", "s/sink4"]),
            ("Wifi", &["w/wifi", "w/net:Lanternhouse 5G", "w/net:eduroam", "details"], &["w/vpn0", "w/vpn1"]),
            ("Bt", &["b/power", "b/scan", "b/dev:Headphones", "b/dev:Phone"], &[]),
            ("Power", &["tile:awake", "mode:0", "mode:1", "mode:2", "mode:3"], &[]),
            ("Sys", &["failed", "details"], &[]),
            ("Phone", &["f/thread0", "f/thread2", "f/allchats", "details"], &["f/link", "f/dismiss0", "f/file0", "f/mirror", "f/share"]),
            ("Body", &["details"], &[]),
        ] {
            let mut d = Desk::new(page);
            for name in ["Dock", "Television"] {
                d.st.sound.sinks.push(crate::audio::Device { name: name.into(), label: name.into(), active: false, monitor: None });
            }
            d.cx(|v, _| v.invalidate());
            d.frame();
            let common = PAGES.iter().map(|p| format!("tab:{p}")).chain(["prev", "play", "next", "drag:seek", "outputs"].map(String::from));
            for id in common.chain(main.iter().map(|s| s.to_string())) {
                assert!(d.has(&id), "{page}: no {id}");
            }
            assert_eq!(d.has("details"), detailed(page));
            if detailed(page) {
                d.press("details");
                d.settle();
                for id in behind.iter().chain(&["return", "play", "tab:Light"]) {
                    assert!(d.has(id), "behind {page}: no {id}");
                }
                // Not a second list of what the page has.
                assert!(!d.has("f/thread0") && !d.has("w/net:Lanternhouse 5G") && !d.has("s/sink0"));
            }
        }
        // The phone's link page.
        let mut d = Desk::new("Phone");
        d.press("details");
        d.settle();
        d.press("f/link");
        d.settle();
        for id in ["f/link", "f/power", "f/ts0", "f/ts1", "f/forget0", "f/audio"] {
            assert!(d.has(id), "no {id}");
        }
    }

    #[test]
    fn the_keyboard_turns_pages_and_works_the_dials() {
        let mut d = Desk::new("Light");
        d.key(keys::UP);
        assert_eq!(d.page(), "Light");
        let was = d.st.bar.brightness;
        d.key(keys::RIGHT);
        assert!((d.st.bar.brightness - was - 0.03).abs() < 1e-4);
        d.asked();
        d.key(keys::DOWN);
        assert_eq!(d.page(), "Sound");
        d.key(keys::LEFT);
        d.key(keys::SPACE);
        assert_eq!(d.asked(), ["Audio(Step(-0.03))", "Audio(ToggleMute)"]);
        // In and out again; the frame after says nothing of it.
        d.key(keys::ENTER);
        d.settle();
        assert!(d.has("return") && !d.has("details"));
        d.key(keys::BACKSPACE);
        d.settle();
        assert!(d.has("details") && d.asked().is_empty());
        for (page, does) in [("Wifi", "Net(ToggleWifi)"), ("Bt", "Bt(TogglePower)"), ("Power", "Bus(Awake(On))")] {
            d.key(keys::DOWN);
            assert_eq!(d.page(), page);
            d.key(keys::SPACE);
            assert_eq!(d.asked(), [does]);
        }
        (0..5).for_each(|_| d.key(keys::DOWN));
        assert_eq!(d.page(), "Body");
        d.asked();
        d.key(keys::ESC);
        assert_eq!(d.asked(), ["Away"]);
    }

    #[test]
    fn the_keyboard_goes_through_a_page_and_shows_where_it_is() {
        let mut d = Desk::new("Wifi");
        for i in 0..6 {
            d.st.net.networks.push(crate::net::Network { ssid: format!("more {i}"), signal: 20, secure: true, enterprise: false, active: false, known: false });
        }
        d.cx(|v, _| v.invalidate());
        d.settle();
        // (A list longer than its window: only what shows can be clicked.)
        assert!(d.has("w/net:eduroam") && !d.has("w/net:more 0") && d.focus() == 0);
        d.key(keys::TAB);
        assert!(d.focus() > 0);
        // Down past the end of the window brings the rest into it.
        (0..10).for_each(|_| d.key(keys::DOWN));
        assert!(d.has("w/net:more 5") && !d.has("w/net:more 0"));
        d.asked();
        d.key(keys::ENTER);
        d.settle();
        // It wants a password, right there; letters go to it.
        assert!(d.has("w/pw"));
        for c in ['h', 'i', ' '] {
            d.cx(|v, cx| v.key(cx, &Key { code: 0, ch: Some(c), ctrl: false, shift: false, alt: false, logo: false }));
        }
        d.key(keys::ENTER);
        assert_eq!(d.asked(), ["Net(Connect(\"more 5\", Some((typed))))"]);
        d.settle();
        // Backspace goes back a step at a time.
        d.key(keys::DOWN);
        d.key(keys::ENTER);
        d.settle();
        assert!(d.has("return") && d.focus() == 0);
        d.key(keys::TAB);
        d.key(keys::ENTER);
        assert_eq!(d.asked(), ["Net(ToggleVpn(\"home\"))"]);
        d.key(keys::BACKSPACE);
        assert!(d.focus() == 0 && d.has("return"));
        d.key(keys::BACKSPACE);
        d.settle();
        // Back on the button it went in by.
        assert!(d.has("details") && d.focus() > 0);
        d.key(keys::BACKSPACE);
        assert!(d.focus() == 0 && d.asked().is_empty());
        d.key(keys::ESC);
        assert_eq!(d.asked(), ["Away"]);
        // The pointer takes over.
        d.key(keys::TAB);
        d.press("w/net:more 5");
        d.frame();
        assert_eq!(d.focus(), 0);
    }

    fn network(ssid: &str, signal: i32) -> crate::net::Network {
        crate::net::Network { ssid: ssid.into(), signal, secure: true, enterprise: false, active: false, known: false }
    }

    impl Desk {
        /// (The row, not the network's blip on the radar.)
        fn hit(&self, id: &str) -> (f32, f32, f32, f32) {
            self.view.hits().iter().rfind(|h| h.id == id).map(|h| (h.x, h.y, h.w, h.h)).unwrap_or_else(|| panic!("no {id}"))
        }
        fn type_in(&mut self, s: &str) {
            for c in s.chars() {
                self.cx(|v, cx| v.key(cx, &Key { code: 0, ch: Some(c), ctrl: false, shift: false, alt: false, logo: false }));
            }
        }
        fn changed(&mut self, f: impl FnOnce(&mut State)) {
            f(&mut self.st);
            self.view.invalidate();
        }
    }

    #[test]
    fn what_is_typed_has_all_the_keys_until_it_is_out_of_sight() {
        let mut d = Desk::new("Wifi");
        d.changed(|st| st.net.networks.push(network("new", 20)));
        d.settle();
        d.cx(|v, cx| v.pointer(cx, &Pointer::Scroll { x: 200., y: 500., dir: -1 }));
        d.settle();
        d.press("w/net:new");
        d.settle();
        d.type_in("secret");
        for code in [keys::UP, keys::DOWN, keys::TAB, keys::LEFT, keys::RIGHT] {
            d.key(code);
            assert!(d.page() == "Wifi" && d.has("w/pw") && d.focus() == 0, "{code}");
        }
        d.asked();
        d.key(keys::ENTER);
        assert_eq!(d.asked(), ["Net(Connect(\"new\", Some((typed))))"]);
        // Behind the page, or on another, it is over.
        for away in ["details", "tab:Bt"] {
            d.press("w/net:new");
            d.settle();
            d.type_in("sec");
            d.press(away);
            d.settle();
            d.type_in("ret");
            d.key(keys::ENTER);
            assert!(!d.asked().iter().any(|a| a.contains("Connect")), "{away}");
            d.press(if away == "details" { "return" } else { "tab:Wifi" });
            d.settle();
            assert!(!d.has("w/pw"), "{away}");
            d.cx(|v, cx| v.pointer(cx, &Pointer::Scroll { x: 200., y: 500., dir: -1 }));
            d.settle();
        }
    }

    #[test]
    fn a_row_stays_under_the_pointer_and_the_keyboard() {
        let mut d = Desk::new("Wifi");
        d.settle();
        let sort = |st: &mut State| st.net.networks.reverse();
        // Pressed on one; the list is read anew; let go: still that one.
        let (x, y, w, h) = d.hit("w/net:Lanternhouse");
        let (px, py) = (x + w - 60., y + h / 2.);
        if d.st.net.networks[1].ssid != "Lanternhouse" {
            panic!();
        }
        d.cx(|v, cx| {
            v.pointer(cx, &Pointer::Motion(px, py));
            v.pointer(cx, &Pointer::Press { x: px, y: py, button: BTN_LEFT })
        });
        d.changed(sort);
        d.settle();
        d.asked();
        d.cx(|v, cx| v.pointer(cx, &Pointer::Release { x: px, y: py, button: BTN_LEFT }));
        assert_eq!(d.asked(), ["Net(Connect(\"Lanternhouse\", None))"]);
        // Off the list it is as it should be.
        d.cx(|v, cx| v.pointer(cx, &Pointer::Motion(560., 300.)));
        d.settle();
        assert_ne!(d.hit("w/net:Lanternhouse").1, y);
        d.cx(|v, cx| v.pointer(cx, &Pointer::Leave));
        // By the keyboard: it is on the same one, in the same place.
        while !d.focus_is("w/net:riverside-guest") {
            d.key(keys::TAB);
        }
        let at = d.hit("w/net:riverside-guest");
        d.changed(sort);
        d.settle();
        assert!(d.focus_is("w/net:riverside-guest") && d.hit("w/net:riverside-guest") == at);
        d.asked();
        d.key(keys::ENTER);
        assert_eq!(d.asked(), ["Net(Connect(\"riverside-guest\", None))"]);
        // So with Bluetooth's.
        let mut d = Desk::new("Bt");
        d.settle();
        let (x, y, w, h) = d.hit("b/dev:Mouse");
        let (px, py) = (x + w - 20., y + h / 2.);
        d.cx(|v, cx| v.pointer(cx, &Pointer::Motion(px, py)));
        d.changed(|st| st.bt.devices.reverse());
        d.settle();
        assert_eq!(d.hit("b/dev:Mouse"), (x, y, w, h));
    }

    #[test]
    fn a_network_that_would_not_be_joined_asks_again() {
        let mut d = Desk::new("Wifi");
        d.settle();
        let (x, y, _, h) = d.hit("w/net:Lanternhouse");
        let row = |d: &Desk| d.light(x as u32 + 25, y as u32, 90, h as u32) - d.light(x as u32 + 180, y as u32, 60, h as u32);
        let red = |d: &Desk| d.pm.pixmap().unwrap().pixel(x as u32 + 60, y as u32 + 1).map(|p| p.red() as i32 - p.blue() as i32).unwrap();
        let whole = row(&d);
        d.changed(|st| st.net.joining = Some("Lanternhouse".into()));
        d.settle();
        // It can be read as well as before, and a light goes round until it is over.
        assert!(row(&d) > 0.8 * whole, "{whole} {}", row(&d));
        let ring = |d: &Desk| (0..18).flat_map(|i| (0..18).map(move |j| (i, j))).map(|(i, j)| d.pm.pixmap().unwrap().pixel(x as u32 + 6 + i, y as u32 + 10 + j).unwrap().red() as u32 * (i + 18 * j)).sum::<u32>();
        let before = ring(&d);
        d.run(12);
        assert_ne!(before, ring(&d));
        // A click there does nothing.
        d.asked();
        d.press("w/net:Lanternhouse");
        assert!(d.asked().is_empty());
        let now = d.now;
        d.changed(|st| {
            st.net.joining = None;
            st.net.refused = Some(crate::join::Refused { ssid: "Lanternhouse".into(), at: now, ask: true });
        });
        d.run(8);
        assert!(red(&d) > 8, "{}", red(&d));
        d.settle();
        assert!(red(&d) < 0 && d.has("w/pw"));
        d.type_in("another");
        d.key(keys::ENTER);
        assert_eq!(d.asked(), ["Net(Connect(\"Lanternhouse\", Some((typed))))"]);
        d.settle();
        // Said once: it does not open by itself later on.
        d.press("tab:Bt");
        d.settle();
        d.press("tab:Wifi");
        d.settle();
        assert!(!d.has("w/pw"));
    }

    /// What can be done with a saved network opens under it, and forgetting
    /// one takes two clicks.
    #[test]
    fn a_saved_network_opens_for_the_rest() {
        let mut d = Desk::new("Wifi");
        d.settle();
        d.press("w/net:Lanternhouse 5G");
        d.settle();
        assert!(d.has("w/off") && d.has("w/forget") && !d.has("w/join"));
        // Another one's in its place.
        d.press("w/more:Lanternhouse");
        d.settle();
        assert!(d.has("w/join") && !d.has("w/off"));
        d.asked();
        d.press("w/show");
        assert_eq!(d.asked(), ["Net(Show(Some(\"Lanternhouse\")))"]);
        d.changed(|st| st.net.shown = Some(("Lanternhouse".into(), crate::join::Secret::from("cat".to_string()))));
        d.settle();
        d.press("w/copy");
        assert_eq!(d.asked(), ["Hush((typed))"]);
        d.press("w/forget");
        assert!(d.asked().is_empty() && d.has("w/forget"));
        d.settle();
        d.press("w/forget");
        assert_eq!(d.asked(), ["Net(Forget(\"Lanternhouse\"))"]);
        d.settle();
        assert!(!d.has("w/forget"));
        // Backspace shuts it; Escape everything.
        d.press("w/more:Lanternhouse");
        d.settle();
        d.key(keys::BACKSPACE);
        d.settle();
        assert!(!d.has("w/forget") && d.asked().is_empty());
        d.key(keys::ESC);
        assert_eq!(d.asked(), ["Away"]);
    }

    /// The drawers and what went wrong, to look at (DOTSHELL_LOOK).
    #[test]
    fn a_look_at_the_drawers() {
        let Some(dir) = std::env::var_os("DOTSHELL_LOOK").map(std::path::PathBuf::from) else { return };
        let save = |d: &Desk, n: &str| d.pm.pixmap().unwrap().save_png(dir.join(format!("{n}.png"))).unwrap();
        let mut d = Desk::new("Wifi");
        d.changed(|st| st.net.online = crate::net::Online::Portal);
        d.settle();
        d.press("w/net:Lanternhouse 5G");
        d.settle();
        save(&d, "wifi-portal");
        d.press("w/more:Lanternhouse");
        d.settle();
        d.press("w/show");
        d.changed(|st| st.net.shown = Some(("Lanternhouse".into(), crate::join::Secret::from("correct horse battery".to_string()))));
        d.settle();
        d.press("w/forget");
        d.settle();
        save(&d, "wifi-more");
        d.press("w/more:Lanternhouse");
        let now = d.now;
        d.changed(|st| {
            st.net.online = crate::net::Online::No;
            st.net.networks[2] = crate::net::Network { enterprise: true, ..network("office", 60) };
            st.net.refused = Some(crate::join::Refused { ssid: "office".into(), at: now, ask: true });
        });
        d.settle();
        d.type_in("someone");
        save(&d, "wifi-login");
        let mut d = Desk::new("Bt");
        let now = d.now;
        d.changed(|st| {
            st.bt.devices[1].doing = Some("Disconnecting…");
            st.bt.devices[2].doing = Some("Connecting…");
            st.bt.devices[3].failed = Some((now, "Not in range"));
        });
        d.press("b/more:Headphones");
        d.settle();
        save(&d, "bt");
        d.changed(|st| (st.bt.on, st.bt.stuck) = (false, Some(now)));
        d.settle();
        save(&d, "bt-stuck");
        let mut d = Desk::new("Sound");
        d.press("details");
        d.settle();
        save(&d, "sound");
        let mut d = Desk::new("Phone");
        d.changed(|st| st.notifs.phoneless = true);
        d.press("details");
        d.settle();
        save(&d, "phone");
    }

    /// One that knows people by name asks for that too.
    #[test]
    fn a_network_with_names_asks_for_both() {
        let mut d = Desk::new("Wifi");
        d.changed(|st| st.net.networks[2] = crate::net::Network { enterprise: true, ..network("office", 60) });
        d.settle();
        d.press("w/net:office");
        d.settle();
        d.type_in("me");
        d.key(keys::ENTER);
        d.type_in("secret");
        d.asked();
        d.key(keys::TAB);
        d.type_in("!");
        d.key(keys::TAB);
        d.cx(|v, cx| v.key(cx, &Key { code: keys::ENTER, ch: None, ctrl: false, shift: false, alt: false, logo: false }));
        assert_eq!(d.asked(), ["Net(Connect(\"office\", Some((typed))))"]);
    }

    #[test]
    fn a_list_goes_with_two_fingers_and_glides_with_the_wheel() {
        let mut d = Desk::new("Wifi");
        d.changed(|st| (0..9).for_each(|i| st.net.networks.push(network(&format!("more {i}"), 20 - i))));
        d.settle();
        let (x, y) = (200., 500.);
        let top = |d: &Desk| d.hit("w/net:riverside-guest").1;
        let from = top(&d);
        // To the pixel, and what is less than one adds up.
        for dy in [-3.0, -0.4, -0.4, -0.4, -0.4, -0.4] {
            d.cx(|v, cx| v.pointer(cx, &Pointer::Pan { x, y, dx: 0.5, dy, lift: false }));
            d.frame();
        }
        assert_eq!(top(&d), from - 5.);
        d.cx(|v, cx| v.pointer(cx, &Pointer::Pan { x, y, dx: 0., dy: 0., lift: true }));
        d.settle();
        assert_eq!(top(&d), from - 5.);
        // A notch takes its time, and is there in the end.
        let was = top(&d);
        d.cx(|v, cx| v.pointer(cx, &Pointer::Scroll { x, y, dir: -1 }));
        let steps: Vec<f32> = (0..10).map(|_| { d.frame(); d.hit("w/net:eduroam").1 }).collect();
        assert!(steps.windows(2).filter(|s| s[0] != s[1]).count() >= 3, "{steps:?}");
        d.settle();
        assert_eq!(was - top(&d), 54.);
        // Over a dial two fingers are a wheel.
        let mut d = Desk::new("Sound");
        d.settle();
        d.asked();
        for _ in 0..5 {
            d.cx(|v, cx| v.pointer(cx, &Pointer::Pan { x: 190., y: 250., dx: 0., dy: 5., lift: false }));
        }
        assert_eq!(d.asked(), ["Audio(Step(0.03))", "Audio(Step(0.03))"]);
    }

    #[test]
    fn details_turn_back_half_way_and_then_rest() {
        let mut d = Desk::new("Sys");
        assert!(d.view.animating(d.now), "the toys");
        let page = d.pm.pixmap().unwrap().data().to_vec();
        d.press("details");
        d.run(6);
        d.key(keys::BACKSPACE);
        d.run(20);
        assert!(d.has("details"));
        assert_eq!(page.len(), d.pm.pixmap().unwrap().data().len());
        // Behind it nothing moves by itself: no frames at all.
        d.press("details");
        d.run(17);
        assert!(!d.view.animating(d.now));
        // It keeps its place while the page is up.
        d.st.phone.convo = None;
        for i in 0..20 {
            d.st.net.vpns.push(crate::net::Vpn { name: format!("vpn {i}"), kind: "vpn".into(), ..Default::default() });
        }
        d.press("tab:Wifi");
        d.settle();
        d.press("details");
        d.settle();
        let first = |d: &Desk| d.view.hits().iter().find(|h| h.id.starts_with("w/vpn")).map(|h| (h.id.clone(), h.y as i32));
        d.cx(|v, cx| v.pointer(cx, &Pointer::Scroll { x: 200., y: 300., dir: -1 }));
        d.settle();
        let was = first(&d);
        assert_ne!(was.as_ref().unwrap().0, "w/vpn0");
        d.press("return");
        d.settle();
        d.press("details");
        d.settle();
        assert_eq!(first(&d), was);
    }

    #[test]
    fn a_profile_that_did_not_take_flashes_once() {
        let mut d = Desk::new("Power");
        let red = |d: &Desk| d.pm.pixmap().unwrap().pixels()[680 * 560..680 * 600].iter().filter(|p| p.red() > 60 && p.red() > p.green() + 30 && p.red() > p.blue() + 10).count();
        let none = red(&d);
        d.st.machine.profile_failed = Some((Profile::Performance, d.now));
        d.cx(|v, _| v.invalidate());
        d.run(3);
        assert!(red(&d) > none + 500);
        d.run(70);
        assert_eq!(red(&d), none);
    }

    /// Whatever cuts in: pages turned, details in and out, lists growing,
    /// keys, the wheel, everything at any distance from the last.
    #[test]
    fn nothing_flickers_on_the_way_between_pages() {
        use crate::shot::flicker::{lively, Guard};
        for mut g in Guard::each() {
            let mut d = Desk::new("Light");
            let mut next = 0;
            for f in 0..400 {
                let asked = f >= next && f < 360;
                if asked {
                    next = f + 1 + g.dice(16);
                    match g.dice(12) {
                        0..=3 => d.press(&format!("tab:{}", PAGES[g.dice(8) as usize])),
                        4..=6 => {
                            if let Some(id) = ["details", "return"].into_iter().find(|i| d.has(i)) {
                                d.press(id);
                            }
                        }
                        7 | 8 => {
                            let code = [keys::DOWN, keys::UP, keys::TAB, keys::ENTER, keys::ESC, keys::SPACE, keys::RIGHT][g.dice(7) as usize];
                            d.cx(|v, cx| v.key(cx, &Key { code, ch: None, ctrl: false, shift: false, alt: false, logo: false }));
                        }
                        9 => {
                            let dir = if g.dice(2) == 0 { 1 } else { -1 };
                            d.cx(|v, cx| v.pointer(cx, &Pointer::Scroll { x: 200., y: 500., dir }));
                        }
                        10 => {
                            let n = 2 + g.dice(8) as usize;
                            d.st.net.networks.resize(n, crate::net::Network { ssid: g.words(1), signal: 20, secure: true, enterprise: false, active: false, known: false });
                        }
                        _ => d.st.bar.volume = g.dice(100) as f32 / 100.,
                    }
                    d.cx(|v, _| v.invalidate());
                }
                d.frame();
                let page = d.page().to_string();
                g.look(&d.pm, "dotshell-panel", d.view.as_ref(), &lively(&page, 0, 0), asked);
            }
        }
    }

    /// Switched off, the list goes and then the word comes; and back.
    #[test]
    fn a_switch_takes_its_list_along() {
        let mut d = Desk::new("Wifi");
        d.settle();
        let (x, y, w, h) = d.hit("w/net:Lanternhouse 5G");
        let at = |d: &Desk| d.light(x as u32 + 20, y as u32, w as u32 - 20, h as u32);
        for on in [false, true] {
            d.changed(|st| st.net.wifi_on = on);
            let mut all = vec![at(&d)];
            (0..16).for_each(|_| { d.frame(); all.push(at(&d)) });
            // Down to nothing (no two things through each other), then up.
            let low = all.iter().copied().fold(f32::MAX, f32::min);
            assert!(all.windows(2).all(|s| (s[1] - s[0]).abs() < 0.35 * (all[0].max(all[16]) - low)), "{all:?}");
            assert_eq!(d.has("w/net:Lanternhouse"), on);
        }
    }

    /// The surface has its size and its place for good, on every page and
    /// behind it.
    #[test]
    fn the_surface_never_changes() {
        let mut d = Desk::new("Light");
        let was = (d.cx(|v, cx| v.size(cx)), format!("{:?}", d.view.spec().margin), d.view.input());
        for page in PAGES {
            d.press(&format!("tab:{page}"));
            for _ in 0..2 {
                d.run(8);
                if d.has("details") {
                    d.press("details");
                }
                assert_eq!((d.cx(|v, cx| v.size(cx)), format!("{:?}", d.view.spec().margin), d.view.input()), was, "{page}");
            }
        }
    }

    #[test]
    fn memory_row_fits_any_total() {
        for total in [4., 8., 14., 16., 23., 32., 64., 128., 512.] {
            let (n, lit) = mem_dots(total * 0.4, total);
            assert_eq!(n, MEM_DOTS);
            // The last dot (radius 2.6) stays inside the column.
            assert!(MEM_X + 3. + (n - 1) as f32 * 9. + 2.6 < RIGHT);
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
