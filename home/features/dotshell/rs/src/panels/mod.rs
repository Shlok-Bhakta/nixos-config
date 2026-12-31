// Dropdowns: one at a time, hanging under the bar icon that opened them. The
// frame (glass card, the neck rising to the icon, the opening fade and
// settle) is here; each panel only lays out its column and handles its ids.
// Two dropdowns hang from the bar: the bell, and settings, whose pages
// (settings.rs) are the network, sound, power, system, phone and body
// dropdowns that used to have bar icons of their own. (The clock's is not a
// dropdown: it is the blind, blind/.)
mod body;
mod bt;
mod drawer;
pub(crate) mod kit;
pub(crate) mod phone;
mod notif;
mod settings;
pub(crate) mod phase;
pub(crate) mod glyph;
mod sound;
mod sys;
mod wifi;

use crate::state::State;
use crate::ui::draw::Rgba;
use crate::theme::*;
use crate::ui::{rrect, rrect_border, Hit, Ui};
use crate::view::{out_cubic, Cx, Key, Out, Pointer, Spec, View, keys, BTN_LEFT};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::time::Instant;
use crate::gfx::Canvas;
use tiny_skia::{PathBuilder, PixmapPaint, Transform};

/// What a dropdown implements.
pub trait Panel {
    fn prepare(&mut self, _cx: &mut Cx) {}
    fn width(&self) -> f32 {
        412.0
    }
    /// The tallest its card gets: the surface takes that much once and keeps
    /// it, so growing and shrinking never waits for the compositor.
    fn room(&self) -> f32 {
        0.0
    }
    /// How tall the card is this frame (at most room()), worked out before
    /// anything is drawn.
    fn height(&mut self, _cx: &mut Cx) -> f32 {
        self.room()
    }
    /// Draws the column. Register clickable things with ui.hit(); ids
    /// starting with "drag:" report drags instead.
    fn ui(&mut self, ui: &mut Ui, st: &State);
    fn click(&mut self, _id: &str, _cx: &mut Cx) {}
    /// Pointer events as they come (in the surface's coordinates), with
    /// what is under them; true if the panel dealt with it itself.
    fn pointer(&mut self, _ev: &Pointer, _id: Option<&str>, _cx: &mut Cx) -> bool {
        false
    }
    /// Whether a click on `id` would do nothing: no hand over it.
    fn inert(&self, _id: &str) -> bool {
        false
    }
    fn scroll(&mut self, _id: &str, _dir: i32, _cx: &mut Cx) {}
    /// A press or drag on a "drag:" id; `frac` is 0-1 across the hit.
    fn release(&mut self, _id: &str, _cx: &mut Cx) {}
    fn drag_xy(&mut self,_id:&str,_x:f32,_y:f32,_start:bool,_cx:&mut Cx) {}
    fn drag(&mut self, _id: &str, _frac: f32, _cx: &mut Cx) {}
    /// A key the frame did not use (Escape never gets here). True if handled.
    fn key(&mut self, _k: &Key, _cx: &mut Cx) -> bool {
        false
    }
    /// Transitions under way: the card is laid out and drawn afresh each
    /// frame while this holds.
    fn animating(&self, _now: Instant) -> bool {
        false
    }
    /// Alive: frames keep coming, but only live() draws again, over the card
    /// as last drawn.
    fn alive(&self, _now: Instant) -> bool {
        false
    }
    /// What moves on its own, drawn every frame over the cached card, in the
    /// same coordinates as ui() (its hits are not kept).
    fn live(&mut self, _ui: &mut Ui, _st: &State) {}
    /// Clipboard text for a text field, if the panel has one open.
    fn paste(&mut self, _text: &str, _cx: &mut Cx) {}
    /// A picture from there.
    fn picture(&mut self, _data: Vec<u8>, _cx: &mut Cx) {}
    /// The pointer as the conversation shown sees it, from its own corner
    /// (its hit is called "chat"); true if it was for it.
    fn within(&mut self, _ev: &Pointer, _id: Option<&str>, _cx: &mut Cx) -> bool {
        false
    }
}

/// The settings page a dropdown name means: a page's own name, or the name
/// of a dropdown that became (part of) one, any case. "Settings" itself (and
/// "Music", now the card at its top) is Some("Settings"): whichever page
/// showed last.
pub fn settings_page(name: &str) -> Option<&'static str> {
    Some(match name.to_ascii_lowercase().as_str() {
        "wifi" | "net" | "network" => "Wifi",
        "bt" | "bluetooth" => "Bt",
        "sound" | "audio" | "volume" => "Sound",
        "brightness" | "light" => "Light",
        "power" | "battery" => "Power",
        "sys" | "system" | "cpu" => "Sys",
        "phone" => "Phone",
        "body" => "Body",
        "settings" | "music" => "Settings",
        _ => return None,
    })
}

