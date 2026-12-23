// The programs that do the work, and the film's file.
//
// wl-screenrec hands the screen's own buffers to the GPU's encoder; where
// that does not work, wf-recorder encodes on the processor. Either writes
// Matroska, which holds up to its last second whatever becomes of the
// recorder; afterwards ffmpeg puts that into an mp4 as it is, the index
// first, and only then does the first file go. Either records what plays only
// if that was asked for, from the monitor of the output it plays on; a
// microphone is never named.
//
// The recorder cannot outlive the shell: the kernel ends it as Ctrl+C would
// (PR_SET_PDEATHSIG). What it leaves is made an mp4 by the next shell.
use super::reel::{Ev, How, Reel};
use crate::app::App;
use crate::contact::hand;
use smithay_client_toolkit::reexports::calloop::{generic::Generic, Interest, Mode, PostAction};
use std::io::Read;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tiny_skia::Pixmap;

pub struct Child {
    proc: std::process::Child,
    err: Option<std::fs::File>,
    /// What it is saying, and the last thing it said.
    line: Vec<u8>,
    last: String,
    begun: bool,
}

/// What a recorder's file is called until it is an mp4.
const RAW: &str = "_dotshell.mkv";
/// Both say this on stderr once their file is open and the first picture is
/// there, or asked for (it is libavformat's).
const BEGUN: &str = "Output #0";

/// Bits a second for so many pixels: enough for small text and thin dots.
fn rate((w, h): (u32, u32)) -> u64 {
    (w as u64 * h as u64 * 5).clamp(3_000_000, 24_000_000)
}

pub(super) fn command(how: How, r: &Reel, to: i32) -> Command {
    let to = format!("pipe:{to}");
    let [x, y, w, h] = r.area;
    let geometry = format!("{x},{y} {w}x{h}");
    let mut c = Command::new(match how {
        How::Gpu => "wl-screenrec",
        How::Cpu => "wf-recorder",
    });
    match how {
        How::Gpu => {
            // (Its -v is what makes it say that it has begun, and its -b is
            // in bytes.)
            c.args(["-v", "--codec", "avc", "--ffmpeg-muxer", "matroska", "--max-fps", "60", "--gop-size", "60"]);
            if let Some(from) = &r.sound {
                // (Its -b and this one are in bytes.)
                c.args(["--audio", "--audio-device", from, "--audio-codec", "aac", "--audio-bitrate", "20 kB"]);
            }
            c.args(["-b", &format!("{} B", rate(r.px) / 8), "-g", &geometry, "-f", &to]);
        }
        How::Cpu => {
            // (60 a second at most; of those that are like the one before
            // only every sixth. Without any, a still screen's film would be
            // in the coder's and the file's buffers, and gone if it is killed.)
            if let Some(from) = &r.sound {
                c.args([&format!("--audio={from}"), "-C", "aac"]);
            }
            c.args(["-o", &r.monitor, "-g", &geometry, "-m", "matroska", "-c", "libx264", "-x", "yuv420p"]);
            c.args(["-F", "scale=out_range=tv:out_color_matrix=bt709,format=yuv420p,fps=60,mpdecimate=max=5:hi=0:lo=0:frac=0"]);
            c.args(["-p", "preset=veryfast", "-p", "tune=zerolatency", "-p", "crf=20", "-p", "g=60", "-f", &to]);
        }
    }
    c
}

/// Ends with the thread that starts it.
fn tied(c: &mut Command, signal: i32) -> &mut Command {
    let me = std::process::id() as i32;
    unsafe {
        c.pre_exec(move || {
            libc::prctl(libc::PR_SET_PDEATHSIG, signal as libc::c_ulong);
            // (Gone in between.)
            if libc::getppid() != me {
                return Err(std::io::ErrorKind::BrokenPipe.into());
            }
            Ok(())
        })
    }
}

