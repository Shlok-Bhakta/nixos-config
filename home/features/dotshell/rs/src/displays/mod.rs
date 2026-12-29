// The laptop's own screen and what is plugged into it. Hyprland's config puts
// them where they belong (home/features/hyprland/displays.lua), from a file that
// has a line for every monitor there ever was here; this writes that file, and
// says when one came or went. The sheet to choose on is sheet.rs, how bright a
// monitor is ddc.rs.
pub mod ddc;
pub mod level;
pub mod place;
pub mod sheet;

use crate::app::{App, Kind};
use crate::notify::Notif;
use crate::state::State;
use place::Rect;
use smithay_client_toolkit::reexports::calloop::timer::{TimeoutAction, Timer};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Mode {
    pub w: i32,
    pub h: i32,
    pub hz: f32,
}

impl Mode {
    /// "2560x1440@59.95Hz", as Hyprland lists them (or as our file has it).
    pub fn parse(s: &str) -> Option<Mode> {
        let (size, hz) = s.trim_end_matches("Hz").split_once('@')?;
        let (w, h) = size.split_once('x')?;
        Some(Mode { w: w.parse().ok()?, h: h.parse().ok()?, hz: hz.parse().ok()? })
    }

    fn text(&self) -> String {
        format!("{}x{}@{:.2}", self.w, self.h, self.hz)
    }
}

/// What a monitor is there for.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum How {
    #[default]
    Extend,
    Mirror,
    /// Nothing is on it.
    Laptop,
    /// Everything is, and the laptop's own is off.
    Monitor,
}

impl How {
    /// In the order they stand on the sheet.
    pub const ALL: [How; 4] = [How::Mirror, How::Extend, How::Laptop, How::Monitor];

    pub fn says(self) -> &'static str {
        match self {
            How::Mirror => "Mirror",
            How::Extend => "Extend",
            How::Laptop => "Laptop only",
            How::Monitor => "Monitor only",
        }
    }

    fn word(self) -> &'static str {
        match self {
            How::Mirror => "mirror",
            How::Extend => "extend",
            How::Laptop => "laptop",
            How::Monitor => "monitor",
        }
    }

    fn parse(s: &str) -> Option<How> {
        How::ALL.into_iter().find(|h| h.word() == s)
    }
}

/// How a monitor is to be; what is not said is displays.lua's to choose.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Plan {
    pub how: How,
    pub mode: Option<Mode>,
    pub scale: Option<f32>,
    /// Its top left corner, from the laptop's, in the layout's pixels.
    pub at: Option<(i32, i32)>,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Screen {
    /// Where it is plugged in.
    pub name: String,
    /// Which one it is, wherever it is plugged in.
    pub key: String,
    /// What a person calls it.
    pub label: String,
    pub mode: Mode,
    pub modes: Vec<Mode>,
    pub scale: f32,
    pub x: i32,
    pub y: i32,
    pub on: bool,
    pub mirror: bool,
    /// On a ruler, in millimetres (0: it does not say).
    pub mm: (i32, i32),
}

impl Screen {
    pub fn rect(&self) -> Rect {
        size(self.mode, self.scale).at(self.x, self.y)
    }
}

/// How large it is in the layout.
pub fn size(m: Mode, scale: f32) -> Rect {
    let s = if scale > 0.0 { scale } else { 1.0 };
    Rect { x: 0, y: 0, w: (m.w as f32 / s).round() as i32, h: (m.h as f32 / s).round() as i32 }
}

