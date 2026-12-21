// The warning before the screen locks from idle: "Settling Dust". hypridle
// runs `dotshell msg idle warn 5` a few seconds before its lock listener and
// `dotshell msg idle cancel` on any input after it. Meanwhile, on each
// screen, a loose cloud of dust drifts down and settles into the lock
// screen's dot clock: the same glyphs, size and place lock/face.rs draws
// them, so when the lock comes up its clock is already there. The digits
// land on whole seconds, most by 60% and all by 80%; the colon's dots wait
// unlit and light one a second, the last on zero, in the countdown's peach.
// On the date's row the warning counts down (LOCKING IN 4). At zero that row
// becomes the lock's own date, and one ring runs out from the last colon dot
// across the clock, each dot brightening as it passes and cooling to the
// lock's look; the lock's padlock shuts in place as the ring reaches it. So
// the last frame here is the lock face's clock, date and padlock. Input
// sends the dust back up the way it came, the warning and plate fading
// with it.
//
// Hyprland dims everything around the surface (the dotshell-idle layer
// rule); a soft dark plate behind the clock, nearly opaque behind the
// warning, keeps it readable over a white page; it fades out with the ring.
// The surface is only the clock, the row under it, the padlock and room for
// the dust. Frames come from a timer: 30 a second while dust moves, then on
// the seconds, then the ring's; none once the ring is done.
use crate::app::{App, Kind};
use crate::gfx::Canvas;
use crate::theme::*;
use crate::ui::dots::{icon_sized, js_round, text_cells, text_sized, text_sized_w};
use crate::ui::draw::{dots, dots_k, Rgba};
use crate::view::{progress, Cx, Spec, View};
use smithay_client_toolkit::reexports::calloop::{
    timer::{TimeoutAction, Timer},
    RegistrationToken,
};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::time::{Duration, Instant};
use tiny_skia::{PixmapPaint, Transform};

#[derive(Default)]
pub struct Idle {
    /// (started, locks at) while the countdown runs.
    pub run: Option<(Instant, Instant)>,
    /// Input came back at this time: the dust is scattering.
    pub gone: Option<Instant>,
    /// The clock the dust becomes, and the date under it: what the lock
    /// will show.
    pub time: String,
    pub date: String,
    /// The lock shows its fingerprint icon (its clock sits higher for it).
    pub finger: bool,
    timer: Option<RegistrationToken>,
}

/// Stays up this long past zero in case the lock never comes.
const GRACE: u64 = 3000;
/// A frame every this many ms while anything moves.
pub const FRAME_MS: u64 = 33;
/// The dust drifts till here (of the countdown); then frames come only on
/// the seconds (19/20 in next()).
const STILL_AT: f32 = 0.95;
/// The hand-off ripple at zero, all of it: the ring's front reaches the
/// farthest dot (or the padlock) by FRONT_MS. A dot warms to the colon's
/// peach (and RIPPLE_K blooms) LEAD_MS before the front gets to it and
/// cools back to the lock's TEXT over TRAIL_MS after: a band that travels,
/// not the whole clock lit at once. The plate fades out under it.
pub const RIPPLE_MS: u64 = 200;
const FRONT_MS: f32 = 150.0;
const LEAD_MS: f32 = 12.0;
const TRAIL_MS: f32 = 36.0;
const RIPPLE_K: f32 = 1.6;
/// A padlock dot is written in over this long, from LEAD_MS before the
/// front reaches it, so the padlock fills as the ring crosses it.
const WRITE_MS: f32 = 24.0;

/// How hot the ring is at a dot it reaches at `pass`, `after` ms past zero:
/// 1 on the front, 0 before LEAD_MS ahead of it and from TRAIL_MS behind.
fn heat(after: f32, pass: f32) -> f32 {
    let d = after - pass;
    if d < 0.0 { (1.0 + d / LEAD_MS).max(0.0) } else { (1.0 - d / TRAIL_MS).max(0.0) }
}
/// A dot that has just landed glows up this long.
const EMBER_MS: f32 = 300.0;
/// Input: the dust goes back up, the warning and plate fading with it.
pub const LIFT_MS: u64 = 240;

/// What the countdown wants from the shell next.
#[derive(Debug, PartialEq)]
pub enum Next {
    /// A frame, then ask again after this long.
    Frame(Duration),
    Close,
}

impl Idle {
    pub fn start(&mut self, now: Instant, secs: u64, time: String, date: String, finger: bool) {
        self.run = Some((now, now + Duration::from_secs(secs)));
        self.gone = None;
        self.time = time;
        self.date = date;
        self.finger = finger;
    }

    /// Input: the dust scatters. False when there was nothing to scatter.
    pub fn leave(&mut self, now: Instant) -> bool {
        if self.run.is_none() || self.gone.is_some() {
            return false;
        }
        self.gone = Some(now);
        true
    }

