// Catppuccin Mocha plus the few knobs the shell has (Theme.qml).
#![allow(dead_code)]
use crate::ui::draw::Rgba;

pub const CRUST: Rgba = Rgba::hex(0x11111b);
pub const MANTLE: Rgba = Rgba::hex(0x181825);
pub const BASE: Rgba = Rgba::hex(0x1e1e2e);
pub const SURFACE0: Rgba = Rgba::hex(0x313244);
pub const SURFACE2: Rgba = Rgba::hex(0x585b70);
pub const OVERLAY0: Rgba = Rgba::hex(0x6c7086);
pub const OVERLAY1: Rgba = Rgba::hex(0x7f849c);
pub const SUBTEXT0: Rgba = Rgba::hex(0xa6adc8);
pub const SUBTEXT1: Rgba = Rgba::hex(0xbac2de);
pub const TEXT: Rgba = Rgba::hex(0xcdd6f4);
pub const MAUVE: Rgba = Rgba::hex(0xcba6f7);
pub const LAVENDER: Rgba = Rgba::hex(0xb4befe);
pub const PINK: Rgba = Rgba::hex(0xf5c2e7);
pub const RED: Rgba = Rgba::hex(0xf38ba8);
pub const PEACH: Rgba = Rgba::hex(0xfab387);
pub const YELLOW: Rgba = Rgba::hex(0xf9e2af);
pub const GREEN: Rgba = Rgba::hex(0xa6e3a1);
pub const TEAL: Rgba = Rgba::hex(0x94e2d5);
pub const SKY: Rgba = Rgba::hex(0x89dceb);
pub const BLUE: Rgba = Rgba::hex(0x89b4fa);
pub const FLAMINGO: Rgba = Rgba::hex(0xf2cdcd);
pub const ROSEWATER: Rgba = Rgba::hex(0xf5e0dc);
/// An icon that is off: dim, but still there to find.
pub const OFF: Rgba = Rgba::hex(0x6c7086);

/// Bloom radius: every lit dot, and the current workspace / today.
pub const GLOW: f32 = 3.0;
pub const HOT: f32 = 8.0;

pub const BAR_HEIGHT: f32 = 32.0;
pub const CLOCK24: bool = false;
pub const FAHRENHEIT: bool = true;
