// Pocket: what is on the clipboard as a QR code, for the phone to look at
// (`dotshell msg pocket`, SUPER + CTRL + V). It never leaves the room: no
// network, no other device's app, and the text is in memory only for as
// long as the code is up.
//
// The code is a sheet of the shell's dots that sorts itself: all of them are
// there small, and from the middle outwards the dark ones grow and the others
// go. Its three corners are whole shapes, not dots: those are what a camera
// finds it by. Any key, any click, and it is gone.
use crate::app::{App, Kind};
use crate::gfx::Canvas;
use crate::osd::paint::{stamp, Masks};
use crate::theme::*;
use crate::ui::dots::{led_text, led_text_w, LED_H};
use crate::ui::draw::Rgba;
use crate::ui::{rrect, rrect_border};
use crate::view::{out_cubic, Cx, Key, Out, Pointer, Spec, View};
use qrcodegen::{QrCode, QrCodeEcc, QrSegment, Version};
use smithay_client_toolkit::reexports::calloop::channel;
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::io::Read;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const NAME: &str = "dotshell-pocket";
/// More squares than this to a side, and a phone has to come too close.
const MOST: u8 = 20;
/// No code of that size has more bytes (858, with the least to spare).
const LONG: usize = 900;
/// Squares of nothing round it, which a camera needs.
const QUIET: i32 = 4;
/// Between the sheet and the card's edge; and under it, for the line there.
const PAD: f32 = 12.0;
const FOOT: f32 = LED_H + 20.0;
/// A dot turns in so many ms, the farthest one begins that much later.
const TURN: f32 = 160.0;
const WAVE: f32 = 200.0;
/// Why there is no code stands there for so long.
const READ: f32 = 1600.0;

/// Asked for so many times. What an earlier asking brings, or one from before
/// a lock, comes too late.
static ASKED: AtomicU32 = AtomicU32::new(0);

/// Why there is no code.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Not {
    Text,
    Short,
}

/// As much to spare for a bad look at it as there is room for.
fn code(text: &str) -> Result<QrCode, Not> {
    if text.trim().is_empty() {
        return Err(Not::Text);
    }
    if text.len() > LONG {
        return Err(Not::Short);
    }
    let parts = QrSegment::make_segments(text);
    [QrCodeEcc::Medium, QrCodeEcc::Low].into_iter().find_map(|e| QrCode::encode_segments_advanced(&parts, e, Version::MIN, Version::new(MOST), None, true).ok()).ok_or(Not::Short)
}

/// Where a link leads.
pub fn host(text: &str) -> Option<String> {
    let (_, rest) = text.trim().split_once("://").filter(|(s, _)| matches!(s.to_ascii_lowercase().as_str(), "http" | "https"))?;
    let h = rest.split(['/', '\\', '?', '#', ' ', '\n']).next()?;
    let h = h.rsplit('@').next().filter(|h| !h.is_empty() && h.is_ascii())?;
    let h = h.to_uppercase();
    Some(h.strip_prefix("WWW.").unwrap_or(&h).to_string())
}

/// As much of one as there is room for: whose it is stands at its end.
pub fn cut(host: &str, room: f32) -> String {
    let fits = |s: &String| led_text_w(s) <= room;
    (0..host.len()).map(|n| if n == 0 { host.to_string() } else { format!("..{}", host[n..].trim_start_matches('.')) }).find(fits).unwrap_or_default()
}

/// What it is, in a word: where a link leads, or how much there is.
fn says(text: &str) -> String {
    let text = text.trim();
    if let Some(h) = host(text) {
        return h;
    }
    match text.chars().count() {
        1 => "1 LETTER".into(),
        n => format!("{n} LETTERS"),
    }
}

/// `dotshell msg pocket`: the code comes, or goes.
pub fn toggle(app: &mut App) {
    if app.sheet_is(NAME) {
        return app.close_kind(Kind::Sheet);
    }
    if crate::idle::locked() {
        return;
    }
    let n = ASKED.fetch_add(1, Relaxed) + 1;
    let (tx, rx) = channel::channel::<Option<String>>();
    let _ = app.lp.insert_source(rx, move |ev, _, app: &mut App| {
        if let (channel::Event::Msg(text), true) = (ev, ASKED.load(Relaxed) == n) {
            show(app, text.as_deref().unwrap_or(""));
        }
    });
    // (Whoever has the clipboard may take their time to answer.)
    let _ = std::thread::Builder::new().name("pocket".into()).spawn(move || {
        let _ = tx.send(clipboard());
    });
}

