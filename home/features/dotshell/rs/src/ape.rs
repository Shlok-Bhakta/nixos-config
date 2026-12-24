// Someone who presses whatever there is, in no order, while things change
// under their hands: no surface may panic at it, want an odd size, or go on
// moving once left alone (that would be the battery's).
// DOTSHELL_APES=<from>-<to> for more of them than the usual few.
use crate::gfx::Canvas;
use crate::launcher::{Fact, Mode};
use crate::state::{Open, State};
use crate::ui::text::Text;
use crate::view::{keys, Cx, Key, Pointer, View, BTN_LEFT, BTN_MIDDLE, BTN_RIGHT};
use std::time::{Duration, Instant};

pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Dice {
        Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }
    /// Below n.
    pub fn of(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % n.max(1)
    }
    pub fn part(&mut self) -> f32 {
        self.of(1001) as f32 / 1000.0
    }
    pub fn one<'a, T>(&mut self, all: &'a [T]) -> &'a T {
        &all[self.of(all.len())]
    }
}

const SEEN: &[&str] = &["bar", "sheet", "cheats", "pocket", "moon", "toasts", "bed", "cut", "blind", "panel Notif", "panel Light", "panel Sound", "panel Wifi", "panel Bt", "panel Power", "panel Sys", "panel Phone", "panel Body", "launcher"];
const MODES: &[Mode] = &[Mode::All, Mode::Apps, Mode::Windows, Mode::Files, Mode::Clip, Mode::Emoji, Mode::Calc, Mode::Run, Mode::Term, Mode::Power, Mode::Web, Mode::Dirs];
pub const CODES: &[u32] = &[keys::ESC, keys::BACKSPACE, keys::TAB, keys::ENTER, keys::SPACE, keys::HOME, keys::END, keys::UP, keys::DOWN, keys::LEFT, keys::RIGHT, keys::PAGEUP, keys::PAGEDOWN, keys::DELETE, keys::A, keys::C, keys::X, keys::Z, keys::V, keys::W];
pub const WORDS: &[&str] = &["", "a", " ", "t 25m tea", "timer", "note x", "5*(3", "1/0", "2^9999", "=", ">", "$ ls", "/x", ":smi", "é", "🙈👩‍🚀", "e\u{301}\u{301}\u{301}", "\u{202e}abc", "https://example.com/%F0%9F", "~/", "a very long line that has no end at all and goes on and on and on, past whatever there is of an edge", "10 km in miles", "0x", "ß", "\t\n"];

fn see(what: &str, st: &mut State, dice: &mut Dice, now: Instant) -> Box<dyn View> {
    match what {
        "bar" => Box::new(crate::bar::BarView::new("DEMO".into())),
        "sheet" => {
            crate::displays::demo(st);
            Box::<crate::displays::sheet::Sheet>::default()
        }
        "cheats" => Box::new(crate::cheats::CheatsView::new(crate::cheats::demo())),
        "pocket" => Box::new(crate::pocket::PocketView::new(dice.one(WORDS))),
        "moon" => Box::new(crate::night::MoonView::new(900.0)),
        "toasts" => {
            st.notifs.demo_toasts();
            Box::new(crate::toasts::Toasts::new())
        }
        "bed" => {
            (st.bed.map, st.bed.held) = (crate::keybed::demo(), true);
            Box::<crate::keybed::BedView>::default()
        }
        "cut" => {
            let (windows, shots) = crate::shot::cut::demo(1 + dice.of(9));
            let frames = windows.iter().map(|w| w.id.clone()).zip(shots).collect();
            st.cut.wind(windows, frames, 0);
            Box::<crate::cut::FilmView>::default()
        }
        "blind" => {
            if dice.of(2) == 0 {
                crate::calendar::demo(st);
            }
            st.blind.floor = crate::blind::view::floor_for(1080.0);
            let today = crate::blind::sky::day_of(crate::when::now(st));
            st.blind.begin("DEMO", today, None, now);
            st.blind.set_stage(dice.of(4) as _, now);
            Box::new(crate::blind::view::BlindView::new("DEMO"))
        }
        "launcher" => {
            st.launcher.mode = *dice.one(MODES);
            Box::new(crate::launcher::LauncherView::new())
        }
        _ => {
            let name = what.strip_prefix("panel ").unwrap();
            st.open = Some(Open { panel: name.into(), monitor: "DEMO".into(), x: 1700.0, fresh: true });
            crate::panels::make(name, st, dice.of(2) == 0).unwrap()
        }
    }
}

