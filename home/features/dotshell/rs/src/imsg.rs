// iMessage through the Mac: BlueBubbles Server runs beside Messages on the
// MacBook and serves its chats over HTTP on the tailnet. No phone needed:
// Messages there syncs through iCloud (SMS too, forwarded by the iPhone).
//
// The address and password are in ~/.local/state/dotshell/bluebubbles.json
// ({"url": "http://…:1234", "password": "…"}); without that file this
// stays quiet. New messages arrive over socket.io's long-polling transport,
// one request held open at a time (the server answers within 25 s with a
// ping), so there's no polling loop.
use crate::phone::{Convo, Message, Sent, Thread, Who};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::mpsc;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Imsg {
    /// The Mac answered last time it was asked.
    pub up: bool,
    /// Newest first.
    pub threads: Vec<Thread>,
    pub convo: Option<Convo>,
    /// Everyone in the contacts who can be written to: (address, name).
    pub people: Arc<Vec<(String, String)>>,
    /// Their pictures, as files, by `key` (the Messages app only).
    pub faces: Arc<HashMap<String, Vec<u8>>>,
}

/// What starts the name of a conversation that is yet to be: an address follows.
pub const NEW: &str = "new:";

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
    LIMIT.store(1000, std::sync::atomic::Ordering::Relaxed);
}

