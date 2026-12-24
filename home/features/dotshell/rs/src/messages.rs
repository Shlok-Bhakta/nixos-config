// `dotshell messages`: iMessage in a window of its own, in the shell's look.
// The conversations come from the Mac (imsg.rs, BlueBubbles), as in the
// Phone dropdown; this is the place to actually read and write them: every
// conversation down the side, the whole of one beside it, a line to type in.
//
// A plain xdg window drawn the way the shell draws (tiny-skia, the dot font,
// Mocha), its own process like the lock screen. Nothing animates, so it only
// draws when something changes and otherwise sleeps.
use crate::imsg::{self, Imsg};
use crate::kbd::Kbd;
use crate::phone::{Convo, Sent, Thread, Who};
use crate::ui::pen::Did;
use crate::ui::text::Text;
use crate::ui::Hit;
use crate::view::{keys, Key};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
    data_device_manager::{
        data_device::{DataDevice, DataDeviceHandler},
        data_offer::{DataOfferHandler, DragOffer},
        data_source::{CopyPasteSource, DataSourceHandler},
        DataDeviceManagerState, WritePipe,
    },
    delegate_compositor, delegate_data_device, delegate_output, delegate_pointer, delegate_registry, delegate_seat, delegate_shm, delegate_xdg_shell,
    delegate_xdg_window,
    output::{OutputHandler, OutputState},
    reexports::{
        calloop::{
            channel::{self, Event as ChanEvent},
            timer::{TimeoutAction, Timer},
            EventLoop, LoopHandle, RegistrationToken,
        },
        calloop_wayland_source::WaylandSource,
        client::{
            globals::registry_queue_init,
            protocol::{wl_data_device, wl_data_device_manager, wl_data_source, wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface},
            Connection, Dispatch, QueueHandle, WEnum,
        },
        protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::{Shape, WpCursorShapeDeviceV1},
    },
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        pointer::{cursor_shape::CursorShapeManager, PointerEvent, PointerEventKind, PointerHandler},
        Capability, SeatHandler, SeatState,
    },
    shell::{
        xdg::{
            window::{Window, WindowConfigure, WindowDecorations, WindowHandler},
            XdgShell,
        },
        WaylandSurface,
    },
    shm::{slot::SlotPool, Shm, ShmHandler},
};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use crate::gfx::{Canvas, Pic};
use tiny_skia::Pixmap;

mod album;
pub mod codes;
pub mod inset;
pub mod line;
/// A face, for a small round place.
pub fn small_face(data: &[u8]) -> Option<Pixmap> {
    album::decode(data, (128, 64))
}
mod draw;
mod reach;
pub mod robot;
pub mod web;
use album::{Album, Got, Shot};

use draw::{LIST_TOP, ROW};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Focus {
    Search,
    Draft,
}

/// Whose conversations the list holds. Most senders are shops and codes:
/// among those, friends and groups are hard to find.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Among {
    All,
    People,
    Groups,
}

impl Among {
    const EACH: [(Among, &'static str); 3] = [(Among::All, "All"), (Among::People, "People"), (Among::Groups, "Groups")];

    fn has(self, t: &Thread) -> bool {
        let group = imsg::group(&t.thread);
        // (Without a name it is a number, or an address; but somebody, if answered.)
        let known = |w: &Who| w.name.chars().any(char::is_alphabetic) && !w.name.contains('@');
        match self {
            Among::All => true,
            Among::People => !group && (t.who.iter().any(known) || t.preview.starts_with("You: ")),
            Among::Groups => group,
        }
    }
}

struct Msgs {
    registry: RegistryState,
    seat: SeatState,
    outputs: OutputState,
    _compositor: CompositorState,
    shm: Shm,
    window: Window,
    pool: SlotPool,
    lp: LoopHandle<'static, Msgs>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    cursor: Option<CursorShapeManager>,
    shape: Option<WpCursorShapeDeviceV1>,
    clipboard: Option<DataDeviceManagerState>,
    data_device: Option<DataDevice>,
    kbd: Kbd,
    repeat: Option<RegistrationToken>,
    configured: bool,
    enter_serial: u32,
    /// Of the last key or button pressed: with it one may put something on the clipboard.
    serial: u32,
    qh: QueueHandle<Msgs>,
    /// What was copied here, for as long as nothing else is.
    copied: Option<(CopyPasteSource, Given)>,
    turned: f64,
    page: Page,
}

/// What the window shows and does, apart from being one.
struct Page {
    text: Text,
    size: (u32, u32),
    dirty: bool,
    exit: bool,
    /// It has the keyboard, and which conversation it said is being read.
    front: bool,
    read: Option<String>,
    /// The clipboard is wanted where the caret is.
    paste: bool,
    /// This is wanted on the clipboard.
    copy: Option<String>,
    /// A picture to be copied.
    photo: Option<Arc<Vec<u8>>>,
    /// What is being written, and which of the two lines, whose, it is.
    line: line::Line,
    whose: (Focus, String),
    /// Where each line's text is.
    boxes: Vec<(Focus, (f32, f32, f32, f32))>,
    /// The button is down on the text; and where, when and how often it was
    /// pressed last.
    drag: bool,
    /// What was written by others, or sent: where it is, and what is taken of it.
    said: Vec<reach::Said>,
    taken: Option<reach::Taken>,
    menu: Option<reach::Menu>,
    /// To be opened in the browser.
    url: Option<String>,
    /// Something is dragged over it that can be sent.
    over: bool,
    pressed: Option<(f32, f32, Instant, u32)>,

    /// In something else (inset.rs): no list beside it, and the edges of what it is in.
    slim: bool,
    /// The shell's facts it goes by.
    seen: Option<u64>,

    /// What was clickable last frame, and the list rows' chats in order.
    hits: Vec<Hit>,
    rows: Vec<String>,
    at: Option<(f32, f32)>,
    hover: String,

    /// The Mac's conversations; `set` says whether iMessage is set up at all.
    st: Imsg,
    set: bool,
    chat: String,
    /// Asked for on the command line, opened once the list knows it.
    wanted: Option<String>,
    drafts: HashMap<String, String>,
    /// A picture pasted, to go with what is written; as shown until then.
    encl: HashMap<String, (Arc<Vec<u8>>, Pic)>,
    /// Where something is on its way to, in turn; and why it did not get there.
    going: std::collections::VecDeque<String>,
    errors: HashMap<String, String>,
    /// What came back that way, as it stands in the draft.
    returned: HashMap<String, String>,
    /// So many are done with, and not sent, as far as has been seen to.
    done: u32,
    dealt: u32,
    /// One was asked for: no other is shown instead.
    asked: bool,
    /// The clipboard is being read for these conversations; and Enter was
    /// pressed meanwhile.
    pasting: Vec<String>,
    after: bool,
    search: String,
    among: Among,
    focus: Focus,
    /// List scrolled this many rows; conversation scrolled back this far.
    skip: usize,
    back: f32,
    /// What was sent along with messages, and people's pictures.
    album: Album,
    /// The one looked at by itself, over the conversation.
    open: Option<Sent>,
}

impl std::ops::Deref for Msgs {
    type Target = Page;
    fn deref(&self) -> &Page {
        &self.page
    }
}

impl std::ops::DerefMut for Msgs {
    fn deref_mut(&mut self) -> &mut Page {
        &mut self.page
    }
}

use smithay_client_toolkit::reexports::client::protocol::wl_data_device_manager::DndAction;
/// What can be dropped on the window.
pub const DROPS: [&str; 3] = ["image/png", "image/jpeg", crate::contact::hand::URIS];

/// What is on the clipboard from here.
#[derive(Clone)]
enum Given {
    Words(Arc<String>),
    Photo(Arc<crate::contact::hand::Png>),
}

/// All of a picture.
pub fn whole(data: &[u8]) -> Option<tiny_skia::Pixmap> {
    album::decode(data, (u32::MAX, u32::MAX))
}

/// The picture that is the file copied elsewhere, if it is one.
pub fn copied(list: Vec<u8>) -> Option<Vec<u8>> {
    let got = held(crate::contact::hand::URIS, list);
    image::guess_format(&got).is_ok().then_some(got)
}

/// What was dropped as one of those: the picture, or what is in the file listed.
fn held(mime: &str, got: Vec<u8>) -> Vec<u8> {
    if mime != crate::contact::hand::URIS {
        return got;
    }
    let file = crate::contact::hand::paths(&String::from_utf8_lossy(&got)).0.into_iter().next();
    // (Not a film of many gigabytes, only to see that it is none.)
    file.filter(|f| std::fs::metadata(f).is_ok_and(|m| m.is_file() && m.len() < 64 << 20)).and_then(|f| std::fs::read(f).ok()).unwrap_or_default()
}

fn pidfile() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into())).join("dotshell-messages.pid")
}

/// Where the window is told which conversation is wanted of it.
fn door() -> std::path::PathBuf {
    pidfile().with_extension("sock")
}

fn answer(tx: channel::Sender<String>) {
    let _ = std::fs::remove_file(door());
    let Ok(s) = std::os::unix::net::UnixDatagram::bind(door()) else { return };
    std::thread::spawn(move || {
        let mut b = [0; 1024];
        while let Ok(n) = s.recv(&mut b) {
            if tx.send(String::from_utf8_lossy(&b[..n]).into()).is_err() {
                break;
            }
        }
    });
}

