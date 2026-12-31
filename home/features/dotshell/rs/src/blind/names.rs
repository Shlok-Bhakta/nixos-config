// The names under a day's marks. One rule for every day: in the order of
// time, each name begins where its mark does; those that would touch share a
// label ("Dentist, Lunch with Sam, Standup"); and what still does not fit is
// counted ("+1"). So no plan is ever there without a word of it.
use super::paint::Pen;
use crate::ui::draw::Rgba;

/// One name to be placed: where its mark begins, and when it is (minutes).
#[derive(Clone, Debug)]
pub struct Name {
    pub s: String,
    pub c: Rgba,
    pub x: f32,
    pub from: i32,
    pub to: i32,
    /// On all day: it stands for itself, and is joined only if it must be.
    pub all: bool,
}

/// Some of them as they are written.
#[derive(Clone, Debug)]
pub struct Label {
    pub x: f32,
    pub w: f32,
    pub lines: Vec<Vec<(String, Rgba)>>,
    /// How many of its plans it only counts, at the end of its last line.
    pub more: usize,
}

/// Clear of the next label by so much.
pub const GAP: f32 = 14.0;
/// Cut short, a name keeps at least this much.
const LEAST: f32 = 110.0;
/// Between a label and its count.
const COUNT: f32 = 7.0;

struct Fit {
    lines: Vec<Vec<usize>>,
    left: usize,
    w: f32,
}

/// The names of one label in as many lines, `room` wide: as many as go in.
/// None if not even the first does.
fn fit(pen: &mut Pen, m: &[Name], size: f32, lines: usize, room: f32) -> Option<Fit> {
    let space = pen.space(size);
    let mut out: Option<Fit> = None;
    for n in 1..=m.len() {
        let left = m.len() - n;
        let count = if left > 0 { COUNT + pen.w(&format!("+{left}"), size, true) } else { 0.0 };
        let (mut rows, mut ws) = (vec![vec![]], vec![0.0f32]);
        let mut ok = true;
        for i in 0..n {
            let w = pen.w(&said(m, i, n), size, false);
            let tail = if i + 1 == n { count } else { 0.0 };
            let k = rows.len() - 1;
            let at = if rows[k].is_empty() { 0.0 } else { ws[k] + space };
            if at + w + tail <= room {
                rows[k].push(i);
                ws[k] = at + w;
            } else if !rows[k].is_empty() && rows.len() < lines && w + tail <= room {
                rows.push(vec![i]);
                ws.push(w);
            } else {
                ok = false;
                break;
            }
        }
        if ok {
            *ws.last_mut().unwrap() += count;
            out = Some(Fit { lines: rows, left, w: ws.iter().fold(0.0, |a, w| a.max(*w)) });
        }
    }
    out
}

type Lines = Vec<Vec<(String, Rgba)>>;

/// As `fit`, but where a name is too long for a line it is cut short, and the
/// next has the line below: what is written, how many are only counted, and
/// how wide it all is.
fn cram(pen: &mut Pen, m: &[Name], size: f32, lines: usize, room: f32) -> (Lines, usize, f32) {
    let (mut out, mut used, mut w): (Lines, usize, f32) = (vec![], 0, 0.0);
    if let Some(f) = fit(pen, m, size, lines, room) {
        let n = m.len() - f.left;
        out = f.lines.iter().map(|l| l.iter().map(|&i| (said(m, i, n), m[i].c)).collect()).collect();
        if f.left == 0 || out.len() == lines {
            return (out, f.left, f.w);
        }
        (used, w) = (n, f.w);
    } else if lines == 1 || m.len() == 1 {
        let left = m.len() - 1;
        let count = if left > 0 { COUNT + pen.w(&format!("+{left}"), size, true) } else { 0.0 };
        let s = pen.cut(&m[0].s, size, room - count);
        let w = pen.w(&s, size, false) + count;
        return (vec![vec![(s, m[0].c)]], left, w);
    }
    if used == 0 {
        let s = pen.cut(&m[0].s, size, room);
        (used, w) = (1, pen.w(&s, size, false));
        out.push(vec![(s, m[0].c)]);
    }
    let (more, left, w2) = cram(pen, &m[used..], size, lines - out.len(), room);
    out.extend(more);
    (out, left, w.max(w2))
}