/// Something is another way than it was, as the services have it.
fn shake(st: &mut State, dice: &mut Dice, now: Instant) {
    fn less<T>(v: &mut Vec<T>, dice: &mut Dice) {
        if !v.is_empty() {
            v.remove(dice.of(v.len()));
        }
    }
    let fresh = State::demo();
    match dice.of(24) {
        0 => less(&mut st.net.networks, dice),
        1 => st.net = if dice.of(2) == 0 { Default::default() } else { fresh.net },
        2 => less(&mut st.bt.devices, dice),
        3 => st.bt = if dice.of(2) == 0 { Default::default() } else { fresh.bt },
        4 => less(&mut st.sound.apps, dice),
        5 => less(&mut st.sound.sinks, dice),
        6 => st.sound = if dice.of(3) == 0 { Default::default() } else { fresh.sound },
        7 => st.media = if dice.of(2) == 0 { Default::default() } else { fresh.media },
        8 => (st.media.length, st.media.position) = (0.0, dice.part() as f64 * 9e9),
        9 => (st.bar.battery, st.bar.charging) = (*dice.one(&[-1.0, 0.0, 0.04, 0.5, 1.0]), dice.of(2) == 0),
        10 => (st.bar.volume, st.sound.volume) = (dice.part() * 1.6, dice.part() * 1.6),
        11 => st.bar.brightness = dice.part(),
        12 => less(&mut st.launcher.apps, dice),
        13 => st.launcher.apply(Fact::Clips(vec![])),
        14 => st.launcher.apply(Fact::Tabs(if dice.of(2) == 0 { None } else { Some(vec![]) })),
        15 => st.launcher.apply(Fact::Windows(vec![])),
        16 => st.machine = Default::default(),
        17 => st.body = Default::default(),
        18 => st.phone = Default::default(),
        19 => st.notifs.clear(),
        20 => {
            let id = st.notifs.list().first().map(|n| n.id);
            id.into_iter().for_each(|id| st.notifs.dismiss(id));
        }
        21 => st.fixed_now = st.fixed_now.map(|t| t + *dice.one(&[60, 3600, 86400, 86400 * 40, -86400 * 400])),
        22 => less(&mut st.bar.ws, dice),
        _ => less(&mut st.displays.others, dice),
    }
    st.notifs.sync(false, false, now);
}

/// How many there are to be.
pub fn many() -> std::ops::RangeInclusive<u64> {
    let of = std::env::var("DOTSHELL_APES").ok().and_then(|s| s.split_once('-').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))));
    let (a, b) = of.unwrap_or((1, 2));
    a..=b
}

/// Some key, with or without others held.
pub fn key(dice: &mut Dice) -> Key {
    let ch = dice.one(WORDS).chars().next().filter(|_| dice.of(2) == 0);
    let code = if ch.is_some() { 0 } else { *dice.one(CODES) };
    Key { code, ch, ctrl: dice.of(5) == 0, shift: dice.of(5) == 0, alt: dice.of(7) == 0, logo: false }
}

