use super::film::{FilmView, FH, FW};
use super::*;
use crate::gfx::Canvas;
use crate::shot::clip::{demo, Reeler};
use crate::shot::flicker::Guard;
use crate::state::State;
use crate::view::{Cx, View};
use std::time::Instant;

const W: i32 = FilmView::W;
const H: i32 = FilmView::H;

/// The strip as the shell draws it, a frame at a time.
struct Desk {
    st: State,
    text: crate::ui::text::Text,
    film: FilmView,
    pm: Canvas,
    now: Instant,
    ms: u64,
    r: Reeler,
    frames: u32,
}

impl Desk {
    fn new() -> Desk {
        Desk { st: State::demo(), text: Default::default(), film: FilmView::default(), pm: Canvas::Cpu(Pixmap::new(W as u32, H as u32).unwrap()), now: Instant::now(), ms: 0, r: Reeler::default(), frames: 0 }
    }
    fn frame(&mut self, word: &str) {
        self.now += Duration::from_micros(16_667);
        self.ms += 17;
        if !word.is_empty() {
            self.r.say(&mut self.st, word, self.ms);
        }
        let news = self.r.tick(&mut self.st, self.ms);
        if news || !word.is_empty() || self.film.animating(self.now) {
            let mut outs = vec![];
            let mut cx = Cx { st: &mut self.st, text: &mut self.text, out: &mut outs, now: self.now, screen_w: 1920.0, screen_h: 1080.0 };
            self.pm.clear();
            self.film.draw(&mut cx, &mut self.pm);
            self.frames += 1;
        }
    }
    fn rest(&mut self) -> u32 {
        let n = self.frames;
        (0..60).for_each(|_| self.frame(""));
        self.frames - n
    }
    fn px(&self) -> Vec<u8> {
        self.pm.pixmap().unwrap().data().to_vec()
    }
}

#[test]
fn goes_back_and_forth_and_never_round() {
    let (clips, frames) = demo();
    let mut r = Reel::default();
    assert!(!r.show(vec![], Default::default(), &[1]) && !r.show(clips[..1].to_vec(), Default::default(), &[1]));
    assert_eq!(r.phase, Phase::Off);
    assert!(r.show(clips.clone(), frames, &[1]));
    // The one before the newest.
    assert_eq!(r.in_gate(), Some("899"));
    r.step(-1);
    r.step(-1);
    assert_eq!((r.gate, r.bumps), (0, (1, -1)));
    (0..40).for_each(|_| r.step(1));
    assert_eq!((r.gate, r.bumps), (clips.len() - 1, (30, 1)));
    // Gone, it does not move any more; and it goes one way only.
    r.leave(Phase::Given);
    r.step(-1);
    r.leave(Phase::Left);
    assert_eq!((r.gate, r.phase), (clips.len() - 1, Phase::Given));
    // Taps that came before the history did count.
    assert!(r.show(clips.clone(), Default::default(), &[1; 3]) && r.gate == 3);
    assert!(r.show(clips[..2].to_vec(), Default::default(), &[1; 9]) && r.gate == 1);
    // And lead where they would have, had it been there.
    for taps in [vec![1, 1, 1, -1], vec![1, -1, -1, 1], vec![1, 1, -1, -1, -1], vec![1, -1]] {
        let mut late = Reel::default();
        assert!(late.show(clips[..2].to_vec(), Default::default(), &taps));
        assert!(r.show(clips[..2].to_vec(), Default::default(), &taps[..1]));
        taps[1..].iter().for_each(|by| r.step(*by));
        assert_eq!(late.gate, r.gate, "{taps:?}");
    }
}

#[test]
fn only_what_is_in_sight_is_read() {
    let (clips, _) = demo();
    assert_eq!(near(&clips, 1), ["899", "898", "900", "897", "896"]);
    assert_eq!(near(&clips, 5).len(), 7);
    assert_eq!(near(&clips, 5)[0], "895");
    let mut d = Desk::new();
    d.frame("older");
    for _ in 0..8 {
        d.frame("older");
        assert!(d.st.reel.frames.len() <= 7);
    }
    d.st.reel.clear();
    assert!(d.st.reel.frames.is_empty() && d.st.reel.clips.is_empty());
}

#[test]
fn terminals_get_their_own_chord() {
    for c in ["com.mitchellh.ghostty", "kitty", "foot", "footclient", "Alacritty", "org.wezfurlong.wezterm", "org.gnome.Terminal", "gnome-terminal-server", "org.gnome.Console", "org.kde.konsole", "st"] {
        assert_eq!(chord(c), "CTRL SHIFT", "{c}");
    }
    for c in ["firefox", "helium", "code", "org.gnome.Nautilus", "football-manager", "steam", "", "obsidian"] {
        assert_eq!(chord(c), "CTRL", "{c}");
    }
}

/// Asked for once more after its bytes were told, a clip is read once more;
/// asked for while they are read, it is not.
#[test]
fn a_clip_let_go_of_is_read_again() {
    use super::load::Loader;
    let ids = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let l = Loader::idle();
    l.want(ids(&["a", "b"]));
    assert_eq!(l.next().as_deref(), Some("a"));
    l.want(ids(&["a", "b"]));
    l.told();
    assert_eq!(l.next().as_deref(), Some("b"));
    l.told();
    l.want(ids(&["b"]));
    assert_eq!(l.next().as_deref(), Some("b"));
}

