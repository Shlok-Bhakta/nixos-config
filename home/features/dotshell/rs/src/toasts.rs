// Toasts.qml and NotifCard.qml. New notifications drop in under the
// top-right corner of the focused monitor for a few seconds; critical ones
// stay until clicked. notifs.rs owns the clocks; this draws the cards, takes
// their clicks, and keeps the surface open only while there is something to
// show.
use crate::app::{App, Kind};
use crate::notify::Notif;
use crate::theme::*;
use crate::ui::dots::{icon_sized, icon_sized_size};
use crate::art;
use crate::ui::text::{Style, Text};
use crate::ui::{fill, rrect, rrect_border, Hit};
use crate::view::{out_cubic, progress, Cx, Pointer, Spec, View, BTN_LEFT};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::time::{Duration, Instant};
use crate::gfx::Canvas;
use tiny_skia::{PixmapPaint, Transform};

// Qt's line heights for the font at 14, 13 and 12 px (ascent + descent).
const SUMMARY_H: f32 = 16.0;
const BODY_H: f32 = 18.0;
const SIDE: f32 = 47.;
const INSET: f32 = SIDE + 29.;
const PILL_H: f32 = 26.0;

/// Where a card's pieces go at a width, before folding.
struct Layout {
    h: f32,
    summary: Option<f32>,
    body: Option<(f32, f32)>,
    /// (x, y, w) of each button, in card coordinates.
    pills: Vec<(f32, f32, f32)>,
}

fn layout(text: &mut Text, n: &Notif, w: f32) -> Layout {
    let bw = w - INSET;
    let mut y = 23.;
    let mut summary = None;
    if !n.summary.is_empty() {
        y += 7.0;
        summary = Some(y);
        y += SUMMARY_H;
    }
    let mut body = None;
    if !n.body.is_empty() {
        y += 7.0;
        let (_, h) = text.measure(&n.body, Style::new(14.0, SUBTEXT1).phase(false).lines(3).line(BODY_H), Some(bw));
        let h = h.max(BODY_H);
        body = Some((y, h));
        y += h;
    }
    let mut pills = vec![];
    let labels: Vec<&str> = n.buttons().map(|a| a.1.as_str()).collect();
    if !labels.is_empty() {
        // A Flow: left to right, wrapping, 8 apart.
        y += 7.0 + 2.0;
        let (mut px, mut py) = (0.0, y);
        for l in labels {
            let (lw, _) = text.measure(l, Style::new(13.0, MAUVE).phase(true), None);
            let pw = (lw + 22.0).min(bw);
            if px > 0.0 && px + pw > bw {
                px = 0.0;
                py += PILL_H + 8.0;
            }
            pills.push((SIDE + px, py, pw));
            px += pw + 8.0;
        }
        y = py + PILL_H;
    }
    Layout { h: y + 11.0, summary, body, pills }
}

/// NotifCard.qml's height at width w, unfolded.
pub fn card_height(text: &mut Text, n: &Notif, w: f32) -> f32 {
    layout(text, n, w).h
}

