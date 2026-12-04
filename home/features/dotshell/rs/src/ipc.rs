// `dotshell msg <words>` talks to the running shell over a socket in the
// runtime directory; Hyprland binds use it in place of `qs ipc call`.
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;

pub fn path() -> PathBuf {
    let run = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into());
    let display = std::env::var("WAYLAND_DISPLAY").unwrap_or_else(|_| "wayland-0".into());
    PathBuf::from(run).join(format!("dotshell-{display}.sock"))
}

/// Sends one command and prints the reply. Exit status 1 if nothing listens.
pub fn send(words: &[String]) -> i32 {
    let Ok(mut s) = UnixStream::connect(path()) else {
        eprintln!("dotshell is not running");
        return 1;
    };
    let _ = writeln!(s, "{}", words.join(" "));
    let mut reply = String::new();
    let _ = BufReader::new(s).read_line(&mut reply);
    let reply = reply.trim_end();
    if !reply.is_empty() && reply != "ok" {
        println!("{reply}");
    }
    0
}

pub fn listen() -> Option<UnixListener> {
    let p = path();
    // A socket nobody answers is left over from a crash.
    if UnixStream::connect(&p).is_err() {
        let _ = std::fs::remove_file(&p);
    }
    let l = UnixListener::bind(&p).ok()?;
    l.set_nonblocking(true).ok()?;
    Some(l)
}

/// Reads one command line from a fresh connection.
pub fn read(stream: &UnixStream) -> Option<Vec<String>> {
    stream.set_nonblocking(false).ok()?;
    stream.set_read_timeout(Some(std::time::Duration::from_millis(500))).ok()?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).ok()?;
    Some(line.split_whitespace().map(String::from).collect())
}

pub fn reply(mut stream: &UnixStream, text: &str) {
    let _ = writeln!(stream, "{text}");
}
