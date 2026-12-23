// Keybed: hold Super alone and the keyboard shows where everything is. A
// workspace is a key here, so each key with windows holds a plan of that
// workspace in dots, one block per window in its border's colour. Press
// a key and you go there, with Shift the window goes and its block hops
// across; let go of Super and it leaves.
//
// Hyprland does the waiting (hyprland.lua): a `long_press` bind on Super
// posts `custom>>keybed down` on the event socket, one for its release
// `custom>>keybed up`. Any key, button or wheel step in between calls the
// long press off, so the keyboard never comes in the middle of a chord, a
// drag or a scroll; neither bind takes the key from anybody. The surface
// takes no focus and no pointer, and nothing waits for it.
//
// It draws while something moves on it (140 ms as it comes, 100 as it
// goes) and otherwise stands still; where the windows are is asked again
// only when Hyprland says that one has moved.
mod view;

use crate::app::{App, Kind};
use crate::theme::*;
use crate::ui::draw::Rgba;
use smithay_client_toolkit::reexports::calloop::{
    timer::{TimeoutAction, Timer},
    RegistrationToken,
};
use std::collections::{BTreeMap, HashMap};
use std::time::Duration;
pub use view::BedView;

/// One window on its workspace: where, as parts of the screen it is on
/// (without the bar), and its border's colour.
#[derive(Clone, PartialEq, Debug)]
pub struct Block {
    pub window: String,
    /// Left, top, right, bottom, 0-1.
    pub at: [f32; 4],
    pub color: Rgba,
}

/// What the keys show.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Map {
    /// Per workspace, the lowest window first.
    pub spaces: BTreeMap<i64, Vec<Block>>,
    /// The workspace you are on, and those on other screens.
    pub here: i64,
    pub shown: Vec<i64>,
}

#[derive(Default)]
pub struct Bed {
    /// Super is still down.
    pub held: bool,
    pub map: Map,
    /// Puts it away if the release never comes (another VT took the key).
    timer: Option<RegistrationToken>,
}

/// Nothing pressed for so long: Super was let go of where nobody saw it.
const LOST: Duration = Duration::from_secs(30);

/// A workspace's key, if it has one.
pub fn key_of(space: i64) -> Option<char> {
    match space {
        1..=9 => char::from_digit(space as u32, 10),
        10 => Some('0'),
        n => usize::try_from(n - 11).ok().and_then(|i| LETTERS.get(i)).map(|b| *b as char),
    }
}

/// hyprland.lua's letters, workspace 11 and up. (H J K L move the focus
/// and V is the clipboard.)
const LETTERS: &[u8] = b"ABCDEFGIMNOPQRSTUWXYZ";

/// Hyprland's `custom` events, and what may have moved a window.
pub fn event(app: &mut App, ev: &str, arg: &str) {
    match (ev, arg) {
        ("custom", "keybed down") => down(app),
        ("custom", "keybed up") => leave(app),
        _ => {}
    }
}

/// Whether what the keys show may be another now.
pub fn stirs(ev: &str) -> bool {
    matches!(ev, "activewindowv2" | "openwindow" | "closewindow" | "movewindow" | "movewindowv2" | "changefloatingmode" | "fullscreen" | "togglegroup" | "moveintogroup" | "moveoutofgroup")
}

fn down(app: &mut App) {
    // Under the lock nothing shows, and these are being looked at.
    if crate::idle::locked() || app.wins.iter().any(|w| matches!(w.kind, Kind::Launcher | Kind::Sheet | Kind::Idle | Kind::Strip | Kind::Cut | Kind::Select)) {
        return;
    }
    let Some(map) = read().filter(|m| !m.1) else { return };
    app.st.bed.map = map.0;
    app.st.bed.held = true;
    if !app.wins.iter().any(|w| w.kind == Kind::Keybed) {
        let focused = app.st.bar.focused.clone();
        let Some(out) = app.output_named(&focused).or_else(|| app.outputs.outputs().next()) else { return };
        // They would stand in the same place.
        crate::osd::let_go(app);
        app.open(Kind::Keybed, out, Box::new(BedView::default()));
    }
    app.dirty_kind(Kind::Keybed);
    wait(app);
}

