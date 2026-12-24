// Notification cards, as the panel and the toasts both show them: how one is
// laid out and drawn, and a Deck of them that arrives, leaves, stacks, opens
// and makes room (ui/flow.rs) and turns the pointer and the keys into what is
// asked (Act). What a card asks for happens the moment it is asked; the card
// that then slides away is only a picture of it, so closing the panel
// half-way loses nothing and says nothing twice.
use crate::art;
use crate::gfx::Canvas;
use crate::notify::Notif;
use crate::panels::kit::{self, FG, GLASS, HOVER_MS, MUT, PANEL_R, ROW_R};
use crate::theme::*;
use crate::ui::dots::{icon_sized, icon_sized_size};
use crate::ui::draw::Rgba;
use crate::ui::flow::{Curve, Enter, Flow, Glide, Leave, Want, FOLD, FOLD_ALL, GAP, RESIZE, TUCK};
use crate::ui::text::{Style, Text};
use crate::ui::{rrect, rrect_border, Hit};
use crate::view::{keys, Key as Press, Pointer, BTN_LEFT, BTN_MIDDLE};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};
use tiny_skia::{PixmapPaint, Transform};

/// Above the first line and under the last.
const PAD: f32 = 11.0;
/// Where the words start, and what they leave on the right for the X and
/// the chevron.
const SIDE: f32 = 48.0;
const TAIL: f32 = 34.0;
/// The icon's middle.
const ICON: f32 = 27.0;
const APP_H: f32 = 17.0;
const SUMMARY_H: f32 = 19.0;
const BODY_H: f32 = 18.0;
const PILL_H: f32 = 28.0;
/// A body shows this much of itself, and this much once open.
const SHORT: usize = 3;
const LONG: usize = 24;
/// What the edges behind a closed stack show of themselves.
const EDGES: f32 = 9.0;
/// Between the cards of an open stack.
const TIGHT: f32 = 4.0;

/// Notifications as they are held, sorted into what the panel shows: what is
/// critical, or a question waiting for its answer, each on its own at the
/// top; then the rest by app, the app heard from last first and each app's
/// newest first. (`list` is newest first, but for critical ones.)
pub fn stacks(list: Vec<&Notif>) -> Vec<Vec<&Notif>> {
    let (loose, rest): (Vec<_>, Vec<_>) = list.into_iter().partition(|n| n.critical || n.id >= crate::notifs::DIALOG);
    let mut out: Vec<Vec<&Notif>> = vec![];
    for n in rest {
        match out.iter_mut().find(|s| s[0].app == n.app) {
            Some(s) => s.push(n),
            None => out.push(vec![n]),
        }
    }
    loose.into_iter().map(|n| vec![n]).chain(out).collect()
}

/// What a card is known by: an app that restates one thing (a tag) keeps
/// one card.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Key {
    Id(u32),
    Tag(String, String),
    /// "All caught up", where the cards would be.
    Empty,
}

pub fn key(n: &Notif) -> Key {
    n.tag.as_ref().map_or(Key::Id(n.id), |t| Key::Tag(n.app.clone(), t.clone()))
}

/// One notification to show.
#[derive(Clone, PartialEq)]
pub struct Card {
    pub n: Notif,
    pub age: String,
    /// Not seen before the panel opened.
    pub fresh: bool,
}

/// A card as it is to be drawn: the notification, and the stack it tops.
#[derive(Clone, PartialEq)]
pub struct Face {
    pub c: Card,
    /// How many it stands for; 1 for a card of its own (and one in an open stack).
    stack: usize,
    /// The stack it tops is open.
    open: bool,
    /// One of an open stack, under its top card.
    inner: bool,
    /// What dismissing it takes along: itself, or all of a closed stack.
    ids: Vec<u32>,
    /// Its body is longer than it shows folded.
    cut: bool,
}

impl Face {
    /// It has the same to say, whoever it is and however old.
    fn same(&self, o: &Face) -> bool {
        let (a, b) = (&self.c.n, &o.c.n);
        (&a.app, &a.summary, &a.body, a.critical) == (&b.app, &b.summary, &b.body, b.critical) && a.buttons().map(|b| &b.1).eq(b.buttons().map(|b| &b.1))
    }
}

/// What can be pressed on a card.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Part {
    Card,
    Button(usize),
    Close,
    /// The chevron of a body that is cut off.
    More,
    /// A stack's dots and chevron.
    Stack,
}

/// "card:3", "act:3:1", "dismiss:3"... to the card and what of it.
pub fn part(hit: &str) -> Option<(u32, Part)> {
    let (what, rest) = hit.split_once(':')?;
    let (id, b) = rest.split_once(':').map_or((rest, None), |(i, b)| (i, b.parse().ok()));
    let p = match what {
        "card" => Part::Card,
        "act" => Part::Button(b?),
        "dismiss" => Part::Close,
        "more" => Part::More,
        "stack" => Part::Stack,
        _ => return None,
    };
    Some((id.parse().ok()?, p))
}

/// What someone wants of the notifications.
#[derive(Clone, PartialEq, Debug)]
pub enum Act {
    /// What a click on the card means to its sender.
    Default(u32),
    /// A button: its action, and what it said.
    Button(u32, (String, String)),
    Dismiss(Vec<u32>),
    /// The list under the pointer goes this far down.
    Scroll(f32),
}

/// Does it; true if there was anything but scrolling to do.
pub fn carry_out(nf: &mut crate::notifs::Notifs, acts: &[Act]) -> bool {
    for a in acts {
        match a {
            Act::Default(id) => nf.press(*id, "default", None),
            Act::Button(id, b) => nf.press(*id, &b.0, Some(&b.1)),
            Act::Dismiss(ids) => ids.iter().for_each(|id| nf.dismiss(*id)),
            Act::Scroll(_) => {}
        }
    }
    acts.iter().any(|a| !matches!(a, Act::Scroll(_)))
}

fn does(n: &Notif) -> bool {
    n.actions.iter().any(|a| a.0 == "default")
}

fn body_style(lines: usize) -> Style {
    Style::new(14.0, MUT).phase(false).lines(lines).line(BODY_H)
}

