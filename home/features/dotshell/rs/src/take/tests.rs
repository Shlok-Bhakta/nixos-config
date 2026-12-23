use super::marks::{ring, sides, Marks, WIDE};
use super::reel::{fit, Do, Ev, How, Phase, Reel};
use crate::contact::{Ask, Print, PrintView};
use crate::gfx::Canvas;
use crate::osd::paint::Masks;
use crate::state::State;
use crate::theme::RED;
use crate::ui::text::Text;
use crate::view::{Cx, Out, Pointer, View, BTN_LEFT};
use std::time::{Duration, Instant};
use tiny_skia::Pixmap;

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn reel() -> Reel {
    Reel { id: 1, monitor: "A".into(), area: [0, 0, 64, 64], px: (64, 64), k: 1.0, sound: None, deaf: false, mic: false, place: [0.0, 0.0, 64.0, 64.0], size: (1920.0, 1080.0), phase: Phase::Clearing, how: None, since: None, until: None }
}

/// All that comes of these, one after the other.
fn run(evs: &[Ev]) -> (Reel, Vec<Do>) {
    let (mut r, t) = (reel(), Instant::now());
    let did = evs.iter().map(|e| r.step(*e, t)).filter(|d| *d != Do::Nothing).collect();
    (r, did)
}

#[test]
fn nothing_films_before_the_screen_is_clear() {
    let mut r = reel();
    let now = Instant::now();
    for ev in [Ev::Picture, Ev::Exit, Ev::Slow] {
        assert_eq!(r.step(ev, now), Do::Nothing);
        assert!(!r.runs() && r.phase == Phase::Clearing);
    }
    assert_eq!(run(&[Ev::Clear, Ev::Clear]).1, [Do::Start(How::Gpu)]);
}

#[test]
fn it_can_be_ended_at_any_time() {
    use Ev::*;
    // Before there is a recorder: none starts, whatever the compositor says.
    assert_eq!(run(&[End, Clear]).1, [Do::Drop]);
    // While it starts: it is stopped, and never tried again on the other one,
    // even if its first picture comes on its way out.
    let start = Do::Start(How::Gpu);
    assert_eq!(run(&[Clear, End, Exit]).1, [start, Do::Stop, Do::Drop]);
    let (r, did) = run(&[Clear, End, Picture, Exit]);
    assert!(did == [start, Do::Stop, Do::Drop] && !r.runs());
    // Twice is once.
    assert_eq!(run(&[Clear, Picture, End, End, End, Exit]).1, [start, Do::Show, Do::Stop, Do::Finish { broke: false }]);
    // It does not listen.
    assert_eq!(run(&[Clear, Picture, End, Slow, Exit]).1, [start, Do::Show, Do::Stop, Do::Kill, Do::Finish { broke: false }]);
}

#[test]
fn one_that_dies_is_never_taken_for_one_that_films() {
    use Ev::*;
    let (gpu, cpu) = (Do::Start(How::Gpu), Do::Start(How::Cpu));
    // It would not start: the other one does; or neither.
    let (r, did) = run(&[Clear, Exit, Picture]);
    assert!(did == [gpu, cpu, Do::Show] && r.how == Some(How::Cpu));
    let (r, did) = run(&[Clear, Slow, Exit, Slow, Exit]);
    assert!(did == [gpu, Do::Kill, cpu, Do::Kill, Do::Fail] && !r.runs());
    // Once it filmed, what there is of it is a film.
    let (r, did) = run(&[Clear, Picture, Exit]);
    assert!(did == [gpu, Do::Show, Do::Finish { broke: true }] && r.phase != Phase::Filming);
}

/// Anything, in any order: there is a film exactly if there were pictures,
/// and only one end.
#[test]
fn it_always_ends_once() {
    let mut seed = 7u32;
    let mut dice = |n: u32| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 16) % n
    };
    for _ in 0..20_000 {
        let (mut r, t) = (reel(), Instant::now());
        // A child there is, or is not, as Start and Exit have it.
        let (mut child, mut asked) = (false, false);
        let mut steps = 0;
        let end = loop {
            let ev = match dice(5) {
                0 => Ev::Clear,
                1 if child => Ev::Picture,
                2 if child => Ev::Exit,
                3 => Ev::End,
                4 => Ev::Slow,
                _ => continue,
            };
            child &= ev != Ev::Exit;
            steps += 1;
            assert!(steps < 500);
            match r.step(ev, t) {
                Do::Start(_) => {
                    assert!(!child && !asked, "one at a time, and none once it was to end");
                    child = true;
                }
                Do::Stop => asked = true,
                d @ (Do::Drop | Do::Fail | Do::Finish { .. }) => break d,
                _ => {}
            }
        };
        assert!(!child, "no recorder is left");
        assert_eq!(matches!(end, Do::Finish { .. }), r.runs());
    }
}

