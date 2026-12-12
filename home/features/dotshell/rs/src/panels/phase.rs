// Phase instruments. Points live in the same coordinate system on every page.
// Matching is only done on a page turn, never on a volume or mouse update.
use crate::{
    state::State,
    theme::*,
    ui::{
        draw::{dots, Rgba},
        text::Style,
        Ui,
    },
};
use std::{f32::consts::PI, time::Instant};
use tiny_skia::Pixmap;

pub const GOLD: Rgba = Rgba::hex(0xffe1a0);
pub const LILAC: Rgba = Rgba::hex(0xc4a5f8);
pub const FG: Rgba = Rgba::hex(0xedeaf6);
pub const MUT: Rgba = Rgba::hex(0xb6b0ca);
pub const INK: Rgba = Rgba::hex(0x0d0c16);
pub const DIM: Rgba = Rgba::hex(0x454259);
pub const WIFI: &[&str] = &[
    "...#####...",
    ".##.....##.",
    "#.........#",
    "....###....",
    "..##...##..",
    "...........",
    "....###....",
    ".....#.....",
];
pub const BT: &[&str] = &[
    "...#...", "...##..", "#..#.#.", ".#.#..#", "..##.#.", "...##..", "..##.#.", ".#.#..#",
    "#..#.#.", "...##..", "...#...",
];
pub const SUN: &[&str] = &[
    "....#....",
    ".#.....#.",
    "...###...",
    "..#####..",
    "#.#####.#",
    "..#####..",
    "...###...",
    ".#.....#.",
    "....#....",
];
pub const AUDIO: &[&str] = &[
    "....#...#..",
    "...##....#.",
    "..###..#..#",
    "#####...#.#",
    "#####...#.#",
    "#####...#.#",
    "..###..#..#",
    "...##....#.",
    "....#...#..",
];
pub const MUTE: &[&str] = &[
    "....#......",
    "...##......",
    "..###..#..#",
    "#####...##.",
    "#####...##.",
    "#####..#..#",
    "..###......",
    "...##......",
    "....#......",
];
pub const HEART: &[&str] = &[
    ".##..##.", "#..##..#", "#......#", ".#....#.", "..#..#..", "...##...",
];
pub const MORE: &[&str] = &["#..#..#", "#..#..#"];

