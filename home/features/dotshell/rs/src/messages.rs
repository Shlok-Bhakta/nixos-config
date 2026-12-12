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
use crate::phone::{Convo, Thread};
use crate::theme::*;
use crate::ui::dots;
use crate::ui::text::{Style, Text};
use crate::ui::{fill, rrect, rrect_border, Hit, Ui};
use crate::view::{keys, Key};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
    data_device_manager::{
        data_device::{DataDevice, DataDeviceHandler},
        data_offer::{DataOfferHandler, DragOffer},
        data_source::DataSourceHandler,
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
use std::time::Duration;
use crate::gfx::Canvas;
use tiny_skia::Pixmap;

/// The conversation list's width.
const SIDE: f32 = 300.0;
const ROW: f32 = 62.0;
const FIELD: f32 = 40.0;
const PAD: f32 = 16.0;
/// Where the list starts (under the title and the search line).
const LIST_TOP: f32 = 108.0;

#[derive(Clone, Copy, PartialEq)]
enum Focus {
    Search,
    Draft,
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
    text: Text,
    size: (u32, u32),
    configured: bool,
    dirty: bool,
    exit: bool,

    /// What was clickable last frame, and the list rows' chats in order.
    hits: Vec<Hit>,
    rows: Vec<String>,
    at: Option<(f32, f32)>,
    hover: String,
    enter_serial: u32,
    turned: f64,

    /// The Mac's conversations; `set` says whether iMessage is set up at all.
    st: Imsg,
    set: bool,
    chat: String,
    /// Asked for on the command line, opened once the list knows it.
    wanted: Option<String>,
    drafts: HashMap<String, String>,
    search: String,
    focus: Focus,
    /// List scrolled this many rows; conversation scrolled back past this many messages.
    skip: usize,
    back: usize,
}

fn pidfile() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into())).join("dotshell-messages.pid")
}

