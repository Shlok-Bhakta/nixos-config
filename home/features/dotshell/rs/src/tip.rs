// A little note under the bar: a balloon with a neck up to what it is about.
// The cup uses it for caffeinate's quips, on hover and as a parting line.
use crate::theme::*;
use crate::ui::anim::{hypr, t};
use crate::ui::text::Style;
use crate::ui::{rrect, rrect_border};
use crate::view::{Cx, Spec, View};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use crate::app::App;
use smithay_client_toolkit::reexports::calloop::timer::{TimeoutAction, Timer};
use std::time::{Duration, Instant};
use crate::gfx::Canvas;
use tiny_skia::{PathBuilder, PixmapPaint, Transform};

/// The quips caffeinate (pkgs/caffeinate) says goodbye with.
const QUIPS: &[&str] = &[
    "cmon just one more cup",
    "did you know Java was named after coffee? the island, technically. the mug is still valid documentation.",
    "decaf is just brown water with a pr team",
    "espresso yourself. the type checker won't.",
    "you can sleep when hypridle says so. it just didn't.",
    "a second cup isn't a cup. it's a personality",
    "this session is 12% code and 88% beans",
    "coffee: because 'I'll sleep later' is a valid architecture",
    "one more sip. then we refactor. then another sip.",
    "latte to the party, but at least we're awake",
    "error 418: I'm a teapot. close, but this is a mug",
    "grind now, crash later. that's the sprint plan",
    "your sleep debt bounced. insufficient funds",
    "caffeine doesn't give you energy. it just hides the tired. shh.",
    "we named a language Java and a bug a moth. we should not be in charge of naming.",
    "\"just a quick cup\" — the original estimated-time-of-arrival lie",
    "americano is espresso that studied abroad and came back boring. still counts.",
    "if it compiles, coffee. if it doesn't, also coffee. this is called a default.",
    "going back to sleep is so last timeout",
    "the mug is empty. the kernel is not. tragic.",
];

/// A different one each time (near enough).
pub fn quip() -> String {
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos() as usize ^ d.as_secs() as usize);
    QUIPS[n % QUIPS.len()].to_string()
}

fn middle(app: &App) -> f32 {
    let name = &app.st.bar.focused;
    app.wins.iter().find(|w| w.monitor == *name).map_or(1920.0, |w| w.screen_w) / 2.0
}

/// Under the bar's middle, for a moment: what was just done, where nothing
/// else shows it. (Not under the lock, where some of the keys work too.)
pub fn say(app: &mut App, text: &str) {
    if !crate::idle::locked() {
        app.st.opening = None;
        let x = middle(app);
        app.tip(Some((text.into(), x, Some(1600))));
    }
}

/// An application that takes longer than this to show something is said to be
/// on its way; for so long at the most (it may have no window at all).
const SLOW: Duration = Duration::from_millis(500);
const MOST: u64 = 8000;

#[derive(Clone, Debug, PartialEq)]
pub struct Opening {
    name: String,
    said: bool,
    /// Where one was: there is where the focus goes back to first.
    from: String,
}

pub fn opening(app: &mut App, name: String) {
    let it = Opening { name, said: false, from: app.st.front.clone() };
    app.st.opening = Some(it.clone());
    let _ = app.lp.insert_source(Timer::from_duration(SLOW), move |_, _, app: &mut App| {
        if app.st.opening.as_ref() == Some(&it) && !crate::idle::locked() {
            let x = middle(app);
            app.tip(Some((format!("Opening {}", it.name), x, Some(MOST))));
            app.st.opening = Some(Opening { said: true, ..it.clone() });
        }
        TimeoutAction::Drop
    });
}

/// A window came, or another was gone to: one it had already.
pub fn event(app: &mut App, ev: &str, arg: &str) {
    let other = ev == "openwindow" || !arg.is_empty() && app.st.opening.as_ref().is_some_and(|o| o.from != arg);
    if ev == "activewindowv2" && !arg.is_empty() {
        app.st.front = arg.into();
    }
    if other && app.st.opening.take().is_some_and(|o| o.said) {
        app.untip();
    }
}