/// Where a card's pieces go at a width.
struct Layout {
    h: f32,
    summary: Option<f32>,
    /// The body's top, and how tall it is.
    body: Option<(f32, f32)>,
    /// (x, y, w) of each button; y from the card's bottom up.
    pills: Vec<(f32, f32, f32)>,
}

fn layout(text: &mut Text, n: &Notif, w: f32, lines: usize) -> Layout {
    let bw = w - SIDE - TAIL;
    let mut y = PAD + APP_H;
    let mut summary = None;
    if !n.summary.is_empty() {
        y += 2.0;
        summary = Some(y);
        y += SUMMARY_H;
    }
    let mut body = None;
    if !n.body.is_empty() {
        y += 3.0;
        let h = text.measure(&n.body, body_style(lines), Some(bw)).1.max(BODY_H);
        body = Some((y, h));
        y += h;
    }
    let mut pills = vec![];
    if n.buttons().next().is_some() {
        // Left to right, wrapping, 8 apart.
        y += 9.0;
        let (mut px, mut py) = (0.0, y);
        for (_, l) in n.buttons() {
            let (lw, _) = text.measure(l, Style::new(14.0, FG).phase(false), None);
            let pw = (lw + 24.0).min(bw);
            if px > 0.0 && px + pw > bw {
                px = 0.0;
                py += PILL_H + 8.0;
            }
            pills.push((SIDE + px, py, pw));
            px += pw + 8.0;
        }
        y = py + PILL_H;
    }
    // (Whole pixels: see Want.)
    let h = (y + PAD).ceil();
    pills.iter_mut().for_each(|p| p.1 = h - p.1);
    Layout { h, summary, body, pills }
}

/// A body, cut to so many lines. (The last one is laid out by itself, and no
/// other as the last there may be: cosmic-text begins that one with the space
/// it broke at.)
fn words(text: &mut Text, pm: &mut Canvas, x: f32, y: f32, s: &str, lines: usize, w: f32) {
    let last = if text.line_start(s, body_style(LONG + 1), Some(w), lines).is_some() { text.line_start(s, body_style(LONG + 1), Some(w), lines - 1) } else { None };
    let Some(at) = last.filter(|at| s.is_char_boundary(*at)) else {
        text.draw(pm, x, y, s, body_style(LONG + 1), Some(w));
        return;
    };
    text.draw(pm, x, y, s[..at].trim_end(), body_style(LONG + 1), Some(w));
    // (There is more: it says so even if a line break is what ends it.)
    let end = s[at..].split('\n').next().unwrap_or("").trim();
    let whole = text.measure(end, body_style(1), None).0 <= w - 12.0;
    let end = if whole { format!("{end} …") } else { end.to_string() };
    text.draw(pm, x, y + (lines - 1) as f32 * BODY_H, &end, body_style(1), Some(w));
}

fn cut(text: &mut Text, n: &Notif, w: f32) -> bool {
    let mut h = |lines| text.measure(&n.body, body_style(lines), Some(w - SIDE - TAIL)).1;
    !n.body.is_empty() && h(SHORT + 1) > h(SHORT)
}

/// How one card is to be drawn just now.
#[derive(PartialEq)]
struct Look {
    /// Its height at this moment (it may be opening or folding).
    tall: f32,
    /// The body's lines, and whether its chevron points up.
    lines: usize,
    long: bool,
    /// How far the hover has come on (0-1).
    hot: f32,
    /// How much of the edges behind it shows.
    edge: f32,
    /// It has just come to say something else: what it says is laid out for
    /// the height it will have, and cut off at the one it has. (Else a body
    /// makes do with the room above the buttons.)
    turned: bool,
    /// A toast: its own glass, no fill of a row, its X only under the pointer.
    loose: bool,
    /// Where the keyboard is on it.
    focus: Option<Part>,
    /// How far each part's own hover has come on.
    over: Vec<(Part, f32)>,
}

/// After the name of an app on the phone.
const ON_PHONE: &str = " · iPhone";

fn glyph(app: &str) -> &'static [&'static str] {
    match app.to_lowercase().as_str() {
        "discord" | "messages" | "telegram" | "bluebubbles" | "signal" => art::BUBBLE,
        "phone" | "iphone" | "kde connect" => art::PHONE,
        "firefox" | "chromium" => art::INBOX,
        "displays" => art::LAPTOP,
        "drives" => art::bar::STICK,
        "notes" | "commands" => art::PAGE,
        "windows" => art::APPS,
        "battery" => art::BATTERY,
        "wi-fi" => art::WIFI,
        "bluetooth" => art::BT,
        "sound" => art::SPEAKER,
        _ => art::BELL,
    }
}

