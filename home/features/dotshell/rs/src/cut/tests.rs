use super::*;
use crate::gfx::Canvas;
use crate::shot::cut::{demo, Cutter};
use crate::shot::flicker::Guard;
use crate::state::State;
use crate::view::{Cx, View};
use smithay_client_toolkit::reexports::client::protocol::wl_shm::Format as F;
use std::time::Instant;

const W: i32 = FilmView::W;
const H: i32 = FilmView::H;

/// The film as the shell draws it, a frame at a time.
struct Desk {
    st: State,
    text: crate::ui::text::Text,
    film: FilmView,
    pm: Canvas,
    now: Instant,
    ms: u64,
    c: Cutter,
    frames: u32,
}

impl Desk {
    fn new(n: usize) -> Desk {
        Desk { st: State::demo(), text: Default::default(), film: FilmView::default(), pm: Canvas::Cpu(Pixmap::new(W as u32, H as u32).unwrap()), now: Instant::now(), ms: 0, c: Cutter::new(n), frames: 0 }
    }
    fn frame(&mut self, word: &str) {
        self.now += Duration::from_micros(16_667);
        self.ms += 17;
        if !word.is_empty() {
            self.c.say(&mut self.st, word, self.ms);
        }
        let news = self.c.tick(&mut self.st, self.ms);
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
    fn at(&self, id: &str) -> Option<i32> {
        self.film.seen_at(&self.st.cut, id, self.now)
    }
}

/// The pixels of a window's frame are those of that window: what is seen in
/// the gate is what is said to be there.
fn seen_in_gate(d: &Desk) -> Option<String> {
    let (windows, _) = demo(8);
    let mut other = Desk::new(8);
    let mut best = None;
    for (g, w) in windows.iter().enumerate() {
        other.st.cut.clear();
        other.c.slow = 0;
        other.frame("older");
        other.st.cut.gate = g;
        other.st.cut.frames = d.st.cut.frames.clone();
        other.frame("");
        other.rest();
        let (a, b) = (d.pm.pixmap().unwrap(), other.pm.pixmap().unwrap());
        let mid = |p: &Pixmap| -> Vec<u8> { (110..268).step_by(3).flat_map(|y| ((W - FW) / 2 + 2..(W + FW) / 2 - 2).step_by(3).flat_map(move |x| { let c = p.pixel(x as u32, y).unwrap(); [c.red(), c.green(), c.blue()] })).collect() };
        if mid(a) == mid(b) {
            assert!(best.is_none(), "two windows look alike");
            best = Some(w.id.clone());
        }
    }
    best
}

#[test]
fn the_gate_shows_the_window_it_says() {
    let mut d = Desk::new(8);
    let mut seen = std::collections::HashSet::new();
    let words = ["older", "older", "older", "newer", "older", "older", "newer", "newer", "older"];
    for word in words {
        d.frame(word);
        d.rest();
        assert_eq!(seen_in_gate(&d).as_deref(), d.st.cut.in_gate());
        seen.insert(d.st.cut.in_gate().unwrap().to_string());
    }
    assert!(seen.len() >= 4);
}

#[test]
fn comes_goes_and_rests() {
    let mut d = Desk::new(8);
    d.c.slow = 10;
    d.frame("older");
    let came = d.rest();
    assert!((8..=16).contains(&came), "{came} frames to come");
    assert_eq!(d.rest(), 0, "nothing is drawn while it stands");
    let still = d.px();
    d.frame("older");
    let moved = d.rest();
    assert!((6..=14).contains(&moved), "{moved} frames for a tap");
    d.frame("newer");
    d.rest();
    assert!(d.px() == still, "there and back is the same picture");
    // Gone to or not: nothing left after its time, which is 150 ms.
    for (word, most) in [("off", 7), ("land", 9)] {
        let mut d = Desk::new(8);
        d.frame("older");
        d.rest();
        d.frame(word);
        assert!(!d.film.done());
        let went = d.rest();
        assert!(went <= most && d.film.done(), "{word}: {went}");
        assert!(d.px().iter().all(|v| *v == 0));
    }
}

/// A window closes. What is in the gate stays where it is, to the pixel, and
/// everything else goes one way to its new place.
#[test]
fn a_closed_window_is_cut_out() {
    for (word, stays) in [("close-newer", true), ("close-older", true), ("close", false)] {
        let mut d = Desk::new(8);
        d.frame("older");
        d.frame("older");
        d.frame("older");
        d.rest();
        let gate = d.st.cut.in_gate().unwrap().to_string();
        let was: Vec<_> = d.st.cut.clips.iter().map(|w| (w.id.clone(), d.at(&w.id))).collect();
        d.frame(word);
        let mut last: Vec<_> = was.iter().map(|(id, _)| d.at(id)).collect();
        let first = last.clone();
        for ((id, a), b) in was.iter().zip(&first) {
            if let (Some(a), Some(b)) = (a, b) {
                assert!((a - b).abs() < 60, "{word}: {id} leaps from {a} to {b}");
            }
        }
        if stays {
            assert_eq!(d.st.cut.in_gate(), Some(&gate[..]));
        } else {
            assert_ne!(d.st.cut.in_gate(), Some(&gate[..]));
        }
        for _ in 0..14 {
            d.frame("");
            if stays {
                assert_eq!(d.at(&gate), Some((W - FW) / 2), "{word}");
            }
            let at: Vec<_> = was.iter().map(|(id, _)| d.at(id)).collect();
            for (a, b) in last.iter().zip(&at).filter_map(|(a, b)| Some((a.as_ref()?, b.as_ref()?))) {
                assert!(if word == "close-newer" { b <= a } else { b >= a }, "{word}: {a} then {b}");
            }
            last = at;
        }
        // And it looks as if it had never been there.
        d.rest();
        assert_eq!(d.at(d.st.cut.in_gate().unwrap()), Some((W - FW) / 2));
        let mut fresh = Desk::new(8);
        fresh.c.slow = 0;
        fresh.frame("older");
        (fresh.st.cut.clips, fresh.st.cut.gate, fresh.st.cut.frames) = (d.st.cut.clips.clone(), d.st.cut.gate, d.st.cut.frames.clone());
        fresh.frame("");
        fresh.rest();
        assert!(d.px() == fresh.px(), "{word}: not the film without it");
    }
}

#[test]
fn the_last_of_the_film_closes_in_the_gate() {
    let mut d = Desk::new(3);
    d.frame("older");
    d.frame("older");
    d.rest();
    let next = d.st.cut.clips[1].id.clone();
    d.frame("close");
    d.rest();
    assert_eq!((d.st.cut.in_gate(), d.at(&next)), (Some(&next[..]), Some((W - FW) / 2)));
}

/// Many windows close at once, whichever: nothing panics, and the film ends
/// up whole.
#[test]
fn windows_close_in_any_order() {
    for seed in 0..40u32 {
        let mut d = Desk::new(12);
        d.frame("older");
        for k in 0..60u32 {
            let n = crate::launcher::apps::hash(&format!("{seed}/{k}")) >> 5;
            d.frame(["close", "close-newer", "close-older", "older", "newer", "", "", "", ""][n as usize % 9]);
            assert!(d.st.cut.in_gate().is_some());
        }
        d.rest();
        assert!(d.film.whole(&d.st.cut, d.now));
        assert_eq!(d.at(d.st.cut.in_gate().unwrap()), Some((W - FW) / 2));
    }
}

#[test]
fn a_picture_is_taken_once() {
    let mut d = Desk::new(8);
    d.frame("older");
    d.rest();
    // The gate and three to each side, as far as there are any.
    assert_eq!(d.st.cut.frames.len(), 5);
    d.frame("older");
    d.rest();
    d.frame("newer");
    d.rest();
    assert_eq!(d.st.cut.frames.len(), 6);
    d.st.cut.clear();
    assert!(d.st.cut.frames.is_empty() && d.st.cut.clips.is_empty());
}

/// Any words at any moment, windows that close, and pictures that come
/// early, late or never.
#[test]
fn nothing_flickers() {
    for mut g in Guard::each() {
        for slow in [0, 15, 60, 400] {
            let mut d = Desk::new(8);
            d.c.slow = slow;
            let mut wait = 0;
            for _ in 0..260 {
                let word = if wait == 0 {
                    wait = if g.dice(6) == 0 { 30 } else { g.dice(9) };
                    ["older", "older", "older", "newer", "newer", "off", "land", "close", "close-newer", "close-older"][g.dice(10) as usize]
                } else {
                    wait -= 1;
                    ""
                };
                d.frame(word);
                g.look(&d.pm, "cut", &d.film, &[], !word.is_empty());
            }
        }
    }
}

#[test]
fn reads_the_windows_it_is_told() {
    let w = |id: &str, space: serde_json::Value, full: i32| serde_json::json!({"stableId": id, "address": format!("0x{}", &id[7..]), "class": "kitty", "title": "secret", "at": [100, 36], "size": [800, 600], "workspace": space, "fullscreen": full});
    let all = serde_json::json!([w("18000001", serde_json::json!({"id": 3, "name": "3"}), 0), w("18000002", serde_json::json!({"id": 13, "name": "C"}), 2), w("18000003", serde_json::json!({"id": -99, "name": "special:magic"}), 1)]);
    let ids = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    // In the order told, not the one they are listed in; and none that is
    // not there.
    // The second's command failed; that of another on its workspace did not.
    let (now, mut pilot) = (Instant::now(), crate::pilot::Pilot::default());
    for (shell, code) in [(2, 1), (4, 0)] {
        pilot.demo(shell, 13, 90, now);
        pilot.demo_end(shell, code, &[3], now);
    }
    pilot.demo(1, 3, 90, now);
    let got = read(&all, &ids(&["18000003", "18000001", "1800000f", "18000002"]), &pilot);
    assert_eq!(got.iter().map(|w| w.light).collect::<Vec<_>>(), [None, None, Some(Light::Failed)]);
    assert_eq!(pilot.light("4"), Some(Light::Done));
    assert_eq!(got.iter().map(|w| (w.id.as_str(), w.key, w.full)).collect::<Vec<_>>(), [("18000003", None, false), ("18000001", Some('3'), false), ("18000002", Some('C'), true)]);
    assert_eq!(got[1].middle, (500.0, 336.0));
    assert!(read(&serde_json::json!({}), &ids(&["1"]), &pilot).is_empty());
}

#[test]
fn pictures_are_whole_and_keep_their_shape() {
    let px = |w: usize, h: usize, p: [u8; 4]| p.repeat(w * h);
    let size = |w, h| small(&px(w, h, [1, 2, 3, 255]), F::Xrgb8888, (w, h), (256, 160)).map(|p| (p.width(), p.height()));
    assert_eq!(size(1920, 1200), Some((256, 160)));
    assert_eq!(size(960, 1160), Some((132, 160)));
    assert_eq!(size(1910, 300), Some((256, 40)));
    // Not blown up, and never nothing.
    assert_eq!(size(40, 30), Some((40, 30)));
    assert_eq!(size(3000, 2), Some((256, 1)));
    assert_eq!(size(0, 20), None);
    // Fewer bytes than it takes.
    assert!(small(&[0; 40], F::Xrgb8888, (4, 4), (256, 160)).is_none());
}

#[test]
fn colours_come_out_as_they_are() {
    let one = |f, p: [u8; 4]| small(&p.repeat(64 * 64), f, (64, 64), (16, 16)).map(|m| { let c = m.pixel(7, 7).unwrap(); [c.red(), c.green(), c.blue(), c.alpha()] });
    assert_eq!(one(F::Argb8888, [10, 20, 30, 255]), Some([30, 20, 10, 255]));
    assert_eq!(one(F::Xrgb8888, [10, 20, 30, 0]), Some([30, 20, 10, 255]));
    assert_eq!(one(F::Abgr8888, [10, 20, 30, 128]), Some([10, 20, 30, 128]));
    assert_eq!(one(F::Xbgr8888, [10, 20, 30, 9]), Some([10, 20, 30, 255]));
    let deep = |r: u32, g: u32, b: u32| (b << 20 | g << 10 | r).to_le_bytes();
    assert_eq!(one(F::Xbgr2101010, deep(1023, 0, 512)), Some([255, 0, 128, 255]));
    assert!(one(F::C8, [0; 4]).is_none());
    // The mean of what a pixel stands for, not one of them.
    let half: Vec<u8> = (0..64 * 64).flat_map(|i| if i % 2 == 0 { [0, 0, 0, 0] } else { [200, 100, 50, 0] }).collect();
    let m = small(&half, F::Xrgb8888, (64, 64), (16, 16)).unwrap();
    assert_eq!(m.pixel(3, 3).map(|c| (c.red(), c.green(), c.blue())), Some((25, 50, 100)));
}

/// The window one came from is the newest there is: it goes from beside the
/// gate, and never over it.
#[test]
fn the_newest_closes_beside_the_gate() {
    let mut d = Desk::new(8);
    d.frame("older");
    d.rest();
    let gate = |d: &Desk| -> Vec<u8> { (108..268).flat_map(|y| { let at = ((y * W + (W - FW) / 2) * 4) as usize; d.pm.pixmap().unwrap().data()[at..at + FW as usize * 4].to_vec() }).collect() };
    let was = gate(&d);
    for k in 0..14 {
        d.frame(if k == 0 { "close-newer" } else { "" });
        assert!(gate(&d) == was, "frame {k}: something is over the gate");
    }
}

/// As a picture comes in over the icon, what is on both of them (the key)
/// goes from the one light to the other, and nowhere past either.
#[test]
fn the_key_does_not_flash_as_the_picture_comes() {
    let mut d = Desk::new(8);
    d.c.slow = 400;
    d.frame("older");
    (0..20).for_each(|_| d.frame(""));
    // The brightest there is in the corner of each frame.
    let keys = |d: &Desk| -> Vec<u8> {
        let p = d.pm.pixmap().unwrap();
        let of = |x0: i32| (230..266).flat_map(|y| (x0..x0 + 30).map(move |x| (x, y))).filter_map(|(x, y)| p.pixel(x as u32, y)).map(|c| c.green()).max().unwrap();
        (0..4).map(|n| of(n * (FW + 8) + 4)).collect()
    };
    let mut all = vec![keys(&d)];
    for _ in 0..160 {
        d.frame("");
        all.push(keys(&d));
    }
    for n in 0..4 {
        let (a, b) = (all[0][n], all[all.len() - 1][n]);
        for (k, one) in all.iter().enumerate() {
            assert!((a.min(b).saturating_sub(3)..=a.max(b).saturating_add(3)).contains(&one[n]), "frame {k}, key {n}: {} between {a} and {b}", one[n]);
        }
    }
}
