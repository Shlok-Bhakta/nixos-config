// Notifs.qml: what the notification server holds and what shows of it.
// Everything stays in the panel until dismissed; new arrivals also show as a
// toast unless Quiet is on (critical always does). The server thread
// (notify.rs) only carries messages; every decision is made here, on the
// main thread. Closing something, by us, leaves a word in `outbox` for the
// server to signal.
use crate::notify::{Ask, Notif};
use crate::theme::*;
use crate::ui::draw::Rgba;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Why a notification closed, as the spec numbers it.
pub const EXPIRED: u32 = 1;
pub const DISMISSED: u32 = 2;
pub const CLOSED: u32 = 3;
/// Toast ids at or above this are ours (dotshell dialog), never the bus's.
pub const DIALOG: u32 = 0x8000_0000;

/// The click-to-dismiss exit: slide 48 px right, then fold away.
pub const SLIDE_MS: u64 = 140;
pub const FOLD_MS: u64 = 150;

/// One arrival today, for the day ribbon.
#[derive(Clone, Debug)]
pub struct Entry {
    /// Seconds since the epoch.
    pub t: i64,
    pub app: String,
    pub critical: bool,
}

/// What a card does once it has slid off and folded.
#[derive(Clone, Debug)]
pub enum Then {
    /// A click on the card: the default action (if any), then dismiss unless
    /// invoking already closed it.
    Click { act: Option<String>, stays: bool },
    /// An action pill.
    Action(String),
}

#[derive(Default)]
pub struct Notifs {
    pub quiet: bool,
    /// Everything the server holds, toast-only (transient) ones included.
    pub tracked: Vec<Notif>,
    /// Arrival times by id (ms since the epoch), for ages and the order.
    arrived: HashMap<u32, u64>,
    unread: HashSet<u32>,
    /// Shown as toasts, newest first.
    pub toasts: Vec<u32>,
    /// When each toast leaves; no entry = stays.
    due: HashMap<u32, Instant>,
    /// Time a hovered toast had left when the pointer arrived.
    paused: HashMap<u32, Duration>,
    /// True while a dropdown hides the toasts; their clocks stop meanwhile.
    covered: bool,
    covered_at: Option<Instant>,
    /// True while the Notif dropdown is open: nothing arriving then is unread.
    watching: bool,
    /// Today's arrivals, for the ribbon.
    pub log: Vec<Entry>,
    /// When each toast came on screen (its intro).
    pub intro: HashMap<u32, Instant>,
    /// Cards on their way out, and what to do after.
    leaving: HashMap<u32, (Instant, Then)>,
    /// The toast under the pointer.
    held: Option<u32>,
    pub outbox: Vec<Ask>,
    /// --shot: "now" for the ribbon (seconds since the epoch).
    pub demo_now: Option<i64>,
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// Local (hour, minute) of a time in seconds since the epoch.
pub fn local_hm(t: i64) -> (i32, i32) {
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&(t as _), &mut tm);
        (tm.tm_hour, tm.tm_min)
    }
}

/// The local midnight that starts the day `t` is in.
pub fn midnight(t: i64) -> i64 {
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&(t as _), &mut tm);
        tm.tm_hour = 0;
        tm.tm_min = 0;
        tm.tm_sec = 0;
        tm.tm_isdst = -1;
        libc::mktime(&mut tm) as i64
    }
}

const PALETTE: [Rgba; 7] = [PEACH, GREEN, SKY, BLUE, MAUVE, YELLOW, FLAMINGO];

/// An app always gets the same colour: its name hashed onto the palette.
pub fn tint(app: &str) -> Rgba {
    let mut h: u32 = 0;
    for c in app.encode_utf16() {
        h = h.wrapping_mul(31).wrapping_add(c as u32);
    }
    PALETTE[h as usize % PALETTE.len()]
}

