// What one screen shows while locked (LockFace.qml): the wallpaper blurred to
// soft lights, a dot clock, and a row of dots for what's typed. No boxes, no
// words. `Face` is the lock's state and its animation clocks, shared by every
// screen; `Screen` is one screen's canvas and caches.
use crate::art;
use crate::theme::*;
use crate::ui::dots::{icon_sized, icon_sized_size, js_round, text_sized, text_sized_w};
use crate::ui::draw::{blur, Rgba};
use crate::view::{out_cubic, progress};
use std::time::{Duration, Instant};
use crate::gfx::Canvas;
use tiny_skia::{FilterQuality, Pixmap, PixmapPaint, Transform};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Finger {
    Off,
    Ready,
    Miss,
    Done,
}

pub struct Face {
    /// Keys typed (the secret itself lives with the locker).
    pub typed: usize,
    pub checking: bool,
    /// A wrong password, while its dots are still red.
    pub wrong: bool,
    pub leaving: bool,
    pub finger: Finger,
    /// There is a reader with prints for this user.
    pub has_finger: bool,
    pub caps: bool,
    /// Laptop battery: level and charging.
    pub battery: Option<(i32, bool)>,
    /// Now playing: title, artist, playing (not paused).
    pub media: Option<(String, String, bool)>,
    pub time: String,
    pub date: String,
    /// It came up as the idle countdown ran out: that countdown's clock is
    /// on the screen already, so the clock stays put (no fade, no rise)
    /// while the rest comes in round it.
    pub held: bool,
    leave_at: Option<Instant>,
    /// Start and starting offset (in u) of the wrong-password shake.
    shake: Option<(Instant, f32)>,
    check_at: Option<Instant>,
    born: Vec<Instant>,
    tint_from: Rgba,
    tint_to: Rgba,
    tint_at: Instant,
    breath: Option<Instant>,
    breath_end: Option<Instant>,
}

fn in_cubic(t: f32) -> f32 {
    t * t * t
}
fn out_quad(t: f32) -> f32 {
    1.0 - (1.0 - t) * (1.0 - t)
}
fn in_out_quad(t: f32) -> f32 {
    if t < 0.5 { 2.0 * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(2) / 2.0 }
}
fn in_out_sine(t: f32) -> f32 {
    -((std::f32::consts::PI * t).cos() - 1.0) / 2.0
}
fn out_back(t: f32) -> f32 {
    let (c1, c3) = (1.70158f32, 2.70158f32);
    1.0 + c3 * (t - 1.0).powi(3) + c1 * (t - 1.0).powi(2)
}
fn ms(d: Duration) -> f32 {
    d.as_secs_f32() * 1000.0
}

/// Qt's anchors put an odd-sized item's centre at (size + 1) / 2.
fn mid(v: f32) -> f32 {
    if (v as i64) % 2 != 0 { (v + 1.0) / 2.0 } else { v / 2.0 }
}

// The shake: (ms, to, easing) steps, in u.
const SHAKE: [(f32, f32, u8); 5] = [(50.0, -14.0, 0), (70.0, 11.0, 1), (60.0, -7.0, 1), (50.0, 3.0, 1), (40.0, 0.0, 2)];
const SHAKE_MS: f32 = 270.0;

impl Face {
    pub fn new(now: Instant) -> Face {
        Face {
            typed: 0,
            checking: false,
            wrong: false,
            leaving: false,
            finger: Finger::Off,
            has_finger: false,
            caps: false,
            battery: None,
            media: None,
            time: String::new(),
            date: String::new(),
            held: false,
            leave_at: None,
            shake: None,
            check_at: None,
            born: vec![],
            tint_from: TEXT,
            tint_to: TEXT,
            tint_at: now,
            breath: None,
            breath_end: None,
        }
    }

    /// The face Quickshell's reference screenshots show.
    pub fn demo(typed: usize) -> Face {
        let long_ago = Instant::now().checked_sub(Duration::from_secs(10)).unwrap_or_else(Instant::now);
        let mut f = Face::new(long_ago);
        f.time = "4:22".into();
        f.date = "Fri 4 Dec".into();
        f.battery = Some((81, false));
        f.media = Some(("Night Drive".into(), "Low Tide Radio".into(), true));
        f.set_typed(typed, long_ago);
        f
    }