/// Already open: bring that window forward instead of a second one.
fn running(chat: Option<&String>) -> bool {
    let Ok(pid) = std::fs::read_to_string(pidfile()) else { return false };
    let Ok(pid) = pid.trim().parse::<i32>() else { return false };
    let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default();
    if comm.trim() != "dotshell-messag" && comm.trim() != "dotshell-messages" {
        return false;
    }
    if let (Some(chat), Ok(s)) = (chat, std::os::unix::net::UnixDatagram::unbound()) {
        let _ = s.send_to(chat.as_bytes(), door());
    }
    // Hyprland's Lua config takes Lua for dispatch.
    let _ = std::process::Command::new("hyprctl").args(["dispatch", r#"hl.dsp.focus({ window = "class:^(dotshell-messages)$" })"#]).output();
    true
}

pub fn run(args: &[String]) -> i32 {
    unsafe {
        libc::prctl(libc::PR_SET_NAME, c"dotshell-messages".as_ptr() as libc::c_ulong, 0, 0, 0);
    }
    let chat = args.first().filter(|s| !s.is_empty());
    if running(chat) {
        return 0;
    }
    let _ = std::fs::write(pidfile(), std::process::id().to_string());
    let Ok(conn) = Connection::connect_to_env() else {
        eprintln!("dotshell messages: no Wayland display");
        return 1;
    };
    let Ok((globals, queue)) = registry_queue_init::<Msgs>(&conn) else { return 1 };
    let qh = queue.handle();
    let Ok(mut lp) = EventLoop::<'static, Msgs>::try_new() else { return 1 };
    let h = lp.handle();
    if WaylandSource::new(conn.clone(), queue).insert(h.clone()).is_err() {
        return 1;
    }
    let Ok(compositor) = CompositorState::bind(&globals, &qh) else { return 1 };
    let Ok(shm) = Shm::bind(&globals, &qh) else { return 1 };
    let Ok(xdg) = XdgShell::bind(&globals, &qh) else { return 1 };
    let Ok(pool) = SlotPool::new(1024 * 768 * 4, &shm) else { return 1 };
    let surface = compositor.create_surface(&qh);
    let window = xdg.create_window(surface, WindowDecorations::RequestServer, &qh);
    window.set_title("Messages");
    window.set_app_id("dotshell-messages");
    window.set_min_size(Some((640, 420)));
    window.commit();

    // The Mac's conversations, as the shell gets them, but without toasts:
    // this window is where they're read.
    imsg::quiet();
    let (tx, rx) = channel::channel::<Imsg>();
    imsg::start(move |f| {
        let _ = tx.send(f);
    });
    h.insert_source(rx, |ev, _, m: &mut Msgs| {
        let ChanEvent::Msg(f) = ev else { return };
        m.update(f);
    })
    .ok();
    // Times ("3:04 PM", "Yesterday") move on the minute.
    h.insert_source(Timer::from_duration(Duration::from_secs(60)), |_, _, m: &mut Msgs| {
        m.dirty = true;
        TimeoutAction::ToDuration(Duration::from_secs(60))
    })
    .ok();

    let (tx, rx) = channel::channel::<String>();
    h.insert_source(rx, |ev, _, m: &mut Msgs| {
        let ChanEvent::Msg(chat) = ev else { return };
        m.want(chat);
    })
    .ok();
    answer(tx);

    let (tx, rx) = channel::channel::<Got>();
    h.insert_source(rx, |ev, _, m: &mut Msgs| {
        let ChanEvent::Msg(g) = ev else { return };
        m.album.got(g);
        m.dirty = true;
    })
    .ok();
    let fetched = move |g| {
        let _ = tx.send(g);
    };

    let mut m = Msgs {
        registry: RegistryState::new(&globals),
        seat: SeatState::new(&globals, &qh),
        outputs: OutputState::new(&globals, &qh),
        cursor: CursorShapeManager::bind(&globals, &qh).ok(),
        clipboard: DataDeviceManagerState::bind(&globals, &qh).ok(),
        _compositor: compositor,
        shm,
        window,
        pool,
        lp: h,
        keyboard: None,
        pointer: None,
        shape: None,
        data_device: None,
        kbd: Kbd::default(),
        repeat: None,
        configured: false,
        enter_serial: 0,
        serial: 0,
        qh: qh.clone(),
        copied: None,
        turned: 0.0,
        page: Page::new(imsg::on(), chat.cloned(), Album::new(fetched)),
    };
    while !m.exit {
        if lp.dispatch(None, &mut m).is_err() {
            break;
        }
        m.render();
        let read = Some(m.chat.clone()).filter(|c| m.front && !c.is_empty());
        if read != m.read {
            imsg::reading::is(read.as_deref());
            m.read = read;
        }
    }
    imsg::reading::is(None);
    let _ = std::fs::remove_file(pidfile());
    let _ = std::fs::remove_file(door());
    // Gone from the screen at once, but not before what was sent is.
    let (dealt, left) = (m.dealt, m.left());
    drop(m);
    let _ = conn.flush();
    imsg::leave(dealt, left);
    0
}

fn plain(s: &str) -> String {
    s.chars().filter(|c| !c.is_control() || *c == '\n').collect()
}

/// "3:04 PM" today, "Yesterday", the weekday within a week, else the date:
/// as Messages labels its list.
fn short_when(t: i64, now: i64) -> String {
    if t <= 0 {
        return String::new();
    }
    let m = crate::when::local(t);
    let n = crate::when::local(now);
    let days = crate::when::days_between(crate::when::make(m.year, m.month, m.day, 12), crate::when::make(n.year, n.month, n.day, 12));
    const WD: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    match days {
        0 => {
            let h = if m.hour % 12 == 0 { 12 } else { m.hour % 12 };
            format!("{h}:{:02} {}", m.min, if m.hour < 12 { "AM" } else { "PM" })
        }
        1 => "Yesterday".into(),
        2..=6 => WD[m.wday as usize].into(),
        _ => format!("{}/{}/{}", m.month + 1, m.day, m.year % 100),
    }
}

fn now() -> i64 {
    unsafe { libc::time(std::ptr::null_mut()) as i64 }
}

impl Page {
    fn new(set: bool, wanted: Option<String>, album: Album) -> Page {
        Page {
            text: Text::default(),
            size: (960, 640),
            dirty: true,
            exit: false,
            front: false,
            read: None,
            paste: false,
            copy: None,
            photo: None,
            line: Default::default(),
            whose: (Focus::Draft, String::new()),
            boxes: vec![],
            drag: false,
            said: vec![],
            taken: None,
            menu: None,
            url: None,
            over: false,
            pressed: None,
            slim: false,
            seen: None,
            hits: vec![],
            rows: vec![],
            at: None,
            hover: String::new(),
            st: Imsg::default(),
            set,
            chat: String::new(),
            asked: wanted.is_some(),
            wanted,
            drafts: HashMap::new(),
            encl: HashMap::new(),
            going: Default::default(),
            errors: HashMap::new(),
            returned: HashMap::new(),
            done: 0,
            dealt: 0,
            pasting: vec![],
            after: false,
            search: String::new(),
            among: Among::All,
            focus: Focus::Draft,
            skip: 0,
            back: 0.0,
            album,
            open: None,
        }
    }

    /// This conversation, from outside: as soon as it is known.
    fn want(&mut self, chat: String) {
        if self.open.is_some() {
            self.click("shut");
        }
        self.search.clear();
        self.focus = Focus::Draft;
        self.drafts.remove("");
        self.asked = true;
        if chat == imsg::NONE {
            // (Better than the one that happens to be open.)
            self.go(String::new());
        }
        self.wanted = Some(chat);
        self.seek();
        self.dirty = true;
    }

    fn seek(&mut self) {
        let Some(w) = self.wanted.clone() else { return };
        // (Who is yet to be written to may have written by now.)
        let to = self.known(&w).or_else(|| (w.starts_with(imsg::NEW) && self.st.up).then_some(w));
        if let Some(to) = to {
            self.wanted = None;
            // What was typed before it was there is for this one.
            if let Some(early) = self.drafts.remove("") {
                self.drafts.entry(to.clone()).or_default().push_str(&early);
            }
            self.go(to);
        }
    }

    /// What a conversation is called now: one begun here has a name of its
    /// own once it is there, and one may be taken into another with the same
    /// person. None if there is no such conversation.
    fn known(&self, chat: &str) -> Option<String> {
        let is = |t: &&Thread| match chat.strip_prefix(imsg::NEW) {
            Some(addr) => !imsg::group(&t.thread) && t.who.first().is_some_and(|w| w.key == imsg::key(addr)),
            None => t.thread == chat || t.also.iter().any(|a| a == chat),
        };
        self.st.threads.iter().find(is).map(|t| t.thread.clone())
    }

    /// Nobody is taken anywhere here: what is typed goes on in the same place.
    fn rename(&mut self) {
        let mut all: Vec<String> = self.drafts.keys().chain(self.encl.keys()).chain(self.errors.keys()).chain(&self.going).filter(|c| !c.is_empty()).cloned().collect();
        all.push(self.chat.clone());
        for old in all {
            let Some(new) = self.known(&old).filter(|n| *n != old) else { continue };
            if let Some(d) = self.drafts.remove(&old).filter(|d| !d.is_empty()) {
                let there = self.drafts.entry(new.clone()).or_default();
                *there = if there.is_empty() { d } else { format!("{there}\n{d}") };
            }
            if let Some(e) = self.encl.remove(&old) {
                self.encl.entry(new.clone()).or_insert(e);
            }
            if let Some(e) = self.errors.remove(&old) {
                self.errors.insert(new.clone(), e);
            }
            self.returned.remove(&old);
            self.going.iter_mut().chain(&mut self.pasting).filter(|g| **g == old).for_each(|g| *g = new.clone());
            if self.whose.1 == old {
                self.whose.1 = new.clone();
            }
            if self.chat == old {
                self.chat = new.clone();
                if self.st.convo.as_ref().map_or(true, |c| c.thread != new) {
                    imsg::open(new);
                }
            }
        }
    }

    fn update(&mut self, f: Imsg) {
        self.st = f;
        self.album.meet(&self.st.faces);
        self.seek();
        self.rename();
        while self.done < self.st.done {
            self.done += 1;
            self.going.pop_front();
        }
        // It was not sent: what was written is there again, wherever one is
        // by now.
        let lost: Vec<imsg::Lost> = self.st.lost.iter().filter(|l| l.n > self.dealt).cloned().collect();
        for l in lost {
            self.dealt = l.n;
            let chat = self.known(&l.chat).unwrap_or(l.chat);
            // Before what has been written since, after what came back before.
            let d = self.drafts.entry(chat.clone()).or_default();
            let was = self.returned.remove(&chat).filter(|r| self.errors.contains_key(&chat) && d.starts_with(r.as_str())).unwrap_or_default();
            let since = d[was.len()..].trim_start_matches('\n').to_string();
            let back = [was, l.text].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n");
            *d = if back.is_empty() || since.is_empty() { format!("{back}{since}") } else { format!("{back}\n{since}") };
            self.returned.insert(chat.clone(), back);
            if let Some(p) = l.picture.filter(|_| !self.encl.contains_key(&chat)) {
                self.enclose(&chat, p);
            }
            self.errors.insert(chat, l.why);
        }
        // Nothing chosen yet: the newest conversation, as Messages opens.
        // (Not if another was asked for: that one, or none.)
        if self.chat.is_empty() && !self.asked {
            if let Some(t) = self.st.threads.first() {
                let g = t.thread.clone();
                self.go(g);
            }
        }
        self.dirty = true;
    }

    /// What came back and is still waiting to be sent again: to whom, and it.
    fn left(&self) -> Vec<(String, String)> {
        let name = |c: &str| self.st.threads.iter().find(|t| t.thread == c).map_or_else(|| imsg::pretty(c.trim_start_matches(imsg::NEW)), |t| t.name.clone());
        self.returned.iter().filter_map(|(c, text)| Some((imsg::unsent(&name(c), self.errors.get(c)?), text.clone()))).collect()
    }

    /// Chosen by hand: and that is where one writes next.
    fn select(&mut self, chat: String) {
        self.wanted = None;
        self.drafts.remove("");
        self.focus = Focus::Draft;
        self.go(chat);
    }

    fn go(&mut self, chat: String) {
        if chat == self.chat && !self.convo().is_some_and(|c| c.missing) {
            return;
        }
        self.chat = chat.clone();
        self.back = 0.0;
        imsg::open(chat);
        self.dirty = true;
    }

    fn convo(&self) -> Option<&Convo> {
        self.st.convo.as_ref().filter(|c| c.thread == self.chat)
    }

    /// The list as filtered by the search line: by name first, then by who is
    /// in it, their numbers and what was last said; then everyone else in the
    /// contacts, to write to.
    fn shown(&self) -> Vec<Thread> {
        let q = self.search.trim().to_lowercase();
        if q.is_empty() {
            return self.st.threads.iter().filter(|t| self.among.has(t)).cloned().collect();
        }
        let digits: String = q.chars().filter(|c| c.is_ascii_digit()).collect();
        let number = |k: &str| digits.len() >= 3 && q.chars().all(|c| !c.is_alphabetic()) && k.contains(&digits);
        // (The start of any word in it, or any part of it.)
        let named = |n: &str| {
            let n = n.to_lowercase();
            if n.starts_with(&q) { Some(0) } else if n.contains(&format!(" {q}")) { Some(1) } else if n.contains(&q) { Some(2) } else { None }
        };
        let mut found: Vec<(u8, Thread)> = vec![];
        for t in &self.st.threads {
            let in_it = || t.who.iter().any(|w| named(&w.name).is_some_and(|n| n < 2) || number(&w.key));
            let rank = named(&t.name).or_else(|| in_it().then_some(3)).or_else(|| t.preview.to_lowercase().contains(&q).then_some(5));
            found.extend(rank.map(|r| (r, t.clone())));
        }
        for (addr, name) in self.st.people.iter() {
            let Some(rank) = named(name).or_else(|| number(&imsg::key(addr)).then_some(3)) else { continue };
            // (An address to write to is a phone's: mail is for those who have no other.)
            let key = imsg::key(addr);
            let has = |t: &Thread| !imsg::group(&t.thread) && t.who.first().is_some_and(|w| w.key == key);
            if addr.contains('@') || self.st.threads.iter().any(has) {
                continue;
            }
            found.push((rank.max(4), Thread { thread: format!("{}{addr}", imsg::NEW), name: name.clone(), preview: imsg::pretty(addr), repliable: true, who: vec![Who { key, name: name.clone() }], ..Default::default() }));
        }
        found.sort_by_key(|f| f.0);
        found.into_iter().map(|f| f.1).collect()
    }

    /// The conversation shown, also if it is yet to be one.
    fn thread(&self) -> Option<Thread> {
        if let Some(addr) = self.chat.strip_prefix(imsg::NEW) {
            let key = imsg::key(addr);
            let name = self.st.people.iter().find(|p| imsg::key(&p.0) == key).map_or_else(|| imsg::pretty(addr), |p| p.1.clone());
            return Some(Thread { thread: self.chat.clone(), name: name.clone(), repliable: true, who: vec![Who { key, name }], ..Default::default() });
        }
        self.st.threads.iter().find(|t| t.thread == self.chat).cloned()
    }

    /// The pictures of the conversation, oldest first.
    fn pictures(&self) -> Vec<Sent> {
        self.convo().into_iter().flat_map(|c| &c.messages).flat_map(|m| &m.sent).filter(|s| draw::picture(s)).cloned().collect()
    }

    /// The one before or after the one looked at.
    fn leaf(&mut self, by: i32) {
        let all = self.pictures();
        let Some(i) = self.open.as_ref().and_then(|o| all.iter().position(|s| s.guid == o.guid)) else { return };
        let i = (i as i32 + by).clamp(0, all.len() as i32 - 1) as usize;
        self.look(all[i].clone());
    }

    fn look(&mut self, s: Sent) {
        self.album.shut();
        self.album.shot(&s);
        self.album.enlarge(&s.guid);
        self.open = Some(s);
    }

    fn draft(&mut self) -> &mut String {
        self.drafts.entry(self.chat.clone()).or_default()
    }

    fn send(&mut self) {
        if self.chat.is_empty() || self.thread().is_none() {
            return;
        }
        if self.pasting.contains(&self.chat) {
            // (With what is being pasted.)
            self.after = true;
            return;
        }
        let body = self.draft().trim().to_string();
        let picture = self.encl.remove(&self.chat).map(|e| e.0);
        if body.is_empty() && picture.is_none() {
            return;
        }
        self.draft().clear();
        self.back = 0.0;
        self.errors.remove(&self.chat);
        self.returned.remove(&self.chat);
        self.going.push_back(self.chat.clone());
        imsg::say_to(Some(self.chat.clone()), body, picture);
    }

    /// To go with what is written here; if it is a picture at all.
    fn enclose(&mut self, chat: &str, data: Arc<Vec<u8>>) -> bool {
        self.dirty = true;
        let pm = album::decode(&data, (240, 120));
        pm.map(|pm| self.encl.insert(chat.into(), (data, Pic::new(pm)))).is_some()
    }

    /// The clipboard, as it was for `chat`, or for the search line.
    fn pasted(&mut self, chat: Option<String>, got: Result<String, Vec<u8>>) {
        self.dirty = true;
        let Some(chat) = chat else {
            if let (Focus::Search, Ok(text)) = (self.focus, got) {
                self.type_text(&text);
            }
            return;
        };
        let chat = self.known(&chat).unwrap_or(chat);
        if let Some(i) = self.pasting.iter().position(|p| *p == chat) {
            self.pasting.remove(i);
        }
        if chat.is_empty() {
            return;
        }
        let after = std::mem::take(&mut self.after);
        let there = match got {
            Ok(text) if chat == self.chat && self.focus == Focus::Draft => {
                self.type_text(&text);
                true
            }
            Ok(text) => {
                self.drafts.entry(chat.clone()).or_default().push_str(&plain(&text));
                true
            }
            Err(picture) => self.enclose(&chat, Arc::new(picture)),
        };
        if !there {
            self.errors.insert(chat, "This picture can't be sent".into());
        } else if after && chat == self.chat {
            self.send();
        }
    }

    /// Dropped for `chat`: a picture, or the list of a file that is one.
    fn brought(&mut self, chat: String, mime: &str, got: Vec<u8>) {
        let data = held(mime, got);
        let chat = self.known(&chat).unwrap_or(chat);
        self.errors.remove(&chat);
        if !self.enclose(&chat, Arc::new(data)) {
            self.errors.insert(chat, "Only pictures can be sent".into());
        }
    }

    /// The conversation above or below in the list.
    fn step(&mut self, by: i32) {
        let rows: Vec<String> = self.shown().iter().map(|t| t.thread.clone()).collect();
        if rows.is_empty() {
            return;
        }
        let i = rows.iter().position(|g| *g == self.chat).map_or(0, |i| (i as i32 + by).clamp(0, rows.len() as i32 - 1) as usize);
        self.select(rows[i].clone());
        // Keep it in view.
        let visible = ((self.size.1 as f32 - LIST_TOP) / ROW).floor().max(1.0) as usize;
        if i < self.skip {
            self.skip = i;
        } else if i >= self.skip + visible {
            self.skip = i + 1 - visible;
        }
    }

    fn type_text(&mut self, s: &str) {
        let s = plain(s);
        if self.hold() {
            self.line.pen.insert(&if self.focus == Focus::Search { s.replace('\n', " ") } else { s });
            self.keep();
        }
        self.dirty = true;
    }

    /// The pen, over the line one writes in. False: there is none.
    fn hold(&mut self) -> bool {
        let (whose, text) = match self.focus {
            Focus::Search => (String::new(), self.search.clone()),
            // (Also before the one asked for is there: it is for that one.)
            Focus::Draft => (self.chat.clone(), self.drafts.get(&self.chat).cloned().unwrap_or_default()),
        };
        let whose = (self.focus, whose);
        if self.whose != whose {
            (self.whose, self.line, self.drag) = (whose, line::Line::at_end(&text), false);
        }
        self.line.pen.over(&text);
        self.focus == Focus::Search || !self.chat.is_empty() || self.wanted.as_deref().is_some_and(|w| w != imsg::NONE)
    }

    /// What the pen has written is what is there.
    fn keep(&mut self) {
        let text = self.line.pen.text().to_string();
        match self.focus {
            Focus::Search if self.search != text => (self.search, self.skip) = (text, 0),
            Focus::Search => {}
            Focus::Draft if text.is_empty() && !self.drafts.contains_key(&self.chat) => {}
            Focus::Draft => *self.draft() = text,
        }
    }

    /// Its lines, as they are laid out in the box it is in.
    fn laid(&mut self) -> Vec<crate::ui::text::Row> {
        let w = self.boxes.iter().find(|b| b.0 == self.focus).map_or(400.0, |b| b.1 .2);
        draw::rows(&mut self.text, self.line.pen.text(), self.focus, w)
    }

    /// Something done with the pen, or left to us.
    fn did(&mut self, d: Did) -> bool {
        if d != Did::No {
            self.taken = None;
        }
        match d {
            Did::No => return false,
            Did::Yes => {}
            Did::Copy(s) => self.copy = Some(s),
            Did::Go(way, extend) => {
                let rows = self.laid();
                self.line.pen.go(&rows, way, extend);
            }
        }
        self.keep();
        self.dirty = true;
        true
    }

    /// The button goes down: on a line's text it is where one writes next,
    /// twice it takes a word, three times a line of it.
    fn press(&mut self, x: f32, y: f32, extend: bool) {
        if let Some(id) = self.hit_at(x, y) {
            self.press_on(&id, x, y, extend);
        }
    }

    fn press_on(&mut self, id: &str, x: f32, y: f32, extend: bool) {
        if self.menu.is_some() {
            return self.chosen(id);
        }
        if self.grasp(id, x, y, extend) {
            return;
        }
        self.taken = None;
        self.click(id);
        if !matches!(id, "search" | "draft") || !self.hold() {
            self.pressed = None;
            return;
        }
        let n = self.times(x, y);
        self.drag = n == 1;
        let at = self.place(x, y);
        match n {
            1 => self.line.pen.put(at, extend),
            2 => self.line.pen.word(at),
            _ => self.line.pen.line(at),
        }
    }

    /// The how manieth press in a row this is, here.
    fn times(&mut self, x: f32, y: f32) -> u32 {
        let now = Instant::now();
        let n = match self.pressed {
            Some((px, py, t, n)) if (px - x).abs() < 5.0 && (py - y).abs() < 5.0 && now - t < Duration::from_millis(400) => n % 3 + 1,
            _ => 1,
        };
        self.pressed = Some((x, y, now, n));
        n
    }

    /// Moved with the button down: what is between is selected.
    fn pull(&mut self, x: f32, y: f32) {
        if self.taken.is_some() {
            return self.stretch(x, y);
        }
        if self.drag && self.hold() {
            let at = self.place(x, y);
            if at != self.line.pen.at() {
                self.line.pen.put(at, true);
                self.dirty = true;
            }
        }
    }

    /// The place in the text under this one in the window.
    fn place(&mut self, x: f32, y: f32) -> usize {
        let (bx, by) = self.boxes.iter().find(|b| b.0 == self.focus).map_or((0.0, 0.0), |b| (b.1 .0, b.1 .1));
        let rows = self.laid();
        self.line.pen.under(&rows, x - bx, y - by)
    }

    fn key(&mut self, k: Key) {
        self.busy();
        // (More is being written, or it is called off: Enter comes again.)
        self.after = false;
        let is = |codes: &[u32]| codes.contains(&k.code);
        if self.menu.is_some() && is(&[keys::ESC]) {
            self.menu = None;
            self.dirty = true;
            return;
        }
        if let Some(open) = self.open.clone().filter(|_| !(k.ctrl && is(&[keys::Q, keys::W]))) {
            // (A picture is looked at: nothing is typed behind it.)
            match k.code {
                keys::LEFT | keys::UP => self.leaf(-1),
                keys::RIGHT | keys::DOWN => self.leaf(1),
                _ if k.ctrl && k.ch.is_some_and(|c| matches!(c, 's' | '\u{13}')) => {
                    self.album.keep(&open);
                }
                _ if k.ctrl && is(&[keys::C, keys::INSERT]) => self.photo = self.album.bytes(&open.guid),
                keys::ESC | keys::ENTER | keys::KPENTER => self.click("shut"),
                _ => {}
            }
            self.dirty = true;
            return;
        }
        if let Some(some) = self.taken.as_ref().map(|t| t.pen.selected().to_string()).filter(|s| !s.is_empty()) {
            if k.ctrl && is(&[keys::C, keys::INSERT]) {
                self.copy = Some(some);
                return;
            } else if is(&[keys::ESC]) {
                self.taken = None;
                self.dirty = true;
                return;
            }
        }
        let writes = self.hold();
        if writes && self.focus == Focus::Draft && !self.line.offered().is_empty() && is(&[keys::UP, keys::DOWN, keys::ENTER, keys::KPENTER, keys::TAB, keys::ESC]) {
            // (One of the emoji offered, or none.)
            let did = self.line.key(&k);
            if self.did(did) {
                return;
            }
        }
        if self.slim && (is(&[keys::TAB]) || k.ctrl && is(&[keys::Q, keys::W, keys::F, keys::K]) || (k.ctrl || k.alt) && is(&[keys::UP, keys::DOWN])) {
            // (Those are a window's.)
        } else if k.ctrl && is(&[keys::Q, keys::W]) {
            self.exit = true;
        } else if k.ctrl && is(&[keys::F, keys::K]) {
            self.focus = Focus::Search;
            self.hold();
            self.line.pen.all();
        } else if k.ctrl && is(&[keys::V]) || k.shift && is(&[keys::INSERT]) {
            self.paste = true;
        } else if (k.ctrl || k.alt) && is(&[keys::UP, keys::DOWN]) {
            self.step(if is(&[keys::UP]) { -1 } else { 1 });
        } else if is(&[keys::TAB]) {
            self.focus = if self.focus == Focus::Search { Focus::Draft } else { Focus::Search };
        } else if is(&[keys::LEFT, keys::RIGHT]) && self.focus == Focus::Search && self.search.is_empty() {
            let i = Among::EACH.iter().position(|a| a.0 == self.among).unwrap_or(0);
            let i = if is(&[keys::LEFT]) { i.saturating_sub(1) } else { (i + 1).min(2) };
            self.click(&format!("among{i}"));
        } else if is(&[keys::PAGEUP]) {
            self.back += (self.size.1 as f32 - 220.0).max(120.0);
        } else if is(&[keys::PAGEDOWN]) {
            self.back = (self.back - (self.size.1 as f32 - 220.0).max(120.0)).max(0.0);
        } else if is(&[keys::ESC]) {
            if self.focus == Focus::Search {
                self.search.clear();
                self.focus = Focus::Draft;
            } else if self.encl.remove(&self.chat).is_none() && !self.chat.is_empty() {
                // (What is written stays: it is not lost to a key.)
                self.errors.remove(&self.chat);
                self.returned.remove(&self.chat);
                self.pasting.clear();
            }
        } else if is(&[keys::ENTER, keys::KPENTER]) {
            match self.focus {
                // The first match, and on to typing in it.
                Focus::Search => {
                    // (None: nor is it left for whoever is open, unlooked at.)
                    if let Some(g) = self.shown().first().map(|t| t.thread.clone()) {
                        self.select(g);
                        self.search.clear();
                    }
                }
                Focus::Draft if k.shift => self.type_text("\n"),
                Focus::Draft => self.send(),
            }
        } else if writes {
            if is(&[keys::BACKSPACE]) && self.focus == Focus::Draft && self.line.pen.text().is_empty() {
                self.encl.remove(&self.chat);
            }
            let did = if self.focus == Focus::Draft { self.line.key(&k) } else { self.line.pen.key(&k) };
            // (Up and down in a line of one: its beginning and end, as ever.)
            self.did(did);
        }
        self.dirty = true;
    }

    /// Someone is at it: what was wanted of the window earlier, and was not
    /// to be had, does not come over them now.
    fn busy(&mut self) {
        if !self.chat.is_empty() {
            self.wanted = None;
        }
    }

    fn click(&mut self, id: &str) {
        self.busy();
        match id {
            "search" => self.focus = Focus::Search,
            "draft" => self.focus = Focus::Draft,
            "newest" => self.back = 0.0,
            "send" => self.send(),
            "drop" => {
                self.encl.remove(&self.chat);
            }
            "shut" => {
                self.open = None;
                self.album.shut();
            }
            "keep" => {
                if let Some(o) = self.open.clone() {
                    self.album.keep(&o);
                }
            }
            "held" => {}
            _ if id.starts_with("sent:") => {
                let guid = &id[5..];
                let Some(s) = self.convo().into_iter().flat_map(|c| &c.messages).flat_map(|m| &m.sent).find(|s| s.guid == guid).cloned() else { return };
                match self.album.shots.get(guid) {
                    Some(Shot::Here(..)) => self.look(s),
                    Some(Shot::Asked) => {}
                    Some(Shot::Gone(_)) => self.album.again(guid),
                    None => self.album.open(&s),
                }
            }
            _ => {
                if let Some(i) = id.strip_prefix("code").and_then(|n| n.parse::<usize>().ok()).filter(|_| self.hold()) {
                    self.line.pick(i);
                    self.keep();
                }
                if let Some(a) = id.strip_prefix("among").and_then(|n| n.parse::<usize>().ok()).and_then(|i| Among::EACH.get(i)) {
                    self.search.clear();
                    (self.among, self.skip) = (a.0, 0);
                }
                if let Some(i) = id.strip_prefix("chat").and_then(|n| n.parse::<usize>().ok()) {
                    if let Some(g) = self.rows.get(i).cloned() {
                        self.select(g);
                    }
                }
            }
        }
        self.dirty = true;
    }

    fn hit_at(&self, x: f32, y: f32) -> Option<String> {
        self.hits.iter().rev().find(|h| h.contains(x, y)).map(|h| h.id.clone())
    }
}

/// The shell has the place for a note like this.
fn said_so() {
    std::thread::spawn(|| crate::ipc::send(&["say".into(), "Copied".into()]));
}

impl Msgs {
    fn render(&mut self) {
        if std::mem::take(&mut self.paste) {
            self.paste();
        }
        if let Some(text) = self.copy.take() {
            self.give(text);
        }
        if let Some(photo) = self.photo.take() {
            self.give_photo(photo);
        }
        if let Some(url) = self.url.take() {
            web::open(url);
        }
        if !self.configured || !self.dirty {
            return;
        }
        let (w, h) = self.size;
        // Its own window, always drawn on the CPU.
        let Some(pm) = Pixmap::new(w, h) else { return };
        let mut cv = Canvas::Cpu(pm);
        self.draw(&mut cv);
        #[allow(irrefutable_let_patterns)]
        let Canvas::Cpu(pm) = cv else { return };
        self.dirty = false;
        let stride = w as i32 * 4;
        let Ok((buffer, canvas)) = self.pool.create_buffer(w as i32, h as i32, stride, wl_shm::Format::Argb8888) else { return };
        // Premultiplied RGBA into ARGB8888 (BGRA in memory).
        for (d, s) in canvas.chunks_exact_mut(4).zip(pm.data().chunks_exact(4)) {
            d[0] = s[2];
            d[1] = s[1];
            d[2] = s[0];
            d[3] = s[3];
        }
        let surface = self.window.wl_surface();
        surface.damage_buffer(0, 0, w as i32, h as i32);
        if buffer.attach_to(surface).is_ok() {
            surface.commit();
        }
    }

    /// Puts this on the clipboard.
    fn give(&mut self, text: String) {
        let (Some(m), Some(dd)) = (self.clipboard.as_ref(), self.data_device.as_ref()) else { return };
        let source = m.create_copy_paste_source(&self.qh, ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "STRING", "TEXT"]);
        source.set_selection(dd, self.serial);
        self.copied = Some((source, Given::Words(Arc::new(text))));
        said_so();
    }

    fn give_photo(&mut self, photo: Arc<Vec<u8>>) {
        let (Some(m), Some(dd)) = (self.clipboard.as_ref(), self.data_device.as_ref()) else { return };
        let source = m.create_copy_paste_source(&self.qh, ["image/png"]);
        source.set_selection(dd, self.serial);
        self.copied = Some((source, Given::Photo(crate::contact::hand::photo(photo))));
        said_so();
    }

    /// Reads the clipboard's text through a pipe and types it where the caret is.
    fn paste(&mut self) {
        let Some(offer) = self.data_device.as_ref().and_then(|d| d.data().selection_offer()) else { return };
        // A file copied elsewhere says where it is in words too: if it is a
        // picture, that is what is meant.
        let file = self.focus == Focus::Draft && offer.with_mime_types(|m| m.iter().any(|x| x == crate::contact::hand::URIS));
        if let Some(pipe) = file.then(|| offer.receive(crate::contact::hand::URIS.into()).ok()).flatten() {
            let chat = self.chat.clone();
            self.pasting.push(chat.clone());
            self.drain(pipe.into(), 64 << 10, move |m, got| match copied(got) {
                Some(picture) => m.pasted(Some(chat), Err(picture)),
                None => {
                    if let Some(i) = m.pasting.iter().position(|p| *p == chat) {
                        m.pasting.remove(i);
                    }
                    m.paste_words();
                }
            });
            return;
        }
        self.paste_words();
    }

    /// The words there, or the picture if there are none.
    fn paste_words(&mut self) {
        let Some(offer) = self.data_device.as_ref().and_then(|d| d.data().selection_offer()) else { return };
        let want = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "STRING", "TEXT"];
        // A picture, if there are no words (a program that copies words may
        // well offer a picture of them too).
        let find = |want: &[&str]| offer.with_mime_types(|m| want.iter().find(|w| m.iter().any(|x| x == *w)).map(|w| w.to_string()));
        let words = find(&want);
        let picture = words.is_none();
        let Some(mime) = words.or_else(|| find(&["image/png", "image/jpeg"])) else { return };
        let Ok(pipe) = offer.receive(mime) else { return };
        let fd: std::os::fd::OwnedFd = pipe.into();
        let chat = (self.focus == Focus::Draft).then(|| self.chat.clone());
        self.pasting.extend(chat.clone());
        self.drain(fd, if picture { 64 << 20 } else { 64 << 10 }, move |m, got| {
            m.pasted(chat, if picture { Err(got) } else { Ok(String::from_utf8_lossy(&got).into_owned()) });
        });
    }

    /// All that comes out of another program's pipe, once it is all there.
    fn drain(&mut self, fd: std::os::fd::OwnedFd, most: usize, then: impl FnOnce(&mut Msgs, Vec<u8>) + 'static) {
        unsafe {
            let flags = libc::fcntl(std::os::fd::AsRawFd::as_raw_fd(&fd), libc::F_GETFL);
            libc::fcntl(std::os::fd::AsRawFd::as_raw_fd(&fd), libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
        let (mut got, mut then): (Vec<u8>, _) = (vec![], Some(then));
        let src = smithay_client_toolkit::reexports::calloop::generic::Generic::new(fd, smithay_client_toolkit::reexports::calloop::Interest::READ, smithay_client_toolkit::reexports::calloop::Mode::Level);
        let _ = self.lp.insert_source(src, move |_, fd, m: &mut Msgs| {
            let mut buf = [0u8; 65536];
            loop {
                let n = unsafe { libc::read(std::os::fd::AsRawFd::as_raw_fd(&**fd), buf.as_mut_ptr() as *mut _, buf.len()) };
                if n > 0 {
                    if got.len() < most {
                        got.extend_from_slice(&buf[..n as usize]);
                    }
                    continue;
                }
                if n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::WouldBlock {
                    return Ok(smithay_client_toolkit::reexports::calloop::PostAction::Continue);
                }
                break;
            }
            if let Some(then) = then.take() {
                then(m, std::mem::take(&mut got));
            }
            m.render();
            Ok(smithay_client_toolkit::reexports::calloop::PostAction::Remove)
        });
    }

    /// Something is dragged over the window: a picture, or a file, which may be one.
    fn dragged(&mut self) {
        let Some(o) = self.data_device.as_ref().and_then(|d| d.data().drag_offer()) else { return };
        let mime = o.with_mime_types(|m| DROPS.iter().find(|w| m.iter().any(|x| x == *w)).copied()).filter(|_| !self.chat.is_empty());
        o.accept_mime_type(o.serial, mime.map(String::from));
        let copy = if mime.is_some() { DndAction::Copy } else { DndAction::empty() };
        o.set_actions(copy, copy);
        self.dragging(mime.is_some());
    }

    fn dragging(&mut self, on: bool) {
        if self.over != on {
            self.over = on;
            self.dirty = true;
        }
    }

    /// It is let go of: it goes with what is written here.
    fn dropped(&mut self) {
        self.dragging(false);
        let Some(o) = self.data_device.as_ref().and_then(|d| d.data().drag_offer()) else { return };
        let mime = o.with_mime_types(|m| DROPS.iter().find(|w| m.iter().any(|x| x == *w)).copied());
        let Some(mime) = mime.filter(|_| !self.chat.is_empty()) else { return o.destroy() };
        // (Asked to finish what it never let us have, a compositor ends us.)
        let ends = o.selected_action == DndAction::Copy;
        let chat = self.chat.clone();
        self.focus = Focus::Draft;
        match o.receive(mime.into()) {
            Ok(pipe) => self.drain(pipe.into(), 64 << 20, move |m, got| {
                if ends {
                    o.finish();
                }
                o.destroy();
                m.brought(chat, mime, got);
            }),
            Err(_) => o.destroy(),
        }
    }

    fn stop_repeat(&mut self) {
        if let Some(t) = self.repeat.take() {
            self.lp.remove(t);
        }
    }

    fn start_repeat(&mut self, k: Key) {
        if self.kbd.rate <= 0 || matches!(k.code, 1 | 28 | 29 | 42 | 54 | 56 | 58 | 96 | 97 | 100 | 125 | 126) {
            return;
        }
        let every = Duration::from_millis((1000 / self.kbd.rate.max(1)) as u64);
        let t = self.lp.insert_source(Timer::from_duration(Duration::from_millis(self.kbd.delay.max(1) as u64)), move |_, _, m: &mut Msgs| {
            m.key(k.clone());
            m.render();
            TimeoutAction::ToDuration(every)
        });
        self.repeat = t.ok();
    }
}

// ---- Wayland ------------------------------------------------------------------------

impl WindowHandler for Msgs {
    fn request_close(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Window) {
        self.exit = true;
    }
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Window, cfg: WindowConfigure, _: u32) {
        let w = cfg.new_size.0.map_or(self.size.0, |v| v.get());
        let h = cfg.new_size.1.map_or(self.size.1, |v| v.get());
        self.size = (w.max(320), h.max(240));
        self.configured = true;
        self.dirty = true;
    }
}

impl CompositorHandler for Msgs {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: i32) {}
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {}
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}