/// Draws one card into its own canvas, the edges behind it included. Hits
/// come back in card coordinates.
fn card(text: &mut Text, f: &Face, w: f32, l: &Look) -> (Option<Canvas>, Vec<Hit>) {
    let n = &f.c.n;
    let lay = layout(text, n, w, l.lines);
    let h = l.tall;
    let mut hits = vec![Hit { x: 0.0, y: 0.0, w, h, id: format!("card:{}", n.id) }];
    let Some(mut pm) = Canvas::new(w.ceil() as u32, (h + l.edge).max(1.0) as u32) else { return (None, hits) };
    let over = |p: Part| l.over.iter().find(|o| o.0 == p).map_or(0.0, |o| o.1);
    let app = if n.app.is_empty() { "System" } else { n.app.as_str() };
    let tint = if n.critical { RED } else { crate::notifs::tint(app) };
    let r = if l.loose { PANEL_R } else { ROW_R };
    if l.loose {
        rrect(&mut pm, 0.0, 0.0, w, h, r, GLASS.a(0.99));
        rrect_border(&mut pm, 0.0, 0.0, w, h, r, TEXT.a(0.14));
    } else {
        // (On ground of its own: words of a card it passes over do not mix
        // with its.)
        rrect(&mut pm, 0.0, 0.0, w, h + l.edge, r, GLASS);
        rrect(&mut pm, 0.0, 0.0, w, h, r, FG.a(0.03));
    }
    kit::lit(&mut pm, 0.0, 0.0, w, h, r, l.hot);
    // A closed stack: two more edges behind it, each a little shorter.
    if l.edge > 0.5 {
        for k in 1..=2 {
            let (inset, y) = (4.0 + 9.0 * k as f32, (h + l.edge * k as f32 / 2.0).round() - 1.5);
            let m = ((w - 2.0 * inset) / 6.0).floor();
            let x0 = (w - m * 6.0) / 2.0;
            // (Folding away they go, not all at once with the last of it.)
            let c = tint.a(if k == 1 { 0.5 } else { 0.28 } * (l.edge / EDGES).min(1.0));
            let row: Vec<_> = (0..=m as i32).map(|i| crate::panels::phase::pt(x0 + i as f32 * 6.0, y, 1.1, c)).collect();
            crate::panels::phase::draw(&mut pm, 0.0, 0.0, &row);
        }
    }
    // The icon, level with the first two lines.
    let mid = PAD + (APP_H + 2.0 + SUMMARY_H) / 2.0;
    match &n.from {
        // Someone's message: their face.
        Some(s) => crate::messages::robot::face(&mut pm, ICON - 15.0, mid.round() - 15.0, 30.0, &s.key, s.photo.as_ref()),
        None => {
            let g = glyph(app);
            let (iw, ih) = icon_sized_size(g, 2.5, 1.0);
            icon_sized(&mut pm, ICON - iw / 2.0, (mid - ih / 2.0).round(), g, 2.5, 1.0, tint, 0.9);
        }
    }
    if f.c.fresh {
        crate::ui::draw::halo(&mut pm, 7.5, mid, tint, 0.35, 3.0);
        crate::panels::phase::draw(&mut pm, 0.0, 0.0, &[crate::panels::phase::pt(7.5, mid, 2.4, tint)]);
    }
    // Who, and how many of theirs.
    let line = PAD + APP_H / 2.0;
    let ast = Style::new(13.0, MUT).phase(false);
    let aw = if f.c.age.is_empty() { 0.0 } else { text.measure(&f.c.age, ast, None).0 };
    let count = if f.stack > 1 { f.stack.min(5) } else { 0 };
    let tag = if count > 0 { 8.0 + count as f32 * 7.0 + 18.0 } else { 0.0 };
    // (And that it is the phone's, for what is on both.)
    let on = if n.from_phone() { text.measure(ON_PHONE, ast, None).0 } else { 0.0 };
    let (mut nw, _) = text.draw(&mut pm, SIDE, PAD, app, Style::new(13.0, tint).phase(false), Some(w - SIDE - TAIL - aw - 8.0 - tag - on));
    if on > 0.0 {
        text.draw(&mut pm, SIDE + nw, PAD, ON_PHONE, ast, None);
        nw += on;
    }
    let chevron = |pm: &mut Canvas, x: f32, y: f32, up: bool, k: f32| {
        let g = if up { art::UNFOLDED } else { art::FOLDED };
        icon_sized(pm, (x - 7.0).round(), (y - 4.0).round(), g, 2.0, 1.0, kit::mix(MUT, FG, k), 0.0);
    };
    if count > 0 {
        let x = SIDE + nw + 10.0;
        let dots: Vec<_> = (0..count).map(|i| crate::panels::phase::pt(x + 2.0 + i as f32 * 7.0, line + 0.5, 2.2, tint)).collect();
        crate::panels::phase::draw(&mut pm, 0.0, 0.0, &dots);
        let (bx, bw) = (x - 7.0, tag + 6.0);
        chevron(&mut pm, x + count as f32 * 7.0 + 9.0, line + 0.5, f.open, over(Part::Stack));
        hits.push(Hit { x: bx, y: 0.0, w: bw, h: line * 2.0, id: format!("stack:{}", n.id) });
    }
    if aw > 0.0 {
        text.draw(&mut pm, w - TAIL - aw, PAD, &f.c.age, ast, None);
    }
    if !l.loose || l.hot > 0.01 {
        let (x, s) = (w - 31.0, line * 2.0);
        let c = kit::mix(MUT, RED, over(Part::Close));
        icon_sized(&mut pm, x + 8.0, (line - 7.0).round(), art::CLOSE, 2.0, 1.0, c.a(if l.loose { l.hot } else { 1.0 }), 0.0);
        hits.push(Hit { x, y: 0.0, w: 31.0, h: s, id: format!("dismiss:{}", n.id) });
    }
    let bw = w - SIDE - TAIL;
    if let Some(y) = lay.summary {
        text.draw(&mut pm, SIDE, y, &n.summary, Style::new(15.0, FG).phase(true).line(SUMMARY_H), Some(bw));
    }
    let full = if l.turned { lay.h } else { h };
    let mut under = if full > h { Canvas::new(w.ceil() as u32, (h - 1.0).max(1.0) as u32) } else { None };
    {
        let pm = under.as_mut().unwrap_or(&mut pm);
        if let Some((y, bh)) = lay.body {
            // While the card is not as tall as its words want, they show as
            // far as there is room above the buttons.
            let room = (full - (lay.h - y - bh) - y).round();
            if room + 0.5 >= bh {
                words(text, pm, SIDE, y, &n.body, l.lines, bw);
            } else if let Some(mut c) = Canvas::new(bw.ceil() as u32 + 2, room.max(1.0) as u32) {
                words(text, &mut c, 0.0, 0.0, &n.body, l.lines, bw);
                self::lay(pm, &c, SIDE, y, 1.0);
            }
            if f.cut {
                let cy = y + room - BODY_H / 2.0;
                chevron(pm, w - 16.0, cy, l.long, over(Part::More));
                hits.push(Hit { x: w - 31.0, y: cy - 14.0, w: 31.0, h: 28.0, id: format!("more:{}", n.id) });
            }
        }
        for (i, ((px, up, pw), (_, label))) in lay.pills.iter().zip(n.buttons()).enumerate() {
            let py = full - up;
            kit::pill(pm, text, *px, py, *pw, PILL_H, label, over(Part::Button(i)), false);
            if l.focus == Some(Part::Button(i)) {
                kit::focus(pm, *px, py, *pw, PILL_H, ROW_R);
            }
            hits.push(Hit { x: *px, y: py, w: *pw, h: PILL_H, id: format!("act:{}:{i}", n.id) });
        }
    }
    if let Some(u) = under {
        self::lay(&mut pm, &u, 0.0, 0.0, 1.0);
    }
    if l.focus == Some(Part::Card) {
        kit::focus(&mut pm, 0.0, 0.0, w, h, r);
    }
    hits.retain(|t| t.y < h);
    (Some(pm), hits)
}

