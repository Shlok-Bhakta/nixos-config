// Who looks into the films for the bench: ffmpeg, as children of threads
// that hand on what it sees.
//
//   small   some pictures from all over a film, once, for the strip and for
//           what is shown until the right one is there
//   sharp   the one at the playhead and its neighbours, as large as it is
//           shown
//   play    all of them from the playhead on, as they are due
//
// Each has one child at a time. A child ends as soon as nobody wants what it
// does, and none outlives the bench: dropping an Eye ends its own at once.
use super::graph;
use super::heard::Heard;
use super::pieces::{At, Piece, RATE};
use super::reel::Reel;
use crate::take::child;
use smithay_client_toolkit::reexports::calloop::channel::Sender;
use std::io::Read;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use tiny_skia::{IntSize, Pixmap};

/// What comes from them.
pub enum Seen {
    /// The film number `of` has been read.
    Film(Option<Arc<Reel>>),
    Small { of: usize, i: usize, px: Pixmap },
    Sharp { of: usize, k: u32, px: Pixmap },
    /// How loud its film is, for every sixtieth.
    Wave { of: usize, peaks: Vec<u8> },
    /// Others that were asked for, and before which piece they are to go;
    /// and what is to be said of those that do not. (`by`: which asking.)
    Others { before: Option<u32>, reels: Vec<Arc<Reel>>, by: u32, not: Option<(&'static str, String)> },
    /// The films on the shelf, the newest last; and one of them.
    Shelf(u32, Vec<std::path::PathBuf>),
    Glance { id: u32, i: usize, px: Pixmap, long: u32 },
    /// The child that was asked for this picture has come to its end; true:
    /// by itself, so it never will show it.
    Rests(usize, u32, bool),
}

/// A child that anybody may end, once and for all.
#[derive(Clone, Default)]
pub struct Kid(Arc<Mutex<Held>>);

#[derive(Default)]
struct Held {
    child: Option<Child>,
    over: bool,
}

impl Kid {
    /// Starts it, and gives what it will say. None: it may no longer, or
    /// can't.
    pub fn start(&self, c: &mut Command) -> Option<std::process::ChildStdout> {
        let mut h = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if h.over {
            return None;
        }
        end(&mut h.child);
        let mut child = c.stdin(Stdio::null()).stdout(Stdio::piped()).spawn().ok()?;
        let out = child.stdout.take();
        h.child = Some(child);
        out
    }

    /// Waits for it. None: somebody ended it.
    pub fn wait(&self) -> Option<ExitStatus> {
        // (Not with the lock held: whoever wants it to end needs that.)
        loop {
            {
                let mut h = self.0.lock().unwrap_or_else(|e| e.into_inner());
                match h.child.as_mut().map(|c| c.try_wait()) {
                    None => return None,
                    Some(Ok(None)) => {}
                    Some(done) => {
                        h.child = None;
                        return done.ok().flatten().filter(|_| !h.over);
                    }
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(4));
        }
    }

    pub fn stop(&self) {
        end(&mut self.0.lock().unwrap_or_else(|e| e.into_inner()).child);
    }

    /// And there is to be no other.
    pub fn over(&self) {
        let mut h = self.0.lock().unwrap_or_else(|e| e.into_inner());
        h.over = true;
        end(&mut h.child);
    }

    pub fn is_over(&self) -> bool {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).over
    }
}

fn end(c: &mut Option<Child>) {
    if let Some(mut c) = c.take() {
        let _ = c.kill();
        let _ = c.wait();
    }
}

/// One picture, RGBA. None: that was the last.
fn picture(from: &mut impl Read, (w, h): (u32, u32)) -> Option<Pixmap> {
    let mut px = vec![0; (w * h * 4) as usize];
    from.read_exact(&mut px).ok()?;
    Pixmap::from_vec(px, IntSize::from_wh(w, h)?)
}

const RAW: [&str; 5] = ["-f", "rawvideo", "-pix_fmt", "rgba", "-"];

/// As large as `size` allows, in the shape of `of`, and even.
pub fn within(of: (u32, u32), size: (u32, u32)) -> (u32, u32) {
    let k = (size.0 as f32 / of.0 as f32).min(size.1 as f32 / of.1 as f32);
    (((of.0 as f32 * k).round() as u32).clamp(1, size.0), ((of.1 as f32 * k).round() as u32).clamp(1, size.1))
}

/// Which pictures of a film are kept small: some from all over it. In a
/// long one only those that stand alone, or all of it would have to be read.
/// No more than `most`.
pub fn some(r: &Reel, most: usize) -> (bool, Vec<u32>) {
    let all: Vec<u32> = (0..r.count()).collect();
    let keys = r.count() > 1500 && r.keys.len() >= 24;
    let of = if keys { &r.keys } else { &all };
    let step = of.len().div_ceil(most).max(1);
    (keys, of.iter().step_by(step).copied().collect())
}

/// How they are made as large as that; of one that says nothing of its
/// colours, as it is taken to be.
fn scale(r: &Reel, (w, h): (u32, u32)) -> String {
    if r.bright.is_some() {
        return format!("scale={w}:{h}:flags=area,{},zscale=t=bt709:p=bt709:m=gbr:r=full,format=gbrp", super::graph::dimmed(r));
    }
    format!("scale={w}:{h}:flags=area{}", if r.other && r.unsaid { format!(":in_color_matrix={}", r.matrix) } else { String::new() })
}

/// Whole films are read by so many at a time: with many of them on the strip
/// the rest wait here.
struct Turn;

static TURNS: (Mutex<usize>, Condvar) = (Mutex::new(3), Condvar::new());

impl Turn {
    /// None: it is not wanted any more.
    fn mine(kid: &Kid) -> Option<Turn> {
        let mut free = TURNS.0.lock().unwrap_or_else(|e| e.into_inner());
        while *free == 0 {
            // (Whoever calls it off does not tell; it looks now and then.)
            free = TURNS.1.wait_timeout(free, std::time::Duration::from_millis(100)).unwrap_or_else(|e| e.into_inner()).0;
            if kid.is_over() {
                return None;
            }
        }
        *free -= 1;
        Some(Turn)
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        *TURNS.0.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        TURNS.1.notify_one();
    }
}

pub fn small(r: Arc<Reel>, of: usize, most: usize, size: (u32, u32), kid: Kid, tx: Sender<Seen>) {
    let _ = std::thread::Builder::new().name("small".into()).spawn(move || {
        let Some(_turn) = Turn::mine(&kid) else { return };
        let (keys, which) = some(&r, most);
        let every = if keys { r.keys.len() } else { r.count() as usize }.div_ceil(which.len()).max(1);
        let every = if which.len() < 2 { 1 } else { every.max(1) };
        let mut c = child::tool("ffmpeg");
        c.args(["-nostdin", "-v", "error", "-threads", "3", "-skip_loop_filter", "all"]);
        if keys {
            c.args(["-skip_frame", "nokey"]);
        }
        c.arg("-i").arg(&r.path);
        c.args(["-map", "0:v:0", "-fps_mode", "passthrough", "-vf", &format!("select=not(mod(n\\,{every})),{}", scale(&r, size))]).args(RAW).stderr(Stdio::null());
        let Some(mut out) = kid.start(&mut c) else { return };
        for i in 0..which.len() {
            let Some(px) = picture(&mut out, size) else { break };
            if tx.send(Seen::Small { of, i, px }).is_err() {
                break;
            }
        }
        drop(out);
        kid.stop();
    });
}

/// How loud a film is, all along it.
pub fn wave(r: Arc<Reel>, of: usize, kid: Kid, tx: Sender<Seen>) {
    // (24000 a second: up to 12 kHz is heard here, that is all that is loud.)
    const EACH: usize = 400;
    let _ = std::thread::Builder::new().name("wave".into()).spawn(move || {
        let Some(_turn) = Turn::mine(&kid) else { return };
        let mut c = child::tool("ffmpeg");
        c.args(["-nostdin", "-v", "error", "-vn", "-copyts", "-i"]).arg(&r.path);
        let how = format!("asetpts=PTS-{:.6}/TB,aresample={}:async=1:first_pts=0", r.first(), EACH as u32 * RATE);
        c.args(["-map", "0:a:0", "-af", &how, "-ac", "1", "-f", "s16le", "-"]).stderr(Stdio::null());
        let Some(mut out) = kid.start(&mut c) else { return };
        let mut peaks = Vec::with_capacity(r.long as usize);
        let mut buf = [0u8; EACH * 2];
        while peaks.len() < r.long as usize && out.read_exact(&mut buf).is_ok() {
            let top = buf.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs()).max().unwrap_or(0);
            peaks.push((top >> 7).min(255) as u8);
        }
        drop(out);
        kid.stop();
        let _ = tx.send(Seen::Wave { of, peaks });
    });
}

/// The one at the playhead: asks are not queued, the last one counts.
pub struct Sharp {
    wish: Arc<(Mutex<Wish>, Condvar)>,
    kid: Kid,
}

#[derive(Default)]
struct Wish {
    /// The film, its picture, the size; and whether it is going back.
    want: Option<(Arc<Reel>, usize, u32, (u32, u32), bool)>,
    over: bool,
    /// How often it was called off.
    off: u32,
}

/// So many come with the one asked for, on the side it is moving to.
pub const WITH: u32 = 5;

impl Sharp {
    pub fn new(tx: Sender<Seen>) -> Sharp {
        let s = Sharp { wish: Default::default(), kid: Kid::default() };
        let (wish, kid) = (s.wish.clone(), s.kid.clone());
        let _ = std::thread::Builder::new().name("sharp".into()).spawn(move || loop {
            let ((r, of, k, size, back), off) = {
                let mut w = wish.0.lock().unwrap_or_else(|e| e.into_inner());
                loop {
                    if w.over {
                        return;
                    }
                    if let Some(x) = w.want.take() {
                        break (x, w.off);
                    }
                    w = wish.1.wait(w).unwrap_or_else(|e| e.into_inner());
                }
            };
            let (k0, k1) = if back { (k.saturating_sub(WITH), k + 1) } else { (k, k + WITH) };
            // (No further back than where reading has to begin anyway.)
            let key = r.keys[r.keys.partition_point(|q| *q <= k).max(1) - 1];
            let (k0, k1) = (k0.max(key), k1.min(r.count() - 1));
            let mut c = child::tool("ffmpeg");
            c.args(["-nostdin", "-v", "error"]);
            if k0 > 0 {
                c.args(["-ss", &format!("{:.6}", r.before(k0))]);
            }
            c.arg("-i").arg(&r.path);
            c.args(["-map", "0:v:0", "-fps_mode", "passthrough", "-frames:v", &(k1 - k0 + 1).to_string(), "-vf", &scale(&r, size)]).args(RAW).stderr(Stdio::null());
            if let Some(mut out) = kid.start(&mut c) {
                for k_ in k0..=k1 {
                    let Some(px) = picture(&mut out, size) else { break };
                    if tx.send(Seen::Sharp { of, k: k_, px }).is_err() {
                        break;
                    }
                    // (What was asked for comes, whatever is wanted by now;
                    // the rest only if it still serves.)
                    if k_ >= k && wish.0.lock().unwrap_or_else(|e| e.into_inner()).want.as_ref().is_some_and(|w| w.1 != of || w.2 <= k_ || w.2 > k1) {
                        break;
                    }
                }
                drop(out);
                kid.stop();
            }
            let by_itself = wish.0.lock().unwrap_or_else(|e| e.into_inner()).off == off;
            if tx.send(Seen::Rests(of, k, by_itself)).is_err() {
                return;
            }
        });
        s
    }

