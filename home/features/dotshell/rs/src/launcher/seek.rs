// What the launcher finds outside the shell, and writes there: files by their
// names and by what is in them (ripgrep), the browser's tabs (Ardia's own
// command line), and a quick note, on today's page or one of its own.
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// A file that fits what is typed: by its name, or for a line of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub path: String,
    /// The line it is on, and what it says.
    pub line: Option<(usize, String)>,
    /// The letters of its name that are what is typed.
    pub lit: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tab {
    pub id: String,
    pub title: String,
    /// What the page calls itself, if the tab was given another name.
    pub page: String,
    pub url: String,
    /// Put to sleep: looking into it would wake it.
    pub asleep: bool,
}

/// What a tab's page says, and the same in small letters (as long, so that a
/// place in the one is that in the other).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    pub text: String,
    pub low: String,
}

impl Page {
    pub fn new(text: String) -> Page {
        let low = text.to_lowercase();
        if low.len() == text.len() { Page { text, low } } else { Page { text: low.clone(), low } }
    }
}

impl Tab {
    /// Whose page it is: "github.com".
    pub fn host(&self) -> &str {
        let rest = self.url.split_once("://").map_or(self.url.as_str(), |u| u.1);
        rest.split(['/', '?', '#']).next().unwrap_or("").trim_start_matches("www.")
    }
}

fn home() -> String {
    std::env::var("HOME").unwrap_or_default()
}

fn quietly(cmd: &str) -> Command {
    let mut c = Command::new(cmd);
    c.stdin(Stdio::null()).stderr(Stdio::null());
    c
}

// ---- files ----------------------------------------------------------------------

const NAMES: usize = 14;
const LINES: usize = 60;
/// What nobody looks for something in.
const NOT_IN: [&str; 6] = ["!*.lock", "!*.svg", "!*.min.js", "!*.map", "!*-lock.json", "!node_modules"];

/// The one asked for last: any before it are given up.
static ASKED: AtomicU64 = AtomicU64::new(0);
static ALL: Mutex<Vec<String>> = Mutex::new(vec![]);
const RECENT: usize = 40;

/// Every file's path under the home folder (nothing hidden, nothing git ignores).
fn list() {
    // (Held meanwhile: who looks for one waits until they are there.)
    let mut kept = ALL.lock().unwrap();
    let Ok(o) = quietly("rg").arg("--files").args(NOT_IN.iter().flat_map(|g| ["-g", g])).arg(home()).output() else { return };
    let mut all: Vec<String> = String::from_utf8_lossy(&o.stdout).lines().map(String::from).collect();
    all.sort_by_key(|p| p.len());
    *kept = all;
}

/// How `path` fits the words typed: 0 its name is that, 1 begins so, 2 has
/// it; 3 its folders have some of them.
fn fits(path: &str, words: &[String]) -> Option<(u8, Vec<usize>)> {
    let name = path.rsplit('/').next()?;
    let (low, all) = (name.to_lowercase(), path.to_lowercase());
    let mut lit = vec![];
    let mut inside = true;
    for w in words {
        match low.find(w.as_str()) {
            Some(at) => {
                let from = low[..at].chars().count();
                lit.extend(from..from + w.chars().count());
            }
            None if all.contains(w.as_str()) => inside = false,
            None => return None,
        }
    }
    let first = words.first()?;
    let kind = if !inside { 3 } else if low == *first || low.rsplit_once('.').is_some_and(|n| n.0 == first) { 0 } else if low.starts_with(first.as_str()) { 1 } else { 2 };
    // (Of a word in the folders only nothing is lit; but there must be one in the name.)
    (!lit.is_empty()).then_some((kind, lit))
}

