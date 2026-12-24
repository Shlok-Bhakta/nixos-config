// iMessage through the Mac: BlueBubbles Server runs beside Messages on the
// MacBook and serves its chats over HTTP on the tailnet. No phone needed:
// Messages there syncs through iCloud (SMS too, forwarded by the iPhone).
//
// The address and password are in ~/.local/state/dotshell/bluebubbles.json
// ({"url": "http://…:1234", "password": "…"}); without that file this
// stays quiet. New messages arrive over socket.io's long-polling transport,
// one request held open at a time (the server answers within 25 s with a
// ping), so there's no polling loop.
pub mod reading;
pub mod twice;
use crate::gfx::Pic;
use crate::phone::{Convo, Message, Sent, Thread, Who};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::Ordering::Relaxed;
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
    /// Their pictures, as files, by `key`.
    pub faces: Arc<HashMap<String, Vec<u8>>>,
    /// What came in since this began, the last of it.
    pub heard: Vec<Heard>,
    /// So many replies are dealt with; and those that were not sent.
    pub done: u32,
    pub lost: Vec<Lost>,
}

/// A message that came in: who from, and where.
#[derive(Clone, Debug, PartialEq)]
pub struct Heard {
    pub who: Who,
    pub text: String,
    pub chat: String,
    /// When it was written, in seconds.
    pub at: i64,
}

/// What was written and did not go, for the line it was written in.
#[derive(Clone, Debug, PartialEq)]
pub struct Lost {
    pub n: u32,
    pub chat: String,
    pub name: String,
    pub text: String,
    pub picture: Option<Arc<Vec<u8>>>,
    pub why: String,
}

/// What to say of it: not that it did not go if nobody knows (written again,
/// it would be there twice).
pub fn unsent(name: &str, why: &str) -> String {
    if unsure(why) { format!("May not have gone to {name}") } else { format!("Not sent to {name}") }
}

pub fn unsure(why: &str) -> bool {
    why.contains("may have gone")
}

/// What starts the name of a conversation that is yet to be: an address follows.
pub const NEW: &str = "new:";
/// Wanted of the Messages app when it is not known which it is: none.
pub const NONE: &str = "-";

/// Who a notification is from.
#[derive(Clone)]
pub struct Sender {
    pub key: String,
    pub photo: Option<Pic>,
}

impl PartialEq for Sender {
    fn eq(&self, o: &Sender) -> bool {
        self.key == o.key && self.photo.is_some() == o.photo.is_some()
    }
}

impl std::fmt::Debug for Sender {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Sender")
    }
}

/// The one a message's notification is titled with, as the phone does it: by
/// name, or number, or a group's name.
fn named(title: &str) -> impl Fn(&Who) -> bool + '_ {
    let digits: String = title.chars().filter(char::is_ascii_digit).collect();
    let number = Some(digits[digits.len().saturating_sub(10)..].to_string()).filter(|k| k.len() >= 5 && !title.chars().any(char::is_alphabetic));
    move |w| w.name == title || number.as_ref() == Some(&w.key)
}

fn titled(st: &Imsg, title: &str) -> Option<String> {
    let is = named(title);
    let named = st.threads.iter().flat_map(|t| &t.who).find(|w| is(w)).map(|w| w.key.clone());
    let named = named.or_else(|| st.people.iter().find(|p| p.1 == title).map(|p| key(&p.0)));
    named.or_else(|| st.threads.iter().find(|t| t.name == title).map(|t| t.thread.clone()))
}

pub fn sender(st: &Imsg, title: &str) -> Option<Sender> {
    thread_local!(static MADE: std::cell::RefCell<HashMap<String, (usize, Pic)>> = Default::default());
    let key = titled(st, title)?;
    let photo = st.faces.get(&key).and_then(|f| {
        MADE.with_borrow_mut(|made| {
            if made.get(&key).is_none_or(|m| m.0 != f.len()) {
                made.insert(key.clone(), (f.len(), Pic::new(crate::messages::small_face(f)?)));
            }
            made.get(&key).map(|m| m.1.clone())
        })
    });
    Some(Sender { key, photo })
}

/// Someone to write to, found by name.
pub struct Found {
    pub name: String,
    /// Which letters of it were typed.
    pub lit: Vec<usize>,
    /// What to open Messages with.
    pub chat: String,
    /// Their number, if another one here has that name too.
    pub number: Option<String>,
}

/// Whoever has a name, or a group a word, that starts with `q`: who was
/// heard from last first, then the groups, then the rest of the contacts.
pub fn find(st: &Imsg, q: &str, most: usize) -> Vec<Found> {
    let q: Vec<char> = q.trim().to_lowercase().chars().collect();
    let mut out: Vec<Found> = vec![];
    if q.len() < 2 {
        return out;
    }
    // (Letter by letter, so that they are the same ones in the name as shown.)
    let begins = |name: &str| {
        let n: Vec<char> = name.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect();
        let at = (0..n.len()).find(|&i| (i == 0 || !n[i - 1].is_alphanumeric()) && n[i].is_alphabetic() && n[i..].starts_with(&q))?;
        Some((at..at + q.len()).collect::<Vec<_>>())
    };
    let (groups, ones): (Vec<&Thread>, Vec<&Thread>) = st.threads.iter().partition(|t| group(&t.thread));
    for t in ones.into_iter().chain(groups) {
        if let Some(lit) = begins(&t.name) {
            let twin = out.iter().any(|f| f.name == t.name);
            let number = t.who.first().filter(|_| twin && !group(&t.thread)).map(|w| pretty(&w.key));
            out.push(Found { name: t.name.clone(), lit, chat: t.thread.clone(), number });
        }
    }
    for (addr, name) in st.people.iter().filter(|p| !p.0.contains('@')) {
        let k = key(addr);
        let has = |t: &Thread| !group(&t.thread) && t.who.first().is_some_and(|w| w.key == k);
        if let Some(lit) = begins(name).filter(|_| !st.threads.iter().any(has)) {
            let twin = out.iter().any(|f| f.name == *name);
            out.push(Found { name: name.clone(), lit, chat: format!("{NEW}{addr}"), number: twin.then(|| pretty(addr)) });
        }
    }
    out.truncate(most);
    out
}