fn quietly() -> bool {
    !ANNOUNCE.load(std::sync::atomic::Ordering::Relaxed)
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
pub fn pretty(addr: &str) -> String {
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
pub fn key(addr: &str) -> String {
    let addr = bare(addr);
    if addr.contains('@') {
        return addr.to_lowercase();
    }
    let d: String = addr.chars().filter(|c| c.is_ascii_digit()).collect();
    d[d.len().saturating_sub(10)..].to_string()
}

/// Who is who: by `key`, from the phone's contacts and the Mac's. (The Mac's
/// alone are not enough: it has only what iCloud has.)
#[derive(Default)]
struct Book {
    names: HashMap<String, String>,
    people: Arc<Vec<(String, String)>>,
    faces: Arc<HashMap<String, Vec<u8>>>,
    /// The phone's are among them; when they were last asked for.
    phone: bool,
    asked: Option<Instant>,
}

impl Book {
    fn read(&mut self, api: &Api) {
        self.asked = Some(Instant::now());
        let mac = api.get(if quietly() { "contact?extraProperties=avatar" } else { "contact" });
        let phone = crate::phone::contacts();
        if mac.is_none() && phone.is_none() {
            return;
        }
        self.phone = phone.is_some();
        self.set(&mac.unwrap_or(Value::Null), phone.unwrap_or_default());
    }

    fn set(&mut self, mac: &Value, phone: Vec<(String, String)>) {
        let (mut all, mut faces) = (phone, HashMap::new());
        for c in mac.as_array().into_iter().flatten() {
            let name = c["displayName"].as_str().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| {
                format!("{} {}", c["firstName"].as_str().unwrap_or(""), c["lastName"].as_str().unwrap_or("")).trim().to_string()
            });
            let face = c["avatar"].as_str().and_then(unbase64).filter(|f| !f.is_empty());
            for a in ["phoneNumbers", "emails"].iter().flat_map(|l| c[*l].as_array().into_iter().flatten()) {
                let Some(addr) = a["address"].as_str().filter(|a| !key(a).is_empty()) else { continue };
                if let Some(f) = &face {
                    faces.insert(key(addr), f.clone());
                }
                if !name.is_empty() {
                    all.push((addr.to_string(), name.clone()));
                }
            }
        }
        // The first to name an address is right: the phone, which is where
        // names are given.
        let mut names = HashMap::new();
        all.retain(|(addr, name)| {
            let k = key(addr);
            !k.is_empty() && !names.contains_key(&k) && names.insert(k, name.clone()).is_none()
        });
        all.sort_by_cached_key(|p| (p.1.to_lowercase(), p.0.contains('@')));
        self.names = names;
        self.people = Arc::new(all);
        self.faces = Arc::new(faces);
    }

    /// The phone's contacts were not to be had: now and then, again.
    fn retry(&self) -> bool {
        !self.phone && self.asked.map_or(true, |t| t.elapsed() > Duration::from_secs(120))
    }

    fn who(&self, addr: &str) -> Who {
        let k = key(addr);
        Who { name: self.names.get(&k).cloned().unwrap_or_else(|| pretty(addr)), key: k }
    }
}

fn unbase64(s: &str) -> Option<Vec<u8>> {
    let s = s.split_once("base64,").map_or(s, |(_, d)| d);
    let (mut out, mut acc, mut bits) = (Vec::with_capacity(s.len() * 3 / 4), 0u32, 0);
    for b in s.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b'\n' | b'\r' => continue,
            _ => return None,
        };
        acc = acc << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

/// What was sent along, but for what Messages itself does not show (the parts
/// of a link's preview).
fn sent(m: &Value) -> Vec<Sent> {
    let part = |a: &Value| {
        let name = a["transferName"].as_str().unwrap_or("").to_string();
        let shown = !a["hideAttachment"].as_bool().unwrap_or(false) && !name.ends_with(".pluginPayloadAttachment");
        shown.then(|| Sent { guid: a["guid"].as_str().unwrap_or("").into(), mime: a["mimeType"].as_str().unwrap_or("").into(), bytes: a["totalBytes"].as_u64().unwrap_or(0), name })
    };
    m["attachments"].as_array().into_iter().flatten().filter_map(part).collect()
}

/// What a message says, for a bubble or a preview: its text, else what's attached.
fn body(m: &Value) -> String {
    let t = written(m);
    if !t.is_empty() {
        return t;
    }
    let sent = sent(m);
    match sent.as_slice() {
        // (The list is not told what was sent, only where in the text it was.)
        [] if m["text"].as_str().is_some_and(|t| t.contains('\u{fffc}')) => "Attachment".into(),
        [] => String::new(),
        [one] => match one.mime.split('/').next() {
            Some("image") => "Photo".into(),
            Some("video") => "Video".into(),
            Some("audio") => "Audio message".into(),
            _ => "Attachment".into(),
        },
        n if n.iter().all(|s| s.mime.starts_with("image/")) => format!("{} photos", n.len()),
        n => format!("{} attachments", n.len()),
    }
}

fn written(m: &Value) -> String {
    m["text"].as_str().unwrap_or("").replace('\u{fffc}', "").trim().to_string()
}

/// Tapbacks and other reactions arrive as messages of their own; they aren't bubbles.
fn reaction(m: &Value) -> bool {
    m["associatedMessageType"].as_i64().map_or(false, |t| t != 0) || m["associatedMessageGuid"].as_str().map_or(false, |s| !s.is_empty())
}

fn chat_name(c: &Value, who: &[Who]) -> String {
    if let Some(n) = c["displayName"].as_str().filter(|s| !s.is_empty()) {
        return n.to_string();
    }
    match who {
        [] => pretty(c["chatIdentifier"].as_str().unwrap_or("")),
        [one] => one.name.clone(),
        // First names, as Messages shows a group with no name.
        _ => who.iter().map(|w| first(&w.name)).collect::<Vec<_>>().join(", "),
    }
}

/// What to call someone among others: a number stays whole.
pub fn first(name: &str) -> &str {
    if name.starts_with(['(', '+']) { name } else { name.split_whitespace().next().unwrap_or(name) }
}

fn threads(api: &Api, book: &Book) -> Option<Vec<Thread>> {
    let limit = LIMIT.load(std::sync::atomic::Ordering::Relaxed);
    let data = api.post("chat/query", &json!({ "limit": limit, "offset": 0, "sort": "lastmessage", "with": ["lastMessage", "participants"] })).ok()?;
    Some(list(&data, book, &seen()))
}

fn list(data: &Value, book: &Book, seen: &HashMap<String, i64>) -> Vec<Thread> {
    let read = |t: &mut Thread| t.unread &= seen.get(&t.thread).map_or(true, |&w| w < t.when);
    let mut out: Vec<Thread> = vec![];
    for c in data.as_array().into_iter().flatten().filter(|c| !c["lastMessage"].is_null()) {
        let last = &c["lastMessage"];
        let from_me = last["isFromMe"].as_bool().unwrap_or(false);
        let guid = c["guid"].as_str().unwrap_or("").to_string();
        let who: Vec<Who> = c["participants"].as_array().into_iter().flatten().filter_map(|p| p["address"].as_str()).map(|a| book.who(a)).collect();
        let text = body(last);
        let mut t = Thread {
            name: chat_name(c, &who),
            preview: if from_me && !text.is_empty() { format!("You: {text}") } else { text },
            unread: !from_me && last["dateRead"].as_i64().map_or(true, |d| d == 0) && !reaction(last),
            repliable: true,
            when: last["dateCreated"].as_i64().unwrap_or(0) / 1000,
            service: c["participants"][0]["service"].as_str().unwrap_or("").into(),
            thread: guid,
            who,
            ..Default::default()
        };
        read(&mut t);
        // Messages files what it has sorted out under an address of its own
        // ("(smsft)"): to us it is the same person, and one conversation.
        let same = (!group(&t.thread)).then(|| out.iter_mut().find(|o| !group(&o.thread) && !t.who.is_empty() && o.who == t.who)).flatten();
        let Some(o) = same else {
            out.push(t);
            continue;
        };
        if o.when < t.when {
            (o.when, o.preview) = (t.when, t.preview);
        }
        o.unread |= t.unread;
        // Answers go to the plain one.
        if o.thread.contains('(') && !t.thread.contains('(') {
            std::mem::swap(&mut o.thread, &mut t.thread);
            o.service = t.service;
        }
        o.also.push(t.thread);
    }
    out.iter_mut().for_each(read);
    out.sort_by_key(|t| std::cmp::Reverse(t.when));
    out
}

/// A group's conversation, by its name.
pub fn group(chat: &str) -> bool {
    chat.contains(";+;")
}

/// The conversation `chat` is part of.
fn of<'a>(threads: &'a mut [Thread], chat: &str) -> Option<&'a mut Thread> {
    threads.iter_mut().find(|t| t.thread == chat || t.also.iter().any(|a| a == chat))
}