    fn target_tint(&self) -> Rgba {
        if self.wrong {
            RED
        } else if self.checking {
            LAVENDER
        } else {
            TEXT
        }
    }

    /// Call after `wrong` or `checking` change: the dots fade to their new colour.
    pub fn retint(&mut self, now: Instant) {
        let t = self.target_tint();
        if t != self.tint_to {
            self.tint_from = self.tint(now);
            self.tint_to = t;
            self.tint_at = now;
        }
    }

    fn tint(&self, now: Instant) -> Rgba {
        let p = progress(self.tint_at, now, 120);
        let (a, b) = (self.tint_from, self.tint_to);
        let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * p).round() as u8;
        Rgba(mix(a.0, b.0), mix(a.1, b.1), mix(a.2, b.2), 1.0)
    }

    pub fn set_typed(&mut self, n: usize, now: Instant) {
        let n = n.min(32);
        self.typed = n;
        if n < self.born.len() {
            self.born.truncate(n);
        }
        while self.born.len() < n {
            self.born.push(now);
        }
    }

    pub fn set_checking(&mut self, on: bool, now: Instant) {
        self.checking = on;
        self.check_at = if on { Some(now) } else { None };
        self.retint(now);
    }

    /// A wrong password: shake from wherever the dots are.
    pub fn miss(&mut self, now: Instant) {
        let from = self.shake_x(1.0, now);
        self.shake = Some((now, from));
    }

    pub fn leave(&mut self, now: Instant) {
        self.leaving = true;
        self.leave_at = Some(now);
    }

    pub fn set_finger(&mut self, f: Finger, now: Instant) {
        let was = self.finger;
        self.finger = f;
        if f == Finger::Ready && was != Finger::Ready {
            // Breathes while it listens; picking up again mid-breath just carries on.
            if self.breath.is_some() && self.breath_end.map_or(true, |e| now < e) {
                self.breath_end = None;
            } else {
                self.breath = Some(now);
                self.breath_end = None;
            }
        } else if f != Finger::Ready && was == Finger::Ready {
            // alwaysRunToEnd: finish the breath it is in.
            if let Some(b) = self.breath {
                let cycles = (ms(now - b) / 2200.0).ceil().max(1.0);
                self.breath_end = Some(b + Duration::from_millis((cycles * 2200.0) as u64));
            }
        }
    }

    fn breath_alpha(&self, now: Instant) -> f32 {
        let Some(b) = self.breath else { return 1.0 };
        if self.breath_end.map_or(false, |e| now >= e) {
            return 1.0;
        }
        let ph = ms(now - b) % 2200.0;
        if ph < 1100.0 {
            1.0 - 0.55 * in_out_sine(ph / 1100.0)
        } else {
            0.45 + 0.55 * in_out_sine((ph - 1100.0) / 1100.0)
        }
    }

    /// The shake's offset in pixels for this u.
    fn shake_x(&self, u: f32, now: Instant) -> f32 {
        let Some((at, from)) = self.shake else { return 0.0 };
        let mut t = ms(now.saturating_duration_since(at));
        let mut x = from;
        for (d, to, e) in SHAKE {
            if t < d {
                let p = t / d;
                let k = match e {
                    0 => out_quad(p),
                    1 => in_out_quad(p),
                    _ => p,
                };
                return (x + (to - x) * k) * u;
            }
            t -= d;
            x = to;
        }
        0.0
    }

    fn dot_scale(&self, i: usize, now: Instant) -> f32 {
        let t = self.born.get(i).map_or(1.0, |b| progress(*b, now, 140));
        0.2 + 0.8 * out_back(t)
    }

    fn dot_alpha(&self, i: usize, now: Instant) -> f32 {
        let Some(at) = self.check_at else { return 1.0 };
        let phase = (ms(now - at) % 900.0) / 900.0;
        0.4 + 0.6 * (0.5 + 0.5 * (2.0 * std::f32::consts::PI * (phase - i as f32 / 8.0)).cos())
    }

    /// True while something on the face moves (besides the per-screen intro).
    pub fn animating(&self, now: Instant) -> bool {
        self.checking
            || self.leave_at.map_or(false, |t| ms(now - t) < 200.0)
            || self.shake.map_or(false, |(t, _)| ms(now - t) < SHAKE_MS)
            || self.born.iter().any(|b| ms(now - *b) < 140.0)
            || ms(now - self.tint_at) < 120.0
            || (self.breath.is_some() && self.breath_end.map_or(true, |e| now < e))
    }
}