/// What `dotshell msg panel ... <name>` opens: "Clock" (the blind, which
/// app.rs hangs itself), "Notif", or a settings page ("Settings" picks the
/// last one shown).
pub fn resolve(name: &str, st: &State) -> Option<String> {
    for p in ["Clock", "Notif"] {
        if p.eq_ignore_ascii_case(name) {
            return Some(p.into());
        }
    }
    match settings_page(name)? {
        "Settings" => Some(settings::PAGES.iter().find(|p| **p == st.page).unwrap_or(&"Light").to_string()),
        p => Some(p.into()),
    }
}

/// Builds the dropdown called `name` (as resolve() gives it).
pub fn make(name: &str, st: &mut State, fresh: bool) -> Option<Box<dyn View>> {
    let panel: Box<dyn Panel> = match name {
        "Notif" => Box::new(notif::NotifPanel::new(st)),
        _ => {
            let page = settings::PAGES.iter().copied().find(|p| *p == name)?;
            st.page = page.to_string();
            Box::new(settings::Settings::new(st, page))
        }
    };
    Some(Box::new(PanelView::new(panel, fresh)))
}

const NECK: f32 = 12.0;
const TOP: f32 = 2.0;
const PAD: f32 = 16.0;
/// So far do two fingers go for what a wheel does in a notch.
const NOTCH: f32 = 10.0;

pub struct PanelView {
    panel: Box<dyn Panel>,
    fresh: bool,
    /// The first frame on screen; the intro runs from there.
    since: Option<Instant>,
    tweens: crate::ui::anim::Tweens,
    /// The card as last laid out and drawn, without the live layer: frames
    /// that only breathe lay this down and draw the live layer over it.
    base: Option<Canvas>,
    /// Something changed since the base was drawn.
    stale: bool,
    /// The base was redrawn for a transition last frame: once it ends, one
    /// more, so the card rests on its final look.
    moving: bool,
    height: f32,
    placed: bool,
    x: f32,
    point: f32,
    hits: Vec<Hit>,
    pointer: Option<(f32, f32)>,
    pressed: Option<String>,
    /// Two fingers' way that is no whole notch yet.
    turned: f32,
    /// Caffeinate is held down and a hold will swap it (coffee.rs).
    holding: bool,
    /// Long enough: nothing moves any more.
    ripe: bool,
}

impl PanelView {
    fn new(panel: Box<dyn Panel>, fresh: bool) -> PanelView {
        PanelView { panel, fresh, since: None, tweens: Default::default(), base: None, stale: true, moving: false, height: 120.0, placed: false, x: 8.0, point: 0.0, hits: vec![], pointer: None, pressed: None, turned: 0.0, holding: false, ripe: false }
    }

    /// Where it hangs, once: a layer surface that changes its size or
    /// margins while shown makes Hyprland draw a frame of the old picture
    /// in the new box.
    fn place(&mut self, cx: &Cx) {
        if std::mem::replace(&mut self.placed, true) {
            return;
        }
        let w = self.panel.width();
        let screen = cx.screen_w;
        self.point = cx.st.open.as_ref().map(|o| o.x).filter(|x| *x >= 0.0).unwrap_or(screen - 8.0);
        self.x = (self.point - w / 2.0).clamp(8.0, (screen - w - 8.0).max(8.0)).round();
    }

    fn hit_at(&self, x: f32, y: f32) -> Option<&Hit> {
        self.hits.iter().rev().find(|h| h.contains(x, y))
    }

    fn drag_to(&mut self, id: &str, x: f32, y:f32, start:bool, cx: &mut Cx) {
        if let Some(h) = self.hits.iter().find(|h| h.id == id) {
            let frac = ((x - h.x) / h.w.max(1.0)).clamp(0.0, 1.0);
            let id = id.to_string();
            self.panel.drag_xy(&id,x-h.x,y-h.y,start,cx);
            self.panel.drag(&id, frac, cx);
            cx.out.push(Out::Changed);
        }
    }
}

impl View for PanelView {
    fn spec(&self) -> Spec {
        Spec {
            // (The toasts' own: it comes after them, so its first frame is
            // over them, not under, until they have made way.)
            layer: Layer::Overlay,
            anchor: Anchor::TOP | Anchor::LEFT,
            exclusive: 0,
            keyboard: KeyboardInteractivity::OnDemand,
            namespace: "dotshell-panel",
            margin: (0, 0, 0, self.x as i32),
        }
    }

