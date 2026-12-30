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
    /// Nothing comes up. Or, between that and everything: it comes up, but
    /// says only whose it is (`veiled`).
    pub quiet: bool,
    pub veiled: bool,
    /// The iPhone's apps say nothing here: they stay on the phone.
    pub phoneless: bool,
    /// Nor does anything while others see the screen (privacy.rs).
    seen: bool,
    /// Nor does anything while a round of focus lasts (timer.rs), and so many
    /// have come since it began.
    focusing: bool,
    held_back: u32,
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
    /// What was last written down of them.
    written: u64,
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
                if name.get(..2).is_some_and(|n| n.eq_ignore_ascii_case("br")) && name[2..].trim().trim_end_matches('/').trim().is_empty() {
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

    /// Those not seen yet, as they come in the list.
    pub fn unread(&self) -> impl Iterator<Item = &Notif> {
        self.list().into_iter().filter(|n| self.unread.contains(&n.id))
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
        // (Gone here only: the phone keeps what was not dismissed by hand.)
        if self.phoneless && n.from_phone() {
            self.forget(n.id);
            self.outbox.push(Ask::Closed(n.id, EXPIRED));
            return;
        }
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
        if n.transient && self.still() == 2 && !n.critical && !n.asked {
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
        let (critical, transient, asked) = (n.critical, n.transient, n.asked);
        let life = Self::life(n);
        if self.focusing && !critical && !transient && !asked {
            self.held_back += 1;
        }
        if self.still() == 2 && !critical && !asked || self.watching && !transient && !critical {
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

    /// How still it is: 0 all, 1 private, 2 quiet.
    pub fn still(&self) -> u8 {
        if self.quiet || self.focusing || self.seen { 2 } else { self.veiled.into() }
    }

    /// Quiet for another reason than a round of focus.
    pub fn held(&self) -> bool {
        self.quiet || self.seen
    }

    /// A round of focus begins, or is over.
    pub fn focus(&mut self, on: bool) {
        if on && !std::mem::replace(&mut self.focusing, on) {
            self.held_back = 0;
        }
        self.focusing = on;
    }

    /// The screen is shared, filmed or on a wall from now on; or no longer.
    pub fn watched(&mut self, on: bool) {
        self.seen = on;
    }

    /// So many came meanwhile, and it is over.
    pub fn missed(&mut self) -> u32 {
        self.focusing = false;
        std::mem::take(&mut self.held_back)
    }

    /// What a toast shows of one: while private no more than whose it is.
    /// (The shell's own say nothing about anybody.)
    pub fn shown(&self, n: &Notif) -> Notif {
        let mut n = n.clone();
        if self.veiled && n.id < TAKE / 2 {
            n.body = "Private".into();
        }
        n
    }

    /// Whether Clear all has anything to do.
    pub fn clearable(&self) -> bool {
        self.tracked.iter().any(|n| !n.transient && n.id < DIALOG)
    }

    /// All, then private, then quiet, by hand: that stays so.
    pub fn hush(&mut self) {
        // (For this round: they come again.)
        if std::mem::take(&mut self.focusing) {
            return;
        }
        // (So they do while the screen is shared, if that is wanted.)
        if std::mem::take(&mut self.seen) && !self.quiet {
            return;
        }
        (self.veiled, self.quiet) = (!self.veiled && !self.quiet, self.veiled && !self.quiet);
        if let Some(p) = crate::when::state_path("quiet").filter(|_| !cfg!(test)) {
            let how = if self.quiet { "" } else { "private" };
            let _ = if self.quiet || self.veiled { std::fs::write(p, how) } else { std::fs::remove_file(p) };
        }
    }

    /// The iPhone's apps are heard here, or not any more; and that in words.
    pub fn mute_phone(&mut self) -> &'static str {
        self.phoneless = !self.phoneless;
        if let Some(p) = crate::when::state_path("iphone-muted").filter(|_| !cfg!(test)) {
            let _ = if self.phoneless { std::fs::write(p, "") } else { std::fs::remove_file(p) };
        }
        if self.phoneless { "iPhone notifications stay on the phone" } else { "iPhone notifications show here" }
    }

    /// Where they wait for the next shell. In memory: what they say is
    /// nobody's to find on the disk.
    fn place() -> Option<std::path::PathBuf> {
        std::env::var_os("XDG_RUNTIME_DIR").filter(|_| !cfg!(test)).map(|d| std::path::PathBuf::from(d).join("dotshell-notifs"))
    }

    /// Those the last shell had, and whether it was to be quiet.
    pub fn kept() -> Notifs {
        let text = Self::place().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
        let mut n = Self::read(&text);
        let how = crate::when::state_path("quiet").filter(|_| !cfg!(test)).and_then(|p| std::fs::read_to_string(p).ok());
        (n.quiet, n.veiled) = how.map_or((false, false), |h| (h.trim() != "private", h.trim() == "private"));
        n.phoneless = !cfg!(test) && crate::when::state_path("iphone-muted").is_some_and(|p| p.exists());
        n
    }

    /// An id none of them has.
    pub fn next(&self) -> u32 {
        self.tracked.iter().map(|n| n.id).filter(|id| *id < 0x2000_0000).max().unwrap_or(0) + 1
    }

    fn read(text: &str) -> Notifs {
        let mut out = Notifs::default();
        let v: serde_json::Value = serde_json::from_str(text).unwrap_or_default();
        for n in v["all"].as_array().into_iter().flatten() {
            let s = |k: &str| n[k].as_str().unwrap_or("").to_string();
            let Some(id) = n["id"].as_u64().map(|i| i as u32) else { continue };
            let actions = n["actions"].as_array().into_iter().flatten().filter_map(|a| Some((a[0].as_str()?.to_string(), a[1].as_str()?.to_string()))).collect();
            out.tracked.push(Notif { id, app: s("app"), summary: s("summary"), body: s("body"), actions, critical: n["critical"] == true, timeout: -1, tag: n["tag"].as_str().map(String::from), chat: n["chat"].as_str().map(String::from), phone: n["phone"] == true, ..Default::default() });
            out.arrived.insert(id, n["at"].as_u64().unwrap_or(0));
            if n["unread"] == true {
                out.unread.insert(id);
            }
        }
        out.log = v["log"].as_array().into_iter().flatten().filter_map(|e| Some(Entry { t: e[0].as_i64()?, critical: e[1].as_bool()? })).collect();
        out.written = out.mark();
        out
    }

    fn text(&self) -> String {
        // (A question's asker is gone with the shell, and so are our own
        // warnings: those are said again if they still hold.)
        let all: Vec<_> = self.tracked.iter().filter(|n| !n.transient && n.id < 0x2000_0000).map(|n| {
            serde_json::json!({ "id": n.id, "app": n.app, "summary": n.summary, "body": n.body, "actions": n.actions, "critical": n.critical, "tag": n.tag, "chat": n.chat, "phone": n.phone, "at": self.arrived.get(&n.id), "unread": self.unread.contains(&n.id) })
        }).collect();
        serde_json::json!({ "all": all, "log": self.log.iter().map(|e| (e.t, e.critical)).collect::<Vec<_>>() }).to_string()
    }

    /// Tells one state of them from another.
    fn mark(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for n in &self.tracked {
            (n.id, self.arrived.get(&n.id), self.unread.contains(&n.id)).hash(&mut h);
        }
        self.log.len().hash(&mut h);
        h.finish()
    }

    /// Now and then: writes them down if they are others.
    pub fn keep(&mut self) {
        let mark = self.mark();
        let Some(path) = Self::place().filter(|_| mark != self.written) else { return };
        self.written = mark;
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let tmp = path.with_extension("tmp");
        let ok = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp).and_then(|mut f| f.write_all(self.text().as_bytes()));
        let _ = ok.and_then(|_| std::fs::rename(&tmp, &path));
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
        let answer = (n.from.is_some() || n.chat.is_some()) && matches!(key, "default" | "reply" | "inline-reply");
        let code = Some(n).filter(|n| crate::imsg::CODE.iter().any(|c| c.0 == key) && (n.chat.is_some() || n.phone)).and_then(|n| crate::imsg::code(&n.body));
        self.outbox.push(match code {
            Some(c) if key == "fill-code" => Ask::Fill(c),
            Some(c) => Ask::Copy(c),
            None if answer => Ask::Chat(n.clone()),
            None => Ask::Action(id, key.to_string()),
        });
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
        self.incoming(Notif { phone: true, ..mk(2, "Discord", "Mia", "are you coming tonight? we are leaving at 8", true) }, now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn between_all_and_nothing_only_what_they_say_is_kept_back() {
        let mut n = Notifs::default();
        let one = |id| Notif { id, app: "Messages".into(), summary: "Ada".into(), body: "secret".into(), timeout: -1, ..Default::default() };
        n.hush();
        assert_eq!(n.still(), 1);
        n.incoming(one(1), Instant::now());
        assert_eq!(n.toasts, [1]);
        let s = n.shown(n.get(1).unwrap());
        assert_eq!((s.summary.as_str(), s.body.as_str()), ("Ada", "Private"));
        // In the panel it is all there; and the shell's own are nobody's.
        assert_eq!(n.get(1).unwrap().body, "secret");
        assert_eq!(n.shown(&one(TAKE)).body, "secret");
        n.hush();
        assert_eq!(n.still(), 2);
        n.incoming(one(2), Instant::now());
        assert_eq!(n.toasts, [1]);
        n.hush();
        assert_eq!((n.still(), n.shown(&one(3)).body.as_str()), (0, "secret"));
    }

    fn one(id: u32, app: &str, timeout: i32) -> Notif {
        Notif { id, app: app.into(), summary: "Hello".into(), timeout, ..Default::default() }
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn what_was_chosen_by_hand_outlasts_a_shared_screen() {
        let mut nf = Notifs::default();
        nf.watched(true);
        assert_eq!(nf.still(), 2);
        nf.watched(false);
        assert_eq!(nf.still(), 0);
        // Switched off meanwhile: off, then and after.
        nf.quiet = true;
        nf.watched(true);
        nf.hush();
        assert_eq!(nf.still(), 0);
        nf.watched(false);
        assert_eq!(nf.still(), 0);
        // And on.
        nf.watched(true);
        nf.hush();
        assert_eq!(nf.still(), 0);
        nf.hush();
        nf.hush();
        nf.watched(false);
        assert_eq!((nf.still(), nf.quiet), (2, true));
    }

    #[test]
    fn the_phone_alone_can_be_mute() {
        let (mut nf, t) = (Notifs::default(), Instant::now());
        let phone = |id, app| Notif { phone: true, ..one(id, app, 1000) };
        nf.mute_phone();
        nf.incoming(phone(1, "WhatsApp"), t);
        assert!(nf.tracked.is_empty() && nf.toasts.is_empty() && nf.log.is_empty());
        // (Not as if dismissed: that would clear it on the phone.)
        assert!(matches!(nf.outbox[..], [Ask::Closed(1, EXPIRED)]));
        // This machine's own, and a file that came from the phone.
        nf.incoming(one(2, "WhatsApp", 1000), t);
        nf.incoming(phone(3, crate::notify::IPHONE), t);
        assert_eq!(nf.toasts, vec![3, 2]);
        nf.mute_phone();
        nf.incoming(phone(4, "WhatsApp"), t);
        assert_eq!(nf.toasts, vec![4, 3, 2]);
    }

    #[test]
    fn an_answer_comes_also_when_others_are_held() {
        let (mut nf, t) = (Notifs::default(), Instant::now());
        nf.focus(true);
        nf.incoming(Notif { transient: true, ..one(1, "Drives", 1000) }, t);
        nf.incoming(one(2, "Mail", 1000), t);
        assert!(nf.toasts.is_empty());
        nf.incoming(Notif { transient: true, asked: true, ..one(3, "Drives", 1000) }, t);
        nf.incoming(Notif { asked: true, ..one(4, "Timer", 1000) }, t);
        assert_eq!((nf.toasts.clone(), nf.missed()), (vec![4, 3], 1));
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
        assert!(matches!(&nf.outbox[0], Ask::Chat(n) if n.body == "hi"));
        other.press(9, "copy-code", None);
        assert_eq!(other.outbox[0], Ask::Action(9, "copy-code".into()));
        // The code in one is copied, or typed.
        for (key, want) in [("copy-code", Ask::Copy("481220".into())), ("fill-code", Ask::Fill("481220".into()))] {
            nf.incoming(Notif { phone: true, body: "Your code is 481 220".into(), actions: crate::imsg::CODE.map(|(k, l)| (k.into(), l.into())).into(), ..one(12, "Mail", 1000) }, Instant::now());
            nf.outbox.clear();
            nf.press(12, key, None);
            assert_eq!(nf.outbox[0], want);
        }
    }

    #[test]
    fn a_letter_of_more_than_a_byte_is_no_tag() {
        assert!(plain("<€> and <b>bold</b>").contains("bold"));
    }

    #[test]
    fn they_are_there_after_a_restart() {
        let (mut nf, t) = (Notifs::default(), Instant::now());
        nf.incoming(Notif { body: "a \"b\"\n€".into(), actions: vec![("default".into(), "Open".into())], ..one(7, "Mail", 1000) }, t);
        nf.incoming(Notif { transient: true, ..one(8, "Volume", 1000) }, t);
        nf.incoming(one(0x2000_0001, "Battery", 0), t);
        let mut back = Notifs::read(&nf.text());
        assert_eq!(back.tracked.iter().map(|n| (n.id, n.body.as_str(), n.actions.len())).collect::<Vec<_>>(), [(7, "a \"b\"\n€", 1)]);
        assert!(back.toasts.is_empty() && back.unread.contains(&7) && back.next() == 8);
        assert_eq!(back.arrived.get(&7), nf.arrived.get(&7));
        assert_eq!(back.mark(), back.written);
        back.close(7, CLOSED);
        assert_ne!(back.mark(), back.written);
        assert!(Notifs::read("not json").tracked.is_empty());
    }
}
