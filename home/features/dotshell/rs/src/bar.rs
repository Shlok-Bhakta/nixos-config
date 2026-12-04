// The bar: workspaces on the left, the clock in the middle, status icons on
// the right. Same geometry, colours and dots as dotshell's Bar.qml; drawn
// only when what it shows changes.
use crate::art;
use crate::draw::{dots, fill_rect, squares, Rgba};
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

pub mod theme {
    use crate::draw::Rgba;
    pub const CRUST: Rgba = Rgba::hex(0x11111b);
    pub const OVERLAY1: Rgba = Rgba::hex(0x7f849c);
    pub const SUBTEXT1: Rgba = Rgba::hex(0xbac2de);
    pub const TEXT: Rgba = Rgba::hex(0xcdd6f4);
    pub const MAUVE: Rgba = Rgba::hex(0xcba6f7);
    pub const RED: Rgba = Rgba::hex(0xf38ba8);
    pub const PEACH: Rgba = Rgba::hex(0xfab387);
    pub const YELLOW: Rgba = Rgba::hex(0xf9e2af);
    pub const GREEN: Rgba = Rgba::hex(0xa6e3a1);
    pub const BLUE: Rgba = Rgba::hex(0x89b4fa);
    pub const FLAMINGO: Rgba = Rgba::hex(0xf2cdcd);
    pub const OFF: Rgba = Rgba::hex(0x6c7086);
    pub const GLOW: f32 = 3.0;
    pub const HOT: f32 = 8.0;
}
use theme::*;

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
}