/// Draws one card into its own pixmap (w x height x fold: it clips as it
/// folds). `bg` is the card's own fill (none when a toast holds it);
/// `pointer` is in card coordinates. Hits come back in card coordinates.
pub fn card(text: &mut Text, n: &Notif, age: &str, w: f32, fold: f32, bg: bool, pointer: Option<(f32, f32)>) -> (Option<Canvas>, Vec<Hit>) {
    let lay = layout(text, n, w);
    let h = (lay.h * fold).ceil();
    let mut hits = vec![Hit { x: 0.0, y: 0.0, w, h, id: format!("card:{}", n.id) }];
    let Some(mut pm) = Canvas::new(w.ceil() as u32, h.max(1.0) as u32) else { return (None, hits) };
    if bg {
        fill(&mut pm, 0., h-1., w, 1., TEXT.a(0.1));
    }
    let bw = w - INSET;
    let app = if n.app.is_empty() { "System" } else { n.app.as_str() };
    let tint = if n.critical { RED } else { crate::notifs::tint(app) };
    let glyph = match app.to_lowercase().as_str() {
        "discord" | "messages" | "telegram" | "bluebubbles" | "signal" => art::BUBBLE,
        "phone" | "kde connect" => art::PHONE,
        "firefox" | "chromium" => art::INBOX,
        _ => art::BELL,
    };
    let (iw,ih) = icon_sized_size(glyph, 2.5, 1.);
    icon_sized(&mut pm, (40.-iw)*0.5, (lay.h-ih)*0.5, glyph, 2.5, 1., tint, 0.9);
    let age_style=Style::new(13., SUBTEXT0).phase(false);
    let aw=text.measure(age,age_style,Some(108.)).0;
    text.draw(&mut pm,SIDE,6.,app,Style::new(13.,tint).phase(false),Some(bw-aw-10.));
    text.draw(&mut pm,w-30.-aw,6.,age,age_style,Some(108.));
    if bg {
        let dx=w-27.;
        let hot = pointer.is_some_and(|(x,y)| x>=dx && y>=0. && y<=h);
        icon_sized(&mut pm,dx+7.,lay.h*0.5-7.,art::CLOSE,2.,1.,if hot { RED } else { SUBTEXT0 },0.);
        hits.push(Hit { x:dx, y:0., w:27., h, id:format!("dismiss:{}",n.id) });
    }
    if let Some(y) = lay.summary {
        // Qt puts the 14 px baseline a pixel lower than cosmic-text does.
        text.draw(&mut pm, SIDE, y + 1.0, &n.summary, Style::new(15.0, TEXT).phase(true).line(SUMMARY_H), Some(bw));
    }
    if let Some((y, _)) = lay.body {
        text.draw(&mut pm, SIDE, y, &n.body, Style::new(14.0, SUBTEXT1).phase(false).lines(3).line(BODY_H), Some(bw));
    }
    for (i, ((px, py, pw), (_, label))) in lay.pills.iter().zip(n.buttons()).enumerate() {
        let hot = pointer.map_or(false, |(x, y)| x >= *px && x < px + pw && y >= *py && y < py + PILL_H);
        rrect(&mut pm, *px, *py, *pw, PILL_H, 7.0, MAUVE.a(if hot { 0.22 } else { 0.12 }));
        let st = Style::new(13.0, MAUVE).phase(true);
        let (lw, lh) = text.measure(label, st, Some(pw - 22.0));
        text.draw(&mut pm, px + (pw - lw) / 2.0, py + (PILL_H - lh) / 2.0, label, st, Some(pw - 22.0));
        hits.push(Hit { x: *px, y: *py, w: *pw, h: PILL_H, id: format!("act:{}:{i}", n.id) });
    }
    hits.retain(|h| h.y < pm.height() as f32);
    (Some(pm), hits)
}

/// Lays `src` on `dst` at (x, y) faded to `opacity`.
pub fn lay(dst: &mut Canvas, src: &Canvas, x: f32, y: f32, opacity: f32) {
    let pp = PixmapPaint { opacity: opacity.clamp(0.0, 1.0), ..Default::default() };
    dst.draw_canvas(0, 0, src, &pp, Transform::from_translate(x.round(), y.round()));
}

/// "card:3" or "act:3:1" to (id, button).
pub fn parse_hit(id: &str) -> Option<(u32, Option<usize>)> {
    if let Some(n) = id.strip_prefix("card:") {
        return Some((n.parse().ok()?, None));
    }
    let (n, b) = id.strip_prefix("act:")?.split_once(':')?;
    Some((n.parse().ok()?, Some(b.parse().ok()?)))
}

const WIDTH: f32 = 400.0;
const SPACING: f32 = 8.0;

#[derive(Default)]
pub struct Toasts {
    pointer: Option<(f32, f32)>,
    pressed: Option<String>,
    hits: Vec<Hit>,
    /// Each toast's frame as drawn: (id, x, y, w, h).
    frames: Vec<(u32, f32, f32, f32, f32)>,
    /// Until when a toast is still arriving or leaving.
    until: Option<Instant>,
}

impl Toasts {
    pub fn new() -> Toasts {
        Toasts::default()
    }

    /// Each toast's (id, top, folded height).
    fn column(cx: &mut Cx) -> Vec<(u32, f32, f32)> {
        let mut out = vec![];
        let mut y = 0.0;
        for id in cx.st.notifs.toasts.clone() {
            let Some(n) = cx.st.notifs.get(id) else { continue };
            let (_, fold) = cx.st.notifs.exit(id, cx.now);
            let h = card_height(cx.text, n, WIDTH) * fold;
            out.push((id, y, h));
            y += h + SPACING;
        }
        out
    }