    fn size(&mut self, cx: &mut Cx) -> (u32, u32) {
        self.panel.prepare(cx);
        self.place(cx);
        // The room it may need, whatever its height now: below the card the
        // surface is clear and takes no
        // clicks (input()), so a click there goes to what is under it and
        // closes the dropdown like any other outside.
        (self.panel.width() as u32, (TOP + NECK + self.panel.room() + 1.0).ceil() as u32)
    }

    fn draw(&mut self, cx: &mut Cx, pm: &mut Canvas) {
        let w = self.panel.width();
        use crate::ui::anim::t;
        if self.holding {
            self.stale = true;
            if let Some(to) = crate::coffee::ripe(&mut cx.st.bar, cx.now) {
                crate::coffee::ask(cx, to);
                self.ripe = true;
            }
        }
        let since = *self.since.get_or_insert(cx.now);
        // Opening: a quick fade, then it drops into place on Hyprland's curve
        // (a hair past, and back). A switch swaps at once and only settles.
        let opacity = if self.fresh { out_cubic(t(since, cx.now, 90)) } else { 1.0 };
        let settle = if self.fresh { -5.0 * (1.0 - out_cubic(t(since, cx.now, 140))) } else { 0.0 };

        // The card is drawn into a base layer, kept while only time moves
        // (the intro's fade and drop, a panel's breathing); live() draws
        // over a copy of it every frame.
        let (pw, ph) = (pm.width(), pm.height());
        let moving = self.tweens.busy(cx.now) || self.panel.animating(cx.now);
        let rebuild = self.stale || moving || self.moving || self.base.as_ref().map_or(true, |b| b.width() != pw || b.height() != ph);
        self.moving = moving;
        let card_y = TOP + NECK;
        if rebuild {
            self.height = self.panel.height(cx).min(self.panel.room()).round();
            let mut layer = Canvas::new(pw, ph).unwrap();
            rrect(&mut layer, 0.0, card_y, w, self.height, 12.0, Rgba::hex(0x12111c).a(0.99));
            rrect_border(&mut layer, 0.0, card_y, w, self.height, 12.0, TEXT.a(0.14));
            neck(&mut layer, self.point - self.x, w);
            let mut ui = Ui::new(Some(&mut layer), cx.text, PAD, card_y + PAD, w - 2.0 * PAD, self.pointer);
            ui.anim = Some(&mut self.tweens);
            ui.now = cx.now;
            self.panel.ui(&mut ui, cx.st);
            self.hits = ui.hits;
            self.base = Some(layer);
            self.stale = false;
            // Drawing may have started a transition (a panel's first frame).
            self.moving = self.moving || self.panel.animating(cx.now);
        }
        let Some(base) = self.base.as_ref() else { return };
        let whole = opacity >= 0.999 && settle.round() == 0.0;
        let mut copy = if whole { None } else { Some(base.snapshot()) };
        let target: &mut Canvas = match copy.as_mut() {
            Some(c) => c,
            None => {
                pm.copy_from(base);
                pm
            }
        };
        let mut ui = Ui::new(Some(target), cx.text, PAD, card_y + PAD, w - 2.0 * PAD, self.pointer);
        ui.now = cx.now;
        self.panel.live(&mut ui, cx.st);
        drop(ui);
        if let Some(layer) = copy {
            let pp = PixmapPaint { opacity, ..Default::default() };
            // The whole card (neck too) drops in.
            pm.draw_canvas(0, settle.round() as i32, &layer, &pp, Transform::identity());
        }
    }

    fn input(&self) -> Option<Vec<(i32, i32, i32, i32)>> {
        Some(vec![(0, (TOP + NECK) as i32, self.panel.width() as i32, self.height.ceil() as i32)])
    }

    fn clickable(&self, x: f32, y: f32) -> bool {
        self.hit_at(x, y).is_some_and(|h| !self.panel.inert(&h.id))
    }

