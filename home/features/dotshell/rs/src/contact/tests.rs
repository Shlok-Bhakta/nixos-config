use super::select::windows;
use super::*;
use crate::state::State;
use crate::ui::flow::Glide;
use crate::ui::text::Text;
use crate::view::{keys, Cx, Key, Out, Pointer, View, BTN_LEFT};
use serde_json::json;
use std::time::Duration;

fn field(size: (f32, f32), px: (u32, u32), aims: Vec<Rect>) -> Field {
    Field { monitor: "A".into(), size, px, aims, full: false, lattice: Glide::still(0.0) }
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

#[test]
fn a_box_holds_both_its_ends() {
    let f = field((1920.0, 1080.0), (1920, 1080), vec![]);
    assert_eq!(f.cut((10.0, 20.0), (10.9, 20.9)), [10, 20, 1, 1]);
    assert_eq!(f.cut((10.0, 20.0), (19.0, 29.0)), [10, 20, 10, 10]);
    // Whichever corner it is drawn from; and never past the screen.
    assert_eq!(f.cut((19.0, 29.0), (10.0, 20.0)), [10, 20, 10, 10]);
    assert_eq!(f.cut((1900.0, 1070.0), (5000.0, 5000.0)), [1900, 1070, 20, 10]);
    assert_eq!(f.cut((-5.0, -5.0), (3.0, 3.0)), [0, 0, 4, 4]);
    // One and a half pixels to each of the shell's: all of those touched.
    let f = field((1280.0, 720.0), (1920, 1080), vec![[100.0, 50.0, 740.0, 410.0]]);
    assert_eq!(f.cut((100.0, 100.0), (101.0, 101.0)), [150, 150, 2, 2]);
    assert_eq!(f.click(300.0, 300.0), [150, 75, 960, 540]);
    assert_eq!(f.place([150, 75, 960, 540]), [100.0, 50.0, 740.0, 410.0]);
    // Where no window is, all of it.
    assert_eq!(f.click(1.0, 1.0), [0, 0, 1920, 1080]);
}

#[test]
fn the_topmost_window_is_the_one_clicked() {
    let win = |ws: &str, mon: i64, at: [i32; 2], size: [i32; 2], hist: i64| json!({"mapped": true, "hidden": false, "at": at, "size": size, "workspace": {"id": 1, "name": ws}, "floating": false, "pinned": false, "monitor": mon, "fullscreen": 0, "focusHistoryID": hist});
    let mons = |special: &str| {
        json!([
            {"id": 0, "name": "A", "x": 0, "y": 0, "width": 2880, "height": 1800, "scale": 1.5, "transform": 0, "activeWorkspace": {"id": 1, "name": "1"}, "specialWorkspace": {"id": 0, "name": special}},
            {"id": 1, "name": "B", "x": 1920, "y": -100, "width": 1920, "height": 1080, "scale": 1.0, "transform": 1, "activeWorkspace": {"id": 12, "name": "B"}, "specialWorkspace": {"id": 0, "name": ""}}])
    };
    let mut list = vec![
        win("1", 0, [0, 36], [960, 1164], 0),
        win("1", 0, [960, 36], [960, 1164], 1),
        win("1", 0, [700, 300], [400, 300], 3),
        win("1", 0, [800, 400], [400, 300], 2),
        win("2", 0, [0, 0], [1920, 1200], 4),
        win("B", 1, [1900, 1700], [400, 400], 5),
        win("special:magic", 0, [100, 100], [500, 500], 6),
    ];
    list[2]["floating"] = json!(true);
    list[3]["floating"] = json!(true);
    let at = |list: &Vec<serde_json::Value>, special: &str, mon: usize, x: f32, y: f32| {
        let w = windows(&json!(list), &mons(special));
        assert_eq!((w[0].0.as_str(), w[1].0.as_str()), ("A", "B"));
        (field((9999.0, 9999.0), (9999, 9999), w[mon].1.clone()).click(x, y), w[mon].2)
    };
    // Of two floating ones the one last used, then the tiled one under them.
    assert_eq!(at(&list, "", 0, 900.0, 450.0), ([800, 400, 400, 300], false));
    assert_eq!(at(&list, "", 0, 750.0, 350.0), ([700, 300, 400, 300], false));
    assert_eq!(at(&list, "", 0, 100.0, 1100.0), ([0, 36, 960, 1164], false));
    // One that reaches past a screen on its side is cut there (1080 x 1920).
    assert_eq!(at(&list, "", 1, 10.0, 1850.0), ([0, 1800, 380, 120], false));
    // The special workspace over all of them, while it shows.
    assert_eq!(at(&list, "special:magic", 0, 300.0, 300.0).0, [100, 100, 500, 500]);
    assert_eq!(at(&list, "special:magic", 0, 900.0, 450.0).0, [800, 400, 400, 300]);
    // A hidden one (in a group) is not there; a fullscreen one is all there is.
    list[3]["hidden"] = json!(true);
    assert_eq!(at(&list, "", 0, 1150.0, 650.0).0, [960, 36, 960, 1164]);
    list[0]["fullscreen"] = json!(2);
    assert_eq!(at(&list, "", 0, 1150.0, 650.0), ([0, 0, 1920, 1200], true));
    // Maximised it is not alone there: the bar is.
    list[0]["fullscreen"] = json!(1);
    assert_eq!(at(&list, "", 0, 100.0, 300.0), ([0, 36, 960, 1164], false));
}

#[test]
fn escape_is_heard_on_one_screen_whichever_goes() {
    let on = |m: &str| Field { monitor: m.into(), ..field((400.0, 300.0), (400, 300), vec![]) };
    let mut st = State::default();
    st.contact.sel = Some(Sel::new(vec![on("A"), on("B"), on("C")], "B".into()));
    let mut views = ["A", "B", "C"].map(|m| SelectView::new(m.into()));
    let mut text = Text::default();
    let mut heard = |st: &mut State| {
        views.each_mut().map(|v| {
            v.size(&mut Cx { st, text: &mut text, out: &mut vec![], now: Instant::now(), screen_w: 400.0, screen_h: 300.0 });
            v.spec().keyboard == smithay_client_toolkit::shell::wlr_layer::KeyboardInteractivity::Exclusive
        })
    };
    assert_eq!(heard(&mut st), [false, true, false]);
    // Unplugged: it is not left dead.
    st.contact.sel.as_mut().unwrap().fields.retain(|f| f.monitor != "B");
    assert_eq!(heard(&mut st), [true, false, false]);
    st.contact.sel.as_mut().unwrap().fields.retain(|f| f.monitor != "A");
    assert_eq!(heard(&mut st), [false, false, true]);
}

struct Desk {
    st: State,
    text: Text,
    now: Instant,
}

impl Desk {
    fn new(aims: Vec<Rect>) -> (Desk, SelectView) {
        let mut st = State::default();
        st.contact.sel = Some(Sel::new(vec![field((400.0, 300.0), (400, 300), aims)], "A".into()));
        (Desk { st, text: Text::default(), now: Instant::now() }, SelectView::new("A".into()))
    }
    fn with(&mut self, f: impl FnOnce(&mut Cx)) -> Vec<Ask> {
        let mut out = vec![];
        f(&mut Cx { st: &mut self.st, text: &mut self.text, out: &mut out, now: self.now, screen_w: 400.0, screen_h: 300.0 });
        out.into_iter().filter_map(|o| if let Out::Contact(a) = o { Some(a) } else { None }).collect()
    }
    fn draw(&mut self, v: &mut dyn View, w: u32, h: u32) -> tiny_skia::Pixmap {
        let mut cv = Canvas::Cpu(tiny_skia::Pixmap::new(w, h).unwrap());
        self.with(|cx| v.draw(cx, &mut cv));
        #[allow(irrefutable_let_patterns)] // (Without the GPU there is no other.)
        let Canvas::Cpu(p) = cv else { unreachable!() };
        p
    }
}

const LEFT: u32 = BTN_LEFT;

/// S is for a film, once more it is off again, and the next has none.
#[test]
fn sound_is_asked_for_each_time() {
    let key = |code| Key { code, ch: None, ctrl: false, shift: false, alt: false, logo: false };
    let (mut d, mut v) = Desk::new(vec![]);
    let mut says = |d: &mut Desk, code| {
        d.with(|cx| v.key(cx, &key(code)));
        let s = d.st.contact.sel.as_ref().unwrap();
        (s.sound, s.to)
    };
    assert_eq!(says(&mut d, 31), (false, To::Print), "a photograph has none");
    d.st.contact.sel.as_mut().unwrap().film = true;
    assert!(!d.st.contact.sel.as_ref().unwrap().sound, "never by itself");
    assert_eq!(says(&mut d, 31), (true, To::Print));
    assert_eq!(says(&mut d, 18), (true, To::Print));
    assert_eq!(says(&mut d, 31), (false, To::Print));
    assert_eq!(says(&mut d, 31), (true, To::Print));
    d.st.contact.sel = Some(Sel::new(vec![], "A".into()));
    assert!(!d.st.contact.sel.as_ref().unwrap().sound);
}

/// The loupe: what is round a pixel, and no more than there is.
#[test]
fn the_loupe_shows_the_pixels_there_are() {
    use super::loupe::{hex, name, Loupe, FAR, SIDE};
    let px = (40u32, 30u32);
    // Every pixel says where it is.
    let cut = |[x, y, w, h]: [u32; 4]| (y..y + h).flat_map(|v| (x..x + w).flat_map(move |u| [u as u8, v as u8, 7, 255])).collect::<Vec<u8>>();
    let mut l = Loupe::default();
    for at in [(0, 0), (39, 29), (20, 15), (39, 0), (3, 29)] {
        let p = Loupe::patch(at, px);
        assert!(p[0] + p[2] <= px.0 && p[1] + p[3] <= px.1);
        l.sees(at, p, &cut(p), Instant::now());
        assert_eq!(l.colour(), Some([at.0 as u8, at.1 as u8, 7]));
        for (i, c) in l.cells.iter().enumerate() {
            let (u, v) = (at.0 as i32 + i as i32 % SIDE - FAR, at.1 as i32 + i as i32 / SIDE - FAR);
            let there = u >= 0 && v >= 0 && u < px.0 as i32 && v < px.1 as i32;
            assert_eq!(*c, there.then_some([u as u8, v as u8, 7]), "{u},{v} round {at:?}");
        }
    }
    // And back, from the clipboard's history; nothing else is a colour.
    assert_eq!(super::loupe::parse(" #CBA6f7\n"), Some([0xcb, 0xa6, 0xf7]));
    assert!(["cba6f7", "#cba6f", "#cba6f7ff", "#+ba6f7", "#cba6f7 is mauve", "#ééé"].iter().all(|s| super::loupe::parse(s).is_none()));
    assert_eq!((hex([0xcb, 0xa6, 0xf7]), name([0xcb, 0xa6, 0xf7]), name([0xcb, 0xa6, 0xf8])), ("#cba6f7".into(), Some("Mauve"), None));
}

/// By hand and by key, and once.
#[test]
fn a_click_picks_the_colour_under_it() {
    use super::loupe::Loupe;
    let key = |code, shift| Key { code, ch: None, ctrl: false, shift, alt: false, logo: false };
    let (mut d, mut v) = Desk::new(vec![[0.0, 0.0, 200.0, 200.0]]);
    d.st.contact.sel.as_mut().unwrap().turn(What::Colour);
    assert!(v.bare(&d.st));
    assert_eq!(d.with(|cx| v.pointer(cx, &Pointer::Enter(100.4, 90.0))), [Ask::Look]);
    assert_eq!(d.with(|cx| v.pointer(cx, &Pointer::Motion(100.4, 90.0))), []);
    assert_eq!(d.st.contact.sel.as_ref().unwrap().under(), Some(("A".into(), (100, 90))));
    assert_eq!(d.with(|cx| v.key(cx, &key(keys::LEFT, false))), [Ask::Step(-1, 0)]);
    assert_eq!(d.with(|cx| v.key(cx, &key(keys::DOWN, true))), [Ask::Step(0, 10)]);
    assert_eq!(d.with(|cx| v.key(cx, &key(18, false))), [], "nothing is marked");
    assert_eq!(d.with(|cx| v.pointer(cx, &Pointer::Press { x: 100.0, y: 90.0, button: 0x111 })), [Ask::Cancel]);
    assert_eq!(d.with(|cx| v.pointer(cx, &Pointer::Press { x: 100.0, y: 90.0, button: BTN_LEFT })), [Ask::Pick]);
    assert_eq!(d.with(|cx| v.pointer(cx, &Pointer::Release { x: 150.0, y: 120.0, button: BTN_LEFT })), [], "nor is there a box");
    // Nothing has been seen yet: there is nothing to take.
    let t = d.now;
    assert_eq!(d.st.contact.sel.as_mut().unwrap().picked(t), None);
    let (at, blue) = ((100, 90), [0x89, 0xb4, 0xfa]);
    let see = |l: &mut Loupe, now| {
        let p = Loupe::patch(at, (400, 300));
        let px: Vec<u8> = (0..p[2] * p[3]).flat_map(|i| if i == p[2] * p[3] / 2 { [blue[0], blue[1], blue[2], 255] } else { [200, 30, 30, 255] }).collect();
        l.sees(at, p, &px, now);
        l.at = Some(("A".into(), at));
    };
    see(d.st.contact.sel.as_mut().unwrap().loupe.as_mut().unwrap(), t);
    d.draw(&mut v, 400, 300);
    d.now = t + ms(400);
    let of = |p: &tiny_skia::Pixmap, x, y| p.pixel(x, y).map(|c| [c.red(), c.green(), c.blue()]).unwrap();
    let p = d.draw(&mut v, 400, 300);
    assert_eq!((of(&p, 100, 90), of(&p, 112, 90), p.pixel(300, 200).unwrap().alpha()), (blue, [200, 30, 30], 0));
    assert!(!v.animating(d.now) && !v.done());
    // It runs out over the others, and all of it goes.
    let now = d.now;
    assert_eq!(d.st.contact.sel.as_mut().unwrap().picked(now), Some(blue));
    assert_eq!(d.st.contact.sel.as_mut().unwrap().picked(now), None, "once");
    d.now = now + ms(60);
    let p = d.draw(&mut v, 400, 300);
    assert_eq!((of(&p, 112, 90), of(&p, 100 + 60, 90)), (blue, [200, 30, 30]));
    d.now = now + ms(180);
    assert_eq!(of(&d.draw(&mut v, 400, 300), 100 + 55, 90), blue);
    d.now = now + ms(310);
    let p = d.draw(&mut v, 400, 300);
    assert!(v.done() && p.data().iter().all(|b| *b == 0));
}

#[test]
fn a_drag_takes_a_box_and_a_click_a_window() {
    let take = |cut| Ask::Take { monitor: "A".into(), cut };
    let press = |x, y| Pointer::Press { x, y, button: LEFT };
    let release = |x, y| Pointer::Release { x, y, button: LEFT };
    let (mut d, mut v) = Desk::new(vec![[50.0, 60.0, 250.0, 260.0]]);
    // A hand that shakes is still a click, on what was pressed.
    assert_eq!(d.with(|cx| v.pointer(cx, &press(52.0, 100.0))), [Ask::Ready("A".into())]);
    d.with(|cx| v.pointer(cx, &Pointer::Motion(49.0, 102.0)));
    assert_eq!(d.with(|cx| v.pointer(cx, &release(49.0, 102.0))), [take([50, 60, 200, 200])]);
    // Once it was a box it stays one, back to a pixel.
    let (mut d, mut v) = Desk::new(vec![[50.0, 60.0, 250.0, 260.0]]);
    d.with(|cx| v.pointer(cx, &press(100.0, 100.0)));
    d.with(|cx| v.pointer(cx, &Pointer::Motion(120.0, 100.0)));
    assert_eq!(d.st.contact.sel.as_ref().unwrap().boxed("A"), Some([100, 100, 21, 1]));
    d.with(|cx| v.pointer(cx, &Pointer::Motion(100.0, 100.0)));
    assert_eq!(d.with(|cx| v.pointer(cx, &release(100.0, 100.0))), [take([100, 100, 1, 1])]);
    // Off the screen (the button is held, so it is still ours): to its edge.
    let (mut d, mut v) = Desk::new(vec![]);
    d.with(|cx| v.pointer(cx, &press(390.0, 200.0)));
    d.with(|cx| v.pointer(cx, &Pointer::Motion(900.0, -50.0)));
    assert_eq!(d.with(|cx| v.pointer(cx, &release(900.0, -50.0))), [take([390, 0, 10, 201])]);
}

#[test]
fn escape_and_other_buttons_call_it_off() {
    let (mut d, mut v) = Desk::new(vec![]);
    let esc = Key { code: keys::ESC, ch: None, ctrl: false, shift: false, alt: false, logo: false };
    assert_eq!(d.with(|cx| v.key(cx, &esc)), [Ask::Cancel]);
    assert_eq!(d.with(|cx| v.pointer(cx, &Pointer::Press { x: 1.0, y: 1.0, button: 0x111 })), [Ask::Cancel]);
    // Half in, it goes from there; and once it goes nothing is chosen.
    d.draw(&mut v, 400, 300);
    d.now += ms(50);
    let half = d.draw(&mut v, 400, 300);
    let now = d.now;
    d.st.contact.sel.as_mut().unwrap().leave(None, now);
    assert!(d.draw(&mut v, 400, 300).data() == half.data(), "it begins where it was");
    assert!(d.with(|cx| v.pointer(cx, &Pointer::Press { x: 1.0, y: 1.0, button: LEFT })).is_empty());
    assert!(!v.done() && v.animating(d.now));
    d.now += ms(90);
    assert!(d.draw(&mut v, 400, 300).data().iter().all(|b| *b == 0));
    assert!(v.done() && !v.animating(d.now));
}

#[test]
fn print_once_more_takes_the_screen_the_pointer_is_on() {
    let on = |m: &str, px| Field { monitor: m.into(), ..field((400.0, 300.0), px, vec![]) };
    let mut sel = Sel::new(vec![on("A", (400, 300)), on("B", (800, 600))], "A".into());
    assert_eq!(sel.whole(), Some(("A".into(), [0, 0, 400, 300])));
    sel = Sel::new(vec![on("B", (800, 600))], "A".into());
    assert_eq!(sel.whole(), Some(("B".into(), [0, 0, 800, 600])));
    let (mut d, mut v) = Desk::new(vec![]);
    d.st.contact.sel = Some(Sel::new(vec![on("B", (800, 600)), on("A", (400, 300))], "B".into()));
    d.with(|cx| v.pointer(cx, &Pointer::Motion(5.0, 5.0)));
    assert_eq!(d.st.contact.sel.as_ref().unwrap().whole().unwrap().0, "A");
    // Not from under a box that is being drawn, nor once it is over.
    d.with(|cx| v.pointer(cx, &Pointer::Press { x: 5.0, y: 5.0, button: LEFT }));
    assert_eq!(d.st.contact.sel.as_ref().unwrap().whole(), None);
    sel.leave(None, d.now);
    assert_eq!(sel.whole(), None);
}

#[test]
fn where_no_print_can_come_it_says_that_it_is_taken() {
    let green = |p: &tiny_skia::Pixmap| p.pixels().iter().filter(|c| c.alpha() > 200 && c.green() > c.red().max(c.blue()).saturating_add(20)).count();
    let (mut d, mut v) = Desk::new(vec![[0.0, 0.0, 400.0, 300.0]]);
    d.st.contact.sel.as_mut().unwrap().fields[0].full = true;
    d.with(|cx| v.pointer(cx, &Pointer::Motion(200.0, 150.0)));
    d.draw(&mut v, 400, 300);
    d.now += ms(200);
    assert_eq!(green(&d.draw(&mut v, 400, 300)), 0);
    let now = d.now;
    d.st.contact.take("A", [0, 0, 400, 300], now, |_, _| unreachable!("no print"));
    assert!(d.st.contact.print.is_none());
    let said = d.draw(&mut v, 400, 300);
    assert!(green(&said) > 100 && v.animating(d.now));
    // It stands long enough to be seen, then goes evenly.
    d.now += ms(150);
    assert!(d.draw(&mut v, 400, 300).data() == said.data() && !v.done());
    d.now += ms(40);
    let going = d.draw(&mut v, 400, 300);
    assert!(going.data() != said.data() && !v.done());
    d.now += ms(60);
    assert!(d.draw(&mut v, 400, 300).data().iter().all(|b| *b == 0) && v.done());
}

#[test]
fn the_box_is_clear_to_its_last_pixel() {
    let (mut d, mut v) = Desk::new(vec![]);
    d.draw(&mut v, 400, 300);
    d.with(|cx| v.pointer(cx, &Pointer::Press { x: 40.0, y: 30.0, button: LEFT }));
    d.with(|cx| v.pointer(cx, &Pointer::Motion(299.0, 179.0)));
    d.now += ms(300);
    let p = d.draw(&mut v, 400, 300);
    let bare = |x: u32, y: u32| p.pixel(x, y).unwrap().alpha() == 0;
    assert!((40..300).all(|x| (30..180).all(|y| bare(x, y))));
    // And there is a line all round it.
    assert!((39..301).all(|x| !bare(x, 29) && !bare(x, 180)) && (29..181).all(|y| !bare(39, y) && !bare(300, y)));
    assert!(!v.animating(d.now), "nothing moves while nobody does");
}

fn print(w: u32, h: u32) -> Print {
    let rgba: Vec<u8> = (0..w * h).flat_map(|i| [(i % w * 255 / w) as u8, (i / w * 255 / h) as u8, 90, 255]).collect();
    Print::new("A", (1920.0, 1080.0), [300.0, 200.0, 300.0 + w as f32, 200.0 + h as f32], Scrim::default(), |pw, ph| shrink(&rgba, (w, h), (pw, ph)))
}

/// A print in its corner and a photo, as its small surface draws it.
fn landed(w: u32, h: u32) -> (Desk, PrintView) {
    let (mut d, _) = Desk::new(vec![]);
    let mut p = print(w, h);
    p.born = Some(d.now);
    let v = PrintView::new(&p);
    d.st.contact.print = Some(p);
    d.now += ms(440);
    (d, v)
}

fn frame(d: &mut Desk, v: &mut PrintView) -> tiny_skia::Pixmap {
    let (w, h) = {
        let (mut out, now) = (vec![], d.now);
        v.size(&mut Cx { st: &mut d.st, text: &mut d.text, out: &mut out, now, screen_w: 1920.0, screen_h: 1080.0 })
    };
    d.draw(v, w, h)
}

#[test]
fn eight_dots_go_out_and_it_leaves() {
    let (mut d, mut v) = landed(640, 420);
    let start = d.now;
    for n in 0..8 {
        d.now = start + ms(750 * n + 10);
        frame(&mut d, &mut v);
        assert_eq!(d.st.contact.print.as_ref().unwrap().lit(d.now), 8 - n as u32);
        assert!(!v.animating(d.now), "it stands still between two of them");
    }
    // (Its clock starts with the first frame of the photo.)
    d.now = start + ms(6011);
    frame(&mut d, &mut v);
    assert!(d.st.contact.print.as_ref().unwrap().leaving() && v.animating(d.now));
    // As dust, on the surface that has it: each frame is another.
    let mut last = vec![];
    for _ in 0..10 {
        d.now += ms(19);
        assert!(!d.st.contact.waits(Kind::Print, d.now), "it is drawn while it goes");
        let f = frame(&mut d, &mut v);
        assert!(f.data().iter().any(|b| *b != 0) && f.data() != last);
        last = f.data().to_vec();
    }
    d.now += ms(10);
    assert!(d.st.contact.print.as_ref().unwrap().over(d.now));
    assert!(frame(&mut d, &mut v).data().iter().all(|b| *b == 0), "nothing of it is left");
}

#[test]
fn hovering_stops_its_dots_and_catches_it() {
    let (mut d, mut v) = landed(640, 420);
    frame(&mut d, &mut v);
    d.now += ms(1600);
    d.with(|cx| v.pointer(cx, &Pointer::Enter(60.0, 60.0)));
    frame(&mut d, &mut v);
    d.now += ms(60_000);
    frame(&mut d, &mut v);
    assert_eq!(d.st.contact.print.as_ref().unwrap().lit(d.now), 6);
    d.with(|cx| v.pointer(cx, &Pointer::Leave));
    frame(&mut d, &mut v);
    d.now += ms(6 * 750 - 90);
    frame(&mut d, &mut v);
    d.now += ms(100);
    frame(&mut d, &mut v);
    d.now += ms(60);
    let going = frame(&mut d, &mut v);
    // Caught as it goes: from there, back to all of it.
    d.with(|cx| v.pointer(cx, &Pointer::Enter(60.0, 60.0)));
    // (But for its eight dots, which are lit again.)
    let caught = frame(&mut d, &mut v);
    let but_dots = ((going.height() - 16 - 12) * going.width() * 4) as usize;
    assert!(caught.data()[..but_dots] == going.data()[..but_dots]);
    d.now += ms(150);
    frame(&mut d, &mut v);
    let p = d.st.contact.print.as_ref().unwrap();
    assert!(!p.leaving() && p.lit(d.now) == 8);
    // Sent away, it is not caught.
    d.with(|cx| v.pointer(cx, &Pointer::Press { x: 60.0, y: 60.0, button: 0x111 }));
    d.now += ms(50);
    d.with(|cx| v.pointer(cx, &Pointer::Motion(61.0, 60.0)));
    d.with(|cx| v.pointer(cx, &Pointer::Leave));
    d.with(|cx| v.pointer(cx, &Pointer::Enter(60.0, 60.0)));
    d.now += ms(160);
    assert!(d.st.contact.print.as_ref().unwrap().over(d.now));
}

#[test]
fn a_click_saves_and_a_pull_picks_up() {
    let (mut d, mut v) = landed(640, 420);
    let press = Pointer::Press { x: 60.0, y: 70.0, button: LEFT };
    d.with(|cx| v.pointer(cx, &press));
    d.with(|cx| v.pointer(cx, &Pointer::Motion(63.0, 72.0)));
    assert_eq!(d.with(|cx| v.pointer(cx, &Pointer::Release { x: 63.0, y: 72.0, button: LEFT })), [Ask::Save]);
    d.with(|cx| v.pointer(cx, &press));
    // By the point it was taken at, from the card's corner.
    assert_eq!(d.with(|cx| v.pointer(cx, &Pointer::Motion(70.0, 70.0))), [Ask::Drag(28.0, 38.0)]);
    let whole = frame(&mut d, &mut v);
    let now = d.now;
    d.st.contact.print.as_mut().unwrap().lift(true, now);
    d.now += ms(70);
    assert!(frame(&mut d, &mut v).data().iter().all(|b| *b == 0), "it is in the hand");
    // It waits for as long as that takes; nobody has it, and it is back.
    d.now += ms(20_000);
    frame(&mut d, &mut v);
    let now = d.now;
    d.st.contact.print.as_mut().unwrap().lift(false, now);
    d.now += ms(170);
    assert!(frame(&mut d, &mut v).data() == whole.data());
    d.now += ms(5_000);
    frame(&mut d, &mut v);
    assert!(!d.st.contact.print.as_ref().unwrap().leaving());
}

#[test]
fn quicker_never_means_back() {
    // Sent off at any time, from there: each frame less than the last.
    for at in [0, 40, 130, 250, 300, 430, 3000] {
        let mut p = print(640, 420);
        let t0 = Instant::now();
        p.born = Some(t0);
        let t = t0 + ms(at);
        p.leave(t, false);
        p.leave(t + ms(60), true);
        assert!(!p.over(t + ms(80)), "{at}");
        assert!(p.over(t + ms(60 + 70)), "{at}: a quick one is quick");
    }
}

#[test]
fn every_size_fits() {
    for (w, h) in [(1, 1), (3, 900), (1900, 2), (35, 19), (640, 420), (1920, 1080), (240, 150)] {
        let p = print(w, h);
        let [x, y, r, b] = p.card;
        assert!(r == 1904.0 && b == 1064.0 && r - x <= 256.0 && b - y <= 180.0 && r - x >= 76.0, "{w}x{h}: {:?}", p.card);
        // Its dust stays on the small surface.
        let (left, up) = print::reach(&p);
        assert!(left < 32.0 && up < 32.0, "{w}x{h}: {left} {up}");
        assert!(p.icon((5.0, 5.0)).is_some());
    }
    // A photo no larger than itself is itself.
    let rgba: Vec<u8> = (0..20 * 10u32).flat_map(|i| [i as u8, 255 - i as u8, 7, 255]).collect();
    assert_eq!(shrink(&rgba, (20, 10), (20, 10)).data(), &rgba[..]);
    // Half the size: the mean of four.
    let four = [10, 0, 0, 255, 20, 0, 0, 255, 30, 0, 0, 255, 40, 4, 0, 255];
    assert_eq!(shrink(&four, (2, 2), (1, 1)).data(), [25, 1, 0, 255]);
}

#[test]
fn a_fullscreen_window_gets_no_print() {
    let (mut d, _) = Desk::new(vec![]);
    let now = d.now;
    d.st.contact.sel.as_mut().unwrap().fields[0].full = true;
    d.st.contact.take("A", [0, 0, 400, 300], now, |_, _| unreachable!());
    assert!(d.st.contact.print.is_none() && d.st.contact.sel.as_ref().unwrap().over);
}

/// A picture is thrown away as a film is: held down, and not by a click.
#[test]
fn a_picture_is_held_down_to_throw_it_away() {
    let red = |p: &tiny_skia::Pixmap| p.data().chunks_exact(4).filter(|c| c[0] > 180 && c[1] < 160 && c[2] < 180 && c[3] > 200 && c[0] as i32 - c[1] as i32 > 80).count();
    let press = Pointer::Press { x: 100.0, y: 60.0, button: LEFT };
    let up = Pointer::Release { x: 100.0, y: 60.0, button: LEFT };
    let (mut d, mut v) = landed(640, 420);
    frame(&mut d, &mut v);
    d.with(|cx| v.pointer(cx, &Pointer::Enter(100.0, 60.0)));
    // A click saves it.
    d.with(|cx| v.pointer(cx, &press));
    d.now += ms(200);
    assert_eq!(d.with(|cx| v.pointer(cx, &up)), [Ask::Save]);
    // Let go of on the way there, nothing happens to it.
    d.with(|cx| v.pointer(cx, &press));
    let before = red(&frame(&mut d, &mut v));
    d.now += ms(600);
    assert!(red(&frame(&mut d, &mut v)) > before, "its dots turn red");
    assert_eq!(d.with(|cx| v.pointer(cx, &up)), []);
    d.now += ms(200);
    assert_eq!(red(&frame(&mut d, &mut v)), before);
    // To the end: once, and it is not saved as well.
    d.with(|cx| v.pointer(cx, &press));
    d.now += ms(801);
    assert_eq!(d.with(|cx| v.pointer(cx, &up)), [Ask::Toss]);
    // Pulled off it, it is a drag, and none of this.
    let (mut d, mut v) = landed(640, 420);
    frame(&mut d, &mut v);
    d.with(|cx| v.pointer(cx, &press));
    assert!(matches!(d.with(|cx| v.pointer(cx, &Pointer::Motion(130.0, 60.0)))[..], [Ask::Drag(..)]));
    d.now += ms(900);
    assert_eq!(d.with(|cx| v.pointer(cx, &up)), []);
}

/// What can be done with it is said, and there is room for it.
#[test]
fn a_print_says_what_it_is_good_for() {
    for (w, h) in [(640, 420), (1900, 1000), (200, 160)] {
        let (mut d, mut v) = landed(w, h);
        frame(&mut d, &mut v);
        d.with(|cx| v.pointer(cx, &Pointer::Enter(60.0, 60.0)));
        d.now += ms(100);
        frame(&mut d, &mut v);
        // (Its pencil is out, and there are no words yet.)
        d.now += ms(200);
        let bare = frame(&mut d, &mut v);
        d.now += ms(500);
        frame(&mut d, &mut v);
        d.now += ms(200);
        let said = frame(&mut d, &mut v);
        assert!(said.data() != bare.data());
    }
}

#[test]
fn a_colour_as_a_style_sheet_has_it() {
    use super::loupe::{hsl, on};
    for (c, is) in [([203, 166, 247], (267, 84, 81)), ([255, 0, 0], (0, 100, 50)), ([255, 0, 1], (0, 100, 50)), ([0, 0, 0], (0, 0, 0)), ([255; 3], (0, 0, 100)), ([30, 30, 46], (240, 21, 15)), ([166, 227, 161], (115, 54, 76))] {
        assert_eq!(hsl(c), is, "{c:?}");
    }
    assert_eq!((on([255; 3]), on([0; 3])), (crate::theme::CRUST, crate::theme::TEXT));
}
