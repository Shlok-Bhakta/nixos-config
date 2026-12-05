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
        Key { code: self.canonical(code), ch, ctrl: self.ctrl, shift: self.shift, alt: self.alt, logo: self.logo }
    }

    /// The standard evdev code for what the keymap says the key is, so
    /// Escape is Escape and Ctrl+V is the V key whatever the layout or a
    /// virtual keyboard's own keymap (wtype, password managers) numbers it.
    fn canonical(&self, code: u32) -> u32 {
        use wkb::NamedKey as N;
        let Some(m) = self.map.as_ref() else { return code };
        let named = match m.named_key(code) {
            N::Escape => Some(1),
            N::Backspace => Some(14),
            N::Tab => Some(15),
            N::Enter => Some(28),
            N::Home => Some(102),
            N::ArrowUp => Some(103),
            N::PageUp => Some(104),
            N::ArrowLeft => Some(105),
            N::ArrowRight => Some(106),
            N::End => Some(107),
            N::ArrowDown => Some(108),
            N::PageDown => Some(109),
            N::Insert => Some(110),
            N::Delete => Some(111),
            _ => None,
        };
        if let Some(c) = named {
            return c;
        }
        const LETTERS: &[u8; 26] = &[30, 48, 46, 32, 18, 33, 34, 35, 23, 36, 37, 38, 50, 49, 24, 25, 16, 19, 31, 20, 22, 47, 17, 45, 21, 44];
        match m.level_char(code, m.active_layout_idx(), 0).map(|c| c.to_ascii_lowercase()) {
            Some(c @ 'a'..='z') => LETTERS[(c as u8 - b'a') as usize] as u32,
            Some(' ') => 57,
            // Any other character key: out of the way of the named keys
            // (wtype numbers its keys from 1, which is Escape).
            Some(c) => 0x1_0000 | c as u32,
            None => code,
        }
    }
}