impl OutputHandler for Msgs {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl PointerHandler for Msgs {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for ev in events {
            let (x, y) = (ev.position.0 as f32, ev.position.1 as f32);
            match ev.kind {
                PointerEventKind::Enter { serial } => {
                    self.enter_serial = serial;
                    self.at = Some((x, y));
                    self.hover.clear();
                    if let Some(s) = &self.shape {
                        s.set_shape(serial, Shape::Default);
                    }
                    self.dirty = true;
                }
                PointerEventKind::Leave { .. } => {
                    self.at = None;
                    self.hover.clear();
                    self.dirty = true;
                }
                PointerEventKind::Motion { .. } => {
                    self.at = Some((x, y));
                    if self.drag {
                        self.pull(x, y);
                        continue;
                    }
                    // Redraw only when what's under the pointer changes.
                    let id = self.hit_at(x, y).unwrap_or_default();
                    if id != self.hover {
                        let shape = match id.as_str() {
                            "search" | "draft" => Shape::Text,
                            s if s.starts_with("say") => Shape::Text,
                            "" | "msgs" | "held" | "nomenu" => Shape::Default,
                            _ => Shape::Pointer,
                        };
                        if let Some(s) = &self.shape {
                            s.set_shape(self.enter_serial, shape);
                        }
                        self.hover = id;
                        self.dirty = true;
                    }
                }
                PointerEventKind::Press { button, serial, .. } if button == crate::view::BTN_LEFT => {
                    self.serial = serial;
                    let shift = self.kbd.shift;
                    self.press(x, y, shift);
                }
                PointerEventKind::Release { button, .. } if button == crate::view::BTN_LEFT => self.let_go(x, y),
                PointerEventKind::Press { button, serial, .. } if button == crate::view::BTN_RIGHT => {
                    self.serial = serial;
                    self.ask(x, y);
                }
                PointerEventKind::Axis { vertical, .. } => {
                    let v = if vertical.discrete != 0 { vertical.discrete as f64 * 120.0 } else { vertical.absolute * 12.0 };
                    if self.open.is_some() {
                        continue;
                    }
                    if x >= draw::SIDE {
                        // By the pixel: a message can be taller than the window.
                        self.back = (self.back - v as f32 * 0.6).max(0.0);
                        self.dirty = true;
                        continue;
                    }
                    self.turned -= v;
                    while self.turned.abs() >= 120.0 {
                        let up = self.turned > 0.0;
                        self.turned -= if up { 120.0 } else { -120.0 };
                        self.skip = if up { self.skip.saturating_sub(1) } else { self.skip + 1 };
                        self.dirty = true;
                    }
                }
                _ => {}
            }
        }
    }
}

