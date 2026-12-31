// The display key's sheet: what a monitor is there for, where it stands (the
// laptop is in the middle and stays there, the monitor is dragged round it),
// and its size, rate, scale and light.
use super::place::{Rect, Side};
use super::{scales, size, Ask, How, Mode, Plan, Screen};
use crate::gfx::Canvas;
use crate::panels::kit::{self, FG, GLASS, GOLD, LILAC, MUT};
use crate::panels::phase::label;
use crate::state::State;
use crate::ui::anim::Tweens;
use crate::ui::flow::Glide;
use crate::ui::text::Style;
use crate::ui::{draw, fill, rrect, rrect_border, Hit, Ui};
use crate::ui::draw::Rgba;
use crate::view::{keys, out_cubic, Cx, Key, Out, Pointer, Spec, View, BTN_LEFT};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use tiny_skia::{PixmapPaint, Transform};

pub const NAME: &str = "dotshell-displays";
/// The display key is left alone this long: what it is on, is done.
pub const PAUSE: Duration = Duration::from_millis(1100);
/// So long after the last step of a row (a screen goes dark for each size).
const STEPS: Duration = Duration::from_millis(700);

const W: f32 = 620.0;
const PAD: f32 = 24.0;
const IN: f32 = W - 2.0 * PAD;
const TILE_Y: f32 = 62.0;
const TILE_H: f32 = 92.0;
const MAP_Y: f32 = TILE_Y + TILE_H + 14.0;
const MAP_H: f32 = 222.0;
const ROWS_Y: f32 = MAP_Y + MAP_H + 12.0;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Line {
    /// The bar across both screens (level.rs).
    Level,
    Size,
    Rate,
    Scale,
    Light,
}

#[derive(Default)]
pub struct Sheet {
    since: Option<Instant>,
    hits: Vec<Hit>,
    tweens: Tweens,
    pointer: Option<(f32, f32)>,
    pressed: Option<String>,
    /// Which of the monitors.
    which: usize,
    /// What the arrow keys are on: the four, or a line under the map.
    line: Option<Line>,
    /// The one of the four they have come to.
    hot: Option<How>,
    /// The one in hand, by where it was taken hold of.
    held: Option<(String, f32, f32)>,
    /// Where each is drawn.
    at: HashMap<String, (Glide, Glide)>,
    /// To be done then: what the plan was, for a size or a rate.
    later: Option<(Instant, Option<(String, Plan)>)>,
}

/// The map's measure: so many of its pixels to one of the layout's.
fn measure(rects: &[Rect]) -> f32 {
    let l = rects[0];
    let (w, h) = rects[1..].iter().fold((0, 0), |(w, h), r| (w.max(r.w), h.max(r.h)));
    // (Room on every side, so that nothing changes as one is moved round.)
    ((IN - 28.0) / (l.w + 2 * w.max(l.w / 2)) as f32).min((MAP_H - 20.0) / (l.h + 2 * h.max(l.h / 2)) as f32)
}

fn hz(v: f32) -> String {
    format!("{} Hz", v.round())
}

fn scaled(v: f32) -> String {
    format!("{}%", (v * 100.0).round())
}

/// A laptop and a monitor in dots, as they are with this chosen.
fn picture(pm: &mut Canvas, x: f32, y: f32, how: How, c: Rgba) {
    const P: f32 = 3.4;
    let (mut on, mut off, mut lit) = (vec![], vec![], vec![]);
    let mut frame = |x0: i32, y0: i32, w: i32, h: i32, live: bool| {
        let to = if live { &mut on } else { &mut off };
        for i in 0..w {
            to.extend([(x0 + i, y0), (x0 + i, y0 + h - 1)]);
        }
        for j in 1..h - 1 {
            to.extend([(x0, y0 + j), (x0 + w - 1, y0 + j)]);
        }
    };
    let (laptop, monitor) = (how != How::Monitor, how != How::Laptop);
    frame(1, 2, 10, 6, laptop);
    frame(14, 0, 12, 7, monitor);
    (if laptop { &mut on } else { &mut off }).extend((0..12).map(|i| (i, 8)));
    (if monitor { &mut on } else { &mut off }).extend((17..23).map(|i| (i, 8)).chain([(19, 7), (20, 7)]));
    // What is on them: the same thing, or one that goes on over there.
    match how {
        How::Mirror => lit.extend([(5, 4), (6, 4), (5, 5), (6, 5), (19, 3), (20, 3), (19, 4), (20, 4), (19, 2), (20, 2)]),
        How::Extend => lit.extend((3..9).map(|i| (i, 4)).chain((16..24).map(|i| (i, 4)))),
        How::Laptop => lit.extend((3..9).flat_map(|i| [(i, 4), (i, 5)])),
        How::Monitor => lit.extend((16..24).flat_map(|i| [(i, 2), (i, 3), (i, 4)])),
    }
    let put = |v: &[(i32, i32)]| v.iter().map(|(i, j)| (x + *i as f32 * P, y + *j as f32 * P)).collect::<Vec<_>>();
    draw::dots(pm, &put(&off), 2.4, FG.a(0.13), 0.0, 1);
    draw::dots(pm, &put(&on), 2.4, c.a(0.8 * c.3), 0.0, 1);
    draw::dots(pm, &put(&lit), 2.4, c, 2.0, 1);
}

