// The bar: workspaces on the left, the clock in the middle, and on the right
// only what is worth a glance: who is capturing, keep-awake while it's on,
// the battery, one settings button (everything else lives in its dropdown)
// and the bell, all on a cloth woven with faint dots. Drawn only when what
// it shows changes.
mod small;
mod tips;

use crate::art;
use crate::ui::draw::Rgba;
use crate::ui::dots::{grid, icon_sized_size, icon_slots, js_round, led_rows, led_text, led_text_w, Cell, LED_DOT, LED_GAP, LED_H, LED_ROWS};
use crate::ui::draw::{dots, dots_k, fill_rect};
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

/// What begins within the quarter of an hour: its name, short, and how long until then.
#[derive(Clone, PartialEq, Debug)]
pub struct Soon {
    pub what: String,
    pub wait: String,
    pub color: Rgba,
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
    /// What that is and when, as the bar writes it.
    pub next: Option<Soon>,
    /// The day beside the clock ("TUE 29").
    pub date: String,
    /// On no network, and not only for a moment.
    pub offline: bool,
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
            next: None,
            date: String::new(),
            offline: false,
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
    /// The day beside the clock, and what is soon: to be clicked they are the
    /// clock's, and say more of themselves.
    Date,
    Soon,
    /// What is only there while something is not as it should be.
    Offline,
    Muted,
    /// Today's hours, while the clock's blind is down: drag to pull it,
    /// click to roll it up.
    Ruler,
    /// One of today's plans on them (the so-and-so-many-th).
    Plan(usize),
    Empty,
}

impl Act {
    /// The clock and what stands with it.
    fn clock(&self) -> bool {
        matches!(self, Act::Panel("Clock") | Act::Date | Act::Soon)
    }
}

#[derive(Clone, Debug)]
pub struct Hit {
    pub x0: f32,
    pub x1: f32,
    /// The middle of what is drawn there (what it opens hangs from that).
    pub mid: f32,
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

/// The battery as the bar has it: as tall as its other icons and on their
/// grid. What is in it fills from the left, a column from its foot; plugged in,
/// that and the terminal are green, and the shell stays as it was.
fn cell(pm: &mut Canvas, x: f32, y: f32, pct: u32, charging: bool, c: Rgba) {
    let (mut shell, mut full, mut empty, mut tip) = (vec![], vec![], vec![], vec![]);
    let of = art::bar::CELL.iter().map(|r| r.matches('b').count()).sum::<usize>() as u32;
    for (j, row) in art::bar::CELL.iter().enumerate() {
        for (i, k) in row.chars().enumerate() {
            let p = (x + i as f32 * PITCH, y + j as f32 * PITCH);
            match k {
                '#' => shell.push(p),
                't' => tip.push(p),
                // (Three rows of them, from the third.)
                'b' => {
                    let n = (i as u32 - 2) * 3 + (4 - j as u32);
                    if (n * 100 + 50) <= pct * of { full.push(p) } else { empty.push(p) }
                }
                _ => {}
            }
        }
    }
    let live = if charging { GREEN } else { c };
    dots(pm, &empty, LED_DOT, SURFACE2, 0.0, 0);
    dots(pm, &shell, LED_DOT, c, 3.6, 1);
    dots(pm, &full, LED_DOT, live, 3.6, 1);
    dots(pm, &tip, LED_DOT, live, 3.6, 1);
}

/// A dotted cell with a live charge level, as the settings have it. The terminal lights when charging.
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
            Item::Battery(..) => icon_size(art::bar::CELL),
            Item::Bell(..) => icon_size(art::bar::BELL),
            Item::Privacy(on, film) => crate::privacy::size(*on, film.as_ref().map(|f| f.0.as_str())),
            Item::Cuts(n) => crate::privacy::cuts_size(*n),
        }
    }
    fn draw(&self, pm: &mut Canvas, x: f32, y: f32) {
        match self {
            Item::Icon(rows, c, g, slots) => icon(pm, x, y, rows, *c, *g, slots),
            Item::Battery(pct, charging, c) => cell(pm, x, y, *pct, *charging, *c),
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

    /// The same again over `w` pixels from `x`: what was there is gone.
    fn patch(&self, pm: &mut Canvas, x: f32, w: f32) {
        if let Some(cv) = &self.cv {
            pm.draw_canvas_clipped(cv, &PixmapPaint::default(), Transform::identity(), [x as i32, 0, (x + w) as i32, STRIP as i32]);
        }
    }
}

/// To the weave's grid: dots at 4k + 1, so text laid there sits on the
/// cloth's own dots (and moves in whole dots).
pub fn on_grid(x: f32) -> f32 {
    ((x - 1.0) / PITCH).round() * PITCH + 1.0
}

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
    let tx = x + dw + 9.0;
    let lw = led_text_w(&t.text);
    sp.put_fx(pm, format!("t{}{:?}", t.text, t.color), tx, js_round((s - LED_H) / 2.0), lw, LED_H, fx, |p, ox, oy| led_text(p, ox, oy, &t.text, t.color, GLOW, 1));
    tx + lw
}

/// The room a timer has, whatever it says, so what is right of it stays put.
fn timer_room() -> f32 {
    crate::timer::DOTS as f32 * PITCH + 8.0 + led_text_w("00M") + 1.0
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

// ---- where things are ------------------------------------------------------------

/// The first dot from either end. (The right end's is the last column that
/// is as far in on the grid.)
const MARGIN: f32 = 12.0;
/// The clock's five characters, whatever they are: the hour's first is not
/// written when it is nought, and has its room all the same, so the colon is
/// always in the middle and nothing beside it moves.
const CLOCK_W: f32 = 25.0 * PITCH - LED_GAP;
/// The clock to what stands beside it.
const BESIDE: f32 = 20.0;
/// Now's column to the clock that rides with it, dark between them.
const RIDE: f32 = 12.0;

fn g4(v: f32) -> f32 {
    (v / PITCH).round() * PITCH
}

/// The clock as it is written, and how far in from its place it begins.
fn written(time: &str) -> (&str, f32) {
    match time.strip_prefix('0') {
        Some(t) => (t, led_text_w(time) - led_text_w(t)),
        None => (time, 0.0),
    }
}

/// Something on the bar and where: at rest, and on the ruler (None: there is
/// no room for it there, and it gives way).
struct Seat<T> {
    it: T,
    w: f32,
    rest: f32,
    up: Option<f32>,
}

impl<T> Seat<T> {
    /// Where it is on the way there, in whole pixels, and how much of it.
    fn at(&self, m: f32) -> (f32, f32) {
        match self.up {
            Some(up) => ((self.rest + (up - self.rest) * m).round(), 1.0),
            None => (self.rest, 1.0 - m),
        }
    }
}

/// The workspaces from the left. On the ruler the one that is here and those
/// that have something to say are there as far as the hours leave room (the
/// second of `room`), the others where the day has room too (the first).
fn spaces<'a>(d: &'a Data, monitor: &str, room: Option<(f32, f32)>) -> Vec<Seat<(&'a Ws, String)>> {
    let active = d.active.iter().find(|a| a.0 == monitor).map(|a| a.1);
    let mut out = vec![];
    let mut x = MARGIN + 1.0;
    for ws in d.ws.iter().filter(|w| w.monitor == monitor) {
        let label: String = if ws.id == 10 { "0".into() } else { ws.name.chars().take(4).collect() };
        let w = led_text_w(&label);
        out.push(Seat { it: (ws, label), w, rest: x, up: None });
        x += w + 13.0;
    }
    let Some((room, most)) = room else { return out };
    // Here, then what has something to say, then the rest.
    let class = |ws: &Ws| if Some(ws.id) == active { 0 } else if ws.urgent || d.lamps.iter().any(|l| l.space == ws.id) { 1 } else { 2 };
    let mut order: Vec<usize> = (0..out.len()).collect();
    order.sort_by_key(|i| class(out[*i].it.0));
    let (mut stays, mut used) = (vec![false; out.len()], MARGIN + 1.0 - 13.0);
    for i in order {
        let (w, class) = (out[i].w + 13.0, class(out[i].it.0));
        if class == 0 || used + w <= if class == 1 { most } else { room } {
            used += w;
            stays[i] = true;
        }
    }
    let mut x = MARGIN + 1.0;
    for (s, _) in out.iter_mut().zip(stays).filter(|(_, stay)| *stay) {
        s.up = Some(x);
        x += s.w + 13.0;
    }
    out
}

/// What is most worth its room on the ruler (the least first): what is being
/// recorded and an empty battery, then what is always there.
fn rank(act: &Act, d: &Data) -> usize {
    match act {
        Act::Privacy => 0,
        Act::Panel("Power") if d.battery <= 0.2 && !d.charging => 1,
        Act::Panel("Notif") => 2,
        Act::Panel("Settings") => 3,
        Act::Panel("Power") => 4,
        Act::Cuts => 5,
        Act::Offline => 6,
        Act::Stick => 7,
        Act::Muted => 8,
        _ => 9,
    }
}