/// Lays `src` on `dst` at (x, y) faded to `opacity`.
pub fn lay(dst: &mut Canvas, src: &Canvas, x: f32, y: f32, opacity: f32) {
    let pp = PixmapPaint { opacity: opacity.clamp(0.0, 1.0), ..Default::default() };
    dst.draw_canvas(0, 0, src, &pp, Transform::from_translate(x.round(), y.round()));
}

/// How far a card's hover has come on.
struct Body {
    hot: Glide,
    /// What the pointer is on, or was: each comes on and goes off by itself,
    /// so a pointer passing over leaves no flash.
    over: Vec<(Part, Glide)>,
    /// What it is seen saying; and what it said before, while that goes: the
    /// new covers it from the right on, as a new card on a stack covers the
    /// one before, so that the two never mix. (What comes meanwhile waits
    /// for that.)
    says: Option<Face>,
    said: Option<Face>,
    turn: Glide,
    /// It is not back to rest since.
    turned: bool,
    /// As last drawn: a card that only goes somewhere is not drawn again.
    print: Option<Print>,
}

struct Print {
    f: Face,
    look: Look,
    img: Canvas,
    hits: Vec<Hit>,
}

impl Body {
    fn new() -> Body {
        Body { hot: Glide::still(0.0), over: vec![], says: None, said: None, turn: Glide::still(1.0), turned: false, print: None }
    }

    /// The card says this now; `seen`: and is in sight.
    fn say(&mut self, f: &Face, seen: bool, growing: bool, now: Instant) {
        if !self.turn.busy(now) {
            self.said = None;
            if let Some(old) = self.says.take().filter(|s| seen && !s.same(f)) {
                self.said = Some(old);
                self.turn = Glide::still(0.0);
                self.turn.go(1.0, now, 0, RESIZE.1, Curve::Out);
                self.turned = true;
            }
        }
        if self.said.is_none() || self.says.is_none() || self.says.as_ref().is_some_and(|s| s.same(f)) {
            self.says = Some(f.clone());
        }
        self.turned &= growing || self.said.is_some();
    }

    fn busy(&self, now: Instant) -> bool {
        self.hot.busy(now) || self.turn.busy(now) || self.over.iter().any(|o| o.1.busy(now))
    }
}

/// A press on its way to being a click, a drag or a scroll.
struct Grip {
    /// The card and what of it; None on the list between cards.
    on: Option<(Key, u32, Part)>,
    at: (f32, f32),
    way: Way,
    /// What the card could do when it was pressed. (Its sender may change
    /// that before it is let go.)
    does: Vec<(String, String)>,
    /// The card had just moved there: not what was meant.
    dead: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Way {
    Open,
    Aside,
    Along,
}

/// A card following a finger.
#[derive(Default)]
struct Pull {
    x: f32,
    /// Where it was lately, for how fast it goes.
    trail: Vec<(Instant, f32)>,
}

impl Pull {
    fn to(&mut self, x: f32, now: Instant) {
        self.x = x;
        self.trail.push((now, x));
        self.trail.retain(|t| now.saturating_duration_since(t.0) <= Duration::from_millis(80));
    }
    /// px a ms, the way it is off.
    fn speed(&self, now: Instant) -> f32 {
        let (Some(a), Some(b)) = (self.trail.first(), self.trail.last()) else { return 0.0 };
        let ms = b.0.saturating_duration_since(a.0).as_secs_f32() * 1000.0;
        if ms < 1.0 || now.saturating_duration_since(b.0) > Duration::from_millis(60) {
            return 0.0;
        }
        (b.1 - a.1) / ms * self.x.signum()
    }
    /// Let go now, does a card `w` wide go for good?
    fn commits(&self, w: f32, now: Instant) -> bool {
        let v = self.speed(now);
        v > 0.6 && self.x.abs() > 16.0 || v > -0.3 && self.x.abs() > 0.35 * w
    }
}

/// A move this long says what a press, or two fingers, are about.
const INTENT: f32 = 8.0;

pub struct Deck {
    pub flow: Flow<Key, Option<Face>>,
    bodies: HashMap<Key, Body>,
    w: f32,
    gap: f32,
    /// Toasts: each its own glass, not a row of the panel.
    loose: bool,
    /// The first ones come in like any other.
    arrive: bool,
    /// Every card there was at the last look, those inside closed stacks
    /// too; and the ones shown, top to bottom.
    known: HashSet<Key>,
    shown: Vec<Key>,
    /// Bodies opened up, and stacks (by app).
    long: HashSet<Key>,
    open: HashSet<String>,
    grip: Option<Grip>,
    /// Two fingers on the touchpad: the card they began on (if any), how far
    /// they went, and which way that is.
    pan: Option<(Option<Key>, (f32, f32), Way)>,
    pull: Pull,
    /// Where the keyboard is, and whether that shows (not once the pointer
    /// has taken over).
    focus: Option<(Key, Part)>,
    keyed: bool,
}

impl Deck {
    pub fn new(w: f32, gap: f32, loose: bool) -> Deck {
        Deck {
            flow: Flow::default(),
            bodies: HashMap::new(),
            w,
            gap,
            loose,
            arrive: loose,
            known: HashSet::new(),
            shown: vec![],
            long: HashSet::new(),
            open: HashSet::new(),
            grip: None,
            pan: None,
            pull: Pull::default(),
            focus: None,
            keyed: false,
        }
    }

    /// The first ones are to stand there, not to come in.
    pub fn here(&mut self) {
        self.arrive = false;
    }

