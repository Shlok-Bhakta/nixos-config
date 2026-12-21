// `dotshell --shot tour <out.rgba>`: a scripted session with the bar and the
// clock's blind, drawn offscreen frame by frame at 60 fps as the shell would
// (the real views, fed the pointer, swipes and keys a person would send),
// with the pointer and a caption for each input drawn on top. The frames go
// out as raw RGBA (1920x1080) for ffmpeg:
//
//   mkfifo /tmp/t.rgba; ffmpeg -f rawvideo -pix_fmt rgba -s 1920x1080 -r 60 -i /tmp/t.rgba out.mp4 &
//   DOTSHELL_TOUR=script.txt dotshell --shot tour+cal /tmp/t.rgba
//
// The script, a line per input, at a time in ms from the start:
//   <ms> move <x> <y> <dur ms>     the pointer glides there
//   <ms> click | press | release
//   <ms> swipe up|down [events] [gap ms]   two fingers on the touchpad
//   <ms> key Right|Left|Up|Down|Return|Escape|w|t|[|]|0|1|2|3|4|p
//   <ms> note <text>               a caption of its own
//   <ms> idle warn <secs> | idle cancel   hypridle's messages: the countdown
//                                  over the screen, dimmed round it as
//                                  Hyprland's dim_around does (black at 0.4)
//   <ms> lock                      the lock face comes up over everything
//   <ms> page on|off               a bright window (a white page) in the
//                                  middle of the desktop
//   <ms> end
use super::desktop;
use crate::blind::{sky, view::BlindView};
use crate::gfx::Canvas;
use crate::state::State;
use crate::theme::*;
use crate::ui::text::{Style, Text};
use crate::view::{keys, Cx, Key, Out, Pointer, View, BTN_LEFT};
use std::io::Write;
use std::time::{Duration, Instant};
use tiny_skia::{PathBuilder, PixmapPaint, Transform};

const W: u32 = 1920;
const H: u32 = 1080;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Surf {
    Bar,
    Blind,
    Outside,
}

enum Do {
    Move(f32, f32, u64),
    Press,
    Release,
    Swipe(i32, u32, u64),
    Key(u32, Option<char>, &'static str),
    Note(String),
    IdleWarn(u64),
    IdleCancel,
    Lock,
    Page(bool),
    End,
}

fn parse(script: &str) -> Result<Vec<(u64, Do)>, String> {
    let mut v = vec![];
    for (n, line) in script.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut it = line.split_whitespace();
        let bad = || format!("line {}: {line}", n + 1);
        let at: u64 = it.next().and_then(|s| s.parse().ok()).ok_or_else(bad)?;
        let cmd = it.next().ok_or_else(bad)?;
        let num = |s: Option<&str>| s.and_then(|s| s.parse::<f32>().ok());
        match cmd {
            "move" => {
                let (x, y) = (num(it.next()).ok_or_else(bad)?, num(it.next()).ok_or_else(bad)?);
                v.push((at, Do::Move(x, y, num(it.next()).unwrap_or(300.0) as u64)));
            }
            "click" => {
                v.push((at, Do::Press));
                v.push((at + 70, Do::Release));
            }
            "press" => v.push((at, Do::Press)),
            "release" => v.push((at, Do::Release)),
            "swipe" => {
                let dir = match it.next() {
                    Some("up") => 1,
                    Some("down") => -1,
                    _ => return Err(bad()),
                };
                v.push((at, Do::Swipe(dir, num(it.next()).unwrap_or(24.0) as u32, num(it.next()).unwrap_or(16.0) as u64)));
            }
            "key" => {
                let k = match it.next().ok_or_else(bad)? {
                    "Right" => (keys::RIGHT, None, "→"),
                    "Left" => (keys::LEFT, None, "←"),
                    "Up" => (keys::UP, None, "↑"),
                    "Down" => (keys::DOWN, None, "↓"),
                    "Return" => (keys::ENTER, None, "ENTER"),
                    "Escape" => (keys::ESC, None, "ESC"),
                    "w" => (keys::W, Some('w'), "W"),
                    "t" => (20, Some('t'), "T"),
                    "[" => (26, Some('['), "["),
                    "]" => (27, Some(']'), "]"),
                    "0" => (11, Some('0'), "0"),
                    "1" => (2, Some('1'), "1"),
                    "2" => (3, Some('2'), "2"),
                    "3" => (4, Some('3'), "3"),
                    "4" => (5, Some('4'), "4"),
                    "p" => (25, Some('p'), "P"),
                    _ => return Err(bad()),
                };
                v.push((at, Do::Key(k.0, k.1, k.2)));
            }
            "note" => v.push((at, Do::Note(it.collect::<Vec<_>>().join(" ")))),
            "idle" => match it.next() {
                Some("warn") => v.push((at, Do::IdleWarn(num(it.next()).unwrap_or(5.0) as u64))),
                Some("cancel") => v.push((at, Do::IdleCancel)),
                _ => return Err(bad()),
            },
            "lock" => v.push((at, Do::Lock)),
            "page" => v.push((at, Do::Page(it.next() == Some("on")))),
            "end" => v.push((at, Do::End)),
            _ => return Err(bad()),
        }
    }
    v.sort_by_key(|e| e.0);
    Ok(v)
}

