// Notification cards, as the panel and the toasts both show them: how one is
// laid out and drawn, and a Deck of them that arrives, leaves and makes room
// (ui/flow.rs). What a card asks for happens the moment it is asked; the
// card that then slides away is only a picture of it, so closing the panel
// half-way loses nothing and says nothing twice.
use crate::art;
use crate::gfx::Canvas;
use crate::notify::Notif;
use crate::theme::*;
use crate::ui::dots::{icon_sized, icon_sized_size};
use crate::ui::flow::{Enter, Flow, Leave};
use crate::ui::text::{Style, Text};
use crate::ui::{fill, rrect, rrect_border, Hit};
use std::time::Instant;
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

/// Draws one card into its own pixmap. `bg` is the card's own fill (none when a toast holds it);
/// `pointer` is in card coordinates. Hits come back in card coordinates.
pub fn card(text: &mut Text, n: &Notif, age: &str, w: f32, bg: bool, pointer: Option<(f32, f32)>) -> (Option<Canvas>, Vec<Hit>) {
    let lay = layout(text, n, w);
    let h = lay.h.ceil();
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

/// What a card is known by: a sender that restates one thing (a tag) keeps
/// one card.
#[derive(Clone, PartialEq, Debug)]
pub enum Key {
    Id(u32),
    Tag(String),
    /// "All caught up", where the cards would be.
    Empty,
}

pub fn key(n: &Notif) -> Key {
    n.tag.as_ref().map_or(Key::Id(n.id), |t| Key::Tag(t.clone()))
}

/// A card as it is to be shown.
#[derive(Clone)]
pub struct Face {
    pub n: Notif,
    pub age: String,
}

pub struct Deck {
    pub flow: Flow<Key, Option<Face>>,
    w: f32,
    gap: f32,
    /// Toasts: each its own glass, not a row of the panel.
    loose: bool,
}

impl Deck {
    pub fn new(w: f32, gap: f32, loose: bool) -> Deck {
        Deck { flow: Flow::default(), w, gap, loose }
    }

    /// The cards there should be, top to bottom.
    pub fn sync(&mut self, text: &mut Text, faces: Vec<Face>, empty: Option<f32>, now: Instant, hold: Option<&Key>) {
        use crate::ui::flow::{FOLD, FOLD_ALL};
        let all = self.flow.items.iter().any(|i| i.going() && i.swept());
        let (wait, ms) = if all { FOLD_ALL } else { FOLD };
        let mut want: Vec<(Key, Option<Face>, f32)> = faces.into_iter().map(|f| (key(&f.n), card_height(text, &f.n, self.w) + self.gap, f)).map(|(k, h, f)| (k, Some(f), h)).collect();
        if let (true, Some(h)) = (want.is_empty(), empty) {
            want.push((Key::Empty, None, h));
        }
        self.flow.sync(
            want,
            now,
            self.loose,
            hold,
            |k| if *k == Key::Empty { Enter::Appear(wait, ms) } else { Enter::Arrive },
            |k, _| if *k == Key::Empty { Leave::Tuck(crate::ui::flow::GAP_MS) } else { Leave::Slide(1.0) },
        );
    }

    /// The column's height now, without the last one's spacing.
    pub fn height(&self, now: Instant) -> f32 {
        (self.flow.height(now) - self.gap).max(0.0)
    }

    /// Everything goes at once, but what `keep` keeps: the ones in sight
    /// (from `top`, `view` tall) one after another, their room as one.
    pub fn sweep(&mut self, top: f32, view: f32, now: Instant, keep: impl Fn(&Notif) -> bool) {
        self.flow.sweep(top, view, now, |v| v.as_ref().is_some_and(|f| !keep(&f.n)));
    }

    /// Draws the cards with the column's top at (x0, y0) of `cv`, which is
    /// `view` tall; the hits come back in the same coordinates. Ghosts have none.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, text: &mut Text, cv: &mut Canvas, x0: f32, y0: f32, view: f32, pointer: Option<(f32, f32)>, now: Instant) -> Vec<Hit> {
        let mut out = vec![];
        let spots = self.flow.spots(now);
        // Those leaving first: the ones closing in pass over them.
        let mut order: Vec<usize> = (0..spots.len()).collect();
        order.sort_by_key(|&i| !self.flow.items[i].going());
        for i in order {
            let (it, s) = (&self.flow.items[i], spots[i]);
            let Some(f) = &it.val else { continue };
            let (x, y) = ((x0 + s.x).round(), (y0 + s.y).round());
            // A swept one fades whole; the window closes over it.
            let room = if it.swept() { card_height(text, &f.n, self.w) } else { s.h - self.gap }.ceil();
            if room < 1.0 || y + room <= 0.0 || y >= view {
                continue;
            }
            let (img, hits) = card(text, &f.n, &f.age, self.w, !self.loose, pointer.map(|(px, py)| (px - x, py - y)));
            let Some(img) = img else { continue };
            let Some(mut frame) = Canvas::new(self.w as u32, room as u32) else { continue };
            if self.loose {
                rrect(&mut frame, 0.0, 0.0, self.w, room, 10.0, BASE.a(0.96));
                rrect_border(&mut frame, 0.0, 0.0, self.w, room, 10.0, TEXT.a(0.14));
            }
            lay(&mut frame, &img, 0.0, if s.under { room - img.height() as f32 } else { 0.0 }, 1.0);
            lay(cv, &frame, x, y, s.alpha);
            if !it.going() {
                out.extend(hits.into_iter().filter(|h| h.y < room).map(|h| Hit { x: h.x + x, y: h.y + y, h: h.h.min(room - h.y), ..h }));
            }
        }
        out
    }

    /// "All caught up", as far as it has faded in (at the column's top).
    pub fn empty(&self, now: Instant) -> Option<f32> {
        let n = self.flow.items.iter().position(|i| i.key == Key::Empty)?;
        Some(self.flow.spots(now)[n].alpha)
    }

    /// Each card that is here to stay: (id, x, y, w, h) with the column at (0, 0).
    pub fn frames(&self, now: Instant) -> Vec<(u32, f32, f32, f32, f32)> {
        let spots = self.flow.spots(now);
        self.flow.items.iter().zip(spots).filter(|(i, _)| !i.going()).filter_map(|(i, s)| Some((i.val.as_ref()?.n.id, s.x, s.y, self.w, (s.h - self.gap).max(0.0)))).collect()
    }

    /// The card with this id moved just now: a click on it was meant for
    /// another.
    pub fn unsettled(&self, id: u32, now: Instant) -> bool {
        self.flow.items.iter().any(|i| i.val.as_ref().is_some_and(|f| f.n.id == id) && i.unsettled(now))
    }
}

/// A click on a card: the default action, if there is one, and dismiss.
pub fn click(nf: &mut crate::notifs::Notifs, id: u32) {
    let Some(n) = nf.get(id) else { return };
    if n.actions.iter().any(|a| a.0 == "default") {
        nf.act(id, "default");
    }
    // (Acting closes it already, unless it is resident.)
    nf.dismiss(id);
}