impl SeatHandler for Msgs {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat
    }
    fn new_seat(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat) {
        if self.data_device.is_none() {
            if let Some(m) = &self.clipboard {
                self.data_device = Some(m.get_data_device(qh, &seat));
            }
        }
    }
    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat, cap: Capability) {
        if self.data_device.is_none() {
            if let Some(m) = &self.clipboard {
                self.data_device = Some(m.get_data_device(qh, &seat));
            }
        }
        if cap == Capability::Pointer && self.pointer.is_none() {
            self.pointer = self.seat.get_pointer(qh, &seat).ok();
            if let (Some(c), Some(p)) = (&self.cursor, &self.pointer) {
                self.shape = Some(c.get_shape_device(p, qh));
            }
        }
        if cap == Capability::Keyboard && self.keyboard.is_none() {
            self.keyboard = Some(seat.get_keyboard(qh, ()));
        }
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, cap: Capability) {
        if cap == Capability::Pointer {
            if let Some(p) = self.pointer.take() {
                p.release();
            }
        }
        if cap == Capability::Keyboard {
            if let Some(k) = self.keyboard.take() {
                k.release();
            }
            self.stop_repeat();
        }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for Msgs {
    fn event(m: &mut Self, _: &wl_keyboard::WlKeyboard, event: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        use wl_keyboard::Event as E;
        match event {
            E::Keymap { fd, size, .. } => m.kbd.keymap(fd, size),
            E::Enter { .. } => m.front = true,
            E::Leave { .. } => {
                m.front = false;
                m.stop_repeat();
            }
            E::Modifiers { mods_depressed, mods_latched, mods_locked, group, .. } => m.kbd.modifiers(mods_depressed, mods_latched, mods_locked, group),
            E::RepeatInfo { rate, delay } => {
                m.kbd.rate = rate;
                m.kbd.delay = delay;
            }
            E::Key { key, state, serial, .. } => {
                m.stop_repeat();
                if state == WEnum::Value(wl_keyboard::KeyState::Pressed) {
                    m.serial = serial;
                    let k = m.kbd.key(key);
                    m.key(k.clone());
                    m.start_repeat(k);
                }
            }
            _ => {}
        }
    }
}

impl DataDeviceHandler for Msgs {
    fn enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_data_device::WlDataDevice, _: f64, _: f64, _: &wl_surface::WlSurface) {
        self.dragged();
    }
    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_data_device::WlDataDevice) {
        self.dragging(false);
    }
    fn motion(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_data_device::WlDataDevice, _: f64, _: f64) {}
    fn selection(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_data_device::WlDataDevice) {}
    fn drop_performed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_data_device::WlDataDevice) {
        self.dropped();
    }
}

