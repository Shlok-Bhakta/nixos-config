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