#[test]
fn reads_the_window() {
    let w = serde_json::json!({"address": "0x55d1c0", "class": "kitty", "at": [100, 36], "size": [800, 600]});
    assert_eq!(parse(&w), Some(Target { address: "0x55d1c0".into(), class: "kitty".into(), middle: (500.0, 336.0) }));
    // No window, or what is no address: it goes into an expression.
    for a in [serde_json::json!({}), serde_json::json!({"address": ""}), serde_json::json!({"address": "0x"}), serde_json::json!({"address": "0x1\" })--"})] {
        assert_eq!(parse(&a), None);
    }
}

#[test]
fn text_is_text_and_pictures_are_pictures() {
    use super::load::kind;
    let png = Pixmap::new(3, 3).unwrap().encode_png().unwrap();
    assert_eq!(kind(&png), Some("image/png"));
    // A bitmap by its first two letters.
    assert_eq!(kind(b"BMW and others"), None);
    assert_eq!(kind("Übermäßig".as_bytes()), None);
    assert_eq!(kind(&[0xff, 0xfe, 0x00, 0x41]), None);
}

#[test]
fn comes_goes_and_rests() {
    let mut d = Desk::new();
    d.frame("older");
    let came = d.rest();
    assert!((8..=11).contains(&came), "{came} frames to come");
    assert_eq!(d.rest(), 0, "nothing is drawn while it stands");
    let still = d.px();
    d.frame("older");
    let moved = d.rest();
    assert!((6..=9).contains(&moved), "{moved} frames for a tap");
    d.frame("newer");
    d.rest();
    assert!(d.px() == still, "there and back is the same picture");
    // Pasted or not: nothing left after its time.
    for (word, most) in [("off", 7), ("paste", 10), ("kept", 17)] {
        let mut d = Desk::new();
        d.frame("older");
        d.rest();
        d.frame(word);
        assert!(!d.film.done());
        let went = d.rest();
        assert!(went <= most && d.film.done(), "{word}: {went}");
        assert!(d.px().iter().all(|v| *v == 0));
    }
}

/// However fast the taps: the film never turns back while they go one way,
/// and is where the last one sends it 120 ms after it.
#[test]
fn fast_taps_never_queue() {
    let mut d = Desk::new();
    d.frame("older");
    let mut was = d.film.at(d.now);
    for k in 0..24 {
        d.frame(if k % 2 == 0 && k < 18 { "older" } else { "" });
        let at = d.film.at(d.now);
        assert!(at >= was, "{was} then {at}");
        was = at;
    }
    (0..3).for_each(|_| d.frame(""));
    assert_eq!(d.film.at(d.now), d.st.reel.gate as f32);
    assert_eq!(d.st.reel.gate, 10);
}

/// The clips to come are read by where the taps lead. The film is still
/// behind then, and keeps what it shows until that is out of sight.
#[test]
fn what_is_in_sight_keeps_its_picture() {
    let mut d = Desk::new();
    for word in ["older", "newer"] {
        for k in 0..14 {
            d.frame(if k < 8 { word } else { "" });
            assert!(d.film.whole(&d.st.reel, d.now), "{word}, frame {k}");
        }
        d.rest();
    }
}

/// The grains stay on the surface wherever the window is.
#[test]
fn grains_stay_on_the_surface() {
    for toward in [(0.0, -1.0), (-900.0, -80.0), (900.0, -400.0), (0.0, 0.0), (3000.0, 200.0)] {
        let mut d = Desk::new();
        d.frame("older");
        d.rest();
        d.st.reel.toward = toward;
        d.frame("paste");
        let g = d.film.ends();
        assert_eq!(g.len(), 40);
        assert!(g.iter().all(|(x, y)| (2.0..W as f32 - 2.0).contains(x) && (2.0..H as f32 - 2.0).contains(y)), "{toward:?}: {g:?}");
    }
    assert!(FW > 0 && FH > 0);
}

/// Any words at any moment, and clips that are read early, late or never.
#[test]
fn nothing_flickers() {
    for mut g in Guard::each() {
        for slow in [0, 40, 400] {
            let mut d = Desk::new();
            d.r.slow = slow;
            let mut wait = 0;
            for _ in 0..260 {
                let word = if wait == 0 {
                    wait = if g.dice(6) == 0 { 30 } else { g.dice(9) };
                    ["older", "older", "older", "newer", "newer", "off", "paste", "kept"][g.dice(8) as usize]
                } else {
                    wait -= 1;
                    ""
                };
                d.frame(word);
                g.look(&d.pm, "clip", &d.film, &[], !word.is_empty());
            }
        }
    }
}

#[test]
fn lines_are_broken_between_words() {
    let b = |s: &str, n| super::film::broken(s, n);
    assert_eq!(b("correct horse battery", 14), ["correct horse", "battery"]);
    assert_eq!(b("correct horse battery", 13), ["correct horse", "battery"]);
    assert_eq!(b("correct horse battery", 12), ["correct", "horse", "battery"]);
    // Two cells for what is wide, and no space is carried over.
    assert_eq!(b("a 😀  b", 4), ["a 😀", "b"]);
    // An indent stays, and so does a word that has no room anywhere.
    assert_eq!(b("  let x = 1;", 20), ["  let x = 1;"]);
    assert_eq!(b("see https://wayland.app/protocols", 10), ["see", "https://wayland.app/protocols"]);
    assert_eq!(b("", 10), [""]);
    assert_eq!(b("   ", 10), ["   "]);
}