    pub fn next(&self, now: Instant) -> Next {
        if let Some(g) = self.gone {
            return if now >= g + Duration::from_millis(LIFT_MS) { Next::Close } else { Next::Frame(Duration::from_millis(FRAME_MS)) };
        }
        let Some((start, end)) = self.run else { return Next::Close };
        if now < end {
            let still = start + (end - start) * 19 / 20;
            if now < still {
                return Next::Frame(Duration::from_millis(FRAME_MS).min(still - now));
            }
            // Nothing moves now but the seconds (and the colon's dot each).
            let tick = start + Duration::from_secs(now.duration_since(start).as_secs() + 1);
            return Next::Frame(tick.min(end) - now);
        }
        // Zero, the ring's frames, the lock's face; then nothing until it
        // gives up.
        let after = now - end;
        let ripple = Duration::from_millis(RIPPLE_MS);
        if after < ripple {
            return Next::Frame(Duration::from_millis(FRAME_MS).min(ripple - after));
        }
        let quit = end + Duration::from_millis(GRACE);
        if now < quit { Next::Frame(quit - now) } else { Next::Close }
    }
}

fn runtime(name: &str) -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into())).join(name)
}

pub fn locked() -> bool {
    runtime("dotshell-locked").exists()
}

fn unix_ms() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis())
}

/// For the lock, as it starts: did a countdown just run out (or is about
/// to)? Then its clock is on the screen already and the lock keeps it still.
pub fn take_handoff() -> bool {
    let p = runtime("dotshell-idle-handoff");
    let Some(end) = std::fs::read_to_string(&p).ok().and_then(|s| s.trim().parse::<u128>().ok()) else { return false };
    let _ = std::fs::remove_file(&p);
    let now = unix_ms();
    now + 1500 >= end && now <= end + GRACE as u128 + 500
}

/// The lock learnt whether there is a fingerprint reader; the countdown
/// places its clock by it.
pub fn note_finger(on: bool) {
    let _ = std::fs::write(runtime("dotshell-lock-finger"), if on { "1" } else { "0" });
}

pub fn finger_hint() -> bool {
    std::fs::read_to_string(runtime("dotshell-lock-finger")).is_ok_and(|s| s.trim() == "1")
}

/// Starts the countdown on every screen.
pub fn warn(app: &mut App, secs: u64) {
    // Already locked (a later listener): nothing to warn about.
    if locked() || secs == 0 {
        return;
    }
    close(app);
    let now = Instant::now();
    let at = unsafe { libc::time(std::ptr::null_mut()) } + secs as libc::time_t;
    let (time, date, _) = crate::lock::clock_at(at);
    app.st.idle.start(now, secs, time, date, finger_hint());
    let _ = std::fs::write(runtime("dotshell-idle-handoff"), (unix_ms() + secs as u128 * 1000).to_string());
    let outputs: Vec<_> = app.outputs.outputs().collect();
    for o in outputs {
        app.open(Kind::Idle, o, Box::new(IdleView::default()));
    }
    arm(app);
}

/// Frames as the countdown asks for them, from now on.
fn arm(app: &mut App) {
    if let Some(t) = app.st.idle.timer.take() {
        app.lp.remove(t);
    }
    let t = app.lp.insert_source(Timer::immediate(), |_, _, app: &mut App| match app.st.idle.next(Instant::now()) {
        Next::Close => {
            app.st.idle.timer = None;
            close(app);
            TimeoutAction::Drop
        }
        Next::Frame(d) => {
            for w in app.wins.iter_mut().filter(|w| w.kind == Kind::Idle) {
                w.dirty = true;
            }
            TimeoutAction::ToDuration(d)
        }
    });
    app.st.idle.timer = t.ok();
}

/// Input came back: the dust scatters, then it all goes.
pub fn cancel(app: &mut App) {
    let _ = std::fs::remove_file(runtime("dotshell-idle-handoff"));
    let shown = app.wins.iter().any(|w| w.kind == Kind::Idle);
    if shown && app.st.idle.timer.is_some() {
        if app.st.idle.leave(Instant::now()) {
            arm(app);
        }
        if app.st.idle.gone.is_some() {
            return;
        }
    }
    close(app);
}

/// Takes it all away at once.
fn close(app: &mut App) {
    if let Some(t) = app.st.idle.timer.take() {
        app.lp.remove(t);
    }
    let _ = std::fs::remove_file(runtime("dotshell-idle-handoff"));
    app.st.idle.run = None;
    app.st.idle.gone = None;
    app.close_kind(Kind::Idle);
}

// ---- the view ------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Of {
    /// A dot of the time's digits: lands, and lights, on a whole second.
    Digit,
    /// A dot of the colon: settles unlit, lights on its second.
    Colon,
    /// Loose dust that never lands: it thins out as the clock forms.
    Loose,
}

#[derive(Clone, Copy, PartialEq)]
enum Is {
    Flying,
    Unlit,
    Lit,
}

/// One mote of dust.
#[derive(Clone, Copy)]
struct Mote {
    /// Where it ends up (the clock's dot, top left), surface coordinates.
    tx: f32,
    ty: f32,
    /// Where it starts, from there.
    dx: f32,
    dy: f32,
    /// When it gets there (0..1 of the countdown); loose dust: when it is gone.
    land: f32,
    /// When it lights.
    lit: f32,
    phase: f32,
    of: Of,
}

