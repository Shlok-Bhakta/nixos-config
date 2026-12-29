// One bar across two screens that stand side by side. Each screen draws its
// half, as thick as the other's on a ruler; where the halves do not meet, one
// of them is pulled until they do, and the monitor goes where that says it is.
// (Their pixels may differ in size: then it is so at the bar's height, and
// less so further away from it.)
use super::place::{Rect, Side};
use super::{Ask, Displays, How, Screen};
use crate::app::{App, Kind};
use crate::gfx::Canvas;
use crate::panels::kit::{self, FG, GLASS, GOLD, MUT};
use crate::ui::anim::Tweens;
use crate::ui::text::Style;
use crate::ui::{draw, fill, rrect, rrect_border, Hit, Ui};
use crate::view::{keys, out_cubic, Cx, Key, Out, Pointer, Spec, View, BTN_LEFT};
use smithay_client_toolkit::reexports::protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::Shape;
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::time::Instant;
use tiny_skia::{PixmapPaint, Transform};

pub const NAME: &str = "dotshell-level";
/// So large are the dots of the bar, and so far apart, in millimetres.
const DOT: f32 = 2.1;
const PITCH: f32 = 3.0;
/// And its light goes so far.
const GLOW: f32 = 9.0;
/// It glows up to so far from the edge between, of its length.
const REACH: f32 = 1.0;
const LIGHTS_MS: u64 = 450;
/// In so many steps.
const SHADES: usize = 10;
const COMES_MS: u64 = 140;

const CARD: (f32, f32) = (430.0, 158.0);

/// Half of the bar: whose, and how far down that screen it is (or how far to
/// the right, on screens one above the other).
#[derive(Clone, PartialEq, Debug)]
pub struct Half {
    pub name: String,
    rect: Rect,
    pub at: i32,
    /// A pixel of the layout, in millimetres.
    mm: f32,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Level {
    key: String,
    /// The monitor's, and that of what it stands against.
    pub halves: [Half; 2],
    side: Side,
    /// The half the arrow keys move: the last one touched.
    last: usize,
}

impl Side {
    /// Beside each other: the bar lies.
    fn lies(self) -> bool {
        matches!(self, Side::Left | Side::Right)
    }
}

/// Every screen it could stand against, the laptop first.
fn neighbours<'a>(d: &'a Displays, s: &Screen) -> Vec<(&'a Screen, Rect)> {
    let laptop = d.laptop.iter().filter(|l| l.on).map(|l| (l, l.rect().at(0, 0)));
    laptop.chain(d.others.iter().filter(|o| o.name != s.name && o.on && d.plan(o).how == How::Extend).map(|o| (o, d.stands(o)))).collect()
}

/// What this one stands against, and on which side of it.
pub fn mate<'a>(d: &'a Displays, s: &Screen) -> Option<(&'a Screen, Rect, Side)> {
    if !s.on || s.mirror || d.plan(s).how != How::Extend {
        return None;
    }
    let r = d.stands(s);
    neighbours(d, s).into_iter().find_map(|(o, at)| Some((o, at, r.against(&at)?)))
}

impl Level {
    pub fn new(d: &Displays, s: &Screen) -> Option<Level> {
        let (o, at, side) = mate(d, s)?;
        let r = d.stands(s);
        let half = |s: &Screen, rect: Rect| {
            let (mm, px) = if side.lies() { (s.mm.1, rect.h) } else { (s.mm.0, rect.w) };
            // (One that does not say how large it is: a usual one.)
            let mm = if mm > 0 && px > 0 { (mm as f32 / px as f32).clamp(0.05, 1.5) } else { 0.25 };
            Half { name: s.name.clone(), rect, at: 0, mm }
        };
        let mut l = Level { key: s.key.clone(), halves: [half(s, r), half(o, at)], side, last: 0 };
        // In the middle of the edge they share, where they are level as it is.
        let (a, b) = if side.lies() { ((r.y, r.h), (at.y, at.h)) } else { ((r.x, r.w), (at.x, at.w)) };
        let mid = (a.0.max(b.0) + (a.0 + a.1).min(b.0 + b.1)) / 2;
        (l.halves[0].at, l.halves[1].at) = (mid - a.0, mid - b.0);
        Some(l)
    }

