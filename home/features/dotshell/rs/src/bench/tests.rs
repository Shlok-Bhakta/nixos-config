use super::marks::ink::{changed, develop, struck, width, Mark, Paper, Tool};
use super::steps::Steps;
use super::*;
use crate::contact::{shrink, Ask, Print, PrintView, Scrim};
use crate::gfx::Canvas;
use crate::ui::text::Text;
use crate::view::{keys, Cx, Key, Out, Pointer, View, BTN_LEFT as LEFT};
use crate::words::lay;

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// A picture no two pixels of which are alike for long.
fn shot(w: u32, h: u32) -> Raw {
    let px = (0..w * h).flat_map(|i| [(i % w * 7) as u8, (i / w * 5) as u8, (i % 251) as u8, 255]).collect();
    (Arc::new(px), (w, h))
}

fn line(tool: Tool, ink: usize, at: &[(f32, f32)]) -> Mark {
    let mut m = Mark { tool, ink, wide: 4.0, at: vec![at[0]] };
    at[1..].iter().for_each(|p| m.go(*p));
    m
}

fn some() -> Vec<Mark> {
    let curl: Vec<_> = (0..60).map(|i| (40.0 + i as f32 * 3.1, 90.0 + (i as f32 * 0.4).sin() * 30.0)).collect();
    vec![
        line(Tool::Pencil, 0, &curl),
        line(Tool::Arrow, 1, &[(10.0, 150.0), (120.0, 40.0)]),
        line(Tool::Box, 2, &[(200.0, 20.0), (130.0, 77.0)]),
        line(Tool::Hide, 0, &[(60.5, 100.2), (171.0, 131.0)]),
        line(Tool::Pencil, 0, &[(5.0, 5.0)]),
    ]
}

fn paper(r: &Raw) -> Paper<'_> {
    Paper { px: &r.0, w: r.1 .0 as i32, h: r.1 .1 as i32 }
}

const ALL: [i32; 4] = [0, 0, 240, 160];

#[test]
fn only_under_the_ink_is_it_another_picture() {
    let raw = shot(240, 160);
    let p = paper(&raw);
    let marks = some();
    assert_eq!(develop(&p, &[], ALL), **raw.0);
    for m in &marks {
        let got = develop(&p, std::slice::from_ref(m), ALL);
        // Further from the line than its rim is, every pixel is as it was.
        let mut off = 0;
        for (i, (a, b)) in got.chunks_exact(4).zip(raw.0.chunks_exact(4)).enumerate() {
            let at = ((i % 240) as f32 + 0.5, (i / 240) as f32 + 0.5);
            let near = match (m.tool, m.hidden(&p)) {
                (_, Some(h)) => at.0 > h[0] as f32 && at.0 < h[2] as f32 && at.1 > h[1] as f32 && at.1 < h[3] as f32,
                (Tool::Box, _) => {
                    let (x0, y0, x1, y1) = (130.0, 20.0, 200.0, 77.0);
                    let inside = |by: f32| at.0 > x0 - by && at.0 < x1 + by && at.1 > y0 - by && at.1 < y1 + by;
                    inside(4.0) && !inside(-4.0)
                }
                (Tool::Arrow, _) => at.0 > 5.0 && at.0 < 126.0 && at.1 > 34.0 && at.1 < 156.0,
                _ => m.at.windows(2).any(|w| (at.0 - w[0].0).hypot(at.1 - w[0].1) < 9.0) || (at.0 - m.at[0].0).hypot(at.1 - m.at[0].1) < 5.0,
            };
            assert!(near || a == b, "{:?} at {at:?}", m.tool);
            off += usize::from(a != b);
        }
        assert!(off > 9, "{:?} is to be seen", m.tool);
    }
}

#[test]
fn undone_it_never_was_and_done_again_it_is_the_same() {
    let raw = shot(240, 160);
    let p = paper(&raw);
    let mut steps = Steps::default();
    let mut seen = vec![develop(&p, steps.made(), ALL)];
    for m in some() {
        steps.add(m);
        seen.push(develop(&p, steps.made(), ALL));
    }
    for n in (0..5).rev() {
        assert!(steps.undo().is_some());
        assert!(develop(&p, steps.made(), ALL) == seen[n], "{n}");
    }
    assert!(steps.undo().is_none() && steps.undo().is_none());
    for want in &seen[1..] {
        assert!(steps.redo().is_some());
        assert!(develop(&p, steps.made(), ALL) == *want);
    }
    assert!(steps.redo().is_none());
    // A new mark is the end of what was undone.
    steps.undo();
    steps.undo();
    steps.add(line(Tool::Box, 1, &[(1.0, 1.0), (50.0, 50.0)]));
    assert!(!steps.more() && steps.made().len() == 4);
}

