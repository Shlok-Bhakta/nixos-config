// A clipboard history for --shot, the tour and the tests, and the strip of
// it as the shell runs it (clip/), without Hyprland, cliphist or a window.
use crate::clip::{near, Frame, Phase};
use crate::gfx::Canvas;
use crate::launcher::service::{Clip, Picture};
use crate::state::State;
use crate::ui::draw::Rgba;
use std::collections::HashMap;
use std::sync::Arc;
use tiny_skia::Pixmap;

/// Hills under a moon, so wide and high.
fn view(w: u32, h: u32, top: Rgba, low: Rgba, moon: Rgba) -> Pixmap {
    let mut cv = Canvas::Cpu(Pixmap::new(w, h).unwrap());
    let (fw, fh) = (w as f32, h as f32);
    let mix = |a: u8, b: u8, k: f32| (a as f32 + (b as f32 - a as f32) * k) as u8;
    for y in 0..h {
        let k = y as f32 / fh;
        crate::ui::fill(&mut cv, 0.0, y as f32, fw, 1.0, Rgba(mix(top.0, low.0, k), mix(top.1, low.1, k), mix(top.2, low.2, k), 1.0));
    }
    crate::ui::rrect(&mut cv, fw * 0.66, fh * 0.16, fh * 0.24, fh * 0.24, fh * 0.12, moon);
    for (n, c) in [(0, Rgba(69, 71, 90, 1.0)), (1, Rgba(49, 50, 68, 1.0)), (2, Rgba(24, 24, 37, 1.0))] {
        for x in 0..w {
            let t = x as f32 / fw * (5.0 + n as f32) + n as f32 * 1.7;
            let y = fh * (0.62 + 0.13 * n as f32) - fh * 0.09 * (t.sin() + 0.5 * (2.3 * t).cos());
            crate::ui::fill(&mut cv, x as f32, y.round(), 1.0, fh - y.round(), c);
        }
    }
    match cv {
        Canvas::Cpu(p) => p,
        #[cfg(feature = "gpu")]
        _ => unreachable!(),
    }
}

/// The history, and all of its clips as they would be read.
pub fn demo() -> (Vec<Clip>, HashMap<String, Frame>) {
    use crate::theme::*;
    let text = [
        "cargo test --profile fast",
        "https://wayland.app/protocols/wlr-layer-shell-unstable-v1",
        "",
        "    fn step(&mut self, by: i32) {\n        match self.gate.checked_add(by) {\n            Some(g) => self.gate = g,\n            None => self.nudge(by),\n        }\n    }\n",
        "42.50",
        "The north gate at six, then. I have the tickets, you bring the blankets and something warm to drink.",
        "",
        "#cba6f7",
        "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\nten",
        "ssh -L 8080:localhost:80 garden",
        "   \n ",
        "Übermäßig: ĉu ne? 静かな海 🌊",
    ];
    let (mut clips, mut frames) = (vec![], HashMap::new());
    for (n, t) in text.iter().enumerate() {
        let id = (900 - n).to_string();
        let pic = match n {
            2 => Some(view(208, 132, Rgba(88, 91, 112, 1.0), PEACH, YELLOW)),
            6 => Some(view(88, 132, Rgba(30, 30, 46, 1.0), BLUE, ROSEWATER)),
            _ => None,
        };
        let image = pic.as_ref().map(|p| Picture { size: "170 KiB".into(), kind: "PNG".into(), w: p.width() * 8, h: p.height() * 8 });
        let mime = pic.as_ref().map(|_| "image/png");
        clips.push(Clip { id: id.clone(), text: t.trim().replace('\n', " "), image });
        frames.insert(id, Frame { data: Arc::new(t.as_bytes().to_vec()), mime, pic: pic.map(Arc::new), blind: false });
    }
    (clips, frames)
}

/// Hyprland's words, and the clips read so many ms after they are wanted.
pub struct Reeler {
    all: HashMap<String, Frame>,
    clips: Vec<Clip>,
    due: Vec<(u64, String)>,
    pub slow: u64,
}

impl Default for Reeler {
    fn default() -> Reeler {
        let (clips, all) = demo();
        Reeler { all, clips, due: vec![], slow: 0 }
    }
}

impl Reeler {
    pub fn say(&mut self, st: &mut State, word: &str, ms: u64) {
        match word {
            "older" | "newer" if st.reel.phase != Phase::Up => {
                self.due.clear();
                st.reel.show(self.clips.clone(), HashMap::new(), &[1]);
                st.reel.toward = (-300.0, -500.0);
            }
            "older" => st.reel.step(1),
            "newer" => st.reel.step(-1),
            "paste" => st.reel.leave(Phase::Given),
            "kept" => st.reel.leave(Phase::Kept),
            _ => st.reel.leave(Phase::Left),
        }
        let ids = near(&st.reel.clips, st.reel.gate);
        st.reel.frames.retain(|id, _| ids.contains(id));
        self.due.retain(|d| ids.contains(&d.1));
        for id in ids {
            if !st.reel.frames.contains_key(&id) && !self.due.iter().any(|d| d.1 == id) {
                self.due.push((ms + self.slow, id));
            }
        }
        self.tick(st, ms);
    }

    /// What has been read by now. True if there is something new.
    pub fn tick(&mut self, st: &mut State, ms: u64) -> bool {
        let had = self.due.len();
        self.due.retain(|(at, id)| {
            if *at <= ms {
                st.reel.frames.insert(id.clone(), self.all[id].clone());
            }
            *at > ms
        });
        had != self.due.len()
    }
}
