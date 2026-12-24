// The bar: workspaces on the left, the clock in the middle, and on the right
// only what is worth a glance: who is capturing, keep-awake while it's on,
// the battery, one settings button (everything else lives in its dropdown)
// and the bell, all on a cloth woven with faint dots. Drawn only when what
// it shows changes.
use crate::art;
use crate::ui::draw::Rgba;
use crate::ui::dots::{grid, icon_sized_size, icon_slots, js_round, led_rows, led_text, led_text_w, Cell, LED_DOT, LED_GAP, LED_H, LED_ROWS};
use crate::ui::draw::dots;
use std::collections::HashMap;
use crate::gfx::Canvas;
use tiny_skia::{PixmapPaint, Transform};

/// Each widget drawn once per look into its own small image, bloom and all;
/// the bar is these images laid on the strip. A change re-renders one widget.
pub struct Sprites {
    map: HashMap<String, (Canvas, bool)>,
    /// What the sprites laid now are faded to (the bar turning into the
    /// ruler and back): 1 for most.
    alpha: f32,
}

impl Default for Sprites {
    fn default() -> Self {
        Sprites { map: HashMap::new(), alpha: 1.0 }
    }
}

const PAD: f32 = 16.0;

impl Sprites {
    /// With motion: (dx, dy) in fractional pixels, and `lit` (0-1) laid over
    /// again to brighten the dots and their bloom.
    fn put_fx(&mut self, pm: &mut Canvas, key: String, x: f32, y: f32, w: f32, h: f32, fx: (f32, f32, f32), f: impl FnOnce(&mut Canvas, f32, f32)) {
        let e = self.map.entry(key).or_insert_with(|| {
            let mut sp = Canvas::new((w + 2.0 * PAD).ceil() as u32, (h + 2.0 * PAD).ceil() as u32).unwrap();
            crate::ui::draw::with_bloom(NEON, || f(&mut sp, PAD, PAD));
            (sp, true)
        });
        e.1 = true;
        let a = self.alpha;
        if a <= 0.0 {
            return;
        }
        let (dx, dy, lit) = fx;
        let (px, py) = (x - PAD + dx, y - PAD + dy);
        if dx == 0.0 && dy == 0.0 {
            pm.draw_canvas(px as i32, py as i32, &e.0, &PixmapPaint { opacity: a, ..Default::default() }, Transform::identity());
        } else {
            let pp = PixmapPaint { opacity: a, quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() };
            pm.draw_canvas(0, 0, &e.0, &pp, Transform::from_translate(px, py));
        }
        if lit * a > 0.01 {
            let pp = PixmapPaint { opacity: (lit * a).min(1.0), quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() };
            pm.draw_canvas(0, 0, &e.0, &pp, Transform::from_translate(px.round(), py));
        }
    }
    /// A sprite laid at `opacity` only (a glow that comes and goes).
    fn glow(&mut self, pm: &mut Canvas, key: &str, x: f32, y: f32, w: f32, h: f32, opacity: f32, f: impl FnOnce(&mut Canvas, f32, f32)) {
        let e = self.map.entry(key.to_string()).or_insert_with(|| {
            let mut sp = Canvas::new((w + 2.0 * PAD).ceil() as u32, (h + 2.0 * PAD).ceil() as u32).unwrap();
            f(&mut sp, PAD, PAD);
            (sp, true)
        });
        e.1 = true;
        let pp = PixmapPaint { opacity: opacity.clamp(0.0, 1.0), ..Default::default() };
        pm.draw_canvas((x - PAD).round() as i32, (y - PAD).round() as i32, &e.0, &pp, Transform::identity());
    }
    /// Forget widgets that were not drawn this time.
    fn sweep(&mut self) {
        self.map.retain(|_, v| std::mem::replace(&mut v.1, false));
    }
}

/// The bar's bloom against the panels': a dimmer neon (the Phase bar had
/// none; before it, every lit dot bloomed at full strength).
const NEON: f32 = 0.8;

/// The slow neon breath (0-1) on what is live: the focused workspace and
/// the clock's colon. Quantised, so most ticks that change nothing are not
/// sent on. Breathes only on AC (main.rs ticks the bar then).
pub fn breath(now: Instant) -> f32 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    let t = now.saturating_duration_since(*START.get_or_init(Instant::now)).as_secs_f32();
    let b = 0.5 - 0.5 * (t * std::f32::consts::TAU / 3.6).cos();
    (b * 10.0).round() / 10.0
}

pub const STRIP: u32 = 36;
pub const HEIGHT: u32 = STRIP + 14;

// Everything on the strip shares the LED dot: 3px, 1px apart, round. Text
// is the 5x7 font, icons are seven rows; both are 27px tall.
const PITCH: f32 = LED_DOT + LED_GAP;
/// The space between status items.
const SPACING: f32 = 16.0;

fn icon(pm: &mut Canvas, ox: f32, oy: f32, rows: &[&str], c: Rgba, glow: f32, slots: &[(char, Rgba, f32)]) {
    icon_slots(pm, ox, oy, rows, LED_DOT, LED_GAP, c, glow, slots);
}
fn icon_size(rows: &[&str]) -> (f32, f32) {
    icon_sized_size(rows, LED_DOT, LED_GAP)
}