    /// The cards there should be, top to bottom, a stack at a time.
    /// `empty`: how tall "All caught up" is, where there is such a thing;
    /// `hold`: the card a scrolled view keeps in its place, or else the next.
    pub fn sync(&mut self, text: &mut Text, cards: Vec<Vec<Card>>, empty: Option<f32>, hold: &[Key], now: Instant) {
        self.open.retain(|a| cards.iter().any(|s| s.len() > 1 && s[0].n.app == *a));
        let all: HashSet<Key> = cards.iter().flatten().map(|c| key(&c.n)).collect();
        self.long.retain(|k| all.contains(k));
        let mut want: Vec<Want<Key, Option<Face>>> = vec![];
        // For a card that was held already but not seen: which of its open
        // stack it is (0: the top of a closed one).
        let mut nth: HashMap<Key, u32> = HashMap::new();
        // The card that topped a closed stack until now, by the one that does
        // from here on.
        let mut was_top: HashMap<Key, Key> = HashMap::new();
        let topped: HashMap<&str, &Key> = self.flow.items.iter().filter(|i| !i.going()).filter_map(|i| i.val.as_ref().filter(|f| !f.inner && !f.open && !f.c.n.critical).map(|f| (f.c.n.app.as_str(), &i.key))).collect();
        for s in cards {
            let count = s.len();
            let open = count > 1 && !s[0].n.critical && self.open.contains(&s[0].n.app);
            let ids: Vec<u32> = s.iter().map(|c| c.n.id).collect();
            let fresh = s.iter().any(|c| c.fresh);
            if let Some(old) = topped.get(s[0].n.app.as_str()).filter(|_| !open && !self.loose && s[0].n.id < crate::notifs::DIALOG && !s[0].n.critical) {
                was_top.insert(key(&s[0].n), (*old).clone());
            }
            for (i, mut c) in s.into_iter().enumerate() {
                if i > 0 && !open {
                    break;
                }
                let k = key(&c.n);
                nth.insert(k.clone(), i as u32);
                c.fresh |= fresh && !open;
                let ids = if open { vec![c.n.id] } else { ids.clone() };
                let cut = cut(text, &c.n, self.w);
                let tall = layout(text, &c.n, self.w, self.lines(&k)).h;
                let edge = if count > 1 && !open { EDGES } else { 0.0 };
                let gap = if open && i + 1 < count { TIGHT } else { self.gap };
                self.bodies.entry(k.clone()).or_insert_with(Body::new);
                let val = Some(Face { c, stack: if i == 0 { count } else { 1 }, open, inner: i > 0, ids, cut });
                want.push(Want { key: k, val, tall, edge, gap });
            }
        }
        let shown: Vec<Key> = want.iter().map(|w| w.key.clone()).collect();
        // (Only if nothing else trades places with it: else it comes in at
        // its new one, and the old one folds.)
        let above = |list: &[Key], other: &[Key], k: &Key| list.iter().take_while(|o| *o != k).filter(|o| other.contains(o)).cloned().collect::<HashSet<_>>();
        was_top.retain(|new, old| above(&shown, &self.shown, new) == above(&self.shown, &shown, old));
        if let (true, Some(h)) = (want.is_empty(), empty) {
            want.push(Want { key: Key::Empty, val: None, tall: h, edge: 0.0, gap: self.gap });
        }
        // The card the keyboard was on is gone: on to the one in its place.
        if let Some(at) = self.focus.as_ref().filter(|f| !shown.contains(&f.0)).map(|f| self.shown.iter().position(|k| *k == f.0).unwrap_or(0)) {
            self.focus = shown.get(at.min(shown.len().saturating_sub(1))).map(|k| (k.clone(), Part::Card));
        }
        let swept = self.flow.items.iter().any(|i| i.swept());
        let came = shown.iter().any(|k| !self.known.contains(k));
        let known = std::mem::replace(&mut self.known, all);
        // Those no longer shown: tucked into a stack, or gone for good.
        let mut gone = self.flow.items.iter().filter(|i| !i.going() && i.key != Key::Empty && !shown.contains(&i.key)).map(|i| !self.known.contains(&i.key));
        let settle = match gone.next().map(|g| g || gone.any(|g| g)) {
            _ if swept => FOLD_ALL,
            _ if came => GAP,
            None => RESIZE,
            Some(false) => TUCK,
            Some(true) => FOLD,
        };
        self.flow.sync(
            want,
            now,
            self.arrive,
            hold,
            |k| match nth.get(k) {
                Some(0) if was_top.get(k).is_some_and(|o| o != k) => {
                    let old = was_top[k].clone();
                    if known.contains(k) { Enter::Under(old) } else { Enter::Over(old) }
                }
                // (After a clear all, once the top card is gone and no
                // later: the list is hardly ever bare.)
                None => Enter::Appear(if swept { 110 } else { settle.0 }),
                Some(n) if known.contains(k) && *n > 0 => Enter::Fan(n - 1),
                Some(_) if known.contains(k) => Enter::Appear(settle.0),
                Some(_) => Enter::Arrive,
            },
            |k, _| match k {
                k if *k == Key::Empty || self.known.contains(k) => Leave::Tuck,
                _ => Leave::Slide,
            },
            settle,
        );
        self.shown = shown;
        let items = &self.flow.items;
        self.bodies.retain(|k, _| items.iter().any(|i| i.key == *k));
    }

    fn lines(&self, k: &Key) -> usize {
        if self.long.contains(k) { LONG } else { SHORT }
    }

    /// The column's height now, without the last one's spacing.
    pub fn height(&self, now: Instant) -> f32 {
        (self.flow.height(now) - self.gap).max(0.0)
    }

    /// It is seen through a window that begins `off` down it and is so tall.
    pub fn window(&mut self, off: f32, tall: f32) {
        self.flow.view = (off, tall + self.gap);
    }

    /// The same once everything rests.
    pub fn end(&self) -> f32 {
        (self.flow.end() - self.gap).max(0.0)
    }

    pub fn busy(&self, now: Instant) -> bool {
        self.flow.busy(now) || self.bodies.values().any(|b| b.busy(now))
    }

    /// Everything goes at once, but what `keep` keeps: the ones in sight
    /// (from `top`, `view` tall) one after another, their room as one.
    pub fn sweep(&mut self, top: f32, view: f32, now: Instant, keep: impl Fn(&Notif) -> bool) {
        self.flow.sweep(top, view, now, |v| v.as_ref().is_some_and(|f| !keep(&f.c.n)));
    }

