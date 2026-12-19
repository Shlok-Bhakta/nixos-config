// What changed between two frames of one surface, from their command lists
// alone: every command (every dot, glyph, halo...) is hashed, in order, into
// each 32 px tile its reach touches. A tile's pixels are a function of the
// commands that touch it, in order, so a tile whose hash is the same as last
// frame's shows the same pixels. The tiles that differ, merged into
// rectangles, are what the compositor is told changed: it recomposites (and
// re-blurs under) only those, instead of the whole panel every frame.
//
// Reaches are generous (antialiased fringes, halos, filtering): a tile
// wrongly marked costs a little compositing, a tile wrongly unmarked would
// show a stale picture, so they err wide.
use super::list::{Cmd, ListData, Quick};
use std::hash::{Hash, Hasher};

const T: i32 = 32;

#[derive(Default)]
pub struct Damage {
    size: (u32, u32),
    last: Vec<u64>,
    cur: Vec<u64>,
}

struct Grid<'a> {
    tiles: &'a mut [u64],
    tw: i32,
    th: i32,
    w: i32,
    h: i32,
}

impl Grid<'_> {
    /// Mixes `v` into every tile that [x0, x1) x [y0, y1) touches.
    fn add(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, v: u64) {
        let x0 = (x0.floor() as i32 - 1).max(0);
        let y0 = (y0.floor() as i32 - 1).max(0);
        let x1 = (x1.ceil() as i32 + 1).min(self.w);
        let y1 = (y1.ceil() as i32 + 1).min(self.h);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        for ty in y0 / T..=((y1 - 1) / T).min(self.th - 1) {
            for tx in x0 / T..=((x1 - 1) / T).min(self.tw - 1) {
                let t = &mut self.tiles[(ty * self.tw + tx) as usize];
                *t = (t.rotate_left(5) ^ v).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
            }
        }
    }
}

fn h(v: impl Hash) -> u64 {
    let mut s = Quick::default();
    v.hash(&mut s);
    s.finish()
}

fn hf(v: &[f32]) -> u64 {
    let mut s = Quick::default();
    for f in v {
        s.write_u32(f.to_bits());
    }
    s.finish()
}

fn hc(c: crate::ui::draw::Rgba) -> u64 {
    h((c.0, c.1, c.2, c.3.to_bits()))
}

/// tiny-skia's draw_pixmap geometry: the source rect at (x, y), then `t`.
fn placed(t: &[f32; 6], x: f32, y: f32, w: f32, hh: f32) -> [f32; 4] {
    let map = |px: f32, py: f32| (t[0] * px + t[2] * py + t[4], t[1] * px + t[3] * py + t[5]);
    let pts = [map(x, y), map(x + w, y), map(x, y + hh), map(x + w, y + hh)];
    let (mut a, mut b) = ([f32::MAX; 2], [f32::MIN; 2]);
    for (px, py) in pts {
        a = [a[0].min(px), a[1].min(py)];
        b = [b[0].max(px), b[1].max(py)];
    }
    [a[0], a[1], b[0], b[1]]
}

