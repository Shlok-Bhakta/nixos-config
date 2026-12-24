// Pilot Lights: a long command that runs out of sight shows on its
// workspace's number. After 10 s one dot lights under the number, two at a
// minute, three at 5, four at 15, five at an hour. When it ends the number
// turns green, or red if it failed, and stays so until you go there;
// peach is a tool that waits for an answer (`dotshell msg job waiting`).
//
// The shell says when a command starts and ends (the hooks in
// features/zsh), by its process id and nothing else: not what the command
// is. The window is the one that had the focus when Enter was pressed,
// which is the terminal the shell is in, tmux or not. That is checked once
// a command is worth a light (`belongs`): the window's process has to be
// above the shell, or, in tmux, above a client that shows its session. If it is not
// there is no light, rather than one on the wrong workspace.
//
// Nothing ticks: one timer waits for the next dot of all the commands that
// run, a pidfd for a shell that is killed, Hyprland's events for the rest.
use crate::app::App;
use crate::theme::*;
use crate::ui::anim::Fade;
use crate::ui::draw::Rgba;
use smithay_client_toolkit::reexports::calloop::{
    generic::Generic,
    timer::{TimeoutAction, Timer},
    Interest, Mode, PostAction, RegistrationToken,
};
use std::time::{Duration, Instant};

/// When each of the dots lights, in seconds.
pub const STEPS: [u64; 5] = [10, 60, 300, 900, 3600];

/// What a number is lit for; the greater one shows when there are several.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Light {
    Done,
    Waiting,
    Failed,
}

impl Light {
    pub fn color(self) -> Rgba {
        match self {
            Light::Done => GREEN,
            Light::Waiting => PEACH,
            Light::Failed => RED,
        }
    }
}

/// What a workspace's number shows, while the workspace is out of sight.
#[derive(Clone, PartialEq, Debug)]
pub struct Lamp {
    pub space: i64,
    /// Dots under the number (none while it is lit).
    pub dots: u8,
    pub light: Option<Light>,
    /// The window it is lit for (as Hyprland's events have it: no 0x).
    pub window: String,
}

/// How a command started, as the shell knows it.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct How {
    /// It never gets dots, nor a light when it ends (a tool one talks to);
    /// it may still wait for an answer.
    pub quiet: bool,
    /// It was typed ahead, while the one before still ran: Enter was
    /// pressed some time ago, maybe with another window in focus since.
    pub ahead: bool,
    /// The shell is inside tmux.
    pub tmux: bool,
}

#[derive(Debug)]
struct Job {
    /// The shell's process id: a shell runs one command at a time.
    shell: u32,
    window: String,
    /// Its workspace, once the window is known to be the shell's
    /// (Some(None): a scratchpad, which has no number).
    space: Option<Option<i64>>,
    started: Instant,
    how: How,
    light: Option<Light>,
    /// Its window is another tab's behind: not in sight, whatever its
    /// workspace is.
    behind: bool,
    /// Watches for the shell being killed.
    watch: Option<RegistrationToken>,
}

impl Job {
    fn runs(&self) -> bool {
        matches!(self.light, None | Some(Light::Waiting))
    }
    fn dots(&self, now: Instant) -> u8 {
        let s = now.saturating_duration_since(self.started).as_secs();
        if self.how.quiet { 0 } else { STEPS.iter().filter(|t| s >= **t).count() as u8 }
    }
}

#[derive(Default)]
pub struct Pilot {
    jobs: Vec<Job>,
    /// The window in focus.
    pub focus: Option<String>,
    /// The windows that had it, and since when, newest last.
    stays: Vec<(String, Instant)>,
    /// Where one was typing when the pointer came to a notification.
    pub aim: Option<String>,
    /// The window each shell was last seen in, newest last.
    homes: Vec<(u32, String)>,
    timer: Option<RegistrationToken>,
}

/// The focus goes with the pointer: a window that had it for less than this
/// was only on the way.
const PASSING: Duration = Duration::from_millis(600);

/// In the place of a shell, for the lights that are no command's.
const AGENTS: u32 = 0;

/// What T3 Code's notifications are about, by their titles.
fn meant(title: &str) -> Option<Light> {
    match title {
        "Input needed" | "Approval needed" => Some(Light::Waiting),
        "Thread failed" | "Usage limit reached" => Some(Light::Failed),
        "Thread completed" => Some(Light::Done),
        _ => None,
    }
}

/// Shells whose window is remembered (for what is typed ahead there).
const HOMES: usize = 64;

/// Stopped by hand (Ctrl+C), or put aside (Ctrl+Z and its like): 128 + SIGINT,
/// SIGCONT, SIGSTOP, SIGTSTP, SIGTTIN, SIGTTOU.
fn by_hand(code: i32) -> bool {
    matches!(code, 130 | 146..=150)
}

impl Pilot {
    /// A command starts in this shell; whatever ran there has ended. (What
    /// it is lit for stays: one typed ahead starts at once.)
    fn start(&mut self, shell: u32, how: How, now: Instant) -> Option<RegistrationToken> {
        let was = self.drop_job(shell);
        let known = self.homes.iter().position(|h| h.0 == shell).map(|i| self.homes.remove(i).1);
        if let Some(window) = if how.ahead { known } else { self.focus.clone() } {
            self.homes.push((shell, window.clone()));
            if self.homes.len() > HOMES {
                self.homes.remove(0);
            }
            self.jobs.push(Job { shell, window, space: None, started: now, how, light: None, behind: false, watch: None });
        }
        was
    }

    /// Forgets what runs in a shell; its watch, to be let go of.
    fn drop_job(&mut self, shell: u32) -> Option<RegistrationToken> {
        let i = self.jobs.iter().position(|j| j.shell == shell && j.runs())?;
        self.jobs.remove(i).watch
    }

