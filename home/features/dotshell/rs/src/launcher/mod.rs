// Launcher.qml: a floating sheet with a pane down its left side and a list
// on its right. Five lists share it: apps, a calculator, the clipboard
// history, emoji and the power menu. What outlives the window (the mode,
// sums, the clipboard as last read, launch and pick counts) is kept here in
// State; the window itself is view.rs.
pub mod apps;
pub mod calc;
pub mod emoji;
pub mod service;
mod view;

pub use service::{Ask, Fact};
pub use view::LauncherView;

use service::Clip;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use tiny_skia::Pixmap;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mode {
    #[default]
    Apps,
    Calc,
    Clip,
    Emoji,
    Power,
}

pub const MODES: [Mode; 5] = [Mode::Apps, Mode::Calc, Mode::Clip, Mode::Emoji, Mode::Power];

impl Mode {
    pub fn parse(s: &str) -> Option<Mode> {
        MODES.iter().copied().find(|m| m.name().eq_ignore_ascii_case(s))
    }
    pub fn name(self) -> &'static str {
        match self {
            Mode::Apps => "APPS",
            Mode::Calc => "CALC",
            Mode::Clip => "CLIP",
            Mode::Emoji => "EMOJI",
            Mode::Power => "POWER",
        }
    }
}

#[derive(Default)]
pub struct Data {
    pub mode: Mode,
    /// Sample counts and launches, as under DOTSHELL_DEMO=1.
    pub demo: bool,
    pub apps: Vec<apps::Entry>,
    pub history: HashMap<String, apps::Use>,
    /// Sums worked out since the shell started, newest first.
    pub sums: Vec<calc::Sum>,
    /// Clipboard history, read when the list is shown.
    pub clips: Vec<Clip>,
    /// Ids whose picture is decoded and complete on disk.
    pub ready: HashSet<String>,
    /// Row-sized pictures of the ready ids.
    pub thumbs: HashMap<String, Pixmap>,
    /// The text clip asked for in full, and the last one that came back.
    pub peek_want: String,
    pub peek_for: String,
    pub peek_text: String,
    /// The picture clip asked for at size, and the last one that came back.
    pub look_want: String,
    pub look: Option<(String, Pixmap)>,
    pub emoji: emoji::Uses,
}

fn state_dir() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_default();
    std::env::var("XDG_STATE_HOME").ok().filter(|s| !s.is_empty()).map(PathBuf::from).unwrap_or_else(|| PathBuf::from(home).join(".local/state")).join("dotshell")
}

pub fn save(name: &str, text: &str) {
    let dir = state_dir();
    let _ = std::fs::create_dir_all(&dir);
    let tmp = dir.join(format!(".{name}.tmp"));
    if std::fs::write(&tmp, text).is_ok() {
        let _ = std::fs::rename(&tmp, dir.join(name));
    }
}

impl Data {
    /// Launch counts and emoji picks from the last session.
    pub fn load() -> Data {
        let read = |n: &str| std::fs::read_to_string(state_dir().join(n)).unwrap_or_default();
        Data { history: apps::read_history(&read("launcher.json")), emoji: emoji::read_uses(&read("emoji.json")), ..Default::default() }
    }

    pub fn apply(&mut self, f: Fact) {
        match f {
            Fact::Apps(list) => self.apps = list,
            Fact::Clips(list) => self.clips = list,
            Fact::Thumbs { ready, new } => {
                self.ready = ready.into_iter().collect();
                self.thumbs.extend(new);
                let ready = &self.ready;
                self.thumbs.retain(|id, _| ready.contains(id));
            }
            // A late reply, for an entry no longer chosen, is dropped.
            Fact::Peek(id, text) => {
                if id == self.peek_want {
                    self.peek_text = text;
                    self.peek_for = id;
                }
            }
            Fact::Look(id, p) => {
                if id == self.look_want {
                    self.look = Some((id, p));
                }
            }
        }
    }

    /// Forgets what the left pane was asked to show (the window closed).
    pub fn closed(&mut self) {
        self.peek_want.clear();
        self.peek_for.clear();
        self.peek_text.clear();
        self.look_want.clear();
        self.look = None;
    }

    /// DOTSHELL_DEMO=1's launcher: the apps, clips and pictures the
    /// reference screenshots show.
    pub fn demo() -> Data {
        let mut icons = apps::Icons::new();
        let app = |id: &str, name: &str, generic: &str, comment: &str, icon: &str, icons: &mut apps::Icons| apps::Entry {
            id: id.into(),
            name: name.into(),
            generic: generic.into(),
            comment: comment.into(),
            icon: icon.into(),
            exec: vec![],
            terminal: false,
            path: String::new(),
            cells: icons.cells(icon),
        };
        let list = vec![
            app("rofi", "Rofi", "", "", "rofi", &mut icons),
            app("org.gnome.Nautilus", "Files", "", "Access and organize files", "org.gnome.Nautilus", &mut icons),
            app("com.mitchellh.ghostty", "Ghostty", "", "A terminal emulator", "com.mitchellh.ghostty", &mut icons),
            app("btop", "btop++", "System Monitor", "", "btop", &mut icons),
            app("rofi-theme-selector", "Rofi Theme Selector", "", "", "rofi", &mut icons),
        ];
        let pic = |size: &str, w, h| Some(service::Picture { size: size.into(), kind: "PNG".into(), w, h });
        let mut clips = vec![
            Clip { id: "170".into(), text: "[[ binary data 412 KiB png 1920x1080 ]]".into(), image: pic("412 KiB", 1920, 1080) },
            Clip { id: "169".into(), text: "git push origin dotshell".into(), image: None },
            Clip { id: "168".into(), text: "function peek(id) { if (id === peekWant) return; peekWant = id; peeker.exec([\"sh\", \"-c\", 'printf \"%s\\\\n\" \"$1\"; exec cliphist decode \"$1\"', \"sh\", id]); }".into(), image: None },
            Clip { id: "167".into(), text: "[[ binary data 96 KiB png 1220x640 ]]".into(), image: pic("96 KiB", 1220, 640) },
        ];
        clips.extend((1..=166).rev().map(|n| Clip { id: n.to_string(), text: format!("clip number {n} from earlier today"), image: None }));
        // The pictures: the pane's own art stands in for the screenshots.
        let mut thumbs = HashMap::new();
        let mut look = None;
        if let Some(art) = view::art_source() {
            for id in ["170", "167"] {
                let s = 68.0 / art.height() as f32;
                if let Some(p) = scaled(&art, s) {
                    thumbs.insert(id.to_string(), p);
                }
            }
            look = scaled(&art, (576.0 / art.width() as f32).min(1020.0 / art.height() as f32).min(1.0)).map(|p| ("170".to_string(), p));
        }
        Data {
            demo: true,
            apps: list,
            clips,
            ready: ["170".to_string(), "167".to_string()].into_iter().collect(),
            thumbs,
            look_want: "170".into(),
            look,
            ..Default::default()
        }
    }
}

fn scaled(src: &Pixmap, s: f32) -> Option<Pixmap> {
    let (w, h) = ((src.width() as f32 * s).round().max(1.0) as u32, (src.height() as f32 * s).round().max(1.0) as u32);
    let mut p = Pixmap::new(w, h)?;
    let pp = tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bicubic, ..Default::default() };
    p.draw_pixmap(0, 0, src.as_ref(), &pp, tiny_skia::Transform::from_scale(s, s), None);
    Some(p)
}