/// A screen on the map: its edge in dots.
fn outline(pm: &mut Canvas, (x, y, w, h): (f32, f32, f32, f32), c: Rgba) {
    const D: f32 = 2.6;
    let along = |len: f32| {
        let n = ((len - D) / 5.2).round().max(1.0);
        (0..=n as i32).map(move |i| i as f32 * (len - D) / n)
    };
    let mut v: Vec<(f32, f32)> = along(w).flat_map(|i| [(x + i, y), (x + i, y + h - D)]).collect();
    v.extend(along(h).skip(1).flat_map(|j| [(x, y + j), (x + w - D, y + j)]));
    draw::dots(pm, &v, D, c, 0.0, 1);
}

impl Sheet {
    fn monitor<'a>(&self, st: &'a State) -> Option<&'a Screen> {
        st.displays.others.get(self.which.min(st.displays.others.len().saturating_sub(1)))
    }

    fn lines(&self, st: &State) -> Vec<Line> {
        let Some(s) = self.monitor(st) else { return vec![] };
        match st.displays.plan(s).how {
            How::Laptop => vec![],
            // (It is the laptop's, whatever its scale is.)
            How::Mirror => vec![Line::Size, Line::Rate],
            _ => vec![Line::Size, Line::Rate, Line::Scale],
        }
        .into_iter()
        .chain(super::level::mate(&st.displays, s).map(|_| Line::Level))
        .chain((s.on && st.displays.light.contains_key(&s.name) && st.displays.plan(s).how != How::Laptop).then_some(Line::Light))
        .collect()
    }

    fn rects(&self, st: &State) -> Vec<(Rect, Screen)> {
        let d = &st.displays;
        let l = d.laptop.clone().unwrap_or_else(|| Screen { name: "eDP-1".into(), label: "Laptop".into(), mode: Mode { w: 1920, h: 1080, hz: 60.0 }, scale: 1.0, on: true, ..Default::default() });
        std::iter::once((size(l.mode, l.scale), l)).chain(d.others.iter().map(|s| (d.stands(s), s.clone()))).collect()
    }

    /// One of the four is chosen.
    fn choose(&mut self, cx: &mut Cx, how: How) {
        self.hot = None;
        cx.st.displays.pick = None;
        cx.st.displays.all_are(how);
        cx.out.push(Out::Displays(Ask::Commit));
        cx.out.push(Out::Changed);
    }

    /// A line's value, one further.
    fn step(&mut self, cx: &mut Cx, line: Line, by: i32) {
        let Some(s) = self.monitor(cx.st).cloned() else { return };
        let d = &mut cx.st.displays;
        let before = d.plan(&s);
        let (m, k) = d.looks(&s);
        let next = |i: usize, n: usize| (i as i32 + by).clamp(0, n as i32 - 1) as usize;
        match line {
            Line::Size => {
                let all = sizes(&s);
                // (The largest first; further is larger.)
                let i = all.iter().position(|a| *a == (m.w, m.h)).unwrap_or(0);
                let to = all[(i as i32 - by).clamp(0, all.len() as i32 - 1) as usize];
                let of: Vec<Mode> = s.modes.iter().filter(|x| (x.w, x.h) == to).copied().collect();
                let Some(best) = of.iter().min_by(|a, b| (a.hz - m.hz).abs().total_cmp(&(b.hz - m.hz).abs())).copied() else { return };
                if best != m {
                    d.reshape(&s, Some(best), None);
                }
            }
            Line::Rate => {
                let all = rates(&s, m);
                let i = all.iter().position(|a| (a.hz - m.hz).abs() < 0.2).unwrap_or(0);
                let to = all[next(i, all.len())];
                d.reshape(&s, Some(to), Some(k));
            }
            Line::Scale => {
                let all = scales(m);
                let i = all.iter().position(|a| (a - k).abs() < 0.01).unwrap_or(0);
                d.reshape(&s, None, Some(all[next(i, all.len())]));
            }
            Line::Light => {
                let to = (d.light.get(&s.name).copied().unwrap_or(0.5) + 0.05 * by as f32).clamp(0.0, 1.0);
                cx.out.push(Out::Displays(Ask::Light(s.name.clone(), to)));
                return;
            }
            Line::Level => return,
        }
        if d.plan(&s) == before {
            return;
        }
        let was = match (line, self.later.take()) {
            // (Of several steps, what it was before the first.)
            (_, Some((_, Some(was)))) => Some(was),
            (Line::Scale, _) => None,
            _ => Some((s.key.clone(), before)),
        };
        self.later = Some((cx.now + STEPS, was));
        d.step.get_or_insert((s.key.clone(), before));
        cx.out.push(Out::Wake(STEPS.as_millis() as u64 + 10));
        cx.out.push(Out::Changed);
    }

    fn level(&mut self, cx: &mut Cx) {
        if let Some(s) = self.monitor(cx.st).filter(|_| cx.st.displays.trial.is_none()) {
            cx.out.push(Out::Displays(Ask::Level(s.name.clone())));
        }
    }

    /// What waited for the last step.
    fn due(&mut self, cx: &mut Cx) {
        if let Some((_, was)) = self.later.take_if(|l| cx.now >= l.0) {
            cx.st.displays.step = None;
            let trial = cx.st.displays.trial.as_ref().map(|t| (t.0.clone(), t.1));
            cx.out.push(Out::Displays(match was {
                // (Tried again within a trial: back is back to before both.)
                Some((key, was)) => match trial.filter(|t| t.0 == key) {
                    Some((key, first)) => Ask::Try(key, first),
                    None => Ask::Try(key, was),
                },
                None => Ask::Commit,
            }));
        }
    }

    fn put(&mut self, cx: &mut Cx, side: Side) {
        let Some(s) = self.monitor(cx.st).cloned() else { return };
        let d = &mut cx.st.displays;
        if d.plan(&s).how != How::Extend {
            return;
        }
        let laptop = d.around(&s)[0];
        let want = d.stands(&s).on(side, &laptop);
        d.put(&s, want);
        cx.out.push(Out::Displays(Ask::Commit));
        cx.out.push(Out::Changed);
    }

    fn head(&mut self, ui: &mut Ui, st: &State) {
        let d = &st.displays;
        let Some(s) = self.monitor(st).cloned() else {
            label(ui, PAD, 24.0, IN, "No monitor plugged in", 16.0, MUT, false);
            return;
        };
        if let Some((_, _, until)) = &d.trial {
            let left = until.saturating_duration_since(ui.now).as_secs_f32().ceil() as i32;
            label(ui, PAD, 24.0, 300.0, "Can you see this?", 16.0, FG, true);
            kit::button(ui, W - PAD - 92.0, 16.0, 92.0, "Keep", "keep", true);
            kit::button(ui, W - PAD - 92.0 - 118.0, 16.0, 108.0, &format!("Undo {left}"), "undo", false);
            return;
        }
        let mut x = PAD;
        for (i, o) in d.others.iter().enumerate() {
            let on = d.others.len() > 1 && i == self.which;
            let st = Style::new(16.0, if d.others.len() == 1 || on { FG } else { MUT }).phase(d.others.len() == 1 || on);
            let w = ui.measure(&o.label, st, Some(260.0)).0;
            ui.label(x, 24.0, &o.label, st, Some(260.0));
            if d.others.len() > 1 {
                if on {
                    ui.paint(|pm, _| fill(pm, x, 48.0, w, 2.0, GOLD));
                }
                ui.hit(x - 8.0, 14.0, w + 16.0, 38.0, format!("one:{i}"));
            }
            x += w + 26.0;
        }
        let (m, _) = d.looks(&s);
        let says = if s.on { format!("{} × {}  {}", m.w, m.h, hz(m.hz)) } else { "Off".into() };
        crate::panels::phase::right(ui, W - PAD, 25.0, &says, MUT);
    }

    fn tiles(&mut self, ui: &mut Ui, st: &State) {
        let is = self.monitor(st).map(|s| st.displays.plan(s).how);
        let hot = st.displays.pick.or(self.hot);
        let w = (IN - 30.0) / 4.0;
        for (i, how) in How::ALL.into_iter().enumerate() {
            let (x, y) = (PAD + i as f32 * (w + 10.0), TILE_Y);
            let id = format!("how:{}", how.word());
            let k = if is.is_some() { kit::hover(ui, &id, x, y, w, TILE_H).1 } else { 0.0 };
            let on = ui.ease(&format!("on:{id}"), if is == Some(how) { 1.0 } else { 0.0 }, 140).clamp(0.0, 1.0);
            let c = kit::mix(kit::mix(MUT, FG, k), GOLD, on);
            let c = if is.is_some() { c } else { MUT.a(0.35) };
            ui.paint(|pm, _| {
                rrect(pm, x, y, w, TILE_H, 10.0, kit::mix(FG.a(0.035 + 0.04 * k), GOLD.a(0.09), on));
                if hot == Some(how) || self.line.is_none() && hot.is_none() && is == Some(how) {
                    kit::focus(pm, x, y, w, TILE_H, 10.0);
                }
                picture(pm, (x + (w - 26.0 * 3.4) / 2.0).round(), y + 18.0, how, c);
            });
            let st = Style::new(14.0, c).phase(is == Some(how)).center();
            ui.label(x, y + 62.0, how.says(), st, Some(w));
            // Going to be done: a line that fills up under it.
            if is.is_some() {
                ui.hit(x, y, w, TILE_H, id);
            }
        }
    }

    fn map(&mut self, ui: &mut Ui, st: &State) {
        let rects = self.rects(st);
        let k = measure(&rects.iter().map(|r| r.0).collect::<Vec<_>>());
        ui.paint(|pm, _| {
            rrect(pm, PAD, MAP_Y, IN, MAP_H, 12.0, Rgba::hex(0x0c0b14));
            let mut v = vec![];
            let mut y = MAP_Y + 9.0;
            while y < MAP_Y + MAP_H - 6.0 {
                let mut x = PAD + 10.0;
                while x < PAD + IN - 6.0 {
                    v.push((x, y));
                    x += 12.0;
                }
                y += 12.0;
            }
            draw::dots(pm, &v, 1.6, FG.a(0.07), 0.0, 1);
        });
        let laptop = rects[0].0;
        let (ox, oy) = (PAD + IN / 2.0 - laptop.w as f32 * k / 2.0, MAP_Y + MAP_H / 2.0 - laptop.h as f32 * k / 2.0);
        let held = self.held.clone();
        // (Those with the laptop's picture are behind it.)
        let how_of = |i: usize, s: &Screen| if i == 0 { How::Extend } else { st.displays.plan(s).how };
        let mut order: Vec<usize> = (0..rects.len()).collect();
        order.sort_by_key(|i| how_of(*i, &rects[*i].1) != How::Mirror);
        for i in order {
            let (r, s) = &rects[i];
            let how = how_of(i, s);
            let r = if how == How::Mirror { &laptop } else { r };
            let (w, h) = ((r.w as f32 * k).round(), (r.h as f32 * k).round());
            let mut to = (ox + r.x as f32 * k, oy + r.y as f32 * k);
            if how == How::Mirror {
                // The same picture: one behind the other.
                to = (ox + 12.0 * i as f32, oy - 12.0 * i as f32);
            }
            let g = self.at.entry(s.name.clone()).or_insert_with(|| (Glide::still(to.0), Glide::still(to.1)));
            let mine = held.as_ref().is_some_and(|h| h.0 == s.name);
            if !mine && ((g.0.end() - to.0).abs() > 0.1 || (g.1.end() - to.1).abs() > 0.1) {
                g.0.toward(to.0, ui.now, 170);
                g.1.toward(to.1, ui.now, 170);
            }
            let (x, y) = (g.0.get(ui.now).round(), g.1.get(ui.now).round());
            let dark = if i == 0 { st.displays.others.iter().any(|o| st.displays.plan(o).how == How::Monitor) } else { how == How::Laptop };
            let me = i > 0 && self.monitor(st).is_some_and(|m| m.name == s.name);
            let hot = ui.hovered(x, y, w, h) && i > 0 && how == How::Extend || mine;
            let hot = ui.ease(&format!("map:{}", s.name), if hot { 1.0 } else { 0.0 }, 120);
            let c = if i == 0 { LILAC } else if me { GOLD } else { MUT };
            let c = if dark { FG.a(0.2) } else { c };
            // Where it will be if it is let go of now.
            if mine {
                let want = self.want(s, k, (ox, oy));
                let l = super::place::beside(want, &st.displays.around(s));
                let (lx, ly) = (ox + l.x as f32 * k, oy + l.y as f32 * k);
                ui.paint(|pm, _| rrect(pm, lx.round(), ly.round(), w, h, 4.0, GOLD.a(0.12)));
            }
            ui.paint(|pm, _| {
                rrect(pm, x, y, w, h, 3.0, GLASS.a(if mine { 0.75 } else { 0.95 }));
                rrect(pm, x, y, w, h, 3.0, c.a(c.3 * (0.05 + 0.07 * hot)));
                outline(pm, (x, y, w, h), c.a(c.3 * (0.75 + 0.25 * hot)));
            });
            if how != How::Mirror {
                let look = Style::new(13.0, if dark { FG.a(0.35) } else { FG }).phase(false).center();
                let same = i == 0 && st.displays.others.iter().any(|o| st.displays.plan(o).how == How::Mirror);
                ui.label(x + 4.0, y + h / 2.0 - 9.0, if same { "Same picture" } else { &s.label }, look, Some(w - 8.0));
            }
            if i > 0 && how == How::Extend {
                ui.hit(x, y, w, h, format!("map:{}", s.name));
            }
        }
    }

    /// Where the one in hand is, in the layout.
    fn want(&self, s: &Screen, k: f32, (ox, oy): (f32, f32)) -> Rect {
        let (x, y) = self.at.get(&s.name).map_or((0.0, 0.0), |g| (g.0.end(), g.1.end()));
        let (m, sc) = (s.mode, s.scale);
        size(m, sc).at(((x - ox) / k).round() as i32, ((y - oy) / k).round() as i32)
    }

    fn rows(&mut self, ui: &mut Ui, st: &State) {
        let Some(s) = self.monitor(st).cloned() else { return };
        let (m, k) = st.displays.looks(&s);
        for (i, line) in self.lines(st).into_iter().enumerate() {
            let y = ROWS_Y + i as f32 * kit::STEP;
            let on = self.line == Some(line);
            if on {
                ui.paint(|pm, _| rrect(pm, PAD, y, IN, kit::ROW, kit::ROW_R, FG.a(0.06)));
            }
            let name = match line {
                Line::Size => "Resolution",
                Line::Rate => "Refresh rate",
                Line::Scale => "Scale",
                Line::Light => "Brightness",
                Line::Level => "Line up by eye",
            };
            label(ui, PAD + 11.0, y + 9.0, 200.0, name, 15.0, if on { FG } else { MUT }, false);
            if line == Line::Light {
                let v = st.displays.light.get(&s.name).copied().unwrap_or(0.0);
                let x = W - PAD - 11.0 - 300.0;
                ui.paint(|pm, _| crate::ui::dots::meter(pm, x, y + 15.0, v, 25, 9.0, 3.0, GOLD));
                ui.hit(x, y + 4.0, 300.0, 30.0, "light");
                continue;
            }
            if line == Line::Level {
                kit::button(ui, W - PAD - 11.0 - 118.0, y + 2.0, 118.0, "Show the bar", "level", false);
                continue;
            }
            let (value, at, n) = match line {
                Line::Size => {
                    let all = sizes(&s);
                    let at = all.iter().position(|a| *a == (m.w, m.h)).unwrap_or(0);
                    (format!("{} × {}", m.w, m.h), all.len() - 1 - at, all.len())
                }
                Line::Rate => {
                    let all = rates(&s, m);
                    (hz(m.hz), all.iter().position(|a| (a.hz - m.hz).abs() < 0.2).unwrap_or(0), all.len())
                }
                _ => {
                    let all = scales(m);
                    (scaled(k), all.iter().position(|a| (a - k).abs() < 0.01).unwrap_or(0), all.len())
                }
            };
            let right = W - PAD - 11.0;
            let mid = right - 104.0;
            let vs = Style::new(15.0, FG).phase(false).center();
            ui.label(mid - 70.0, y + 9.0, &value, vs, Some(140.0));
            for (by, x, can) in [(-1, mid - 90.0, at > 0), (1, right - 14.0, at + 1 < n)] {
                let id = format!("step:{by}:{}", name);
                let k = if can { kit::hover(ui, &id, x - 15.0, y + 2.0, 30.0, 34.0).1 } else { 0.0 };
                let c = if can { kit::mix(MUT, GOLD, k) } else { FG.a(0.14) };
                let cy = y + 19.0;
                let d = by as f32;
                ui.paint(|pm, _| draw::dots(pm, &[(x - 3.0 * d - 1.3, cy - 7.3), (x - 1.3, cy - 4.3), (x + 3.0 * d - 1.3, cy - 1.3), (x - 1.3, cy + 1.7), (x - 3.0 * d - 1.3, cy + 4.7)], 2.8, c, 0.0, 1));
                if can {
                    ui.hit(x - 15.0, y + 2.0, 30.0, 34.0, id);
                }
            }
        }
    }

    fn hit(&self, x: f32, y: f32) -> Option<&Hit> {
        self.hits.iter().rev().find(|h| h.contains(x, y))
    }

    fn shine(&mut self, cx: &mut Cx, x: f32) {
        let (Some(h), Some(s)) = (self.hits.iter().find(|h| h.id == "light"), self.monitor(cx.st)) else { return };
        let to = ((x - h.x) / h.w).clamp(0.0, 1.0);
        cx.out.push(Out::Displays(Ask::Light(s.name.clone(), to)));
    }

    fn click(&mut self, cx: &mut Cx, id: &str) {
        match id {
            "keep" => cx.out.push(Out::Displays(Ask::Keep)),
            "level" => self.level(cx),
            "undo" => cx.out.push(Out::Displays(Ask::Back)),
            _ => {}
        }
        if let Some(how) = id.strip_prefix("how:").and_then(How::parse) {
            self.line = None;
            self.choose(cx, how);
        }
        if let Some(i) = id.strip_prefix("one:").and_then(|i| i.parse().ok()) {
            self.which = i;
            self.line = None;
        }
        if let Some((by, name)) = id.strip_prefix("step:").and_then(|s| s.split_once(':')) {
            let line = match name {
                "Resolution" => Line::Size,
                "Scale" => Line::Scale,
                _ => Line::Rate,
            };
            self.line = Some(line);
            self.step(cx, line, by.parse().unwrap_or(0));
        }
    }
}

