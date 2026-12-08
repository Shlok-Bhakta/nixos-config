// The login keyring, unlocked with the password the lock screen just
// checked. Without libpam the lock never runs pam_gnome_keyring, so it does
// what that module's auth step does for a daemon that's already running: one
// UNLOCK request on gnome-keyring-daemon's control socket
// ($XDG_RUNTIME_DIR/keyring/control), the protocol of gnome-keyring's
// pam/gkr-pam-client.c. A fingerprint can't do this: only the password
// decrypts the keyring.
use std::io::{Read, Write};
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::os::unix::io::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

// daemon/control/gkd-control-codes.h
const OP_UNLOCK: u32 = 1;
const RESULT_OK: u32 = 0;
const RESULT_DENIED: u32 = 1;

#[derive(Debug, PartialEq)]
pub enum Unlock {
    Ok,
    /// The keyring's password isn't the login password.
    Denied,
    /// No daemon to talk to.
    NoDaemon,
    Failed,
}

fn control() -> Option<PathBuf> {
    let dir = std::env::var_os("GNOME_KEYRING_CONTROL")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()).map(|d| PathBuf::from(d).join("keyring")))?;
    Some(dir.join("control"))
}

/// The daemon at the other end runs as this user (as gkr-pam-client checks).
fn peer_is_me(s: &UnixStream) -> bool {
    unsafe {
        let mut cr: libc::ucred = std::mem::zeroed();
        let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        libc::getsockopt(s.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, &mut cr as *mut _ as *mut libc::c_void, &mut len) == 0
            && len as usize == std::mem::size_of::<libc::ucred>()
            && cr.uid == libc::getuid()
    }
}

/// Unlocks the login keyring with `secret`. Blocks for as long as the daemon
/// takes (a couple of seconds at most); run it off the main thread.
pub fn unlock(secret: &[u8]) -> Unlock {
    // The daemon reads a C string: nothing after a NUL would count.
    if secret.is_empty() || secret.contains(&0) {
        return Unlock::Failed;
    }
    let Some(path) = control() else { return Unlock::NoDaemon };
    // A plain socket of our own, not a link or someone else's.
    match std::fs::symlink_metadata(&path) {
        Ok(m) if m.file_type().is_socket() && m.uid() == unsafe { libc::getuid() } => {}
        Ok(_) => return Unlock::Failed,
        Err(_) => return Unlock::NoDaemon,
    }
    let Ok(mut s) = UnixStream::connect(&path) else { return Unlock::NoDaemon };
    let wait = Some(Duration::from_secs(3));
    if s.set_read_timeout(wait).is_err() || s.set_write_timeout(wait).is_err() || !peer_is_me(&s) {
        return Unlock::Failed;
    }
    // A credentials byte (the daemon checks our uid against it), then
    // [length, op, string length, string], big endian.
    if s.write_all(&[0]).is_err() {
        return Unlock::Failed;
    }
    let mut packet = Vec::with_capacity(12 + secret.len());
    packet.extend_from_slice(&(12 + secret.len() as u32).to_be_bytes());
    packet.extend_from_slice(&OP_UNLOCK.to_be_bytes());
    packet.extend_from_slice(&(secret.len() as u32).to_be_bytes());
    packet.extend_from_slice(secret);
    let sent = s.write_all(&packet).is_ok();
    super::auth::wipe(&mut packet);
    if !sent {
        return Unlock::Failed;
    }
    // The reply: [length 8, result].
    let mut reply = [0u8; 8];
    if s.read_exact(&mut reply).is_err() || u32::from_be_bytes([reply[0], reply[1], reply[2], reply[3]]) != 8 {
        return Unlock::Failed;
    }
    match u32::from_be_bytes([reply[4], reply[5], reply[6], reply[7]]) {
        RESULT_OK => Unlock::Ok,
        RESULT_DENIED => Unlock::Denied,
        _ => Unlock::Failed,
    }
}
