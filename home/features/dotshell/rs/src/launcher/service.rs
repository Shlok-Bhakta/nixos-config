// The launcher's work away from the main thread: reading the applications,
// the clipboard history and its pictures, and doing what a chosen row means
// (copying clips, the power actions). cliphist is the clipboard store, and a
// clip goes back through wl-copy with its own type; logind and MPRIS are
// spoken to over D-Bus. Plain text is copied by the App itself.
use super::apps::{self, Cells, Entry};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use crate::gfx::Pic;
use tiny_skia::Pixmap;

#[derive(Clone, Debug)]
pub enum Ask {
    LoadApps,
    /// Read the history and decode its pictures; `held` are ids whose row
    /// picture is already decoded.
    Clips { held: Vec<String> },
    /// A text clip in full, for the left pane.
    Peek(String),
    /// A picture clip at the left pane's size.
    Look(String),
    CopyClip(String),
    /// Pause the players and lock.
    Lock,
    /// A logind Manager method: Suspend, Hibernate, Reboot, PowerOff.
    Power(&'static str),
    /// Hyprland's window list.
    Windows,
    /// zoxide's directories.
    Dirs,
}

#[derive(Clone, Debug)]
pub struct Picture {
    pub size: String,
    pub kind: String,
    pub w: u32,
    pub h: u32,
}

#[derive(Clone, Debug)]
pub struct Clip {
    pub id: String,
    pub text: String,
    pub image: Option<Picture>,
}

pub enum Fact {
    Apps(Vec<Entry>),
    Clips(Vec<Clip>),
    /// More row pictures.
    Thumbs(Vec<(String, Pic)>),
    Peek(String, String),
    Look(String, Pic),
    Windows(Vec<super::Window>),
    Dirs(Vec<String>),
}

pub fn thumb_dir() -> PathBuf {
    PathBuf::from(std::env::var("XDG_RUNTIME_DIR").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/tmp".into())).join("dotshell-clips")
}

pub fn start(report: impl Fn(Fact) + Send + Sync + 'static) -> mpsc::Sender<Ask> {
    let (tx, rx) = mpsc::channel::<Ask>();
    let report = Arc::new(report);
    std::thread::spawn(move || {
        // Icons are read once per name for the life of the shell.
        let known: Arc<Mutex<HashMap<String, Option<Cells>>>> = Arc::default();
        let loading = Arc::new(AtomicBool::new(false));
        let listing = Arc::new(AtomicBool::new(false));
        for ask in rx {
            let report = report.clone();
            match ask {
                Ask::LoadApps => {
                    if loading.swap(true, Ordering::SeqCst) {
                        continue;
                    }
                    let (known, loading) = (known.clone(), loading.clone());
                    std::thread::spawn(move || {
                        let list = apps::load(&mut known.lock().unwrap());
                        loading.store(false, Ordering::SeqCst);
                        report(Fact::Apps(list));
                    });
                }
                Ask::Clips { held } => {
                    if listing.swap(true, Ordering::SeqCst) {
                        continue;
                    }
                    let listing = listing.clone();
                    std::thread::spawn(move || {
                        clips(&*report, &held);
                        listing.store(false, Ordering::SeqCst);
                    });
                }
                Ask::Peek(id) => {
                    std::thread::spawn(move || {
                        let out = Command::new("cliphist").arg("decode").arg(&id).stdin(Stdio::null()).stderr(Stdio::null()).output();
                        if let Ok(o) = out {
                            let text: String = String::from_utf8_lossy(&o.stdout).chars().take(6000).collect();
                            report(Fact::Peek(id, text));
                        }
                    });
                }
                Ask::Look(id) => {
                    std::thread::spawn(move || {
                        if let Some(p) = fetched(&id).and_then(|f| picture(&f, Fit::Within(576.0, 1020.0))) {
                            report(Fact::Look(id, Pic::new(p)));
                        }
                    });
                }
                Ask::CopyClip(id) => {
                    std::thread::spawn(move || {
                        let Ok(mut dec) = Command::new("cliphist").arg("decode").arg(&id).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else { return };
                        if let Some(out) = dec.stdout.take() {
                            let _ = Command::new("wl-copy").stdin(Stdio::from(out)).stdout(Stdio::null()).stderr(Stdio::null()).status();
                        }
                        let _ = dec.wait();
                    });
                }
                Ask::Lock => {
                    std::thread::spawn(|| {
                        async_io::block_on(pause_players());
                        let _ = Command::new("dotshell-lock").stdout(Stdio::null()).stderr(Stdio::null()).status();
                    });
                }
                Ask::Power(method) => {
                    std::thread::spawn(move || async_io::block_on(logind(method)));
                }
                Ask::Windows => report(Fact::Windows(windows())),
                Ask::Dirs => {
                    std::thread::spawn(move || {
                        let Ok(o) = Command::new("zoxide").args(["query", "--list"]).stdin(Stdio::null()).stderr(Stdio::null()).output() else { return };
                        let list = String::from_utf8_lossy(&o.stdout).lines().filter(|l| !l.is_empty()).take(500).map(String::from).collect();
                        report(Fact::Dirs(list));
                    });
                }
            }
        }
    });
    tx
}

/// The mapped windows, from Hyprland's socket.
fn windows() -> Vec<super::Window> {
    let Some(Ok(serde_json::Value::Array(list))) = crate::sources::hypr("j/clients").map(|t| serde_json::from_str(&t)) else { return vec![] };
    list.iter()
        .filter(|c| c["mapped"].as_bool() != Some(false) && c["hidden"].as_bool() != Some(true))
        .map(|c| {
            let s = |k: &str| c[k].as_str().unwrap_or("").to_string();
            super::Window { address: s("address"), class: s("class"), title: s("title"), workspace: c["workspace"]["name"].as_str().unwrap_or("").to_string(), focus: c["focusHistoryID"].as_i64().unwrap_or(99) }
        })
        .filter(|w| !w.address.is_empty())
        .collect()
}

async fn logind(method: &str) {
    let Some(c) = crate::bus::system() else { return };
    // Interactive, as systemctl is: polkit may ask.
    let _ = c.call_method(Some("org.freedesktop.login1"), "/org/freedesktop/login1", Some("org.freedesktop.login1.Manager"), method, &(true,)).await;
}

async fn pause_players() {
    let Some(c) = crate::bus::session() else { return };
    let Ok(m) = c.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "ListNames", &()).await else { return };
    let names: Vec<String> = m.body().deserialize().unwrap_or_default();
    for n in names.iter().filter(|n| n.starts_with("org.mpris.MediaPlayer2.")) {
        let _ = c.call_method(Some(n.as_str()), "/org/mpris/MediaPlayer2", Some("org.mpris.MediaPlayer2.Player"), "Pause", &()).await;
    }
}

/// "[[ binary data 170 KiB png 1920x1080 ]]"
fn binary(body: &str) -> Option<Picture> {
    let inner = body.strip_prefix("[[ binary data ")?.strip_suffix(" ]]")?;
    let t: Vec<&str> = inner.split(' ').collect();
    if !(t.len() == 3 || t.len() == 4) || t[..3].iter().any(|s| s.is_empty()) {
        return None;
    }
    let (mut w, mut h) = (0, 0);
    if t.len() == 4 {
        let (a, b) = t[3].split_once('x')?;
        w = a.parse().ok()?;
        h = b.parse().ok()?;
    }
    Some(Picture { size: format!("{} {}", t[0], t[1]), kind: t[2].to_uppercase(), w, h })
}

/// The clipboard history, the newest first.
pub fn list() -> Option<Vec<Clip>> {
    let o = Command::new("cliphist").arg("list").stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    let text = String::from_utf8_lossy(&o.stdout);
    let list = text
        .split('\n')
        .filter(|l| !l.is_empty())
        .take(300)
        .map(|l| {
            let (id, body) = l.split_once('\t').unwrap_or(("", l));
            Clip { id: id.to_string(), text: body.to_string(), image: binary(body) }
        })
        .collect();
    Some(list)
}

/// Rows with a picture on them, and how many are made at a time.
pub const PICTURES: usize = 80;
const FEW: usize = 5;
/// How far back a picture that was just taken is looked for.
const RECENT: usize = 6;

/// Takes these pictures out of the history. Only what is the same to the last
/// byte goes, and only if it is among the newest.
pub fn forget(pictures: &[Arc<Vec<u8>>]) {
    let Ok(o) = Command::new("cliphist").arg("list").stdin(Stdio::null()).stderr(Stdio::null()).output() else { return };
    for line in o.stdout.split(|b| *b == b'\n').filter(|l| !l.is_empty()).take(RECENT) {
        let text = String::from_utf8_lossy(line);
        let Some((id, _)) = text.split_once('\t').filter(|(_, body)| binary(body).is_some()) else { continue };
        let Ok(is) = Command::new("cliphist").args(["decode", id]).stdin(Stdio::null()).stderr(Stdio::null()).output() else { continue };
        if !pictures.iter().any(|p| ***p == *is.stdout) {
            continue;
        }
        let Ok(mut c) = Command::new("cliphist").arg("delete").stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() else { return };
        if let Some(mut to) = c.stdin.take() {
            let _ = to.write_all(line).and_then(|_| to.write_all(b"\n"));
        }
        let _ = c.wait();
        let _ = std::fs::remove_file(thumb_dir().join(format!("{id}.img")));
    }
}

fn clips(report: &dyn Fn(Fact), held: &[String]) {
    let Some(list) = list() else { return };
    let ids: Vec<String> = list.iter().filter(|c| c.image.is_some()).take(PICTURES).map(|c| c.id.clone()).collect();
    report(Fact::Clips(list));

    // Pictures are decoded once into the runtime directory; files for
    // entries no longer in the history go. A picture is written beside its
    // name and renamed into place, so nothing ever reads half a file.
    let dir = thumb_dir();
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if let Some(id) = name.strip_suffix(".img") {
                if !ids.iter().any(|i| i == id) {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
    }
    // A few at a time, the newest first: the first ones are in sight.
    for some in ids.chunks(FEW) {
        let new = some.iter().filter(|id| !held.contains(id)).filter_map(|id| Some((id.clone(), Pic::new(picture(&fetched(id)?, Fit::Height(68.0))?))));
        let new: Vec<_> = new.collect();
        if !new.is_empty() {
            report(Fact::Thumbs(new));
        }
    }
}

/// A picture clip's file, made if there is none yet.
fn fetched(id: &str) -> Option<PathBuf> {
    let dir = thumb_dir();
    let img = dir.join(format!("{id}.img"));
    if std::fs::metadata(&img).is_ok_and(|m| m.len() > 0) {
        return Some(img);
    }
    // (Two may want the same one: each has a file of its own until it is whole.)
    static NTH: AtomicU32 = AtomicU32::new(0);
    let tmp = dir.join(format!("{id}.{}.tmp", NTH.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::create_dir_all(&dir);
    let to = std::fs::File::create(&tmp).ok()?;
    let ok = Command::new("cliphist").arg("decode").arg(id).stdin(Stdio::null()).stdout(to).stderr(Stdio::null()).status().is_ok_and(|s| s.success());
    let ok = ok && std::fs::metadata(&tmp).is_ok_and(|m| m.len() > 0) && std::fs::rename(&tmp, &img).is_ok();
    if !ok {
        let _ = std::fs::remove_file(&tmp);
    }
    ok.then_some(img)
}

pub enum Fit {
    Height(f32),
    Within(f32, f32),
}

/// A picture file decoded and scaled down (never up), premultiplied.
pub fn picture(path: &std::path::Path, fit: Fit) -> Option<Pixmap> {
    let mut data = vec![];
    std::fs::File::open(path).ok()?.read_to_end(&mut data).ok()?;
    let img = image::load_from_memory(&data).ok()?;
    let (w, h) = (img.width() as f32, img.height() as f32);
    let s = match fit {
        Fit::Height(t) => t / h,
        Fit::Within(mw, mh) => (mw / w).min(mh / h),
    }
    .min(1.0);
    let (tw, th) = ((w * s).round().max(1.0) as u32, (h * s).round().max(1.0) as u32);
    let img = if s < 1.0 { img.resize_exact(tw, th, image::imageops::FilterType::Triangle) } else { img };
    let rgba = img.to_rgba8();
    let mut pm = Pixmap::new(rgba.width(), rgba.height())?;
    for (d, s) in pm.pixels_mut().iter_mut().zip(rgba.pixels()) {
        *d = tiny_skia::ColorU8::from_rgba(s[0], s[1], s[2], s[3]).premultiply();
    }
    Some(pm)
}