    /// The command ended: its number lights up if it had got a dot and
    /// nobody was looking (`seen`: the workspaces on the screens).
    fn end(&mut self, shell: u32, code: i32, seen: &[i64], now: Instant) -> Option<RegistrationToken> {
        let j = self.jobs.iter_mut().find(|j| j.shell == shell && j.runs())?;
        let away = matches!(j.space, Some(Some(s)) if j.behind || !seen.contains(&s));
        if !away || by_hand(code) || j.dots(now) == 0 {
            return self.drop_job(shell);
        }
        let light = Some(if code == 0 { Light::Done } else { Light::Failed });
        j.light = light;
        let watch = j.watch.take();
        // One light a shell: a failure stays over what went well after it.
        let mut lit = self.jobs.iter().enumerate().filter(|(_, j)| j.shell == shell).map(|(i, j)| (j.light, i));
        if let (Some(a), Some(b)) = (lit.next(), lit.next()) {
            let i = if a.0 > b.0 { b.1 } else { a.1 };
            self.jobs.remove(i);
        }
        watch
    }

    /// Waits for an answer (unless it is in sight).
    fn wait(&mut self, shell: u32, seen: &[i64]) {
        if let Some(j) = self.jobs.iter_mut().find(|j| j.shell == shell && j.runs()) {
            if matches!(j.space, Some(Some(s)) if j.behind || !seen.contains(&s)) {
                j.light = Some(Light::Waiting);
            }
        }
    }

    /// These workspaces are on the screens: their lights go out.
    fn seen(&mut self, spaces: &[i64]) {
        self.jobs.retain_mut(|j| {
            if j.behind || !matches!(j.space, Some(Some(s)) if spaces.contains(&s)) {
                return true;
            }
            if j.light == Some(Light::Waiting) {
                j.light = None;
            }
            j.shell != AGENTS && j.runs()
        });
    }

    /// An agent in this window has come to something: its number says so
    /// until one goes there, as for a command in a terminal.
    /// This window has the focus now.
    fn focused(&mut self, window: &str, now: Instant) {
        self.focus = Some(window.to_string()).filter(|a| !a.is_empty());
        if !window.is_empty() && self.stays.last().is_none_or(|s| s.0 != window) {
            self.stays.push((window.into(), now));
            let old = self.stays.len().saturating_sub(8);
            self.stays.drain(..old);
        }
    }

    /// The window one was in, not one the pointer went over on its way here.
    pub fn typed_in(&self, now: Instant) -> Option<String> {
        let mut until = now;
        for (window, since) in self.stays.iter().rev() {
            if until.saturating_duration_since(*since) >= PASSING {
                return Some(window.clone());
            }
            until = *since;
        }
        None
    }

    fn agent(&mut self, window: &str, space: Option<i64>, light: Light, seen: &[i64], now: Instant) {
        if space.is_none_or(|s| seen.contains(&s)) {
            return;
        }
        // (One light a window, for the one that matters most.)
        if let Some(j) = self.jobs.iter_mut().find(|j| j.shell == AGENTS && j.window == window) {
            j.light = j.light.max(Some(light));
            return;
        }
        self.jobs.push(Job { shell: AGENTS, window: window.into(), space: Some(space), started: now, how: How { quiet: true, ..Default::default() }, light: Some(light), behind: false, watch: None });
    }

    fn moved(&mut self, window: &str, space: Option<i64>) {
        for j in self.jobs.iter_mut().filter(|j| j.window == window && j.space.is_some()) {
            j.space = Some(space);
        }
    }

    /// Whether this shell's window is another tab's behind now.
    fn behind(&mut self, shell: u32, is: bool) {
        self.jobs.iter_mut().filter(|j| j.shell == shell).for_each(|j| j.behind = is);
    }

    /// This window came forward; true if that is news.
    fn front(&mut self, window: &str) -> bool {
        self.jobs.iter_mut().filter(|j| j.window == window).fold(false, |was, j| std::mem::take(&mut j.behind) || was)
    }

    /// The window closed: what ran there has nowhere to be shown.
    fn closed(&mut self, window: &str) -> Vec<RegistrationToken> {
        self.homes.retain(|h| h.1 != window);
        self.stays.retain(|s| s.0 != window);
        let mut watches = vec![];
        self.jobs.retain_mut(|j| {
            if j.window == window {
                watches.extend(j.watch.take());
            }
            j.window != window
        });
        watches
    }

    /// How long until the next dot.
    fn next(&self, now: Instant) -> Option<Duration> {
        let left = |j: &Job| {
            let at = j.started + Duration::from_secs(*STEPS.get(j.dots(now) as usize)?);
            Some(at.saturating_duration_since(now))
        };
        self.jobs.iter().filter(|j| j.runs() && !j.how.quiet).filter_map(left).min()
    }

    /// Whose window has to be made sure of: about to show for the first time.
    fn unsure(&self, now: Instant) -> Vec<u32> {
        self.jobs.iter().filter(|j| j.space.is_none() && j.dots(now) > 0).map(|j| j.shell).collect()
    }

    /// What the numbers show, but for the workspaces on the screens.
    pub fn lamps(&self, seen: &[i64], now: Instant) -> Vec<Lamp> {
        let mut out: Vec<Lamp> = vec![];
        for j in &self.jobs {
            let Some(Some(space)) = j.space else { continue };
            let dots = if j.light.is_some() { 0 } else { j.dots(now) };
            if seen.contains(&space) && !(j.behind && j.light.is_some()) || (dots == 0 && j.light.is_none()) {
                continue;
            }
            let i = out.iter().position(|l| l.space == space).unwrap_or_else(|| {
                out.push(Lamp { space, dots: 0, light: None, window: String::new() });
                out.len() - 1
            });
            let l = &mut out[i];
            // The one that matters more; of two alike the later one.
            if j.light >= l.light {
                l.light = j.light;
                l.window.clone_from(&j.window);
            }
            l.dots = if l.light.is_some() { 0 } else { l.dots.max(dots) };
        }
        out.sort_by_key(|l| l.space);
        out
    }