/// The phone's words for a message, and the Mac's.
fn same(ours: &str, theirs: &str) -> bool {
    let (a, b) = (ours.trim(), theirs.trim().trim_end_matches('…'));
    // (A long one comes cut short; what was sent along has another name.)
    let wordless = ["Attachment", "Photo", "Video", "Audio message"].contains(&a) || a.ends_with(" photos") || a.ends_with(" attachments");
    !b.is_empty() && (a == b || b.chars().count() >= 20 && a.starts_with(b) || wordless && b.starts_with("Attachment"))
}

/// The conversation a notification is about. It is titled with who wrote it,
/// also when that was in a group: what it says tells which it is. None if
/// that cannot be told, which is better than the wrong one.
pub fn meant(st: &Imsg, title: &str, body: &str) -> Option<String> {
    let who = named(title);
    let real = |chat: &str| st.threads.iter().find(|t| t.thread == chat || t.also.iter().any(|a| a == chat)).map(|t| t.thread.clone());
    if let Some(h) = st.heard.iter().rev().find(|h| who(&h.who) && same(&h.text, body)) {
        return real(&h.chat).or_else(|| Some(h.chat.clone()));
    }
    let one = |t: &&Thread| !group(&t.thread) && t.who.first().is_some_and(&who);
    let theirs: Vec<&Thread> = st.threads.iter().filter(|t| t.name == title || t.who.iter().any(&who)).collect();
    if let Some(t) = theirs.iter().find(|t| same(&t.preview, body)) {
        return Some(t.thread.clone());
    }
    // (Of two people with one name it is neither.)
    let only = |of: Vec<String>| if of.len() == 1 { of.into_iter().next() } else { None };
    let ones: Vec<String> = theirs.iter().filter(|t| one(t)).map(|t| t.thread.clone()).collect();
    if !ones.is_empty() {
        return only(ones);
    }
    if !theirs.is_empty() {
        return only(theirs.iter().map(|t| t.thread.clone()).collect());
    }
    only(st.people.iter().filter(|p| p.1 == title && !p.0.contains('@')).map(|p| format!("{NEW}{}", p.0)).collect())
}

enum Ev {
    Open(String),
    /// To whom (the one open, if not said), words, and a picture (a PNG or a
    /// JPEG) before them.
    Reply(Option<String>, String, Option<Arc<Vec<u8>>>),
    /// Something changed on the Mac (a message in `chat`, or "" for any).
    Changed(String, Option<Value>),
    Up(bool),
}

static TX: OnceLock<mpsc::Sender<Ev>> = OnceLock::new();
/// This process announces new messages (the shell does; the Messages app,
/// which shows them, doesn't).
static ANNOUNCE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// No toasts from this process: the Messages app is where they are read.
pub fn quiet() {
    ANNOUNCE.store(false, Relaxed);
}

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
    say_to(None, body, None);
}

pub fn say_to(chat: Option<String>, body: String, picture: Option<Arc<Vec<u8>>>) {
    if let Some(tx) = TX.get() {
        GOING.fetch_add(1, Relaxed);
        if tx.send(Ev::Reply(chat, body, picture)).is_err() {
            GOING.fetch_sub(1, Relaxed);
        }
    }
}

static GOING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// Those not sent, for a window that is gone by the time it is known.
static LOST: std::sync::Mutex<Vec<Lost>> = std::sync::Mutex::new(vec![]);