pub fn label(ui: &mut Ui, x: f32, y: f32, w: f32, s: &str, size: f32, c: Rgba, b: bool) {
    ui.label(x, y, s, Style::new(size, c).phase(b), Some(w));
}
pub fn right(ui: &mut Ui, x: f32, y: f32, s: &str, c: Rgba) {
    let st = Style::new(14., c).phase(false);
    let w = ui.measure(s, st, None).0;
    ui.label(x - w, y, s, st, None);
}
pub fn icon(ui: &mut Ui, x: f32, y: f32, rows: &[&str], pitch: f32, c: Rgba, glow: f32) {
    let d = pitch * 0.78;
    let (w, h) = crate::ui::dots::icon_sized_size(rows, d, pitch - d);
    ui.paint(|pm, _| {
        crate::ui::dots::icon_sized(pm, x - w / 2., y - h / 2., rows, d, pitch - d, c, glow)
    });
}
pub fn mix(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let q = t.clamp(0., 1.);
    let l = |v: u8, w: u8| (v as f32 + (w as f32 - v as f32) * q) as u8;
    Rgba(l(a.0, b.0), l(a.1, b.1), l(a.2, b.2), a.3 + (b.3 - a.3) * q)
}
#[derive(Clone, Copy, Debug)]
pub struct Dot {
    pub x: f32,
    pub y: f32,
    pub r: f32,
    pub c: Rgba,
}
pub fn pt(x: f32, y: f32, r: f32, c: Rgba) -> Dot {
    Dot { x, y, r, c }
}
impl Dot {
    fn between(self, b: Self, t: f32) -> Self {
        let l = |x, y| x + (y - x) * t;
        pt(
            l(self.x, b.x),
            l(self.y, b.y),
            l(self.r, b.r) * (1. - 0.17 * (PI * t).sin()),
            mix(self.c, b.c, t),
        )
    }
}
// Small analytical disks for the moving point mesh. No per-point paths,
// blur allocations or GPU context. Pixels are premultiplied RGBA.
pub fn draw(pm: &mut Pixmap, x: f32, y: f32, cloud: &[Dot]) {
    let w = pm.width() as i32;
    let h = pm.height() as i32;
    let pixels = pm.data_mut();
    for p in cloud {
        if p.r < 0.1 {
            continue;
        }
        let cx = x + p.x;
        let cy = y + p.y;
        let r = p.r + 0.5;
        let col = [p.c.0, p.c.1, p.c.2, 255];
        for iy in ((cy - r) as i32).max(0)..=((cy + r) as i32).min(h - 1) {
            let dy = (iy as f32 + 0.5 - cy).powi(2);
            for ix in ((cx - r) as i32).max(0)..=((cx + r) as i32).min(w - 1) {
                let d = (ix as f32 + 0.5 - cx).powi(2) + dy;
                if d >= r * r {
                    continue;
                }
                let a = ((r - d.sqrt()).min(1.) * p.c.3 * 255.) as u32;
                let i = ((iy * w + ix) * 4) as usize;
                for j in 0..4 {
                    pixels[i + j] =
                        ((col[j] as u32 * a + pixels[i + j] as u32 * (255 - a) + 127) / 255) as u8
                }
            }
        }
    }
}
pub fn rim(pm: &mut Pixmap, x: f32, y: f32, v: f32) {
    let mut marks = Vec::new();
    for i in 0..=100 {
        let a = (i as f32 / 50. - 1.) * 2.4;
        let c = if i as f32 <= v * 100. { GOLD } else { SUBTEXT0 };
        let n = if i % 10 == 0 {
            7
        } else if i % 5 == 0 {
            4
        } else {
            2
        };
        for j in 0..n {
            let r = 151. - j as f32 * 1.9;
            marks.push(pt(
                190. + a.sin() * r,
                172. - a.cos() * r,
                if n == 7 { 1.13 } else { 0.88 },
                c.a(if n == 7 { 0.96 } else { 0.6 }),
            ));
        }
    }
    draw(pm, x, y, &marks);
    let a = (2. * v - 1.) * 2.4;
    let p = (x + 190. + a.sin() * 145., y + 172. - a.cos() * 145.);
    dots(pm, &[(p.0 - 8., p.1 - 8.)], 16., INK, 0., 0);
    dots(pm, &[(p.0 - 5.5, p.1 - 5.5)], 11., GOLD, 4., 1);
}
pub fn level(s: &State, mode: &str) -> f32 {
    (if mode == "Light" {
        s.bar.brightness
    } else if s.bar.muted {
        0.
    } else {
        s.bar.volume
    })
    .clamp(0., 1.)
}
pub fn moon(v: f32) -> Vec<Dot> {
    let z = v * 2. - 1.;
    let tilt = (1. - z * z).max(0.).sqrt();
    let mut a = Vec::with_capacity(1800);
    for j in -25i32..=25 {
        for i in -23..=23 {
            let x = (i as f32 + (j % 2) as f32 * 0.5) / 22.;
            let y = j as f32 / 24.9;
            let r = x * x + y * y;
            if r > 1. {
                continue;
            }
            let h = (1. - r).sqrt();
            let light = (x * 0.956 - y * 0.293) * tilt + h * z;
            let t = (light * 10. + 0.49).clamp(0., 1.);
            let noise = ((8. * x + (7. * y).cos()).sin() * (9. * y).cos()
                + 0.5 * (19. * x - 2. * h).sin() * (17. * y + 3. * x).cos())
                * 0.14
                + ((i * 263 + j * 541 + i * j * 131) % 31) as f32 * 0.006;
            let shade = (0.08 + 0.43 * h + 0.43 * noise + 0.38 * (1. - h).powi(4)).clamp(0., 1.);
            let tone = (0.32 + light * 0.78 + noise).clamp(0., 1.);
            let c = mix(
                mix(Rgba::hex(0x2d2647), Rgba::hex(0x7b66b3), shade),
                mix(Rgba::hex(0xe8b06f), Rgba::hex(0xfff0ca), tone),
                t,
            );
            a.push(pt(
                190. + x * 120.,
                172. + y * 120.,
                (1.1 + 0.74 * shade) * (1. - t) + (1.8 + 0.62 * tone) * t,
                c,
            ))
        }
    }
    a
}
pub fn wave(v: f32) -> Vec<Dot> {
    let mut a = Vec::with_capacity(1450);
    for j in 0..29 {
        let d = j as f32 / 14. - 1.;
        for i in -24..=24 {
            let t = i as f32 / 24.;
            let u = t * PI;
            let shift = v * 1.9;
            let amp = v.sqrt() * (u / 2.).cos().max(0.).powf(1.25);
            let f = (1.73 * u - 2.5 * d + shift + 0.86).sin() * 0.76
                + (3.2 * u + 1.9 * d + shift).cos() * 0.37
                + (4.4 * u - 0.7 * d).sin() * 0.16;
            let hue = ((f * 0.68 + 0.48) * amp + 0.1 + d * 0.13).clamp(0., 1.);
            let c = if hue > 0.59 {
                mix(LILAC, GOLD, (hue - 0.59) * 2.85)
            } else {
                mix(Rgba::hex(0x302654), LILAC, hue * 1.4)
            };
            a.push(pt(
                190. + t * (111. + 10. * d) + d * 3.,
                172. + d * (2. + 39. * (v * 5.).min(1.)) - amp * 73. * f,
                1.43 + 0.6 * hue,
                c,
            ));
        }
    }
    a
}
pub fn radio(n: usize, active: &[bool], bt: bool) -> Vec<Dot> {
    let mut out = vec![pt(29., 192., 5., GOLD)];
    for k in 0..9 {
        let r = 15. + 13. * k as f32;
        for i in 0..=5 + k * 3 {
            let t = (i as f32 / (5 + k * 3) as f32 - 0.5) * 2.5;
            out.push(pt(
                29. + r * t.cos(),
                192. + r * t.sin(),
                1.5,
                if k % 2 == 0 { DIM } else { Rgba::hex(0x352d48) },
            ))
        }
    }
    for i in 0..n {
        let angle = [-1.02f32, -0.38, 0.36, 1.04][i];
        let r = if bt {
            [78., 103., 65., 90.]
        } else {
            [53., 65., 90., 103.]
        }[i];
        let x = 29. + angle.cos() * r;
        let y = 192. + angle.sin() * r;
        let target = 90. + 68. * i as f32;
        let c = if active[i] { GOLD } else { LILAC };
        for k in 1..30 {
            let u = x + (155. - x) * k as f32 / 30.;
            let delta = (u - x).min((target - y).abs());
            out.push(pt(u, y + (target - y).signum() * delta, 0.84, c.a(0.58)));
        }
        out.push(pt(x, y, 7.5, INK));
        out.push(pt(x, y, if active[i] { 5.8 } else { 4. }, c));
    }
    out
}
pub fn charge(v: f32) -> Vec<Dot> {
    (0..100)
        .map(|i| {
            let j = i / 5;
            let c = if (i as f32) < (v * 100.).round() {
                mix(LILAC, GOLD, j as f32 / 16.)
            } else {
                DIM
            };
            pt(218. + (i % 5) as f32 * 26., 301. - j as f32 * 12., 4.5, c)
        })
        .collect()
}
/// The lit area of the heart tracks the share of the daily step goal.
pub fn heart(progress: f32) -> Vec<Dot> {
    let mut points = vec![];
    for row in -19..=20 {
        for col in -20..=20 {
            let x = col as f32 / 16.;
            let y = row as f32 / 16.;
            if (x * x + y * y - 1.).powi(3) <= x * x * y.powi(3) {
                points.push(pt(
                    190. + col as f32 * 5.85,
                    178. - row as f32 * 5.55,
                    2.2,
                    DIM,
                ));
            }
        }
    }
    let lit = (progress.clamp(0., 1.) * points.len() as f32).round() as usize;
    for dot in &mut points[..lit] {
        dot.c = mix(GOLD, LILAC, (dot.y - 76.) / 185.);
    }
    points
}

