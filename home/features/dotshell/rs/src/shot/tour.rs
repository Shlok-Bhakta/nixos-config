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
//   <ms> panel <Name>              `dotshell msg panel <Name>`: Notif or a
//                                  settings page, toggled as the shell does
//   <ms> notify <id> <app> [crit] [t=<ms>] [a=key:Label,...] | summary | body
//                                  a notification comes in (`_` in the app
//                                  name is a space; t is the sender's timeout)
//   <ms> point bar|panel|toasts <id> [dur ms]   the pointer glides to the
//                                  middle of what the surface last drew as
//                                  `id` (or the first id starting so); on the
//                                  bar, a dropdown's icon
//   <ms> scroll up|down [events] [gap ms]       the wheel, where the pointer is
//   <ms> pan left|right|up|down <px> [dur ms]  two fingers that way, then off
//   <ms> middle | right            that button, pressed and let go
//   <ms> type <text>               letters, one every 60 ms
//   <ms> close <id>                the sender takes its notification back
//   <ms> set <what> <n>            the machine's own news: networks, outputs,
//                                  devices (how many), failed (services),
//                                  switching (a power profile on its way),
//                                  misprofile (it did not take), scanning,
//                                  battery, plugged, charging and level (percent)
//   <ms> spaces <id> [<id>...]     the workspaces there are, and those with
//                                  a letter (11 and up)
//   <ms> go <id>                   to that workspace
//   <ms> super down|up             Super held long enough on its own, and let go
//   <ms> clip older|newer|paste|off   V, Shift+V with Super held (the strip
//                                  comes with the first), Super let go of,
//                                  Escape
//   <ms> clips <ms>                a clip is read that long after it is wanted
//   <ms> cut older|newer|land|off  Tab, Shift+Tab with Alt held (the film of
//                                  windows comes with the first), Alt let go
//                                  of, Escape
//   <ms> cut close|close-newer|close-older   a window closes: the one in the
//                                  gate, the one after it, the one before
//   <ms> cuts <ms>                 a window's picture takes that long
//   <ms> send <id>                 the window you are in goes to that
//                                  workspace, and you with it (Super+Shift+key)
//   <ms> window open <n> <id> | window close   one opens on workspace id, or
//                                  the one you are in closes
//   <ms> job start <n> <id> [<secs ago>]   a long command in window n on
//                                  workspace id, found to be there
//   <ms> job end <n> <exit code> | job waiting <n>
//   <ms> timer <words>             `dotshell msg timer <words>`: 25m tea,
//                                  pomodoro, stop, add 5m
//   <ms> later <secs>              the clock is that much further on
//   <ms> plan <h:mm> <h:mm> <name> | plan drop <name>   a plan of today comes
//                                  in (24 hours), or is taken off
//   <ms> shot                      `dotshell msg shot`: the screen freezes
//   <ms> take                      `dotshell msg take`: the same, to film; or
//                                  what is filmed ends
//   <ms> takes on|off              whether what the print is dropped on takes it
//   <ms> launcher                  it opens (it is not drawn): the print and
//                                  a screenshot half taken go
//   <ms> reads <ms>                how long the reader takes from now on
//   <ms> elsewhere                 another workspace: the table is left
//   <ms> still <name>              the dropdown (or the toasts) as it is then,
//                                  to DOTSHELL_TOUR_STILLS/<name>.png
//   <ms> end
//
// The dropdown and the toasts are layer surfaces as app.rs keeps them: a
// new size is asked for and takes effect only when the compositor's
// configure comes back, a frame later; until then the old buffer stays on
// screen, and a dropdown that replaces another covers it only then. Each view's draw is timed (DOTSHELL_TOUR_COST=<csv> writes every
// one). DOTSHELL_TOUR_CONFIGURE=<n> has the compositor take n frames over a
// configure. DOTSHELL_RENDER=gpu draws the dropdown and the toasts with the
// GPU renderer (read back). DOTSHELL_TOUR_FLICKER=<file> checks every frame of
// them, without the pointer and the captions, for flicker (flicker.rs);
// DOTSHELL_FLICKER_BREAK=blank|jump:<ms>[,<ms>...] spoils a frame at each of
// those times first, and counts those found. The bar's workspaces are
// checked too, each a report of its own after that (Small).
// DOTSHELL_TOUR_LOG=<file> gets every input with its time, what the
// notification server was told and what the shell was asked for.
use super::desktop;
use crate::blind::{sky, view::BlindView};
use crate::gfx::Canvas;
use crate::state::State;
use crate::theme::*;
use crate::ui::text::{Style, Text};
use crate::view::{keys, Cx, Key, Out, Pointer, Spec, View, BTN_LEFT, BTN_MIDDLE};
use std::io::Write;
use std::time::{Duration, Instant};
use tiny_skia::{PathBuilder, Pixmap, PixmapPaint, Transform};

