// dotshell: the desktop shell as one small native process. Layer surfaces
// drawn into shared memory on the CPU, only when something they show
// changes. Facts come from the services themselves (Hyprland's socket,
// D-Bus, the PulseAudio protocol, kernel uevents), not from helper programs.
//
//   dotshell             run the shell
//   dotshell msg ...     tell the running shell something (keybinds)
//   dotshell dialog ...  ask a yes/no question as a toast (tether-dialog's stand-in)
//   dotshell --bench     time one bar render
//   dotshell --shot <what> <out.png>   draw a surface offscreen from demo data
//   dotshell lock        lock the session (its own process and loop)
mod lock;

/// A line for the log. The one that Rust has ends the program when it cannot
/// be written: a full disk took the whole shell along.
macro_rules! eprintln {
    ($($t:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr(), $($t)*);
    }};
}

#[cfg(test)]
mod ape;
mod app;
mod art;
mod audio;
mod bar;
mod bench;
mod blind;
mod bt;
mod bus;
mod cards;
mod calendar;
mod cheats;
mod coffee;
mod chime;
mod contact;
mod cut;
mod body;
mod dbus;
mod displays;
mod film;
mod hints;
mod github;
mod gfx;
mod grab;
mod ics;
mod idle;
mod imsg;
mod ipc;
mod kbd;
mod keybed;
mod media;
mod net;
mod night;
mod machine;
mod notifs;
mod notify;
mod osd;
mod join;
mod launcher;
mod lock_notify;
mod messages;
mod panels;
mod phone;
mod pilot;
mod pocket;
mod privacy;
mod pw;
mod sand;
mod shot;
mod sources;
mod state;
mod sticks;
mod take;
mod theme;
mod timer;
mod tip;
mod toasts;
mod ui;
mod view;
mod warn;
mod weather;
mod when;
mod words;

use app::App;
use smithay_client_toolkit::reexports::{
    calloop::{
        channel::{self, Event as ChanEvent},
        generic::Generic,
        timer::{TimeoutAction, Timer},
        EventLoop, Interest, Mode, PostAction,
    },
    calloop_wayland_source::WaylandSource,
    client::{globals::registry_queue_init, Connection},
};
use std::io::Read;
use std::time::Duration;

/// Where views' asks for services go.
pub struct Services {
    pub bus: async_channel::Sender<dbus::Ask>,
    pub audio: std::sync::mpsc::Sender<audio::Ask>,
    pub net: async_channel::Sender<net::Ask>,
    pub bt: async_channel::Sender<bt::Ask>,
    pub media: async_channel::Sender<media::Ask>,
    pub notify: async_channel::Sender<notify::Ask>,
    pub launcher: std::sync::mpsc::Sender<launcher::Ask>,
}

enum Msg {
    Fact(dbus::Fact),
    Sound(audio::Sound),
    Net(net::Net),
    Bt(bt::Bt),
    Media(media::Media),
    Weather(Option<weather::Forecast>),
    Calendar(calendar::Fetched),
    Github(Option<String>),
    Machine(machine::Fact),
    Body(String),
    Phone(phone::Phone),
    Imsg(imsg::Imsg),
    /// Something fetched is there to be drawn.
    Fetched,
    Notify(notify::Fact),
    Launcher(launcher::Fact),
}

/// The compositor's connection broke. A desktop without its bar is worse than
/// one whose bar blinks: starts over, but not again and again. (If the
/// compositor is gone, that ends as it starts.)
fn again(started: std::time::Instant, e: &dyn std::fmt::Display) -> ! {
    use std::os::unix::process::CommandExt;
    eprintln!("dotshell: {e}");
    if started.elapsed() > Duration::from_secs(20) {
        let mut args = std::env::args_os();
        let me = args.next().unwrap_or_else(|| "dotshell".into());
        eprintln!("dotshell: starts over: {}", std::process::Command::new(me).args(args).exec());
    }
    std::process::exit(1)
}

