// iMessage through the Mac: BlueBubbles Server runs beside Messages on the
// MacBook and serves its chats over HTTP on the tailnet. No phone needed:
// Messages there syncs through iCloud (SMS too, forwarded by the iPhone).
//
// The address and password are in ~/.local/state/dotshell/bluebubbles.json
// ({"url": "http://…:1234", "password": "…"}); without that file this
// stays quiet. New messages arrive over socket.io's long-polling transport,
// one request held open at a time (the server answers within 25 s with a
// ping), so there's no polling loop.
use crate::phone::{Convo, Message, Thread};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::mpsc;
use std::sync::OnceLock;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Imsg {
    /// The Mac answered last time it was asked.
    pub up: bool,
    /// Newest first.
    pub threads: Vec<Thread>,
    pub convo: Option<Convo>,
}

enum Ev {
    Open(String),
    Reply(String),
    /// Something changed on the Mac (a message in `chat`, or "" for any).
    Changed(String, Option<Value>),
    Up(bool),
}

static TX: OnceLock<mpsc::Sender<Ev>> = OnceLock::new();
/// This process announces new messages (the shell does; the Messages app,
/// which shows them, doesn't).
static ANNOUNCE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Also lists more conversations: the Messages app shows them all, the
/// dropdown only the latest.
pub fn quiet() {
    ANNOUNCE.store(false, std::sync::atomic::Ordering::Relaxed);
    LIMIT.store(150, std::sync::atomic::Ordering::Relaxed);
}

static LIMIT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(30);

/// Conversations opened here, by when their last message was: the Mac can
/// only mark messages read through BlueBubbles' Private API, so "seen" is
/// kept on this side (shared by the shell and the Messages app).
fn seen() -> HashMap<String, i64> {
    crate::when::state_path("imsg-seen.json")
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn mark_seen(chat: &str, when: i64) {
    let mut s = seen();
    if s.get(chat).map_or(true, |&w| w < when) {
        s.insert(chat.to_string(), when);
        if let Some(p) = crate::when::state_path("imsg-seen.json") {
            let _ = std::fs::write(p, serde_json::to_string(&s).unwrap_or_default());
        }
    }
}

struct Cfg {
    url: String,
    password: String,
}

fn cfg() -> Option<Cfg> {
    let text = std::fs::read_to_string(crate::when::state_path("bluebubbles.json")?).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    let url = v["url"].as_str()?.trim_end_matches('/').to_string();
    let password = v["password"].as_str()?.to_string();
    Some(Cfg { url, password })
}

/// Set up (the Mac's address is known), so messages go this way.
pub fn on() -> bool {
    TX.get().is_some()
}

/// Opens a conversation ("" closes it).
pub fn open(chat: String) {
    if let Some(tx) = TX.get() {
        let _ = tx.send(Ev::Open(chat));
    }
}

pub fn reply(body: String) {
    if let Some(tx) = TX.get() {
        let _ = tx.send(Ev::Reply(body));
    }
}

fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

struct Api {
    cfg: Cfg,
    agent: ureq::Agent,
}

impl Api {
    fn url(&self, path: &str) -> String {
        let sep = if path.contains('?') { '&' } else { '?' };
        format!("{}/api/v1/{path}{sep}password={}", self.cfg.url, enc(&self.cfg.password))
    }

    fn get(&self, path: &str) -> Option<Value> {
        let text = self.agent.get(&self.url(path)).call().ok()?.body_mut().read_to_string().ok()?;
        let v: Value = serde_json::from_str(&text).ok()?;
        (v["status"].as_i64() == Some(200)).then(|| v["data"].clone())
    }

    fn post(&self, path: &str, body: &Value) -> Result<Value, String> {
        let mut r = self
            .agent
            .post(&self.url(path))
            .header("Content-Type", "application/json")
            .send(body.to_string())
            .map_err(|e| e.to_string())?;
        let text = r.body_mut().read_to_string().map_err(|e| e.to_string())?;
        let v: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        if v["status"].as_i64() == Some(200) {
            Ok(v["data"].clone())
        } else {
            Err(v["error"]["message"].as_str().or(v["message"].as_str()).unwrap_or("The Mac said no").to_string())
        }
    }
}

/// A handle without the tag Messages adds to filtered texts ("(smsfp)").
fn bare(addr: &str) -> &str {
    addr.split('(').next().unwrap_or(addr).trim()
}

/// A handle as Messages shows one it has no name for: US numbers as
/// (386) 382-0076, others as they come.
fn pretty(addr: &str) -> String {
    let a = bare(addr);
    let d: String = a.chars().filter(|c| c.is_ascii_digit()).collect();
    let us = match d.len() {
        11 if d.starts_with('1') && (a.starts_with('+') || a.starts_with('1')) => Some(&d[1..]),
        10 if !a.starts_with('+') => Some(&d[..]),
        _ => None,
    };
    match us {
        Some(n) if !a.contains('@') => format!("({}) {}-{}", &n[..3], &n[3..6], &n[6..]),
        _ => a.to_string(),
    }
}

/// The last ten digits of a phone number, or an email lowercased: how
/// contacts and chat handles are matched.
fn key(addr: &str) -> String {
    let addr = bare(addr);
    if addr.contains('@') {
        return addr.to_lowercase();
    }
    let d: String = addr.chars().filter(|c| c.is_ascii_digit()).collect();
    d[d.len().saturating_sub(10)..].to_string()
}

/// Address → name, from the Mac's Contacts.
fn contacts(api: &Api) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for c in api.get("contact").and_then(|v| v.as_array().cloned()).unwrap_or_default() {
        let name = c["displayName"].as_str().filter(|s| !s.is_empty()).map(str::to_string).unwrap_or_else(|| {
            format!("{} {}", c["firstName"].as_str().unwrap_or(""), c["lastName"].as_str().unwrap_or("")).trim().to_string()
        });
        if name.is_empty() {
            continue;
        }
        for list in ["phoneNumbers", "emails"] {
            for a in c[list].as_array().cloned().unwrap_or_default() {
                if let Some(addr) = a["address"].as_str() {
                    out.insert(key(addr), name.clone());
                }
            }
        }
    }
    out
}