#[test]
fn a_part_is_that_part_of_all_of_it() {
    let raw = shot(240, 160);
    let (p, marks) = (paper(&raw), some());
    let all = develop(&p, &marks, ALL);
    for part in [[0, 0, 128, 128], [128, 0, 240, 128], [57, 93, 58, 131], [100, 60, 190, 160]] {
        let got = develop(&p, &marks, part);
        let w = (part[2] - part[0]) as usize * 4;
        for (n, y) in (part[1]..part[3]).enumerate() {
            assert!(got[n * w..][..w] == all[((y * 240 + part[0]) * 4) as usize..][..w], "{part:?} row {y}");
        }
    }
}

#[test]
fn what_changes_is_where_it_says_it_does() {
    // (On a page of one colour a hiding box keeps its own as it grows, and
    // only its edges are made again.)
    let raws = [shot(240, 160), (Arc::new([30, 30, 46, 255].repeat(240 * 160)), (240, 160))];
    for (raw, whole) in raws.iter().flat_map(|r| some().into_iter().map(move |m| (r, m))) {
        let p = paper(raw);
        // As it is drawn: point after point.
        let mut m = Mark { at: vec![whole.at[0]], ..whole.clone() };
        let mut was: Option<Mark> = None;
        let path: Vec<_> = if whole.tool == Tool::Pencil { whole.at.clone() } else { (0..=9).map(|i| (whole.at[0].0 + (whole.at[1].0 - whole.at[0].0) * i as f32 / 9.0, whole.at[0].1 + (whole.at[1].1 - whole.at[0].1) * i as f32 / 9.0)).collect() };
        for at in path {
            m.go(at);
            let parts = changed(was.as_ref(), Some(&m), &p);
            let of = |m: Option<&Mark>| develop(&p, &m.cloned().into_iter().collect::<Vec<_>>(), ALL);
            let (a, b) = (of(was.as_ref()), of(Some(&m)));
            for (i, _) in a.chunks_exact(4).zip(b.chunks_exact(4)).enumerate().filter(|(_, (a, b))| a != b) {
                let (x, y) = ((i % 240) as i32, (i / 240) as i32);
                assert!(parts.iter().any(|r| x >= r[0] && x < r[2] && y >= r[1] && y < r[3]), "{:?} {x} {y}", m.tool);
            }
            was = Some(m.clone());
        }
        // And only there: a pencil's line does not have all of itself made again.
        if m.tool == Tool::Pencil && m.at.len() > 20 {
            let mut on = m.clone();
            on.go((230.0, 100.0));
            let far: i32 = changed(Some(&m), Some(&on), &p).iter().map(|r| (r[2] - r[0]) * (r[3] - r[1])).sum();
            assert!(far < 240 * 160 / 4, "{far}");
        }
    }
}

/// What is scribbled over is not read out; what is underlined, ringed, struck
/// by an arrow or framed is.
#[test]
fn a_word_scribbled_over_is_no_word_for_the_reader() {
    // "password", 64 by 14.
    let word = [100.0, 50.0, 164.0, 64.0];
    let pencil = |at: Vec<(f32, f32)>| Mark { tool: Tool::Pencil, ink: 0, wide: 4.0, at };
    let zigzag = |from: f32, to: f32| pencil((0..((to - from) / 3.0) as i32).map(|i| (from + i as f32 * 3.0, if i % 2 == 0 { 49.0 } else { 65.0 })).collect());
    assert!(struck(word, &[zigzag(98.0, 166.0)]));
    assert!(struck(word, &[zigzag(128.0, 166.0)]), "the end of it");
    let ring = (0..=40).map(|i| (i as f32 * 0.16).sin_cos()).map(|(s, c)| (132.0 + c * 42.0, 57.0 + s * 13.0)).collect();
    for (what, m) in [
        ("under it", pencil(vec![(98.0, 67.0), (166.0, 67.5)])),
        ("round it", pencil(ring)),
        ("an arrow", line(Tool::Arrow, 0, &[(200.0, 120.0), (132.0, 57.0)])),
        ("a box", line(Tool::Box, 0, &[(97.0, 47.0), (167.0, 67.0)])),
        ("next to it", zigzag(180.0, 260.0)),
    ] {
        assert!(!struck(word, &[m]), "{what}");
    }
    // Hidden, if only its end; but not by what hides the next line.
    let hide = |a, b| [line(Tool::Hide, 0, &[a, b])];
    assert!(struck(word, &hide((90.0, 45.0), (180.0, 70.0))) && struck(word, &hide((200.0, 66.0), (158.0, 48.0))));
    assert!(!struck(word, &hide((90.0, 63.0), (180.0, 90.0))) && !struck(word, &hide((166.0, 40.0), (180.0, 70.0))));
}

