// The keyboard, without libxkbcommon: wayland-keyboard compiles the
// compositor's keymap in Rust. Key repeat is ours to do (wl_keyboard only
// says how fast).
use crate::view::Key;
use std::os::fd::{AsRawFd, OwnedFd};

#[derive(Default)]
pub struct Kbd {
    map: Option<wkb::WKB>,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub logo: bool,
    /// Repeats per second and delay before the first, in ms.
    pub rate: i32,
    pub delay: i32,
}

impl Kbd {
    pub fn keymap(&mut self, fd: OwnedFd, size: u32) {
        let mut buf = vec![0u8; size as usize];
        let n = unsafe { libc::pread(fd.as_raw_fd(), buf.as_mut_ptr() as *mut _, size as usize, 0) };
        if n <= 0 {
            return;
        }
        buf.truncate(n as usize);
        while buf.last() == Some(&0) {
            buf.pop();
        }
        self.map = wkb::WKB::new_from_string(&String::from_utf8_lossy(&buf)).ok();
    }

    pub fn modifiers(&mut self, depressed: u32, latched: u32, locked: u32, group: u32) {
        if let Some(m) = self.map.as_mut() {
            m.update_modifiers(depressed, latched, locked, group);
        }
        // Standard XKB modifier bits: Shift 0, Lock 1, Control 2, Mod1 (Alt) 3, Mod4 (Super) 6.
        let all = depressed | latched;
        self.shift = all & 1 != 0;
        self.ctrl = all & 4 != 0;
        self.alt = all & 8 != 0;
        self.logo = all & 64 != 0;
    }

    /// What the keymap calls a key (Enter, Escape...), None without a keymap.
    /// Virtual keyboards (wtype) bring keymaps of their own, so codes vary.
    #[allow(dead_code)]
    pub fn named(&self, code: u32) -> Option<wkb::NamedKey> {
        self.map.as_ref().map(|m| m.named_key(code))
    }

    pub fn key(&mut self, code: u32) -> Key {
        // wl_keyboard codes are evdev codes; wkb takes evdev codes too.
        let ch = self.map.as_ref().and_then(|m| m.key_char(code)).filter(|c| !c.is_control());
        Key { code, ch, ctrl: self.ctrl, shift: self.shift, alt: self.alt, logo: self.logo }
    }
}
