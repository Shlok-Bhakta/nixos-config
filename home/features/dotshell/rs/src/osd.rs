// The OSD: a small pill near the bottom of the focused screen when the
// volume, the microphone's mute, the backlight or the keyboard light changes,
// from a key, a slider or another program alike. It shows what changed, a
// 22-dot meter and the value, and fades about 1.2 s after the last change.
// Its surface exists only while it shows.
//
// Bottom centre rather than under the bar: it sits on the overlay layer, so
// it shows over a fullscreen video (where the bar is hidden and a neck up to
// it would point at nothing), and it never covers the clock's dropdown, the
// toasts or a tip, which all live at the top.
use crate::app::{App, Kind};
use crate::theme::*;
use crate::ui::dots::{icon_sized, icon_sized_size, led_text, led_text_w, meter, meter_w, LED_DOT, LED_GAP, LED_H};
use crate::ui::draw::Rgba;
use crate::ui::{rrect, rrect_border};
use crate::view::{Cx, Spec, View};
use smithay_client_toolkit::reexports::calloop::{
    channel,
    timer::{TimeoutAction, Timer},
    LoopHandle, RegistrationToken,
};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::time::{Duration, Instant};
use crate::gfx::Canvas;
use tiny_skia::{PixmapPaint, Transform};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum What {
    Volume,
    Mic,
    Brightness,
    Keyboard,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Show {
    pub what: What,
    /// 0-1 (volume can go past 1).
    pub level: f32,
    pub muted: bool,
    /// When it appeared (it stays up while changes keep coming).
    pub since: Instant,
    /// When it is gone; the last FADE ms fade.
    pub until: Instant,
}

#[derive(Default)]
pub struct Osd {
    pub shown: Option<Show>,
    timer: Option<RegistrationToken>,
}

const HOLD: u64 = 1200;
const FADE: u64 = 250;
const INTRO: u64 = 160;

/// Something changed: show it (or keep showing, with the new value).
pub fn show(app: &mut App, what: What, level: f32, muted: bool) {
    // An open dropdown that shows this already says it.
    let shown_by = match what {
        What::Volume | What::Mic => "Sound",
        What::Brightness => "Light",
        What::Keyboard => "Power",
    };
    // Nor under the lock screen, where it can't be seen.
    if app.st.open.as_ref().map_or(false, |o| o.panel == shown_by) || crate::idle::locked() {
        return;
    }
    let now = Instant::now();
    let since = app.st.osd.shown.filter(|s| s.until > now).map_or(now, |s| s.since);
    app.st.osd.shown = Some(Show { what, level, muted, since, until: now + Duration::from_millis(HOLD) });
    if !app.wins.iter().any(|w| w.kind == Kind::Osd) {
        let focused = app.st.bar.focused.clone();
        let Some(out) = app.output_named(&focused).or_else(|| app.outputs.outputs().next()) else { return };
        app.open(Kind::Osd, out, Box::new(OsdView::default()));
    }
    for w in app.wins.iter_mut().filter(|w| w.kind == Kind::Osd) {
        w.dirty = true;
    }
    // Wake once to start the fade (frames run it from there), once to close.
    if let Some(t) = app.st.osd.timer.take() {
        app.lp.remove(t);
    }
    let mut fading = false;
    let t = app.lp.insert_source(Timer::from_duration(Duration::from_millis(HOLD - FADE)), move |_, _, app: &mut App| {
        if !fading {
            fading = true;
            for w in app.wins.iter_mut().filter(|w| w.kind == Kind::Osd) {
                w.dirty = true;
            }
            return TimeoutAction::ToDuration(Duration::from_millis(FADE + 10));
        }
        app.st.osd.timer = None;
        app.st.osd.shown = None;
        app.close_kind(Kind::Osd);
        TimeoutAction::Drop
    });
    app.st.osd.timer = t.ok();
}

fn pct(v: f32) -> i32 {
    (v * 100.0).round() as i32
}

/// A new picture of the sound: the volume or a mute changed?
pub fn sound(app: &mut App, new: &crate::audio::Sound) {
    let old = &app.st.sound;
    // The first reading, or the server coming back, is not a change.
    if old.sinks.is_empty() || new.sinks.is_empty() {
        return;
    }
    if pct(old.volume) != pct(new.volume) || old.muted != new.muted {
        show(app, What::Volume, new.volume, new.muted);
    } else if old.mic_muted != new.mic_muted {
        // Only the mute: apps with automatic gain move the mic level all call long.
        show(app, What::Mic, new.mic_volume, new.mic_muted);
    }
}

/// The keyboard light, through UPower, which announces every change made
/// through it (the Fn key script asks UPower too). Event-driven.
pub fn start(h: &LoopHandle<'static, App>) {
    let (tx, rx) = channel::channel::<f32>();
    std::thread::spawn(move || {
        futures_lite::future::block_on(async {
            use futures_lite::StreamExt;
            const UP: &str = "org.freedesktop.UPower";
            const PATH: &str = "/org/freedesktop/UPower/KbdBacklight";
            const IFACE: &str = "org.freedesktop.UPower.KbdBacklight";
            let Some(c) = crate::bus::system() else { return };
            let Ok(m) = c.call_method(Some(UP), PATH, Some(IFACE), "GetMaxBrightness", &()).await else { return };
            let max: i32 = m.body().deserialize().unwrap_or(0);
            if max <= 0 {
                return;
            }
            let Ok(rule) = zbus::MatchRule::builder()
                .msg_type(zbus::message::Type::Signal)
                .sender(UP)
                .and_then(|b| b.path(PATH))
                .and_then(|b| b.interface(IFACE))
                .and_then(|b| b.member("BrightnessChanged"))
                .map(|b| b.build())
            else {
                return;
            };
            let Ok(mut st) = zbus::MessageStream::for_match_rule(rule, &c, Some(8)).await else { return };
            while let Some(Ok(m)) = st.next().await {
                if let Ok(v) = m.body().deserialize::<i32>() {
                    let _ = tx.send(v as f32 / max as f32);
                }
            }
        });
    });
    h.insert_source(rx, |ev, _, app: &mut App| {
        if let channel::Event::Msg(v) = ev {
            show(app, What::Keyboard, v, false);
        }
    })
    .ok();
}

// ---- the pill -----------------------------------------------------------------------

/// Seven-row glyphs in the bar's LED dot.
const SPEAKER: &[&str] = &["...#.....", "..##...#.", "####.#..#", "####.#..#", "####.#..#", "..##...#.", "...#....."];
const SPEAKER_OFF: &[&str] = &["...#.....", "..##.....", "####.#.#.", "####..#..", "####.#.#.", "..##.....", "...#....."];
const SUN: &[&str] = &["#..#..#", ".#...#.", "..###..", "#.###.#", "..###..", ".#...#.", "#..#..#"];
const KEYBOARD: &[&str] = &["#########", "#.......#", "#.#.#.#.#", "#.......#", "#.#####.#", "#.......#", "#########"];

const H: f32 = 52.0;
const PAD_X: f32 = 20.0;
/// Two dark LED columns between icon, meter and value, so all three sit on
/// the same dot grid.
const SPACE: f32 = 3.0 * (LED_DOT + LED_GAP) - LED_DOT;
/// Room for the widest icon (nine columns) and value ("100", "OFF").
const ICON_W: f32 = 9.0 * (LED_DOT + LED_GAP) - LED_GAP;
const VALUE_W: f32 = 17.0 * (LED_DOT + LED_GAP) - LED_GAP;
const DOTS: usize = 32;
// The meter is in the LED dot too, on the glyphs' middle row: one grid.
const DOT: f32 = LED_DOT;
const DOT_GAP: f32 = LED_GAP;
/// Clear space around the pill for its bloom and its rise.
const MARGIN: f32 = 10.0;
const RISE: f32 = 8.0;
/// From the bottom edge of the screen.
const BOTTOM: i32 = 64;

fn width() -> f32 {
    PAD_X + ICON_W + SPACE + meter_w(DOTS, DOT, DOT_GAP) + SPACE + VALUE_W + PAD_X
}

/// Icon, its colour, the meter's colour and the value, for what's shown.
fn look(s: &Show) -> (&'static [&'static str], Rgba, Rgba, String, Rgba) {
    let tint = match s.what {
        What::Volume => MAUVE,
        What::Mic => PEACH,
        What::Brightness => YELLOW,
        What::Keyboard => LAVENDER,
    };
    let icon = match s.what {
        What::Volume if s.muted => SPEAKER_OFF,
        What::Volume => SPEAKER,
        What::Mic => crate::privacy::MIC,
        What::Brightness => SUN,
        What::Keyboard => KEYBOARD,
    };
    if s.muted {
        return (icon, RED, OVERLAY0, "OFF".into(), RED);
    }
    // Past 100% (another app can push it there) the number turns peach.
    let value = pct(s.level).max(0);
    (icon, TEXT, tint, value.to_string(), if value > 100 { PEACH } else { TEXT })
}

