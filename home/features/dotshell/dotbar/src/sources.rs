// Where the bar's facts come from. Files are read in-process; the only
// processes are long-lived watchers (nmcli monitor, pactl subscribe) and a
// short read when one of them says something changed.
use crate::bar::Ws;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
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

/// Workspaces in bar order (numbers, then names), active per monitor, focused monitor.
pub fn workspaces(urgent: &[i64]) -> (Vec<Ws>, Vec<(String, i64)>, String) {
    let mut ws: Vec<Ws> = vec![];
    if let Some(Ok(serde_json::Value::Array(list))) = hypr("j/workspaces").map(|t| serde_json::from_str(&t)) {
        for w in list {
            let name = w["name"].as_str().unwrap_or("").to_string();
            if name.starts_with("special") {
                continue;
            }
            let id = w["id"].as_i64().unwrap_or(0);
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
            active.push((name.clone(), m["activeWorkspace"]["id"].as_i64().unwrap_or(0)));
            if m["focused"].as_bool() == Some(true) {
                focused = name;
            }
        }
    }
    (ws, active, focused)
}

/// The workspace a window (event address, no 0x) sits on.
pub fn window_space(addr: &str) -> Option<i64> {
    let list: serde_json::Value = serde_json::from_str(&hypr("j/clients")?).ok()?;
    let want = format!("0x{addr}");
    list.as_array()?.iter().find(|c| c["address"].as_str() == Some(&want))?["workspace"]["id"].as_i64()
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
}

impl Cpu {
    /// Per-thread load steps 0-5, from the change since the last call.
    pub fn sample(&mut self) -> Option<Vec<u8>> {
        let text = fs::read_to_string("/proc/stat").ok()?;
        let mut ticks = vec![];
        let mut levels = vec![];
        for line in text.lines() {
            if !line.starts_with("cpu") {
                break;
            }
            let f: Vec<u64> = line.split_whitespace().skip(1).take(8).map(|v| v.parse().unwrap_or(0)).collect();
            let all: u64 = f.iter().sum();
            let idle = f.get(3).unwrap_or(&0) + f.get(4).unwrap_or(&0);
            let i = ticks.len();
            ticks.push((all, idle));
            if i == 0 {
                continue;
            }
            if let Some(&(was_all, was_idle)) = self.last.get(i) {
                if all > was_all {
                    let p = 1.0 - (idle - was_idle.min(idle)) as f64 / (all - was_all) as f64;
                    levels.push(if p < 0.08 { 0 } else if p < 0.3 { 1 } else if p < 0.55 { 2 } else if p < 0.8 { 3 } else if p < 0.95 { 4 } else { 5 });
                    continue;
                }
            }
            levels.push(0);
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
    battery: Option<PathBuf>,
    backlight: Option<PathBuf>,
}

impl Sysfs {
    pub fn probe() -> Sysfs {
        Sysfs {
            battery: first_dir("/sys/class/power_supply", "BAT", "capacity"),
            backlight: first_dir("/sys/class/backlight", "", "max_brightness"),
        }
    }
    pub fn battery(&self) -> (f32, bool) {
        let Some(b) = &self.battery else { return (-1.0, false) };
        let cap = read_num(b.join("capacity")).map_or(-1.0, |c| c / 100.0);
        let status = fs::read_to_string(b.join("status")).unwrap_or_default();
        (cap, status.starts_with("Charging") || status.starts_with("Full"))
    }
    pub fn brightness(&self) -> f32 {
        let Some(b) = &self.backlight else { return -1.0 };
        match (read_num(b.join("brightness")), read_num(b.join("max_brightness"))) {
            (Some(v), Some(m)) if m > 0.0 => (v / m).clamp(0.0, 1.0),
            _ => -1.0,
        }
    }
}

/// (present, on): an adapter exists, and no rfkill switch blocks it.
pub fn bluetooth() -> (bool, bool) {
    if !PathBuf::from("/sys/class/bluetooth/hci0").exists() {
        return (false, false);
    }
    let mut on = true;
    if let Ok(rd) = fs::read_dir("/sys/class/rfkill") {
        for e in rd.flatten() {
            let p = e.path();
            if fs::read_to_string(p.join("type")).map_or(false, |t| t.trim() == "bluetooth") {
                let soft = fs::read_to_string(p.join("soft")).unwrap_or_default();
                let hard = fs::read_to_string(p.join("hard")).unwrap_or_default();
                on = soft.trim() == "0" && hard.trim() == "0";
            }
        }
    }
    (true, on)
}

/// A kernel uevent socket: says when a battery or charger changes.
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

// ---- network ------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Net {
    pub wifi: Option<i32>,
    pub wired: bool,
    pub vpn: bool,
}

pub fn net() -> Net {
    let mut n = Net { wifi: None, wired: false, vpn: false };
    if let Ok(o) = Command::new("nmcli").args(["-t", "-e", "no", "-f", "ACTIVE,TYPE", "connection", "show"]).stderr(Stdio::null()).output() {
        for l in String::from_utf8_lossy(&o.stdout).lines() {
            let f: Vec<&str> = l.split(':').collect();
            if f.len() >= 2 && f[0] == "yes" {
                match f[1] {
                    "vpn" | "wireguard" => n.vpn = true,
                    "802-3-ethernet" => n.wired = true,
                    _ => {}
                }
            }
        }
    }
    if let Ok(o) = Command::new("nmcli").args(["-t", "-e", "no", "-f", "ACTIVE,SIGNAL", "device", "wifi", "list", "--rescan", "no"]).stderr(Stdio::null()).output() {
        for l in String::from_utf8_lossy(&o.stdout).lines() {
            if let Some(rest) = l.strip_prefix("yes:") {
                n.wifi = rest.split(':').next().and_then(|v| v.parse().ok());
            }
        }
    }
    n
}

/// Calls `poke` once per line `nmcli monitor` prints (any change).
pub fn watch_lines(cmd: &[&str], mut poke: impl FnMut(&str) + Send + 'static) {
    let cmd: Vec<String> = cmd.iter().map(|s| s.to_string()).collect();
    std::thread::spawn(move || loop {
        if let Ok(mut child) = Command::new(&cmd[0]).args(&cmd[1..]).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() {
            let out = child.stdout.take().unwrap();
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                poke(&line);
            }
            let _ = child.wait();
        }
        // Gone (or never there): try again later, not in a spin.
        std::thread::sleep(std::time::Duration::from_secs(30));
    });
}

// ---- sound ----------------------------------------------------------------------

pub fn volume() -> Option<(f32, bool)> {
    let o = Command::new("wpctl").args(["get-volume", "@DEFAULT_AUDIO_SINK@"]).stderr(Stdio::null()).output().ok()?;
    let t = String::from_utf8_lossy(&o.stdout);
    let v: f32 = t.split_whitespace().nth(1)?.parse().ok()?;
    Some((v, t.contains("MUTED")))
}

pub fn spawn(cmd: &[&str]) {
    let cmd: Vec<String> = cmd.iter().map(|s| s.to_string()).collect();
    std::thread::spawn(move || {
        let _ = Command::new(&cmd[0]).args(&cmd[1..]).stdout(Stdio::null()).stderr(Stdio::null()).status();
    });
}