    /// Draws the cards into `cv`, a window `view` tall that begins `off` down
    /// the column, from `x0` on; the hits come back in the same coordinates.
    /// Ghosts have none.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, text: &mut Text, cv: &mut Canvas, x0: f32, off: f32, view: f32, pointer: Option<(f32, f32)>, now: Instant) -> Vec<Hit> {
        let mut out = vec![];
        let spots = self.flow.spots(now, off);
        // A card being dragged goes over all.
        let held = self.held();
        let mut order = self.flow.order();
        order.sort_by_key(|&i| Some(&self.flow.items[i].key) == held.as_ref());
        for i in order {
            let (it, s) = (&self.flow.items[i], spots[i]);
            let (Some(f), Some(b)) = (&it.val, self.bodies.get_mut(&it.key)) else { continue };
            let (x, y) = ((x0 + s.x).round(), s.y);
            // Coming or going it is whole, and shows as far as there is room.
            let (tall, whole, room) = (s.tall, s.whole, s.room);
            let at = pointer.map(|(px, py)| (px - x, py - y));
            let hot = !it.going() && at.is_some_and(|(px, py)| px >= 0.0 && px < self.w && py >= 0.0 && py < room);
            let focus = self.focus.as_ref().filter(|f| self.keyed && !it.going() && f.0 == it.key).map(|f| f.1);
            b.hot.toward(if hot || focus.is_some() { 1.0 } else { 0.0 }, now, HOVER_MS);
            let seen = room >= 1.0 && y + room > 0.0 && y < view;
            b.say(f, seen, s.growing, now);
            if !seen {
                b.print = None;
                continue;
            }
            let f = b.says.as_ref().unwrap_or(f);
            let long = self.long.contains(&it.key);
            // Folding, the words it is losing are still there to be covered.
            let lines = if long || f.cut && s.growing && !b.turned { LONG } else { SHORT };
            let look = Look { tall, lines, long, hot: b.hot.get(now), edge: whole - tall, turned: b.turned, loose: self.loose, focus, over: b.over.iter().map(|o| (o.0, o.1.get(now))).collect() };
            if b.print.as_ref().is_none_or(|p| p.look != look || p.f != *f) {
                let (img, hits) = card(text, f, self.w, &look);
                b.print = img.map(|img| Print { f: f.clone(), look, img, hits });
            }
            let Some(Print { img: new, hits, look, .. }) = &b.print else { continue };
            let mut both = None;
            if let Some(old) = &b.said {
                let from = ((1.0 - b.turn.get(now)) * self.w).round();
                if let (Some(old), Some(mut c)) = (card(text, old, self.w, look).0, Canvas::new(self.w.ceil() as u32, whole.max(1.0) as u32)) {
                    for (img, x, w) in [(&old, 0.0, from), (new, from, self.w - from)] {
                        if let Some(mut part) = (w >= 1.0).then(|| Canvas::new(w as u32, whole.max(1.0) as u32)).flatten() {
                            lay(&mut part, img, -x, 0.0, 1.0);
                            lay(&mut c, &part, x, 0.0, 1.0);
                        }
                    }
                    both = Some(c);
                }
            }
            let img = both.as_ref().unwrap_or(new);
            // What the pointer is on by now shows from the next frame.
            let on = at.filter(|_| hot).and_then(|(px, py)| hits.iter().rev().find(|h| h.contains(px, py))).and_then(|h| part(&h.id)).map(|p| p.1);
            for p in on.iter().filter(|p| **p != Part::Card) {
                if !b.over.iter().any(|o| o.0 == *p) {
                    b.over.push((*p, Glide::still(0.0)));
                }
            }
            b.over.iter_mut().for_each(|(p, g)| g.toward(if on == Some(*p) { 1.0 } else { 0.0 }, now, HOVER_MS));
            b.over.retain(|(_, g)| g.end() > 0.0 || g.busy(now));
            if s.wipe && s.alpha < 1.0 {
                let from = ((1.0 - s.alpha) * self.w).round();
                let Some(mut frame) = Canvas::new((self.w - from).max(1.0) as u32, room as u32) else { continue };
                lay(&mut frame, img, -from, 0.0, 1.0);
                lay(cv, &frame, x + from, y, 1.0);
            } else if room >= whole {
                lay(cv, img, x, y, s.alpha);
            } else {
                let Some(mut frame) = Canvas::new(self.w as u32, room as u32) else { continue };
                lay(&mut frame, img, 0.0, if s.under { room - img.height() as f32 } else { 0.0 }, 1.0);
                lay(cv, &frame, x, y, s.alpha);
            }
            if !it.going() {
                out.extend(hits.iter().filter(|h| h.y < room).map(|h| Hit { x: h.x + x, y: h.y + y, h: h.h.min(room - h.y), ..h.clone() }));
            }
        }
        out
    }

    /// "All caught up", as far as it has faded in (at the column's top).
    pub fn empty(&self, now: Instant) -> Option<f32> {
        let n = self.flow.items.iter().position(|i| i.key == Key::Empty)?;
        Some(self.flow.spots(now, 0.0)[n].alpha)
    }

    /// Each card that is here to stay: (id, x, y, w, h) with the column at (0, 0).
    pub fn frames(&self, now: Instant) -> Vec<(u32, f32, f32, f32, f32)> {
        let spots = self.flow.spots(now, 0.0);
        self.flow.items.iter().zip(spots).filter(|(i, _)| !i.going()).filter_map(|(i, s)| Some((i.val.as_ref()?.c.n.id, s.x, s.y, self.w, s.room))).collect()
    }

    /// Where each card that stays has its top now, to hold the view by.
    pub fn tops(&self, now: Instant) -> Vec<(Key, f32)> {
        self.flow.items.iter().zip(self.flow.tops(now)).filter(|(i, _)| !i.going()).map(|(i, y)| (i.key.clone(), y)).collect()
    }

    fn face(&self, k: &Key) -> Option<&Face> {
        self.flow.items.iter().find(|i| !i.going() && i.key == *k)?.val.as_ref()
    }

    fn find(&self, id: u32) -> Option<(&Key, &Face)> {
        self.flow.items.iter().filter(|i| !i.going()).find_map(|i| i.val.as_ref().filter(|f| f.c.n.id == id).map(|f| (&i.key, f)))
    }