/// What a message says, for a bubble or a preview: its text, else what's attached.
fn body(m: &Value) -> String {
    let t = m["text"].as_str().unwrap_or("").replace('\u{fffc}', "").trim().to_string();
    if !t.is_empty() {
        return t;
    }
    let n = m["attachments"].as_array().map_or(0, |a| a.len());
    match n {
        0 => String::new(),
        1 => {
            let mime = m["attachments"][0]["mimeType"].as_str().unwrap_or("");
            if mime.starts_with("image/") { "Photo" } else if mime.starts_with("video/") { "Video" } else if mime.starts_with("audio/") { "Audio message" } else { "Attachment" }.into()
        }
        n => format!("{n} attachments"),
    }
}

/// Tapbacks and other reactions arrive as messages of their own; they aren't bubbles.
fn reaction(m: &Value) -> bool {
    m["associatedMessageType"].as_i64().map_or(false, |t| t != 0) || m["associatedMessageGuid"].as_str().map_or(false, |s| !s.is_empty())
}

fn chat_name(c: &Value, names: &HashMap<String, String>) -> String {
    if let Some(n) = c["displayName"].as_str().filter(|s| !s.is_empty()) {
        return n.to_string();
    }
    let people: Vec<String> = c["participants"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter_map(|p| p["address"].as_str())
        .map(|a| names.get(&key(a)).cloned().unwrap_or_else(|| pretty(a)))
        .collect();
    match people.len() {
        0 => pretty(c["chatIdentifier"].as_str().unwrap_or("")),
        1 => people[0].clone(),
        _ => {
            // First names, as Messages shows a group with no name.
            let firsts: Vec<&str> = people.iter().map(|p| p.split_whitespace().next().unwrap_or(p)).collect();
            firsts.join(", ")
        }
    }
}

fn threads(api: &Api, names: &HashMap<String, String>) -> Option<Vec<Thread>> {
    let limit = LIMIT.load(std::sync::atomic::Ordering::Relaxed);
    let data = api.post("chat/query", &json!({ "limit": limit, "offset": 0, "sort": "lastmessage", "with": ["lastMessage", "participants"] })).ok()?;
    let seen = seen();
    let mut out: Vec<Thread> = data
        .as_array()?
            .iter()
            .filter(|c| !c["lastMessage"].is_null())
            .map(|c| {
                let last = &c["lastMessage"];
                let from_me = last["isFromMe"].as_bool().unwrap_or(false);
                let text = body(last);
                Thread {
                    thread: c["guid"].as_str().unwrap_or("").to_string(),
                    name: chat_name(c, names),
                    preview: if from_me && !text.is_empty() { format!("You: {text}") } else { text },
                    unread: !from_me && last["dateRead"].as_i64().map_or(true, |d| d == 0) && !reaction(last),
                    repliable: true,
                    why: String::new(),
                    when: last["dateCreated"].as_i64().unwrap_or(0) / 1000,
                }
            })
            .collect();
    for t in &mut out {
        if seen.get(&t.thread).map_or(false, |&w| w >= t.when) {
            t.unread = false;
        }
    }
    Some(out)
}

fn message(m: &Value) -> Option<Message> {
    if reaction(m) {
        return None;
    }
    let text = body(m);
    if text.is_empty() {
        return None;
    }
    Some(Message {
        handle: m["guid"].as_str().unwrap_or("").to_string(),
        body: text,
        outgoing: m["isFromMe"].as_bool().unwrap_or(false),
        read: true,
        when: m["dateCreated"].as_i64().unwrap_or(0) / 1000,
    })
}

fn messages(api: &Api, chat: &str) -> Option<Vec<Message>> {
    let data = api.get(&format!("chat/{}/message?limit=200&sort=DESC", enc(chat)))?;
    let mut out: Vec<Message> = data.as_array()?.iter().filter_map(message).collect();
    out.reverse();
    Some(out)
}

/// A toast for a message that came in, when nothing else will announce it
/// (with the phone link on, the iPhone's own notification comes over).
fn announce(name: &str, text: &str) {
    if !ANNOUNCE.load(std::sync::atomic::Ordering::Relaxed) || !crate::phone::switched_off() {
        return;
    }
    let Some(c) = crate::bus::session() else { return };
    let hints: HashMap<&str, zbus::zvariant::Value> = HashMap::new();
    let _ = futures_lite::future::block_on(c.call_method(
        Some("org.freedesktop.Notifications"),
        "/org/freedesktop/Notifications",
        Some("org.freedesktop.Notifications"),
        "Notify",
        &("Messages", 0u32, "", name, text, Vec::<&str>::new(), hints, -1i32),
    ));
}

/// Starts the threads; summaries go to `send`. Does nothing without the
/// config file.
pub fn start(send: impl Fn(Imsg) + Send + 'static) {
    let Some(cfg) = cfg() else { return };
    let (tx, rx) = mpsc::channel::<Ev>();
    let _ = TX.set(tx.clone());
    let events = Cfg { url: cfg.url.clone(), password: cfg.password.clone() };
    std::thread::spawn(move || listen(events, tx));

    std::thread::spawn(move || {
        let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(90))).build().into();
        let api = Api { cfg, agent };
        let mut st = Imsg::default();
        let mut names = HashMap::new();
        while let Ok(ev) = rx.recv() {
            let before = st.clone();
            match ev {
                Ev::Up(up) => {
                    if up {
                        if names.is_empty() {
                            names = contacts(&api);
                        }
                        if let Some(t) = threads(&api, &names) {
                            st.threads = t;
                        }
                    }
                    st.up = up;
                }
                Ev::Open(chat) => {
                    if chat.is_empty() {
                        st.convo = None;
                    } else {
                        st.convo = Some(Convo { thread: chat.clone(), ..Default::default() });
                        if let Some(t) = st.threads.iter_mut().find(|t| t.thread == chat) {
                            mark_seen(&chat, t.when);
                            t.unread = false;
                        }
                        send(st.clone());
                        if let (Some(c), Some(m)) = (st.convo.as_mut(), messages(&api, &chat)) {
                            c.messages = m;
                        }
                    }
                }
                Ev::Reply(text) => {
                    let Some(c) = st.convo.as_mut() else { continue };
                    c.sending = true;
                    c.error.clear();
                    let chat = c.thread.clone();
                    send(st.clone());
                    let temp = format!("dotshell-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis()));
                    let r = api.post("message/text", &json!({ "chatGuid": chat, "tempGuid": temp, "message": text, "method": "apple-script" }));
                    if let Some(c) = st.convo.as_mut().filter(|c| c.thread == chat) {
                        c.sending = false;
                        match r {
                            Ok(m) => {
                                if let Some(m) = message(&m) {
                                    if !c.messages.iter().any(|x| x.handle == m.handle) {
                                        c.messages.push(m);
                                    }
                                }
                            }
                            Err(e) => c.error = format!("Not sent: {e}"),
                        }
                    }
                    if let Some(t) = threads(&api, &names) {
                        st.threads = t;
                    }
                }
                Ev::Changed(chat, msg) => {
                    if let Some(t) = threads(&api, &names) {
                        st.threads = t;
                    }
                    if let Some(m) = msg.as_ref() {
                        if let Some(c) = st.convo.as_mut().filter(|c| c.thread == chat) {
                            // Open here: it's been seen.
                            mark_seen(&chat, m["dateCreated"].as_i64().unwrap_or(0) / 1000);
                            if let Some(m) = message(m) {
                                match c.messages.iter_mut().find(|x| x.handle == m.handle) {
                                    Some(x) => *x = m,
                                    None => c.messages.push(m),
                                }
                            }
                        } else if !m["isFromMe"].as_bool().unwrap_or(true) && !reaction(m) {
                            let name = st.threads.iter().find(|t| t.thread == chat).map_or("Messages".to_string(), |t| t.name.clone());
                            announce(&name, &body(m));
                        }
                    }
                }
            }
            if st != before {
                send(st.clone());
            }
        }
    });
}