/// One screen's layout, worked out once per countdown.
struct Plan {
    screen: (f32, f32),
    key: String,
    /// The surface on the screen.
    x: i32,
    y: i32,
    w: u32,
    h: u32,
    u: f32,
    dot: f32,
    motes: Vec<Mote>,
    /// The clock's dots in text_sized's order (so the whole clock draws as
    /// the lock's does, pixel for pixel).
    cells: Vec<(f32, f32)>,
    /// The date's dot size and gap: the warning is in them.
    ddot: f32,
    dgap: f32,
    /// The warning (on the date's row) and, at zero, the lock's date: left, top.
    line1: (f32, f32),
    date: (f32, f32),
    /// The padlock at zero (art::LOCK, as the lock draws it): left, top, dot.
    lock: (f32, f32, f32),
    /// Behind the warning: left, top, right, bottom.
    backing: (f32, f32, f32, f32),
    /// When the ring passes each of `cells`, and each of the padlock's dots
    /// (ms after zero).
    pass: Vec<f32>,
    lock_pass: Vec<f32>,
}

fn hash(i: u32, salt: u32) -> f32 {
    let mut h = i.wrapping_mul(0x9E37_79B1) ^ salt.wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    (h & 0xFF_FFFF) as f32 / 16_777_216.0
}

fn line1(n: u32) -> String {
    format!("LOCKING IN {n}")
}

impl Plan {
    fn new(time: &str, date: &str, secs: f32, sw: f32, sh: f32, finger: bool) -> Plan {
        let s = crate::lock::face::spot(time, date, sw, sh, finger);
        let u = s.u;
        let l1w = text_sized_w(&line1(5), s.ddot, s.dgap);
        let l1 = ((sw / 2.0 - l1w / 2.0).round(), s.date_y);
        let dw = text_sized_w(date, s.ddot, s.dgap);
        let (lx, ly, ld) = s.lock;
        let lock_h = 5.0 * (ld + 1.0) - 1.0;
        // Room for the dust: more above (it settles down into place).
        let (side, above, below) = (js_round(110.0 * u), js_round(130.0 * u), js_round(44.0 * u));
        let x0 = (s.x.min(l1.0).min(s.date_x) - side).floor().max(0.0);
        let x1 = ((s.x + s.w).max(l1.0 + l1w).max(s.date_x + dw) + side).ceil().min(sw);
        let y0 = (s.y - above).floor().max(0.0);
        let y1 = (ly + lock_h + below).ceil().min(sh);
        let cells: Vec<(f32, f32)> = text_cells(s.x - x0, s.y - y0, time, s.dot, s.gap);
        // Which glyph each dot is in: the colon's are apart.
        let pitch = s.dot + s.gap;
        let colon_at: Vec<usize> = time.chars().enumerate().filter(|c| c.1 == ':').map(|c| c.0).collect();
        let is_colon = |x: f32| colon_at.contains(&((((x - (s.x - x0)) / pitch + 1.0) / 7.0).floor() as usize));
        let salt = time.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
        let n = cells.len();
        let mut order: Vec<usize> = (0..n).filter(|&i| !is_colon(cells[i].0)).collect();
        order.sort_by(|&a, &b| hash(a as u32, salt).total_cmp(&hash(b as u32, salt)));
        let colon: Vec<usize> = (0..n).filter(|&i| is_colon(cells[i].0)).collect();
        let mut land = vec![1.0f32; n];
        let mut lit = vec![1.0f32; n];
        // The digits land on the seconds up to 80% (at five: a third on the
        // first, then a quarter, a fifth, a fifth), most by 60%.
        let d = (0.8 * secs).round().max(1.0);
        let m = order.len().max(1) as f32;
        for (k, &i) in order.iter().enumerate() {
            let sec = (1.0 + ((k as f32 / m).powf(1.3) * d).floor()).min(d);
            land[i] = sec / secs;
            lit[i] = land[i];
        }
        // The colon settles unlit by halfway and lights a dot a second, the
        // last on zero.
        let c = colon.len();
        for (k, &i) in colon.iter().enumerate() {
            let sec = (secs - (c - 1 - k) as f32).max(1.0);
            lit[i] = sec / secs;
            land[i] = (0.5f32).min(lit[i] * 0.8);
        }
        let (cw, ch) = (s.w, s.h);
        let mut motes: Vec<Mote> = cells
            .iter()
            .enumerate()
            .map(|(i, &(tx, ty))| {
                let (a, b, p) = (hash(i as u32, salt ^ 1), hash(i as u32, salt ^ 2), hash(i as u32, salt ^ 3));
                // Mostly from above, and spread wider than the clock.
                let dx = (a - 0.5) * cw * 0.9;
                let dy = -(0.25 + 0.75 * b) * ch * 0.95 + (p - 0.5) * ch * 0.3;
                Mote { tx, ty, dx, dy, land: land[i], lit: lit[i], phase: p * 6.283, of: if colon.contains(&i) { Of::Colon } else { Of::Digit } }
            })
            .collect();
        let mut loose = 0;
        for k in 0..n / 2 {
            let i = (n + k) as u32;
            let (a, b, p) = (hash(i, salt ^ 5), hash(i, salt ^ 6), hash(i, salt ^ 7));
            let tx = s.x - x0 + a * cw;
            let ty = s.y - y0 + (b * 1.3 - 0.15) * ch;
            let (w, h) = (x1 - x0, y1 - y0);
            if !(tx > s.dot && tx < w - 2.0 * s.dot && ty > s.dot && ty < h - 2.0 * s.dot) {
                continue;
            }
            // Three drift on nearly to the end, so the clock is never a still picture for long.
            let gone = if loose < 3 { STILL_AT } else { 0.45 + 0.35 * hash(i, salt ^ 9) };
            loose += 1;
            motes.push(Mote { tx, ty, dx: (p - 0.5) * cw * 0.5, dy: -(0.3 + 0.7 * hash(i, salt ^ 8)) * ch * 0.8, land: gone, lit: gone, phase: p * 6.283, of: Of::Loose });
        }
        for m in motes.iter_mut() {
            // Starts inside the surface, so no dust is cut off at its edge.
            let (sx, sy) = (m.tx + m.dx, m.ty + m.dy);
            let (cx, cy) = (sx.clamp(s.dot, x1 - x0 - 2.0 * s.dot), sy.clamp(s.dot, y1 - y0 - 2.0 * s.dot));
            m.dx += cx - sx;
            m.dy += cy - sy;
        }
        // The ring: out from the middle of the colon's last dot, reaching
        // the farthest dot or the padlock's middle by FRONT_MS.
        let last = colon.iter().copied().max_by(|&a, &b| lit[a].total_cmp(&lit[b])).unwrap_or(0);
        let (ox, oy) = cells.get(last).map_or((0.0, 0.0), |c| (c.0 + s.dot / 2.0, c.1 + s.dot / 2.0));
        let far = |x: f32, y: f32| ((x - ox).powi(2) + (y - oy).powi(2)).sqrt();
        let dist: Vec<f32> = cells.iter().map(|c| far(c.0 + s.dot / 2.0, c.1 + s.dot / 2.0)).collect();
        let lock_d: Vec<f32> = lock_cells((lx - x0, ly - y0, ld)).iter().map(|c| far(c.0 + ld / 2.0, c.1 + ld / 2.0)).collect();
        let reach = dist.iter().chain(&lock_d).copied().fold(1.0, f32::max);
        Plan {
            screen: (sw, sh),
            key: format!("{time}|{date}|{secs}|{finger}"),
            x: x0 as i32,
            y: y0 as i32,
            w: (x1 - x0) as u32,
            h: (y1 - y0) as u32,
            u,
            dot: s.dot,
            motes,
            cells,
            ddot: s.ddot,
            dgap: s.dgap,
            line1: (l1.0 - x0, l1.1 - y0),
            date: (s.date_x - x0, s.date_y - y0),
            lock: (lx - x0, ly - y0, ld),
            backing: {
                let pad = js_round(14.0 * u);
                (l1.0 - x0 - pad, l1.1 - y0 - pad, l1.0 + l1w - x0 + pad, l1.1 + s.date_h - y0 + pad)
            },
            pass: dist.iter().map(|d| FRONT_MS * d / reach).collect(),
            lock_pass: lock_d.iter().map(|d| FRONT_MS * d / reach).collect(),
        }
    }
}