use crate::pilot::{Lamp, Look};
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
    /// Super caffeinate: awake with the lid shut too. Only while `plugged`.
    pub lid: bool,
    pub plugged: bool,
    /// The cup or the Caffeinate pill is being held down, since then.
    pub hold: Option<Instant>,
    /// Super or not, as a hold just asked: so it shows, until the answer.
    pub wish: Option<bool>,
    /// The cup's purple (0-1), worked out for each frame.
    pub purple: f32,
    /// How bright `film`'s sign is, worked out so too: faint while nothing
    /// is filmed yet, and when it ends.
    pub lit: f32,
    /// The phone's ring: charge, ring colour, icon colour.
    pub phone: Option<(f32, Rgba, Rgba)>,
    /// Eaten against the day's calories (and its colour), walked against the goal.
    pub plate: Option<(f32, Rgba)>,
    pub walk: Option<f32>,
    /// The bell's bead string: six places, (app tint, critical) when filled.
    pub beads: Vec<Option<(Rgba, bool)>>,
    /// Do not disturb: 0 not, 1 without what they say, 2 not at all.
    pub still: u8,
    /// The power profile, when the machine has them; tints the battery icon.
    pub profile: Option<crate::machine::Profile>,
    /// A running timer's draining row (timer.rs).
    pub timer: Option<crate::timer::Look>,
    /// Being captured: microphone, camera, screen (privacy.rs).
    pub privacy: [bool; 3],
    /// The shell films the screen (take/): how long already, and whether it
    /// is about to end.
    pub film: Option<(String, bool)>,
    /// With what plays.
    pub hears: bool,
    /// A film is being written whose print is gone: how much of it there is,
    /// in hundredths (bench/film/write.rs).
    pub cuts: Option<u32>,
    /// A USB stick is there (1), or is being written to its end (2).
    pub stick: u8,
    /// An event starts within 15 minutes: its calendar's colour (calendar.rs).
    pub soon: Option<Rgba>,
    /// The neon breath (0-1) while on AC; None on battery (still).
    pub breath: Option<f32>,
    /// Workspaces out of sight where a long command runs or has ended (pilot.rs).
    pub lamps: Vec<Lamp>,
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
            lid: false,
            plugged: false,
            hold: None,
            wish: None,
            purple: 0.0,
            lit: 1.0,
            phone: None,
            plate: None,
            walk: None,
            beads: vec![None; 6],
            still: 0,
            profile: None,
            timer: None,
            privacy: [false; 3],
            film: None,
            hears: false,
            cuts: None,
            stick: 0,
            soon: None,
            breath: None,
            lamps: vec![],
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Space(i64, String),
    Panel(&'static str),
    Cup,
    Privacy,
    Cuts,
    Stick,
    /// The timer running.
    Timer,
    /// Today's hours, while the clock's blind is down: drag to pull it,
    /// click to roll it up.
    Ruler,
    /// The date and its roll-up mark at the ruler's left (the same, marked).
    RollUp,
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
    /// Percent, charging, its colour.
    Battery(u32, bool, Rgba),
    /// The newest unread notification's colour (red if critical), quiet.
    Bell(Option<Rgba>, u8),
    /// (How bright, in tenths.)
    Privacy([bool; 3], Option<(String, u8)>),
    Cuts(u32),
}

/// A dotted cell with a live charge level. The terminal lights when charging.
pub(crate) fn battery(pm:&mut Canvas,x:f32,y:f32,pct:u32,charging:bool,c:Rgba){
    let mut lit=vec![];
    let mut dim=vec![];
    for i in 0..9 {
        for j in 0..7 {
            let border=i==0||i==8||j==0||j==6;
            if !border && (!(2..=6).contains(&i)|| !(2..=4).contains(&j)){continue}
            let p=(x+i as f32*3.,y+j as f32*3.);
            if border || ((i-2)*3+4-j)*100+50<=pct*15 {lit.push(p)} else {dim.push(p)}
        }
    }
    dots(pm,&lit,2.35,c,if charging {4.6}else{3.4},1);
    dots(pm,&dim,2.35,SURFACE2,0.,0);
    dots(pm,&[(x+27.,y+6.),(x+27.,y+9.),(x+27.,y+12.)],2.6,c,if charging{6.0}else{3.4},1);
}

impl Item {
    fn size(&self) -> (f32, f32) {
        match self {
            Item::Icon(rows, ..) => icon_size(rows),
            Item::Battery(..) => (30.,21.),
            Item::Bell(..) => icon_size(art::bar::BELL),
            Item::Privacy(on, film) => crate::privacy::size(*on, film.as_ref().map(|f| f.0.as_str())),
            Item::Cuts(n) => crate::privacy::cuts_size(*n),
        }
    }
    fn draw(&self, pm: &mut Canvas, x: f32, y: f32) {
        match self {
            Item::Icon(rows, c, g, slots) => icon(pm, x, y, rows, *c, *g, slots),
            Item::Battery(pct, charging, c) => battery(pm, x, y, *pct, *charging, *c),
            // Unread: a badge on the bell in the newest one's colour.
            Item::Bell(badge, still) => {
                let c = [SUBTEXT1, crate::panels::kit::LILAC, OFF][*still as usize % 3];
                let rows: Vec<String> = art::bar::BELL.iter().map(|r| if badge.is_some() { r.to_string() } else { r.replace('b', ".") }).collect();
                let rows: Vec<&str> = rows.iter().map(|r| r.as_str()).collect();
                icon(pm, x, y, &rows, c, if *still == 2 { 0.0 } else { 3.6 }, &[('b', badge.unwrap_or(c), 6.0)]);
            }
            Item::Privacy(on, film) => crate::privacy::draw(pm, x, y, *on, film.as_ref().map(|f| (f.0.as_str(), f.1))),
            Item::Cuts(n) => crate::privacy::cuts(pm, x, y, *n),
        }
    }
}

/// Motion for a thing on the bar: (dx, dy, extra brightness 0-1).
pub type Fx<'a> = &'a dyn Fn(&Act) -> (f32, f32, f32);

/// The weave on the bar's cloth: as faint as the blind's.
const WEAVE: f32 = 0.045;

/// The bar's cloth: the strip with its weave, drawn once into a layer and
/// laid each frame; drawn again only for a new width or (while the bar
/// turns into the ruler) a new corner, in 3 px steps.
#[derive(Default)]
pub struct Cloth {
    cv: Option<Canvas>,
    key: (u32, u32),
}

impl Cloth {
    fn lay(&mut self, pm: &mut Canvas, r: f32) {
        let w = pm.width();
        let r = ((r / 3.0).round() * 3.0).clamp(0.0, 12.0);
        let key = (w, r as u32);
        if self.key != key || self.cv.is_none() {
            let mut cv = match self.cv.take() {
                Some(c) if c.width() == w => c,
                _ => match Canvas::new(w, STRIP) {
                    Some(c) => c,
                    None => return,
                },
            };
            cv.clear();
            let (wf, s) = (w as f32, STRIP as f32);
            strip(&mut cv, wf, s, r);
            // The weave, clear of the rounded corners.
            let c = TEXT.a(WEAVE);
            crate::blind::weave(&mut cv, 0.0, 0.0, wf, s - r, c);
            crate::blind::weave(&mut cv, r, s - r, wf - 2.0 * r, r, c);
            self.cv = Some(cv);
            self.key = key;
        }
        if let Some(cv) = &self.cv {
            pm.draw_canvas_clipped(cv, &PixmapPaint::default(), Transform::identity(), [0, 0, w as i32, STRIP as i32]);
        }
    }
}