/// The pointer as an arrow, tip at (x, y).
fn cursor(cv: &mut Canvas, x: f32, y: f32) {
    let pts = [(0.0, 0.0), (0.0, 18.0), (4.5, 14.0), (7.5, 21.0), (10.5, 19.8), (7.6, 13.0), (13.0, 13.0)];
    let mut pb = PathBuilder::new();
    pb.move_to(x + pts[0].0, y + pts[0].1);
    for p in &pts[1..] {
        pb.line_to(x + p.0, y + p.1);
    }
    pb.close();
    if let Some(p) = pb.finish() {
        cv.fill_path(&p, TEXT);
        cv.stroke_path(&p, CRUST, 1.4);
    }
}

fn in_rects(r: &Option<Vec<(i32, i32, i32, i32)>>, x: f32, y: f32, w: f32, h: f32) -> bool {
    match r {
        None => x >= 0.0 && y >= 0.0 && x < w && y < h,
        Some(v) => v.iter().any(|&(rx, ry, rw, rh)| x >= rx as f32 && y >= ry as f32 && x < (rx + rw) as f32 && y < (ry + rh) as f32),
    }
}

pub fn tour(st: &mut State, text: &mut Text, out: &str) -> i32 {
    let Ok(path) = std::env::var("DOTSHELL_TOUR") else {
        eprintln!("tour: DOTSHELL_TOUR=<script> is needed");
        return 1;
    };
    let script = match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|s| parse(&s)) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("tour: {e}");
            return 1;
        }
    };
    let end = script.iter().find(|e| matches!(e.1, Do::End)).map(|e| e.0).unwrap_or(10_000);
    let Ok(mut sink) = std::fs::File::create(out).map(std::io::BufWriter::new) else {
        eprintln!("tour: cannot write {out}");
        return 1;
    };
    let strip = crate::bar::STRIP as f32;
    let t0 = Instant::now();
    st.blind.floor = crate::blind::view::floor_for(H as f32);
    let today = sky::day_of(crate::when::now(st));
    let mut bar = crate::bar::BarView::new("DEMO".into());
    let mut bar_pm = Canvas::new(W, crate::bar::HEIGHT).unwrap();
    let mut blind: Option<(BlindView, Canvas)> = None;
    let mut tip: Option<(crate::tip::TipView, Canvas, f32)> = None;
    let mut outs: Vec<Out> = vec![];
    // Redraws asked for later (Out::Wake), as the shell's timers would.
    let mut wakes: Vec<u64> = vec![];
    let (mut px, mut py) = (1300.0f32, 600.0f32);
    let mut glide: Option<(f32, f32, f32, f32, u64, u64)> = None;
    let mut over = Surf::Outside;
    let mut held: Option<Surf> = None;
    let mut swipes: Vec<(u64, i32)> = vec![];
    let mut caption: Option<(String, u64)> = None;
    let mut next = 0usize;
    let mut dirty = true;
    // The idle countdown's surface and the lock face, once they are up.
    let mut idle: Option<IdleSurf> = None;
    let mut lock: Option<(crate::lock::face::Face, crate::lock::face::Screen)> = None;
    let mut page = false;
    // The countdown and the lock show the bar's (demo) time.
    let time = st.bar.time.trim_start_matches('0').to_string();
    let frames = end * 60 / 1000;
    for f in 0..=frames {
        let ms = f * 1000 / 60;
        let now = t0 + Duration::from_micros(f * 1_000_000 / 60);
        // Inputs due by now, in order: what is under the pointer gets them.
        let mut evs: Vec<(Surf, Pointer)> = vec![];
        let mut keyed: Vec<Key> = vec![];
        let blind_input = blind.as_ref().map(|b| b.0.input());
        let under = |x: f32, y: f32| -> Surf {
            if y < strip && x >= 0.0 && x < W as f32 {
                return Surf::Bar;
            }
            if let Some(r) = &blind_input {
                if in_rects(r, x, y - strip, W as f32, H as f32 - strip) {
                    return Surf::Blind;
                }
            }
            Surf::Outside
        };
        let mut moved = false;
        if let Some((x0, y0, x1, y1, s, d)) = glide {
            let k = ((ms.saturating_sub(s)) as f32 / d.max(1) as f32).min(1.0);
            let e = k * k * (3.0 - 2.0 * k);
            (px, py) = (x0 + (x1 - x0) * e, y0 + (y1 - y0) * e);
            moved = true;
            if k >= 1.0 {
                glide = None;
            }
        }
        while next < script.len() && script[next].0 <= ms {
            let (at, d) = &script[next];
            next += 1;
            match d {
                Do::Move(x, y, dur) => glide = Some((px, py, *x, *y, *at, *dur)),
                Do::Press => {
                    let s = under(px, py);
                    held = Some(s);
                    caption = Some(("click".into(), ms));
                    evs.push((s, Pointer::Press { x: px, y: py, button: BTN_LEFT }));
                }
                Do::Release => {
                    let s = held.take().unwrap_or(over);
                    evs.push((s, Pointer::Release { x: px, y: py, button: BTN_LEFT }));
                }
                Do::Swipe(dir, n, gap) => {
                    caption = Some((format!("two-finger swipe {}", if *dir > 0 { "up ↑" } else { "down ↓" }), ms));
                    for i in 0..*n as u64 {
                        swipes.push((at + i * gap, *dir));
                    }
                }
                Do::Key(code, ch, name) => {
                    caption = Some((format!("key {name}"), ms));
                    keyed.push(Key { code: *code, ch: *ch, ctrl: false, shift: false, alt: false, logo: false });
                }
                Do::Note(s) => caption = Some((s.clone(), ms)),
                Do::IdleWarn(secs) => idle = Some(IdleSurf::warn(st, now, ms, *secs, &time)),
                Do::Page(on) => page = *on,
                Do::IdleCancel => {
                    if let Some(i) = idle.as_mut() {
                        i.cancel(st, now, ms);
                    }
                }
                Do::Lock => {
                    // The wallpaper it blurs: the stand-in desktop.
                    let mut d = Canvas::new(W, H).unwrap();
                    desktop(&mut d);
                    let wall = d.pixmap().and_then(|p| image::RgbaImage::from_raw(W, H, p.data().to_vec()));
                    let mut face = crate::lock::face::Face::demo(0);
                    face.time = time.clone();
                    // As the lock finds it: a countdown just ran out.
                    face.held = idle.is_some() && st.idle.gone.is_none() && st.idle.run.is_some_and(|r| r.1 <= now + Duration::from_millis(1500));
                    lock = crate::lock::face::Screen::new(W, H, wall.as_ref(), now).map(|s| (face, s));
                }
                Do::End => {}
            }
        }
        if moved {
            // Held, the pressed surface keeps the pointer (Wayland's implicit grab).
            let s = held.unwrap_or_else(|| under(px, py));
            if s != over {
                evs.push((over, Pointer::Leave));
                evs.push((s, Pointer::Enter(px, py)));
                over = s;
            } else {
                evs.push((s, Pointer::Motion(px, py)));
            }
        }
        // A swipe's events, as the app hands them on: every one (the blind
        // counts gestures), to the blind or the bar while it is down.
        swipes.retain(|&(at, dir)| {
            if at > ms {
                return true;
            }
            let s = under(px, py);
            if s == Surf::Blind || (s == Surf::Bar && st.blind.monitor.is_some()) {
                evs.push((s, Pointer::Swipe { x: px, y: py, dir }));
            }
            false
        });
        for (s, ev) in evs {
            let mut cx = Cx { st, text, out: &mut outs, now, screen_w: W as f32, screen_h: H as f32 };
            match (s, ev) {
                (Surf::Bar, e) => bar.pointer(&mut cx, &e),
                (Surf::Blind, e) => {
                    let e = match e {
                        Pointer::Enter(x, y) => Pointer::Enter(x, y - strip),
                        Pointer::Motion(x, y) => Pointer::Motion(x, y - strip),
                        Pointer::Press { x, y, button } => Pointer::Press { x, y: y - strip, button },
                        Pointer::Release { x, y, button } => Pointer::Release { x, y: y - strip, button },
                        Pointer::Swipe { x, y, dir } => Pointer::Swipe { x, y: y - strip, dir },
                        e => e,
                    };
                    if let Some((v, _)) = blind.as_mut() {
                        v.pointer(&mut cx, &e);
                    }
                }
                // A click outside rolls it up (the shell's focus grab).
                (Surf::Outside, Pointer::Press { .. }) if st.blind.stage > 0 => st.blind.set_stage(0, now),
                _ => {}
            }
            dirty = true;
        }
        for k in keyed {
            if st.blind.stage > 0 {
                if let Some((v, _)) = blind.as_mut() {
                    let mut cx = Cx { st, text, out: &mut outs, now, screen_w: W as f32, screen_h: H as f32 };
                    v.key(&mut cx, &k);
                    dirty = true;
                }
            }
        }
        // What the views asked of the shell.
        for o in outs.drain(..) {
            match o {
                Out::Panel(p, _) if p == "Clock" => {
                    if st.blind.monitor.is_some() {
                        let to = if st.blind.stage > 0 { 0 } else { crate::blind::RULER };
                        st.blind.set_stage(to, now);
                    } else {
                        st.blind.begin("DEMO", today, None, now);
                    }
                }
                Out::ClosePanel | Out::Close if st.blind.stage > 0 => st.blind.set_stage(0, now),
                Out::Tip(Some((s, x, ms))) => tip = Some((crate::tip::TipView::new(s, x, ms.map(|m| now + Duration::from_millis(m))), Canvas::new(1, 1).unwrap(), 0.0)),
                Out::Tip(None) => tip = None,
                Out::Wake(m) => wakes.push(ms + m),
                _ => {}
            }
            dirty = true;
        }
        if st.blind.monitor.is_some() && blind.is_none() {
            blind = Some((BlindView::new("DEMO"), Canvas::new(1, 1).unwrap()));
        }
        if wakes.iter().any(|&w| w <= ms) {
            wakes.retain(|&w| w > ms);
            dirty = true;
        }
        // Each surface drawn when the shell would draw it.
        {
            let mut cx = Cx { st, text, out: &mut outs, now, screen_w: W as f32, screen_h: H as f32 };
            if dirty || cx.st.blind.bar_busy(now) || bar.animating(now) {
                bar_pm.clear();
                bar.draw(&mut cx, &mut bar_pm);
            }
            if let Some((v, pm)) = blind.as_mut() {
                let (_, h) = v.size(&mut cx);
                if pm.height() != h {
                    *pm = Canvas::new(W, h).unwrap();
                }
                if dirty || cx.st.blind.busy(now) || v.animating(now) || pm.height() == h && f == 0 {
                    pm.clear();
                    v.draw(&mut cx, pm);
                }
            }
            if let Some((v, pm, x)) = tip.as_mut() {
                let (w, h) = v.size(&mut cx);
                if (pm.width(), pm.height()) != (w, h) {
                    *pm = Canvas::new(w, h).unwrap();
                }
                *x = v.spec().margin.3 as f32;
                pm.clear();
                v.draw(&mut cx, pm);
            }
        }
        if let Some(i) = idle.as_mut() {
            let mut cx = Cx { st, text, out: &mut outs, now, screen_w: W as f32, screen_h: H as f32 };
            if !i.frame(&mut cx, ms) {
                idle = None;
            }
        }
        if let Some((face, cv)) = lock.as_mut() {
            cv.paint(face, now);
        }
        if st.blind.gone() {
            st.blind.reset();
            blind = None;
        }
        dirty = false;
        // The screen: desktop, blind, bar, tip, then the pointer and caption.
        let Some(mut screen) = Canvas::new(W, H) else { return 1 };
        desktop(&mut screen);
        if page {
            white_page(&mut screen);
        }
        let pp = PixmapPaint::default();
        if let Some((_, pm)) = &blind {
            screen.draw_canvas(0, strip as i32, pm, &pp, Transform::identity());
        }
        screen.draw_canvas(0, 0, &bar_pm, &pp, Transform::identity());
        if let Some((_, pm, x)) = &tip {
            screen.draw_canvas(*x as i32, strip as i32 + 2, pm, &pp, Transform::identity());
        }
        if let Some(i) = &idle {
            // dim_around: the whole screen under the surface, faded in with it.
            let a = 0.4 * ((ms - i.opened) as f32 / 160.0).min(1.0);
            crate::ui::draw::fill_rect(&mut screen, 0.0, 0.0, W as f32, H as f32, crate::ui::draw::Rgba(0, 0, 0, a));
            screen.draw_canvas(i.x, i.y, &i.pm, &pp, Transform::identity());
        }
        if let Some((_, cv)) = &lock {
            screen.draw_canvas(0, 0, &cv.pm, &pp, Transform::identity());
        }
        if let Some((s, at)) = &caption {
            let age = ms.saturating_sub(*at);
            if age < 1600 {
                let a = (1.0 - (age as f32 - 1200.0).max(0.0) / 400.0).clamp(0.0, 1.0);
                let style = Style::new(22.0, TEXT.a(a));
                let (tw, th) = text.measure(s, style, None);
                let (bx, by) = ((W as f32 - tw) / 2.0 - 18.0, H as f32 - 96.0);
                crate::ui::rrect(&mut screen, bx, by, tw + 36.0, th + 18.0, 12.0, CRUST.a(0.85 * a));
                text.draw(&mut screen, bx + 18.0, by + 9.0, s, style, None);
            }
        }
        cursor(&mut screen, px.round(), py.round());
        let Some(pm) = screen.pixmap() else {
            eprintln!("tour: the CPU renderer is needed");
            return 1;
        };
        if sink.write_all(pm.data()).is_err() {
            eprintln!("tour: the frames' reader went away");
            return 1;
        }
    }
    let _ = sink.flush();
    eprintln!("tour: {} frames", frames + 1);
    0
}