/// What cannot film with sound films without, once, on either recorder.
#[test]
fn a_film_is_worth_more_than_its_sound() {
    use Ev::*;
    let (gpu, cpu) = (Do::Start(How::Gpu), Do::Start(How::Cpu));
    let run = |deaf_at: Option<usize>, evs: &[Ev]| {
        let (mut r, t) = (Reel { sound: Some("a.monitor".into()), ..reel() }, Instant::now());
        let mut did = vec![];
        for (i, e) in evs.iter().enumerate() {
            if deaf_at == Some(i) {
                r.heard();
            }
            did.push(r.step(*e, t));
        }
        did.retain(|d| *d != Do::Nothing);
        // (Whatever is made a film of now has no microphone in it.)
        assert!(!r.mic || r.sound.is_none() || r.since.is_none());
        (did, r.sound.is_some(), r.deaf)
    };
    assert_eq!(run(None, &[Clear, Exit, Picture]), (vec![gpu, cpu, Do::Show], true, false));
    assert_eq!(run(None, &[Clear, Exit, Exit, Picture]), (vec![gpu, cpu, gpu, Do::Show], false, true));
    assert_eq!(run(None, &[Clear, Exit, Exit, Exit, Exit]).0, [gpu, cpu, gpu, cpu, Do::Fail]);
    // It was led to a microphone: no other is tried with sound.
    assert_eq!(run(Some(1), &[Clear, Exit, Picture]), (vec![gpu, gpu, Do::Show], false, true));
    // Its first picture was on its way already: that film is over, silent.
    let broke = Do::Finish { broke: true };
    assert_eq!(run(Some(1), &[Clear, Picture, Exit]), (vec![gpu, Do::Show, broke], false, true));
    assert_eq!(run(Some(2), &[Clear, Picture, Exit]), (vec![gpu, Do::Show, broke], false, true));
    assert_eq!(run(Some(3), &[Clear, Picture, End, Exit]), (vec![gpu, Do::Show, Do::Stop, Do::Finish { broke: false }], false, true));
    // Told to end meanwhile, none begins again.
    assert_eq!(run(Some(2), &[Clear, End, Exit]).0, [gpu, Do::Stop, Do::Drop]);
}

/// A recorder hears only what it is told by name, an output's monitor; and
/// without sound it is asked as it always was, to the letter.
#[test]
fn a_recorder_is_asked_for_sound_only_by_name() {
    let said = |how, sound: Option<&str>| {
        let r = Reel { sound: sound.map(Into::into), area: [10, 20, 640, 360], px: (640, 360), ..reel() };
        let c = super::child::command(how, &r, 9);
        c.get_args().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>()
    };
    let (gpu, cpu) = (said(How::Gpu, None), said(How::Cpu, None));
    assert_eq!(gpu, ["-v", "--codec", "avc", "--ffmpeg-muxer", "matroska", "--max-fps", "60", "--gop-size", "60", "-b", "375000 B", "-g", "10,20 640x360", "-f", "pipe:9"]);
    let filter = "scale=out_range=tv:out_color_matrix=bt709,format=yuv420p,fps=60,mpdecimate=max=5:hi=0:lo=0:frac=0";
    assert_eq!(cpu, ["-o", "A", "-g", "10,20 640x360", "-m", "matroska", "-c", "libx264", "-x", "yuv420p", "-F", filter, "-p", "preset=veryfast", "-p", "tune=zerolatency", "-p", "crf=20", "-p", "g=60", "-f", "pipe:9"]);
    for (how, plain) in [(How::Gpu, gpu), (How::Cpu, cpu)] {
        let aloud = said(how, Some("out.monitor"));
        let more: Vec<_> = aloud.iter().filter(|a| !plain.contains(a)).collect();
        assert!(plain.iter().all(|a| aloud.contains(a)) && aloud.iter().any(|a| a.ends_with("out.monitor")), "{more:?}");
    }
}

#[test]
fn its_time_stands_still_once_it_ends() {
    let (mut r, t) = (reel(), Instant::now());
    r.step(Ev::Clear, t);
    assert_eq!(r.long(t + ms(500)), ms(0));
    r.step(Ev::Picture, t + ms(500));
    assert_eq!(r.long(t + ms(2500)), ms(2000));
    r.step(Ev::End, t + ms(3500));
    assert_eq!(r.long(t + ms(9000)), ms(3000));
}