#[derive(Default)]
pub struct Displays {
    pub laptop: Option<Screen>,
    /// The others, on or not.
    pub others: Vec<Screen>,
    pub plans: BTreeMap<String, Plan>,
    /// How bright each is that can say so, by name.
    pub light: BTreeMap<String, f32>,
    /// A brightness key waits for one of them to say that.
    pub asking: bool,
    /// Those there were the last time (none yet: the shell has just come).
    met: Option<Vec<String>>,
    /// A mode being tried out: whose, what it was before, until when.
    pub trial: Option<(String, Plan, Instant)>,
    /// Changed in the sheet, and not told to the monitor yet: what it was.
    pub step: Option<(String, Plan)>,
    /// The bar across two screens, while it is there.
    pub level: Option<level::Level>,
    /// What the display key has come to, and how often it was pressed.
    pub pick: Option<How>,
    pub taps: u32,
}

/// Which of a monitor's modes it gets if nobody says: displays.lua's `mode`.
pub fn best(modes: &[Mode]) -> Option<Mode> {
    let more = |a: &&Mode, b: &&Mode| (a.w * a.h).cmp(&(b.w * b.h)).then(a.hz.total_cmp(&b.hz));
    modes.iter().filter(|m| m.hz >= 59.9).max_by(more).or_else(|| modes.iter().max_by(more)).copied()
}

/// What it is called on its case: "DELL U2720Q", "LG TV", not the maker's
/// whole name nor a number out of its memory.
fn called(make: &str, model: &str, name: &str) -> String {
    let model = model.trim();
    let make = make.trim();
    let first = make.split([' ', ',']).next().unwrap_or("");
    if model.is_empty() || model.starts_with("0x") {
        return if first.is_empty() || first.starts_with("0x") || first == "Unknown" { "Monitor".into() } else { format!("{first} ({name})") };
    }
    let has = model.to_lowercase().starts_with(&first.to_lowercase());
    if has || first.is_empty() || first == "Unknown" || first.chars().count() > 9 { model.to_string() } else { format!("{first} {model}") }
}

/// Hyprland's list ("j/monitors all").
fn parse(text: &str) -> (Option<Screen>, Vec<Screen>) {
    let (mut laptop, mut others) = (None, vec![]);
    let list: serde_json::Value = serde_json::from_str(text).unwrap_or_default();
    for m in list.as_array().into_iter().flatten() {
        let s = |k: &str| m[k].as_str().unwrap_or("").to_string();
        let i = |k: &str| m[k].as_i64().unwrap_or(0) as i32;
        let (name, what) = (s("name"), s("description"));
        if name.is_empty() || name == "FALLBACK" || name.starts_with("WAYLAND-") {
            continue;
        }
        let mut modes: Vec<Mode> = m["availableModes"].as_array().into_iter().flatten().filter_map(|m| Mode::parse(m.as_str()?)).collect();
        modes.sort_by(|a, b| (b.w * b.h).cmp(&(a.w * a.h)).then(b.w.cmp(&a.w)).then(b.hz.total_cmp(&a.hz)));
        modes.dedup_by(|a, b| (a.w, a.h) == (b.w, b.h) && (a.hz - b.hz).abs() < 0.2);
        let panel = name.starts_with("eDP-");
        let screen = Screen {
            key: if what.is_empty() { name.clone() } else { what.replace(['\t', '\n'], " ") },
            label: if panel { "Laptop".into() } else { called(&s("make"), &s("model"), &name) },
            mode: Mode { w: i("width"), h: i("height"), hz: m["refreshRate"].as_f64().unwrap_or(0.0) as f32 },
            modes,
            scale: m["scale"].as_f64().unwrap_or(1.0) as f32,
            x: i("x"),
            y: i("y"),
            mm: (i("physicalWidth"), i("physicalHeight")),
            on: m["disabled"].as_bool() != Some(true),
            mirror: !matches!(m["mirrorOf"].as_str(), None | Some("none") | Some("")),
            name,
        };
        if panel {
            laptop = Some(screen);
        } else {
            others.push(screen);
        }
    }
    (laptop, others)
}

// ---- the file ------------------------------------------------------------------

fn file() -> Option<std::path::PathBuf> {
    std::env::var_os("DOTSHELL_DISPLAYS").map(Into::into).or_else(|| crate::when::state_path("displays"))
}