/// How a crash is told: where, but not with what if that was put together
/// there: a clip or a notification may be in it. For the same reason no
/// picture of the memory is left on the disk.
fn last_words() {
    std::panic::set_hook(Box::new(|p| {
        let what = p.payload().downcast_ref::<&'static str>().copied().unwrap_or("(its words are left out)");
        let at = p.location().map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column())).unwrap_or_default();
        eprintln!("dotshell: crashed at {at}: {what}");
    }));
    unsafe {
        let mut most: libc::rlimit = std::mem::zeroed();
        if libc::getrlimit(libc::RLIMIT_CORE, &mut most) == 0 {
            most.rlim_cur = 0;
            libc::setrlimit(libc::RLIMIT_CORE, &most);
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    // Before any thread: it may set the Vulkan loader's driver filter.
    #[cfg(feature = "gpu")]
    gfx::gpu::pick_drivers();
    match args.get(1).map(|s| s.as_str()) {
        Some("msg") => std::process::exit(ipc::send(&args[2..])),
        Some("dialog") => std::process::exit(ipc::dialog(&args[2..])),
        Some("--bench") => return bar::bench(),
        Some("--capture") => return privacy::watch(),
        Some("--shot") if args.len() == 4 => std::process::exit(shot::run(&args[2], &args[3])),
        Some("--play") if args.len() == 4 => std::process::exit(shot::play::run(&args[2], &args[3])),
        Some("--hold") => return dbus::second(),
        Some("--codes") => std::process::exit(words::code::run()),
        Some("--read") if args.len() > 2 => std::process::exit(words::run(&args[2], args.get(3).and_then(|k| k.parse().ok()).unwrap_or(1.0))),
        #[cfg(feature = "gpu")]
        Some("--gpu-probe") => std::process::exit(gfx::probe::run()),
        _ => {}
    }
    // musl looks for zones only in fixed places; honour TZDIR (as on NixOS
    // sessions that set TZ by name) by handing it the file itself.
    if let (Ok(tz), Ok(dir)) = (std::env::var("TZ"), std::env::var("TZDIR")) {
        let file = std::path::Path::new(&dir).join(tz.trim_start_matches(':'));
        if !tz.starts_with('/') && file.exists() {
            std::env::set_var("TZ", file);
        }
    }
    // Before the lock as well: what is typed there is in its memory.
    last_words();
    if args.get(1).map(|s| s.as_str()) == Some("lock") {
        std::process::exit(lock::run());
    }
    if args.get(1).map(|s| s.as_str()) == Some("timer") {
        std::process::exit(sand::run(&args[2..]));
    }
    if args.get(1).map(|s| s.as_str()) == Some("messages") {
        std::process::exit(messages::run(&args[2..]));
    }
    // One shell per display: a second would draw a second bar and could not
    // take the command socket.
    if std::os::unix::net::UnixStream::connect(ipc::path()).is_ok() {
        eprintln!("dotshell is already running");
        std::process::exit(0);
    }
    // One heap for all threads: only of that one is the top given back
    // (App::shrink, words/), and a thread's own would keep 15 MB of a reading.
    #[cfg(target_env = "gnu")]
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, 1);
    }

    let conn = match Connection::connect_to_env() {
        Ok(conn) => conn,
        // Nothing to draw on, as from a plain console: not a crash.
        Err(e) => {
            eprintln!("dotshell: no Wayland display to draw on ({e})");
            std::process::exit(1);
        }
    };
    let (globals, queue) = registry_queue_init::<App>(&conn).expect("registry");
    let qh = queue.handle();
    let mut lp: EventLoop<'static, App> = EventLoop::try_new().expect("event loop");
    let h = lp.handle();
    WaylandSource::new(conn.clone(), queue).insert(h.clone()).expect("wayland source");

    // One connection per bus, shared by every service.
    bus::open();
    let (tx, rx) = channel::channel::<Msg>();
    let t = tx.clone();
    let bus = dbus::start(move |f| {
        let _ = t.send(Msg::Fact(f));
    });
    let t = tx.clone();
    let audio = audio::start(move |snd| {
        let _ = t.send(Msg::Sound(snd));
    });
    let t = tx.clone();
    let net = net::start(move |n| {
        let _ = t.send(Msg::Net(n));
    });
    let t = tx.clone();
    let bt = bt::start(move |b| {
        let _ = t.send(Msg::Bt(b));
    });
    let t = tx.clone();
    let media = media::start(move |m| {
        let _ = t.send(Msg::Media(m));
    });
    let t = tx.clone();
    let kept = notifs::Notifs::kept();
    let notify = notify::start(kept.next(), move |f| {
        let _ = t.send(Msg::Notify(f));
    });
    let t = tx.clone();
    let launcher = launcher::service::start(move |f| {
        let _ = t.send(Msg::Launcher(f));
    });
    // Read the applications now, so the first open has them.
    let _ = launcher.send(launcher::Ask::LoadApps);
    let mut app = App::new(&globals, qh, h.clone(), Services { bus, audio, net, bt, media, notify, launcher });
    #[cfg(feature = "gpu")]
    app.start_gpu(&conn);
    app.st.launcher = launcher::Data::load();
    app.st.notifs = kept;
    warn::start(&mut app);
    timer::load(&mut app.st);
    contact::hand::wipe();
    take::child::leftovers();
    let t = tx.clone();
    weather::start(move |f| {
        let _ = t.send(Msg::Weather(f));
    });
    let t = tx.clone();
    calendar::start(&mut app.st, move |f| {
        let _ = t.send(Msg::Calendar(f));
    });
    let t = tx.clone();
    github::start(&mut app.st, move |f| {
        let _ = t.send(Msg::Github(f));
    });
    let t = tx.clone();
    machine::start(&mut app.st, move |f| {
        let _ = t.send(Msg::Machine(f));
    });
    let t = tx.clone();
    body::start(move |f| {
        let _ = t.send(Msg::Body(f));
    });
    let t = tx.clone();
    phone::start(move |f| {
        let _ = t.send(Msg::Phone(f));
    });
    let t = tx.clone();
    imsg::start(move |f| {
        let _ = t.send(Msg::Imsg(f));
    });

    let t = tx.clone();
    messages::inset::start(move || {
        let _ = t.send(Msg::Fetched);
    });

    // First facts.
    let sys = sources::Sysfs::probe();
    let mut cpu = sources::Cpu::default();
    cpu.sample();
    app.st.bar.time = sources::clock().0;
    app.st.bar.brightness = sys.brightness();
    hypr_spaces(&mut app);
    pilot::begin(&mut app);
    displays::look(&mut app);
    app.st.gaps_out = sources::gaps_out().unwrap_or_default();
    // Fetch the forecast now so the clock's blind has it the first time it opens.
    weather::refresh(&mut app.st);
    body::arm(&mut app);

    h.insert_source(rx, |ev, _, app: &mut App| {
        let ChanEvent::Msg(m) = ev else { return };
        let m = match m {
            Msg::Weather(f) => return weather::apply(app, f),
            Msg::Calendar(f) => return calendar::apply(app, f),
            Msg::Github(f) => {
                github::apply(&mut app.st, f);
                return app.dirty_all();
            }
            Msg::Machine(f) => return machine::apply(app, f),
            Msg::Body(f) => return body::apply(app, f),
            Msg::Phone(f) => return phone::apply(app, f),
            Msg::Fetched => return app.dirty_all(),
            Msg::Imsg(f) => {
                app.st.imsg = f;
                app.st.imsg_rev += 1;
                imsg::twice::settle(app, false);
                let see = app.st.phone.convo.as_ref().map(|c| c.thread.clone()).filter(|_| warn::on_page(app, "Phone"));
                warn::unsent(&mut app.st, see.as_deref());
                phone::merge(&mut app.st);
                return app.dirty_all();
            }
            Msg::Sound(snd) => {
                osd::sound(app, &snd);
                Msg::Sound(snd)
            }
            m => m,
        };
        let d = &mut app.st.bar;
        match m {
            Msg::Fact(f) => match f {
                dbus::Fact::Battery { level, charging } => {
                    d.battery = level;
                    d.charging = charging;
                    warn::charger(app);
                }
                dbus::Fact::Awake(to) => {
                    d.awake = to != dbus::Awake::Off;
                    d.lid = to == dbus::Awake::Super;
                    d.wish = None;
                }
                dbus::Fact::Plugged(on) => {
                    d.plugged = on;
                    if !on {
                        d.hold = None;
                    }
                    warn::charger(app);
                }
            },
            Msg::Sound(snd) => {
                d.volume = snd.volume;
                d.muted = snd.muted;
                app.st.sound = snd;
                warn::sound(&mut app.st);
                warn::unheard(app);
                crate::take::ears(app);
            }
            Msg::Net(n) => {
                d.wifi = n.signal;
                d.wired = n.wired;
                d.vpn = n.vpn_on;
                app.st.net = n;
                warn::net(&mut app.st);
                warn::link(app);
            }
            Msg::Bt(b) => {
                d.bt_present = b.present;
                d.bt_on = b.on;
                d.bt_connected = b.connected();
                app.st.bt = b;
                warn::pairing(&mut app.st);
                warn::gear(&mut app.st);
                warn::apart(app);
            }
            Msg::Media(m) => {
                d.media = m.has;
                d.playing = m.playing;
                media::told(app, m);
            }
            Msg::Notify(f) => match f {
                notify::Fact::Notify(mut n) => {
                    if n.app == "Messages" {
                        n.from = imsg::sender(&app.st.imsg, &n.summary);
                        if n.phone && !app.st.notifs.phoneless {
                            return imsg::twice::phone(app, n);
                        }
                    }
                    pilot::agent(app, &n);
                    app.st.notifs.incoming(n, std::time::Instant::now())
                }
                notify::Fact::Close(id) => {
                    imsg::twice::closed(app, id);
                    app.st.notifs.close(id, notifs::CLOSED)
                }
            },
            Msg::Launcher(launcher::Fact::Noted(text, at)) => warn::noted(&mut app.st, text, at),
            Msg::Launcher(launcher::Fact::Told(what)) => tip::say(app, &what),
            Msg::Launcher(launcher::Fact::Written(at)) => app.handle(launcher::to_note(&at), None),
            Msg::Launcher(f) => app.st.launcher.apply(f),
            // Handled above.
            _ => {}
        }
        machine::battery_seen(app);
        warn::battery(&mut app.st);
        app.dirty_all();
    })
    .unwrap();

    // Who is capturing what (privacy dots), and the keyboard light (OSD).
    privacy::start(&h);
    osd::start(&h);
    sticks::start(&h);

    // `dotshell msg`.
    if let Some(listener) = ipc::listen() {
        h.insert_source(Generic::new(listener, Interest::READ, Mode::Level), |_, l, app: &mut App| {
            while let Ok((stream, _)) = l.accept() {
                if let Some(line) = ipc::read(&stream) {
                    // A dialog answers later, when it is answered.
                    if let Some(q) = line.strip_prefix("dialog ") {
                        app.dialog(q, stream);
                        continue;
                    }
                    // So does a screenshot: once the screens are frozen.
                    if line == "shot" {
                        cut::off(app);
                        contact::capture::ask(app, stream, contact::What::Picture);
                        continue;
                    }
                    // The picture just taken, to be drawn on; or one for that.
                    if line == "mark" {
                        cut::off(app);
                        if contact::mark(app) {
                            ipc::reply(&stream, "ok");
                        } else {
                            contact::capture::ask(app, stream, contact::What::Marked);
                        }
                        continue;
                    }
                    if line == "pick" {
                        cut::off(app);
                        contact::capture::ask(app, stream, contact::What::Colour);
                        continue;
                    }
                    // The same to film; and what is being filmed ends.
                    if line == "take" {
                        cut::off(app);
                        if take::end(app) {
                            ipc::reply(&stream, "ok");
                        } else {
                            take::hush(app);
                            contact::capture::ask(app, stream, contact::What::Film);
                        }
                        continue;
                    }
                    // (A path is what it is, whatever spaces are in it.)
                    if let Some(path) = line.strip_prefix("mark ") {
                        let focused = app.st.bar.focused.clone();
                        contact::file::mark(app, path, &focused);
                        ipc::reply(&stream, "ok");
                        continue;
                    }
                    let words: Vec<String> = line.split_whitespace().map(String::from).collect();
                    let reply = app.command(&words);
                    ipc::reply(&stream, &reply);
                }
            }
            Ok(PostAction::Continue)
        })
        .unwrap();
    }

    hypr_events(&mut app);

    // Kernel uevents: the backlight announces every change, keys included.
    if let Some(fd) = sources::uevents() {
        h.insert_source(Generic::new(fd, Interest::READ, Mode::Level), move |_, fd, app: &mut App| {
            let mut buf = [0u8; 4096];
            let mut light = false;
            loop {
                let n = unsafe { libc::recv(std::os::fd::AsRawFd::as_raw_fd(&**fd), buf.as_mut_ptr() as *mut _, buf.len(), 0) };
                if n <= 0 {
                    break;
                }
                light |= buf[..n as usize].windows(20).any(|w| w == b"SUBSYSTEM=backlight\0");
            }
            // Not while our own change is still echoing back (scrolling would
            // jitter); the OSD shows the level we set.
            if light && held(app) {
                osd::show(app, osd::What::Brightness, app.st.bar.brightness, false);
            } else if light {
                let b = sources::Sysfs::probe().brightness();
                let pct = |v: f32| (v * 100.0).round() as i32;
                if pct(b) != pct(app.st.bar.brightness) && app.st.bar.brightness >= 0.0 {
                    osd::show(app, osd::What::Brightness, b, false);
                }
                app.st.bar.brightness = b;
                app.dirty_all();
            }
            Ok(PostAction::Continue)
        })
        .unwrap();
    }

    // Clock: check every couple of seconds, redraw on the minute. Timers stop
    // while the machine sleeps, so waiting a whole minute would show the time
    // it went to sleep for up to a minute after waking.
    h.insert_source(Timer::from_duration(Duration::from_secs(sources::clock().1.min(2))), |_, _, app: &mut App| {
        // (Landed elsewhere: everything by the clock of that place.)
        if let Some((was, is)) = when::rezoned() {
            calendar::rezone(app, &was, &is);
            weather::rezone(app);
            app.dirty_all();
        }
        let (t, next) = sources::clock();
        if t != app.st.bar.time {
            app.st.bar.time = t;
            // Ages and the day ribbon move on the minute too.
            app.st.notifs.minute();
            app.dirty_all();
        }
        app.st.notifs.keep();
        // A running timer rides on this check rather than waking on its own.
        timer::tick(app);
        night::tick(app);
        // A lock nobody told us of (no lock-notify): no print outlives it.
        if (contact::hand::any(app) || app.shot.is_some()) && idle::locked() {
            contact::purge(app);
        }
        if app.wins.iter().any(|w| w.kind == app::Kind::Sheet) && idle::locked() {
            pocket::off(app);
        }
        if cut::any(app) && idle::locked() {
            cut::off(app);
        }
        // So do calendar fetches (every 15 minutes) and the bar's soon dot,
        // and the forecast's (every 30).
        calendar::tick(app);
        weather::tick(app);
        TimeoutAction::ToDuration(Duration::from_secs(next.min(2)))
    })
    .unwrap();
    // Processor threads, for the system page (machine::tick redraws it).
    h.insert_source(Timer::from_duration(Duration::from_secs(2)), move |_, _, app: &mut App| {
        if let Some(l) = cpu.sample() {
            app.st.bar.cores = l;
            app.st.machine.threads.clone_from(&cpu.threads);
        }
        // The Sys dropdown's history accumulates whether or not it is open.
        machine::tick(app, cpu.total);
        TimeoutAction::ToDuration(Duration::from_secs(2))
    })
    .unwrap();
    // On AC the bar's live things breathe: a few frames a second, bars only
    // (and frames that come out the same are not sent). On battery this
    // only looks in now and then, and the bar draws nothing between events.
    h.insert_source(Timer::from_duration(Duration::from_millis(150)), |_, _, app: &mut App| {
        let b = &app.st.bar;
        // (Nor behind the lock.)
        if !(b.charging || b.battery < 0.0) || idle::locked() {
            return TimeoutAction::ToDuration(Duration::from_secs(5));
        }
        for w in app.wins.iter_mut().filter(|w| w.kind == app::Kind::Bar) {
            w.dirty = true;
        }
        TimeoutAction::ToDuration(Duration::from_millis(150))
    })
    .unwrap();
    // Every few minutes one thing on the bar gives a little hop.
    h.insert_source(Timer::from_duration(Duration::from_secs(150)), |_, _, app: &mut App| {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos() as usize);
        app.st.jolt = Some((n % 97, std::time::Instant::now()));
        app.dirty_all();
        TimeoutAction::ToDuration(Duration::from_secs(150 + (n % 150) as u64))
    })
    .unwrap();
    // In case a backlight driver stays quiet.
    h.insert_source(Timer::from_duration(Duration::from_secs(60)), move |_, _, app: &mut App| {
        let b = sys.brightness();
        if b != app.st.bar.brightness && !held(app) {
            app.st.bar.brightness = b;
            app.dirty_all();
        }
        TimeoutAction::ToDuration(Duration::from_secs(60))
    })
    .unwrap();

    // Services that work harder while their dropdown is open hear when it opens and closes.
    let mut was_open: Option<String> = None;
    // Sleeps until something happens or a toast's clock runs out.
    let mut beat = std::time::Instant::now();
    let started = beat;
    let mut wait = None;
    loop {
        if let Err(e) = lp.dispatch(wait, &mut app) {
            take::child::quit(&mut app);
            again(started, &e);
        }
        wait = toasts::tick(&mut app);
        // Services that work harder while their dropdown is open hear when it opens and closes.
        let open = app.st.open.as_ref().map(|o| o.panel.clone());
        if open != was_open {
            let is = |p: &Option<String>, name: &str| p.as_deref() == Some(name);
            if is(&open, "Wifi") != is(&was_open, "Wifi") {
                let _ = app.services.net.try_send(net::Ask::Watch(is(&open, "Wifi")));
            }
            // What's playing sits atop every settings page.
            let settings = |p: &Option<String>| p.as_deref().map_or(false, |n| panels::settings_page(n).is_some());
            if settings(&open) != settings(&was_open) {
                let _ = app.services.media.try_send(media::Ask::Watch(settings(&open)));
            }
            was_open = open;
        }
        // Only the visible playing deck needs a pulse between MPRIS events.
        if app.st.media.has && app.st.media.playing && was_open.as_deref().and_then(panels::settings_page).is_some() {
            let now = std::time::Instant::now();
            if now >= beat {
                for w in app.wins.iter_mut().filter(|w| w.kind == app::Kind::Panel) {
                    w.dirty = true;
                }
                beat = now + Duration::from_millis(83);
            }
            let delay = beat.saturating_duration_since(now);
            wait = Some(wait.unwrap_or(delay).min(delay));
        }
        app.render();
    }
}