/// The idle countdown's surface as the shell shows it on this screen:
/// placed by its spec, redrawn when the shell would redraw it.
struct IdleSurf {
    view: Box<dyn View>,
    pm: Canvas,
    x: i32,
    y: i32,
    /// When it opened (ms into the tour).
    opened: u64,
    /// The next redraw the countdown's timer asks for.
    tick: u64,
    closed: bool,
}

impl IdleSurf {
    fn warn(st: &mut State, now: Instant, ms: u64, secs: u64, time: &str) -> IdleSurf {
        // The demo lock face's date.
        st.idle.start(now, secs, time.into(), "Fri 4 Dec".into(), false);
        IdleSurf { view: Box::new(crate::idle::IdleView::default()), pm: Canvas::new(1, 1).unwrap(), x: 0, y: 0, opened: ms, tick: ms, closed: false }
    }

    fn cancel(&mut self, st: &mut State, now: Instant, ms: u64) {
        if st.idle.leave(now) {
            self.tick = ms;
        } else if st.idle.gone.is_none() {
            self.closed = true;
        }
    }

    /// Draws it when the shell's timer would; false once it has closed.
    fn frame(&mut self, cx: &mut Cx, ms: u64) -> bool {
        if self.closed {
            cx.st.idle.run = None;
            cx.st.idle.gone = None;
            return false;
        }
        if ms < self.tick {
            return true;
        }
        match cx.st.idle.next(cx.now) {
            crate::idle::Next::Close => {
                cx.st.idle.run = None;
                cx.st.idle.gone = None;
                return false;
            }
            crate::idle::Next::Frame(d) => self.tick = ms + (d.as_millis() as u64).max(1),
        }
        let (w, h) = self.view.size(cx);
        let spec = self.view.spec();
        (self.x, self.y) = place(&spec, w, h);
        if (self.pm.width(), self.pm.height()) != (w, h) {
            self.pm = Canvas::new(w.max(1), h.max(1)).unwrap();
        }
        self.pm.clear();
        self.view.draw(cx, &mut self.pm);
        true
    }
}

