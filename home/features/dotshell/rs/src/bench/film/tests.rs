use super::pieces::*;
use super::reel::{parse, Reel};
use super::strip::{clock, Spot, Strip};
use super::*;
use crate::osd::paint::Masks;
use crate::take::child;
use std::process::{Command, Stdio};
use std::time::Duration;

struct Dice(u32);
impl Dice {
    fn roll(&mut self, n: u32) -> u32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 12) % n.max(1)
    }
}

/// Something one might do, and what it must not do to the pieces.
fn does(p: &mut Vec<Piece>, d: &mut Dice, long_: u32, id: u32) {
    let i = d.roll(p.len() as u32) as usize;
    match d.roll(8) {
        0 | 1 => drop(split(p, d.roll(long(p) + 9), id)),
        2 => drop(remove(p, i)),
        3 => shift(p, i, d.roll(p.len() as u32) as usize),
        4 => trim(p, i, false, d.roll(long_ + 40) as i64 - 20, long_),
        5 => trim(p, i, true, d.roll(long_ + 40) as i64 - 20, long_),
        6 => {
            (p[i].ins, p[i].outs) = (d.roll(40), d.roll(40));
            tidy(p);
        }
        _ => {
            p[i].over = d.roll(30);
            tidy(p);
        }
    }
}

#[test]
fn whatever_is_done_the_pieces_are_whole() {
    for seed in 0..400 {
        let mut d = Dice(seed);
        let mut p = vec![Piece::whole(0, 0, 200)];
        for id in 1..40 {
            does(&mut p, &mut d, 200, id);
            let s = starts(&p);
            assert!(!p.is_empty() && p[0].over == 0);
            for (i, q) in p.iter().enumerate() {
                assert!(q.a < q.b && q.b <= 200, "{p:?}");
                assert!(q.ins + q.outs < q.long().max(2) + 1 && (q.outs == 0 || q.outs < q.long()), "{q:?}");
                assert!(i == 0 || s[i] > s[i - 1], "they follow each other: {p:?}");
                // No more than two are to be seen at once.
                assert!(i + 1 >= p.len() || q.over + p[i + 1].over <= q.long(), "{p:?}");
            }
            assert!(p.iter().map(|q| q.id).collect::<std::collections::HashSet<_>>().len() == p.len());
            // Every moment has a picture, of the piece that is there.
            for n in 0..long(&p) {
                let l = look(&p, n).unwrap();
                let i = at(&p, n);
                assert!(s[i] <= n && n < s[i] + p[i].long());
                let own = p[i].a + n - s[i];
                assert_eq!(l.over.map_or(l.at, |o| o.0), (0, own));
                assert!((0.0..=1.0).contains(&l.light) && l.over.is_none_or(|o| (0.0..1.0).contains(&o.1)));
            }
        }
    }
}

/// Wherever it is split, in a fade, where two are over each other: not one
/// moment looks any different, and there are as many.
#[test]
fn a_split_is_not_to_be_seen() {
    let (mut done, mut not) = (0, 0);
    for seed in 0..150 {
        let mut d = Dice(seed * 17 + 9);
        let mut p = vec![Piece::whole(0, 0, 90)];
        for id in 1..14 {
            does(&mut p, &mut d, 90, id);
            let all: Vec<_> = (0..long(&p)).map(|n| look(&p, n)).collect();
            for n in 0..long(&p) {
                let mut q = p.clone();
                if !split(&mut q, n, 99) {
                    assert!(q == p);
                    not += 1;
                    continue;
                }
                done += 1;
                assert_eq!((0..long(&q)).map(|n| look(&q, n)).collect::<Vec<_>>(), all, "at {n} of {p:?}: {q:?}");
            }
        }
    }
    assert!(done > 10_000 && not > 1000, "{done} {not}");
}

/// Played from anywhere, it is what is there from then on: as dark within a
/// fade, as far over the other, and to its end.
#[test]
fn from_anywhere_on_it_is_the_same() {
    for seed in 0..150 {
        let mut d = Dice(seed * 31 + 3);
        let mut p = vec![Piece::whole(0, 0, 90)];
        for id in 1..14 {
            does(&mut p, &mut d, 90, id);
            for n in 0..long(&p) {
                let from = graph::begin(&p, n);
                let r = graph::rest(&p, from);
                assert!(from <= n && from + long(&r) == long(&p) && r[0].over == 0, "from {n} of {p:?}");
                assert!(r.iter().all(|q| q.ins <= q.long() && (q.outs == 0 || q.ins + q.outs < q.long())), "from {n} of {p:?}: {r:?}");
                for k in n..long(&p).min(n + 60) {
                    assert_eq!(look(&r, k - from), look(&p, k), "{k}, from {n} of {p:?}");
                }
            }
        }
    }
}

#[test]
fn a_cut_takes_nothing_away_and_a_removal_only_what_it_says() {
    let mut p = vec![Piece::whole(0, 0, 100)];
    assert!(!split(&mut p, 0, 1) && !split(&mut p, 100, 1), "there is nothing to cut at the ends");
    assert!(split(&mut p, 40, 1) && split(&mut p, 70, 2) && !split(&mut p, 40, 3));
    assert_eq!((0..100).map(|n| look(&p, n).unwrap().at.1).collect::<Vec<_>>(), (0..100).collect::<Vec<_>>());
    assert!(remove(&mut p, 1));
    assert_eq!((0..long(&p)).map(|n| look(&p, n).unwrap().at.1).collect::<Vec<_>>(), (0..40).chain(70..100).collect::<Vec<_>>());
    shift(&mut p, 0, 1);
    assert_eq!((0..long(&p)).map(|n| look(&p, n).unwrap().at.1).collect::<Vec<_>>(), (70..100).chain(0..40).collect::<Vec<_>>());
    assert!(remove(&mut p, 0) && !remove(&mut p, 0), "the last one stays");
    // Pulled out again it has what it had.
    trim(&mut p, 0, true, 5000, 100);
    assert!(untouched(&p, 100));
    trim(&mut p, 0, true, -5, 100);
    assert_eq!(p[0].long(), 1);
}

#[test]
fn a_film_that_stood_still_has_a_picture_at_every_moment() {
    // Times in whole ms, one that is far from the next, B-pictures out of order.
    let said = "packet|stream_index=1|pts_time=0.000000|flags=K__\npacket|stream_index=0|pts_time=0.021000|flags=K__\npacket|stream_index=0|pts_time=0.071000|flags=___\npacket|stream_index=0|pts_time=0.038000|flags=___\npacket|stream_index=0|pts_time=5.021000|flags=K__\nstream|index=1|codec_type=audio\nstream|index=0|codec_type=video|width=640|height=360|color_space=smpte170m\nformat|duration=6.000000\n";
    let r = parse(said).unwrap();
    assert_eq!((r.size, r.long, r.count(), r.keys.clone(), r.matrix), ((640, 360), 360, 4, vec![0, 3], "smpte170m"));
    assert_eq!([0, 1, 2, 3, 4, 299, 300, 359, 9999].map(|n| r.picture(n)), [0, 1, 1, 2, 2, 2, 3, 3, 3]);
    assert!(r.before(3) < 5.021 && r.before(3) > 0.071 && r.before(1) > 0.021 && r.before(0) < 0.021 + 1e-9);
    // It lasts as long as it does from whatever is first in it: its sound.
    let early = said.replace("format|", "format|start_time=-0.300000|");
    assert_eq!(parse(&early).unwrap().long, 341);
    assert!(parse("").is_none() && parse("stream|index=0|codec_type=video|width=640|height=360\nformat|duration=1\n").is_none());
}