    fn long(&self, who: usize) -> i32 {
        let r = self.halves[who].rect;
        if self.side.lies() { r.h } else { r.w }
    }

    fn to(&mut self, who: usize, at: i32) -> bool {
        let at = at.clamp(0, self.long(who));
        self.last = who;
        std::mem::replace(&mut self.halves[who].at, at) != at
    }

    /// Where the monitor is, if the bar is whole now.
    fn says(&self) -> Rect {
        let [m, o] = &self.halves;
        m.rect.level(m.at, self.side, &o.rect, o.at)
    }

    /// Which half this screen has.
    fn half(&self, monitor: &str) -> Option<usize> {
        self.halves.iter().position(|h| h.name == monitor)
    }
}

/// The sheet goes, and the bar is there on both screens.
pub fn open(app: &mut App, name: &str) {
    app.close_kind(Kind::Sheet);
    let d = &app.st.displays;
    let Some(l) = d.others.iter().find(|s| s.name == name).and_then(|s| Level::new(d, s)) else { return };
    let outs: Vec<_> = l.halves.iter().filter_map(|h| Some((h.name.clone(), app.output_named(&h.name)?))).collect();
    if outs.len() < 2 {
        return;
    }
    app.st.displays.level = Some(l);
    for (name, out) in outs {
        app.open(Kind::Sheet, out, Box::new(Bar::new(name)));
    }
    app.grab_for(Kind::Sheet);
}

/// The bar is whole: the monitor stands there.
pub fn done(app: &mut App) {
    let Some(l) = app.st.displays.level.take() else { return };
    app.close_kind(Kind::Sheet);
    settle(&mut app.st.displays, &l);
    super::commit(app);
    crate::tip::say(app, "Lined up");
}

fn settle(d: &mut Displays, l: &Level) {
    let Some(s) = d.others.iter().find(|s| s.key == l.key).cloned() else { return };
    let is = l.says();
    // (Not over a third one, though: then as near as it goes.)
    if d.around(&s).iter().any(|o| is.meets(o)) {
        d.put(&s, is);
    } else {
        d.change(&l.key, |p| p.at = Some((is.x, is.y)));
    }
}

pub struct Bar {
    monitor: String,
    since: Option<Instant>,
    hits: Vec<Hit>,
    tweens: Tweens,
    pointer: Option<(f32, f32)>,
    pressed: Option<String>,
    /// How far from the middle of the bar it was taken hold of.
    held: Option<f32>,
    lies: bool,
}

impl Bar {
    pub fn new(monitor: String) -> Bar {
        Bar { monitor, since: None, hits: vec![], tweens: Tweens::default(), pointer: None, pressed: None, held: None, lies: true }
    }

    fn button(&self, x: f32, y: f32) -> Option<&Hit> {
        self.hits.iter().rev().find(|h| h.contains(x, y))
    }

    fn along(&self, x: f32, y: f32) -> f32 {
        if self.lies { y } else { x }
    }

    fn card(&self, w: f32, h: f32) -> (f32, f32) {
        // (Out of the bar's way as it comes.)
        let (cx, cy) = if self.lies { (0.5, 0.74) } else { (0.78, 0.5) };
        ((w * cx - CARD.0 / 2.0).min(w - CARD.0 - 12.0).max(0.0).round(), (h * cy - CARD.1 / 2.0).min(h - CARD.1 - 12.0).max(0.0).round())
    }
}