    pub fn ask(&self, r: &Arc<Reel>, (of, k): At, size: (u32, u32), back: bool) {
        self.wish.0.lock().unwrap_or_else(|e| e.into_inner()).want = Some((r.clone(), of, k, size, back));
        self.wish.1.notify_one();
    }

    /// Nothing is wanted any more, for now.
    pub fn rest(&self) {
        let mut w = self.wish.0.lock().unwrap_or_else(|e| e.into_inner());
        (w.want, w.off) = (None, w.off + 1);
        drop(w);
        self.kid.stop();
    }
}

impl Drop for Sharp {
    fn drop(&mut self) {
        let mut w = self.wish.0.lock().unwrap_or_else(|e| e.into_inner());
        (w.want, w.over) = (None, true);
        drop(w);
        self.kid.over();
        self.wish.1.notify_one();
    }
}

/// So many wait to be shown: a tenth of a second.
const AHEAD: usize = 6;

pub struct Play {
    pub pics: mpsc::Receiver<Pixmap>,
    /// What it goes by, if there is something to be heard.
    pub heard: Option<Heard>,
    kid: Kid,
}

impl Play {
    /// `aloud`: with its sound.
    pub fn new(reels: &[Arc<Reel>], p: &[Piece], from: u32, size: (u32, u32), aloud: bool) -> Play {
        let (tx, pics) = mpsc::sync_channel(AHEAD);
        let kid = Kid::default();
        let g = graph::graph(reels, p, from, Some(size));
        let k = kid.clone();
        let heard = Some(&g).filter(|_| aloud).and_then(Heard::new);
        let _ = std::thread::Builder::new().name("play".into()).spawn(move || {
            let mut c = child::tool("ffmpeg");
            c.args(["-nostdin", "-v", "error", "-copyts"]).args(&g.reads).args(["-filter_complex", &g.filter, "-map", "[v]", "-fps_mode", "passthrough"]).args(RAW).stderr(Stdio::null());
            let Some(mut out) = k.start(&mut c) else { return };
            while let Some(px) = picture(&mut out, size) {
                if tx.send(px).is_err() {
                    break;
                }
            }
            drop(out);
            k.stop();
        });
        Play { pics, heard, kid }
    }
}

impl Drop for Play {
    fn drop(&mut self) {
        self.kid.over();
    }
}

/// How long `n` of them take.
pub fn time(n: u32) -> std::time::Duration {
    std::time::Duration::from_secs_f64(n as f64 / RATE as f64)
}
