// What was sent along with messages, and people's pictures: fetched and made
// smaller on a thread of its own, one after the other, what was asked for
// last first (that is what is being looked at).
use crate::gfx::Pic;
use crate::imsg;
use crate::phone::Sent;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};
use tiny_skia::Pixmap;

/// As big as a picture is ever shown among messages, twice over.
const SMALL: (u32, u32) = (900, 440);
const BIG: (u32, u32) = (2560, 1600);
const FACE: u32 = 96;
/// So many pictures are kept, and so many bytes loaded without a click.
const KEPT: usize = 120;
const EAGER: u64 = 40 << 20;

pub enum Shot {
    Asked,
    Here(Pic, Arc<Vec<u8>>),
    /// And why.
    Gone(String),
}

enum Ask {
    Small(String),
    Big(String, Arc<Vec<u8>>),
    Open(Sent),
    Faces(Arc<HashMap<String, Vec<u8>>>),
}

pub enum Got {
    Small(String, Result<(Pixmap, Arc<Vec<u8>>), String>),
    Big(String, Option<Pixmap>),
    /// A file, once clicked: nothing while it is fetched, then what became of it.
    File(String, String),
    Face(String, Pixmap),
}

pub struct Album {
    tx: mpsc::Sender<Ask>,
    pub shots: HashMap<String, Shot>,
    order: VecDeque<String>,
    big: Option<(String, Pic)>,
    /// The one looked at.
    want: String,
    pub files: HashMap<String, String>,
    pub faces: HashMap<String, Pic>,
    known: Arc<HashMap<String, Vec<u8>>>,
}

impl Album {
    pub fn new(send: impl Fn(Got) + Send + 'static) -> Album {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || work(rx, send));
        Album { tx, shots: HashMap::new(), order: VecDeque::new(), big: None, want: String::new(), files: HashMap::new(), faces: HashMap::new(), known: Default::default() }
    }

    /// The picture, asked for if it has not been.
    pub fn shot(&mut self, s: &Sent) -> &Shot {
        if !self.shots.contains_key(&s.guid) {
            let shot = if s.bytes > EAGER {
                Shot::Gone("Big: click to load".into())
            } else {
                let _ = self.tx.send(Ask::Small(s.guid.clone()));
                Shot::Asked
            };
            self.shots.insert(s.guid.clone(), shot);
            self.order.push_back(s.guid.clone());
            while self.order.len() > KEPT {
                if let Some(old) = self.order.pop_front() {
                    self.shots.remove(&old);
                }
            }
        }
        &self.shots[&s.guid]
    }

    /// It did not come: once more.
    pub fn again(&mut self, guid: &str) {
        self.shots.insert(guid.into(), Shot::Asked);
        let _ = self.tx.send(Ask::Small(guid.into()));
    }

    /// The picture as large as it is of use; until it is there, the small one.
    pub fn large(&mut self, guid: &str) -> Option<&Pic> {
        if self.big.as_ref().is_some_and(|b| b.0 == guid) {
            return self.big.as_ref().map(|b| &b.1);
        }
        match self.shots.get(guid) {
            Some(Shot::Here(p, _)) => Some(p),
            _ => None,
        }
    }

    pub fn enlarge(&mut self, guid: &str) {
        self.want = guid.into();
        if let Some(Shot::Here(_, bytes)) = self.shots.get(guid) {
            let _ = self.tx.send(Ask::Big(guid.into(), bytes.clone()));
        }
    }

    pub fn shut(&mut self) {
        self.big = None;
        self.want.clear();
    }

    /// Fetches a file and opens it in whatever is for it.
    pub fn open(&mut self, s: &Sent) {
        if self.files.get(&s.guid).is_some_and(|f| f.is_empty()) {
            return;
        }
        self.files.insert(s.guid.clone(), String::new());
        let _ = self.tx.send(Ask::Open(s.clone()));
    }

    /// The picture as it was sent, once it is here.
    pub fn bytes(&self, guid: &str) -> Option<Arc<Vec<u8>>> {
        match self.shots.get(guid) {
            Some(Shot::Here(_, b)) => Some(b.clone()),
            _ => None,
        }
    }