/// Every size it has, the largest first.
fn sizes(s: &Screen) -> Vec<(i32, i32)> {
    let mut v: Vec<(i32, i32)> = s.modes.iter().map(|m| (m.w, m.h)).collect();
    v.dedup();
    if v.is_empty() {
        v.push((s.mode.w, s.mode.h));
    }
    v
}

/// Its rates at that size, the slowest first.
fn rates(s: &Screen, m: Mode) -> Vec<Mode> {
    let mut v: Vec<Mode> = s.modes.iter().filter(|x| (x.w, x.h) == (m.w, m.h)).copied().collect();
    v.reverse();
    if v.is_empty() {
        v.push(m);
    }
    v
}

impl View for Sheet {
    fn spec(&self) -> Spec {
        Spec { layer: Layer::Overlay, anchor: Anchor::empty(), exclusive: -1, keyboard: KeyboardInteractivity::Exclusive, namespace: NAME, margin: (0, 0, 0, 0) }
    }

    fn size(&mut self, cx: &mut Cx) -> (u32, u32) {
        // (As tall as it can get: a surface that changes its size flickers.)
        let rows = if cx.st.displays.others.is_empty() { 12.0 } else { 14.0 + 5.0 * kit::STEP };
        (W as u32, (ROWS_Y + rows).ceil() as u32)
    }