/// To the weave's grid: dots at 4k + 1, so text laid there sits on the
/// cloth's own dots (and moves in whole dots).
pub fn on_grid(x: f32) -> f32 {
    ((x - 1.0) / PITCH).round() * PITCH + 1.0
}

/// The roll-up mark beside the ruler's date: a triangle pointing up over
/// a bar (the blind rolling up onto its roller).
const ROLL_UP: &[&str] = &["...#...", "..###..", ".#####.", ".......", "#######"];

/// The strip: flat along the top edge, its bottom corners rounded to match
/// the dropdowns (squared off as the blind comes down under it), with a
/// hairline following the bottom.
fn strip(pm: &mut Canvas, w: f32, s: f32, r: f32) {
    use tiny_skia::PathBuilder;
    let r = r.max(0.5);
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
        pm.fill_path(&p, CRUST.a(0.93));
    }
    let mut edge = PathBuilder::new();
    let (b, r2) = (s - 0.5, r - 0.5);
    let k2 = 0.552_284_8 * r2;
    edge.move_to(0.5, s - r);
    edge.cubic_to(0.5, s - r + k2, 0.5 + r2 - k2, b, 0.5 + r2, b);
    edge.line_to(w - 0.5 - r2, b);
    edge.cubic_to(w - 0.5 - r2 + k2, b, w - 0.5, s - r + k2, w - 0.5, s - r);
    if let Some(p) = edge.finish() {
        pm.stroke_path(&p, TEXT.a(0.09), 1.0);
    }
}

/// A running timer right of the clock: its dots going out one by one, then
/// the minutes left. Returns where it ends.
fn timer_row(pm: &mut Canvas, sp: &mut Sprites, x: f32, s: f32, t: &crate::timer::Look, fx: (f32, f32, f32)) -> f32 {
    let n = crate::timer::DOTS;
    let cells: Vec<Cell> = (0..n).map(|i| if i < t.lit { Cell::Lit(t.color) } else { Cell::Ghost }).collect();
    let dw = n as f32 * PITCH - LED_GAP;
    sp.put_fx(pm, format!("timer{}{:?}", t.lit, t.color), x, js_round((s - LED_DOT) / 2.0), dw, LED_DOT, fx, |p, ox, oy| grid(p, ox, oy, n, &cells, LED_DOT, LED_GAP, GLOW, TEXT.a(0.2)));
    let tx = x + dw + 10.0;
    let lw = led_text_w(&t.text);
    sp.put_fx(pm, format!("t{}{:?}", t.text, t.color), tx, js_round((s - LED_H) / 2.0), lw, LED_H, fx, |p, ox, oy| led_text(p, ox, oy, &t.text, t.color, GLOW, 1));
    tx + lw
}

/// Where the dots under a workspace's number sit (their top).
const BEADS: f32 = 35.0;

/// One of them, at any height: a dot with its light, in a sprite of its own.
fn bead(pm: &mut Canvas, sp: &mut Sprites, x: f32, y: f32, c: Rgba) {
    let was = sp.alpha;
    sp.alpha *= c.3;
    sp.put_fx(pm, format!("bead{:?}", c.a(1.0)), x, y.floor(), LED_DOT, LED_DOT, (0.0, y.fract(), 0.0), |p, ox, oy| dots(p, &[(ox, oy)], LED_DOT, c.a(1.0), 3.6, 1));
    sp.alpha = was;
}

/// The bar turned into today (the clock's blind, blind/): its picture, how
/// far the bar has turned (eased, 0-1), and the spark's brightness and clock.
pub struct RulerLook<'a> {
    pub ruler: &'a crate::blind::view::Ruler,
    pub morph: f32,
    pub live: f32,
    pub t: f32,
}