const W: u32 = 1920;
const H: u32 = 1080;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Surf {
    Bar,
    Blind,
    Panel,
    Toasts,
    /// A frozen screen, and the print.
    Select,
    Print,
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
    Panel(String),
    Notify(Box<crate::notify::Notif>),
    Point(String, String, u64),
    Scroll(i32, u32, u64),
    Pan(f32, f32, u64),
    Tap(u32, &'static str),
    Type(String),
    Close(u32),
    Set(String, f32),
    Still(String),
    Spaces(Vec<i64>),
    Go(i64),
    Super(bool),
    Clip(String),
    Clips(u64),
    Cut(String),
    Cuts(u64),
    Send(i64),
    Opens(u32, i64),
    Closes,
    JobStart(u32, i64, u64),
    JobEnd(u32, i32),
    JobWaits(u32),
    Timer(String),
    Later(i64),
    Plan(i32, i32, String),
    Drop(String),
    Shot,
    Take,
    Takes(bool),
    Launcher,
    Reads(u64),
    Elsewhere,
    End,
}

/// A workspace's label, as hyprland.lua names them: numbers, then letters.
fn space_name(id: i64) -> String {
    const LETTERS: &[u8] = b"ABCDEFGIMNOPQRSTUWXYZ";
    usize::try_from(id - 11).ok().and_then(|i| LETTERS.get(i)).map_or_else(|| id.to_string(), |c| (*c as char).to_string())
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
                    "e" => (18, Some('e'), "E"),
                    "a" => (30, Some('a'), "A"),
                    "b" => (48, Some('b'), "B"),
                    "h" => (35, Some('h'), "H"),
                    "m" => (50, Some('m'), "M"),
                    "c" => (46, Some('c'), "C"),
                    "ctrl+c" => (46, Some('c'), "CTRL C"),
                    "ctrl+z" => (44, Some('z'), "CTRL Z"),
                    "ctrl+shift+z" => (44, Some('Z'), "CTRL SHIFT Z"),
                    "p" => (25, Some('p'), "P"),
                    "Tab" => (keys::TAB, None, "TAB"),
                    "Delete" => (keys::DELETE, None, "DELETE"),
                    "Space" => (57, Some(' '), "SPACE"),
                    "s" => (31, Some('s'), "S"),
                    "x" => (45, Some('x'), "X"),
                    "i" => (23, Some('i'), "I"),
                    "o" => (24, Some('o'), "O"),
                    "Home" => (keys::HOME, None, "HOME"),
                    "End" => (keys::END, None, "END"),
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
            "panel" => v.push((at, Do::Panel(it.next().ok_or_else(bad)?.to_string()))),
            "notify" => {
                let (head, rest) = line.split_once('|').unwrap_or((line, ""));
                let mut h = head.split_whitespace().skip(2);
                let id: u32 = h.next().and_then(|s| s.parse().ok()).ok_or_else(bad)?;
                let app = h.next().ok_or_else(bad)?.replace('_', " ");
                let mut n = crate::notify::Notif { id, app, timeout: -1, ..Default::default() };
                for w in h {
                    if w == "crit" {
                        n.critical = true;
                    } else if let Some(t) = w.strip_prefix("t=") {
                        n.timeout = t.parse().map_err(|_| bad())?;
                    } else if let Some(a) = w.strip_prefix("a=") {
                        for kv in a.split(',') {
                            let (k, l) = kv.split_once(':').ok_or_else(bad)?;
                            n.actions.push((k.to_string(), l.replace('_', " ")));
                        }
                    } else {
                        return Err(bad());
                    }
                }
                let mut parts = rest.split('|').map(str::trim);
                n.summary = parts.next().unwrap_or("").to_string();
                n.body = parts.next().unwrap_or("").to_string();
                v.push((at, Do::Notify(Box::new(n))));
            }
            "point" => {
                let surf = it.next().ok_or_else(bad)?.to_string();
                let id = it.next().ok_or_else(bad)?.to_string();
                v.push((at, Do::Point(surf, id, num(it.next()).unwrap_or(300.0) as u64)));
            }
            "scroll" => {
                let dir = match it.next() {
                    Some("up") => 1,
                    Some("down") => -1,
                    _ => return Err(bad()),
                };
                v.push((at, Do::Scroll(dir, num(it.next()).unwrap_or(1.0) as u32, num(it.next()).unwrap_or(60.0) as u64)));
            }
            "pan" => {
                let (dx, dy) = match it.next() {
                    Some("left") => (-1.0, 0.0),
                    Some("right") => (1.0, 0.0),
                    Some("up") => (0.0, -1.0),
                    Some("down") => (0.0, 1.0),
                    _ => return Err(bad()),
                };
                let far = num(it.next()).ok_or_else(bad)?;
                v.push((at, Do::Pan(dx * far, dy * far, num(it.next()).unwrap_or(200.0) as u64)));
            }
            "middle" => v.push((at, Do::Tap(BTN_MIDDLE, "middle click"))),
            "right" => v.push((at, Do::Tap(0x111, "right click"))),
            "type" => v.push((at, Do::Type(it.collect::<Vec<_>>().join(" ")))),
            "close" => v.push((at, Do::Close(it.next().and_then(|s| s.parse().ok()).ok_or_else(bad)?))),
            "set" => v.push((at, Do::Set(it.next().ok_or_else(bad)?.to_string(), num(it.next()).unwrap_or(1.0)))),
            "still" => v.push((at, Do::Still(it.next().ok_or_else(bad)?.to_string()))),
            "spaces" => v.push((at, Do::Spaces(it.map(|s| s.parse().map_err(|_| bad())).collect::<Result<_, _>>()?))),
            "go" => v.push((at, Do::Go(it.next().and_then(|s| s.parse().ok()).ok_or_else(bad)?))),
            "super" => v.push((at, Do::Super(it.next() == Some("down")))),
            "clip" => v.push((at, Do::Clip(it.next().ok_or_else(bad)?.to_string()))),
            "clips" => v.push((at, Do::Clips(num(it.next()).ok_or_else(bad)? as u64))),
            "cut" => v.push((at, Do::Cut(it.next().ok_or_else(bad)?.to_string()))),
            "cuts" => v.push((at, Do::Cuts(num(it.next()).ok_or_else(bad)? as u64))),
            "send" => v.push((at, Do::Send(it.next().and_then(|s| s.parse().ok()).ok_or_else(bad)?))),
            "window" => match it.next() {
                Some("open") => v.push((at, Do::Opens(it.next().and_then(|s| s.parse().ok()).ok_or_else(bad)?, it.next().and_then(|s| s.parse().ok()).ok_or_else(bad)?))),
                Some("close") => v.push((at, Do::Closes)),
                _ => return Err(bad()),
            },
            "job" => {
                let what = it.next().ok_or_else(bad)?;
                let n = it.next().and_then(|s| s.parse().ok()).ok_or_else(bad)?;
                let mut num = || it.next().and_then(|s| s.parse::<i64>().ok());
                v.push((at, match what {
                    "start" => Do::JobStart(n, num().ok_or_else(bad)?, num().unwrap_or(0) as u64),
                    "end" => Do::JobEnd(n, num().ok_or_else(bad)? as i32),
                    "waiting" => Do::JobWaits(n),
                    _ => return Err(bad()),
                }));
            }
            "timer" => v.push((at, Do::Timer(it.collect::<Vec<_>>().join(" ")))),
            "later" => v.push((at, Do::Later(num(it.next()).ok_or_else(bad)? as i64))),
            "plan" => {
                let hm = |s: &str| s.split_once(':').and_then(|(h, m)| Some(h.parse::<i32>().ok()? * 60 + m.parse::<i32>().ok()?));
                let from = it.next().ok_or_else(bad)?;
                let to = it.next().ok_or_else(bad)?;
                v.push((at, match (hm(from), hm(to)) {
                    (Some(a), Some(b)) => Do::Plan(a, b, it.collect::<Vec<_>>().join(" ")),
                    _ => Do::Drop(to.to_string()),
                }));
            }
            "shot" => v.push((at, Do::Shot)),
            "take" => v.push((at, Do::Take)),
            "takes" => v.push((at, Do::Takes(it.next() == Some("on")))),
            "launcher" => v.push((at, Do::Launcher)),
            "reads" => v.push((at, Do::Reads(num(it.next()).ok_or_else(bad)? as u64))),
            "elsewhere" => v.push((at, Do::Elsewhere)),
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
    let file = |var: &str| std::env::var(var).ok().and_then(|p| std::fs::File::create(p).ok()).map(std::io::BufWriter::new);
    let mut log = file("DOTSHELL_TOUR_LOG");
    let mut cost = file("DOTSHELL_TOUR_COST");
    if let Some(c) = cost.as_mut() {
        let _ = writeln!(c, "ms,surface,width,height,draw_ms");
    }
    let mut tell = |ms: u64, s: &str| {
        if let Some(l) = log.as_mut() {
            let _ = writeln!(l, "{:>7.3} s  {s}", ms as f64 / 1000.0);
        }
    };
    let Ok(mut sink) = std::fs::File::create(out).map(std::io::BufWriter::new) else {
        eprintln!("tour: cannot write {out}");
        return 1;
    };
    let strip = crate::bar::STRIP as f32;
    let t0 = Instant::now();
    let gpu = crate::gfx::backend();
    crate::gfx::set_backend(crate::gfx::Backend::Cpu);
    let late = std::env::var("DOTSHELL_TOUR_CONFIGURE").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
    let mut watch = std::env::var("DOTSHELL_TOUR_FLICKER").ok().map(Watch::new);
    // (A dot is 3 px: four times the size, one that blinks is seen.)
    let mut on_bar = watch.is_some().then(|| Small::new("the bar's workspaces", (0, 0, 480, crate::bar::HEIGHT as usize), 4));
    // The timer's thread: the ruler's second half, and today's band on the
    // blind (the week's and the day's).
    const RULER: (i32, i32, usize, usize) = (1000, 0, 772, crate::bar::HEIGHT as usize);
    const BAND: (i32, i32, usize, usize) = (1000, 136, 772, 124);
    let mut on_ruler = watch.is_some().then(|| Small::new("the ruler", RULER, 4));
    let mut on_band = watch.is_some().then(|| Small::new("today's band on the blind", BAND, 4));
    st.blind.floor = crate::blind::view::floor_for(H as f32);
    let today = sky::day_of(crate::when::now(st));
    let mut bar = crate::bar::BarView::new("DEMO".into());
    let mut bar_pm = Canvas::new(W, crate::bar::HEIGHT).unwrap();
    let mut blind: Option<(BlindView, Canvas)> = None;
    let mut tip: Option<(crate::tip::TipView, Canvas, f32)> = None;
    let mut outs: Vec<Out> = vec![];
    // Redraws asked for later (Out::Wake), as the shell's timers would.
    let mut wakes: Vec<u64> = vec![];
    // What keep-awake will be, once logind has answered.
    let mut awake: Vec<(u64, crate::dbus::Awake)> = vec![];
    let (mut px, mut py) = (1300.0f32, 600.0f32);
    let mut glide: Option<(f32, f32, f32, f32, u64, u64)> = None;
    let mut over = Surf::Outside;
    let mut held: Option<Surf> = None;
    let mut swipes: Vec<(u64, i32)> = vec![];
    let mut wheel: Vec<(u64, i32)> = vec![];
    let mut pans: Vec<(u64, (f32, f32), bool)> = vec![];
    let mut rolled = 0u64;
    let mut caption: Option<(String, u64)> = None;
    let mut next = 0usize;
    let mut dirty = true;
    // The idle countdown's surface and the lock face, once they are up.
    let mut idle: Option<IdleSurf> = None;
    let mut lock: Option<(crate::lock::face::Face, crate::lock::face::Screen)> = None;
    let mut page = false;
    // The dropdown and the toasts.
    let mut panel: Option<Hung> = None;
    let mut toasts: Option<Hung> = None;
    // The keyboard while Super is held.
    st.bed.map = crate::keybed::demo();
    let mut bed: Option<Hung> = None;
    let mut on_bed = watch.is_some().then(|| Small::new("the keyboard", (520, 820, 880, 236), 2));
    // The strip of old clips.
    let mut reeler = super::clip::Reeler::default();
    let mut film: Option<Hung> = None;
    let mut on_film = watch.is_some().then(|| Small::new("the clip strip", (400, 780, 1120, 290), 2));
    // The film of windows.
    let mut cutter = super::cut::Cutter::default();
    let mut away: Option<Hung> = None;
    let mut on_away = watch.is_some().then(|| Small::new("the film of windows", (280, 760, 1360, 310), 2));
    // Screenshots. (The corner the print stands in, and a part of the
    // screen boxes are drawn over.)
    let mut shoot = super::contact::Shoot::default();
    let mut on_print = watch.is_some().then(|| Small::new("the print's corner", (1600, 820, 320, 260), 2));
    let mut on_lattice = watch.is_some().then(|| Small::new("the frozen screen", (560, 300, 480, 320), 2));
    let filmed = script.iter().any(|s| matches!(s.1, Do::Take));
    let mut on_sign = (watch.is_some() && filmed).then(|| Small::new("the bar's sign", (1600, 0, 320, crate::bar::HEIGHT as usize), 4));
    // One that is left there until the other has shown (Kind::Gone).
    let mut gone: Option<Hung> = None;
    let mut beat = 0u64;
    let mut typing: Vec<(u64, char)> = vec![];
    let mut desk = Canvas::new(W, H).unwrap();
    desktop(&mut desk);
    // (DOTSHELL_TOUR_DESK: a picture with words on it, for a screenshot.)
    if let Some(p) = std::env::var_os("DOTSHELL_TOUR_DESK").and_then(|p| Pixmap::load_png(p).ok()) {
        desk.draw_canvas(0, 0, &Canvas::Cpu(p), &PixmapPaint::default(), Transform::identity());
    }
    // (With the bright window; a frozen screen has it too.)
    let mut lit = desk.snapshot();
    white_page(&mut lit);
    // The countdown and the lock show the bar's (demo) time.
    let time = st.bar.time.trim_start_matches('0').to_string();
    let shelf = std::env::var("DOTSHELL_TOUR_STILLS").unwrap_or_else(|_| ".".into());
    let mut stills: Vec<String> = vec![];
    let frames = end * 60 / 1000;
    for f in 0..=frames {
        let ms = f * 1000 / 60;
        let now = t0 + Duration::from_micros(f * 1_000_000 / 60);
        // What was drawn last has been on screen now.
        for h in panel.iter_mut().chain(toasts.iter_mut()).filter(|h| h.sent) {
            h.seen = true;
        }
        if panel.as_ref().or(toasts.as_ref()).is_some_and(|h| h.sent) {
            gone = None;
        }
        shoot.seen(st, now);
        // Inputs due by now, in order: what is under the pointer gets them.
        let mut evs: Vec<(Surf, Pointer)> = vec![];
        let mut keyed: Vec<Key> = vec![];
        let blind_input = blind.as_ref().map(|b| b.0.input());
        let (panel_at, toasts_at) = (panel.as_ref().map(Hung::reach), toasts.as_ref().map(Hung::reach));
        let shooting = [if shoot.table.is_some() { &shoot.table } else { &shoot.select }, &shoot.print].map(|h| h.as_ref().map(Hung::reach));
        let under = |x: f32, y: f32| -> Surf {
            if shooting[0].as_ref().is_some_and(|r| in_rects(r, x, y, W as f32, H as f32)) {
                return Surf::Select;
            }
            if toasts_at.as_ref().is_some_and(|r| in_rects(r, x, y, W as f32, H as f32)) {
                return Surf::Toasts;
            }
            if panel_at.as_ref().is_some_and(|r| in_rects(r, x, y, W as f32, H as f32)) {
                return Surf::Panel;
            }
            if shooting[1].as_ref().is_some_and(|r| in_rects(r, x, y, W as f32, H as f32)) {
                return Surf::Print;
            }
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
        // Something was asked for that may turn round what is on its way.
        // (Where the pointer goes, with a card or without, and what is typed
        // do not.)
        let mut asked = 0;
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
            asked += usize::from(!matches!(d, Do::Move(..) | Do::Point(..) | Do::Note(..) | Do::Type(..) | Do::Press | Do::Still(..)));
            match d {
                Do::Move(x, y, dur) => glide = Some((px, py, *x, *y, *at, *dur)),
                Do::Point(what, id, dur) => {
                    let spot = match what.as_str() {
                        "panel" => panel.as_ref().and_then(|h| h.spot(id)),
                        "toasts" => toasts.as_ref().and_then(|h| h.spot(id)),
                        "table" => shoot.table.as_ref().and_then(|h| h.spot(id)),
                        _ => bar.icon_of(id).map(|x| (x, strip / 2.0)),
                    };
                    match spot {
                        Some((x, y)) => glide = Some((px, py, x, y, *at, *dur)),
                        None => {
                            eprintln!("tour: {ms} ms: no {id} on {what}");
                            tell(ms, &format!("(nothing called {id} on {what})"));
                        }
                    }
                }
                Do::Panel(name) => {
                    caption = Some((format!("open or close: {name}"), ms));
                    tell(ms, &format!("panel {name}"));
                    let x = bar.icon_of(name).unwrap_or(-1.0);
                    toggle(st, text, (&mut panel, &mut toasts, &mut gone), name, x, now, f, (gpu, late));
                    dirty = true;
                }
                Do::Notify(n) => {
                    tell(ms, &format!("arrives: #{} {}{} | {} | {}", n.id, n.app, if n.critical { " (critical)" } else { "" }, n.summary, n.body));
                    st.notifs.incoming((**n).clone(), now);
                    dirty = true;
                }
                Do::Close(id) => {
                    tell(ms, &format!("the sender closes #{id}"));
                    st.notifs.close(*id, crate::notifs::CLOSED);
                    dirty = true;
                }
                Do::Set(what, n) => {
                    tell(ms, &format!("set {what} {n}"));
                    news(st, what, *n, now);
                    dirty = true;
                }
                Do::Scroll(dir, n, gap) => {
                    caption = Some((format!("scroll {}", if *dir > 0 { "up ↑" } else { "down ↓" }), ms));
                    tell(ms, &format!("scroll {} x{n}", if *dir > 0 { "up" } else { "down" }));
                    for i in 0..*n as u64 {
                        wheel.push((at + i * gap, *dir));
                    }
                }
                Do::Pan(dx, dy, dur) => {
                    let side = if *dx > 0.0 { "right →" } else if *dx < 0.0 { "left ←" } else if *dy < 0.0 { "up ↑" } else { "down ↓" };
                    caption = Some((format!("two fingers {side}"), ms));
                    tell(ms, &format!("two fingers {side}, {} px in {dur} ms", (dx + dy).abs()));
                    let n = (dur / 16).max(1);
                    pans.extend((0..n).map(|i| (at + i * 16, (dx / n as f32, dy / n as f32), false)));
                    pans.push((at + n * 16, (0.0, 0.0), true));
                }
                Do::Tap(button, name) => {
                    caption = Some((name.to_string(), ms));
                    tell(ms, name);
                    let s = under(px, py);
                    evs.push((s, Pointer::Press { x: px, y: py, button: *button }));
                    evs.push((s, Pointer::Release { x: px, y: py, button: *button }));
                }
                Do::Type(s) => {
                    caption = Some((format!("type {s}"), ms));
                    tell(ms, &format!("type {s}"));
                    typing.extend(s.chars().enumerate().map(|(i, c)| (at + i as u64 * 60, c)));
                }
                Do::Press => {
                    let s = under(px, py);
                    held = Some(s);
                    caption = Some(("click".into(), ms));
                    tell(ms, &format!("press at {px:.0},{py:.0} ({s:?})"));
                    evs.push((s, Pointer::Press { x: px, y: py, button: BTN_LEFT }));
                }
                Do::Release => {
                    let s = held.take().unwrap_or(over);
                    tell(ms, &format!("release at {px:.0},{py:.0}"));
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
                    tell(ms, &format!("key {name}"));
                    keyed.push(Key { code: *code, ch: *ch, ctrl: name.contains("CTRL"), shift: name.contains("SHIFT"), alt: false, logo: false });
                }
                Do::Note(s) => {
                    caption = Some((s.clone(), ms));
                    tell(ms, &format!("-- {s}"));
                }
                Do::IdleWarn(secs) => idle = Some(IdleSurf::warn(st, now, ms, *secs, &time)),
                Do::Page(on) => page = *on,
                Do::IdleCancel => {
                    if let Some(i) = idle.as_mut() {
                        i.cancel(st, now, ms);
                    }
                }
                Do::Lock => {
                    shoot.purge(st);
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
                Do::Still(name) => stills.push(name.clone()),
                Do::Spaces(ids) => {
                    st.bar.ws = ids.iter().map(|&id| crate::bar::Ws { id, name: space_name(id), monitor: "DEMO".into(), urgent: false }).collect();
                    dirty = true;
                }
                Do::Go(id) => {
                    caption = Some((format!("to workspace {}", space_name(*id)), ms));
                    tell(ms, &format!("to workspace {}", space_name(*id)));
                    st.bar.active = vec![("DEMO".into(), *id)];
                    st.bed.map.here = *id;
                    dirty = true;
                }
                Do::Super(down) => {
                    caption = Some((if *down { "Super held" } else { "Super let go" }.into(), ms));
                    tell(ms, if *down { "Super held for 600 ms" } else { "Super let go" });
                    st.bed.held = *down;
                    dirty = true;
                }
                Do::Clip(word) => {
                    let said = match word.as_str() {
                        "older" => "V",
                        "newer" => "Shift+V",
                        "paste" => "Super let go: paste",
                        _ => "Escape",
                    };
                    caption = Some((said.into(), ms));
                    tell(ms, &format!("clip {word}"));
                    reeler.say(st, word, ms);
                    dirty = true;
                }
                Do::Clips(n) => reeler.slow = *n,
                Do::Cut(word) => {
                    let said = match word.as_str() {
                        "older" => "Tab",
                        "newer" => "Shift+Tab",
                        "land" => "Alt let go",
                        "off" => "Escape",
                        _ => "a window closes",
                    };
                    caption = Some((said.into(), ms));
                    tell(ms, &format!("cut {word}"));
                    cutter.say(st, word, ms);
                    dirty = true;
                }
                Do::Cuts(n) => cutter.slow = *n,
                Do::Send(id) => {
                    caption = Some((format!("Super+Shift+{}: the window goes there", space_name(*id)), ms));
                    tell(ms, &format!("the window goes to {}", space_name(*id)));
                    st.bed.map.demo_move(*id);
                    st.bed.map.here = *id;
                    st.bar.active = vec![("DEMO".into(), *id)];
                    dirty = true;
                }
                Do::Opens(n, id) => {
                    tell(ms, &format!("window {n} opens on {}", space_name(*id)));
                    st.bed.map.demo_open(format!("{n:x}"), *id, [MAUVE, YELLOW, SKY, TEAL][*n as usize % 4]);
                    dirty = true;
                }
                Do::Closes => {
                    tell(ms, "the window closes");
                    st.bed.map.demo_close();
                    dirty = true;
                }
                Do::JobStart(n, id, ago) => {
                    tell(ms, &format!("a command runs in window {n} on {}, {ago} s so far", space_name(*id)));
                    st.pilot.demo(*n, *id, *ago, now);
                }
                Do::JobEnd(n, code) => {
                    tell(ms, &format!("the command in window {n} ends with {code}"));
                    st.pilot.demo_end(*n, *code, &[st.bar.active[0].1], now);
                }
                Do::JobWaits(n) => {
                    tell(ms, &format!("the command in window {n} waits for an answer"));
                    st.pilot.demo_wait(*n, &[st.bar.active[0].1]);
                }
                Do::Timer(words) => {
                    caption = Some((format!("timer {words}"), ms));
                    tell(ms, &format!("timer {words}"));
                    let _ = crate::timer::command(st, &words.split(' ').collect::<Vec<_>>());
                    dirty = true;
                }
                Do::Later(secs) => {
                    tell(ms, &format!("{secs} s later"));
                    st.fixed_now = st.fixed_now.map(|t| t + secs);
                    let t = crate::when::local(crate::when::now(st));
                    st.bar.time = format!("{:02}:{:02}", if CLOCK24 { t.hour } else { (t.hour + 11) % 12 + 1 }, t.min);
                    if crate::timer::ring(st) {
                        tell(ms, "the timer rings");
                    } else {
                        let now = crate::when::now(st);
                        st.bar.timer = st.timer.current.as_ref().map(|t| t.look(now));
                    }
                    dirty = true;
                }
                Do::Plan(from, to, name) => {
                    tell(ms, &format!("a plan comes in: {name}"));
                    let day = sky::day_of(crate::when::now(st));
                    let at = |m: i32| crate::blind::thread::at(day, m);
                    st.calendar.events.push(crate::calendar::Event { cal: 0, start: at(*from), end: at(*to), all_day: false, title: name.clone(), location: String::new() });
                    st.calendar.events.sort_by_key(|e| (e.start, !e.all_day));
                    dirty = true;
                }
                Do::Drop(name) => {
                    tell(ms, &format!("a plan is taken off: {name}"));
                    st.calendar.events.retain(|e| !e.title.starts_with(name.as_str()));
                    dirty = true;
                }
                Do::Shot => {
                    caption = Some(("Print".into(), ms));
                    tell(ms, "dotshell msg shot");
                    shoot.aims = vec![[5.0, 41.0, 955.0, 1075.0], [965.0, 41.0, 1915.0, 1075.0]];
                    if page {
                        shoot.aims.insert(0, [420.0, 120.0, 1500.0, 940.0]);
                    }
                    shoot.ask(st, now, false);
                    dirty = true;
                }
                Do::Take => {
                    caption = Some(("Shift + Print".into(), ms));
                    tell(ms, "dotshell msg take");
                    shoot.aims = vec![[5.0, 41.0, 955.0, 1075.0], [965.0, 41.0, 1915.0, 1075.0]];
                    if !shoot.filmer.end(st, now, ms) {
                        if let Some(a) = shoot.ask(st, now, true) {
                            shoot.handle(st, text, now, f, (gpu, late), a);
                        }
                    }
                    dirty = true;
                }
                Do::Takes(on) => shoot.takes = *on,
                Do::Launcher => {
                    caption = Some(("the launcher opens".into(), ms));
                    tell(ms, "the launcher opens");
                    shoot.send_off(st, now);
                    shoot.cancel(st, now);
                    dirty = true;
                }
                Do::Reads(ms) => shoot.reads = *ms,
                Do::Elsewhere => {
                    tell(ms, "another workspace");
                    shoot.goes_back(st, false, now);
                    dirty = true;
                }
                Do::End => {}
            }
        }
        typing.retain(|&(at, c)| {
            if at > ms {
                return true;
            }
            keyed.push(Key { code: 0, ch: Some(c), ctrl: false, shift: false, alt: false, logo: false });
            false
        });
        if wheel.iter().any(|w| w.0 <= ms) {
            rolled = ms + 120;
        }
        wheel.retain(|&(at, dir)| {
            if at > ms {
                return true;
            }
            evs.push((under(px, py), Pointer::Scroll { x: px, y: py, dir }));
            asked += 1;
            false
        });
        // (Or a held button, or the wheel, whose notches glide.)
        let finger = ms < rolled || pans.iter().any(|p| p.0 <= ms + 50) || moved && held.is_some();
        pans.retain(|&(at, (dx, dy), lift)| {
            if at > ms {
                return true;
            }
            evs.push((under(px, py), Pointer::Pan { x: px, y: py, dx, dy, lift }));
            false
        });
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
                (s @ (Surf::Select | Surf::Print), e) => {
                    let leaves = |st: &State| st.contact.print.as_ref().is_some_and(|p| p.leaving());
                    let was = leaves(cx.st);
                    shoot.pointer(&mut cx, s == Surf::Select, e);
                    // (Caught as it goes.)
                    asked += usize::from(was && !leaves(cx.st));
                }
                (Surf::Panel, e) => {
                    if let Some(h) = panel.as_mut() {
                        h.pointer(&mut cx, e);
                    }
                }
                (Surf::Toasts, e) => {
                    let press = matches!(e, Pointer::Press { .. });
                    if let Some(h) = toasts.as_mut() {
                        h.pointer(&mut cx, e);
                    }
                    // Not one of the grab's surfaces.
                    if press {
                        shut(cx.st, (&mut panel, &mut toasts, &mut gone));
                    }
                }
                (Surf::Outside, Pointer::Press { .. }) if panel.is_some() => {
                    tell(ms, "a click outside closes the panel");
                    shut(cx.st, (&mut panel, &mut toasts, &mut gone));
                }
                // A click outside rolls it up (the shell's focus grab).
                (Surf::Outside, Pointer::Press { .. }) if st.blind.stage > 0 => st.blind.set_stage(0, now),
                _ => {}
            }
            dirty = true;
        }
        for k in keyed {
            if let Some(h) = shoot.table.as_mut().or(shoot.select.as_mut()) {
                h.view.key(&mut Cx { st, text, out: &mut outs, now, screen_w: W as f32, screen_h: H as f32 }, &k);
                dirty = true;
            } else if st.blind.stage > 0 {
                if let Some((v, _)) = blind.as_mut() {
                    let mut cx = Cx { st, text, out: &mut outs, now, screen_w: W as f32, screen_h: H as f32 };
                    v.key(&mut cx, &k);
                    dirty = true;
                }
            } else if let Some(h) = panel.as_mut() {
                let mut cx = Cx { st, text, out: &mut outs, now, screen_w: W as f32, screen_h: H as f32 };
                h.view.key(&mut cx, &k);
                dirty = true;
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
                Out::Panel(p, x) => {
                    tell(ms, &format!("the bar asks for {p}"));
                    toggle(st, text, (&mut panel, &mut toasts, &mut gone), &p, x, now, f, (gpu, late));
                }
                Out::ClosePanel | Out::Close if st.blind.stage > 0 => st.blind.set_stage(0, now),
                Out::ClosePanel | Out::Close => {
                    tell(ms, "the panel closes");
                    shut(st, (&mut panel, &mut toasts, &mut gone));
                }
                Out::Spawn(cmd) => tell(ms, &format!("runs {}", cmd.join(" "))),
                // The bar's asks: a workspace, or the window one is lit for.
                Out::Hypr(cmd) => {
                    tell(ms, &format!("dispatches {cmd}"));
                    let of = |k: &str| cmd.split_once(k).map(|c| c.1.chars().take_while(|c| c.is_ascii_hexdigit()).collect::<String>());
                    let to = of("workspace = ").and_then(|n| n.parse().ok()).or_else(|| {
                        let w = of("address:0x")?;
                        st.bar.lamps.iter().find(|l| l.window == w).map(|l| l.space)
                    });
                    if let Some(id) = to {
                        st.bar.active = vec![("DEMO".into(), id)];
                    }
                }
                o @ (Out::Audio(_) | Out::Net(_) | Out::Bt(_) | Out::Media(_) | Out::Phone(_) | Out::Bus(_)) => {
                    tell(ms, &format!("asks {o:?}"));
                    // (logind takes a few frames over it.)
                    if let Out::Bus(crate::dbus::Ask::Awake(to)) = o {
                        awake.push((ms + 80, to));
                    } else {
                        demo_answer(st, o);
                    }
                }
                Out::Tip(Some((s, x, ms))) => tip = Some((crate::tip::TipView::new(s, x, ms.map(|m| now + Duration::from_millis(m))), Canvas::new(1, 1).unwrap(), 0.0)),
                Out::Tip(None) => tip = None,
                Out::Contact(a) => {
                    tell(ms, &format!("asks {a:?}"));
                    shoot.handle(st, text, now, f, (gpu, late), a);
                }
                Out::Take => {
                    tell(ms, "asks for the film's end");
                    shoot.filmer.end(st, now, ms);
                }
                Out::Wake(m) => wakes.push(ms + m),
                _ => {}
            }
            dirty = true;
        }
        if st.blind.monitor.is_some() && blind.is_none() {
            blind = Some((BlindView::new("DEMO"), Canvas::new(1, 1).unwrap()));
        }
        if let Some(i) = awake.iter().position(|a| a.0 <= ms) {
            let to = awake.remove(i).1;
            st.bar.awake = to != crate::dbus::Awake::Off;
            st.bar.lid = to == crate::dbus::Awake::Super;
            st.bar.wish = None;
            dirty = true;
        }
        if wakes.iter().any(|&w| w <= ms) {
            wakes.retain(|&w| w > ms);
            dirty = true;
        }
        // What the numbers show (pilot::refresh).
        {
            let seen = [st.bar.active[0].1];
            st.pilot.demo_seen(&seen);
            let lamps = st.pilot.lamps(&seen, now);
            if lamps != st.bar.lamps {
                st.bar.lamps = lamps;
                dirty = true;
            }
        }
        // The shell's turn of the loop: toasts' clocks, the server told.
        {
            let card = panel.as_ref().and_then(Hung::card);
            let crate::toasts::Turn { changed, asks, open } = crate::toasts::turn(st, now, toasts.is_some(), card);
            for a in asks {
                tell(ms, &format!("server told: {a:?}"));
            }
            if let Some(v) = open {
                let mut cx = Cx { st, text, out: &mut outs, now, screen_w: W as f32, screen_h: H as f32 };
                toasts = Some(Hung::open(Box::new(v), &mut cx, f, (gpu, late)));
            }
            if panel.is_none() && toasts.is_none() {
                gone = None;
            }
            dirty |= changed;
            asked += usize::from(changed);
        }
        // What plays moves on; its deck gets a pulse, as main.rs gives it.
        if st.media.has && st.media.playing && st.open.as_ref().is_some_and(|o| o.panel != "Notif") {
            st.media.position = (st.media.position + 1.0 / 60.0).min(st.media.length);
            if ms >= beat {
                beat = ms + 83;
                if let Some(h) = panel.as_mut() {
                    h.dirty = true;
                }
            }
        }
        for h in panel.iter_mut().chain(toasts.iter_mut()) {
            h.dirty |= dirty;
            let mut cx = Cx { st, text, out: &mut outs, now, screen_w: W as f32, screen_h: H as f32 };
            h.render(&mut cx, f, ms, cost.as_mut());
        }
        let sign = st.bar.film.clone();
        shoot.render(st, text, &mut outs, now, f, ms, dirty, cost.as_mut());
        dirty |= sign != st.bar.film;
        for w in on_lattice.iter_mut().chain(&mut on_print).filter(|_| shoot.select.is_some()) {
            // The box's size goes along with the pointer (and the sign that
            // it is to be marked or read), and is not a part of what it
            // passes over.
            let (l, t, r, b) = (w.part.0, w.part.1, w.part.0 + w.part.2 as i32, w.part.1 + w.part.3 as i32);
            let (x0, x1) = ((px as i32 - 230).clamp(l, r), (px as i32 + 150).clamp(l, r));
            let (y0, y1) = ((py as i32 - 60).clamp(t, b), (py as i32 + 60).clamp(t, b));
            if x0 < x1 && y0 < y1 {
                w.flies((x0 as usize, y0 as usize, (x1 - x0) as usize, (y1 - y0) as usize));
            }
        }
        for w in on_print.iter_mut().chain(on_lattice.iter_mut()) {
            if shoot.flying(st, now) {
                w.flies((w.part.0 as usize, w.part.1 as usize, w.part.2, w.part.3));
            }
            let shown: Vec<_> = shoot.low().into_iter().chain(shoot.high()).collect();
            w.look(if page { &lit } else { &desk }, &shown, asked, finger);
        }
        if st.bed.held && bed.is_none() {
            let mut cx = Cx { st, text, out: &mut outs, now, screen_w: W as f32, screen_h: H as f32 };
            bed = Some(Hung::open(Box::new(crate::keybed::BedView::default()), &mut cx, f, (gpu, late)));
        }
        if let Some(h) = bed.as_mut() {
            h.dirty |= dirty;
            let mut cx = Cx { st, text, out: &mut outs, now, screen_w: W as f32, screen_h: H as f32 };
            h.render(&mut cx, f, ms, cost.as_mut());
        }
        // (Let go of before it was there, or faded: App::render.)
        if bed.as_ref().is_some_and(|h| h.view.done() || !st.bed.held && !h.sent) {
            bed = None;
        }
        if let Some(w) = on_bed.as_mut() {
            let at = bed.as_ref().map(Hung::origin).unwrap_or_default();
            let shown: Vec<_> = bed.iter().filter_map(|h| Some((h.pm.as_ref()?, at.0, at.1))).collect();
            if let Some(h) = bed.as_ref().filter(|h| h.pm.is_some()) {
                super::flicker::flying(h.view.as_ref()).for_each(|r| w.flies((r.0 + at.0 as usize, r.1 + at.1 as usize, r.2, r.3)));
            }
            w.look(&desk, &shown, asked, finger);
        }
        let up = st.reel.phase == crate::clip::Phase::Up;
        dirty |= reeler.tick(st, ms);
        if up && film.is_none() {
            let mut cx = Cx { st, text, out: &mut outs, now, screen_w: W as f32, screen_h: H as f32 };
            film = Some(Hung::open(Box::new(crate::clip::FilmView::default()), &mut cx, f, (gpu, late)));
        }
        if let Some(h) = film.as_mut() {
            h.dirty |= dirty;
            let mut cx = Cx { st, text, out: &mut outs, now, screen_w: W as f32, screen_h: H as f32 };
            h.render(&mut cx, f, ms, cost.as_mut());
        }
        // (As clip::leave and clip::sweep.)
        if film.as_ref().is_some_and(|h| h.view.done() || !up && !h.sent) {
            film = None;
            st.reel.clear();
        }
        if let Some(w) = on_film.as_mut() {
            let at = film.as_ref().map(Hung::origin).unwrap_or_default();
            let shown: Vec<_> = film.iter().filter_map(|h| Some((h.pm.as_ref()?, at.0, at.1))).collect();
            if let Some(h) = film.as_ref().filter(|h| h.pm.is_some()) {
                super::flicker::flying(h.view.as_ref()).for_each(|r| w.flies((r.0 + at.0 as usize, r.1 + at.1 as usize, r.2, r.3)));
            }
            w.look(&desk, &shown, asked, finger);
        }
        let up = st.cut.phase == crate::film::Phase::Up;
        dirty |= cutter.tick(st, ms);
        if up && away.is_none() {
            let mut cx = Cx { st, text, out: &mut outs, now, screen_w: W as f32, screen_h: H as f32 };
            away = Some(Hung::open(Box::new(crate::cut::FilmView::default()), &mut cx, f, (gpu, late)));
        }
        if let Some(h) = away.as_mut() {
            h.dirty |= dirty;
            let mut cx = Cx { st, text, out: &mut outs, now, screen_w: W as f32, screen_h: H as f32 };
            h.render(&mut cx, f, ms, cost.as_mut());
        }
        if away.as_ref().is_some_and(|h| h.view.done() || !up && !h.sent) {
            away = None;
            st.cut.clear();
        }
        if let Some(w) = on_away.as_mut() {
            let at = away.as_ref().map(Hung::origin).unwrap_or_default();
            let shown: Vec<_> = away.iter().filter_map(|h| Some((h.pm.as_ref()?, at.0, at.1))).collect();
            if let Some(h) = away.as_ref().filter(|h| h.pm.is_some()) {
                super::flicker::flying(h.view.as_ref()).for_each(|r| w.flies((r.0 + at.0 as usize, r.1 + at.1 as usize, r.2, r.3)));
            }
            w.look(&desk, &shown, asked, finger);
        }
        if toasts.as_ref().is_some_and(|h| h.view.done()) {
            toasts = None;
            st.notifs.hover(None, now);
        }
        if let Some(w) = watch.as_mut() {
            let shown = stacked(&gone, &panel, &toasts);
            w.look(&desk, &shown, st, asked, finger);
        }
        for name in stills.drain(..) {
            if let Some(pm) = panel.as_ref().or(toasts.as_ref()).and_then(|h| h.pm.as_ref()).and_then(|c| c.pixmap()) {
                let _ = pm.save_png(format!("{shelf}/{name}.png"));
            }
        }
        // Each surface drawn when the shell would draw it.
        {
            let mut cx = Cx { st, text, out: &mut outs, now, screen_w: W as f32, screen_h: H as f32 };
            if dirty || cx.st.blind.bar_busy(now) || bar.animating(now) {
                let t = Instant::now();
                drawn(gpu, &mut bar_pm, |pm| bar.draw(&mut cx, pm));
                if let Some(c) = cost.as_mut() {
                    let _ = writeln!(c, "{ms},dotshell-bar,{W},{},{:.3}", crate::bar::HEIGHT, t.elapsed().as_secs_f64() * 1000.0);
                }
            }
            if let Some(w) = on_sign.as_mut() {
                w.look(&desk, &[(&bar_pm, 0, 0)], asked, false);
            }
            if let Some(w) = on_bar.as_mut() {
                // (Its workspaces: not while it is the ruler, or on its way.)
                if cx.st.blind.open > 0.0 { w.pass() } else { w.look(&desk, &[(&bar_pm, 0, 0)], asked, finger) }
            }
            let air: Vec<_> = cx.st.blind.thread.flying(now).map(|(a, z)| (a.clamp(1000.0, 1772.0) as usize, z.clamp(1000.0, 1772.0) as usize)).collect();
            if let Some(w) = on_ruler.as_mut() {
                for (a, z) in &air {
                    w.flies((*a, 0, z - a, RULER.3));
                }
                if cx.st.blind.open < 1.0 { w.pass() } else { w.look(&desk, &[(&bar_pm, 0, 0)], asked, finger) }
            }
            if let Some((v, pm)) = blind.as_mut() {
                let (_, h) = v.size(&mut cx);
                if pm.height() != h {
                    *pm = Canvas::new(W, h).unwrap();
                }
                if dirty || cx.st.blind.busy(now) || v.animating(now) || pm.height() == h && f == 0 {
                    drawn(gpu, pm, |pm| v.draw(&mut cx, pm));
                }
            }
            if let Some(w) = on_band.as_mut() {
                for (a, z) in &air {
                    w.flies((*a, 136, z - a, BAND.3));
                }
                let shown: Vec<_> = blind.iter().map(|b| (&b.1, 0, strip as i32)).collect();
                w.look(&desk, &shown, asked, finger);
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
        if watch.is_some() && out == "/dev/null" && !shoot.ready() {
            continue;
        }
        // The screen: desktop, blind, bar, tip, then the pointer and caption.
        let Some(mut screen) = Canvas::new(W, H) else { return 1 };
        screen.copy_from(&desk);
        if page {
            white_page(&mut screen);
        }
        let pp = PixmapPaint::default();
        if let Some((_, pm)) = &blind {
            screen.draw_canvas(0, strip as i32, pm, &pp, Transform::identity());
        }
        screen.draw_canvas(0, 0, &bar_pm, &pp, Transform::identity());
        for (pm, x, y) in shoot.low() {
            screen.draw_canvas(x, y, pm, &pp, Transform::identity());
        }
        for h in stacked(&gone, &panel, &toasts).into_iter().chain(&bed).chain(&film).chain(&away) {
            if let Some(pm) = &h.pm {
                let (x, y) = h.origin();
                screen.draw_canvas(x, y, pm, &pp, Transform::identity());
            }
        }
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
        for (pm, x, y) in shoot.high() {
            screen.draw_canvas(x, y, pm, &pp, Transform::identity());
        }
        shoot.held(&mut screen, px, py);
        shoot.filmer.picture(st, ms, &screen);
        if shoot.ready() {
            shoot.freeze(st, text, now, f, (gpu, late), screen.snapshot());
            dirty = true;
        }
        if let Some((s, at)) = &caption {
            let age = ms.saturating_sub(*at);
            if age < 1600 {
                let a = (1.0 - (age as f32 - 1200.0).max(0.0) / 400.0).clamp(0.0, 1.0);
                let style = Style::new(22.0, TEXT.a(a));
                let (tw, th) = text.measure(s, style, None);
                // (Above the keyboard, where that is in it.)
                let by = if script.iter().any(|s| matches!(s.1, Do::Super(_) | Do::Clip(_))) { 740.0 } else { H as f32 - 96.0 };
                let bx = (W as f32 - tw) / 2.0 - 18.0;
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
    if let Some(w) = watch {
        let file = w.file.clone();
        w.done();
        if let Some(s) = on_bar {
            s.done(&format!("{file}.bar"));
        }
        for (s, end) in [(on_ruler, "ruler"), (on_band, "band")] {
            if let Some(s) = s {
                s.done(&format!("{file}.{end}"));
            }
        }
        for (s, end) in [(on_bed, "bed"), (on_film, "film"), (on_away, "cut"), (on_print, "print"), (on_lattice, "frozen"), (on_sign, "sign")] {
            if let Some(s) = s {
                s.done(&format!("{file}.{end}"));
            }
        }
    }
    eprintln!("tour: {} frames", frames + 1);
    0
}

/// `pm` drawn afresh, with the GPU renderer if that is asked for (read back).
fn drawn(with: crate::gfx::Backend, pm: &mut Canvas, f: impl FnOnce(&mut Canvas)) {
    crate::gfx::set_backend(with);
    match Canvas::new(pm.width(), pm.height()) {
        #[cfg(feature = "gpu")]
        Some(mut c @ Canvas::Gpu(_)) => {
            f(&mut c);
            if let Canvas::Gpu(l) = &c {
                if let Some(px) = crate::gfx::gpu::read_back(l) {
                    *pm = Canvas::Cpu(px);
                }
            }
        }
        _ => {
            pm.clear();
            f(pm);
        }
    }
    crate::gfx::set_backend(crate::gfx::Backend::Cpu);
}

/// A layer surface as app.rs keeps it (Win, open() and render()).
pub struct Hung {
    /// The frame it was opened on: in a layer, what comes later is above.
    born: u64,
    pub view: Box<dyn View>,
    spec: Spec,
    asked: (u32, u32),
    size: (u32, u32),
    configured: bool,
    /// Drawn with, and how many frames a configure takes.
    with: (crate::gfx::Backend, u64),
    /// The frame the compositor's configure lands on.
    due: Option<u64>,
    pub dirty: bool,
    /// The buffer on screen.
    pub pm: Option<Canvas>,
    /// A frame of it has been on screen; one has been sent since another
    /// was left there for it (App::hand_over).
    seen: bool,
    pub sent: bool,
}

impl Hung {
    pub fn open(mut view: Box<dyn View>, cx: &mut Cx, f: u64, with: (crate::gfx::Backend, u64)) -> Hung {
        let asked = view.size(cx);
        let spec = view.spec();
        // (Stretched over all of it.)
        let asked = if asked == (0, 0) { (W, H) } else { asked };
        Hung { born: f, view, spec, asked, size: (0, 0), configured: false, with, due: Some(f + with.1), dirty: true, pm: None, seen: false, sent: false }
    }

    pub fn origin(&self) -> (i32, i32) {
        // (The bar's exclusive zone pushes it down.)
        let (w, h) = self.pm.as_ref().map_or(self.asked, |p| (p.width(), p.height()));
        if self.spec.anchor == smithay_client_toolkit::shell::wlr_layer::Anchor::BOTTOM {
            return place(&self.spec, w, h);
        }
        if self.spec.exclusive == -1 {
            return place(&self.spec, w, h);
        }
        let (x, y) = place(&self.spec, w, 0);
        (x, y + crate::bar::STRIP as i32)
    }

    /// The rectangles that take the pointer, on the screen.
    pub fn reach(&self) -> Option<Vec<(i32, i32, i32, i32)>> {
        let (x, y) = self.origin();
        let whole = self.pm.as_ref().map_or(vec![], |p| vec![(0, 0, p.width() as i32, p.height() as i32)]);
        let r = if self.pm.is_some() { self.view.input().unwrap_or(whole) } else { vec![] };
        Some(r.into_iter().map(|(a, b, w, h)| (a + x, b + y, w, h)).collect())
    }

    pub fn spot(&self, id: &str) -> Option<(f32, f32)> {
        let (ox, oy) = self.origin();
        let (x, y, w, h) = crate::panels::find_hit(self.view.hits(), id)?;
        Some((ox as f32 + x + w / 2.0, oy as f32 + y + h / 2.0))
    }

    /// Win::card.
    fn card(&self) -> Option<(f32, f32, f32)> {
        let r = self.view.input().filter(|_| self.seen)?.first().copied()?;
        let (top, left) = (self.spec.margin.0, self.spec.margin.3);
        Some(((left + r.0) as f32, (left + r.0 + r.2) as f32, (top + r.1 + r.3) as f32))
    }

    pub fn pointer(&mut self, cx: &mut Cx, e: Pointer) {
        let (ox, oy) = self.origin();
        let (ox, oy) = (ox as f32, oy as f32);
        let e = match e {
            Pointer::Enter(x, y) => Pointer::Enter(x - ox, y - oy),
            Pointer::Motion(x, y) => Pointer::Motion(x - ox, y - oy),
            Pointer::Press { x, y, button } => Pointer::Press { x: x - ox, y: y - oy, button },
            Pointer::Release { x, y, button } => Pointer::Release { x: x - ox, y: y - oy, button },
            Pointer::Scroll { x, y, dir } => Pointer::Scroll { x: x - ox, y: y - oy, dir },
            Pointer::Pan { x, y, dx, dy, lift } => Pointer::Pan { x: x - ox, y: y - oy, dx, dy, lift },
            e => e,
        };
        self.view.pointer(cx, &e);
        self.dirty = true;
    }

    pub fn render(&mut self, cx: &mut Cx, f: u64, ms: u64, cost: Option<&mut std::io::BufWriter<std::fs::File>>) {
        if self.due.is_some_and(|d| f >= d) {
            self.due = None;
            self.size = self.asked;
            self.configured = true;
            self.dirty = true;
        }
        if !(self.dirty || self.view.animating(cx.now)) {
            return;
        }
        let t = Instant::now();
        let want = Some(self.view.size(cx)).filter(|s| *s != (0, 0)).unwrap_or(self.asked);
        self.spec = self.view.spec();
        if want != self.asked {
            self.asked = want;
            self.configured = false;
            self.due = Some(f + self.with.1);
        }
        if !self.configured {
            return;
        }
        let (w, h) = self.size;
        crate::gfx::set_backend(self.with.0);
        let Some(mut pm) = Canvas::new(w, h) else { return };
        if self.dirty {
            self.view.invalidate();
        }
        self.view.draw(cx, &mut pm);
        #[cfg(feature = "gpu")]
        if let Canvas::Gpu(l) = &pm {
            let Some(px) = crate::gfx::gpu::read_back(l) else { return };
            pm = Canvas::Cpu(px);
        }
        crate::gfx::set_backend(crate::gfx::Backend::Cpu);
        self.dirty = false;
        self.pm = Some(pm);
        self.sent = true;
        if let Some(c) = cost {
            let _ = writeln!(c, "{ms},{},{w},{h},{:.3}", self.spec.namespace, t.elapsed().as_secs_f64() * 1000.0);
        }
    }
}

/// Every frame of the dropdown and the toasts, looked over for flicker.
struct Watch {
    file: String,
    pixels: super::flicker::Checker,
    edges: super::flicker::Edges,
    /// The surfaces there the frame before.
    up: Vec<&'static str>,
    /// The dropdown that was open then, and whether the blind was down.
    hung: (Option<String>, bool),
    /// How to spoil frames, and which; those that were.
    spoil: (String, Vec<u64>),
    spoiled: Vec<u64>,
    n: u64,
}

/// The part of the screen they hang in.
const PART: (usize, usize, usize, usize) = (1184, 32, 736, 800);

impl Watch {
    fn new(file: String) -> Watch {
        let (how, at) = super::flicker::spoilt();
        let spoil = (how, at.iter().map(|ms| ms * 60 / 1000).collect());
        Watch { file, pixels: Default::default(), edges: Default::default(), up: vec![], hung: (None, false), spoil, spoiled: vec![], n: 0 }
    }

    fn look(&mut self, desk: &Canvas, shown: &[&Hung], st: &State, asked: usize, finger: bool) {
        let (px, py, w, h) = PART;
        let Some(mut c) = Canvas::new(w as u32, h as u32) else { return };
        let pp = PixmapPaint::default();
        c.draw_canvas(-(px as i32), -(py as i32), desk, &pp, Transform::identity());
        let mut lively = vec![];
        let mut ring = None;
        let mut edges = vec![];
        for s in shown {
            let Some(pm) = &s.pm else { continue };
            let (x, y) = s.origin();
            let (x, y) = (x - px as i32, y - py as i32);
            c.draw_canvas(x, y, pm, &pp, Transform::identity());
            if s.spec.namespace == "dotshell-panel" {
                let open = st.open.as_ref().map_or("", |o| &o.panel);
                lively.extend(super::flicker::lively(open, x, y));
                ring = (open == "Notif").then(|| super::flicker::ring(x, y));
            }
            edges.extend(super::flicker::edges(s.spec.namespace, s.view.as_ref()));
        }
        if let Some(p) = c.pixmap_mut() {
            if !shown.is_empty() && self.spoil.1.contains(&self.n) {
                super::flicker::broken(p.data_mut(), w, &self.spoil.0);
                self.spoiled.push(self.n);
            }
            // Whole surfaces that come or go do so at once.
            // (The toasts too, where a dropdown now is.)
            let cover = matches!(st.notifs.cover, crate::toasts::Cover::Card { .. });
            let up: Vec<_> = shown.iter().filter(|s| s.pm.is_some()).map(|s| s.spec.namespace).chain(cover.then_some("cover")).collect();
            if up != self.up {
                self.pixels.swap();
            }
            self.up = up;
            if self.pixels.ground.is_none() {
                let mut bare = Canvas::new(w as u32, h as u32).unwrap();
                bare.draw_canvas(-(px as i32), -(py as i32), desk, &pp, Transform::identity());
                self.pixels.ground = bare.pixmap().map(|p| p.data().chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect());
            }
            // (A page of the settings is no other dropdown.)
            let open = st.open.as_ref().map(|o| crate::panels::settings_page(&o.panel).map_or(o.panel.as_str(), |_| "Settings").to_string());
            let hung = (open, st.blind.stage > 0);
            if hung != self.hung {
                self.pixels.turned(hung.0.is_some() || hung.1);
            }
            self.hung = hung;
            self.pixels.solid = (0..h.div_ceil(super::flicker::T) * w.div_ceil(super::flicker::T)).map(|k| {
                let (x, y) = (k % w.div_ceil(super::flicker::T) * super::flicker::T, k / w.div_ceil(super::flicker::T) * super::flicker::T);
                let on = |s: &&Hung| {
                    let ((ox, oy), Some(p)) = (s.origin(), s.pm.as_ref().and_then(|c| c.pixmap())) else { return false };
                    let at = |d: usize, e: usize| p.pixel((x + px + d) as u32 - ox as u32, (y + py + e) as u32 - oy as u32).is_some_and(|p| p.alpha() > 127);
                    (x + px) as i32 >= ox && (y + py) as i32 >= oy && [(0, 0), (super::flicker::T - 1, 0), (0, super::flicker::T - 1), (super::flicker::T - 1, super::flicker::T - 1)].iter().all(|(d, e)| at(*d, *e))
                };
                shown.iter().any(on)
            }).collect();
            for _ in 0..asked {
                self.pixels.asked();
            }
            if finger {
                self.pixels.finger();
            }
            let had = self.pixels.found.len();
            self.pixels.push(p.data(), w, h, &lively);
            if let Some(r) = ring {
                self.pixels.glows(r);
            }
            if let (true, Ok(dir)) = (self.pixels.found.len() > had, std::env::var("DOTSHELL_FLICKER_SEEN")) {
                self.pixels.strip(&format!("{dir}/{:05}.png", self.n));
            }
        }
        self.edges.push(asked > 0, finger, edges.into_iter());
        self.n += 1;
    }

    fn done(self) {
        let excused = self.pixels.excused;
        let mut all = [self.pixels.found, self.edges.found].concat();
        all.sort_by_key(|f| f.frame);
        let mut s = format!("{} frames, {} flashes ({} more were asked for: called back half-way, two requests within a few frames, or something going by between others)\n", self.n, all.len(), excused);
        if !self.spoiled.is_empty() {
            let missed: Vec<_> = self.spoiled.iter().filter(|n| !all.iter().any(|f| (f.frame..f.frame + f.frames as u64).contains(n))).map(|n| n * 1000 / 60).collect();
            s += &format!("{} frames spoiled ({}), {} found; not at {missed:?} ms\n", self.spoiled.len(), self.spoil.0, self.spoiled.len() - missed.len());
        }
        for f in all.iter().chain(&self.pixels.pops) {
            s += &super::flicker::line(f);
            s.push('\n');
        }
        let _ = std::fs::write(&self.file, &s);
        eprint!("flicker: {s}");
    }
}

/// A small part of the screen, looked over at a few times its size: the
/// checker looks at tiles of 16 px, and these are dots of three.
struct Small {
    name: &'static str,
    /// x, y, width, height on the screen.
    part: (i32, i32, usize, usize),
    times: usize,
    pixels: super::flicker::Checker,
    spoil: (String, Vec<u64>),
    spoiled: Vec<u64>,
    n: u64,
    /// For how many frames nothing has been there.
    empty: u32,
    /// The last frame, and for how many it has been the same.
    last: (Vec<u8>, u32),
}

impl Small {
    fn new(name: &'static str, part: (i32, i32, usize, usize), times: usize) -> Small {
        let (how, at) = super::flicker::spoilt();
        Small { name, part, times, pixels: Default::default(), spoil: (how, at.iter().map(|ms| ms * 60 / 1000).collect()), spoiled: vec![], n: 0, empty: 0, last: Default::default() }
    }

    /// Something flies over the rest here, on the screen.
    fn flies(&mut self, r: super::flicker::Rect) {
        let k = self.times;
        self.pixels.flies(((r.0 - self.part.0 as usize) * k, (r.1 - self.part.1 as usize) * k, r.2 * k, r.3 * k));
    }

    /// The next frame is not for this one: something else is there.
    fn pass(&mut self) {
        self.n += 1;
        self.pixels.skip();
    }

    /// The next frame: these surfaces, at x and y on the screen, over the desktop.
    fn look(&mut self, desk: &Canvas, shown: &[(&Canvas, i32, i32)], asked: usize, finger: bool) {
        let ((px, py, w, h), k) = (self.part, self.times);
        self.empty = if shown.is_empty() { self.empty + 1 } else { 0 };
        if self.empty > 8 {
            self.n += 1;
            return self.pixels.skip();
        }
        let Some(mut c) = Canvas::new(w as u32, h as u32) else { return };
        for (pm, x, y) in [(desk, 0, 0)].iter().chain(shown) {
            c.draw_canvas(x - px, y - py, pm, &PixmapPaint::default(), Transform::identity());
        }
        let Some(p) = c.pixmap_mut() else { return };
        if self.spoil.1.contains(&self.n) {
            super::flicker::broken(p.data_mut(), w, &self.spoil.0);
            self.spoiled.push(self.n);
        }
        (0..asked).for_each(|_| self.pixels.asked());
        if finger {
            self.pixels.finger();
        }
        // (All the checker looks back on is this same frame.)
        if self.last.0 == p.data() {
            self.last.1 += 1;
            if self.last.1 > 8 {
                self.n += 1;
                return self.pixels.skip();
            }
        } else {
            self.last = (p.data().to_vec(), 0);
        }
        let mut big = Vec::with_capacity(w * h * k * k * 4);
        for row in p.data().chunks_exact(w * 4) {
            let wide: Vec<u8> = row.chunks_exact(4).flat_map(|p| std::iter::repeat_n(p, k).flatten()).copied().collect();
            (0..k).for_each(|_| big.extend_from_slice(&wide));
        }
        let had = self.pixels.found.len() + self.pixels.pops.len();
        self.pixels.push(&big, w * k, h * k, &[]);
        if let (true, Ok(dir)) = (self.pixels.found.len() + self.pixels.pops.len() > had, std::env::var("DOTSHELL_FLICKER_SEEN")) {
            self.pixels.strip(&format!("{dir}/{}-{:05}.png", self.name.replace([' ', '\''], "-"), self.n));
        }
        self.n += 1;
    }

    fn done(self, file: &str) {
        let found = &self.pixels.found;
        let mut s = format!("{} at {} times the size: {} frames, {} flashes ({} more were asked for)\n", self.name, self.times, self.n, found.len(), self.pixels.excused);
        if !self.spoiled.is_empty() {
            let missed: Vec<_> = self.spoiled.iter().filter(|n| !found.iter().any(|f| (f.frame..f.frame + f.frames as u64).contains(n))).map(|n| n * 1000 / 60).collect();
            s += &format!("{} frames spoiled ({}), {} found; not at {missed:?} ms\n", self.spoiled.len(), self.spoil.0, self.spoiled.len() - missed.len());
        }
        for f in found.iter().chain(&self.pixels.pops) {
            s += &super::flicker::line(f);
            s.push('\n');
        }
        let _ = std::fs::write(file, &s);
        eprint!("flicker: {s}");
    }
}

/// What there is of them, the lowest first (they share a layer).
fn stacked<'a>(gone: &'a Option<Hung>, panel: &'a Option<Hung>, toasts: &'a Option<Hung>) -> Vec<&'a Hung> {
    let mut v: Vec<&Hung> = gone.iter().chain(panel).chain(toasts).collect();
    v.sort_by_key(|h| h.born);
    v
}

/// The dropdown, the toasts, and what is left there for one of them.
type Desk<'a> = (&'a mut Option<Hung>, &'a mut Option<Hung>, &'a mut Option<Hung>);

/// App::hand_over(Panel).
fn hand_over((panel, toasts, gone): Desk) {
    let left = panel.take();
    if left.as_ref().is_some_and(|p| p.pm.is_some()) || gone.is_none() {
        *gone = left;
    }
    if let Some(t) = toasts {
        t.sent = false;
    }
}

/// App::close_kind(Panel).
fn shut(st: &mut State, (panel, toasts, gone): Desk) {
    st.open = None;
    if crate::toasts::wanted(st) {
        hand_over((panel, toasts, gone));
    } else {
        *gone = None;
    }
    *panel = None;
}

/// App::toggle_panel.
fn toggle(st: &mut State, text: &mut Text, (panel, toasts, gone): Desk, name: &str, x: f32, now: Instant, f: u64, with: (crate::gfx::Backend, u64)) {
    use crate::panels::{make, resolve, settings_page};
    let Some(want) = resolve(name, st) else { return };
    let page = |n: &str| settings_page(n).is_some();
    let was = st.open.clone();
    if was.as_ref().is_some_and(|o| o.panel == want || settings_page(name) == Some("Settings") && page(&o.panel)) {
        return shut(st, (panel, toasts, gone));
    }
    if was.as_ref().is_some_and(|o| page(&o.panel)) && page(&want) && panel.is_some() {
        if let Some(o) = st.open.as_mut() {
            o.panel = want.clone();
        }
        st.page = want;
        return;
    }
    hand_over((panel, toasts, gone));
    let fresh = was.is_none() && !toasts.as_ref().is_some_and(|t| t.seen) && gone.is_none();
    st.open = Some(crate::state::Open { panel: want.clone(), monitor: "DEMO".into(), x, fresh });
    let mut outs = vec![];
    *panel = make(&want, st, fresh).map(|v| Hung::open(v, &mut Cx { st, text, out: &mut outs, now, screen_w: W as f32, screen_h: H as f32 }, f, with));
}

/// The machine's own news, for the script's `set`.
fn news(st: &mut State, what: &str, n: f32, now: Instant) {
    use crate::machine::Profile;
    let k = n as usize;
    match what {
        "writing" => st.bar.cuts = (n >= 0.0).then_some(k as u32),
        "networks" => {
            let more = ["harbour-cafe", "Lanternhouse IoT", "print-5F2A", "bluebird", "Studio 4", "tidepool", "attic", "greenhouse"];
            for (i, name) in more.iter().enumerate() {
                if st.net.networks.len() < k {
                    st.net.networks.push(crate::net::Network { ssid: name.to_string(), signal: 48 - 5 * i as i32, secure: i % 3 != 0, enterprise: false, active: false, known: false });
                }
            }
            st.net.networks.truncate(k);
        }
        "outputs" => {
            let more = ["USB dock", "Living room", "Virtual sink"];
            for name in more {
                if st.sound.sinks.len() < k {
                    st.sound.sinks.push(crate::audio::Device { name: name.into(), label: name.into(), active: false, monitor: None });
                }
            }
            st.sound.sinks.truncate(k);
        }
        "devices" => {
            let more = ["Speaker", "Gamepad", "Trackball", "Watch", "Tablet"];
            for name in more {
                if st.bt.devices.len() < k {
                    st.bt.devices.push(crate::bt::Device { path: name.into(), name: name.into(), connected: false, paired: false, battery: -1.0 });
                }
            }
            st.bt.devices.truncate(k);
        }
        "failed" => {
            let mut left = k;
            for (i, u) in st.machine.units.iter_mut().enumerate() {
                if u.active == "failed" && left == 0 {
                    u.active = "active".into();
                    u.sub = "running".into();
                } else if u.active == "failed" {
                    left -= 1;
                } else if left > 0 && i > 60 {
                    *u = crate::machine::Unit { name: "nix-gc.service".into(), active: "failed".into(), sub: "failed".into() };
                    left -= 1;
                }
            }
        }
        "switching" => st.machine.profile_want = Some(Profile::Performance),
        "misprofile" => {
            st.machine.profile_want = None;
            st.machine.profile_failed = Some((Profile::Performance, now));
        }
        "joined" => {
            let on = st.net.joining.take();
            st.net.networks.iter_mut().filter(|_| on.is_some()).for_each(|n| {
                n.active = Some(&n.ssid) == on.as_ref();
                n.known |= n.active;
            });
        }
        "refused" => st.net.refused = st.net.joining.take().map(|ssid| crate::join::Refused { ssid, at: now, ask: true }),
        // The strengths change places, as they do.
        "signals" => {
            st.net.networks.iter_mut().skip(1).for_each(|n| n.signal = 20 + (n.signal * 7 + 13 * k as i32) % 60);
            st.net.networks.sort_by(|a, b| b.active.cmp(&a.active).then(b.signal.cmp(&a.signal)));
        }
        "scanning" => st.bt.scanning = n > 0.0,
        "battery" => st.bar.battery = n / 100.0,
        "plugged" => st.bar.plugged = n > 0.0,
        "charging" => st.bar.charging = n > 0.0,
        "level" => {
            st.bar.volume = n / 100.0;
            st.sound.volume = n / 100.0;
        }
        _ => eprintln!("tour: no news called {what}"),
    }
}

/// What the services would do with what a view asked, on the demo's state.
fn demo_answer(st: &mut State, o: Out) {
    match o {
        Out::Audio(a) => {
            use crate::audio::Ask::*;
            let s = &mut st.sound;
            match a {
                Step(d) => s.volume = (s.volume + d).clamp(0.0, 1.0),
                SetVolume(v) => s.volume = v,
                ToggleMute => s.muted = !s.muted,
                SetMicVolume(v) => s.mic_volume = v,
                ToggleMicMute => s.mic_muted = !s.mic_muted,
                UseSink(n) => s.sinks.iter_mut().for_each(|d| d.active = d.name == n),
                UseSource(n) => s.sources.iter_mut().for_each(|d| d.active = d.name == n),
                Read => {}
            }
            st.bar.volume = s.volume;
            st.bar.muted = s.muted;
        }
        Out::Net(a) => {
            use crate::net::Ask::*;
            match a {
                ToggleWifi => st.net.wifi_on = !st.net.wifi_on,
                // (`set joined` or `set refused` says how that went.)
                Connect(ssid, Some(_)) => st.net.joining = Some(ssid),
                Connect(ssid, None) => st.net.networks.iter_mut().for_each(|n| {
                    n.active = n.ssid == ssid;
                    n.known |= n.active;
                }),
                ToggleVpn(name) => st.net.vpns.iter_mut().filter(|v| v.name == name).for_each(|v| v.active = !v.active),
                Watch(_) => {}
            }
        }
        Out::Phone(crate::phone::Ask::Open(t)) => st.phone.convo = (!t.is_empty()).then(|| crate::phone::Convo { thread: t, ..crate::phone::demo_convo(st.fixed_now) }),
        Out::Bt(a) => {
            use crate::bt::Ask::*;
            match a {
                TogglePower => st.bt.on = !st.bt.on,
                ToggleScan => st.bt.scanning = !st.bt.scanning,
                Toggle(p) => st.bt.devices.iter_mut().filter(|d| d.path == p).for_each(|d| d.connected = !d.connected),
            }
        }
        Out::Media(crate::media::Ask::Toggle) => {
            st.media.playing = !st.media.playing;
            st.bar.playing = st.media.playing;
        }
        _ => {}
    }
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