/// Starts it. What it says is read as it comes: that it has begun. That it is
/// gone the kernel says.
pub fn start(app: &mut App, how: How) -> std::io::Result<()> {
    let Some(r) = app.st.take.reel.as_ref() else { return Ok(()) };
    let id = r.id;
    // It has the file as a pipe, which libavformat does not keep back what it
    // has for: a quarter of a megabyte, else, is a minute of a still screen.
    let file = std::fs::File::create(&app.st.take.raw)?;
    // (Empty now: what one before it heard is gone.)
    let _ = std::fs::remove_file(hushed(&app.st.take.raw));
    let fd = file.as_raw_fd();
    let mut c = command(how, r, fd);
    unsafe {
        c.pre_exec(move || match libc::fcntl(fd, libc::F_SETFD, 0) {
            -1 => Err(std::io::Error::last_os_error()),
            _ => Ok(()),
        });
    }
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    let mut proc = tied(&mut c, libc::SIGINT).spawn()?;
    let err = proc.stderr.take().map(OwnedFd::from);
    let pid = proc.id();
    let mut child = Child { proc, err: None, line: vec![], last: String::new(), begun: false };
    let added = (|| {
        let err = err?;
        unsafe {
            let flags = libc::fcntl(err.as_raw_fd(), libc::F_GETFL);
            libc::fcntl(err.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
        child.err = Some(err.try_clone().ok()?.into());
        let ends = unsafe { libc::syscall(libc::SYS_pidfd_open, child.proc.id(), 0) } as i32;
        let ends = (ends >= 0).then(|| unsafe { OwnedFd::from_raw_fd(ends) })?;
        let says = app.lp.insert_source(Generic::new(err, Interest::READ, Mode::Level), move |_, _, app: &mut App| Ok(if hear(app, id, pid) { PostAction::Continue } else { PostAction::Remove }));
        let gone = app.lp.insert_source(Generic::new(ends, Interest::READ, Mode::Level), move |_, _, app: &mut App| {
            // (Its last words may say that it had begun.)
            hear(app, id, pid);
            if let Some(mut c) = app.child.take_if(|_| app.st.take.reel.as_ref().is_some_and(|r| r.id == id)) {
                if !c.proc.wait().is_ok_and(|s| s.success()) {
                    eprintln!("dotshell: the recorder ({how:?}) ended: {}", c.last);
                }
            }
            super::happens(app, id, Ev::Exit);
            Ok(PostAction::Remove)
        });
        says.ok().zip(gone.ok())
    })();
    if added.is_none() {
        let _ = child.proc.kill();
        let _ = child.proc.wait();
        return Err(std::io::ErrorKind::Other.into());
    }
    app.child = Some(child);
    Ok(())
}

/// Reads what the recorder `pid` has said. False: it will say no more. (Its
/// pipe may end after another has taken over from it.)
fn hear(app: &mut App, id: u32, pid: u32) -> bool {
    let mut buf = [0u8; 4096];
    let mut begins = false;
    let more = loop {
        let Some(c) = app.child.as_mut().filter(|c| c.proc.id() == pid) else { break false };
        let Some(err) = c.err.as_mut() else { break false };
        let n = match err.read(&mut buf) {
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break true,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            n => n.unwrap_or(0),
        };
        if n == 0 {
            break false;
        }
        for &b in &buf[..n] {
            if b != b'\n' {
                if c.line.len() < 400 {
                    c.line.push(b);
                }
                continue;
            }
            let said = String::from_utf8_lossy(&c.line).trim().to_string();
            c.line.clear();
            begins |= !c.begun && said.contains(BEGUN);
            c.begun |= begins;
            if !said.is_empty() {
                c.last = said;
            }
        }
    };
    if begins {
        super::happens(app, id, Ev::Picture);
    }
    more
}

pub fn pid(app: &App) -> Option<u32> {
    app.child.as_ref().map(|c| c.proc.id())
}

pub fn signal(app: &App, s: i32) {
    if let Some(c) = &app.child {
        unsafe { libc::kill(c.proc.id() as i32, s) };
    }
}

/// The shell starts over: the recorder ends first.
pub fn quit(app: &mut App) {
    signal(app, libc::SIGINT);
    let Some(mut c) = app.child.take() else { return };
    let t = Instant::now();
    while t.elapsed() < Duration::from_millis(1500) {
        if !matches!(c.proc.try_wait(), Ok(None)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let _ = c.proc.kill();
    let _ = c.proc.wait();
}

/// ~/Videos, or what is it here.
pub fn folder() -> Option<PathBuf> {
    let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let home = var("HOME")?;
    let named = var("XDG_VIDEOS_DIR").or_else(|| hand::user_dir("XDG_VIDEOS_DIR", &home, &hand::user_dirs()?));
    Some(named.map_or_else(|| Path::new(&home).join("Videos"), PathBuf::from))
}

/// A name in `dir` that no film has yet, nor one still being made.
pub fn fresh(dir: &Path) -> PathBuf {
    let name = hand::name("mkv");
    let stem = name.trim_end_matches(RAW);
    (1..)
        .map(|n| dir.join(if n == 1 { name.clone() } else { format!("{stem}-{n}{RAW}") }))
        .find(|p| !p.exists() && !p.with_extension("mp4").exists())
        .expect("a name")
}

/// Bytes free for us there.
pub fn room(dir: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    (unsafe { libc::statvfs(c.as_ptr(), &mut s) } == 0).then(|| s.f_bavail as u64 * s.f_frsize as u64)
}

/// One of ffmpeg's programs, which goes with the thread that starts it.
pub fn tool(name: &str) -> Command {
    let mut c = Command::new(name);
    c.stdin(Stdio::null());
    tied(&mut c, libc::SIGKILL);
    c
}

fn ffmpeg() -> Command {
    let mut c = tool("ffmpeg");
    c.args(["-nostdin", "-v", "error", "-y"]);
    c
}

/// What a player must be able to do for 60 of these a second (by H.264's
/// table A-1, in blocks of 16 x 16).
pub fn level((w, h): (u32, u32)) -> &'static str {
    match w.div_ceil(16) * h.div_ceil(16) {
        0..=8704 => "4.2",
        8705..=16384 => "5.1",
        16385..=34560 => "5.2",
        _ => "6.2",
    }
}

/// A recorder's file as an mp4 that plays before all of it is there, `long`
/// at least: nothing is encoded, but the last picture stays for as long as it
/// was on the screen (a recorder writes one when something changes).
/// `how` it was made: neither recorder says what its colours are, or it says
/// something else. `sound`: with that, if it has any.
pub fn finish(raw: &Path, long: Option<Duration>, how: Option<How>, px: Option<(u32, u32)>, sound: bool) -> Option<PathBuf> {
    let (part, film) = (raw.with_extension("mp4.part"), raw.with_extension("mp4"));
    let size = std::fs::metadata(raw).map_or(0, |m| m.len());
    if raw.parent().and_then(room).is_some_and(|r| r < size + (64 << 20)) {
        return None;
    }
    // (Nobody else's film is written over, and one that was made already is
    // not made again.)
    if film.exists() {
        return None;
    }
    // (Matroska counts in milliseconds. A GPU's encoder may write pictures out
    // of their order: each has two times, and unsaid, setts makes them one.)
    let last = long.map_or(0, |d| d.as_millis());
    // (The GPU's makes its colours BT.601's, whatever the size. Unsaid, a
    // browser takes them for BT.709's, and pink is orange.)
    let matrix = if how.or_else(|| whose(raw)) == Some(How::Cpu) { 1 } else { 6 };
    let colours = format!(":colour_primaries=1:transfer_characteristics=1:matrix_coefficients={matrix}");
    let level = px.map_or(String::new(), |p| format!(":level={}", level(p)));
    let filter = format!("setts=pts=PTS:dts=DTS:duration='if(eq(NEXT_PTS,NOPTS),max(DURATION,{last}-if(eq(DTS,NOPTS),PTS,DTS)),NEXT_PTS-PTS)',h264_metadata=video_full_range_flag=0{colours}{level}");
    let mut c = ffmpeg();
    c.arg("-i").arg(raw).args(["-map", "0:v:0"]);
    if sound {
        c.args(["-map", "0:a:0?"]);
    }
    let done = c.args(["-c", "copy", "-bsf:v", &filter, "-movflags", "+faststart", "-video_track_timescale", "60000", "-f", "mp4"]).arg(&part).status();
    if done.is_ok_and(|s| s.success()) && !film.exists() && std::fs::rename(&part, &film).is_ok() {
        return Some(film);
    }
    let _ = std::fs::remove_file(&part);
    None
}

/// Which recorder's file it is, of one whose shell is gone: x264 writes its
/// name in the first of it.
pub fn whose(raw: &Path) -> Option<How> {
    let b = head(raw).ok()?;
    Some(if b.windows(4).any(|w| w == b"x264") { How::Cpu } else { How::Gpu })
}

fn head(raw: &Path) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let mut b = Vec::new();
    std::fs::File::open(raw)?.take(64 << 10).read_to_end(&mut b)?;
    Ok(b)
}

/// Is there sound in it, or was it only asked for?
pub fn aloud(raw: &Path) -> bool {
    head(raw).is_ok_and(|b| b.windows(5).any(|w| w == b"A_AAC"))
}

/// Is there a picture in a recorder's file? What comes before the first
/// (a "cluster" of them) is some hundreds of bytes.
pub fn begun(raw: &Path) -> bool {
    match head(raw) {
        Ok(b) => b.windows(4).any(|w| w == [0x1f, 0x43, 0xb6, 0x75]),
        // (There may be, and it is not to be thrown away.)
        Err(e) => e.kind() != std::io::ErrorKind::NotFound,
    }
}

/// All that is to be done to a recorder's file: the film, and its first
/// picture.
/// If it can't be made an mp4, the file it was is the film.
pub fn develop(raw: &Path, long: Option<Duration>, how: Option<How>, px: Option<(u32, u32)>, sound: bool, small: (u32, u32)) -> (PathBuf, Vec<Pixmap>) {
    std::thread::scope(|s| {
        let pictures = s.spawn(|| frames(raw, small, "scale", 1));
        let film = finish(raw, long, how, px, sound);
        let pictures = pictures.join().unwrap_or_default();
        if film.is_some() {
            let _ = std::fs::remove_file(raw);
        }
        (film.unwrap_or_else(|| raw.into()), pictures)
    })
}

/// How long a print plays, and how many pictures of that a second.
const PLAYS: u32 = 4;
pub const RATE: u32 = 8;

/// The start of a film as it was, for its print.
pub fn plays(film: &Path, small: (u32, u32)) -> Vec<Pixmap> {
    frames(film, small, &format!("fps={RATE},scale"), PLAYS * RATE)
}

/// The first `most` pictures of a film, `w` x `h`.
fn frames(film: &Path, (w, h): (u32, u32), how: &str, most: u32) -> Vec<Pixmap> {
    let out = ffmpeg()
        .args(["-skip_loop_filter", "all", "-t", &PLAYS.to_string(), "-i"])
        .arg(film)
        .args(["-fps_mode", "passthrough", "-frames:v", &most.to_string(), "-vf", &format!("{how}={w}:{h}:flags=area"), "-f", "rawvideo", "-pix_fmt", "rgba", "-"])
        .stderr(Stdio::null())
        .output();
    let Ok(out) = out else { return vec![] };
    out.stdout
        .chunks_exact((w * h * 4) as usize)
        .filter_map(|c| Pixmap::from_vec(c.to_vec(), tiny_skia::IntSize::from_wh(w, h)?))
        .collect()
}

/// A name that `fresh` gave: 2026-12-22-160512_dotshell.mkv, or with -2.
pub fn ours(p: &Path) -> bool {
    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let Some(rest) = name.strip_suffix(RAW) else { return false };
    let b = rest.as_bytes();
    let day = b.len() >= 17 && b[..17].iter().enumerate().all(|(i, c)| if [4, 7, 10].contains(&i) { *c == b'-' } else { c.is_ascii_digit() });
    day && (b.len() == 17 || b[17] == b'-' && b.len() > 18 && b[18..].iter().all(u8::is_ascii_digit))
}

/// Stands beside a recorder's file for as long as that has a microphone in
/// it: whoever finds the two, though this shell is gone, is to know.
fn hushed(raw: &Path) -> PathBuf {
    raw.with_extension("hush")
}

pub fn hush(raw: &Path) {
    // (If that can't be said, there is no such file.)
    if std::fs::File::create(hushed(raw)).is_err() {
        let _ = std::fs::remove_file(raw);
    }
}

/// A recorder's file goes, and what was said of it.
pub fn discard(raw: &Path) {
    if !matches!(std::fs::remove_file(raw), Err(e) if e.kind() != std::io::ErrorKind::NotFound) {
        let _ = std::fs::remove_file(hushed(raw));
    }
}

/// What a recorder left when its shell died, as a film.
pub fn recover(raw: &Path) {
    let hush = hushed(raw).exists();
    // It was one already, all of it (or it had not that name), and only this
    // was still to go.
    let long = |p: &Path| std::fs::metadata(p).map_or(0, |m| m.len());
    if long(raw) > 0 && long(&raw.with_extension("mp4")) >= long(raw) / 10 * 9 {
        return discard(raw);
    }
    if !begun(raw) || finish(raw, None, None, None, !hush).is_some() || hush {
        discard(raw);
    }
}

/// What recorders left when their shell died, as films.
pub fn leftovers() {
    let Some(dir) = folder() else { return };
    let left: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| ours(p)).collect();
    if left.is_empty() {
        return;
    }
    let _ = std::thread::Builder::new().name("films".into()).spawn(move || {
        // (One may be at its last pictures still.)
        std::thread::sleep(Duration::from_secs(3));
        left.iter().for_each(|p| recover(p));
    });
}

/// Into the trash, as the desktop has it (`data`/Trash): it can be had back.
pub fn trash(film: &Path, data: &Path, when: &str) -> std::io::Result<PathBuf> {
    let (files, info) = (data.join("Trash/files"), data.join("Trash/info"));
    std::fs::create_dir_all(&files)?;
    std::fs::create_dir_all(&info)?;
    let name = film.file_name().and_then(|n| n.to_str()).ok_or(std::io::ErrorKind::InvalidInput)?;
    for n in 1..1000 {
        let name = if n == 1 { name.to_string() } else { format!("{n}-{name}") };
        let note = info.join(format!("{name}.trashinfo"));
        // The note first: whoever makes it has the name.
        let made = std::fs::OpenOptions::new().write(true).create_new(true).open(&note);
        match made {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
            Ok(mut f) => {
                use std::io::Write;
                let uri = hand::uri(film);
                let to = files.join(&name);
                let done = write!(f, "[Trash Info]\nPath={}\nDeletionDate={when}\n", uri.trim_start_matches("file://")).and_then(|_| std::fs::rename(film, &to));
                return match done {
                    Ok(()) => Ok(to),
                    Err(e) => {
                        let _ = std::fs::remove_file(&note);
                        Err(e)
                    }
                };
            }
        }
    }
    Err(std::io::ErrorKind::AlreadyExists.into())
}
