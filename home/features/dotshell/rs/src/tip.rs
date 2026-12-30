// A little note under the bar: a balloon with a neck up to what it is about.
// The cup uses it for caffeinate's quips, on hover and as a parting line.
use crate::theme::*;
use crate::ui::anim::{hypr, t};
use crate::ui::text::Style;
use crate::ui::{rrect, rrect_border};
use crate::view::{Cx, Spec, View};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use crate::app::App;
use smithay_client_toolkit::reexports::calloop::timer::{TimeoutAction, Timer};
use std::time::{Duration, Instant};
use crate::gfx::Canvas;
use tiny_skia::{PathBuilder, PixmapPaint, Transform};

/// The quips caffeinate (pkgs/caffeinate) says goodbye with.
const QUIPS: &[&str] = &[
    "cmon just one more cup",
    "did you know Java was named after coffee? the island, technically. the mug is still valid documentation.",
    "decaf is just brown water with a pr team",
    "espresso yourself. the type checker won't.",
    "you can sleep when hypridle says so. it just didn't.",
    "a second cup isn't a cup. it's a personality",
    "this session is 12% code and 88% beans",
    "coffee: because 'I'll sleep later' is a valid architecture",
    "one more sip. then we refactor. then another sip.",
    "latte to the party, but at least we're awake",
    "error 418: I'm a teapot. close, but this is a mug",
    "grind now, crash later. that's the sprint plan",
    "your sleep debt bounced. insufficient funds",
    "caffeine doesn't give you energy. it just hides the tired. shh.",
    "we named a language Java and a bug a moth. we should not be in charge of naming.",
    "\"just a quick cup\" — the original estimated-time-of-arrival lie",
    "americano is espresso that studied abroad and came back boring. still counts.",
    "if it compiles, coffee. if it doesn't, also coffee. this is called a default.",
    "going back to sleep is so last timeout",
    "the mug is empty. the kernel is not. tragic.",
];

/// A different one each time (near enough).
pub fn quip() -> String {
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos() as usize ^ d.as_secs() as usize);
    QUIPS[n % QUIPS.len()].to_string()
}

fn middle(app: &App) -> f32 {
    let name = &app.st.bar.focused;
    app.wins.iter().find(|w| w.monitor == *name).map_or(1920.0, |w| w.screen_w) / 2.0
}

/// How long that takes to be read, in ms: a word or two at a glance.
pub fn to_read(text: &str) -> u64 {
    (700 + 45 * text.chars().count() as u64).clamp(1600, 5000)
}

/// The last things that were said, newest first: a word that is gone in two
/// seconds is easily missed. In memory only.
#[derive(Default)]
pub struct Said(Vec<(Instant, String, String)>);

impl Said {
    const MOST: usize = 5;
    /// Longer than this and it would be two lines.
    const LONG: usize = 48;

    fn add(&mut self, now: Instant, time: String, text: &str) {
        let one: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if one.is_empty() {
            return;
        }
        let one = if one.chars().count() > Self::LONG { one.chars().take(Self::LONG - 1).collect::<String>().trim_end().to_string() + "…" } else { one };
        // (As the bar's clock has it: 9:05.)
        let time = time.strip_prefix('0').map(String::from).unwrap_or(time);
        // (Said again: that is the one to know of.)
        self.0.retain(|s| s.2 != one);
        self.0.insert(0, (now, time, one));
        self.0.truncate(Self::MOST);
    }

    /// A line each with its time, of those no older than this.
    pub fn list(&self, now: Instant, old: Duration) -> Option<String> {
        let of: Vec<String> = self.0.iter().filter(|s| now.saturating_duration_since(s.0) < old).map(|(_, time, s)| format!("{time}   {s}")).collect();
        (!of.is_empty()).then(|| of.join("\n"))
    }
}

/// For this long the clock has them when it is pointed at.
pub const LATELY: Duration = Duration::from_secs(600);

/// `dotshell msg recent`: the same by a key or from the launcher, of the last
/// few hours.
pub fn recent(app: &mut App) {
    let list = app.st.said.list(Instant::now(), Duration::from_secs(6 * 3600)).unwrap_or_else(|| "Nothing has happened yet".into());
    tell(app, &list);
}

/// Under the bar's middle, for a moment: what was just done, where nothing
/// else shows it; and it can be read again (Said).
pub fn say(app: &mut App, text: &str) {
    app.st.said.add(Instant::now(), crate::sources::clock().0, text);
    tell(app, text);
}

/// The same for what is over as soon as it is seen: where a song is, or what
/// was said before. (Not under the lock, where some of the keys work too.)
pub fn tell(app: &mut App, text: &str) {
    if !crate::idle::locked() {
        app.st.opening = None;
        app.st.hinted = false;
        let x = middle(app);
        let monitor = app.st.bar.focused.clone();
        app.note(monitor, text.into(), x, Some(to_read(text)));
    }
}