/// The same, but if some would only be counted: rather more of them by their
/// first words than a few in full.
fn pack(pen: &mut Pen, m: &[Name], size: f32, lines: usize, room: f32) -> (Lines, usize, f32) {
    let full = cram(pen, m, size, lines, room);
    if full.1 == 0 {
        return full;
    }
    let short: Vec<Name> = m.iter().map(|n| Name { s: brief(pen, &n.s, size), ..n.clone() }).collect();
    let brief = cram(pen, &short, size, lines, room);
    if brief.1 < full.1 { brief } else { full }
}

/// A name by its first words, if it is long.
fn brief(pen: &mut Pen, s: &str, size: f32) -> String {
    let room = 10.0 * size;
    if pen.w(s, size, false) <= room {
        return s.to_string();
    }
    let mut ends: Vec<usize> = s.match_indices(' ').map(|m| m.0).collect();
    while let Some(e) = ends.pop() {
        let t = format!("{}…", s[..e].trim_end_matches([' ', ',', '-', ':', '(']));
        if pen.w(&t, size, false) <= room {
            return t;
        }
    }
    pen.cut(s, size, room)
}

/// Name i of the first n, with the comma it has if another follows.
fn said(m: &[Name], i: usize, n: usize) -> String {
    if i + 1 < n && !m[i].s.ends_with('…') { format!("{},", m[i].s) } else { m[i].s.clone() }
}

/// Where all of them go (`names` in the order of time), in at most `lines`
/// lines each, none left of `x0` or past `end`.
pub fn lay(pen: &mut Pen, names: Vec<Name>, size: f32, lines: usize, (x0, end): (f32, f32)) -> Vec<Label> {
    let mut q: Vec<(f32, Vec<Name>)> = vec![];
    for n in names {
        match q.last_mut() {
            // (Marks at one place, or all that is on all day.)
            Some(g) if g.0 == n.x && g.1[0].all == n.all => g.1.push(n),
            _ => q.push((n.x, vec![n])),
        }
    }
    let mut i = 0;
    while i + 1 < q.len() {
        let room = q[i + 1].0 - GAP - q[i].0;
        let near = !q[i].1[0].all && q[i + 1].1[0].from - q[i].1.iter().map(|n| n.to).max().unwrap_or(0) < 60;
        let join = match fit(pen, &q[i].1, size, lines, room) {
            Some(f) => f.left > 0 && near,
            // (Alone and with some room, it is cut rather than joined.)
            None => near || room < LEAST,
        };
        if join {
            let next = q.remove(i + 1);
            q[i].1.extend(next.1);
        } else {
            i += 1;
        }
    }
    let mut out: Vec<Label> = vec![];
    let mut i = 0;
    while i < q.len() {
        let limit = q.get(i + 1).map_or(end, |n| n.0 - GAP);
        let from = out.last().map_or(x0, |l: &Label| l.x + l.w + GAP);
        let (x, m) = (q[i].0, &q[i].1);
        let tight = |pen: &mut Pen, x: f32| fit(pen, m, size, lines, limit - x).is_none_or(|f| f.left > 0);
        // It may begin a little before its mark if that is all it needs; the
        // last of a day as much as it takes to be read.
        let least = if i + 1 == q.len() { limit - 2.0 * LEAST } else { x - 48.0 }.max(from).min(x);
        let x = if tight(pen, x) {
            let to = (1..).map(|k| x - 8.0 * k as f32).take_while(|to| *to >= least).find(|to| !tight(pen, *to));
            to.unwrap_or(if i + 1 == q.len() { least } else { x })
        } else {
            x
        };
        // Too little even for the beginning of a name: with the ones before.
        if i > 0 && limit - x < LEAST / 2.0 && tight(pen, x) {
            let last = q.remove(i);
            q[i - 1].1.extend(last.1);
            out.pop();
            i -= 1;
            continue;
        }
        let (lines, more, w) = pack(pen, m, size, lines, limit - x);
        out.push(Label { x, w, lines, more });
        i += 1;
    }
    out
}