impl Mote {
    /// Where it is at `t` (0..1 of the countdown): top left, size (0..1 of
    /// a clock dot), how far along (0..1), and what it is.
    fn at(&self, t: f32, dot: f32) -> (f32, f32, f32, f32, Is) {
        let k = (t / self.land).clamp(0.0, 1.0);
        if self.of != Of::Loose && t >= self.lit {
            return (self.tx, self.ty, 1.0, 1.0, Is::Lit);
        }
        // Drifts down and settles, slower and slower, swaying less as it goes.
        let e = 1.0 - (1.0 - k).powf(2.4);
        let size = match self.of {
            Of::Digit => 0.35 + 0.65 * e,
            Of::Colon => 0.35 + 0.1 * e,
            Of::Loose => 0.3,
        };
        let off = dot * (1.0 - size) / 2.0;
        if self.of == Of::Colon && k >= 1.0 {
            return (self.tx + off, self.ty + off, size, 1.0, Is::Unlit);
        }
        let sway = (self.phase + t * 7.0).sin() * dot * 0.9 * (1.0 - e);
        let (x, y) = (self.tx + self.dx * (1.0 - e) + sway, self.ty + self.dy * (1.0 - e));
        (x + off, y + off, size, e, Is::Flying)
    }
}

/// The padlock's dots (art::LOCK at left, top, dot; gap 1, as icon_sized).
fn lock_cells(lock: (f32, f32, f32)) -> Vec<(f32, f32)> {
    let pitch = lock.2 + 1.0;
    let mut out = vec![];
    for (y, r) in crate::art::LOCK.iter().enumerate() {
        for (x, ch) in r.chars().enumerate() {
            if ch != '.' {
                out.push((lock.0 + x as f32 * pitch, lock.1 + y as f32 * pitch));
            }
        }
    }
    out
}

fn mix(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Rgba(m(a.0, b.0), m(a.1, b.1), m(a.2, b.2), a.3 + (b.3 - a.3) * t)
}

#[derive(Default)]
pub struct IdleView {
    plan: Option<Plan>,
    /// The soft dark plate behind it all, made once per countdown.
    plate: Option<Canvas>,
    /// The warning, drawn once a second:
    /// (seconds, where the canvas sits, the canvas).
    lines: Option<(u32, i32, i32, Canvas)>,
    /// Dots by look, reused frame to frame.
    groups: Vec<(u32, Vec<(f32, f32)>)>,
    /// The lit dots, drawn again only when one lights or cools: how many
    /// of each, where the canvas sits, the canvas.
    still: Option<((usize, usize), i32, i32, Canvas)>,
    /// No plate (--shot idle:<size> measures the dots alone against the lock's).
    pub bare: bool,
}