impl Damage {
    /// Notes this frame; returns the rectangles (x, y, w, h) that changed since
    /// the last one, or None when everything should count as changed (the
    /// first frame, a new size).
    pub fn update(&mut self, l: &ListData) -> Option<Vec<[i32; 4]>> {
        let (w, hh) = (l.w as i32, l.h as i32);
        let (tw, th) = ((w + T - 1) / T, (hh + T - 1) / T);
        self.cur.clear();
        self.cur.resize((tw * th) as usize, 0x2545_f491_4f6c_dd1d);
        let mut g = Grid { tiles: &mut self.cur, tw, th, w, h: hh };
        for (k, c) in l.cmds.iter().enumerate() {
            let tag = h((k, std::mem::discriminant(c)));
            match c {
                Cmd::Fill(c) => g.add(0.0, 0.0, w as f32, hh as f32, tag ^ hc(*c)),
                Cmd::Rect(r, c) => g.add(r[0] as f32, r[1] as f32, (r[0] + r[2]) as f32, (r[1] + r[3]) as f32, tag ^ h(r) ^ hc(*c)),
                Cmd::RRect(r, c) | Cmd::Border(r, c) => g.add(r[0] - 2.0, r[1] - 2.0, r[0] + r[2] + 2.0, r[1] + r[3] + 2.0, tag ^ hf(r) ^ hc(*c)),
                Cmd::Mask(m, c) => g.add(m.x as f32, m.y as f32, (m.x + m.w as i32) as f32, (m.y + m.h as i32) as f32, tag ^ h((m.key, m.x, m.y)) ^ hc(*c)),
                Cmd::Dots(cells, s, c) => {
                    let base = tag ^ hf(&[*s]) ^ hc(*c);
                    for &(x, y) in cells.iter() {
                        g.add(x - 1.0, y - 1.0, x + s + 1.0, y + s + 1.0, base ^ hf(&[x, y]));
                    }
                }
                Cmd::Bloom { src, ox, oy, sigma, k } => {
                    let (bw, bh) = (src.w.min(1024) as f32, src.h as f32);
                    let v = tag ^ super::list::digest(src) ^ hf(&[*sigma, *k]) ^ h((ox, oy));
                    g.add(*ox as f32, *oy as f32, *ox as f32 + bw, *oy as f32 + bh, v);
                }
                Cmd::Halo { x, y, c, k, sigma } => {
                    let r = (sigma * 2.6).ceil() + 1.0;
                    g.add(x - r, y - r, x + r, y + r, tag ^ hf(&[*x, *y, *k, *sigma]) ^ hc(*c));
                }
                Cmd::Disks(d) => {
                    for &(x, y, r, c) in d.iter() {
                        g.add(x - r - 1.0, y - r - 1.0, x + r + 1.0, y + r + 1.0, tag ^ hf(&[x, y, r]) ^ hc(c));
                    }
                }
                Cmd::Layer { src, x, y, t, opacity, smooth, clip } => {
                    let mut r = placed(t, *x as f32, *y as f32, src.w as f32, src.h as f32);
                    if let Some(c) = clip {
                        r = [r[0].max(c[0] as f32), r[1].max(c[1] as f32), r[2].min(c[2] as f32), r[3].min(c[3] as f32)];
                    }
                    g.add(r[0] - 1.0, r[1] - 1.0, r[2] + 1.0, r[3] + 1.0, tag ^ h((src.id, src.gen, x, y, smooth, clip)) ^ hf(t) ^ hf(&[*opacity]));
                }
                Cmd::Image { img, x, y, t, opacity, smooth, clip } => {
                    let r = placed(t, *x as f32, *y as f32, img.w as f32, img.h as f32);
                    let v = tag ^ h((img.key, x, y, smooth)) ^ hf(t) ^ hf(&[*opacity]) ^ clip.map_or(0, |c| hf(&c));
                    g.add(r[0] - 1.0, r[1] - 1.0, r[2] + 1.0, r[3] + 1.0, v);
                }
                Cmd::Rows { src, x, rows } => {
                    let base = tag ^ h((src.id, src.gen, x));
                    for &(sr, dr, a) in rows.iter() {
                        g.add(*x as f32, dr as f32, (*x + src.w as i32) as f32, (dr + 1) as f32, base ^ h((sr, dr, a.to_bits())));
                    }
                }
                Cmd::Glyphs(gs) => {
                    for gl in gs.iter() {
                        g.add(gl.x as f32, gl.y as f32, (gl.x + gl.w as i32) as f32, (gl.y + gl.h as i32) as f32, tag ^ h((gl.key, gl.x, gl.y, gl.color)));
                    }
                }
            }
        }
        std::mem::swap(&mut self.cur, &mut self.last);
        let fresh = self.size != (l.w, l.h);
        self.size = (l.w, l.h);
        if fresh {
            return None;
        }
        // Changed tiles, as runs along each row, then runs stacked when they
        // line up with the run above.
        let mut rects: Vec<[i32; 4]> = vec![];
        let mut above: Vec<usize> = vec![];
        for ty in 0..th {
            let mut row = vec![];
            let mut tx = 0;
            while tx < tw {
                let i = (ty * tw + tx) as usize;
                if self.cur[i] == self.last[i] {
                    tx += 1;
                    continue;
                }
                let x0 = tx;
                while tx < tw && self.cur[(ty * tw + tx) as usize] != self.last[(ty * tw + tx) as usize] {
                    tx += 1;
                }
                let (x, y, rw) = (x0 * T, ty * T, ((tx * T).min(w)) - x0 * T);
                let rh = ((ty + 1) * T).min(hh) - y;
                match above.iter().find(|&&a| rects[a][0] == x && rects[a][2] == rw && rects[a][1] + rects[a][3] == y) {
                    Some(&a) => {
                        rects[a][3] += rh;
                        row.push(a);
                    }
                    None => {
                        rects.push([x, y, rw, rh]);
                        row.push(rects.len() - 1);
                    }
                }
            }
            above = row;
        }
        if rects.len() > 24 {
            // Many scattered bits: one box round them.
            let (mut a, mut b) = ([i32::MAX; 2], [i32::MIN; 2]);
            for r in &rects {
                a = [a[0].min(r[0]), a[1].min(r[1])];
                b = [b[0].max(r[0] + r[2]), b[1].max(r[1] + r[3])];
            }
            rects = vec![[a[0], a[1], b[0] - a[0], b[1] - a[1]]];
        }
        Some(rects)
    }

    /// Forgets the last frame: the next update says everything changed.
    pub fn reset(&mut self) {
        self.size = (0, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::Damage;
    use crate::gfx::list::{Cmd, List};
    use crate::ui::draw::Rgba;

    fn frame(x: i32) -> List {
        let mut l = List::new(200, 100);
        l.push(Cmd::Fill(Rgba(10, 10, 10, 1.0)));
        l.push(Cmd::Rect([x, 40, 10, 10], Rgba(200, 0, 0, 1.0)));
        l
    }

    #[test]
    fn what_changed() {
        let mut d = Damage::default();
        assert_eq!(d.update(&frame(5).d), None);
        assert_eq!(d.update(&frame(5).d), Some(vec![]));
        // Moved from the first column of tiles to the fifth: both, nothing else.
        assert_eq!(d.update(&frame(140).d), Some(vec![[0, 32, 32, 32], [128, 32, 32, 32]]));
        d.reset();
        assert_eq!(d.update(&frame(140).d), None);
    }
}