    /// What this window is lit for, whatever else is lit on its workspace.
    pub fn light(&self, window: &str) -> Option<Light> {
        self.jobs.iter().filter(|j| j.window == window && matches!(j.space, Some(Some(_)))).filter_map(|j| j.light).max()
    }

    /// For --shot and the tour: a job whose window is known, `ago` seconds old.
    pub fn demo(&mut self, shell: u32, space: i64, ago: u64, now: Instant) {
        self.jobs.retain(|j| j.shell != shell);
        let started = now.checked_sub(Duration::from_secs(ago)).unwrap_or(now);
        self.jobs.push(Job { shell, window: format!("{shell:x}"), space: Some(Some(space)), started, how: How::default(), light: None, behind: false, watch: None });
    }
    pub fn demo_end(&mut self, shell: u32, code: i32, seen: &[i64], now: Instant) {
        self.end(shell, code, seen, now);
    }
    pub fn demo_wait(&mut self, shell: u32, seen: &[i64]) {
        self.wait(shell, seen);
    }
    pub fn demo_seen(&mut self, seen: &[i64]) {
        self.seen(seen);
    }
}

// ---- in the shell -------------------------------------------------------------------

fn on_screen(app: &App) -> Vec<i64> {
    app.st.bar.active.iter().map(|a| a.1).collect()
}

/// `dotshell msg job start <shell> [quiet] [ahead] [tmux]`,
/// `job end <shell> <exit code>`, `job waiting <shell>`.
pub fn command(app: &mut App, words: &[&str]) -> Result<(), String> {
    let usage = || "job start <shell pid> [quiet] [ahead] [tmux] | end <shell pid> <exit code> | waiting <shell pid>".to_string();
    let pid = |s: &str| s.parse::<u32>().ok().filter(|p| *p > 1).ok_or_else(usage);
    let now = Instant::now();
    match words {
        ["start", shell, how @ ..] => {
            let has = |w: &str| how.contains(&w);
            let was = app.st.pilot.start(pid(shell)?, How { quiet: has("quiet"), ahead: has("ahead"), tmux: has("tmux") }, now);
            let_go(app, was);
        }
        ["end", shell, code] => {
            let shell = pid(shell)?;
            if app.st.pilot.unsure(now).contains(&shell) {
                make_sure(app, &[shell]);
            }
            look_behind(app, shell);
            let was = app.st.pilot.end(shell, code.parse().map_err(|_| usage())?, &on_screen(app), now);
            let_go(app, was);
        }
        ["waiting", shell] => {
            let shell = pid(shell)?;
            make_sure(app, &[shell]);
            look_behind(app, shell);
            app.st.pilot.wait(shell, &on_screen(app));
        }
        _ => return Err(usage()),
    }
    refresh(app);
    Ok(())
}

/// A notification that came: one of T3 Code's lights up where that is.
pub fn agent(app: &mut App, n: &crate::notify::Notif) {
    let Some(light) = meant(&n.summary).filter(|_| !n.phone && n.app.contains("T3 Code")) else { return };
    let list = crate::sources::hypr("j/clients").and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok());
    let Some(c) = list.as_ref().and_then(|l| l.as_array()).and_then(|l| l.iter().find(|c| c["class"] == "com.t3tools.T3Code")) else { return };
    let w = &c["workspace"];
    let id = w["id"].as_i64().or_else(|| w["address"].as_str()?.parse().ok());
    let at = space(id, w["name"].as_str().unwrap_or(""));
    let window = c["address"].as_str().unwrap_or("").trim_start_matches("0x");
    app.st.pilot.agent(window, at, light, &on_screen(app), Instant::now());
    refresh(app);
}

fn let_go(app: &mut App, watch: impl IntoIterator<Item = RegistrationToken>) {
    for t in watch {
        app.lp.remove(t);
    }
}

/// The window in focus, when the shell starts.
pub fn begin(app: &mut App) {
    let v = crate::sources::hypr("j/activewindow").and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok());
    let window = v.as_ref().and_then(|v| v["address"].as_str()).unwrap_or("").trim_start_matches("0x");
    app.st.pilot.focused(window, Instant::now());
}

/// Hyprland's events about windows.
pub fn event(app: &mut App, ev: &str, arg: &str) {
    match ev {
        "activewindowv2" => {
            app.st.pilot.focused(arg, Instant::now());
            if app.st.pilot.front(arg) {
                refresh(app);
            }
        }
        "movewindowv2" => {
            let mut it = arg.splitn(3, ',');
            let (Some(window), Some(id), Some(name)) = (it.next(), it.next(), it.next()) else { return };
            app.st.pilot.moved(window, space(id.parse().ok(), name));
            refresh(app);
        }
        "closewindow" => {
            let was = app.st.pilot.closed(arg);
            let_go(app, was);
            refresh(app);
        }
        _ => {}
    }
}

/// A workspace's id as the bar has it; none for a scratchpad.
fn space(id: Option<i64>, name: &str) -> Option<i64> {
    (!name.starts_with("special")).then(|| id.filter(|n| *n > 0).unwrap_or_else(|| crate::sources::space_id(name)))
}