/// Text on a ground, as a terminal has it, hidden: whatever it says and
/// however long it is, the marked picture is the same to the last bit, so
/// there is nothing in it to guess from.
#[test]
fn nothing_hidden_can_be_guessed_back() {
    let mut text = Text::default();
    let hole = line(Tool::Hide, 0, &[(10.0, 10.0), (190.0, 34.0)]);
    for (ground, fore) in [(crate::theme::BASE, crate::theme::TEXT), (crate::ui::draw::Rgba(255, 255, 255, 1.0), crate::theme::CRUST), (crate::theme::MANTLE, crate::theme::OVERLAY0)] {
        let mut of = |s: &str| {
            let mut cv = Canvas::Cpu(tiny_skia::Pixmap::new(200, 44).unwrap());
            crate::ui::draw::fill_rect(&mut cv, 0.0, 0.0, 200.0, 44.0, ground);
            text.draw(&mut cv, 14.0, 13.0, s, crate::ui::text::Style::new(14.0, fore), None);
            let px = cv.pixmap().unwrap().data().to_vec();
            let hidden = develop(&Paper { px: &px, w: 200, h: 44 }, std::slice::from_ref(&hole), [0, 0, 200, 44]);
            (px, hidden)
        };
        let (px, secret) = of("hunter2 4711-0815");
        for guess in ["hunter2 4711-0816", "1111", "", "WWWWWWWWWWW", "correct horse battery"] {
            let (other, hidden) = of(guess);
            assert!(other != px, "{guess:?} looks different before");
            assert!(hidden == secret, "{guess:?} can be told from it");
        }
        assert!(secret != px);
        // And over it a hidden mark is hidden as well.
        let with = develop(&Paper { px: &px, w: 200, h: 44 }, &[line(Tool::Pencil, 0, &[(20.0, 20.0), (90.0, 25.0), (150.0, 20.0)]), hole.clone()], [0, 0, 200, 44]);
        assert!(with == secret);
    }
}

// ---- The table -----------------------------------------------------------------

struct Desk {
    st: State,
    text: Text,
    now: Instant,
    out: Vec<Out>,
    screen: (f32, f32),
}

impl Desk {
    /// A print in its corner, of this screenshot.
    fn new(raw: &Raw, k: f32, screen: (f32, f32)) -> Desk {
        let mut d = Desk { st: State::default(), text: Text::default(), now: Instant::now(), out: vec![], screen };
        let (w, h) = (raw.1 .0 as f32 / k, raw.1 .1 as f32 / k);
        let mut p = Print::new("A", screen, [20.0, 20.0, 20.0 + w, 20.0 + h], Scrim::default(), |pw, ph| shrink(&raw.0, raw.1, (pw, ph)));
        (p.px, p.k, p.born) = (raw.1, k, Some(d.now));
        d.st.contact.print = Some(p);
        d.now += ms(500);
        d
    }

    fn with<T>(&mut self, f: impl FnOnce(&mut Cx) -> T) -> T {
        f(&mut Cx { st: &mut self.st, text: &mut self.text, out: &mut self.out, now: self.now, screen_w: self.screen.0, screen_h: self.screen.1 })
    }

    /// On the table and there.
    fn lay(&mut self, raw: &Raw) -> TableView {
        let p = self.print();
        let mut t = Table::new(self.screen, p.px, p.k, false, None, 0.0, |shown| On::Marks(Box::new(Marks::new(p.px, p.k, shown, p.steps.clone()))));
        t.on.lay(raw.clone(), false);
        let v = TableView::new(&t);
        self.st.bench = Some(t);
        assert!(sets_off(&mut self.st, self.now) && !sets_off(&mut self.st, self.now));
        self.now += ms(500);
        v
    }

    fn print(&self) -> &Print {
        self.st.contact.print.as_ref().unwrap()
    }

    fn table(&self) -> &Table {
        self.st.bench.as_ref().unwrap()
    }

    fn draw(&mut self, v: &mut TableView) -> tiny_skia::Pixmap {
        let k = v.density();
        let mut cv = Canvas::Cpu(tiny_skia::Pixmap::new((self.screen.0 * k) as u32, (self.screen.1 * k) as u32).unwrap());
        self.with(|cx| {
            v.size(cx);
            v.draw(cx, &mut cv)
        });
        cv.pixmap().unwrap().clone()
    }

    fn key(&mut self, v: &mut TableView, code: u32, ctrl: bool, shift: bool) -> Vec<Ask> {
        self.with(|cx| v.key(cx, &Key { code, ch: None, ctrl, shift, alt: false, logo: false }));
        self.asked()
    }

    fn asked(&mut self) -> Vec<Ask> {
        self.out.drain(..).filter_map(|o| if let Out::Contact(a) = o { Some(a) } else { None }).collect()
    }

