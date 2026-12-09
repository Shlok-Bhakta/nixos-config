// The bar: workspaces on the left, the clock in the middle, status icons on
// the right. Same geometry, colours and dots as dotshell's Bar.qml; drawn
// only when what it shows changes.
use crate::art;
use crate::ui::draw::Rgba;
use crate::look::{look, Ghost};
use crate::ui::dots::{core_cells, grid, icon_sized, icon_sized_size, js_round, led_text, led_text_h, led_text_w, ring_with, Cell};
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
    /// With motion: (dx, dy) in fractional pixels, and `lit` (0-1) laid over
    /// again to brighten the dots and their bloom.
    fn put_fx(&mut self, pm: &mut Pixmap, key: String, x: f32, y: f32, w: f32, h: f32, fx: (f32, f32, f32), f: impl FnOnce(&mut Pixmap, f32, f32)) {
        let e = self.map.entry(key).or_insert_with(|| {
            let mut sp = Pixmap::new((w + 2.0 * PAD).ceil() as u32, (h + 2.0 * PAD).ceil() as u32).unwrap();
            f(&mut sp, PAD, PAD);
            (sp, true)
        });
        e.1 = true;
        let (dx, dy, lit) = fx;
        let (px, py) = (x - PAD + dx, y - PAD + dy);
        if dx == 0.0 && dy == 0.0 {
            pm.draw_pixmap(px as i32, py as i32, e.0.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        } else {
            let pp = PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() };
            pm.draw_pixmap(0, 0, e.0.as_ref(), &pp, Transform::from_translate(px, py), None);
        }
        if lit > 0.01 {
            let pp = PixmapPaint { opacity: lit.min(1.0), quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() };
            pm.draw_pixmap(0, 0, e.0.as_ref(), &pp, Transform::from_translate(px.round(), py), None);
        }
    }
    /// Forget widgets that were not drawn this time.
    fn sweep(&mut self) {
        self.map.retain(|_, v| std::mem::replace(&mut v.1, false));
    }
}

pub const STRIP: u32 = 32;
pub const HEIGHT: u32 = STRIP + 14;

/// The strip and the surface (the strip plus room for bloom below), per the look.
pub fn strip_h() -> u32 {
    look().strip
}
pub fn height() -> u32 {
    strip_h() + 14
}

/// Bar text in the look's font and dots.
fn text_w(s: &str) -> f32 {
    let l = look();
    led_text_w(s, l.font, l.dot, l.gap)
}
fn text_h() -> f32 {
    let l = look();
    led_text_h(l.font, l.dot, l.gap)
}
fn text(pm: &mut Pixmap, ox: f32, oy: f32, s: &str, c: Rgba, glow: f32, passes: u32) {
    let l = look();
    let ghost = (l.ghost == Ghost::Cells).then(|| TEXT.a(0.10));
    led_text(pm, ox, oy, s, l.font, l.dot, l.gap, c, glow, passes, ghost);
}
fn icon(pm: &mut Pixmap, ox: f32, oy: f32, rows: &[&str], c: Rgba, glow: f32, slots: &[(char, Rgba, f32)]) {
    let l = look();
    let mut keys: Vec<char> = vec![];
    for r in rows {
        for k in r.chars() {
            if k != '.' && !keys.contains(&k) {
                keys.push(k);
            }
        }
    }
    for k in keys {
        let only: Vec<String> = rows.iter().map(|r| r.chars().map(|ch| if ch == k { '#' } else { '.' }).collect()).collect();
        let only: Vec<&str> = only.iter().map(|s| s.as_str()).collect();
        let (col, g) = slots.iter().find(|s| s.0 == k).map(|s| (s.1, s.2)).unwrap_or((c, glow));
        icon_sized(pm, ox, oy, &only, l.dot, l.gap, col, g);
    }
}
fn icon_size(rows: &[&str]) -> (f32, f32) {
    let l = look();
    icon_sized_size(rows, l.dot, l.gap)
}
fn bead_w() -> f32 {
    let l = look();
    6.0 * (l.grid_dot + l.grid_gap) - l.grid_gap
}

