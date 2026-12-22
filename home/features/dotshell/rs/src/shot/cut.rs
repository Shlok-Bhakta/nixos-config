// Windows for --shot, the tour and the tests, and the film of them as the
// shell runs it (cut/), without Hyprland or a compositor: what is on them is
// made up.
use crate::cut::{Shot, Window, FH, FW};
use crate::film::Phase;
use crate::gfx::Canvas;
use crate::pilot::Light;
use crate::state::State;
use crate::theme::*;
use crate::ui::draw::Rgba;
use std::sync::Arc;
use tiny_skia::Pixmap;

/// A made up window, a quarter of its size, and that made as small as the
/// real ones are.
fn view(kind: u32, w: u32, h: u32) -> Pixmap {
    let mut cv = Canvas::Cpu(Pixmap::new(w, h).unwrap());
    let (fw, fh) = (w as f32, h as f32);
    let dice = |n: u32, of: u32| (crate::launcher::apps::hash(&format!("{kind}/{n}")) >> 7) % of;
    let r = |cv: &mut Canvas, x: f32, y: f32, w: f32, h: f32, c: Rgba| crate::ui::rrect(cv, x, y, w, h, 1.0, c);
    match kind % 5 {
        // A terminal: a prompt, and what a command said.
        0 | 3 => {
            cv.fill(BASE);
            for n in 0..(fh as u32 / 6) {
                let y = 5.0 + 6.0 * n as f32;
                if n % 9 == 0 {
                    r(&mut cv, 6.0, y, 10.0, 2.4, if kind == 3 { PEACH } else { GREEN });
                    r(&mut cv, 19.0, y, 20.0 + dice(n, 60) as f32, 2.4, TEXT);
                } else if n * 6 < h - 30 || kind == 0 {
                    r(&mut cv, 6.0 + 6.0 * dice(n, 3) as f32, y, (fw - 30.0) * (0.15 + 0.008 * dice(n + 50, 80) as f32), 2.4, [SUBTEXT0, OVERLAY1, BLUE, SUBTEXT0][dice(n + 9, 4) as usize].a(0.85));
                }
            }
        }
        // A page: white, a picture, two columns.
        1 => {
            cv.fill(Rgba(250, 250, 252, 1.0));
            r(&mut cv, 0.0, 0.0, fw, 13.0, Rgba(226, 228, 236, 1.0));
            r(&mut cv, fw * 0.3, 3.5, fw * 0.4, 6.0, Rgba(250, 250, 252, 1.0));
            r(&mut cv, fw * 0.12, 24.0, fw * 0.5, 8.0, Rgba(50, 52, 66, 1.0));
            r(&mut cv, fw * 0.12, 40.0, fw * 0.45, fh * 0.34, BLUE);
            crate::ui::rrect(&mut cv, fw * 0.4, 50.0, 26.0, 26.0, 13.0, YELLOW);
            r(&mut cv, fw * 0.12, 40.0 + fh * 0.24, fw * 0.45, fh * 0.1, Rgba(64, 90, 130, 1.0));
            for n in 0..(fh as u32 / 7) {
                r(&mut cv, fw * 0.64, 40.0 + 7.0 * n as f32, fw * (0.12 + 0.001 * dice(n, 110) as f32), 2.4, Rgba(150, 152, 164, 1.0));
                r(&mut cv, fw * 0.12, 46.0 + fh * 0.34 + 7.0 * n as f32, fw * (0.3 + 0.001 * dice(n + 80, 150) as f32), 2.4, Rgba(120, 122, 136, 1.0));
            }
        }
        // An editor: a tree, and code.
        2 => {
            cv.fill(MANTLE);
            r(&mut cv, fw * 0.2, 0.0, fw * 0.8, fh, BASE);
            for n in 0..(fh as u32 / 6) {
                let y = 6.0 + 6.0 * n as f32;
                r(&mut cv, 6.0 + 4.0 * dice(n, 3) as f32, y, fw * (0.05 + 0.001 * dice(n, 80) as f32), 2.4, OVERLAY0);
                let mut x = fw * 0.23 + 7.0 * dice(n + 7, 4) as f32;
                for k in 0..dice(n + 21, 5) {
                    let w = 8.0 + dice(n * 7 + k, 34) as f32;
                    r(&mut cv, x, y, w, 2.4, [MAUVE, BLUE, TEXT, GREEN, PEACH][dice(n * 5 + k, 5) as usize]);
                    x += w + 4.0;
                }
            }
        }
        // Folders.
        _ => {
            cv.fill(SURFACE0);
            r(&mut cv, 0.0, 0.0, fw * 0.22, fh, MANTLE);
            for n in 0..24 {
                let (x, y) = (fw * 0.27 + (n % 5) as f32 * fw * 0.145, 14.0 + (n / 5) as f32 * 30.0);
                r(&mut cv, x, y, 22.0, 15.0, if dice(n, 5) == 0 { TEAL } else { BLUE });
                r(&mut cv, x + 2.0, y + 19.0, 18.0, 2.0, SUBTEXT0);
            }
        }
    }
    let p = cv.pixmap().unwrap();
    crate::cut::small(p.data(), smithay_client_toolkit::reexports::client::protocol::wl_shm::Format::Abgr8888, (w as usize, h as usize), (FW as usize, FH as usize)).unwrap()
}