fn message(m: &Value, book: &Book) -> Option<Message> {
    if reaction(m) {
        return None;
    }
    let text = body(m);
    if text.is_empty() {
        return None;
    }
    let outgoing = m["isFromMe"].as_bool().unwrap_or(false);
    Some(Message {
        handle: m["guid"].as_str().unwrap_or("").to_string(),
        body: text,
        outgoing,
        read: true,
        when: m["dateCreated"].as_i64().unwrap_or(0) / 1000,
        from: m["handle"]["address"].as_str().filter(|_| !outgoing).map(|a| book.who(a)).unwrap_or_default(),
        sent: sent(m),
        wordless: written(m).is_empty(),
    })
}

fn messages(api: &Api, book: &Book, chats: &[String]) -> Option<Vec<Message>> {
    let mut out: Vec<Message> = vec![];
    for chat in chats {
        let data = api.get(&format!("chat/{}/message?limit=200&sort=DESC&with=attachment", enc(chat)))?;
        out.extend(data.as_array()?.iter().rev().filter_map(|m| message(m, book)));
    }
    out.sort_by_key(|m| m.when);
    Some(out)
}

/// Fetches what was sent along with a message, as JPEG if it is a HEIC.
///
/// One at a time, and never made smaller over there: the Mac's server makes
/// pictures smaller on the thread that answers everyone.
pub fn fetch(guid: &str) -> Result<Vec<u8>, String> {
    use std::io::Read;
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let cfg = cfg().ok_or("Not set up")?;
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(60))).http_status_as_error(false).build().into();
    let api = Api { cfg, agent };
    let mut r = api.agent.get(&api.url(&format!("attachment/{}/download", enc(guid)))).call().map_err(|_| "Didn't load")?;
    if r.status() != 200 {
        // (What it says then is that it is not on its disk.)
        return Err(if r.status().as_u16() >= 500 { "Not on the Mac" } else { "Didn't load" }.into());
    }
    let mut data = vec![];
    r.body_mut().as_reader().take(MOST).read_to_end(&mut data).map_err(|_| "Didn't load")?;
    if data.len() as u64 == MOST { Err("Too big".into()) } else { Ok(data) }
}