/// "src/main.rs:12:0text", as ripgrep writes it with --null.
/// (Of a long one, from a little before `q`.)
fn line_of(s: &str, q: &str) -> Option<Hit> {
    let (path, rest) = s.split_once('\0')?;
    let (n, text) = rest.split_once(':')?;
    let text = text.trim();
    let at = text.to_lowercase().find(&q.to_lowercase()).map_or(0, |b| text.char_indices().take_while(|c| c.0 < b).count());
    let from = if at > 40 { at - 24 } else { 0 };
    let mut said: String = text.chars().skip(from).take(200).collect();
    if from > 0 {
        // (From a whole word on.)
        let word = said.find(' ').filter(|i| *i < 20).map_or(0, |i| i + 1);
        said = format!("…{}", &said[word..]);
    }
    if text.starts_with("[Omitted long") {
        said = "Somewhere in a very long line".into();
    }
    Some(Hit { path: path.into(), line: Some((n.parse().ok()?, said)), lit: vec![] })
}

fn changed(path: &str) -> std::time::SystemTime {
    std::fs::metadata(path).and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH)
}

/// What fits `q`, and for nothing typed what was worked on last; None if
/// something else was asked for meanwhile. (`first`: see which there are.)
pub fn files(q: &str, first: bool) -> Option<Vec<Hit>> {
    let mine = ASKED.fetch_add(1, Ordering::SeqCst) + 1;
    let still = || ASKED.load(Ordering::SeqCst) == mine;
    if first {
        list();
    }
    // (Not for every letter of a word on its way.)
    std::thread::sleep(Duration::from_millis(50));
    if !still() {
        return None;
    }
    let words: Vec<String> = q.to_lowercase().split_whitespace().map(String::from).collect();
    if words.is_empty() {
        let mut all: Vec<_> = ALL.lock().unwrap().iter().map(|p| (changed(p), p.clone())).collect();
        all.sort_by(|a, b| b.0.cmp(&a.0));
        return still().then(|| all.into_iter().take(RECENT).map(|(_, path)| Hit { path, line: None, lit: vec![] }).collect());
    }
    let root = home();
    let mut names: Vec<(u8, Hit)> = {
        let all = ALL.lock().unwrap();
        all.iter().filter_map(|p| fits(p.strip_prefix(root.as_str()).unwrap_or(p), &words).map(|(k, lit)| (k, Hit { path: p.clone(), line: None, lit }))).collect()
    };
    // (The shorter path first: as they were.)
    names.sort_by_key(|n| n.0);
    let mut out: Vec<Hit> = names.into_iter().take(NAMES).map(|n| n.1).collect();
    if q.trim().chars().count() < 3 || !still() {
        return still().then_some(out);
    }
    let args = ["-n", "-S", "-F", "--null", "--no-heading", "--with-filename", "--color=never", "--max-count=2", "--max-filesize=1M", "--max-columns=20000"];
    let mut rg = quietly("rg").args(args).args(NOT_IN.iter().flat_map(|g| ["-g", g])).args(["--", q.trim(), root.as_str()]).stdout(Stdio::piped()).spawn().ok()?;
    let mut lines = vec![];
    let pipe = rg.stdout.take();
    let since = Instant::now();
    read(rg, pipe, || since.elapsed() < Duration::from_secs(2) && still(), |l| {
        lines.extend(line_of(l, q.trim()));
        lines.len() < 4 * LINES
    });
    // What was worked on last is what is looked for.
    lines.sort_by_cached_key(|h| (std::cmp::Reverse(changed(&h.path)), h.path.clone(), h.line.as_ref().map(|l| l.0)));
    out.extend(lines.into_iter().take(LINES));
    still().then_some(out)
}

/// Its lines (it says nothing while it finds nothing, so it is ended from
/// beside it), for as long as they are taken and `on`; then it is ended.
fn read(mut child: std::process::Child, pipe: Option<std::process::ChildStdout>, on: impl Fn() -> bool + Sync, mut take: impl FnMut(&str) -> bool) {
    let over = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(|| {
            while !over.load(Ordering::SeqCst) && on() {
                std::thread::sleep(Duration::from_millis(15));
            }
            let _ = child.kill();
        });
        for l in pipe.into_iter().flat_map(|p| BufReader::new(p).split(b'\n').map_while(Result::ok)) {
            if !take(&String::from_utf8_lossy(&l)) || !on() {
                break;
            }
        }
        over.store(true, Ordering::SeqCst);
    });
    let _ = child.wait();
}