pub fn render(pm: &mut Canvas, sp: &mut Sprites, cloth: &mut Cloth, d: &Data, monitor: &str, fx: Fx, ruler: Option<RulerLook>, (looks, now): (&HashMap<i64, Look>, Instant)) -> Vec<Hit> {
    pm.clear();
    let w = pm.width() as f32;
    let s = STRIP as f32;
    let m = ruler.as_ref().map_or(0.0, |r| r.morph);
    // Turning into the ruler: the bar's own things fade out in the first
    // half, the ruler's fade in over the second, so the two never show
    // at once; only the clock travels, the cloth stays.
    let a_bar = (1.0 - 2.0 * m).clamp(0.0, 1.0);
    let a_rul = (2.0 * m - 1.0).clamp(0.0, 1.0);
    cloth.lay(pm, 12.0 * (1.0 - m));
    let mut hits = vec![Hit { x0: 0.0, x1: w, act: Act::Empty }];

    // Workspaces (gone while the ruler is up).
    let focused = d.focused == monitor;
    let active = d.active.iter().find(|a| a.0 == monitor).map(|a| a.1);
    let mut x = 8.0;
    sp.alpha = a_bar;
    for ws in d.ws.iter().filter(|w| w.monitor == monitor && a_bar > 0.0) {
        let label: String = if ws.id == 10 { "0".into() } else { ws.name.chars().take(4).collect() };
        let lw = led_text_w(&label);
        let cw = lw + 12.0;
        let current = Some(ws.id) == active;
        // (Peach wants you, as a command that waits does; red has failed.)
        let c = if ws.urgent { PEACH } else if current { YELLOW } else { OVERLAY1 };
        let hot = current && focused;
        // Every workspace a soft neon; the one you're on brighter, wider.
        let (g, n) = if hot { (7.0, 2) } else if current { (4.6, 1) } else { (3.6, 1) };
        let act = Act::Space(ws.id, ws.name.clone());
        let (lx, ly, fx) = (x + js_round((cw - lw) / 2.0), js_round((s - LED_H) / 2.0), fx(&act));
        // What runs there (pilot.rs) colours the number, a row at a time.
        let rows: [Rgba; LED_ROWS] = std::array::from_fn(|y| looks.get(&ws.id).map_or(c, |k| k.row(y, c, now)));
        let key = if rows.iter().all(|r| *r == rows[0]) { format!("t{label}{:?}{g}{n}", rows[0]) } else { format!("t{label}{rows:?}{g}{n}") };
        sp.put_fx(pm, key, lx, ly, lw, LED_H, fx, |p, ox, oy| led_rows(p, ox, oy, &label, &rows, g, n));
        if let Some(k) = looks.get(&ws.id) {
            // (On the edge they lie still, whatever the number does.)
            for (i, up, c) in k.beads(now) {
                bead(pm, sp, lx + js_round((lw - 5.0 * PITCH + LED_GAP) / 2.0) + i as f32 * PITCH + fx.0 * up, BEADS - (BEADS - ly - LED_H + LED_DOT) * up + fx.1 * up, c);
            }
        }
        if a_bar >= 0.5 {
            hits.push(Hit { x0: x, x1: x + cw, act });
        }
        x += cw + 1.0;
    }

    // Today's ruler, and at its left the date with the mark that rolls the
    // blind up (a click anywhere on the ruler does).
    if let Some(r) = &ruler {
        sp.alpha = a_rul;
        r.ruler.draw(pm, a_rul, r.live, r.t);
        let (iw, ih) = icon_size(ROLL_UP);
        // (While the clock is where it would be, soon after the day begins,
        // the date steps aside: the mark alone.)
        let whole = led_text_w(r.ruler.date()) + 12.0 + iw;
        let room = r.ruler.now_x() - 12.0 - led_text_w(&d.time).ceil() - 9.0;
        let date = if 17.0 + whole + 8.0 <= room { r.ruler.date() } else { "" };
        let dw = if date.is_empty() { -12.0 } else { led_text_w(date) };
        let mw = dw + 12.0 + iw;
        let my = js_round((s - LED_H) / 2.0);
        sp.put_fx(pm, format!("rollup{date}"), 17.0, my, mw, LED_H, fx(&Act::RollUp), |p, ox, oy| {
            led_text(p, ox, oy, date, TEXT, 2.0, 1);
            // On the text's dot grid, centred on its middle rows.
            let ix = ox + ((dw + 12.0) / PITCH).round() * PITCH;
            let iy = oy + ((LED_H - ih) / 2.0 / PITCH).round() * PITCH;
            icon(p, ix, iy, ROLL_UP, SUBTEXT1, 2.6, &[]);
        });
        if m >= 0.5 {
            hits.push(Hit { x0: 0.0, x1: w, act: Act::Ruler });
            hits.push(Hit { x0: 0.0, x1: 17.0 + mw + 10.0, act: Act::RollUp });
        }
    }

    // Clock: in the middle, or riding at now on the ruler (on a backing of
    // its own, so the plans pass under it). On the weave's grid, so it
    // moves in whole dots and never sits a pixel off from one frame to the next.
    sp.alpha = 1.0;
    let tw = led_text_w(&d.time);
    let rest = on_grid((w - tw.ceil()) / 2.0);
    let cx = match &ruler {
        Some(r) => on_grid(rest + (r.ruler.now_x() - 12.0 - tw.ceil() - rest) * m),
        None => rest,
    };
    if a_rul > 0.0 {
        crate::ui::rrect(pm, cx - 9.0, 2.0, tw.ceil() + 16.0, s - 4.0, 6.0, BASE.a(0.95 * a_rul));
    }
    sp.put_fx(pm, format!("t{}", d.time), cx, js_round((s - LED_H) / 2.0), tw, LED_H, fx(&Act::Panel("Clock")), |p, ox, oy| led_text(p, ox, oy, &d.time, TEXT, 4.2, 1));
    hits.push(Hit { x0: cx, x1: cx + tw.ceil(), act: Act::Panel("Clock") });
    // The colon breathes: its bloom laid over again, a little, slowly.
    if let (Some(k), Some(i)) = (d.breath, d.time.find(':')) {
        if k > 0.0 {
            let pre = led_text_w(&d.time[..i]);
            let colon = cx + if i == 0 { 0.0 } else { pre + LED_GAP + PITCH };
            let cw = led_text_w(":");
            let (dx, dy, _) = fx(&Act::Panel("Clock"));
            sp.glow(pm, "colon-glow", colon + dx, js_round((s - LED_H) / 2.0) + dy, cw, LED_H, 0.65 * k, |p, ox, oy| led_text(p, ox, oy, ":", YELLOW, 5.0, 1));
        }
    }
    sp.alpha = a_bar;
    if let (Some(c), true) = (d.soon, a_bar > 0.0) {
        // A calendar event starting soon: one still dot left of the clock.
        let x = cx - 14.0 - LED_DOT;
        sp.put_fx(pm, format!("soon{c:?}"), x, js_round((s - LED_DOT) / 2.0), LED_DOT, LED_DOT, fx(&Act::Panel("Clock")), |p, ox, oy| grid(p, ox, oy, 1, &[Cell::Lit(c)], LED_DOT, LED_GAP, GLOW, TEXT.a(0.2)));
        if a_bar >= 0.5 {
            hits.push(Hit { x0: x - 6.0, x1: cx, act: Act::Panel("Clock") });
        }
    }
    if let (Some(t), true) = (&d.timer, a_bar > 0.0) {
        let x1 = timer_row(pm, sp, cx + tw.ceil() + 20.0, s, t, fx(&Act::Timer));
        if a_bar >= 0.5 {
            hits.push(Hit { x0: cx + tw.ceil() + 12.0, x1, act: Act::Timer });
        }
    }
    sp.alpha = 1.0;

    // Status, in reading order. Everything else (network, Bluetooth, sound,
    // brightness, processor, phone, body, music) is in the settings dropdown.
    let mut items: Vec<(Item, Act)> = vec![];
    // (The first of them: nothing else moves as it comes and goes. While the
    // shell films, that is what the bar has to say.)
    if let Some(n) = d.cuts.filter(|_| d.film.is_none()) {
        items.push((Item::Cuts(n), Act::Cuts));
    }
    if d.privacy.iter().any(|on| *on) {
        items.push((Item::Privacy(d.privacy, d.film.as_ref().map(|f| (f.0.clone(), (d.lit * 10.0).round() as u8))), Act::Privacy));
    }
    if d.hears && d.film.is_some() {
        items.push((Item::Icon(art::bar::SPEAKER, RED, GLOW, vec![]), Act::Privacy));
    }
    if d.stick > 0 {
        let c = if d.stick == 2 { PEACH } else { SUBTEXT1 };
        items.push((Item::Icon(art::bar::STICK, c, if d.stick == 2 { GLOW } else { 3.6 }, vec![]), Act::Stick));
    }
    // Keep-awake only while it's on: the one setting easy to forget.
    if d.awake {
        // The steam lighter than the mug, with a little bloom of its own.
        // Super caffeinate: purple, glowing, breathing with the rest. Held
        // down it goes from one to the other, in steps (each is a sprite).
        let k = (8.0 * d.purple).round() / 8.0;
        let c = crate::coffee::mix(FLAMINGO, MAUVE, k);
        let glow = GLOW + k * (4.0 + if d.lid { 2.0 * d.breath.unwrap_or(0.0) } else { 0.0 });
        items.push((Item::Icon(art::bar::CUP, c, glow, vec![('a', c.a(0.8 + 0.2 * k), 0.4 + 0.6 * k)]), Act::Cup));
    }
    if d.battery >= 0.0 {
        let low = d.battery <= 0.2 && !d.charging;
        let c = if low { RED } else if d.battery <= 0.35 && !d.charging { YELLOW } else if d.charging { YELLOW } else { TEXT };
        items.push((Item::Battery(js_round(d.battery * 100.0) as u32, d.charging, c), Act::Panel("Power")));
    }
    items.push((Item::Icon(art::bar::GEAR, TEXT, 3.6, vec![]), Act::Panel("Settings")));
    // The beads' last filled place is the newest.
    let newest = d.beads.iter().rev().flatten().next().map(|&(c, critical)| if critical { RED } else { c });
    let critical = d.beads.iter().flatten().any(|b| b.1);
    items.push((Item::Bell(if critical { Some(RED) } else { newest }, d.still), Act::Panel("Notif")));

    let widths: Vec<f32> = items.iter().map(|(it, _)| it.size().0.ceil()).collect();
    let total: f32 = widths.iter().sum::<f32>() + SPACING * (items.len() as f32 - 1.0);
    let mut x = w - 8.0 - total;
    for ((it, act), iw) in items.iter().zip(widths) {
        let (bw, bh) = it.size();
        sp.put_fx(pm, format!("{it:?}"), x + js_round((iw - bw) / 2.0), js_round((s - bh) / 2.0), bw, bh, fx(act), |p, ox, oy| it.draw(p, ox, oy));
        hits.push(Hit { x0: x, x1: x + iw, act: act.clone() });
        x += iw + SPACING;
    }
    sp.sweep();
    hits
}

