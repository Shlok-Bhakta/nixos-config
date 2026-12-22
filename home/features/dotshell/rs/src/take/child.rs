// The programs that do the work, and the film's file.
//
// wl-screenrec hands the screen's own buffers to the GPU's encoder; where
// that does not work, wf-recorder encodes on the processor. Either writes
// Matroska, which holds up to its last second whatever becomes of the
// recorder; afterwards ffmpeg puts that into an mp4 as it is, the index
// first, and only then does the first file go. Nothing records sound.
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

fn command(how: How, r: &Reel, to: i32) -> Command {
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
            c.args(["-b", &format!("{} B", rate(r.px) / 8), "-g", &geometry, "-f", &to]);
        }
        How::Cpu => {
            // (60 a second at most; of those that are like the one before
            // only every sixth. Without any, a still screen's film would be
            // in the coder's and the file's buffers, and gone if it is killed.)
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
        let says = app.lp.insert_source(Generic::new(err, Interest::READ, Mode::Level), move |_, _, app: &mut App| Ok(if hear(app, id) { PostAction::Continue } else { PostAction::Remove }));
        let gone = app.lp.insert_source(Generic::new(ends, Interest::READ, Mode::Level), move |_, _, app: &mut App| {
            // (Its last words may say that it had begun.)
            hear(app, id);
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

/// Reads what the recorder has said. False: it will say no more.
fn hear(app: &mut App, id: u32) -> bool {
    let mut buf = [0u8; 4096];
    let mut begins = false;
    let more = loop {
        let Some(c) = app.child.as_mut() else { break false };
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

fn ffmpeg() -> Command {
    let mut c = Command::new("ffmpeg");
    c.args(["-nostdin", "-v", "error", "-y"]).stdin(Stdio::null());
    tied(&mut c, libc::SIGKILL);
    c
}

/// A recorder's file as an mp4 that plays before all of it is there, `long`
/// at least: nothing is encoded, but the last picture stays for as long as it
/// was on the screen (a recorder writes one when something changes).
/// `how` it was made: neither recorder says what its colours are, or it says
/// something else.
pub fn finish(raw: &Path, long: Option<Duration>, how: Option<How>) -> Option<PathBuf> {
    let (part, film) = (raw.with_extension("mp4.part"), raw.with_extension("mp4"));
    let size = std::fs::metadata(raw).map_or(0, |m| m.len());
    if raw.parent().and_then(room).is_some_and(|r| r < size + (64 << 20)) {
        return None;
    }
    // (Matroska counts in milliseconds.)
    let last = long.map_or(0, |d| d.as_millis());
    // (The GPU's makes its colours BT.601's, whatever the size. Unsaid, a
    // browser takes them for BT.709's, and pink is orange.)
    let matrix = if how == Some(How::Cpu) { 1 } else { 6 };
    let colours = format!(":colour_primaries=1:transfer_characteristics=1:matrix_coefficients={matrix}");
    let filter = format!("setts=duration='if(eq(NEXT_PTS,NOPTS),max(DURATION,{last}-PTS),NEXT_PTS-PTS)',h264_metadata=level=4.2:video_full_range_flag=0{colours}");
    let done = ffmpeg().arg("-i").arg(raw).args(["-map", "0:v:0", "-c", "copy", "-bsf:v", &filter, "-movflags", "+faststart", "-video_track_timescale", "60000", "-f", "mp4"]).arg(&part).status();
    if done.is_ok_and(|s| s.success()) && std::fs::rename(&part, &film).is_ok() {
        return Some(film);
    }
    let _ = std::fs::remove_file(&part);
    None
}

/// Is there a picture in a recorder's file? What comes before the first
/// (a "cluster" of them) is some hundreds of bytes.
pub fn begun(raw: &Path) -> bool {
    use std::io::Read;
    let mut b = Vec::new();
    match std::fs::File::open(raw).and_then(|f| f.take(64 << 10).read_to_end(&mut b)) {
        Ok(_) => b.windows(4).any(|w| w == [0x1f, 0x43, 0xb6, 0x75]),
        // (There may be, and it is not to be thrown away.)
        Err(e) => e.kind() != std::io::ErrorKind::NotFound,
    }
}

/// All that is to be done to a recorder's file: the film, and pictures of it.
/// If it can't be made an mp4, the file it was is the film.
pub fn develop(raw: &Path, long: Option<Duration>, how: Option<How>, small: (u32, u32)) -> (PathBuf, Vec<Pixmap>) {
    std::thread::scope(|s| {
        let pictures = s.spawn(|| frames(raw, small));
        let film = finish(raw, long, how);
        let pictures = pictures.join().unwrap_or_default();
        if film.is_some() {
            let _ = std::fs::remove_file(raw);
        }
        (film.unwrap_or_else(|| raw.into()), pictures)
    })
}

/// Pictures from all along a film, `w` x `h`: of its first minute at most,
/// and only those that stand by themselves in it, so little is decoded.
pub fn frames(film: &Path, (w, h): (u32, u32)) -> Vec<Pixmap> {
    let out = ffmpeg()
        .args(["-skip_frame", "nokey", "-t", "60", "-i"])
        .arg(film)
        .args(["-fps_mode", "passthrough", "-frames:v", "24", "-vf", &format!("scale={w}:{h}:flags=area"), "-f", "rawvideo", "-pix_fmt", "rgba", "-"])
        .stderr(Stdio::null())
        .output();
    let Ok(out) = out else { return vec![] };
    out.stdout
        .chunks_exact((w * h * 4) as usize)
        .filter_map(|c| Pixmap::from_vec(c.to_vec(), tiny_skia::IntSize::from_wh(w, h)?))
        .collect()
}

/// What recorders left when their shell died, as films.
pub fn leftovers() {
    let Some(dir) = folder() else { return };
    let left: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.to_string_lossy().ends_with(RAW)).collect();
    if left.is_empty() {
        return;
    }
    let _ = std::thread::Builder::new().name("films".into()).spawn(move || {
        // (One may be at its last pictures still.)
        std::thread::sleep(Duration::from_secs(3));
        left.iter().for_each(|p| {
            if !begun(p) {
                let _ = std::fs::remove_file(p);
                return;
            }
            if finish(p, None, None).is_some() {
                let _ = std::fs::remove_file(p);
            }
        });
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