/// Nobody looks any more.
pub fn stop() {
    ASKED.fetch_add(1, Ordering::SeqCst);
}

/// Which of the lines `inside` gives is this one.
pub fn nth(line: usize) -> Option<usize> {
    line.checked_sub(line.saturating_sub(5) + 1)
}

/// So many rows of what comes before it, at most, and letters in a row (about).
const BEFORE: usize = 7;
const WIDE: usize = 36;

/// What the preview shows of a text for the line that was found in it: a
/// little of what comes before, the line, and what comes after. (A paragraph is
/// one line in a note: so much of it that what was found is to be seen.)
pub fn excerpt(text: &str, line: usize, col: usize) -> (String, String, String) {
    let text = text.replace("\r\n", "\n");
    let lines: Vec<&str> = text.split('\n').collect();
    let Some(here) = lines.get(line) else { return (text, String::new(), String::new()) };
    let (mut before, mut room) = (vec![], BEFORE);
    for l in lines[..line].iter().rev() {
        let n = l.chars().count();
        let rows = n.div_ceil(WIDE).max(1);
        if rows > room {
            if room > 1 {
                before.push(format!("…{}", l.chars().skip(n - (room - 1) * WIDE).collect::<String>()));
            }
            break;
        }
        room -= rows;
        before.push(l.to_string());
    }
    before.reverse();
    // (Far into it: from a little before what was found.)
    let col = (0..=col.min(here.len())).rev().find(|c| here.is_char_boundary(*c)).unwrap_or(0);
    let upto = here[..col].chars().count();
    let here = if upto > 6 * WIDE { format!("…{}", here.chars().skip(upto - WIDE).take(2000).collect::<String>()) } else { here.chars().take(2000).collect() };
    (before.join("\n"), here, lines[line + 1..].join("\n").chars().take(3000).collect())
}

/// A file from a little before this line, if it is text.
pub fn inside(path: &str, line: usize) -> String {
    let Ok(f) = std::fs::File::open(path) else { return String::new() };
    let from = line.saturating_sub(5);
    let mut out = String::new();
    for (i, l) in BufReader::new(f.take(4 << 20)).split(b'\n').map_while(Result::ok).skip(from).take(60).enumerate() {
        if l.contains(&0) {
            return String::new();
        }
        let l: String = String::from_utf8_lossy(&l).chars().take(if nth(line) == Some(i) { 20_000 } else { 2000 }).collect();
        out += &l.replace('\t', "  ");
        out.push('\n');
    }
    out.trim_end().into()
}

// ---- tabs -----------------------------------------------------------------------

// Ardia asks, in a window of its own, before a program may see its tabs: it
// would be able to read and change the pages too. So it is not asked by itself
// but once that was chosen here (`allow`); and not after it did not answer at
// once (allowed for that time only), or became another version, which it asks
// about anew.

/// So long it may take when it need not ask; and how often in a row it has
/// taken longer.
const QUICK: Duration = Duration::from_millis(1500);
static SLOW: AtomicU32 = AtomicU32::new(0);
/// When it last was, and for how long it is let be then.
static BUSY: Mutex<Option<Instant>> = Mutex::new(None);
const REST: Duration = Duration::from_secs(20);

/// Which Ardia this is.
fn ardia() -> Option<String> {
    let found = std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join("ardia")).find(|p| p.is_file())?;
    Some(found.canonicalize().ok()?.to_string_lossy().into_owned())
}

fn allowed() -> Option<PathBuf> {
    crate::when::state_path("ardia-tabs")
}