/// Where everything sits on a screen of this size.
#[derive(Clone, Copy, PartialEq)]
struct Geo {
    u: f32,
    col_y: f32,
    dots_y: f32,
    row_y: f32,
    row_h: f32,
    pip: f32,
}

struct Icon {
    rows: &'static [&'static str],
    dot: f32,
    gap: f32,
    c: Rgba,
    alpha: f32,
}

fn icons(face: &Face, u: f32, now: Instant) -> Vec<Icon> {
    let mut v = vec![Icon {
        rows: if face.leaving { art::CHECK } else { art::LOCK },
        dot: js_round(3.0 * u),
        gap: 1.0,
        c: if face.leaving {
            GREEN
        } else if face.wrong {
            RED
        } else if face.checking {
            LAVENDER
        } else {
            OVERLAY1
        },
        alpha: 1.0,
    }];
    if face.has_finger {
        let c = match face.finger {
            Finger::Ready => TEAL,
            Finger::Miss => RED,
            Finger::Done => GREEN,
            Finger::Off => OVERLAY1,
        };
        v.push(Icon { rows: art::FINGER, dot: js_round(2.0 * u), gap: js_round(u).max(1.0), c, alpha: face.breath_alpha(now) });
    }
    if face.caps {
        v.push(Icon { rows: art::CAPS, dot: js_round(3.0 * u), gap: 1.0, c: PEACH, alpha: 1.0 });
    }
    v
}

fn geo(face: &Face, h: f32, now: Instant) -> Geo {
    let u = (h / 1080.0).max(0.75);
    let (cdot, cgap) = (js_round(12.0 * u), js_round(4.0 * u));
    let (ddot, dgap) = (js_round(3.0 * u), js_round(u).max(1.0));
    let clock_h = 8.0 * (cdot + cgap) - cgap;
    let date_h = 8.0 * (ddot + dgap) - dgap;
    let pip = js_round(9.0 * u);
    let row_h = icons(face, u, now).iter().map(|i| icon_sized_size(i.rows, i.dot, i.gap).1).fold(0.0, f32::max);
    let col_h = clock_h + js_round(30.0 * u) + date_h + js_round(72.0 * u) + pip + js_round(30.0 * u) + row_h;
    let col_y = mid(h) - mid(col_h) - 50.0 * u;
    let dots_y = col_y + clock_h + js_round(30.0 * u) + date_h + js_round(72.0 * u);
    let row_y = dots_y + pip + js_round(30.0 * u);
    Geo { u, col_y, dots_y, row_y, row_h, pip }
}

/// Where the clock, the date and the padlock sit on a screen of this size:
/// what the idle countdown assembles its dust into, so the lock comes up
/// round the same dots.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub u: f32,
    /// The clock's left and top edges (as text_sized takes them).
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub dot: f32,
    pub gap: f32,
    /// The date: left, top, height, dot and gap.
    pub date_x: f32,
    pub date_y: f32,
    pub date_h: f32,
    pub ddot: f32,
    pub dgap: f32,
    /// The padlock under it all: left, top, dot (gap 1).
    pub lock: (f32, f32, f32),
}

