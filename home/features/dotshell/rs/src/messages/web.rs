// Addresses in what people write: found, and opened.
use std::ops::Range;

/// Endings that make "name.ending" an address without anything before it.
const ENDS: &[&str] = &[
    "com", "org", "net", "edu", "gov", "io", "dev", "app", "ai", "co", "me", "gg", "tv", "us", "uk", "ca", "de", "fr", "in", "eu", "info", "xyz", "site", "tech", "store", "shop", "blog", "news", "be", "ly", "to", "so", "sh", "gle",
];

/// Where in a text there is one, and what it opens.
pub fn links(s: &str) -> Vec<(Range<usize>, String)> {
    let mut out = vec![];
    let mut at = 0;
    for word in s.split(char::is_whitespace) {
        let start = at;
        at += word.len();
        at += s[at..].chars().next().map_or(0, char::len_utf8);
        // From where it begins: "(https://…", "see:https://…".
        let low = word.to_ascii_lowercase();
        let from = low.find("https://").or_else(|| low.find("http://")).unwrap_or_else(|| word.len() - word.trim_start_matches(['(', '[', '<', '"', '\'', '“', '‘']).len());
        let mut w = &word[from..];
        // What ends a sentence is not of it; nor a bracket that was not opened in it.
        loop {
            let t = w.trim_end_matches(['.', ',', ';', ':', '!', '?', '"', '\'', '”', '’', '>', ']', '…']);
            let t = if t.ends_with(')') && t.matches(')').count() > t.matches('(').count() { &t[..t.len() - 1] } else { t };
            if t.len() == w.len() {
                break;
            }
            w = t;
        }
        let low = w.to_ascii_lowercase();
        let rest = low.strip_prefix("https://").or_else(|| low.strip_prefix("http://"));
        let host = rest.unwrap_or(&low).split(['/', '?', '#']).next().unwrap_or("");
        let host = host.split(':').next().unwrap_or("");
        let labels: Vec<&str> = host.split('.').collect();
        let named = labels.len() > 1 && labels.iter().all(|l| !l.is_empty() && l.chars().all(|c| c.is_alphanumeric() || c == '-'));
        let is = match rest {
            Some(_) => !host.is_empty(),
            None => named && !low.contains('@') && (labels[0] == "www" || ENDS.contains(&labels[labels.len() - 1])),
        };
        if is {
            let a = start + from;
            out.push((a..a + w.len(), if rest.is_some() { w.to_string() } else { format!("https://{w}") }));
        }
    }
    out
}

/// In the browser, which comes forward if it is open.
pub fn open(url: String) {
    std::thread::spawn(move || {
        if !crate::launcher::to_browser() {
            crate::ipc::send(&["opening".into(), "Browser".into()]);
        }
        let _ = std::process::Command::new("xdg-open").arg(url).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_found_and_only_that() {
        let see = |s: &str| links(s).into_iter().map(|(r, u)| (s[r].to_string(), u)).collect::<Vec<_>>();
        let one = |s: &str, shown: &str, opens: &str| assert_eq!(see(s), [(shown.to_string(), opens.to_string())], "{s}");
        one("https://example.org/a/b-c", "https://example.org/a/b-c", "https://example.org/a/b-c");
        one("look (https://en.example.org/wiki/Dot_(shape)).", "https://en.example.org/wiki/Dot_(shape)", "https://en.example.org/wiki/Dot_(shape)");
        one("😀 example.com, ok?", "example.com", "https://example.com");
        one("www.example.museum/x?y=1&z=2!", "www.example.museum/x?y=1&z=2", "https://www.example.museum/x?y=1&z=2");
        one("a\nhttp://localhost:8080\nb", "http://localhost:8080", "http://localhost:8080");
        assert_eq!(see("one.com two.org").len(), 2);
        for no in ["", "ok.then", "3.14", "a..b", "sam@example.com", "e.g.", "https://", "wait...what", "file.rs"] {
            assert!(see(no).is_empty(), "{no}: {:?}", see(no));
        }
    }
}