fn read_plans(text: &str) -> BTreeMap<String, Plan> {
    let mut out = BTreeMap::new();
    for line in text.lines() {
        let p: Vec<&str> = line.split('\t').collect();
        let [key, how, mode, scale, x, y, ..] = p[..] else { continue };
        let Some(how) = How::parse(how).filter(|_| !key.is_empty()) else { continue };
        let at = x.parse().ok().zip(y.parse().ok());
        out.insert(key.to_string(), Plan { how, mode: Mode::parse(mode), scale: scale.parse().ok().filter(|s| *s > 0.0), at });
    }
    out
}

fn write_plans(plans: &BTreeMap<String, Plan>) -> String {
    plans
        .iter()
        .map(|(key, p)| {
            let mode = p.mode.map_or("auto".to_string(), |m| m.text());
            let (x, y) = p.at.map_or_else(Default::default, |(x, y)| (x.to_string(), y.to_string()));
            format!("{key}\t{}\t{mode}\t{}\t{x}\t{y}\n", p.how.word(), p.scale.unwrap_or(0.0))
        })
        .collect()
}

impl Displays {
    /// How this one is to be: as chosen, or else as it is.
    pub fn plan(&self, s: &Screen) -> Plan {
        self.plans.get(&s.key).copied().unwrap_or_default()
    }

    /// The mode and scale it has, or will have when it is on again.
    pub fn looks(&self, s: &Screen) -> (Mode, f32) {
        let p = self.plan(s);
        let mode = p.mode.or(Some(s.mode).filter(|m| s.on && m.w > 0)).or_else(|| best(&s.modes)).unwrap_or(s.mode);
        (mode, p.scale.unwrap_or(if s.on && s.scale > 0.0 { s.scale } else { 1.0 }))
    }

    /// Where it stands beside the laptop, or will.
    pub fn stands(&self, s: &Screen) -> Rect {
        let (m, k) = self.looks(s);
        let r = size(m, k);
        let p = self.plan(s);
        let beside = self.laptop.as_ref().map_or(1920, |l| l.rect().w);
        // (Mirrored, or alone, it says where that is, not where it was put.)
        let is = (s.on && !s.mirror && p.how == How::Extend).then_some((s.x, s.y));
        let (x, y) = p.at.or(is).unwrap_or((beside, 0));
        r.at(x, y)
    }

    /// All that is lit is the same picture.
    pub fn mirrored(&self) -> bool {
        self.others.iter().any(|s| s.on && s.mirror)
    }

    /// The laptop's own is dark, and this one is what there is to see.
    pub fn alone(&self) -> Option<&Screen> {
        self.others.iter().find(|s| s.on).filter(|_| self.laptop.as_ref().is_some_and(|l| !l.on))
    }

    fn change(&mut self, key: &str, f: impl FnOnce(&mut Plan)) {
        f(self.plans.entry(key.to_string()).or_default());
    }

    /// What all of them are there for.
    pub fn all_are(&mut self, how: How) {
        let keys: Vec<String> = self.others.iter().map(|s| s.key.clone()).collect();
        keys.iter().for_each(|k| self.change(k, |p| p.how = how));
    }

    /// It goes here: on the nearest side of the laptop or of another one.
    pub fn put(&mut self, s: &Screen, want: Rect) -> Rect {
        let is = place::beside(want, &self.around(s));
        self.change(&s.key, |p| p.at = Some((is.x, is.y)));
        is
    }

    /// The rest of the desk, as it is around this one.
    pub fn around(&self, s: &Screen) -> Vec<Rect> {
        let laptop = self.laptop.as_ref().map_or(Rect { x: 0, y: 0, w: 1920, h: 1080 }, |l| size(l.mode, l.scale));
        std::iter::once(laptop).chain(self.others.iter().filter(|o| o.name != s.name && self.plan(o).how == How::Extend).map(|o| self.stands(o))).collect()
    }