impl View for Bar {
    fn spec(&self) -> Spec {
        Spec { layer: Layer::Overlay, anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT, exclusive: -1, keyboard: KeyboardInteractivity::Exclusive, namespace: NAME, margin: (0, 0, 0, 0) }
    }

    fn size(&mut self, _: &mut Cx) -> (u32, u32) {
        (0, 0)
    }

    fn draw(&mut self, cx: &mut Cx, pm: &mut Canvas) {
        let Some(l) = cx.st.displays.level.as_ref() else { return };
        let Some(who) = l.half(&self.monitor) else { return };
        self.lies = l.side.lies();
        let (w, h) = (pm.width() as f32, pm.height() as f32);
        let since = *self.since.get_or_insert(cx.now);
        let p = out_cubic(crate::ui::anim::t(since, cx.now, COMES_MS));
        fill(pm, 0.0, 0.0, w, h, GLASS.a(0.78 * p));

        let me = &l.halves[who];
        let (len, at) = (if self.lies { w } else { h }, me.at as f32);
        // Dots, as large and as far apart as the other's on a ruler. (Whole
        // pixels, and an even number: its middle is where it says it is.)
        let pitch = (PITCH / me.mm).round().max(4.0);
        let dot = (DOT / me.mm / 2.0).round().clamp(1.0, pitch / 2.0 - 1.0) * 2.0;
        let put = |along: f32, across: f32| if self.lies { (along - dot / 2.0, across - dot / 2.0) } else { (across - dot / 2.0, along - dot / 2.0) };
        // They are counted from the edge between the two, and go on over there.
        let ends = matches!((l.side, who), (Side::Left, 0) | (Side::Right, 1) | (Side::Above, 0) | (Side::Below, 1));
        let held = self.tweens.get("held", if self.held.is_some() { 1.0 } else { 0.0 }, cx.now, 160).clamp(0.0, 1.0);
        let lit = crate::ui::anim::t(since, cx.now, LIGHTS_MS) * (REACH + 0.25);
        let (mut mid, mut out) = (vec![vec![]; SHADES], vec![vec![]; SHADES]);
        for i in 0..((len / pitch) as usize + 1) {
            let d = (i as f32 + 0.5) * pitch;
            if d > len {
                break;
            }
            // Brightest where they meet; it lights up from there.
            let far = d / len;
            let k = (1.0 - far / REACH).max(0.0).powf(1.6) * ((lit - far) / 0.25).clamp(0.0, 1.0);
            let shade = (k * (SHADES - 1) as f32).round() as usize;
            let along = if ends { len - d } else { d };
            mid[shade].push(put(along, at));
            out[shade].extend([put(along, at - pitch), put(along, at + pitch)]);
        }
        for i in 0..SHADES {
            let k = i as f32 / (SHADES - 1) as f32;
            let c = kit::mix(GOLD, FG, 0.35 * k * held);
            // (Its light first: it is under all three rows.)
            draw::dots_k(pm, &mid[i], dot, c.a((0.5 + 0.5 * k) * p), GLOW / me.mm * k, (2.4 + 1.2 * held) * k);
            draw::dots(pm, &out[i], dot, c.a((0.14 + (0.3 + 0.25 * held) * k) * p), 0.0, 1);
        }

        let uneven = (l.halves[0].mm / l.halves[1].mm).ln().abs() > 0.08;
        let Some(mut c) = Canvas::new(CARD.0 as u32, CARD.1 as u32) else { return };
        let (ox, oy) = self.card(w, h);
        let mut tweens = std::mem::take(&mut self.tweens);
        let mut ui = Ui::new(Some(&mut c), cx.text, 0.0, 0.0, CARD.0, self.pointer.map(|(x, y)| (x - ox, y - oy)));
        ui.anim = Some(&mut tweens);
        ui.now = cx.now;
        ui.paint(|pm, _| {
            rrect(pm, 0.0, 0.0, CARD.0, CARD.1, 16.0, GLASS);
            rrect_border(pm, 0.0, 0.0, CARD.0, CARD.1, 16.0, FG.a(0.14));
        });
        ui.label(22.0, 20.0, "Drag until the bar is one straight line", Style::new(16.0, FG).phase(true), Some(CARD.0 - 44.0));
        let says = if uneven { "Exact where the bar is, so put it where you cross over most." } else { "Either half moves. The arrow keys nudge it." };
        ui.label(22.0, 50.0, says, Style::new(13.0, MUT).phase(false).lines(2).line(18.0), Some(CARD.0 - 44.0));
        kit::button(&mut ui, CARD.0 - 22.0 - 92.0, CARD.1 - 20.0 - kit::PILL, 92.0, "Done", "done", true);
        kit::button(&mut ui, CARD.0 - 22.0 - 92.0 - 102.0, CARD.1 - 20.0 - kit::PILL, 92.0, "Cancel", "cancel", false);
        self.hits = ui.hits;
        self.hits.iter_mut().for_each(|h| (h.x, h.y) = (h.x + ox, h.y + oy));
        self.tweens = tweens;
        pm.draw_canvas(ox as i32, oy as i32, &c, &PixmapPaint { opacity: p, ..Default::default() }, Transform::identity());
    }