// ---- as a surface -------------------------------------------------------------------

use crate::blind::thread::Way;
use crate::view::{Cx, Out, Pointer, Spec, View, BTN_LEFT, BTN_MIDDLE};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};

pub struct BarView {
    monitor: String,
    sprites: Sprites,
    hits: Vec<Hit>,
    drawn: Option<Data>,
    /// The cup is held down: its middle, and whether a hold will swap it.
    cup_down: Option<(f32, bool)>,
    /// It has been held long enough: nothing moves any more.
    cup_ripe: bool,
    lid: bool,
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
    /// When a timer last ended: the strip flashes.
    flash: Option<Instant>,
    /// The focused workspace and the breath on it, on AC.
    hot: Option<(i64, f32)>,
    /// Today's ruler, while the clock's blind hangs from this bar.
    ruler: crate::blind::view::Ruler,
    /// The ruler is being dragged: the blind follows.
    pulling: bool,
    /// Where the timer's thread is taken hold of, on the ruler.
    grip: Option<f32>,
    /// The press began on the now line or the end of the timer's thread.
    threading: bool,
    /// The strip and its weave, kept as a layer.
    cloth: Cloth,
    /// How each workspace's number stands with what runs there (pilot.rs).
    looks: HashMap<i64, Look>,
    /// One of them was on its way in the last frame: it takes one more to
    /// rest where it is.
    settling: bool,
}

use std::time::Instant;

