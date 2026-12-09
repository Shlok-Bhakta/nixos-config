// Who is capturing, from PipeWire itself: a minimal client of its native
// protocol (there is no pure-Rust libpipewire). It lists the graph's nodes
// and links and follows the state of the source nodes: a microphone or a
// screen-cast stream that is running is being captured, and the links say by
// whom. One blocking socket on its own thread; it wakes only when the graph
// changes.
use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;

/// What is being captured right now, and by which apps.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Capture {
    pub mic: Vec<String>,
    /// Cameras PipeWire itself is streaming (apps can also open them directly).
    pub camera: Vec<String>,
    /// Screen-cast streams (the portal's) that are running.
    pub screen: Vec<String>,
}

// ---- SPA pods: the protocol's wire format ------------------------------------------

#[derive(Debug, Clone)]
enum Pod {
    Int(i64),
    Str(String),
    Struct(Vec<Pod>),
    None,
    Other,
}

impl Pod {
    fn int(&self) -> Option<i64> {
        match self {
            Pod::Int(v) => Some(*v),
            _ => None,
        }
    }
    fn str(&self) -> Option<&str> {
        match self {
            Pod::Str(s) => Some(s),
            _ => None,
        }
    }
    fn fields(&self) -> &[Pod] {
        match self {
            Pod::Struct(v) => v,
            _ => &[],
        }
    }
}

fn u32_at(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_ne_bytes(b.get(i..i + 4)?.try_into().ok()?))
}

/// One pod from the front of `b`, and the bytes it took (padded to 8).
fn parse(b: &[u8]) -> Option<(Pod, usize)> {
    let size = u32_at(b, 0)? as usize;
    let ty = u32_at(b, 4)?;
    let body = b.get(8..8 + size)?;
    let pod = match ty {
        1 => Pod::None,
        // Bool, Id, Int
        2..=4 => Pod::Int(i32::from_ne_bytes(body.get(..4)?.try_into().ok()?) as i64),
        5 => Pod::Int(i64::from_ne_bytes(body.get(..8)?.try_into().ok()?)),
        8 => Pod::Str(String::from_utf8_lossy(body.split(|c| *c == 0).next().unwrap_or(&[])).into_owned()),
        14 => {
            let mut v = vec![];
            let mut at = 0;
            while at + 8 <= body.len() {
                let (p, n) = parse(&body[at..])?;
                v.push(p);
                at += n;
            }
            Pod::Struct(v)
        }
        _ => Pod::Other,
    };
    Some((pod, 8 + (size + 7) / 8 * 8))
}

/// A dictionary (Int n, then n key/value strings) inside a struct.
fn dict(p: &Pod) -> HashMap<String, String> {
    let f = p.fields();
    let n = f.first().and_then(Pod::int).unwrap_or(0).max(0) as usize;
    (0..n).filter_map(|i| Some((f.get(1 + 2 * i)?.str()?.to_string(), f.get(2 + 2 * i)?.str().unwrap_or("").to_string()))).collect()
}

#[derive(Default)]
struct W(Vec<u8>);

impl W {
    fn head(&mut self, size: u32, ty: u32) {
        self.0.extend_from_slice(&size.to_ne_bytes());
        self.0.extend_from_slice(&ty.to_ne_bytes());
    }
    fn pad(&mut self) {
        while self.0.len() % 8 != 0 {
            self.0.push(0);
        }
    }
    fn int(&mut self, v: i32) -> &mut W {
        self.head(4, 4);
        self.0.extend_from_slice(&v.to_ne_bytes());
        self.pad();
        self
    }
    fn str(&mut self, s: &str) -> &mut W {
        self.head(s.len() as u32 + 1, 8);
        self.0.extend_from_slice(s.as_bytes());
        self.0.push(0);
        self.pad();
        self
    }
    fn strukt(&mut self, f: impl FnOnce(&mut W)) -> &mut W {
        let start = self.0.len();
        self.head(0, 14);
        f(self);
        let size = (self.0.len() - start - 8) as u32;
        self.0[start..start + 4].copy_from_slice(&size.to_ne_bytes());
        self
    }
}

// ---- the connection ---------------------------------------------------------

const CORE: u32 = 0;
const CLIENT: u32 = 1;
const NODE: &str = "PipeWire:Interface:Node";
const LINK: &str = "PipeWire:Interface:Link";
const RUNNING: i64 = 3;

struct Node {
    class: String,
    /// Who made it: the app for a stream.
    app: String,
    name: String,
    /// A device (a microphone, a camera) rather than a stream.
    device: bool,
    state: i64,
}