fn ready() -> bool {
    let there = Command::new("ffmpeg").arg("-version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success());
    if !there {
        eprintln!("(no ffmpeg here: not tested)");
    }
    there
}

/// A film whose every picture has its number in it, in sixteen fields of
/// black and white, but only those `keep` says; as Take leaves one.
fn film(dir: &std::path::Path, name: &str, long: u32, keep: &str) -> PathBuf {
    let to = dir.join(name);
    let raw = dir.join(format!("{name}.mkv"));
    let pic = "geq=lum='16+219*gt(bitand(N,pow(2,floor(X/8)+8*floor(Y/32))),0)':cb=100:cr=160";
    let ok = |c: &mut Command| assert!(c.stdin(Stdio::null()).status().unwrap().success());
    ok(Command::new("ffmpeg").args(["-v", "error", "-y", "-f", "lavfi", "-i", &format!("color=s=64x64:r=60:d={},format=yuv420p,{pic},select='{keep}'", long as f64 / 60.0)]).args(["-fps_mode", "passthrough", "-c:v", "libx264", "-crf", "4", "-g", "60", "-bf", "2", "-pix_fmt", "yuv420p", "-f", "matroska"]).arg(&raw));
    let f = child::finish(&raw, Some(Duration::from_secs_f64(long as f64 / 60.0)), Some(crate::take::reel::How::Gpu), Some((64, 64)), false).unwrap();
    std::fs::rename(f, &to).unwrap();
    to
}

/// The luma of each field, of every sixtieth of a film.
fn fields(film: &std::path::Path) -> Vec<Vec<f32>> {
    let out = Command::new("ffmpeg").args(["-v", "error", "-nostdin", "-i"]).arg(film).args(["-vf", "fps=60:start_time=0:round=near,extractplanes=y", "-fps_mode", "passthrough", "-f", "rawvideo", "-pix_fmt", "gray", "-"]).output().unwrap().stdout;
    let mean = |p: &[u8], i: usize| (0..12).map(|k| p[(8 + i / 8 * 32 + k) * 64 + i % 8 * 8 + 3] as f32).sum::<f32>() / 12.0;
    out.chunks_exact(64 * 64).map(|p| (0..16).map(|i| mean(p, i)).collect()).collect()
}

/// What `look` says is in the film that is written: every picture that should
/// be there, no other, in order; and as dark, or as far over the other, as it
/// should be.
#[test]
fn what_is_written_is_what_the_pieces_say() {
    if !ready() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("dotshell-cut-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // One with every picture, and one that hardly moved.
    let quick = film(&dir, "a_dotshell.mp4", 200, "1");
    let still = film(&dir, "b_dotshell.mp4", 200, "eq(n,0)+eq(n,9)+eq(n,10)+eq(n,71)+eq(n,150)");
    let reels: Vec<Arc<Reel>> = [&quick, &still].map(|f| Arc::new(Reel::read(f).unwrap())).to_vec();
    assert_eq!((reels[0].count(), reels[1].count()), (200, 5));
    // (Out of order, its end is only as exact as that order.)
    assert!(reels.iter().all(|r| (200..204).contains(&r.long)));
    assert_eq!(reels[0].matrix, "smpte170m");
    let before = std::fs::read(&quick).unwrap();
    for seed in 0..9u32 {
        let mut d = Dice(seed * 77 + 5);
        let mut p = vec![Piece::whole(0, 0, 200), Piece::whole(1, 1, 200)];
        (2..4 + seed * 2).for_each(|id| does(&mut p, &mut d, 200, id));
        let to = write::write(&reels, &p, &Kid::default(), |_| ()).unwrap_or_else(|e| panic!("{e:?}: {p:?}\n{}", graph::graph(&reels, &p, 0, None).filter));
        let got = fields(&to);
        assert_eq!(got.len() as u32, long(&p), "{p:?}");
        for (n, f) in got.iter().enumerate() {
            let l = look(&p, n as u32).unwrap();
            let shows = |(of, n): At, i: usize| {
                let k = reels[of].slot(reels[of].picture(n));
                if k >> i & 1 == 1 { 235.0 } else { 16.0 }
            };
            for (i, v) in f.iter().enumerate() {
                let under = 16.0 + (shows(l.at, i) - 16.0) * l.light;
                // (It has its own light, where it comes up over nothing black.)
                let want = l.over.map_or(under, |(o, k)| under + (shows(o, i) - under) * k);
                assert!((v - want).abs() < 6.0, "picture {n}, field {i}: {v} is not {want} of {l:?} in {p:?}");
            }
        }
        let r = Reel::read(&to).unwrap();
        assert_eq!((r.size, r.long, r.matrix), ((64, 64), long(&p), reels[0].matrix));
        // And from anywhere on, what is played is the same.
        let from = d.roll(long(&p));
        let play = eyes::Play::new(&reels, &p, from, (64, 64), false);
        let mut n = from;
        while let Ok(px) = play.pics.recv() {
            let g = px.data()[(12 * 64 + 3) * 4 + 1] as f32;
            let w = (got[n as usize][0] - 16.0) / 219.0 * 255.0;
            assert!((g - w).abs() < 45.0, "played {n}: {g}, written {w} of {p:?}, from {from}");
            n += 1;
        }
        assert_eq!(n, long(&p), "from {from} of {p:?}");
        drop(play);
    }
    assert_eq!(std::fs::read(&quick).unwrap(), before, "the first film is as it was");
    // A look that is called off is no picture that can't be seen.
    let (tx, rx) = channel::channel();
    let eye = Sharp::new(tx);
    let all = std::rc::Rc::new(std::cell::RefCell::new(vec![]));
    let mut lp = smithay_client_toolkit::reexports::calloop::EventLoop::<()>::try_new().unwrap();
    let to_ = all.clone();
    lp.handle().insert_source(rx, move |ev, _, _| to_.borrow_mut().extend(if let channel::Event::Msg(s) = ev { Some(s) } else { None })).unwrap();
    for i in 0..16u32 {
        eye.ask(&reels[0], (0, 190 - i * 9), (640, 640), false);
        std::thread::sleep(Duration::from_millis(i as u64 * 4));
        eye.rest();
        lp.dispatch(Duration::from_millis(60), &mut ()).unwrap();
    }
    eye.ask(&reels[0], (0, 3), (64, 64), false);
    std::thread::sleep(Duration::from_millis(600));
    lp.dispatch(Duration::from_millis(60), &mut ()).unwrap();
    let came = |k: u32| all.borrow().iter().any(|s| matches!(s, Seen::Sharp { k: j, .. } if *j == k));
    let gone: Vec<(u32, bool)> = all.borrow().iter().filter_map(|s| if let Seen::Rests(_, k, by) = s { Some((*k, *by)) } else { None }).collect();
    assert!(gone.iter().all(|(k, by)| !by || came(*k)) && gone.iter().any(|g| !came(g.0)), "{gone:?}");
    assert!(came(3) && gone.last() == Some(&(3, true)), "{gone:?}");
    // One that is called off leaves nothing, nor does one that can't be.
    let had = std::fs::read_dir(&dir).unwrap().count();
    let kid = Kid::default();
    let k = kid.clone();
    let p = vec![Piece::whole(0, 0, 200); 9].into_iter().enumerate().map(|(i, q)| Piece { id: i as u32, ..q }).collect::<Vec<_>>();
    let r = write::write(&reels, &p, &kid, move |_| k.over());
    assert_eq!(r, Err(write::Fails::Off));
    let mut gone = (*reels[0]).clone();
    gone.path = dir.join("none.mp4");
    let gone = Arc::new(gone);
    assert_eq!(write::write(&[gone], &p, &Kid::default(), |_| ()), Err(write::Fails::Gone("none.mp4".into())));
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), had, "no half films");
    // From within a fade it goes on as dark as it is there, not from its start.
    let mut p = vec![Piece::whole(0, 0, 200), Piece { a: 20, b: 120, ins: 40, ..Piece::whole(1, 0, 200) }];
    (p[0].a, p[0].b, p[0].outs) = (100, 200, 60);
    // (Its second field is white in both of these.)
    for from in [30, 41, 60, 98, 99, 100, 115] {
        let px = eyes::Play::new(&reels, &p, from, (64, 64), false).pics.recv().unwrap();
        let l = look(&p, from).unwrap();
        let i = (0..8).find(|i| l.at.1 >> i & 1 == 1).unwrap();
        let g = px.data()[(12 * 64 + i * 8 + 3) * 4 + 1] as f32;
        assert!((g - 255.0 * l.light).abs() < 30.0, "from {from}: {g}, not {}", 255.0 * l.light);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_child_that_is_over_is_dead_and_has_no_other() {
    let kid = Kid::default();
    let t = Instant::now();
    assert!(kid.start(Command::new("sleep").arg("30")).is_some());
    kid.over();
    assert!(t.elapsed() < Duration::from_secs(2) && kid.is_over() && kid.wait().is_none());
    assert!(kid.start(Command::new("sleep").arg("30")).is_none());
}

#[test]
#[allow(clippy::field_reassign_with_default)]
fn the_strip_lies_where_it_is_taken_hold_of() {
    let mut s = Strip::new();
    s.area = [64.0, 700.0, 1064.0, 800.0];
    let mut p = vec![Piece::whole(0, 0, 1000)];
    split(&mut p, 300, 1);
    split(&mut p, 600, 2);
    let spots = s.fitted(&p);
    assert_eq!(spots[1], Spot { id: 1, l: 364.0, r: 664.0 });
    for n in [0, 1, 299, 300, 301, 599, 600, 999] {
        assert_eq!(s.when(&p, &spots, 64.5 + n as f32), n);
    }
    assert_eq!((s.when(&p, &spots, 0.0), s.when(&p, &spots, 2000.0)), (0, 1000));
    // Pulled past the middle of the next they change places, not before.
    assert_eq!([100.0, 149.0, 151.0, 449.0, 1000.0].map(|by| s.lifts(&p, 0, by)), [0, 0, 1, 1, 2]);
    assert_eq!([-100.0, -149.0, -151.0, -460.0, 151.0].map(|by| s.lifts(&p, 1, by)), [1, 1, 0, 0, 1]);
    s.lift = None;
    // Removed, they close up from where they were; asked for something else
    // on the way, from there.
    let t = Instant::now();
    let (from, was) = (s.spots(&p, t), p.clone());
    remove(&mut p, 0);
    s.glide(from.clone(), &p, &was, t);
    assert_eq!(s.spots(&p, t), from[1..].to_vec());
    let mid = s.spots(&p, t + Duration::from_millis(90));
    assert!(mid[0].l > 64.0 && mid[0].l < 364.0);
    s.glide(mid.clone(), &was, &p, t + Duration::from_millis(90));
    assert_eq!(s.spots(&was, t + Duration::from_millis(90))[1..], mid);
    assert_eq!(s.spots(&was, t + Duration::from_millis(900)), from);
    assert_eq!((clock(0), clock(61), clock(3723)), ("0:00.00".into(), "0:01.01".into(), "1:02.05".into()));
}

/// By hand: fades at the corners, one piece over the other, and back again;
/// each is one step, and what could not be written is written the next time.
#[test]
fn a_hand_on_the_strip_does_what_it_shows() {
    let mut f = five();
    let mut now = std::time::Instant::now();
    f.stands([0.0, 0.0, 900.0 + shelf::ROOM, strip::foot(false)]);
    let (corner, middle) = (18.0 + 9.0, 18.0 + 40.0);
    let mut pull = |f: &mut Film, x: f32, y: f32, by: f32| {
        now += Duration::from_secs(1);
        assert!(f.press(x, y, now));
        (1..=5).for_each(|i| assert!(f.pull(x + by * i as f32 / 5.0, now)));
        f.settle(now);
    };
    // (Three pixels are a sixtieth.)
    pull(&mut f, 14.0, corner, 60.0);
    pull(&mut f, 886.0, corner, -90.0);
    assert_eq!((f.now[0].ins, f.now[0].outs, f.steps.made().len()), (20, 30, 2));
    pull(&mut f, 60.0, corner, -80.0);
    assert_eq!((f.now[0].ins, f.marked()), (0, true));
    let at = std::time::Instant::now();
    (0..3).for_each(|_| f.undo(at));
    assert!(!f.marked() && f.make(at).is_none());
    // Two of them: a little over the other is over it, back again it is not.
    f.head = 150;
    f.does(Sign::Split, at);
    pull(&mut f, 700.0, middle, -60.0);
    assert_eq!((f.now.len(), f.now[1].over, pieces::long(&f.now)), (2, 20, 280));
    pull(&mut f, 700.0, middle, 8.0);
    assert_eq!(f.now[1].over, 20, "not so near that nobody meant it");
    pull(&mut f, 700.0, middle, 90.0);
    assert_eq!((f.now[1].over, pieces::long(&f.now)), (0, 300));
    f.does(Sign::Cross, at);
    assert_eq!(f.now[1].over, 30);
    f.does(Sign::Cross, at);
    assert_eq!((f.now[1].over, f.steps.made().len()), (0, 5));
    // Further, and it goes to the other's other side.
    pull(&mut f, 700.0, middle, -600.0);
    assert_eq!(f.now.iter().map(|p| p.a).collect::<Vec<_>>(), [150, 0]);
    // Done; it fails; nothing else is changed, and Done is still to do it.
    assert!(f.make(at).is_some());
    let mut again = Film::new("x.mp4".into(), (640, 360), Some(Cut { due: true, ..f.cut().unwrap() }), false);
    assert!(again.marked() && again.make(at).is_some_and(|o| o.pieces.len() == 2));
    let mut again = Film::new("x.mp4".into(), (640, 360), f.cut(), false);
    assert!(!again.marked() && again.make(at).is_none());
}

/// Five seconds that nobody has.
fn five() -> Film {
    let said: String = (0..300).map(|i| format!("packet|stream_index=0|pts_time={:.3}|flags={}\n", i as f64 / 60.0, if i % 60 == 0 { "K__" } else { "___" })).collect();
    let reel = std::sync::Arc::new(parse(&(said + "stream|index=0|codec_type=video|width=640|height=360\nformat|duration=5.0\n")).unwrap());
    Film::new("x.mp4".into(), (640, 360), Some(Cut { reels: vec![reel], steps: Default::default(), due: false }), false)
}

/// Five seconds with sound: the same, and a lane under it.
fn aloud() -> Film {
    let mut reel = (*five().reels[0]).clone();
    reel.sound = true;
    Film::new("x.mp4".into(), (640, 360), Some(Cut { reels: vec![std::sync::Arc::new(reel)], steps: Default::default(), due: false }), true)
}

#[test]
fn a_piece_is_as_loud_as_it_is_pulled() {
    let mut now = std::time::Instant::now();
    // (As kbd.rs numbers what is no letter.)
    let key = |c: char| crate::view::Key { code: if c == 'm' { 50 } else { 0x1_0000 | c as u32 }, ch: Some(c), ctrl: false, shift: false, alt: false, logo: false };
    // Without sound there is nothing of it: no lane, no sign, no key.
    let mut f = five();
    f.stands([0.0, 0.0, 900.0 + shelf::ROOM, strip::foot(false)]);
    f.does(Sign::Mute, now);
    ['m', '-', '='].into_iter().for_each(|c| {
        f.key(&key(c), now);
    });
    assert!(!f.marked() && !f.signs().contains(&Sign::Mute) && f.now == five().now);
    assert!((0..200).all(|y| !matches!(f.grip(450.0, y as f32, now), Some(Grip::Loud(_)))));
    let g = graph::graph(&f.reels, &f.now, 0, None);
    assert!(g.sound.is_none() && !g.filter.contains(":a") && !g.filter.contains("[a]"));

    // Nor is there anything to do before it is there, whatever one clicks.
    let mut f = Film::new("nowhere.mp4".into(), (640, 360), None, true);
    f.stands([0.0, 0.0, 900.0, strip::foot(true)]);
    for s in [Sign::Play, Sign::Split, Sign::Cross, Sign::Mute, Sign::Remove] {
        f.does(s, now);
    }
    assert!(!f.press(450.0, 99.0, now) && !f.marked() && !f.plays());

    let mut f = aloud();
    f.stands([0.0, 0.0, 900.0 + shelf::ROOM, strip::foot(true)]);
    let lane = 18.0 + 64.0 + 17.0;
    assert_eq!((strip::foot(true) - strip::foot(false), f.grip(450.0, lane, now)), (34.0, Some(Grip::Loud(0))));
    f.head = 150;
    f.does(Sign::Split, now);
    let mut pull = |f: &mut Film, x: f32, by: f32| {
        now += Duration::from_secs(1);
        assert!(f.press(x, lane, now));
        (1..=5).for_each(|i| assert!(f.pull_to(x, lane + by * i as f32 / 5.0, now)));
        f.settle(now);
        now
    };
    // Down is less; of that piece alone; never more than double, nor less than none.
    pull(&mut f, 700.0, 25.0);
    assert_eq!((f.now[0].volume(), f.now[1].volume(), f.steps.made().len()), (100, 50, 2));
    pull(&mut f, 700.0, 400.0);
    assert_eq!(f.now[1].volume(), 0);
    let at = pull(&mut f, 700.0, -400.0);
    assert_eq!((f.now[1].volume(), f.now[1].long()), (super::LOUD, 150));
    // A click there is no pull.
    assert!(f.press(700.0, lane, at) && f.pull_to(702.0, lane + 2.0, at));
    f.release(at);
    assert_eq!((f.now[1].volume(), f.steps.made().len()), (super::LOUD, 4));
    // Mute is mute, and back it is as loud as it was; so with Undo.
    f.does(Sign::Mute, at);
    assert_eq!((f.now[1].volume(), f.sign(Sign::Mute)), (0, MUTED));
    f.does(Sign::Mute, at);
    assert_eq!(f.now[1].volume(), super::LOUD);
    let at = at + Duration::from_secs(9);
    assert!(!f.strip.busy(at));
    f.key(&key('-'), at);
    assert!(f.now[1].volume() < super::LOUD);
    // Again at once, it is one step; later, another. Muted, it goes on from
    // where it was.
    let n = f.steps.made().len();
    (1..5).for_each(|i| f.key(&key('-'), at + Duration::from_millis(100 * i)));
    assert_eq!((f.steps.made().len(), f.now[1].volume()), (n, super::LOUD - 5 * super::STEP));
    f.key(&key('='), at + Duration::from_secs(3));
    f.does(Sign::Mute, at + Duration::from_secs(3));
    f.key(&key('='), at + Duration::from_secs(3));
    assert_eq!((f.steps.made().len(), f.now[1].volume()), (n + 3, super::LOUD - 3 * super::STEP));
    (0..3).for_each(|_| f.undo(at + Duration::from_secs(3)));
    let at = at + Duration::from_secs(9);
    f.key(&key('-'), at);
    f.undo(at);
    f.key(&key('-'), at);
    // (Its number is there for a moment.)
    assert!(f.strip.busy(at + Duration::from_millis(900)) && !f.strip.busy(at + Duration::from_millis(1000)));
    (0..8).for_each(|_| f.undo(at));
    assert!(!f.marked() && f.now.len() == 1 && f.now[0].volume() == 100);
}

/// Whatever is done to the pieces: the first frame after it is as bright
/// everywhere as the one before it, but for the seams and the playhead.
#[test]
fn nothing_flashes_as_the_pieces_change() {
    let (mut f, mut now) = (five(), std::time::Instant::now());
    for (i, k) in f.small[0].which.clone().into_iter().enumerate() {
        let mut px = Pixmap::new(320, 180).unwrap();
        px.fill(tiny_skia::Color::from_rgba8(150 + (k / 3) as u8, 200, 190, 255));
        f.takes(Seen::Small { of: 0, i, px }, now);
    }
    let mask = Masks::new(6);
    // The pictures' part of the strip, and where something else is.
    let look = |f: &mut Film, now| {
        let mut cv = Canvas::Cpu(Pixmap::new(1000, 160).unwrap());
        f.stands([50.0, 0.0, 950.0 + shelf::ROOM, strip::foot(false)]);
        f.foot(&mut cv, &mask, now, (strip::foot(false), 43.0), 1.0);
        let px = cv.pixmap().unwrap();
        let light = |x: u32| (40..70).map(|y| px.pixel(x, y).unwrap().green() as f32).sum::<f32>() / 30.0;
        let mut not: Vec<f32> = f.spots(now).iter().flat_map(|s| [s.l, s.r]).collect();
        not.push(strip::Strip::at(&f.now, &f.spots(now), f.head));
        ((40..960).map(light).collect::<Vec<_>>(), not)
    };
    f.head = 120;
    type Act = fn(&mut Film, std::time::Instant);
    let acts: [(&str, Act); 16] = [
        ("split", |f, t| f.does(Sign::Split, t)),
        ("undo it", |f, t| f.undo(t)),
        ("redo it", |f, t| f.redo(t)),
        ("cross", |f, t| f.does(Sign::Cross, t)),
        ("undo that", |f, t| f.undo(t)),
        ("redo that", |f, t| f.redo(t)),
        ("no cross", |f, t| f.does(Sign::Cross, t)),
        ("elsewhere", |f, t| f.go(200, t)),
        ("split again", |f, t| f.does(Sign::Split, t)),
        ("remove", |f, t| f.does(Sign::Remove, t)),
        ("undo the removal", |f, t| f.undo(t)),
        ("redo the removal", |f, t| f.redo(t)),
        ("undo it once more", |f, t| f.undo(t)),
        ("another film", |f, t| {
            asks(f, 0, 1);
            assert!(f.takes(Seen::Others { before: None, reels: vec![other("y.mp4", false)], by: 0, not: None }, t));
        }),
        ("undo that one", |f, t| f.undo(t)),
        ("redo that one", |f, t| f.redo(t)),
    ];
    for (what, act) in acts {
        for i in 0..40 {
            now += Duration::from_millis(50);
            look(&mut f, now + Duration::from_millis(i));
        }
        now += Duration::from_millis(500);
        let (was, not) = look(&mut f, now);
        act(&mut f, now);
        let (is, not2) = look(&mut f, now);
        let near = |x: usize| not.iter().chain(&not2).any(|n| (n - (x as f32 + 40.0)).abs() < 23.0);
        let far = (0..was.len()).filter(|x| !near(*x)).map(|x| ((was[x] - is[x]).abs(), x)).max_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
        assert!(was.iter().sum::<f32>() > 30_000.0 && far.0 < 3.0, "{what}: {far:?} {} {}", was[far.1], is[far.1]);
    }
}

/// At the very end nothing is there any more: O keeps the last picture, and
/// gives none back that was taken off. Two that are over each other are not
/// split there.
#[test]
fn nothing_comes_back_that_was_cut_off() {
    let (mut f, now) = (five(), std::time::Instant::now());
    let key = |f: &mut Film, code| f.key(&Key { code, ch: None, shift: false, ctrl: false, alt: false, logo: false }, now);
    (f.now[0].a, f.now[0].b) = (0, 200);
    f.step();
    key(&mut f, keys::END);
    key(&mut f, 24);
    assert_eq!((f.now[0].b, f.steps.made().len()), (200, 1), "O at the end");
    f.head = 200;
    key(&mut f, 23);
    assert_eq!((f.now[0].a, f.now[0].b), (0, 200), "I there does nothing");
    f.head = 100;
    f.does(Sign::Split, now);
    f.does(Sign::Cross, now);
    let (all, s) = (long(&f.now), starts(&f.now)[1]);
    for n in s..s + 40 {
        f.head = n;
        let was = f.now.clone();
        f.does(Sign::Split, now);
        assert_eq!(long(&f.now), all, "at {n}");
        assert_eq!(f.now == was, n - s <= 30, "at {n}");
        // (Its sign says so.)
        let lit = |c: crate::ui::draw::Rgba| (c.0, c.1, c.2, c.3);
        let (dim, sign) = (SURFACE2.a(0.6), if f.now == was { f.color(Sign::Split, false) } else { OVERLAY1 });
        assert_eq!(lit(sign) == lit(dim), n - s <= 30, "at {n}");
        if f.now != was {
            f.undo(now);
        }
    }
}

/// A film that comes out of black: its print shows the first picture that is
/// lit, and so does the bench while that fade is pulled.
#[test]
fn a_fade_is_pulled_by_what_it_ends_with() {
    let (mut f, now) = (five(), std::time::Instant::now());
    for i in 0..f.small[0].which.len() {
        let mut px = Pixmap::new(320, 180).unwrap();
        px.fill(tiny_skia::Color::from_rgba8(f.small[0].which[i].min(250) as u8, 0, 0, 255));
        f.takes(Seen::Small { of: 0, i, px }, now);
    }
    f.stands([0.0, 0.0, 900.0 + shelf::ROOM, strip::foot(false)]);
    let red = |f: &Film| f.photo((160, 90)).unwrap().pixel(80, 45).unwrap().red();
    assert!(red(&f) < 8);
    assert!(f.press(14.0, 27.0, now) && f.pull(194.0, now));
    assert_eq!((f.now[0].ins, f.head, f.picture().map(|l| (l.at.1, l.light))), (60, 0, Some((60, 1.0))));
    f.settle(now);
    assert_eq!(f.picture().map(|l| (l.at.1, l.light)), Some((0, 0.0)));
    assert!((50..70).contains(&red(&f)), "{}", red(&f));
    assert!(f.press(886.0, 27.0, now) && f.pull(796.0, now));
    assert_eq!((f.now[0].outs, f.head, f.picture().map(|l| (l.at.1, l.light))), (30, 0, Some((269, 1.0))));
}

/// What one looks at is not thrown out for want of room, nor taken for
/// blank because looking for it was called off.
#[test]
fn what_is_looked_at_stays() {
    let (mut f, now) = (five(), std::time::Instant::now());
    f.shown = (1920, 1080);
    (f.now, f.head) = (vec![Piece { b: 100, ..Piece::whole(0, 0, 300) }, Piece { a: 200, over: 30, ..Piece::whole(1, 0, 300) }], 85);
    let l = f.picture().unwrap();
    assert_eq!((l.at.1, l.over.unwrap().0 .1), (85, 215));
    for k in (78..=92).chain([215]) {
        f.takes(Seen::Sharp { of: 0, k, px: Pixmap::new(1920, 1080).unwrap() }, now);
    }
    assert!(f.sharp.len() < 12 && f.has((0, 85)) && f.has((0, 215)));
    f.takes(Seen::Rests(0, 40, false), now);
    assert!(!f.has((0, 40)));
    f.takes(Seen::Rests(0, 40, true), now);
    assert!(f.has((0, 40)));
    f.go(41, now);
    assert!(!f.has((0, 40)), "asked once more");
    // At the end; played again, that is not what one sees until it begins.
    f.head = long(&f.now);
    f.still = Some((f.head, Pic::new(Pixmap::new(2, 2).unwrap())));
    f.start(now);
    assert!(f.still.is_none() && f.head == 0 && f.plays());
}

/// The large picture: a click plays; pulled, it goes to and fro, however
/// many pieces there are, and moves none.
#[test]
fn the_large_picture_scrubs() {
    let (mut f, now) = (five(), std::time::Instant::now());
    f.stands([0.0, 0.0, 900.0 + shelf::ROOM, strip::foot(false)]);
    f.head = 150;
    f.does(Sign::Split, now);
    let was = f.now.clone();
    f.press_picture(400.0, now);
    assert!(f.pull(340.0, now) && f.head == 130 && !f.changes());
    assert!(f.pull(-4000.0, now) && f.head == 0);
    f.release(now);
    assert!(f.now == was && !f.plays() && f.steps.made().len() == 1);
    f.press_picture(400.0, now);
    f.pull(402.0, now);
    f.release(now);
    assert!(f.plays());
    f.press_picture(400.0, now);
    f.release(now);
    assert!(!f.plays());
}

/// A film that is being written is said in the bar once its print is gone,
/// if that is worth it; the first of them, until it ends.
#[test]
fn the_bar_says_what_is_written_when_no_print_does() {
    use super::write::{sign, Write};
    use crate::contact::print::Works;
    let mut st = crate::state::State::default();
    let t = std::time::Instant::now();
    let at = |ms: u64| t + Duration::from_millis(ms);
    let write = |id, far| Write { id, kid: Default::default(), began: t, far, said: false };
    let frames = vec![Pixmap::new(240, 135).unwrap()];
    let mut p = crate::contact::Print::film("A", (1920.0, 1080.0), [0.0, 0.0, 640.0, 360.0], frames).unwrap();
    p.film.as_mut().unwrap().works = Some(Works { id: 1, far: 0.0, kid: Default::default() });
    st.contact.print = Some(p);
    st.writes.push(write(1, 0.1));
    // Its print is there and says it.
    assert!(!sign(&mut st, at(2000)) && st.bar.cuts.is_none());
    // The print leaves.
    st.contact.print.as_mut().unwrap().leave(at(2000), false);
    assert!(sign(&mut st, at(2000)) && st.bar.cuts == Some(10));
    assert!(!sign(&mut st, at(2100)));
    st.contact.print = None;
    st.writes[0].far = 0.995;
    assert!(sign(&mut st, at(9000)) && st.bar.cuts == Some(99), "said to its end");
    // Another one, begun later, waits for its turn.
    st.writes.push(write(2, 0.2));
    sign(&mut st, at(9000));
    assert_eq!(st.bar.cuts, Some(99));
    st.writes.remove(0);
    assert!(sign(&mut st, at(9000)) && st.bar.cuts == Some(20));
    st.writes.clear();
    assert!(sign(&mut st, at(9000)) && st.bar.cuts.is_none());
    // One that is as good as done is not said at all.
    st.writes.push(write(3, 0.6));
    assert!(!sign(&mut st, at(1000)) && st.bar.cuts.is_none());
    st.writes[0].far = 0.0;
    assert!(!sign(&mut st, at(1000)));
}

/// Ended by somebody's hand, there is no other try; a driver that falls over
/// has one.
#[test]
fn one_that_is_killed_is_not_begun_again() {
    use std::os::unix::process::ExitStatusExt;
    let s = std::process::ExitStatus::from_raw;
    let by = write::by_hand;
    assert!(by(s(libc::SIGTERM), 0) && by(s(libc::SIGKILL), 9) && by(s(255 << 8), 9));
    assert!(!by(s(255 << 8), 0) && !by(s(1 << 8), 9) && !by(s(libc::SIGSEGV), 9) && !by(s(0), 9));
}

/// Every moment of a film's sound is another one: a tone that rises. So what
/// is written says where each of it is from, and when it is heard.
fn tone(t: f64) -> f64 {
    0.5 * (std::f64::consts::TAU * (300.0 * t + 150.0 * t * t)).sin()
}

#[test]
fn what_is_heard_is_in_step_with_what_is_seen() {
    if !ready() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("dotshell-heard-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mute = film(&dir, "m_dotshell.mp4", 200, "1");
    let loud = dir.join("s_dotshell.mp4");
    let ok = Command::new("ffmpeg").args(["-v", "error", "-nostdin", "-y", "-i"]).arg(&mute).args(["-f", "lavfi", "-i", "aevalsrc=0.5*sin(2*PI*(300*t+150*t*t)):s=44100:d=3.34", "-map", "0:v", "-map", "1:a", "-c:v", "copy", "-c:a", "aac", "-b:a", "192k"]).arg(&loud).status();
    assert!(ok.unwrap().success());
    // (And one whose times begin somewhere.)
    let late = dir.join("late.mkv");
    assert!(Command::new("ffmpeg").args(["-v", "error", "-nostdin", "-y", "-i"]).arg(&loud).args(["-c", "copy", "-output_ts_offset", "3.5"]).arg(&late).status().unwrap().success());
    let reels: Vec<Arc<Reel>> = [Reel::read(&loud), Reel::read(&mute), Reel::others(&late, &Kid::default())].map(|r| Arc::new(r.unwrap())).to_vec();
    assert_eq!((reels[0].sound, reels[1].sound, reels[2].sound, reels[2].start > 3.4), (true, false, true, true));
    for seed in 0..8u32 {
        let mut d = Dice(seed * 91 + 3);
        let mut p = vec![Piece::whole(0, 0, 200), Piece::whole(1, 0, 200)];
        if seed > 3 {
            p.push(Piece::whole(20, 1, 200));
        }
        if seed % 2 == 0 {
            p.push(Piece::whole(21, 2, 200));
        }
        (2..3 + seed * 2).for_each(|id| does(&mut p, &mut d, 200, id));
        p[0].loud = 50 + 25 * d.roll(4);
        let last = p.len() - 1;
        p[last].mute = seed == 5;
        if !p.iter().any(|q| q.of == 0) {
            continue;
        }
        let to = write::write(&reels, &p, &Kid::default(), |_| ()).unwrap_or_else(|e| panic!("{e:?}: {p:?}\n{:?}", graph::graph(&reels, &p, 0, None).sound));
        assert!(Reel::read(&to).unwrap().sound);
        let out = Command::new("ffmpeg").args(["-v", "error", "-nostdin", "-i"]).arg(&to).args(["-map", "0:a:0", "-ac", "1", "-ar", "48000", "-f", "f32le", "-"]).output().unwrap().stdout;
        let got: Vec<f64> = out.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap()) as f64).collect();
        let all = long(&p) as usize * 800;
        assert!(got.len().abs_diff(all) < 1100, "{} samples, not {all}", got.len());
        // What should be heard, by what is seen there.
        let s = starts(&p);
        let mut want = vec![0.0; all];
        for (i, q) in p.iter().enumerate() {
            for j in 0..q.long() as usize * 800 {
                let (t, left) = (j as f64 / 800.0, q.long() as f64 - j as f64 / 800.0);
                let up = |n: u32, t: f64| if n > 0 { (t / n as f64).min(1.0) } else { 1.0 };
                let next = p.get(i + 1).map_or(0, |n| n.over);
                let k = up(q.ins, t) * up(q.outs, left) * up(q.over, t) * up(next, left);
                let of = if reels[q.of].sound { tone((q.a as f64 + t) / 60.0) } else { 0.0 };
                want[s[i] as usize * 800 + j] += of * k * q.volume() as f64 / 100.0;
            }
        }
        // In parts of a fifth of a second: as loud, and at the same time.
        for at in (2400..all.saturating_sub(12_000)).step_by(4_800) {
            let power = |v: &[f64]| (v.iter().map(|x| x * x).sum::<f64>() / v.len() as f64).sqrt();
            let w = &want[at..at + 9_600];
            let like = |lag: i64| w.iter().zip(&got[(at as i64 + lag) as usize..]).map(|(a, b)| a * b).sum::<f64>();
            let best = (-2_400..=2_400i64).step_by(6).max_by(|a, b| like(*a).total_cmp(&like(*b))).unwrap();
            let (a, b) = (power(w), power(&got[at..at + 9_600]));
            assert!((a - b).abs() < 0.04, "{at}: {b} loud, not {a}, of {p:?}");
            // (Where a part of it is silent, or two are heard, that says little.)
            let thirds = w.chunks(1_600).map(power).fold(f64::MAX, f64::min);
            let cross = p.iter().enumerate().any(|(i, q)| q.over > 0 && (s[i] as usize * 800) < at + 9_600 && (s[i] + q.over) as usize * 800 > at);
            // (Nor does it where two meet of a film with whole ms.)
            let cross = cross || p.iter().zip(&s).skip(1).any(|(q, s)| reels[q.of].coarse && (*s as usize * 800).abs_diff(at + 4_800) < 5_100);
            assert!(thirds < 0.1 || cross || best.abs() <= 96, "{at}: {} ms off, of {p:?}", best as f64 / 48.0);
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Where a deep tone is cut from its middle to its other side it goes and
/// comes; where it was only split nothing is to be heard of that.
#[test]
fn no_cut_clicks() {
    if !ready() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("dotshell-clicks-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mute = film(&dir, "m_dotshell.mp4", 120, "1");
    let deep = dir.join("s_dotshell.mp4");
    let ok = Command::new("ffmpeg").args(["-v", "error", "-nostdin", "-y", "-i"]).arg(&mute).args(["-f", "lavfi", "-i", "aevalsrc=0.6*cos(2*PI*51*t):s=48000:d=2", "-map", "0:v", "-map", "1:a", "-c:v", "copy", "-c:a", "aac", "-b:a", "192k"]).arg(&deep).status();
    assert!(ok.unwrap().success());
    let reels = vec![Arc::new(Reel::read(&deep).unwrap())];
    // How far it leaps from one sample to the next, and how quiet it gets.
    let heard = |p: &[Piece]| {
        let to = write::write(&reels, p, &Kid::default(), |_| ()).unwrap();
        let out = Command::new("ffmpeg").args(["-v", "error", "-nostdin", "-i"]).arg(&to).args(["-map", "0:a:0", "-ac", "1", "-ar", "48000", "-f", "f32le", "-"]).output().unwrap().stdout;
        let v: Vec<f32> = out.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
        let v = &v[4_800..v.len() - 4_800];
        // (A whole wave is 941 samples.)
        let quiet = v.windows(941).step_by(97).map(|w| w.iter().fold(0f32, |a, b| a.max(b.abs()))).fold(1f32, f32::min);
        (v.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0f32, f32::max), quiet)
    };
    let part = |id, a, b| Piece { a, b, ..Piece::whole(id, 0, 120) };
    let (whole, split) = (heard(&[part(0, 0, 120)]), heard(&[part(0, 0, 50), part(1, 50, 120)]));
    assert!(whole.0 < 0.006 && split.0 < 0.006 && whole.1 > 0.55 && split.1 > 0.55, "{whole:?} {split:?}");
    // (Wherever in its wave that is.)
    for from in 57..64 {
        let cut = heard(&[part(0, 0, 50), part(1, from, 120)]);
        assert!(cut.0 < 0.02, "{from}: a leap of {}", cut.0);
        // Where one side goes black at a split, the other has no edge.
        let (l, r) = (part(0, 0, from), part(1, from, 120));
        for (l, r) in [(Piece { outs: 20, ..l }, r), (l, Piece { ins: 20, ..r })] {
            let cut = heard(&[l, r]);
            assert!(cut.0 < 0.02, "{from}, beside a fade: a leap of {}", cut.0);
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Somebody else's: turned, stretched, without a word on its colours, with
/// all its bits, with times that begin late. Each is as it should look, in
/// the first one's frame, with black round it; and what is no film is none.
#[test]
fn another_film_is_made_as_the_first_one_is() {
    if !ready() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("dotshell-others-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let lead = film(&dir, "a_dotshell.mp4", 60, "1");
    // Three colours beside each other, and the fourth quarter under them.
    let make = |name: &str, size: &str, how: &str, args: &[&str]| {
        let to = dir.join(name);
        let src = format!("color=red:s={size}:r=30:d=1[a];color=lime:s={size}:r=30:d=1[b];color=blue:s={size}:r=30:d=1[c];[a][b][c]hstack=3,format=gbrp{how}");
        let ok = Command::new("ffmpeg").args(["-v", "error", "-y", "-nostdin", "-f", "lavfi", "-i", &src]).args(args).arg(&to).status().unwrap();
        assert!(ok.success(), "{name}");
        to
    };
    const X: [&str; 6] = ["-c:v", "libx264", "-crf", "1", "-pix_fmt", "yuv420p"];
    let m709 = ",scale=out_color_matrix=bt709:out_range=tv,format=yuv420p,setparams=colorspace=bt709:range=tv";
    let full = ",scale=out_color_matrix=bt709:out_range=pc,format=yuv420p,setparams=colorspace=bt709:range=pc";
    let old = ",scale=out_color_matrix=smpte170m:out_range=tv,format=yuv420p,setparams=colorspace=unknown:range=unknown";
    let plain = make("plain.mp4", "32x48", m709, &X);
    let turned = dir.join("turned.mp4");
    assert!(Command::new("ffmpeg").args(["-v", "error", "-y", "-nostdin", "-display_rotation", "90", "-i"]).arg(&plain).args(["-c", "copy"]).arg(&turned).status().unwrap().success());
    let films: Vec<(PathBuf, (u32, u32))> = vec![
        (plain, (96, 48)),
        (turned, (48, 96)),
        (make("wide.mp4", "32x96", &format!("{m709},setsar=2"), &X), (192, 96)),
        (make("full.mp4", "32x48", full, &X), (96, 48)),
        (make("old.mp4", "32x48", old, &X), (96, 48)),
        (make("late.mkv", "32x48", m709, &[&X[..], &["-output_ts_offset", "3.5"]].concat()), (96, 48)),
        (make("old.avi", "32x48", old, &["-c:v", "mpeg4", "-q:v", "1", "-bf", "2"]), (96, 48)),
        (make("odd.mkv", "33x49", old, &["-c:v", "ffv1"]), (99, 49)),
    ];
    let mut reels = vec![Arc::new(Reel::read(&lead).unwrap())];
    let mut p = vec![Piece { b: 30, ..Piece::whole(0, 0, 60) }];
    for (i, (f, size)) in films.iter().enumerate() {
        let r = Reel::others(f, &Kid::default()).unwrap_or_else(|| panic!("{f:?}"));
        // (The AVI's first is not at its start.)
        assert_eq!((r.size, r.long), (*size, if f.ends_with("old.avi") { 59 } else { 60 }), "{f:?}");
        assert_eq!(r.picture(59), 29);
        reels.push(Arc::new(r));
        // (Not from its start: what is passed over counts from there.)
        p.push(Piece { a: 21, b: 51, ..Piece::whole(i as u32 + 1, i + 1, 60) });
    }
    let to = write::write(&reels, &p, &Kid::default(), |_| ()).unwrap();
    let r = Reel::read(&to).unwrap();
    assert_eq!((r.size, r.long, r.matrix, r.full), ((64, 64), long(&p), reels[0].matrix, false));
    let look = |f: &std::path::Path, how: &str| Command::new("ffmpeg").args(["-v", "error", "-nostdin", "-i"]).arg(f).args(["-vf", how, "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]).output().unwrap().stdout;
    let all = look(&to, "scale=in_color_matrix=smpte170m:flags=neighbor");
    let play = eyes::Play::new(&reels, &p, 0, (64, 64), false);
    let played: Vec<Pixmap> = std::iter::from_fn(|| play.pics.recv().ok()).collect();
    assert_eq!((all.len(), played.len() as u32), (long(&p) as usize * 64 * 64 * 3, long(&p)));
    let (red, green, blue, black) = ([255, 0, 0], [0, 255, 0], [0, 0, 255], [0, 0, 0]);
    let near = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) < 26);
    let eye = |r: &Reel| -> Vec<[u8; 3]> {
        let (tx, rx) = channel::channel();
        let mut lp = smithay_client_toolkit::reexports::calloop::EventLoop::<Option<Pixmap>>::try_new().unwrap();
        lp.handle().insert_source(rx, |ev, _, got| if let channel::Event::Msg(Seen::Sharp { px, .. }) = ev { *got = Some(px) }).unwrap();
        let eye = Sharp::new(tx);
        eye.ask(&Arc::new(r.clone()), (0, 12), eyes::within(r.size, (64, 64)), false);
        let mut got = None;
        (0..200).for_each(|_| if got.is_none() { lp.dispatch(Duration::from_millis(50), &mut got).unwrap() });
        let px = got.unwrap();
        let (w, h) = (px.width(), px.height());
        [(1, 6), (3, 6), (5, 6)].map(|(a, b)| if w > h { (w * a / b, h / 2) } else { (w / 2, h * a / b) }).map(|(x, y)| px.pixel(x, y).unwrap()).map(|c| [c.red(), c.green(), c.blue()]).to_vec()
    };
    for (i, (f, _)) in films.iter().enumerate() {
        for n in [0, 15, 29] {
            let n = 30 + i * 30 + n;
            let at = |x: usize, y: usize| {
                let j = (n * 64 * 64 + y * 64 + x) * 3;
                let c = played[n].pixel(x as u32, y as u32).unwrap();
                ([all[j], all[j + 1], all[j + 2]], [c.red(), c.green(), c.blue()])
            };
            // (Turned to the left: the first of them is below.)
            let (places, edge) = if f.ends_with("turned.mp4") { ([(32, 53), (32, 32), (32, 10)], [(4, 32), (59, 32)]) } else { ([(10, 32), (32, 32), (53, 32)], [(32, 4), (32, 59)]) };
            for ((x, y), want) in places.into_iter().zip([red, green, blue]).chain(edge.into_iter().zip([black, black])) {
                let (a, b) = at(x, y);
                assert!(near(a, want) && near(b, want), "{f:?}, picture {n} at {x},{y}: written {a:?}, played {b:?}, not {want:?}");
            }
        }
        let mut seen = eye(&reels[i + 1]);
        if f.ends_with("turned.mp4") {
            seen.reverse();
        }
        assert!(seen.iter().zip([red, green, blue]).all(|(a, b)| near(*a, b)), "{f:?}: at the playhead {seen:?}");
    }
    // What is none.
    let no = |name: &str, args: &[&str]| {
        let to = dir.join(name);
        assert!(Command::new("ffmpeg").args(["-v", "error", "-y", "-nostdin"]).args(args).arg(&to).status().unwrap().success());
        assert!(Reel::others(&to, &Kid::default()).is_none(), "{name}");
    };
    no("p.png", &["-f", "lavfi", "-i", "color=red:s=64x64", "-frames:v", "1"]);
    no("p.jpg", &["-f", "lavfi", "-i", "color=red:s=64x64", "-frames:v", "1"]);
    no("s.wav", &["-f", "lavfi", "-i", "sine=d=1"]);
    let half = std::fs::read(&films[0].0).unwrap();
    for (name, what) in [("t.txt", &b"no film"[..]), ("empty.mp4", &b""[..]), ("half.mp4", &half[..half.len() / 2]), ("l.m3u8", format!("#EXTM3U\n#EXT-X-TARGETDURATION:9\n#EXTINF:1,\n{}\n#EXT-X-ENDLIST\n", films[5].0.display()).as_bytes())] {
        std::fs::write(dir.join(name), what).unwrap();
        assert!(Reel::others(&dir.join(name), &Kid::default()).is_none(), "{name}");
    }
    assert!(Reel::others(&dir, &Kid::default()).is_none() && Reel::others(&dir.join("not there"), &Kid::default()).is_none());
    // One that is another by now, or goes: nothing is written.
    let had = std::fs::read_dir(&dir).unwrap().count();
    let was = std::fs::read(&films[3].0).unwrap();
    std::fs::write(&films[3].0, &was).unwrap();
    assert_eq!(write::write(&reels, &p, &Kid::default(), |_| ()), Err(write::Fails::Gone("full.mp4".into())));
    assert!(write::write(&reels, &p[..3], &Kid::default(), |_| ()).is_ok(), "it is of none of these");
    let (path, once) = (films[1].0.clone(), std::cell::Cell::new(true));
    let r = write::write(&reels, &p[..3], &Kid::default(), move |_| if once.take() { std::fs::remove_file(&path).unwrap() });
    assert_eq!(r, Err(write::Fails::Gone("turned.mp4".into())));
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), had, "one more, one less");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Another film of five seconds.
fn other(name: &str, sound: bool) -> Arc<Reel> {
    let mut r = (*five().reels[0]).clone();
    (r.path, r.sound) = (name.into(), sound);
    Arc::new(r)
}

#[test]
fn every_film_has_its_pictures_side_by_side() {
    let (mut f, now) = (five(), std::time::Instant::now());
    let shaped = |name: &str, size| {
        let mut r = (*other(name, false)).clone();
        r.size = size;
        Arc::new(r)
    };
    asks(&mut f, 0, 3);
    f.takes(Seen::Others { before: None, reels: vec![shaped("up.mp4", (360, 640)), shaped("long.mp4", (2560, 720)), shaped("old.mp4", (640, 480))], by: 0, not: None }, now);
    // One picture's room is never more than it is wide, nor so little that
    // nothing is to be seen of it; whichever piece is chosen.
    for scale in [0.02f32, 0.3, 1.1, 2.7] {
        let first = 1u32 << (f.wide(0) / scale).log2().floor() as u32;
        for of in 0..4 {
            let room = f.steps(of, first) as f32 * scale / f.wide(of);
            assert!(room <= 1.0 && room > 0.25, "{of} at {scale}: {room}");
        }
        assert_eq!(f.steps(0, first), first);
    }
}

/// As if it had asked for some.
fn asks(f: &mut Film, by: u32, most: usize) {
    f.asked_for.push(Asked { id: by, kid: Kid::default(), most, since: std::time::Instant::now(), came: None });
}

/// Others take their place where they are wanted, each time as one step that
/// can be undone; not while the pointer has hold of something, nor if they
/// come when nobody waits any more.
#[test]
fn others_take_their_place() {
    let (mut f, now) = (five(), std::time::Instant::now());
    f.stands([0.0, 0.0, 900.0 + shelf::ROOM, strip::foot(false)]);
    let come = |f: &mut Film, before, reels: Vec<Arc<Reel>>| {
        asks(f, 0, 1);
        assert!(f.takes(Seen::Others { before, reels, by: 0, not: None }, now));
    };
    f.head = 100;
    f.does(Sign::Split, now);
    let second = f.now[1].id;
    come(&mut f, Some(second), vec![other("y.mp4", false), other("z.mp4", false)]);
    assert_eq!(f.now.iter().map(|p| (p.of, p.a, p.b)).collect::<Vec<_>>(), [(0, 0, 100), (1, 0, 300), (2, 0, 300), (0, 100, 300)]);
    assert_eq!((f.head, f.steps.made().len(), f.reels.len(), f.small.len(), f.waves.len()), (100, 2, 3, 3, 3));
    assert!(f.now.iter().map(|p| p.id).collect::<std::collections::HashSet<_>>().len() == 4);
    // The same one again is that one. A place that is gone is the end.
    come(&mut f, Some(777), vec![other("y.mp4", false)]);
    assert_eq!((f.now.last().unwrap().of, f.now.len(), f.reels.len()), (1, 5, 3));
    f.undo(now);
    f.undo(now);
    assert_eq!((f.now.len(), pieces::long(&f.now)), (2, 300));
    f.redo(now);
    assert_eq!(f.now.len(), 4);
    // One that comes up over the other does so no longer, if one is between.
    f.undo(now);
    f.does(Sign::Cross, now);
    assert!(f.now[1].over > 0);
    let second = f.now[1].id;
    come(&mut f, Some(second), vec![other("y.mp4", false)]);
    assert!(f.now.iter().all(|p| p.over == 0) && f.now.len() == 3);
    // Not under the pointer's hand.
    let (was, steps) = (f.now.clone(), f.steps.made().len());
    assert!(f.press(100.0, 60.0, now) && f.pull(120.0, now));
    come(&mut f, None, vec![other("w.mp4", false)]);
    assert!(f.now.len() == was.len() && f.reads());
    f.pull(100.0, now);
    f.release(now);
    assert!(f.now.len() == was.len() + 1 && !f.reads() && f.steps.made().len() == steps + 1);
    // What can't be read changes nothing.
    asks(&mut f, 0, 1);
    let was = f.now.clone();
    assert!(f.takes(Seen::Others { before: None, reels: vec![], by: 0, not: nameless(&["a.txt".into()]) }, now) && f.now == was && !f.reads());
    let names = |n: usize| nameless(&(0..n).map(|i| format!("{i}.txt")).collect::<Vec<_>>()).map(|n| n.1);
    assert_eq!([0, 1, 2, 300].map(names), [None, Some("0.txt".into()), Some("0.txt, 1.txt".into()), Some("0.txt, 1.txt and 298 more".into())]);
    // Left and taken up again: as before, with all of them.
    let cut = f.cut().unwrap();
    let mut again = Film::new("x.mp4".into(), (640, 360), Some(cut), false);
    assert!(again.now == was && again.reels.len() == 4 && !again.marked());
    come(&mut again, None, vec![other("v.mp4", false)]);
    again.forget(now);
    assert!(again.now == was && again.undoes().1);
    // Away from the strip is the end, on it the nearest place.
    f.now = vec![Piece::whole(0, 0, 300), Piece::whole(1, 1, 300)];
    let ends = [(10.0, 50.0), (240.0, 50.0), (660.0, 50.0), (690.0, 50.0), (10.0, -300.0), (920.0, 50.0)].map(|(x, y)| f.between(x, y, now + Duration::from_secs(9)));
    assert_eq!(ends, [0, 1, 1, 2, 2, 2]);
}

/// One with sound comes to a film without: from then on there is a lane and
/// a sign for it, which come up, and the first one is silent beside it.
#[test]
fn one_with_sound_brings_the_lane() {
    let (mut f, mut now) = (five(), std::time::Instant::now());
    f.stands([0.0, 0.0, 900.0 + shelf::ROOM, strip::foot(false)]);
    f.grows(now);
    assert_eq!((f.tall(), f.room(Sign::Mute)), (strip::foot(false), 0.0));
    asks(&mut f, 0, 1);
    f.takes(Seen::Others { before: None, reels: vec![other("y.mp4", true)], by: 0, not: None }, now);
    f.grows(now);
    assert!(f.loud && f.signs().contains(&Sign::Mute) && f.tall() == strip::foot(false));
    f.sized((600, 340), now);
    assert_eq!(f.shown, (640, 360), "not on its way there");
    now += Duration::from_millis(80);
    f.grows(now);
    assert!(f.tall() > strip::foot(false) && f.tall() < strip::foot(true) && f.busy(now));
    now += Duration::from_secs(1);
    f.grows(now);
    assert_eq!((f.tall(), f.room(Sign::Mute)), (strip::foot(true), 1.0));
    // The large picture is smaller now: what there is stays until it is there anew.
    f.shown = (4, 4);
    f.lies = true;
    let at = f.picture().unwrap().at;
    f.sharp = vec![(at, Pic::new(Pixmap::new(4, 2).unwrap()))];
    assert!(f.has(at));
    f.sized((8, 8), now);
    assert!(!f.has(at) && f.best(at, 0).is_some());
    f.keep(at, Pixmap::new(4, 2).unwrap());
    assert!(!f.has(at) && f.sharp.len() == 1);
    let size = f.size(at.0);
    f.keep(at, Pixmap::new(size.0, size.1).unwrap());
    assert!(f.has(at) && f.sharp.len() == 1);
    let g = graph::graph(&f.reels, &f.now, 0, None);
    assert!(g.sound.as_ref().is_some_and(|s| s.contains("anullsrc") && s.contains("[1:a:0]")));
    // Without it there is nothing of that, and the first film is as it was.
    f.undo(now);
    assert!(graph::graph(&f.reels, &f.now, 0, None).sound.is_none());
    assert!(!f.loud && f.signs().contains(&Sign::Mute) && f.busy(now), "it goes as it came");
    f.grows(now + Duration::from_secs(1));
    assert!(f.tall() == strip::foot(false) && !f.signs().contains(&Sign::Mute));
    assert!(f.make(now).is_none());
}

#[test]
fn the_shelf_has_what_take_and_the_bench_made() {
    let is = |n: &str| shelf::ours(std::path::Path::new(n));
    for n in ["2026-12-22-160512_dotshell.mp4", "/a/2026-12-22-160512-2_dotshell.mp4", "2026-12-22-160512_dotshell-cut.mp4", "2026-12-22-160512-12_dotshell-cut-31.mp4", "2026-12-22-160512_dotshell-cut-2-cut-cut-9.mp4"] {
        assert!(is(n), "{n}");
    }
    for n in ["holiday.mp4", "2026-12-22-160512_dotshell.mkv", "2026-12-22-160512_dotshell.mp4.part", "2026-12-22-160512_dotshell-cut-.mp4", "2026-12-22-160512_dotshell-2.mp4", "2026-12-22-160512_dotshell-cut2.mp4", "x2026-12-22-160512_dotshell.mp4", "_dotshell.mp4", "-cut.mp4", ".mp4", "2026-12-22-160512_dotshell-my.mp4"] {
        assert!(!is(n), "{n}");
    }
    let dir = std::env::temp_dir().join(format!("dotshell-shelf-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("2026-12-22-160500_dotshell.mp4")).unwrap();
    let name = |i: u32| dir.join(format!("2026-12-22-16051{i}_dotshell.mp4"));
    let t = std::time::SystemTime::now();
    for i in 0..8 {
        let f = std::fs::File::create(name(i)).unwrap();
        // (By when it was made, not by its name.)
        f.set_modified(t - Duration::from_secs(100 * (i as u64 ^ 1))).unwrap();
    }
    std::fs::write(dir.join("holiday.mp4"), "").unwrap();
    std::os::unix::fs::symlink("/etc/passwd", dir.join("2026-12-23-160512_dotshell.mp4")).unwrap();
    assert_eq!(shelf::last(&dir, &name(0)), [5, 2, 3, 1].map(name).iter().fold(vec![name(4)], |mut v, n| { v.push(n.clone()); v }));
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(shelf::last(&dir, &name(0)).is_empty());
}

/// A click or Enter takes one; Escape and a click beside it put them away,
/// and nothing else is done by that.
#[test]
fn the_shelf_is_open_until_one_is_taken() {
    let (mut f, now) = (five(), std::time::Instant::now());
    let late = now + Duration::from_secs(1);
    let key = |code| Key { code, ch: None, shift: false, ctrl: false, alt: false, logo: false };
    let area = [64.0, 700.0, 1856.0, 700.0 + strip::foot(false)];
    f.stands(area);
    assert!(!f.shelf_key(&key(keys::ESC), now), "it is the bench's");
    let plus = (1856.0 - 10.0, 760.0);
    f.hover(Some(plus), now);
    assert!(f.grips() == Some(Grip::More) && f.press(plus.0, plus.1, now) && f.shelf.open && !f.held());
    let films: Vec<PathBuf> = ["a", "b", "c"].map(PathBuf::from).to_vec();
    // (That of one that was put away before it had come.)
    f.takes(Seen::Shelf(0, films.clone()), now);
    assert!(f.shelf.waits());
    f.takes(Seen::Shelf(1, films.clone()), now);
    f.takes(Seen::Glance { id: 1, i: 0, px: Pixmap::new(96, 54).unwrap(), long: 90 }, now);
    f.takes(Seen::Glance { id: 1, i: 9, px: Pixmap::new(96, 54).unwrap(), long: 90 }, now);
    let was = f.now.clone();
    assert!(f.press(300.0, 760.0, late) && !f.shelf.open && !f.held() && f.now == was && !f.reads());
    // By keys: the newest first.
    f.key(&key(30), late);
    f.takes(Seen::Shelf(2, films.clone()), late);
    for k in [keys::LEFT, keys::LEFT, keys::LEFT, keys::RIGHT] {
        assert!(f.shelf_key(&key(k), late));
    }
    assert!(f.head == 0 && f.shelf_key(&key(keys::ENTER), late) && f.reads() && !f.shelf.open);
    assert!(f.takes(Seen::Others { before: None, reels: vec![], by: 0, not: None }, late));
    f.key(&key(30), late);
    f.takes(Seen::Shelf(3, vec![]), late);
    for k in [keys::LEFT, keys::RIGHT, keys::HOME, keys::END] {
        assert!(f.shelf_key(&key(k), late));
    }
    assert!(f.shelf_key(&key(keys::ESC), late) && !f.shelf.open && !f.shelf_key(&key(keys::ESC), late));
    // Another key is the strip's.
    f.key(&key(30), late);
    f.key(&key(keys::END), late);
    f.key(&key(31), late);
    assert!(!f.shelf.open);
}

/// The pointer's hold may be ended by a key; what waited for that comes then.
/// What is called off does not come, and no more than so many do.
#[test]
fn what_is_on_its_way_comes_or_does_not() {
    let (mut f, now) = (five(), std::time::Instant::now());
    f.stands([0.0, 0.0, 900.0 + shelf::ROOM, strip::foot(false)]);
    let come = |f: &mut Film, by, name: &str| assert!(f.takes(Seen::Others { before: None, reels: vec![other(name, false)], by, not: None }, now));
    assert!(f.press(100.0, 60.0, now) && f.pull(120.0, now));
    asks(&mut f, 7, 1);
    come(&mut f, 7, "y.mp4");
    assert!(f.now.len() == 1 && f.reads());
    f.settle(now);
    f.grows(now);
    assert!(f.now.len() == 2 && !f.reads());
    // Called off, and it comes all the same.
    asks(&mut f, 8, 1);
    assert!(f.calls_off() && !f.calls_off());
    come(&mut f, 8, "z.mp4");
    assert!(f.now.len() == 2 && !f.reads());
    // Those on their way take room; those that were undone do not.
    assert_eq!(f.room_for(), MANY - 2);
    asks(&mut f, 9, 5);
    assert_eq!(f.room_for(), MANY - 7);
    f.calls_off();
    f.undo(now);
    assert_eq!((f.room_for(), f.reels.len()), (MANY - 1, 2));
    // In the order they were asked for.
    asks(&mut f, 10, 1);
    asks(&mut f, 11, 1);
    come(&mut f, 11, "b.mp4");
    assert_eq!(f.now.len(), 1);
    come(&mut f, 10, "a.mp4");
    let names: Vec<_> = f.now.iter().map(|p| f.reels[p.of].path.clone()).collect();
    assert_eq!(names[1..], [PathBuf::from("a.mp4"), "b.mp4".into()]);
    f.undo(now);
    // After the piece one is in.
    f.head = 0;
    assert_eq!(f.after(), Some(f.now[1].id));
    f.head = pieces::long(&f.now);
    assert_eq!(f.after(), None);
    // Nothing on the shelf yet: its keys do nothing.
    f.shelf.open = true;
    let key = |code| Key { code, ch: None, shift: false, ctrl: false, alt: false, logo: false };
    for code in [keys::RIGHT, keys::END, keys::LEFT, keys::HOME] {
        assert!(f.shelf_key(&key(code), now));
    }
}

/// Until there is a picture of the one that came, what was there stands; and
/// where one comes up over another there is black beside it, not under it.
#[test]
fn what_was_there_stands_until_there_is_another() {
    let (mut f, now) = (five(), std::time::Instant::now());
    let plain = |w, h, c: [u8; 4]| Pic::new(Pixmap::from_vec(c.repeat((w * h) as usize), tiny_skia::IntSize::from_wh(w, h).unwrap()).unwrap());
    let red = [200, 0, 0, 255];
    f.shown = (16, 8);
    f.sharp = vec![((0, f.reels[0].picture(299)), plain(16, 8, red))];
    f.head = 299;
    let seen = |f: &mut Film| {
        let mut cv = Canvas::new(16, 8).unwrap();
        f.draw(&mut cv, [0.0, 0.0, 16.0, 8.0], 1.0, now);
        let p = cv.pixmap().unwrap().data().to_vec();
        [[p[0], p[1], p[2]], [p[32], p[33], p[34]]]
    };
    assert_eq!(seen(&mut f), [[200, 0, 0]; 2]);
    asks(&mut f, 0, 1);
    f.takes(Seen::Others { before: None, reels: vec![other("y.mp4", false)], by: 0, not: None }, now);
    assert_eq!((f.head, seen(&mut f)), (300, [[200, 0, 0]; 2]));
    // One that was played stands as well.
    f.still = Some((5, plain(16, 8, [0, 90, 0, 255])));
    f.passes();
    assert_eq!(seen(&mut f), [[0, 90, 0]; 2]);
    // It is there: narrow, with black beside it.
    f.sharp.push(((1, f.reels[1].picture(0)), plain(8, 8, [0, 0, 200, 255])));
    assert_eq!(seen(&mut f), [[0, 0, 0], [0, 0, 200]]);
    assert!(f.former.is_none());
}