#[test]
fn a_film_has_even_sides_and_whole_corners() {
    let full = (1920.0, 1080.0);
    // As it was drawn, if that will do.
    assert_eq!(fit([100, 50, 640, 420], (1920, 1080), full), ([100, 50, 640, 420], (640, 420)));
    assert_eq!(fit([0, 0, 1920, 1080], (1920, 1080), full), ([0, 0, 1920, 1080], (1920, 1080)));
    // One less, never one more: nothing that was left out is in it.
    assert_eq!(fit([101, 51, 641, 421], (1920, 1080), full), ([101, 51, 640, 420], (640, 420)));
    // Too small: round where it was, and on the screen.
    assert_eq!(fit([500, 500, 4, 4], (1920, 1080), full), ([470, 470, 64, 64], (64, 64)));
    assert_eq!(fit([1918, 0, 2, 2], (1920, 1080), full), ([1856, 0, 64, 64], (64, 64)));
    for (px, k) in [((1920u32, 1080u32), 1.0f32), ((2560, 1440), 1.25), ((2880, 1800), 1.5), ((3840, 2160), 2.0), ((2256, 1504), 1.333_333_4), ((1366, 768), 1.0)] {
        let size = ((px.0 as f32 / k).round(), (px.1 as f32 / k).round());
        for i in 0..400u32 {
            let (x, y) = (i * 7 % (px.0 - 1), i * 5 % (px.1 - 1));
            let cut = [x, y, 1 + i * 13 % (px.0 - x), 1 + i * 11 % (px.1 - y)];
            let ([ax, ay, w, h], even) = fit(cut, px, size);
            assert!(even.0 % 2 == 0 && even.1 % 2 == 0 && even.0 >= 64 && even.1 >= 64, "{cut:?} {even:?}");
            assert!(ax >= 0 && ay >= 0 && (ax + w) as f32 <= size.0 && (ay + h) as f32 <= size.1, "{cut:?} {k}");
        }
    }
}

/// Neither a surface nor a dot of ours is over what is filmed.
#[test]
fn the_marks_are_outside() {
    let size = (400.0, 300.0);
    let mask = Masks::new(6);
    let all = [[100.0, 80.0, 300.0, 200.0], [0.0, 80.0, 101.0, 145.0], [3.0, 5.0, 395.0, 297.0], [0.0, 0.0, 400.0, 300.0]];
    for (r, n) in all.into_iter().zip([4, 3, 2, 0]) {
        let s = sides(r, size);
        assert_eq!(s.len(), n, "{r:?}");
        for (i, a) in s.iter().enumerate() {
            assert!(a[2] <= r[0] || a[0] >= r[2] || a[3] <= r[1] || a[1] >= r[3], "{a:?} over {r:?}");
            assert!(a[0] >= 0.0 && a[1] >= 0.0 && a[2] <= size.0 && a[3] <= size.1 && a[2] > a[0] && a[3] > a[1]);
            assert!(s[..i].iter().all(|b| a[2] <= b[0] || a[0] >= b[2] || a[3] <= b[1] || a[1] >= b[3]), "nor over each other");
        }
        let mut cv = Canvas::Cpu(Pixmap::new(400, 300).unwrap());
        ring(&mut cv, &mask, r, (0.0, 0.0), 1.0, |_| RED);
        let p = cv.pixmap().unwrap();
        for y in 0..300 {
            for x in 0..400 {
                let (fx, fy) = (x as f32, y as f32);
                let inside = fx >= r[0] && fx < r[2] && fy >= r[1] && fy < r[3];
                let near = fx >= r[0] - WIDE && fx < r[2] + WIDE && fy >= r[1] - WIDE && fy < r[3] + WIDE;
                assert_eq!(p.pixel(x, y).unwrap().alpha() == 0, inside || !near, "{x},{y} of {r:?}");
            }
        }
    }
}