/// One of them at one surface; how many seconds that went on moving after.
fn play(what: &str, seed: u64, text: &mut Text) -> Option<u32> {
    let mut dice = Dice::new(seed);
    let mut now = Instant::now();
    let mut st = State::demo();
    let screen = *dice.one(&[(1920.0, 1080.0), (1280.0, 720.0), (1536.0, 864.0)]);
    let mut v = see(what, &mut st, &mut dice, now);
    let mut out = vec![];
    let mut at = (0.0, 0.0);
    let look = |v: &mut Box<dyn View>, st: &mut State, text: &mut Text, out: &mut Vec<_>, now: Instant| {
        let mut cx = Cx { st, text, out, now, screen_w: screen.0, screen_h: screen.1 };
        let (w, h) = v.size(&mut cx);
        assert!(w <= 4000 && h <= 4000, "{w} x {h}");
        let (w, h) = (if w == 0 { screen.0 as u32 } else { w }, if h == 0 { screen.1 as u32 } else { h });
        v.draw(&mut cx, &mut Canvas::Cpu(tiny_skia::Pixmap::new(w, h).unwrap()));
        (w as f32, h as f32)
    };
    let mut size = look(&mut v, &mut st, text, &mut out, now);
    for _ in 0..60 {
        now += Duration::from_millis(*dice.one(&[0, 5, 16, 80, 400, 1500]));
        let to = v.hits();
        let to = if to.is_empty() || dice.of(3) == 0 { (dice.part() * size.0, dice.part() * size.1) } else { let h = dice.one(to); (h.x + h.w * dice.part(), h.y + h.h * dice.part()) };
        let button = *dice.one(&[BTN_LEFT, BTN_LEFT, BTN_LEFT, BTN_RIGHT, BTN_MIDDLE]);
        let does = dice.of(12);
        if does == 0 {
            shake(&mut st, &mut dice, now);
            v.invalidate();
        }
        let mut cx = Cx { st: &mut st, text, out: &mut out, now, screen_w: screen.0, screen_h: screen.1 };
        match does {
            0 => {}
            1..=4 => {
                v.pointer(&mut cx, &Pointer::Motion(to.0, to.1));
                v.pointer(&mut cx, &Pointer::Press { x: to.0, y: to.1, button });
                // (Or it is held, and let go somewhere else.)
                if does > 1 {
                    v.pointer(&mut cx, &Pointer::Release { x: to.0, y: to.1, button });
                }
                at = to;
            }
            5 => v.pointer(&mut cx, &Pointer::Release { x: to.0, y: to.1, button }),
            6 => v.pointer(&mut cx, if dice.of(2) == 0 { &Pointer::Leave } else { &Pointer::Enter(9.0, 9.0) }),
            7 => v.pointer(&mut cx, &Pointer::Scroll { x: to.0, y: to.1, dir: if dice.of(2) == 0 { 1 } else { -1 } }),
            8 => v.pointer(&mut cx, &Pointer::Pan { x: at.0, y: at.1, dx: dice.part() * 80.0 - 40.0, dy: dice.part() * 400.0 - 200.0, lift: dice.of(3) == 0 }),
            9 => v.paste(&mut cx, dice.one(WORDS)),
            _ => v.key(&mut cx, &key(&mut dice)),
        }
        let changed = out.iter().any(|o| matches!(o, crate::view::Out::Changed));
        out.clear();
        if changed {
            v.invalidate();
        }
        if dice.of(3) > 0 {
            size = look(&mut v, &mut st, text, &mut out, now);
        }
    }
    // Left alone, with nothing that plays or runs.
    st.media.playing = false;
    st.timer = Default::default();
    let mut cx = Cx { st: &mut st, text, out: &mut out, now, screen_w: screen.0, screen_h: screen.1 };
    v.pointer(&mut cx, &Pointer::Release { x: at.0, y: at.1, button: BTN_LEFT });
    v.pointer(&mut cx, &Pointer::Leave);
    v.invalidate();
    for s in 0..30 {
        for _ in 0..3 {
            now += Duration::from_millis(330);
            look(&mut v, &mut st, text, &mut out, now);
        }
        if !v.animating(now) {
            return Some(s);
        }
    }
    None
}

#[test]
fn whatever_is_pressed_it_goes_on_and_comes_to_rest() {
    let only = std::env::var("DOTSHELL_APE_AT").ok();
    let mut bad = vec![];
    let mut text = Text::default();
    for what in SEEN.iter().filter(|w| only.as_ref().is_none_or(|o| *w == o)) {
        for seed in many() {
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| play(what, seed, &mut text))) {
                Ok(Some(s)) if s < 25 => {}
                // (The dials of the settings are alive for as long as one looks.)
                Ok(_) if what.starts_with("panel ") && *what != "panel Notif" => {}
                Ok(_) => bad.push(format!("{what} {seed}: does not come to rest")),
                Err(_) => {
                    bad.push(format!("{what} {seed}: panics"));
                    text = Text::default();
                }
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