/// `finger`: the reader's icon is in the row under the dots (it is taller
/// than the padlock, so the column sits a little higher, and the padlock
/// moves left to make room).
pub fn spot(time: &str, date: &str, w: f32, h: f32, finger: bool) -> Spot {
    let now = Instant::now();
    let mut f = Face::new(now);
    f.has_finger = finger;
    let g = geo(&f, h, now);
    let u = g.u;
    let (dot, gap) = (js_round(12.0 * u), js_round(4.0 * u));
    let (ddot, dgap) = (js_round(3.0 * u), js_round(u).max(1.0));
    let ch = 8.0 * (dot + gap) - gap;
    let cw = text_sized_w(time, dot, gap);
    // As band() lays the icon row out; the padlock is first.
    let list = icons(&f, u, now);
    let sizes: Vec<(f32, f32)> = list.iter().map(|i| icon_sized_size(i.rows, i.dot, i.gap)).collect();
    let total = sizes.iter().map(|s| s.0).sum::<f32>() + js_round(18.0 * u) * (list.len() as f32 - 1.0);
    let lock = (mid(w) - mid(total), g.row_y + mid(g.row_h) - mid(sizes[0].1), list[0].dot);
    Spot {
        u,
        x: mid(w) - mid(cw),
        y: g.col_y,
        w: cw,
        h: ch,
        dot,
        gap,
        date_x: mid(w) - mid(text_sized_w(date, ddot, dgap)),
        date_y: g.col_y + ch + js_round(30.0 * u),
        date_h: 8.0 * (ddot + dgap) - dgap,
        ddot,
        dgap,
        lock,
    }
}

/// Clock and date, drawn once a minute (the clock's bloom is the costly part).
fn clock(face: &Face, w: f32, g: &Geo) -> (Canvas, i32) {
    let u = g.u;
    let (cdot, cgap) = (js_round(12.0 * u), js_round(4.0 * u));
    let (ddot, dgap) = (js_round(3.0 * u), js_round(u).max(1.0));
    let clock_h = 8.0 * (cdot + cgap) - cgap;
    let date_h = 8.0 * (ddot + dgap) - dgap;
    let pad = (HOT * u * 2.0).ceil() + 1.0;
    let top = (g.col_y - pad).floor();
    let height = (g.col_y + clock_h + js_round(30.0 * u) + date_h + pad).ceil() - top;
    let mut pm = Canvas::new(w as u32, height.max(1.0) as u32).unwrap();
    let cw = text_sized_w(&face.time, cdot, cgap);
    text_sized(&mut pm, mid(w) - mid(cw), g.col_y - top, &face.time, cdot, cgap, TEXT, HOT * u, 1);
    let dw = text_sized_w(&face.date, ddot, dgap);
    text_sized(&mut pm, mid(w) - mid(dw), g.col_y - top + clock_h + js_round(30.0 * u), &face.date, ddot, dgap, SUBTEXT0, 2.0, 1);
    (pm, top as i32)
}

