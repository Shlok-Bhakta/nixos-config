// What every surface is: a View draws itself into a pixmap and handles its
// own input. Views read the shared State (facts from the services) and ask
// for things through Out; the App does the asking. A view never talks to
// Wayland or a service itself.
use crate::state::State;
use crate::ui::text::Text;
use smithay_client_toolkit::reexports::protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::Shape;
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::time::Instant;
use crate::gfx::Canvas;

/// How a view's layer surface sits on its monitor.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Spec {
    pub layer: Layer,
    pub anchor: Anchor,
    pub exclusive: i32,
    pub keyboard: KeyboardInteractivity,
    pub namespace: &'static str,
    /// top, right, bottom, left
    pub margin: (i32, i32, i32, i32),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Pointer {
    Enter(f32, f32),
    Leave,
    Motion(f32, f32),
    Press { x: f32, y: f32, button: u32 },
    Release { x: f32, y: f32, button: u32 },
    /// One notch per call; +1 is away from the user (up).
    Scroll { x: f32, y: f32, dir: i32 },
    /// Two fingers moving on the touchpad: what is under the pointer goes
    /// this far with them (the dropdowns and toasts get no Scroll for it). `lift`: they are off it.
    Pan { x: f32, y: f32, dx: f32, dy: f32, lift: bool },
    /// Every scroll event's direction, before it adds up to a notch (for the
    /// blind, which counts gestures); only while the blind is down.
    Swipe { x: f32, y: f32, dir: i32 },
}

pub const BTN_LEFT: u32 = 0x110;
pub const BTN_RIGHT: u32 = 0x111;
pub const BTN_MIDDLE: u32 = 0x112;

/// A key press (and its repeats). `code` is the evdev code.
#[derive(Clone, Debug, Default)]
pub struct Key {
    pub code: u32,
    pub ch: Option<char>,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub logo: bool,
}

#[allow(dead_code)]
pub mod keys {
    pub const ESC: u32 = 1;
    pub const BACKSPACE: u32 = 14;
    pub const TAB: u32 = 15;
    pub const ENTER: u32 = 28;
    pub const Q: u32 = 16;
    pub const A: u32 = 30;
    pub const C: u32 = 46;
    pub const X: u32 = 45;
    pub const Y: u32 = 21;
    pub const Z: u32 = 44;
    pub const INSERT: u32 = 110;
    pub const W: u32 = 17;
    pub const F: u32 = 33;
    pub const SPACE: u32 = 57;
    pub const V: u32 = 47;
    pub const H: u32 = 35;
    pub const J: u32 = 36;
    pub const K: u32 = 37;
    pub const L: u32 = 38;
    pub const HOME: u32 = 102;
    pub const UP: u32 = 103;
    pub const PAGEUP: u32 = 104;
    pub const LEFT: u32 = 105;
    pub const RIGHT: u32 = 106;
    pub const END: u32 = 107;
    pub const DOWN: u32 = 108;
    pub const PAGEDOWN: u32 = 109;
    pub const DELETE: u32 = 111;
    pub const KPENTER: u32 = 96;
}

/// What a view asks the App to do.
#[derive(Clone, Debug)]
pub enum Out {
    /// Close this surface (a dropdown, the launcher).
    Close,
    /// Close the open dropdown, whoever asks.
    ClosePanel,
    /// The night light, on or off.
    Night,
    /// Open or close a dropdown under x on this monitor.
    Panel(String, f32),
    /// Run a program, detached.
    Spawn(Vec<String>),
    /// A Hyprland dispatch (Lua expression).
    Hypr(String),
    Bus(crate::dbus::Ask),
    Audio(crate::audio::Ask),
    Net(crate::net::Ask),
    Bt(crate::bt::Ask),
    Media(crate::media::Ask),
    Phone(crate::phone::Ask),
    Launcher(crate::launcher::Ask),
    Contact(crate::contact::Ask),
    Displays(crate::displays::Ask),
    /// What is being filmed ends here (take/).
    Take,
    /// The film that is being written, and has no print that says so, is not
    /// wanted (bench/film/write.rs).
    Unwrite,
    /// Put this text on the clipboard (the App owns the selection).
    Copy(String),
    /// A password: for the clipboard, and not for its history.
    Hush(crate::join::Secret),
    /// A network's name and password, as a code to look at with a phone.
    Wifi(String, crate::join::Secret),
    /// A picture, for the clipboard.
    Photo(std::sync::Arc<Vec<u8>>),
    /// A little note under the bar at x: shown while asked (None hides),
    /// or for so many ms.
    Tip(Option<(String, f32, Option<u64>)>),
    /// The same under the bar's middle: what was just done.
    Say(String),
    /// This application was started: said until it has a window, if that
    /// takes a while.
    Opening(String),
    /// A page, in the browser, which comes forward.
    Web(String),
    /// Something changed in State that other surfaces show.
    Changed,
    /// Draw this surface once more in so many ms (a short look ends then:
    /// one redraw, no frames between).
    Wake(u64),
}