/// Super is up, or something comes that is looked at instead.
pub fn leave(app: &mut App) {
    if !app.st.bed.held {
        return;
    }
    app.st.bed.held = false;
    if let Some(t) = app.st.bed.timer.take() {
        app.lp.remove(t);
    }
    if app.wins.iter().any(|w| w.kind == Kind::Keybed && !w.sent()) {
        // Not on screen yet: nothing to fade.
        app.close_kind(Kind::Keybed);
    }
    app.dirty_kind(Kind::Keybed);
}

/// Off the screen at once: a picture of it is about to be taken.
pub fn off(app: &mut App) {
    leave(app);
    app.close_kind(Kind::Keybed);
}

/// Hyprland said that windows or workspaces changed: looks again.
pub fn refresh(app: &mut App) {
    if !app.st.bed.held {
        return;
    }
    match read() {
        Some((_, true)) => leave(app),
        Some((map, _)) => {
            app.st.bed.map = map;
            // (How long it stays without a word of Super is counted from
            // when that went down: a release may have been missed.)
            app.dirty_kind(Kind::Keybed);
        }
        None => {}
    }
}

fn wait(app: &mut App) {
    if let Some(t) = app.st.bed.timer.take() {
        app.lp.remove(t);
    }
    let t = app.lp.insert_source(Timer::from_duration(LOST), |_, _, app: &mut App| {
        app.st.bed.timer = None;
        leave(app);
        TimeoutAction::Drop
    });
    app.st.bed.timer = t.ok();
}

/// Where the windows are, and whether you are in front of a fullscreen one.
fn read() -> Option<(Map, bool)> {
    use crate::sources::hypr;
    let json = |q: &str| serde_json::from_str::<serde_json::Value>(&hypr(q)?).ok();
    let (clients, monitors) = (json("j/clients")?, json("j/monitors")?);
    let windows: Vec<&str> = clients.as_array()?.iter().filter_map(|c| c["address"].as_str()).collect();
    // Their borders as they are with the focus, rules and all.
    let ask = windows.iter().map(|w| format!("getprop address:{w} active_border_color")).collect::<Vec<_>>().join(";");
    let said = if windows.is_empty() { String::new() } else { hypr(&format!("[[BATCH]]{ask}")).unwrap_or_default() };
    let colors = windows.iter().zip(said.split("\n\n\n")).filter_map(|(w, s)| Some((w.to_string(), border(s)?))).collect();
    parse(&clients, &monitors, &colors)
}

/// The first colour of a border as Hyprland writes it: "eecba6f7 0deg",
/// alpha first, more of them if it is a gradient.
fn border(s: &str) -> Option<Rgba> {
    let hex = s.trim().split_whitespace().next()?;
    let v = u32::from_str_radix(hex, 16).ok().filter(|_| hex.len() >= 6)?;
    Some(Rgba::hex(v & 0xff_ffff))
}