/// Written, the first line on `base`, each `step` lower.
pub fn write(pen: &mut Pen, l: &Label, base: f32, step: f32, size: f32, count: Rgba) {
    let space = pen.space(size);
    let mut at = l.x;
    for (k, line) in l.lines.iter().enumerate() {
        at = l.x;
        for (i, (s, c)) in line.iter().enumerate() {
            at += if i > 0 { space } else { 0.0 };
            at += pen.put(at, base + k as f32 * step, s, size, *c, false);
        }
    }
    if l.more > 0 {
        pen.put(at + COUNT, base + (l.lines.len() - 1) as f32 * step, &format!("+{}", l.more), size, count, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::TEXT;
    use crate::ui::text::Text;

    fn names(v: &[(i32, i32, &str)]) -> Vec<Name> {
        v.iter().map(|&(from, to, s)| Name { s: s.into(), c: TEXT, x: 232.0 + (from - 300) as f32 * 0.8, from, to, all: false }).collect()
    }
    fn words(l: &Label) -> String {
        l.lines.iter().map(|l| l.iter().map(|w| w.0.as_str()).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join(" / ")
    }

    #[test]
    fn back_to_back_they_share_a_label() {
        let mut t = Text::default();
        let mut pen = Pen::dry(&mut t);
        let l = lay(&mut pen, names(&[(600, 660, "Dentist"), (660, 720, "Lunch with Sam"), (720, 780, "Standup"), (1020, 1080, "Gym")]), 16.0, 1, (232.0, 1388.0));
        assert_eq!(l.iter().map(words).collect::<Vec<_>>(), ["Dentist, Lunch with Sam, Standup", "Gym"]);
        assert_eq!((l[0].x, l[1].x), (472.0, 808.0));
        // With room of its own each stands under its own.
        let l = lay(&mut pen, names(&[(600, 660, "Gym"), (720, 780, "Vet")]), 16.0, 1, (232.0, 1388.0));
        assert_eq!(l.len(), 2);
        // Two lines where there are two.
        let l = lay(&mut pen, names(&[(810, 870, "Senior design"), (840, 960, "OS study group"), (990, 1020, "Haircut")]), 17.0, 2, (232.0, 1388.0));
        assert_eq!(words(&l[0]), "Senior design, / OS study group");
        // The first too long for its line leaves the second its own.
        let l = lay(&mut pen, names(&[(480, 555, "CSCE 312 Computer Organization"), (570, 620, "MATH 304"), (740, 800, "Vet")]), 17.0, 2, (232.0, 1388.0));
        assert!(l[0].lines.len() == 2 && l[0].more == 0 && l[0].lines[0][0].0.ends_with('…') && l[0].x == 376.0 && l[1].x == 584.0, "{l:?}");
    }

    #[test]
    fn every_plan_is_named_or_counted() {
        let mut t = Text::default();
        let mut pen = Pen::dry(&mut t);
        let mut seed = 7u32;
        let mut dice = |n: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 16) % n
        };
        let some = ["Gym", "Standup", "Lunch with somebody from work", "CSCE 312 Computer Organization", "A title as long as only a machine that writes calendar entries would make it, with its room and all", "X"];
        for k in 0..400 {
            let mut v: Vec<(i32, i32, &str)> = (0..dice(12)).map(|_| {
                let from = 300 + dice(1435) as i32;
                (from, from + 1 + dice(200) as i32, some[dice(6) as usize])
            }).collect();
            v.sort();
            let (n, lines) = (v.len(), 1 + (k % 2) as usize);
            let end = [1388.0, 940.0][(k / 2 % 2) as usize];
            let mut v = names(&v);
            for n in &mut v {
                n.x = 232.0 + (n.x - 232.0) * (end - 236.0) / 1152.0;
            }
            let l = lay(&mut pen, v, 16.0, lines, (232.0, end));
            assert_eq!(l.iter().map(|l| l.more + l.lines.iter().map(Vec::len).sum::<usize>()).sum::<usize>(), n);
            for (i, a) in l.iter().enumerate() {
                assert!(a.x >= 232.0, "{a:?}");
                assert!(a.x + a.w <= end + 1.0, "{a:?}");
                assert!(l.get(i + 1).is_none_or(|b| a.x + a.w + GAP <= b.x + 1.0), "{a:?} {:?}", l.get(i + 1));
                assert!(a.lines.len() <= lines && !words(a).is_empty());
            }
        }
    }
}