    /// Another size: it stays on the side it is on.
    pub fn reshape(&mut self, s: &Screen, mode: Option<Mode>, scale: Option<f32>) {
        let was = self.stands(s);
        let (m, k) = self.looks(s);
        let mode = mode.unwrap_or(m);
        // (Not every scale goes with every size.)
        let scale = scale.unwrap_or_else(|| *scales(mode).iter().min_by(|a, b| (*a - k).abs().total_cmp(&(*b - k).abs())).unwrap_or(&1.0));
        let has_place = self.plan(s).at.is_some() || s.on;
        self.change(&s.key, |p| (p.mode, p.scale) = (Some(mode), Some(scale)));
        if has_place {
            let is = place::resized(was, size(mode, scale), self.around(s)[0]);
            self.put(s, is);
        }
    }
}

/// The scales that give whole pixels both ways, and leave something to see.
pub fn scales(m: Mode) -> Vec<f32> {
    let goes = |s: f32| {
        let whole = |n: i32| (n as f32 / s - (n as f32 / s).round()).abs() < 0.001;
        s == 1.0 || whole(m.w) && whole(m.h) && m.h as f32 / s >= 600.0
    };
    // (1.6 is for those 1.5 does not go with.)
    [1.0f32, 1.25, 1.5, 1.6, 2.0, 2.5, 3.0].into_iter().filter(|s| goes(*s) && (*s != 1.6 || !goes(1.5))).collect()
}

// ---- in the shell ----------------------------------------------------------------

const BASE: u32 = 0x3000_0000;

pub fn ours(id: u32) -> bool {
    id & 0xF000_0000 == BASE
}

/// Once, and whenever a monitor comes, goes or changes.
pub fn look(app: &mut App) {
    let Some((laptop, others)) = crate::sources::hypr("j/monitors all").map(|t| parse(&t)) else { return };
    let d = &mut app.st.displays;
    let mut broke = BTreeMap::new();
    if d.met.is_none() {
        let read = |f: Option<std::path::PathBuf>| f.and_then(|f| std::fs::read_to_string(f).ok()).map_or_else(Default::default, |t| read_plans(&t));
        d.plans = read(file());
        // (One was being tried when the last shell ended.)
        broke = read(tried());
        d.plans.extend(broke.clone());
    }
    let now: Vec<String> = others.iter().map(|s| s.key.clone()).collect();
    let was = d.met.replace(now.clone());
    let flips = d.others.is_empty() != others.is_empty();
    let gone: Vec<Screen> = std::mem::replace(&mut d.others, others).into_iter().filter(|s| !now.contains(&s.key)).collect();
    d.laptop = laptop;
    let others = &d.others;
    d.light.retain(|n, _| others.iter().any(|s| s.name == *n));
    // (Those there already when the shell came are no news.)
    if let Some(was) = was {
        let new: Vec<Screen> = app.st.displays.others.iter().filter(|s| !was.contains(&s.key)).cloned().collect();
        new.iter().for_each(|s| came(&mut app.st, s));
        gone.iter().for_each(|s| went(&mut app.st, s));
    }
    if !broke.is_empty() {
        settled();
        commit(app);
    }
    crate::privacy::apply(app);
    // (The sheet is another size with one there.)
    if flips && app.sheet_is(sheet::NAME) {
        open(app);
    }
    app.dirty_all();
}

/// Some of what Hyprland says of monitors comes in twos and threes.
pub fn stirred(app: &mut App) {
    for ms in [150, 1200] {
        let _ = app.lp.insert_source(Timer::from_duration(Duration::from_millis(ms)), |_, _, app: &mut App| {
            look(app);
            TimeoutAction::Drop
        });
    }
}

fn id_of(s: &Screen) -> u32 {
    BASE | (crate::when::hash(&s.name) & 0x0FFF_FFFF)
}