impl DataOfferHandler for Msgs {
    fn source_actions(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &mut DragOffer, _: wl_data_device_manager::DndAction) {}
    fn selected_action(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &mut DragOffer, _: wl_data_device_manager::DndAction) {}
}

impl DataSourceHandler for Msgs {
    fn accept_mime(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_data_source::WlDataSource, _: Option<String>) {}
    fn send_request(&mut self, _: &Connection, _: &QueueHandle<Self>, source: &wl_data_source::WlDataSource, mime: String, fd: WritePipe) {
        let Some((_, given)) = self.copied.as_ref().filter(|c| c.0.inner() == source) else { return };
        // (By itself: we may be the one who reads it.)
        match given.clone() {
            Given::Words(text) => drop(std::thread::spawn(move || crate::contact::hand::pour(fd.into(), text.as_bytes()))),
            Given::Photo(png) => crate::contact::hand::serve(png, mime, fd),
        }
    }
    fn cancelled(&mut self, _: &Connection, _: &QueueHandle<Self>, source: &wl_data_source::WlDataSource) {
        if self.copied.as_ref().is_some_and(|c| c.0.inner() == source) {
            self.copied = None;
        }
    }
    fn dnd_dropped(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_data_source::WlDataSource) {}
    fn dnd_finished(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_data_source::WlDataSource) {}
    fn action(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_data_source::WlDataSource, _: wl_data_device_manager::DndAction) {}
}

