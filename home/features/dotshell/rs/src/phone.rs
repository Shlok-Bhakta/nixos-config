// Phone.qml: the iPhone, by way of Tether (github.com/zackb/tether). Its
// daemon keeps the Bluetooth and Wi-Fi links and speaks newline-delimited
// JSON on a local socket; this listens there, on a thread of its own, and
// reports a fresh summary after each message that changes it. Nothing shows
// until that socket answers; while it does not, knock every five seconds.
use crate::app::App;
use crate::state::State;
use crate::theme::*;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::sync::mpsc;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Call {
    pub path: String,
    pub name: String,
    pub number: String,
    pub ringing: bool,
    pub outgoing: bool,
    pub connected: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Alert {
    pub uid: Value,
    pub app: String,
    pub title: String,
    pub body: String,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Thread {
    pub thread: String,
    pub name: String,
    pub preview: String,
    pub unread: bool,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct File {
    pub filename: String,
    pub path: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Phone {
    /// The daemon is there; the phone is within reach of it.
    pub present: bool,
    pub near: bool,
    pub wifi: bool,
    /// 0..1, or -1 while the phone has not said.
    pub battery: f32,
    /// 0..5 bars, and who provides them.
    pub signal: i32,
    pub carrier: String,
    /// What the daemon says about the link, written for display.
    pub reason: String,
    pub calls: Vec<Call>,
    /// Newest first.
    pub alerts: Vec<Alert>,
    pub threads: Vec<Thread>,
    pub files: Vec<File>,
}

impl Default for Phone {
    fn default() -> Self {
        Phone {
            present: false,
            near: false,
            wifi: false,
            battery: -1.0,
            signal: 0,
            carrier: String::new(),
            reason: String::new(),
            calls: vec![],
            alerts: vec![],
            threads: vec![],
            files: vec![],
        }
    }
}

impl Phone {
    /// The call on show and acted on: one ringing in, ahead of one in progress.
    pub fn call(&self) -> Option<&Call> {
        self.calls.iter().find(|c| c.ringing).or(self.calls.first())
    }
    pub fn ringing(&self) -> bool {
        self.call().map_or(false, |c| c.ringing)
    }
    pub fn unread(&self) -> usize {
        self.threads.iter().filter(|t| t.unread).count()
    }
}

#[derive(Clone, Debug)]
pub enum Ask {
    Answer,
    HangUp,
    /// Where the call is heard: here (true) or on the phone.
    Hear(bool),
    Dismiss(Value),
    ShareClipboard,
}

enum Ev {
    Ask(Ask),
    /// A line from connection n, or its end.
    Line(u64, String),
    Closed(u64),
}

static TX: OnceLock<mpsc::Sender<Ev>> = OnceLock::new();

pub fn ask(a: Ask) {
    if let Some(tx) = TX.get() {
        let _ = tx.send(Ev::Ask(a));
    }
}

fn path() -> String {
    let run = std::env::var("XDG_RUNTIME_DIR").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/run/user/1000".into());
    format!("{run}/tether/tetherd.sock")
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map_or(false, |f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        Value::Bool(false) => String::new(),
        other => other.to_string(),
    }
}

fn list(v: &Value) -> Vec<Value> {
    v.as_array().cloned().unwrap_or_default()
}

struct Link {
    out: UnixStream,
    phone: Phone,
    /// When to ask for the notifications again (a burst of changes settles first).
    relist: Option<Instant>,
}

impl Link {
    fn send(&mut self, m: Value) {
        let _ = self.out.write_all(format!("{m}\n").as_bytes());
        let _ = self.out.flush();
    }

    fn call_action(&mut self, action: &str) {
        if let Some(path) = self.phone.call().map(|c| c.path.clone()) {
            self.send(json!({ "command": "bt_call_action", "action": action, "path": path }));
        }
    }

    fn act(&mut self, a: Ask) {
        match a {
            Ask::Answer => self.call_action("answer"),
            Ask::HangUp => self.call_action("hangup"),
            Ask::Hear(here) => self.call_action(if here { "audio_here" } else { "audio_phone" }),
            Ask::Dismiss(uid) => {
                self.send(json!({ "command": "bt_notification_action", "uid": uid, "action": "negative" }));
                self.phone.alerts.retain(|a| a.uid != uid);
            }
            Ask::ShareClipboard => self.send(json!({ "command": "clipboard_send" })),
        }
    }

    fn take(&mut self, m: &Value) {
        let p = &mut self.phone;
        match m["command"].as_str().unwrap_or("") {
            "state_snapshot" => {
                p.wifi = list(&m["connected_clients"]).iter().any(|c| truthy(&c["paired"]));
                p.files = list(&m["recent_received_files"]).iter().take(3).map(|f| File { filename: text(&f["filename"]), path: text(&f["path"]) }).collect();
            }
            "client_connected" | "client_disconnected" | "pair_accepted" => self.send(json!({ "command": "state_snapshot" })),
            "bt_connection_changed" => {
                p.near = truthy(&m["classic_connected"]) || truthy(&m["le_connected"]);
                p.battery = m["battery"].as_f64().map_or(-1.0, |b| (b / 100.0) as f32);
                let calls = &m["calls"];
                p.signal = if truthy(calls) && truthy(&calls["available"]) { calls["signal"].as_f64().unwrap_or(0.0) as i32 } else { 0 };
                p.carrier = if truthy(calls) { text(&calls["operator"]) } else { String::new() };
                p.reason = text(&m["link_reason"]);
            }
            "bt_calls" => {
                p.calls = list(&m["calls"])
                    .iter()
                    .map(|c| Call {
                        path: text(&c["path"]),
                        name: text(&c["name"]),
                        number: text(&c["number"]),
                        ringing: truthy(&c["ringing"]),
                        outgoing: truthy(&c["outgoing"]),
                        connected: truthy(&c["connected"]),
                    })
                    .collect();
            }
            "bt_notifications" => {
                // Messages arrive as threads; listing them twice is noise.
                let mut a: Vec<Alert> = list(&m["notifications"])
                    .iter()
                    .filter(|n| n["app_id"].as_str() != Some("com.apple.MobileSMS"))
                    .map(|n| {
                        let app = text(&n["app_name"]);
                        let title = Some(text(&n["title"])).filter(|t| !t.is_empty()).unwrap_or_else(|| app.clone());
                        let body = [text(&n["subtitle"]), text(&n["body"])].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
                        Alert { uid: n["uid"].clone(), app, title, body }
                    })
                    .collect();
                a.reverse();
                a.truncate(4);
                p.alerts = a;
            }
            "bt_notification" | "bt_notification_removed" => self.relist = Some(Instant::now() + Duration::from_millis(300)),
            "bt_threads" => {
                p.threads = list(&m["threads"])
                    .iter()
                    .take(4)
                    .map(|t| Thread { thread: text(&t["thread"]), name: text(&t["name"]), preview: text(&t["preview"]), unread: truthy(&t["unread"]) })
                    .collect();
            }
            "bt_message" | "bt_message_read" => self.send(json!({ "command": "bt_list_threads" })),
            "file_received" => {
                p.files.insert(0, File { filename: text(&m["filename"]), path: text(&m["path"]) });
                p.files.truncate(3);
            }
            _ => {}
        }
    }
}

/// Starts the thread; summaries go to `send`.
pub fn start(send: impl Fn(Phone) + std::marker::Send + 'static) {
    let (tx, rx) = mpsc::channel::<Ev>();
    let _ = TX.set(tx.clone());
    std::thread::spawn(move || {
        let mut gen = 0u64;
        // Kept across connections: what the phone said last stays on show.
        let mut phone = Phone::default();
        loop {
            if let Ok(s) = UnixStream::connect(path()) {
                gen += 1;
                if let Ok(read) = s.try_clone() {
                    let (tx, g) = (tx.clone(), gen);
                    std::thread::spawn(move || {
                        for line in BufReader::new(read).lines() {
                            let Ok(line) = line else { break };
                            if tx.send(Ev::Line(g, line)).is_err() {
                                return;
                            }
                        }
                        let _ = tx.send(Ev::Closed(g));
                    });
                    phone.present = true;
                    send(phone.clone());
                    let mut link = Link { out: s, phone: phone.clone(), relist: None };
                    // Subscribing answers with the snapshot and the link state.
                    for c in ["subscribe", "bt_list_calls", "bt_list_notifications", "bt_list_threads"] {
                        link.send(json!({ "command": c }));
                    }
                    loop {
                        let ev = match link.relist {
                            Some(at) => match rx.recv_timeout(at.saturating_duration_since(Instant::now())) {
                                Ok(ev) => ev,
                                Err(mpsc::RecvTimeoutError::Timeout) => {
                                    link.relist = None;
                                    link.send(json!({ "command": "bt_list_notifications" }));
                                    continue;
                                }
                                Err(_) => return,
                            },
                            None => match rx.recv() {
                                Ok(ev) => ev,
                                Err(_) => return,
                            },
                        };
                        let before = link.phone.clone();
                        match ev {
                            Ev::Ask(a) => link.act(a),
                            // The daemon also answers a bare "OK" to some commands.
                            Ev::Line(g, line) if g == gen && line.starts_with('{') => {
                                if let Ok(m) = serde_json::from_str::<Value>(&line) {
                                    link.take(&m);
                                }
                            }
                            Ev::Closed(g) if g == gen => break,
                            _ => {}
                        }
                        if link.phone != before {
                            send(link.phone.clone());
                        }
                    }
                    let _ = link.out.shutdown(std::net::Shutdown::Both);
                    phone = link.phone;
                    phone.present = false;
                    phone.near = false;
                    phone.wifi = false;
                    phone.calls.clear();
                    send(phone.clone());
                }
            }
            // No daemon yet, or it went away: knock again in five seconds
            // (asks meanwhile have nowhere to go).
            let until = Instant::now() + Duration::from_secs(5);
            loop {
                let left = until.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                match rx.recv_timeout(left) {
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    _ => {}
                }
            }
        }
    });
}

pub fn apply(app: &mut App, p: Phone) {
    let was = app.st.phone.ringing();
    app.st.phone = p;
    rings(&mut app.st);
    // A call coming in drops the panel open by itself, on the screen in use.
    if app.st.phone.ringing() && !was && app.st.open.as_ref().map_or(true, |o| o.panel != "Phone") {
        let monitor = app.st.bar.focused.clone();
        if !monitor.is_empty() {
            app.toggle_panel("Phone", &monitor, -1.0);
        }
    }
    app.dirty_all();
}

/// The bar's ring: its charge around it; green when it rings, blue with
/// unread messages, dim when it is out of reach.
pub fn rings(st: &mut State) {
    let p = &st.phone;
    st.bar.phone = p.present.then(|| {
        let icon = if p.ringing() {
            GREEN
        } else if !(p.near || p.wifi) {
            OFF
        } else if p.unread() > 0 {
            BLUE
        } else {
            TEXT
        };
        (p.battery.max(0.0), if p.battery <= 0.2 { RED } else { GREEN }, icon)
    });
}

pub fn demo(st: &mut State) {
    let p = &mut st.phone;
    p.present = true;
    p.near = true;
    p.wifi = true;
    p.battery = 0.64;
    p.signal = 4;
    p.carrier = "T-Mobile".into();
    let alert = |uid: i64, app: &str, title: &str, body: &str| Alert { uid: json!(uid), app: app.into(), title: title.into(), body: body.into() };
    p.alerts = vec![
        alert(1, "Duolingo", "Duolingo", "Your streak is waiting. Five minutes is all it takes."),
        alert(2, "Chase", "Chase", "You made a $12.48 purchase at H-E-B."),
        alert(3, "Calendar", "Dentist", "Tomorrow at 9:30 AM"),
    ];
    let thread = |t: &str, name: &str, preview: &str, unread: bool| Thread { thread: t.into(), name: name.into(), preview: preview.into(), unread };
    p.threads = vec![
        thread("a", "Mom", "Call me when you land", true),
        thread("b", "Arjun", "bro the build finally passed", true),
        thread("c", "+1 844 555 0110", "Your code is 481 220", false),
    ];
    p.files = vec![File { filename: "IMG_4471.HEIC".into(), path: "/home/shlok/Downloads/IMG_4471.HEIC".into() }];
    rings(st);
}