/// The session locks: what was copied may be a password.
pub fn off(app: &mut App) {
    ASKED.fetch_add(1, Relaxed);
    app.close_kind(Kind::Sheet);
}

/// Its text, if it has any as such: the page a picture comes from is none.
fn clipboard() -> Option<String> {
    let types = ask(&["--list-types"])?;
    let plain = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "STRING", "TEXT"].into_iter().find(|t| types.lines().any(|l| l == *t))?;
    ask(&["--no-newline", "--type", plain])
}

/// All of the answer or, of one that is far too long, enough to say so.
fn ask(args: &[&str]) -> Option<String> {
    let mut c = Command::new("timeout").args(["1", "wl-paste"]).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut out = vec![];
    const ENOUGH: usize = LONG * 4;
    let read = c.stdout.take()?.take(ENOUGH as u64).read_to_end(&mut out);
    if out.len() == ENOUGH {
        let _ = c.kill();
    }
    let whole = c.wait().is_ok_and(|s| s.success());
    read.ok()?;
    (whole || out.len() == ENOUGH).then(|| String::from_utf8_lossy(&out).into_owned())
}

/// A network, for a phone to join: its name stands under it.
pub fn wifi(app: &mut App, ssid: &str, pw: &crate::join::Secret) {
    app.close_kind(Kind::Panel);
    if app.sheet_is(NAME) || crate::idle::locked() {
        return;
    }
    let mut v = PocketView::new(&joins(ssid, &pw.0));
    if v.code.is_ok() {
        // (Its letters are capitals only, and plain ones.)
        let name = ssid.to_uppercase();
        v.says = if name.is_ascii() { name } else { "WI-FI".into() };
    }
    app.sheet(Box::new(v));
}

/// What a camera takes for a network.
fn joins(ssid: &str, pw: &str) -> String {
    let plain = |s: &str| s.chars().flat_map(|c| matches!(c, '\\' | ';' | ',' | ':' | '"').then_some('\\').into_iter().chain([c])).collect::<String>();
    format!("WIFI:T:WPA;S:{};P:{};;", plain(ssid), plain(pw))
}

fn show(app: &mut App, text: &str) {
    // (Nor in place of a list that was opened while the clipboard was asked.)
    if crate::idle::locked() || app.shot.is_some() || app.wins.iter().any(|w| matches!(w.kind, Kind::Launcher | Kind::Idle | Kind::Sheet)) {
        return;
    }
    app.sheet(Box::new(PocketView::new(text)));
}

pub struct PocketView {
    code: Result<QrCode, Not>,
    says: String,
    since: Option<Instant>,
    /// A dot of so many quarter pixels, as they are needed.
    masks: Vec<Option<Masks>>,
}

impl PocketView {
    pub fn new(text: &str) -> PocketView {
        let code = code(text);
        let says = match code {
            Ok(_) => says(text),
            Err(Not::Text) => "NO TEXT COPIED".into(),
            Err(Not::Short) => "TOO LONG".into(),
        };
        PocketView { code, says, since: None, masks: vec![] }
    }

    /// Squares to a side, and pixels to a square.
    fn grid(&self) -> Option<(i32, i32)> {
        let n = self.code.as_ref().ok()?.size();
        Some((n, (440 / (n + 2 * QUIET)).clamp(5, 11)))
    }

    fn side(&self) -> f32 {
        self.grid().map_or(0.0, |(n, m)| ((n + 2 * QUIET) * m) as f32)
    }

    /// Dots of any size, each round its middle.
    fn put(&mut self, cv: &mut Canvas, dots: &[(f32, f32, f32, Rgba)]) {
        match cv {
            Canvas::Cpu(pm) => {
                for &(x, y, r, c) in dots {
                    let q = (r * 4.0).round() as usize;
                    if self.masks.len() <= q {
                        self.masks.resize_with(q + 1, || None);
                    }
                    stamp(pm, self.masks[q].get_or_insert_with(|| Masks::new(q as u16)), x, y, c);
                }
            }
            #[cfg(feature = "gpu")]
            Canvas::Gpu(l) => l.push(crate::gfx::list::Cmd::Disks(dots.to_vec().into())),
        }
    }
}