/// Where a layer surface of this size sits on the screen (layer-shell rules:
/// anchored edges take their margin, an axis anchored on neither side or both
/// is centred).
fn place(spec: &crate::view::Spec, w: u32, h: u32) -> (i32, i32) {
    use smithay_client_toolkit::shell::wlr_layer::Anchor;
    let (a, (top, right, bottom, left)) = (spec.anchor, spec.margin);
    let x = match (a.contains(Anchor::LEFT), a.contains(Anchor::RIGHT)) {
        (true, false) => left,
        (false, true) => W as i32 - w as i32 - right,
        _ => (W as i32 - w as i32) / 2,
    };
    let y = match (a.contains(Anchor::TOP), a.contains(Anchor::BOTTOM)) {
        (true, false) => top,
        (false, true) => H as i32 - h as i32 - bottom,
        _ => (H as i32 - h as i32) / 2,
    };
    (x, y)
}

/// A bright window over the middle of the desktop (a document, a web page):
/// the countdown must read over it too.
fn white_page(cv: &mut Canvas) {
    let (x, y, w, h) = (420.0, 120.0, 1080.0, 820.0);
    crate::ui::rrect(cv, x, y, w, h, 12.0, crate::ui::draw::Rgba(250, 250, 252, 1.0));
    crate::ui::draw::fill_rect(cv, x, y, w, 40.0, crate::ui::draw::Rgba(228, 230, 236, 1.0));
    for k in 0..24 {
        let ly = y + 90.0 + k as f32 * 30.0;
        let lw = 420.0 + ((k * 197) % 480) as f32;
        crate::ui::rrect(cv, x + 80.0, ly, lw, 9.0, 4.0, crate::ui::draw::Rgba(60, 62, 72, if k % 7 == 0 { 0.9 } else { 0.55 }));
    }
}