/// Already open: bring that window forward instead of a second one.
fn running() -> bool {
    let Ok(pid) = std::fs::read_to_string(pidfile()) else { return false };
    let Ok(pid) = pid.trim().parse::<i32>() else { return false };
    let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default();
    if comm.trim() != "dotshell-messag" && comm.trim() != "dotshell-messages" {
        return false;
    }
    // Hyprland's Lua config takes Lua for dispatch.
    let _ = std::process::Command::new("hyprctl").args(["dispatch", r#"hl.dsp.focus({ window = "class:^(dotshell-messages)$" })"#]).output();
    true
}

pub fn run(args: &[String]) -> i32 {
    unsafe {
        libc::prctl(libc::PR_SET_NAME, c"dotshell-messages".as_ptr() as libc::c_ulong, 0, 0, 0);
    }
    if running() {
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
        text: Text::default(),
        size: (960, 640),
        configured: false,
        dirty: true,
        exit: false,
        hits: vec![],
        rows: vec![],
        at: None,
        hover: String::new(),
        enter_serial: 0,
        turned: 0.0,
        st: Imsg::default(),
        set: imsg::on(),
        chat: String::new(),
        wanted: args.first().cloned().filter(|s| !s.is_empty()),
        drafts: HashMap::new(),
        search: String::new(),
        focus: Focus::Draft,
        skip: 0,
        back: 0,
    };
    while !m.exit {
        if lp.dispatch(None, &mut m).is_err() {
            break;
        }
        m.render();
    }
    let _ = std::fs::remove_file(pidfile());
    0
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

impl Msgs {
    fn update(&mut self, f: Imsg) {
        self.st = f;
        if let Some(w) = self.wanted.clone() {
            if self.st.threads.iter().any(|t| t.thread == w) {
                self.wanted = None;
                self.select(w);
            }
        }
        // Nothing chosen yet: the newest conversation, as Messages opens.
        if self.chat.is_empty() && self.wanted.is_none() {
            if let Some(t) = self.st.threads.first() {
                let g = t.thread.clone();
                self.select(g);
            }
        }
        self.dirty = true;
    }

    fn select(&mut self, chat: String) {
        if chat == self.chat {
            return;
        }
        self.chat = chat.clone();
        self.back = 0;
        self.focus = Focus::Draft;
        imsg::open(chat);
        self.dirty = true;
    }

    fn convo(&self) -> Option<&Convo> {
        self.st.convo.as_ref().filter(|c| c.thread == self.chat)
    }

    /// The list as filtered by the search line.
    fn shown(&self) -> Vec<&Thread> {
        let q = self.search.to_lowercase();
        self.st.threads.iter().filter(|t| q.is_empty() || t.name.to_lowercase().contains(&q) || t.preview.to_lowercase().contains(&q)).collect()
    }

    fn draft(&mut self) -> &mut String {
        self.drafts.entry(self.chat.clone()).or_default()
    }

    fn send(&mut self) {
        if self.chat.is_empty() || self.convo().map_or(false, |c| c.sending) {
            return;
        }
        let body = self.draft().trim().to_string();
        if body.is_empty() {
            return;
        }
        self.draft().clear();
        self.back = 0;
        imsg::reply(body);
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
        let s: String = s.chars().filter(|c| !c.is_control() || *c == '\n').collect();
        match self.focus {
            Focus::Search => {
                self.search.push_str(&s.replace('\n', " "));
                self.skip = 0;
            }
            Focus::Draft if !self.chat.is_empty() => self.draft().push_str(&s),
            Focus::Draft => {}
        }
        self.dirty = true;
    }

    fn key(&mut self, k: Key) {
        let is = |codes: &[u32]| codes.contains(&k.code);
        if k.ctrl && is(&[keys::Q, keys::W]) {
            self.exit = true;
        } else if k.ctrl && is(&[keys::F, keys::K]) {
            self.focus = Focus::Search;
        } else if k.ctrl && is(&[keys::V]) {
            self.paste();
        } else if (k.ctrl || k.alt) && is(&[keys::UP, keys::DOWN]) {
            self.step(if is(&[keys::UP]) { -1 } else { 1 });
        } else if is(&[keys::TAB]) {
            self.focus = if self.focus == Focus::Search { Focus::Draft } else { Focus::Search };
        } else if is(&[keys::PAGEUP]) {
            self.back += 5;
        } else if is(&[keys::PAGEDOWN]) {
            self.back = self.back.saturating_sub(5);
        } else if is(&[keys::ESC]) {
            if self.focus == Focus::Search {
                self.search.clear();
                self.focus = Focus::Draft;
            } else if !self.chat.is_empty() {
                self.draft().clear();
            }
        } else if is(&[keys::ENTER, keys::KPENTER]) {
            match self.focus {
                // The first match, and on to typing in it.
                Focus::Search => {
                    if let Some(g) = self.shown().first().map(|t| t.thread.clone()) {
                        self.select(g);
                    }
                    self.search.clear();
                    self.focus = Focus::Draft;
                }
                Focus::Draft if k.shift => self.type_text("\n"),
                Focus::Draft => self.send(),
            }
        } else if is(&[keys::BACKSPACE]) {
            let s = match self.focus {
                Focus::Search => &mut self.search,
                Focus::Draft => {
                    if self.chat.is_empty() {
                        return;
                    }
                    self.drafts.entry(self.chat.clone()).or_default()
                }
            };
            if k.ctrl {
                // A word: trailing spaces, then up to the next.
                let t = s.trim_end().len();
                let keep = s[..t].rfind(char::is_whitespace).map_or(0, |i| i + 1);
                s.truncate(keep);
            } else {
                s.pop();
            }
        } else if let Some(c) = k.ch {
            if !k.ctrl && !k.alt && !k.logo && !c.is_control() {
                self.type_text(&c.to_string());
            }
        }
        self.dirty = true;
    }

    fn click(&mut self, id: &str) {
        match id {
            "search" => self.focus = Focus::Search,
            "draft" => self.focus = Focus::Draft,
            "newest" => self.back = 0,
            "send" => self.send(),
            _ => {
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

    fn render(&mut self) {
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

    fn draw(&mut self, pm: &mut Canvas) {
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        let now = now();
        let shown: Vec<Thread> = self.shown().into_iter().cloned().collect();
        self.rows = shown.iter().map(|t| t.thread.clone()).collect();
        let visible = ((h - LIST_TOP) / ROW).floor().max(1.0) as usize;
        self.skip = self.skip.min(shown.len().saturating_sub(visible));
        let convo = self.convo().cloned();
        let thread = self.st.threads.iter().find(|t| t.thread == self.chat).cloned();
        let draft = self.drafts.get(&self.chat).cloned().unwrap_or_default();
        let (up, set, focus, skip, search, chat) = (self.st.up, self.set, self.focus, self.skip, self.search.clone(), self.chat.clone());

        let mut ui = Ui::new(Some(pm), &mut self.text, 0.0, 0.0, w, self.at);
        ui.paint(|pm, _| {
            fill(pm, 0.0, 0.0, SIDE, h, MANTLE);
            fill(pm, SIDE, 0.0, w - SIDE, h, BASE);
            fill(pm, SIDE, 0.0, 1.0, h, CRUST);
        });

        // ---- the list ----
        ui.paint(|pm, _| dots::text(pm, PAD + 2.0, 24.0, "MESSAGES", TEXT, GLOW, 1));
        // Reachable: a green bead; the Mac away: a hollow one.
        let (bx, by) = (SIDE - PAD - 8.0, 30.0);
        ui.paint(|pm, _| {
            if up {
                rrect(pm, bx, by, 8.0, 8.0, 4.0, GREEN);
            } else {
                rrect_border(pm, bx, by, 8.0, 8.0, 4.0, OVERLAY1);
            }
        });
        let (sx, sy, sw) = (PAD, 62.0, SIDE - 2.0 * PAD);
        ui.paint(|pm, _| {
            rrect(pm, sx, sy, sw, 34.0, 10.0, TEXT.a(0.05));
            rrect_border(pm, sx, sy, sw, 34.0, 10.0, if focus == Focus::Search { MAUVE.a(0.45) } else { TEXT.a(0.07) });
        });
        if search.is_empty() {
            ui.label(sx + 14.0, sy + 8.0, "Search", Style::new(13.0, OVERLAY0), None);
        } else {
            ui.label(sx + 12.0, sy + 8.0, &search, Style::new(13.0, TEXT), Some(sw - 24.0));
        }
        if focus == Focus::Search {
            let tw = if search.is_empty() { 0.0 } else { ui.measure(&search, Style::new(13.0, TEXT), Some(sw - 24.0)).0 };
            let cx = sx + 12.0 + tw + if search.is_empty() { 1.0 } else { 1.0 };
            ui.paint(|pm, _| fill(pm, cx, sy + 9.0, 2.0, 16.0, MAUVE));
        }
        ui.hit(sx, sy, sw, 34.0, "search");

        if !set {
            ui.label(PAD, LIST_TOP + 8.0, "iMessage isn't set up on this machine (~/.local/state/dotshell/bluebubbles.json).", Style::new(12.0, OVERLAY1).lines(4), Some(SIDE - 2.0 * PAD));
        } else if shown.is_empty() {
            let msg = if !up && self.st.threads.is_empty() { "Can't reach the Mac" } else if !search.is_empty() { "Nothing matches" } else { "No conversations" };
            ui.label(PAD + 2.0, LIST_TOP + 8.0, msg, Style::new(13.0, OVERLAY1), None);
        }
        for (i, t) in shown.iter().enumerate().skip(skip).take(visible + 1) {
            let y = LIST_TOP + (i - skip) as f32 * ROW;
            let (rx, rw) = (8.0, SIDE - 16.0);
            let sel = t.thread == chat;
            let hov = ui.hovered(rx, y, rw, ROW - 4.0);
            if sel || hov {
                ui.paint(|pm, _| rrect(pm, rx, y, rw, ROW - 4.0, 12.0, if sel { SURFACE0.a(0.75) } else { TEXT.a(0.04) }));
            }
            let when = short_when(t.when, now);
            let ww = if when.is_empty() { 0.0 } else { ui.measure(&when, Style::new(11.0, OVERLAY1), None).0 };
            let nx = rx + 14.0;
            let name_w = rw - 28.0 - ww - 8.0;
            let mut ns = Style::new(14.0, TEXT);
            ns.bold = t.unread;
            ui.label(nx, y + 10.0, &t.name, ns, Some(name_w));
            ui.label(rx + rw - 14.0 - ww, y + 12.0, &when, Style::new(11.0, if t.unread { BLUE } else { OVERLAY1 }), None);
            let pw = rw - 28.0 - if t.unread { 16.0 } else { 0.0 };
            ui.label(nx, y + 31.0, &t.preview, Style::new(12.5, if t.unread { SUBTEXT1 } else { SUBTEXT0 }), Some(pw));
            if t.unread {
                let (ux, uy) = (rx + rw - 14.0 - 8.0, y + 35.0);
                ui.paint(|pm, _| rrect(pm, ux, uy, 8.0, 8.0, 4.0, BLUE));
            }
            ui.hit(rx, y, rw, ROW - 4.0, format!("chat{i}"));
        }
        if shown.len() > skip + visible {
            // More below: a short rule at the foot of the list.
            ui.paint(|pm, _| fill(pm, SIDE / 2.0 - 16.0, h - 6.0, 32.0, 2.0, OVERLAY0.a(0.5)));
        }

        // ---- the conversation ----
        let (x0, mw) = (SIDE + 1.0, w - SIDE - 1.0);
        let Some(t) = thread else {
            let msg = if set { "PICK A CONVERSATION" } else { "MESSAGES" };
            let tw = dots::text_w(msg);
            ui.paint(|pm, _| dots::text(pm, x0 + ((mw - tw) / 2.0).round(), (h / 2.0 - 12.0).round(), msg, OVERLAY0, 0.0, 1));
            drop(ui);
            return;
        };
        ui.label(x0 + 26.0, 22.0, &t.name, Style::new(18.0, TEXT), Some(mw - 52.0));
        ui.paint(|pm, _| fill(pm, x0, 64.0, mw, 1.0, SURFACE0.a(0.6)));

        let fy = h - 18.0 - FIELD;
        let (fx, fw) = (x0 + 22.0, mw - 44.0);
        let top = 76.0;
        let room = fy - 14.0 - top;
        let bubble = (mw * 0.62).clamp(240.0, 560.0);
        let body = Style::new(14.0, TEXT).lines(60);
        const GAP: f32 = 6.0;
        const STAMP: f32 = 26.0;
        ui.hit(x0, top, mw, room, "msgs");
        match &convo {
            None => {
                let tw = ui.measure("…", Style::new(16.0, OVERLAY1), None).0;
                ui.label(x0 + (mw - tw) / 2.0, top + room / 2.0, "…", Style::new(16.0, OVERLAY1), None);
            }
            Some(c) => {
                let n = c.messages.len();
                self.back = self.back.min(n.saturating_sub(1));
                let last = n - self.back.min(n);
                let stamped = |i: usize| c.messages[i].when > 0 && (i == 0 || c.messages[i].when - c.messages[i - 1].when > 3600);
                let mut shown_m = vec![];
                let mut used = 0.0;
                for i in (0..last).rev() {
                    let m = &c.messages[i];
                    let (tw, th) = ui.measure(&m.body, body, Some(bubble - 28.0));
                    let bh = th + 16.0;
                    let extra = if stamped(i) { STAMP } else { 0.0 };
                    if used + bh + GAP + extra > room && !shown_m.is_empty() {
                        break;
                    }
                    used += bh + GAP + extra;
                    shown_m.push((i, tw, bh));
                }
                shown_m.reverse();
                if n == 0 {
                    let msg = "No messages yet";
                    let tw = ui.measure(msg, Style::new(13.0, OVERLAY1), None).0;
                    ui.label(x0 + (mw - tw) / 2.0, top + room / 2.0, msg, Style::new(13.0, OVERLAY1), None);
                }
                let mut by = top + room - used;
                for (i, tw, bh) in shown_m.iter().copied() {
                    let m = &c.messages[i];
                    if stamped(i) {
                        let s = crate::panels::phone::stamp(m.when, now);
                        let sw = ui.measure(&s, Style::new(11.0, OVERLAY0), None).0;
                        ui.label(x0 + ((mw - sw) / 2.0).round(), by + 5.0, &s, Style::new(11.0, OVERLAY0), None);
                        by += STAMP;
                    }
                    let bw = (tw + 28.0).min(bubble);
                    let bx = if m.outgoing { x0 + mw - 24.0 - bw } else { x0 + 24.0 };
                    let (bg, edge) = if m.outgoing { (MAUVE.a(0.22), MAUVE.a(0.32)) } else { (TEXT.a(0.06), TEXT.a(0.10)) };
                    ui.paint(|pm, _| {
                        rrect(pm, bx, by, bw, bh, 14.0, bg);
                        rrect_border(pm, bx, by, bw, bh, 14.0, edge);
                    });
                    ui.label(bx + 14.0, by + 8.0, &m.body, body, Some(bubble - 28.0));
                    by += bh + GAP;
                }
                if shown_m.first().map_or(false, |s| s.0 > 0) {
                    ui.paint(|pm, _| fill(pm, x0 + mw / 2.0 - 16.0, top, 32.0, 2.0, OVERLAY0.a(0.5)));
                }
                if self.back > 0 {
                    let (dw, dh) = (32.0, 24.0);
                    let (dx, dy) = (x0 + mw - 24.0 - dw, top + room - dh);
                    ui.paint(|pm, _| rrect(pm, dx, dy, dw, dh, 12.0, SURFACE0));
                    ui.label(dx + 11.0, dy + 3.0, "↓", Style::new(14.0, TEXT), None);
                    ui.hit(dx, dy, dw, dh, "newest");
                }
            }
        }

        // ---- the reply line ----
        let sending = convo.as_ref().map_or(false, |c| c.sending);
        let error = convo.as_ref().map(|c| c.error.clone()).unwrap_or_default();
        ui.paint(|pm, _| {
            rrect(pm, fx, fy, fw, FIELD, 12.0, TEXT.a(0.05));
            rrect_border(pm, fx, fy, fw, FIELD, 12.0, if !error.is_empty() { RED.a(0.5) } else if focus == Focus::Draft { MAUVE.a(0.45) } else { TEXT.a(0.07) });
        });
        let ty = fy + (FIELD - 19.0) / 2.0;
        let tw = if sending {
            ui.label(fx + 14.0, ty, "Sending…", Style::new(14.0, OVERLAY1), None);
            None
        } else if draft.is_empty() && !error.is_empty() {
            ui.label(fx + 14.0, ty, &error, Style::new(13.0, RED), Some(fw - 28.0));
            None
        } else if draft.is_empty() {
            ui.label(fx + 18.0, ty, "iMessage", Style::new(14.0, OVERLAY0), None);
            Some(0.0)
        } else {
            // One line: the end of a long draft stays in view.
            let flat = draft.replace('\n', " ⏎ ");
            let n = flat.chars().count();
            let tail: String = flat.chars().skip(n.saturating_sub(120)).collect();
            Some(ui.label(fx + 14.0, ty, &tail, Style::new(14.0, TEXT), Some(fw - 28.0 - 30.0)).0)
        };
        if let (Some(tw), Focus::Draft) = (tw, focus) {
            let cx = fx + 14.0 + tw + 1.0;
            ui.paint(|pm, _| fill(pm, cx, fy + 11.0, 2.0, FIELD - 22.0, MAUVE));
        }
        if !draft.trim().is_empty() && !sending {
            // A send dot at the end of the line, for the mouse.
            let (cx, cy) = (fx + fw - 30.0, fy + (FIELD - 22.0) / 2.0);
            ui.paint(|pm, _| rrect(pm, cx, cy, 22.0, 22.0, 11.0, MAUVE));
            ui.label(cx + 6.0, cy + 1.0, "↑", Style::new(14.0, CRUST), None);
            ui.hit(cx, cy, 22.0, 22.0, "send");
        }
        ui.hit(fx, fy, fw - 36.0, FIELD, "draft");
        let hits = std::mem::take(&mut ui.hits);
        drop(ui);
        self.hits = hits;
    }

    /// Reads the clipboard's text through a pipe and types it where the caret is.
    fn paste(&mut self) {
        let Some(offer) = self.data_device.as_ref().and_then(|d| d.data().selection_offer()) else { return };
        let want = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "STRING", "TEXT"];
        let Some(mime) = offer.with_mime_types(|m| want.iter().find(|w| m.iter().any(|x| x == *w)).map(|w| w.to_string())) else { return };
        let Ok(pipe) = offer.receive(mime) else { return };
        let fd: std::os::fd::OwnedFd = pipe.into();
        unsafe {
            let flags = libc::fcntl(std::os::fd::AsRawFd::as_raw_fd(&fd), libc::F_GETFL);
            libc::fcntl(std::os::fd::AsRawFd::as_raw_fd(&fd), libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
        let mut got: Vec<u8> = vec![];
        let src = smithay_client_toolkit::reexports::calloop::generic::Generic::new(fd, smithay_client_toolkit::reexports::calloop::Interest::READ, smithay_client_toolkit::reexports::calloop::Mode::Level);
        let _ = self.lp.insert_source(src, move |_, fd, m: &mut Msgs| {
            let mut buf = [0u8; 8192];
            loop {
                let n = unsafe { libc::read(std::os::fd::AsRawFd::as_raw_fd(&**fd), buf.as_mut_ptr() as *mut _, buf.len()) };
                if n > 0 {
                    if got.len() < 64 * 1024 {
                        got.extend_from_slice(&buf[..n as usize]);
                    }
                    continue;
                }
                if n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::WouldBlock {
                    return Ok(smithay_client_toolkit::reexports::calloop::PostAction::Continue);
                }
                break;
            }
            let text = String::from_utf8_lossy(&got).into_owned();
            m.type_text(&text);
            m.render();
            Ok(smithay_client_toolkit::reexports::calloop::PostAction::Remove)
        });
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
                    // Redraw only when what's under the pointer changes.
                    let id = self.hit_at(x, y).unwrap_or_default();
                    if id != self.hover {
                        let shape = match id.as_str() {
                            "search" | "draft" => Shape::Text,
                            "" | "msgs" => Shape::Default,
                            _ => Shape::Pointer,
                        };
                        if let Some(s) = &self.shape {
                            s.set_shape(self.enter_serial, shape);
                        }
                        self.hover = id;
                        self.dirty = true;
                    }
                }
                PointerEventKind::Press { button, .. } if button == crate::view::BTN_LEFT => {
                    if let Some(id) = self.hit_at(x, y) {
                        self.click(&id);
                    }
                }
                PointerEventKind::Axis { vertical, .. } => {
                    let v = if vertical.discrete != 0 { vertical.discrete as f64 * 120.0 } else { vertical.absolute * 12.0 };
                    self.turned -= v;
                    while self.turned.abs() >= 120.0 {
                        let up = self.turned > 0.0;
                        self.turned -= if up { 120.0 } else { -120.0 };
                        if x < SIDE {
                            self.skip = if up { self.skip.saturating_sub(1) } else { self.skip + 1 };
                        } else {
                            self.back = if up { self.back + 1 } else { self.back.saturating_sub(1) };
                        }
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
            E::Leave { .. } => m.stop_repeat(),
            E::Modifiers { mods_depressed, mods_latched, mods_locked, group, .. } => m.kbd.modifiers(mods_depressed, mods_latched, mods_locked, group),
            E::RepeatInfo { rate, delay } => {
                m.kbd.rate = rate;
                m.kbd.delay = delay;
            }
            E::Key { key, state, .. } => {
                m.stop_repeat();
                if state == WEnum::Value(wl_keyboard::KeyState::Pressed) {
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
    fn enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_data_device::WlDataDevice, _: f64, _: f64, _: &wl_surface::WlSurface) {}
    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_data_device::WlDataDevice) {}
    fn motion(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_data_device::WlDataDevice, _: f64, _: f64) {}
    fn selection(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_data_device::WlDataDevice) {}
    fn drop_performed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_data_device::WlDataDevice) {}
}

impl DataOfferHandler for Msgs {
    fn source_actions(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &mut DragOffer, _: wl_data_device_manager::DndAction) {}
    fn selected_action(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &mut DragOffer, _: wl_data_device_manager::DndAction) {}
}

impl DataSourceHandler for Msgs {
    fn accept_mime(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_data_source::WlDataSource, _: Option<String>) {}
    fn send_request(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_data_source::WlDataSource, _: String, _: WritePipe) {}
    fn cancelled(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_data_source::WlDataSource) {}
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
