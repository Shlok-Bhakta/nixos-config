// The words in a print: its letter reads them, or T in the lattice. Tesseract
// does, in a process of its own on this machine: the picture goes in through a
// pipe and the words come out through one, so nothing of either is ever in a
// file, and nothing is logged. It ends with the shell, with the print, with
// the lock, and after a few seconds whatever happens.
//
//   prep.rs  the picture as the reader likes it
//   lay.rs   the words as lines and columns
//   code.rs  or a QR code, and what that says
pub mod code;
pub mod lay;
pub mod prep;
#[cfg(test)]
mod tests;

use crate::app::App;
use crate::bench::marks::ink::{legible, struck, Mark};
use crate::contact::hand::{Goods, Png};
use crate::contact::put;
use crate::gfx::Canvas;
use crate::osd::paint::Masks;
use crate::theme::*;
use crate::ui::dots::{led_text, led_text_w, LED_H};
use crate::ui::draw::fill_rect;
use crate::ui::rrect;
use crate::view::out_cubic;
use smithay_client_toolkit::reexports::calloop::channel;
use smithay_client_toolkit::reexports::calloop::timer::{TimeoutAction, Timer};
use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// It hangs, or the picture is far too much for it.
const LONG: Duration = Duration::from_secs(8);

/// The reading as the print shows it, in ms from when the words are there:
/// they light up one after the other, then their number stands over them.
const LIT: f32 = 260.0;
const COUNT: (f32, f32) = (620.0, 760.0);
const FADE: (f32, f32) = (1900.0, 2040.0);
/// Once down the picture, for as long as it reads.
const SWEEP: f32 = 900.0;

pub struct Reading {
    since: Instant,
    /// When they came, and where they stand (in parts of the picture).
    got: Option<(Instant, Vec<[f32; 4]>, usize)>,
    /// It was a code, not words: what is said of it.
    pub code: Option<String>,
}

impl Reading {
    pub fn new(now: Instant) -> Reading {
        Reading { since: now, got: None, code: None }
    }

    /// They are there; seen from `at` on.
    pub fn found(&mut self, words: &[lay::Word], (w, h): (u32, u32), at: Instant) {
        let part = |r: [f32; 4]| [r[0] / w as f32, r[1] / h as f32, r[2] / w as f32, r[3] / h as f32].map(|v| v.clamp(0.0, 1.0));
        self.got = Some((at, words.iter().map(|w| part(w.at)).collect(), words.len()));
    }

    /// How many words there were, once that is known.
    #[cfg(test)]
    pub fn count(&self) -> Option<usize> {
        self.got.as_ref().map(|g| g.2)
    }

    fn t(&self, now: Instant) -> Option<f32> {
        self.got.as_ref().map(|g| now.saturating_duration_since(g.0).as_secs_f32() * 1000.0)
    }

    /// The print waits for it, or shows what it found.
    pub fn busy(&self, now: Instant) -> bool {
        self.t(now).is_none_or(|t| t < FADE.1)
    }

    pub fn moves(&self, now: Instant) -> bool {
        self.t(now).is_none_or(|t| t < LIT + 60.0 || t >= COUNT.0 && t < COUNT.1 || t >= FADE.0 && t < FADE.1)
    }

    /// How long nothing moves.
    pub fn next(&self, now: Instant) -> Option<Duration> {
        let t = self.t(now)?;
        [COUNT.0, FADE.0, FADE.1].into_iter().find(|n| *n > t).map(|n| Duration::from_secs_f32((n - t) / 1000.0))
    }