/// What a view gets while drawing or handling input.
pub struct Cx<'a> {
    pub st: &'a mut State,
    pub text: &'a mut Text,
    pub out: &'a mut Vec<Out>,
    pub now: Instant,
    /// The size of the monitor this surface is on.
    pub screen_w: f32,
    pub screen_h: f32,
}

pub trait View {
    fn spec(&self) -> Spec;
    /// The size wanted; 0 width means "stretch between left and right anchors".
    fn size(&mut self, cx: &mut Cx) -> (u32, u32);
    fn draw(&mut self, cx: &mut Cx, pm: &mut Canvas);
    /// So many pixels of its own to one of the shell's: it is drawn as large
    /// as the screen really is, where the compositor scales that.
    fn density(&self) -> f32 {
        1.0
    }
    /// Rectangles that take the pointer; None means all of it.
    fn input(&self) -> Option<Vec<(i32, i32, i32, i32)>> {
        None
    }
    fn pointer(&mut self, _cx: &mut Cx, _ev: &Pointer) {}
    fn key(&mut self, _cx: &mut Cx, _k: &Key) {}
    /// True while an animation needs frames.
    fn animating(&self, _now: Instant) -> bool {
        false
    }
    /// The last frame drawn had nothing in it, and nothing is on its way:
    /// the surface may go (one that is there only while it has something).
    fn done(&self) -> bool {
        false
    }
    /// Pointer over something clickable (for the hand cursor).
    fn clickable(&self, _x: f32, _y: f32) -> bool {
        false
    }
    /// What the pointer looks like, if that is none of those below.
    fn points(&self) -> Option<Shape> {
        None
    }
    /// There is no pointer to be seen: what is drawn stands for it.
    fn bare(&self, _: &crate::state::State) -> bool {
        false
    }
    /// The pointer aims here: a crosshair.
    fn cross(&self) -> bool {
        false
    }
    /// Pointer over something that is pulled sideways (for its cursor).
    fn pulls(&self, _x: f32, _y: f32) -> bool {
        false
    }
    /// Text from the clipboard (Ctrl+V, Shift+Insert) for a focused text field.
    fn paste(&mut self, _cx: &mut Cx, _text: &str) {}
    /// A picture from there, when it holds no words.
    fn picture(&mut self, _cx: &mut Cx, _data: Vec<u8>) {}
    /// The bar answers where a dropdown's icon is.
    fn icon_of(&self, _panel: &str) -> Option<f32> {
        None
    }
    /// What it shows changed (state, not just time): views that keep a
    /// drawn layer between animation frames draw it afresh.
    fn invalidate(&mut self) {}
    /// A note that is up already says this from now on, without going first.
    fn reword(&mut self, _cx: &mut Cx, _text: &str, _point: f32) -> bool {
        false
    }
    /// What could be clicked as last drawn, in the surface's coordinates:
    /// `--shot tour` points at things by name, and watches how they move.
    fn hits(&self) -> &[crate::ui::Hit] {
        &[]
    }
}

/// Eases t (0-1) like QML's Easing.OutCubic.
pub fn out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0) - 1.0;
    t * t * t + 1.0
}

/// Progress 0-1 of an animation that started at `since` and lasts `ms`.
pub fn progress(since: Instant, now: Instant, ms: u64) -> f32 {
    if ms == 0 {
        return 1.0;
    }
    (now.saturating_duration_since(since).as_secs_f32() * 1000.0 / ms as f32).clamp(0.0, 1.0)
}