    pub fn keep(&mut self, s: &Sent) -> bool {
        let Some(Shot::Here(_, bytes)) = self.shots.get(&s.guid) else { return false };
        let kept = downloads().and_then(|d| save(&d, &named(&s.name, bytes), bytes)).is_some();
        self.files.insert(s.guid.clone(), if kept { "In Downloads" } else { "Not saved" }.into());
        kept
    }

    /// Lets go of what was fetched. (Some may be on its way: it is asked for
    /// again once it is wanted.)
    pub fn empty(&mut self) {
        self.shots.clear();
        self.order.clear();
        self.shut();
    }

    pub fn meet(&mut self, faces: &Arc<HashMap<String, Vec<u8>>>) {
        if !Arc::ptr_eq(faces, &self.known) {
            self.known = faces.clone();
            let _ = self.tx.send(Ask::Faces(faces.clone()));
        }
    }

    pub fn got(&mut self, g: Got) {
        match g {
            Got::Small(guid, r) => {
                let shot = match r {
                    Ok((pm, bytes)) => Shot::Here(Pic::new(pm), bytes),
                    Err(why) => Shot::Gone(why),
                };
                // (It may have been let go of meanwhile.)
                if let Some(s) = self.shots.get_mut(&guid) {
                    *s = shot;
                }
                if self.want == guid {
                    self.enlarge(&guid);
                }
            }
            Got::Big(guid, pm) if guid == self.want => self.big = pm.map(|pm| (guid, Pic::new(pm))),
            Got::Big(..) => {}
            Got::File(guid, what) => {
                self.files.insert(guid, what);
            }
            Got::Face(key, pm) => {
                self.faces.insert(key, Pic::new(pm));
            }
        }
    }
}

fn work(rx: mpsc::Receiver<Ask>, send: impl Fn(Got)) {
    let mut todo = vec![];
    let dir = Temp(std::env::temp_dir().join(format!("dotshell-messages-{}", std::process::id())));
    loop {
        if todo.is_empty() {
            let Ok(a) = rx.recv() else { return };
            todo.push(a);
        }
        todo.extend(rx.try_iter());
        match todo.pop() {
            Some(Ask::Small(guid)) => {
                let r = imsg::fetch(&guid).and_then(|b| Ok((decode(&b, SMALL).ok_or("Can't show this")?, Arc::new(b))));
                send(Got::Small(guid, r));
            }
            Some(Ask::Big(guid, bytes)) => {
                let pm = decode(&bytes, BIG);
                send(Got::Big(guid, pm));
            }
            Some(Ask::Open(s)) => {
                let what = imsg::fetch(&s.guid).map(|b| show(&dir.0, &s, &b)).unwrap_or_else(|e| e);
                send(Got::File(s.guid, what));
            }
            Some(Ask::Faces(all)) => {
                for (key, data) in all.iter() {
                    if let Some(pm) = decode(data, (FACE * 2, FACE)) {
                        send(Got::Face(key.clone(), pm));
                    }
                }
            }
            None => {}
        }
    }
}

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A picture the way up it was taken, no larger than fits `most`.
pub fn decode(data: &[u8], most: (u32, u32)) -> Option<Pixmap> {
    use image::ImageDecoder;
    let mut d = image::ImageReader::new(std::io::Cursor::new(data)).with_guessed_format().ok()?.into_decoder().ok()?;
    let turn = d.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    // (It lies on its side in the file.)
    use image::metadata::Orientation::*;
    let most = if matches!(turn, Rotate90 | Rotate270 | Rotate90FlipH | Rotate270FlipH) { (most.1, most.0) } else { most };
    let mut img = image::DynamicImage::from_decoder(d).ok()?;
    let s = (most.0 as f32 / img.width() as f32).min(most.1 as f32 / img.height() as f32);
    if s < 1.0 {
        // (Fast, and as good as any at a fraction of the size.)
        img = img.thumbnail(most.0.max(most.1), most.0.max(most.1)).resize(most.0, most.1, image::imageops::FilterType::Triangle);
    }
    img.apply_orientation(turn);
    let rgba = img.to_rgba8();
    let mut pm = Pixmap::new(rgba.width(), rgba.height())?;
    for (d, s) in pm.pixels_mut().iter_mut().zip(rgba.pixels()) {
        *d = tiny_skia::ColorU8::from_rgba(s[0], s[1], s[2], s[3]).premultiply();
    }
    Some(pm)
}