/// The window is closed, having seen to `dealt` of those not sent: waits for
/// what is still on its way, and lets it be said some other way if it did
/// not go. So for `left` too, which was still there to be sent again.
pub fn leave(dealt: u32, left: Vec<(String, String)>) {
    let t = Instant::now();
    while GOING.load(Relaxed) > 0 && t.elapsed() < Duration::from_secs(200) {
        std::thread::sleep(Duration::from_millis(50));
    }
    let late: Vec<Lost> = LOST.lock().map(|l| l.iter().filter(|l| l.n > dealt).cloned().collect()).unwrap_or_default();
    for (what, text) in left.into_iter().chain(late.into_iter().map(|l| (unsent(&l.name, &l.why), l.text))) {
        toast("", &what, if text.is_empty() { "A picture" } else { &text });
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

/// Why something did not work; `sure` if it certainly did not.
#[derive(Debug)]
struct No {
    why: String,
    sure: bool,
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

    fn post(&self, path: &str, body: &Value) -> Result<Value, No> {
        self.put(path, "application/json", body.to_string().as_bytes())
    }

    /// A picture, into a conversation there is.
    fn picture(&self, chat: &str, temp: &str, data: &[u8]) -> Result<Value, No> {
        let (name, mime) = match image::guess_format(&data) {
            Ok(image::ImageFormat::Jpeg) => ("picture.jpg", "image/jpeg"),
            Ok(image::ImageFormat::Gif) => ("picture.gif", "image/gif"),
            Ok(image::ImageFormat::WebP) => ("picture.webp", "image/webp"),
            _ => ("picture.png", "image/png"),
        };
        let mark = format!("----{temp}----");
        let body = form(&[("chatGuid", chat), ("tempGuid", temp), ("name", name), ("method", "apple-script")], (name, mime, data), &mark);
        self.put("message/attachment", &format!("multipart/form-data; boundary={mark}"), &body)
    }

    fn put(&self, path: &str, kind: &str, body: &[u8]) -> Result<Value, No> {
        let silent = || No { why: "the Mac did not answer".into(), sure: false };
        let mut r = self.agent.post(&self.url(path)).header("Content-Type", kind).send(body).map_err(|e| {
            use ureq::{Error::*, Timeout as T};
            // (It never got there; or it did, and who knows what became of it.)
            let sure = match &e {
                HostNotFound | ConnectionFailed | BadUri(_) | Timeout(T::Resolve | T::Connect) => true,
                Io(e) => matches!(e.kind(), std::io::ErrorKind::ConnectionRefused | std::io::ErrorKind::HostUnreachable | std::io::ErrorKind::NetworkUnreachable),
                _ => false,
            };
            if sure { No { why: "can't reach the Mac".into(), sure } } else { silent() }
        })?;
        let code = r.status().as_u16();
        let text = r.body_mut().read_to_string().map_err(|_| silent())?;
        let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        if v["status"].as_i64() == Some(200) {
            return Ok(v["data"].clone());
        }
        let why = v["error"]["message"].as_str().or(v["message"].as_str()).unwrap_or("the Mac said no").to_string();
        Err(No { why, sure: (400..500).contains(&code) })
    }
}

/// What a form with a file in it looks like on the wire. `mark` parts it, and
/// is nowhere in it.
fn form(fields: &[(&str, &str)], file: (&str, &str, &[u8]), mark: &str) -> Vec<u8> {
    let mut out = vec![];
    for (name, value) in fields {
        out.extend(format!("--{mark}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").bytes());
    }
    let (name, mime, data) = file;
    out.extend(format!("--{mark}\r\nContent-Disposition: form-data; name=\"attachment\"; filename=\"{name}\"\r\nContent-Type: {mime}\r\n\r\n").bytes());
    out.extend(data);
    out.extend(format!("\r\n--{mark}--\r\n").bytes());
    out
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
        let mac = api.get("contact?extraProperties=avatar");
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

/// A heart on something: on which message, by whom, and which (none: taken back).
fn mark(m: &Value, book: &Book) -> Option<(String, String, Option<String>)> {
    let on = m["associatedMessageGuid"].as_str()?;
    // ("p:0/GUID": on a part of it. "bp:GUID": on a link.)
    let on = on.rsplit(['/', ':']).next().filter(|g| !g.is_empty())?;
    let kind = &m["associatedMessageType"];
    let kind = kind.as_str().map_or_else(|| kind.to_string(), String::from);
    let (kind, off) = match kind.strip_prefix('-') {
        Some(k) => (k.to_string(), true),
        None if kind.len() == 4 && kind.starts_with('3') => (format!("2{}", &kind[1..]), true),
        None => (kind, false),
    };
    let what = match kind.as_str() {
        "love" | "2000" => "❤️".to_string(),
        "like" | "2001" => "👍".into(),
        "dislike" | "2002" => "👎".into(),
        "laugh" | "2003" => "😂".into(),
        "emphasize" | "2004" => "‼️".into(),
        "question" | "2005" => "❓".into(),
        // Any other: only its sentence says which ("Reacted 🎉 to …", or
        // from an Android phone "🎉 to …").
        "2006" if off => String::new(),
        "2006" => {
            let t = m["associatedMessageEmoji"].as_str().or(m["text"].as_str())?.replace('\u{200b}', "");
            let t = t.trim();
            let e = t.strip_prefix("Reacted ").unwrap_or(t).split_whitespace().next()?;
            (!e.is_ascii() && !e.chars().any(char::is_alphabetic)).then(|| e.to_string())?
        }
        _ => return None,
    };
    let ours = m["isFromMe"].as_bool().unwrap_or(false);
    let by = if ours { String::new() } else { book.who(m["handle"]["address"].as_str()?).key };
    Some((on.to_string(), by, (!off).then_some(what)))
}

/// One each: a new one takes the place of the last.
fn put(messages: &mut [Message], (on, by, what): (String, String, Option<String>)) {
    let Some(m) = messages.iter_mut().find(|m| m.handle == on) else { return };
    m.marks.retain(|(w, _)| *w != by);
    m.marks.extend(what.map(|e| (by, e)));
}

/// What went on in a group when nobody said anything.
fn happened(m: &Value, book: &Book) -> String {
    let ours = m["isFromMe"].as_bool().unwrap_or(false);
    let who = m["handle"]["address"].as_str().filter(|_| !ours).map(|a| book.who(a).name);
    let who = who.as_deref().map_or(if ours { "You" } else { "Someone" }, first);
    match (m["itemType"].as_i64(), m["groupActionType"].as_i64()) {
        (Some(1), Some(0)) => "Someone was added".into(),
        (Some(1), _) => "Someone was removed".into(),
        (Some(2), _) => match m["groupTitle"].as_str().filter(|t| !t.is_empty()) {
            Some(t) => format!("{who} named it “{t}”"),
            None => format!("{who} took the name off"),
        },
        (Some(3), Some(0)) => format!("{who} left"),
        (Some(3), Some(1)) => format!("{who} changed the photo"),
        _ => String::new(),
    }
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
    // (All of them: asked for the newest thirty, BlueBubbles gives others.)
    let limit = 1000;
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
        let quiet = text.is_empty();
        let mut t = Thread {
            name: chat_name(c, &who),
            preview: if quiet { happened(last, book) } else if from_me { format!("You: {text}") } else { text },
            // (Someone who left a group said nothing.)
            unread: !from_me && !quiet && last["dateRead"].as_i64().map_or(true, |d| d == 0) && !reaction(last),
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
        failed: outgoing && m["error"].as_i64().is_some_and(|e| e != 0),
        marks: vec![],
    })
}

fn messages(api: &Api, book: &Book, chats: &[String]) -> Option<Vec<Message>> {
    let mut out: Vec<Message> = vec![];
    let mut marks = vec![];
    for chat in chats {
        let data = api.get(&format!("chat/{}/message?limit=200&sort=DESC&with=attachment", enc(chat)))?;
        let data = data.as_array()?;
        out.extend(data.iter().rev().filter_map(|m| message(m, book)));
        marks.extend(data.iter().filter(|m| reaction(m)).filter_map(|m| Some((m["dateCreated"].as_i64(), mark(m, book)?))));
    }
    out.sort_by_key(|m| m.when);
    // (In the order they were put there; the newest came first.)
    marks.reverse();
    marks.sort_by_key(|m| m.0);
    marks.into_iter().for_each(|(_, m)| put(&mut out, m));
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

/// A toast for a message that came in. (The iPhone's own about the same one
/// is let go: twice.rs.)
fn announce(chat: &str, name: &str, text: &str) {
    if ANNOUNCE.load(Relaxed) && !reading::now(chat) {
        toast(chat, name, text);
    }
}

/// What can be done with the code in a message.
pub const CODE: [(&str, &str); 2] = [("fill-code", "Fill in"), ("copy-code", "Copy code")];

/// Whether this window is on a workspace that shows.
fn shows(window: &str) -> bool {
    let ask = |what| crate::sources::hypr(what).and_then(|t| serde_json::from_str::<Value>(&t).ok());
    let (Some(clients), Some(screens)) = (ask("j/clients"), ask("j/monitors")) else { return false };
    let Some(c) = clients.as_array().and_then(|l| l.iter().find(|c| c["address"].as_str().is_some_and(|a| a.trim_start_matches("0x") == window))) else { return false };
    let on = c["workspace"]["name"].as_str();
    on.is_some() && screens.as_array().is_some_and(|l| l.iter().any(|m| m["activeWorkspace"]["name"].as_str() == on || m["specialWorkspace"]["name"].as_str() == on))
}

/// Types a code where one was typing (`aim`, or else the window in focus), a
/// digit at a time (boxes that take one each move on in between), once the
/// pointer's click is done with. All of it goes there, wherever the pointer
/// takes the focus meanwhile. Copied instead if there is no window.
pub fn fill(code: String, aim: Option<String>) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(250));
        let front = || crate::sources::hypr("j/activewindow").and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|w| Some(w["address"].as_str()?.trim_start_matches("0x").to_string()));
        let Some(window) = aim.filter(|a| shows(a)).or_else(front).filter(|a| !a.is_empty()) else {
            let there = crate::launcher::service::copied(code.as_bytes());
            crate::ipc::send(&["say".into(), if there { "No window to fill it in: copied" } else { "No window to fill it in" }.into()]);
            return;
        };
        for d in code.chars().filter(char::is_ascii_digit) {
            for state in ["down", "up"] {
                crate::sources::dispatch(&format!("hl.dsp.send_key_state({{ mods = \"\", key = \"{d}\", state = \"{state}\", window = \"address:0x{window}\" }})"));
            }
            std::thread::sleep(Duration::from_millis(35));
        }
    });
}