/// Whether that square is of one of the three corners.
fn corner(x: i32, y: i32, n: i32) -> bool {
    (y < 7 && (x < 7 || x >= n - 7)) || (y >= n - 7 && x < 7)
}

impl View for PocketView {
    fn spec(&self) -> Spec {
        Spec { layer: Layer::Overlay, anchor: Anchor::empty(), exclusive: -1, keyboard: KeyboardInteractivity::Exclusive, namespace: NAME, margin: (0, 0, 0, 0) }
    }

    fn size(&mut self, _: &mut Cx) -> (u32, u32) {
        let side = self.side();
        if side == 0.0 {
            return ((led_text_w(&self.says) + 40.0) as u32, (LED_H + 36.0) as u32);
        }
        ((side + 2.0 * PAD) as u32, (side + PAD + FOOT) as u32)
    }

    fn draw(&mut self, cx: &mut Cx, pm: &mut Canvas) {
        let ms = cx.now.saturating_duration_since(*self.since.get_or_insert(cx.now)).as_secs_f32() * 1000.0;
        let (w, h) = (pm.width() as f32, pm.height() as f32);
        rrect(pm, 0.0, 0.0, w, h, 16.0, CRUST);
        rrect_border(pm, 0.0, 0.0, w, h, 16.0, TEXT.a(0.1));
        let line = cut(&self.says, w - 2.0 * PAD);
        let foot = if self.code.is_ok() { FOOT } else { h };
        led_text(pm, ((w - led_text_w(&line)) / 2.0).round(), (h - foot + (foot - LED_H) / 2.0).round(), &line, if self.code.is_ok() { SUBTEXT0 } else { RED }, 0.0, 0);
        let Some((n, m)) = self.grid() else {
            // (Nothing to wait for.)
            return cx.out.push(if ms < READ { Out::Wake((READ - ms) as u64 + 10) } else { Out::Close });
        };
        let (side, px) = (self.side(), m as f32);
        rrect(pm, PAD, PAD, side, side, 8.0, TEXT);
        let from = PAD + (QUIET * m) as f32;
        let mid = n as f32 / 2.0;
        let mut dots = Vec::with_capacity((n * n) as usize);
        let Ok(code) = &self.code else { return };
        for (y, x) in (0..n).flat_map(|y| (0..n).map(move |x| (y, x))).filter(|(y, x)| !corner(*x, *y, n)) {
            let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
            let far = (cx - mid).hypot(cy - mid) / (mid * std::f32::consts::SQRT_2);
            let t = out_cubic(((ms - far * WAVE) / TURN).clamp(0.0, 1.0));
            // (A whole one is a little less than its square: dots, not blots.)
            let r = px * (0.17 + (if code.get_module(x, y) { 0.48 } else { 0.0 } - 0.17) * t);
            if r >= 0.25 {
                dots.push((from + cx * px, from + cy * px, r, CRUST));
            }
        }
        self.put(pm, &dots);
        for (x, y) in [(0, 0), (n - 7, 0), (0, n - 7)] {
            let (x, y) = (from + (x * m) as f32, from + (y * m) as f32);
            rrect(pm, x, y, 7.0 * px, 7.0 * px, 2.0 * px, CRUST);
            rrect(pm, x + px, y + px, 5.0 * px, 5.0 * px, 1.25 * px, TEXT);
            rrect(pm, x + 2.0 * px, y + 2.0 * px, 3.0 * px, 3.0 * px, px, CRUST);
        }
    }

    fn pointer(&mut self, cx: &mut Cx, ev: &Pointer) {
        if let Pointer::Press { .. } = ev {
            cx.out.push(Out::Close);
        }
    }

    fn key(&mut self, cx: &mut Cx, k: &Key) {
        // (Ctrl, Shift, Alt, Super and Caps Lock alone: the first of the keys
        // that put it away by Hyprland's hand.)
        if !matches!(k.code, 29 | 42 | 54 | 56 | 58 | 97 | 100 | 125 | 126) {
            cx.out.push(Out::Close);
        }
    }

