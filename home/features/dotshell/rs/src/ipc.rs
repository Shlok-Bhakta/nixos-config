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
    let mut words = words.to_vec();
    // A tool that waits for an answer: in which shell, the shell says.
    if words == ["job", "waiting"] {
        match std::env::var("DOTSHELL_JOB") {
            Ok(shell) => words.push(shell),
            Err(_) => {
                eprintln!("no shell that dotshell knows of (DOTSHELL_JOB is not set)");
                return 1;
            }
        }
    }
    let Ok(mut s) = UnixStream::connect(path()) else {
        eprintln!("dotshell is not running");
        return 1;
    };
    let _ = writeln!(s, "{}", words.join(" "));
    // A bind has another tool for when this one cannot (hyprland.lua): it
    // must hear that, and soon.
    let shot = [["shot"], ["take"], ["pick"], ["mark"]].iter().any(|w| words == *w);
    if shot {
        let _ = s.set_read_timeout(Some(std::time::Duration::from_millis(1500)));
    }
    let mut reply = String::new();
    let _ = BufReader::new(s).read_line(&mut reply);
    let reply = reply.trim_end();
    if shot && reply != "ok" {
        eprintln!("{}", if reply.is_empty() { "dotshell does not answer" } else { reply });
        return 1;
    }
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
pub fn read(stream: &UnixStream) -> Option<String> {
    stream.set_nonblocking(false).ok()?;
    stream.set_read_timeout(Some(std::time::Duration::from_millis(500))).ok()?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).ok()?;
    Some(line.trim_end_matches(['\n', '\r']).to_string())
}

/// `dotshell dialog --title T --body B --accept A --reject R --timeout S`:
/// tether-dialog's arguments and exit codes, asked as a dotshell toast.
/// 0 accepted, 1 rejected, 2 timed out, 3 not answered (nothing to ask with).
pub fn dialog(args: &[String]) -> i32 {
    let mut q = serde_json::json!({ "title": "", "body": "", "accept": "Accept", "reject": "Reject", "timeout": 60 });
    let mut it = args.iter();
    while let Some(k) = it.next() {
        let Some(v) = it.next() else { break };
        match k.as_str() {
            "--title" | "--body" | "--accept" | "--reject" => q[&k[2..]] = serde_json::Value::String(v.clone()),
            "--timeout" => q["timeout"] = serde_json::json!(v.parse::<u64>().unwrap_or(60)),
            _ => {}
        }
    }
    let Ok(mut s) = UnixStream::connect(path()) else { return 3 };
    if writeln!(s, "dialog {q}").is_err() {
        return 3;
    }
    let mut reply = String::new();
    let _ = BufReader::new(s).read_line(&mut reply);
    reply.trim().parse().unwrap_or(3)
}

pub fn reply(mut stream: &UnixStream, text: &str) {
    let _ = writeln!(stream, "{text}");
}
