//! One instance per user. The first `excalidraw` binds a unix socket in
//! $XDG_RUNTIME_DIR and becomes the GUI; later invocations connect, hand over
//! their request (including stdin bytes) and exit.
//!
//! Wire format, one request per connection:
//!   tag (1 byte: F focus, N new, O open, I image) | len (u64 BE) | payload
//! and the server answers with a single `K` once the request is queued.

use std::io::{self, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

/// The Wayland app id, also used as the Hyprland window class.
pub const APP_ID: &str = "dev.shlok.excalidraw";

/// Biggest request we accept (stdin images); far above any sane screenshot.
const MAX_PAYLOAD: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone)]
pub enum Request {
    Focus,
    New,
    Open(PathBuf),
    Image(Vec<u8>),
}

pub fn socket_path() -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir).join("excalidraw.sock"),
        _ => {
            // SAFETY: getuid has no preconditions.
            let uid = unsafe { getuid() };
            std::env::temp_dir().join(format!("excalidraw-{uid}.sock"))
        }
    }
}

extern "C" {
    fn getuid() -> u32;
}

fn encode(req: &Request) -> Vec<u8> {
    let (tag, payload): (u8, &[u8]) = match req {
        Request::Focus => (b'F', &[]),
        Request::New => (b'N', &[]),
        Request::Open(path) => (b'O', path.as_os_str().as_encoded_bytes()),
        Request::Image(bytes) => (b'I', bytes),
    };
    let mut out = Vec::with_capacity(9 + payload.len());
    out.push(tag);
    out.extend_from_slice(&(payload.len() as u64).to_be_bytes());
    out.extend_from_slice(payload);
    out
}

fn decode(stream: &mut UnixStream) -> io::Result<Request> {
    let mut head = [0u8; 9];
    stream.read_exact(&mut head)?;
    let len = u64::from_be_bytes(head[1..].try_into().unwrap());
    if len > MAX_PAYLOAD {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "request too large",
        ));
    }
    let mut payload = vec![0u8; len as usize];
    stream.read_exact(&mut payload)?;
    Ok(match head[0] {
        b'F' => Request::Focus,
        b'N' => Request::New,
        b'O' => {
            use std::os::unix::ffi::OsStringExt;
            Request::Open(PathBuf::from(std::ffi::OsString::from_vec(payload)))
        }
        b'I' => Request::Image(payload),
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unknown request",
            ))
        }
    })
}

/// Try to hand `req` to a running instance. `Ok(true)` means it was delivered.
pub fn send_to_running(req: &Request) -> io::Result<bool> {
    let path = socket_path();
    let mut stream = match UnixStream::connect(&path) {
        Ok(s) => s,
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) =>
        {
            return Ok(false)
        }
        Err(e) => return Err(e),
    };
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    stream.write_all(&encode(req))?;
    let mut ack = [0u8; 1];
    stream.read_exact(&mut ack)?;
    if ack[0] != b'K' {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "bad reply"));
    }
    focus_existing_window();
    Ok(true)
}

/// Hyprland ignores focus requests from background clients unless
/// misc:focus_on_activate is set, so ask the compositor directly.
/// The config uses the Lua dispatcher syntax.
fn focus_existing_window() {
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_none() {
        return;
    }
    let dispatch = format!("hl.dsp.focus({{ window = \"class:^({APP_ID})$\" }})");
    let _ = Command::new("hyprctl")
        .args(["dispatch", &dispatch])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

/// Become the server. Returns `None` if another instance won the race.
pub fn bind() -> io::Result<Option<UnixListener>> {
    let path = socket_path();
    match UnixListener::bind(&path) {
        Ok(l) => Ok(Some(l)),
        Err(e) if e.kind() == io::ErrorKind::AddrInUse => {
            // Either a live instance (connect works) or a stale file left by a crash.
            match UnixStream::connect(&path) {
                Ok(_) => Ok(None),
                Err(_) => {
                    std::fs::remove_file(&path)?;
                    UnixListener::bind(&path).map(Some)
                }
            }
        }
        Err(e) => Err(e),
    }
}

/// Accept requests forever, handing each to `deliver`.
pub fn serve(listener: UnixListener, deliver: impl Fn(Request) + Send + 'static) {
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            let Ok(mut stream) = conn else { continue };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
            match decode(&mut stream) {
                Ok(req) => {
                    deliver(req);
                    let _ = stream.write_all(b"K");
                }
                Err(e) => eprintln!("excalidraw: bad request on socket: {e}"),
            }
        }
    });
}

pub fn remove_socket() {
    let _ = std::fs::remove_file(socket_path());
}