#[derive(Default)]
pub struct OsdView {
    /// What the card shows, so a frame that only fades reuses it.
    card: Option<(Show, Canvas)>,
    /// The latest picture (its clocks move on while the card stays).
    at: Option<Show>,
}

impl View for OsdView {
    fn spec(&self) -> Spec {
        Spec {
            layer: Layer::Overlay,
            anchor: Anchor::BOTTOM,
            exclusive: 0,
            keyboard: KeyboardInteractivity::None,
            namespace: "dotshell-osd",
            margin: (0, 0, BOTTOM - MARGIN as i32, 0),
        }
    }

    fn size(&mut self, _: &mut Cx) -> (u32, u32) {
        ((width() + 2.0 * MARGIN) as u32, (H + 2.0 * MARGIN + RISE) as u32)
    }

    fn draw(&mut self, cx: &mut Cx, pm: &mut Canvas) {
        let Some(s) = cx.st.osd.shown else { return };
        self.at = Some(s);
        let now = cx.now;
        let same = |a: &Show| a.what == s.what && a.muted == s.muted && pct(a.level) == pct(s.level);
        if !self.card.as_ref().map_or(false, |(a, _)| same(a)) {
            if let Some(p) = card(&s, pm.width(), pm.height()) {
                self.card = Some((s, p));
            }
        }
        let Some((_, card)) = &self.card else { return };
        use crate::ui::anim::{hypr, t};
        // In: a quick fade as it rises into place. Out: a fade as it sinks a little.
        let intro = t(s.since, now, INTRO);
        let left = s.until.saturating_duration_since(now).as_secs_f32() * 1000.0;
        let outro = 1.0 - (left / FADE as f32).clamp(0.0, 1.0);
        let opacity = intro.min(1.0 - outro);
        let dy = RISE * (1.0 - hypr(t(s.since, now, 220))) + 4.0 * outro * outro;
        let pp = PixmapPaint { opacity, ..Default::default() };
        pm.draw_canvas(0, dy.round() as i32, card, &pp, Transform::identity());
    }