    fn hover(&self, cx: &mut Cx) {
        let id = self.pointer.and_then(|(px, py)| self.frames.iter().find(|f| px >= f.1 && px < f.1 + f.3 && py >= f.2 && py < f.2 + f.4).map(|f| f.0));
        cx.st.notifs.hover(id, cx.now);
    }
}

impl View for Toasts {
    fn spec(&self) -> Spec {
        Spec {
            layer: Layer::Overlay,
            anchor: Anchor::TOP | Anchor::RIGHT,
            exclusive: 0,
            keyboard: KeyboardInteractivity::None,
            namespace: "dotshell-toasts",
            margin: (6, 8, 0, 0),
        }
    }

    fn size(&mut self, cx: &mut Cx) -> (u32, u32) {
        let col = Self::column(cx);
        let h = col.last().map_or(0.0, |c| c.1 + c.2);
        (WIDTH as u32, h.ceil().max(1.0) as u32)
    }

    fn draw(&mut self, cx: &mut Cx, pm: &mut Canvas) {
        self.hits.clear();
        self.frames.clear();
        self.until = None;
        for (id, y, h) in Self::column(cx) {
            let nf = &cx.st.notifs;
            let Some(n) = nf.get(id) else { continue };
            let since = nf.intro.get(&id).copied().unwrap_or(cx.now - Duration::from_secs(1));
            // Arriving: slides in from the screen edge as it fades up.
            let appear = out_cubic(progress(since, cx.now, 160));
            let slide = 24.0 * (1.0 - out_cubic(progress(since, cx.now, 200)));
            let (shift, fold) = nf.exit(id, cx.now);
            self.until = self.until.max(nf.anim_end(id));
            let x = slide + shift;
            let local = self.pointer.map(|(px, py)| (px - x, py - y));
            // No age on a toast: it has only just come (the panel's cards keep theirs).
            let (img, hits) = card(cx.text, n, "", WIDTH, fold, false, local);
            let Some(mut frame) = Canvas::new(WIDTH as u32, h.ceil().max(1.0) as u32) else { continue };
            rrect(&mut frame, 0.0, 0.0, WIDTH, h, 10.0, BASE.a(0.96));
            rrect_border(&mut frame, 0.0, 0.0, WIDTH, h, 10.0, TEXT.a(0.14));
            if let Some(img) = img {
                lay(&mut frame, &img, 0.0, 0.0, 1.0);
            }
            lay(pm, &frame, x, y, appear * fold);
            self.hits.extend(hits.into_iter().map(|mut ht| {
                ht.x += x;
                ht.y += y;
                ht
            }));
            self.frames.push((id, x, y, WIDTH, h));
        }
        // Toasts move under a still pointer as others come and go.
        self.hover(cx);
    }

    fn input(&self) -> Option<Vec<(i32, i32, i32, i32)>> {
        Some(self.frames.iter().map(|f| (f.1 as i32, f.2 as i32, f.3.ceil() as i32, f.4.ceil() as i32)).collect())
    }

    fn clickable(&self, x: f32, y: f32) -> bool {
        self.hits.iter().any(|h| h.contains(x, y))
    }

    fn pointer(&mut self, cx: &mut Cx, ev: &Pointer) {
        let at = |s: &Self, x: f32, y: f32| s.hits.iter().rev().find(|h| h.contains(x, y)).map(|h| h.id.clone());
        match *ev {
            Pointer::Enter(x, y) | Pointer::Motion(x, y) => {
                self.pointer = Some((x, y));
                self.hover(cx);
            }
            Pointer::Leave => {
                self.pointer = None;
                self.pressed = None;
                self.hover(cx);
            }
            Pointer::Press { x, y, button } if button == BTN_LEFT => self.pressed = at(self, x, y),
            Pointer::Release { x, y, button } if button == BTN_LEFT => {
                let (Some(id), Some(p)) = (at(self, x, y), self.pressed.take()) else { return };
                if id != p {
                    return;
                }
                match parse_hit(&id) {
                    Some((n, None)) => cx.st.notifs.click(n, cx.now),
                    Some((n, Some(b))) => cx.st.notifs.press(n, b, cx.now),
                    None => return,
                }
                self.until = self.until.max(Some(cx.now + Duration::from_millis(crate::notifs::SLIDE_MS + crate::notifs::FOLD_MS)));
                cx.out.push(crate::view::Out::Changed);
            }
            _ => {}
        }
    }