impl Node {
    fn from(props: &HashMap<String, String>) -> Node {
        let g = |k: &str| props.get(k).cloned().unwrap_or_default();
        Node {
            class: g("media.class"),
            app: g("application.name"),
            name: if props.contains_key("node.description") { g("node.description") } else { g("node.name") },
            device: props.contains_key("device.id") || props.contains_key("device.api"),
            state: 0,
        }
    }
    fn label(&self) -> String {
        if self.app.is_empty() { self.name.clone() } else { self.app.clone() }
    }
    /// Sources whose state we follow.
    fn watched(&self) -> bool {
        self.class.starts_with("Audio/Source") || self.class.starts_with("Video/Source")
    }
}

#[derive(Default)]
struct Graph {
    nodes: HashMap<u32, Node>,
    /// Link id: (output node, input node).
    links: HashMap<u32, (u32, u32)>,
    /// Our proxy id: the node it is bound to.
    proxies: HashMap<u32, u32>,
}

impl Graph {
    fn capture(&self) -> Capture {
        let mut c = Capture::default();
        let mut ids: Vec<_> = self.nodes.keys().copied().collect();
        ids.sort();
        for id in ids {
            let n = &self.nodes[&id];
            if n.state != RUNNING || !n.watched() {
                continue;
            }
            // Running with nothing linked is only a stream winding down.
            let who: Vec<String> = self.links.values().filter(|l| l.0 == id).filter_map(|l| self.nodes.get(&l.1)).map(Node::label).filter(|s| !s.is_empty()).collect();
            let list = if n.class.starts_with("Audio") {
                &mut c.mic
            } else if n.device {
                &mut c.camera
            } else {
                &mut c.screen
            };
            for w in who {
                if !list.contains(&w) {
                    list.push(w);
                }
            }
        }
        c
    }
}

struct Conn {
    sock: UnixStream,
    seq: u32,
    /// Proxy ids handed back by the server, reused first as libpipewire does
    /// (the server expects the next new id or a freed one).
    free: Vec<u32>,
    next: u32,
}

impl Conn {
    fn open() -> Option<Conn> {
        let dir = std::env::var("PIPEWIRE_RUNTIME_DIR").or_else(|_| std::env::var("XDG_RUNTIME_DIR")).ok()?;
        let name = std::env::var("PIPEWIRE_REMOTE").unwrap_or_else(|_| "pipewire-0".into());
        let sock = UnixStream::connect(std::path::Path::new(&dir).join(name)).ok()?;
        let mut c = Conn { sock, seq: 0, free: vec![], next: 2 };
        c.send(CORE, 1, W::default().strukt(|w| {
            w.int(3);
        }))?;
        c.send(CLIENT, 2, W::default().strukt(|w| {
            w.strukt(|w| {
                w.int(1).str("application.name").str("dotshell");
            });
        }))?;
        let reg = c.id();
        c.send(CORE, 5, W::default().strukt(|w| {
            w.int(3).int(reg as i32);
        }))?;
        Some(c)
    }

    fn id(&mut self) -> u32 {
        self.free.pop().unwrap_or_else(|| {
            self.next += 1;
            self.next - 1
        })
    }

    fn send(&mut self, id: u32, op: u32, body: &W) -> Option<()> {
        let b = &body.0;
        let mut m = Vec::with_capacity(16 + b.len());
        for v in [id, op << 24 | b.len() as u32, self.seq, 0] {
            m.extend_from_slice(&v.to_ne_bytes());
        }
        m.extend_from_slice(b);
        self.seq += 1;
        self.sock.write_all(&m).ok()
    }

    /// The next message: (object id, opcode, its pod).
    fn recv(&mut self) -> Option<(u32, u32, Pod)> {
        let mut h = [0u8; 16];
        self.sock.read_exact(&mut h).ok()?;
        let id = u32_at(&h, 0)?;
        let word = u32_at(&h, 4)?;
        let mut body = vec![0u8; (word & 0xff_ffff) as usize];
        self.sock.read_exact(&mut body).ok()?;
        // A footer may follow the pod; only the pod matters here.
        Some((id, word >> 24, parse(&body).map_or(Pod::None, |p| p.0)))
    }
}