fn came(st: &mut State, s: &Screen) {
    let how = st.displays.plan(s).how;
    let known = st.displays.plans.contains_key(&s.key);
    let says = match how {
        How::Extend => "Beside the laptop",
        How::Mirror => "Shows the same as the laptop",
        How::Laptop => "Not in use",
        How::Monitor => "The laptop's screen is off",
    };
    let other = if how == How::Mirror { ("extend", "Extend") } else { ("mirror", "Mirror") };
    let n = Notif {
        id: id_of(s),
        app: "Displays".into(),
        summary: format!("{} connected", s.label),
        body: says.into(),
        actions: vec![other, ("arrange", "Arrange")].into_iter().map(|(k, l)| (k.into(), l.into())).collect(),
        // (A new one: time to say how it is to be.)
        timeout: if known { 5000 } else { 12_000 },
        transient: true,
        ..Default::default()
    };
    // Said even while its picture is the laptop's, which is quiet otherwise.
    st.notifs.incoming(n, Instant::now());
}

fn went(st: &mut State, s: &Screen) {
    st.notifs.close(id_of(s), crate::notifs::CLOSED);
    let n = Notif { id: id_of(s), app: "Displays".into(), summary: format!("{} disconnected", s.label), timeout: 3000, transient: true, ..Default::default() };
    st.notifs.incoming(n, Instant::now());
}

/// A button on one of those.
pub fn action(app: &mut App, key: &str) {
    match key {
        "arrange" => open(app),
        k => {
            if let Some(how) = How::parse(k) {
                app.st.displays.all_are(how);
                commit(app);
            }
        }
    }
}

/// Writes down what was chosen, and has Hyprland do it.
pub fn commit(app: &mut App) {
    if let Some(f) = file() {
        let tmp = f.with_extension("tmp");
        let _ = std::fs::write(&tmp, write_plans(&app.st.displays.plans)).and_then(|_| std::fs::rename(&tmp, &f));
    }
    // (A screen may take a second to come on, and Hyprland answers after that.)
    std::thread::spawn(|| crate::sources::hypr("eval displays_changed()"));
    stirred(app);
}

/// How long a mode is tried before it goes back by itself.
pub const TRIAL: Duration = Duration::from_secs(12);

/// A mode the monitor may not be able to show after all: kept only if someone
/// can see to say so.
pub fn try_out(app: &mut App, key: String, was: Plan) {
    let until = Instant::now() + TRIAL;
    // (Whoever sees nothing may switch it all off: then it is as it was too.)
    if let Some(f) = tried() {
        let _ = std::fs::write(f, write_plans(&BTreeMap::from([(key.clone(), was)])));
    }
    app.st.displays.trial = Some((key, was, until));
    commit(app);
    let _ = app.lp.insert_source(Timer::from_duration(TRIAL + Duration::from_millis(20)), move |_, _, app: &mut App| {
        if app.st.displays.trial.as_ref().is_some_and(|t| t.2 == until) {
            back(app);
        }
        TimeoutAction::Drop
    });
}

fn tried() -> Option<std::path::PathBuf> {
    file().map(|f| f.with_extension("trial"))
}

fn settled() {
    let _ = tried().map(std::fs::remove_file);
}

/// The sheet went with a step not taken yet: it is not taken.
pub fn left(app: &mut App) {
    app.st.displays.level = None;
    if let Some((key, was)) = app.st.displays.step.take() {
        app.st.displays.plans.insert(key, was);
    }
}

/// The mode is no good.
pub fn back(app: &mut App) {
    if let Some((key, was, _)) = app.st.displays.trial.take() {
        settled();
        app.st.displays.plans.insert(key, was);
        commit(app);
        app.dirty_all();
    }
}

fn open(app: &mut App) {
    look(app);
    ddc::ask(app);
    app.st.displays.pick = None;
    app.sheet(Box::new(sheet::Sheet::default()));
}

