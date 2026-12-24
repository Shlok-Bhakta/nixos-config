// Night light: from sunset to sunrise the screens go warm, over half an hour,
// unless it was switched off for tonight. The colour is Hyprland's to change
// (hyprland_ctm_control_v1: a matrix for each output, on the display's own
// hardware), so it costs nothing while it stands and no screenshot has it.
//
// While it is night a small moon hangs from the bar beside the settings: a
// click and the night light goes, another and it is back. Either holds until
// the sun next rises or sets.
use crate::app::{App, Kind};
use crate::blind::sky;
use crate::gfx::Canvas;
use crate::state::State;
use crate::theme::*;
use crate::ui::anim::{t, Tweens};
use crate::ui::draw::{dots, Rgba};
use crate::ui::{rrect, rrect_border, Hit};
use crate::view::{Cx, Out, Pointer, Spec, View, BTN_LEFT};
use smithay_client_toolkit::reexports::client::{protocol::wl_output, Connection, Dispatch, Proxy, QueueHandle};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::time::Instant;
use tiny_skia::{PixmapPaint, Transform};

#[allow(dead_code, non_upper_case_globals, non_camel_case_types, unused_imports, clippy::all)]
pub mod client {
    use wayland_client;
    use wayland_client::protocol::*;
    pub mod __interfaces {
        use wayland_client::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("protocols/hyprland-ctm-control-v1.xml");
    }
    use self::__interfaces::*;
    wayland_scanner::generate_client_code!("protocols/hyprland-ctm-control-v1.xml");
}
use client::hyprland_ctm_control_manager_v1::{Event, HyprlandCtmControlManagerV1 as Manager};

/// What is left of green and blue when it is fully warm (about 4000 K).
const WARM: [f64; 3] = [1.0, 0.81, 0.64];
/// So many minutes it takes to get there after sunset, and back before sunrise.
const DUSK: i32 = 30;
const FILE: &str = "night";

/// What the rest of the shell sees of it.
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Night {
    /// The sun is down.
    pub dark: bool,
    pub on: bool,
    /// Asked for by hand, until then (seconds since the epoch).
    asked: Option<(bool, i64)>,
}

/// The app's side: Hyprland's end of it, and what it was last told.
#[derive(Default)]
pub struct Lamp {
    manager: Option<Manager>,
    told: Option<(f32, Vec<wl_output::WlOutput>)>,
    read: bool,
}

/// Whether the sun is down at `min` past midnight, how warm it is by itself,
/// and how many minutes until it next rises or sets.
fn sun(min: i32, (rise, set): (i32, i32), tomorrow: i32) -> (bool, f32, i32) {
    let near = |m: i32| (m as f32 / DUSK as f32).clamp(0.0, 1.0);
    if min < rise {
        (true, near(rise - min), rise - min)
    } else if min < set {
        (false, 0.0, set - min)
    } else {
        (true, near(min - set + 1), 1440 - min + tomorrow)
    }
}

/// Works out where it stands now, and how warm that is.
fn reckon(st: &mut State) -> f32 {
    let now = sky::Now::of(st);
    let (dark, by_itself, left) = sun(now.min, sky::sun(st, now.day), sky::sun(st, now.day + 1).0);
    let n = &mut st.night;
    // (Not one from a clock that was wrong either.)
    n.asked = n.asked.filter(|a| a.1 > now.t && a.1 <= now.t + (left as i64 + 180) * 60);
    n.dark = dark;
    n.on = n.asked.map_or(dark, |a| a.0);
    match n.asked {
        Some((on, _)) => on.into(),
        None => by_itself,
    }
}

/// On, off, or the other of the two, until the sun next rises or sets.
fn ask(st: &mut State, on: Option<bool>) {
    reckon(st);
    let now = sky::Now::of(st);
    let (dark, _, left) = sun(now.min, sky::sun(st, now.day), sky::sun(st, now.day + 1).0);
    let on = on.unwrap_or(!st.night.on);
    // (What it would do by itself needs no asking.)
    st.night.asked = (on != dark).then(|| (on, now.t + left as i64 * 60));
    let Some(p) = crate::when::state_path(FILE).filter(|_| !cfg!(test)) else { return };
    let _ = match st.night.asked {
        Some((on, until)) => std::fs::write(p, format!("{} {until}", if on { "on" } else { "off" })),
        None => std::fs::remove_file(p),
    };
}

