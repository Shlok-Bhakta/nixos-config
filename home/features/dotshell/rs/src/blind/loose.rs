// What was left undone. A plan of the last two days that reads like something
// to do ("Submit reimbursement", "Call the landlord") and was not ticked off
// hangs by a thread into today, with a box to tick. Nothing else asks for
// one: a class or a dinner is over when it is over.
//
// What was ticked is kept as numbers made of a title and its time, for a few
// days: no calendar entry is written down anywhere.
use super::sky::{self, Day, Now, Plan};
use crate::state::State;

/// Days gone by that are looked at (those over today on the curtain).
const BACK: i32 = 2;
/// Ticks are kept for so many days.
const KEEP: i32 = 14;
/// No more of them than this at once: the oldest are let go of.
const MOST: usize = 4;

/// What a thing to do begins with.
const VERBS: &[&str] = &[
    "submit", "call", "pay", "buy", "email", "e-mail", "send", "return", "finish", "fix", "order", "renew", "cancel", "schedule", "register", "apply", "reply", "respond", "print", "clean", "water", "sign", "update",
    "upload", "write", "mail", "ship", "refill", "replace", "repair", "wash", "book", "turn in", "hand in", "pick up", "drop off", "fill out", "fill in", "sign up", "set up", "take out", "ask", "remind", "text", "charge", "pack", "do", "get",
    "todo", "to do", "to-do",
];
/// And what only looks like it.
const NOT: &[&str] = &["call with", "call w/", "call between", "book club", "book fair", "text study", "ship party", "water polo", "water park", "pack meeting", "print shop"];

/// Whether a title reads like something to be done.
fn to_do(title: &str) -> bool {
    let s = title.trim().trim_start_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    let begins = |v: &&str| s.strip_prefix(*v).is_some_and(|r| r.starts_with([' ', ':']));
    VERBS.iter().any(|v| begins(&v)) && !NOT.iter().any(|v| s == *v || begins(&v))
}

/// A plan as a number.
pub fn key(p: &Plan) -> u64 {
    let bytes = p.title.bytes().chain(p.start.to_le_bytes());
    bytes.fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}

/// Something left over: its day, itself, and whether it was ticked just now
/// (it stays in the list until the curtain is up, so a slip can be undone).
#[derive(Clone, Debug)]
pub struct Loose {
    pub day: i32,
    pub key: u64,
    pub name: String,
    pub done: bool,
}

/// What was ticked, and the day it was for.
#[derive(Default)]
pub struct Ticks {
    done: Vec<(u64, i32)>,
    /// Ticked since the curtain came down.
    fresh: Vec<u64>,
    /// Goes up with every change.
    pub rev: u64,
    kept: bool,
}

impl Ticks {
    pub fn load(text: &str) -> Ticks {
        let one = |l: &str| l.split_once(' ').and_then(|(k, d)| Some((u64::from_str_radix(k, 16).ok()?, d.parse().ok()?)));
        Ticks { done: text.lines().filter_map(one).collect(), kept: true, ..Default::default() }
    }

    fn has(&self, k: u64) -> bool {
        self.done.iter().any(|d| d.0 == k)
    }

    /// Ticked, or after all not.
    pub fn turn(&mut self, l: &Loose, today: i32) {
        if self.has(l.key) {
            self.done.retain(|d| d.0 != l.key);
        } else {
            self.done.push((l.key, l.day));
            self.fresh.push(l.key);
        }
        self.done.retain(|d| d.1 > today - KEEP);
        self.rev += 1;
        if self.kept {
            crate::launcher::save("ticked", &self.done.iter().map(|(k, d)| format!("{k:x} {d}\n")).collect::<String>());
        }
    }

    /// The curtain is up: what was ticked is gone for good.
    pub fn settle(&mut self) {
        if !self.fresh.is_empty() {
            self.fresh.clear();
            self.rev += 1;
        }
    }
}

/// What is left over from the days before today, the oldest first.
pub fn left(st: &State, now: &Now) -> Vec<Loose> {
    let often = st.calendar.routine();
    let mut v = vec![];
    for n in now.day - BACK..now.day {
        let d = Day::get(st, n, Some(&often));
        let fits = |p: &&Plan| !p.routine && p.link.is_none() && p.first && p.last && to_do(&p.title);
        v.extend(d.all.iter().chain(&d.timed).filter(fits).map(|p| (n, key(p), p.name())).filter_map(|(day, key, name)| {
            let done = st.ticks.has(key);
            (!done || st.ticks.fresh.contains(&key)).then_some(Loose { day, key, name, done })
        }));
    }
    let much = v.len().saturating_sub(MOST);
    v.split_off(much)
}

/// "Monday", or "Yesterday": whose day it was.
pub fn whose(day: i32, today: i32) -> &'static str {
    if today - day == 1 { "Yesterday" } else { sky::WEEKDAYS[sky::wday(day)] }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar::Event;

    #[test]
    fn what_reads_like_something_to_do() {
        for s in ["Submit reimbursement", "Call the landlord", "pay rent", "Turn in: lab 3", "🧾 Send invoice", "TODO: taxes", "- buy milk"] {
            assert!(to_do(s), "{s}");
        }
        for s in ["Callback", "Standup", "CS 301 homework 7", "Call with Sam", "Payday", "Book club", "Dinner", "Shipping review", "", "Call"] {
            assert!(!to_do(s), "{s}");
        }
    }

    #[test]
    fn it_hangs_until_it_is_ticked() {
        let mut st = State::default();
        let today = sky::civil(2026, 11, 30);
        st.fixed_now = Some(sky::dawn(today) + 3600);
        let ev = |title: &str, n: i32| Event { title: title.into(), start: sky::dawn(n) + 3600, end: sky::dawn(n) + 7200, ..Default::default() };
        st.calendar.events = vec![ev("Pay rent", today - 3), ev("Submit form", today - 2), ev("Dinner", today - 2), ev("Call the vet", today - 1), ev("Buy milk", today)];
        let now = Now::awake(&st);
        let names = |st: &State| left(st, &now).iter().map(|l| (l.name.clone(), l.done)).collect::<Vec<_>>();
        assert_eq!(names(&st), [("Submit form".into(), false), ("Call the vet".into(), false)]);
        let l = left(&st, &now);
        st.ticks.turn(&l[0], today);
        assert_eq!(names(&st)[0], ("Submit form".into(), true));
        st.ticks.turn(&l[0], today);
        assert_eq!(names(&st)[0], ("Submit form".into(), false));
        st.ticks.turn(&l[0], today);
        st.ticks.settle();
        assert_eq!(names(&st), [("Call the vet".into(), false)]);
        // Moved to another day it is another thing.
        st.calendar.events[1].start += 60;
        assert_eq!(names(&st).len(), 2);
    }

    #[test]
    fn nothing_of_a_title_is_written_down() {
        let t = Ticks::load("ff 20000\nnonsense\n1a 20001\n");
        assert!(t.has(0xff) && t.has(0x1a) && t.done.len() == 2);
    }
}