/// The code in a message that is about one: "Your code is 123 456".
pub fn code(text: &str) -> Option<String> {
    let low = text.to_lowercase();
    if !["code", "passcode", "otp", "verif", "pin", "one-time", "one time"].iter().any(|w| low.contains(w)) {
        return None;
    }
    let all: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < all.len() {
        if !all[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        // (A dash or a space in its middle is there to read it by.)
        let from = i;
        let mut digits = String::new();
        while i < all.len() && (all[i].is_ascii_digit() || matches!(all[i], '-' | ' ') && digits.len() == 3 && all.get(i + 1).is_some_and(char::is_ascii_digit) && all[i - 1].is_ascii_digit()) {
            if all[i].is_ascii_digit() {
                digits.push(all[i]);
            }
            i += 1;
        }
        // Nor a sum of money, a time, a date, or part of a word or a number.
        let before = from.checked_sub(1).map(|b| all[b]);
        let after = (all.get(i), all.get(i + 1));
        let part = matches!(before, Some(c) if c.is_alphanumeric() && c != 'G' || matches!(c, '$' | '€' | '£' | '.' | ':' | '/' | '+' | '(' | ')')) || matches!(after, (Some('.' | ':' | '/' | ',' | '-'), Some(c)) if c.is_ascii_digit()) || matches!(after.0, Some(c) if c.is_alphanumeric());
        if (4..=8).contains(&digits.len()) && !part {
            return Some(digits);
        }
    }
    None
}

fn toast(chat: &str, name: &str, text: &str) {
    let Some(c) = crate::bus::session() else { return };
    let hints: HashMap<&str, zbus::zvariant::Value> = Some((crate::notify::CHAT, chat.into())).filter(|_| !chat.is_empty()).into_iter().collect();
    let mut actions = vec!["default", ""];
    if code(text).is_some() {
        actions.extend(CODE.iter().flat_map(|a| [a.0, a.1]));
    }
    let _ = futures_lite::future::block_on(c.call_method(
        Some("org.freedesktop.Notifications"),
        "/org/freedesktop/Notifications",
        Some("org.freedesktop.Notifications"),
        "Notify",
        &("Messages", 0u32, "", name, text, actions, hints, -1i32),
    ));
}

/// How saying something went.
#[derive(Default)]
struct Said {
    sent: Vec<Value>,
    /// The picture is through, whatever became of the words.
    pictured: bool,
    error: Option<String>,
}

/// Whether it went after all: a message of ours that says so, and was not
/// there before. Err if that cannot be known either.
fn went(api: &Api, chat: &str, text: Option<&str>, since: i64, known: &[String]) -> Result<Option<Value>, ()> {
    if chat.starts_with(NEW) {
        return Err(());
    }
    // (Messages takes its time.)
    std::thread::sleep(Duration::from_millis(if cfg!(test) { 1 } else { 3000 }));
    let all = api.get(&format!("chat/{}/message?limit=15&sort=DESC&with=attachment,handle", enc(chat))).ok_or(())?;
    let is = |m: &&Value| {
        let old = known.iter().any(|k| m["guid"].as_str() == Some(k)) || m["dateCreated"].as_i64().unwrap_or(0) < since - 10_000;
        m["isFromMe"].as_bool() == Some(true) && !old && text.map_or_else(|| !sent(m).is_empty(), |t| written(m) == t.trim())
    };
    // (There, but marked as failed: it did not.)
    Ok(all.as_array().into_iter().flatten().find(is).filter(|m| m["error"].as_i64().unwrap_or(0) == 0).cloned())
}

/// `known`: the messages there were before.
fn say(api: &Api, chat: &str, text: &str, picture: Option<&Vec<u8>>, known: &[String]) -> Said {
    let start = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis()) as i64;
    let temp = |what: &str| format!("dotshell-{what}-{start}");
    let mut out = Said::default();
    let new = chat.strip_prefix(NEW);
    // It says it did not: is that so? (Said twice is worse than asked twice.)
    let judge = |r: Result<Value, No>, text: Option<&str>| match r {
        Ok(m) => Ok(m),
        Err(no) if no.sure => Err(format!("Not sent: {}", no.why)),
        Err(no) => match went(api, chat, text, start, known) {
            Ok(Some(m)) => Ok(m),
            Ok(None) => Err(format!("Not sent: {}", no.why)),
            Err(()) => Err("The Mac stopped answering: this may have gone out".into()),
        },
    };
    if let Some(data) = picture {
        let r = if new.is_some() { Err(No { why: "write something first, then the picture".into(), sure: true }) } else { api.picture(chat, &temp("p"), data) };
        match judge(r, None) {
            Ok(m) => (out.pictured, out.sent) = (true, vec![m]),
            Err(e) => {
                out.error = Some(e);
                return out;
            }
        }
    }
    if text.is_empty() {
        return out;
    }
    // Someone new gets a text message: every phone takes those.
    let r = match new {
        Some(addr) => api.post("chat/new", &json!({ "addresses": [addr], "tempGuid": temp("t"), "message": text, "method": "apple-script", "service": "SMS" })).map(|c| c["messages"][0].clone()),
        None => api.post("message/text", &json!({ "chatGuid": chat, "tempGuid": temp("t"), "message": text, "method": "apple-script" })),
    };
    match judge(r, Some(text)) {
        Ok(m) => out.sent.push(m),
        Err(e) => out.error = Some(e),
    }
    out
}