#[test]
fn the_box_shows_what_will_be_filmed() {
    use crate::contact::select::{promise, way, Field};
    let f = |size, px| Field { monitor: "A".into(), size, px, aims: vec![], full: false, lattice: crate::ui::flow::Glide::still(1.0) };
    let one = f((1920.0, 1080.0), (1920, 1080));
    // One line of text: more than that is filmed, and it says so.
    let line = one.cut((300.0, 400.0), (499.0, 411.0));
    assert_eq!(promise(&one, line, false), ([300.0, 400.0, 500.0, 412.0], (200, 12)));
    assert_eq!(promise(&one, line, true), ([300.0, 374.0, 500.0, 438.0], (200, 64)));
    // Dragged, it stays where it was begun, whichever way it goes.
    assert_eq!(promise(&one, one.strip((300.0, 400.0), (310.0, 402.0), (false, false)), true).0, [300.0, 400.0, 364.0, 464.0]);
    assert_eq!(promise(&one, one.strip((300.0, 400.0), (290.0, 398.0), (true, true)), true).0, [237.0, 337.0, 301.0, 401.0]);
    assert_eq!(promise(&one, one.strip((300.0, 400.0), (500.0, 600.0), (false, false)), true).0, promise(&one, one.cut((300.0, 400.0), (500.0, 600.0)), true).0);
    // (At the screen's end there is only one way.)
    assert_eq!(promise(&one, one.strip((1900.0, 400.0), (1910.0, 402.0), (false, false)), true).0, [1856.0, 400.0, 1920.0, 464.0]);
    // Along a line with an unsteady hand it stays on its side of it.
    let mut back = way(400.0, 401.0, false, true);
    let tops: Vec<f32> = [401.0, 399.0, 397.0, 402.0, 398.0].map(|y| { back = way(400.0, y, back, false); promise(&one, one.strip((300.0, 400.0), (500.0, y), (false, back)), true).0[1] }).into();
    assert!(tops.iter().all(|t| *t == 400.0), "{tops:?}");
    assert!(way(400.0, 391.0, false, false) && way(400.0, 399.0, false, true) && way(400.0, 407.0, true, false) && !way(400.0, 409.0, true, false));
    // For any box on any screen it is what the recorder is asked for.
    for f in [one, f((1280.0, 720.0), (1920, 1080))] {
        for i in 0..400u32 {
            let cut = [i * 7 % 1500, i * 13 % 900, 1 + i * 31 % 400, 1 + i * 17 % 180];
            let ([x, y, w, h], px) = fit(cut, f.px, f.size);
            assert_eq!(promise(&f, cut, true), ([x as f32, y as f32, (x + w) as f32, (y + h) as f32], px));
        }
    }
}

