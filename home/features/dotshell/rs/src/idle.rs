// The warning before the screen locks from idle. hypridle runs
// `dotshell msg idle warn 5` a few seconds before its lock listener and
// `dotshell msg idle cancel` on any input after it. Meanwhile each screen
// shows a pill in its middle (a padlock, a row of dots draining, the seconds
// left) and Hyprland dims everything around it (the dotshell-idle layer rule,
// as for the launcher), so the warning costs no full-screen drawing here.
use crate::app::{App, Kind};
use crate::theme::*;
use crate::ui::dots::{icon_sized, icon_sized_size, led_text, led_text_w, meter, meter_w, LED_DOT, LED_GAP, LED_H};
use crate::ui::{rrect, rrect_border};
use crate::view::{Cx, Spec, View};
use smithay_client_toolkit::reexports::calloop::{
    timer::{TimeoutAction, Timer},
    RegistrationToken,
};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::time::{Duration, Instant};
use crate::gfx::Canvas;
use tiny_skia::{PixmapPaint, Transform};

#[derive(Default)]
pub struct Idle {
    /// (started, locks at) while the countdown runs.
    pub run: Option<(Instant, Instant)>,
    timer: Option<RegistrationToken>,
}

const DOTS: usize = 22;
/// Stays up this long past zero in case the lock never comes.
const GRACE: u64 = 3000;

pub fn locked() -> bool {
    std::path::PathBuf::from(std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into())).join("dotshell-locked").exists()
}

/// Starts the countdown on every screen.
pub fn warn(app: &mut App, secs: u64) {
    // Already locked (a later listener): nothing to warn about.
    if locked() || secs == 0 {
        return;
    }
    cancel(app);
    let now = Instant::now();
    let end = now + Duration::from_secs(secs);
    app.st.idle.run = Some((now, end));
    let outputs: Vec<_> = app.outputs.outputs().collect();
    for o in outputs {
        app.open(Kind::Idle, o, Box::new(IdleView::default()));
    }
    // One wake per dot that goes out, then a last one to give up.
    let step = Duration::from_millis(secs * 1000 / DOTS as u64);
    let t = app.lp.insert_source(Timer::from_duration(step), move |_, _, app: &mut App| {
        let Some((_, end)) = app.st.idle.run else { return TimeoutAction::Drop };
        let now = Instant::now();
        if now >= end + Duration::from_millis(GRACE) {
            app.st.idle.timer = None;
            cancel(app);
            return TimeoutAction::Drop;
        }
        for w in app.wins.iter_mut().filter(|w| w.kind == Kind::Idle) {
            w.dirty = true;
        }
        TimeoutAction::ToDuration(if now >= end { end + Duration::from_millis(GRACE) - now } else { step })
    });
    app.st.idle.timer = t.ok();
}

/// Input came back (or the warning gave up): take it all away.
pub fn cancel(app: &mut App) {
    if let Some(t) = app.st.idle.timer.take() {
        app.lp.remove(t);
    }
    app.st.idle.run = None;
    app.close_kind(Kind::Idle);
}

const H: f32 = 52.0;
const PAD_X: f32 = 20.0;
/// Two dark LED columns between icon, meter and value, so all three sit on
/// the same dot grid.
const SPACE: f32 = 3.0 * (LED_DOT + LED_GAP) - LED_DOT;
// The meter is in the LED dot too, on the glyphs' middle row: one grid.
const DOT: f32 = LED_DOT;
const DOT_GAP: f32 = LED_GAP;
const MARGIN: f32 = 10.0;
const ICON_W: f32 = 5.0 * (LED_DOT + LED_GAP) - LED_GAP;
const VALUE_W: f32 = 3.0 * (LED_DOT + LED_GAP) - LED_GAP;
const PADLOCK: &[&str] = &[".###.", ".#.#.", "#####", "##.##", "#####"];

fn width() -> f32 {
    PAD_X + ICON_W + SPACE + meter_w(DOTS, DOT, DOT_GAP) + SPACE + VALUE_W + PAD_X
}

#[derive(Default)]
pub struct IdleView {
    since: Option<Instant>,
}

impl View for IdleView {
    fn spec(&self) -> Spec {
        Spec {
            layer: Layer::Overlay,
            // No anchors: centred on the screen.
            anchor: Anchor::empty(),
            exclusive: 0,
            keyboard: KeyboardInteractivity::None,
            namespace: "dotshell-idle",
            margin: (0, 0, 0, 0),
        }
    }

    fn size(&mut self, _: &mut Cx) -> (u32, u32) {
        ((width() + 2.0 * MARGIN) as u32, (H + 2.0 * MARGIN) as u32)
    }

    fn draw(&mut self, cx: &mut Cx, pm: &mut Canvas) {
        let Some((start, end)) = cx.st.idle.run else { return };
        let since = *self.since.get_or_insert(cx.now);
        let total = end.saturating_duration_since(start).as_secs_f32().max(0.001);
        let left = end.saturating_duration_since(cx.now).as_secs_f32();
        let Some(card) = card(left / total, left.ceil() as u32, pm.width(), pm.height()) else { return };
        let opacity = crate::ui::anim::t(since, cx.now, 160);
        pm.draw_canvas(0, 0, &card, &PixmapPaint { opacity, ..Default::default() }, Transform::identity());
    }

    fn input(&self) -> Option<Vec<(i32, i32, i32, i32)>> {
        // Input goes through to whatever is under it (and wakes hypridle).
        Some(vec![])
    }

    fn animating(&self, now: Instant) -> bool {
        self.since.map_or(false, |s| crate::ui::anim::t(s, now, 160) < 1.0)
    }
}

/// The pill: padlock, the dots still lit, the seconds left.
fn card(level: f32, secs: u32, w: u32, h: u32) -> Option<Canvas> {
    let mut pm = Canvas::new(w, h)?;
    let (x0, y0, cw) = (MARGIN, MARGIN, width());
    rrect(&mut pm, x0, y0, cw, H, H / 2.0, BASE.a(0.96));
    rrect_border(&mut pm, x0, y0, cw, H, H / 2.0, TEXT.a(0.14));
    let mid = y0 + H / 2.0;
    let (iw, ih) = icon_sized_size(PADLOCK, LED_DOT, LED_GAP);
    icon_sized(&mut pm, x0 + PAD_X + ((ICON_W - iw) / 2.0).round(), (mid - ih / 2.0).round(), PADLOCK, LED_DOT, LED_GAP, TEXT, GLOW);
    for row in [-1.0, 0.0, 1.0] {
        meter(&mut pm, x0 + PAD_X + ICON_W + SPACE, (mid - DOT / 2.0 + row * (DOT + DOT_GAP)).round(), level, DOTS, DOT, DOT_GAP, LAVENDER);
    }
    let s = secs.to_string();
    led_text(&mut pm, x0 + cw - PAD_X - led_text_w(&s), (mid - LED_H / 2.0).round(), &s, TEXT, GLOW, 1);
    Some(pm)
}

/// For --shot: the countdown with `left` of `secs` seconds to go.
pub fn shot_view(st: &mut crate::state::State, secs: u64, left: f32) -> Box<dyn View> {
    // --shot draws at 5 s and again at 6 s from now; `left` is for the last.
    let end = Instant::now() + Duration::from_secs(6) + Duration::from_secs_f32(left);
    st.idle.run = Some((end - Duration::from_secs(secs), end));
    Box::new(IdleView::default())
}