impl BarView {
    pub fn new(monitor: String) -> BarView {
        BarView {
            monitor,
            sprites: Sprites::default(),
            hits: vec![],
            drawn: None,
            cup_down: None,
            cup_ripe: false,
            lid: false,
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
            flash: None,
            hot: None,
            ruler: Default::default(),
            pulling: false,
            grip: None,
            threading: false,
            cloth: Cloth::default(),
            looks: HashMap::new(),
            settling: false,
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
        if (d.awake && !self.awake) || (d.lid && !self.lid) {
            self.cup_at = Some(now);
        }
        self.awake = d.awake;
        self.lid = d.lid;
        // A number that has just come shows what it should at once.
        let still = !d.charging && d.battery >= 0.0;
        self.looks.retain(|id, _| d.ws.iter().any(|w| w.id == *id && w.monitor == self.monitor));
        for w in d.ws.iter().filter(|w| w.monitor == self.monitor) {
            let lamp = d.lamps.iter().find(|l| l.space == w.id);
            self.looks.entry(w.id).or_insert_with(|| Look::new(lamp, now)).set(lamp, still, now);
        }
    }

    fn motion(&self, a: &Act, now: Instant, jolt: Option<(usize, Instant)>, index: &[(Act, usize)], hover: &dyn Fn(&Act) -> f32) -> (f32, f32, f32) {
        use crate::ui::anim::{hypr, t, wiggle};
        let (mut dx, mut dy, mut lit) = (0.0, 0.0, 0.0);
        // Under the pointer: a pixel up and brighter.
        let h = hover(a);
        dy -= 1.0 * h;
        lit += 0.45 * h;
        match a {
            // A workspace you arrive at hops into place. The one you're on
            // breathes.
            Act::Space(id, _) => {
                if let Some((hot, b)) = self.hot {
                    if hot == *id {
                        lit += 0.4 * b;
                    }
                }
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
            || self.settling
            || self.looks.values().any(|k| k.busy(now))
            || self.space_at.map_or(false, |(_, at)| t(at, now, 260) < 1.0)
            || self.bell_at.map_or(false, |at| t(at, now, 560) < 1.0)
            || self.cup_at.map_or(false, |at| t(at, now, 700) < 1.0)
            || jolt.map_or(false, |(_, at)| t(at, now, 380) < 1.0)
    }
    fn at(&self, x: f32) -> Option<&Act> {
        // The last match is the most specific (the first entry is the whole strip).
        self.hits.iter().rev().find(|h| x >= h.x0 && x < h.x1).map(|h| &h.act)
    }
    /// The centre x of a dropdown's icon, in screen x. Every settings page
    /// hangs from the settings button.
    pub fn icon_of(&self, panel: &str) -> Option<f32> {
        let panel = if crate::panels::settings_page(panel).is_some() { "Settings" } else { panel };
        let want = |a: &Act| matches!(a, Act::Panel(p) if *p == panel);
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
            exclusive: STRIP as i32,
            keyboard: KeyboardInteractivity::None,
            namespace: "dotshell-bar",
            margin: (0, self.inset.1, 0, self.inset.0),
        }
    }
    fn size(&mut self, cx: &mut Cx) -> (u32, u32) {
        let g = cx.st.gaps_out;
        self.inset = (g[3].max(0), g[1].max(0));
        (0, HEIGHT)
    }
    fn draw(&mut self, cx: &mut Cx, pm: &mut Canvas) {
        let now = cx.now;
        if self.cup_down.is_some() {
            if let Some(to) = crate::coffee::ripe(&mut cx.st.bar, now) {
                crate::coffee::ask(cx, to);
                self.cup_ripe = true;
            }
        }
        let real = cx.st.bar.clone();
        self.notice(&real, now);
        let mut d = real.clone();
        d.purple = self.tweens.soft("purple", crate::coffee::purple(&d, now), now, crate::coffee::ease(&d)).clamp(0.0, 1.0);
        d.lit = self.tweens.get("film", if d.film.as_ref().is_some_and(|f| !f.1) { 1.0 } else { 0.4 }, now, 140).clamp(0.4, 1.0);
        // On AC the live things breathe (main.rs ticks the bar a few times a
        // second for it); on battery the bar is still between events.
        if d.charging || d.battery < 0.0 {
            d.breath = Some(breath(now));
        }
        self.hot = d.active.iter().find(|a| a.0 == self.monitor && d.focused == self.monitor).map(|a| a.1).zip(d.breath);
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
        // The clock's blind on this monitor: the bar becomes today.
        let blind = &mut cx.st.blind;
        let ruler_on = blind.on(&self.monitor) && {
            blind.step(now);
            blind.open > 0.0
        };
        self.grip = ruler_on.then(|| crate::blind::thread::handle(cx.st, pm.width() as f32)).flatten();
        if ruler_on {
            self.ruler.prepare(cx.st, pm.width() as f32);
            let thread = crate::blind::thread::look(cx.st, pm.width() as f32, now);
            cx.st.blind.ruler_live = self.ruler.sparks() && thread.is_none();
            // (Clear of the clock, on its backing at now.)
            let left = on_grid(self.ruler.now_x() - 12.0 - led_text_w(&cx.st.bar.time).ceil()) - 9.0;
            self.ruler.thread(thread, pm.width() as f32, left);
        } else if !cx.st.blind.on(&self.monitor) {
            self.ruler = Default::default();
        }
        let b = &cx.st.blind;
        let mut sprites = std::mem::take(&mut self.sprites);
        let mut cloth = std::mem::take(&mut self.cloth);
        let hits = {
            let me = &*self;
            let fx = |a: &Act| me.motion(a, now, jolt, &index, &hover);
            let look = ruler_on.then(|| RulerLook { ruler: &me.ruler, morph: b.morph(), live: b.live(now), t: crate::blind::view::clock(now) });
            render(pm, &mut sprites, &mut cloth, &d, &me.monitor, &fx, look, (&me.looks, now))
        };
        self.sprites = sprites;
        self.cloth = cloth;
        self.hits = hits;
        self.jolt = jolt;
        self.settling = self.looks.values().any(|k| k.busy(now));
        // A timer just ended: the strip pulses peach three times.
        self.flash = cx.st.timer.flash;
        if let Some(k) = crate::timer::flash(self.flash, now) {
            crate::ui::rrect(pm, 0.0, -12.0, pm.width() as f32, STRIP as f32 + 12.0, 12.0, PEACH.a(0.35 * k));
        }
        self.drawn = Some(real);
    }
    fn input(&self) -> Option<Vec<(i32, i32, i32, i32)>> {
        // Only the strip takes the pointer; the bloom below it is click-through.
        Some(vec![(0, 0, 1 << 15, STRIP as i32)])
    }
    fn clickable(&self, x: f32, _: f32) -> bool {
        !matches!(self.at(x), None | Some(Act::Empty))
    }
    fn pulls(&self, x: f32, _: f32) -> bool {
        self.threading || self.grip.is_some_and(|g| (x - g).abs() <= crate::blind::thread::GRIP)
    }
    fn animating(&self, now: Instant) -> bool {
        self.cup_down.is_some_and(|c| c.1 && !self.cup_ripe) || self.moving(now, self.jolt) || crate::timer::flash(self.flash, now).is_some()
    }
    fn icon_of(&self, panel: &str) -> Option<f32> {
        BarView::icon_of(self, panel)
    }
    fn pointer(&mut self, cx: &mut Cx, ev: &Pointer) {
        match *ev {
            Pointer::Enter(x, y) | Pointer::Motion(x, y) => {
                self.pointer = Some(x);
                // From the now line (or the end of the timer's thread): the
                // blind goes with it, until it turns out to go sideways.
                if self.threading {
                    match crate::blind::thread::pull(cx.st, x, y) {
                        Way::Open => {}
                        Way::Thread(changed) => {
                            if changed {
                                cx.out.push(Out::Changed);
                            }
                            if std::mem::take(&mut self.pulling) {
                                cx.st.blind.let_be();
                            }
                        }
                        Way::Blind => self.threading = false,
                    }
                }
                if self.pulling {
                    cx.st.blind.pull(y - STRIP as f32, cx.now);
                }
                // Over the cup: one of caffeinate's quips, under it. Over the
                // privacy dots: who is capturing what. Over the battery: its
                // percentage, which the bar no longer spells out. Over the
                // clock: what was said under it lately.
                let over = self.hits.iter().rev().find(|h| x >= h.x0 && x < h.x1).filter(|h| matches!(h.act, Act::Cup | Act::Privacy | Act::Stick | Act::Panel("Power" | "Clock"))).map(|h| (h.act.clone(), self.screen_x((h.x0 + h.x1) / 2.0)));
                // (Only the shell itself: the time says it.)
                let over = over.filter(|o| o.0 != Act::Privacy || !cx.st.privacy.tip().is_empty());
                let lately = || cx.st.said.list(cx.now, crate::tip::LATELY).filter(|_| !cx.st.blind.on(&self.monitor));
                let over = over.filter(|o| o.0 != Act::Panel("Clock") || lately().is_some());
                match (over, self.tipping) {
                    (Some((a, c)), false) => {
                        self.tipping = true;
                        let b = &cx.st.bar;
                        let text = match a {
                            Act::Privacy => cx.st.privacy.tip(),
                            Act::Stick => crate::sticks::tip(cx.st),
                            // The level; charging shows in the icon.
                            Act::Panel("Clock") => lately().unwrap_or_default(),
                            Act::Panel(_) => format!("{}%", js_round(b.battery * 100.0)),
                            _ if b.lid => "stays on with the lid shut".into(),
                            _ => crate::tip::quip(),
                        };
                        cx.out.push(Out::Tip(Some((text, c, None))));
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
                // (A pointer that is held does not leave: it was taken away.)
                if std::mem::take(&mut self.threading) {
                    cx.st.blind.thread.drop();
                    cx.out.push(Out::Changed);
                }
                if std::mem::take(&mut self.pulling) {
                    cx.st.blind.let_be();
                    cx.out.push(Out::Changed);
                }
                if self.cup_down.take().is_some() {
                    cx.st.bar.hold = None;
                }
                if self.tipping {
                    self.tipping = false;
                    cx.out.push(Out::Tip(None));
                }
            }
            Pointer::Release { x, y, .. } if self.cup_down.is_some() => {
                let (centre, holding) = self.cup_down.take().unwrap_or_default();
                // (Let go somewhere else: never mind.)
                let on = (0.0..STRIP as f32).contains(&y) && matches!(self.at(x), Some(Act::Cup));
                if let Some(to) = crate::coffee::release(&mut cx.st.bar, holding).filter(|_| on) {
                    // A parting line for a moment, as caffeinate says goodbye.
                    self.tipping = false;
                    crate::coffee::ask(cx, to);
                    let quip = crate::tip::quip();
                    let ms = crate::tip::to_read(&quip);
                    cx.out.push(Out::Tip(Some((quip, centre, Some(ms)))));
                }
            }
            // (Another button does nothing to a thread in hand.)
            Pointer::Press { .. } if cx.st.blind.thread.held() => {}
            Pointer::Release { button, .. } if cx.st.blind.thread.held() && button != BTN_LEFT => {}
            Pointer::Release { .. } if std::mem::take(&mut self.threading) && crate::blind::thread::release(cx.st, cx.now) => cx.out.push(Out::Changed),
            Pointer::Release { .. } if self.pulling => {
                self.pulling = false;
                // A click (no real drag) rolls it all the way up.
                cx.st.blind.release(crate::blind::Tug::Up, cx.now);
            }
            Pointer::Press { x, y, button } => {
                let Some(a) = self.at(x).cloned() else { return };
                let centre = self.screen_x(self.hits.iter().rev().find(|h| x >= h.x0 && x < h.x1).map(|h| (h.x0 + h.x1) / 2.0).unwrap_or(x));
                match a {
                    // Lit: to the very window it is lit for.
                    Act::Space(id, name) => cx.out.push(Out::Hypr(match cx.st.bar.lamps.iter().find(|l| l.space == id && l.light.is_some()) {
                        Some(l) => format!("hl.dsp.focus({{ window = \"address:0x{}\" }})", l.window),
                        None => focus_space(id, &name),
                    })),
                    Act::Panel("Notif") if button == BTN_MIDDLE => {
                        cx.st.notifs.hush();
                        cx.out.push(Out::Changed);
                    }
                    Act::Panel(p) => {
                        if self.tipping {
                            self.tipping = false;
                            cx.out.push(Out::Tip(None));
                        }
                        cx.out.push(Out::Panel(p.into(), centre));
                    }
                    Act::Cup => {
                        // Plugged in, a hold swaps caffeinate and super; a
                        // click (let go before that) turns it off.
                        self.cup_ripe = false;
                        self.cup_down = Some((centre, crate::coffee::press(&mut cx.st.bar, cx.now)));
                    }
                    // A press on the ruler takes hold of the blind: a drag
                    // pulls it, a click rolls it up.
                    Act::Ruler | Act::RollUp => {
                        if self.tipping {
                            self.tipping = false;
                            cx.out.push(Out::Tip(None));
                        }
                        self.pulling = true;
                        self.threading = button == BTN_LEFT && a == Act::Ruler && crate::blind::thread::grab(cx.st, x, y, self.ruler.width());
                        cx.st.blind.grab(y - STRIP as f32, cx.now);
                    }
                    // A click on empty bar closes whatever is open.
                    // What the shell films itself ends there.
                    Act::Privacy if cx.st.bar.film.is_some() => cx.out.push(Out::Take),
                    Act::Cuts => cx.out.push(Out::Unwrite),
                    Act::Stick => {
                        if std::mem::take(&mut self.tipping) {
                            cx.out.push(Out::Tip(None));
                        }
                        crate::sticks::click(cx.st);
                        cx.out.push(Out::Changed);
                    }
                    Act::Timer => cx.out.push(crate::sand::open()),
                    Act::Empty | Act::Privacy => cx.out.push(Out::ClosePanel),
                }
            }
            // Over the ruler or the clock while the blind is down: the blind a
            // notch up or down (it counts gestures, from every event).
            Pointer::Pan { .. } => {}
            Pointer::Swipe { x, dir, .. } => {
                if matches!(self.at(x), Some(Act::Ruler | Act::RollUp | Act::Panel("Clock"))) && cx.st.blind.on(&self.monitor) {
                    cx.st.blind.scroll(dir, cx.now);
                }
            }
            Pointer::Scroll { x, dir, .. } => match self.at(x).cloned() {
                Some(Act::Ruler | Act::RollUp | Act::Panel("Clock")) if cx.st.blind.on(&self.monitor) => {}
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
    let mut pm = Canvas::new(1920, HEIGHT).unwrap();
    let mut sp = Sprites::default();
    let mut cloth = Cloth::default();
    let still = |_: &Act| (0.0, 0.0, 0.0);
    let looks = HashMap::new();
    render(&mut pm, &mut sp, &mut cloth, &d, "M", &still, None, (&looks, Instant::now()));
    let t = std::time::Instant::now();
    for i in 0..200 {
        d.cores[0] = (i % 2) as u8;
        render(&mut pm, &mut sp, &mut cloth, &d, "M", &still, None, (&looks, t));
    }
    println!("render: {:.2} ms", t.elapsed().as_secs_f64() * 1000.0 / 200.0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pilot::Light;
    use crate::shot::flicker::Guard;
    use crate::state::State;
    use std::time::Duration;

    const W: u32 = 1000;
    /// How much of the bar is looked at, and how many times its size.
    const PART: (u32, u32) = (170, 4);

    /// The bar as the shell draws it, a frame at a time.
    struct Desk {
        st: State,
        text: crate::ui::text::Text,
        bar: BarView,
        pm: Canvas,
        now: Instant,
        frames: u32,
    }

    impl Desk {
        fn new() -> Desk {
            let mut st = State::demo();
            st.bar.charging = false;
            let mut d = Desk { st, text: Default::default(), bar: BarView::new("DEMO".into()), pm: Canvas::new(W, HEIGHT).unwrap(), now: Instant::now(), frames: 0 };
            d.draw();
            d
        }
        fn draw(&mut self) {
            let mut outs = vec![];
            let mut cx = Cx { st: &mut self.st, text: &mut self.text, out: &mut outs, now: self.now, screen_w: W as f32, screen_h: 1080.0 };
            self.pm.clear();
            self.bar.draw(&mut cx, &mut self.pm);
            self.frames += 1;
        }
        fn frame(&mut self, asked: bool) {
            self.now += Duration::from_micros(16_667);
            if asked || self.bar.animating(self.now) {
                self.draw();
            }
        }
        fn lamp(&mut self, space: i64, dots: u8, light: Option<Light>) {
            self.st.bar.lamps.retain(|l| l.space != space);
            if dots > 0 || light.is_some() {
                self.st.bar.lamps.push(Lamp { space, dots, light, window: "a".into() });
            }
        }
        /// Only the workspaces, big enough for the checker to see one dot.
        fn big(&self) -> Canvas {
            let (w, k) = PART;
            let src = self.pm.pixmap().unwrap();
            let mut out = tiny_skia::Pixmap::new(w * k, HEIGHT * k).unwrap();
            for y in 0..HEIGHT * k {
                for x in 0..w * k {
                    out.pixels_mut()[(y * w * k + x) as usize] = src.pixel(x / k, y / k).unwrap();
                }
            }
            Canvas::Cpu(out)
        }
    }

    /// Commands starting, ending and waiting on random workspaces while you
    /// go from one to the next, at any moment of each other's motion.
    #[test]
    fn pilot_lights_do_not_flicker() {
        for mut g in Guard::each() {
            let mut d = Desk::new();
            let mut wait = 0;
            for _ in 0..900 {
                let asked = wait == 0;
                if asked {
                    // Often within a few frames of the last, now and then at rest.
                    wait = if g.dice(6) == 0 { 40 } else { g.dice(14) };
                    let id = 1 + g.dice(4) as i64;
                    let here = d.st.bar.active[0].1;
                    match g.dice(5) {
                        0 | 1 => {
                            d.st.bar.active[0].1 = id;
                            d.lamp(id, 0, None);
                        }
                        2 if id != here => d.lamp(id, 1 + g.dice(5) as u8, None),
                        n if id != here => d.lamp(id, 0, Some([Light::Done, Light::Failed, Light::Waiting][(n as usize + g.dice(2) as usize) % 3])),
                        _ => {}
                    }
                } else {
                    wait -= 1;
                }
                d.frame(asked);
                g.look(&d.big(), "bar", &d.bar, &[], asked);
            }
        }
    }

    /// A frame's biggest step of one pixel's one channel.
    fn step(a: &Canvas, b: &Canvas) -> u8 {
        a.pixmap().unwrap().data().iter().zip(b.pixmap().unwrap().data()).map(|(a, b)| a.abs_diff(*b)).max().unwrap()
    }

    /// The light fills the number within half a second, and its end is not
    /// to be seen (rows drawn one by one, then the number as one again).
    #[test]
    fn a_light_settles_and_rests() {
        let mut d = Desk::new();
        // (What can be hovered is known, and eased, from the second frame on.)
        d.frame(true);
        (0..60).for_each(|_| d.frame(false));
        d.lamp(3, 5, None);
        // On battery a dot is one redraw.
        d.frame(true);
        let n = d.frames;
        for _ in 0..200 {
            d.frame(false);
        }
        assert_eq!(d.frames, n);
        d.lamp(3, 0, Some(Light::Done));
        d.frame(true);
        let (mut was, mut last) = (d.big(), vec![]);
        for _ in 0..60 {
            d.frame(false);
            let now = d.big();
            last.push(step(&was, &now));
            was = now;
        }
        assert!(d.frames - n <= 32, "{} frames", d.frames - n);
        let end = last.iter().rposition(|s| *s > 0).unwrap();
        assert!(last[end] <= 24, "ends with a jump: {last:?}");
    }
}
