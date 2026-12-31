// Launcher.qml: a floating sheet with a pane down its left side and a list
// on its right. Six lists share it, each with a tab: everything at once
// (all.rs), apps, a calculator, the clipboard history, emoji and the power
// menu. Six more are reached by typing a prefix into the first two: @ open windows, > a command, $ a
// command in Ghostty, ? a web search, ~ folders zoxide knows, / files by
// name and by what is in them (seek.rs). What outlives the window (the mode,
// sums, the clipboard as last read, launch and pick counts) is kept here in
// State; the window itself is view.rs.
pub mod all;
pub mod apps;
pub mod calc;
pub mod emoji;
pub mod seek;
pub mod service;
mod view;
pub use view::{to_note, app_of, emblem_cells, to_browser};

pub use service::{Ask, Fact};
pub use view::LauncherView;

use service::Clip;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use crate::gfx::Pic;
use tiny_skia::Pixmap;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mode {
    #[default]
    All,
    Apps,
    Calc,
    Clip,
    Emoji,
    Power,
    Windows,
    Run,
    Term,
    Web,
    Dirs,
    Files,
}

/// The lists with tabs, in tab order.
pub const MODES: [Mode; 6] = [Mode::All, Mode::Apps, Mode::Calc, Mode::Clip, Mode::Emoji, Mode::Power];
/// The lists a prefix opens.
pub const PREFIXED: [Mode; 6] = [Mode::Windows, Mode::Run, Mode::Term, Mode::Web, Mode::Dirs, Mode::Files];

impl Mode {
    pub fn parse(s: &str) -> Option<Mode> {
        MODES.iter().chain(PREFIXED.iter()).copied().find(|m| m.name().eq_ignore_ascii_case(s))
    }
    pub fn name(self) -> &'static str {
        match self {
            Mode::All => "ALL",
            Mode::Apps => "APPS",
            Mode::Calc => "CALC",
            Mode::Clip => "CLIP",
            Mode::Emoji => "EMOJI",
            Mode::Power => "POWER",
            Mode::Windows => "WINDOWS",
            Mode::Run => "RUN",
            Mode::Term => "TERM",
            Mode::Web => "WEB",
            Mode::Dirs => "DIRS",
            Mode::Files => "FILES",
        }
    }
    /// The character that opens it from the first two lists.
    pub fn prefix(self) -> Option<char> {
        match self {
            Mode::Windows => Some('@'),
            Mode::Run => Some('>'),
            Mode::Term => Some('$'),
            Mode::Web => Some('?'),
            Mode::Dirs => Some('~'),
            Mode::Files => Some('/'),
            _ => None,
        }
    }
    pub fn of_prefix(c: char) -> Option<Mode> {
        PREFIXED.iter().copied().find(|m| m.prefix() == Some(c))
    }
}

/// An open window, as Hyprland lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct Window {
    pub address: String,
    pub class: String,
    pub title: String,
    pub workspace: String,
    /// 0 is the focused one, 1 the one before, and so on.
    pub focus: i64,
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
    /// Row-sized pictures, by id.
    pub thumbs: HashMap<String, Pic>,
    /// The text clip asked for in full, and the last one that came back.
    pub peek_want: String,
    pub peek_for: String,
    pub peek_text: String,
    /// The picture clip asked for at size, and the last one that came back.
    pub look_want: String,
    pub look: Option<(String, Pic)>,
    pub emoji: emoji::Uses,
    /// Open windows, read when their list is entered.
    pub windows: Vec<Window>,
    /// zoxide's directories, best first, read when their list is entered.
    pub dirs: Vec<String>,
    /// The browser's tabs, read with the windows.
    pub tabs: Vec<seek::Tab>,
    /// What their pages say, once that is looked for (None: not yet asked for).
    pub pages: Option<HashMap<String, seek::Page>>,
    /// The browser has not been asked whether they may be seen here.
    pub tabs_shut: bool,
    /// What files are asked for, those last found, and one of them from
    /// inside (its path, the line, what is there).
    pub files_want: String,
    pub files_for: String,
    pub files: Vec<seek::Hit>,
    pub inside_want: (String, usize),
    pub inside: (String, usize, String),
    /// Commands run from > and $, newest first.
    pub runs: Vec<String>,
    /// The notes in Obsidian's vaults, newest first; kept, and read again
    /// only where they changed.
    pub notes: Arc<Vec<all::Note>>,
    /// Goes up when there is something else to be found.
    pub rev: u64,
}

fn state_dir() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_default();
    std::env::var("XDG_STATE_HOME").ok().filter(|s| !s.is_empty()).map(PathBuf::from).unwrap_or_else(|| PathBuf::from(home).join(".local/state")).join("dotshell")
}

pub fn save(name: &str, text: &str) {
    // (Whoever runs the tests has launched and picked things too.)
    if cfg!(test) {
        return;
    }
    let dir = state_dir();
    let _ = std::fs::create_dir_all(&dir);
    let tmp = dir.join(format!(".{name}.tmp"));
    if std::fs::write(&tmp, text).is_ok() {
        let _ = std::fs::rename(&tmp, dir.join(name));
    }
}

/// What was saved under that name, if anything.
pub fn kept(name: &str) -> String {
    std::fs::read_to_string(state_dir().join(name)).unwrap_or_default()
}