    fn animating(&self, now: Instant) -> bool {
        self.until.map_or(false, |u| u > now)
    }

    fn hit_rect(&self, id: &str) -> Option<(f32, f32, f32, f32)> {
        crate::panels::find_hit(&self.hits, id)
    }
}

/// Notifications after a turn of the event loop: they follow the open
/// dropdown and the clock. True if anything changed, and what to tell the
/// server.
pub fn pump(st: &mut crate::state::State, now: Instant) -> (bool, Vec<crate::notify::Ask>) {
    let focused = &st.bar.focused;
    let watching = st.open.as_ref().map_or(false, |o| o.panel == "Notif");
    // A dropdown on this screen's right side would sit under the toasts,
    // as would the clock's blind pulled down to the calendar (its pocket).
    let covered = st.open.as_ref().map_or(false, |o| o.monitor == *focused) || st.blind.covers(focused);
    let nf = &mut st.notifs;
    let mut changed = nf.sync(watching, covered, now);
    changed |= nf.reap(now);
    let beads = nf.beads();
    if st.bar.beads != beads || st.bar.quiet != nf.quiet {
        st.bar.beads = beads;
        st.bar.quiet = nf.quiet;
        changed = true;
    }
    (changed, nf.outbox.drain(..).collect())
}

/// After every turn of the event loop: follow the open dropdown, let time
/// pass for the toasts, send closes and actions to the server, keep the
/// bar's beads current, and show the toasts surface on the focused monitor
/// only while it has something to show. Returns how long the loop may sleep.
pub fn tick(app: &mut App) -> Option<Duration> {
    let now = Instant::now();
    // Dialogs past their time close as expired (and answer 2, below).
    let late: Vec<u32> = app.dialogs.iter().filter(|(_, (_, at))| *at <= now).map(|(id, _)| *id).collect();
    for id in late {
        if app.st.notifs.get(id).is_some() {
            app.st.notifs.close(id, crate::notifs::EXPIRED);
        } else {
            app.answer(id, 2);
        }
    }
    let next_dialog = app.dialogs.values().map(|(_, at)| at.saturating_duration_since(now)).min();
    let focused = app.st.bar.focused.clone();
    let covered = app.st.open.as_ref().map_or(false, |o| o.monitor == focused) || app.st.blind.covers(&focused);
    let (changed, outbox) = pump(&mut app.st, now);
    for a in outbox {
        use crate::notify::Ask;
        match a {
            // A timer's buttons; its notifications never reach the bus.
            Ask::Action(id, key) if crate::timer::ours(id) => {
                crate::timer::action(&mut app.st, &key);
                app.dirty_all();
            }
            Ask::Closed(id, _) if crate::timer::ours(id) => {}
            // Our dialogs answer their asker, not the bus.
            Ask::Action(id, key) if id >= crate::notifs::DIALOG => app.answer(id, if key == "accept" { 0 } else { 1 }),
            Ask::Closed(id, why) if id >= crate::notifs::DIALOG => app.answer(id, if why == crate::notifs::EXPIRED { 2 } else { 3 }),
            a => {
                let _ = app.services.notify.try_send(a);
            }
        }
    }

    let show = !app.st.notifs.toasts.is_empty() && !covered;
    let have = app.wins.iter().position(|w| w.kind == Kind::Toasts);
    let target = app.output_named(&focused).or_else(|| app.outputs.outputs().next());
    match (show, have, target) {
        (true, None, Some(out)) => app.open(Kind::Toasts, out, Box::new(Toasts::new())),
        // Focus moved to another monitor: the toasts follow it, as they are.
        (true, Some(i), Some(out)) if app.wins[i].output != out => {
            let w = app.wins.remove(i);
            app.open(Kind::Toasts, out, w.view);
        }
        (false, Some(_), _) => {
            app.close_kind(Kind::Toasts);
            app.st.notifs.hover(None, now);
        }
        _ => {}
    }
    if changed {
        app.dirty_all();
    }
    let toast = app.st.notifs.next_wake().map(|t| t.saturating_duration_since(now));
    [toast, next_dialog].into_iter().flatten().min()
}