/// The map from `j/clients` and `j/monitors`, and whether the focused window
/// is fullscreen.
fn parse(clients: &serde_json::Value, monitors: &serde_json::Value, colors: &HashMap<String, Rgba>) -> Option<(Map, bool)> {
    let num = |v: &serde_json::Value| v.as_f64().unwrap_or(0.0) as f32;
    let id = |w: &serde_json::Value| w["id"].as_i64().or_else(|| w["address"].as_str()?.parse().ok()).unwrap_or(0);
    let mut map = Map::default();
    // Each screen without its bar: x, y, width, height.
    let mut areas: HashMap<i64, [f32; 4]> = HashMap::new();
    for m in monitors.as_array()? {
        let scale = num(&m["scale"]).max(0.1);
        let (w, h) = (num(&m["width"]) / scale, num(&m["height"]) / scale);
        let (w, h) = if m["transform"].as_i64().unwrap_or(0) % 2 == 1 { (h, w) } else { (w, h) };
        let r: Vec<f32> = (0..4).map(|i| num(&m["reserved"][i])).collect();
        areas.insert(m["id"].as_i64().unwrap_or(0), [num(&m["x"]) + r[0], num(&m["y"]) + r[1], (w - r[0] - r[2]).max(1.0), (h - r[1] - r[3]).max(1.0)]);
        let ws = id(&m["activeWorkspace"]);
        map.shown.push(ws);
        if m["focused"].as_bool() == Some(true) {
            map.here = ws;
        }
    }
    map.shown.retain(|w| *w != map.here);
    let mut full = false;
    // Tiled windows lie under floating ones, and of those the one last used
    // is on top.
    let mut list: Vec<_> = clients.as_array()?.iter().filter(|c| c["mapped"].as_bool() != Some(false) && c["hidden"].as_bool() != Some(true)).collect();
    let covers = |c: &serde_json::Value| c["fullscreen"].as_i64().unwrap_or(0) > 0;
    list.sort_by_key(|c| (covers(c), c["floating"].as_bool() == Some(true), -c["focusHistoryID"].as_i64().unwrap_or(0)));
    for c in list {
        let ws = id(&c["workspace"]);
        if key_of(ws).is_none() || c["workspace"]["name"].as_str().is_some_and(|n| n.starts_with("special")) {
            continue;
        }
        full |= ws == map.here && c["focusHistoryID"].as_i64() == Some(0) && c["fullscreen"].as_i64().unwrap_or(0) >= 2;
        let window = c["address"].as_str().unwrap_or("").to_string();
        let [x, y, w, h] = areas.get(&c["monitor"].as_i64().unwrap_or(0)).copied().unwrap_or([0.0, 0.0, 1920.0, 1080.0]);
        let (l, t) = ((num(&c["at"][0]) - x) / w, (num(&c["at"][1]) - y) / h);
        let at = if covers(c) { [0.0, 0.0, 1.0, 1.0] } else { [l, t, l + num(&c["size"][0]) / w, t + num(&c["size"][1]) / h] };
        let color = colors.get(&window).copied().unwrap_or(MAUVE);
        map.spaces.entry(ws).or_default().push(Block { window: window.trim_start_matches("0x").to_string(), at, color });
    }
    Some((map, full))
}

impl Map {
    /// For the tour and the tests: the window you are in goes to `to`, or
    /// one opens (`window`, there) or closes, and what is there is laid out
    /// again, as Hyprland would.
    pub fn demo_move(&mut self, to: i64) {
        if let Some(b) = self.spaces.get_mut(&self.here).filter(|_| to != self.here).and_then(|v| v.pop()) {
            self.spaces.entry(to).or_default().push(b);
        }
        self.demo_layout();
    }
    pub fn demo_open(&mut self, window: String, on: i64, color: Rgba) {
        self.spaces.entry(on).or_default().push(Block { window, at: [0.0; 4], color });
        self.demo_layout();
    }
    pub fn demo_close(&mut self) {
        self.spaces.get_mut(&self.here).and_then(|v| v.pop());
        self.demo_layout();
    }
    fn demo_layout(&mut self) {
        self.spaces.retain(|_, v| !v.is_empty());
        for v in self.spaces.values_mut() {
            // Each takes half of what is left, across and then down.
            let (n, mut left) = (v.len(), [0.0f32, 0.0, 1.0, 1.0]);
            for (i, b) in v.iter_mut().enumerate() {
                let mut at = left;
                if i + 1 < n {
                    let k = i % 2;
                    let mid = (left[k] + left[k + 2]) / 2.0;
                    (at[k + 2], left[k]) = (mid, mid);
                }
                b.at = at;
            }
        }
    }
}