/// Status, in reading order. Everything else (network, Bluetooth, sound,
/// brightness, processor, phone, body, music) is in the settings dropdown.
fn status(d: &Data) -> Vec<(Item, Act)> {
    let mut items: Vec<(Item, Act)> = vec![];
    // What is not as it should be, only while it is not: left of all the
    // others, so nothing moves as it comes and goes.
    if d.offline {
        items.push((Item::Icon(art::bar::NO_NET, OVERLAY1, 0.0, vec![('z', RED, 3.0)]), Act::Offline));
    }
    if d.muted {
        items.push((Item::Icon(art::bar::MUTED, OVERLAY1, 0.0, vec![('z', SUBTEXT1, 2.4)]), Act::Muted));
    }
    // (While the shell films, that is what the bar has to say.)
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
        let c = if d.stick == 2 { SKY } else { SUBTEXT1 };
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
        let c = if d.charging { TEXT } else if d.battery <= 0.2 { RED } else if d.battery <= 0.35 { YELLOW } else { TEXT };
        items.push((Item::Battery(js_round(d.battery * 100.0) as u32, d.charging, c), Act::Panel("Power")));
    }
    items.push((Item::Icon(art::bar::GEAR, TEXT, 3.6, vec![]), Act::Panel("Settings")));
    // The beads' last filled place is the newest.
    let newest = d.beads.iter().rev().flatten().next().map(|&(c, critical)| if critical { RED } else { c });
    let critical = d.beads.iter().flatten().any(|b| b.1);
    items.push((Item::Bell(if critical { Some(RED) } else { newest }, d.still), Act::Panel("Notif")));
    items
}

/// The same from the right end, in whole dots. `room`: where the ruler ends.
fn seated(items: Vec<(Item, Act)>, d: &Data, w: f32, room: Option<f32>) -> Vec<Seat<(Item, Act)>> {
    let edge = ((w - MARGIN) / PITCH).floor() * PITCH;
    let mut out: Vec<Seat<(Item, Act)>> = items.into_iter().map(|it| Seat { w: ((it.0.size().0 + LED_GAP) / PITCH).ceil() * PITCH, it, rest: 0.0, up: None }).collect();
    let mut x = edge;
    for s in out.iter_mut().rev() {
        x -= s.w;
        s.rest = x + 1.0;
        x -= SPACING;
    }
    let Some(room) = room else { return out };
    let mut order: Vec<usize> = (0..out.len()).collect();
    order.sort_by_key(|i| rank(&out[*i].it.1, d));
    let (mut stays, mut left) = (vec![false; out.len()], edge - room + SPACING);
    for i in order {
        if out[i].w + SPACING <= left {
            left -= out[i].w + SPACING;
            stays[i] = true;
        }
    }
    let mut x = edge;
    for (s, _) in out.iter_mut().zip(stays).rev().filter(|(_, stay)| *stay) {
        x -= s.w;
        s.up = Some(x + 1.0);
        x -= SPACING;
    }
    out
}

/// The bar turned into today (the clock's blind, blind/): its picture, how
/// far the bar has turned (eased, 0-1), and the spark (how far, how bright).
pub struct RulerLook<'a> {
    pub ruler: &'a crate::blind::view::Ruler,
    pub axis: Axis,
    pub morph: f32,
    pub spark: Option<(f32, f32)>,
    /// Today's plans on it, and how lit each is under the pointer.
    pub spots: &'a [Spot],
    pub lit: &'a dyn Fn(usize) -> f32,
    /// Which side of now the clock is on: 0 left, 1 right.
    pub side: f32,
}

/// The clock rides left of now, over what has gone by; early in the day there
/// is nothing there but the date and the workspaces, and it goes to the right.
fn right_of_now(ax: &Axis, now_x: f32, time: &str) -> bool {
    now_x - RIDE - led_text_w(written(time).0) < ax.x0
}

/// Where the clock's place begins with now in column `now` (a multiple of 4).
fn ride(now: f32, time: &str, side: f32) -> f32 {
    let left = now - RIDE - CLOCK_W;
    let right = now + PITCH + RIDE + 1.0 - written(time).1;
    left + (right - left) * side
}

/// From where to where the clock is on the ruler, its bed's edges and all
/// (what a timer says there keeps clear of it).
#[cfg(test)]
pub fn clock_at(ax: &Axis, now_x: f32, time: &str) -> (f32, f32) {
    let x = ride(g4(now_x), time, if right_of_now(ax, now_x, time) { 1.0 } else { 0.0 });
    (x + written(time).1 - 9.0, x + CLOCK_W)
}

/// The clock's bed on the ruler (and that of what a timer says there): what lies there is seen through it, dimmer,
/// so the plan one is in is whole; and it ends softly, a column at a time.
pub fn bed(pm: &mut Canvas, x0: f32, x1: f32, s: f32, a: f32) {
    const EDGE: [f32; 3] = [0.2, 0.42, 0.6];
    const DARK: f32 = 0.76;
    for (i, k) in EDGE.iter().enumerate() {
        let i = i as f32;
        fill_rect(pm, x0 - (3.0 - i) * PITCH, 0.0, PITCH, s - 1.0, CRUST.a(k * a));
        fill_rect(pm, x1 + (2.0 - i) * PITCH, 0.0, PITCH, s - 1.0, CRUST.a(k * a));
    }
    fill_rect(pm, x0, 0.0, x1 - x0, s - 1.0, CRUST.a(DARK * a));
}

/// Hits side by side: each reaches half way to the next, the first and the
/// last as far out as `out`.
fn beside(hits: &mut Vec<Hit>, mut row: Vec<(f32, f32, Act)>, out: (f32, f32)) {
    row.sort_by(|a, b| a.0.total_cmp(&b.0));
    for i in 0..row.len() {
        let x0 = if i == 0 { row[i].0 - out.0 } else { (row[i - 1].1 + row[i].0) / 2.0 };
        let x1 = if i + 1 == row.len() { row[i].1 + out.1 } else { (row[i].1 + row[i + 1].0) / 2.0 };
        hits.push(Hit { x0, x1, mid: (row[i].0 + row[i].1) / 2.0, act: row[i].2.clone() });
    }
}

/// Past the bar's end: to the screen's edge, and further.
const FAR: f32 = 1000.0;

