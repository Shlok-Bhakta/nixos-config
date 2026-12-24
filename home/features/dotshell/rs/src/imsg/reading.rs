// The conversation somebody has in front of them in the Messages app, left where
// the shell finds it: a toast about what is being read is one too many.
use std::path::PathBuf;

fn place() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join("dotshell-reading"))
}

/// The app: this one, or none (it is not in front any more).
pub fn is(chat: Option<&str>) {
    let Some(p) = place().filter(|_| !cfg!(test)) else { return };
    let _ = match chat {
        Some(c) => std::fs::write(p, format!("{} {c}", std::process::id())),
        None => std::fs::remove_file(p),
    };
}

/// The shell: whether it is this one.
pub fn now(chat: &str) -> bool {
    place().and_then(|p| std::fs::read_to_string(p).ok()).is_some_and(|t| says(&t, chat, |pid| std::path::Path::new("/proc").join(pid).exists()))
}

fn says(text: &str, chat: &str, lives: impl Fn(&str) -> bool) -> bool {
    // (An app that was killed has left it behind.)
    text.split_once(' ').is_some_and(|(pid, c)| c == chat && lives(pid))
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_the_open_one_of_an_app_that_lives() {
        assert!(super::says("12 any;-;+1", "any;-;+1", |_| true));
        assert!(!super::says("12 any;-;+1", "any;-;+1", |_| false));
        assert!(!super::says("12 any;-;+1", "any;-;+2", |_| true));
        assert!(!super::says("", "", |_| true));
    }
}