/// The keys mean something else for now (hyprland.lua's service mode): what
/// they do is there until they mean what they did.
pub fn mode(app: &mut App, keys: Option<String>) {
    app.st.mode = keys.filter(|k| !k.is_empty());
    remind(app);
}

/// They do now, or no longer. (What they do is told by another way, and may
/// come before this or only after it is over again.)
pub fn submap(app: &mut App, on: bool) {
    let had = std::mem::replace(&mut app.st.submap, on);
    if on {
        remind(app);
    } else if had && app.st.mode.take().is_some() && std::mem::take(&mut app.st.hinted) {
        app.untip();
    }
}

pub fn remind(app: &mut App) {
    if let Some(keys) = app.st.mode.clone().filter(|_| app.st.submap && !crate::idle::locked()) {
        let (x, monitor) = (middle(app), app.st.bar.focused.clone());
        app.note(monitor, keys, x, Some(600_000));
        app.st.hinted = true;
    }
}

/// An application that takes longer than this to show something is said to be
/// on its way; for so long at the most (it may have no window at all).
const SLOW: Duration = Duration::from_millis(500);
const MOST: u64 = 8000;

#[derive(Clone, Debug, PartialEq)]
pub struct Opening {
    name: String,
    said: bool,
    /// Where one was: there is where the focus goes back to first.
    from: String,
}

pub fn opening(app: &mut App, name: String) {
    // (Another one is no longer waited for, so nothing would take its note away.)
    if app.st.opening.take().is_some_and(|o| o.said) {
        app.untip();
    }
    // (A window that comes from now on may be its own.)
    app.st.came = None;
    let it = Opening { name, said: false, from: app.st.front.clone() };
    app.st.opening = Some(it.clone());
    let _ = app.lp.insert_source(Timer::from_duration(SLOW), move |_, _, app: &mut App| {
        if app.st.opening.as_ref() == Some(&it) && !crate::idle::locked() {
            let x = middle(app);
            let monitor = app.st.bar.focused.clone();
            app.note(monitor, format!("Opening {}", it.name), x, Some(MOST));
            app.st.opening = Some(Opening { said: true, ..it.clone() });
            app.st.hinted = false;
        }
        TimeoutAction::Drop
    });
}

/// What was to be opened ended at once, and not well. (If a window came all
/// the same, some of them end like that.)
pub fn unopened(app: &mut App, name: &str) {
    if app.st.came.is_none_or(|t| t.elapsed() > Duration::from_secs(5)) {
        say(app, &format!("{name} did not open"));
    }
}

/// How a command typed in the launcher ended, if that took a while: under the
/// bar, or (longer than anyone looks there) as a notification. Not one that
/// was stopped by hand, nor one with a window: that is seen to be gone.
pub fn ended(app: &mut App, code: &str, secs: &str, name: &str) {
    let (Ok(code), Ok(secs)) = (code.parse::<i32>(), secs.parse::<u64>()) else { return };
    let ages: Vec<u64> = app.st.windows.iter().map(|t| t.elapsed().as_secs()).collect();
    let Some(what) = outcome(code, secs, name, &ages) else { return };
    if secs < 20 {
        return say(app, &what);
    }
    let took = crate::timer::spoken(secs as i64);
    let note = ["notify-send", "-a", "Commands", "--", &what, &if code == 0 { format!("It took {took}") } else { format!("After {took}") }].map(String::from);
    app.handle(vec![crate::view::Out::Spawn(note.into())], None);
}

/// In words, if there is something to say. `windows`: how long ago each came.
fn outcome(code: i32, secs: u64, name: &str, windows: &[u64]) -> Option<String> {
    let own = windows.iter().any(|ago| *ago <= secs && secs - ago <= 5);
    match code {
        _ if own => None,
        129 | 130 | 137 | 143 => None,
        0 => Some(format!("{name} is done")),
        _ => Some(format!("{name} did not work")),
    }
}

/// A window came, or another was gone to: one it had already.
pub fn event(app: &mut App, ev: &str, arg: &str) {
    if ev == "openwindow" {
        app.st.came = Some(Instant::now());
        app.st.windows.truncate(31);
        app.st.windows.push_front(Instant::now());
    }
    let other = ev == "openwindow" || !arg.is_empty() && app.st.opening.as_ref().is_some_and(|o| o.from != arg);
    if ev == "activewindowv2" && !arg.is_empty() {
        app.st.front = arg.into();
    }
    if other && app.st.opening.take().is_some_and(|o| o.said) {
        app.untip();
    }
}