/// Follows the graph until the connection drops, sending each new picture.
fn follow(send: &impl Fn(Capture)) {
    let Some(mut c) = Conn::open() else { return };
    // The registry is the first id handed out.
    let registry = 2;
    let mut g = Graph::default();
    let mut last: Option<Capture> = None;
    while let Some((id, op, pod)) = c.recv() {
        let f = pod.fields();
        match (id, op) {
            // Ping: answer, or the server gives up on us.
            (CORE, 2) => {
                let (pid, pseq) = (f.first().and_then(Pod::int).unwrap_or(0), f.get(1).and_then(Pod::int).unwrap_or(0));
                if c.send(CORE, 3, W::default().strukt(|w| {
                    w.int(pid as i32).int(pseq as i32);
                })).is_none() {
                    return;
                }
            }
            // An id we gave out is free again.
            (CORE, 4) => {
                if let Some(pid) = f.first().and_then(Pod::int) {
                    g.proxies.remove(&(pid as u32));
                    c.free.push(pid as u32);
                }
            }
            // Registry: a global appeared.
            (r, 0) if r == registry => {
                let gid = f.first().and_then(Pod::int).unwrap_or(-1) as u32;
                let ty = f.get(2).and_then(Pod::str).unwrap_or("");
                let props = f.get(4).map(dict).unwrap_or_default();
                if ty == NODE {
                    let n = Node::from(&props);
                    if n.watched() {
                        let pid = c.id();
                        if c.send(registry, 1, W::default().strukt(|w| {
                            w.int(gid as i32).str(NODE).int(3).int(pid as i32);
                        })).is_none() {
                            return;
                        }
                        g.proxies.insert(pid, gid);
                    }
                    g.nodes.insert(gid, n);
                } else if ty == LINK {
                    let num = |k: &str| props.get(k).and_then(|v| v.parse::<u32>().ok());
                    if let (Some(o), Some(i)) = (num("link.output.node"), num("link.input.node")) {
                        g.links.insert(gid, (o, i));
                    }
                }
            }
            // Registry: a global went.
            (r, 1) if r == registry => {
                if let Some(gid) = f.first().and_then(Pod::int) {
                    g.nodes.remove(&(gid as u32));
                    g.links.remove(&(gid as u32));
                }
            }
            // A bound node's info: its state, and its full properties.
            (pid, 0) if g.proxies.contains_key(&pid) => {
                let gid = g.proxies[&pid];
                if let Some(n) = g.nodes.get_mut(&gid) {
                    if let Some(s) = f.get(6).and_then(Pod::int) {
                        n.state = s;
                    }
                    if let Some(p) = f.get(8) {
                        let props = dict(p);
                        if !props.is_empty() {
                            let fresh = Node::from(&props);
                            n.device |= fresh.device;
                            if n.app.is_empty() {
                                n.app = fresh.app;
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        let now = g.capture();
        if last.as_ref() != Some(&now) {
            send(now.clone());
            last = Some(now);
        }
    }
}

/// Starts the thread; `send` hears every change (an empty picture first).
pub fn start(send: impl Fn(Capture) + Send + 'static) {
    std::thread::spawn(move || {
        let mut wait = 2;
        loop {
            let t = std::time::Instant::now();
            follow(&send);
            // Gone: nothing is captured that we can see. Retry, slower each
            // time it fails straight away (PipeWire restarting, or absent).
            send(Capture::default());
            wait = if t.elapsed().as_secs() > 60 { 2 } else { (wait * 2).min(120) };
            std::thread::sleep(std::time::Duration::from_secs(wait));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(class: &str, app: &str, device: bool, state: i64) -> Node {
        Node { class: class.into(), app: app.into(), name: String::new(), device, state }
    }

    /// Running sources sort by kind and name whoever is linked to them.
    #[test]
    fn sorts_captures() {
        let mut g = Graph::default();
        g.nodes.insert(10, node("Audio/Source", "", true, RUNNING));
        g.nodes.insert(11, node("Video/Source", "", true, RUNNING));
        g.nodes.insert(12, node("Video/Source", "xdg-desktop-portal-hyprland", false, RUNNING));
        g.nodes.insert(13, node("Video/Source", "", true, 1));
        g.nodes.insert(20, node("Stream/Input/Audio", "Firefox", false, RUNNING));
        g.nodes.insert(21, node("Stream/Input/Video", "Helium", false, RUNNING));
        g.nodes.insert(22, node("Stream/Input/Video", "OBS", false, RUNNING));
        g.links.insert(30, (10, 20));
        g.links.insert(31, (11, 21));
        g.links.insert(32, (12, 22));
        g.links.insert(33, (13, 22));
        let c = g.capture();
        assert_eq!(c.mic, vec!["Firefox"]);
        assert_eq!(c.camera, vec!["Helium"]);
        assert_eq!(c.screen, vec!["OBS"]);
        // A screen cast nobody is linked to yet shows nothing.
        g.links.remove(&32);
        assert!(g.capture().screen.is_empty());
    }

    #[test]
    fn pods_round_trip() {
        let mut w = W::default();
        w.strukt(|w| {
            w.int(7).str("media.class").strukt(|w| {
                w.int(1).str("a").str("b");
            });
        });
        let (p, n) = parse(&w.0).unwrap();
        assert_eq!(n, w.0.len());
        let f = p.fields();
        assert_eq!(f[0].int(), Some(7));
        assert_eq!(f[1].str(), Some("media.class"));
        assert_eq!(dict(&f[2]).get("a").map(String::as_str), Some("b"));
    }
}