    /// Drawn from one place on the picture (in its own pixels) to another.
    fn stroke(&mut self, v: &mut TableView, from: (f32, f32), to: (f32, f32)) {
        let (at, size) = (self.table().place(), self.print().px);
        let on = |p: (f32, f32)| (at[0] + p.0 * (at[2] - at[0]) / size.0 as f32, at[1] + p.1 * (at[3] - at[1]) / size.1 as f32);
        let (a, b) = (on(from), on(to));
        self.with(|cx| v.pointer(cx, &Pointer::Motion(a.0, a.1)));
        self.with(|cx| v.pointer(cx, &Pointer::Press { x: a.0, y: a.1, button: LEFT }));
        for i in 1..=8 {
            let k = i as f32 / 8.0;
            self.with(|cx| v.pointer(cx, &Pointer::Motion(a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k)));
            self.draw(v);
        }
        self.with(|cx| v.pointer(cx, &Pointer::Release { x: b.0, y: b.1, button: LEFT }));
    }
}

#[test]
fn it_lies_in_the_middle_as_large_as_it_was_or_as_fits() {
    let at = |size: (u32, u32), screen: (f32, f32), k: f32| Table::new(screen, size, k, false, None, 0.0, |shown| On::Marks(Box::new(Marks::new(size, k, shown, Steps::default())))).place();
    let full = (1920.0, 1080.0);
    // As it was; a whole screen as large as fits; small ones in whole steps.
    let p = at((900, 600), full, 1.0);
    assert_eq!((p[2] - p[0], p[3] - p[1], p[0]), (900.0, 600.0, 510.0));
    let p = at((1920, 1080), full, 1.0);
    assert!(p[2] - p[0] < 1856.0 && p[1] >= 48.0 && p[3] <= 1080.0 - 76.0 && ((p[2] - p[0]) / (p[3] - p[1]) - 16.0 / 9.0).abs() < 0.01, "{p:?}");
    let p = at((5, 5), full, 1.0);
    assert_eq!((p[2] - p[0], p[3] - p[1]), (15.0, 15.0));
    let p = at((300, 200), full, 1.0);
    assert_eq!((p[2] - p[0], p[3] - p[1]), (600.0, 400.0));
    // One and a half pixels to each: the picture's pixels are the screen's.
    let p = at((1200, 700), (1280.0, 720.0), 1.5);
    assert!((p[2] - p[0] - 800.0).abs() < 0.01 && (p[0] * 1.5).fract().abs() < 0.01, "{p:?}");
    // A long thin one.
    let p = at((1900, 2), full, 1.0);
    assert!(p[2] - p[0] == 1856.0 && p[3] - p[1] >= 1.0, "{p:?}");
}

#[test]
fn what_one_sees_is_what_one_gets() {
    let raw = shot(900, 600);
    let mut d = Desk::new(&raw, 1.0, (1920.0, 1080.0));
    let mut v = d.lay(&raw);
    let part = |f: &tiny_skia::Pixmap, d: &Desk| {
        let at = d.table().place().map(|v| v as u32);
        (at[1]..at[3]).flat_map(|y| f.data()[((y * f.width() + at[0]) * 4) as usize..][..((at[2] - at[0]) * 4) as usize].to_vec()).collect::<Vec<u8>>()
    };
    let clean = d.draw(&mut v);
    assert!(part(&clean, &d) == **raw.0, "the screenshot, to the pixel");
    for (code, from, to) in [(2, (100.0, 100.0), (700.0, 300.0)), (30, (800.0, 500.0), (400.0, 200.0)), (48, (50.0, 50.0), (333.0, 222.0)), (35, (420.0, 330.0), (700.0, 380.0))] {
        d.key(&mut v, code, false, false);
        if code == 2 {
            d.with(|cx| v.key(cx, &Key { code: 2, ch: Some('1'), ctrl: false, shift: false, alt: false, logo: false }));
        }
        d.stroke(&mut v, from, to);
        d.key(&mut v, 46, false, false);
    }
    // The tiles that grew with the lines, and all of it made at once.
    let drawn = d.draw(&mut v);
    let whole = d.table().on.marks().unwrap().develop().unwrap();
    assert_eq!(d.table().on.marks().unwrap().steps.made().iter().map(|m| (m.tool, m.ink)).collect::<Vec<_>>(), [(Tool::Pencil, 0), (Tool::Arrow, 1), (Tool::Box, 2), (Tool::Hide, 0)]);
    assert!(part(&drawn, &d) == whole);
    // Undone one by one it is the screenshot again.
    (0..4).for_each(|_| {
        d.key(&mut v, 44, true, false);
        d.draw(&mut v);
    });
    assert!(part(&d.draw(&mut v), &d) == **raw.0);
    (0..5).for_each(|_| {
        d.key(&mut v, 44, true, true);
    });
    assert!(part(&d.draw(&mut v), &d) == whole);
    assert_eq!(d.key(&mut v, 46, true, false), [Ask::Done]);
    assert_eq!(goes_back(&mut d.st, true, d.now), Some(Made::Marked(whole, (900, 600))));
}