impl Data {
    /// Launch counts and emoji picks from the last session.
    pub fn load() -> Data {
        let read = kept;
        let runs = read("commands").lines().filter(|l| !l.trim().is_empty()).map(String::from).collect();
        Data { history: apps::read_history(&read("launcher.json")), emoji: emoji::read_uses(&read("emoji.json")), runs, ..Default::default() }
    }

    /// Keeps a command at the top of the history (and on disk).
    pub fn ran(&mut self, cmd: &str) {
        let cmd = cmd.trim().to_string();
        self.runs.retain(|c| *c != cmd);
        self.runs.insert(0, cmd);
        self.runs.truncate(50);
        if !self.demo {
            save("commands", &(self.runs.join("\n") + "\n"));
        }
    }

    pub fn apply(&mut self, f: Fact) {
        self.rev += 1;
        match f {
            Fact::Apps(list) => self.apps = list,
            Fact::Clips(list) => {
                let ids: HashSet<&String> = list.iter().filter(|c| c.image.is_some()).take(service::PICTURES).map(|c| &c.id).collect();
                self.thumbs.retain(|id, _| ids.contains(id));
                self.clips = list;
            }
            Fact::Windows(list) => self.windows = list,
            Fact::Dirs(list) => self.dirs = list,
            Fact::Tabs(list) => {
                self.tabs_shut = list.is_none();
                self.tabs = list.unwrap_or_default();
            }
            // (The launcher may be gone already.)
            Fact::Pages(p) => {
                if self.pages.is_some() {
                    self.pages = Some(p);
                }
            }
            Fact::Told(_) => {}
            // (Those of before stand until these are there.)
            Fact::Files(q, list) => {
                if q == self.files_want {
                    (self.files, self.files_for) = (list, q);
                }
            }
            Fact::Inside(path, line, text) => {
                if (path.as_str(), line) == (self.inside_want.0.as_str(), self.inside_want.1) {
                    self.inside = (path, line, text);
                }
            }
            // (warn.rs says so.)
            Fact::Noted(..) | Fact::Written(_) => {}
            Fact::Notes(list) => self.notes = list,
            Fact::Thumbs(new) => self.thumbs.extend(new),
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
        seek::stop();
        // Windows come and go; the next look reads them afresh.
        self.windows.clear();
        self.tabs.clear();
        self.pages = None;
        self.files.clear();
        self.files_want.clear();
        self.files_for.clear();
        self.inside_want = Default::default();
        self.inside = Default::default();
    }

    /// DOTSHELL_DEMO=1's launcher: the apps, clips and pictures the
    /// reference screenshots show.
    pub fn demo() -> Data {
        let mut icons = apps::Icons::new();
        let app = |id: &str, name: &str, icon: &str, icons: &mut apps::Icons| apps::Entry {
            id: id.into(),
            name: name.into(),
            icon: icon.into(),
            exec: vec![],
            terminal: false,
            path: String::new(),
            cells: icons.cells(icon),
        };
        let list = vec![
            app("rofi", "Rofi", "rofi", &mut icons),
            app("org.gnome.Nautilus", "Files", "org.gnome.Nautilus", &mut icons),
            app("com.mitchellh.ghostty", "Ghostty", "com.mitchellh.ghostty", &mut icons),
            app("btop", "btop++", "btop", &mut icons),
            app("rofi-theme-selector", "Rofi Theme Selector", "rofi", &mut icons),
        ];
        let pic = |size: &str, w, h| Some(service::Picture { size: size.into(), kind: "PNG".into(), w, h });
        let mut clips = vec![
            Clip { id: "170".into(), text: "[[ binary data 412 KiB png 1920x1080 ]]".into(), image: pic("412 KiB", 1920, 1080) },
            Clip { id: "169".into(), text: "git push origin dotshell".into(), image: None },
            Clip { id: "1685".into(), text: "#cba6f7".into(), image: None },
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
                    thumbs.insert(id.to_string(), Pic::new(p));
                }
            }
            look = scaled(&art, (576.0 / art.width() as f32).min(1020.0 / art.height() as f32).min(1.0)).map(|p| ("170".to_string(), Pic::new(p)));
        }
        let win = |address: &str, class: &str, title: &str, workspace: &str, focus| Window { address: address.into(), class: class.into(), title: title.into(), workspace: workspace.into(), focus };
        let windows = vec![
            win("0x1", "com.mitchellh.ghostty", "~/Projects/nixos-config: nvim launcher/view.rs", "1", 0),
            win("0x2", "helium", "dotshell · Shlok-Bhakta/nixos-config · GitHub", "2", 1),
            win("0x3", "org.gnome.Nautilus", "Projects", "3", 2),
            win("0x4", "com.mitchellh.ghostty", "btop", "1", 3),
            win("0x5", "vesktop", "#rice · Discord", "C", 4),
        ];
        let dirs = ["/home/shlok/nixos-config", "/home/shlok/Projects", "/home/shlok/Projects/neetcode150", "/home/shlok/Projects/Programming/rustlings", "/home/shlok/Projects/obsidian_agent", "/home/shlok/Downloads", "/home/shlok/nixos-config/home/features/dotshell/rs"].iter().map(|s| s.to_string()).collect();
        let runs = ["cargo build --release", "nix flake update", "systemctl --user restart pipewire", "btop"].iter().map(|s| s.to_string()).collect();
        Data {
            demo: true,
            apps: list,
            windows,
            dirs,
            runs,
            clips,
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