/// What was found to have a microphone in it is a film without any sound,
/// even if this shell was gone before it was one.
#[test]
fn what_a_microphone_heard_is_in_no_film() {
    use super::child::{aloud, discard, finish, hush, recover};
    use std::process::{Command, Stdio};
    let run = |c: &mut Command| c.stdin(Stdio::null()).stderr(Stdio::null()).output().ok().filter(|o| o.status.success()).map(|o| o.stdout);
    if run(Command::new("ffmpeg").arg("-version")).is_none() {
        return eprintln!("(no ffmpeg here: not tested)");
    }
    let d = std::env::temp_dir().join(format!("dotshell-hush-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let raw = d.join("2026-12-22-160512_dotshell.mkv");
    let film = raw.with_extension("mp4");
    let make = || {
        run(Command::new("ffmpeg").args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc=s=64x64:r=10:d=0.5", "-f", "lavfi", "-i", "sine=d=0.5", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-f", "matroska"]).arg(&raw)).expect("a film");
    };
    let sounds = |f: &std::path::Path| {
        let all = run(Command::new("ffprobe").args(["-v", "error", "-show_entries", "stream=codec_type", "-of", "csv=p=0"]).arg(f)).unwrap();
        let all = String::from_utf8(all).unwrap();
        assert!(all.contains("video"), "{all}");
        all.contains("audio")
    };
    let left = || std::fs::read_dir(&d).unwrap().count();
    make();
    assert!(aloud(&raw));
    recover(&raw);
    assert!(sounds(&film) && left() == 1);
    // Made before the shell was gone, but what it was made of was still there.
    make();
    std::fs::copy(&raw, &film).unwrap();
    recover(&raw);
    assert!(!raw.exists() && left() == 1);
    std::fs::remove_file(&film).unwrap();
    // (One without any says so.)
    run(Command::new("ffmpeg").args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc=s=64x64:r=10:d=0.5", "-c:v", "libx264", "-f", "matroska"]).arg(&raw)).unwrap();
    assert!(!aloud(&raw));
    make();
    hush(&raw);
    recover(&raw);
    assert!(!sounds(&film) && left() == 1);
    // One that was made already: what the recorder wrote does not stay.
    make();
    hush(&raw);
    assert!(finish(&raw, None, None, None, false).is_none());
    recover(&raw);
    assert!(!sounds(&film) && left() == 1);
    // It can't be said: there is nothing to say it of.
    make();
    std::fs::create_dir(raw.with_extension("hush")).unwrap();
    hush(&raw);
    assert!(!raw.exists());
    discard(&raw);
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn no_film_takes_the_place_of_another() {
    let d = std::env::temp_dir().join(format!("dotshell-take-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    // (Its name has the second in it; two of them do, at most.)
    let a = super::child::fresh(&d);
    std::fs::write(&a, "a").unwrap();
    let b = super::child::fresh(&d);
    assert_ne!(a, b);
    // One that is an mp4 already counts as well.
    std::fs::write(b.with_extension("mp4"), "b").unwrap();
    let c = super::child::fresh(&d);
    assert!(c != a && c != b);
    assert!([&a, &b, &c].iter().all(|p| p.to_string_lossy().ends_with("_dotshell.mkv")));
    // What is not ours is left alone when the shell starts.
    assert!([&a, &b, &c].iter().all(|p| super::child::ours(p)));
    for not in ["meeting_dotshell.mkv", "2026-12-22-160512_dotshell.mp4", "2026-12-22-160512-_dotshell.mkv", "2026-12-22-160512x_dotshell.mkv", "_dotshell.mkv"] {
        assert!(!super::child::ours(&d.join(not)), "{not}");
    }
    // One that ended before its first picture is no film.
    std::fs::write(&c, b"\x1a\x45\xdf\xa3 matroska and no more").unwrap();
    assert!(!super::child::begun(&c));
    std::fs::write(&c, b"\x1a\x45\xdf\xa3 matroska \x1f\x43\xb6\x75").unwrap();
    assert!(super::child::begun(&c));
    // Whose it is when nobody knows any more: its colours hang on it.
    assert_eq!(super::child::whose(&c), Some(How::Gpu));
    std::fs::write(&c, b"\x1a\x45\xdf\xa3 Lavc62 libx264 \x1f\x43\xb6\x75").unwrap();
    assert_eq!(super::child::whose(&c), Some(How::Cpu));
    std::fs::remove_file(&c).unwrap();
    assert!(!super::child::begun(&c));
    // Into the trash and out of it, twice under one name.
    let film = d.join("a film.mp4");
    let data = d.join("share");
    for (n, name) in ["a film.mp4", "2-a film.mp4"].into_iter().enumerate() {
        std::fs::write(&film, [n as u8]).unwrap();
        let to = super::child::trash(&film, &data, "2026-01-02T03:04:00").unwrap();
        assert_eq!((to.as_path(), std::fs::read(&to).unwrap()), (data.join("Trash/files").join(name).as_path(), vec![n as u8]));
        assert!(!film.exists());
        let note = std::fs::read_to_string(data.join("Trash/info").join(format!("{name}.trashinfo"))).unwrap();
        assert!(note.starts_with("[Trash Info]\nPath=/") && note.contains("a%20film.mp4\nDeletionDate=2026-01-02T03:04:00\n"), "{note}");
    }
    // What cannot be thrown away is still there, and has left no note.
    assert!(super::child::trash(&film, &data, "").is_err());
    assert_eq!(std::fs::read_dir(data.join("Trash/info")).unwrap().count(), 2);
    std::fs::remove_dir_all(&d).unwrap();
}

struct Desk {
    st: State,
    text: Text,
    now: Instant,
    v: PrintView,
}

impl Desk {
    /// A film's print in its corner: `n` pictures, each its own grey.
    fn new(n: u8) -> Desk {
        let now = Instant::now();
        let (w, h) = Print::photo((640.0, 420.0));
        let frames = (0..n)
            .map(|i| {
                let mut p = Pixmap::new(w as u32, h as u32).unwrap();
                p.fill(tiny_skia::Color::from_rgba8(20 + i * 40, 20 + i * 40, 20 + i * 40, 255));
                p
            })
            .collect();
        let mut p = Print::film("A", (1920.0, 1080.0), [300.0, 200.0, 940.0, 620.0], frames).unwrap();
        p.born = Some(now);
        let v = PrintView::new(&p);
        let mut st = State::default();
        st.contact.print = Some(p);
        Desk { st, text: Text::default(), now: now + ms(440), v }
    }
    fn with(&mut self, f: impl FnOnce(&mut PrintView, &mut Cx)) -> Vec<Ask> {
        let mut out = vec![];
        f(&mut self.v, &mut Cx { st: &mut self.st, text: &mut self.text, out: &mut out, now: self.now, screen_w: 1920.0, screen_h: 1080.0 });
        out.into_iter().filter_map(|o| if let Out::Contact(a) = o { Some(a) } else { None }).collect()
    }
    fn does(&mut self, ev: Pointer) -> Vec<Ask> {
        self.with(|v, cx| v.pointer(cx, &ev))
    }
    /// After so long: the middle of its picture, how many of its dots are
    /// red, and what it asks for.
    fn look(&mut self, after: u64) -> (u8, usize, Vec<Ask>) {
        self.now += ms(after);
        let (mut w, mut h) = (0, 0);
        self.with(|v, cx| (w, h) = v.size(cx));
        let mut cv = Canvas::Cpu(Pixmap::new(w, h).unwrap());
        let asks = self.with(|v, cx| v.draw(cx, &mut cv));
        let p = cv.pixmap().unwrap();
        let red = p.pixels().iter().filter(|c| c.red() as i32 > c.green() as i32 + 60).count();
        (p.pixel(w / 2, h / 2).unwrap().red(), red, asks)
    }
}

const DOWN: Pointer = Pointer::Press { x: 60.0, y: 70.0, button: BTN_LEFT };
const UP: Pointer = Pointer::Release { x: 60.0, y: 70.0, button: BTN_LEFT };

#[test]
fn only_a_hold_to_the_end_throws_it_away() {
    // A click has it on the clipboard.
    let mut d = Desk::new(1);
    d.does(DOWN);
    let (_, red, asks) = d.look(100);
    assert!(red == 0 && asks.is_empty());
    assert_eq!(d.does(UP), [Ask::Save]);
    // Let go of half-way: nothing at all, and the red goes.
    d.does(DOWN);
    let (_, some, _) = d.look(500);
    let (_, more, asks) = d.look(200);
    assert!(some > 0 && more > some && asks.is_empty(), "{some} {more}");
    assert!(d.does(UP).is_empty());
    assert_eq!(d.look(130).1, 0);
    // Slid off it, or pulled away with: no.
    d.does(DOWN);
    d.look(700);
    d.does(Pointer::Leave);
    assert!(d.look(400).2.is_empty());
    d.does(Pointer::Enter(60.0, 70.0));
    d.does(DOWN);
    d.look(700);
    assert!(matches!(d.does(Pointer::Motion(90.0, 70.0))[..], [Ask::Drag(..)]));
    assert!(d.look(400).2.is_empty());
    // To the end: once, and letting go is no click.
    d.does(DOWN);
    assert!(d.look(790).2.is_empty());
    assert_eq!(d.look(20).2, [Ask::Toss]);
    assert!(d.look(20).2.is_empty() && d.does(UP).is_empty());
    // To the end, but let go of before that was drawn: it counts.
    let mut d = Desk::new(1);
    d.does(DOWN);
    d.look(700);
    d.now += ms(120);
    assert_eq!(d.does(UP), [Ask::Toss]);
    assert!(d.look(20).2.is_empty());
}

#[test]
fn it_plays_under_the_pointer_and_is_still_without() {
    let grey = |n: u8, d: &Desk| {
        let q = d.st.contact.print.as_ref().unwrap().film.as_ref().unwrap().frames[0].clone();
        (0..n).map(|i| { let mut p = Pixmap::new(q.width(), q.height()).unwrap(); p.fill(tiny_skia::Color::from_rgba8(40 + i * 30, 40 + i * 30, 40 + i * 30, 255)); p }).collect::<Vec<_>>()
    };
    let mut d = Desk::new(1);
    let first = d.look(0).0;
    d.does(Pointer::Enter(60.0, 70.0));
    // Its pictures are not there yet, and then too few to be a film.
    assert_eq!(d.look(500).0, first);
    let few = grey(3, &d);
    d.st.contact.print.as_mut().unwrap().plays(few, d.now);
    assert_eq!((d.look(130).0, d.look(130).0), (first, first));
    // They come with the pointer on it: from the first one on.
    let six = grey(6, &d);
    d.st.contact.print.as_mut().unwrap().plays(six, d.now);
    let seen: Vec<u8> = (0..6).map(|i| d.look(if i == 0 { 10 } else { 125 }).0).collect();
    assert!(seen[0] == 40 && seen.windows(2).all(|w| w[1] > w[0]), "{seen:?}");
    // It rests on the last one, and begins again.
    assert_eq!(d.look(600).0, seen[5]);
    assert_eq!(d.look(125).0, seen[0]);
    // It goes on from where it was, and does not run while nobody looks.
    let at = d.look(125).0;
    d.does(Pointer::Leave);
    assert_eq!(d.look(700).0, at);
    d.look(200);
    assert!(!d.v.animating(d.now), "it stands still");
    d.does(Pointer::Enter(60.0, 70.0));
    assert_eq!(d.look(60).0, at);
    // Carried off and back, with the pointer elsewhere: still.
    let p = d.st.contact.print.as_mut().unwrap();
    p.lift(true, d.now);
    p.lift(false, d.now + ms(300));
    d.look(600);
    let at = d.look(10).0;
    assert_eq!((d.look(200).0, d.look(200).0), (at, at));
}

#[test]
fn what_could_not_be_thrown_away_is_as_it_was() {
    let mut d = Desk::new(1);
    d.does(DOWN);
    d.look(700);
    assert_eq!(d.look(110).2, [Ask::Toss]);
    d.st.contact.print.as_mut().unwrap().kept(d.now);
    assert!(d.does(UP).is_empty());
    d.look(130);
    d.does(DOWN);
    d.look(300);
    assert_eq!(d.does(UP), [Ask::Save], "a slow click is one");
}

/// A screen that is filmed whole has no ring; when the bar's sign is covered
/// too, there is the lamp, and only then.
#[test]
fn nothing_films_unseen() {
    let mut st = State::demo();
    let (mut text, mut now) = (Text::default(), Instant::now());
    let whole = [0.0, 0.0, 1920.0, 1080.0];
    assert!(super::marks::sides(whole, (1920.0, 1080.0)).is_empty());
    st.take.marks = Some(Marks::new(whole, now));
    let mut v = super::marks::LampView::new();
    let mut look = |st: &mut State, now| {
        let mut cv = Canvas::Cpu(Pixmap::new(11, 11).unwrap());
        v.draw(&mut Cx { st, text: &mut text, out: &mut vec![], now, screen_w: 1920.0, screen_h: 1080.0 }, &mut cv);
        let p = cv.pixmap().unwrap().pixel(5, 5).unwrap();
        (p.alpha(), p.red() as i32 - p.green() as i32, v.animating(now))
    };
    assert_eq!(look(&mut st, now).0, 0);
    st.take.marks.as_mut().unwrap().covered(true, now);
    st.take.marks.as_mut().unwrap().on(now);
    now += ms(200);
    let (there, red, moves) = look(&mut st, now);
    assert!(there > 220 && red > 80 && !moves, "{there} {red} {moves}");
    st.take.marks.as_mut().unwrap().covered(false, now);
    assert_eq!(look(&mut st, now + ms(200)).0, 0);
}

#[test]
fn a_film_says_what_it_takes_to_play_it() {
    use super::child::level;
    assert_eq!([(64, 64), (1920, 1080), (2560, 1440), (3840, 2160), (7680, 4320)].map(level), ["4.2", "4.2", "5.1", "5.2", "6.2"]);
}

/// The bar tells for how long, in the sign that says the screen is seen; a
/// click there ends it. Of others' looking it cannot.
#[test]
fn a_click_on_the_bars_sign_ends_it() {
    let clicks = |film: Option<(String, bool)>, cuts: Option<u32>| {
        let mut st = State::demo();
        st.bar.privacy = [false, false, film.is_some()];
        (st.bar.film, st.bar.cuts) = (film, cuts);
        let (mut text, mut bar, now) = (Text::default(), crate::bar::BarView::new("DEMO".into()), Instant::now());
        let mut out = vec![];
        let mut cv = Canvas::Cpu(Pixmap::new(1920, crate::bar::HEIGHT).unwrap());
        let mut cx = Cx { st: &mut st, text: &mut text, out: &mut out, now, screen_w: 1920.0, screen_h: 1080.0 };
        bar.draw(&mut cx, &mut cv);
        let mut all = [(0, 0); 3];
        for x in 1000..1920 {
            cx.out.clear();
            bar.pointer(&mut cx, &Pointer::Press { x: x as f32, y: 16.0, button: BTN_LEFT });
            bar.pointer(&mut cx, &Pointer::Release { x: x as f32, y: 16.0, button: BTN_LEFT });
            let k = cx.out.iter().find_map(|o| match o {
                Out::Take => Some(0),
                Out::Unwrite => Some(1),
                Out::Panel(p, _) if p == "Settings" => Some(2),
                _ => None,
            });
            if let Some(k) = k {
                all[k] = (if all[k].1 == 0 { x } else { all[k].0 }, x);
            }
        }
        all
    };
    let wide = |(a, b): (i32, i32)| b - a;
    let film = || Some(("0:07".to_string(), false));
    let none = clicks(None, None);
    assert_eq!((none[0], none[1]), ((0, 0), (0, 0)));
    let filmed = clicks(film(), None);
    assert!((50..200).contains(&wide(filmed[0])) && filmed[1] == (0, 0), "{filmed:?}");
    // A film that is written has its own place and click, always the same;
    // nothing else moves for it. While one is filmed only that is said.
    let cut = clicks(None, Some(0));
    assert!((50..200).contains(&wide(cut[1])) && cut[0] == (0, 0), "{cut:?}");
    assert!([7, 11, 48, 99, 100].iter().all(|n| clicks(None, Some(*n)) == cut));
    assert!(cut[2] == none[2] && none[2].1 > 0, "{cut:?} {none:?}");
    assert_eq!(clicks(film(), Some(48)), filmed);
}

/// A GPU's encoder may write pictures out of their order. Every one keeps
/// its time.
#[test]
fn pictures_out_of_order_keep_their_time() {
    let has = |n: &str| std::process::Command::new(n).arg("-version").output().is_ok_and(|o| o.status.success());
    if !has("ffmpeg") || !has("ffprobe") {
        return;
    }
    let dir = std::env::temp_dir().join(format!("dotshell-order-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let raw = dir.join(".a.take.mkv");
    let made = std::process::Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=s=64x64:r=60:d=0.5", "-c:v", "libx264", "-bf", "3", "-pix_fmt", "yuv420p"])
        .arg(&raw)
        .status();
    assert!(made.unwrap().success());
    let film = super::child::finish(&raw, Some(ms(500)), None, Some((64, 64)), false);
    let out = std::process::Command::new("ffprobe").args(["-v", "error", "-select_streams", "v:0", "-show_entries", "frame=pts_time", "-of", "csv=p=0"]).arg(film.as_ref().unwrap()).output().unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let at: Vec<i32> = String::from_utf8_lossy(&out.stdout).lines().filter_map(|l| l.trim_matches(',').parse::<f32>().ok()).map(|t| (t * 60.0).round() as i32).collect();
    assert_eq!(at, (0..30).collect::<Vec<_>>());
}

/// What the print shows could not be written. It plays nothing, and until it
/// is written says that it owes; then it is a film like any other.
#[test]
fn a_print_whose_film_could_not_be_made_owes_it() {
    let mut d = Desk::new(1);
    let print = |d: &mut Desk| d.st.contact.print.take().unwrap();
    let mut p = print(&mut d);
    assert!(!p.owes());
    p.film.as_mut().unwrap().cut = Some(crate::bench::film::Cut { reels: vec![], steps: Default::default(), due: false });
    let works = || Some(crate::contact::print::Works { id: 1, far: 0.5, kid: Default::default() });
    p.film.as_mut().unwrap().works = works();
    assert!(p.works() && !p.owes());
    p.worked(false);
    assert!(!p.works(), "it is not at work for ever");
    assert!(p.owes() && p.saved == crate::contact::Saved::Failed);
    p.film.as_mut().unwrap().works = works();
    p.worked(true);
    assert!(!p.works() && !p.owes() && p.saved == crate::contact::Saved::No);
}

/// One that was cut and begins in black: at rest it shows what the bench gave
/// it, before its film is there and after. Under the pointer it plays.
#[test]
fn a_film_that_begins_in_black_has_no_black_print() {
    let mut d = Desk::new(1);
    let now = d.now;
    let p = d.st.contact.print.as_mut().unwrap();
    let (w, h) = p.photo_size();
    let plain = |n: u8| {
        let mut p = Pixmap::new(w, h).unwrap();
        p.fill(tiny_skia::Color::from_rgba8(n, n, n, 255));
        p
    };
    p.film.as_mut().unwrap().cut = Some(crate::bench::film::Cut { reels: vec![], steps: Default::default(), due: false });
    p.come_back([300.0, 200.0, 940.0, 620.0], Some(plain(180)), now);
    p.born = Some(now - ms(2000));
    assert_eq!(d.look(0).0, 180);
    d.st.contact.print.as_mut().unwrap().plays((0..8).map(|i| plain(i * 20)).collect(), d.now);
    assert_eq!((d.look(130).0, d.look(130).0), (180, 180));
    d.does(Pointer::Enter(60.0, 70.0));
    let seen: Vec<u8> = (0..4).map(|_| d.look(125).0).collect();
    assert!(seen.iter().all(|s| *s < 100) && seen.windows(2).all(|w| w[1] > w[0]), "{seen:?}");
}

/// With cuts on it that nobody has finished it waits, however long; and once
/// somebody has been back to it, it goes as any other.
#[test]
fn a_print_with_cuts_nobody_finished_waits() {
    for stays in [false, true] {
        let mut d = Desk::new(1);
        d.st.contact.print.as_mut().unwrap().film.as_mut().unwrap().stays = stays;
        for _ in 0..600 {
            d.look(100);
        }
        assert_eq!(d.st.contact.print.as_ref().unwrap().leaving(), !stays);
    }
}