#[test]
fn a_fitted_one_and_a_dense_screen_keep_up_with_the_line() {
    for (size, k, screen) in [((1920, 1080), 1.0, (1920.0, 1080.0)), ((1500, 900), 1.5, (1280.0, 720.0)), ((60, 40), 1.0, (1920.0, 1080.0)), ((5, 5), 1.5, (1280.0, 720.0))] {
        let raw = shot(size.0, size.1);
        let mut d = Desk::new(&raw, k, screen);
        let mut v = d.lay(&raw);
        d.draw(&mut v);
        let (w, h) = (size.0 as f32, size.1 as f32);
        d.stroke(&mut v, (w * 0.2, h * 0.3), (w * 0.8, h * 0.6));
        d.key(&mut v, 35, false, false);
        d.stroke(&mut v, (w * 0.4, h * 0.1), (w * 0.9, h * 0.9));
        assert!(!d.table().on.marks().unwrap().steps.made().is_empty(), "{size:?}");
        let grown = d.draw(&mut v);
        // The same marks on a table that is new.
        let steps = d.table().on.marks().unwrap().steps.clone();
        d.st.contact.print.as_mut().unwrap().steps = steps;
        let from = d.print().px;
        let mut t = Table::new(screen, from, k, false, None, 0.0, |shown| On::Marks(Box::new(Marks::new(from, k, shown, d.print().steps.clone()))));
        t.on.lay(raw.clone(), false);
        let m = t.on.marks_mut().unwrap();
        (m.tool, m.ink) = (d.table().on.marks().unwrap().tool, d.table().on.marks().unwrap().ink);
        t.comes(d.now - ms(1000));
        let mut v2 = TableView::new(&t);
        d.st.bench = Some(t);
        let fresh = d.draw(&mut v2);
        let at = d.table().place().map(|v| (v * k).round() as u32);
        for y in at[1]..at[3] {
            let row = |f: &tiny_skia::Pixmap| f.data()[((y * f.width() + at[0]) * 4) as usize..][..((at[2] - at[0]) * 4) as usize].to_vec();
            assert!(row(&grown) == row(&fresh), "{size:?} row {y}");
        }
    }
}

#[test]
fn escape_leaves_it_as_it_was_and_the_marks_to_be_had_again() {
    let raw = shot(400, 300);
    let mut d = Desk::new(&raw, 1.0, (1920.0, 1080.0));
    let mut v = d.lay(&raw);
    d.stroke(&mut v, (10.0, 10.0), (300.0, 200.0));
    assert!(matches!(goes_back(&mut d.st, true, d.now), Some(Made::Marked(..))));
    assert!(goes_back(&mut d.st, true, d.now).is_none(), "once");
    d.now += ms(600);
    // Again: one more, and Escape.
    let mut v = d.lay(&raw);
    assert_eq!(d.table().on.marks().unwrap().steps.made().len(), 1);
    d.stroke(&mut v, (300.0, 10.0), (20.0, 200.0));
    // (With the button still down on a third.)
    let at = d.table().place();
    d.with(|cx| v.pointer(cx, &Pointer::Press { x: at[0] + 40.0, y: at[1] + 40.0, button: LEFT }));
    d.with(|cx| v.pointer(cx, &Pointer::Motion(at[0] + 140.0, at[1] + 90.0)));
    assert_eq!(d.key(&mut v, keys::ESC, false, false), [Ask::Back]);
    assert_eq!(goes_back(&mut d.st, false, d.now), Some(Made::Same));
    assert_eq!(d.print().steps.made().len(), 1);
    d.now += ms(600);
    let mut v = d.lay(&raw);
    d.key(&mut v, 44, true, true);
    d.key(&mut v, 44, true, true);
    assert_eq!(d.table().on.marks().unwrap().steps.made().len(), 3);
    // All of it undone and done: the screenshot itself.
    (0..3).for_each(|_| {
        d.key(&mut v, 44, true, false);
    });
    assert_eq!(goes_back(&mut d.st, true, d.now), Some(Made::Bare));
}