    /// Over the photo at `p` (x, y, width, height), on its card.
    pub fn draw(&self, cv: &mut Canvas, mask: &Masks, now: Instant, p: [f32; 4], card: (f32, f32, f32, f32), alpha: f32) {
        let Some(t) = self.t(now) else {
            // Two rows of dots go down the picture, on the dots' own places.
            let t = (now.saturating_duration_since(self.since).as_secs_f32() * 1000.0 / SWEEP).fract();
            let (cols, rows) = (((p[2] + 1.0) / 4.0) as i32, ((p[3] + 1.0) / 4.0) as i32);
            let head = (t * (rows + 4) as f32) as i32;
            let mut dots = vec![];
            for (back, a) in [(0, 1.0), (1, 0.55), (2, 0.28), (3, 0.12)] {
                let r = head - back;
                if (0..rows).contains(&r) {
                    dots.extend((0..cols).map(|c| (p[0] + c as f32 * 4.0 + 1.5, p[1] + r as f32 * 4.0 + 1.5, YELLOW.a(a * alpha))));
                }
            }
            return put(cv, mask, &dots);
        };
        let Some((_, words, n)) = &self.got else { return };
        let k = alpha * (1.0 - ((t - FADE.0) / (FADE.1 - FADE.0)).clamp(0.0, 1.0));
        if k <= 0.0 {
            return;
        }
        let over = out_cubic(((t - COUNT.0) / (COUNT.1 - COUNT.0)).clamp(0.0, 1.0));
        // In the order one reads them.
        for (i, w) in words.iter().enumerate() {
            let on = ((t - i as f32 / words.len() as f32 * (LIT - 60.0)) / 60.0).clamp(0.0, 1.0);
            if on > 0.0 {
                let (x, y) = ((p[0] + w[0] * p[2]).floor(), (p[1] + w[1] * p[3]).floor());
                let (r, b) = ((p[0] + w[2] * p[2]).ceil().min(p[0] + p[2]), (p[1] + w[3] * p[3]).ceil().min(p[1] + p[3]));
                fill_rect(cv, x, y, (r - x).max(1.0), (b - y).max(1.0), YELLOW.a(0.5 * on * k * (1.0 - over * 0.5)));
            }
        }
        if over > 0.0 {
            let (x, y, w, _) = card;
            let long = match n {
                _ if self.code.is_some() => self.code.clone().unwrap_or_default(),
                0 => "NO WORDS".to_string(),
                1 => "1 WORD".to_string(),
                n => format!("{n} WORDS"),
            };
            let fits = |s: &str| led_text_w(s) + 24.0 <= w;
            let text = match &self.code {
                _ if fits(&long) => long,
                Some(_) => "QR".into(),
                None => n.to_string(),
            };
            let (tw, th) = (led_text_w(&text), LED_H);
            let mid = p[1] + p[3] / 2.0;
            let (bw, bh) = (tw + 16.0, th + 12.0);
            let (bx, by) = ((x + (w - bw) / 2.0).floor(), (mid - bh / 2.0).floor().max(y + 1.0));
            rrect(cv, bx, by, bw, bh, 8.0, CRUST.a(0.94 * k * over));
            led_text(cv, bx + 8.0, by + 6.0, &text, if *n == 0 { RED } else { YELLOW }.a(k * over), 0.0, 1);
        }
    }
}