/// The display key: the sheet, and with it open the next of the four, which is
/// done once the key has been left alone for a moment.
pub fn key(app: &mut App) {
    if crate::idle::locked() {
        // (All that is lit may be a television that is off: then there is no
        // other way to see where the password goes.)
        if app.st.displays.alone().is_some() {
            app.st.displays.all_are(How::Extend);
            commit(app);
        }
        return;
    }
    if !app.sheet_is(sheet::NAME) {
        return open(app);
    }
    let d = &mut app.st.displays;
    if d.others.is_empty() {
        return app.close_kind(Kind::Sheet);
    }
    let is = d.pick.unwrap_or_else(|| d.plan(&d.others[0]).how);
    let i = How::ALL.iter().position(|h| *h == is).unwrap_or(0);
    d.pick = Some(How::ALL[(i + 1) % 4]);
    d.taps += 1;
    let tap = d.taps;
    app.dirty_all();
    let _ = app.lp.insert_source(Timer::from_duration(sheet::PAUSE), move |_, _, app: &mut App| {
        if app.st.displays.taps == tap {
            if let Some(how) = app.st.displays.pick.take() {
                app.st.displays.all_are(how);
                commit(app);
                app.dirty_all();
            }
        }
        TimeoutAction::Drop
    });
}

/// What the sheet asks for.
#[derive(Clone, Debug)]
pub enum Ask {
    /// As the plans have it now.
    Commit,
    /// So too, but it was that before, and may have to be again.
    Try(String, Plan),
    Keep,
    Back,
    /// This one, so bright.
    Light(String, f32),
    /// The bar to line this one up with.
    Level(String),
    /// It is one line now.
    Leveled,
    /// Back to the sheet.
    Arrange,
}

pub fn handle(app: &mut App, a: Ask) {
    match a {
        Ask::Commit => commit(app),
        Ask::Try(key, was) => try_out(app, key, was),
        Ask::Keep => {
            app.st.displays.trial = None;
            settled();
            app.dirty_all();
        }
        Ask::Back => back(app),
        Ask::Light(name, to) => ddc::set(app, &name, to),
        Ask::Level(name) => level::open(app, &name),
        Ask::Leveled => level::done(app),
        Ask::Arrange => open(app),
    }
}