    fn draw(&mut self, cx: &mut Cx, pm: &mut Canvas) {
        self.due(cx);
        let since = *self.since.get_or_insert(cx.now);
        let p = crate::ui::anim::t(since, cx.now, 140);
        let Some(mut c) = Canvas::new(pm.width(), pm.height()) else { return };
        let n = self.lines(cx.st).len();
        let h = if n == 0 { ROWS_Y + 12.0 } else { ROWS_Y + n as f32 * kit::STEP + 14.0 };
        let mut tweens = std::mem::take(&mut self.tweens);
        let mut ui = Ui::new(Some(&mut c), cx.text, 0.0, 0.0, W, self.pointer);
        ui.anim = Some(&mut tweens);
        ui.now = cx.now;
        let h = ui.ease("height", h, 160).round().min(pm.height() as f32);
        ui.paint(|pm, _| {
            rrect(pm, 0.0, 0.0, W, h, 16.0, GLASS);
            rrect_border(pm, 0.0, 0.0, W, h, 16.0, FG.a(0.14));
        });
        self.head(&mut ui, cx.st);
        self.tiles(&mut ui, cx.st);
        self.map(&mut ui, cx.st);
        self.rows(&mut ui, cx.st);
        self.hits = ui.hits;
        self.tweens = tweens;
        if let Some((_, _, until)) = &cx.st.displays.trial {
            // (The seconds, as they go by.)
            let left = until.saturating_duration_since(cx.now).as_millis() as u64;
            cx.out.push(Out::Wake(left % 1000 + 5));
        }
        let pp = PixmapPaint { opacity: out_cubic(p), ..Default::default() };
        pm.draw_canvas(0, (-8.0 * (1.0 - out_cubic(p))).round() as i32, &c, &pp, Transform::identity());
    }

