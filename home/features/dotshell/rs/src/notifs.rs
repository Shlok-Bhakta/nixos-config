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
/// Ids from here on are take/'s own (the server counts from 1).
pub const TAKE: u32 = 0x4000_0000;

/// So many stay in the panel; then the oldest goes for a new one.
const KEPT: usize = 200;

/// One arrival today, for the day ring.
#[derive(Clone, Debug)]
pub struct Entry {
    /// Seconds since the epoch.
    pub t: i64,
    pub critical: bool,
}

#[derive(Default)]
pub struct Notifs {
    pub quiet: bool,
    /// Everything the server holds, toast-only (transient) ones included.
    pub tracked: Vec<Notif>,
    /// Arrival times by id (ms since the epoch), for ages and the order.
    arrived: HashMap<u32, u64>,
    unread: HashSet<u32>,
    /// What the open panel marks as new: unread when it opened, and
    /// whatever came since. Gone once it closes.
    pub fresh: HashSet<u32>,
    /// Shown as toasts, newest first.
    pub toasts: Vec<u32>,
    /// When each toast whose clock runs leaves.
    due: HashMap<u32, Instant>,
    /// What the others have left: the one under the pointer, or all of them
    /// while they are covered. In neither: it stays.
    left: HashMap<u32, Duration>,
    /// True while a dropdown hides the toasts.
    covered: bool,
    /// By what, as far as it is there (toasts.rs).
    pub cover: crate::toasts::Cover,
    /// True while the Notif dropdown is open: nothing arriving then is unread.
    watching: bool,
    /// Today's arrivals, for the ribbon.
    pub log: Vec<Entry>,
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

