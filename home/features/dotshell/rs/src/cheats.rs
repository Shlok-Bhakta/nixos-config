// The keybind cheatsheet (Super+/): every bind Hyprland holds, read from its
// socket each time the sheet opens so it never goes stale. Binds are grouped
// by their description's "Group: what it does". Without a description, the
// group and label are worked out from the dispatcher. Binds that share a
// label share a row ("H / ←"), and long runs of keys collapse to a range
// ("1-Z"). Typing filters; Escape (or Super+/ again) closes.
//
// Over a page of the shell (the launcher, a dropdown, the clock's blind) it is
// that page's keys first (hints.rs), then all of them; and closed, it is that
// page again.
use crate::theme::*;
use crate::ui::chip::{keycap, keycap_w, mini, mini_w, CAP_H};
use crate::ui::dots;
use crate::ui::draw::Rgba;
use crate::ui::text::Style;
use crate::ui::{fill, rrect, rrect_border};
use crate::view::{keys, out_cubic, Cx, Key, Out, Spec, View};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::time::Instant;
use crate::gfx::Canvas;
use tiny_skia::{PixmapPaint, Transform};

/// One way to press a row's action: modifiers, then any one of the keys.
#[derive(Clone, Debug, PartialEq)]
pub struct Combo {
    pub mods: Vec<&'static str>,
    pub keys: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub group: String,
    pub label: String,
    pub combos: Vec<Combo>,
}

const MODS: [(u64, &str); 4] = [(64, "SUPER"), (4, "CTRL"), (8, "ALT"), (1, "SHIFT")];

/// A key's legend as the cap shows it.
fn legend(key: &str, code: u64) -> String {
    let named = match key {
        "" if code > 0 => return format!("#{code}"),
        "slash" => "/",
        "backslash" => "\\",
        "comma" => ",",
        "period" => ".",
        "minus" => "-",
        "equal" => "=",
        "plus" => "+",
        "grave" => "`",
        "semicolon" => ";",
        "apostrophe" => "'",
        "bracketleft" => "[",
        "bracketright" => "]",
        "Return" => "ENTER",
        "space" | "Space" => "SPACE",
        "Escape" => "ESC",
        "BackSpace" | "Backspace" => "BKSP",
        "Delete" => "DEL",
        "Print" => "PRT SC",
        "left" | "Left" => "←",
        "right" | "Right" => "→",
        "up" | "Up" => "↑",
        "down" | "Down" => "↓",
        "Prior" | "Page_Up" => "PG UP",
        "Next" | "Page_Down" => "PG DN",
        "mouse:272" => "L CLICK",
        "mouse:273" => "R CLICK",
        "mouse:274" => "M CLICK",
        "mouse_down" => "WHEEL ↓",
        "mouse_up" => "WHEEL ↑",
        "XF86AudioRaiseVolume" => "VOL+",
        "XF86AudioLowerVolume" => "VOL-",
        "XF86AudioMute" => "MUTE",
        "XF86AudioMicMute" => "MIC",
        "XF86AudioPlay" => "PLAY",
        "XF86AudioPause" => "PAUSE",
        "XF86AudioNext" => "NEXT",
        "XF86AudioPrev" => "PREV",
        "XF86MonBrightnessUp" => "BRT+",
        "XF86MonBrightnessDown" => "BRT-",
        k if k.starts_with("switch:") => return k.rsplit(':').next().unwrap_or(k).replace(" Switch", "").to_uppercase(),
        k if k.starts_with("XF86") => return k[4..].chars().take(9).collect::<String>().to_uppercase(),
        k => return k.to_uppercase(),
    };
    named.to_string()
}

