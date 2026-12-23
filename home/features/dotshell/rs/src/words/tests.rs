use super::*;
use crate::contact::hand;
use std::sync::mpsc;

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// A program that stands in for the reader.
fn stand_in(name: &str, does: &str) -> &'static str {
    use std::os::unix::fs::PermissionsExt;
    let p = std::env::temp_dir().join(format!("dotshell-reader-{}-{name}", std::process::id()));
    std::fs::write(&p, format!("#!/bin/sh\n{does}\n")).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o700)).unwrap();
    Box::leak(p.to_str().unwrap().to_string().into_boxed_str())
}

fn start(program: &'static str) -> (Reader, mpsc::Receiver<End>) {
    let px = (0..300 * 200u32).flat_map(|i| [(i % 300 * 7) as u8, (i / 300 * 5) as u8, (i % 251) as u8, 255]).collect();
    let (tx, rx) = mpsc::channel();
    let r = Reader::start(1, program, hand::encode(Arc::new(px), (300, 200)), vec![], 1.0, move |e| {
        let _ = tx.send(e);
    });
    (r, rx)
}

/// Whether a process that has this in its command line is alive.
fn alive(what: &str) -> bool {
    std::fs::read_dir("/proc").unwrap().flatten().any(|d| std::fs::read(d.path().join("cmdline")).is_ok_and(|c| String::from_utf8_lossy(&c).contains(what)) && std::fs::read_to_string(d.path().join("stat")).is_ok_and(|s| !s.contains(") Z")))
}

fn until(f: impl Fn() -> bool) -> bool {
    (0..400).any(|_| {
        std::thread::sleep(ms(10));
        f()
    })
}

#[test]
fn a_reader_reads_the_page_and_says_the_words() {
    // It gets a PGM of the enlarged picture, all of it.
    let p = stand_in("reads", "n=$(wc -c); [ $n = 601615 ] || exit 3; printf '5\\t1\\t1\\t1\\t1\\t1\\t50\\t80\\t60\\t30\\t91\\thello\\n5\\t1\\t1\\t1\\t1\\t2\\t125\\t80\\t60\\t30\\t91\\tyou\\n'");
    let (_r, rx) = start(p);
    let End::Words(words, text) = rx.recv_timeout(ms(20_000)).unwrap() else { panic!("no words") };
    assert_eq!(text, "hello you");
    assert_eq!(words[0].at, [10.0, 20.0, 30.0, 30.0]);
    let (_r, rx) = start("/nowhere/tesseract");
    assert!(matches!(rx.recv_timeout(ms(20_000)).unwrap(), End::Missing));
    // One that fails, and one that never listens.
    let (_r, rx) = start(stand_in("fails", "exec cat >/dev/null; exit 1"));
    assert!(matches!(rx.recv_timeout(ms(20_000)).unwrap(), End::Failed | End::Words(..)));
    let (_r, rx) = start(stand_in("deaf", "exit 1"));
    assert!(matches!(rx.recv_timeout(ms(20_000)).unwrap(), End::Failed));
}

/// The lock, another picture, the print thrown away: whatever drops the
/// reader ends its process, and nothing is heard of it any more.
#[test]
fn a_reader_let_go_of_is_dead_and_silent() {
    let p = stand_in("hangs", "exec sleep 60.0815");
    let (r, rx) = start(p);
    assert!(until(|| alive("60.0815")), "it runs");
    drop(r);
    assert!(until(|| !alive("60.0815")), "it does no more");
    assert!(matches!(rx.recv_timeout(ms(5_000)), Err(mpsc::RecvTimeoutError::Disconnected)), "and says nothing");
    // Called off before it has begun: it never does.
    let (r, rx) = start(stand_in("late", "exec sleep 61.0815"));
    drop(r);
    assert!(matches!(rx.recv_timeout(ms(20_000)), Err(mpsc::RecvTimeoutError::Disconnected)));
    assert!(!alive("61.0815"));
}

