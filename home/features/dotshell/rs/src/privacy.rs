// Privacy dots: something is listening (a microphone captured), watching (a
// camera open) or being shown (a screen cast). PipeWire says who captures a
// microphone or a screen (pw.rs); cameras are also opened directly by apps
// (Chromium does), so /dev/video* is watched with inotify and its holders
// read from /proc when one is opened or closed. All event-driven.
//
// While the screen is shared, Quiet is on (no toasts on a call), and goes
// back to how it was when the share ends.
use crate::app::App;
use smithay_client_toolkit::reexports::calloop::{
    channel,
    generic::Generic,
    timer::{TimeoutAction, Timer},
    Interest, LoopHandle, Mode, PostAction, RegistrationToken,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::rc::Rc;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Privacy {
    /// What PipeWire says.
    pub pw: crate::pw::Capture,
    /// Apps holding a camera device open themselves (PipeWire's own hold
    /// is in `pw`).
    pub direct: Vec<String>,
    /// Quiet as it was before a screen share turned it on.
    quiet_before: Option<bool>,
}

impl Privacy {
    pub fn mic(&self) -> &[String] {
        &self.pw.mic
    }
    pub fn camera(&self) -> Vec<String> {
        let mut v = self.pw.camera.clone();
        for d in &self.direct {
            if !v.iter().any(|x| x.eq_ignore_ascii_case(d)) {
                v.push(d.clone());
            }
        }
        v
    }
    pub fn screen(&self) -> &[String] {
        &self.pw.screen
    }

    /// The bar's note on hover: who has what.
    pub fn tip(&self) -> String {
        // Each app with what it holds; apps holding the same things share
        // a part ("screen + camera: Helium · mic: Firefox").
        let mut apps: Vec<(String, Vec<&str>)> = vec![];
        for (what, who) in [("screen", self.screen().to_vec()), ("camera", self.camera()), ("mic", self.mic().to_vec())] {
            for app in who {
                match apps.iter_mut().find(|a| a.0 == app) {
                    Some(a) => a.1.push(what),
                    None => apps.push((app, vec![what])),
                }
            }
        }
        let mut parts: Vec<(Vec<&str>, Vec<String>)> = vec![];
        for (app, whats) in apps {
            match parts.iter_mut().find(|p| p.0 == whats) {
                Some(p) => p.1.push(app),
                None => parts.push((whats, vec![app])),
            }
        }
        parts.iter().map(|(whats, apps)| format!("{}: {}", whats.join(" + "), apps.join(", "))).collect::<Vec<_>>().join(" · ")
    }
}

/// Starts watching; changes land in `app.st.privacy` and the bar.
pub fn start(h: &LoopHandle<'static, App>) {
    let (tx, rx) = channel::channel::<crate::pw::Capture>();
    crate::pw::start(move |c| {
        let _ = tx.send(c);
    });
    h.insert_source(rx, |ev, _, app: &mut App| {
        if let channel::Event::Msg(c) = ev {
            app.st.privacy.pw = c;
            apply(app);
        }
    })
    .ok();
    if let Some((fd, cams)) = Cameras::watch() {
        let cams = Rc::new(RefCell::new(cams));
        let (lp, timer) = (h.clone(), Rc::default());
        look_when_due(h, cams.clone(), Rc::clone(&timer));
        h.insert_source(Generic::new(fd, Interest::READ, Mode::Level), move |_, fd, _: &mut App| {
            cams.borrow_mut().hear(fd.as_raw_fd());
            look_when_due(&lp, cams.clone(), Rc::clone(&timer));
            Ok(PostAction::Continue)
        })
        .ok();
    }
}

/// Reads who holds a camera once there is reason to, by one timer.
fn look_when_due(h: &LoopHandle<'static, App>, cams: Rc<RefCell<Cameras>>, timer: Rc<Cell<Option<RegistrationToken>>>) {
    if let Some(t) = timer.take() {
        h.remove(t);
    }
    let Some(first) = cams.borrow().due(Instant::now()) else { return };
    let mine = timer.clone();
    let t = h.insert_source(Timer::from_duration(first), move |_, _, app: &mut App| {
        match cams.borrow().due(Instant::now()) {
            Some(d) if !d.is_zero() => return TimeoutAction::ToDuration(d),
            None => {}
            Some(_) => {
                let now = holders();
                if now != app.st.privacy.direct {
                    app.st.privacy.direct = now;
                    apply(app);
                }
            }
        }
        cams.borrow_mut().looked(Instant::now());
        mine.set(None);
        TimeoutAction::Drop
    });
    timer.set(t.ok());
}

/// The facts changed: the bar's dots, and Quiet while sharing the screen.
pub fn apply(app: &mut App) {
    let p = &mut app.st.privacy;
    // (Filming it is no different: what comes up would be in it.)
    let sharing = !p.screen().is_empty() || app.st.bar.film.is_some();
    // (So is a picture that is on a wall as well.)
    match (sharing || app.st.displays.mirrored(), p.quiet_before) {
        (true, None) => {
            p.quiet_before = Some(app.st.notifs.quiet);
            app.st.notifs.quiet = true;
        }
        (false, Some(was)) => {
            p.quiet_before = None;
            app.st.notifs.quiet = was;
        }
        _ => {}
    }
    let p = &app.st.privacy;
    app.st.bar.privacy = [!p.mic().is_empty(), !p.camera().is_empty(), sharing];
    app.dirty_all();
}

/// `dotshell --capture`: print who captures what, as it changes (the same
/// watchers as the shell's, without a shell).
pub fn watch() {
    let (tx, rx) = std::sync::mpsc::channel::<(Option<crate::pw::Capture>, Option<Vec<String>>)>();
    let t = tx.clone();
    crate::pw::start(move |c| {
        let _ = t.send((Some(c), None));
    });
    std::thread::spawn(move || {
        let Some((fd, mut cams)) = Cameras::watch() else { return };
        loop {
            let due = cams.due(Instant::now());
            if due.is_some_and(|d| d.is_zero()) {
                let _ = tx.send((None, Some(holders())));
                cams.looked(Instant::now());
                continue;
            }
            let mut p = libc::pollfd { fd: fd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
            if unsafe { libc::poll(&mut p, 1, due.map_or(-1, |d| d.as_millis() as i32 + 1)) } < 0 {
                return;
            }
            cams.hear(fd.as_raw_fd());
        }
    });
    let mut p = Privacy::default();
    let mut last = String::new();
    while let Ok((c, d)) = rx.recv() {
        if let Some(c) = c {
            p.pw = c;
        }
        if let Some(d) = d {
            p.direct = d;
        }
        let line = format!("mic {:?}  camera {:?}  screen {:?}", p.mic(), p.camera(), p.screen());
        if line != last {
            println!("{line}");
            last = line;
        }
    }
}

/// Opened and closed again within this is nobody's.
const SETTLE: Duration = Duration::from_millis(250);
/// That long at most.
const MOST: Duration = Duration::from_secs(1);
/// Two events alike in a row can reach us as one, so the count may miss
/// somebody: for as long as cameras are opened, this often it is made sure.
const SURE: Duration = Duration::from_secs(30);

/// Whether the cameras have to be looked for in /proc, from their opens and
/// closes. Some programs open every camera to see whether it is there, all
/// day (Discord, each 1.6 s), and going through every process for each of
/// those cost a hundredth of a core: as many closes as opens, and nothing
/// has changed.
struct Cameras {
    /// Opens less closes since the last look, per device.
    net: HashMap<i32, i32>,
    /// The last of them, if there was one since the last look.
    heard: Option<Instant>,
    /// The first of those that came without a rest between them.
    first: Option<Instant>,
    looked: Option<Instant>,
}

impl Cameras {
    fn watch() -> Option<(OwnedFd, Cameras)> {
        let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
        if fd < 0 {
            return None;
        }
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        // New device nodes (a USB camera plugged in).
        unsafe { libc::inotify_add_watch(fd.as_raw_fd(), c"/dev".as_ptr(), libc::IN_CREATE) };
        watch_videos(fd.as_raw_fd());
        // (Someone may have a camera open already: the first look is due.)
        Some((fd, Cameras { net: HashMap::new(), heard: None, first: None, looked: None }))
    }

    fn hear(&mut self, fd: i32) {
        let mut buf = [0u8; 4096];
        loop {
            let n = unsafe { libc::read(fd, buf.as_mut_ptr() as *mut _, buf.len()) };
            if n <= 0 {
                return;
            }
            if self.note(&buf[..n as usize], Instant::now()) {
                watch_videos(fd);
            }
        }
    }

    /// Counts these inotify events; true if there is a new camera to watch.
    fn note(&mut self, mut buf: &[u8], now: Instant) -> bool {
        let mut new = false;
        while buf.len() >= 16 {
            let word = |i: usize| u32::from_ne_bytes([buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]);
            let (wd, mask, len) = (word(0) as i32, word(4), word(12) as usize);
            let end = (16 + len).min(buf.len());
            let name = &buf[16..end];
            buf = &buf[end..];
            if mask & libc::IN_CREATE != 0 {
                // (All kinds of things come and go in /dev.)
                if !name.starts_with(b"video") {
                    continue;
                }
                new = true;
                self.looked = None;
            } else if mask & (libc::IN_Q_OVERFLOW | libc::IN_IGNORED) != 0 {
                // Lost count, or the camera was pulled out.
                self.looked = None;
            } else if mask & libc::IN_OPEN != 0 {
                *self.net.entry(wd).or_default() += 1;
            } else {
                *self.net.entry(wd).or_default() -= 1;
            }
            // (After a rest it is another matter.)
            if self.heard.is_none_or(|t| now.saturating_duration_since(t) > SETTLE) {
                self.first = Some(now);
            }
            self.heard = Some(now);
        }
        new
    }

    /// How long until it has to be looked, if at all.
    fn due(&self, now: Instant) -> Option<Duration> {
        let left = |since: Instant, all: Duration| all.saturating_sub(now.saturating_duration_since(since));
        // (Somebody may never leave off trying another one.)
        let settled = self.heard.map_or(Duration::ZERO, |t| left(t, SETTLE)).min(self.first.map_or(Duration::ZERO, |t| left(t, MOST)));
        match self.looked {
            None => Some(settled),
            Some(_) if self.net.values().any(|n| *n != 0) => Some(settled),
            Some(t) => self.heard.map(|_| settled.max(left(t, SURE))),
        }
    }

    fn looked(&mut self, now: Instant) {
        self.net.clear();
        (self.heard, self.first) = (None, None);
        self.looked = Some(now);
    }
}

/// Opens and closes of every /dev/video*. Watching one again is harmless.
fn watch_videos(fd: i32) {
    let Ok(dir) = std::fs::read_dir("/dev") else { return };
    for e in dir.flatten() {
        let name = e.file_name();
        if !name.to_string_lossy().starts_with("video") {
            continue;
        }
        if let Ok(path) = std::ffi::CString::new(format!("/dev/{}", name.to_string_lossy())) {
            unsafe { libc::inotify_add_watch(fd, path.as_ptr(), libc::IN_OPEN | libc::IN_CLOSE_WRITE | libc::IN_CLOSE_NOWRITE) };
        }
    }
}

/// Processes with a /dev/video* open, by name, PipeWire's own left out.
fn holders() -> Vec<String> {
    let pw = |c: &str| ["pipewire", "wireplumber"].iter().any(|n| c.to_lowercase().contains(n));
    let mut out: Vec<String> = vec![];
    let Ok(procs) = std::fs::read_dir("/proc") else { return out };
    for p in procs.flatten() {
        let pid = p.file_name();
        if !pid.to_string_lossy().bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Ok(fds) = std::fs::read_dir(p.path().join("fd")) else { continue };
        let open = fds.flatten().any(|f| std::fs::read_link(f.path()).map_or(false, |t| t.to_string_lossy().starts_with("/dev/video")));
        if !open {
            continue;
        }
        let comm = std::fs::read_to_string(p.path().join("comm")).unwrap_or_default().trim().trim_start_matches('.').to_string();
        // "helium" as "Helium", like the names PipeWire gives.
        let mut cs = comm.chars();
        let comm = cs.next().map_or(String::new(), |c| c.to_uppercase().chain(cs).collect());
        if comm.is_empty() || pw(&comm) || out.contains(&comm) {
            continue;
        }
        out.push(comm);
    }
    out.sort();
    out
}

// ---- on the bar -----------------------------------------------------------------

/// Seven-row glyphs in the bar's LED dot: microphone, camera, screen.
/// The microphone is a capsule on a stand: with a holder's arms it read
/// as a trophy.
pub const MIC: &[&str] = &[".###.", "#####", "#####", "#####", ".###.", "..#..", ".###."];
pub const CAMERA: &[&str] = &["#####...", "#...#..#", "#...#.##", "#...####", "#...#.##", "#...#..#", "#####..."];
pub const SCREEN: &[&str] = &["#######", "#.....#", "#.....#", "#.....#", "#######", "...#...", "..###.."];

/// Screen first (the loudest), then camera, then microphone; screen red,
/// the others peach, each glowing a little more than the bar's icons.
fn shown(on: [bool; 3]) -> Vec<(&'static [&'static str], crate::ui::draw::Rgba)> {
    use crate::theme::{PEACH, RED};
    [(on[2], SCREEN, RED), (on[1], CAMERA, PEACH), (on[0], MIC, PEACH)].into_iter().filter(|t| t.0).map(|t| (t.1, t.2)).collect()
}

/// Two dark LED columns between glyphs, keeping them on one dot grid.
const APART: f32 = 3.0 * (crate::ui::dots::LED_DOT + crate::ui::dots::LED_GAP) - crate::ui::dots::LED_DOT;

pub fn size(on: [bool; 3], film: Option<&str>) -> (f32, f32) {
    use crate::ui::dots::{icon_sized_size, led_text_w, LED_DOT, LED_GAP, LED_H};
    let v = shown(on);
    let w = v.iter().map(|g| icon_sized_size(g.0, LED_DOT, LED_GAP).0).sum::<f32>() + APART * (v.len().max(1) - 1) as f32;
    (w + film.map_or(0.0, |t| APART + led_text_w(t)), LED_H)
}

/// `film`: the shell films the screen itself, for so long now; the time is
/// the screen's, right after it. With how bright they are, in tenths.
pub fn draw(pm: &mut crate::gfx::Canvas, x: f32, y: f32, on: [bool; 3], film: Option<(&str, u8)>) {
    use crate::ui::dots::{icon_sized, icon_sized_size, led_text, led_text_w, LED_DOT, LED_GAP};
    let mut x = x;
    let k = film.map_or(1.0, |f| f.1 as f32 / 10.0);
    for (rows, c) in shown(on) {
        let screen = rows == SCREEN;
        icon_sized(pm, x, y, rows, LED_DOT, LED_GAP, if screen { c.a(k) } else { c }, 5.0);
        if let Some((t, _)) = film.filter(|_| screen) {
            x += icon_sized_size(rows, LED_DOT, LED_GAP).0 + APART;
            led_text(pm, x, y, t, c.a(k), 5.0, 1);
            x += led_text_w(t) + APART;
            continue;
        }
        x += icon_sized_size(rows, LED_DOT, LED_GAP).0 + APART;
    }
}

/// "07%": as wide from its first to its last.
fn hundredths(n: u32) -> String {
    format!("{:02}%", n.min(99))
}

pub fn cuts_size(n: u32) -> (f32, f32) {
    use crate::ui::dots::{icon_sized_size, led_text_w, LED_DOT, LED_GAP, LED_H};
    (icon_sized_size(crate::bench::film::SCISSORS, LED_DOT, LED_GAP).0 + APART + led_text_w(&hundredths(n)), LED_H)
}

/// A film is being written, so much of it: as its print's holes said it.
pub fn cuts(pm: &mut crate::gfx::Canvas, x: f32, y: f32, n: u32) {
    use crate::ui::dots::{icon_sized, icon_sized_size, led_text, LED_DOT, LED_GAP};
    let (rows, c) = (crate::bench::film::SCISSORS, crate::theme::LAVENDER);
    icon_sized(pm, x, y, rows, LED_DOT, LED_GAP, c, 5.0);
    led_text(pm, x + icon_sized_size(rows, LED_DOT, LED_GAP).0 + APART, y, &hundredths(n), c, 5.0, 1);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_camera_that_is_only_tried_is_nobodys() {
        let ms = Duration::from_millis;
        let ev = |wd: i32, mask: u32, name: &str| {
            let mut name = name.as_bytes().to_vec();
            name.resize(name.len().div_ceil(16) * 16, 0);
            [&wd.to_ne_bytes()[..], &mask.to_ne_bytes(), &0u32.to_ne_bytes(), &(name.len() as u32).to_ne_bytes(), &name].concat()
        };
        let (open, close) = (libc::IN_OPEN, libc::IN_CLOSE_NOWRITE);
        let t0 = Instant::now();
        let mut c = Cameras { net: HashMap::new(), heard: None, first: None, looked: None };
        assert_eq!(c.due(t0), Some(ms(0)), "one may be open already");
        c.looked(t0);
        assert_eq!(c.due(t0), None);
        // Tried every 1.6 s, for a minute: looked at twice, to be sure.
        let (mut t, mut looks) = (t0, 0);
        for _ in 0..37 {
            t += ms(1600);
            for wd in 2..6 {
                assert!(!c.note(&[ev(wd, open, ""), ev(wd, close, "")].concat(), t));
            }
            if c.due(t + ms(300)) == Some(ms(0)) {
                looks += 1;
                c.looked(t + ms(300));
            }
        }
        assert!(looks == 1 || looks == 2, "{looks}");
        // Kept open: seen as soon as it has settled, tried or not; so is its end.
        c.looked(t);
        for mask in [open, close] {
            c.note(&ev(3, mask, ""), t);
            c.note(&[ev(4, open, ""), ev(4, close, "")].concat(), t + ms(100));
            assert_eq!(c.due(t + ms(100)), Some(SETTLE));
            assert_eq!(c.due(t + ms(400)), Some(ms(0)));
            t += ms(400);
            c.looked(t);
            assert_eq!(c.due(t), None);
        }
        // Kept open while another one is tried without end: seen all the same.
        c.note(&ev(3, open, ""), t);
        let mut waited = 0;
        while c.due(t) != Some(ms(0)) {
            t += ms(200);
            waited += 200;
            c.note(&[ev(4, open, ""), ev(4, close, "")].concat(), t);
            assert!(waited <= 1000);
        }
        c.looked(t);
        // Tried now and again: never while one of them is still going on.
        c.note(&[ev(4, open, ""), ev(4, close, "")].concat(), t);
        t += ms(1600);
        c.note(&ev(4, open, ""), t);
        assert_eq!(c.due(t), Some(SETTLE));
        c.note(&ev(4, close, ""), t);
        c.looked(t);
        // Something else in /dev is none of it; a new camera is.
        assert!(!c.note(&ev(1, libc::IN_CREATE, "nvme0n1p9"), t) && c.due(t).is_none());
        assert!(c.note(&ev(1, libc::IN_CREATE, "video7"), t));
        assert_eq!(c.due(t + ms(250)), Some(ms(0)));
    }

    #[test]
    fn the_tip_groups_an_app_holding_several() {
        let mut p = Privacy::default();
        p.pw = crate::pw::Capture { mic: vec!["Firefox".into()], camera: vec![], screen: vec!["Helium".into()] };
        p.direct = vec!["Helium".into()];
        assert_eq!(p.tip(), "screen + camera: Helium · mic: Firefox");
        p.pw.mic.push("Discord".into());
        assert_eq!(p.tip(), "screen + camera: Helium · mic: Firefox, Discord");
    }
}