/// The typed dots and the icon row, moved down by `dy`.
fn band(pm: &mut Canvas, face: &Face, w: f32, g: &Geo, dy: f32, now: Instant) {
    let u = g.u;
    let n = face.typed.min(32);
    if n > 0 {
        let pip = g.pip;
        let sp = js_round(7.0 * u);
        let row_w = n as f32 * pip + (n as f32 - 1.0) * sp;
        let x0 = mid(w) - mid(row_w) + face.shake_x(u, now);
        let y0 = g.dots_y + dy;
        let tint = face.tint(now);
        // MultiEffect's shadow at shadowBlur 0.5: a soft glow in the dots' colour.
        let sigma = 3.0 * u;
        let pad = (sigma * 3.0).ceil() + 2.0;
        if let Some(mut tmp) = Canvas::new((row_w + 2.0 * pad).ceil() as u32 + 1, (pip + 2.0 * pad).ceil() as u32 + 1) {
            let fx = x0 - x0.floor();
            let fy = y0 - y0.floor();
            for i in 0..n {
                let s = face.dot_scale(i, now);
                let size = pip * s;
                let x = pad + fx + i as f32 * (pip + sp) + (pip - size) / 2.0;
                let y = pad + fy + (pip - size) / 2.0;
                crate::ui::rrect(&mut tmp, x, y, size, size, size * 0.3, tint.a(face.dot_alpha(i, now)));
            }
            let pp = PixmapPaint { quality: FilterQuality::Nearest, ..Default::default() };
            let (ox, oy) = ((x0.floor() - pad) as i32, (y0.floor() - pad) as i32);
            match (&mut *pm, &tmp) {
                (Canvas::Cpu(pm), Canvas::Cpu(tmp)) => {
                    let mut glow = tmp.clone();
                    blur(&mut glow, sigma);
                    pm.draw_pixmap(ox, oy, glow.as_ref(), &PixmapPaint { opacity: 0.72, ..pp }, Transform::identity(), None);
                    pm.draw_pixmap(ox, oy, tmp.as_ref(), &pp, Transform::identity(), None);
                }
                #[cfg(feature = "gpu")]
                (Canvas::Gpu(l), Canvas::Gpu(t)) => {
                    l.push(crate::gfx::list::Cmd::Bloom { src: t.d.clone(), ox, oy, sigma, k: 0.72 });
                    l.layer(t, ox, oy, &pp, Transform::identity());
                }
                #[cfg(feature = "gpu")]
                _ => {}
            }
        }
    }

    // Lock (a check once it opens), fingerprint when there's a reader, and a
    // warning when Caps Lock is on.
    let list = icons(face, u, now);
    let sp = js_round(18.0 * u);
    let sizes: Vec<(f32, f32)> = list.iter().map(|i| icon_sized_size(i.rows, i.dot, i.gap)).collect();
    let total = sizes.iter().map(|s| s.0).sum::<f32>() + sp * (list.len() as f32 - 1.0);
    let mut x = mid(w) - mid(total);
    for (i, (iw, ih)) in list.iter().zip(sizes) {
        let y = g.row_y + dy + mid(g.row_h) - mid(ih);
        icon_sized(pm, x, y, i.rows, i.dot, i.gap, i.c.a(i.alpha), GLOW);
        x += iw + sp;
    }
}

/// Battery, bottom left, on machines that have one.
fn battery(pm: &mut Canvas, face: &Face, h: f32, u: f32, dy: f32) {
    let Some((level, charging)) = face.battery else { return };
    let tint = if charging {
        GREEN
    } else if level <= 15 {
        RED
    } else {
        OVERLAY1
    };
    let dot = js_round(2.0 * u);
    let rows = if charging { art::BOLT } else { art::BATTERY };
    let (iw, ih) = icon_sized_size(rows, dot, 1.0);
    let s = level.to_string();
    let th = 8.0 * (dot + 1.0) - 1.0;
    let row_h = ih.max(th);
    let m = js_round(36.0 * u);
    let y = h - m - row_h + dy;
    icon_sized(pm, m, y + mid(row_h) - mid(ih), rows, dot, 1.0, tint, GLOW);
    text_sized(pm, m + iw + js_round(8.0 * u), y + mid(row_h) - mid(th), &s, dot, 1.0, tint, 1.0, 1);
}