/// Puts `v` on the band's grid (pitch from `origin`), for the panel look.
fn snap(v: f32, origin: f32) -> f32 {
    let l = look();
    if l.ghost != Ghost::Band {
        return v;
    }
    let p = l.dot + l.gap;
    origin + ((v - origin) / p).round() * p
}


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
    /// The power profile, when the machine has them; tints the battery icon.
    pub profile: Option<crate::machine::Profile>,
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
            profile: None,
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
            Item::Ring(..) => (look().ring_d, look().ring_d),
            Item::Cores(cols, cells) => {
                let p = look().grid_dot + look().grid_gap;
                (*cols as f32 * p - look().grid_gap, (cells.len() / cols) as f32 * p - look().grid_gap)
            }
            Item::Bell(..) => {
                let (bw, bh) = icon_size(crate::look::icon_for(art::BELL));
                (bead_w() + look().grid_gap + look().dot + look().gap + bw, bh)
            }
        }
    }
    fn draw(&self, pm: &mut Pixmap, x: f32, y: f32) {
        match self {
            Item::Icon(rows, c, g, slots) => icon(pm, x, y, rows, *c, *g, slots),
            Item::Ring(level, c, rows, ic) => {
                let l = look();
                ring_with(pm, x, y, *level, *c, crate::look::icon_for(rows), *ic, l.ring_d, l.ring_n, l.ring_dot, l.in_dot, l.in_gap, l.in_glow)
            }
            Item::Cores(cols, cells) => grid(pm, x, y, *cols, cells, look().grid_dot, look().grid_gap, GLOW, TEXT.a(0.07)),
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
                let l = look();
                let p = l.dot + l.gap;
                // In line with the bell's widest row.
                let by = y + 3.0 * p + js_round((l.dot - l.grid_dot) / 2.0);
                grid(pm, x, by, 6, &calm, l.grid_dot, l.grid_gap, GLOW, TEXT.a(0.18));
                grid(pm, x, by, 6, &loud, l.grid_dot, l.grid_gap, 6.0, TEXT.a(0.18));
                icon(pm, x + bead_w() + l.grid_gap + p, y, crate::look::icon_for(art::BELL), if *quiet { OFF } else { SUBTEXT1 }, GLOW, &[]);
            }
        }
    }
}

/// Motion for a thing on the bar: (dx, dy, extra brightness 0-1).
pub type Fx<'a> = &'a dyn Fn(&Act) -> (f32, f32, f32);

/// The strip: flat along the top edge, its bottom corners rounded to match
/// the dropdowns, with a hairline following the bottom.
fn strip(pm: &mut Pixmap, w: f32, s: f32) {
    use tiny_skia::{FillRule, PathBuilder, Stroke};
    let r = 12.0;
    let k = 0.552_284_8 * r;
    let mut pb = PathBuilder::new();
    pb.move_to(0.0, 0.0);
    pb.line_to(w, 0.0);
    pb.line_to(w, s - r);
    pb.cubic_to(w, s - r + k, w - r + k, s, w - r, s);
    pb.line_to(r, s);
    pb.cubic_to(r - k, s, 0.0, s - r + k, 0.0, s - r);
    pb.close();
    if let Some(p) = pb.finish() {
        pm.fill_path(&p, &crate::ui::paint(CRUST.a(0.55)), FillRule::Winding, Transform::identity(), None);
    }
    let mut edge = PathBuilder::new();
    let (b, r2) = (s - 0.5, r - 0.5);
    let k2 = 0.552_284_8 * r2;
    edge.move_to(0.5, s - r);
    edge.cubic_to(0.5, s - r + k2, 0.5 + r2 - k2, b, 0.5 + r2, b);
    edge.line_to(w - 0.5 - r2, b);
    edge.cubic_to(w - 0.5 - r2 + k2, b, w - 0.5, s - r + k2, w - 0.5, s - r);
    if let Some(p) = edge.finish() {
        pm.stroke_path(&p, &crate::ui::paint(TEXT.a(0.09)), &Stroke { width: 1.0, ..Default::default() }, Transform::identity(), None);
    }
}