    fn pointer(&mut self, cx: &mut Cx, ev: &Pointer) {
        match *ev {
            Pointer::Enter(x, y) | Pointer::Motion(x, y) => {
                self.pointer = Some((x, y));
                if let Some((name, dx, dy)) = self.held.clone() {
                    self.at.insert(name, (Glide::still(x - dx), Glide::still(y - dy)));
                }
                if self.pressed.as_deref() == Some("light") {
                    self.shine(cx, x);
                }
            }
            Pointer::Leave => self.pointer = None,
            Pointer::Press { x, y, button: BTN_LEFT } => {
                let hit = self.hit(x, y).cloned();
                self.pressed = hit.as_ref().map(|h| h.id.clone());
                if let Some((h, name)) = hit.as_ref().and_then(|h| Some((h, h.id.strip_prefix("map:")?))) {
                    self.which = cx.st.displays.others.iter().position(|s| s.name == name).unwrap_or(0);
                    self.held = Some((name.to_string(), x - h.x, y - h.y));
                }
                if self.pressed.as_deref() == Some("light") {
                    self.line = Some(Line::Light);
                    self.shine(cx, x);
                }
            }
            Pointer::Release { x, y, button: BTN_LEFT } => {
                if let Some((name, ..)) = self.held.take() {
                    let rects = self.rects(cx.st);
                    let k = measure(&rects.iter().map(|r| r.0).collect::<Vec<_>>());
                    let l = rects[0].0;
                    let o = (PAD + IN / 2.0 - l.w as f32 * k / 2.0, MAP_Y + MAP_H / 2.0 - l.h as f32 * k / 2.0);
                    if let Some(s) = cx.st.displays.others.iter().find(|s| s.name == name).cloned() {
                        let was = cx.st.displays.stands(&s);
                        let want = self.want(&s, k, o);
                        // (Only taken hold of, it stays.)
                        let moved = (want.x - was.x).abs() as f32 * k > 1.5 || (want.y - was.y).abs() as f32 * k > 1.5;
                        if moved && cx.st.displays.put(&s, want.at(want.x, want.y)) != was {
                            cx.out.push(Out::Displays(Ask::Commit));
                        }
                    }
                }
                let on = self.hit(x, y).map(|h| h.id.clone());
                if let Some(id) = self.pressed.take().filter(|p| on.as_ref() == Some(p)) {
                    self.click(cx, &id);
                }
            }
            Pointer::Scroll { x, y, dir } => {
                // Over a line: its value.
                let i = ((y - ROWS_Y) / kit::STEP).floor();
                let line = self.lines(cx.st).get(i.max(0.0) as usize).copied().filter(|_| i >= 0.0 && x > W / 2.0);
                if let Some(l) = line {
                    self.step(cx, l, dir);
                }
            }
            _ => {}
        }
        cx.out.push(Out::Changed);
    }