/// For --shot and the tour: a desk like one in use.
pub fn demo() -> Map {
    let mut map = Map { here: 1, ..Default::default() };
    let mut n = 0;
    let mut put = |ws: i64, at: [f32; 4], color: Rgba| {
        n += 1;
        map.spaces.entry(ws).or_default().push(Block { window: format!("{n:x}"), at, color });
    };
    const G: f32 = 0.004;
    let (l, r, whole) = ([G, G, 0.5 - G, 1.0 - G], [0.5 + G, G, 1.0 - G, 1.0 - G], [G, G, 1.0 - G, 1.0 - G]);
    let (rt, rb) = ([0.5 + G, G, 1.0 - G, 0.5 - G], [0.5 + G, 0.5 + G, 1.0 - G, 1.0 - G]);
    put(1, l, MAUVE);
    put(1, rt, MAUVE);
    put(1, rb, YELLOW);
    put(2, whole, YELLOW);
    put(3, l, MAUVE);
    put(3, r, YELLOW);
    put(5, whole, MAUVE);
    put(5, [0.28, 0.2, 0.72, 0.78], ROSEWATER);
    put(11, whole, YELLOW);
    put(13, l, MAUVE);
    put(13, r, TEAL);
    put(14, whole, BLUE);
    put(19, [G, G, 0.34, 1.0 - G], MAUVE);
    put(19, [0.34 + G, G, 1.0 - G, 1.0 - G], SKY);
    put(26, whole, MAUVE);
    map
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_workspace_has_its_key() {
        let keys: String = (1..=31).filter_map(key_of).collect();
        assert_eq!(keys, "1234567890ABCDEFGIMNOPQRSTUWXYZ");
        assert!([0, -5, 32, i64::MAX, i64::MIN].iter().all(|n| key_of(*n).is_none()));
    }

    #[test]
    fn reads_what_hyprland_says() {
        assert_eq!(border("eecba6f7 0deg"), Some(MAUVE));
        assert_eq!(border("eee78284 eeea999c 45deg\n"), Some(Rgba::hex(0xe78284)));
        assert_eq!(border("unknown request"), None);
        let win = |a: &str, ws: i64, x: i32, y: i32, w: i32, h: i32, hist: i64| json!({"address": a, "mapped": true, "hidden": false, "at": [x, y], "size": [w, h], "workspace": {"address": ws.to_string(), "id": ws, "name": "x"}, "floating": false, "monitor": 0, "fullscreen": 0, "focusHistoryID": hist});
        let mon = json!([
            {"id": 0, "x": 0, "y": 0, "width": 2880, "height": 1800, "scale": 1.5, "transform": 0, "reserved": [0, 36, 0, 0], "focused": true, "activeWorkspace": {"id": 3, "name": "3"}},
            {"id": 1, "x": 1920, "y": 0, "width": 1920, "height": 1080, "scale": 1.0, "transform": 1, "reserved": [0, 36, 0, 0], "focused": false, "activeWorkspace": {"address": "22", "name": "P"}}]);
        let mut list = vec![win("0xa", 3, 0, 36, 960, 1164, 1), win("0xb", 3, 960, 36, 960, 1164, 0), win("0xc", 22, 1920, 978, 1080, 942, 2), win("0xd", 4, 0, 36, 960, 1164, 3)];
        list[2]["monitor"] = json!(1);
        list[3]["hidden"] = json!(true);
        let mut tray = win("0xe", 0, 0, 0, 100, 100, 4);
        tray["workspace"] = json!({"address": "special:magic", "name": "special:magic"});
        list.push(tray);
        let colors = HashMap::from([("0xb".to_string(), YELLOW)]);
        let (map, full) = parse(&json!(list), &mon, &colors).unwrap();
        assert!(!full && map.here == 3 && map.shown == [22]);
        // Behind first: the one used last is on top.
        let on3: Vec<_> = map.spaces[&3].iter().map(|b| (b.window.as_str(), b.at, b.color)).collect();
        assert_eq!(on3, [("a", [0.0, 0.0, 0.5, 1.0], MAUVE), ("b", [0.5, 0.0, 1.0, 1.0], YELLOW)]);
        // A screen on its side: 1080 wide, 1884 high under its bar.
        assert_eq!(map.spaces[&22][0].at, [0.0, 0.5, 1.0, 1.0]);
        assert_eq!(map.spaces.len(), 2);
        // In front of a fullscreen window; one elsewhere does not count.
        list[2]["fullscreen"] = json!(2);
        assert!(!parse(&json!(list), &mon, &colors).unwrap().1);
        list[1]["fullscreen"] = json!(2);
        assert!(parse(&json!(list), &mon, &colors).unwrap().1);
        // Maximised is not: the bar is still there.
        list[1]["fullscreen"] = json!(1);
        assert!(!parse(&json!(list), &mon, &colors).unwrap().1);
    }
}
