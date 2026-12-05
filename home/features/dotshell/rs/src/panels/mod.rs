// Dropdowns: one at a time, hanging under the bar icon that opened them. The
// frame (glass card, the neck rising to the icon, the opening fade and
// settle) is here; each panel only lays out its column and handles its ids.
mod body;
mod bt;
mod clock;
mod kit;
mod music;
mod phone;
mod notif;
mod sound;
mod sys;
mod wifi;

use crate::state::State;
use crate::theme::*;
use crate::ui::{rrect, rrect_border, Hit, Ui};
use crate::view::{out_cubic, progress, Cx, Key, Out, Pointer, Spec, View, keys};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::time::Instant;
use tiny_skia::{FillRule, PathBuilder, Pixmap, PixmapPaint, Stroke, Transform};

/// What a dropdown implements.
pub trait Panel {
    fn width(&self) -> f32 {
        412.0
    }
    /// Lays out (and, when ui.pm is set, draws) the column. Register clickable
    /// things with ui.hit(); ids starting with "drag:" report drags instead.
    fn ui(&mut self, ui: &mut Ui, st: &State);
    fn click(&mut self, _id: &str, _cx: &mut Cx) {}
    fn scroll(&mut self, _id: &str, _dir: i32, _cx: &mut Cx) {}
    /// A press or drag on a "drag:" id; `frac` is 0-1 across the hit.
    fn drag(&mut self, _id: &str, _frac: f32, _cx: &mut Cx) {}
    /// A key the frame did not use (it takes Escape). True if handled.
    fn key(&mut self, _k: &Key, _cx: &mut Cx) -> bool {
        false
    }
    fn animating(&self, _now: Instant) -> bool {
        false
    }
    /// Clipboard text for a text field, if the panel has one open.
    fn paste(&mut self, _text: &str, _cx: &mut Cx) {}
}

/// Builds the dropdown called `name`.
pub fn make(name: &str, st: &mut State, fresh: bool) -> Option<Box<dyn View>> {
    let panel: Box<dyn Panel> = match name {
        "Sound" => Box::new(sound::Sound::new(st)),
        "Wifi" => Box::new(wifi::Wifi::new(st)),
        "Bt" => Box::new(bt::Bt::new(st)),
        "Music" => Box::new(music::Music::new(st)),
        "Clock" => Box::new(clock::Clock::new(st)),
        "Sys" => Box::new(sys::Sys::new(st)),
        "Body" => Box::new(body::Body::new(st)),
        "Phone" => Box::new(phone::Phone::new(st)),
        "Notif" => Box::new(notif::NotifPanel::new(st)),
        _ => return None,
    };
    Some(Box::new(PanelView::new(panel, fresh)))
}

const NECK: f32 = 12.0;
const TOP: f32 = 2.0;
const PAD: f32 = 16.0;

pub struct PanelView {
    panel: Box<dyn Panel>,
    fresh: bool,
    since: Instant,
    height: f32,
    x: f32,
    point: f32,
    hits: Vec<Hit>,
    pointer: Option<(f32, f32)>,
    pressed: Option<String>,
}

impl PanelView {
    fn new(panel: Box<dyn Panel>, fresh: bool) -> PanelView {
        PanelView { panel, fresh, since: Instant::now(), height: 120.0, x: 8.0, point: 0.0, hits: vec![], pointer: None, pressed: None }
    }

    fn place(&mut self, cx: &Cx) {
        let w = self.panel.width();
        let screen = cx.screen_w;
        self.point = cx.st.open.as_ref().map(|o| o.x).filter(|x| *x >= 0.0).unwrap_or(screen - 8.0);
        self.x = (self.point - w / 2.0).clamp(8.0, (screen - w - 8.0).max(8.0)).round();
    }

    fn hit_at(&self, x: f32, y: f32) -> Option<&Hit> {
        self.hits.iter().rev().find(|h| h.contains(x, y))
    }

    fn drag_to(&mut self, id: &str, x: f32, cx: &mut Cx) {
        if let Some(h) = self.hits.iter().find(|h| h.id == id) {
            let frac = ((x - h.x) / h.w.max(1.0)).clamp(0.0, 1.0);
            let id = id.to_string();
            self.panel.drag(&id, frac, cx);
            cx.out.push(Out::Changed);
        }
    }
}

impl View for PanelView {
    fn spec(&self) -> Spec {
        Spec {
            layer: Layer::Top,
            anchor: Anchor::TOP | Anchor::LEFT,
            exclusive: 0,
            keyboard: KeyboardInteractivity::OnDemand,
            namespace: "dotshell-panel",
            margin: (0, 0, 0, self.x as i32),
        }
    }

    fn size(&mut self, cx: &mut Cx) -> (u32, u32) {
        self.place(cx);
        let w = self.panel.width();
        let mut ui = Ui::new(None, cx.text, PAD, 0.0, w - 2.0 * PAD, None, None);
        self.panel.ui(&mut ui, cx.st);
        self.height = ui.y + 2.0 * PAD;
        (w as u32, (TOP + NECK + self.height + 1.0).ceil() as u32)
    }