pub fn render(pm: &mut Canvas, sp: &mut Sprites, cloth: &mut Cloth, d: &Data, monitor: &str, fx: Fx, ruler: Option<RulerLook>, (looks, now): (&HashMap<i64, Look>, Instant)) -> Vec<Hit> {
    pm.clear();
    let w = pm.width() as f32;
    let s = STRIP as f32;
    // Turning into the ruler: what stays goes to its place there, what does
    // not fades as the hours come up, at once, so the bar is never darker on
    // the way than at either end.
    let m = ruler.as_ref().map_or(0.0, |r| r.morph);
    let a_bar = 1.0 - m;
    let a_rul = (1.3 * m).min(1.0);
    let up = m >= 0.5;
    cloth.lay(pm, 12.0 * (1.0 - m));
    let mut hits = vec![Hit { x0: -FAR, x1: w + FAR, mid: w / 2.0, act: Act::Empty }];
    let text_y = js_round((s - LED_H) / 2.0);

    // The clock's place first: the others stand by it.
    let (time, off) = written(&d.time);
    let rest = on_grid((w - CLOCK_W) / 2.0);
    let col = ruler.as_ref().map(|r| g4(r.ruler.now_x()));
    let cx = match (&ruler, col) {
        (Some(r), Some(n)) => (rest + (ride(n, &d.time, r.side) - rest) * m).round(),
        _ => rest,
    };
    // Its day: at rest beside it, on the ruler before the first hour.
    let dw = small::width(&d.date);
    let date_rest = rest - BESIDE - dw - 1.0;
    let date_up = ruler.as_ref().map(|r| on_grid(r.axis.x0 - MARGIN - dw));
    let row = spaces(d, monitor, date_up.zip(ruler.as_ref()).map(|(x, r)| (x - 13.0, r.axis.x0 - MARGIN)));
    // (Where there are too many workspaces for it, it is not there.)
    let end = |f: &dyn Fn(&Seat<(&Ws, String)>) -> Option<f32>| row.iter().filter_map(|s| f(s).map(|x| x + s.w)).fold(0.0, f32::max);
    let date = Seat {
        it: end(&|s| Some(s.rest)) + 13.0 <= date_rest,
        w: dw,
        rest: date_rest,
        up: date_up.filter(|x| end(&|s| s.up) + 13.0 <= *x),
    };

    // Today's hours.
    if let (Some(r), Some(n)) = (&ruler, col) {
        sp.alpha = a_rul;
        let (at, live) = r.spark.unwrap_or((0.0, 0.0));
        // (Its clock is twice as slow as how far it is.)
        r.ruler.draw(pm, a_rul, live, at);
        for (i, p) in r.spots.iter().enumerate() {
            let k = (r.lit)(i) * a_rul;
            if k > 0.01 {
                crate::blind::weave(pm, p.x, PITCH, p.w, 7.0 * PITCH, TEXT.a(0.5 * k));
            }
        }
        // On its way the line is the clock's: it goes with it, at its side,
        // and is where now is once the clock is.
        if m < 1.0 {
            cloth.patch(pm, n, PITCH);
            let line = cx + n - ride(n, &d.time, r.side);
            sp.put_fx(pm, "now".into(), line.round() + 1.0, 1.0, LED_DOT, 9.0 * PITCH - LED_GAP, (0.0, 0.0, 0.0), |p, ox, oy| {
                dots_k(p, &(0..9).map(|k| (ox, oy + k as f32 * PITCH)).collect::<Vec<_>>(), LED_DOT, LAVENDER, 2.4, 1.0)
            });
        }
    }

    // Workspaces.
    let focused = d.focused == monitor;
    let active = d.active.iter().find(|a| a.0 == monitor).map(|a| a.1);
    let mut spots = vec![];
    for seat in &row {
        let (ws, label) = &seat.it;
        let (lx, alpha) = seat.at(m);
        let current = Some(ws.id) == active;
        // (Peach wants you, as a command that waits does; red has failed.)
        let c = if ws.urgent { PEACH } else if current { YELLOW } else { OVERLAY1 };
        let hot = current && focused;
        // Every workspace a soft neon; the one you're on brighter, wider.
        let (g, n) = if hot { (7.0, 2) } else if current { (4.6, 1) } else { (3.6, 1) };
        let act = Act::Space(ws.id, ws.name.clone());
        let fx = fx(&act);
        sp.alpha = alpha;
        // What runs there (pilot.rs) colours the number, a row at a time.
        let rows: [Rgba; LED_ROWS] = std::array::from_fn(|y| looks.get(&ws.id).map_or(c, |k| k.row(y, c, now)));
        let key = if rows.iter().all(|r| *r == rows[0]) { format!("t{label}{:?}{g}{n}", rows[0]) } else { format!("t{label}{rows:?}{g}{n}") };
        sp.put_fx(pm, key, lx, text_y, seat.w, LED_H, fx, |p, ox, oy| led_rows(p, ox, oy, label, &rows, g, n));
        if let Some(k) = looks.get(&ws.id) {
            // (On the edge they lie still, whatever the number does.)
            for (i, up, c) in k.beads(now) {
                bead(pm, sp, lx + js_round((seat.w - 5.0 * PITCH + LED_GAP) / 2.0) + i as f32 * PITCH + fx.0 * up, BEADS - (BEADS - text_y - LED_H + LED_DOT) * up + fx.1 * up, c);
            }
        }
        if !up || seat.up.is_some() {
            spots.push((lx, lx + seat.w, act));
        }
    }
    let spaces_hits = spots;

    // The day. (On the ruler a little brighter: it is what the hours are of.)
    let (dx, alpha) = date.at(m);
    if date.it && !d.date.is_empty() {
        let lift = fx(&Act::Date).2;
        // (On its way it crosses the hours gone by, and is read there too.)
        if m > 0.0 && m < 1.0 {
            bed(pm, on_grid(dx) - 1.0, on_grid(dx) + dw + 1.0, s, a_rul * (4.0 * m * (1.0 - m)).min(1.0) * alpha);
        }
        for (c, a) in [(OVERLAY1, 1.0 - m), (SUBTEXT1, m)] {
            sp.alpha = alpha * a;
            sp.put_fx(pm, format!("date{}{c:?}", d.date), dx, js_round((s - small::H) / 2.0), dw, small::H, (0.0, 0.0, lift), |p, ox, oy| small::draw(p, ox, oy, &d.date, c, 2.0));
        }
    }

    // The clock: in the middle, or riding at now. On the weave's grid at
    // both ends, in whole pixels between them.
    if a_rul > 0.0 {
        bed(pm, cx + off - 1.0, cx + CLOCK_W, s, a_rul);
    }
    sp.alpha = 1.0;
    let lift = fx(&Act::Panel("Clock"));
    sp.put_fx(pm, format!("t{time}"), cx + off, text_y, CLOCK_W - off, LED_H, lift, |p, ox, oy| led_text(p, ox, oy, time, TEXT, 4.2, 1));
    // The colon breathes: its bloom laid over again, a little, slowly.
    if let (Some(k), Some(i)) = (d.breath, time.find(':')) {
        if k > 0.0 {
            let colon = cx + off + led_text_w(&time[..i]) + LED_GAP + PITCH;
            sp.glow(pm, "colon-glow", colon, text_y, led_text_w(":"), LED_H, 0.65 * k, |p, ox, oy| led_text(p, ox, oy, ":", YELLOW, 5.0, 1));
        }
    }
    let mut clock = vec![(cx + off, cx + CLOCK_W, Act::Panel("Clock"))];
    if !up && date.it {
        clock.push((dx, dx + dw, Act::Date));
    }

    // Right of it at rest: the timer, then what begins in the next minutes.
    // (On the ruler the hours say both.)
    let mut x = rest + CLOCK_W + BESIDE + 1.0;
    sp.alpha = a_bar;
    if let (Some(t), true) = (&d.timer, a_bar > 0.0) {
        let x1 = timer_row(pm, sp, x, s, t, fx(&Act::Timer));
        if !up {
            clock.push((x, x1, Act::Timer));
        }
        x += timer_room() + BESIDE;
    }
    if let (Some(n), true) = (&d.next, a_bar > 0.0) {
        let y = js_round((s - small::H) / 2.0);
        let (ww, tw) = (small::width(&n.what), small::width(&n.wait));
        let fx = fx(&Act::Soon);
        sp.put_fx(pm, format!("soon{}{:?}", n.what, n.color), x, y, ww, small::H, fx, |p, ox, oy| small::draw(p, ox, oy, &n.what, n.color, 2.4));
        let tx = x + ww + 17.0;
        sp.put_fx(pm, format!("soon{}", n.wait), tx, y, tw, small::H, fx, |p, ox, oy| small::draw(p, ox, oy, &n.wait, PEACH, 2.4));
        if !up {
            clock.push((x, tx + tw, Act::Soon));
        }
    }

    // The right end.
    let seats = seated(status(d), d, w, ruler.as_ref().map(|r| r.axis.end() + MARGIN));
    // (Under the curtain's column stands what is next, if there is room.)
    if let (Some(n), Some(r), true) = (&d.next, &ruler, a_rul > 0.0) {
        let y = js_round((s - small::H) / 2.0);
        let (ww, tw) = (small::width(&n.what), small::width(&n.wait));
        let x = on_grid(r.axis.col() + 24.0);
        let free = seats.iter().filter_map(|s| s.up).fold(w, f32::min);
        if x + ww + 17.0 + tw + 12.0 <= free {
            sp.alpha = a_rul;
            sp.put_fx(pm, format!("over{}", n.what), x, y, ww, small::H, (0.0, 0.0, 0.0), |p, ox, oy| small::draw(p, ox, oy, &n.what, TEXT, 2.4));
            sp.put_fx(pm, format!("over{}", n.wait), x + ww + 17.0, y, tw, small::H, (0.0, 0.0, 0.0), |p, ox, oy| small::draw(p, ox, oy, &n.wait, PEACH, 2.4));
        }
    }
    let mut ends = vec![];
    for seat in seats {
        let (it, act) = &seat.it;
        let (bw, bh) = it.size();
        let (x, alpha) = seat.at(m);
        sp.alpha = alpha;
        sp.put_fx(pm, format!("{it:?}"), x, js_round((s - bh) / 2.0), bw, bh, fx(act), |p, ox, oy| it.draw(p, ox, oy));
        if !up || seat.up.is_some() {
            ends.push((x, x + bw, act.clone()));
        }
    }
    sp.alpha = 1.0;
    sp.sweep();

    // What is clicked where: from under everything to on top of it.
    if let (Some(r), true) = (&ruler, up) {
        hits.push(Hit { x0: -FAR, x1: w + FAR, mid: w / 2.0, act: Act::Ruler });
        for (i, p) in r.spots.iter().enumerate() {
            // (A quarter of an hour is three dots: no less than a finger's worth.)
            let more = ((16.0 - p.w) / 2.0).max(0.0);
            hits.push(Hit { x0: p.x - more, x1: p.x + p.w + more, mid: p.x + p.w / 2.0, act: Act::Plan(i) });
        }
        if date.it && date.up.is_some() {
            hits.push(Hit { x0: dx - 6.0, x1: dx + dw + 6.0, mid: dx + dw / 2.0, act: Act::Date });
        }
    }
    beside(&mut hits, clock, (8.0, 8.0));
    beside(&mut hits, spaces_hits, (FAR, 7.0));
    beside(&mut hits, ends, (8.0, FAR));
    hits
}

// ---- as a surface -------------------------------------------------------------------

use crate::blind::thread::{self, Axis, Spot, Way};
use crate::blind::{sky, DAY};
use crate::view::{Cx, Out, Pointer, Spec, View, BTN_LEFT, BTN_MIDDLE};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::time::Duration;

