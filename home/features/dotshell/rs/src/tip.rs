// A little note under the bar: a balloon with a neck up to what it is about.
// The cup uses it for caffeinate's quips, on hover and as a parting line.
use crate::theme::*;
use crate::ui::anim::{hypr, t};
use crate::ui::text::Style;
use crate::ui::{paint, rrect, rrect_border};
use crate::view::{Cx, Spec, View};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::time::Instant;
use tiny_skia::{FillRule, PathBuilder, Pixmap, PixmapPaint, Stroke, Transform};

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
            layer: Layer::Top,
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

    fn draw(&mut self, cx: &mut Cx, pm: &mut Pixmap) {
        let now = cx.now;
        let since = *self.since.get_or_insert(now);
        let mut opacity = t(since, now, 100);
        if let Some(u) = self.until {
            // The last 250 ms fade away.
            let left = u.saturating_duration_since(now).as_secs_f32() * 1000.0;
            opacity = opacity.min(left / 250.0).clamp(0.0, 1.0);
        }
        let drop = -6.0 * (1.0 - hypr(t(since, now, 220)));
        let Some(mut layer) = Pixmap::new(pm.width(), pm.height()) else { return };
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
            layer.fill_path(&p, &paint(BASE.a(0.96)), FillRule::Winding, Transform::identity(), None);
        }
        if let Some(p) = open {
            layer.stroke_path(&p, &paint(TEXT.a(0.14)), &Stroke { width: 1.0, ..Default::default() }, Transform::identity(), None);
        }
        cx.text.draw(&mut layer, 12.0, NECK + 8.0, &self.text, Style::new(12.0, PEACH).lines(3), Some(MAX_W));
        let pp = PixmapPaint { opacity, ..Default::default() };
        pm.draw_pixmap(0, drop.round() as i32, layer.as_ref(), &pp, Transform::identity(), None);
    }

    fn input(&self) -> Option<Vec<(i32, i32, i32, i32)>> {
        // Never in the way of the pointer.
        Some(vec![])
    }

    fn animating(&self, now: Instant) -> bool {
        self.since.map_or(false, |s| t(s, now, 220) < 1.0) || self.until.map_or(false, |u| u > now)
    }
}