const NECK: f32 = 8.0;
const MAX_W: f32 = 380.0;
const LINES: usize = 3;
/// The surface has room for the longest note, so that the words can change
/// (every step of a song that is wound on) without it changing size.
const ROOM: (f32, f32) = (MAX_W + 24.0, NECK + 116.0);

/// A list has all of its lines.
fn lines(text: &str) -> usize {
    LINES.max(text.lines().count())
}

pub struct TipView {
    text: String,
    /// The point the neck reaches up to, in screen x.
    point: f32,
    /// The surface's left edge, and the balloon's own on the screen.
    x: f32,
    left: f32,
    w: f32,
    h: f32,
    since: Option<Instant>,
    /// Other words since then, and how large it was for the ones before.
    changed: Option<(Instant, f32, f32)>,
    /// When it has faded out, if it does that itself (the film's; the shell's
    /// surfaces are faded by the compositor).
    until: Option<Instant>,
}

impl TipView {
    pub fn new(text: String, point: f32, until: Option<Instant>) -> TipView {
        TipView { text, point, x: 0.0, left: 0.0, w: 120.0, h: 32.0, since: None, changed: None, until }
    }

    /// 1 when the balloon has the size of what it says now.
    fn grown(&self, now: Instant) -> f32 {
        self.changed.map_or(1.0, |(at, ..)| hypr(t(at, now, 180)))
    }

    /// How much of it is there: the last 250 ms fade away.
    fn there(&self, now: Instant) -> f32 {
        let left = self.until.map_or(1.0, |u| u.saturating_duration_since(now).as_secs_f32() * 4.0);
        self.since.map_or(0.0, |s| t(s, now, 100)).min(left).clamp(0.0, 1.0)
    }
}

impl View for TipView {
    fn spec(&self) -> Spec {
        Spec {
            // (Over a dropdown, as ever.)
            layer: Layer::Overlay,
            anchor: Anchor::TOP | Anchor::LEFT,
            exclusive: 0,
            keyboard: KeyboardInteractivity::None,
            namespace: "dotshell-tip",
            margin: (2, 0, 0, self.x as i32),
        }
    }

    fn size(&mut self, cx: &mut Cx) -> (u32, u32) {
        let st = Style::new(12.0, TEXT).lines(lines(&self.text));
        let (tw, th) = cx.text.measure(&self.text, st, Some(MAX_W));
        let k = self.grown(cx.now);
        let (w0, h0) = self.changed.map_or((0.0, 0.0), |c| (c.1, c.2));
        let on = |a: f32, b: f32| if k < 1.0 { a + (b - a) * k } else { b };
        self.w = on(w0, (tw + 24.0).ceil());
        self.h = on(h0, (th + 16.0).ceil());
        let within = |w: f32| (self.point - w / 2.0).clamp(8.0, (cx.screen_w - w - 8.0).max(8.0)).round();
        self.left = within(self.w);
        self.x = (self.point - ROOM.0 / 2.0).clamp(0.0, (cx.screen_w - ROOM.0).max(0.0)).round();
        (ROOM.0 as u32, ROOM.1 as u32)
    }

    fn draw(&mut self, cx: &mut Cx, pm: &mut Canvas) {
        let now = cx.now;
        let since = *self.since.get_or_insert(now);
        let opacity = self.there(now);
        let drop = -6.0 * (1.0 - hypr(t(since, now, 220)));
        let Some(mut layer) = Canvas::new(pm.width(), pm.height()) else { return };
        let (w, h) = (self.w, self.h);
        let x = self.left - self.x;
        rrect(&mut layer, x, NECK, w, h, 10.0, BASE.a(0.96));
        rrect_border(&mut layer, x, NECK, w, h, 10.0, TEXT.a(0.14));
        // The neck, up to the cup.
        let tip = (self.point - self.x).clamp(x + 16.0, x + w - 16.0);
        let mut pb = PathBuilder::new();
        pb.move_to(tip - 9.0, NECK + 1.0);
        pb.cubic_to(tip - 4.0, NECK + 1.0, tip - 2.0, 0.5, tip, 0.5);
        pb.cubic_to(tip + 2.0, 0.5, tip + 4.0, NECK + 1.0, tip + 9.0, NECK + 1.0);
        let open = pb.clone().finish();
        pb.close();
        if let Some(p) = pb.finish() {
            layer.fill_path(&p, BASE.a(0.96));
        }
        if let Some(p) = open {
            layer.stroke_path(&p, TEXT.a(0.14), 1.0);
        }
        // (Words that need more room come as it is made.)
        let k = self.grown(now);
        cx.text.draw(&mut layer, x + 12.0, NECK + 8.0, &self.text, Style::new(12.0, TEXT.a(k)).lines(lines(&self.text)), Some(MAX_W));
        let pp = PixmapPaint { opacity, ..Default::default() };
        pm.draw_canvas(0, drop.round() as i32, &layer, &pp, Transform::identity());
    }