    fn pointer(&mut self, cx: &mut Cx, ev: &Pointer) {
        let Some(l) = cx.st.displays.level.as_mut() else { return };
        let Some(who) = l.half(&self.monitor) else { return };
        match *ev {
            Pointer::Enter(x, y) | Pointer::Motion(x, y) => {
                self.pointer = Some((x, y));
                if let Some(off) = self.held {
                    l.to(who, (self.along(x, y) - off).round() as i32);
                }
            }
            Pointer::Leave => self.pointer = None,
            Pointer::Press { x, y, button: BTN_LEFT } => {
                self.pressed = self.button(x, y).map(|h| h.id.clone());
                // Taken hold of anywhere: it goes as far as the pointer does.
                if self.pressed.is_none() {
                    self.held = Some(self.along(x, y) - l.halves[who].at as f32);
                    l.last = who;
                }
            }
            Pointer::Release { x, y, button: BTN_LEFT } => {
                self.held = None;
                let on = self.button(x, y).map(|h| h.id.clone());
                match self.pressed.take().filter(|p| on.as_ref() == Some(p)).as_deref() {
                    Some("done") => cx.out.push(Out::Displays(Ask::Leveled)),
                    Some("cancel") => cx.out.push(Out::Displays(Ask::Arrange)),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn key(&mut self, cx: &mut Cx, k: &Key) {
        let Some(l) = cx.st.displays.level.as_mut() else { return };
        let by = if k.shift { 10 } else { 1 };
        let by = match k.code {
            keys::ESC => return cx.out.push(Out::Displays(Ask::Arrange)),
            keys::ENTER | keys::KPENTER => return cx.out.push(Out::Displays(Ask::Leveled)),
            keys::UP | keys::K if self.lies => -by,
            keys::DOWN | keys::J if self.lies => by,
            keys::LEFT | keys::H if !self.lies => -by,
            keys::RIGHT | keys::L if !self.lies => by,
            _ => return,
        };
        let who = l.last;
        l.to(who, l.halves[who].at + by);
        // (It may be the other screen's.)
        cx.out.push(Out::Changed);
    }

    fn animating(&self, now: Instant) -> bool {
        self.since.is_some_and(|s| crate::ui::anim::t(s, now, LIGHTS_MS) < 1.0) || self.tweens.busy(now)
    }

    fn clickable(&self, x: f32, y: f32) -> bool {
        self.button(x, y).is_some()
    }

    fn points(&self) -> Option<Shape> {
        let over = self.held.is_none() && self.pointer.is_some_and(|(x, y)| self.button(x, y).is_some());
        (!over).then_some(if self.lies { Shape::NsResize } else { Shape::EwResize })
    }

    fn hits(&self) -> &[Hit] {
        &self.hits
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::State;
    use crate::ui::text::Text;

    fn desk(change: impl FnOnce(&mut Displays, &Screen)) -> (State, Screen) {
        let mut st = State::default();
        crate::displays::demo(&mut st);
        let s = st.displays.others[0].clone();
        change(&mut st.displays, &s);
        st.displays.level = Level::new(&st.displays, &s);
        (st, s)
    }

    /// What one of the two screens is asked, and what it asks for.
    fn on(st: &mut State, v: &mut Bar, (w, h): (u32, u32), look: &str, evs: &[Pointer], keys: &[(u32, bool)]) -> Vec<String> {
        let (mut text, mut out, mut now) = (Text::default(), vec![], Instant::now());
        for draw in [true, false, true] {
            now += std::time::Duration::from_millis(400);
            let mut cx = Cx { st, text: &mut text, out: &mut out, now, screen_w: w as f32, screen_h: h as f32 };
            if !draw {
                evs.iter().for_each(|e| v.pointer(&mut cx, e));
                keys.iter().for_each(|&(code, shift)| v.key(&mut cx, &Key { code, shift, ..Default::default() }));
                continue;
            }
            let mut pm = Canvas::Cpu(tiny_skia::Pixmap::new(w, h).unwrap());
            v.draw(&mut cx, &mut pm);
            now += std::time::Duration::from_millis(400);
            let mut cx = Cx { st, text: &mut text, out: &mut out, now, screen_w: w as f32, screen_h: h as f32 };
            let mut pm = Canvas::Cpu(tiny_skia::Pixmap::new(w, h).unwrap());
            v.draw(&mut cx, &mut pm);
            if let Some(d) = std::env::var_os("DOTSHELL_LOOK").filter(|_| !look.is_empty()) {
                pm.pixmap().unwrap().save_png(std::path::PathBuf::from(d).join(format!("level-{look}.png"))).unwrap();
            }
        }
        out.iter().filter(|o| matches!(o, Out::Displays(_))).map(|o| format!("{o:?}")).collect()
    }

    fn drag(from: (f32, f32), to: (f32, f32)) -> [Pointer; 3] {
        [Pointer::Press { x: from.0, y: from.1, button: BTN_LEFT }, Pointer::Motion(to.0, to.1), Pointer::Release { x: to.0, y: to.1, button: BTN_LEFT }]
    }

    #[test]
    fn it_comes_level_and_goes_where_it_is_pulled() {
        let (mut st, s) = desk(|_, _| {});
        let l = st.displays.level.clone().unwrap();
        // The laptop's 0..1080 is what they share; the monitor begins 180 above.
        assert_eq!((l.halves[0].at, l.halves[1].at), (720, 540));
        assert_eq!(l.says(), st.displays.stands(&s), "left alone, nothing moves");
        // From anywhere, by as much as the pointer goes.
        let mut m = Bar::new("HDMI-A-1".into());
        assert!(on(&mut st, &mut m, (2560, 1440), "monitor", &drag((300.0, 200.0), (320.0, 137.0)), &[]).is_empty());
        let mut p = Bar::new("eDP-1".into());
        on(&mut st, &mut p, (1920, 1080), "laptop", &drag((900.0, 545.0), (900.0, 645.0)), &[]);
        let l = st.displays.level.clone().unwrap();
        assert_eq!((l.halves[0].at, l.halves[1].at), (657, 640));
        // The keys go on with the half last touched, on whichever screen they are heard.
        on(&mut st, &mut m, (2560, 1440), "", &[], &[(keys::UP, true), (keys::DOWN, false), (keys::LEFT, false)]);
        let l = st.displays.level.clone().unwrap();
        assert_eq!((l.halves[0].at, l.halves[1].at), (657, 631));
        settle(&mut st.displays, &l);
        // (Nearly in line with the laptop's top is not in line here.)
        assert_eq!(st.displays.stands(&s), Rect { x: 1920, y: -26, w: 2560, h: 1440 });
    }

    /// A large one with few pixels: its dots are as large as the laptop's.
    #[test]
    fn a_look_at_a_large_one() {
        let (mut st, s) = desk(|d, s| {
            let o = &mut d.others[0];
            (o.mode, o.mm, o.y) = (crate::displays::Mode { w: 1920, h: 1080, hz: 120.0 }, (700, 390), -310);
            let _ = s;
        });
        st.displays.level = Level::new(&st.displays, &st.displays.others[0].clone());
        let hold = [Pointer::Press { x: 300.0, y: 300.0, button: BTN_LEFT }];
        on(&mut st, &mut Bar::new(s.name), (1920, 1080), "large", &hold, &[]);
        on(&mut st, &mut Bar::new("eDP-1".into()), (1920, 1080), "beside", &[], &[]);
    }

    #[test]
    fn the_bar_stands_between_one_above_the_other() {
        let (mut st, s) = desk(|d, s| {
            d.put(s, Rect { x: -320, y: -1440, w: 2560, h: 1440 });
        });
        let l = st.displays.level.clone().unwrap();
        assert_eq!((l.side, l.halves[0].at, l.halves[1].at), (Side::Above, 1280, 960));
        let mut m = Bar::new("HDMI-A-1".into());
        on(&mut st, &mut m, (2560, 1440), "above", &drag((100.0, 100.0), (150.0, 900.0)), &[]);
        let l = st.displays.level.clone().unwrap();
        settle(&mut st.displays, &l);
        assert_eq!(st.displays.stands(&s), Rect { x: -370, y: -1440, w: 2560, h: 1440 });
    }

    #[test]
    fn done_and_cancel_are_no_drags() {
        let (mut st, _) = desk(|_, _| {});
        let was = st.displays.level.clone();
        for (id, says) in [("done", "Displays(Leveled)"), ("cancel", "Displays(Arrange)")] {
            let mut m = Bar::new("HDMI-A-1".into());
            on(&mut st, &mut m, (2560, 1440), "", &[], &[]);
            let h = m.hits.iter().find(|h| h.id == id).unwrap().clone();
            let at = (h.x + 9.0, h.y + 9.0);
            assert_eq!(on(&mut st, &mut m, (2560, 1440), "", &drag(at, at), &[]), [says]);
        }
        assert_eq!(st.displays.level, was);
        let mut m = Bar::new("HDMI-A-1".into());
        assert_eq!(on(&mut st, &mut m, (2560, 1440), "", &[], &[(keys::ENTER, false), (keys::ESC, false)]), ["Displays(Leveled)", "Displays(Arrange)"]);
    }

    #[test]
    fn there_is_none_without_two_screens_side_by_side() {
        let none = |f: &dyn Fn(&mut Displays)| desk(|d, _| f(d)).0.displays.level.is_none();
        assert!(none(&|d| d.all_are(How::Mirror)) && none(&|d| d.all_are(How::Laptop)) && none(&|d| d.all_are(How::Monitor)));
        assert!(none(&|d| d.laptop.as_mut().unwrap().on = false));
    }

    #[test]
    fn it_never_loses_the_other_screen() {
        let (l, m) = (Rect { x: 0, y: 0, w: 1920, h: 1080 }, Rect { x: 0, y: 0, w: 2560, h: 1440 });
        assert_eq!(m.level(1440, Side::Left, &l, 0), Rect { x: -2560, y: -1400, w: 2560, h: 1440 });
        assert_eq!(m.level(0, Side::Right, &l, 1080).y, 1040);
        assert_eq!(m.level(1000, Side::Below, &l, 1000), Rect { x: 0, y: 1080, w: 2560, h: 1440 });
    }
}