/// Steps the dust's look is quantised to (dot-matrix motion: a few sizes
/// and shades, so a frame is a handful of draws).
const STEPS: f32 = 7.0;
const UNLIT: u32 = 0x8000;
const LOOSE: u32 = 0x80;

impl IdleView {
    fn plan(&mut self, cx: &Cx) {
        let st = &cx.st.idle;
        let secs = st.run.map_or(5.0, |(a, b)| (b - a).as_secs_f32().round().max(1.0));
        let key = format!("{}|{}|{}|{}", st.time, st.date, secs, st.finger);
        if self.plan.as_ref().map_or(true, |p| p.screen != (cx.screen_w, cx.screen_h) || p.key != key) {
            self.plan = Some(Plan::new(&st.time, &st.date, secs, cx.screen_w, cx.screen_h, st.finger));
            self.plate = None;
            self.lines = None;
            self.still = None;
        }
    }

    /// Dark in the middle, fading out over its edge, and all but opaque
    /// behind the warning: readable over a white page.
    fn plate(&mut self) -> Option<&Canvas> {
        if self.plate.is_none() {
            let p = self.plan.as_ref()?;
            // Made at a quarter of the size and scaled up: it is all soft.
            let (w, h, u) = (p.w as f32 / 4.0, p.h as f32 / 4.0, p.u / 4.0);
            let mut small = Canvas::new(w.ceil() as u32, h.ceil() as u32)?;
            // Darker than the dimmed desktop round it, so it never reads as a lighter card.
            let shade = Rgba(10, 10, 16, 1.0);
            // Layers of the same shade, each a step further in: 0.9 in the middle.
            let (fade, n) = (64.0 * u, 16);
            let a = 1.0 - 0.1f32.powf(1.0 / n as f32);
            for i in 0..n {
                let d = 0.5 + fade * i as f32 / n as f32;
                crate::ui::rrect(&mut small, d, d, w - 2.0 * d, h - 2.0 * d, 72.0 * u, shade.a(a));
            }
            // The warning's backing: 0.98 with the plate, a soft edge.
            let (bx0, by0, bx1, by1) = p.backing;
            let (n, step) = (6, 2.5 * u);
            let a = 1.0 - 0.2f32.powf(1.0 / n as f32);
            for i in 0..n {
                let d = step * (n - 1 - i) as f32;
                let (x0, y0, x1, y1) = (bx0 / 4.0 - d, by0 / 4.0 - d, bx1 / 4.0 + d, by1 / 4.0 + d);
                crate::ui::rrect(&mut small, x0, y0, x1 - x0, y1 - y0, 6.0 * u + d, shade.a(a));
            }
            let mut cv = Canvas::new(p.w, p.h)?;
            let pp = PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() };
            cv.draw_canvas(0, 0, &small, &pp, Transform::from_scale(4.0, 4.0));
            self.plate = Some(cv);
        }
        self.plate.as_ref()
    }

    fn lines(&mut self, n: u32) -> Option<(i32, i32, &Canvas)> {
        let p = self.plan.as_ref()?;
        if self.lines.as_ref().map_or(true, |l| l.0 != n) {
            // Just round the line, with room for its glow.
            let ox = (p.line1.0 - 10.0).floor().max(0.0);
            let oy = (p.line1.1 - 10.0).floor().max(0.0);
            let right = (p.line1.0 + text_sized_w(&line1(n), p.ddot, p.dgap) + 10.0).ceil().min(p.w as f32) - ox;
            let bottom = (p.line1.1 + 8.0 * (p.ddot + p.dgap) + 10.0).ceil().min(p.h as f32) - oy;
            let mut cv = Canvas::new(right as u32, bottom as u32)?;
            let (x1, y1) = (p.line1.0 - ox, p.line1.1 - oy);
            // The date's look, and the seconds in an accent the clock has not.
            let text = line1(n);
            let digit = text.chars().position(char::is_numeric).unwrap_or(0);
            let words: String = text.chars().enumerate().map(|(i, c)| if i >= digit { ' ' } else { c }).collect();
            text_sized(&mut cv, x1, y1, &words, p.ddot, p.dgap, SUBTEXT0, 2.0, 1);
            text_sized(&mut cv, x1 + digit as f32 * 7.0 * (p.ddot + p.dgap), y1, &n.to_string(), p.ddot, p.dgap, PEACH, GLOW, 1);
            self.lines = Some((n, ox as i32, oy as i32, cv));
        }
        self.lines.as_ref().map(|l| (l.1, l.2, &l.3))
    }

    fn lit(&mut self, pm: &mut Canvas, cells: &[(f32, f32)], ember: &[(f32, f32)]) {
        let Some(p) = self.plan.as_ref() else { return };
        let (dot, u) = (p.dot, p.u);
        if cells.is_empty() && ember.is_empty() {
            return;
        }
        let key = (cells.len(), ember.len());
        if self.still.as_ref().map_or(true, |s| s.0 != key) {
            // Room for the bloom round them; the canvas at whole pixels, so
            // the dots keep their place to the fraction.
            let pad = (HOT * u * 1.5).ceil() + 3.0;
            let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for &(x, y) in cells.iter().chain(ember) {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + dot), y1.max(y + dot));
            }
            let (ox, oy) = ((x0 - pad).floor(), (y0 - pad).floor());
            let Some(mut cv) = Canvas::new((x1 + pad - ox).ceil() as u32, (y1 + pad - oy).ceil() as u32) else { return };
            let local = |v: &[(f32, f32)]| -> Vec<(f32, f32)> { v.iter().map(|&(x, y)| (x - ox, y - oy)).collect() };
            dots(&mut cv, &local(cells), dot, TEXT, HOT * u, 1);
            dots_k(&mut cv, &local(ember), dot, TEXT, HOT * u, 1.8);
            self.still = Some((key, ox as i32, oy as i32, cv));
        }
        if let Some((_, x, y, cv)) = &self.still {
            pm.draw_canvas(*x, *y, cv, &PixmapPaint::default(), Transform::identity());
        }
    }

    fn group(&mut self, key: u32, at: (f32, f32)) {
        match self.groups.iter_mut().find(|g| g.0 == key) {
            Some(g) => g.1.push(at),
            None => self.groups.push((key, vec![at])),
        }
    }
}