/// Now playing, bottom right, mirroring the battery: a note (green while it
/// plays), the title, a dot, and the artist dimmer, in the battery's dot text.
fn playing(pm: &mut Canvas, face: &Face, w: f32, h: f32, u: f32, dy: f32) {
    let Some((title, artist, on)) = &face.media else { return };
    let dot = js_round(2.0 * u);
    let clip = |s: &str, n: usize| -> String {
        let s = s.trim();
        if s.chars().count() <= n { s.to_string() } else { s.chars().take(n - 1).collect::<String>().trim_end().to_string() + "." }
    };
    let title = clip(title, 24);
    let artist = clip(artist, 20);
    let (iw, ih) = icon_sized_size(art::NOTE, dot, 1.0);
    let th = 8.0 * (dot + 1.0) - 1.0;
    let row_h = ih.max(th);
    let gap = js_round(10.0 * u);
    // Wider than a word space, so title and artist don't run together.
    let sep = js_round(14.0 * u);
    let tw = text_sized_w(&title, dot, 1.0);
    let aw = if artist.is_empty() { 0.0 } else { sep * 2.0 + dot + text_sized_w(&artist, dot, 1.0) };
    let m = js_round(36.0 * u);
    let y = h - m - row_h + dy;
    let mut x = w - m - (iw + gap + tw + aw);
    icon_sized(pm, x, y + mid(row_h) - mid(ih), art::NOTE, dot, 1.0, if *on { GREEN } else { OVERLAY1 }, GLOW);
    x += iw + gap;
    text_sized(pm, x, y + mid(row_h) - mid(th), &title, dot, 1.0, SUBTEXT0, 1.0, 1);
    if !artist.is_empty() {
        let ty = y + mid(row_h) - mid(th);
        // On the text's middle row (of seven).
        crate::ui::draw::dots(pm, &[(x + tw + sep, ty + 3.0 * (dot + 1.0))], dot, OVERLAY0, 0.0, 0);
        text_sized(pm, x + tw + sep * 2.0 + dot, ty, &artist, dot, 1.0, OVERLAY1, 1.0, 1);
    }
}

/// The wallpaper as the lock shows it: covering the screen, blurred hard,
/// a little greyer and darker, under a crust shade. Opaque.
pub fn backdrop(wall: &image::RgbaImage, w: u32, h: u32) -> Option<Pixmap> {
    // Blurred at a quarter of the size: nothing fine survives a 48px blur.
    let (qw, qh) = ((w / 4).max(1), (h / 4).max(1));
    let s = (qw as f32 / wall.width() as f32).max(qh as f32 / wall.height() as f32);
    let (sw, sh) = (((wall.width() as f32 * s).ceil() as u32).max(1), ((wall.height() as f32 * s).ceil() as u32).max(1));
    let small = image::imageops::resize(wall, sw, sh, image::imageops::FilterType::Triangle);
    let mut q = Pixmap::new(qw, qh)?;
    let (ox, oy) = ((sw - qw.min(sw)) / 2, (sh - qh.min(sh)) / 2);
    for y in 0..qh {
        for x in 0..qw {
            let p = small.get_pixel((x + ox).min(sw - 1), (y + oy).min(sh - 1)).0;
            let a = p[3] as f32 / 255.0;
            // saturation -0.15, brightness -0.1
            let (r, g, b) = (p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0);
            let l = 0.299 * r + 0.587 * g + 0.114 * b;
            let f = |c: f32| ((l + (c - l) * 0.85 - 0.1).clamp(0.0, 1.0) * a * 255.0).round() as u8;
            q.pixels_mut()[(y * qw + x) as usize] =
                tiny_skia::PremultipliedColorU8::from_rgba(f(r), f(g), f(b), p[3]).unwrap();
        }
    }
    blur(&mut q, 6.0);
    // Scaled up (bilinear) and shaded in one pass: the shade's alpha only
    // depends on the row (crust at 0.6, 0.4 at 45%, 0.75 at the bottom).
    let mut pm = Pixmap::new(w, h)?;
    let src = q.data();
    let sample = |i: u32, n: u32, out: u32| {
        let f = ((i as f32 + 0.5) * n as f32 / out as f32 - 0.5).clamp(0.0, (n - 1) as f32);
        let i0 = f.floor() as usize;
        (i0, (i0 + 1).min(n as usize - 1), f - i0 as f32)
    };
    let xs: Vec<_> = (0..w).map(|x| sample(x, qw, w)).collect();
    let crust = [CRUST.0 as f32, CRUST.1 as f32, CRUST.2 as f32];
    let out = pm.data_mut();
    for y in 0..h {
        let t = (y as f32 + 0.5) / h as f32;
        let shade = if t < 0.45 { 0.6 - 0.2 * t / 0.45 } else { 0.4 + 0.35 * (t - 0.45) / 0.55 };
        let (y0, y1, fy) = sample(y, qh, h);
        let (r0, r1) = (y0 * qw as usize * 4, y1 * qw as usize * 4);
        let row = &mut out[(y * w) as usize * 4..(y + 1) as usize * w as usize * 4];
        for (px, &(x0, x1, fx)) in row.chunks_exact_mut(4).zip(&xs) {
            for c in 0..3 {
                let at = |r: usize, x: usize| src[r + x * 4 + c] as f32;
                let top = at(r0, x0) + (at(r0, x1) - at(r0, x0)) * fx;
                let bot = at(r1, x0) + (at(r1, x1) - at(r1, x0)) * fx;
                // The wallpaper (premultiplied) over crust, then the shade.
                let a = {
                    let at = |r: usize, x: usize| src[r + x * 4 + 3] as f32;
                    let t = at(r0, x0) + (at(r0, x1) - at(r0, x0)) * fx;
                    let b = at(r1, x0) + (at(r1, x1) - at(r1, x0)) * fx;
                    (t + (b - t) * fy) / 255.0
                };
                let v = top + (bot - top) * fy + crust[c] * (1.0 - a);
                px[c] = (v + (crust[c] - v) * shade).round().clamp(0.0, 255.0) as u8;
            }
            px[3] = 255;
        }
    }
    Some(pm)
}