/// How it ended (0 done, 1 refused, 2 it is not running), and what it said.
/// None if that took longer than it may.
fn ask(args: &[&str], most: Duration) -> Option<(i32, Vec<u8>)> {
    let mut c = quietly("ardia").args(args).stdout(Stdio::piped()).spawn().ok()?;
    let mut pipe = c.stdout.take()?;
    let read = std::thread::spawn(move || {
        let mut said = vec![];
        let _ = pipe.read_to_end(&mut said);
        said
    });
    let since = Instant::now();
    let done = loop {
        match c.try_wait() {
            Ok(Some(s)) => break s.code().unwrap_or(2),
            Ok(None) if since.elapsed() < most => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = c.kill();
                let _ = c.wait();
                return None;
            }
        }
    };
    Some((done, read.join().ok()?))
}

fn listed(said: &[u8]) -> Vec<Tab> {
    let mut out = vec![];
    if let Ok(v) = serde_json::from_slice::<serde_json::Value>(said) {
        gather(&v, &mut out);
    }
    out
}

/// The browser's tabs; None if they are not for the launcher to see.
pub fn tabs() -> Option<Vec<Tab>> {
    let to = std::fs::read_to_string(allowed()?).ok()?;
    if ardia()? != to {
        return None;
    }
    if BUSY.lock().is_ok_and(|b| b.is_some_and(|t| t.elapsed() < REST)) {
        return Some(vec![]);
    }
    match ask(&["tabs", "--json"], QUICK) {
        Some((1, _)) => {}
        // (Once it may only be busy, as when it has just been started: that
        // says nothing of what is allowed.)
        None if SLOW.fetch_add(1, Ordering::Relaxed) == 0 => {
            if let Ok(mut b) = BUSY.lock() {
                *b = Some(Instant::now());
            }
            return Some(vec![]);
        }
        None => {}
        Some((_, said)) => {
            SLOW.store(0, Ordering::Relaxed);
            return Some(listed(&said));
        }
    }
    let _ = std::fs::remove_file(allowed()?);
    None
}

/// So much of a page is looked through, and of so many tabs.
const LONG: usize = 200_000;
const PAGES: usize = 60;

/// What the pages of these tabs say, for as long as the launcher is up. (Read
/// as an agent would read them: nothing in them changes.)
pub fn pages(tabs: &[String]) -> std::collections::HashMap<String, Page> {
    // (An id is letters, digits and dashes: it goes into the script as it is.)
    let ids: Vec<&String> = tabs.iter().filter(|i| i.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')).take(PAGES).collect();
    if ids.is_empty() {
        return Default::default();
    }
    let script = format!(
        "const want=new Set({ids:?});const out=[];await Promise.all((await listTabs()).filter(t=>want.has(t.appTabId)).map(async t=>{{try{{const p=await attachTab(t.targetId);out.push([t.appTabId,await p.eval('document.body?document.body.innerText.slice(0,{LONG}):\"\"')])}}catch(e){{}}}}));return JSON.stringify(out)"
    );
    ask(&["browse", "script", "--json", &script], 2 * QUICK).map(|a| read_out(&a.1)).unwrap_or_default()
}

fn read_out(said: &[u8]) -> std::collections::HashMap<String, Page> {
    let v: serde_json::Value = serde_json::from_slice(said).unwrap_or_default();
    let list: Vec<(String, String)> = v["data"]["value"].as_str().and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default();
    list.into_iter().map(|(id, text)| (id, Page::new(text))).collect()
}

/// Has Ardia ask whether they are, and says how that went.
pub fn allow() -> &'static str {
    super::view::to_window(&["ardia"]);
    let yes = |most| ask(&["tabs", "--json"], most).is_some_and(|a| a.0 == 0);
    if !yes(Duration::from_secs(65)) {
        return "Ardia keeps its tabs to itself";
    }
    // (Allowed for this once, it asks again right away.)
    if !yes(QUICK) {
        return "Ardia allowed it only once: it takes “Always Allow”";
    }
    SLOW.store(0, Ordering::Relaxed);
    if let Ok(mut b) = BUSY.lock() {
        *b = None;
    }
    match allowed().zip(ardia()).and_then(|(at, which)| std::fs::write(at, which).ok()) {
        Some(()) => "Ardia’s tabs are in the launcher now",
        None => "That could not be kept",
    }
}