/// The keys lie over the bench: what puts them away does nothing else to
/// it, but a key that means something means that.
#[test]
fn its_keys_can_be_looked_up() {
    let raw = shot(900, 600);
    let mut d = Desk::new(&raw, 1.0, (1920.0, 1080.0));
    let mut v = d.lay(&raw);
    d.draw(&mut v);
    let ask = |d: &mut Desk, v: &mut TableView| {
        let k = Key { code: 53, ch: Some('?'), ctrl: false, shift: true, alt: false, logo: false };
        d.with(|cx| v.key(cx, &k));
        d.draw(v);
    };
    let there = |d: &Desk| d.table().sheet.as_ref().is_some_and(|s| s.open());
    ask(&mut d, &mut v);
    assert!(there(&d));
    assert!(d.key(&mut v, keys::ESC, false, false).is_empty() && !there(&d));
    ask(&mut d, &mut v);
    d.with(|cx| v.pointer(cx, &Pointer::Press { x: 960.0, y: 500.0, button: LEFT }));
    assert!(!there(&d) && d.table().on.marks().unwrap().steps.made().is_empty());
    ask(&mut d, &mut v);
    d.key(&mut v, keys::H, false, false);
    assert!(!there(&d) && d.table().on.marks().unwrap().tool == Tool::Hide);
    assert_eq!(d.key(&mut v, keys::ESC, false, false), [Ask::Back]);
}

/// The mouse alone does: every sign is one that can be clicked.
#[test]
fn all_of_it_can_be_done_by_the_mouse() {
    let raw = shot(900, 600);
    let mut d = Desk::new(&raw, 1.0, (1920.0, 1080.0));
    let mut v = d.lay(&raw);
    d.draw(&mut v);
    let click = |d: &mut Desk, v: &mut TableView, id: &str| {
        let (x, y, w, h) = crate::panels::find_hit(v.hits(), id).unwrap_or_else(|| panic!("no {id}: {:?}", v.hits().iter().map(|h| h.id.clone()).collect::<Vec<_>>()));
        let (x, y) = (x + w / 2.0, y + h / 2.0);
        d.with(|cx| v.pointer(cx, &Pointer::Motion(x, y)));
        assert!(v.clickable(x, y) && !v.cross());
        d.with(|cx| v.pointer(cx, &Pointer::Press { x, y, button: LEFT }));
        d.with(|cx| v.pointer(cx, &Pointer::Release { x, y, button: LEFT }));
        d.asked()
    };
    click(&mut d, &mut v, "tool(box)");
    click(&mut d, &mut v, "ink(2)");
    d.stroke(&mut v, (100.0, 100.0), (500.0, 400.0));
    let m = &d.table().on.marks().unwrap().steps.made()[0];
    assert!(m.tool == Tool::Box && m.ink == 2 && m.wide == width((900, 600), 1.0));
    click(&mut d, &mut v, "undo");
    assert!(d.table().on.marks().unwrap().steps.made().is_empty());
    click(&mut d, &mut v, "redo");
    assert_eq!(d.table().on.marks().unwrap().steps.made().len(), 1);
    assert_eq!(click(&mut d, &mut v, "done"), [Ask::Done]);
    assert_eq!(click(&mut d, &mut v, "away"), [Ask::Back]);
}

/// One who draws before it has landed is not made to do it again; and what
/// moves begins with the first frame that shows it.
#[test]
fn a_line_begun_while_it_flies_is_a_line() {
    let raw = shot(900, 600);
    let mut d = Desk::new(&raw, 1.0, (1920.0, 1080.0));
    let mut v = d.lay(&raw);
    d.now -= ms(499);
    d.draw(&mut v);
    d.now += ms(60);
    let was = d.print().t(d.now);
    assert!(takes(&mut d.st, d.now) && !takes(&mut d.st, d.now));
    assert!(d.print().t(d.now) > was, "the wait does not count");
    d.now += ms(40);
    d.draw(&mut v);
    assert!(d.print().t(d.now) > 0.0, "on its way");
    d.stroke(&mut v, (700.0, 400.0), (900.0, 500.0));
    assert_eq!(d.table().on.marks().unwrap().steps.made().len(), 1);
    assert!(d.print().t(d.now) <= 0.0 && d.table().on.marked());
    // A hiding box, drawn on in steps with a frame after each: what is seen
    // is what all of it, made at once, looks like.
    d.key(&mut v, keys::H, false, false);
    d.with(|cx| v.pointer(cx, &Pointer::Press { x: 600.0, y: 350.0, button: LEFT }));
    for i in 1..8 {
        d.with(|cx| v.pointer(cx, &Pointer::Motion(600.0 + i as f32 * 60.0, 350.0 + if i < 5 { i as f32 * 60.0 } else { 100.0 })));
        d.draw(&mut v);
    }
    d.with(|cx| v.pointer(cx, &Pointer::Release { x: 1020.0, y: 450.0, button: LEFT }));
    assert_eq!(d.table().on.marks().unwrap().steps.made().len(), 2);
    d.now += ms(1000);
    let seen = d.draw(&mut v);
    let ([x, y, r, b], whole) = (d.table().place().map(|v| v as u32), d.table().on.marks().unwrap().develop().unwrap());
    for (i, row) in (y..b).enumerate() {
        let from = (row * seen.width() + x) as usize * 4;
        let n = (r - x) as usize * 4;
        assert!(seen.data()[from..from + n] == whole[i * n..(i + 1) * n], "row {i}");
    }
}