/// Bodies may carry markup we said we do not support; show them as text.
pub fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let b = s.as_bytes();
    let mut i = 0;
    while i < s.len() {
        if b[i] == b'<' {
            if let Some(end) = s[i..].find('>') {
                let tag = &s[i + 1..i + end];
                let name = tag.trim_start_matches('/');
                if name.len() >= 2 && name[..2].eq_ignore_ascii_case("br") && name[2..].trim().trim_end_matches('/').trim().is_empty() {
                    out.push('\n');
                    i += end + 1;
                    continue;
                }
                if name.chars().next().map_or(false, |c| c.is_ascii_alphabetic()) {
                    i += end + 1;
                    continue;
                }
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    let out = out.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&apos;", "'").replace("&amp;", "&");
    out.trim().to_string()
}

fn in_cubic(t: f32) -> f32 {
    t * t * t
}

fn in_out_cubic(t: f32) -> f32 {
    if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 }
}

impl Notifs {
    pub fn get(&self, id: u32) -> Option<&Notif> {
        self.tracked.iter().find(|n| n.id == id)
    }

    /// The panel's list: critical pinned first, then newest first.
    pub fn list(&self) -> Vec<&Notif> {
        let mut l: Vec<&Notif> = self.tracked.iter().filter(|n| !n.transient).collect();
        let at = |n: &Notif| self.arrived.get(&n.id).copied().unwrap_or(0);
        l.sort_by(|a, b| b.critical.cmp(&a.critical).then(at(b).cmp(&at(a))).then(b.id.cmp(&a.id)));
        l
    }

    /// The bar's bead string: the newest six unread, oldest first, padded in
    /// front with empty places. (tint, critical)
    pub fn beads(&self) -> Vec<Option<(Rgba, bool)>> {
        let mut l: Vec<&Notif> = self.tracked.iter().filter(|n| !n.transient && self.unread.contains(&n.id)).collect();
        let at = |n: &Notif| self.arrived.get(&n.id).copied().unwrap_or(0);
        l.sort_by(|a, b| at(a).cmp(&at(b)).then(a.id.cmp(&b.id)));
        let fresh = &l[l.len().saturating_sub(6)..];
        let mut out = vec![None; 6 - fresh.len()];
        out.extend(fresh.iter().map(|n| Some((tint(&n.app), n.critical))));
        out
    }

    /// "NOW", "4M", "2H", "3D".
    pub fn age(&self, id: u32) -> String {
        let Some(t) = self.arrived.get(&id) else { return String::new() };
        let m = now_ms().saturating_sub(*t) / 60000;
        if m < 1 {
            "NOW".into()
        } else if m < 60 {
            format!("{m}M")
        } else if m < 1440 {
            format!("{}H", m / 60)
        } else {
            format!("{}D", m / 1440)
        }
    }

    /// How long a toast shows; None = until dismissed. The sender's own
    /// timeout wins (ms as sent; 0 = never, -1 = ours), critical always stays.
    fn life(n: &Notif) -> Option<Duration> {
        if n.critical {
            return None;
        }
        match n.timeout {
            t if t > 0 => Some(Duration::from_millis(t as u64)),
            0 => None,
            _ => Some(Duration::from_millis(6000)),
        }
    }

    fn record(&mut self, n: &Notif) {
        let t = (now_ms() / 1000) as i64;
        self.log.push(Entry { t, app: n.app.clone(), critical: n.critical });
    }

    /// Something from the server: new, or an update in place (same id).
    pub fn incoming(&mut self, n: Notif, now: Instant) {
        if let Some(i) = self.tracked.iter().position(|o| o.id == n.id) {
            // An update: only what Notifs.qml watched counts as a change.
            let o = &self.tracked[i];
            let changed = o.summary != n.summary || o.body != n.body || o.critical != n.critical || o.timeout != n.timeout
                || o.resident != n.resident || o.transient != n.transient || o.tag != n.tag;
            let id = n.id;
            self.tracked[i] = n;
            if changed {
                self.arrived.insert(id, now_ms());
                if !self.watching && !self.tracked[i].transient {
                    self.unread.insert(id);
                }
                let at = self.toasts.iter().position(|t| *t == id).map_or(-1, |p| p as i32);
                self.show(id, at, now);
            }
            return;
        }
        // Nothing to show and nothing to keep.
        if n.transient && self.quiet && !n.critical {
            self.outbox.push(Ask::Closed(n.id, EXPIRED));
            return;
        }
        // Senders that restate one thing (volume, brightness) tag it; the new
        // one takes the old one's place.
        let old = n.tag.as_ref().and_then(|tag| self.tracked.iter().find(|o| o.tag.as_ref() == Some(tag)).map(|o| o.id));
        if old.is_none() && !n.transient {
            self.record(&n);
        }
        let id = n.id;
        self.arrived.insert(id, now_ms());
        if !n.transient && !self.watching {
            self.unread.insert(id);
        }
        self.tracked.push(n);
        // In before the old one is out, so the toasts never blink away.
        let at = old.and_then(|o| self.toasts.iter().position(|t| *t == o)).map_or(-1, |p| p as i32);
        self.show(id, at, now);
        if let Some(o) = old {
            self.close(o, EXPIRED);
        }
    }

    /// Show `id` as a toast, in slot `at` when it replaces one already showing.
    fn show(&mut self, id: u32, at: i32, now: Instant) {
        let Some(n) = self.get(id) else { return };
        let (critical, transient) = (n.critical, n.transient);
        let life = Self::life(n);
        if self.quiet && !critical || self.watching && !transient && !critical {
            return;
        }
        let crit = |t: &u32| self.get(*t).map_or(false, |n| n.critical);
        let mut next: Vec<u32> = self.toasts.iter().copied().filter(|t| *t != id).collect();
        if !critical && next.len() >= 4 && next.iter().all(crit) {
            return;
        }
        let at = if at >= 0 { (at as usize).min(next.len()) } else { 0 };
        next.insert(at, id);
        // Four at most. The oldest ordinary ones make room; critical ones stay.
        let mut i = next.len();
        while i > 0 && next.len() > 4 {
            i -= 1;
            if next[i] != id && !crit(&next[i]) {
                next.remove(i);
            }
        }
        next.truncate(4);
        if !self.toasts.contains(&id) {
            self.intro.insert(id, now);
        }
        self.toasts = next;
        match life {
            Some(d) => {
                self.due.insert(id, now + d);
            }
            None => {
                self.due.remove(&id);
            }
        }
        self.paused.remove(&id);
        self.schedule();
    }

    fn drop_toast(&mut self, id: u32) {
        self.toasts.retain(|t| *t != id);
        self.schedule();
    }

    /// Only a toast on screen has a clock (or an intro, or a hold).
    fn schedule(&mut self) {
        let shown = &self.toasts;
        self.due.retain(|id, _| shown.contains(id));
        self.paused.retain(|id, _| shown.contains(id));
        self.intro.retain(|id, _| shown.contains(id));
        if self.held.map_or(false, |h| !shown.contains(&h)) {
            self.held = None;
        }
    }

    /// Hovering a toast stops its clock; leaving gives back what was left.
    fn hold(&mut self, id: u32, on: bool, now: Instant) {
        if on {
            if let Some(d) = self.due.remove(&id) {
                self.paused.insert(id, d.saturating_duration_since(now));
            }
        } else if let Some(left) = self.paused.remove(&id) {
            self.due.insert(id, now + left.max(Duration::from_secs(1)));
        }
    }

    /// The pointer is over toast `id` now (None: over none).
    pub fn hover(&mut self, id: Option<u32>, now: Instant) {
        if id == self.held {
            return;
        }
        if let Some(old) = self.held.take() {
            self.hold(old, false, now);
        }
        if let Some(new) = id {
            self.hold(new, true, now);
            self.held = Some(new);
        }
    }

    /// Follows the open dropdown. True if anything changed.
    pub fn sync(&mut self, watching: bool, covered: bool, now: Instant) -> bool {
        let mut changed = false;
        if watching != self.watching {
            self.watching = watching;
            changed = true;
            if watching {
                self.unread.clear();
                // The panel shows them all; only critical toasts come back after it.
                let drop: Vec<u32> = self.toasts.iter().copied().filter(|t| !self.get(*t).map_or(false, |n| n.critical)).collect();
                for id in drop {
                    self.drop_toast(id);
                }
            }
        }
        if covered != self.covered {
            self.covered = covered;
            changed = true;
            if covered {
                self.covered_at = Some(now);
            } else if let Some(at) = self.covered_at.take() {
                let gone = now.saturating_duration_since(at);
                for d in self.due.values_mut() {
                    *d += gone;
                }
            }
        }
        changed
    }

    /// Time passing: toasts whose clock ran out, cards done leaving, and
    /// toast-only notifications whose toast has gone. True if anything changed.
    pub fn reap(&mut self, now: Instant) -> bool {
        let before = (self.toasts.len(), self.tracked.len());
        let done: Vec<u32> = self.leaving.iter().filter(|(_, (since, _))| now >= *since + Duration::from_millis(SLIDE_MS + FOLD_MS)).map(|(id, _)| *id).collect();
        for id in done {
            if let Some((_, then)) = self.leaving.remove(&id) {
                self.finish(id, then);
            }
        }
        if !self.covered {
            let out: Vec<u32> = self.toasts.iter().copied().filter(|t| self.due.get(t).map_or(false, |d| *d <= now)).collect();
            for id in out {
                self.drop_toast(id);
            }
        }
        self.sweep();
        before != (self.toasts.len(), self.tracked.len())
    }

    /// When reap next has something to do.
    pub fn next_wake(&self) -> Option<Instant> {
        let leaves = self.leaving.values().map(|(s, _)| *s + Duration::from_millis(SLIDE_MS + FOLD_MS));
        let dues = self.due.values().copied().filter(|_| !self.covered);
        leaves.chain(dues).min()
    }

    /// Transient notifications live only as long as their toast.
    fn sweep(&mut self) {
        let gone: Vec<u32> = self.tracked.iter().filter(|n| n.transient && !self.toasts.contains(&n.id)).map(|n| n.id).collect();
        for id in gone {
            self.close(id, EXPIRED);
        }
    }

    /// Closed by us: tell the sender, forget it.
    pub fn close(&mut self, id: u32, reason: u32) {
        if self.tracked.iter().any(|n| n.id == id) {
            self.forget(id);
            self.outbox.push(Ask::Closed(id, reason));
        }
    }

    /// Closed, by us or by the sender: forget everything about it.
    pub fn forget(&mut self, id: u32) {
        self.tracked.retain(|n| n.id != id);
        self.toasts.retain(|t| *t != id);
        self.arrived.remove(&id);
        self.unread.remove(&id);
        self.leaving.remove(&id);
        self.schedule();
    }

    pub fn clear(&mut self) {
        let ids: Vec<u32> = self.list().iter().map(|n| n.id).collect();
        for id in ids {
            self.close(id, DISMISSED);
        }
    }

    /// Runs an action; that closes the notification unless it is resident.
    fn invoke(&mut self, id: u32, key: &str) {
        let Some(n) = self.get(id) else { return };
        let resident = n.resident;
        self.outbox.push(Ask::Action(id, key.to_string()));
        if !resident {
            self.close(id, DISMISSED);
        }
    }

    fn finish(&mut self, id: u32, then: Then) {
        match then {
            Then::Click { act, stays } => {
                if let Some(a) = act {
                    self.invoke(id, &a);
                }
                if stays {
                    self.close(id, DISMISSED);
                }
            }
            Then::Action(key) => self.invoke(id, &key),
        }
    }

    /// Dismiss without invoking an application's default action.
    pub fn dismiss(&mut self, id: u32, now: Instant) {
        self.leave(id, Then::Click { act: None, stays: true }, now);
    }

    /// A click on a card: the default action, if there is one, and dismiss.
    pub fn click(&mut self, id: u32, now: Instant) {
        let Some(n) = self.get(id) else { return };
        let act = n.actions.iter().find(|a| a.0 == "default").map(|a| a.0.clone());
        // Invoking closes the notification itself unless it is resident.
        let stays = act.is_none() || n.resident;
        self.leave(id, Then::Click { act, stays }, now);
    }

    /// A click on one of a card's buttons (index into its non-default actions).
    pub fn press(&mut self, id: u32, button: usize, now: Instant) {
        let Some(n) = self.get(id) else { return };
        let Some(key) = n.buttons().nth(button).map(|a| a.0.clone()) else { return };
        // A resident one stays put after its buttons.
        if n.resident {
            self.invoke(id, &key);
        } else {
            self.leave(id, Then::Action(key), now);
        }
    }

    fn leave(&mut self, id: u32, then: Then, now: Instant) {
        self.leaving.entry(id).or_insert((now, then));
    }

    /// A card's exit so far: (shift px, fold 1-0).
    pub fn exit(&self, id: u32, now: Instant) -> (f32, f32) {
        let Some((since, _)) = self.leaving.get(&id) else { return (0.0, 1.0) };
        let ms = now.saturating_duration_since(*since).as_secs_f32() * 1000.0;
        let shift = 48.0 * in_cubic((ms / SLIDE_MS as f32).clamp(0.0, 1.0));
        let fold = 1.0 - in_out_cubic(((ms - SLIDE_MS as f32) / FOLD_MS as f32).clamp(0.0, 1.0));
        (shift, fold)
    }

    /// Until when a card animates: its toast intro or its exit.
    pub fn anim_end(&self, id: u32) -> Option<Instant> {
        let a = self.leaving.get(&id).map(|(s, _)| *s + Duration::from_millis(SLIDE_MS + FOLD_MS));
        let b = self.intro.get(&id).map(|s| *s + Duration::from_millis(200));
        a.max(b)
    }

    /// The minute tick: the ribbon is today only.
    pub fn minute(&mut self) {
        let today = midnight((now_ms() / 1000) as i64);
        self.log.retain(|e| e.t >= today);
    }

    /// A plausible day so far for the ribbon, as Notifs.qml makes in demo
    /// mode, at the references' 16:21.
    pub fn demo() -> Notifs {
        let start = midnight((now_ms() / 1000) as i64);
        let now = start + 16 * 3600 + 21 * 60;
        let apps = ["Slack", "Mail", "Signal", "Calendar"];
        let mut log = vec![];
        let mut s = 30i64;
        while s * 900 < now - start {
            let k = s * 37 % 100;
            if k < if (36..56).contains(&s) { 70 } else { 30 } {
                log.push(Entry { t: start + s * 900, app: apps[k as usize % 4].into(), critical: s == 45 });
            }
            s += 1;
        }
        Notifs { log, demo_now: Some(now), ..Default::default() }
    }

    /// The two notifications in the toasts reference.
    pub fn demo_toasts(&mut self) {
        let now = Instant::now();
        let mk = |id, app: &str, summary: &str, body: &str, critical| Notif {
            id,
            app: app.into(),
            summary: summary.into(),
            body: body.into(),
            critical,
            timeout: -1,
            ..Default::default()
        };
        self.incoming(mk(1, "Firefox", "Download finished", "report-final-v3.pdf is ready to open", false), now);
        self.incoming(mk(2, "Discord", "Mia", "are you coming tonight? we are leaving at 8", true), now);
    }
}