/// Hyprland's event stream: anything about workspaces or monitors means
/// re-read.
fn hypr_events(app: &mut App) -> bool {
    let Some(dir) = sources::hypr_dir() else { return false };
    let Ok(stream) = std::os::unix::net::UnixStream::connect(dir.join(".socket2.sock")) else { return false };
    stream.set_nonblocking(true).ok();
    let mut pending = String::new();
    app.lp.clone().insert_source(Generic::new(stream, Interest::READ, Mode::Level), move |_, s, app: &mut App| {
        let mut buf = [0u8; 8192];
        loop {
            match (&**s).read(&mut buf) {
                Ok(0) => {
                    hypr_back(app, Duration::from_millis(200));
                    return Ok(PostAction::Remove);
                }
                Ok(n) => pending.push_str(&String::from_utf8_lossy(&buf[..n])),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(_) => {
                    hypr_back(app, Duration::from_millis(200));
                    return Ok(PostAction::Remove);
                }
            }
        }
        let (mut changed, mut moved, mut stirred, mut filled, mut looks) = (false, false, false, false, false);
        while let Some(i) = pending.find('\n') {
            let line: String = pending.drain(..=i).collect();
            let (ev, arg) = line.trim_end().split_once(">>").unwrap_or((line.trim_end(), ""));
            stirred |= keybed::stirs(ev);
            looks |= matches!(ev, "fullscreen" | "workspacev2" | "activespecialv2" | "openwindow" | "closewindow" | "moveworkspacev2");
            if matches!(ev, "monitoraddedv2" | "monitorremovedv2" | "monitorremoved" | "configreloaded") {
                displays::stirred(app);
            }
            if matches!(ev, "workspacev2" | "activespecialv2") {
                bench::back(app);
            }
            if ev == "submap" {
                tip::submap(app, !arg.is_empty());
            }
            if matches!(ev, "openwindow" | "activewindowv2") {
                tip::event(app, ev, arg);
            }
            match ev {
                "custom" => {
                    keybed::event(app, ev, arg);
                    cut::event(app, arg);
                }
                "urgent" => {
                    if let Some(id) = sources::window_space(arg) {
                        if !app.st.bar.urgent.contains(&id) {
                            app.st.bar.urgent.push(id);
                        }
                        changed = true;
                    }
                }
                "workspace" | "workspacev2" | "focusedmon" | "focusedmonv2" => {
                    changed = true;
                    moved = true;
                }
                // gaps_out may have changed: the bar follows it.
                "configreloaded" => {
                    app.st.gaps_out = sources::gaps_out().unwrap_or(app.st.gaps_out);
                    changed = true;
                    // (It knows of no key held any more.)
                    cut::leave(app);
                }
                // A dropdown would stay over it, and the bar does not.
                "fullscreen" => filled |= arg == "1",
                "activewindowv2" | "movewindowv2" | "closewindow" => pilot::event(app, ev, arg),
                e if e.starts_with("createworkspace") || e.starts_with("destroyworkspace") || e.starts_with("moveworkspace")
                    || e.starts_with("renameworkspace") || e.starts_with("monitoradded") || e.starts_with("monitorremoved") => changed = true,
                _ => {}
            }
        }
        if changed {
            hypr_spaces(app);
            pilot::refresh(app);
            app.dirty_all();
        }
        if changed || stirred {
            keybed::refresh(app);
        }
        if looks {
            contact::look(app);
            take::look(app);
        }
        // Leaving the workspace closes the dropdown and rolls the blind up.
        if moved || filled {
            app.close_kind(app::Kind::Panel);
        }
        if moved {
            app.roll_up();
        }
        Ok(PostAction::Continue)
    })
    .unwrap();
    true
}

