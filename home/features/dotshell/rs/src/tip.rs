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
        let monitor = app.st.bar.focused.clone();
        app.note(monitor, text.into(), x, Some(1600));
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
            let monitor = app.st.bar.focused.clone();
            app.note(monitor, format!("Opening {}", it.name), x, Some(MOST));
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
const LINES: usize = 3;
/// The surface has room for the longest note, so that the words can change
/// (every step of a song that is wound on) without it changing size.
const ROOM: (f32, f32) = (MAX_W + 24.0, NECK + 84.0);

pub struct TipView {
    text: String,
    /// The point the neck reaches up to, in screen x.
    point: f32,
    /// The surface's left edge, and the balloon's own on the screen.
    x: f32,
    left: f32,
    w: f32,
    h: f32,
    since: Option<Instant>,
    /// Its light comes up from here: `since`, or later if new words caught it
    /// on its way out.
    lit: Option<Instant>,
    /// Other words since then, and how large it was for the ones before.
    changed: Option<(Instant, f32, f32)>,
    /// When a timed note fades out.
    until: Option<Instant>,
}

impl TipView {
    pub fn new(text: String, point: f32, until: Option<Instant>) -> TipView {
        TipView { text, point, x: 0.0, left: 0.0, w: 120.0, h: 32.0, since: None, lit: None, changed: None, until }
    }

    /// 1 when the balloon has the size of what it says now.
    fn grown(&self, now: Instant) -> f32 {
        self.changed.map_or(1.0, |(at, ..)| hypr(t(at, now, 180)))
    }

    /// How much of it is there: the last 250 ms fade away.
    fn there(&self, now: Instant) -> f32 {
        let left = self.until.map_or(1.0, |u| u.saturating_duration_since(now).as_secs_f32() * 4.0);
        self.lit.map_or(0.0, |s| t(s, now, 100)).min(left).clamp(0.0, 1.0)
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
        let st = Style::new(12.0, PEACH).lines(LINES);
        let (tw, th) = cx.text.measure(&self.text, st, Some(MAX_W));
        let k = self.grown(cx.now);
        let (w0, h0) = self.changed.map_or((0.0, 0.0), |c| (c.1, c.2));
        let on = |a: f32, b: f32| if k < 1.0 { a + (b - a) * k } else { b };
        self.w = on(w0, (tw + 24.0).ceil());
        self.h = on(h0, (th + 16.0).ceil());
        let within = |w: f32| (self.point - w / 2.0).clamp(8.0, (cx.screen_w - w - 8.0).max(8.0)).round();
        self.left = within(self.w);
        self.x = (self.point - ROOM.0 / 2.0).clamp(0.0, (cx.screen_w - ROOM.0).max(0.0)).round();
        (ROOM.0 as u32, ROOM.1 as u32)
    }

    fn draw(&mut self, cx: &mut Cx, pm: &mut Canvas) {
        let now = cx.now;
        let since = *self.since.get_or_insert(now);
        self.lit.get_or_insert(now);
        let opacity = self.there(now);
        let drop = -6.0 * (1.0 - hypr(t(since, now, 220)));
        let Some(mut layer) = Canvas::new(pm.width(), pm.height()) else { return };
        let (w, h) = (self.w, self.h);
        let x = self.left - self.x;
        rrect(&mut layer, x, NECK, w, h, 10.0, BASE.a(0.96));
        rrect_border(&mut layer, x, NECK, w, h, 10.0, TEXT.a(0.14));
        // The neck, up to the cup.
        let tip = (self.point - self.x).clamp(x + 16.0, x + w - 16.0);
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
        // (Words that need more room come as it is made.)
        let k = self.grown(now);
        cx.text.draw(&mut layer, x + 12.0, NECK + 8.0, &self.text, Style::new(12.0, PEACH.a(k)).lines(LINES), Some(MAX_W));
        let pp = PixmapPaint { opacity, ..Default::default() };
        pm.draw_canvas(0, drop.round() as i32, &layer, &pp, Transform::identity());
    }

    fn input(&self) -> Option<Vec<(i32, i32, i32, i32)>> {
        // Never in the way of the pointer.
        Some(vec![])
    }

    fn animating(&self, now: Instant) -> bool {
        self.since.map_or(false, |s| t(s, now, 220) < 1.0) || self.until.map_or(false, |u| u > now) || self.grown(now) < 1.0
    }

    fn reword(&mut self, cx: &mut Cx, text: &str, point: f32, until: Option<Instant>) -> bool {
        // (One about something else makes way.)
        if (self.point - point).abs() > 1.0 {
            return false;
        }
        if self.lit.is_some() {
            self.lit = cx.now.checked_sub(Duration::from_secs_f32(self.there(cx.now) * 0.1));
        }
        if self.text != text {
            let was = (self.w, self.h);
            self.text = text.into();
            self.changed = None;
            self.size(cx);
            if (self.w, self.h) != was && self.since.is_some() {
                self.changed = Some((cx.now, was.0, was.1));
            }
        }
        self.until = until;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_words_come_without_a_blink() {
        let mut st = crate::state::State::default();
        let mut text = crate::ui::text::Text::default();
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut v = TipView::new("0:10 of 3:20".into(), 960.0, Some(at(1600)));
        let mut seen = vec![];
        for f in 0..220u64 {
            let ms = f * 16;
            let mut out = vec![];
            let mut cx = Cx { st: &mut st, text: &mut text, out: &mut out, now: at(ms), screen_w: 1920.0, screen_h: 1080.0 };
            // Held down: five more seconds every now and then, and at the end
            // something much longer while it was already going.
            if f % 20 == 19 && f < 100 {
                assert!(v.reword(&mut cx, &format!("0:{} of 3:20", 10 + f / 4), 960.0, Some(at(ms + 1600))));
            }
            if ms == 2976 {
                assert!(v.there(at(ms)) < 1.0);
                assert!(v.reword(&mut cx, "Something  ·  Somebody with a name", 960.0, Some(at(ms + 1600))));
            }
            let (w, h) = v.size(&mut cx);
            assert_eq!((w, h), (ROOM.0 as u32, ROOM.1 as u32), "never another surface");
            let mut pm = Canvas::new(w, h).unwrap();
            v.draw(&mut cx, &mut pm);
            seen.push((v.there(at(ms)), v.w));
        }
        for (i, p) in seen.windows(2).enumerate() {
            assert!((p[0].0 - p[1].0).abs() < 0.2, "a jump in the light at frame {i}: {p:?}");
        }
        // (The curve everything here moves by sets off fast.)
        let last = seen[219].1;
        assert!(seen.iter().any(|s| s.1 > seen[0].1 + 1.0 && s.1 < last - 1.0), "it grows");
        for p in seen.windows(2) {
            assert!(p[1].1 >= p[0].1, "it never goes back");
        }
        assert!(seen[10..170].iter().all(|s| s.0 == 1.0), "it stays while it is held");
        assert!(!v.reword(&mut Cx { st: &mut st, text: &mut text, out: &mut vec![], now: at(3600), screen_w: 1920.0, screen_h: 1080.0 }, "x", 300.0, None));
    }
}