pub fn render(pm: &mut Pixmap, sp: &mut Sprites, d: &Data, monitor: &str, fx: Fx) -> Vec<Hit> {
    pm.fill(tiny_skia::Color::TRANSPARENT);
    let w = pm.width() as f32;
    let s = strip_h() as f32;
    strip(pm, w, s);
    let lk = look();
    let pitch = lk.dot + lk.gap;
    let (gx0, gy0) = (8.0, js_round((s - text_h()) / 2.0));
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
        let act = Act::Space(ws.id, ws.name.clone());
        sp.put_fx(pm, format!("t{label}{c:?}{g}{n}"), snap(x + js_round((cw - lw) / 2.0), gx0), gy0, lw, text_h(), fx(&act), |p, ox, oy| text(p, ox, oy, &label, c, g, n));
        hits.push(Hit { x0: x, x1: x + cw, act });
        x += cw + 1.0;
    }

    // Clock.
    let tw = text_w(&d.time);
    let cx = snap(js_round((w - tw.ceil()) / 2.0), gx0);
    sp.put_fx(pm, format!("t{}", d.time), cx, gy0, tw, text_h(), fx(&Act::Panel("Clock")), |p, ox, oy| text(p, ox, oy, &d.time, TEXT, GLOW, 1));
    hits.push(Hit { x0: cx, x1: cx + tw.ceil(), act: Act::Panel("Clock") });

    // Status icons, right to left in reading order.
    let mut items: Vec<(Item, Act)> = vec![];
    if d.media {
        items.push((Item::Icon(crate::look::icon_for(art::NOTE), if d.playing { GREEN } else { OVERLAY1 }, GLOW, vec![]), Act::Panel("Music")));
    }
    items.push((Item::Icon(crate::look::icon_for(art::CUP), if d.awake { FLAMINGO } else { OFF }, if d.awake { GLOW } else { 0.0 }, vec![]), Act::Cup));
    if d.bt_present {
        let c = if !d.bt_on { OFF } else if d.bt_connected > 0 { BLUE } else { SUBTEXT1 };
        items.push((Item::Icon(crate::look::icon_for(art::BT), c, GLOW, vec![]), Act::Panel("Bt")));
    }
    let net = match d.wifi {
        Some(sig) => {
            let tier = |t: i32| if sig >= t { SUBTEXT1 } else { OFF };
            let a = if d.vpn { GREEN } else { tier(66) };
            Item::Icon(crate::look::icon_for(art::WIFI), SUBTEXT1, GLOW, vec![('a', a, if d.vpn { 5.0 } else { GLOW }), ('b', tier(33), GLOW), ('c', SUBTEXT1, GLOW)])
        }
        None if d.wired => Item::Icon(crate::look::icon_for(art::WIRED), if d.vpn { GREEN } else { SUBTEXT1 }, GLOW, vec![]),
        None => Item::Icon(crate::look::icon_for(art::OFFLINE), OFF, GLOW, vec![]),
    };
    items.push((net, Act::Panel("Wifi")));
    if let Some((level, c, ic)) = d.phone.filter(|_| !lk.trim) {
        items.push((Item::Ring(level, c, art::PHONE, ic), Act::Panel("Phone")));
    }
    if let (Some((level, c)), Some(walk), false) = (d.plate, d.walk, lk.trim) {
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
    // (The view eases `volume`, muting included, before it gets here.)
    items.push((Item::Ring(d.volume, MAUVE, art::SPEAKER, if d.muted { RED } else { TEXT }), Act::Sound));
    if d.battery >= 0.0 {
        let c = if d.battery <= 0.2 && !d.charging { RED } else { GREEN };
        // Off balanced, the icon takes the profile's colour.
        let ic = d.profile.filter(|p| *p != crate::machine::Profile::Balanced).map_or(TEXT, |p| p.tint());
        items.push((Item::Ring(d.battery, c, if d.charging { art::BOLT } else { art::BATTERY }, ic), Act::Panel("Sys")));
    }
    items.push((Item::Bell(d.beads.clone(), d.quiet), Act::Panel("Notif")));

    let widths: Vec<f32> = items.iter().map(|(it, _)| it.size().0.ceil()).collect();
    let gapx = lk.spacing;
    let total: f32 = widths.iter().sum::<f32>() + gapx * (items.len() as f32 - 1.0);
    let mut x = w - 8.0 - total;
    let mut placed = vec![];
    for ((it, act), iw) in items.iter().zip(widths) {
        let (bw, bh) = it.size();
        let ring = matches!(it, Item::Ring(..));
        let (ix, iy) = (x + js_round((iw - bw) / 2.0), js_round((s - bh) / 2.0));
        let (ix, iy) = if ring { (ix, iy) } else { (snap(ix, gx0), snap(iy, gy0)) };
        placed.push((ix, iy, bw, bh, ring));
        hits.push(Hit { x0: x, x1: x + iw, act: act.clone() });
        x += iw + gapx;
    }
    // The panel look: one band of off-LEDs the width of the strip, the rings
    // (which are not on its grid) cut out.
    if lk.ghost == Ghost::Band {
        let mut cells = vec![];
        let rows = crate::look::rows(lk.font);
        let mut gx = gx0;
        while gx + lk.dot <= w - 8.0 {
            let clear = placed.iter().all(|&(ix, _, bw, _, ring)| !ring || gx + lk.dot + lk.gap <= ix || gx >= ix + bw + lk.gap);
            if clear {
                for r in 0..rows {
                    cells.push((gx, gy0 + r as f32 * pitch));
                }
            }
            gx += pitch;
        }
        crate::ui::draw::dots(pm, &cells, lk.dot, TEXT.a(0.06), 0.0, 0);
    }
    for ((it, act), (ix, iy, bw, bh, _)) in items.iter().zip(placed) {
        sp.put_fx(pm, format!("{it:?}"), ix, iy, bw, bh, fx(act), |p, ox, oy| it.draw(p, ox, oy));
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
    /// Eased ring levels and hover glows.
    tweens: crate::ui::anim::Tweens,
    pointer: Option<f32>,
    /// When something happened worth a little motion.
    space_at: Option<(i64, Instant)>,
    bell_at: Option<Instant>,
    cup_at: Option<Instant>,
    unread: usize,
    awake: bool,
    /// Over the cup, a quip is showing.
    tipping: bool,
    /// Left and right margins: Hyprland's gaps_out, so the strip's ends line
    /// up with the outer edge of the tiled windows' borders. Bar x plus the
    /// left one is screen x.
    inset: (i32, i32),
    /// The idle hop as last drawn (for animating()).
    jolt: Option<(usize, Instant)>,
}

use std::time::Instant;

impl BarView {
    pub fn new(monitor: String) -> BarView {
        BarView {
            monitor,
            sprites: Sprites::default(),
            hits: vec![],
            drawn: None,
            tweens: Default::default(),
            pointer: None,
            space_at: None,
            bell_at: None,
            cup_at: None,
            unread: 0,
            inset: (0, 0),
            awake: false,
            tipping: false,
            jolt: None,
        }
    }

    /// Notices what changed since the last frame and starts its motion.
    fn notice(&mut self, d: &Data, now: Instant) {
        let active = d.active.iter().find(|a| a.0 == self.monitor).map(|a| a.1);
        if let Some(id) = active {
            if self.space_at.map_or(true, |(was, _)| was != id) {
                // No hop for the first frame of all.
                let first = self.drawn.is_none();
                self.space_at = Some((id, if first { now - std::time::Duration::from_secs(5) } else { now }));
            }
        }
        let unread = d.beads.iter().filter(|b| b.is_some()).count();
        if unread > self.unread {
            self.bell_at = Some(now);
        }
        self.unread = unread;
        if d.awake && !self.awake {
            self.cup_at = Some(now);
        }
        self.awake = d.awake;
    }

    fn motion(&self, a: &Act, now: Instant, jolt: Option<(usize, Instant)>, index: &[(Act, usize)], hover: &dyn Fn(&Act) -> f32) -> (f32, f32, f32) {
        use crate::ui::anim::{hypr, t, wiggle};
        let (mut dx, mut dy, mut lit) = (0.0, 0.0, 0.0);
        // Under the pointer: a pixel up and brighter.
        let h = hover(a);
        dy -= 1.0 * h;
        lit += 0.45 * h;
        match a {
            // A workspace you arrive at hops into place.
            Act::Space(id, _) => {
                if let Some((sid, at)) = self.space_at {
                    if sid == *id {
                        dy += -4.0 * (1.0 - hypr(t(at, now, 260)));
                    }
                }
            }
            // A new notification: the bell rings.
            Act::Panel("Notif") => {
                if let Some(at) = self.bell_at {
                    dx += 2.5 * wiggle(t(at, now, 560), 3.0);
                }
            }
            // Coffee's on: the cup jumps and steams bright.
            Act::Cup => {
                if let Some(at) = self.cup_at {
                    let p = t(at, now, 700);
                    dy += -3.0 * wiggle(p, 1.0).abs();
                    lit += 0.9 * (1.0 - p);
                }
            }
            _ => {}
        }
        // Now and then one icon gives a little hop, so the bar feels awake.
        if let Some((n, at)) = jolt {
            if index.iter().any(|(b, i)| b == a && *i == n) {
                let p = t(at, now, 380);
                dy -= 2.0 * (p * std::f32::consts::PI).sin() * (1.0 - p * 0.3);
            }
        }
        (dx, dy, lit)
    }

    fn moving(&self, now: Instant, jolt: Option<(usize, Instant)>) -> bool {
        use crate::ui::anim::t;
        self.tweens.busy(now)
            || self.space_at.map_or(false, |(_, at)| t(at, now, 260) < 1.0)
            || self.bell_at.map_or(false, |at| t(at, now, 560) < 1.0)
            || self.cup_at.map_or(false, |at| t(at, now, 700) < 1.0)
            || jolt.map_or(false, |(_, at)| t(at, now, 380) < 1.0)
    }
    fn at(&self, x: f32) -> Option<&Act> {
        // The last match is the most specific (the first entry is the whole strip).
        self.hits.iter().rev().find(|h| x >= h.x0 && x < h.x1).map(|h| &h.act)
    }
    /// The centre x of a dropdown's icon, in screen x.
    pub fn icon_of(&self, panel: &str) -> Option<f32> {
        let want = |a: &Act| matches!(a, Act::Panel(p) if *p == panel) || (panel == "Sound" && *a == Act::Sound) || (panel == "Sys" && *a == Act::Sun);
        self.hits.iter().find(|h| want(&h.act)).map(|h| self.screen_x((h.x0 + h.x1) / 2.0))
    }
    /// A bar x as screen x (dropdowns and tips place themselves in screen x).
    fn screen_x(&self, x: f32) -> f32 {
        x + self.inset.0 as f32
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
            exclusive: strip_h() as i32,
            keyboard: KeyboardInteractivity::None,
            namespace: "dotshell-bar",
            margin: (0, self.inset.1, 0, self.inset.0),
        }
    }
    fn size(&mut self, cx: &mut Cx) -> (u32, u32) {
        let g = cx.st.gaps_out;
        self.inset = (g[3].max(0), g[1].max(0));
        (0, height())
    }
    fn draw(&mut self, cx: &mut Cx, pm: &mut Pixmap) {
        let now = cx.now;
        let real = cx.st.bar.clone();
        self.notice(&real, now);
        // Rings ease to their level instead of jumping.
        let mut d = real.clone();
        let tw = &mut self.tweens;
        d.volume = tw.get("volume", if real.muted { 0.0 } else { real.volume }, now, 220).max(0.0);
        if real.brightness >= 0.0 {
            d.brightness = tw.get("brightness", real.brightness, now, 220).clamp(0.0, 1.0);
        }
        if real.battery >= 0.0 {
            d.battery = tw.get("battery", real.battery, now, 400).clamp(0.0, 1.0);
        }
        if let Some((l, c, ic)) = real.phone {
            d.phone = Some((tw.get("phone", l, now, 400).clamp(0.0, 1.0), c, ic));
        }
        if let (Some((l, c)), Some(walk)) = (real.plate, real.walk) {
            d.plate = Some((tw.get("plate", l, now, 400).clamp(0.0, 1.0), c));
            d.walk = Some(tw.get("walk", walk, now, 400).clamp(0.0, 1.0));
        }
        // Hover glow per thing under the pointer, eased in and out.
        let over = self.pointer.and_then(|x| self.hits.iter().rev().find(|h| x >= h.x0 && x < h.x1)).map(|h| h.act.clone());
        let mut hovers: Vec<(Act, f32)> = vec![];
        for h in self.hits.iter().skip(1) {
            let key = format!("hover:{:?}", h.act);
            let v = self.tweens.get(&key, if over.as_ref() == Some(&h.act) { 1.0 } else { 0.0 }, now, 140);
            hovers.push((h.act.clone(), v.clamp(0.0, 1.2)));
        }
        let index: Vec<(Act, usize)> = self.hits.iter().skip(1).enumerate().map(|(i, h)| (h.act.clone(), i)).collect();
        let jolt = cx.st.jolt.map(|(n, at)| (n % index.len().max(1), at));
        let hover = |a: &Act| hovers.iter().find(|(b, _)| b == a).map_or(0.0, |h| h.1);
        let mut sprites = std::mem::take(&mut self.sprites);
        let hits = {
            let me = &*self;
            let fx = |a: &Act| me.motion(a, now, jolt, &index, &hover);
            render(pm, &mut sprites, &d, &me.monitor, &fx)
        };
        self.sprites = sprites;
        self.hits = hits;
        self.jolt = jolt;
        self.drawn = Some(real);
    }
    fn input(&self) -> Option<Vec<(i32, i32, i32, i32)>> {
        // Only the strip takes the pointer; the bloom below it is click-through.
        Some(vec![(0, 0, 1 << 15, strip_h() as i32)])
    }
    fn clickable(&self, x: f32, _: f32) -> bool {
        !matches!(self.at(x), None | Some(Act::Empty))
    }
    fn animating(&self, now: Instant) -> bool {
        self.moving(now, self.jolt)
    }
    fn icon_of(&self, panel: &str) -> Option<f32> {
        BarView::icon_of(self, panel)
    }
    fn pointer(&mut self, cx: &mut Cx, ev: &Pointer) {
        match *ev {
            Pointer::Enter(x, _) | Pointer::Motion(x, _) => {
                self.pointer = Some(x);
                // Over the cup: one of caffeinate's quips, under it.
                let cup = self.hits.iter().rev().find(|h| x >= h.x0 && x < h.x1).filter(|h| h.act == Act::Cup).map(|h| self.screen_x((h.x0 + h.x1) / 2.0));
                match (cup, self.tipping) {
                    (Some(c), false) => {
                        self.tipping = true;
                        cx.out.push(Out::Tip(Some((crate::tip::quip(), c, None))));
                    }
                    (None, true) => {
                        self.tipping = false;
                        cx.out.push(Out::Tip(None));
                    }
                    _ => {}
                }
            }
            Pointer::Leave => {
                self.pointer = None;
                if self.tipping {
                    self.tipping = false;
                    cx.out.push(Out::Tip(None));
                }
            }
            Pointer::Press { x, button, .. } => {
                let Some(a) = self.at(x).cloned() else { return };
                let centre = self.screen_x(self.hits.iter().rev().find(|h| x >= h.x0 && x < h.x1).map(|h| (h.x0 + h.x1) / 2.0).unwrap_or(x));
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
                    Act::Cup => {
                        let on = !cx.st.bar.awake;
                        cx.out.push(Out::Bus(crate::dbus::Ask::Awake(on)));
                        // Off: a parting line for a moment, as caffeinate says goodbye.
                        self.tipping = false;
                        cx.out.push(Out::Tip(if on { None } else { Some((crate::tip::quip(), centre, Some(1800))) }));
                    }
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
                    let v = cx.st.bar.brightness + dir as f32 * 0.05;
                    crate::machine::set_brightness(cx.st, cx.out, v);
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
    let still = |_: &Act| (0.0, 0.0, 0.0);
    render(&mut pm, &mut sp, &d, "M", &still);
    let t = std::time::Instant::now();
    for i in 0..200 {
        d.cores[0] = (i % 2) as u8;
        render(&mut pm, &mut sp, &d, "M", &still);
    }
    println!("render: {:.2} ms", t.elapsed().as_secs_f64() * 1000.0 / 200.0);
}