pub fn cpu(st: &State, pick: Option<usize>) -> Vec<Dot> {
    let mut a = vec![];
    let n = st.bar.cores.len().clamp(1, 32);
    let pitch = 332. / n as f32;
    for i in 0..n {
        let load = st
            .machine
            .threads
            .get(i)
            .copied()
            .unwrap_or_else(|| st.bar.cores.get(i).copied().unwrap_or(0) as f32 / 5.);
        let count = (load * 23.).ceil() as i32;
        for j in 0..23 {
            let lit = j < count;
            let c = if !lit {
                Rgba::hex(0x302a42)
            } else if j + 1 == count {
                GOLD
            } else if pick == Some(i) {
                FG
            } else {
                mix(Rgba::hex(0x8369d0), LILAC, j as f32 / 13.)
            };
            for k in [-1., 1.] {
                a.push(pt(
                    24. + pitch * (i as f32 + 0.5) + k * 4f32.min(pitch * 0.22),
                    266. - j as f32 * 8.5,
                    if lit { 3.3f32.min(pitch * 0.2) } else { 1.75 },
                    c,
                ))
            }
        }
    }
    a
}

#[derive(Default)]
pub struct Motion {
    current: Vec<Dot>,
    start: Vec<Dot>,
    end: Vec<Dot>,
    since: Option<Instant>,
    key: String,
}
fn match_points(a: &mut [Dot], b: &mut [Dot], vertical: bool) {
    if a.len() < 2 {
        return;
    }
    let m = a.len() / 2;
    let cmp = |l: &Dot, r: &Dot| {
        if vertical {
            l.y.total_cmp(&r.y)
        } else {
            l.x.total_cmp(&r.x)
        }
    };
    a.select_nth_unstable_by(m, cmp);
    b.select_nth_unstable_by(m, cmp);
    match_points(&mut a[..m], &mut b[..m], !vertical);
    match_points(&mut a[m + 1..], &mut b[m + 1..], !vertical);
}
fn pad(v: &[Dot], n: usize) -> Vec<Dot> {
    (0..n)
        .map(|i| {
            if v.is_empty() {
                return pt(190., 190., 0., LILAC);
            }
            let k = i * v.len() / n;
            let mut p = v[k];
            if i > 0 && (i - 1) * v.len() / n == k {
                p.r = 0.
            }
            p
        })
        .collect()
}
impl Motion {
    pub fn active(&self) -> bool {
        self.since.is_some()
    }
    pub fn frame(&mut self, now: Instant, key: &str, next: Vec<Dot>) -> (&[Dot], f32) {
        if self.key != key {
            if !self.key.is_empty() {
                self.current.retain(|p| p.r > 0.15);
                let n = self.current.len().max(next.len());
                self.start = pad(&self.current, n);
                self.end = pad(&next, n);
                match_points(&mut self.start, &mut self.end, false);
                self.since = Some(now);
            }
            self.key = key.into();
        }
        if let Some(start) = self.since {
            let t = now.saturating_duration_since(start).as_secs_f32() / 0.32;
            if t < 1. {
                self.current.clear();
                let count = self.start.len().max(1) as f32;
                for (i, (a, b)) in self.start.iter().zip(&self.end).enumerate() {
                    let f = (1.1 * t - 0.1 * i as f32 / count).clamp(0., 1.);
                    self.current.push(a.between(*b, f * f * (3. - 2. * f)));
                }
                return (&self.current, ((t - 0.36) / 0.58).clamp(0., 1.));
            }
            self.since = None;
        }
        self.current = next;
        (&self.current, 1.)
    }
    pub fn settle(&mut self) {
        self.since = None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn turn_can_reverse_before_it_settles() {
        let now = Instant::now();
        let ms = |n| now + std::time::Duration::from_millis(n);
        let mut m = Motion::default();
        m.frame(now, "Light", moon(0.8));
        m.frame(now, "Sound", wave(0.4));
        let before = m.frame(ms(120), "Sound", wave(0.4)).0.to_vec();
        let (after, fade) = m.frame(ms(120), "Power", charge(0.58));
        assert_eq!(fade, 0.);
        for d in before.iter().filter(|d| d.r > 0.15).step_by(25) {
            assert!(after.iter().any(|p| p.x == d.x && p.y == d.y && p.r == d.r));
        }
        let (end, fade) = m.frame(ms(450), "Power", charge(0.58));
        assert_eq!(end.len(), 100);
        assert_eq!(fade, 1.);
        assert!(!m.active());
    }
}
