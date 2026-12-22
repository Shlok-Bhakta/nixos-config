// Phase instruments. Points live in the same coordinate system on every page.
// Matching is only done on a page turn, never on a volume or mouse update.
use crate::{
    state::State,
    theme::*,
    ui::{
        draw::Rgba,
        text::Style,
        Ui,
    },
};
use crate::gfx::Canvas;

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
// Small analytical disks for the moving point mesh. No per-point paths,
// blur allocations or GPU context. Pixels are premultiplied RGBA.
pub fn draw(cv: &mut Canvas, x: f32, y: f32, cloud: &[Dot]) {
    let pm = match cv {
        Canvas::Cpu(pm) => pm,
        #[cfg(feature = "gpu")]
        Canvas::Gpu(l) => {
            let d: Vec<_> = cloud.iter().filter(|p| p.r >= 0.1).map(|p| (x + p.x, y + p.y, p.r, p.c)).collect();
            if !d.is_empty() {
                l.push(crate::gfx::list::Cmd::Disks(d.into()));
            }
            return;
        }
    };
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
/// The dial around the matrix: a tick per percent, lit to the value, and
/// the knob. `show` (0-1) sweeps the ticks in from 0, where the knob comes
/// and goes; `breath` is the glow.
pub fn rim(pm: &mut Canvas, cx: f32, cy: f32, rad: f32, v: f32, show: f32, breath: f32) {
    let mut marks = Vec::new();
    for i in 0..=100 {
        if i as f32 > show * 100. + 0.5 {
            break;
        }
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
            let r = rad - j as f32 * 1.9;
            marks.push(pt(
                cx + a.sin() * r,
                cy - a.cos() * r,
                if n == 7 { 1.13 } else { 0.88 },
                c.a(if n == 7 { 0.96 } else { 0.6 }),
            ));
        }
    }
    draw(pm, 0., 0., &marks);
    let a = (2. * v.min(show) - 1.) * 2.4;
    let p = (cx + a.sin() * (rad - 6.), cy - a.cos() * (rad - 6.));
    let k = (show / 0.15).min(1.);
    crate::ui::draw::halo(pm, p.0, p.1, GOLD, 0.75 * breath * k, 6.5);
    draw(pm, 0., 0., &[pt(p.0, p.1, 8. * k, INK), pt(p.0, p.1, 5.5 * k, GOLD)]);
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