    fn pointer(&mut self, cx: &mut Cx, ev: &Pointer) {
        // Touched: draw it afresh (hover, presses), intro or not.
        self.stale = true;
        match *ev {
            Pointer::Enter(x, y) | Pointer::Motion(x, y) => self.pointer = Some((x, y)),
            Pointer::Leave => {
                self.pointer = None;
                if std::mem::take(&mut self.holding) {
                    cx.st.bar.hold = None;
                    self.pressed = None;
                }
            }
            _ => {}
        }
        let id = match *ev {
            Pointer::Press { x, y, .. } | Pointer::Release { x, y, .. } | Pointer::Scroll { x, y, .. } | Pointer::Pan { x, y, .. } => self.hit_at(x, y).map(|h| h.id.clone()),
            _ => None,
        };
        if let Some((hx, hy)) = self.hits.iter().find(|h| h.id == "f/chat").map(|h| (h.x, h.y)) {
            let mut ev = ev.clone();
            match &mut ev {
                Pointer::Enter(x, y) | Pointer::Motion(x, y) | Pointer::Press { x, y, .. } | Pointer::Release { x, y, .. } | Pointer::Scroll { x, y, .. } | Pointer::Pan { x, y, .. } => (*x, *y) = (*x - hx, *y - hy),
                _ => {}
            }
            if self.panel.within(&ev, id.as_deref(), cx) {
                self.pressed = None;
                cx.out.push(Out::Changed);
                return;
            }
        }
        if self.panel.pointer(ev, id.as_deref(), cx) {
            self.pressed = None;
            return;
        }
        match *ev {
            Pointer::Enter(x, y) | Pointer::Motion(x, y) => {
                if let Some(id) = self.pressed.clone().filter(|i| i.starts_with("drag:")) {
                    self.drag_to(&id,x,y,false,cx);
                }
            }
            Pointer::Press { x, y, button: BTN_LEFT } => {
                self.pressed = id.clone();
                self.ripe = false;
                self.holding = id.as_deref() == Some("tile:awake") && crate::coffee::press(&mut cx.st.bar, cx.now);
                if let Some(id) = id.filter(|i| i.starts_with("drag:")) {
                    self.drag_to(&id,x,y,true,cx);
                }
            }
            Pointer::Release { button: BTN_LEFT, .. } if self.pressed.as_deref() == Some("tile:awake") => {
                let holding = std::mem::take(&mut self.holding);
                let to = crate::coffee::release(&mut cx.st.bar, holding);
                if let Some(to) = to.filter(|_| id == self.pressed) {
                    crate::coffee::ask(cx, to);
                }
                self.pressed = None;
                cx.out.push(Out::Changed);
            }
            Pointer::Release { button: BTN_LEFT, .. } => {
                if let Some(p) = self.pressed.as_deref().filter(|s| s.starts_with("drag:")) {
                    self.panel.release(p, cx);
                    cx.out.push(Out::Changed);
                }
                if let (Some(id), Some(p)) = (id, self.pressed.take()) {
                    if id == p && !id.starts_with("drag:") {
                        self.panel.click(&id, cx);
                        cx.out.push(Out::Changed);
                    }
                }
            }
            // Nothing there goes with the fingers: by the notch, then.
            Pointer::Pan { dy, lift, .. } => {
                self.turned += dy;
                while self.turned.abs() >= NOTCH {
                    let d = self.turned.signum();
                    self.turned -= NOTCH * d;
                    self.panel.scroll(id.as_deref().unwrap_or_default(), d as i32, cx);
                    cx.out.push(Out::Changed);
                }
                if lift {
                    self.turned = 0.0;
                }
            }
            Pointer::Scroll { dir, .. } => {
                // Off any control the card itself gets it ("" id).
                self.panel.scroll(id.as_deref().unwrap_or_default(), dir, cx);
                cx.out.push(Out::Changed);
            }
            _ => {}
        }
    }

    fn picture(&mut self, cx: &mut Cx, data: Vec<u8>) {
        self.stale = true;
        self.panel.picture(data, cx);
        cx.out.push(Out::Changed);
    }

    fn paste(&mut self, cx: &mut Cx, text: &str) {
        self.stale = true;
        self.panel.paste(text, cx);
        cx.out.push(Out::Changed);
    }

    fn key(&mut self, cx: &mut Cx, k: &Key) {
        self.stale = true;
        // Escape is the way out from anywhere in it, whatever is open or typed.
        if k.code == keys::ESC {
            return cx.out.push(Out::Away);
        }
        self.panel.key(k, cx);
    }

    fn animating(&self, now: Instant) -> bool {
        self.holding && !self.ripe || (self.fresh && self.since.is_some_and(|s| crate::ui::anim::t(s, now, 140) < 1.0)) || self.tweens.busy(now) || self.panel.animating(now) || self.panel.alive(now) || self.moving
    }

    fn invalidate(&mut self) {
        self.stale = true;
    }

    fn hits(&self) -> &[Hit] {
        &self.hits
    }
}

/// The hit called `id` (or, failing that, the first whose id starts so).
pub fn find_hit(hits: &[Hit], id: &str) -> Option<(f32, f32, f32, f32)> {
    let h = hits.iter().find(|h| h.id == id).or_else(|| hits.iter().find(|h| h.id.starts_with(id)))?;
    Some((h.x, h.y, h.w, h.h))
}

/// The neck: narrow at the icon, flaring into the card's top edge.
fn neck(pm: &mut Canvas, point: f32, width: f32) {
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
    pm.fill_path(&fill, BASE.a(0.96));
    pm.stroke_path(&path, TEXT.a(0.14), 1.0);
}