/// Pointed at for so long, a thing says what it is; the next one at once.
const DWELL: Duration = Duration::from_millis(350);
/// Two clicks on the clock closer together than this are one double click.
const TWICE: Duration = Duration::from_millis(350);
/// Off a network for less than this is only from one to the next.
const GONE: Duration = Duration::from_secs(4);
/// Two fingers have to go this far for it to be a swipe, and one that stops
/// for so long is over, if nobody says that the fingers are off.
const SWIPE: f32 = 30.0;
const PAUSE: Duration = Duration::from_millis(250);

/// What the note under the bar is about.
struct About {
    act: Act,
    since: Instant,
    /// What it says, once it is there.
    said: Option<String>,
    quip: String,
}

/// The ruler, or the clock on it, is held: the blind follows.
struct Pull {
    x0: f32,
    y0: f32,
    /// The furthest it was from there, to the side and up or down.
    far: (f32, f32),
    /// The plan it began on, and whether it was the second click of two.
    plan: bool,
    again: bool,
}

/// Two fingers on the touchpad.
struct Swipe {
    sum: f32,
    at: Instant,
    /// It has done what it does.
    done: bool,
}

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
    beads: Vec<Option<(Rgba, bool)>>,
    awake: bool,
    about: Option<About>,
    /// Where it was clicked: nothing is said until the pointer has left there.
    hushed: Option<f32>,
    /// Hyprland's gaps_out, left and right: the strip is drawn so far in from
    /// the surface's ends, which are the screen's, so its ends line up with
    /// the outer edge of the tiled windows' borders, and what is at its ends
    /// is hit in the screen's corners too. A bar x plus the left one is a
    /// screen x.
    inset: (i32, i32),
    /// The strip, where it is not all of the surface.
    inner: Option<Canvas>,
    /// When a timer last ended: the strip flashes.
    flash: Option<Instant>,
    /// The focused workspace and the breath on it, on AC.
    hot: Option<(i64, f32)>,
    /// Today's ruler, while the clock's blind hangs from this bar, and the
    /// plans on it.
    ruler: crate::blind::view::Ruler,
    spots: Vec<Spot>,
    pull: Option<Pull>,
    /// The clock was pressed at rest: from here on down it is pulled.
    drawn_from: Option<(f32, f32)>,
    /// The clock's last click: where, when, and whether it opened.
    clicked: Option<(f32, Instant, bool)>,
    swipe: Option<Swipe>,
    /// Where the timer's thread is taken hold of, on the ruler.
    grip: Option<f32>,
    /// The press began on the now line or the end of the timer's thread.
    threading: bool,
    /// Since when there is no network.
    alone: Option<Instant>,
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
            beads: vec![],
            inset: (0, 0),
            inner: None,
            awake: false,
            about: None,
            hushed: None,
            flash: None,
            hot: None,
            ruler: Default::default(),
            spots: vec![],
            pull: None,
            drawn_from: None,
            clicked: None,
            swipe: None,
            grip: None,
            threading: false,
            alone: None,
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
                self.space_at = Some((id, if first { now - Duration::from_secs(5) } else { now }));
            }
        }
        // Another one is the newest, and there are not fewer: it has just
        // come. (Six is all the beads there are; the seventh rings too.)
        let count = |b: &[Option<(Rgba, bool)>]| b.iter().flatten().count();
        if self.drawn.is_some() && d.beads != self.beads && count(&d.beads) >= count(&self.beads).max(1) {
            self.bell_at = Some(now);
        }
        self.beads.clone_from(&d.beads);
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

    /// The day, what is soon and the network, from what the shell knows.
    fn facts(&mut self, cx: &mut Cx, d: &mut Data) {
        let now = sky::Now::of(cx.st);
        d.date = format!("{} {}", sky::DOWS[sky::wday(now.day)], sky::ymd(now.day).2);
        d.next = tips::next(cx.st).map(|e| Soon { what: small::short(&e.title, 14), wait: tips::wait(e, now.t), color: cx.st.calendar.color(e) });
        // (At its start, too, the shell has yet to hear of one.)
        if d.wired || d.wifi.is_some() {
            self.alone = None;
        } else if self.alone.is_none() {
            self.alone = Some(cx.now);
            cx.out.push(Out::Wake(GONE.as_millis() as u64 + 20));
        }
        d.offline = self.alone.is_some_and(|t| cx.now.saturating_duration_since(t) >= GONE);
    }

    fn motion(&self, a: &Act, now: Instant, hover: &dyn Fn(&Act) -> f32) -> (f32, f32, f32) {
        use crate::ui::anim::{hypr, t, wiggle};
        let (mut dx, mut dy) = (0.0, 0.0);
        // Under the pointer: brighter. (It stays where it is, on its dots.)
        let mut lit = 0.55 * hover(a);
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
            // A new notification: the bell rings, once and not far.
            Act::Panel("Notif") => {
                if let Some(at) = self.bell_at {
                    dx += 2.0 * wiggle(t(at, now, 560), 2.0);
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
        (dx, dy, lit)
    }

    fn moving(&self, now: Instant) -> bool {
        use crate::ui::anim::t;
        self.tweens.busy(now)
            || self.settling
            || self.looks.values().any(|k| k.busy(now))
            || self.space_at.map_or(false, |(_, at)| t(at, now, 260) < 1.0)
            || self.bell_at.map_or(false, |at| t(at, now, 560) < 1.0)
            || self.cup_at.map_or(false, |at| t(at, now, 700) < 1.0)
    }
    fn hit(&self, x: f32) -> Option<&Hit> {
        // The last match is the most specific (the first entry is the whole strip).
        self.hits.iter().rev().find(|h| x >= h.x0 && x < h.x1)
    }
    fn at(&self, x: f32) -> Option<&Act> {
        self.hit(x).map(|h| &h.act)
    }
    /// The centre x of a dropdown's icon, in screen x. Every settings page
    /// hangs from the settings button.
    pub fn icon_of(&self, panel: &str) -> Option<f32> {
        let panel = if crate::panels::settings_page(panel).is_some() { "Settings" } else { panel };
        let want = |a: &Act| matches!(a, Act::Panel(p) if *p == panel);
        self.hits.iter().find(|h| want(&h.act)).map(|h| self.screen_x(h.mid))
    }
    /// A bar x as screen x (dropdowns and tips place themselves in screen x).
    fn screen_x(&self, x: f32) -> f32 {
        x + self.inset.0 as f32
    }

    // ---- the note under it ----------------------------------------------------------

    /// The pointer is at `x`, or gone: what it is over says what it is, if it
    /// stays there a moment; from one thing to the next that goes at once.
    fn point(&mut self, cx: &mut Cx, x: Option<f32>) {
        if self.hushed.is_some() && x.is_some() {
            return;
        }
        // (Further down the day under the bar has the plans' names.)
        let day = cx.st.blind.stage >= DAY && cx.st.blind.on(&self.monitor);
        let over = x.and_then(|x| self.at(x)).filter(|a| !(day && matches!(a, Act::Plan(_)))).cloned();
        if self.about.as_ref().map(|a| &a.act) == over.as_ref() {
            return;
        }
        let was = self.about.take().and_then(|a| a.said).is_some();
        let Some(act) = over else {
            if was {
                cx.out.push(Out::Tip(None));
            }
            return;
        };
        let mut a = About { act, since: cx.now, said: None, quip: crate::tip::quip() };
        if was {
            a.since = cx.now.checked_sub(DWELL).unwrap_or(cx.now);
        } else if tips::words(cx.st, &self.spots, &a.act, "", cx.now).is_some() {
            cx.out.push(Out::Wake(DWELL.as_millis() as u64 + 5));
        }
        self.about = Some(a);
        self.say(cx, was);
    }

    /// Says it, or says it anew if that is something else by now. `was`:
    /// another note is there, which goes if this one has nothing to say.
    fn say(&mut self, cx: &mut Cx, was: bool) {
        let Some(a) = self.about.as_ref().filter(|a| cx.now.saturating_duration_since(a.since) >= DWELL) else { return };
        let text = tips::words(cx.st, &self.spots, &a.act, &a.quip, cx.now);
        if a.said == text && !(was && text.is_none()) {
            return;
        }
        let mid = self.hits.iter().rev().find(|h| h.act == a.act).map(|h| self.screen_x(h.mid));
        cx.out.push(Out::Tip(text.clone().zip(mid).map(|(t, x)| (t, x, None))));
        if let Some(a) = self.about.as_mut() {
            a.said = text;
        }
    }

    /// It was clicked: that says enough, and what comes there under a pointer
    /// that lies still was not asked about either.
    fn hush(&mut self, cx: &mut Cx) {
        self.hushed = self.pointer;
        if self.about.take().and_then(|a| a.said).is_some() {
            cx.out.push(Out::Tip(None));
        }
    }

    // ---- the blind under it ---------------------------------------------------------

    /// It is down, on this screen (not on its way up).
    fn down(&self, cx: &Cx) -> bool {
        cx.st.blind.on(&self.monitor) && cx.st.blind.stage > 0
    }

    /// The clock at rest: the ruler comes. (Two clicks are not one there and
    /// one back: after one that closed, the second is nothing.)
    fn open(&mut self, cx: &mut Cx, x: f32) {
        if self.clicked.is_some_and(|(at, t, opened)| !opened && (x - at).abs() < 40.0 && cx.now.saturating_duration_since(t) < TWICE) {
            return;
        }
        self.clicked = Some((x, cx.now, true));
        cx.out.push(Out::Panel("Clock".into(), self.screen_x(x)));
    }

    /// Takes hold of the blind at the bar.
    fn take(&mut self, cx: &mut Cx, x: f32, y: f32) {
        let near = |g: f32| (x - g).abs() <= thread::GRIP;
        let again = self.clicked.is_some_and(|(at, t, opened)| opened && (x - at).abs() < 40.0 && cx.now.saturating_duration_since(t) < TWICE);
        // (By the now line it is the clock's, whatever plan is under it.)
        let plan = matches!(self.at(x), Some(Act::Plan(_))) && !self.grip.is_some_and(near);
        self.pull = Some(Pull { x0: x, y0: y, far: (0.0, 0.0), plan, again });
        cx.st.blind.grab(y - STRIP as f32, cx.now);
    }

    fn let_go(&mut self, cx: &mut Cx) {
        let Some(p) = self.pull.take() else { return };
        let b = &mut cx.st.blind;
        // (Esc took it out of the hand: letting go does no more.)
        if b.drag.is_none() {
            return;
        }
        let still = p.far.1 < 6.0;
        if p.again && still {
            // The second click of two on the clock goes on where the first went.
            b.let_be();
            b.set_stage(b.stage.max(DAY), cx.now);
        } else if p.far.0 >= thread::MEANT && still {
            // Along the hours, not down: that was no click.
            b.let_be();
        } else if p.plan && still {
            // One of today's plans: today, with their names.
            b.let_be();
            b.set_stage(b.stage.max(DAY), cx.now);
        } else {
            // A click (no real drag) rolls it all the way up.
            b.release(crate::blind::Tug::Up, cx.now);
            if still {
                self.clicked = Some((p.x0, cx.now, false));
            }
        }
        cx.out.push(Out::Changed);
    }

    /// One notch of a wheel, or one swipe (`fine`: of two fingers) at x: +1 is up.
    fn turn(&mut self, cx: &mut Cx, x: f32, dir: i32) {
        match self.at(x) {
            Some(Act::Ruler | Act::Plan(_) | Act::Date | Act::Panel("Clock")) if self.down(cx) => cx.st.blind.scroll(dir, cx.now),
            Some(a) if a.clock() && dir < 0 => {
                self.hush(cx);
                cx.out.push(Out::Panel("Clock".into(), self.screen_x(x)));
            }
            // (Anywhere left of the clock: the numbers are small.)
            Some(Act::Space(..)) => self.step(cx, dir),
            Some(Act::Empty) if self.hits.iter().any(|h| h.act == Act::Panel("Clock") && x < h.x0) => self.step(cx, dir),
            _ => {}
        }
    }

    /// The workspace before this one, or after it.
    fn step(&self, cx: &mut Cx, dir: i32) {
        let d = &cx.st.bar;
        let Some(active) = d.active.iter().find(|a| a.0 == self.monitor).map(|a| a.1) else { return };
        let mine: Vec<_> = d.ws.iter().filter(|w| w.monitor == self.monitor).collect();
        let to = mine.iter().position(|w| w.id == active).map(|i| i as i32 - dir);
        if let Some(w) = to.and_then(|j| mine.get(usize::try_from(j).ok()?)) {
            cx.out.push(Out::Hypr(focus_space(w.id, &w.name)));
        }
    }

    fn paint(&mut self, cx: &mut Cx, pm: &mut Canvas) {
        let now = cx.now;
        let w = pm.width() as f32;
        if self.cup_down.is_some() {
            if let Some(to) = crate::coffee::ripe(&mut cx.st.bar, now) {
                crate::coffee::ask(cx, to);
                self.cup_ripe = true;
            }
        }
        let real = cx.st.bar.clone();
        self.notice(&real, now);
        let mut d = real.clone();
        self.facts(cx, &mut d);
        d.purple = self.tweens.soft("purple", crate::coffee::purple(&d, now), now, crate::coffee::ease(&d)).clamp(0.0, 1.0);
        d.lit = self.tweens.get("film", if d.film.as_ref().is_some_and(|f| !f.1) { 1.0 } else { 0.4 }, now, 140).clamp(0.4, 1.0);
        // On AC the live things breathe (main.rs ticks the bar a few times a
        // second for it); on battery the bar is still between events.
        if d.charging || d.battery < 0.0 {
            d.breath = Some(breath(now));
        }
        self.hot = d.active.iter().find(|a| a.0 == self.monitor && d.focused == self.monitor).map(|a| a.1).zip(d.breath);
        // The clock's blind on this monitor: the bar becomes today.
        let blind = &mut cx.st.blind;
        let ruler_on = blind.on(&self.monitor) && {
            blind.step(now);
            blind.open > 0.0
        };
        self.grip = ruler_on.then(|| thread::handle(cx.st, w)).flatten();
        let mut look = None;
        if ruler_on {
            self.ruler.prepare(cx.st, w);
            self.spots = thread::spots(cx.st, w);
            let (axis, now_x) = (Axis::ruler(w), self.ruler.now_x());
            let right = if right_of_now(&axis, now_x, &d.time) { 1.0 } else { 0.0 };
            // (It goes there once the ruler is out; with it, it comes there.)
            let side = if cx.st.blind.open < 1.0 { self.tweens.soft("side", right, now, 1) } else { self.tweens.soft("side", right, now, 200) };
            let thread = thread::look(cx.st, w, now);
            cx.st.blind.ruler_live = self.ruler.sparks() && thread.is_none();
            // (Clear of the clock, on its bed at now.)
            let left = ride(g4(now_x), &d.time, side) + written(&d.time).1 - 9.0;
            self.ruler.thread(thread, w, if side < 0.5 { left } else { ride(g4(now_x), &d.time, side) + CLOCK_W });
            look = Some((axis, side));
        } else if !cx.st.blind.on(&self.monitor) {
            self.ruler = Default::default();
            self.spots = vec![];
        }
        // Hover glow per thing under the pointer, eased in and out.
        let over = self.pointer.and_then(|x| self.at(x)).cloned();
        let mut hovers: Vec<(Act, f32)> = vec![];
        for h in self.hits.iter().skip(1) {
            let v = self.tweens.soft(&format!("hover:{:?}", h.act), if over.as_ref() == Some(&h.act) { 1.0 } else { 0.0 }, now, 140);
            hovers.push((h.act.clone(), v.clamp(0.0, 1.0)));
        }
        let hover = |a: &Act| hovers.iter().find(|(b, _)| b == a).map_or(0.0, |h| h.1);
        let b = &cx.st.blind;
        let mut sprites = std::mem::take(&mut self.sprites);
        let mut cloth = std::mem::take(&mut self.cloth);
        let hits = {
            let me = &*self;
            let fx = |a: &Act| me.motion(a, now, &hover);
            let lit = |i: usize| hover(&Act::Plan(i));
            let look = look.map(|(axis, side)| RulerLook { ruler: &me.ruler, axis, morph: b.morph(), spark: thread::spark(b), spots: &me.spots, lit: &lit, side });
            render(pm, &mut sprites, &mut cloth, &d, &me.monitor, &fx, look, (&me.looks, now))
        };
        self.sprites = sprites;
        self.cloth = cloth;
        self.hits = hits;
        self.settling = self.looks.values().any(|k| k.busy(now));
        // The curtain has gone in behind it.
        if let Some(k) = cx.st.blind.tuck().filter(|_| cx.st.blind.on(&self.monitor)) {
            crate::blind::view::tuck(pm, STRIP as f32 - 3.0, k);
        }
        // A timer just ended: the strip pulses peach three times.
        self.flash = cx.st.timer.flash;
        if let Some(k) = crate::timer::flash(self.flash, now) {
            crate::ui::rrect(pm, 0.0, -12.0, w, STRIP as f32 + 12.0, 12.0, PEACH.a(0.35 * k));
        }
        self.drawn = Some(real);
        // What is under the pointer may be something else by now, or say
        // something else.
        self.point(cx, self.pointer);
        self.say(cx, false);
    }

    fn heard(&mut self, cx: &mut Cx, ev: &Pointer) {
        match *ev {
            Pointer::Enter(x, y) | Pointer::Motion(x, y) => {
                self.pointer = Some(x);
                let held = self.pull.is_some() || self.threading || self.drawn_from.is_some() || self.cup_down.is_some();
                self.hushed = self.hushed.filter(|at| held || (x - at).abs() < 6.0);
                // From the now line (or the end of the timer's thread): the
                // blind goes with it, until it turns out to go sideways.
                if self.threading {
                    match thread::pull(cx.st, x, y) {
                        Way::Open => {}
                        Way::Thread(changed) => {
                            if changed {
                                cx.out.push(Out::Changed);
                            }
                            if self.pull.take().is_some() {
                                cx.st.blind.let_be();
                            }
                        }
                        Way::Blind => self.threading = false,
                    }
                }
                // Pressed at rest and pulled down: the blind has come by now.
                if let Some((x0, y0)) = self.drawn_from.filter(|p| y - p.1 > 6.0) {
                    if self.down(cx) {
                        self.drawn_from = None;
                        self.pull = Some(Pull { x0, y0, far: (0.0, 0.0), plan: false, again: false });
                        cx.st.blind.grab(y0 - STRIP as f32, cx.now);
                    }
                }
                if let Some(p) = self.pull.as_mut() {
                    p.far = (p.far.0.max((x - p.x0).abs()), p.far.1.max((y - p.y0).abs()));
                    cx.st.blind.pull(y - STRIP as f32, cx.now);
                }
                self.point(cx, Some(x));
            }
            Pointer::Leave => {
                // (Hushed it stays: the blind coming down takes the pointer
                // away for a moment, and brings it back where it lies.)
                self.pointer = None;
                // (A pointer that is held does not leave: it was taken away.)
                if std::mem::take(&mut self.threading) {
                    cx.st.blind.thread.drop();
                    cx.out.push(Out::Changed);
                }
                if self.pull.take().is_some() {
                    cx.st.blind.let_be();
                    cx.out.push(Out::Changed);
                }
                self.drawn_from = None;
                if self.cup_down.take().is_some() {
                    cx.st.bar.hold = None;
                }
                self.point(cx, None);
            }
            Pointer::Release { x, y, .. } if self.cup_down.is_some() => {
                let (centre, holding) = self.cup_down.take().unwrap_or_default();
                // (Let go somewhere else: never mind.)
                let on = (0.0..STRIP as f32).contains(&y) && matches!(self.at(x), Some(Act::Cup));
                if let Some(to) = crate::coffee::release(&mut cx.st.bar, holding).filter(|_| on) {
                    // A parting line for a moment, as caffeinate says goodbye.
                    crate::coffee::ask(cx, to);
                    let quip = crate::tip::quip();
                    let ms = crate::tip::to_read(&quip);
                    self.hush(cx);
                    cx.out.push(Out::Tip(Some((quip, centre, Some(ms)))));
                }
            }
            // (Another button does nothing to a thread in hand, nor to the blind.)
            Pointer::Press { .. } if cx.st.blind.thread.held() || self.pull.is_some() => {}
            Pointer::Release { button, .. } if button != BTN_LEFT && (cx.st.blind.thread.held() || self.pull.is_some()) => {}
            Pointer::Release { .. } if std::mem::take(&mut self.threading) && thread::release(cx.st, cx.now) => {
                self.pull = None;
                cx.out.push(Out::Changed);
            }
            Pointer::Release { .. } => {
                self.drawn_from = None;
                self.let_go(cx);
            }
            Pointer::Press { x, y, button } => {
                let Some(h) = self.hit(x) else { return };
                let (a, centre) = (h.act.clone(), self.screen_x(h.mid));
                self.hush(cx);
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
                    // A press on the ruler takes hold of the blind: a drag
                    // pulls it, a click rolls it up (or, on a plan, down to
                    // today). The clock on it is no different.
                    Act::Ruler | Act::Plan(_) | Act::Date | Act::Panel("Clock") if self.down(cx) => {
                        if button == BTN_LEFT {
                            self.take(cx, x, y);
                            self.threading = matches!(a, Act::Ruler | Act::Plan(_)) && thread::grab(cx.st, x, y, self.ruler.width());
                        }
                    }
                    // At rest it opens as it is pressed, and can be pulled on down.
                    a if a.clock() => {
                        self.drawn_from = (button == BTN_LEFT).then_some((x, y));
                        self.open(cx, x);
                    }
                    Act::Panel(p) => cx.out.push(Out::Panel(p.into(), centre)),
                    // (Their pages hang from the settings button.)
                    Act::Offline => cx.out.push(Out::Panel("Wifi".into(), -1.0)),
                    Act::Muted => cx.out.push(Out::Panel("Sound".into(), -1.0)),
                    Act::Cup => {
                        // Plugged in, a hold swaps caffeinate and super; a
                        // click (let go before that) turns it off.
                        self.cup_ripe = false;
                        self.cup_down = Some((centre, crate::coffee::press(&mut cx.st.bar, cx.now)));
                    }
                    // A click on empty bar closes whatever is open.
                    // What the shell films itself ends there.
                    Act::Privacy if cx.st.bar.film.is_some() => cx.out.push(Out::Take),
                    Act::Cuts => cx.out.push(Out::Unwrite),
                    Act::Stick => {
                        crate::sticks::click(cx.st);
                        cx.out.push(Out::Changed);
                    }
                    Act::Timer => cx.out.push(crate::sand::open()),
                    _ => cx.out.push(Out::ClosePanel),
                }
            }
            // A wheel: a step a click.
            Pointer::Scroll { x, dir, .. } => self.turn(cx, x, dir),
            // Two fingers: a step a swipe, however far it goes.
            Pointer::Pan { x, dx, dy, lift, .. } => {
                let now = cx.now;
                // (The curtain goes with them, once they are on it.)
                let on = matches!(self.at(x), Some(Act::Ruler | Act::Plan(_) | Act::Date | Act::Panel("Clock")));
                if self.down(cx) && (on || lift) {
                    cx.st.blind.pan(-dy, lift, now);
                }
                if lift {
                    self.swipe = None;
                    return;
                }
                if self.down(cx) && on {
                    return;
                }
                let s = self.swipe.take().filter(|s| now.saturating_duration_since(s.at) < PAUSE);
                let mut s = s.unwrap_or(Swipe { sum: 0.0, at: now, done: false });
                s.sum += if dx.abs() > dy.abs() { dx } else { dy };
                s.at = now;
                if !s.done && s.sum.abs() >= SWIPE {
                    s.done = true;
                    self.turn(cx, x, if s.sum > 0.0 { 1 } else { -1 });
                }
                self.swipe = Some(s);
            }
        }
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
    fn size(&mut self, cx: &mut Cx) -> (u32, u32) {
        let g = cx.st.gaps_out;
        self.inset = (g[3].max(0), g[1].max(0));
        (0, HEIGHT)
    }
    fn draw(&mut self, cx: &mut Cx, pm: &mut Canvas) {
        let (l, r) = self.inset;
        let w = pm.width().saturating_sub((l + r) as u32).max(1);
        if w == pm.width() {
            return self.paint(cx, pm);
        }
        // The strip on a canvas of its own, laid between the gaps.
        let mut inner = match self.inner.take().filter(|c| (c.width(), c.height()) == (w, pm.height())) {
            Some(c) => c,
            None => match Canvas::new(w, pm.height()) {
                Some(c) => c,
                None => return,
            },
        };
        self.paint(cx, &mut inner);
        let (wide, tall) = (pm.width() as usize * 4, pm.height() as i32);
        if let (Some(to), Some(from)) = (pm.pixmap_mut(), inner.pixmap()) {
            // (There is nothing under it to mix it with: a copy costs next to nothing.)
            let (l, w) = (l as usize * 4, w as usize * 4);
            for (to, from) in to.data_mut().chunks_exact_mut(wide).zip(from.data().chunks_exact(w)) {
                to[l..l + w].copy_from_slice(from);
            }
        } else {
            pm.draw_canvas_clipped(&inner, &PixmapPaint::default(), Transform::from_translate(l as f32, 0.0), [l, 0, l + w as i32, tall]);
        }
        self.inner = Some(inner);
    }
    fn input(&self) -> Option<Vec<(i32, i32, i32, i32)>> {
        // Only the strip takes the pointer; the bloom below it is click-through.
        Some(vec![(0, 0, 1 << 15, STRIP as i32)])
    }
    fn clickable(&self, x: f32, _: f32) -> bool {
        !matches!(self.at(x - self.inset.0 as f32), None | Some(Act::Empty))
    }
    fn pulls(&self, x: f32, _: f32) -> bool {
        self.threading || self.grip.is_some_and(|g| (x - self.inset.0 as f32 - g).abs() <= thread::GRIP)
    }
    fn animating(&self, now: Instant) -> bool {
        self.cup_down.is_some_and(|c| c.1 && !self.cup_ripe) || self.moving(now) || crate::timer::flash(self.flash, now).is_some()
    }
    fn icon_of(&self, panel: &str) -> Option<f32> {
        BarView::icon_of(self, panel)
    }
    fn pointer(&mut self, cx: &mut Cx, ev: &Pointer) {
        // From the surface's x to the strip's.
        let l = self.inset.0 as f32;
        let mut ev = ev.clone();
        match &mut ev {
            Pointer::Enter(x, _) | Pointer::Motion(x, _) => *x -= l,
            Pointer::Press { x, .. } | Pointer::Release { x, .. } | Pointer::Scroll { x, .. } | Pointer::Pan { x, .. } => *x -= l,
            Pointer::Leave => {}
        }
        self.heard(cx, &ev);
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
    // All of it, on a charger (seven of these a second), as wide as the
    // screen and in from its ends.
    for gaps in [0, 5] {
        let mut st = crate::state::State::demo();
        (st.gaps_out, st.bar.charging) = ([gaps; 4], true);
        let (mut bar, mut text, mut now) = (BarView::new("DEMO".into()), Default::default(), Instant::now());
        let mut t = now;
        for i in 0..220 {
            if i == 20 {
                t = Instant::now();
            }
            now += Duration::from_millis(150);
            let mut cx = Cx { st: &mut st, text: &mut text, out: &mut vec![], now, screen_w: 1920.0, screen_h: 1080.0 };
            bar.size(&mut cx);
            pm.clear();
            bar.draw(&mut cx, &mut pm);
        }
        println!("the bar, {gaps} px in: {:.2} ms", t.elapsed().as_secs_f64() * 1000.0 / 200.0);
    }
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
        outs: Vec<Out>,
    }

    impl Desk {
        fn new() -> Desk {
            Desk::of(W)
        }
        /// As wide as a screen is.
        fn real() -> Desk {
            Desk::of(1920)
        }
        fn of(w: u32) -> Desk {
            let mut st = State::demo();
            st.bar.charging = false;
            st.blind.floor = crate::blind::view::floor_for(1080.0);
            let mut d = Desk { st, text: Default::default(), bar: BarView::new("DEMO".into()), pm: Canvas::new(w, HEIGHT).unwrap(), now: Instant::now(), frames: 0, outs: vec![] };
            d.draw();
            d
        }
        fn draw(&mut self) {
            let mut cx = Cx { st: &mut self.st, text: &mut self.text, out: &mut self.outs, now: self.now, screen_w: self.pm.width() as f32, screen_h: 1080.0 };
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
        /// As the shell does it: heard, what it asks for done, and drawn.
        fn hear(&mut self, ev: Pointer) {
            let mut cx = Cx { st: &mut self.st, text: &mut self.text, out: &mut self.outs, now: self.now, screen_w: self.pm.width() as f32, screen_h: 1080.0 };
            self.bar.pointer(&mut cx, &ev);
            let clock = |o: &Out| matches!(o, Out::Panel(p, _) if p == "Clock");
            if self.outs.iter().any(clock) {
                self.outs.retain(|o| !clock(o));
                let today = sky::day_of(crate::when::now(&self.st));
                match self.st.blind.stage {
                    0 if self.st.blind.monitor.is_none() => self.st.blind.begin("DEMO", today, None, self.now),
                    0 => self.st.blind.set_stage(crate::blind::RULER, self.now),
                    _ => self.st.blind.set_stage(0, self.now),
                }
            }
            self.frame(true);
        }
        fn run(&mut self, ms: u64) {
            for _ in 0..ms / 16 {
                self.now += Duration::from_millis(16);
                self.st.blind.step(self.now);
                if self.st.blind.gone() {
                    self.st.blind.reset();
                }
                self.draw();
            }
        }
        fn click(&mut self, x: f32) {
            self.hear(Pointer::Motion(x, 10.0));
            self.hear(Pointer::Press { x, y: 10.0, button: BTN_LEFT });
            self.hear(Pointer::Release { x, y: 10.0, button: BTN_LEFT });
        }
        fn act(&self, x: f32) -> Act {
            self.bar.at(x).cloned().unwrap()
        }
        fn mid(&self, a: &Act) -> f32 {
            self.bar.hits.iter().rev().find(|h| h.act == *a).unwrap().mid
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

    /// A bar with all there can be on it.
    fn full(spaces: i64) -> Data {
        let mut d = State::demo().bar;
        d.ws = (1..=spaces).map(|i| Ws { id: i, name: i.to_string(), monitor: "DEMO".into(), urgent: false }).collect();
        (d.offline, d.muted, d.awake, d.stick, d.privacy) = (true, true, true, 1, [true; 3]);
        d.date = "WED 30".into();
        d
    }

    /// Whatever the hour, how many workspaces there are and what the icons
    /// have to say: nothing lies on anything else, nor over the hours.
    #[test]
    fn everything_has_its_place() {
        for w in [1366.0, 1910.0, 1920.0, 2560.0] {
            for (n, lit) in [(0, 0), (1, 0), (4, 0), (9, 2), (14, 0), (14, 14), (40, 0)] {
                let mut d = full(n);
                d.lamps = (n - lit + 1..=n).map(|space| Lamp { space, dots: 1, light: None, window: String::new() }).collect();
                d.active = vec![("DEMO".into(), n)];
                for min in (300..1740).step_by(13) {
                    let ax = Axis::ruler(w);
                    let room = on_grid(ax.x0 - MARGIN - small::width(&d.date)) - 13.0;
                    for up in [false, true] {
                        let at = |s: f32, u: Option<f32>| if up { u } else { Some(s) };
                        let row: Vec<(f32, f32)> = spaces(&d, "DEMO", Some((room, ax.x0 - MARGIN))).iter().filter_map(|s| Some((at(s.rest, s.up)?, s.w))).collect();
                        let icons: Vec<(f32, f32)> = seated(status(&d), &d, w, Some(ax.end() + MARGIN)).iter().filter_map(|s| Some((at(s.rest, s.up)?, s.w))).collect();
                        for v in [&row, &icons] {
                            assert!(v.windows(2).all(|p| p[0].0 + p[0].1 + 6.0 < p[1].0), "{w} {n} {min} {up}: {v:?}");
                            assert!(v.iter().all(|p| (p.0 - 1.0) % PITCH == 0.0), "off the grid: {v:?}");
                        }
                        if up {
                            // (The day gives way to one that is lit, or is here and wide.)
                            let to = if lit > 0 || n > 9 { ax.x0 - MARGIN } else { room };
                            assert!(row.iter().all(|p| p.0 + p.1 <= to), "{w} {n} {lit}: {row:?} {to}");
                            assert!(icons.iter().all(|p| p.0 >= ax.end() + MARGIN), "{w}: {icons:?} {}", ax.end());
                            // The one that is here is there, and so is the bell.
                            assert!(n == 0 || !row.is_empty());
                            assert!(!icons.is_empty());
                        }
                        // As far in at the one end as at the other, but for a dot.
                        let (a, b) = (MARGIN + 1.0, w - icons.last().map_or(0.0, |p| p.0 + p.1));
                        assert!((a - b).abs() <= PITCH, "{w}: {a} {b}");
                    }
                    // The clock: not over the day, nor the icons.
                    let now_x = g4(ax.x(min as f32));
                    let h12 = (min / 60 + 11) % 12 + 1;
                    let (a, b) = clock_at(&ax, now_x, &format!("{h12:02}:{:02}", min % 60));
                    assert!(a > ax.x0 - MARGIN && b < ax.end() + 60.0 && (b < now_x || a > now_x), "{w} {min}: {a} {b} {now_x}");
                }
            }
        }
    }

    /// A click on the clock is no question, also when the blind that comes
    /// takes the pointer away for a moment; going on from there is one.
    #[test]
    fn nothing_is_said_over_what_was_clicked() {
        let mut d = Desk::real();
        crate::calendar::demo(&mut d.st);
        d.click(960.0);
        d.outs.clear();
        d.hear(Pointer::Leave);
        d.hear(Pointer::Enter(960.0, 10.0));
        d.run(900);
        let said = |d: &Desk| d.outs.iter().any(|o| matches!(o, Out::Tip(Some(_))));
        assert!(!said(&d));
        let x = d.mid(&Act::Plan(0));
        d.hear(Pointer::Motion(x, 10.0));
        d.run(900);
        assert!(said(&d));
    }

    /// Ends to ends there is something to hit, the ends' own even in the
    /// screen's corners, and no gap between two icons.
    #[test]
    fn the_hits_reach_the_corners_and_each_other() {
        for (gaps, down) in [(0, false), (5, false), (0, true), (5, true)] {
            let mut d = Desk::real();
            d.st.gaps_out = [gaps; 4];
            let mut cx = Cx { st: &mut d.st, text: &mut d.text, out: &mut d.outs, now: d.now, screen_w: 1920.0, screen_h: 1080.0 };
            d.bar.size(&mut cx);
            d.draw();
            if down {
                d.click(960.0);
                d.run(700);
                assert_eq!(d.st.blind.stage, 1);
            }
            let l = gaps as f32;
            assert_eq!(d.act(0.0 - l), Act::Space(1, "1".into()));
            assert_eq!(d.act(1920.0 - 1.0 - l), Act::Panel("Notif"));
            let (first, last) = (d.mid(&Act::Panel("Power")), d.mid(&Act::Panel("Notif")));
            for x in first as i32..last as i32 {
                assert!(matches!(d.act(x as f32), Act::Panel("Power" | "Settings" | "Notif")), "{x}");
            }
            for x in 0..d.mid(&Act::Space(4, "4".into())) as i32 {
                assert!(matches!(d.act(x as f32), Act::Space(..)), "{x}");
            }
            // The one in the corner is the one that hears it.
            d.outs.clear();
            d.hear(Pointer::Press { x: 1920.0 - 1.0, y: 0.0, button: BTN_LEFT });
            assert!(d.outs.iter().any(|o| matches!(o, Out::Panel(p, _) if p == "Notif")));
        }
    }

    /// One swipe is one workspace however far it goes; one click of a wheel is one.
    #[test]
    fn a_swipe_is_one_workspace() {
        let mut d = Desk::real();
        let went = |d: &mut Desk| std::mem::take(&mut d.outs).iter().filter(|o| matches!(o, Out::Hypr(_))).count();
        let pan = |dy: f32, lift: bool| Pointer::Pan { x: 60.0, y: 10.0, dx: 0.0, dy, lift };
        for _ in 0..3 {
            (0..60).for_each(|_| d.hear(pan(-9.0, false)));
            d.hear(pan(0.0, true));
            assert_eq!(went(&mut d), 1);
        }
        // Too little for one; and without anybody saying that it ended.
        d.hear(pan(-9.0, false));
        d.hear(pan(0.0, true));
        assert_eq!(went(&mut d), 0);
        for _ in 0..2 {
            (0..20).for_each(|_| d.hear(pan(-9.0, false)));
            d.run(400);
        }
        assert_eq!(went(&mut d), 2);
        d.st.bar.active[0].1 = 2;
        for (dir, n) in [(-1, 1), (1, 1), (1, 1)] {
            d.hear(Pointer::Scroll { x: 60.0, y: 10.0, dir });
            assert_eq!(went(&mut d), n);
        }
        // There is none before the first.
        d.st.bar.active[0].1 = 1;
        d.hear(Pointer::Scroll { x: 60.0, y: 10.0, dir: 1 });
        assert_eq!(went(&mut d), 0);
    }

    #[test]
    fn two_clicks_on_the_clock_do_not_shut_it() {
        for gap in [30, 120, 250] {
            let mut d = Desk::real();
            d.click(960.0);
            d.run(gap);
            d.click(960.0);
            d.run(700);
            assert_eq!(d.st.blind.stage, DAY, "{gap}");
            // From there one click on the clock closes, and a second one with it.
            let x = d.mid(&Act::Panel("Clock"));
            d.click(x);
            d.run(gap);
            d.click(x);
            d.run(700);
            assert!(d.st.blind.monitor.is_none(), "{gap}");
        }
        // With time between them they are two.
        let mut d = Desk::real();
        d.click(960.0);
        d.run(600);
        let x = d.mid(&Act::Panel("Clock"));
        d.click(x);
        d.run(700);
        assert!(d.st.blind.monitor.is_none());
    }

    /// A click on one of today's plans goes down to today; next to them, up.
    /// A plan pressed, Esc, and only then let go of: it stays closed.
    #[test]
    fn esc_holds_when_the_button_comes_up() {
        let mut d = Desk::real();
        crate::calendar::demo(&mut d.st);
        d.click(960.0);
        d.run(700);
        let x = d.mid(&Act::Plan(0));
        d.hear(Pointer::Motion(x, 10.0));
        d.hear(Pointer::Press { x, y: 10.0, button: BTN_LEFT });
        d.st.blind.set_stage(0, d.now);
        d.hear(Pointer::Release { x, y: 10.0, button: BTN_LEFT });
        assert_eq!(d.st.blind.stage, 0);
    }

    #[test]
    fn a_plan_opens_its_day() {
        let mut d = Desk::real();
        crate::calendar::demo(&mut d.st);
        d.click(960.0);
        d.run(700);
        let i = 0;
        let x = d.mid(&Act::Plan(i));
        d.hear(Pointer::Motion(x, 10.0));
        // It says what it is, under the bar.
        d.outs.clear();
        d.run(400);
        let title = d.bar.spots[i].plan.title.clone();
        assert!(d.outs.iter().any(|o| matches!(o, Out::Tip(Some((s, ..))) if s.starts_with(&title))));
        d.click(x);
        d.run(700);
        assert_eq!(d.st.blind.stage, DAY);
        // (Between two of them.)
        let x = (260..1700).map(|x| x as f32).find(|x| (0..30).all(|k| d.act(x + k as f32) == Act::Ruler)).unwrap() + 15.0;
        d.click(x);
        d.run(700);
        assert!(d.st.blind.monitor.is_none());
    }

    #[test]
    fn the_clock_can_be_pulled_down_and_scrolled_open() {
        let mut d = Desk::real();
        d.hear(Pointer::Motion(960.0, 10.0));
        d.hear(Pointer::Press { x: 960.0, y: 10.0, button: BTN_LEFT });
        for k in 1..30 {
            d.hear(Pointer::Motion(960.0, 10.0 + 10.0 * k as f32));
            d.run(16);
        }
        assert!(d.st.blind.drag.is_some() && d.st.blind.hem > 150.0, "{}", d.st.blind.hem);
        d.hear(Pointer::Release { x: 960.0, y: 300.0, button: BTN_LEFT });
        assert!(d.st.blind.stage >= DAY && d.st.blind.drag.is_none());
        let mut d = Desk::real();
        for dir in [1, -1] {
            d.hear(Pointer::Scroll { x: 960.0, y: 10.0, dir });
            assert_eq!(d.st.blind.monitor.is_some(), dir < 0);
        }
    }

    /// On its way to the ruler and back the bar is at no moment darker than
    /// it is at both ends, and what is on it stays in whole pixels.
    #[test]
    fn it_does_not_go_dark_on_the_way() {
        for min in [30, 9 * 60, 14 * 60 + 35, 23 * 60 + 40] {
            let mut d = Desk::real();
            d.st.fixed_now = Some(crate::when::make(2026, 11, 4, 0) + min * 60);
            crate::calendar::demo(&mut d.st);
            d.run(320);
            let light = |d: &Desk| {
                let p = d.pm.pixmap().unwrap();
                p.pixels()[..(1920 * STRIP) as usize].iter().map(|p| p.red() as u64 + p.green() as u64 + p.blue() as u64).sum::<u64>() as f64
            };
            let rest = light(&d);
            for way in [1, 0] {
                let from = light(&d);
                if way == 1 {
                    d.click(960.0);
                } else {
                    let now = d.now;
                    d.st.blind.set_stage(0, now);
                }
                let mut seen = vec![];
                for _ in 0..60 {
                    d.run(16);
                    seen.push(light(&d));
                }
                let least = from.min(*seen.last().unwrap()) * 0.985;
                assert!(seen.iter().all(|l| *l >= least), "{min} {way}: {from} {seen:?}");
            }
            assert!((light(&d) - rest).abs() < rest * 0.01, "{min}: not as it was");
        }
    }

    /// It rings when one comes, not when they are read, nor for nothing.
    #[test]
    fn the_bell_rings_for_a_new_one_only() {
        let mut d = Desk::real();
        let set = |d: &mut Desk, l: &[u8]| {
            let mut v = vec![None; 6 - l.len()];
            v.extend(l.iter().map(|n| Some((Rgba(*n, 0, 0, 1.0), false))));
            d.st.bar.beads = v;
            d.bar.bell_at = None;
            d.draw();
            d.bar.bell_at.is_some()
        };
        assert!(!set(&mut d, &[]));
        assert!(set(&mut d, &[1]));
        assert!(!set(&mut d, &[1]));
        assert!(set(&mut d, &[1, 2]));
        assert!(!set(&mut d, &[2]), "one was read");
        assert!(set(&mut d, &[1, 2, 3, 4, 5, 6]) && set(&mut d, &[2, 3, 4, 5, 6, 7]), "the seventh");
        assert!(!set(&mut d, &[]));
        // And left alone it does nothing at all, on battery.
        d.run(1000);
        let n = d.frames;
        (0..2000).for_each(|_| d.frame(false));
        assert_eq!(d.frames, n);
    }

    #[test]
    fn what_is_soon_is_told_by_the_clocks_minutes() {
        let mut st = State::demo();
        st.calendar.events.clear();
        let two = crate::when::make(2026, 11, 4, 14);
        let ev = |start: i64, title: &str, all_day: bool| crate::calendar::Event { cal: 0, start, end: start + 1800, title: title.into(), all_day, ..Default::default() };
        st.calendar.events = vec![ev(two - 600, "Before", false), ev(two, "Holiday", true), ev(two, "Tea", false)];
        for (secs, says) in [(-901, None), (-900, Some("15M")), (-899, Some("15M")), (-841, Some("15M")), (-840, Some("14M")), (-61, Some("2M")), (-60, Some("1M")), (-1, Some("1M")), (0, Some("NOW")), (59, Some("NOW")), (60, None)] {
            st.fixed_now = Some(two + secs);
            st.calendar.events.retain(|e| secs > -550 || e.title != "Before");
            let got = tips::next(&st).map(|e| (e.title.clone(), tips::wait(e, two + secs)));
            assert_eq!(got, says.map(|s| ("Tea".to_string(), s.to_string())), "{secs}");
        }
    }
}