fn recall(s: &str) -> Option<(bool, i64)> {
    let (on, until) = s.trim().split_once(' ')?;
    Some((on == "on", until.parse().ok()?))
}

/// By hand: a click on the moon, `dotshell msg night`.
pub fn set(app: &mut App, on: Option<bool>) {
    ask(&mut app.st, on);
    tick(app);
    app.dirty_kind(Kind::Moon);
}

/// Every couple of seconds, and whenever something about it changed: the
/// screens are told only if there is news for them.
pub fn tick(app: &mut App) {
    if !std::mem::replace(&mut app.lamp.read, true) {
        app.st.night.asked = crate::when::state_path(FILE).and_then(|p| std::fs::read_to_string(p).ok()).and_then(|s| recall(&s));
    }
    let was = app.st.night.dark;
    let warm = reckon(&mut app.st);
    if was != app.st.night.dark {
        hang(app);
    }
    let outputs: Vec<_> = app.outputs.outputs().collect();
    let told = app.lamp.told.as_ref();
    // (A screen that is as it always was needs no telling.)
    if told.map_or(warm == 0.0, |x| x.0 == warm && x.1 == outputs) || app.st.fixed_now.is_some() {
        return;
    }
    if app.lamp.manager.is_none() {
        app.lamp.manager = app.registry.bind_one(&app.qh, 1..=2, ()).ok();
    }
    let Some(m) = &app.lamp.manager else { return };
    for o in &outputs {
        let [r, g, b] = WARM.map(|w| 1.0 - (1.0 - w) * warm as f64);
        m.set_ctm_for_output(o, r, 0.0, 0.0, 0.0, g, 0.0, 0.0, 0.0, b);
    }
    m.commit();
    app.lamp.told = Some((warm, outputs));
}

impl Dispatch<Manager, ()> for App {
    fn event(app: &mut Self, m: &Manager, event: <Manager as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        // Another has it: the shell before this one, for as long as it takes
        // to go. It is asked for again at the next tick.
        if matches!(event, Event::Blocked) {
            m.destroy();
            app.lamp.manager = None;
            app.lamp.told = None;
        }
    }
}

// ---- the moon -------------------------------------------------------------------

const W: f32 = 52.0;
const H: f32 = 48.0;
/// From the bar to the card, as the dropdowns have it.
const TOP: f32 = 14.0;
/// Between the moon and the settings.
const GAP: f32 = 8.0;
/// It goes this far past its place, and back.
const PAST: f32 = 4.0;
const DROP: u64 = 260;
const WAIT: u64 = 60;
const PITCH: f32 = 4.0;
const LED: f32 = 3.0;
/// A crescent, and two stars.
const MOON: [&str; 8] = [
    "...##....", //
    "..##...*.",
    ".###.....",
    ".###..*..",
    ".###.....",
    ".####...#",
    "..######.",
    "...####..",
];

/// Hangs the moon beside the settings if they are open and it is night, and
/// takes it away if not.
pub fn hang(app: &mut App) {
    let beside = app.wins.iter().find(|w| w.kind == Kind::Panel).filter(|_| app.st.night.dark && app.st.open.as_ref().is_some_and(|o| crate::panels::settings_page(&o.panel).is_some()));
    let Some((x, output)) = beside.map(|w| (w.spec.margin.3 as f32 - GAP - W, w.output.clone())).filter(|b| b.0 >= 0.0) else {
        return app.close_kind(Kind::Moon);
    };
    if app.wins.iter().any(|w| w.kind == Kind::Moon) {
        return;
    }
    app.open(Kind::Moon, output, Box::new(MoonView::new(x)));
    app.grab_moon();
}

pub struct MoonView {
    x: f32,
    since: Option<Instant>,
    tweens: Tweens,
    over: bool,
    down: bool,
    hits: Vec<Hit>,
}

impl MoonView {
    pub fn new(x: f32) -> MoonView {
        MoonView { x, since: None, tweens: Default::default(), over: false, down: false, hits: vec![] }
    }

