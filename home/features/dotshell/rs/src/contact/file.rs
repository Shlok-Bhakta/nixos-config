// A picture that is a file, straight on to the table to be marked
// (`dotshell msg mark <path>`; the picture viewer's E). From there it is as
// a screenshot: Enter and it is on the clipboard, with a print to drag or
// save. The file itself stays as it is.
use super::{hand, Print, Scrim};
use crate::app::App;
use smithay_client_toolkit::reexports::calloop::channel;
use std::path::Path;
use std::sync::Arc;

/// No file is read that is larger than this.
const LARGEST: u64 = 200 << 20;

type Raw = (Arc<Vec<u8>>, (u32, u32));

fn read(path: &Path) -> Option<Raw> {
    if std::fs::metadata(path).ok()?.len() > LARGEST {
        return None;
    }
    let pm = crate::messages::whole(&std::fs::read(path).ok()?)?;
    let size = (pm.width(), pm.height());
    let rgba = pm.pixels().iter().flat_map(|p| {
        let c = p.demultiply();
        [c.red(), c.green(), c.blue(), c.alpha()]
    });
    Some((Arc::new(rgba.collect()), size))
}

/// Where a picture of so many pixels lies in the middle of a screen, whole
/// and no larger than it is.
fn middle((sw, sh): (f32, f32), k: f32, (w, h): (u32, u32)) -> super::Rect {
    let (w, h) = (w as f32 / k, h as f32 / k);
    let s = (0.8 * sw / w).min(0.8 * sh / h).min(1.0);
    let (w, h) = ((w * s).round().max(1.0), (h * s).round().max(1.0));
    let (x, y) = (((sw - w) / 2.0).round(), ((sh - h) / 2.0).round());
    [x, y, x + w, y + h]
}

/// Read off the main thread, and then on to the table on this screen.
pub fn mark(app: &mut App, path: &str, monitor: &str) {
    let (tx, rx) = channel::channel::<Option<Raw>>();
    let (path, monitor) = (Path::new(path).to_path_buf(), monitor.to_string());
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let _ = std::thread::Builder::new().name("file".into()).spawn(move || {
        let _ = tx.send(read(&path));
    });
    let _ = app.lp.insert_source(rx, move |ev, _, app: &mut App| {
        if let channel::Event::Msg(raw) = ev {
            match raw {
                Some(raw) => lay(app, &monitor, raw),
                None => crate::take::say(app, false, "Not a picture", &name),
            }
        }
    });
}

fn lay(app: &mut App, monitor: &str, (rgba, size): Raw) {
    if crate::idle::locked() || app.shot.is_some() || app.st.contact.sel.is_some() {
        return;
    }
    let Some(info) = app.output_named(monitor).and_then(|o| app.outputs.info(&o)) else { return };
    let Some((w, h)) = info.logical_size.map(|s| (s.0 as f32, s.1 as f32)) else { return };
    let k = info.modes.iter().find(|m| m.current).map_or(1.0, |m| (m.dimensions.0.max(m.dimensions.1) as f32 / w.max(h)).max(1.0));
    let from = middle((w, h), k, size);
    super::end(app);
    let mut p = Print::new(monitor, (w, h), from, Scrim::default(), |w, h| super::shrink(&rgba, size, (w, h)));
    (p.px, p.k) = (size, k);
    app.st.contact.print = Some(p);
    let png = hand::encode(rgba.clone(), size);
    app.png = Some(hand::Goods::Picture(png.clone()));
    app.negative = Some(png);
    crate::bench::begin(app, from, (rgba, size));
    super::corner(app, monitor);
    app.dirty_all();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_lies_in_the_middle_whole() {
        assert_eq!(middle((1920.0, 1080.0), 1.0, (200, 100)), [860.0, 490.0, 1060.0, 590.0]);
        let r = middle((1920.0, 1080.0), 1.0, (4000, 3000));
        assert_eq!((r[3] - r[1], r[1]), (864.0, 108.0));
        assert_eq!(((r[2] - r[0]) / (r[3] - r[1]) * 3.0).round(), 4.0);
    }

    #[test]
    fn it_is_read_as_it_is() {
        let dir = std::env::temp_dir().join(format!("dotshell-file-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let of = |rgba: [u8; 4]| hand::encode(Arc::new(rgba.repeat(6)), (3, 2)).get().unwrap();
        let p = dir.join("a picture.png");
        std::fs::write(&p, &*of([200, 100, 50, 255])).unwrap();
        let (px, size) = read(&p).unwrap();
        assert_eq!((size, &px[..4]), ((3, 2), &[200, 100, 50, 255][..]));
        std::fs::write(&p, b"no picture").unwrap();
        assert!(read(&p).is_none() && read(&dir.join("none")).is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
