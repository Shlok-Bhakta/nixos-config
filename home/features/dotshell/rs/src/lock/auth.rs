// The password check, without libpam: pam_unix's own setuid helper,
// unix_chkpwd, does what pam_unix does for a non-root caller. It takes the
// user and "nullok"/"nonull" as arguments, reads the password from a pipe
// (never a terminal) ended by a NUL, and exits 0 when it is right.
use std::io::Write;
use std::process::{Command, Stdio};

/// pam_unix sends at most PAM_MAX_RESP_SIZE bytes.
pub const MAX: usize = 512;

/// Who is locked in: the helper only checks the caller's own password.
pub fn username() -> String {
    unsafe {
        let mut pw: libc::passwd = std::mem::zeroed();
        let mut out: *mut libc::passwd = std::ptr::null_mut();
        let mut buf = vec![0 as libc::c_char; 4096];
        if libc::getpwuid_r(libc::getuid(), &mut pw, buf.as_mut_ptr(), buf.len(), &mut out) == 0 && !out.is_null() {
            if let Ok(s) = std::ffi::CStr::from_ptr(pw.pw_name).to_str() {
                return s.to_string();
            }
        }
    }
    std::env::var("USER").unwrap_or_default()
}

/// True when `secret` is the user's password. Blocks; run it off the main thread.
pub fn check(secret: &[u8]) -> bool {
    let helper = std::env::var("DOTSHELL_CHKPWD").unwrap_or_else(|_| "/run/wrappers/bin/unix_chkpwd".into());
    let Ok(mut child) = Command::new(helper)
        .args([username().as_str(), "nonull"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    if let Some(mut stdin) = child.stdin.take() {
        let n = secret.len().min(MAX);
        let _ = stdin.write_all(&secret[..n]).and_then(|_| stdin.write_all(&[0]));
        // Dropping the pipe ends the helper's read.
    }
    child.wait().map_or(false, |s| s.success())
}

/// Overwrites a secret before letting it go.
pub fn wipe(v: &mut Vec<u8>) {
    for b in v.iter_mut() {
        unsafe { std::ptr::write_volatile(b, 0) };
    }
    v.clear();
}
