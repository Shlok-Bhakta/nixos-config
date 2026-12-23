// The words in a screenshot, and the codes: for the bench, which shows them
// where they are (bench/marks/says.rs). Tesseract reads, in a process of its
// own on this machine: the picture goes in through a pipe and the words come
// out through one, so nothing of either is ever in a file, and nothing is
// logged. It ends with the shell, with the bench, with the lock, and after a
// few seconds whatever happens.
//
//   prep.rs  the picture as the reader likes it
//   lay.rs   the words as lines and columns
//   code.rs  the QR codes, and what they say
pub mod code;
pub mod lay;
pub mod prep;
#[cfg(test)]
mod tests;

use crate::app::{App, Kind};
use crate::bench::marks::{Marks, Raw};
use smithay_client_toolkit::reexports::calloop::channel;
use smithay_client_toolkit::reexports::calloop::timer::{TimeoutAction, Timer};
use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// It hangs, or the picture is far too much for it.
const LONG: Duration = Duration::from_secs(8);

/// What is wanted of it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum What {
    Codes,
    Words,
}

/// How a reading ended.
pub enum End {
    /// In the order one reads them.
    Found(Vec<lay::Word>),
    /// There is no such program.
    Missing,
    Failed,
}

/// The process, for whoever ends it: None, not begun; and it is not to.
#[derive(Default)]
struct Leash {
    child: Option<Child>,
    off: bool,
}

/// A reading under way. Dropped, its process is no more.
pub struct Reader {
    pub id: u32,
    leash: Arc<Mutex<Leash>>,
}

fn held(l: &Mutex<Leash>) -> std::sync::MutexGuard<'_, Leash> {
    l.lock().unwrap_or_else(|e| e.into_inner())
}

impl Drop for Reader {
    fn drop(&mut self) {
        stop(&self.leash);
    }
}

fn stop(leash: &Mutex<Leash>) {
    let mut l = held(leash);
    l.off = true;
    if let Some(c) = l.child.as_mut() {
        let _ = c.kill();
    }
}

impl Reader {
    /// One that has nothing to do: the tour reads by itself.
    pub fn none() -> Reader {
        Reader { id: 0, leash: Arc::default() }
    }

    /// `done` hears of it from another thread, unless it is called off.
    pub fn start(id: u32, what: What, program: &'static str, (px, size): Raw, k: f32, done: impl FnOnce(End) + Send + 'static) -> Reader {
        let leash = Arc::new(Mutex::new(Leash::default()));
        let l = leash.clone();
        let _ = std::thread::Builder::new().name("read".into()).spawn(move || {
            let end = match what {
                What::Codes => End::Found(code::codes(&me(), &px, size, &l)),
                What::Words => read(program, &px, size, k, &l),
            };
            if !held(&l).off {
                done(end);
            }
            drop(px);
            // (The page took many times the picture's room.)
            #[cfg(target_env = "gnu")]
            unsafe {
                libc::malloc_trim(0);
            }
        });
        Reader { id, leash }
    }
}

/// A first look at it may take this long, and there is time for another.
const QUICK: Duration = Duration::from_millis(2_800);

/// The picture's words. Blocks. Two windows beside each other are looked at
/// once more, one after the other: their lines are not each other's.
fn read(program: &str, rgba: &[u8], (w, h): (u32, u32), k: f32, leash: &Mutex<Leash>) -> End {
    let began = Instant::now();
    let mut words = match look(program, rgba, (w, h), k, leash) {
        Ok(words) => words,
        Err(end) => return end,
    };
    if let Some(x) = lay::cut(&words).map(|x| x as u32).filter(|x| *x > 0 && *x < w && began.elapsed() < QUICK) {
        let mut both = vec![];
        for (n, (l, r)) in [(0, x), (x, w)].into_iter().enumerate() {
            let part: Vec<u8> = rgba.chunks_exact(w as usize * 4).flat_map(|row| &row[l as usize * 4..r as usize * 4]).copied().collect();
            match look(program, &part, (r - l, h), k, leash) {
                Ok(more) => both.push(more.into_iter().map(move |w| w.moved(l as f32, n as u32 * 1000))),
                // (What the first look found is still something.)
                Err(_) => break,
            }
        }
        if both.len() == 2 {
            words = both.into_iter().flatten().collect();
        }
    }
    End::Found(lay::lay(words).0)
}

/// One look at one picture.
fn look(program: &str, rgba: &[u8], (w, h): (u32, u32), k: f32, leash: &Mutex<Leash>) -> Result<Vec<lay::Word>, End> {
    let page = prep::page(rgba, (w as usize, h as usize), k);
    let mut c = Command::new(program);
    // (Its page as one block: its own idea of columns drops lines of a
    // screen. Four threads are what its model can use.)
    c.args(["stdin", "stdout", "-l", "eng", "--oem", "1", "--psm", "6", "--dpi", "300"]);
    // (Straight quotes, backticks and zeros it takes for these.)
    c.args(["-c", "tessedit_char_blacklist=\u{201c}\u{201d}\u{2018}\u{2019}\u{ab}\u{bb}\u{ae}\u{2122}", "tsv"]);
    c.env("OMP_THREAD_LIMIT", std::thread::available_parallelism().map_or(1, |n| n.get().div_ceil(2).min(4)).to_string());
    let head = format!("P5\n{} {}\n255\n", page.w, page.h);
    let out = talk(c, &[head.as_bytes(), &page.px], leash)?;
    Ok(lay::words(&String::from_utf8_lossy(&out), page.times as f32, prep::RIM as f32, h as f32))
}