    /// The card a finger has hold of.
    fn held(&self) -> Option<Key> {
        let grip = self.grip.as_ref().filter(|g| g.way == Way::Aside).and_then(|g| g.on.as_ref()).map(|o| o.0.clone());
        grip.or_else(|| self.pan.as_ref().filter(|p| p.2 == Way::Aside).and_then(|p| p.0.clone()))
    }

    /// Whether a click there does nothing (no hand over it).
    pub fn inert(&self, hit: &str) -> bool {
        let Some((id, Part::Card)) = part(hit) else { return false };
        self.find(id).is_some_and(|(_, f)| !does(&f.c.n) && !f.cut)
    }

    fn toggle_long(&mut self, k: &Key) {
        if !self.long.remove(k) {
            self.long.insert(k.clone());
        }
    }

    /// Opens a stack, or folds it (and the keyboard is on its top card then).
    fn toggle_stack(&mut self, k: &Key) {
        let Some(app) = self.face(k).map(|f| f.c.n.app.clone()) else { return };
        if !self.open.remove(&app) {
            self.open.insert(app);
        } else if self.focus.as_ref().is_some_and(|f| self.face(&f.0).is_some_and(|f| f.inner && f.c.n.app == app)) {
            let top = self.shown.iter().find(|k| self.face(k).is_some_and(|f| f.stack > 1 && f.c.n.app == app)).cloned();
            self.focus = top.map(|k| (k, Part::Card));
        }
    }

    fn click(&mut self, k: &Key, p: Part) -> Vec<Act> {
        let Some(f) = self.face(k) else { return vec![] };
        let id = f.c.n.id;
        match p {
            Part::Button(b) => return f.c.n.buttons().nth(b).map(|a| Act::Button(id, a.clone())).into_iter().collect(),
            Part::Close => return vec![Act::Dismiss(f.ids.clone())],
            Part::Card if does(&f.c.n) => return vec![Act::Default(id)],
            Part::Card | Part::More => {
                if f.cut {
                    self.toggle_long(&k.clone());
                }
            }
            Part::Stack => self.toggle_stack(&k.clone()),
        }
        vec![]
    }

    /// What a click there could set off.
    fn does(&self, on: &Option<(Key, u32, Part)>) -> Vec<(String, String)> {
        on.as_ref().filter(|o| matches!(o.2, Part::Card | Part::Button(_))).and_then(|o| self.face(&o.0)).map_or(vec![], |f| f.c.n.actions.clone())
    }

    /// The card is `x` off its place.
    fn follow(&mut self, k: &Key, x: f32, now: Instant) {
        self.pull.to(x, now);
        self.flow.drag(k, x, 1.0 - 0.6 * (x.abs() / (0.7 * self.w)).min(1.0));
    }

    /// Let go of it: gone, or back it comes.
    fn let_go(&mut self, k: &Key, keep: bool, now: Instant) -> Vec<Act> {
        let pull = std::mem::take(&mut self.pull);
        match self.face(k) {
            Some(f) if !keep && pull.commits(self.w, now) => vec![Act::Dismiss(f.ids.clone())],
            _ => {
                self.flow.settle(k, now);
                vec![]
            }
        }
    }

    /// The pointer, over `hit`. Some if it was the cards' business: what
    /// comes of it.
    pub fn pointer(&mut self, ev: &Pointer, hit: Option<&str>, now: Instant) -> Option<Vec<Act>> {
        let on = |me: &Self| {
            let (id, p) = part(hit?)?;
            let (k, _) = me.find(id)?;
            Some((k.clone(), id, p))
        };
        match *ev {
            Pointer::Press { x, y, button } => {
                let on = on(self);
                if on.is_none() && hit != Some("list") {
                    self.keyed = false;
                    return None;
                }
                if !matches!(button, BTN_LEFT | BTN_MIDDLE) {
                    return Some(vec![]);
                }
                self.keyed = false;
                // (So had what it says.)
                let turning = |k: &Key| self.bodies.get(k).is_some_and(|b| b.said.is_some());
                let dead = on.as_ref().is_some_and(|o| turning(&o.0) || self.flow.items.iter().any(|i| i.key == o.0 && i.unsettled(now)));
                if button == BTN_MIDDLE {
                    return Some(match on.and_then(|o| self.face(&o.0)) {
                        Some(f) if !dead => vec![Act::Dismiss(f.ids.clone())],
                        _ => vec![],
                    });
                }
                self.pull = Pull::default();
                self.grip = Some(Grip { does: self.does(&on), on, at: (x, y), way: Way::Open, dead });
                Some(vec![])
            }
            Pointer::Enter(x, y) | Pointer::Motion(x, y) => {
                let g = self.grip.as_mut()?;
                let (dx, dy) = (x - g.at.0, y - g.at.1);
                if g.way == Way::Open && dx.abs().max(dy.abs()) > INTENT {
                    // Buttons are for pressing: moving off one only lets go.
                    let card = g.on.as_ref().is_some_and(|o| o.2 == Part::Card);
                    if card && dx.abs() > dy.abs() {
                        g.way = Way::Aside;
                        // From here on it goes with the pointer.
                        g.at.0 += INTENT * dx.signum();
                    } else if dy.abs() >= dx.abs() && (card || g.on.is_none()) {
                        g.way = Way::Along;
                    }
                }
                match (g.way, g.on.as_ref().map(|o| o.0.clone())) {
                    (Way::Aside, Some(k)) => {
                        let dx = x - g.at.0;
                        self.follow(&k, dx, now);
                        Some(vec![])
                    }
                    (Way::Along, _) => {
                        g.at.1 = y;
                        Some(vec![Act::Scroll(-dy)])
                    }
                    _ => Some(vec![]),
                }
            }
            Pointer::Release { button: BTN_LEFT, .. } => {
                let g = self.grip.take()?;
                Some(match (g.way, g.on) {
                    (Way::Aside, Some((k, ..))) => self.let_go(&k, false, now),
                    // The same thing under it as when it went down.
                    (Way::Open, Some((k, id, p))) if !g.dead && hit.and_then(part) == Some((id, p)) && self.does(&Some((k.clone(), id, p))) == g.does => self.click(&k, p),
                    _ => vec![],
                })
            }
            Pointer::Leave => {
                // (Asked while both still know what they have hold of.)
                let held = self.held();
                (self.grip, self.pan) = (None, None);
                if let Some(k) = held {
                    self.let_go(&k, true, now);
                }
                None
            }
            Pointer::Pan { dx, dy, lift, .. } => {
                if self.grip.is_some() {
                    return Some(vec![]);
                }
                if self.pan.is_none() && !lift {
                    let on = on(self).map(|o| o.0);
                    if on.is_some() || hit == Some("list") {
                        self.pull = Pull::default();
                        self.pan = Some((on, (0.0, 0.0), Way::Open));
                    }
                }
                let (k, at, way) = self.pan.as_mut()?;
                *at = (at.0 + dx, at.1 + dy);
                // Until it is clear which way they go the list follows them
                // too, if they go more along it: no way is lost.
                let along = *way == Way::Along || *way == Way::Open && at.1.abs() >= at.0.abs();
                if *way == Way::Open && at.0.abs().max(at.1.abs()) > INTENT {
                    *way = if k.is_some() && at.0.abs() > at.1.abs() { Way::Aside } else { Way::Along };
                    at.0 = 0.0;
                }
                let (k, x, aside) = (k.clone(), at.0, *way == Way::Aside);
                if lift {
                    self.pan = None;
                }
                Some(match k {
                    Some(k) if aside && lift => self.let_go(&k, false, now),
                    Some(k) if aside => {
                        self.follow(&k, x, now);
                        vec![]
                    }
                    _ if along && dy != 0.0 => vec![Act::Scroll(-dy)],
                    _ => vec![],
                })
            }
            // Fingers taking a card aside are not scrolling.
            Pointer::Scroll { .. } if self.held().is_some() => Some(vec![]),
            _ => None,
        }
    }

