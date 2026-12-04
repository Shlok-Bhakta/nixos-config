// Local dates and times, as JavaScript's Date gives them: months from 0,
// days of the week from Sunday, and out-of-range fields rolling over.
use crate::state::State;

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

/// The date `day` days after (year, month, 1), normalised.
pub fn date(year: i32, month: i32, day: i32) -> Tm {
    local(make(year, month, day, 12))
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

pub const DAYS: [&str; 7] = ["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT"];
pub const MONTHS: [&str; 12] = ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"];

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