impl Default for Data {
    fn default() -> Self {
        Data {
            ws: vec![],
            active: vec![],
            focused: String::new(),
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

fn js_round(v: f32) -> f32 {
    (v + 0.5).floor()
}

// ---- widgets: each has a size and draws at an origin ---------------------

pub fn text_w(s: &str) -> f32 {
    let n = s.chars().count() as f32;
    if n == 0.0 { 0.0 } else { (n * 7.0 - 2.0) * 3.0 - 1.0 }
}
const TEXT_H: f32 = 8.0 * 3.0 - 1.0;

fn text(pm: &mut Pixmap, ox: f32, oy: f32, s: &str, c: Rgba, glow: f32, passes: u32) {
    let pitch = 3.0;
    let mut cells = vec![];
    for (i, ch) in s.to_uppercase().chars().enumerate() {
        let rows = art::glyph(ch);
        for (y, row) in rows.iter().enumerate() {
            for x in 0..7 {
                if row >> x & 1 == 1 {
                    cells.push((ox + (i as f32 * 7.0 + x as f32 - 1.0) * pitch, oy + y as f32 * pitch));
                }
            }
        }
    }
    dots(pm, &cells, 2.0, c, glow, passes);
}

fn icon_size(rows: &[&str]) -> (f32, f32) {
    (rows[0].len() as f32 * 3.0 - 1.0, rows.len() as f32 * 3.0 - 1.0)
}

/// `slots` recolours lettered cells: (letter, colour, glow).
fn icon(pm: &mut Pixmap, ox: f32, oy: f32, rows: &[&str], c: Rgba, glow: f32, slots: &[(char, Rgba, f32)]) {
    let mut keys: Vec<char> = vec![];
    for r in rows {
        for k in r.chars() {
            if k != '.' && !keys.contains(&k) {
                keys.push(k);
            }
        }
    }
    for k in keys {
        let mut cells = vec![];
        for (y, r) in rows.iter().enumerate() {
            for (x, ch) in r.chars().enumerate() {
                if ch == k {
                    cells.push((ox + x as f32 * 3.0, oy + y as f32 * 3.0));
                }
            }
        }
        let (col, g) = slots.iter().find(|s| s.0 == k).map(|s| (s.1, s.2)).unwrap_or((c, glow));
        dots(pm, &cells, 2.0, col, g, 1);
    }
}

fn ring(pm: &mut Pixmap, ox: f32, oy: f32, level: f32, c: Rgba, rows: &[&str], icon_c: Rgba) {
    let (d, p, count) = (24.0f32, 2.0f32, 20);
    let r = d / 2.0 - p / 2.0;
    let lit = js_round(level.clamp(0.0, 1.0) * count as f32) as i32;
    let unlit = Rgba(204, 214, 245, 0.24);
    let (mut on, mut off) = (vec![], vec![]);
    for k in 0..count {
        let a = 2.0 * std::f32::consts::PI * k as f32 / count as f32;
        let at = (ox + js_round(d / 2.0 + r * a.sin() - p / 2.0), oy + js_round(d / 2.0 - r * a.cos() - p / 2.0));
        if k < lit { on.push(at) } else { off.push(at) }
    }
    dots(pm, &off, p, unlit, 0.0, 0);
    dots(pm, &on, p, c, GLOW, 1);
    let w = rows[0].len() as f32 * 2.0;
    let h = rows.len() as f32 * 2.0;
    let mut cells = vec![];
    for (y, row) in rows.iter().enumerate() {
        for (x, ch) in row.chars().enumerate() {
            if ch != '.' {
                cells.push((ox + js_round((d - w) / 2.0) + x as f32 * 2.0, oy + js_round((d - h) / 2.0) + y as f32 * 2.0));
            }
        }
    }
    squares(pm, &cells, 2.0, icon_c);
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Cell {
    Lit(Rgba),
    Ghost,
    Hole,
}

fn grid(pm: &mut Pixmap, ox: f32, oy: f32, cols: usize, cells: &[Cell], dot: f32, gap: f32, glow: f32, ghost: Rgba) {
    let pitch = dot + gap;
    let at = |i: usize| (ox + (i % cols) as f32 * pitch, oy + (i / cols) as f32 * pitch);
    let faint: Vec<_> = cells.iter().enumerate().filter(|(_, c)| **c == Cell::Ghost).map(|(i, _)| at(i)).collect();
    dots(pm, &faint, dot, ghost, 0.0, 0);
    let mut colours: Vec<Rgba> = vec![];
    for c in cells {
        if let Cell::Lit(col) = c {
            if !colours.contains(col) {
                colours.push(*col);
            }
        }
    }
    for col in colours {
        let lit: Vec<_> = cells.iter().enumerate().filter(|(_, c)| **c == Cell::Lit(col)).map(|(i, _)| at(i)).collect();
        dots(pm, &lit, dot, col, glow, 1);
    }
}

fn core_cells(levels: &[u8]) -> (usize, Vec<Cell>) {
    let share = ((levels.len() + 63) / 64).max(1);
    let count = (levels.len() + share - 1) / share;
    let tints = [None, Some(MAUVE.a(0.35)), Some(MAUVE.a(0.6)), Some(MAUVE), Some(PEACH), Some(RED)];
    let cols = ((count + 1) / 2).clamp(1, 16);
    let mut out = vec![];
    for i in 0..count {
        let m = *levels[i * share..((i + 1) * share).min(levels.len())].iter().max().unwrap_or(&0);
        out.push(match tints[m.min(5) as usize] {
            Some(c) => Cell::Lit(c),
            None => Cell::Ghost,
        });
    }
    while out.len() % cols != 0 {
        out.push(Cell::Hole);
    }
    (cols, out)
}

// ---- the bar --------------------------------------------------------------

#[derive(Debug)]
enum Item {
    Icon(&'static [&'static str], Rgba, f32, Vec<(char, Rgba, f32)>),
    Ring(f32, Rgba, &'static [&'static str], Rgba),
    Cores(usize, Vec<Cell>),
    Bell,
}

impl Item {
    fn size(&self) -> (f32, f32) {
        match self {
            Item::Icon(rows, ..) => icon_size(rows),
            Item::Ring(..) => (24.0, 24.0),
            Item::Cores(cols, cells) => (*cols as f32 * 4.0 - 1.0, (cells.len() / cols) as f32 * 4.0 - 1.0),
            Item::Bell => (53.0, 20.0),
        }
    }
    fn draw(&self, pm: &mut Pixmap, x: f32, y: f32) {
        match self {
            Item::Icon(rows, c, g, slots) => icon(pm, x, y, rows, *c, *g, slots),
            Item::Ring(level, c, rows, ic) => ring(pm, x, y, *level, *c, rows, *ic),
            Item::Cores(cols, cells) => grid(pm, x, y, *cols, cells, 3.0, 1.0, GLOW, TEXT.a(0.07)),
            Item::Bell => {
                grid(pm, x, y + 9.0, 6, &[Cell::Ghost; 6], 3.0, 2.0, GLOW, TEXT.a(0.18));
                icon(pm, x + 33.0, y, art::BELL, SUBTEXT1, GLOW, &[]);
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
    items.push((Item::Bell, Act::Panel("Notif")));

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