    /// (Ctrl+V comes as this.)
    fn paste(&mut self, cx: &mut Cx, _: &str) {
        cx.out.push(Out::Close);
    }

    /// (And one more frame, with all of them whole.)
    fn animating(&self, now: Instant) -> bool {
        self.code.is_ok() && self.since.is_some_and(|s| now.saturating_duration_since(s) < Duration::from_millis((TURN + WAVE) as u64 + 34))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::State;
    use crate::ui::text::Text;

    /// The sheet as it stands, `ms` after it came.
    fn sheet(text: &str, ms: u64) -> tiny_skia::Pixmap {
        let (mut st, mut tx, mut out) = (State::default(), Text::default(), vec![]);
        let now = Instant::now();
        let mut v = PocketView::new(text);
        let mut cx = Cx { st: &mut st, text: &mut tx, out: &mut out, now, screen_w: 1920.0, screen_h: 1080.0 };
        let (w, h) = v.size(&mut cx);
        v.since = now.checked_sub(Duration::from_millis(ms));
        let mut pm = Canvas::Cpu(tiny_skia::Pixmap::new(w, h).unwrap());
        v.draw(&mut cx, &mut pm);
        pm.pixmap().unwrap().clone()
    }

    /// The shell's own reader reads it, dots and all.
    fn read(pm: &tiny_skia::Pixmap) -> Vec<String> {
        let grey: Vec<u8> = pm.pixels().iter().map(|p| ((p.red() as u32 + p.green() as u32 + p.blue() as u32) / 3) as u8).collect();
        crate::words::code::find(&grey, (pm.width() as usize, pm.height() as usize)).into_iter().map(|c| c.1).collect()
    }

    #[test]
    fn what_was_copied_can_be_read_from_the_dots() {
        for text in ["x", "https://example.org/cat?n=7", "WIFI:T:WPA;S:Cat Cafe;P:meow meow 9;;", "Grüße, 猫 🐈\nzweite Zeile", &"long ".repeat(60), &"y".repeat(850)] {
            assert_eq!(read(&sheet(text, 5000)), [text], "{} bytes", text.len());
        }
        // And nothing before it has sorted itself.
        assert!(read(&sheet("https://example.org/cat?n=7", 0)).is_empty());
    }

    #[test]
    fn a_network_is_written_as_cameras_read_it() {
        assert_eq!(joins("Cat Cafe", "meow meow 9"), "WIFI:T:WPA;S:Cat Cafe;P:meow meow 9;;");
        assert_eq!(joins("a;b", r#"c:\d,"e"#), r#"WIFI:T:WPA;S:a\;b;P:c\:\\d\,\"e;;"#);
    }

    #[test]
    fn no_text_or_too_much_of_it_says_so() {
        assert!(matches!(code(" \n"), Err(Not::Text)));
        assert!(matches!(code(&"é".repeat(440)), Err(Not::Short)));
        assert!(matches!(code(&"y".repeat(5000)), Err(Not::Short)));
        assert!(code(&"y".repeat(858)).is_ok());
        assert_eq!(PocketView::new("").says, "NO TEXT COPIED");
        // The largest still fits a small screen.
        assert!(PocketView::new(&"y".repeat(858)).side() < 560.0);
    }

    #[test]
    fn its_line_says_where_or_how_much() {
        assert_eq!(says("HTTPS://WWW.example.org/a?b=c"), "EXAMPLE.ORG");
        assert_eq!(says("http://me:secret@example.org:80#x"), "EXAMPLE.ORG:80");
        assert_eq!(says("https://"), "8 LETTERS");
        assert_eq!(says(" a "), "1 LETTER");
        assert_eq!(says("hunter2"), "7 LETTERS");
        // What is cut off is never its end.
        assert_eq!(host("https://example.org\\@evil.test/").as_deref(), Some("EXAMPLE.ORG"));
        let room = led_text_w("..COUNTS.EXAMPLE.ORG");
        assert_eq!(cut("ACCOUNTS.EXAMPLE.ORG", 1000.0), "ACCOUNTS.EXAMPLE.ORG");
        assert_eq!(cut("AACCOUNTS.EXAMPLE.ORG", room), "..COUNTS.EXAMPLE.ORG");
    }
}