    fn input(&self) -> Option<Vec<(i32, i32, i32, i32)>> {
        // Never in the way of the pointer.
        Some(vec![])
    }

    fn animating(&self, now: Instant) -> bool {
        // Only the way in and the way out move; the hold needs no frames.
        self.at.as_ref().map_or(false, |s| {
            let fading = s.until.checked_sub(Duration::from_millis(FADE)).map_or(true, |f| now >= f);
            now < s.since + Duration::from_millis(220) || (fading && now < s.until)
        })
    }
}

/// The pill at full opacity, at rest (y = MARGIN).
fn card(s: &Show, w: u32, h: u32) -> Option<Canvas> {
    let mut pm = Canvas::new(w, h)?;
    let (x0, y0, cw) = (MARGIN, MARGIN, width());
    rrect(&mut pm, x0, y0, cw, H, H / 2.0, BASE.a(0.96));
    rrect_border(&mut pm, x0, y0, cw, H, H / 2.0, TEXT.a(0.14));
    let (icon, ic, mc, value, vc) = look(s);
    let mid = y0 + H / 2.0;
    let (iw, ih) = icon_sized_size(icon, LED_DOT, LED_GAP);
    let ix = x0 + PAD_X + ((ICON_W - iw) / 2.0).round();
    icon_sized(&mut pm, ix, (mid - ih / 2.0).round(), icon, LED_DOT, LED_GAP, ic, GLOW);
    let mx = x0 + PAD_X + ICON_W + SPACE;
    // Three rows deep, the glyphs' middle three: an LED level bar.
    for row in [-1.0, 0.0, 1.0] {
        meter(&mut pm, mx, (mid - DOT / 2.0 + row * (DOT + DOT_GAP)).round(), s.level.min(1.0), DOTS, DOT, DOT_GAP, mc);
    }
    // The value, right-aligned in its slot.
    let vw = led_text_w(&value);
    led_text(&mut pm, x0 + cw - PAD_X - vw, (mid - LED_H / 2.0).round(), &value, vc, GLOW, 1);
    Some(pm)
}

/// For --shot: the pill as it rests, showing `s`.
pub fn shot_view(st: &mut crate::state::State, what: What, level: f32, muted: bool) -> Box<dyn View> {
    // Shown long enough ago that it has risen, long before it fades.
    let now = Instant::now() + Duration::from_secs(5);
    st.osd.shown = Some(Show { what, level, muted, since: now - Duration::from_secs(1), until: now + Duration::from_secs(5) });
    Box::new(OsdView::default())
}