    fn draw(&mut self, cx: &mut Cx, pm: &mut Pixmap) {
        let w = self.panel.width();
        let t_fade = if self.fresh { progress(self.since, cx.now, 140) } else { 1.0 };
        let t_move = progress(self.since, cx.now, if self.fresh { 180 } else { 100 });
        let opacity = if self.fresh { out_cubic(t_fade) } else { 1.0 };
        let settle = (if self.fresh { -6.0 } else { -2.0 }) * (1.0 - out_cubic(t_move));

        // Draw at full opacity into a layer, then lay it down faded.
        let mut layer = Pixmap::new(pm.width(), pm.height()).unwrap();
        let card_y = TOP + NECK;
        rrect(&mut layer, 0.0, card_y, w, self.height, 12.0, BASE.a(0.96));
        rrect_border(&mut layer, 0.0, card_y, w, self.height, 12.0, TEXT.a(0.14));
        neck(&mut layer, self.point - self.x, w);
        let mut ui = Ui::new(Some(&mut layer), cx.text, PAD, card_y + PAD + settle, w - 2.0 * PAD, self.pointer, self.pressed.clone());
        self.panel.ui(&mut ui, cx.st);
        self.hits = ui.hits;
        let pp = PixmapPaint { opacity, ..Default::default() };
        pm.draw_pixmap(0, 0, layer.as_ref(), &pp, Transform::identity(), None);
    }

    fn input(&self) -> Option<Vec<(i32, i32, i32, i32)>> {
        Some(vec![(0, (TOP + NECK) as i32, self.panel.width() as i32, self.height.ceil() as i32)])
    }

    fn clickable(&self, x: f32, y: f32) -> bool {
        self.hit_at(x, y).is_some()
    }

    fn pointer(&mut self, cx: &mut Cx, ev: &Pointer) {
        match *ev {
            Pointer::Enter(x, y) | Pointer::Motion(x, y) => {
                self.pointer = Some((x, y));
                if let Some(id) = self.pressed.clone().filter(|i| i.starts_with("drag:")) {
                    self.drag_to(&id, x, cx);
                }
            }
            Pointer::Leave => self.pointer = None,
            Pointer::Press { x, y, .. } => {
                let id = self.hit_at(x, y).map(|h| h.id.clone());
                self.pressed = id.clone();
                if let Some(id) = id.filter(|i| i.starts_with("drag:")) {
                    self.drag_to(&id, x, cx);
                }
            }
            Pointer::Release { x, y, .. } => {
                let id = self.hit_at(x, y).map(|h| h.id.clone());
                if let (Some(id), Some(p)) = (id, self.pressed.take()) {
                    if id == p && !id.starts_with("drag:") {
                        self.panel.click(&id, cx);
                        cx.out.push(Out::Changed);
                    }
                }
            }
            Pointer::Scroll { x, y, dir } => {
                // Off any control the card itself gets it ("" id).
                let id = self.hit_at(x, y).map(|h| h.id.clone()).unwrap_or_default();
                self.panel.scroll(&id, dir, cx);
                cx.out.push(Out::Changed);
            }
        }
    }

    fn paste(&mut self, cx: &mut Cx, text: &str) {
        self.panel.paste(text, cx);
        cx.out.push(Out::Changed);
    }

    fn key(&mut self, cx: &mut Cx, k: &Key) {
        if !self.panel.key(k, cx) && k.code == keys::ESC {
            cx.out.push(Out::ClosePanel);
        }
    }

    fn animating(&self, now: Instant) -> bool {
        progress(self.since, now, 180) < 1.0 || self.panel.animating(now)
    }
}

/// The neck: narrow at the icon, flaring into the card's top edge.
fn neck(pm: &mut Pixmap, point: f32, width: f32) {
    let tip = point.clamp(30.0, width - 30.0);
    let base = TOP + NECK + 1.0;
    let top = TOP + 0.5;
    let mut pb = PathBuilder::new();
    pb.move_to(tip - 16.0, base);
    pb.cubic_to(tip - 7.0, base, tip - 4.0, top, tip, top);
    pb.cubic_to(tip + 4.0, top, tip + 7.0, base, tip + 16.0, base);
    let Some(path) = pb.finish() else { return };
    let mut fill = path.clone();
    {
        let mut pb = PathBuilder::new();
        pb.move_to(tip - 16.0, base);
        pb.cubic_to(tip - 7.0, base, tip - 4.0, top, tip, top);
        pb.cubic_to(tip + 4.0, top, tip + 7.0, base, tip + 16.0, base);
        pb.close();
        if let Some(p) = pb.finish() {
            fill = p;
        }
    }
    // The fill reaches 1px into the card, over its border, so the two read as one.
    pm.fill_path(&fill, &crate::ui::paint(BASE.a(0.96)), FillRule::Winding, Transform::identity(), None);
    let s = Stroke { width: 1.0, ..Default::default() };
    pm.stroke_path(&path, &crate::ui::paint(TEXT.a(0.14)), &s, Transform::identity(), None);
}