/// socket.io over Engine.IO's long-polling transport: a GET held open until
/// there's something to say (a ping at least every 25 s), answered in turn.
fn listen(cfg: Cfg, tx: mpsc::Sender<Ev>) {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(75))).build().into();
    let base = format!("{}/socket.io/?EIO=4&transport=polling&password={}", cfg.url, enc(&cfg.password));
    let get = |url: &str| -> Option<String> { agent.get(url).call().ok()?.body_mut().read_to_string().ok() };
    let post = |url: &str, body: &str| agent.post(url).header("Content-Type", "text/plain;charset=UTF-8").send(body.to_string()).is_ok();
    let mut wait = Duration::from_secs(5);
    loop {
        let session = (|| {
            let open = get(&base)?;
            let hello: Value = serde_json::from_str(open.strip_prefix('0')?).ok()?;
            let sid = hello["sid"].as_str()?.to_string();
            let url = format!("{base}&sid={sid}");
            post(&url, "40").then_some(url)
        })();
        let Some(url) = session else {
            let _ = tx.send(Ev::Up(false));
            std::thread::sleep(wait);
            wait = (wait * 2).min(Duration::from_secs(300));
            continue;
        };
        wait = Duration::from_secs(5);
        if tx.send(Ev::Up(true)).is_err() {
            return;
        }
        'session: loop {
            let Some(body) = get(&url) else { break };
            for packet in body.split('\u{1e}') {
                match packet.as_bytes().first() {
                    Some(b'2') => {
                        if !post(&url, "3") {
                            break 'session;
                        }
                    }
                    Some(b'1') => break 'session,
                    Some(b'4') if packet.starts_with("44") => break 'session,
                    Some(b'4') if packet.starts_with("42") => {
                        let Ok(Value::Array(ev)) = serde_json::from_str::<Value>(&packet[2..]) else { continue };
                        let name = ev.first().and_then(|v| v.as_str()).unwrap_or("");
                        if matches!(name, "new-message" | "updated-message" | "chat-read-status-changed" | "group-name-change") {
                            let data = ev.get(1).cloned().unwrap_or(Value::Null);
                            let chat = data["chats"][0]["guid"].as_str().or(data["chatGuid"].as_str()).unwrap_or("").to_string();
                            let msg = data.get("guid").is_some().then_some(data);
                            if tx.send(Ev::Changed(chat, msg)).is_err() {
                                return;
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        let _ = tx.send(Ev::Up(false));
        std::thread::sleep(Duration::from_secs(3));
    }
}