impl View for IdleView {
    fn spec(&self) -> Spec {
        let (x, y) = self.plan.as_ref().map_or((0, 0), |p| (p.x, p.y));
        Spec {
            layer: Layer::Overlay,
            // Placed from the screen's corner (not out of the bar's way):
            // the clock must sit where the lock's will.
            anchor: Anchor::TOP | Anchor::LEFT,
            exclusive: -1,
            keyboard: KeyboardInteractivity::None,
            namespace: "dotshell-idle",
            margin: (y, 0, 0, x),
        }
    }

    fn size(&mut self, cx: &mut Cx) -> (u32, u32) {
        self.plan(cx);
        self.plan.as_ref().map_or((1, 1), |p| (p.w, p.h))
    }

    fn draw(&mut self, cx: &mut Cx, pm: &mut Canvas) {
        let Some((start, end)) = cx.st.idle.run else { return };
        let gone = cx.st.idle.gone;
        self.plan(cx);
        let now = cx.now;
        let total = end.saturating_duration_since(start).as_secs_f32().max(0.001);
        // The countdown's progress, held where it was when input came.
        let at = gone.map_or(now, |g| g.min(now));
        let t = (at.saturating_duration_since(start).as_secs_f32() / total).min(1.0);
        let left = end.saturating_duration_since(at).as_secs_f32();
        // Leaving: 0 until input, 1 when the dust is gone.
        let k = gone.map_or(0.0, |g| progress(g, now, LIFT_MS));
        let fade = (1.0 - k).powf(1.6);
        // The plate comes in with the warning, goes out with the dust or,
        // at zero, under the ring, so the last frame is the lock's face.
        let ring = progress(end, now, RIPPLE_MS);
        let plate_a = progress(start, now, 100) * if gone.is_some() { fade } else { 1.0 - ring };
        if let Some(plate) = if self.bare || plate_a <= 0.0 { None } else { self.plate() } {
            match (plate, pm.pixmap_mut()) {
                // On the CPU the frame starts as a copy of it (the canvas is clear).
                (Canvas::Cpu(src), Some(dst)) if plate_a >= 1.0 && src.data().len() == dst.data().len() => dst.data_mut().copy_from_slice(src.data()),
                (plate, _) => pm.draw_canvas(0, 0, plate, &PixmapPaint { opacity: plate_a, ..Default::default() }, Transform::identity()),
            }
        }
        let Some(p) = self.plan.take() else { return };
        let (dot, u) = (p.dot, p.u);
        // The dust is there from the start, and full within a third of a second.
        let shown = (0.5 + now.saturating_duration_since(start).as_secs_f32() / 0.3).min(1.0);
        for g in self.groups.iter_mut() {
            g.1.clear();
        }
        if gone.is_none() && t >= 1.0 {
            // Zero: the clock whole, a ring of the countdown's peach running
            // out from the last colon dot (where it landed), each dot warm
            // and brighter as it passes, then cool; then the clock as the
            // lock draws it. The lock's date in the warning's place, and its
            // padlock warming in as the ring gets there.
            let after = now.saturating_duration_since(end).as_secs_f32() * 1000.0;
            if after >= RIPPLE_MS as f32 {
                dots(pm, &p.cells, dot, TEXT, HOT * u, 1);
            } else {
                // Each dot's heat in tenths, so a frame is a few draws.
                let mut by: Vec<(u32, Vec<(f32, f32)>)> = vec![];
                for (i, &c) in p.cells.iter().enumerate() {
                    let q = (10.0 * heat(after, p.pass[i])).round() as u32;
                    match by.iter_mut().find(|b| b.0 == q) {
                        Some(b) => b.1.push(c),
                        None => by.push((q, vec![c])),
                    }
                }
                for (q, cells) in &by {
                    let h = *q as f32 / 10.0;
                    dots_k(pm, cells, dot, mix(TEXT, PEACH, h), HOT * u, 1.0 + (RIPPLE_K - 1.0) * h);
                }
            }
            text_sized(pm, p.date.0, p.date.1, &cx.st.idle.date, p.ddot, p.dgap, SUBTEXT0, 2.0, 1);
            if after >= RIPPLE_MS as f32 {
                icon_sized(pm, p.lock.0, p.lock.1, crate::art::LOCK, p.lock.2, 1.0, OVERLAY1, GLOW);
            } else {
                // Written in dot by dot as the front crosses it, peach, each
                // cooling to the lock's colour behind the ring.
                for (c, &at) in lock_cells(p.lock).iter().zip(&p.lock_pass) {
                    let a = ((after - at + LEAD_MS) / WRITE_MS).clamp(0.0, 1.0);
                    if a > 0.0 {
                        dots(pm, std::slice::from_ref(c), p.lock.2, mix(OVERLAY1, PEACH, heat(after, at)).a(a), GLOW, 1);
                    }
                }
            }
            self.plan = Some(p);
            return;
        }
        let mut lit: Vec<(f32, f32)> = vec![];
        let mut ember: Vec<(f32, f32)> = vec![];
        for m in &p.motes {
            let (mut x, mut y, mut size, e, is) = m.at(t, dot);
            if k > 0.0 {
                // Back up the way it came, faster as it goes, and smaller.
                let lift = k.powf(1.3);
                let (sx, sy) = (m.tx + m.dx, m.ty + m.dy);
                x += (sx - x) * lift;
                y += (sy - y) * lift - js_round(40.0 * u) * lift;
                size *= 1.0 - 0.4 * k;
            }
            if m.of == Of::Loose {
                // Faint, gone by its time.
                let a = shown * 0.45 * (1.0 - (t / m.land).clamp(0.0, 1.0)).powf(0.7) * fade;
                if a >= 0.02 {
                    let q = (a * STEPS).round().max(1.0) as u32;
                    self.group(q << 8 | LOOSE, (x, y));
                }
                continue;
            }
            if is == Is::Lit && k == 0.0 {
                if (t - m.lit) * total * 1000.0 < EMBER_MS {
                    ember.push((x, y));
                } else {
                    lit.push((x, y));
                }
                continue;
            }
            if is == Is::Unlit {
                let q = (0.6 * fade * STEPS).round() as u32;
                if q > 0 {
                    // Kept centred at the size it is drawn at.
                    let off = dot * (size - 0.45 * (1.0 - 0.4 * k)) / 2.0;
                    self.group(q << 8 | UNLIT, (x + off, y + off));
                }
                continue;
            }
            let a = if is == Is::Lit { 1.0 } else { shown * (0.45 + 0.45 * e) } * fade;
            if a < 0.02 {
                continue;
            }
            let s = (size * STEPS).round() as u32;
            let q = (a * STEPS).round().max(1.0) as u32;
            let key = (q << 8) | (s << 1) | (is == Is::Lit) as u32;
            let off = dot * (size - s as f32 / STEPS) / 2.0;
            self.group(key, (x + off, y + off));
        }
        self.plan = Some(p);
        self.lit(pm, &lit, &ember);
        for (key, cells) in &self.groups {
            if cells.is_empty() {
                continue;
            }
            let a = (key >> 8 & 0x7f) as f32 / STEPS;
            if key & LOOSE != 0 {
                dots(pm, cells, (dot * 0.3).max(2.0), OVERLAY1.a(a), 0.0, 0);
            } else if key & UNLIT != 0 {
                dots(pm, cells, (dot * 0.45 * (1.0 - 0.4 * k)).max(2.0), OVERLAY1.a(a), 0.0, 0);
            } else {
                let s = ((key >> 1) & 0x3f) as f32 / STEPS;
                let c = if key & 1 == 1 { TEXT } else { mix(LAVENDER, TEXT, s) };
                dots(pm, cells, (dot * s).max(2.0), c.a(a), 0.0, 0);
            }
        }
        // The warning, at full strength almost at once; going with the dust.
        let a = progress(start, now, 100) * fade;
        if a <= 0.0 {
            return;
        }
        if let Some((x, y, cv)) = self.lines(left.ceil() as u32) {
            pm.draw_canvas(x, y, cv, &PixmapPaint { opacity: a, ..Default::default() }, Transform::identity());
        }
    }