/// One screen: its canvas, and what it keeps between frames.
pub struct Screen {
    pub pm: Canvas,
    born: Instant,
    base: Option<Pixmap>,
    /// When the backdrop arrived (it fades in from then).
    base_at: Instant,
    layer: Option<Canvas>,
    clock: Option<(String, Canvas, i32)>,
    last: Option<(Geo, String, Option<(i32, bool)>, Option<(String, String, bool)>)>,
    /// The next paint redraws everything.
    pub full: bool,
}

pub type Damage = (i32, i32, i32, i32);

impl Screen {
    pub fn new(w: u32, h: u32, wall: Option<&image::RgbaImage>, born: Instant) -> Option<Screen> {
        Some(Screen {
            pm: Canvas::new(w, h)?,
            born,
            base: wall.and_then(|i| backdrop(i, w, h)),
            base_at: born,
            layer: None,
            clock: None,
            last: None,
            full: true,
        })
    }

    /// The wallpaper arrived after the screen was up.
    pub fn set_wall(&mut self, wall: &image::RgbaImage, now: Instant) {
        self.base = backdrop(wall, self.pm.width(), self.pm.height());
        self.base_at = now;
        self.full = true;
    }

    pub fn animating(&self, face: &Face, now: Instant) -> bool {
        let fading = self.base.is_some() && ms(now.saturating_duration_since(self.base_at)) < 450.0;
        fading || ms(now.saturating_duration_since(self.born)) < 480.0 || face.animating(now)
    }