    /// 0 it is still behind the bar, 1 it hangs.
    fn fall(&self, now: Instant) -> f32 {
        let Some(s) = self.since else { return 0.0 };
        let p = t(s, now, DROP + WAIT) * (DROP + WAIT) as f32;
        let p = ((p - WAIT as f32) / DROP as f32).clamp(0.0, 1.0) - 1.0;
        // (Out with a little more than is asked.)
        1.0 + 2.2 * p * p * p + 1.2 * p * p
    }
}

fn mix(a: Rgba, b: Rgba, k: f32) -> Rgba {
    let m = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * k).round() as u8;
    Rgba(m(a.0, b.0), m(a.1, b.1), m(a.2, b.2), a.3 + (b.3 - a.3) * k)
}

impl View for MoonView {
    fn spec(&self) -> Spec {
        Spec {
            layer: Layer::Overlay,
            anchor: Anchor::TOP | Anchor::LEFT,
            exclusive: 0,
            keyboard: KeyboardInteractivity::None,
            namespace: "dotshell-panel",
            margin: (0, 0, 0, self.x as i32),
        }
    }

    fn size(&mut self, _: &mut Cx) -> (u32, u32) {
        (W as u32, (TOP + H + 2.0 * PAST) as u32)
    }

    fn draw(&mut self, cx: &mut Cx, pm: &mut Canvas) {
        self.since.get_or_insert(cx.now);
        let on = cx.st.night.on;
        let lit = self.tweens.soft("lit", on.into(), cx.now, 320);
        let over = self.tweens.soft("over", (self.over && !self.down).into(), cx.now, 120);
        let Some(mut card) = Canvas::new(pm.width(), pm.height()) else { return };
        rrect(&mut card, 0.0, TOP, W, H, 12.0, mix(Rgba::hex(0x12111c).a(0.99), Rgba::hex(0x1e1d2c).a(0.99), over));
        rrect_border(&mut card, 0.0, TOP, W, H, 12.0, TEXT.a(0.14));
        let (ox, oy) = ((W - 9.0 * PITCH + PITCH - LED) / 2.0, TOP + (H - 8.0 * PITCH + PITCH - LED) / 2.0);
        for (j, row) in MOON.iter().enumerate() {
            for (i, c) in row.chars().enumerate().filter(|c| c.1 != '.') {
                // Its light comes up from one side, the stars last.
                let from = if c == '*' { 0.6 } else { (i + 7 - j) as f32 / 15.0 * 0.6 };
                let k = ((lit - from) / 0.4).clamp(0.0, 1.0);
                let off = if c == '*' { TEXT.a(0.0) } else { SURFACE2 };
                let full = if c == '*' { TEXT.a(0.8) } else { YELLOW };
                let c = mix(off, full, k);
                if c.3 > 0.0 {
                    dots(&mut card, &[(ox + i as f32 * PITCH, oy + j as f32 * PITCH)], LED, c, if k > 0.5 { 2.0 } else { 0.0 }, 1);
                }
            }
        }
        let up = ((1.0 - self.fall(cx.now)) * -(TOP + H + 2.0)).round() as i32;
        // The thread it hangs by.
        if TOP + up as f32 > 0.0 {
            rrect(pm, W / 2.0 - 1.0, 0.0, 2.0, TOP + up as f32, 0.0, TEXT.a(0.18));
        }
        pm.draw_canvas(0, up, &card, &PixmapPaint::default(), Transform::identity());
        self.hits = vec![Hit { id: "moon".into(), x: 0.0, y: TOP, w: W, h: H }];
    }

    fn input(&self) -> Option<Vec<(i32, i32, i32, i32)>> {
        Some(vec![(0, TOP as i32, W as i32, H as i32)])
    }

    fn clickable(&self, _: f32, _: f32) -> bool {
        true
    }

    fn pointer(&mut self, cx: &mut Cx, ev: &Pointer) {
        match *ev {
            Pointer::Enter(..) | Pointer::Motion(..) => self.over = true,
            Pointer::Leave => (self.over, self.down) = (false, false),
            Pointer::Press { button: BTN_LEFT, .. } => self.down = true,
            Pointer::Release { button: BTN_LEFT, .. } => {
                if std::mem::take(&mut self.down) && self.over {
                    cx.out.push(Out::Night);
                }
            }
            _ => {}
        }
    }