/// How a reading ended.
pub enum End {
    Words(Vec<lay::Word>, String),
    /// A code, and what it says.
    Code(Vec<lay::Word>, String),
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
    /// `done` hears of it from another thread, unless it is called off.
    pub fn start(id: u32, program: &'static str, png: Arc<Png>, marks: Vec<Mark>, k: f32, done: impl FnOnce(End) + Send + 'static) -> Reader {
        let leash = Arc::new(Mutex::new(Leash::default()));
        let l = leash.clone();
        let _ = std::thread::Builder::new().name("read".into()).spawn(move || {
            let end = png.get().and_then(|d| crate::contact::hand::decode(&d)).map_or(End::Failed, |(mut px, size)| {
                legible(&mut px, size, &marks);
                read(program, &px, size, k, &marks, &l)
            });
            if !held(&l).off {
                done(end);
            }
            drop(png);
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
fn read(program: &str, rgba: &[u8], (w, h): (u32, u32), k: f32, marks: &[Mark], leash: &Mutex<Leash>) -> End {
    let mut codes = code::codes(&me(), rgba, (w, h), leash);
    codes.retain(|c| !struck(c.at, marks));
    let mut said: Vec<&str> = codes.iter().map(|c| c.text.as_str()).collect();
    said.dedup();
    let said = said.join("\n");
    if code::all(&codes, (w, h)) {
        return End::Code(codes, said);
    }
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
    words.retain(|w| !struck(w.at, marks));
    // (It takes a code's squares for letters.)
    words.retain(|w| !codes.iter().any(|c| w.within(c.at)));
    let (mut words, mut text) = lay::lay(words);
    if !codes.is_empty() {
        text = if text.is_empty() { said } else { format!("{}\n\n{said}", text.trim_end()) };
        words.extend(codes);
    }
    End::Words(words, text)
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
    match read(program(), &px, size, k, &[], &Mutex::default()) {
        End::Words(_, text) | End::Code(_, text) => println!("{text}"),
        End::Missing => return missing(),
        End::Failed => return 1,
    }
    0
}

/// (The tour's.)
pub fn at_once(px: &[u8], size: (u32, u32), marks: &[Mark], k: f32) -> Vec<lay::Word> {
    let mut px = px.to_vec();
    legible(&mut px, size, marks);
    match read(program(), &px, size, k, marks, &Mutex::default()) {
        End::Words(w, text) => {
            println!("{text}");
            w
        }
        _ => vec![],
    }
}

fn missing() -> i32 {
    eprintln!("dotshell: there is no tesseract");
    1
}

/// This program. (DOTSHELL_ME: where another one runs it.)
fn me() -> std::ffi::OsString {
    std::env::var_os("DOTSHELL_ME").or_else(|| Some(std::env::current_exe().ok()?.into())).unwrap_or_else(|| "dotshell".into())
}

fn program() -> &'static str {
    "tesseract"
}

// ---- The print's ---------------------------------------------------------------

/// The words are wanted.
pub fn ask(app: &mut App) {
    let now = Instant::now();
    // (The screenshot itself, if there are marks over it.)
    let Some(Goods::Picture(png)) = app.negative.clone().map(Goods::Picture).or(app.png.clone()) else { return };
    let Some(p) = app.st.contact.print.as_mut().filter(|p| !p.leaving() && !p.away() && p.film.is_none() && app.reader.is_none()) else { return };
    if crate::idle::locked() {
        return crate::contact::purge(app);
    }
    p.read = Some(Reading::new(now));
    app.reads = app.reads.wrapping_add(1);
    let id = app.reads;
    let (tx, rx) = channel::channel::<End>();
    app.reader = Some(Reader::start(id, program(), png, p.steps.made().to_vec(), p.k, move |e| {
        let _ = tx.send(e);
    }));
    let _ = app.lp.insert_source(rx, move |ev, _, app: &mut App| {
        if let channel::Event::Msg(end) = ev {
            came(app, id, end);
        }
    });
    let _ = app.lp.insert_source(Timer::from_duration(LONG), move |_, _, app: &mut App| {
        if app.reader.as_ref().is_some_and(|r| r.id == id) {
            hush(app);
            say(app, "The words took too long", "The clipboard is as it was.");
        }
        TimeoutAction::Drop
    });
    app.dirty_kind(crate::app::Kind::Print);
}

/// It is not wanted any more.
pub fn hush(app: &mut App) {
    if app.reader.take().is_some() {
        if let Some(p) = app.st.contact.print.as_mut() {
            p.read = None;
        }
        app.dirty_kind(crate::app::Kind::Print);
    }
}

/// They are there. (Not those of a print that is gone, or of another.)
fn came(app: &mut App, id: u32, end: End) {
    if app.reader.as_ref().is_none_or(|r| r.id != id) {
        return;
    }
    app.reader = None;
    if crate::idle::locked() {
        return crate::contact::purge(app);
    }
    let now = Instant::now();
    let Some(p) = app.st.contact.print.as_mut().filter(|p| !p.leaving()) else { return };
    let code = match &end {
        End::Code(_, text) => Some(crate::pocket::host(text).unwrap_or_else(|| "QR".into())),
        _ => None,
    };
    match end {
        End::Words(words, text) | End::Code(words, text) => {
            let at = now.max(p.sharp(now));
            let size = p.px;
            if let Some(r) = p.read.as_mut() {
                r.found(&words, size, at);
                r.code = code;
            }
            if !text.is_empty() {
                app.copy(text);
                app.flush();
            }
        }
        End::Missing => {
            p.read = None;
            say(app, "Nothing here can read", "tesseract is not installed.");
        }
        End::Failed => {
            p.read = None;
            say(app, "The words could not be read", "The clipboard is as it was.");
        }
    }
    app.dirty_all();
}

/// One line about what is not possible.
fn say(app: &mut App, what: &str, more: &str) {
    crate::take::say(app, false, what, more);
}