/// It goes with the print, whatever took that; nothing is drawn on it then,
/// and it does not have the keyboard.
#[test]
fn a_print_that_leaves_takes_the_table_along() {
    use smithay_client_toolkit::shell::wlr_layer::KeyboardInteractivity as Kb;
    let raw = shot(400, 300);
    let mut d = Desk::new(&raw, 1.0, (1920.0, 1080.0));
    let mut v = d.lay(&raw);
    d.draw(&mut v);
    assert_eq!(v.spec().keyboard, Kb::Exclusive);
    let now = d.now;
    // (contact::send_off.)
    d.st.contact.print.as_mut().unwrap().leave(now, true);
    d.st.bench.as_mut().unwrap().shut(now);
    d.draw(&mut v);
    assert!(v.spec().keyboard == Kb::None && v.input() == Some(vec![]) && v.animating(d.now));
    assert!(goes_back(&mut d.st, true, now).is_none());
    assert!(d.key(&mut v, keys::ENTER, false, false).is_empty());
    d.stroke(&mut v, (10.0, 10.0), (100.0, 100.0));
    assert!(d.table().on.marks().unwrap().steps.made().is_empty());
    d.now += ms(80);
    assert!(d.print().over(d.now));
    assert!(d.draw(&mut v).data().iter().all(|b| *b == 0), "nothing of it is left on the screen");
}

/// At any moment of its way out it can turn round, and is in its corner the
/// same as if it had never left; no frame of that jumps.
#[test]
fn it_turns_round_wherever_it_is() {
    let raw = shot(640, 420);
    for at in [0, 30, 100, 200, 270, 330, 900] {
        let mut d = Desk::new(&raw, 1.0, (1920.0, 1080.0));
        let look = |d: &mut Desk, v: &mut PrintView| {
            let mut cv = Canvas::Cpu(tiny_skia::Pixmap::new(400, 300).unwrap());
            d.with(|cx| v.draw(cx, &mut cv));
            cv.pixmap().unwrap().clone()
        };
        let mut pv = PrintView::new(d.print());
        let home = look(&mut d, &mut pv);
        let mut v = d.lay(&raw);
        d.now -= ms(500);
        d.draw(&mut v);
        // (Not before it has been seen there: that is a moment without it.)
        assert!(look(&mut d, &mut pv).data() == home.data(), "still in its corner");
        assert!(takes(&mut d.st, d.now));
        assert!(look(&mut d, &mut pv).data().iter().all(|b| *b == 0), "the table has it");
        d.now += ms(at);
        let t = d.print().t(d.now);
        let before = d.draw(&mut v);
        assert_eq!(goes_back(&mut d.st, false, d.now), Some(Made::Same));
        assert!((d.print().t(d.now) - t).abs() < 0.01, "{at}: from where it is");
        let after = d.draw(&mut v);
        let far = before.data().iter().zip(after.data()).filter(|(a, b)| a.abs_diff(**b) > 60).count();
        assert!(far < 4000, "{at}: {far}");
        d.now += ms(1000);
        let back = look(&mut d, &mut pv);
        assert!(back.data() == home.data(), "{at}");
    }
}

// ---- The words -----------------------------------------------------------------