    fn input(&self) -> Option<Vec<(i32, i32, i32, i32)>> {
        // Input goes through to whatever is under it (and wakes hypridle).
        Some(vec![])
    }
}

/// For --shot: the countdown with `left` of `secs` seconds to go.
pub fn shot_view(st: &mut crate::state::State, secs: u64, left: f32) -> Box<dyn View> {
    // --shot draws at 5 s and again at 6 s from now; `left` is for the last.
    let end = Instant::now() + Duration::from_secs(6) + Duration::from_secs_f32(left);
    st.idle.start(end - Duration::from_secs(secs), secs, "4:22".into(), "Fri 4 Dec".into(), false);
    Box::new(IdleView::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_only_while_it_moves() {
        let ms = Duration::from_millis;
        let mut i = Idle::default();
        let t0 = Instant::now();
        assert_eq!(i.next(t0), Next::Close);
        i.start(t0, 5, "4:22".into(), "Fri 4 Dec".into(), false);
        assert_eq!(i.next(t0), Next::Frame(ms(FRAME_MS)));
        // Dust drifts to 95%; then only the last second's tick.
        assert_eq!(i.next(t0 + ms(4740)), Next::Frame(ms(10)));
        assert_eq!(i.next(t0 + ms(4750)), Next::Frame(ms(250)));
        // Zero: the ring's frames, a last one as it ends (well within 250
        // ms), then nothing until it gives up.
        assert!(RIPPLE_MS <= 250 && FRONT_MS + TRAIL_MS <= RIPPLE_MS as f32);
        let end = t0 + ms(5000);
        assert_eq!(i.next(end), Next::Frame(ms(FRAME_MS)));
        assert_eq!(i.next(end + ms(FRAME_MS)), Next::Frame(ms(FRAME_MS)));
        assert_eq!(i.next(end + ms(RIPPLE_MS - 10)), Next::Frame(ms(10)));
        assert_eq!(i.next(end + ms(RIPPLE_MS)), Next::Frame(ms(GRACE - RIPPLE_MS)));
        assert_eq!(i.next(end + ms(GRACE)), Next::Close);
        // A longer warning ticks on its seconds once the dust is still.
        let mut i = Idle::default();
        i.start(t0, 20, "4:22".into(), "Fri 4 Dec".into(), false);
        assert_eq!(i.next(t0 + ms(19_000)), Next::Frame(ms(1000)));
        assert_eq!(i.next(t0 + ms(19_400)), Next::Frame(ms(600)));
        // Input: a short exit, then closed.
        let mut i = Idle::default();
        i.start(t0, 5, "4:22".into(), "Fri 4 Dec".into(), false);
        assert!(i.leave(t0 + ms(2000)));
        assert!(!i.leave(t0 + ms(2000)));
        assert_eq!(i.next(t0 + ms(2100)), Next::Frame(ms(FRAME_MS)));
        assert_eq!(i.next(t0 + ms(2000 + LIFT_MS)), Next::Close);
    }

    #[test]
    fn the_dust_lands_on_the_lock_clock() {
        for (w, h) in [(1920.0, 1080.0), (2560.0, 1440.0), (1366.0, 768.0)] {
            for finger in [false, true] {
                let p = Plan::new("4:22", "Fri 4 Dec", 5.0, w, h, finger);
                let s = crate::lock::face::spot("4:22", "Fri 4 Dec", w, h, finger);
                let want = text_cells(s.x, s.y, "4:22", s.dot, s.gap);
                let clock: Vec<&Mote> = p.motes.iter().filter(|m| m.of != Of::Loose).collect();
                assert_eq!(clock.len(), want.len());
                for (m, c) in clock.iter().zip(&want) {
                    let (x, y, size, _, is) = m.at(1.0, p.dot);
                    assert!(is == Is::Lit && size == 1.0);
                    assert!((x + p.x as f32 - c.0).abs() < 1e-3 && (y + p.y as f32 - c.1).abs() < 1e-3);
                }
                let lit = |t: f32, of: Of| clock.iter().filter(|m| m.of == of && m.at(t, p.dot).4 == Is::Lit).count();
                let digits = clock.iter().filter(|m| m.of == Of::Digit).count();
                // The digits mostly down by 60%, whole by 80%, and lit only on whole seconds.
                assert!(lit(0.6, Of::Digit) as f32 >= 0.75 * digits as f32, "{} of {digits}", lit(0.6, Of::Digit));
                assert!(lit(0.6, Of::Digit) < digits);
                assert_eq!(lit(0.8, Of::Digit), digits);
                // The colon's last dot is the one that lands on zero, and
                // the one the ring starts from.
                let last = p.pass.iter().position(|&m| m == 0.0).unwrap();
                assert!(p.motes[last].of == Of::Colon && p.motes[last].lit == 1.0);
                assert!(clock.iter().all(|m| ((m.lit * 5.0) - (m.lit * 5.0).round()).abs() < 1e-4));
                // The colon a dot a second over the last four, the last on zero.
                assert_eq!((lit(0.39, Of::Colon), lit(0.4, Of::Colon), lit(0.6, Of::Colon), lit(0.8, Of::Colon), lit(0.99, Of::Colon), lit(1.0, Of::Colon)), (0, 1, 2, 3, 3, 4));
                // The ring starts at the last colon dot, reaches everything
                // by FRONT_MS, and the padlock on the way.
                assert!(p.pass.iter().all(|&m| (0.0..=FRONT_MS).contains(&m)));
                // A band, not the whole clock: under half the dots warm at
                // any moment, and all of them cold (the lock's) at the end.
                for t in [20.0, 60.0, 100.0, 140.0] {
                    let warm = p.pass.iter().filter(|&&m| heat(t, m) > 0.0).count();
                    assert!(warm > 0 && 2 * warm < p.pass.len(), "{warm} of {} warm at {t}", p.pass.len());
                }
                assert!(p.pass.iter().chain(&p.lock_pass).all(|&m| heat(RIPPLE_MS as f32, m) == 0.0));
                // The padlock: every dot on the ring's way, written in (and
                // cold) before the ripple ends, over no more than 32 ms each.
                assert!(!p.lock_pass.is_empty() && p.lock_pass.iter().all(|&m| m > 0.0 && m <= FRONT_MS && m - LEAD_MS + WRITE_MS < RIPPLE_MS as f32));
                assert!(WRITE_MS <= 32.0);
                // The lock's date where the lock draws it.
                assert!((p.date.0 + p.x as f32 - s.date_x).abs() < 1e-3 && (p.date.1 + p.y as f32 - s.date_y).abs() < 1e-3);
                // Everything inside the surface, the padlock too.
                assert!(p.x >= 0 && p.y >= 0 && p.x as u32 + p.w <= w as u32 && p.y as u32 + p.h <= h as u32);
                assert!(p.lock.1 - (p.lock.2 + 1.0) > 0.0 && p.lock.1 + 5.0 * (p.lock.2 + 1.0) < p.h as f32);
            }
        }
    }
}
