// The bar: workspaces on the left, the clock in the middle, status icons on
// the right. Same geometry, colours and dots as dotshell's Bar.qml; drawn
// only when what it shows changes.
use crate::art;
use crate::ui::draw::{fill_rect, Rgba};
use crate::ui::dots::{core_cells, grid, icon, icon_size, js_round, ring, text, text_w, Cell, TEXT_H};
use std::collections::HashMap;
use tiny_skia::{Pixmap, PixmapPaint, Transform};

/// Each widget drawn once per look into its own small image, bloom and all;
/// the bar is these images laid on the strip. A change re-renders one widget.
#[derive(Default)]
pub struct Sprites {
    map: HashMap<String, (Pixmap, bool)>,
}

const PAD: f32 = 16.0;

impl Sprites {
    fn put(&mut self, pm: &mut Pixmap, key: String, x: f32, y: f32, w: f32, h: f32, f: impl FnOnce(&mut Pixmap, f32, f32)) {
        let e = self.map.entry(key).or_insert_with(|| {
            let mut sp = Pixmap::new((w + 2.0 * PAD).ceil() as u32, (h + 2.0 * PAD).ceil() as u32).unwrap();
            f(&mut sp, PAD, PAD);
            (sp, true)
        });
        e.1 = true;
        pm.draw_pixmap((x - PAD) as i32, (y - PAD) as i32, e.0.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
    }
    /// Forget widgets that were not drawn this time.
    fn sweep(&mut self) {
        self.map.retain(|_, v| std::mem::replace(&mut v.1, false));
    }
}

pub const STRIP: u32 = 32;
pub const HEIGHT: u32 = STRIP + 14;


use crate::theme::*;

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Ws {
    pub id: i64,
    pub name: String,
    pub monitor: String,
    pub urgent: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Data {
    pub ws: Vec<Ws>,
    /// Active workspace id per monitor name.
    pub active: Vec<(String, i64)>,
    pub focused: String,
    /// Workspaces that asked for attention and have not been visited.
    pub urgent: Vec<i64>,
    pub time: String,
    pub cores: Vec<u8>,
    pub battery: f32,
    pub charging: bool,
    pub brightness: f32,
    pub wifi: Option<i32>,
    pub wired: bool,
    pub vpn: bool,
    pub volume: f32,
    pub muted: bool,
    pub bt_present: bool,
    pub bt_on: bool,
    pub bt_connected: u32,
    pub media: bool,
    pub playing: bool,
    pub awake: bool,
    /// The phone's ring: charge, ring colour, icon colour.
    pub phone: Option<(f32, Rgba, Rgba)>,
    /// Eaten against the day's calories (and its colour), walked against the goal.
    pub plate: Option<(f32, Rgba)>,
    pub walk: Option<f32>,
    /// The bell's bead string: six places, (app tint, critical) when filled.
    pub beads: Vec<Option<(Rgba, bool)>>,
    /// Do not disturb.
    pub quiet: bool,
}

impl Default for Data {
    fn default() -> Self {
        Data {
            ws: vec![],
            active: vec![],
            focused: String::new(),
            urgent: vec![],
            time: String::new(),
            cores: vec![],
            battery: -1.0,
            charging: false,
            brightness: -1.0,
            wifi: None,
            wired: false,
            vpn: false,
            volume: 0.0,
            muted: false,
            bt_present: false,
            bt_on: false,
            bt_connected: 0,
            media: false,
            playing: false,
            awake: false,
            phone: None,
            plate: None,
            walk: None,
            beads: vec![None; 6],
            quiet: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Space(i64, String),
    Panel(&'static str),
    Cup,
    Sound,
    Sun,
    Empty,
}

#[derive(Clone, Debug)]
pub struct Hit {
    pub x0: f32,
    pub x1: f32,
    pub act: Act,
}

// ---- the bar --------------------------------------------------------------

#[derive(Debug)]
enum Item {
    Icon(&'static [&'static str], Rgba, f32, Vec<(char, Rgba, f32)>),
    Ring(f32, Rgba, &'static [&'static str], Rgba),
    Cores(usize, Vec<Cell>),
    Bell(Vec<Option<(Rgba, bool)>>, bool),
}

impl Item {
    fn size(&self) -> (f32, f32) {
        match self {
            Item::Icon(rows, ..) => icon_size(rows),
            Item::Ring(..) => (24.0, 24.0),
            Item::Cores(cols, cells) => (*cols as f32 * 4.0 - 1.0, (cells.len() / cols) as f32 * 4.0 - 1.0),
            Item::Bell(..) => (53.0, 20.0),
        }
    }
    fn draw(&self, pm: &mut Pixmap, x: f32, y: f32) {
        match self {
            Item::Icon(rows, c, g, slots) => icon(pm, x, y, rows, *c, *g, slots),
            Item::Ring(level, c, rows, ic) => ring(pm, x, y, *level, *c, rows, *ic),
            Item::Cores(cols, cells) => grid(pm, x, y, *cols, cells, 3.0, 1.0, GLOW, TEXT.a(0.07)),
            // One bead per unread notification in its app's colour, newest
            // by the bell, red and brighter if critical. Empty places show as
            // faint dots so the row reads as six places to fill.
            Item::Bell(beads, quiet) => {
                let calm: Vec<Cell> = beads.iter().map(|b| match b {
                    None => Cell::Ghost,
                    Some((c, false)) => Cell::Lit(*c),
                    Some((_, true)) => Cell::Hole,
                }).collect();
                let loud: Vec<Cell> = beads.iter().map(|b| if matches!(b, Some((_, true))) { Cell::Lit(RED) } else { Cell::Hole }).collect();
                grid(pm, x, y + 9.0, 6, &calm, 3.0, 2.0, GLOW, TEXT.a(0.18));
                grid(pm, x, y + 9.0, 6, &loud, 3.0, 2.0, 6.0, TEXT.a(0.18));
                icon(pm, x + 33.0, y, art::BELL, if *quiet { OFF } else { SUBTEXT1 }, GLOW, &[]);
            }
        }
    }
}

pub fn render(pm: &mut Pixmap, sp: &mut Sprites, d: &Data, monitor: &str) -> Vec<Hit> {
    pm.fill(tiny_skia::Color::TRANSPARENT);
    let w = pm.width() as f32;
    let s = STRIP as f32;
    fill_rect(pm, 0.0, 0.0, w, s, CRUST.a(0.62));
    fill_rect(pm, 0.0, s - 1.0, w, 1.0, TEXT.a(0.08));
    let mut hits = vec![Hit { x0: 0.0, x1: w, act: Act::Empty }];

    // Workspaces.
    let focused = d.focused == monitor;
    let active = d.active.iter().find(|a| a.0 == monitor).map(|a| a.1);
    let mut x = 8.0;
    for ws in d.ws.iter().filter(|w| w.monitor == monitor) {
        let label: String = if ws.id == 10 { "0".into() } else { ws.name.chars().take(4).collect() };
        let lw = text_w(&label);
        let cw = lw + 12.0;
        let current = Some(ws.id) == active;
        let c = if ws.urgent { RED } else if current { MAUVE } else { OVERLAY1 };
        let hot = current && focused;
        let (g, n) = if hot { (HOT, 2) } else { (GLOW, 1) };
        sp.put(pm, format!("t{label}{c:?}{g}{n}"), x + js_round((cw - lw) / 2.0), js_round((s - TEXT_H) / 2.0), lw, TEXT_H, |p, ox, oy| text(p, ox, oy, &label, c, g, n));
        hits.push(Hit { x0: x, x1: x + cw, act: Act::Space(ws.id, ws.name.clone()) });
        x += cw + 1.0;
    }

    // Clock.
    let tw = text_w(&d.time);
    let cx = js_round((w - tw.ceil()) / 2.0);
    sp.put(pm, format!("t{}", d.time), cx, js_round((s - TEXT_H) / 2.0), tw, TEXT_H, |p, ox, oy| text(p, ox, oy, &d.time, TEXT, GLOW, 1));
    hits.push(Hit { x0: cx, x1: cx + tw.ceil(), act: Act::Panel("Clock") });

    // Status icons, right to left in reading order.
    let mut items: Vec<(Item, Act)> = vec![];
    if d.media {
        items.push((Item::Icon(art::NOTE, if d.playing { GREEN } else { OVERLAY1 }, GLOW, vec![]), Act::Panel("Music")));
    }
    items.push((Item::Icon(art::CUP, if d.awake { FLAMINGO } else { OFF }, if d.awake { GLOW } else { 0.0 }, vec![]), Act::Cup));
    if d.bt_present {
        let c = if !d.bt_on { OFF } else if d.bt_connected > 0 { BLUE } else { SUBTEXT1 };
        items.push((Item::Icon(art::BT, c, GLOW, vec![]), Act::Panel("Bt")));
    }
    let net = match d.wifi {
        Some(sig) => {
            let tier = |t: i32| if sig >= t { SUBTEXT1 } else { OFF };
            let a = if d.vpn { GREEN } else { tier(66) };
            Item::Icon(art::WIFI, SUBTEXT1, GLOW, vec![('a', a, if d.vpn { 5.0 } else { GLOW }), ('b', tier(33), GLOW), ('c', SUBTEXT1, GLOW)])
        }
        None if d.wired => Item::Icon(art::WIRED, if d.vpn { GREEN } else { SUBTEXT1 }, GLOW, vec![]),
        None => Item::Icon(art::OFFLINE, OFF, GLOW, vec![]),
    };
    items.push((net, Act::Panel("Wifi")));
    if let Some((level, c, ic)) = d.phone {
        items.push((Item::Ring(level, c, art::PHONE, ic), Act::Panel("Phone")));
    }
    if let (Some((level, c)), Some(walk)) = (d.plate, d.walk) {
        items.push((Item::Ring(level, c, art::FORK, TEXT), Act::Panel("Body")));
        items.push((Item::Ring(walk, TEAL, art::FOOT, TEXT), Act::Panel("Body")));
    }
    if !d.cores.is_empty() {
        let (cols, cells) = core_cells(&d.cores);
        items.push((Item::Cores(cols, cells), Act::Panel("Sys")));
    }
    if d.brightness >= 0.0 {
        items.push((Item::Ring(d.brightness, YELLOW, art::SUN, TEXT), Act::Sun));
    }
    items.push((Item::Ring(if d.muted { 0.0 } else { d.volume }, MAUVE, art::SPEAKER, if d.muted { RED } else { TEXT }), Act::Sound));
    if d.battery >= 0.0 {
        let c = if d.battery <= 0.2 && !d.charging { RED } else { GREEN };
        items.push((Item::Ring(d.battery, c, if d.charging { art::BOLT } else { art::BATTERY }, TEXT), Act::Panel("Sys")));
    }
    items.push((Item::Bell(d.beads.clone(), d.quiet), Act::Panel("Notif")));

    let widths: Vec<f32> = items.iter().map(|(it, _)| it.size().0.ceil()).collect();
    let total: f32 = widths.iter().sum::<f32>() + 14.0 * (items.len() as f32 - 1.0);
    let mut x = w - 8.0 - total;
    for ((it, act), iw) in items.iter().zip(widths) {
        let (bw, bh) = it.size();
        sp.put(pm, format!("{it:?}"), x + js_round((iw - bw) / 2.0), js_round((s - bh) / 2.0), bw, bh, |p, ox, oy| it.draw(p, ox, oy));
        hits.push(Hit { x0: x, x1: x + iw, act: act.clone() });
        x += iw + 14.0;
    }
    sp.sweep();
    hits
}

// ---- as a surface -------------------------------------------------------------------

use crate::view::{Cx, Out, Pointer, Spec, View, BTN_MIDDLE};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};

pub struct BarView {
    monitor: String,
    sprites: Sprites,
    hits: Vec<Hit>,
    drawn: Option<Data>,
}

impl BarView {
    pub fn new(monitor: String) -> BarView {
        BarView { monitor, sprites: Sprites::default(), hits: vec![], drawn: None }
    }
    fn at(&self, x: f32) -> Option<&Act> {
        // The last match is the most specific (the first entry is the whole strip).
        self.hits.iter().rev().find(|h| x >= h.x0 && x < h.x1).map(|h| &h.act)
    }
    /// The centre x of a dropdown's icon.
    pub fn icon_of(&self, panel: &str) -> Option<f32> {
        let want = |a: &Act| matches!(a, Act::Panel(p) if *p == panel) || (panel == "Sound" && *a == Act::Sound) || (panel == "Sys" && *a == Act::Sun);
        self.hits.iter().find(|h| want(&h.act)).map(|h| (h.x0 + h.x1) / 2.0)
    }
}

/// Where a dropdown's icon is on a monitor's bar.
pub fn icon_x(wins: &[crate::app::Win], monitor: &str, panel: &str) -> Option<f32> {
    wins.iter().filter(|w| w.kind == crate::app::Kind::Bar && w.monitor == monitor).find_map(|w| w.view.icon_of(panel))
}

impl View for BarView {
    fn spec(&self) -> Spec {
        Spec {
            layer: Layer::Top,
            anchor: Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
            exclusive: STRIP as i32,
            keyboard: KeyboardInteractivity::None,
            namespace: "dotshell-bar",
            margin: (0, 0, 0, 0),
        }
    }
    fn size(&mut self, _: &mut Cx) -> (u32, u32) {
        (0, HEIGHT)
    }
    fn draw(&mut self, cx: &mut Cx, pm: &mut Pixmap) {
        self.hits = render(pm, &mut self.sprites, &cx.st.bar, &self.monitor);
        self.drawn = Some(cx.st.bar.clone());
    }
    fn input(&self) -> Option<Vec<(i32, i32, i32, i32)>> {
        // Only the strip takes the pointer; the bloom below it is click-through.
        Some(vec![(0, 0, 1 << 15, STRIP as i32)])
    }
    fn clickable(&self, x: f32, _: f32) -> bool {
        !matches!(self.at(x), None | Some(Act::Empty))
    }
    fn icon_of(&self, panel: &str) -> Option<f32> {
        BarView::icon_of(self, panel)
    }
    fn pointer(&mut self, cx: &mut Cx, ev: &Pointer) {
        match *ev {
            Pointer::Press { x, button, .. } => {
                let Some(a) = self.at(x).cloned() else { return };
                let centre = self.hits.iter().rev().find(|h| x >= h.x0 && x < h.x1).map(|h| (h.x0 + h.x1) / 2.0).unwrap_or(x);
                match a {
                    Act::Space(id, name) => cx.out.push(Out::Hypr(focus_space(id, &name))),
                    Act::Panel("Music") if button == BTN_MIDDLE => cx.out.push(Out::Media(crate::media::Ask::Toggle)),
                    Act::Panel("Notif") if button == BTN_MIDDLE => {
                        cx.st.notifs.quiet = !cx.st.notifs.quiet;
                        cx.out.push(Out::Changed);
                    }
                    Act::Panel(p) => cx.out.push(Out::Panel(p.into(), centre)),
                    Act::Sun => cx.out.push(Out::Panel("Sys".into(), centre)),
                    Act::Sound if button == BTN_MIDDLE => cx.out.push(Out::Audio(crate::audio::Ask::ToggleMute)),
                    Act::Sound => cx.out.push(Out::Panel("Sound".into(), centre)),
                    Act::Cup => cx.out.push(Out::Bus(crate::dbus::Ask::Awake(!cx.st.bar.awake))),
                    // A click on empty bar closes whatever is open.
                    Act::Empty => cx.out.push(Out::ClosePanel),
                }
            }
            Pointer::Scroll { x, dir, .. } => match self.at(x).cloned() {
                Some(Act::Space(..)) => {
                    let d = &cx.st.bar;
                    let Some(active) = d.active.iter().find(|a| a.0 == self.monitor).map(|a| a.1) else { return };
                    let mine: Vec<_> = d.ws.iter().filter(|w| w.monitor == self.monitor).collect();
                    if let Some(i) = mine.iter().position(|w| w.id == active) {
                        let j = i as i32 - dir;
                        if j >= 0 && (j as usize) < mine.len() {
                            cx.out.push(Out::Hypr(focus_space(mine[j as usize].id, &mine[j as usize].name)));
                        }
                    }
                }
                Some(Act::Sound) => cx.out.push(Out::Audio(crate::audio::Ask::Step(dir as f32 * 0.05))),
                Some(Act::Panel("Music")) => cx.out.push(Out::Media(if dir > 0 { crate::media::Ask::Previous } else { crate::media::Ask::Next })),
                Some(Act::Sun) => {
                    let sys = crate::sources::Sysfs::probe();
                    if sys.set_brightness(cx.st.bar.brightness + dir as f32 * 0.05) {
                        cx.st.bar.brightness = sys.brightness();
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
}

pub fn focus_space(id: i64, name: &str) -> String {
    if id > 0 {
        format!("hl.dsp.focus({{ workspace = {id} }})")
    } else {
        format!("hl.dsp.focus({{ workspace = \"name:{name}\" }})")
    }
}

pub fn bench() {
    let mut d = Data::default();
    d.ws = (1..=5).map(|i| Ws { id: i, name: i.to_string(), monitor: "M".into(), urgent: false }).collect();
    d.active = vec![("M".into(), 2)];
    d.focused = "M".into();
    d.time = "12:34".into();
    d.cores = vec![1, 0, 2, 0, 0, 3, 0, 1];
    d.battery = 0.8;
    d.brightness = 0.5;
    d.wifi = Some(70);
    d.volume = 0.4;
    let mut pm = Pixmap::new(1920, HEIGHT).unwrap();
    let mut sp = Sprites::default();
    render(&mut pm, &mut sp, &d, "M");
    let t = std::time::Instant::now();
    for i in 0..200 {
        d.cores[0] = (i % 2) as u8;
        render(&mut pm, &mut sp, &d, "M");
    }
    println!("render: {:.2} ms", t.elapsed().as_secs_f64() * 1000.0 / 200.0);
}