/// The text tool: what the pointer is pulled over is copied, and a code opens
/// whatever tool it is.
#[test]
fn its_words_are_copied_and_its_code_opens() {
    use smithay_client_toolkit::reexports::protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::Shape;
    let raw = shot(900, 600);
    for k in [1.0, 1.5] {
        let mut d = Desk::new(&raw, k, (1920.0, 1080.0));
        let mut v = d.lay(&raw);
        let bare = d.draw(&mut v);
        let says = |d: &mut Desk, what, all| d.st.bench.as_mut().unwrap().on.marks_mut().unwrap().says_are(what, all);
        let link = "https://example.org/cat";
        says(&mut d, What::Codes, vec![lay::Word::alone([600.0, 300.0, 760.0, 460.0], link.into(), 0)]);
        d.draw(&mut v);
        assert!(v.animating(d.now));
        d.now += ms(200);
        assert!(d.draw(&mut v).data() != bare.data() && !v.animating(d.now));
        // Clicked with the pencil it opens; pulled, that is a line.
        d.stroke(&mut v, (700.0, 400.0), (701.0, 400.0));
        assert_eq!((d.asked(), v.points()), (vec![Ask::Follow(link.into())], Some(Shape::Pointer)));
        assert!(!d.table().on.marked());
        d.stroke(&mut v, (700.0, 400.0), (500.0, 100.0));
        assert_eq!((d.asked(), d.table().on.marks().unwrap().steps.made().len()), (vec![], 1));
        // The words are asked for once, by the key or as the pointer nears.
        assert_eq!(d.key(&mut v, 20, false, false), [Ask::Words]);
        let table = lay::words("5\t1\t1\t1\t1\t1\t64\t42\t64\t22\t90\tone\n5\t1\t1\t1\t1\t2\t140\t42\t64\t22\t90\ttwo\n5\t1\t1\t1\t2\t1\t64\t92\t64\t22\t90\tthree\n", 1.0, 0.0, 999.0);
        says(&mut d, What::Words, table);
        assert_eq!(d.key(&mut v, 20, false, false), []);
        d.draw(&mut v);
        d.now += ms(200);
        d.draw(&mut v);
        assert!(!v.animating(d.now));
        d.stroke(&mut v, (90.0, 50.0), (190.0, 55.0));
        assert_eq!((d.asked(), v.points()), (vec![Ask::Copy("one two".into())], Some(Shape::Text)));
        // Ctrl+C is that again, and all of them are to be had with Ctrl+A.
        assert_eq!(d.key(&mut v, 46, true, false), [Ask::Copy("one two".into())]);
        assert!(matches!(&d.key(&mut v, 30, true, false)[..], [Ask::Copy(t)] if t.starts_with("one two\n") && t.ends_with("three")));
        assert!(d.table().on.marks().unwrap().says.took);
        // What is hidden is not among them; undone, it is there again.
        d.key(&mut v, 35, false, false);
        d.stroke(&mut v, (130.0, 30.0), (230.0, 75.0));
        d.key(&mut v, 20, false, false);
        d.stroke(&mut v, (70.0, 50.0), (300.0, 55.0));
        assert_eq!(d.asked(), [Ask::Copy("one".into())]);
        d.key(&mut v, 44, true, false);
        d.stroke(&mut v, (70.0, 50.0), (300.0, 55.0));
        assert_eq!(d.asked(), [Ask::Copy("one two".into())]);
        // With nothing chosen Ctrl+C is for the picture.
        d.stroke(&mut v, (400.0, 550.0), (401.0, 550.0));
        assert_eq!((d.asked(), d.key(&mut v, 46, true, false)), (vec![], vec![Ask::Done]));
    }
}

/// The sign that opens it, and what a print without a pointer looks like.
#[test]
fn its_signs_are_there_with_the_pointer_and_not_before() {
    let raw = shot(640, 420);
    let mut d = Desk::new(&raw, 1.0, (1920.0, 1080.0));
    let mut v = PrintView::new(d.print());
    let mut cv = Canvas::Cpu(tiny_skia::Pixmap::new(400, 300).unwrap());
    let mut draw = |d: &mut Desk, v: &mut PrintView| {
        cv.clear();
        d.with(|cx| v.draw(cx, &mut cv));
        cv.pixmap().unwrap().clone()
    };
    let home = draw(&mut d, &mut v);
    assert_eq!(v.input().unwrap().len(), 1);
    d.with(|cx| v.pointer(cx, &Pointer::Enter(100.0, 100.0)));
    draw(&mut d, &mut v);
    d.now += ms(130);
    draw(&mut d, &mut v);
    let r = v.input().unwrap();
    assert_eq!(r.len(), 2);
    for (i, want) in [(1, Ask::Mark)] {
        let (x, y) = ((r[i].0 + r[i].2 / 2) as f32, (r[i].1 + r[i].3 / 2) as f32);
        assert!(x < 32.0 && x > 0.0 && v.clickable(x, y));
        d.with(|cx| v.pointer(cx, &Pointer::Motion(x, y)));
        d.with(|cx| v.pointer(cx, &Pointer::Press { x, y, button: LEFT }));
        d.with(|cx| v.pointer(cx, &Pointer::Release { x, y, button: LEFT }));
        assert_eq!(d.asked(), [want]);
    }
    // On the picture a click saves, as it did.
    d.with(|cx| v.pointer(cx, &Pointer::Motion(100.0, 100.0)));
    d.with(|cx| v.pointer(cx, &Pointer::Press { x: 100.0, y: 100.0, button: LEFT }));
    d.with(|cx| v.pointer(cx, &Pointer::Release { x: 100.0, y: 100.0, button: LEFT }));
    assert_eq!(d.asked(), [Ask::Save]);
    d.with(|cx| v.pointer(cx, &Pointer::Leave));
    draw(&mut d, &mut v);
    d.now += ms(130);
    assert!(draw(&mut d, &mut v).data() == home.data() && v.input().unwrap().len() == 1);
}