const MOST: u64 = 256 << 20;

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
        let mut book = Book::default();
        while let Ok(ev) = rx.recv() {
            let before = st.clone();
            match ev {
                Ev::Up(up) => {
                    if up {
                        if book.names.is_empty() || book.retry() {
                            book.read(&api);
                            (st.people, st.faces) = (book.people.clone(), book.faces.clone());
                        }
                        if let Some(t) = threads(&api, &book) {
                            st.threads = t;
                        }
                    }
                    st.up = up;
                }
                Ev::Open(chat) => {
                    if chat.is_empty() {
                        st.convo = None;
                    } else {
                        let mut all = vec![chat.clone()];
                        st.convo = Some(Convo { thread: chat.clone(), ..Default::default() });
                        if let Some(t) = of(&mut st.threads, &chat) {
                            mark_seen(&chat, t.when);
                            t.unread = false;
                            all.extend(t.also.iter().cloned());
                        }
                        if chat.starts_with(NEW) {
                            send(st.clone());
                            continue;
                        }
                        // (The window has nothing of it yet: it says so.)
                        if let Some(c) = st.convo.as_mut() {
                            c.loading = true;
                        }
                        send(st.clone());
                        let got = messages(&api, &book, &all);
                        if let Some(c) = st.convo.as_mut() {
                            c.loading = false;
                            c.missing = got.is_none();
                            c.messages = got.unwrap_or_default();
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
                    // Someone new gets a text message: every phone takes those.
                    let r = match chat.strip_prefix(NEW) {
                        Some(addr) => api.post("chat/new", &json!({ "addresses": [addr], "tempGuid": temp, "message": text, "method": "apple-script", "service": "SMS" })).map(|c| c["messages"][0].clone()),
                        None => api.post("message/text", &json!({ "chatGuid": chat, "tempGuid": temp, "message": text, "method": "apple-script" })),
                    };
                    if let Some(c) = st.convo.as_mut().filter(|c| c.thread == chat) {
                        c.sending = false;
                        match r {
                            Ok(m) => {
                                if let Some(m) = message(&m, &book) {
                                    if !c.messages.iter().any(|x| x.handle == m.handle) {
                                        c.messages.push(m);
                                    }
                                }
                            }
                            Err(e) => c.error = format!("Not sent: {e}"),
                        }
                    }
                    if let Some(t) = threads(&api, &book) {
                        st.threads = t;
                    }
                }
                Ev::Changed(chat, msg) => {
                    if book.retry() {
                        book.read(&api);
                        (st.people, st.faces) = (book.people.clone(), book.faces.clone());
                    }
                    if let Some(t) = threads(&api, &book) {
                        st.threads = t;
                    }
                    let chat = of(&mut st.threads, &chat).map_or(chat, |t| t.thread.clone());
                    if let Some(m) = msg.as_ref() {
                        if let Some(c) = st.convo.as_mut().filter(|c| c.thread == chat) {
                            // Open here: it's been seen.
                            mark_seen(&chat, m["dateCreated"].as_i64().unwrap_or(0) / 1000);
                            if let Some(m) = message(m, &book) {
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

#[cfg(test)]
pub mod tests {
    use super::*;

    /// What the Mac says of six people, two groups and a shop, all made up.
    pub fn mac() -> (Value, Value, Vec<(String, String)>) {
        let now = crate::when::make(2026, 11, 23, 15) * 1000;
        let p = |a: &str| json!({ "address": a, "service": "iMessage" });
        let chat = |guid: &str, who: Vec<Value>, text: &str, mins: i64, from_me: bool| {
            json!({ "guid": guid, "displayName": "", "participants": who, "lastMessage": { "text": text, "isFromMe": from_me, "dateRead": if mins < 30 { 0 } else { 1 }, "dateCreated": now - mins * 60_000 } })
        };
        let chats = json!([
            chat("any;-;+15555550101", vec![p("+15555550101")], "see you at six then", 4, false),
            chat("any;+;chat77", vec![p("+15555550101"), p("+15555550102"), p("+15555550103")], "\u{fffc}", 12, false),
            chat("any;-;+15555550102(smsft)", vec![json!({ "address": "+15555550102(smsft)", "service": "SMS" })], "are you coming home for new year?", 45, false),
            chat("any;-;55512", vec![p("55512")], "Your code is 000000", 90, false),
            chat("any;-;+15555550102", vec![json!({ "address": "+15555550102", "service": "RCS" })], "yes, landing on the 30th", 3000, true),
            chat("any;+;chat78", vec![p("+15555550103"), p("+15555550199")], "ok", 9000, true),
        ]);
        let contacts = json!([{ "displayName": "Robin From The Mac", "phoneNumbers": [{ "address": "(555) 555-0101" }], "emails": [] }, { "displayName": "Only On The Mac", "phoneNumbers": [{ "address": "555-555-0103" }], "emails": [] }]);
        let phone = [("+15555550101", "Robin Vale"), ("5555550102", "Sam Okafor"), ("+15555550140", "Samira Lund"), ("sam@example.com", "Sam Okafor")];
        (chats, contacts, phone.iter().map(|(a, n)| (a.to_string(), n.to_string())).collect())
    }

    pub fn told() -> Imsg {
        let (chats, contacts, phone) = mac();
        let mut book = Book::default();
        book.set(&contacts, phone);
        Imsg { up: true, threads: list(&chats, &book, &HashMap::new()), convo: None, people: book.people.clone(), faces: book.faces.clone() }
    }

    #[test]
    fn everyone_goes_by_the_name_the_phone_has_for_them() {
        let st = told();
        let names: Vec<&str> = st.threads.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["Robin Vale", "Robin, Sam, Only", "Sam Okafor", "55512", "Only, (555) 555-0199"]);
        assert_eq!(st.threads[1].preview, "Attachment");
        assert_eq!(st.people.len(), 5);
    }

    #[test]
    fn one_person_is_one_conversation() {
        let mut st = told();
        let sam = &st.threads[2];
        // The newest said, and answers go to the plain address.
        assert_eq!((sam.thread.as_str(), sam.also.as_slice(), sam.preview.as_str(), sam.service.as_str()), ("any;-;+15555550102", &["any;-;+15555550102(smsft)".to_string()][..], "are you coming home for new year?", "RCS"));
        assert_eq!(of(&mut st.threads, "any;-;+15555550102(smsft)").map(|t| t.name.clone()).as_deref(), Some("Sam Okafor"));
        // Seen here before: read.
        let (chats, contacts, phone) = mac();
        let mut book = Book::default();
        book.set(&contacts, phone);
        let all = list(&chats, &book, &HashMap::from([("any;-;+15555550101".to_string(), i64::MAX)]));
        assert!(st.threads[0].unread && !all[0].unread && all[1].unread);
    }

    #[test]
    fn a_picture_is_a_message_too() {
        let mut book = Book::default();
        book.set(&Value::Null, vec![("5555550101".into(), "Robin Vale".into())]);
        let photo = json!({ "guid": "A", "transferName": "IMG_1.heic", "mimeType": "image/heic", "totalBytes": 5 });
        let m = |text: Value, sent: Value| json!({ "guid": "m", "text": text, "isFromMe": false, "dateCreated": 1000, "handle": { "address": "+15555550101" }, "attachments": sent });
        let one = message(&m(json!("\u{fffc}"), json!([photo])), &book).unwrap();
        assert_eq!((one.body.as_str(), one.wordless, one.sent.len(), one.from.name.as_str()), ("Photo", true, 1, "Robin Vale"));
        assert_eq!(message(&m(Value::Null, json!([photo, photo])), &book).unwrap().body, "2 photos");
        // A link's own pictures are not something sent.
        let link = json!({ "guid": "B", "transferName": "1.pluginPayloadAttachment", "hideAttachment": true });
        let l = message(&m(json!("https://example.com"), json!([link])), &book).unwrap();
        assert!(l.sent.is_empty() && !l.wordless);
        assert!(message(&m(Value::Null, json!([])), &book).is_none());
        assert_eq!(unbase64("data:image/png;base64,aGVsbG8=").as_deref(), Some(&b"hello"[..]));
    }
}