/// They lie in groups, in sections, in profiles, in windows: whatever is a
/// tab in there.
fn gather(v: &serde_json::Value, out: &mut Vec<Tab>) {
    match v {
        serde_json::Value::Array(list) => list.iter().for_each(|v| gather(v, out)),
        serde_json::Value::Object(o) => {
            let s = |k: &str| o.get(k).and_then(|v| v.as_str());
            if let (Some(id), Some(url)) = (s("id").filter(|i| i.starts_with("tab-")), s("url")) {
                let title = ["customTitle", "title"].iter().filter_map(|k| s(k)).find(|t| !t.is_empty()).unwrap_or(url);
                // (An empty one is nothing to go to.)
                if !title.is_empty() && !out.iter().any(|t: &Tab| t.id == id) {
                    let page = s("title").filter(|t| !t.is_empty()).unwrap_or(title);
                    let asleep = o.get("asleep").and_then(|a| a.as_bool()).unwrap_or(false);
                    out.push(Tab { id: id.into(), title: title.into(), page: page.into(), url: url.into(), asleep });
                }
                return;
            }
            o.values().for_each(|v| gather(v, out));
        }
        _ => {}
    }
}

/// Shows that tab, and the window it is in.
pub fn show(tab: &Tab) {
    let done = ask(&["tabs", "activate", &tab.id], Duration::from_millis(1500));
    // (Its window soon goes by its title.)
    for _ in 0..if done.is_some_and(|a| a.0 == 0) && !tab.title.is_empty() { 10 } else { 0 } {
        if super::view::to_page(&tab.title) || super::view::to_page(&tab.page) {
            return;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    super::view::to_window(&["ardia"]);
}

// ---- a quick note ---------------------------------------------------------------

/// Today's page by the vault's own settings: its folder, and the day as
/// moment.js writes it (only what such a name is made of).
/// None if that has something in it which is not known here.
fn page(settings: &serde_json::Value, t: i64) -> Option<String> {
    let set = |k: &str| settings[k].as_str().map(str::trim).filter(|s| !s.is_empty());
    let day = crate::when::local(t);
    let format = set("format").unwrap_or("YYYY-MM-DD");
    let (months, days) = (crate::blind::sky::MONTHS, ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"]);
    let month = months[day.month as usize];
    let month = month[..1].to_string() + &month[1..].to_lowercase();
    let week = days[day.wday as usize];
    let tokens = [
        ("YYYY", day.year.to_string()),
        ("YY", format!("{:02}", day.year % 100)),
        ("MMMM", month.clone()),
        ("MMM", month[..3].into()),
        ("MM", format!("{:02}", day.month + 1)),
        ("M", (day.month + 1).to_string()),
        ("dddd", week.into()),
        ("ddd", week[..3].into()),
        ("DD", format!("{:02}", day.day)),
        ("Do", format!("{}{}", day.day, match day.day { 1 | 21 | 31 => "st", 2 | 22 => "nd", 3 | 23 => "rd", _ => "th" })),
        ("D", day.day.to_string()),
    ];
    let (mut out, mut rest) = (String::new(), format);
    while let Some(c) = rest.chars().next() {
        if let Some((said, after)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
            (out, rest) = (out + said, after);
        } else if let Some((k, v)) = tokens.iter().find(|t| rest.starts_with(t.0)) {
            (out, rest) = (out + v, &rest[k.len()..]);
        } else if c.is_ascii_alphabetic() {
            return None;
        } else {
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    Some(match set("folder") {
        Some(f) => format!("{}/{out}.md", f.trim_matches('/')),
        None => format!("{out}.md"),
    })
}

/// What a note of this name is called as a file.
fn filename(title: &str) -> String {
    let s: String = title.chars().map(|c| if "/\\:*?\"<>|#^[]".contains(c) || c.is_control() { ' ' } else { c }).collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ").trim_matches('.').chars().take(100).collect()
}

/// Puts a line at the end of today's page; where that is.
pub fn jot(vault: &Path, text: &str, t: i64) -> std::io::Result<PathBuf> {
    let settings = std::fs::read(vault.join(".obsidian/daily-notes.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let file = vault.join(page(&settings, t).ok_or(std::io::ErrorKind::Unsupported)?);
    if let Some(d) = file.parent() {
        std::fs::create_dir_all(d)?;
    }
    let mut f = std::fs::OpenOptions::new().read(true).append(true).create(true).open(&file)?;
    let mut was = vec![];
    f.read_to_end(&mut was)?;
    let gap = if was.is_empty() || was.ends_with(b"\n") { "" } else { "\n" };
    f.write_all(format!("{gap}- {}\n", text.trim()).as_bytes())?;
    Ok(file)
}

/// A note by this name: the one there is, or a new one.
pub fn write(vault: &Path, title: &str) -> std::io::Result<(PathBuf, bool)> {
    let name = filename(title);
    if name.is_empty() {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    let file = vault.join(format!("{name}.md"));
    match std::fs::OpenOptions::new().write(true).create_new(true).open(&file) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => Err(e),
        made => Ok((file, made.is_ok())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn what_was_found_is_always_among_what_is_shown() {
        assert_eq!(excerpt("a\r\nb\r\nc\r\n", 1, 0), ("a".into(), "b".into(), "c\n".into()));
        assert_eq!(excerpt("a\nb", 9, 0).0, "a\nb");
        // Paragraphs before it: a few rows of them, the nearest.
        let long = "word ".repeat(200) + "near";
        let (before, here, _) = excerpt(&format!("{long}\n\nhit"), 2, 0);
        assert!(before.starts_with('…') && before.ends_with("near\n") && before.chars().count() <= BEFORE * WIDE && here == "hit", "{before}");
        assert_eq!(excerpt(&format!("{long}\n{}\nhit", "é\n".repeat(6)), 8, 0).0, "é\né\né\né\né\né\n");
        // Far into its own line, with letters of more than a byte.
        let line = "é ".repeat(900) + "needle" + &" ü".repeat(900);
        for off in 0..3 {
            let here = excerpt(&line, 0, line.find("needle").unwrap() - off).1;
            assert!(here.starts_with('…') && here.find("needle").unwrap() < 80, "{here}");
        }
    }

    #[test]
    fn the_line_found_is_known_in_what_is_shown() {
        // (rg counts from one; a file found by its name has none.)
        assert_eq!([0, 1, 4, 5, 6, 41].map(nth), [None, Some(0), Some(3), Some(4), Some(4), Some(4)]);
        let f = std::env::temp_dir().join(format!("dotshell-nth-{}", std::process::id()));
        std::fs::write(&f, (1..=80).map(|n| format!("line {n}\n")).collect::<String>()).unwrap();
        for n in [1, 4, 5, 6, 41, 80] {
            assert_eq!(inside(&f.to_string_lossy(), n).split('\n').nth(nth(n).unwrap()), Some(&*format!("line {n}")));
        }
        std::fs::remove_file(&f).unwrap();
    }

    #[test]
    fn a_file_is_found_by_its_name_and_folder() {
        assert_eq!(fits("/dev/shell/main.rs", &words("main")), Some((0, vec![0, 1, 2, 3])));
        assert_eq!(fits("/dev/shell/main.rs", &words("ma")).unwrap().0, 1);
        assert_eq!(fits("/dev/shell/main.rs", &words("shell main")).unwrap().0, 3);
        assert_eq!(fits("/dev/shell/main.rs", &words("shell")), None, "a folder's name alone finds none of what is in it");
        assert_eq!(fits("/dev/shell/main.rs", &words("main py")), None);
    }

    #[test]
    fn one_that_finds_nothing_is_ended_too() {
        let mut long = Command::new("sleep").arg("20").stdout(Stdio::piped()).spawn().unwrap();
        let pipe = long.stdout.take();
        let (since, mut said) = (Instant::now(), 0);
        read(long, pipe, || since.elapsed() < Duration::from_millis(200), |_| {
            said += 1;
            true
        });
        assert!(since.elapsed() < Duration::from_secs(2) && said == 0);
        let mut quick = Command::new("printf").arg("a\nb\nc\n").stdout(Stdio::piped()).spawn().unwrap();
        let pipe = quick.stdout.take();
        read(quick, pipe, || true, |_| {
            said += 1;
            said < 2
        });
        assert_eq!(said, 2);
    }

    #[test]
    fn what_ripgrep_says_is_read() {
        let h = line_of("/a b/c.rs\x0012:    let x: u8 = 1;", "u8").unwrap();
        assert_eq!((h.path.as_str(), h.line), ("/a b/c.rs", Some((12, "let x: u8 = 1;".into()))));
        assert_eq!(line_of("nothing", "x"), None);
        let far = line_of(&format!("/n.md\x003:{}the Zebra was there", "é word ".repeat(300)), "zebra").unwrap().line.unwrap().1;
        assert_eq!(far, "…word é word é word the Zebra was there");
    }

    #[test]
    fn tabs_are_found_wherever_they_lie() {
        let v = serde_json::json!({"windows": [{"id": "w-1", "title": "A window", "url": "x", "pinned": [{"id": "tab-1", "title": "Mail", "url": "https://www.mail.example/inbox"}],
            "tabs": [{"id": "g-1", "name": "Work", "tabs": [{"id": "tab-2", "title": "", "url": "https://a.example/b?c"}, {"id": "tab-3", "title": "", "url": ""}, {"id": "tab-4", "title": "Long and dull", "customTitle": "Short", "url": "https://b.example/"}]}, {"id": "tab-1", "title": "Mail", "url": "https://www.mail.example/inbox"}]}]});
        let mut t = vec![];
        gather(&v, &mut t);
        t.sort_by(|a, b| a.id.cmp(&b.id));
        assert_eq!(t.iter().map(|t| (t.id.as_str(), t.title.as_str(), t.host())).collect::<Vec<_>>(), [("tab-1", "Mail", "mail.example"), ("tab-2", "https://a.example/b?c", "a.example"), ("tab-4", "Short", "b.example")]);
    }

    #[test]
    fn todays_page_is_where_obsidian_has_it() {
        let t = crate::when::make(2026, 11, 4, 16);
        let p = |v| page(&v, t).unwrap_or_default();
        assert_eq!(p(serde_json::Value::Null), "2026-12-04.md");
        assert_eq!(p(serde_json::json!({"folder": "Journal/", "format": "YYYY/MM MMMM/ddd D"})), "Journal/2026/12 December/Fri 4.md");
        assert_eq!(p(serde_json::json!({"folder": "", "format": "[Day] DD.MM.YY dddd"})), "Day 04.12.26 Friday.md");
        assert_eq!(p(serde_json::json!({"format": "MMMM Do, YYYY"})), "December 4th, 2026.md");
        assert_eq!(page(&serde_json::json!({"format": "gggg-[W]ww"}), t), None, "no page of another name is begun");
    }

    #[test]
    fn a_note_is_added_to_and_never_written_over() {
        let dir = std::env::temp_dir().join(format!("dotshell-jot-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let t = crate::when::make(2026, 11, 4, 16);
        let f = jot(&dir, " buy oats ", t).unwrap();
        std::fs::write(&f, "# Today\nno end").unwrap();
        jot(&dir, "and rice", t).unwrap();
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "# Today\nno end\n- and rice\n");
        let (n, new) = write(&dir, "What: a/b?").unwrap();
        assert!(new);
        assert_eq!(n.file_name().unwrap(), "What a b.md");
        std::fs::write(&n, "kept").unwrap();
        assert_eq!(write(&dir, "What a b").unwrap(), (n.clone(), false));
        assert_eq!(std::fs::read_to_string(&n).unwrap(), "kept");
        assert!(write(&dir, "///").is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
