// Local dates and times, as JavaScript's Date gives them: months from 0,
// days of the week from Sunday, and out-of-range fields rolling over.
use crate::state::State;
use jiff::tz::TimeZone;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tm {
    pub year: i32,
    /// 0-11
    pub month: i32,
    pub day: i32,
    pub hour: i32,
    pub min: i32,
    /// 0 = Sunday
    pub wday: i32,
}

/// Seconds since the epoch: the shot's fixed moment, else the clock.
pub fn now(st: &State) -> i64 {
    st.fixed_now.unwrap_or_else(|| unsafe { libc::time(std::ptr::null_mut()) as i64 })
}

pub fn local(t: i64) -> Tm {
    unsafe {
        #[allow(deprecated)]
        let t = t as libc::time_t;
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        Tm { year: tm.tm_year + 1900, month: tm.tm_mon, day: tm.tm_mday, hour: tm.tm_hour, min: tm.tm_min, wday: tm.tm_wday }
    }
}

/// `new Date(year, month, day, hour)`: local time, fields may overflow.
pub fn make(year: i32, month: i32, day: i32, hour: i32) -> i64 {
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        tm.tm_year = year - 1900;
        tm.tm_mon = month;
        tm.tm_mday = day;
        tm.tm_hour = hour;
        tm.tm_isdst = -1;
        libc::mktime(&mut tm) as i64
    }
}

/// The zone this machine is in, for what counts days somewhere else too (ics.rs).
pub fn zone() -> TimeZone {
    TimeZone::try_system().unwrap_or(TimeZone::UTC)
}

/// The machine is in another zone than when last asked: which, and which now.
/// A running program goes by the zone it began in; asked with the clock's
/// check, this has it read the new one (a look at one file otherwise).
pub fn rezoned() -> Option<(TimeZone, TimeZone)> {
    use std::os::unix::fs::MetadataExt;
    type Known = ((u64, u64, i64), TimeZone);
    static KNOWN: std::sync::Mutex<Option<Known>> = std::sync::Mutex::new(None);
    extern "C" {
        fn tzset();
    }
    // (Its own zone, given in TZ, is nobody else's to change.)
    let m = std::fs::metadata("/etc/localtime").ok().filter(|_| std::env::var_os("TZ").is_none())?;
    let is = (m.dev(), m.ino(), m.mtime());
    let mut known = KNOWN.lock().ok()?;
    if known.as_ref().is_some_and(|k| k.0 == is) {
        return None;
    }
    if known.is_some() {
        // (libc looks again only when it is told another name: this is one for
        // the same file, whoever happens to read it meanwhile. A colon before
        // it is none to glibc.)
        std::env::set_var("TZ", "/etc/../etc/localtime");
        unsafe { tzset() };
        std::env::remove_var("TZ");
        unsafe { tzset() };
        jiff::tz::reset_system_time_zone_cache();
    }
    let was = known.replace((is, zone()))?;
    Some((was.1, zone())).filter(|(a, b)| a != b)
}

/// "yyyy-MM-dd" of a moment.
pub fn key(t: i64) -> String {
    let d = local(t);
    format!("{:04}-{:02}-{:02}", d.year, d.month + 1, d.day)
}

/// Whole days between two local dates (DST shifts round away).
pub fn days_between(a: i64, b: i64) -> i64 {
    ((b - a) as f64 / 86400.0).round() as i64
}

/// JavaScript's Math.round: halves go up.
pub fn js_round(v: f64) -> f64 {
    (v + 0.5).floor()
}

/// Where dotshell keeps what should survive a restart.
pub fn state_path(name: &str) -> Option<std::path::PathBuf> {
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".local/state")))?;
    let dir = base.join("dotshell");
    let _ = std::fs::create_dir_all(&dir);
    Some(dir.join(name))
}

/// The FNV-1a hash Emblems.js seeds demo data with.
pub fn hash(s: &str) -> u32 {
    let mut h: u32 = 2166136261;
    for c in s.encode_utf16() {
        h = (h ^ c as u32).wrapping_mul(16777619);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Moves the machine, so only where /etc is one of its own:
    /// bwrap --bind / / --dev /dev --tmpfs /etc --setenv DOTSHELL_MOVE 1 <tests> --ignored another_zone
    #[test]
    #[ignore]
    fn another_zone_is_noticed_while_running() {
        if std::env::var_os("DOTSHELL_MOVE").is_none() {
            return;
        }
        let to = |z: &str| {
            let _ = std::fs::remove_file("/etc/localtime");
            std::os::unix::fs::symlink(format!("/usr/share/zoneinfo/{z}"), "/etc/localtime").unwrap();
        };
        let t = 1_796_403_600; // 4 December 2026, 5 PM in London
        to("America/Chicago");
        assert_eq!((local(t).hour, rezoned().is_none(), rezoned().is_none()), (11, true, true));
        to("Asia/Tokyo");
        let (was, is) = rezoned().expect("it moved");
        assert_eq!((was.iana_name(), is.iana_name()), (Some("America/Chicago"), Some("Asia/Tokyo")));
        assert_eq!((local(t).day, local(t).hour, make(2026, 11, 5, 2)), (5, 2, t));
        assert!(rezoned().is_none() && std::env::var_os("TZ").is_none());
    }
}