    fn animating(&self, now: Instant) -> bool {
        self.since.is_none_or(|s| t(s, now, DROP + WAIT) < 1.0) || self.tweens.busy(now)
    }

    fn hits(&self) -> &[Hit] {
        &self.hits
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_warms_after_sunset_and_cools_before_sunrise() {
        let day = (7 * 60, 17 * 60);
        assert_eq!(sun(12 * 60, day, 421), (false, 0.0, 300));
        let (dark, w, left) = sun(17 * 60, day, 421);
        assert!(dark && w > 0.0 && w < 0.1);
        assert_eq!(left, 7 * 60 + 421);
        assert_eq!(sun(22 * 60, day, 421).1, 1.0);
        assert_eq!(sun(3 * 60, day, 421), (true, 1.0, 240));
        assert_eq!(sun(6 * 60 + 45, day, 421), (true, 0.5, 15));
        assert_eq!(sun(7 * 60, day, 421).0, false);
    }

    #[test]
    fn a_click_holds_until_the_sun_is_next_up() {
        let mut st = State::demo();
        let day = sky::Now::of(&st).day;
        let (rise, set) = sky::sun(&st, day);
        st.fixed_now = Some(sky::midnight(day) + (set as i64 + 90) * 60);
        assert_eq!(reckon(&mut st), 1.0);
        assert!(st.night.dark && st.night.on);
        ask(&mut st, None);
        assert_eq!(reckon(&mut st), 0.0);
        assert!(st.night.dark && !st.night.on);
        // Past midnight it is still off, the next evening it is on again.
        st.fixed_now = Some(sky::midnight(day + 1) + 60 * 60);
        assert_eq!(reckon(&mut st), 0.0);
        st.fixed_now = Some(sky::midnight(day + 1) + (rise as i64 + 180) * 60);
        assert_eq!(reckon(&mut st), 0.0);
        assert!(!st.night.dark && st.night.asked.is_none());
        st.fixed_now = Some(sky::midnight(day + 1) + (set as i64 + 90) * 60);
        assert_eq!(reckon(&mut st), 1.0);
        // Twice, and it is as if nobody had asked.
        ask(&mut st, None);
        ask(&mut st, None);
        assert_eq!((reckon(&mut st), st.night.asked), (1.0, None));
    }

    #[test]
    fn what_was_asked_is_read_again() {
        assert_eq!(recall("off 1766570000\n"), Some((false, 1766570000)));
        assert_eq!(recall("on 5"), Some((true, 5)));
        assert_eq!(recall(""), None);
    }

    /// DOTSHELL_LOOK=<dir>: the moon on, off and half way down.
    #[test]
    fn a_look_at_the_moon() {
        let mut st = State::demo();
        let mut text = crate::ui::text::Text::default();
        let mut v = MoonView::new(100.0);
        let t0 = Instant::now();
        let mut shot = |st: &mut State, v: &mut MoonView, ms: u64, name: &str| {
            let mut out = vec![];
            let mut cx = Cx { st, text: &mut text, out: &mut out, now: t0 + std::time::Duration::from_millis(ms), screen_w: 1920.0, screen_h: 1080.0 };
            let (w, h) = v.size(&mut cx);
            let mut pm = Canvas::new(w, h).unwrap();
            v.draw(&mut cx, &mut pm);
            if let Some(dir) = std::env::var_os("DOTSHELL_LOOK") {
                pm.pixmap().unwrap().save_png(std::path::Path::new(&dir).join(format!("moon-{name}.png"))).unwrap();
            }
            pm.pixmap().unwrap().data().to_vec()
        };
        st.night.on = true;
        let first = shot(&mut st, &mut v, 0, "0");
        assert!(first.iter().all(|b| *b == 0), "it is behind the bar at first");
        shot(&mut st, &mut v, 150, "falling");
        let on = shot(&mut st, &mut v, 1000, "on");
        assert!(!v.animating(t0 + std::time::Duration::from_millis(1000)));
        st.night.on = false;
        shot(&mut st, &mut v, 1100, "a");
        shot(&mut st, &mut v, 1260, "going");
        let off = shot(&mut st, &mut v, 2000, "off");
        assert_ne!(on, off);
    }
}
