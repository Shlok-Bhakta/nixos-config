// What the bar's things say of themselves when they are pointed at: what is
// so and what a click does, in a line or two. A joke comes last or not at all.
use super::Act;
use crate::blind::sky;
use crate::blind::thread::Spot;
use crate::calendar::Event;
use crate::pilot::{Light, STEPS};
use crate::state::State;
use std::time::Instant;

/// So long before it begins something is soon (as calendar.rs has it).
const SOON: i64 = 15 * 60;

/// What begins next, if that is soon, and in the minute in which it does.
pub fn next(st: &State) -> Option<&Event> {
    let now = crate::when::now(st);
    st.calendar.events.iter().find(|e| !e.all_day && e.start - now <= SOON && e.start.div_euclid(60) >= now.div_euclid(60))
}

/// How long until then, by the clock's minutes ("12M"): what is at two is a
/// minute away as long as the clock says 1:59.
pub fn wait(e: &Event, now: i64) -> String {
    match e.start.div_euclid(60) - now.div_euclid(60) {
        m if m <= 0 => "NOW".into(),
        m => format!("{m}M"),
    }
}

fn proper(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + &c.as_str().to_lowercase())
}

/// "a, b and 2 more"
fn names(l: &[String]) -> String {
    match l {
        [] => String::new(),
        [a] => a.clone(),
        [a, b] => format!("{a} and {b}"),
        [a, b, more @ ..] => format!("{a}, {b} and {} more", more.len()),
    }
}

fn one(s: &str) -> String {
    let s: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() > 48 { s.chars().take(47).collect::<String>().trim_end().to_string() + "…" } else { s }
}

/// Minutes and up: nobody waits for a battery by the second.
fn long(secs: f64) -> String {
    crate::timer::spoken((secs / 60.0).round() as i64 * 60)
}

fn plan(p: &sky::Plan) -> String {
    let mut s = format!("{}\n{}", one(&p.title), sky::trange(p));
    if !p.place.trim().is_empty() {
        s += &format!(", {}", one(&p.place));
    }
    s
}

fn space(st: &State, id: i64, name: &str) -> Option<String> {
    let lamp = st.bar.lamps.iter().find(|l| l.space == id);
    let what = match lamp.map(|l| (l.light, l.dots)) {
        Some((Some(Light::Failed), _)) => "a command failed. Click to see it.".to_string(),
        Some((Some(Light::Waiting), _)) => "a command waits for you. Click to go there.".into(),
        Some((Some(Light::Done), _)) => "a command is done. Click to see it.".into(),
        Some((None, n)) if n > 0 => format!("a command has run for over {}.", crate::timer::spoken(STEPS[(n as usize - 1).min(STEPS.len() - 1)] as i64)),
        _ if st.bar.urgent.contains(&id) => "a window asks for you.".into(),
        // (Its number says the rest.)
        _ => return None,
    };
    Some(format!("Workspace {name}: {what}"))
}

pub fn words(st: &State, spots: &[Spot], act: &Act, quip: &str, now: Instant) -> Option<String> {
    let d = &st.bar;
    Some(match act {
        Act::Space(id, name) => return space(st, *id, name),
        Act::Cup => {
            let s = if d.lid {
                "Staying awake, with the lid shut too. Click to stop, hold for only while it is open."
            } else if d.plugged {
                "Staying awake. Click to stop, hold for with the lid shut too."
            } else {
                "Staying awake. Click to stop."
            };
            if quip.is_empty() { s.into() } else { format!("{s}\n{quip}") }
        }
        Act::Panel("Power") => {
            let pct = (d.battery * 100.0).round() as i32;
            let t = st.machine.battery_time;
            match (d.charging, t >= 60.0) {
                (true, _) if pct >= 100 => "Battery full, plugged in".into(),
                (true, true) => format!("Battery {pct}%, full in {}", long(t)),
                (true, false) => format!("Battery {pct}%, plugged in"),
                (false, true) => format!("Battery {pct}%, {} left", long(t)),
                (false, false) => format!("Battery {pct}%"),
            }
        }
        Act::Panel("Notif") => {
            let quiet = if d.still > 0 { "\nDo not disturb is on" } else { "" };
            let new = d.beads.iter().flatten().count();
            let mut from: Vec<String> = vec![];
            for n in st.notifs.unread() {
                if !from.contains(&n.app) && !n.app.is_empty() {
                    from.push(n.app.clone());
                }
            }
            match (new, st.notifs.list().len()) {
                (0, 0) => format!("No notifications{quiet}"),
                (0, n) => format!("Nothing new, {n} kept{quiet}"),
                (n, _) if from.is_empty() => format!("{} new{quiet}", if n >= 6 { "6 or more".into() } else { n.to_string() }),
                (n, _) => format!("{} new: {}{quiet}", if n >= 6 { "6 or more".into() } else { n.to_string() }, names(&from)),
            }
        }
        Act::Panel("Settings") => {
            let net = if d.wired { "Wired".into() } else { d.wifi.map_or("Offline".into(), |p| format!("Wi-Fi {p}%")) };
            let vpn = if d.vpn { " with VPN" } else { "" };
            let sound = if d.muted { "muted".into() } else { format!("sound {}%", (d.volume * 100.0).round() as i32) };
            format!("Settings\n{net}{vpn}, {sound}")
        }
        Act::Timer => {
            let t = st.timer.current.as_ref()?;
            let (at, left) = (crate::when::now(st), t.left(crate::when::now(st)));
            let left = if left >= 60 { crate::timer::spoken((left + 59) / 60 * 60) } else { "less than a minute".into() };
            if t.paused.is_some() {
                format!("{}, paused with {left} left", t.name())
            } else {
                let end = crate::when::local(at + t.left(at));
                let m = end.hour * 60 + end.min;
                format!("{}, {left} left, until {} {}", t.name(), sky::tclock(m), if m < 720 { "AM" } else { "PM" })
            }
        }
        // The date, and what was said lately.
        Act::Panel("Clock") | Act::Date => {
            let day = sky::Now::of(st).day;
            let (_, m, n) = sky::ymd(day);
            let date = format!("{}, {} {n}", ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"][sky::wday(day)], proper(sky::MONTHS[m as usize]));
            match st.said.list(now, crate::tip::LATELY) {
                Some(l) => format!("{date}\n{l}"),
                None => date,
            }
        }
        Act::Soon => {
            let e = next(st)?;
            let (a, b) = (crate::when::local(e.start), crate::when::local(e.end));
            let p = sky::Plan { from: a.hour * 60 + a.min, to: b.hour * 60 + b.min, title: e.title.clone(), place: e.location.clone(), color: d.soon.unwrap_or(crate::theme::TEXT), routine: false, first: true, last: true, start: e.start, end: e.end, link: None, unsure: e.unsure };
            plan(&p)
        }
        Act::Plan(i) => plan(&spots.get(*i)?.plan),
        Act::Offline => "Offline. Click for the networks.".into(),
        Act::Muted => "The sound is off. Click for the volume.".into(),
        Act::Stick => {
            let s = crate::sticks::tip(st);
            if s.is_empty() { return None } else { proper_first(&s) }
        }
        Act::Privacy => {
            if d.film.is_some() {
                return Some("Filming the screen. Click to end it.".into());
            }
            let s = st.privacy.tip();
            if s.is_empty() { return None } else { proper_first(&s) }
        }
        Act::Cuts => format!("Writing the film, {}% done. Click to stop.", d.cuts?),
        _ => return None,
    })
}

/// Its first letter a capital, the rest as it is.
fn proper_first(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str())
}