    fn key(&mut self, cx: &mut Cx, k: &Key) {
        let trial = cx.st.displays.trial.is_some();
        let lines = self.lines(cx.st);
        let at = self.line.and_then(|l| lines.iter().position(|x| *x == l));
        let is = self.monitor(cx.st).map(|s| cx.st.displays.plan(s).how);
        match k.code {
            // (What is only being tried is not kept.)
            keys::ESC if trial => cx.out.extend([Out::Displays(Ask::Back), Out::Away]),
            keys::ESC => cx.out.push(Out::Away),
            // A step not taken yet is, now.
            keys::ENTER | keys::KPENTER | keys::SPACE if self.later.is_some() => {
                self.later.iter_mut().for_each(|l| l.0 = cx.now);
                self.due(cx);
            }
            keys::ENTER | keys::KPENTER | keys::SPACE if !trial && self.line == Some(Line::Level) => self.level(cx),
            keys::ENTER | keys::KPENTER if trial => cx.out.push(Out::Displays(Ask::Keep)),
            keys::ENTER | keys::KPENTER | keys::SPACE => match (cx.st.displays.pick.or(self.hot), at) {
                (Some(how), None) if is.is_some() => self.choose(cx, how),
                _ => cx.out.push(Out::Close),
            },
            keys::LEFT | keys::H if k.shift => self.put(cx, Side::Left),
            keys::RIGHT | keys::L if k.shift => self.put(cx, Side::Right),
            keys::UP | keys::K if k.shift => self.put(cx, Side::Above),
            keys::DOWN | keys::J if k.shift => self.put(cx, Side::Below),
            keys::LEFT | keys::RIGHT | keys::H | keys::L => {
                let by = if matches!(k.code, keys::LEFT | keys::H) { -1 } else { 1 };
                match (self.line, is) {
                    (Some(l), _) => self.step(cx, l, by),
                    (None, Some(is)) => {
                        let i = How::ALL.iter().position(|h| *h == self.hot.unwrap_or(is)).unwrap_or(0) as i32;
                        self.hot = Some(How::ALL[(i + by).rem_euclid(4) as usize]);
                    }
                    _ => {}
                }
            }
            keys::DOWN | keys::J => {
                self.hot = None;
                self.line = lines.get(at.map_or(0, |i| i + 1)).copied().or(self.line);
            }
            keys::UP | keys::K => self.line = at.and_then(|i| i.checked_sub(1)).map(|i| lines[i]),
            keys::TAB => {
                self.which = (self.which + 1) % cx.st.displays.others.len().max(1);
                self.line = None;
            }
            _ => {}
        }
        cx.out.push(Out::Changed);
    }