/// --shot and the tests: a laptop with a monitor beside it.
pub fn demo(st: &mut State) {
    let modes = |l: &[(i32, i32, f32)]| l.iter().map(|&(w, h, hz)| Mode { w, h, hz }).collect::<Vec<_>>();
    let d = &mut st.displays;
    d.laptop = Some(Screen { name: "eDP-1".into(), key: "l".into(), label: "Laptop".into(), mode: Mode { w: 1920, h: 1080, hz: 60.0 }, scale: 1.0, on: true, mm: (310, 170), ..Default::default() });
    let all = modes(&[(2560, 1440, 144.0), (2560, 1440, 59.95), (1920, 1080, 120.0), (1920, 1080, 60.0), (1280, 720, 60.0)]);
    d.others = vec![Screen { name: "HDMI-A-1".into(), key: "Dell Inc. DELL U2724D 1".into(), label: "DELL U2724D".into(), mode: all[1], modes: all, scale: 1.0, x: 1920, y: -180, on: true, mm: (597, 336), ..Default::default() }];
    d.light.insert("HDMI-A-1".into(), 0.6);
    d.met = Some(vec![]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_chosen_is_read_as_it_was_written() {
        let mut all = BTreeMap::new();
        all.insert("Dell Inc. DELL U2724D 1".to_string(), Plan { how: How::Extend, mode: Some(Mode { w: 2560, h: 1440, hz: 59.95 }), scale: Some(1.25), at: Some((-2048, 100)) });
        all.insert("LG TV".to_string(), Plan { how: How::Mirror, ..Default::default() });
        let text = write_plans(&all);
        assert_eq!(text.lines().next().unwrap(), "Dell Inc. DELL U2724D 1\textend\t2560x1440@59.95\t1.25\t-2048\t100");
        assert_eq!(read_plans(&text), all);
        assert!(read_plans("nonsense\n\t\t\t\t\t\nx\tupside\t\t\t\t\n").is_empty());
    }

    #[test]
    fn monitors_go_by_what_they_are_called() {
        for (make, model, is) in [
            ("Dell Inc.", "DELL U2724D", "DELL U2724D"),
            ("LG Electronics", "LG TV", "LG TV"),
            ("Samsung Electric Company", "SyncMaster", "Samsung SyncMaster"),
            ("Goldstar", "0x5B09", "Goldstar (HDMI-A-1)"),
            ("", "", "Monitor"),
        ] {
            assert_eq!(called(make, model, "HDMI-A-1"), is);
        }
    }

    #[test]
    fn hyprlands_list_is_understood() {
        let (l, o) = parse(r#"[{"name":"eDP-1","description":"AU Optronics 0x1","make":"AU","model":"0x1","width":1920,"height":1080,"refreshRate":60.0,"x":0,"y":0,"scale":1.0,"disabled":false,"mirrorOf":"none","availableModes":["1920x1080@60.02Hz"]},
            {"name":"HDMI-A-1","description":"LG TV 7","make":"LG Electronics","model":"LG TV","width":3840,"height":2160,"refreshRate":30.0,"x":1920,"y":0,"scale":1.0,"disabled":true,"mirrorOf":"0","availableModes":["3840x2160@30.00Hz","1920x1080@60.00Hz","1920x1080@59.94Hz","1920x1080@120.00Hz"]},
            {"name":"FALLBACK","availableModes":[]}]"#);
        let (l, tv) = (l.unwrap(), &o[0]);
        assert!(o.len() == 1 && l.on && !l.mirror && !tv.on && tv.mirror);
        // (59.94 and 60 are one to anybody.)
        assert_eq!(tv.modes.iter().map(|m| (m.w, m.hz)).collect::<Vec<_>>(), [(3840, 30.0), (1920, 120.0), (1920, 60.0)]);
        // Not 4K at 30.
        assert_eq!(best(&tv.modes).unwrap(), Mode { w: 1920, h: 1080, hz: 120.0 });
        assert!(parse("").1.is_empty());
    }

    #[test]
    fn only_scales_with_whole_pixels_are_offered() {
        let of = |w, h| scales(Mode { w, h, hz: 60.0 });
        assert_eq!(of(1920, 1080), [1.0, 1.25, 1.5]);
        assert_eq!(of(2560, 1440), [1.0, 1.25, 1.6, 2.0]);
        assert_eq!(of(3840, 2160), [1.0, 1.25, 1.5, 2.0, 2.5, 3.0]);
        assert_eq!(of(1366, 768), [1.0]);
    }

    #[test]
    fn a_monitor_keeps_its_side_whatever_its_size() {
        let mut st = State::default();
        demo(&mut st);
        let d = &mut st.displays;
        let s = d.others[0].clone();
        assert_eq!(d.stands(&s), Rect { x: 1920, y: -180, w: 2560, h: 1440 });
        d.reshape(&s, None, Some(1.25));
        assert_eq!(d.stands(&s), Rect { x: 1920, y: -36, w: 2048, h: 1152 }, "still in the middle of that side");
        // To the left: it ends where the laptop begins.
        d.put(&s, Rect { x: -1800, y: 40, w: 2048, h: 1152 });
        assert_eq!(d.stands(&s).x, -2048);
        d.reshape(&s, None, Some(2.0));
        assert_eq!(d.stands(&s).x, -1280);
        // A size its scale does not go with takes the nearest that does.
        d.reshape(&s, Some(Mode { w: 1366, h: 768, hz: 60.0 }), None);
        assert_eq!(d.plan(&s).scale, Some(1.0));
    }
}