/// It has ended: Hyprland lets go of whoever is slow to read when much
/// happens at once. Listens again, and looks at what was missed. (If
/// Hyprland itself is gone, so is this program.)
fn hypr_back(app: &mut App, wait: Duration) {
    let _ = app.lp.insert_source(Timer::from_duration(wait), move |_, _, app: &mut App| {
        if !hypr_events(app) {
            return TimeoutAction::ToDuration(Duration::from_secs(2));
        }
        // (No key held any more that it knows of: that may have been said.)
        keybed::leave(app);
        cut::leave(app);
        hypr_spaces(app);
        pilot::refresh(app);
        app.dirty_all();
        TimeoutAction::Drop
    });
}

/// Our own backlight change is still settling.
fn held(app: &App) -> bool {
    app.st.brightness_held.map_or(false, |t| t.elapsed() < Duration::from_millis(1500))
}

fn hypr_spaces(app: &mut App) {
    let (ws, active, focused) = sources::workspaces(&app.st.bar.urgent);
    // A workspace you are on is no longer asking for you.
    app.st.bar.urgent.retain(|id| !active.iter().any(|a| a.1 == *id));
    let urgent = app.st.bar.urgent.clone();
    app.st.bar.ws = ws.into_iter().map(|mut w| { w.urgent = urgent.contains(&w.id); w }).collect();
    app.st.bar.active = active;
    app.st.bar.focused = focused;
}