    /// The card the keyboard is on, if that shows.
    pub fn focused(&self) -> Option<&Key> {
        self.focus.as_ref().filter(|_| self.keyed).map(|f| &f.0)
    }

    /// Off the cards (the header has it now).
    pub fn blur(&mut self) {
        self.keyed = false;
        self.focus = None;
    }

    /// A key. None if it means nothing to the cards.
    pub fn key(&mut self, k: &Press) -> Option<Vec<Act>> {
        let n = self.shown.len();
        if n == 0 {
            return None;
        }
        // The first key only shows where one is: nothing is done to a card
        // that does not look chosen.
        let was = std::mem::replace(&mut self.keyed, true);
        let moves = [keys::DOWN, keys::UP, keys::HOME, keys::END, keys::TAB, keys::RIGHT, keys::LEFT, keys::ENTER, keys::KPENTER, keys::DELETE];
        if !was && self.focus.is_some() && moves.contains(&k.code) {
            return Some(vec![]);
        }
        let (at, part) = match &self.focus {
            Some((f, p)) => (self.shown.iter().position(|s| s == f).unwrap_or(0), *p),
            None => {
                if matches!(k.code, keys::DOWN | keys::TAB | keys::END) {
                    let at = if k.code == keys::END { n - 1 } else { 0 };
                    self.focus = Some((self.shown[at].clone(), Part::Card));
                    return Some(vec![]);
                }
                self.keyed = was;
                return None;
            }
        };
        let here = self.shown[at].clone();
        let Some(f) = self.face(&here).cloned() else { return Some(vec![]) };
        let buttons = f.c.n.buttons().count();
        let to = |me: &mut Self, at: usize, p: Part| {
            me.focus = Some((me.shown[at].clone(), p));
            Some(vec![])
        };
        match k.code {
            keys::DOWN => to(self, (at + 1).min(n - 1), Part::Card),
            keys::UP if at == 0 => {
                self.keyed = was;
                None
            }
            keys::UP => to(self, at - 1, Part::Card),
            keys::HOME => to(self, 0, Part::Card),
            keys::END => to(self, n - 1, Part::Card),
            // Through the card's buttons, then on to the next card's.
            keys::TAB if !k.shift => match part {
                Part::Button(b) if b + 1 < buttons => to(self, at, Part::Button(b + 1)),
                Part::Card if buttons > 0 => to(self, at, Part::Button(0)),
                _ => to(self, (at + 1) % n, Part::Card),
            },
            keys::TAB => match part {
                Part::Button(0) => to(self, at, Part::Card),
                Part::Button(b) => to(self, at, Part::Button(b - 1)),
                _ => {
                    let up = (at + n - 1) % n;
                    let last = self.face(&self.shown[up]).map_or(0, |f| f.c.n.buttons().count());
                    to(self, up, if last > 0 { Part::Button(last - 1) } else { Part::Card })
                }
            },
            keys::RIGHT => {
                if f.stack > 1 && !f.open {
                    self.toggle_stack(&here);
                } else if f.cut && !self.long.contains(&here) {
                    self.toggle_long(&here);
                }
                Some(vec![])
            }
            keys::LEFT => {
                self.back(&here, &f);
                Some(vec![])
            }
            keys::ENTER | keys::KPENTER => {
                if part == Part::Card && !does(&f.c.n) && !f.cut && f.stack > 1 {
                    self.toggle_stack(&here);
                    return Some(vec![]);
                }
                Some(self.click(&here, part))
            }
            keys::DELETE => Some(vec![Act::Dismiss(f.ids)]),
            keys::ESC if was => {
                if part != Part::Card {
                    return to(self, at, Part::Card);
                }
                self.back(&here, &f).then(Vec::new)
            }
            _ => {
                self.keyed = was;
                None
            }
        }
    }

    /// Folds what is open here: the body, then the stack.
    fn back(&mut self, k: &Key, f: &Face) -> bool {
        if self.long.contains(k) {
            self.toggle_long(k);
            return true;
        }
        if f.inner || f.open {
            self.toggle_stack(k);
            return true;
        }
        false
    }
}

/// The tint and place of the dot that says a card is new, from its corner.
pub fn dot(n: &Notif) -> (f32, f32, Rgba) {
    let app = if n.app.is_empty() { "System" } else { &n.app };
    (7.5, PAD + (APP_H + 2.0 + SUMMARY_H) / 2.0, if n.critical { RED } else { crate::notifs::tint(app) })
}