fn title_case(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// A label and group for a bind with no description. The Lua config hands
/// Hyprland functions, so the argument is often only a reference number.
fn derive(dispatcher: &str, arg: &str, key: &str, submap: &str) -> (String, String) {
    let lua = dispatcher.strip_prefix("HL.Dispatcher(").and_then(|d| d.strip_suffix(')'));
    let d = lua.unwrap_or(dispatcher);
    let arg = if lua.is_some() || arg.chars().all(|c| c.is_ascii_digit()) { "" } else { arg.trim() };
    let label = match d {
        "exec" | "exec_cmd" if arg.is_empty() => "Run a command".to_string(),
        "exec" | "exec_cmd" => {
            if let Some(m) = arg.split("dotshell msg ").nth(1) {
                title_case(&m.replace('"', ""))
            } else {
                let prog = arg.split_whitespace().next().unwrap_or(arg);
                title_case(prog.rsplit('/').next().unwrap_or(prog))
            }
        }
        "workspace" if !arg.is_empty() => format!("Workspace {arg}"),
        "movetoworkspace" if !arg.is_empty() => format!("Move to workspace {arg}"),
        d => {
            let words = d.replace('_', " ");
            if arg.is_empty() { title_case(&words) } else { format!("{} {arg}", title_case(&words)) }
        }
    };
    let group = if !submap.is_empty() {
        format!("{} mode", title_case(submap))
    } else if key.starts_with("XF86") || key.starts_with("switch:") {
        "Media".into()
    } else {
        match d {
            "exec" | "exec_cmd" => "Launch".into(),
            "workspace" | "movetoworkspace" | "movetoworkspacesilent" | "toggle_special" | "togglespecialworkspace" | "focusmonitor" => "Workspaces".into(),
            _ => "Windows".into(),
        }
    };
    (label, group)
}

/// `j/binds` as rows, in the config's order.
pub fn rows(json: &str) -> Vec<Row> {
    let Ok(serde_json::Value::Array(list)) = serde_json::from_str::<serde_json::Value>(json) else { return vec![] };
    let mut out: Vec<Row> = vec![];
    for b in &list {
        let s = |k: &str| b[k].as_str().unwrap_or("").to_string();
        let mask = b["modmask"].as_u64().unwrap_or(0);
        let key = s("key");
        let submap = s("submap");
        let desc = s("description");
        // Binds that only help another along (a key's release, or one more
        // on a key that something else has) are not for a person to press.
        // (Nor is one that runs a function and does not say what for.)
        let helps = ["release", "non_consuming"].iter().any(|k| b[k].as_bool() == Some(true)) || s("dispatcher").starts_with("function: ");
        if desc.is_empty() && helps {
            continue;
        }
        let (group, label) = match desc.split_once(": ") {
            Some((g, l)) if !g.is_empty() && g.len() <= 16 => (g.to_string(), l.to_string()),
            _ if !desc.is_empty() => (derive(&s("dispatcher"), &s("arg"), &key, &submap).1, desc.clone()),
            _ => {
                let (l, g) = derive(&s("dispatcher"), &s("arg"), &key, &submap);
                (g, l)
            }
        };
        let mods: Vec<&'static str> = MODS.iter().filter(|m| mask & m.0 != 0).map(|m| m.1).collect();
        let mut cap = legend(&key, b["keycode"].as_u64().unwrap_or(0));
        // A modifier on its own, held ("SUPER_L" is SUPER, and then nothing).
        if b["longPress"].as_bool() == Some(true) && matches!(key.to_uppercase().as_str(), "SUPER_L" | "SUPER_R") {
            cap = "HOLD".into();
        }
        match out.iter_mut().find(|r| r.group == group && r.label == label) {
            Some(r) => match r.combos.iter_mut().find(|c| c.mods == mods) {
                Some(c) => {
                    if !c.keys.contains(&cap) {
                        c.keys.push(cap);
                    }
                }
                None => r.combos.push(Combo { mods, keys: vec![cap] }),
            },
            None => out.push(Row { group, label, combos: vec![Combo { mods, keys: vec![cap] }] }),
        }
    }
    // Rows of a group together, groups in the order they first appear.
    let mut order: Vec<String> = vec![];
    for r in &out {
        if !order.contains(&r.group) {
            order.push(r.group.clone());
        }
    }
    out.sort_by_key(|r| order.iter().position(|g| *g == r.group));
    out
}

// ---- drawing ---------------------------------------------------------------

/// A row's caps, as (legend, is a cap) pieces: separators are not caps.
fn pieces(r: &Row) -> Vec<(String, bool)> {
    let mut out = vec![];
    for (i, c) in r.combos.iter().enumerate() {
        if i > 0 {
            out.push(("/".to_string(), false));
        }
        for m in &c.mods {
            out.push((m.to_string(), true));
        }
        // A long run of single keys reads as a range ("1-Z"); a mixed bag
        // (binds with no description, merged by what they do) as the first
        // and a count.
        if c.keys.len() > 4 && c.keys.iter().all(|k| k.chars().count() == 1) {
            out.push((format!("{}-{}", c.keys[0], c.keys[c.keys.len() - 1]), true));
        } else if c.keys.len() > 4 {
            out.push((c.keys[0].clone(), true));
            out.push((format!("+{}", c.keys.len() - 1), false));
        } else {
            for (j, k) in c.keys.iter().enumerate() {
                if j > 0 {
                    out.push(("/".to_string(), false));
                }
                out.push((k.clone(), true));
            }
        }
    }
    out
}

const SEP: f32 = 5.0;

fn pieces_w(p: &[(String, bool)]) -> f32 {
    let mut w = 0.0;
    for (i, (s, cap)) in p.iter().enumerate() {
        if i > 0 {
            w += SEP;
        }
        w += if *cap { keycap_w(s) } else { mini_w(s, 2.0, 1.0) };
    }
    w
}

const PAD: f32 = 28.0;
const HEAD_H: f32 = 52.0;
const ROW_H: f32 = 34.0;
const GROUP_H: f32 = 40.0;
const COL_GAP: f32 = 36.0;

fn group_color(i: usize) -> Rgba {
    [MAUVE, BLUE, TEAL, PEACH, PINK, YELLOW, GREEN, SKY][i % 8]
}

enum Item {
    Group(usize, bool),
    Row(usize),
}

pub struct CheatsView {
    rows: Vec<Row>,
    filter: String,
    since: Option<Instant>,
    card: Option<Canvas>,
    /// Laid out once from every row, so filtering never resizes the sheet.
    size: (f32, f32),
    keys_w: f32,
    label_w: f32,
    cols: usize,
    top: f32,
    /// Another page's than the desktop's (hints.rs): its name.
    title: Option<&'static str>,
    /// What is said on its right until something is typed.
    hint: &'static str,
}

impl CheatsView {
    pub fn new(rows: Vec<Row>) -> CheatsView {
        CheatsView { rows, filter: String::new(), since: None, card: None, size: (600.0, 300.0), keys_w: 0.0, label_w: 220.0, cols: 1, top: 0.0, title: None, hint: "type to filter" }
    }

    /// The keys of one page, which draws the sheet itself.
    pub fn page(title: &'static str, rows: Vec<Row>) -> CheatsView {
        CheatsView { title: Some(title), hint: "? closes", ..CheatsView::new(rows) }
    }

    /// The same on a surface of its own, over a page that has gone for it.
    pub fn over(title: &'static str, rows: Vec<Row>) -> CheatsView {
        CheatsView { hint: "Super+/ for all keys", ..CheatsView::page(title, rows) }
    }

    /// That sheet, and where on the screen its corner goes.
    pub fn card(&mut self, cx: &mut Cx) -> ((f32, f32), Option<&Canvas>) {
        if self.card.is_none() {
            self.layout(cx.screen_w, cx.screen_h);
            self.card = Canvas::new(self.size.0 as u32, self.size.1 as u32).map(|mut c| {
                self.draw_card(cx, &mut c);
                c
            });
        }
        (((cx.screen_w - self.size.0) / 2.0, self.top), self.card.as_ref())
    }

    #[cfg(test)]
    pub fn wide(r: &Row) -> f32 {
        pieces_w(&pieces(r))
    }

    fn groups(&self) -> Vec<String> {
        let mut g: Vec<String> = vec![];
        for r in &self.rows {
            if !g.contains(&r.group) {
                g.push(r.group.clone());
            }
        }
        g
    }

    fn shown(&self) -> Vec<usize> {
        let q = self.filter.to_lowercase();
        (0..self.rows.len())
            .filter(|&i| {
                let r = &self.rows[i];
                q.is_empty() || r.label.to_lowercase().contains(&q) || r.group.to_lowercase().contains(&q) || r.combos.iter().any(|c| c.keys.iter().any(|k| k.to_lowercase() == q))
            })
            .collect()
    }

    /// The items in columns, `room` px tall each. A group never starts with
    /// fewer than two of its rows left at the bottom; one that runs over
    /// carries its title into the next column.
    fn flow(&self, idx: &[usize], room: f32) -> Vec<Vec<Item>> {
        // (A page's groups are short, and stay whole.)
        let least = if self.title.is_some() { usize::MAX } else { 2 };
        let groups = self.groups();
        let mut cols: Vec<Vec<Item>> = vec![vec![]];
        let mut y = 0.0;
        let mut last: Option<usize> = None;
        for (n, &i) in idx.iter().enumerate() {
            let g = groups.iter().position(|g| *g == self.rows[i].group).unwrap_or(0);
            let fresh = last != Some(g);
            let left_in_group = idx[n..].iter().take_while(|&&j| self.rows[j].group == self.rows[i].group).count().min(least) as f32;
            let need = if fresh { GROUP_H + ROW_H * left_in_group } else { ROW_H };
            if y + need > room && !cols.last().unwrap().is_empty() {
                cols.push(vec![]);
                y = 0.0;
                cols.last_mut().unwrap().push(Item::Group(g, !fresh));
                y += GROUP_H;
            } else if fresh {
                cols.last_mut().unwrap().push(Item::Group(g, false));
                y += GROUP_H;
            }
            cols.last_mut().unwrap().push(Item::Row(i));
            y += ROW_H;
            last = Some(g);
        }
        cols
    }

    fn layout(&mut self, screen_w: f32, screen_h: f32) {
        let room = (screen_h - 2.0 * 48.0 - HEAD_H - 2.0 * PAD).max(200.0);
        // (A page has few: they lie side by side.)
        let room = if self.title.is_some() { room.min(9.0 * ROW_H + 3.0 * GROUP_H) } else { room };
        let all: Vec<usize> = (0..self.rows.len()).collect();
        let cols = self.flow(&all, room);
        self.cols = cols.len().max(1);
        self.keys_w = self.rows.iter().map(|r| pieces_w(&pieces(r))).fold(120.0, f32::max).min(if screen_w >= 1800.0 { 350.0 } else { 300.0 });
        let n = self.cols as f32;
        // Labels take what the screen leaves, within reason.
        let fit = (screen_w - 48.0 - 2.0 * PAD - (n - 1.0) * COL_GAP) / n - self.keys_w - 16.0;
        self.label_w = fit.clamp(110.0, 230.0);
        let col_h = cols.iter().map(|c| c.iter().map(|i| if matches!(i, Item::Group(..)) { GROUP_H } else { ROW_H }).sum::<f32>()).fold(0.0, f32::max);
        let w = 2.0 * PAD + n * (self.keys_w + 16.0 + self.label_w) + (n - 1.0) * COL_GAP;
        let h = 2.0 * PAD + HEAD_H + col_h;
        self.size = (w.min(screen_w - 16.0).round(), h.round());
        self.top = ((screen_h - self.size.1) * 0.45).round().max(0.0);
    }

    fn draw_card(&self, cx: &mut Cx, pm: &mut Canvas) {
        let (w, h) = self.size;
        rrect(pm, 0.0, 0.0, w, h, 16.0, CRUST.a(0.96));
        rrect_border(pm, 0.0, 0.0, w, h, 16.0, TEXT.a(0.1));
        // Title, and the filter (or how to use it) on the right.
        let ty = PAD;
        dots::text(pm, PAD, ty, self.title.unwrap_or("KEYBINDS"), MAUVE, GLOW, 1);
        let (hint, c) = if self.filter.is_empty() { (self.hint.to_string(), OVERLAY0) } else { (format!("{}▏", self.filter), TEXT) };
        let st = Style::new(14.0, c);
        let (hw, hh) = cx.text.measure(&hint, st, None);
        cx.text.draw(pm, w - PAD - hw, ty + (dots::TEXT_H - hh) / 2.0, &hint, st, None);
        fill(pm, PAD, ty + dots::TEXT_H + 14.0, w - 2.0 * PAD, 1.0, TEXT.a(0.08));

        let idx = self.shown();
        if idx.is_empty() {
            let st = Style::new(15.0, OVERLAY1);
            cx.text.draw(pm, PAD, PAD + HEAD_H + 8.0, "No bind matches.", st, None);
            return;
        }
        let room = h - 2.0 * PAD - HEAD_H + 1.0;
        let groups = self.groups();
        let col_w = self.keys_w + 16.0 + self.label_w;
        for (ci, col) in self.flow(&idx, room).iter().enumerate() {
            let x = PAD + ci as f32 * (col_w + COL_GAP);
            if x + col_w > w {
                break;
            }
            let mut y = PAD + HEAD_H;
            for it in col {
                match *it {
                    Item::Group(g, more) => {
                        let name = groups[g].to_uppercase();
                        let c = group_color(g);
                        mini(pm, x, y + 12.0, &name, 2.0, 1.0, c, GLOW);
                        if more {
                            let nw = mini_w(&name, 2.0, 1.0);
                            mini(pm, x + nw + 9.0, y + 12.0, "...", 2.0, 1.0, c.a(0.5), 0.0);
                        }
                        y += GROUP_H;
                    }
                    Item::Row(i) => {
                        let r = &self.rows[i];
                        let g = groups.iter().position(|g| *g == r.group).unwrap_or(0);
                        let mut kx = x;
                        let ky = y + ((ROW_H - CAP_H) / 2.0).round();
                        for (s, cap) in pieces(r) {
                            // What does not fit is left at a "+".
                            let pw = if cap { keycap_w(&s) } else { mini_w(&s, 2.0, 1.0) };
                            if kx + pw > x + self.keys_w {
                                mini(pm, kx, ky + 3.0, "+", 2.0, 1.0, OVERLAY0, 0.0);
                                break;
                            }
                            if cap {
                                // Modifiers dimmer than the key that does it.
                                let modkey = MODS.iter().any(|m| m.1 == s) || self.title.is_some() && crate::hints::WAYS.contains(&s.as_str());
                                kx += keycap(pm, kx, ky, &s, if modkey { SUBTEXT0 } else { group_color(g) }) + SEP;
                            } else {
                                mini(pm, kx, ky + 3.0, &s, 2.0, 1.0, OVERLAY0, 0.0);
                                kx += mini_w(&s, 2.0, 1.0) + SEP;
                            }
                        }
                        let st = Style::new(14.0, SUBTEXT1);
                        let lh = (14.0f32 * 1.3).round();
                        cx.text.draw(pm, x + self.keys_w + 16.0, y + ((ROW_H - lh) / 2.0).round(), &r.label, st, Some(self.label_w));
                        y += ROW_H;
                    }
                }
            }
        }
    }
}

impl View for CheatsView {
    fn spec(&self) -> Spec {
        Spec {
            layer: Layer::Overlay,
            anchor: Anchor::TOP,
            exclusive: -1,
            keyboard: KeyboardInteractivity::Exclusive,
            namespace: "dotshell-cheats",
            margin: (self.top as i32, 0, 0, 0),
        }
    }

    fn size(&mut self, cx: &mut Cx) -> (u32, u32) {
        if self.since.is_none() {
            self.layout(cx.screen_w, cx.screen_h);
        }
        (self.size.0 as u32, self.size.1 as u32)
    }

    fn draw(&mut self, cx: &mut Cx, pm: &mut Canvas) {
        let since = *self.since.get_or_insert(cx.now);
        let (pw, ph) = (pm.width(), pm.height());
        let card = match self.card.take().filter(|c| c.width() == pw && c.height() == ph) {
            Some(c) => c,
            None => {
                let Some(mut c) = Canvas::new(pw, ph) else { return };
                self.draw_card(cx, &mut c);
                c
            }
        };
        // A quick fade while it drops a few pixels into place.
        let p = crate::ui::anim::t(since, cx.now, 140);
        let pp = PixmapPaint { opacity: out_cubic(p), ..Default::default() };
        let drop = (-8.0 * (1.0 - out_cubic(p))).round() as i32;
        pm.draw_canvas(0, drop, &card, &pp, Transform::identity());
        self.card = Some(card);
    }

    fn key(&mut self, cx: &mut Cx, k: &Key) {
        match k.code {
            keys::ESC => cx.out.push(Out::Close),
            keys::BACKSPACE => {
                if k.ctrl {
                    self.filter.clear();
                } else {
                    self.filter.pop();
                }
                self.card = None;
            }
            _ => {
                if let Some(ch) = k.ch.filter(|c| !c.is_control() && !k.ctrl && !k.alt && !k.logo) {
                    if self.filter.chars().count() < 32 {
                        self.filter.push(ch);
                        self.card = None;
                    }
                }
            }
        }
    }

    fn paste(&mut self, _cx: &mut Cx, text: &str) {
        self.filter.extend(text.chars().filter(|c| !c.is_control()).take(32));
        self.card = None;
    }

    fn animating(&self, now: Instant) -> bool {
        self.since.map_or(false, |s| crate::ui::anim::t(s, now, 140) < 1.0)
    }
}

/// What --shot draws: the binds as the config describes them, in its order.
pub fn demo() -> Vec<Row> {
    if let Some(text) = std::env::var("DOTSHELL_BINDS").ok().and_then(|p| std::fs::read_to_string(p).ok()) {
        return rows(&text);
    }
    let mut list = vec![];
    let mut b = |mask: u64, key: &str, desc: &str, submap: &str| {
        list.push(serde_json::json!({ "modmask": mask, "key": key, "keycode": 0, "description": desc, "dispatcher": "HL.Dispatcher(exec_cmd)", "arg": "1", "submap": submap }));
    };
    let ws = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "A", "B", "C", "D", "E", "F", "G", "I", "M", "N", "O", "P", "Q", "R", "S", "T", "U", "W", "X", "Y", "Z"];
    for k in ws {
        b(64, k, "Workspaces: Go to workspace", "");
        b(65, k, "Workspaces: Move window there", "");
    }
    for (keys, dir) in [(["H", "left"], "left"), (["J", "down"], "down"), (["K", "up"], "up"), (["L", "right"], "right")] {
        for k in keys {
            b(64, k, &format!("Windows: Focus {dir}"), "");
            b(65, k, &format!("Windows: Move {dir}"), "");
        }
    }
    for (m, k, d) in [
        (64, "Tab", "Workspaces: Previous workspace"),
        (65, "Tab", "Workspaces: Send to next monitor"),
        (64, "mouse_down", "Workspaces: Next / previous"),
        (64, "mouse_up", "Workspaces: Next / previous"),
        (64, "grave", "Workspaces: Scratchpad"),
        (65, "grave", "Workspaces: Send to scratchpad"),
        (65, "slash", "Windows: Flip split"),
        (64, "comma", "Windows: Tabbed group"),
        (64, "minus", "Windows: Shrink"),
        (64, "equal", "Windows: Grow"),
        (72, "left", "Windows: Nudge size"),
        (72, "right", "Windows: Nudge size"),
        (72, "up", "Windows: Nudge size"),
        (72, "down", "Windows: Nudge size"),
        (64, "mouse:272", "Windows: Drag"),
        (64, "mouse:273", "Windows: Resize"),
        (68, "W", "Windows: Close"),
        (68, "F", "Windows: Fullscreen"),
        (68, "T", "Windows: Float"),
        (65, "semicolon", "Service mode: Enter"),
    ] {
        b(m, k, d, "");
    }
    for (k, d) in [("Escape", "Service mode: Leave"), ("R", "Service mode: Reload config"), ("F", "Service mode: Float"), ("P", "Service mode: Pseudotile"), ("Backspace", "Service mode: Close window")] {
        b(0, k, d, "service");
    }
    for (m, k, d) in [
        (64, "Space", "Launch: Launcher"),
        (65, "Space", "Launch: Apps"),
        (64, "Return", "Launch: Terminal"),
        (68, "B", "Launch: Browser"),
        (68, "E", "Launch: Files"),
        (68, "Y", "Launch: VS Code"),
        (64, "V", "Launch: Clipboard"),
        (68, "R", "Launch: Calculator"),
        (68, "Space", "Launch: Emoji"),
        (68, "S", "Shell: Screenshot"),
        (0, "Print", "Shell: Screenshot"),
        (1, "Print", "Shell: Record"),
        (69, "S", "Shell: Record"),
        (68, "C", "Shell: Color picker"),
        (68, "V", "Shell: Clipboard to phone"),
        (68, "Q", "Shell: Lock"),
        (68, "N", "Shell: Notifications"),
        (64, "slash", "Shell: Keybinds"),
        (12, "Delete", "Shell: Power menu"),
        (69, "E", "Shell: Log out"),
        (0, "XF86AudioRaiseVolume", "Media: Volume"),
        (0, "XF86AudioLowerVolume", "Media: Volume"),
        (0, "XF86AudioMute", "Media: Mute"),
        (0, "XF86AudioMicMute", "Media: Mute mic"),
        (0, "XF86AudioPlay", "Media: Play / pause"),
        (0, "XF86AudioPrev", "Media: Previous / next"),
        (0, "XF86AudioNext", "Media: Previous / next"),
        (0, "XF86MonBrightnessDown", "Media: Brightness"),
        (0, "XF86MonBrightnessUp", "Media: Brightness"),
        (0, "switch:on:Lid Switch", "Media: Lock on lid close"),
    ] {
        b(m, k, d, "");
    }
    rows(&serde_json::Value::Array(list).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_and_derives() {
        let json = r#"[
            {"modmask":64,"key":"H","keycode":0,"description":"Windows: Focus left","dispatcher":"HL.Dispatcher(focus)","arg":"3","submap":""},
            {"modmask":64,"key":"left","keycode":0,"description":"Windows: Focus left","dispatcher":"HL.Dispatcher(focus)","arg":"4","submap":""},
            {"modmask":64,"key":"Return","keycode":0,"description":"","dispatcher":"HL.Dispatcher(exec_cmd)","arg":"5","submap":""},
            {"modmask":68,"key":"Q","keycode":0,"description":"","dispatcher":"exec","arg":"dotshell-lock --now","submap":""},
            {"modmask":0,"key":"R","keycode":0,"description":"","dispatcher":"HL.Dispatcher(reload_config)","arg":"9","submap":"service"}
        ]"#;
        let r = rows(json);
        assert_eq!(r.len(), 4, "{r:#?}");
        assert_eq!(r[0].label, "Focus left");
        assert_eq!(r[0].combos, vec![Combo { mods: vec!["SUPER"], keys: vec!["H".into(), "←".into()] }]);
        assert_eq!((r[1].group.as_str(), r[1].label.as_str()), ("Launch", "Run a command"));
        assert_eq!(r[2].label, "Dotshell-lock");
        assert_eq!(r[2].combos[0].mods, vec!["SUPER", "CTRL"]);
        assert_eq!((r[3].group.as_str(), r[3].label.as_str()), ("Service mode", "Reload config"));
    }

    #[test]
    fn a_pages_groups_stay_whole() {
        use crate::hints::{film, marks, Page};
        let pages = [Page::Launcher, Page::Notifications, Page::Settings, Page::Clock].map(|p| p.rows());
        for rows in pages.into_iter().chain([marks(), film(true), film(false)]) {
            let n = rows.len();
            let mut v = CheatsView::page("A PAGE", rows);
            v.layout(1920.0, 1080.0);
            let cols = v.flow(&(0..n).collect::<Vec<_>>(), v.size.1 - 2.0 * PAD - HEAD_H + 1.0);
            assert!(cols.iter().flatten().all(|i| !matches!(i, Item::Group(_, true))) && cols.len() == v.cols && v.cols <= 3, "{}", cols.len());
        }
    }

    /// The keyboard's binds: the one you hold is listed, its helpers not.
    #[test]
    fn a_held_modifier_is_listed_once() {
        let json = r#"[
            {"modmask":64,"key":"SUPER_L","keycode":0,"release":false,"longPress":true,"non_consuming":true,"description":"Workspaces: Keyboard map","dispatcher":"HL.Dispatcher(event)","arg":"3","submap":""},
            {"modmask":64,"key":"SUPER_L","keycode":0,"release":true,"longPress":false,"non_consuming":true,"description":"","dispatcher":"HL.Dispatcher(event)","arg":"4","submap":""},
            {"modmask":65,"key":"V","keycode":0,"release":false,"longPress":false,"non_consuming":false,"description":"","dispatcher":"function: 0x5581","arg":"7","submap":""},
            {"modmask":64,"key":"mouse:272","keycode":0,"release":false,"longPress":false,"non_consuming":true,"description":"","dispatcher":"HL.Dispatcher(event)","arg":"5","submap":""},
            {"modmask":64,"key":"mouse:272","keycode":0,"release":false,"longPress":false,"non_consuming":false,"description":"Windows: Drag","dispatcher":"HL.Dispatcher(drag)","arg":"6","submap":""}
        ]"#;
        let r = rows(json);
        assert_eq!(r.len(), 2, "{r:#?}");
        assert_eq!((r[0].label.as_str(), &r[0].combos), ("Keyboard map", &vec![Combo { mods: vec!["SUPER"], keys: vec!["HOLD".into()] }]));
        assert_eq!(r[1].label, "Drag");
    }
}