/// Puts out what is in sight, tells the bar, and waits for the next dot.
pub fn refresh(app: &mut App) {
    let (seen, now) = (on_screen(app), Instant::now());
    // (Here, not in the timer: anything else may come first, and that sets
    // the timer for the dot after.)
    let unsure = app.st.pilot.unsure(now);
    make_sure(app, &unsure);
    app.st.pilot.seen(&seen);
    let lamps = app.st.pilot.lamps(&seen, now);
    if lamps != app.st.bar.lamps {
        app.st.bar.lamps = lamps;
        app.dirty_all();
    }
    if let Some(t) = app.st.pilot.timer.take() {
        app.lp.remove(t);
    }
    if let Some(d) = app.st.pilot.next(now) {
        let t = app.lp.insert_source(Timer::from_duration(d), |_, _, app: &mut App| {
            app.st.pilot.timer = None;
            refresh(app);
            TimeoutAction::Drop
        });
        app.st.pilot.timer = t.ok();
    }
}

/// Asks whether this shell's window is behind another tab, if its workspace
/// is in sight and it matters.
fn look_behind(app: &mut App, shell: u32) {
    let (seen, now) = (on_screen(app), Instant::now());
    let window = app.st.pilot.jobs.iter().find(|j| j.shell == shell && j.runs() && j.dots(now) > 0 && matches!(j.space, Some(Some(s)) if seen.contains(&s))).map(|j| j.window.clone());
    let Some(window) = window else { return };
    let list = crate::sources::hypr("j/clients").and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok());
    let is = list.as_ref().and_then(|l| l.as_array()).is_some_and(|l| l.iter().any(|c| c["hidden"].as_bool() == Some(true) && c["address"].as_str().is_some_and(|a| a.trim_start_matches("0x") == window)));
    app.st.pilot.behind(shell, is);
}

/// Looks up where the windows of these shells' jobs are, and forgets the
/// jobs whose window turns out not to be the shell's.
fn make_sure(app: &mut App, shells: &[u32]) {
    let ask: Vec<(u32, String, bool)> = app.st.pilot.jobs.iter().filter(|j| j.space.is_none() && shells.contains(&j.shell)).map(|j| (j.shell, j.window.clone(), j.how.tmux)).collect();
    if ask.is_empty() {
        return;
    }
    let list = crate::sources::hypr("j/clients").and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok());
    let list = list.as_ref().and_then(|l| l.as_array()).map_or(&[][..], |v| v);
    for (shell, window, tmux) in ask {
        let c = list.iter().find(|c| c["address"].as_str().is_some_and(|a| a.trim_start_matches("0x") == window));
        let mine = c.and_then(|c| c["pid"].as_u64()).is_some_and(|p| belongs(shell, p as u32, tmux));
        let Some(c) = c.filter(|_| mine) else {
            let was = app.st.pilot.drop_job(shell);
            let_go(app, was);
            continue;
        };
        let w = &c["workspace"];
        let id = w["id"].as_i64().or_else(|| w["address"].as_str()?.parse().ok());
        let at = space(id, w["name"].as_str().unwrap_or(""));
        let watch = watch(app, shell);
        if let Some(j) = app.st.pilot.jobs.iter_mut().find(|j| j.shell == shell && j.runs()) {
            j.space = Some(at);
            j.watch = watch;
        }
    }
}

/// A shell that is killed (its terminal's tab or tmux pane closed) says no
/// more; the kernel does.
fn watch(app: &App, shell: u32) -> Option<RegistrationToken> {
    use std::os::fd::{FromRawFd, OwnedFd};
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, shell as libc::pid_t, 0) } as i32;
    if fd < 0 {
        return None;
    }
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    app.lp.insert_source(Generic::new(fd, Interest::READ, Mode::Level), move |_, _, app: &mut App| {
        // (Removed here, not by its token.)
        app.st.pilot.drop_job(shell);
        refresh(app);
        Ok(PostAction::Remove)
    }).ok()
}

/// Whether a shell runs in a window of process `window`: under it, or in
/// tmux under one of the clients that show the shell's own session.
fn belongs(shell: u32, window: u32, tmux: bool) -> bool {
    if !tmux {
        return under(shell, window, &parent);
    }
    clients(shell).is_some_and(|c| c.into_iter().any(|p| under(p, window, &parent)))
}