    /// Draws what changed; returns the rectangle that did.
    pub fn paint(&mut self, face: &Face, now: Instant) -> Damage {
        let (w, h) = (self.pm.width() as f32, self.pm.height() as f32);
        let g = geo(face, h, now);
        let key = (g, face.time.clone() + &face.date, face.battery, face.media.clone());
        let intro = ms(now.saturating_duration_since(self.born)) < 480.0
            || (self.base.is_some() && ms(now.saturating_duration_since(self.base_at)) < 450.0);
        // The GPU draws every frame whole (from cached textures): no bands.
        let gpu = !matches!(self.pm, Canvas::Cpu(_));
        let full = gpu || self.full || intro || face.leaving || self.last.as_ref() != Some(&key);
        let Screen { pm, base, layer, clock: cache, .. } = self;
        let ck = format!("{}|{}|{}|{}", face.time, face.date, g.col_y, w);
        if cache.as_ref().map_or(true, |c| c.0 != ck) {
            let (p, top) = clock(face, w, &g);
            *cache = Some((ck, p, top));
        }
        let (_, clock_pm, clock_top) = cache.as_ref().unwrap();
        let pp = PixmapPaint { quality: FilterQuality::Nearest, ..Default::default() };

        if !full {
            // Only the typed dots and icons move: redraw their band.
            let pad = js_round(28.0 * g.u);
            let y0 = (g.dots_y - pad).floor().max(0.0) as i32;
            let y1 = ((g.row_y + g.row_h + pad).ceil() as i32).min(h as i32);
            let stride = w as usize * 4;
            let (a, b) = (y0 as usize * stride, y1 as usize * stride);
            if let Some(px) = pm.pixmap_mut() {
                match base {
                    Some(bp) => px.data_mut()[a..b].copy_from_slice(&bp.data()[a..b]),
                    None => {
                        let c = [CRUST.0, CRUST.1, CRUST.2, 255];
                        for px in px.data_mut()[a..b].chunks_exact_mut(4) {
                            px.copy_from_slice(&c);
                        }
                    }
                }
            }
            band(pm, face, w, &g, 0.0, now);
            return (0, y0, w as i32, y1 - y0);
        }

        pm.fill(CRUST);
        if let Some(bp) = base {
            let a = out_cubic(progress(self.base_at, now, 450));
            pm.draw_image(0, 0, bp, &PixmapPaint { opacity: a, ..pp }, Transform::identity());
        }
        // Comes in once (fade and rise); fades and swells away when the lock opens.
        let intro_a = out_cubic(progress(self.born, now, 380));
        let rise = 14.0 * g.u * (1.0 - out_cubic(progress(self.born, now, 480)));
        let (leave_a, scale) = match face.leave_at {
            Some(t) => (1.0 - in_cubic(progress(t, now, 180)), 1.0 + 0.03 * in_cubic(progress(t, now, 200))),
            None => (1.0, 1.0),
        };
        let alpha = intro_a * leave_a;
        // Held: clock, date and padlock as the countdown left them, straight
        // on the screen from the very first frame; the rest comes in round them.
        let hold = face.held && face.leave_at.is_none();
        if hold {
            pm.draw_canvas(0, *clock_top, clock_pm, &pp, Transform::identity());
            band(pm, face, w, &g, 0.0, now);
        }
        if alpha > 0.0 {
            let direct = alpha >= 1.0 && scale == 1.0;
            if !direct && layer.as_ref().map(|l| (l.width(), l.height())) != Some((pm.width(), pm.height())) {
                *layer = Canvas::new(pm.width(), pm.height());
            }
            let target: &mut Canvas = if direct { pm } else { layer.as_mut().unwrap() };
            if !direct {
                target.clear();
            }
            if !hold {
                target.draw_canvas(0, *clock_top + rise.round() as i32, clock_pm, &pp, Transform::identity());
                band(target, face, w, &g, rise, now);
            }
            battery(target, face, h, g.u, rise);
            playing(target, face, w, h, g.u, rise);
            if !direct {
                let t = Transform::from_translate(w / 2.0, h / 2.0).pre_scale(scale, scale).pre_translate(-w / 2.0, -h / 2.0);
                let l = layer.as_ref().unwrap();
                let q = if scale == 1.0 { FilterQuality::Nearest } else { FilterQuality::Bilinear };
                pm.draw_canvas(0, 0, l, &PixmapPaint { opacity: alpha, quality: q, ..Default::default() }, t);
            }
        }
        self.full = false;
        self.last = Some(key);
        (0, 0, w as i32, h as i32)
    }
}

/// `--shot lock` / `--shot lock:typed` / `--shot lock:wrong` (a wrong
/// password, 60 ms into its shake).
pub fn shot(what: &str, out: &str) -> i32 {
    let typed = if what == "lock" { 0 } else { 3 };
    let mut face = Face::demo(typed);
    let now = Instant::now();
    if what == "lock:wrong" {
        let at = now.checked_sub(Duration::from_millis(60)).unwrap_or(now);
        face.miss(at);
        face.wrong = true;
        face.retint(at);
    }
    let wall = std::env::var("DOTSHELL_WALL").ok().and_then(|p| image::open(p).ok()).map(|i| i.to_rgba8());
    let Some(mut cv) = Screen::new(1920, 1080, wall.as_ref(), now.checked_sub(Duration::from_secs(5)).unwrap_or(now)) else { return 1 };
    cv.paint(&face, now);
    crate::shot::save(&mut cv.pm, out)
}