    /// When it came (ms since the epoch), the later of two at once last.
    pub fn when(&self, id: u32) -> (u64, u32) {
        (self.arrived.get(&id).copied().unwrap_or(0), id)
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
        let t = self.demo_now.unwrap_or((now_ms() / 1000) as i64);
        self.log.push(Entry { t, critical: n.critical });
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
                if !self.tracked[i].transient {
                    self.news(id);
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
        // (Another app's tag is another thing, whatever it is called.)
        let old = n.tag.as_ref().and_then(|_| self.tracked.iter().find(|o| o.tag == n.tag && o.app == n.app).map(|o| o.id));
        if old.is_none() && !n.transient {
            self.record(&n);
        }
        let id = n.id;
        self.arrived.insert(id, now_ms());
        if !n.transient {
            self.news(id);
        }
        self.tracked.push(n);
        // In before the old one is out, so the toasts never blink away.
        let at = old.and_then(|o| self.toasts.iter().position(|t| *t == o)).map_or(-1, |p| p as i32);
        self.show(id, at, now);
        if let Some(o) = old {
            self.close(o, EXPIRED);
        }
        // (Nobody reads back this far; and they would be laid out each time.)
        let kept = |n: &&Notif| !n.transient && !n.critical && n.id < TAKE && !self.toasts.contains(&n.id);
        if self.tracked.iter().filter(kept).count() > KEPT {
            let oldest = self.tracked.iter().filter(kept).map(|n| self.when(n.id)).min();
            oldest.into_iter().for_each(|o| self.close(o.1, EXPIRED));
        }
    }

    /// Not seen yet: the bar's beads have it, or the panel if it is open.
    fn news(&mut self, id: u32) {
        if self.watching { &mut self.fresh } else { &mut self.unread }.insert(id);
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
        self.toasts = next;
        self.due.remove(&id);
        self.left.remove(&id);
        if let Some(d) = life {
            self.left.insert(id, d);
        }
        self.schedule();
        self.clocks(now);
    }

    fn drop_toast(&mut self, id: u32) {
        self.toasts.retain(|t| *t != id);
        self.schedule();
    }

    /// Only a toast on screen has a clock (or a hold).
    fn schedule(&mut self) {
        let shown = &self.toasts;
        self.due.retain(|id, _| shown.contains(id));
        self.left.retain(|id, _| shown.contains(id));
        if self.held.map_or(false, |h| !shown.contains(&h)) {
            self.held = None;
        }
    }

    /// Every clock runs or stands as it should from now on: not while its
    /// toast is covered or under the pointer.
    fn clocks(&mut self, now: Instant) {
        for id in &self.toasts {
            if self.covered || self.held == Some(*id) {
                if let Some(d) = self.due.remove(id) {
                    self.left.insert(*id, d.saturating_duration_since(now));
                }
            } else if let Some(d) = self.left.remove(id) {
                self.due.insert(*id, now + d);
            }
        }
    }

    /// The pointer is over toast `id` now (None: over none).
    pub fn hover(&mut self, id: Option<u32>, now: Instant) {
        if id == self.held {
            return;
        }
        // (Let go of, it stays a moment more.)
        if let Some(d) = self.held.and_then(|old| self.left.get_mut(&old)) {
            *d = (*d).max(Duration::from_secs(1));
        }
        self.held = id;
        self.clocks(now);
    }

    /// Follows the open dropdown. True if anything changed.
    pub fn sync(&mut self, watching: bool, covered: bool, now: Instant) -> bool {
        let mut changed = false;
        if watching != self.watching {
            self.watching = watching;
            changed = true;
            self.fresh.clear();
            if watching {
                self.fresh = std::mem::take(&mut self.unread);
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
            self.clocks(now);
        }
        changed
    }

    /// Time passing: toasts whose clock ran out, and toast-only notifications whose toast has gone. True if anything changed.
    pub fn reap(&mut self, now: Instant) -> bool {
        let before = (self.toasts.len(), self.tracked.len());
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
        self.due.values().copied().min()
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
        self.fresh.remove(&id);
        self.schedule();
    }

    /// Whether Clear all has anything to do.
    pub fn clearable(&self) -> bool {
        self.tracked.iter().any(|n| !n.transient && n.id < DIALOG)
    }

    /// Everything in the panel goes, but for a question still waiting for
    /// its answer (`dotshell dialog`): clearing is not answering.
    pub fn clear(&mut self) {
        let ids: Vec<u32> = self.list().iter().map(|n| n.id).filter(|id| *id < DIALOG).collect();
        for id in ids {
            self.close(id, DISMISSED);
        }
    }

    /// The user is done with it.
    pub fn dismiss(&mut self, id: u32) {
        self.close(id, DISMISSED);
    }

    /// Runs an action, now: that closes the notification unless it is
    /// resident. (What its card does on the way out is the view's business.)
    pub fn act(&mut self, id: u32, key: &str) {
        let Some(n) = self.get(id) else { return };
        let stays = n.resident;
        let answer = n.from.is_some() && matches!(key, "default" | "reply" | "inline-reply");
        self.outbox.push(if answer { Ask::Chat(n.summary.clone(), n.body.clone()) } else { Ask::Action(id, key.to_string()) });
        if !stays {
            self.close(id, DISMISSED);
        }
    }

    /// Pressed on its card: that action, if its sender has not just taken it
    /// back or (`says`, a button's words) made another of it.
    pub fn press(&mut self, id: u32, key: &str, says: Option<&str>) {
        if self.get(id).is_some_and(|n| n.actions.iter().any(|a| a.0 == key && says.is_none_or(|s| a.1 == s))) {
            self.act(id, key);
        }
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
        let mut log = vec![];
        let mut s = 30i64;
        while s * 900 < now - start {
            let k = s * 37 % 100;
            if k < if (36..56).contains(&s) { 70 } else { 30 } {
                log.push(Entry { t: start + s * 900, critical: s == 45 });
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

#[cfg(test)]
mod tests {
    use super::*;

    fn one(id: u32, app: &str, timeout: i32) -> Notif {
        Notif { id, app: app.into(), summary: "Hello".into(), timeout, ..Default::default() }
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn one_under_the_pointer_stays_when_it_is_updated() {
        let (mut nf, t) = (Notifs::default(), Instant::now());
        nf.incoming(one(1, "Mail", 1000), t);
        nf.hover(Some(1), t + ms(500));
        nf.incoming(Notif { body: "more".into(), ..one(1, "Mail", 1000) }, t + ms(600));
        nf.hover(Some(1), t + ms(616));
        nf.reap(t + ms(5000));
        assert_eq!(nf.toasts, [1]);
        // Let go of, it has its new time.
        nf.hover(None, t + ms(5000));
        nf.reap(t + ms(5900));
        assert_eq!(nf.toasts, [1]);
        nf.reap(t + ms(6001));
        assert!(nf.toasts.is_empty());
    }

    #[test]
    fn a_clock_stands_only_while_its_own_toast_is_covered() {
        let (mut nf, t) = (Notifs::default(), Instant::now());
        nf.incoming(one(1, "Mail", 1000), t);
        nf.sync(false, true, t + ms(400));
        // This one comes when the dropdown has been open for ten seconds.
        nf.incoming(one(2, "Chat", 1000), t + ms(10_400));
        nf.sync(false, false, t + ms(10_500));
        nf.reap(t + ms(11_000));
        assert_eq!(nf.toasts, [2, 1]);
        nf.reap(t + ms(11_101));
        assert_eq!(nf.toasts, [2]);
        nf.reap(t + ms(11_501));
        assert!(nf.toasts.is_empty());
    }

    #[test]
    fn the_oldest_goes_when_there_are_too_many() {
        let (mut nf, mut t) = (Notifs::default(), Instant::now());
        nf.incoming(Notif { critical: true, ..one(1, "Mail", 1000) }, t);
        for id in 2..KEPT as u32 + 12 {
            nf.incoming(one(id, "Mail", 1), t);
            t += ms(20);
            nf.reap(t);
        }
        // (The last was a toast still when it came, and the critical one is
        // not counted.)
        assert_eq!(nf.list().len(), KEPT + 2);
        assert!(nf.get(1).is_some() && nf.get(2).is_none() && nf.get(KEPT as u32 + 11).is_some());
        assert!(nf.outbox.iter().any(|a| matches!(a, Ask::Closed(2, _))));
    }

    #[test]
    fn a_tag_replaces_its_own_apps_only() {
        let (mut nf, t) = (Notifs::default(), Instant::now());
        let tagged = |id, app| Notif { tag: Some("level".into()), ..one(id, app, -1) };
        nf.incoming(tagged(1, "Volume"), t);
        nf.incoming(tagged(2, "Music"), t);
        assert_eq!(nf.toasts, [2, 1]);
        assert_ne!(crate::cards::key(nf.get(1).unwrap()), crate::cards::key(nf.get(2).unwrap()));
        nf.incoming(tagged(3, "Volume"), t);
        assert_eq!(nf.toasts, [2, 3]);
        assert_eq!(nf.outbox, [Ask::Closed(1, EXPIRED)]);
        // Someone's message is answered in Messages, not where it came from.
        let from = Some(crate::imsg::Sender { key: "1".into(), photo: None });
        nf.incoming(Notif { from, body: "hi".into(), actions: vec![("default".into(), "".into()), ("copy-code".into(), "Copy".into())], ..one(9, "Messages", 1000) }, Instant::now());
        nf.outbox.clear();
        let mut other = Notifs { tracked: nf.tracked.clone(), ..Default::default() };
        nf.press(9, "default", None);
        assert_eq!(nf.outbox[0], Ask::Chat("Hello".into(), "hi".into()));
        other.press(9, "copy-code", None);
        assert_eq!(other.outbox[0], Ask::Action(9, "copy-code".into()));
    }
}