impl ShmHandler for Msgs {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for Msgs {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState, SeatState];
}

delegate_compositor!(Msgs);
delegate_output!(Msgs);
delegate_shm!(Msgs);
delegate_seat!(Msgs);
delegate_pointer!(Msgs);
delegate_xdg_shell!(Msgs);
delegate_xdg_window!(Msgs);
delegate_registry!(Msgs);
delegate_data_device!(Msgs);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::phone::Message;

    fn who(key: &str, name: &str) -> Who {
        Who { key: key.into(), name: name.into() }
    }

    /// A window with made up people in it, and pictures that are just there.
    pub(super) fn page() -> Page {
        let mut p = Page::new(true, None, Album::new(|_| {}));
        p.update(crate::imsg::tests::told());
        for (guid, w, h) in [("wide", 400, 240), ("tall", 180, 320), ("square", 300, 300)] {
            let mut pm = Pixmap::new(w, h).unwrap();
            for (i, px) in pm.pixels_mut().iter_mut().enumerate() {
                let (x, y) = (i as u32 % w * 255 / w, i as u32 / w * 255 / h);
                *px = tiny_skia::ColorU8::from_rgba(90 + (x / 3) as u8, 60 + (y / 2) as u8, 170, 255).premultiply();
            }
            p.album.shots.insert(guid.into(), Shot::Here(crate::gfx::Pic::new(pm), Default::default()));
        }
        p.album.shots.insert("coming".into(), Shot::Asked);
        p.album.shots.insert("gone".into(), Shot::Gone("Not on the Mac".into()));
        p
    }

    pub(super) fn talk(p: &mut Page, chat: &str) {
        p.select(chat.into());
        let sent = |g: &str| Sent { guid: g.into(), mime: "image/jpeg".into(), name: format!("{g}.jpg"), bytes: 1000 };
        let t0 = now() - 7200;
        let (robin, sam) = (who("5555550101", "Robin Vale"), who("5555550102", "Sam Okafor"));
        let m = |from: Option<&Who>, body: &str, mins: i64, sent: Vec<Sent>| Message { handle: format!("{mins}"), body: body.into(), outgoing: from.is_none(), read: true, when: t0 + mins * 60, from: from.cloned().unwrap_or_default(), wordless: body.is_empty(), sent, failed: mins == 80, marks: match mins {
            0 => vec![("5555550102".into(), "👍".into())],
            1 => vec![(String::new(), "❤️".into()), ("5555550102".into(), "❤️".into()), ("5555550103".into(), "😂".into())],
            80 => vec![("5555550101".into(), "‼️".into())],
            _ => vec![],
        } };
        let messages = vec![
            m(Some(&robin), "who has the tickets?", 0, vec![]),
            m(Some(&robin), "", 1, vec![sent("wide")]),
            m(Some(&sam), "me", 2, vec![]),
            m(Some(&sam), "look at this place", 3, vec![sent("tall"), sent("square"), sent("coming")]),
            m(None, "that is a very long way up, and I have not slept. Can we do the short one first and see?", 80, vec![]),
            m(None, "", 81, vec![Sent { guid: "film".into(), mime: "video/mp4".into(), name: "a.mp4".into(), bytes: 5_400_000 }]),
            m(Some(&robin), "", 82, vec![sent("gone")]),
            m(Some(&robin), "fine by me", 83, vec![]),
        ];
        p.st.convo = Some(Convo { thread: chat.into(), messages, ..Default::default() });
    }

    fn look(p: &mut Page, name: &str) -> Pixmap {
        let mut cv = Canvas::Cpu(Pixmap::new(p.size.0, p.size.1).unwrap());
        p.draw(&mut cv);
        #[allow(irrefutable_let_patterns)]
        let Canvas::Cpu(pm) = cv else { unreachable!() };
        if let Some(d) = std::env::var_os("DOTSHELL_LOOK") {
            pm.save_png(std::path::PathBuf::from(d).join(format!("{name}.png"))).unwrap();
        }
        pm
    }

    #[test]
    fn people_are_found_by_name_also_those_never_written_to() {
        let mut p = page();
        let names = |p: &mut Page, q: &str| {
            p.search = q.into();
            p.shown().iter().map(|t| (t.name.clone(), t.thread.starts_with(imsg::NEW))).collect::<Vec<_>>()
        };
        // Sam's own, then the group with Sam in it, then who else is called that.
        assert_eq!(names(&mut p, "sam"), [("Sam Okafor".into(), false), ("Robin, Sam, Only".into(), false), ("Samira Lund".into(), true)]);
        assert_eq!(names(&mut p, "okafor")[0].0, "Sam Okafor");
        assert_eq!(names(&mut p, "0140"), [("Samira Lund".to_string(), true)]);
        assert_eq!(names(&mut p, "new year").len(), 1);
        p.search = "samira".into();
        look(&mut p, "search");
        p.focus = Focus::Search;
        p.key(Key { code: keys::ENTER, ..Default::default() });
        assert_eq!((p.chat.as_str(), p.search.as_str()), ("new:+15555550140", ""));
        assert_eq!(p.thread().unwrap().name, "Samira Lund");
        look(&mut p, "begun");
        // The first message is on its way: from then on it is one like any other.
        let mut st = p.st.clone();
        st.threads.push(Thread { thread: "any;-;+15555550140".into(), who: vec![who("5555550140", "Samira Lund")], ..Default::default() });
        p.update(st);
        assert_eq!(p.chat, "any;-;+15555550140");
    }

    #[test]
    fn friends_and_groups_are_found_among_the_codes() {
        let mut p = page();
        let names = |p: &Page| p.shown().iter().map(|t| t.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&p).len(), 5);
        p.click("among1");
        assert_eq!(names(&p), ["Robin Vale", "Sam Okafor"]);
        p.focus = Focus::Search;
        p.key(Key { code: keys::RIGHT, ..Default::default() });
        assert!(p.among == Among::Groups && names(&p).len() == 2);
        look(&mut p, "groups");
        // Searched, it is among all of them.
        p.search = "vale".into();
        assert_eq!(names(&p)[0], "Robin Vale");
        look(&mut p, "among");
        assert!((0..3).all(|i| p.hits.iter().any(|h| h.id == format!("among{i}"))));
    }

    /// (See ape.rs.)
    #[test]
    fn whatever_is_pressed_it_goes_on() {
        use crate::ape::{key, many, Dice, WORDS};
        for seed in many() {
            let mut dice = Dice::new(seed);
            let mut p = page();
            p.size = *dice.one(&[(1000, 700), (640, 420), (360, 300), (1800, 1100)]);
            let chats: Vec<String> = p.st.threads.iter().map(|t| t.thread.clone()).collect();
            talk(&mut p, dice.one(&chats).as_str());
            for _ in 0..80 {
                let (x, y) = if p.hits.is_empty() || dice.of(3) == 0 { (dice.part() * p.size.0 as f32, dice.part() * p.size.1 as f32) } else { let h = &p.hits[dice.of(p.hits.len())]; (h.x + h.w * dice.part(), h.y + h.h * dice.part()) };
                // (Nothing is put into anyone's folders.)
                let keeps = p.hit_at(x, y).is_some_and(|id| id == "keep") || p.open.is_some();
                if p.menu.as_ref().is_some_and(|m| m.saves()) {
                    p.menu = None;
                }
                match dice.of(16) {
                    0..=3 if !keeps => p.press(x, y, dice.of(4) == 0),
                    4 => p.pull(x, y),
                    5 => p.let_go(x, y),
                    6 => p.ask(x, y),
                    7 => (p.back, p.dirty) = ((p.back + dice.part() * 900.0 - 300.0).max(0.0), true),
                    8 => p.skip = (p.skip + dice.of(7)).saturating_sub(3),
                    9 => {
                        let to = Some(p.chat.clone()).filter(|_| p.focus == Focus::Draft);
                        p.pasted(to, Ok(dice.one(WORDS).to_string()));
                    }
                    10 => {
                        let mut st = p.st.clone();
                        match dice.of(5) {
                            0 => st.convo = None,
                            1 => st.threads.clear(),
                            2 => st.up = !st.up,
                            3 => st.convo.iter_mut().for_each(|c| c.messages.truncate(dice.of(5))),
                            _ => st = crate::imsg::tests::told(),
                        }
                        p.update(st);
                    }
                    11 => p.click("shut"),
                    12 => p.size = *dice.one(&[(1000, 700), (300, 200), (2200, 1300)]),
                    _ => {
                        let k = key(&mut dice);
                        if p.open.is_none() || !k.ctrl {
                            p.key(k);
                        }
                    }
                }
                if dice.of(3) > 0 {
                    look(&mut p, "ape");
                }
            }
        }
    }

    fn typed(p: &mut Page, s: &str) {
        for c in s.chars() {
            p.key(Key { code: if c == '\n' { keys::ENTER } else { 30 }, ch: Some(c), ..Default::default() });
        }
    }

    fn with(p: &Page, key: &str, guid: &str) -> Imsg {
        let mut st = p.st.clone();
        st.threads.insert(0, Thread { thread: guid.into(), name: "Lee".into(), who: vec![who(key, "Lee")], ..Default::default() });
        st
    }

    #[test]
    fn it_goes_to_the_one_asked_for() {
        let mut p = page();
        assert_eq!(p.chat, "any;-;+15555550101");
        p.search = "sam".into();
        p.want("any;+;chat77".into());
        assert_eq!((p.chat.as_str(), p.search.as_str()), ("any;+;chat77", ""));
        // Also from under a picture.
        p.want("any;-;+15555550101".into());
        p.look(Sent { guid: "wide".into(), mime: "image/png".into(), ..Default::default() });
        p.want("any;+;chat77".into());
        assert!(p.open.is_none() && p.chat == "any;+;chat77");
        // Not to be told which: not the one that happens to be open.
        p.want(imsg::NONE.into());
        typed(&mut p, "hey\n");
        p.update(p.st.clone());
        assert!(p.chat.is_empty() && p.going.is_empty());
        p.want("new:+15555550140".into());
        assert_eq!((p.chat.as_str(), p.thread().unwrap().name.as_str()), ("new:+15555550140", "Samira Lund"));
        p.want("new:+15555550102".into());
        assert_eq!(p.chat, "any;-;+15555550102");
        // Not here yet: as soon as it is, but not once one has gone on.
        let later = with(&p, "5555550177", "any;-;+15555550177");
        p.want("any;-;+15555550177".into());
        assert_eq!(p.chat, "any;-;+15555550102");
        let mut q = page();
        q.want("any;-;+15555550177".into());
        q.update(later.clone());
        assert_eq!(q.chat, "any;-;+15555550177");
        typed(&mut p, "on my w");
        p.update(later);
        typed(&mut p, "ay");
        assert!(p.chat == "any;-;+15555550102" && p.draft() == "on my way");
    }

    #[test]
    fn what_is_typed_stays_where_it_was_typed() {
        // Searched for before the list was there: it goes on being searched for.
        let mut p = Page::new(true, None, Album::new(|_| {}));
        p.key(Key { code: keys::F, ctrl: true, ..Default::default() });
        typed(&mut p, "ro");
        p.update(crate::imsg::tests::told());
        typed(&mut p, "bin");
        assert!(p.search == "robin" && p.drafts.values().all(|d| d.is_empty()));
        // Nobody goes by that: and it is not said to whoever is open.
        typed(&mut p, "x\nhey\n");
        assert!(p.focus == Focus::Search && p.going.is_empty() && p.search == "robinxhey");
        // Typed for one who is not there yet, and another chosen: for neither.
        let mut p = Page::new(true, Some("any;-;+15555550177".into()), Album::new(|_| {}));
        typed(&mut p, "hey ");
        p.update(crate::imsg::tests::told());
        p.select("any;+;chat77".into());
        p.want("any;-;+15555550102".into());
        assert!(p.drafts.values().all(|d| d.is_empty()));
        // Asked for one, and typed before it was there: for that one.
        let mut p = Page::new(true, Some("any;+;chat77".into()), Album::new(|_| {}));
        typed(&mut p, "hey ");
        p.update(crate::imsg::tests::told());
        typed(&mut p, "all");
        assert!(p.chat == "any;+;chat77" && p.draft() == "hey all");
        // It was not to be told which one: none, and nothing to send to.
        let mut p = Page::new(true, Some(imsg::NONE.into()), Album::new(|_| {}));
        p.update(crate::imsg::tests::told());
        typed(&mut p, "hey\n");
        assert!(p.chat.is_empty() && p.going.is_empty() && p.drafts.is_empty());
        // The same person's other conversation becomes the main one, or one
        // begun here is there: nothing is lost, and one types on.
        for (from, to) in [("any;-;+15555550177(smsft)", "any;-;+15555550177"), ("new:+15555550177", "any;-;+15555550177")] {
            let mut p = page();
            let mut st = with(&p, "5555550177", from);
            if from.starts_with("new") {
                st.threads.remove(0);
            }
            p.update(st);
            p.select(from.into());
            typed(&mut p, "one ");
            let mut st = with(&page(), "5555550177", to);
            st.threads[0].also.push(from.into());
            p.update(st);
            typed(&mut p, "two");
            assert!(p.chat == to && p.draft() == "one two" && p.thread().is_some(), "{} {:?}", p.chat, p.drafts);
        }
        // Pasted for one, there after another was chosen.
        let mut p = page();
        p.pasting = vec![p.chat.clone()];
        let a = p.chat.clone();
        p.select("any;+;chat77".into());
        p.pasted(Some(a.clone()), Ok("a link".into()));
        assert!(p.drafts[&a] == "a link" && p.draft().is_empty());
    }

    #[test]
    fn nothing_moves_when_a_picture_comes() {
        let mut p = page();
        talk(&mut p, "any;+;chat77");
        look(&mut p, "group");
        let place = |p: &Page, id: &str| p.hits.iter().find(|h| h.id == id).map(|h| (h.x, h.y, h.h));
        let before = ["sent:coming", "sent:film", "sent:gone"].map(|id| place(&p, id));
        assert!(before[1].is_some() && before[2].is_some());
        let pm = || Pixmap::new(90, 400).unwrap();
        for g in ["coming", "gone"] {
            p.album.got(Got::Small(g.into(), Ok((pm(), Default::default()))));
        }
        look(&mut p, "come");
        assert_eq!(before, ["sent:coming", "sent:film", "sent:gone"].map(|id| place(&p, id)));
    }

    #[test]
    fn a_picture_is_looked_at_and_the_next_one() {
        let mut p = page();
        talk(&mut p, "any;+;chat77");
        p.size = (960, 1100);
        look(&mut p, "all");
        p.click("sent:tall");
        look(&mut p, "alone");
        assert!(p.hits.iter().all(|h| ["shut", "held", "keep"].contains(&h.id.as_str())));
        p.key(Key { code: keys::RIGHT, ..Default::default() });
        assert_eq!(p.open.as_ref().unwrap().guid, "square");
        // Typed at it, nothing goes into the message behind.
        p.key(Key { code: 30, ch: Some('a'), ..Default::default() });
        assert!(p.draft().is_empty());
        p.key(Key { code: keys::ESC, ..Default::default() });
        assert!(p.open.is_none());
    }

    #[test]
    fn a_copied_file_is_a_picture_only_if_it_is_one() {
        let dir = std::env::temp_dir().join(format!("dotshell copied {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = Pixmap::new(20, 10).unwrap().encode_png().unwrap();
        std::fs::write(dir.join("a b.png"), &png).unwrap();
        std::fs::write(dir.join("notes.png"), "only called so").unwrap();
        let of = |name: &str| copied(format!("file://{}/{name}\r\n", dir.display().to_string().replace(' ', "%20")).into_bytes());
        let got = (of("a%20b.png"), of("notes.png"), of("gone.png"), copied(b"https://example.com/a.png".to_vec()));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(got, (Some(png), None, None, None));
    }

    #[test]
    fn a_picture_pasted_waits_for_its_words_and_comes_back_if_it_was_not_sent() {
        let mut p = page();
        talk(&mut p, "any;+;chat77");
        let mut png = vec![];
        let img = image::RgbaImage::from_fn(320, 200, |x, y| image::Rgba([80 + (x / 3) as u8, 120, 60 + (y / 2) as u8, 255]));
        image::DynamicImage::from(img).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let png = Arc::new(png);
        let here = p.chat.clone();
        p.enclose(&here, Arc::new(b"no picture".to_vec()));
        assert!(p.encl.is_empty());
        // Enter before the clipboard has been read is for the picture too.
        p.type_text("this one");
        p.pasting = vec![here.clone()];
        p.send();
        assert!(p.draft() == "this one" && p.after);
        // (Called off, or none at all: not sent.)
        p.type_text("");
        p.key(Key { code: keys::LEFT, ..Default::default() });
        p.pasted(Some(here.clone()), Err(b"no picture".to_vec()));
        assert!(p.draft() == "this one" && p.going.is_empty() && p.errors.len() == 1);
        p.pasting = vec![here.clone()];
        p.send();
        p.pasted(Some(here.clone()), Err(png.to_vec()));
        assert!(p.draft().is_empty() && p.encl.is_empty() && p.going.len() == 1);
        p.going.clear();
        p.enclose(&here, png.clone());
        p.type_text("this one");
        look(&mut p, "paste");
        assert!(p.hits.iter().any(|h| h.id == "send") && p.hits.iter().any(|h| h.id == "drop"));
        p.send();
        assert!(p.encl.is_empty() && p.draft().is_empty() && p.going.len() == 1);
        look(&mut p, "sending");
        // Elsewhere by the time it is known: it waits where it was written,
        // before what has been written there since.
        p.type_text("and this");
        p.select("any;-;+15555550101".into());
        let mut st = p.st.clone();
        st.done += 1;
        st.lost.push(imsg::Lost { n: 1, chat: here.clone(), name: "them".into(), text: "this one".into(), picture: Some(png), why: "Not sent: the Mac said no".into() });
        p.update(st.clone());
        assert!(p.going.is_empty() && p.draft().is_empty() && !p.encl.contains_key(&p.chat));
        talk(&mut p, &here);
        assert!(p.encl.len() == 1 && p.draft() == "this one\nand this");
        look(&mut p, "unsent");
        // Another one that did not go comes after the first.
        let mut two = st.clone();
        two.lost.push(imsg::Lost { n: 2, chat: here.clone(), name: "them".into(), text: "nor this".into(), picture: None, why: "Not sent: no".into() });
        p.update(two);
        assert_eq!(p.draft(), "this one\nnor this\nand this");
        assert_eq!(p.left()[0].1, "this one\nnor this");
        // Once: thrown away, it stays away.
        p.key(Key { code: keys::ESC, ..Default::default() });
        p.key(Key { code: keys::ESC, ..Default::default() });
        p.update(st);
        assert!(p.encl.is_empty() && p.errors.is_empty() && p.left().is_empty());
        // (The words stay: a key does not lose them.)
        assert_eq!(p.draft(), "this one\nnor this\nand this");
    }

    #[test]
    fn a_word_goes_whatever_is_before_it() {
        let mut p = page();
        p.type_text("foo\u{a0}bär");
        p.key(Key { code: keys::BACKSPACE, ctrl: true, ..Default::default() });
        assert_eq!(p.draft(), "foo\u{a0}");
        // However narrow it is made.
        talk(&mut p, "any;+;chat77");
        for w in [320, 360, 480, 560] {
            p.size = (w, 400);
            look(&mut p, "narrow");
        }
    }

    #[test]
    fn what_was_said_can_be_taken_and_its_links_followed() {
        let mut p = page();
        talk(&mut p, "any;+;chat77");
        let m = &mut p.st.convo.as_mut().unwrap().messages;
        let n = m.len();
        m[n - 1].body = "the tickets are at https://example.org/tickets/seventy-seven?day=thursday&seats=2 and more is on example.com.".into();
        let mut mine = m[n - 1].clone();
        (mine.outgoing, mine.body, mine.handle, mine.from) = (true, "https://example.net/dots".into(), "mine".into(), Who::default());
        m.push(mine);
        look(&mut p, "links");
        let hit = |p: &Page, id: &str| p.hits.iter().filter(|h| h.id.starts_with(id)).map(|h| (h.x + 6.0, h.y + 6.0, h.id.clone())).collect::<Vec<_>>();
        let urls = hit(&p, "url");
        // (The long one goes over a line's end: a hit on each.)
        assert!(urls.len() >= 4, "{urls:?}");
        let click = |p: &mut Page, x: f32, y: f32| {
            p.pressed = None;
            p.press(x, y, false);
            p.let_go(x, y);
        };
        let mut opened = vec![];
        for (x, y, _) in &urls {
            click(&mut p, *x, *y);
            opened.extend(p.url.take());
        }
        for u in ["https://example.net/dots", "https://example.com", "https://example.org/tickets/seventy-seven?day=thursday&seats=2"] {
            assert!(opened.iter().any(|o| o == u), "{u} {opened:?}");
        }
        // Pulled over, it is selected instead, and copied.
        let (x, y, _) = urls.iter().find(|u| p.said_text(&u.2) == "https://example.net/dots").unwrap().clone();
        p.pressed = None;
        p.press(x - 5.5, y, false);
        p.pull(x + 900.0, y);
        look(&mut p, "words taken");
        p.let_go(x + 900.0, y);
        assert!(p.url.is_none());
        p.key(Key { code: keys::C, ctrl: true, ..Default::default() });
        assert_eq!(p.copy.take().as_deref(), Some("https://example.net/dots"));
        // The other button: what can be done with it.
        p.taken = None;
        p.ask(x, y);
        look(&mut p, "menu");
        let (mx, my, _) = hit(&p, "menu1")[0].clone();
        p.press(mx, my, false);
        assert!(p.menu.is_none() && p.copy.take().as_deref() == Some("https://example.net/dots"));
        // Beside it: gone, and nothing else happens.
        look(&mut p, "no menu");
        p.ask(x, y);
        assert!(p.menu.is_some());
        look(&mut p, "menu");
        p.press(x - 200.0, y - 100.0, false);
        assert!(p.menu.is_none() && p.url.is_none() && p.copy.is_none());
        // Writing goes on with nothing taken.
        typed(&mut p, "ok");
        assert_eq!(p.draft(), "ok");
        // A picture dropped goes along; what is none is said to be so.
        let chat = p.chat.clone();
        let png = Pixmap::new(30, 20).unwrap().encode_png().unwrap();
        let at = std::env::temp_dir().join(format!("dotshell drop {}.png", std::process::id()));
        std::fs::write(&at, &png).unwrap();
        p.brought(chat.clone(), crate::contact::hand::URIS, format!("file://{}\r\n", at.to_string_lossy().replace(' ', "%20")).into_bytes());
        let _ = std::fs::remove_file(&at);
        assert!(p.encl.contains_key(&chat));
        p.encl.clear();
        p.brought(chat.clone(), "image/png", png);
        assert!(p.encl.contains_key(&chat) && p.errors.is_empty());
        p.brought(chat, crate::contact::hand::URIS, b"file:///etc/hostname\r\n".to_vec());
        assert_eq!(p.errors.len(), 1);
    }

    #[test]
    fn a_picture_can_be_had_too() {
        let mut p = page();
        talk(&mut p, "any;+;chat77");
        p.size = (960, 1100);
        look(&mut p, "pictures");
        let h = p.hits.iter().find(|h| h.y > 60.0 && h.id.starts_with("sent:") && p.album.bytes(&h.id[5..]).is_some()).unwrap();
        let (x, y, guid) = (h.x + 9.0, h.y + 9.0, h.id[5..].to_string());
        let there = p.album.bytes(&guid).unwrap();
        p.ask(x, y);
        assert!(p.menu.is_some(), "{:?}", p.hit_at(x, y));
        look(&mut p, "picture menu");
        // Open, Copy, Save.
        p.chosen("menu1");
        assert!(p.menu.is_none() && Arc::ptr_eq(&p.photo.take().unwrap(), &there));
        // And while it is looked at: by its menu, or the key.
        p.click(&format!("sent:{guid}"));
        look(&mut p, "alone");
        let h = p.hits.iter().find(|h| h.id == "held").unwrap();
        let (x, y) = (h.x + h.w / 2.0, h.y + h.h / 2.0);
        p.ask(x, y);
        look(&mut p, "alone menu");
        p.key(Key { code: keys::ESC, ..Default::default() });
        assert!(p.menu.is_none() && p.open.is_some());
        p.key(Key { code: keys::C, ctrl: true, ..Default::default() });
        assert!(p.photo.take().is_some() && p.open.is_some());
        // Whatever it was, it is a PNG that others read, as clear as it was.
        let mut gif = vec![];
        image::DynamicImage::from(image::RgbaImage::new(9, 7)).write_to(&mut std::io::Cursor::new(&mut gif), image::ImageFormat::Gif).unwrap();
        let png = crate::contact::hand::photo(Arc::new(gif)).get().unwrap();
        let pm = Pixmap::decode_png(&png).unwrap();
        assert!(pm.width() == 9 && pm.pixels()[0].alpha() == 0);
    }

    #[test]
    fn it_is_written_in_as_in_any_box() {
        let mut p = page();
        talk(&mut p, "any;+;chat77");
        let ctrl = |code: u32| Key { code, ctrl: true, ..Default::default() };
        typed(&mut p, "see you at the station");
        look(&mut p, "one line");
        // Taken with the mouse, from where it is pressed to where it is let go.
        let at = |p: &mut Page, i: usize| {
            let b = p.boxes.iter().find(|b| b.0 == Focus::Draft).unwrap().1;
            let r = p.laid();
            let (n, x) = crate::ui::text::caret(&r, i);
            (b.0 + x, b.1 + r[n].top + 8.0)
        };
        let (a, b) = (at(&mut p, 4), at(&mut p, 7));
        p.press(a.0, a.1, false);
        p.pull(b.0, b.1);
        p.drag = false;
        assert_eq!(p.line.pen.selected(), "you");
        look(&mut p, "taken");
        p.key(ctrl(keys::C));
        assert_eq!(p.copy.take().as_deref(), Some("you"));
        typed(&mut p, "me");
        assert_eq!(p.draft(), "see me at the station");
        // Twice for a word, three times for all of the line, Shift for up to here.
        let c = at(&mut p, 16);
        p.pressed = None;
        p.press(c.0, c.1, false);
        p.press(c.0, c.1, false);
        assert_eq!(p.line.pen.selected(), "station");
        p.press(c.0, c.1, false);
        assert_eq!(p.line.pen.selected(), "see me at the station");
        p.pressed = None;
        p.press(a.0, a.1, false);
        p.press(c.0, c.1, true);
        assert_eq!(p.line.pen.selected(), "me at the st");
        // Everything, gone, and back.
        p.key(ctrl(keys::A));
        p.key(Key { code: keys::BACKSPACE, ..Default::default() });
        assert!(p.draft().is_empty());
        p.key(ctrl(keys::Z));
        assert_eq!(p.draft(), "see me at the station");
        // It grows with what is in it, and Up is the line above.
        p.key(ctrl(keys::END));
        p.key(Key { code: keys::ENTER, shift: true, ..Default::default() });
        typed(&mut p, "it is the one with the clock on its roof, right behind the market, where we had those noodles last year :sk");
        look(&mut p, "several lines");
        assert!(p.laid().len() >= 3 && !p.line.offered().is_empty());
        p.key(Key { code: keys::ESC, ..Default::default() });
        let was = p.line.pen.at();
        p.key(Key { code: keys::UP, ..Default::default() });
        assert!(p.line.pen.at() < was && p.line.pen.at() > 25);
        // One offered is taken with the mouse as well.
        p.key(ctrl(keys::END));
        typed(&mut p, " :fire");
        look(&mut p, "offered");
        let h = p.hits.iter().find(|h| h.id == "code0").unwrap();
        let (x, y) = (h.x + 9.0, h.y + 9.0);
        p.press(x, y, false);
        assert!(p.draft().ends_with(":sk 🔥 "), "{}", p.draft());
        // The search line is one too.
        p.key(ctrl(keys::F));
        typed(&mut p, "robin");
        p.key(ctrl(keys::A));
        look(&mut p, "searched");
        typed(&mut p, "sam");
        assert_eq!(p.search, "sam");
        // Many lines: it stops growing, and shows where one is.
        p.key(Key { code: keys::ESC, ..Default::default() });
        p.key(ctrl(keys::A));
        p.type_text(&(1..30).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n"));
        look(&mut p, "very many lines");
        p.size = (640, 420);
        look(&mut p, "small window");
    }

    #[test]
    fn it_scrolls_as_far_as_there_is_something() {
        let mut p = page();
        talk(&mut p, "any;+;chat77");
        p.back = 1e6;
        look(&mut p, "top");
        let far = p.back;
        assert!(far > 100.0 && far < 1500.0, "{far}");
        p.back = far + 50.0;
        look(&mut p, "top");
        assert!((p.back - far).abs() < 1.0);
        talk(&mut p, "any;-;+15555550101");
        p.back = 0.0;
        look(&mut p, "one");
    }
}