/// "https://example.org/cat?n=7".
const CAT: &str = "\
#######..#..#.##..#...#######
#.....#.#.#####..#....#.....#
#.###.#.#..#......#.#.#.###.#
#.###.#.....###..#....#.###.#
#.###.#..##...#..#.#..#.###.#
#.....#....####.#..#..#.....#
#######.#.#.#.#.#.#.#.#######
...........###.###..#........
.###.##..##..#......#.....##.
.##....##..###.#.###..###...#
#.#..##..#.##..####...#....#.
#..#.#.###.#...##.###.......#
##.#.#######...#.#.###.#..###
#####...#.#...##..##..##.####
###..##.#..####.##########.##
..#.....##.###...##.##..##..#
...##.###.....#####....###.##
.#.#...#.#....#.#....#.#.....
#..##.##..###.###.#...##.##..
...#...###...##..#.#.###..###
.##.###..#.#....###.#######..
........#..###....#.#...##.##
#######.....#...##.##.#.#.##.
#.....#.#####.#...#.#...#....
#.###.#...#.##.#..#.#######.#
#.###.#.####.##.#.##....##.#.
#.###.#.#.#....##.#.#..#..#.#
#.....#.##.#..#.#.#.#.#.##.#.
#######..#...#.#..######...#.";

/// The code in a picture of that size, its corner there, `px` to a square.
fn pasted((w, h): (usize, usize), (x, y): (usize, usize), px: usize, (dark, light): (u8, u8)) -> Vec<u8> {
    let mut grey = vec![light; w * h];
    for (r, row) in CAT.lines().enumerate() {
        for (c, _) in row.bytes().enumerate().filter(|b| b.1 == b'#') {
            for (i, j) in (0..px).flat_map(|i| (0..px).map(move |j| (i, j))) {
                grey[(y + r * px + i) * w + x + c * px + j] = dark;
            }
        }
    }
    grey
}

#[test]
fn a_code_is_found_dark_or_light() {
    for ink in [(20, 250), (214, 30)] {
        let got = code::find(&pasted((300, 260), (40, 30), 6, ink), (300, 260));
        assert_eq!(got.len(), 1, "{ink:?}");
        assert_eq!(got[0].1, "https://example.org/cat?n=7");
        for (a, b) in got[0].0.iter().zip([40.0, 30.0, 214.0, 204.0]) {
            // (To a square.)
            assert!((a - b).abs() < 8.0, "{:?}", got[0].0);
        }
    }
    // One of each, side by side.
    let (dark, light) = (pasted((260, 260), (40, 30), 6, (20, 250)), pasted((260, 260), (40, 30), 6, (214, 30)));
    let both: Vec<u8> = dark.chunks(260).zip(light.chunks(260)).flat_map(|(a, b)| [a, b].concat()).collect();
    assert_eq!(code::find(&both, (520, 260)).len(), 2);
    assert!(code::find(&[90; 100 * 80], (100, 80)).is_empty());
    // What is no picture at all.
    assert!(code::find(&[90; 10], (100, 80)).is_empty());
    assert!(code::find(&[], (0, 0)).is_empty());
}

#[test]
fn a_code_takes_the_place_of_the_words_if_it_is_what_was_taken() {
    let leash = Mutex::new(Leash::default());
    let says = |name: &str, what: &str| {
        let p = stand_in(name, &format!("cat >/dev/null; printf '%s' '{what}'"));
        code::codes(p.as_ref(), &vec![200; 400 * 200 * 4], (400, 200), &leash).into_iter().map(|w| w.text).collect::<Vec<_>>()
    };
    // From the top, without what a terminal would obey.
    assert_eq!(says("codes", "[[[0,90,150,190],\"two\"],[[0,0,150,80],\"o\\u001b\\u202en\\u200be\\r\\n\"]]"), ["one", "two"]);
    // An empty one, and no sense at all.
    assert_eq!(says("small", "[[[0,0,60,60],\"small\"],[[0,0,200,200],\" \"]]"), ["small"]);
    let at = |r| [lay::Word::alone(r, "x".into(), 0)];
    assert!(code::all(&at([0.0, 0.0, 100.0, 100.0]), (400, 200)));
    assert!(!code::all(&at([0.0, 0.0, 90.0, 100.0]), (400, 200)));
    assert!(!code::all(&[], (400, 200)));
    assert!(says("nonsense", "oh no").is_empty());
    assert!(code::codes("/nowhere/dotshell".as_ref(), &[0; 16], (2, 2), &leash).is_empty());
    // And called off, it says nothing.
    stop(&leash);
    assert!(says("late", "[[[0,0,200,200],\"late\"]]").is_empty());
}