/// Gives a program all of that, and has what it says; on the leash.
fn talk(mut c: Command, tell: &[&[u8]], leash: &Mutex<Leash>) -> Result<Vec<u8>, End> {
    c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).current_dir("/");
    let me = std::process::id() as i32;
    unsafe {
        c.pre_exec(move || {
            // Not a moment longer than the shell.
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL as libc::c_ulong);
            if libc::getppid() != me {
                return Err(std::io::ErrorKind::BrokenPipe.into());
            }
            Ok(())
        });
    }
    let (to, from) = {
        let mut l = held(leash);
        if l.off {
            return Err(End::Failed);
        }
        let mut child = match c.spawn() {
            Ok(c) => c,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(End::Missing),
            Err(_) => return Err(End::Failed),
        };
        let pipes = (child.stdin.take(), child.stdout.take());
        l.child = Some(child);
        pipes
    };
    // It reads all of it before it says anything.
    if let Some(mut to) = to {
        let _ = tell.iter().try_for_each(|t| to.write_all(t));
    }
    let mut out = vec![];
    if let Some(mut from) = from {
        let _ = from.read_to_end(&mut out);
    }
    let child = held(leash).child.take();
    if !child.and_then(|mut c| c.wait().ok()).is_some_and(|s| s.success()) {
        return Err(End::Failed);
    }
    Ok(out)
}

/// `dotshell --read <png> [pixels to one of the shell's]`: prints them.
pub fn run(path: &str, k: f32) -> i32 {
    let Some((px, size)) = std::fs::read(path).ok().and_then(|d| crate::contact::hand::decode(&d)) else {
        eprintln!("dotshell: no picture: {path}");
        return 1;
    };
    let leash = Mutex::default();
    for c in code::codes(&me(), &px, size, &leash) {
        println!("{}", c.text);
    }
    match read(program(), &px, size, k, &leash) {
        End::Found(words) => println!("{}", lay::lay(words).1),
        End::Missing => return missing(),
        End::Failed => return 1,
    }
    0
}

/// (The tour's.)
pub fn at_once(px: &[u8], size: (u32, u32), k: f32) -> [Vec<lay::Word>; 2] {
    let leash = Mutex::default();
    let words = match read(program(), px, size, k, &leash) {
        End::Found(w) => w,
        _ => vec![],
    };
    [code::codes(&me(), px, size, &leash), words]
}

fn missing() -> i32 {
    eprintln!("dotshell: there is no tesseract");
    1
}

/// This program. (DOTSHELL_ME: where another one runs it.)
pub fn me() -> std::ffi::OsString {
    std::env::var_os("DOTSHELL_ME").or_else(|| Some(std::env::current_exe().ok()?.into())).unwrap_or_else(|| "dotshell".into())
}

fn program() -> &'static str {
    "tesseract"
}

// ---- The bench's ---------------------------------------------------------------

fn marks(app: &mut App) -> Option<&mut Marks> {
    app.st.bench.as_mut().filter(|t| t.open)?.on.marks_mut()
}

/// They are wanted, of the screenshot that lies on the bench.
pub fn ask(app: &mut App, what: What) {
    if crate::idle::locked() {
        return;
    }
    let (id, k) = (app.reads.wrapping_add(1), app.st.contact.print.as_ref().map_or(1.0, |p| p.k));
    let Some(m) = marks(app) else { return };
    let Some(raw) = m.raw().cloned().filter(|_| what == What::Codes || m.says.reads.is_none()) else { return };
    let (tx, rx) = channel::channel::<End>();
    let r = Reader::start(id, what, program(), raw, k, move |e| {
        let _ = tx.send(e);
    });
    match what {
        What::Codes => m.says.looks = Some(r),
        What::Words => m.says.reads = Some((r, Instant::now())),
    }
    app.reads = id;
    let _ = app.lp.insert_source(rx, move |ev, _, app: &mut App| {
        if let channel::Event::Msg(end) = ev {
            came(app, id, end);
        }
    });
    let _ = app.lp.insert_source(Timer::from_duration(LONG), move |_, _, app: &mut App| {
        if waits(app, id) == Some(What::Words) {
            fails(app, "The words took too long", "Try a smaller part of the screen.");
        }
        TimeoutAction::Drop
    });
    app.dirty_kind(Kind::Table);
}

/// What that reader is there for, if it is still waited for.
fn waits(app: &mut App, id: u32) -> Option<What> {
    let s = &marks(app)?.says;
    match id {
        _ if s.looks.as_ref().is_some_and(|r| r.id == id) => Some(What::Codes),
        _ if s.reads.as_ref().is_some_and(|r| r.0.id == id) => Some(What::Words),
        _ => None,
    }
}

/// They are there. (Not those of another picture.)
fn came(app: &mut App, id: u32, end: End) {
    let Some(what) = waits(app, id) else { return };
    if crate::idle::locked() {
        return crate::contact::purge(app);
    }
    match (end, what) {
        (End::Found(all), _) => {
            if let Some(m) = marks(app) {
                m.says_are(what, all);
            }
        }
        // (Nobody asked for one: there is none.)
        (_, What::Codes) => {}
        (End::Missing, _) => fails(app, "Nothing here can read", "tesseract is not installed."),
        (End::Failed, _) => fails(app, "The words could not be read", "The clipboard is as it was."),
    }
    app.dirty_kind(Kind::Table);
}

fn fails(app: &mut App, what: &str, more: &str) {
    if let Some(m) = marks(app) {
        m.says.fails();
    }
    app.dirty_kind(Kind::Table);
    crate::take::say(app, false, what, more);
}