    fn animating(&self, now: Instant) -> bool {
        self.since.is_some_and(|s| crate::ui::anim::t(s, now, 140) < 1.0) || self.tweens.busy(now) || self.at.values().any(|g| g.0.busy(now) || g.1.busy(now))
    }

    fn clickable(&self, x: f32, y: f32) -> bool {
        self.hit(x, y).is_some()
    }

    fn hits(&self) -> &[Hit] {
        &self.hits
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::text::Text;

    struct Desk {
        st: State,
        text: Text,
        v: Sheet,
        now: Instant,
        asked: Vec<Out>,
    }

    impl Desk {
        fn new() -> Desk {
            let mut st = State::default();
            super::super::demo(&mut st);
            Desk { st, text: Text::default(), v: Sheet::default(), now: Instant::now(), asked: vec![] }
        }
        fn with(&mut self, f: impl FnOnce(&mut Sheet, &mut Cx)) {
            let mut out = vec![];
            let mut cx = Cx { st: &mut self.st, text: &mut self.text, out: &mut out, now: self.now, screen_w: 1920.0, screen_h: 1080.0 };
            f(&mut self.v, &mut cx);
            self.asked.extend(out.into_iter().filter(|o| matches!(o, Out::Displays(_) | Out::Close | Out::Away)));
        }
        /// A second later, drawn: `name` is a picture to look at.
        fn look(&mut self, name: &str) {
            self.now += Duration::from_secs(1);
            let mut keep = None;
            self.with(|v, cx| {
                let (w, h) = v.size(cx);
                for ms in [0, 400] {
                    cx.now += Duration::from_millis(ms);
                    let mut pm = Canvas::Cpu(tiny_skia::Pixmap::new(w, h).unwrap());
                    v.draw(cx, &mut pm);
                    keep = Some(pm);
                }
            });
            self.now += Duration::from_millis(400);
            if let Some(d) = std::env::var_os("DOTSHELL_LOOK").filter(|_| !name.is_empty()) {
                keep.unwrap().pixmap().unwrap().save_png(std::path::PathBuf::from(d).join(format!("displays-{name}.png"))).unwrap();
            }
        }
        fn mid(&self, id: &str) -> (f32, f32) {
            let h = self.v.hits.iter().find(|h| h.id == id).unwrap_or_else(|| panic!("no {id}"));
            (h.x + h.w / 2.0, h.y + h.h / 2.0)
        }
        fn press(&mut self, id: &str) {
            let (x, y) = self.mid(id);
            self.with(|v, cx| {
                v.pointer(cx, &Pointer::Press { x, y, button: BTN_LEFT });
                v.pointer(cx, &Pointer::Release { x, y, button: BTN_LEFT });
            });
            self.look("");
        }
        fn key(&mut self, code: u32, shift: bool) {
            self.with(|v, cx| v.key(cx, &Key { code, shift, ..Default::default() }));
            self.look("");
        }
        fn plan(&self) -> Plan {
            self.st.displays.plan(&self.st.displays.others[0])
        }
        fn asks(&mut self) -> Vec<String> {
            std::mem::take(&mut self.asked).iter().map(|o| format!("{o:?}")).collect()
        }
    }

    #[test]
    fn the_monitor_is_dragged_round_the_laptop() {
        let mut d = Desk::new();
        d.look("extend");
        let (x, y) = d.mid("map:HDMI-A-1");
        d.with(|v, cx| {
            v.pointer(cx, &Pointer::Press { x, y, button: BTN_LEFT });
            v.pointer(cx, &Pointer::Motion(x - 260.0, y + 12.0));
        });
        d.look("drag");
        d.with(|v, cx| v.pointer(cx, &Pointer::Release { x: x - 260.0, y: y + 12.0, button: BTN_LEFT }));
        let at = d.plan().at.unwrap();
        assert_eq!(at.0, -2560, "on the laptop's left now");
        assert_eq!(d.asks(), ["Displays(Commit)"]);
        d.look("left");
        // Only taken hold of, nothing is done.
        d.press("map:HDMI-A-1");
        assert!(d.asks().is_empty() && d.plan().at == Some(at));
        d.key(keys::UP, true);
        assert_eq!(d.plan().at.unwrap().1, -1440);
        d.look("above");
    }

    #[test]
    fn one_of_the_four_is_chosen() {
        let mut d = Desk::new();
        d.look("");
        d.press("how:mirror");
        assert_eq!((d.plan().how, d.asks().len()), (How::Mirror, 1));
        d.look("mirror");
        // By keys: only once it is meant.
        d.key(keys::RIGHT, false);
        d.key(keys::RIGHT, false);
        assert!(d.asks().is_empty());
        d.key(keys::ENTER, false);
        assert_eq!((d.plan().how, d.asks().len()), (How::Laptop, 1));
        d.look("laptop");
        d.press("how:monitor");
        d.look("monitor");
        d.key(keys::ENTER, false);
        assert_eq!(d.asks(), ["Displays(Commit)", "Close"]);
    }

    #[test]
    fn a_size_is_tried_and_a_scale_is_not() {
        let mut d = Desk::new();
        d.look("");
        d.press("step:1:Scale");
        assert_eq!((d.plan().scale, d.asks()), (Some(1.25), vec!["Displays(Commit)".to_string()]));
        // Three steps in a row are one change, and back is back to before them.
        let was = d.plan();
        d.with(|v, cx| (0..3).for_each(|_| v.step(cx, Line::Size, -1)));
        assert!(d.asks().is_empty(), "it waits for the last of them");
        d.look("");
        assert_eq!(d.plan().mode.unwrap().w, 1280);
        let asked = std::mem::take(&mut d.asked);
        assert!(matches!(&asked[..], [Out::Displays(Ask::Try(k, p))] if k.starts_with("Dell") && *p == was), "{asked:?}");
        d.st.displays.trial = Some(("Dell".into(), was, d.now + Duration::from_secs(10)));
        d.look("trial");
        d.press("undo");
        d.key(keys::ENTER, false);
        d.key(keys::ESC, false);
        assert_eq!(d.asks(), ["Displays(Back)", "Displays(Keep)", "Displays(Back)", "Away"]);
        // Enter does not wait for the pause after a step, nor lose it.
        d.st.displays.trial = None;
        let was = d.plan();
        d.with(|v, cx| v.step(cx, Line::Size, 1));
        assert_eq!(d.st.displays.step, Some((d.st.displays.others[0].key.clone(), was)));
        d.with(|v, cx| v.key(cx, &Key { code: keys::ENTER, ..Default::default() }));
        let asked = std::mem::take(&mut d.asked);
        assert!(asked.iter().any(|o| matches!(o, Out::Displays(Ask::Try(_, p)) if *p == was)) && !asked.iter().any(|o| matches!(o, Out::Close)), "{asked:?}");
        assert_eq!(d.st.displays.step, None);
    }

    #[test]
    fn nothing_plugged_in_is_no_trouble() {
        let mut d = Desk::new();
        d.st.displays.others.clear();
        d.look("none");
        for k in [keys::LEFT, keys::DOWN, keys::UP, keys::TAB] {
            d.key(k, false);
            d.key(k, true);
        }
        d.key(keys::ENTER, false);
        assert_eq!(d.asks(), ["Close"]);
    }
}