/// So many windows, the last used first, and their pictures.
pub fn demo(n: usize) -> (Vec<Window>, Vec<Shot>) {
    const ALL: [(&str, u32, (u32, u32), i64, Option<Light>); 8] = [
        ("com.mitchellh.ghostty", 0, (478, 520), 1, None),
        ("helium", 1, (478, 520), 1, None),
        ("code", 2, (960, 530), 2, None),
        ("com.mitchellh.ghostty", 3, (960, 530), 13, Some(Light::Done)),
        ("org.gnome.Nautilus", 4, (640, 380), 3, None),
        ("com.mitchellh.ghostty", 5, (478, 258), 1, None),
        ("discord", 7, (960, 530), 14, None),
        ("com.mitchellh.ghostty", 10, (478, 258), 28, Some(Light::Failed)),
    ];
    let one = |i: usize| {
        let (class, kind, (w, h), space, light) = ALL[i % ALL.len()];
        let kind = kind + 10 * (i / ALL.len()) as u32;
        let window = Window { id: format!("{:x}", 0x1800_0000 + i), class: class.into(), key: crate::keybed::key_of(space), light, full: false, middle: (480.0 + 960.0 * (i % 2) as f32, 560.0) };
        // (One whose picture never comes.)
        (window, (i % ALL.len() != 6).then(|| Arc::new(view(kind, w, h))))
    };
    (0..n).map(one).unzip()
}

/// Hyprland's words, and the pictures so many ms after each other.
pub struct Cutter {
    windows: Vec<Window>,
    shots: Vec<Shot>,
    /// What Hyprland has: the list, and the gate.
    list: Vec<Window>,
    due: Vec<(u64, String)>,
    had: Vec<(String, Shot)>,
    pub slow: u64,
}

impl Default for Cutter {
    fn default() -> Cutter {
        Cutter::new(8)
    }
}

impl Cutter {
    pub fn new(n: usize) -> Cutter {
        let (windows, shots) = demo(n);
        Cutter { windows, shots, list: vec![], due: vec![], had: vec![], slow: 20 }
    }

    pub fn say(&mut self, st: &mut State, word: &str, ms: u64) {
        match word {
            "older" | "newer" if st.cut.phase != Phase::Up => {
                self.due.clear();
                self.had.clear();
                self.list = self.windows.clone();
                st.cut.wind(self.list.clone(), Default::default(), 1.min(self.list.len() - 1));
            }
            "older" => st.cut.step(1),
            "newer" => st.cut.step(-1),
            "land" => {
                let to = st.cut.clips.get(st.cut.gate).map_or((960.0, 540.0), |w| w.middle);
                st.cut.toward = (to.0 - 960.0, to.1 - 940.0);
                st.cut.leave(Phase::Given);
            }
            // A window closes: the one in the gate, one before it, one after.
            "close" | "close-newer" | "close-older" if st.cut.clips.len() > 1 => {
                let g = st.cut.gate;
                let i = match word {
                    "close" => Some(g),
                    "close-newer" => g.checked_sub(1),
                    _ => Some(g + 1),
                };
                if let Some(id) = i.and_then(|i| st.cut.clips.get(i)).map(|w| w.id.clone()) {
                    st.cut.splice(&id);
                }
            }
            "off" => st.cut.leave(Phase::Left),
            _ => {}
        }
        if st.cut.phase != Phase::Up {
            return;
        }
        st.cut.frames.extend(self.had.drain(..));
        self.ask(st, ms);
        self.tick(st, ms);
    }

    /// One at a time, the gate's first.
    fn ask(&mut self, st: &State, ms: u64) {
        let first = self.due.first().map(|d| d.0).filter(|at| *at > ms).unwrap_or(ms + self.slow);
        self.due = st.cut.wanted(&self.had).into_iter().enumerate().map(|(n, id)| (first + n as u64 * self.slow, id)).collect();
    }

    /// What has been taken by now. True if there is something new.
    pub fn tick(&mut self, st: &mut State, ms: u64) -> bool {
        let mut new = false;
        while self.due.first().is_some_and(|d| d.0 <= ms) {
            let (_, id) = self.due.remove(0);
            if st.cut.phase != Phase::Up {
                continue;
            }
            new = true;
            let i = self.windows.iter().position(|w| w.id == id).unwrap();
            if st.cut.came(&mut self.had, id, self.shots[i].clone()) && self.due.is_empty() {
                self.ask(st, ms);
            }
        }
        new
    }
}