/// What the sender called it, fit for a file here: no folders, not hidden,
/// and with the ending of what it is (a HEIC comes as a JPEG).
fn named(name: &str, data: &[u8]) -> String {
    let clean: String = name.chars().map(|c| if c == '/' || c == '\\' || c.is_control() { '_' } else { c }).take(120).collect();
    let clean = clean.trim_start_matches(['.', '-', ' ']).trim_end();
    let clean = if clean.is_empty() { "attachment" } else { clean };
    let (stem, ext) = clean.rsplit_once('.').unwrap_or((clean, ""));
    let is = match image::guess_format(data) {
        Ok(image::ImageFormat::Jpeg) if !["jpg", "jpeg"].contains(&ext.to_lowercase().as_str()) => "jpg",
        Ok(image::ImageFormat::Png) if !ext.eq_ignore_ascii_case("png") => "png",
        _ => return clean.into(),
    };
    format!("{stem}.{is}")
}

fn downloads() -> Option<PathBuf> {
    let d = PathBuf::from(std::env::var_os("HOME")?).join("Downloads");
    std::fs::create_dir_all(&d).ok()?;
    Some(d)
}

/// Written beside whatever is there already, never over it.
fn save(dir: &Path, name: &str, data: &[u8]) -> Option<PathBuf> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let (stem, ext) = name.rsplit_once('.').map_or((name, String::new()), |(s, e)| (s, format!(".{e}")));
    for i in 0..1000 {
        let p = dir.join(if i == 0 { name.to_string() } else { format!("{stem} ({i}){ext}") });
        match std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&p) {
            Ok(mut f) => return f.write_all(data).is_ok().then_some(p),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(_) => return None,
        }
    }
    None
}

/// Opened if it can only be looked at or listened to. Anything else is not
/// started on a click: it goes to Downloads.
fn show(dir: &Path, s: &Sent, data: &[u8]) -> String {
    const SAFE: [&str; 20] = ["jpg", "jpeg", "png", "gif", "webp", "heic", "mp4", "mov", "m4v", "webm", "mkv", "3gp", "m4a", "mp3", "caf", "amr", "wav", "ogg", "pdf", "txt"];
    let name = named(&s.name, data);
    let safe = name.rsplit_once('.').is_some_and(|(_, e)| SAFE.contains(&e.to_lowercase().as_str()));
    if !safe {
        return if downloads().and_then(|d| save(&d, &name, data)).is_some() { "In Downloads" } else { "Not saved" }.into();
    }
    use std::os::unix::fs::DirBuilderExt;
    let _ = std::fs::DirBuilder::new().mode(0o700).create(dir);
    let Some(p) = save(dir, &name, data) else { return "Couldn't open it".into() };
    let null = std::process::Stdio::null;
    match std::process::Command::new("xdg-open").arg(p).stdin(null()).stdout(null()).stderr(null()).spawn() {
        Ok(mut c) => {
            std::thread::spawn(move || c.wait());
            "Opened".into()
        }
        Err(_) => "Couldn't open it".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_from_elsewhere_stays_in_its_folder() {
        assert_eq!(named("../../.bashrc", b"x"), "_.._.bashrc");
        assert_eq!(named("/etc/passwd", b"x"), "_etc_passwd");
        assert_eq!(named("...", b"x"), "attachment");
        assert_eq!(named("-rf.txt", b"x"), "rf.txt");
        assert_eq!(named("IMG_1.HEIC", &[0xff, 0xd8, 0xff, 0xe0]), "IMG_1.jpg");
        let dir = std::env::temp_dir().join(format!("dotshell-album-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (save(&dir, "a.txt", b"1").unwrap(), save(&dir, "a.txt", b"2").unwrap());
        assert_eq!((std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap()), (b"1".to_vec(), b"2".to_vec()));
        assert!(b.ends_with("a (1).txt"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