/// The one open may have been taken into another with the same person: it is
/// known by that one's name now.
fn rename(st: &mut Imsg) {
    if let Some(c) = st.convo.as_mut() {
        if let Some(t) = st.threads.iter().find(|t| t.also.contains(&c.thread)) {
            c.thread = t.thread.clone();
        }
    }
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
        let agent: ureq::Agent = ureq::Agent::config_builder().timeout_connect(Some(Duration::from_secs(10))).timeout_global(Some(Duration::from_secs(90))).http_status_as_error(false).build().into();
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
                        // What was said in the open one while there was no line.
                        let open = st.convo.as_ref().map(|c| c.thread.clone()).filter(|c| !c.starts_with(NEW));
                        if let Some(chat) = open {
                            let mut all = vec![chat.clone()];
                            let last = of(&mut st.threads, &chat).map(|t| {
                                all.extend(t.also.iter().cloned());
                                t.when
                            });
                            if let (Some(got), Some(c)) = (messages(&api, &book, &all), st.convo.as_mut()) {
                                (c.messages, c.missing) = (got, false);
                                if let Some(when) = last {
                                    mark_seen(&chat, when);
                                }
                                of(&mut st.threads, &chat).into_iter().for_each(|t| t.unread = false);
                            }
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
                        let mut was = None;
                        if let Some(t) = of(&mut st.threads, &chat) {
                            was = Some((t.when, std::mem::take(&mut t.unread)));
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
                        // (Seen is what could be read.)
                        match was {
                            Some((when, _)) if got.is_some() => mark_seen(&chat, when),
                            Some((_, unread)) => of(&mut st.threads, &chat).into_iter().for_each(|t| t.unread = unread),
                            None => {}
                        }
                        if let Some(c) = st.convo.as_mut() {
                            c.loading = false;
                            c.missing = got.is_none();
                            c.messages = got.unwrap_or_default();
                        }
                    }
                }
                Ev::Reply(chat, text, picture) => {
                    let Some(chat) = chat.or_else(|| Some(st.convo.as_ref()?.thread.clone())) else {
                        GOING.fetch_sub(1, Relaxed);
                        continue;
                    };
                    // (The conversation may go by another name by now.)
                    let chat = of(&mut st.threads, &chat).map_or(chat, |t| t.thread.clone());
                    let mut known = vec![];
                    if let Some(c) = st.convo.as_mut().filter(|c| c.thread == chat) {
                        c.sending = true;
                        c.error.clear();
                        known.extend(c.messages.iter().map(|m| m.handle.clone()));
                        send(st.clone());
                    }
                    let r = say(&api, &chat, &text, picture.as_deref(), &known);
                    if let Some(c) = st.convo.as_mut().filter(|c| c.thread == chat) {
                        c.sending = false;
                        for m in r.sent.iter().filter_map(|m| message(m, &book)) {
                            if !c.messages.iter().any(|x| x.handle == m.handle) {
                                c.messages.push(m);
                            }
                        }
                        c.error = r.error.clone().unwrap_or_default();
                    }
                    if let Some(why) = r.error {
                        let name = st.threads.iter().find(|t| t.thread == chat).map_or_else(|| pretty(chat.trim_start_matches(NEW)), |t| t.name.clone());
                        let n = st.lost.last().map_or(0, |l| l.n) + 1;
                        st.lost.push(Lost { n, chat, name, text, picture: picture.filter(|_| !r.pictured), why });
                        let old = st.lost.len().saturating_sub(8);
                        st.lost.drain(..old);
                        if let Ok(mut l) = LOST.lock() {
                            l.clone_from(&st.lost);
                        }
                    }
                    st.done += 1;
                    send(st.clone());
                    GOING.fetch_sub(1, Relaxed);
                    if let Some(t) = threads(&api, &book) {
                        st.threads = t;
                    }
                    rename(&mut st);
                }
                Ev::Changed(chat, msg) => {
                    if book.retry() {
                        book.read(&api);
                        (st.people, st.faces) = (book.people.clone(), book.faces.clone());
                    }
                    if let Some(t) = threads(&api, &book) {
                        st.threads = t;
                    }
                    rename(&mut st);
                    let chat = of(&mut st.threads, &chat).map_or(chat, |t| t.thread.clone());
                    if let Some(m) = msg.as_ref() {
                        // (Not a heart on something: that is not announced
                        // here, so the phone's own word of it is shown.)
                        let text = body(m);
                        if let Some(from) = m["handle"]["address"].as_str().filter(|_| !text.is_empty() && !reaction(m) && m["isFromMe"].as_bool() != Some(true)) {
                            let h = Heard { who: book.who(from), text, chat: chat.clone(), at: m["dateCreated"].as_i64().unwrap_or(0) / 1000 };
                            if st.heard.last() != Some(&h) {
                                st.heard.push(h);
                                let old = st.heard.len().saturating_sub(100);
                                st.heard.drain(..old);
                            }
                        }
                        if let Some(c) = st.convo.as_mut().filter(|c| c.thread == chat) {
                            // Open here: it's been seen.
                            mark_seen(&chat, m["dateCreated"].as_i64().unwrap_or(0) / 1000);
                            if reaction(m) {
                                if let Some(m) = mark(m, &book) {
                                    put(&mut c.messages, m);
                                }
                            } else if let Some(m) = message(m, &book) {
                                match c.messages.iter_mut().find(|x| x.handle == m.handle) {
                                    Some(x) => *x = Message { marks: std::mem::take(&mut x.marks), ..m },
                                    None => c.messages.push(m),
                                }
                            }
                        } else if !m["isFromMe"].as_bool().unwrap_or(true) && !reaction(m) {
                            let name = st.threads.iter().find(|t| t.thread == chat).map_or("Messages".to_string(), |t| t.name.clone());
                            // (In a group: also who.)
                            let text = body(m);
                            let who = m["handle"]["address"].as_str().filter(|_| group(&chat)).map(|a| book.who(a).name);
                            let text = who.map_or(text.clone(), |w| format!("{}: {text}", w.split(' ').next().unwrap_or(&w)));
                            announce(&chat, &name, &text);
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
                        if matches!(name, "new-message" | "updated-message" | "chat-read-status-changed" | "group-name-change" | "message-send-error") {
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
        Imsg { up: true, threads: list(&chats, &book, &HashMap::new()), convo: None, people: book.people.clone(), faces: book.faces.clone(), ..Default::default() }
    }

    #[test]
    fn a_heart_goes_on_what_it_was_meant_for() {
        let book = Book::default();
        let sam = json!({ "address": "+15555550102" });
        let on = |kind: Value, text: &str, ours: bool| mark(&json!({ "associatedMessageGuid": "p:0/A", "associatedMessageType": kind, "text": text, "isFromMe": ours, "handle": sam }), &book);
        let mut all = vec![message(&json!({ "guid": "A", "text": "hi" }), &book).unwrap(), message(&json!({ "guid": "B", "text": "ho" }), &book).unwrap()];
        let mut see = |m: Option<_>| {
            put(&mut all, m.unwrap());
            assert!(all[1].marks.is_empty());
            all[0].marks.iter().map(|m| m.1.clone()).collect::<Vec<_>>().join(" ")
        };
        assert_eq!(see(on(json!("love"), "Loved “hi”", false)), "❤️");
        assert_eq!(see(on(json!(2001), "", true)), "❤️ 👍");
        // Another one of theirs instead, as an iPhone and as an Android phone say it.
        assert_eq!(see(on(json!("2006"), "Reacted 🎉 to “hi”", false)), "👍 🎉");
        assert_eq!(see(on(json!(2006), "\u{200b}👀\u{200b} to “hi”", false)), "👍 👀");
        assert_eq!(see(on(json!("-like"), "", true)), "👀");
        assert_eq!(see(on(json!(3006), "Removed a 👀 from “hi”", false)), "");
        assert!(on(json!("2006"), "Reacted with a sticker", false).is_none());
        assert!(on(json!("sticker"), "", false).is_none());
        // Without the letters in front, too.
        let plain = mark(&json!({ "associatedMessageGuid": "B", "associatedMessageType": "laugh", "isFromMe": true }), &book);
        assert_eq!(plain, Some(("B".into(), String::new(), Some("😂".into()))));
    }

    #[test]
    fn a_group_says_what_went_on_in_it() {
        let mut book = Book::default();
        book.names.insert(key("+15555550102"), "Sam Okafor".into());
        let last = |m: Value| {
            let c = json!([{ "guid": "any;+;g", "displayName": "", "participants": [{ "address": "+15555550102" }], "lastMessage": m }]);
            let t = list(&c, &book, &HashMap::new()).remove(0);
            assert!(!t.unread);
            t.preview
        };
        let sam = json!({ "address": "+15555550102" });
        assert_eq!(last(json!({ "itemType": 3, "groupActionType": 0, "handle": sam })), "Sam left");
        assert_eq!(last(json!({ "itemType": 2, "groupTitle": "Lunch", "isFromMe": true })), "You named it “Lunch”");
        assert_eq!(last(json!({ "itemType": 3, "groupActionType": 0 })), "Someone left");
        assert_eq!(last(json!({ "itemType": 0 })), "");
    }

    #[test]
    fn a_code_is_found_and_nothing_else_is_one() {
        for (text, is) in [
            ("Your verification code is 482913.", Some("482913")),
            ("G-482913 is your Google verification code.", Some("482913")),
            ("Use code 123 456 to sign in", Some("123456")),
            ("123-456 is your code. It expires in 10 minutes", Some("123456")),
            ("4821 is your Uber code", Some("4821")),
            ("what's the door code again", None),
            ("the code is on my desk, back at 10:30 on 12/24/2026", None),
            ("Your code order is $1299.00", None),
            ("call me at +15555550123 about the code", None),
            ("see you in 2026", None),
        ] {
            assert_eq!(code(text).as_deref(), is, "{text}");
        }
    }

    #[test]
    fn a_notification_leads_to_what_it_is_about() {
        let st = told();
        let is = |title: &str, body: &str| meant(&st, title, body);
        assert_eq!(is("Robin Vale", "see you at six then").unwrap(), "any;-;+15555550101");
        // Something else of theirs, and no telling: still theirs.
        assert_eq!(is("Robin Vale", "hello?").unwrap(), "any;-;+15555550101");
        // Titled with who wrote it, but said in the group.
        assert_eq!(is("Robin Vale", "Attachment: 1 Image").unwrap(), "any;+;chat77");
        assert_eq!(is("(555) 555-0101", "").unwrap(), "any;-;+15555550101");
        // In the contacts, not among the conversations here.
        assert_eq!(is("Samira Lund", "hi").unwrap(), "new:+15555550140");
        assert_eq!(is("Somebody Else", "see you at six then"), None);
        assert_eq!(sender(&st, "Sam Okafor").unwrap().key, "5555550102");
        // Said in the group, and others have said more there since.
        let mut st = st.clone();
        let robin = Who { key: "5555550101".into(), name: "Robin Vale".into() };
        st.heard.push(Heard { who: robin, text: "who drives?".into(), chat: "any;+;chat77".into(), at: 0 });
        assert_eq!(meant(&st, "Robin Vale", "who drives?").unwrap(), "any;+;chat77");
        // Its start alone is not enough to take one for the other.
        assert_eq!(meant(&st, "Robin Vale", "who").unwrap(), "any;-;+15555550101");
        // Two of one name: neither, unless what it says tells them apart.
        let mut twin = st.threads[0].clone();
        (twin.thread, twin.preview, twin.who[0].key) = ("any;-;+15555550177".into(), "call me".into(), "5555550177".into());
        st.threads.push(twin);
        assert_eq!(meant(&st, "Robin Vale", "hello?"), None);
        assert_eq!(meant(&st, "Robin Vale", "call me").unwrap(), "any;-;+15555550177");
        // And in the launcher the second one has a number to it.
        let f = find(&st, "robin v", 3);
        assert!(f[0].number.is_none() && f[1].number.as_deref() == Some("(555) 555-0177"), "{:?}", f[1].number);
    }

    #[test]
    fn someone_is_found_by_the_start_of_a_name() {
        let st = told();
        let is = |q: &str| find(&st, q, 3).into_iter().map(|f| (f.name, f.chat, f.lit)).collect::<Vec<_>>();
        // The one heard from, the group with one of that name, then who was never written to.
        assert_eq!(is("sam").iter().map(|f| f.0.as_str()).collect::<Vec<_>>(), ["Sam Okafor", "Robin, Sam, Only", "Samira Lund"]);
        assert_eq!(is("oka")[..], [("Sam Okafor".to_string(), "any;-;+15555550102".to_string(), vec![4, 5, 6])]);
        assert_eq!(is("lund")[0].1, "new:+15555550140");
        // Not one letter, not the middle of a word, and no numbers.
        assert!(is("s").is_empty() && is("amira").is_empty() && is("555").is_empty());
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

    /// Answers like the Mac's server, `n` times, and keeps what it was sent.
    fn server(answers: Vec<(u16, Value)>) -> (Api, std::thread::JoinHandle<Vec<(String, Vec<u8>)>>) {
        use std::io::{BufRead, Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        let t = std::thread::spawn(move || {
            let mut got = vec![];
            for (code, answer) in answers {
                let (s, _) = l.accept().unwrap();
                let mut r = std::io::BufReader::new(s);
                let (mut head, mut len) = (String::new(), 0);
                loop {
                    let mut line = String::new();
                    r.read_line(&mut line).unwrap();
                    if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                        len = n.trim().parse().unwrap();
                    }
                    if line.trim().is_empty() {
                        break;
                    }
                    head += &line;
                }
                let mut body = vec![0; len];
                r.read_exact(&mut body).unwrap();
                got.push((head, body));
                let a = answer.to_string();
                write!(r.get_mut(), "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{a}", a.len()).unwrap();
            }
            got
        });
        (Api { cfg: Cfg { url, password: "p w".into() }, agent: ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(5))).http_status_as_error(false).build().into() }, t)
    }

    #[test]
    fn a_picture_goes_before_its_words() {
        let ok = |g: &str| (200, json!({ "status": 200, "data": { "guid": g } }));
        let (api, t) = server(vec![ok("a"), ok("b")]);
        let data = b"\x89PNG\r\n--not a mark--\r\n".to_vec();
        let r = say(&api, "any;+;chat77", "look", Some(&data), &[]);
        assert!(r.error.is_none() && r.pictured && r.sent.len() == 2);
        let got = t.join().unwrap();
        assert!(got[0].0.starts_with("POST /api/v1/message/attachment?password=p%20w ") && got[1].0.starts_with("POST /api/v1/message/text?"));
        // As a form is read: what the head says parts it does, and all is there.
        let mark = got[0].0.lines().find_map(|l| l.split_once("boundary=")).unwrap().1.trim().to_string();
        let text = String::from_utf8_lossy(&got[0].1).into_owned();
        assert_eq!(text.matches(&format!("--{mark}\r\n")).count(), 5);
        assert!(text.ends_with(&format!("--{mark}--\r\n")) && text.contains("name=\"chatGuid\"\r\n\r\nany;+;chat77\r\n"));
        assert!(got[0].1.windows(data.len()).any(|w| w == data));
    }

    #[test]
    fn what_was_not_sent_is_said_to_be_so() {
        // The picture did not go: nor do the words.
        let (api, t) = server(vec![(500, json!({ "status": 500, "error": { "message": "no" } }))]);
        let r = say(&api, "any;-;x", "look", Some(&vec![1]), &[]);
        assert!(r.error.is_some() && !r.pictured && r.sent.is_empty());
        t.join().unwrap();
        // The picture did.
        let (api, t) = server(vec![(200, json!({ "status": 200, "data": {} })), (500, json!({ "status": 500 }))]);
        let r = say(&api, "any;-;x", "look", Some(&vec![1]), &[]);
        assert!(r.error.is_some() && r.pictured && r.sent.len() == 1);
        t.join().unwrap();
        // It says it did not, but there it is: not said again.
        let there = |text: &str, guid: &str| json!({ "status": 200, "data": [{ "guid": guid, "text": text, "isFromMe": true, "dateCreated": 9_999_999_999_999i64 }] });
        let (api, t) = server(vec![(500, json!({ "status": 500 })), (200, there("look", "a"))]);
        let r = say(&api, "any;-;x", "look", None, &[]);
        assert!(r.error.is_none() && r.sent[0]["guid"] == "a");
        t.join().unwrap();
        // (One that was there before is another.)
        let (api, t) = server(vec![(500, json!({ "status": 500 })), (200, there("look", "a"))]);
        assert_eq!(say(&api, "any;-;x", "look", None, &["a".into()]).error.unwrap(), "Not sent: the Mac said no");
        t.join().unwrap();
        // (And one that is there as failed did not go.)
        let mut failed = there("look", "a");
        failed["data"][0]["error"] = json!(22);
        let (api, t) = server(vec![(500, json!({ "status": 500 })), (200, failed)]);
        assert!(say(&api, "any;-;x", "look", None, &[]).error.is_some());
        t.join().unwrap();
        // It cannot be known: it says that.
        let (api, t) = server(vec![(500, json!({ "status": 500 })), (500, json!({}))]);
        assert!(say(&api, "any;-;x", "look", None, &[]).error.unwrap().contains("may have gone"));
        t.join().unwrap();
        // Nobody there at all: certainly not.
        let (mut api, _t) = server(vec![]);
        api.cfg.url = "http://127.0.0.1:1".into();
        assert_eq!(say(&api, "any;-;x", "look", None, &[]).error.unwrap(), "Not sent: can't reach the Mac");
        // To someone new, a picture has nowhere to go yet.
        let (api, _t) = server(vec![]);
        assert!(say(&api, "new:+15555550140", "", Some(&vec![1]), &[]).error.is_some());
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