/// The tmux clients that show the session this shell is in, asked of its own
/// server (there may be several) with the server's own program.
fn clients(shell: u32) -> Option<Vec<u32>> {
    let env = std::fs::read(format!("/proc/{shell}/environ")).ok()?;
    let get = |name: &str| env.split(|b| *b == 0).find_map(|v| std::str::from_utf8(v).ok()?.strip_prefix(name)?.strip_prefix('='));
    // socket,server's process id,session
    let mut it = get("TMUX")?.rsplitn(3, ',');
    let (_, server, socket) = (it.next()?, it.next()?.parse::<u32>().ok()?, it.next()?);
    let mut child = std::process::Command::new(format!("/proc/{server}/exe"))
        .args(["-S", socket, "list-clients", "-t", get("TMUX_PANE")?, "-F", "#{client_pid}"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    // It takes a few ms. A server that hangs is not waited for.
    let t0 = Instant::now();
    while child.try_wait().ok()?.is_none() {
        if t0.elapsed() > Duration::from_millis(150) {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let mut out = String::new();
    std::io::Read::read_to_string(&mut child.stdout.take()?, &mut out).ok()?;
    Some(out.lines().filter_map(|l| l.trim().parse().ok()).collect())
}

/// Whether `pid` is `top` or somewhere below it.
fn under(pid: u32, top: u32, parent: &dyn Fn(u32) -> Option<u32>) -> bool {
    let mut p = Some(pid);
    // (As deep as nobody nests; process ids that go round would never end.)
    for _ in 0..64 {
        match p {
            Some(q) if q == top => return true,
            Some(q) if q > 1 => p = parent(q),
            _ => return false,
        }
    }
    false
}

fn parent(pid: u32) -> Option<u32> {
    // "pid (name) state ppid ...", and a name may have brackets of its own.
    let s = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    s.rsplit_once(')')?.1.split_whitespace().nth(1)?.parse().ok()
}

// ---- on the bar ---------------------------------------------------------------------

/// How a number and the dots under it stand, on their way to what they
/// should show. The digit's rows are filled from the bottom one up, each
/// with the light's colour and how much of it covers the number's own.
#[derive(Clone, PartialEq, Debug)]
pub struct Look {
    rows: [Fade<4>; 7],
    beads: [Bead; 5],
    dots: u8,
    light: Option<Light>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Bead {
    /// How lit, and how far up into the number (0-1).
    lit: Fade<1>,
    up: Fade<1>,
    hue: Fade<3>,
}

/// The dots' own colour.
const BEAD: Rgba = TEXT;
/// One dot after the other, as the light runs along them.
const RUN: u32 = 40;
/// Into the number, and how long that takes to fill and to drain.
const CLIMB: u32 = 90;
const FILL: u32 = 200;
const DRAIN: u32 = 150;
/// A dot coming, or going with nothing to say.
const SOFT: u32 = 180;
const ROW: u32 = 70;

fn rgb(c: Rgba) -> [f32; 3] {
    [c.0 as f32, c.1 as f32, c.2 as f32]
}

impl Look {
    /// As it should be, at once (a bar that has just come).
    pub fn new(lamp: Option<&Lamp>, now: Instant) -> Look {
        let light = lamp.and_then(|l| l.light);
        let dots = lamp.map_or(0, |l| l.dots);
        let row = light.map_or([0.0; 4], |l| {
            let c = rgb(l.color());
            [c[0], c[1], c[2], 1.0]
        });
        let bead = |i: usize| Bead { lit: Fade::at([if i < dots as usize { 1.0 } else { 0.0 }], now), up: Fade::at([0.0], now), hue: Fade::at(rgb(BEAD), now) };
        Look { rows: [Fade::at(row, now); 7], beads: std::array::from_fn(bead), dots, light }
    }

    /// What it should show now. `still`: a dot that comes is simply there
    /// (on battery: one redraw, no frames).
    pub fn set(&mut self, lamp: Option<&Lamp>, still: bool, now: Instant) {
        let light = lamp.and_then(|l| l.light);
        let dots = lamp.map_or(0, |l| l.dots);
        if light != self.light {
            match light {
                Some(l) => self.fill(l.color(), now),
                None => {
                    // Out from the top, from however far it had got.
                    for (i, r) in self.rows.iter_mut().enumerate() {
                        let v = r.get(now);
                        let wait = (DRAIN - ROW) / 6 * (6 - i as u32);
                        *r = Fade::at(v, now);
                        r.send([v[0], v[1], v[2], 0.0], now, wait, ROW);
                    }
                }
            }
        }
        if light.is_none() && (dots != self.dots || self.light.is_some()) {
            for (i, b) in self.beads.iter_mut().enumerate() {
                let on = i < dots as usize;
                if on && b.lit.get(now)[0] < 0.01 {
                    // Not to be seen: it starts afresh in its place.
                    *b = Bead { lit: Fade::at([0.0], now), up: Fade::at([0.0], now), hue: Fade::at(rgb(BEAD), now) };
                }
                if on {
                    b.up.send([0.0], now, 0, SOFT);
                    b.hue.send(rgb(BEAD), now, 0, SOFT);
                }
                let to = [if on { 1.0 } else { 0.0 }];
                if still && on {
                    b.lit = Fade::at(to, now);
                } else {
                    // (One that was about to climb goes now.)
                    let v = b.lit.get(now);
                    b.lit = Fade::at(v, now);
                    b.lit.send(to, now, 0, if on { SOFT } else { DRAIN });
                }
            }
        }
        self.dots = dots;
        self.light = light;
    }

    /// The light runs along the dots, they climb into the number and it fills.
    fn fill(&mut self, c: Rgba, now: Instant) {
        let c = rgb(c);
        let n = self.beads.iter().filter(|b| b.lit.get(now)[0] > 0.01).count() as u32;
        for (i, b) in self.beads.iter_mut().enumerate() {
            let v = b.lit.get(now);
            b.lit = Fade::at(v, now);
            if v[0] > 0.01 {
                b.hue.send(c, now, i as u32 * RUN, RUN);
                b.up.send([1.0], now, n * RUN, CLIMB);
            }
            b.lit.send([0.0], now, n * RUN + CLIMB / 2, CLIMB / 2);
        }
        let from = if n > 0 { n * RUN + CLIMB / 2 } else { 0 };
        for (i, r) in self.rows.iter_mut().enumerate() {
            let v = r.get(now);
            if v[3] <= 0.0 {
                *r = Fade::at([c[0], c[1], c[2], 0.0], now);
            }
            r.send([c[0], c[1], c[2], 1.0], now, from + (FILL - ROW) / 6 * i as u32, ROW);
        }
    }

    pub fn busy(&self, now: Instant) -> bool {
        self.rows.iter().any(|r| r.busy(now)) || self.beads.iter().any(|b| b.lit.busy(now) || b.lit.get(now)[0] > 0.0 && (b.up.busy(now) || b.hue.busy(now)))
    }

    /// Row `y` (0: the top) of a number whose own colour is `c`.
    pub fn row(&self, y: usize, c: Rgba, now: Instant) -> Rgba {
        let [r, g, b, k] = self.rows[6 - y.min(6)].get(now);
        let mix = |a: u8, b: f32| (a as f32 + (b - a as f32) * k).round().clamp(0.0, 255.0) as u8;
        Rgba(mix(c.0, r), mix(c.1, g), mix(c.2, b), c.3)
    }

    /// The dots to be seen: which, how far up (0-1), and their colour.
    pub fn beads(&self, now: Instant) -> impl Iterator<Item = (usize, f32, Rgba)> + '_ {
        self.beads.iter().enumerate().filter_map(move |(i, b)| {
            let a = b.lit.get(now)[0];
            let [r, g, bl] = b.hue.get(now);
            (a > 0.004).then(|| (i, b.up.get(now)[0], Rgba(r.round() as u8, g.round() as u8, bl.round() as u8, a)))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: How = How { quiet: false, ahead: false, tmux: false };

    fn at(t0: Instant, s: u64) -> Instant {
        t0 + Duration::from_secs(s)
    }

    /// A shell's job whose window has been found on `space`.
    fn known(p: &mut Pilot, shell: u32, window: &str, space: i64, how: How, now: Instant) {
        p.focus = Some(window.into());
        p.start(shell, how, now);
        p.jobs.iter_mut().find(|j| j.shell == shell && j.runs()).unwrap().space = Some(Some(space));
    }

    fn lamp(p: &Pilot, seen: &[i64], now: Instant) -> Vec<(i64, u8, Option<Light>)> {
        p.lamps(seen, now).into_iter().map(|l| (l.space, l.dots, l.light)).collect()
    }

    #[test]
    fn an_agent_that_waits_is_seen_from_afar() {
        let (t0, mut p) = (Instant::now(), Pilot::default());
        p.agent("t3", Some(6), meant("Thread completed").unwrap(), &[1], t0);
        assert_eq!(lamp(&p, &[1], t0), [(6, 0, Some(Light::Done))]);
        p.agent("t3", Some(6), meant("Input needed").unwrap(), &[1], t0);
        p.agent("t3", Some(6), Light::Done, &[1], t0);
        assert_eq!(lamp(&p, &[1], t0), [(6, 0, Some(Light::Waiting))]);
        assert_eq!((p.next(t0), p.jobs.len(), meant("Someone said input needed")), (None, 1, None));
        // It moves along, and is out for good once one was there.
        p.moved("t3", Some(7));
        p.seen(&[6]);
        assert_eq!(lamp(&p, &[1], t0), [(7, 0, Some(Light::Waiting))]);
        p.seen(&[7]);
        assert_eq!((lamp(&p, &[1], at(t0, 900)), p.jobs.len()), (vec![], 0));
        // In sight there is nothing to say.
        p.agent("t3", Some(7), Light::Waiting, &[7], t0);
        assert!(p.jobs.is_empty());
    }

    #[test]
    fn dots_come_with_time() {
        let t0 = Instant::now();
        let mut p = Pilot::default();
        known(&mut p, 10, "a", 3, T, t0);
        for (s, n) in [(0, 0), (9, 0), (10, 1), (59, 1), (60, 2), (300, 3), (900, 4), (3600, 5), (90_000, 5)] {
            assert_eq!(p.lamps(&[1], at(t0, s)).first().map_or(0, |l| l.dots), n, "{s} s");
        }
        // Five waits, no more.
        let (mut now, mut waits) = (t0, vec![]);
        while let Some(d) = p.next(now) {
            waits.push(d.as_secs());
            now += d;
        }
        assert_eq!(waits, [10, 50, 240, 600, 2700]);
        // Not while it is in sight.
        assert!(p.lamps(&[1, 3], at(t0, 700)).is_empty());
    }

    #[test]
    fn ends_green_or_red_or_not_at_all() {
        let t0 = Instant::now();
        let end = |code: i32, after: u64, seen: &[i64], how: How| {
            let mut p = Pilot::default();
            known(&mut p, 10, "a", 3, how, t0);
            p.end(10, code, seen, at(t0, after));
            lamp(&p, seen, at(t0, after)).first().and_then(|l| l.2)
        };
        assert_eq!(end(0, 12, &[1], T), Some(Light::Done));
        assert_eq!(end(1, 12, &[1], T), Some(Light::Failed));
        assert_eq!(end(143, 12, &[1], T), Some(Light::Failed));
        // Too short, in sight, by hand, put aside, or quiet.
        assert_eq!(end(1, 9, &[1], T), None);
        assert_eq!(end(1, 12, &[1, 3], T), None);
        assert_eq!(end(130, 12, &[1], T), None);
        assert_eq!(end(148, 12, &[1], T), None);
        assert_eq!(end(0, 12, &[1], How { quiet: true, ..T }), None);
    }

    #[test]
    fn a_light_outlives_what_was_typed_ahead() {
        let t0 = Instant::now();
        let mut p = Pilot::default();
        known(&mut p, 10, "a", 3, T, t0);
        p.end(10, 1, &[1], at(t0, 30));
        // `git status`, there at once and gone again.
        p.start(10, How { ahead: true, ..T }, at(t0, 30));
        p.end(10, 0, &[1], at(t0, 31));
        assert_eq!(lamp(&p, &[1], at(t0, 31)), [(3, 0, Some(Light::Failed))]);
        // A long one that goes well does not cover it; there is one light.
        for (code, light) in [(0, Light::Failed), (1, Light::Failed)] {
            known(&mut p, 10, "a", 3, How { ahead: true, ..T }, at(t0, 40));
            p.end(10, code, &[1], at(t0, 60));
            assert_eq!((lamp(&p, &[1], at(t0, 60)), p.jobs.len()), (vec![(3, 0, Some(light))], 1));
        }
        p.seen(&[3]);
        assert!(p.jobs.is_empty());
    }

    #[test]
    fn going_there_puts_it_out() {
        let t0 = Instant::now();
        let mut p = Pilot::default();
        known(&mut p, 10, "a", 3, T, t0);
        known(&mut p, 11, "b", 4, T, t0);
        let now = at(t0, 20);
        p.end(10, 0, &[1], now);
        p.seen(&[1]);
        assert_eq!(lamp(&p, &[1], now), [(3, 0, Some(Light::Done)), (4, 1, None)]);
        p.seen(&[3]);
        // For good; what still runs is only hidden while it is in sight.
        assert_eq!(lamp(&p, &[1], now), [(4, 1, None)]);
        p.seen(&[4]);
        assert_eq!(lamp(&p, &[1], now), [(4, 1, None)]);
    }

    #[test]
    fn waiting_is_peach_until_seen() {
        let t0 = Instant::now();
        let mut p = Pilot::default();
        known(&mut p, 10, "a", 3, How { quiet: true, ..T }, t0);
        // At once, however short it has run, but not in sight.
        p.wait(10, &[3]);
        assert!(p.lamps(&[1], t0).is_empty());
        p.wait(10, &[1]);
        assert_eq!(lamp(&p, &[1], t0), [(3, 0, Some(Light::Waiting))]);
        p.seen(&[3]);
        assert!(p.lamps(&[1], t0).is_empty());
        // It still runs, and may wait again; then it ends.
        p.wait(10, &[1]);
        assert_eq!(lamp(&p, &[1], t0), [(3, 0, Some(Light::Waiting))]);
        p.end(10, 0, &[1], at(t0, 100));
        assert!(p.lamps(&[1], t0).is_empty());
        // One nobody knows.
        p.wait(99, &[1]);
        p.end(99, 0, &[1], t0);
        assert!(p.jobs.is_empty());
    }

    #[test]
    fn one_light_for_a_workspace() {
        let t0 = Instant::now();
        let now = at(t0, 400);
        let mut p = Pilot::default();
        for (shell, w) in [(10, "a"), (11, "b"), (12, "c"), (13, "d")] {
            known(&mut p, shell, w, 3, T, t0);
        }
        let shows = |p: &Pilot| p.lamps(&[1], now).into_iter().map(|l| (l.light, l.dots, l.window)).collect::<Vec<_>>();
        assert_eq!(shows(&p), [(None, 3, "d".to_string())]);
        p.end(10, 0, &[1], now);
        assert_eq!(shows(&p), [(Some(Light::Done), 0, "a".into())]);
        p.wait(12, &[1]);
        assert_eq!(shows(&p), [(Some(Light::Waiting), 0, "c".into())]);
        p.end(11, 2, &[1], now);
        assert_eq!(shows(&p), [(Some(Light::Failed), 0, "b".into())]);
        // The window that failed goes: what is left shows.
        p.closed("b");
        assert_eq!(shows(&p), [(Some(Light::Waiting), 0, "c".into())]);
        p.closed("c");
        p.closed("a");
        assert_eq!(shows(&p), [(None, 3, "d".into())]);
    }

    #[test]
    fn windows_move_and_close() {
        let t0 = Instant::now();
        let now = at(t0, 20);
        let mut p = Pilot::default();
        known(&mut p, 10, "a", 3, T, t0);
        p.moved("b", Some(5));
        assert_eq!(lamp(&p, &[1], now), [(3, 1, None)]);
        p.moved("a", Some(5));
        assert_eq!(lamp(&p, &[1], now), [(5, 1, None)]);
        // To the scratchpad, which has no number, and back.
        p.moved("a", space(None, "special:magic"));
        assert!(p.lamps(&[1], now).is_empty());
        p.moved("a", space(Some(22), "P"));
        assert_eq!(lamp(&p, &[1], now), [(22, 1, None)]);
        // The window goes before the command ends: so does the light.
        p.closed("a");
        p.end(10, 0, &[1], now);
        assert!(p.lamps(&[1], now).is_empty() && p.next(now).is_none());
    }

    #[test]
    fn a_window_the_pointer_only_crossed_was_not_typed_in() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut p = Pilot::default();
        assert_eq!(p.typed_in(t0), None);
        p.focused("login", t0);
        assert_eq!(p.typed_in(ms(5000)).as_deref(), Some("login"));
        // On the way to the notification, over another one or two.
        p.focused("editor", ms(5000));
        p.focused("chat", ms(5300));
        assert_eq!(p.typed_in(ms(5500)).as_deref(), Some("login"));
        // Nothing in focus for a moment (the panel has it) is no window.
        p.focused("", ms(5500));
        assert_eq!((p.focus.as_deref(), p.typed_in(ms(5550)).as_deref()), (None, Some("login")));
        // One that was stayed in is where one is; one that closed is not.
        assert_eq!(p.typed_in(ms(7000)).as_deref(), Some("chat"));
        p.closed("chat");
        assert_eq!(p.typed_in(ms(5500)).as_deref(), Some("login"));
    }

    #[test]
    fn the_window_is_the_one_enter_went_to() {
        let t0 = Instant::now();
        let mut p = Pilot::default();
        // No window in focus: no job.
        p.start(10, T, t0);
        assert!(p.jobs.is_empty());
        p.focus = Some("a".into());
        p.start(10, T, t0);
        assert_eq!(p.unsure(at(t0, 9)), [0u32; 0]);
        assert_eq!(p.unsure(at(t0, 10)), [10]);
        assert_eq!(p.jobs[0].window, "a");
        // Typed ahead, run once something else has the focus: where it was.
        p.focus = Some("b".into());
        p.start(10, How { ahead: true, ..T }, t0);
        assert_eq!((p.jobs.len(), p.jobs[0].window.as_str()), (1, "a"));
        // The same in a shell nobody has seen, or whose window has gone.
        p.start(11, How { ahead: true, ..T }, t0);
        assert_eq!(p.jobs.len(), 1);
        p.closed("a");
        p.start(10, How { ahead: true, ..T }, t0);
        assert!(p.jobs.is_empty());
        // Only so many shells are remembered.
        for s in 100..400 {
            p.start(s, T, t0);
            p.drop_job(s);
        }
        assert_eq!(p.homes.len(), HOMES);
    }

    #[test]
    fn under_its_window() {
        let tree = |p: u32| match p {
            50 => Some(40),
            40 => Some(30),
            30 => Some(1),
            70 => Some(71),
            71 => Some(70),
            _ => None,
        };
        assert!(under(50, 30, &tree) && under(50, 50, &tree));
        assert!(!under(30, 50, &tree) && !under(50, 60, &tree) && !under(70, 60, &tree));
        // This test, really: its parent is above it, and it is no tmux client.
        let me = std::process::id();
        let up = parent(me).unwrap();
        assert!(belongs(me, up, false) && !belongs(up, me, false) && !belongs(me, me, true));
    }

    #[test]
    fn a_look_goes_on_from_where_it_is() {
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let l = |dots, light| Lamp { space: 3, dots, light, window: String::new() };
        let mut k = Look::new(Some(&l(5, None)), t0);
        assert!(!k.busy(t0));
        k.set(Some(&l(0, Some(Light::Done))), false, t0);
        // Half a second, and then nothing.
        assert!(k.busy(ms(400)) && !k.busy(ms(500)), "too slow or too quick");
        // Left to right, then up; the number from the bottom.
        let hue = |k: &Look, i: usize, n: u64| k.beads[i].hue.get(ms(n));
        assert!(hue(&k, 0, 50) != rgb(BEAD) && hue(&k, 4, 100) == rgb(BEAD));
        assert_eq!(k.beads(ms(150)).map(|b| b.1).fold(0.0, f32::max), 0.0);
        let row = |k: &Look, y: usize, n: u64| k.row(y, OVERLAY1, ms(n));
        assert!(row(&k, 6, 330) != OVERLAY1 && row(&k, 0, 330) == OVERLAY1);
        assert!((0..7).all(|y| row(&k, y, 500) == GREEN) && k.beads(ms(500)).count() == 0);
        // Visited half-way: every row carries on from what it was.
        for n in (0..500).step_by(16) {
            let mut v = k.clone();
            v.set(None, false, ms(n));
            for y in 0..7 {
                assert_eq!(row(&v, y, n), row(&k, y, n), "row {y} at {n}");
            }
            assert_eq!(v.beads(ms(n)).collect::<Vec<_>>(), k.beads(ms(n)).collect::<Vec<_>>());
            assert!(!v.busy(ms(n + DRAIN as u64)) && (0..7).all(|y| row(&v, y, n + DRAIN as u64) == OVERLAY1));
        }
        // On battery a dot that comes is one redraw.
        let mut b = Look::new(Some(&l(1, None)), t0);
        b.set(Some(&l(2, None)), true, t0);
        assert!(!b.busy(t0) && b.beads(t0).count() == 2);
    }

    /// Two tmux servers with a client each, as in two terminals: a shell
    /// belongs to the one that shows it. (`cargo test tmux -- --ignored`)
    #[test]
    #[ignore = "starts tmux"]
    fn a_tmux_shell_belongs_to_its_own_client() {
        let run = |sock: &str, args: &[&str]| {
            let out = std::process::Command::new("tmux").env_remove("TMUX").args(["-f", "/dev/null", "-L", sock]).args(args).output().unwrap();
            String::from_utf8(out.stdout).unwrap().trim().to_string()
        };
        let socks = ["dotshell-t1", "dotshell-t2"];
        let mut ends = vec![];
        for s in socks {
            run(s, &["new-session", "-d", "sleep 60"]);
            let shell: u32 = run(s, &["display-message", "-p", "#{pane_pid}"]).parse().unwrap();
            let term = std::process::Command::new("script")
                .args(["-qc", &format!("tmux -L {s} attach"), "/dev/null"])
                .env_remove("TMUX")
                .env("TERM", "xterm")
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap();
            ends.push((shell, term));
        }
        std::thread::sleep(Duration::from_millis(800));
        let t0 = Instant::now();
        let got: Vec<bool> = [(0, 0), (0, 1), (1, 0), (1, 1)].iter().map(|(a, b)| belongs(ends[*a].0, ends[*b].1.id(), true)).collect();
        eprintln!("4 lookups in {:?}", t0.elapsed());
        for (s, (_, term)) in socks.iter().zip(ends.iter_mut()) {
            run(s, &["kill-server"]);
            let _ = term.wait();
        }
        assert_eq!(got, [true, false, false, true]);
    }

    #[test]
    fn a_tab_behind_is_not_in_sight() {
        let t0 = Instant::now();
        let mut p = Pilot::default();
        known(&mut p, 10, "a", 3, T, t0);
        p.behind(10, true);
        p.end(10, 1, &[3], at(t0, 30));
        assert!(matches!(lamp(&p, &[3], at(t0, 30))[..], [(3, 0, Some(_))]), "it says so though its workspace is the one in sight");
        // Its workspace being looked at does not put it out; the tab does.
        p.seen(&[3]);
        assert_eq!(p.jobs.len(), 1);
        assert!(p.front("a"));
        p.seen(&[3]);
        assert!(p.jobs.is_empty());
    }
}