const NECK: f32 = 8.0;
const MAX_W: f32 = 380.0;

pub struct TipView {
    text: String,
    /// The point the neck reaches up to, in screen x.
    point: f32,
    x: f32,
    w: f32,
    h: f32,
    since: Option<Instant>,
    /// When a timed note fades out.
    until: Option<Instant>,
}

impl TipView {
    pub fn new(text: String, point: f32, until: Option<Instant>) -> TipView {
        TipView { text, point, x: 0.0, w: 120.0, h: 32.0, since: None, until }
    }
}

impl View for TipView {
    fn spec(&self) -> Spec {
        Spec {
            // (Over a dropdown, as ever.)
            layer: Layer::Overlay,
            anchor: Anchor::TOP | Anchor::LEFT,
            exclusive: 0,
            keyboard: KeyboardInteractivity::None,
            namespace: "dotshell-tip",
            margin: (2, 0, 0, self.x as i32),
        }
    }

    fn size(&mut self, cx: &mut Cx) -> (u32, u32) {
        let st = Style::new(12.0, PEACH).lines(3);
        let (tw, th) = cx.text.measure(&self.text, st, Some(MAX_W));
        self.w = (tw + 24.0).ceil();
        self.h = (th + 16.0).ceil();
        self.x = (self.point - self.w / 2.0).clamp(8.0, (cx.screen_w - self.w - 8.0).max(8.0)).round();
        (self.w as u32, (NECK + self.h + 4.0) as u32)
    }

    fn draw(&mut self, cx: &mut Cx, pm: &mut Canvas) {
        let now = cx.now;
        let since = *self.since.get_or_insert(now);
        let mut opacity = t(since, now, 100);
        if let Some(u) = self.until {
            // The last 250 ms fade away.
            let left = u.saturating_duration_since(now).as_secs_f32() * 1000.0;
            opacity = opacity.min(left / 250.0).clamp(0.0, 1.0);
        }
        let drop = -6.0 * (1.0 - hypr(t(since, now, 220)));
        let Some(mut layer) = Canvas::new(pm.width(), pm.height()) else { return };
        let (w, h) = (self.w, self.h);
        rrect(&mut layer, 0.0, NECK, w, h, 10.0, BASE.a(0.96));
        rrect_border(&mut layer, 0.0, NECK, w, h, 10.0, TEXT.a(0.14));
        // The neck, up to the cup.
        let tip = (self.point - self.x).clamp(16.0, w - 16.0);
        let mut pb = PathBuilder::new();
        pb.move_to(tip - 9.0, NECK + 1.0);
        pb.cubic_to(tip - 4.0, NECK + 1.0, tip - 2.0, 0.5, tip, 0.5);
        pb.cubic_to(tip + 2.0, 0.5, tip + 4.0, NECK + 1.0, tip + 9.0, NECK + 1.0);
        let open = pb.clone().finish();
        pb.close();
        if let Some(p) = pb.finish() {
            layer.fill_path(&p, BASE.a(0.96));
        }
        if let Some(p) = open {
            layer.stroke_path(&p, TEXT.a(0.14), 1.0);
        }
        cx.text.draw(&mut layer, 12.0, NECK + 8.0, &self.text, Style::new(12.0, PEACH).lines(3), Some(MAX_W));
        let pp = PixmapPaint { opacity, ..Default::default() };
        pm.draw_canvas(0, drop.round() as i32, &layer, &pp, Transform::identity());
    }

    fn input(&self) -> Option<Vec<(i32, i32, i32, i32)>> {
        // Never in the way of the pointer.
        Some(vec![])
    }

    fn animating(&self, now: Instant) -> bool {
        self.since.map_or(false, |s| t(s, now, 220) < 1.0) || self.until.map_or(false, |u| u > now)
    }
}
