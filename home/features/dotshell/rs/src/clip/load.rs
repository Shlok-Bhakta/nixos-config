// The clips, read from cliphist in a thread of their own, one at a time and
// the one in the gate first: a tap never waits for them, and what has gone
// out of sight before its turn is not read at all. The thread ends with the
// hold; what it has read by then goes with it.
use super::film::{FH, FW};
use super::Frame;
use crate::launcher::service::{list, Clip};
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use tiny_skia::Pixmap;

pub enum Got {
    List(Vec<Clip>),
    Data(String, Frame),
    Pic(String, Option<Arc<Pixmap>>),
}

#[derive(Default)]
struct Want {
    ids: Vec<String>,
    /// The one being read.
    busy: Option<String>,
    over: bool,
}

pub struct Loader(Arc<(Mutex<Want>, Condvar)>);

impl Loader {
    /// `tell` answers whether anybody is still listening.
    pub fn start(tell: impl Fn(Got) -> bool + Send + 'static) -> Loader {
        let want = Arc::new((Mutex::new(Want::default()), Condvar::new()));
        let mine = want.clone();
        let _ = std::thread::Builder::new().name("clips".into()).spawn(move || {
            if !tell(Got::List(list().unwrap_or_default())) {
                return;
            }
            while let Some(id) = next(&mine) {
                let Some(data) = decode(&id).map(Arc::new) else { continue };
                let mime = kind(&data);
                // The bytes first: they may be pasted before the picture is
                // there to see.
                let more = tell(Got::Data(id.clone(), Frame { data: data.clone(), mime, pic: None, blind: false }));
                told(&mine);
                if more && mime.is_some() {
                    tell(Got::Pic(id, small(&data).map(Arc::new)));
                }
            }
        });
        Loader(want)
    }

    /// These are wanted now, in this order, and no others.
    pub fn want(&self, ids: Vec<String>) {
        let mut w = self.0 .0.lock().unwrap_or_else(|e| e.into_inner());
        w.ids = ids;
        self.0 .1.notify_all();
    }
}

#[cfg(test)]
impl Loader {
    pub fn idle() -> Loader {
        Loader(Default::default())
    }
    pub fn next(&self) -> Option<String> {
        next(&self.0)
    }
    pub fn told(&self) {
        told(&self.0)
    }
}

impl Drop for Loader {
    fn drop(&mut self) {
        self.0 .0.lock().unwrap_or_else(|e| e.into_inner()).over = true;
        self.0 .1.notify_all();
    }
}

/// Asked for again while it was read: that has been answered. From here on
/// it has not, though its picture may still be in the making: it was let go of.
fn told(want: &(Mutex<Want>, Condvar)) {
    let mut w = want.0.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(had) = w.busy.take() {
        w.ids.retain(|id| *id != had);
    }
}

fn next(want: &(Mutex<Want>, Condvar)) -> Option<String> {
    let mut w = want.0.lock().unwrap_or_else(|e| e.into_inner());
    // (It could not be read.)
    if let Some(had) = w.busy.take() {
        w.ids.retain(|id| *id != had);
    }
    loop {
        if w.over {
            return None;
        }
        if !w.ids.is_empty() {
            let id = w.ids.remove(0);
            w.busy = Some(id.clone());
            return Some(id);
        }
        w = want.1.wait(w).unwrap_or_else(|e| e.into_inner());
    }
}

/// A clip, whole.
fn decode(id: &str) -> Option<Vec<u8>> {
    let o = Command::new("cliphist").arg("decode").arg(id).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    Some(o.stdout).filter(|d| o.status.success() && !d.is_empty())
}

/// What a picture is offered as; None is text. (Text can begin as a picture
/// does: "BMW" is a bitmap by its first letters.)
pub fn kind(data: &[u8]) -> Option<&'static str> {
    if std::str::from_utf8(data).is_ok() {
        return None;
    }
    image::guess_format(data).ok().map(|f| f.to_mime_type())
}

/// The picture at the frame's size: all of it in sight if it can be, and cut
/// by at most a third where it is much wider or higher than a frame.
fn small(data: &[u8]) -> Option<Pixmap> {
    let img = image::load_from_memory(data).ok()?;
    let (w, h) = (img.width() as f32, img.height() as f32);
    let (a, b) = (FW as f32 / w, FH as f32 / h);
    // (Small things are not blown up.)
    let s = a.max(b).min(a.min(b) * 1.5).min(1.0);
    let (tw, th) = ((w * s).round().max(1.0) as u32, (h * s).round().max(1.0) as u32);
    let img = if s < 1.0 { img.resize_exact(tw, th, image::imageops::FilterType::Triangle) } else { img };
    let (cw, ch) = (tw.min(FW as u32), th.min(FH as u32));
    let rgba = img.crop_imm((tw - cw) / 2, (th - ch) / 2, cw, ch).to_rgba8();
    let mut pm = Pixmap::new(cw, ch)?;
    for (d, s) in pm.pixels_mut().iter_mut().zip(rgba.pixels()) {
        *d = tiny_skia::ColorU8::from_rgba(s[0], s[1], s[2], s[3]).premultiply();
    }
    Some(pm)
}
