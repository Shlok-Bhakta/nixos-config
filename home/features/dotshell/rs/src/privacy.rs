// Privacy dots: something is listening (a microphone captured), watching (a
// camera open) or being shown (a screen cast). PipeWire says who captures a
// microphone or a screen (pw.rs); cameras are also opened directly by apps
// (Chromium does), so /dev/video* is watched with inotify and its holders
// read from /proc when one is opened or closed. All event-driven.
//
// While the screen is shared, Quiet is on (no toasts on a call), and goes
// back to how it was when the share ends.
use crate::app::App;
use smithay_client_toolkit::reexports::calloop::{channel, generic::Generic, Interest, LoopHandle, Mode, PostAction};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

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
    if let Some(fd) = video_watch() {
        // Someone may have a camera open already.
        let held = holders();
        h.insert_source(Generic::new(fd, Interest::READ, Mode::Level), |_, fd, app: &mut App| {
            let mut buf = [0u8; 4096];
            while unsafe { libc::read(fd.as_raw_fd(), buf.as_mut_ptr() as *mut _, buf.len()) } > 0 {}
            // A camera plugged in since: watch it too.
            watch_videos(fd.as_raw_fd());
            let now = holders();
            if now != app.st.privacy.direct {
                app.st.privacy.direct = now;
                apply(app);
            }
            Ok(PostAction::Continue)
        })
        .ok();
        if !held.is_empty() {
            h.insert_idle(move |app: &mut App| {
                app.st.privacy.direct = held;
                apply(app);
            });
        }
    }
}

/// The facts changed: the bar's dots, and Quiet while sharing the screen.
pub fn apply(app: &mut App) {
    let p = &mut app.st.privacy;
    let sharing = !p.screen().is_empty();
    match (sharing, p.quiet_before) {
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
        let Some(fd) = video_watch() else { return };
        let _ = tx.send((None, Some(holders())));
        let mut buf = [0u8; 4096];
        loop {
            let mut p = libc::pollfd { fd: fd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
            if unsafe { libc::poll(&mut p, 1, -1) } < 0 {
                return;
            }
            while unsafe { libc::read(fd.as_raw_fd(), buf.as_mut_ptr() as *mut _, buf.len()) } > 0 {}
            watch_videos(fd.as_raw_fd());
            let _ = tx.send((None, Some(holders())));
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

fn video_watch() -> Option<OwnedFd> {
    let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
    if fd < 0 {
        return None;
    }
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    // New device nodes (a USB camera plugged in).
    unsafe { libc::inotify_add_watch(fd.as_raw_fd(), c"/dev".as_ptr(), libc::IN_CREATE) };
    watch_videos(fd.as_raw_fd());
    Some(fd)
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
        if comm.is_empty() || comm.contains("pipewire") || comm.contains("wireplumber") || out.contains(&comm) {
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

pub fn size(on: [bool; 3]) -> (f32, f32) {
    use crate::ui::dots::{icon_sized_size, LED_DOT, LED_GAP, LED_H};
    let v = shown(on);
    let w = v.iter().map(|g| icon_sized_size(g.0, LED_DOT, LED_GAP).0).sum::<f32>() + APART * (v.len().max(1) - 1) as f32;
    (w, LED_H)
}

pub fn draw(pm: &mut crate::gfx::Canvas, x: f32, y: f32, on: [bool; 3]) {
    use crate::ui::dots::{icon_sized, icon_sized_size, LED_DOT, LED_GAP};
    let mut x = x;
    for (rows, c) in shown(on) {
        icon_sized(pm, x, y, rows, LED_DOT, LED_GAP, c, 5.0);
        x += icon_sized_size(rows, LED_DOT, LED_GAP).0 + APART;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
