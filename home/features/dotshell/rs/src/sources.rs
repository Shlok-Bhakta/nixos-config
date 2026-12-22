// Where the bar's facts come from. Files are read in-process; the only
// processes are long-lived watchers (nmcli monitor, pactl subscribe) and a
// short read when one of them says something changed.
use crate::bar::Ws;
use std::fs;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Command, Stdio};

// ---- Hyprland ---------------------------------------------------------------

pub fn hypr_dir() -> Option<PathBuf> {
    let sig = std::env::var("HYPRLAND_INSTANCE_SIGNATURE").ok()?;
    let run = std::env::var("XDG_RUNTIME_DIR").ok()?;
    Some(PathBuf::from(run).join("hypr").join(sig))
}

pub fn hypr(cmd: &str) -> Option<String> {
    let mut s = UnixStream::connect(hypr_dir()?.join(".socket.sock")).ok()?;
    s.write_all(cmd.as_bytes()).ok()?;
    let mut out = String::new();
    s.read_to_string(&mut out).ok()?;
    Some(out)
}

pub fn dispatch(what: &str) {
    let _ = hypr(&format!("dispatch {what}"));
}

/// A workspace's id. Hyprland 0.57 sends one for numbered workspaces only, and
/// those may show a name (the letters, 11 and up); see `space_id` for the rest.
pub fn id_of(w: &serde_json::Value) -> i64 {
    match w["id"].as_i64().or_else(|| w["address"].as_str()?.parse().ok()) {
        Some(n) if n > 0 => n,
        _ => space_id(w["name"].as_str().unwrap_or("")),
    }
}

/// A workspace's id from its name alone: a number is itself, a named one a
/// stable negative made from the name (as Hyprland's own named ids are).
pub fn space_id(name: &str) -> i64 {
    match name.parse::<i64>() {
        Ok(n) if n > 0 => n,
        _ => -1 - (name.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3)) >> 33) as i64,
    }
}

/// Workspaces in bar order (numbers, then names), active per monitor, focused monitor.
pub fn workspaces(urgent: &[i64]) -> (Vec<Ws>, Vec<(String, i64)>, String) {
    let mut ws: Vec<Ws> = vec![];
    if let Some(Ok(serde_json::Value::Array(list))) = hypr("j/workspaces").map(|t| serde_json::from_str(&t)) {
        for w in list {
            let name = w["name"].as_str().unwrap_or("").to_string();
            if name.starts_with("special") {
                continue;
            }
            let id = id_of(&w);
            ws.push(Ws { id, name, monitor: w["monitor"].as_str().unwrap_or("").into(), urgent: urgent.contains(&id) });
        }
    }
    ws.sort_by(|a, b| match (a.id > 0, b.id > 0) {
        (true, true) => a.id.cmp(&b.id),
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        _ => a.name.cmp(&b.name),
    });
    let (mut active, mut focused) = (vec![], String::new());
    if let Some(Ok(serde_json::Value::Array(list))) = hypr("j/monitors").map(|t| serde_json::from_str(&t)) {
        for m in list {
            let name = m["name"].as_str().unwrap_or("").to_string();
            active.push((name.clone(), id_of(&m["activeWorkspace"])));
            if m["focused"].as_bool() == Some(true) {
                focused = name;
            }
        }
    }
    (ws, active, focused)
}

/// Hyprland's general:gaps_out as [top, right, bottom, left]: the space between
/// the screen edge and a tiled window's border. The bar insets by it so its
/// ends line up with the windows under it. Older Hyprland reports one "int".
pub fn gaps_out() -> Option<[i32; 4]> {
    let v: serde_json::Value = serde_json::from_str(&hypr("j/getoption general:gaps_out")?).ok()?;
    if let Some(n) = v["int"].as_i64() {
        return Some([n as i32; 4]);
    }
    let css = v["css"].as_str().or_else(|| v["custom"].as_str())?;
    let n: Vec<i32> = css.split_whitespace().filter_map(|t| t.parse().ok()).collect();
    // CSS shorthand: 1 to 4 values.
    match n[..] {
        [a] => Some([a; 4]),
        [a, b] => Some([a, b, a, b]),
        [a, b, c] => Some([a, b, c, b]),
        [a, b, c, d] => Some([a, b, c, d]),
        _ => None,
    }
}

/// The workspace a window (event address, no 0x) sits on.
pub fn window_space(addr: &str) -> Option<i64> {
    let list: serde_json::Value = serde_json::from_str(&hypr("j/clients")?).ok()?;
    let want = format!("0x{addr}");
    list.as_array()?.iter().find(|c| c["address"].as_str() == Some(&want)).map(|c| id_of(&c["workspace"]))
}

// ---- clock ------------------------------------------------------------------

/// "hh:mm" on a 12-hour clock, as Sys.qml shows it; and seconds to the next minute.
pub fn clock() -> (String, u64) {
    unsafe {
        let t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        let h = if tm.tm_hour % 12 == 0 { 12 } else { tm.tm_hour % 12 };
        (format!("{:02}:{:02}", h, tm.tm_min), (60 - tm.tm_sec as u64).max(1))
    }
}

// ---- processor --------------------------------------------------------------