    fn input(&self) -> Option<Vec<(i32, i32, i32, i32)>> {
        // Never in the way of the pointer.
        Some(vec![])
    }

    fn animating(&self, now: Instant) -> bool {
        self.since.map_or(false, |s| t(s, now, 220) < 1.0) || self.until.map_or(false, |u| u > now) || self.grown(now) < 1.0
    }

    fn reword(&mut self, cx: &mut Cx, text: &str, point: f32) -> bool {
        // (One about something else makes way.)
        if (self.point - point).abs() > 1.0 {
            return false;
        }
        if self.text != text {
            let was = (self.w, self.h);
            self.text = text.into();
            self.changed = None;
            self.size(cx);
            if (self.w, self.h) != was && self.since.is_some() {
                self.changed = Some((cx.now, was.0, was.1));
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_that_took_a_while_says_how_it_ended() {
        assert_eq!(outcome(0, 90, "make", &[2, 200]).as_deref(), Some("make is done"));
        assert_eq!(outcome(2, 90, "make", &[]).as_deref(), Some("make did not work"));
        // Its own window came as it began; it was stopped.
        assert_eq!((outcome(1, 90, "mpv", &[88]), outcome(143, 90, "make", &[])), (None, None));
    }

    #[test]
    fn what_was_said_can_be_read_again() {
        let (mut s, now) = (Said::default(), Instant::now());
        let at = |m: u64| now + Duration::from_secs(60 * m);
        assert_eq!(s.list(now, LATELY), None);
        for (m, what) in [(0, "Copied"), (1, "Printing"), (2, ""), (12, "Copied"), (13, "make  did not\nwork"), (13, &"long ".repeat(30))] {
            s.add(at(m), format!("1:{m:02}"), what);
        }
        let list = s.list(at(13), LATELY).unwrap();
        assert_eq!(list.lines().skip(1).collect::<Vec<_>>(), ["1:13   make did not work", "1:12   Copied"]);
        assert!(list.lines().next().unwrap().ends_with('…'));
        assert_eq!(s.list(at(13), LATELY * 9).unwrap().lines().count(), 4);
        (0..9).for_each(|i| s.add(at(14), "1:14".into(), &format!("{i}")));
        assert_eq!(s.list(at(14), LATELY).unwrap().lines().count(), Said::MOST);
        // All of them fit on the surface there is.
        let mut text = crate::ui::text::Text::default();
        let (w, h) = text.measure(&vec!["12:58   ".to_string() + &"w".repeat(Said::LONG); Said::MOST].join("\n"), Style::new(12.0, TEXT).lines(Said::MOST), None);
        eprintln!("{w} x {h}");
        assert!(h + 16.0 <= ROOM.1 - NECK);
    }

    #[test]
    fn there_is_time_to_read_it() {
        assert_eq!((to_read("Copied"), to_read(&"a".repeat(44)), to_read(&"a".repeat(400))), (1600, 2680, 5000));
    }

    #[test]
    fn new_words_come_without_a_blink() {
        let mut st = crate::state::State::default();
        let mut text = crate::ui::text::Text::default();
        let start = Instant::now();
        let mut v = TipView::new("0:10 of 3:20".into(), 960.0, None);
        let mut seen = vec![];
        for f in 0..150u64 {
            let now = start + Duration::from_millis(f * 16);
            let mut cx = Cx { st: &mut st, text: &mut text, out: &mut vec![], now, screen_w: 1920.0, screen_h: 1080.0 };
            // Held down: five more seconds every now and then, and at the end
            // something much longer.
            if f % 20 == 19 && f < 100 {
                assert!(v.reword(&mut cx, &format!("0:{} of 3:20", 10 + f / 4), 960.0));
            }
            if f == 110 {
                assert!(v.reword(&mut cx, "Something  ·  Somebody with a name", 960.0));
                assert!(!v.reword(&mut cx, "about something else", 300.0));
            }
            let (w, h) = v.size(&mut cx);
            assert_eq!((w, h), (ROOM.0 as u32, ROOM.1 as u32), "never another surface");
            let mut pm = Canvas::new(w, h).unwrap();
            v.draw(&mut cx, &mut pm);
            seen.push((v.there(now), v.w));
            if (14..110).contains(&f) || f > 121 {
                assert!(!v.animating(now), "nothing to draw in frame {f}");
            }
        }
        assert!(seen[7..].iter().all(|s| s.0 == 1.0), "it stays while it is held");
        assert!(seen.iter().any(|s| s.1 > seen[0].1 + 1.0 && s.1 < seen[149].1 - 1.0), "it grows");
        assert!(seen.windows(2).all(|p| p[1].1 >= p[0].1), "and never goes back");
    }
}