#[derive(Default)]
pub struct Cpu {
    last: Vec<(u64, u64)>,
    /// Total load 0-1 from the last sample (none from the first).
    pub total: Option<f32>,
    pub threads: Vec<f32>,
}

impl Cpu {
    /// Per-thread load steps 0-5, from the change since the last call.
    pub fn sample(&mut self) -> Option<Vec<u8>> {
        let text = fs::read_to_string("/proc/stat").ok()?;
        let mut ticks = vec![];
        let mut levels = vec![];
        self.threads.clear();
        self.total = if self.last.is_empty() { None } else { Some(0.0) };
        for line in text.lines() {
            if !line.starts_with("cpu") {
                break;
            }
            let f: Vec<u64> = line.split_whitespace().skip(1).take(8).map(|v| v.parse().unwrap_or(0)).collect();
            let all: u64 = f.iter().sum();
            let idle = f.get(3).unwrap_or(&0) + f.get(4).unwrap_or(&0);
            let i = ticks.len();
            ticks.push((all, idle));
            if let Some(&(was_all, was_idle)) = self.last.get(i) {
                if all > was_all {
                    let p = 1.0 - (idle - was_idle.min(idle)) as f64 / (all - was_all) as f64;
                    if i == 0 {
                        self.total = Some(p as f32);
                        continue;
                    }
                    self.threads.push(p.clamp(0.,1.) as f32);
                    levels.push(if p < 0.08 { 0 } else if p < 0.3 { 1 } else if p < 0.55 { 2 } else if p < 0.8 { 3 } else if p < 0.95 { 4 } else { 5 });
                    continue;
                }
            }
            if i > 0 {
                self.threads.push(0.);
                levels.push(0);
            }
        }
        let first = self.last.is_empty();
        self.last = ticks;
        if first { None } else { Some(levels) }
    }
}

// ---- power, backlight, bluetooth ---------------------------------------------

fn first_dir(base: &str, prefix: &str, needs: &str) -> Option<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(base).ok()?.flatten().map(|e| e.path())
        .filter(|p| p.file_name().map_or(false, |n| n.to_string_lossy().starts_with(prefix)) && p.join(needs).exists())
        .collect();
    v.sort();
    v.into_iter().next()
}

fn read_num(p: PathBuf) -> Option<f32> {
    fs::read_to_string(p).ok()?.trim().parse().ok()
}

pub struct Sysfs {
    backlight: Option<PathBuf>,
}

impl Sysfs {
    pub fn probe() -> Sysfs {
        Sysfs {
            backlight: first_dir("/sys/class/backlight", "", "max_brightness"),
        }
    }
    /// The backlight's name and the raw value for level `v`. The file is
    /// root's; logind sets it for the session (as brightnessctl does).
    pub fn backlight_raw(&self, v: f32) -> Option<(String, u32)> {
        let b = self.backlight.as_ref()?;
        let max = read_num(b.join("max_brightness"))?;
        let name = b.file_name()?.to_string_lossy().into_owned();
        Some((name, (v.clamp(0.01, 1.0) * max).round() as u32))
    }
    pub fn brightness(&self) -> f32 {
        let Some(b) = &self.backlight else { return -1.0 };
        match (read_num(b.join("brightness")), read_num(b.join("max_brightness"))) {
            (Some(v), Some(m)) if m > 0.0 => (v / m).clamp(0.0, 1.0),
            _ => -1.0,
        }
    }
}

/// A kernel uevent socket: says when the backlight changes.
pub fn uevents() -> Option<std::os::fd::OwnedFd> {
    use std::os::fd::FromRawFd;
    unsafe {
        let fd = libc::socket(libc::AF_NETLINK, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK, libc::NETLINK_KOBJECT_UEVENT);
        if fd < 0 {
            return None;
        }
        let mut sa: libc::sockaddr_nl = std::mem::zeroed();
        sa.nl_family = libc::AF_NETLINK as u16;
        sa.nl_groups = 1;
        if libc::bind(fd, &sa as *const _ as *const libc::sockaddr, std::mem::size_of::<libc::sockaddr_nl>() as u32) < 0 {
            libc::close(fd);
            return None;
        }
        Some(std::os::fd::OwnedFd::from_raw_fd(fd))
    }
}

pub fn spawn(cmd: &[&str]) {
    let cmd: Vec<String> = cmd.iter().map(|s| s.to_string()).collect();
    std::thread::spawn(move || {
        let _ = Command::new(&cmd[0]).args(&cmd[1..]).stdout(Stdio::null()).stderr(Stdio::null()).status();
    });
}

#[cfg(test)]
mod space_tests {
    use super::*;

    /// A lettered workspace goes by its number, so it sorts, matches and
    /// is focused as one; a truly named one keeps its negative id.
    #[test]
    fn letters_are_numbers() {
        let v = |t: &str| id_of(&serde_json::from_str(t).unwrap());
        assert_eq!(v(r#"{"address":"22","id":22,"name":"P"}"#), 22);
        assert_eq!(v(r#"{"address":"22","name":"P"}"#), 22);
        assert_eq!(v(r#"{"address":"3","id":3,"name":"3"}"#), 3);
        assert_eq!(v(r#"{"address":"P","name":"P"}"#), space_id("P"));
        assert!(space_id("P") < 0);
    }
}
