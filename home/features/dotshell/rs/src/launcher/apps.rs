// Apps.qml and Emblems.js: the installed applications, how to rank them
// against a query, how often each has been launched, and each app's icon
// read into a grid of dots.
use crate::theme::*;
use crate::ui::draw::Rgba;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// One cell of an emblem: the dot's share of the pitch and a palette index,
/// or -1 where the icon is transparent.
pub type Cells = Arc<Vec<(f32, i8)>>;

/// The emblem's grid size in the launcher's rows.
pub const EMBLEM_N: usize = 12;

#[derive(Clone, Debug)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub exec: Vec<String>,
    pub terminal: bool,
    pub path: String,
    /// The icon as dots; None means no readable icon (an identicon is drawn).
    pub cells: Option<Cells>,
}

/// id -> launches ever, and the launch times inside the window.
#[derive(Clone, Debug, Default)]
pub struct Use {
    pub n: u64,
    pub t: Vec<i64>,
}

/// Days of launches kept per app.
pub const WINDOW: usize = 28;

// The first ten are the hues an identicon may take.
pub const PALETTE: [Rgba; 14] = [MAUVE, LAVENDER, PINK, RED, PEACH, YELLOW, GREEN, TEAL, SKY, BLUE, TEXT, OVERLAY1, SURFACE2, ROSEWATER];

/// FNV-1a over UTF-16 units, as Emblems.hash: seeds identicons and demo data.
pub fn hash(s: &str) -> u32 {
    let mut h: u32 = 2166136261;
    for u in s.encode_utf16() {
        h = (h ^ u as u32).wrapping_mul(16777619);
    }
    h
}

pub fn count(hist: &HashMap<String, Use>, id: &str, demo: bool) -> u64 {
    hist.get(id).map_or(0, |h| h.n) + if demo { (hash(id) % 240) as u64 } else { 0 }
}

/// Seconds east of UTC here and now.
fn local_offset(t: i64) -> i64 {
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&(t as _), &mut tm);
        tm.tm_gmtoff as i64
    }
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// Launches per day, oldest first; the last entry is today.
pub fn days(hist: &HashMap<String, Use>, id: &str, demo: bool) -> [u32; WINDOW] {
    let mut out = [0u32; WINDOW];
    let t = now();
    let off = local_offset(t);
    // Midnight tonight, local time.
    let end = t - (t + off).rem_euclid(86400) + 86400;
    if let Some(h) = hist.get(id) {
        for &l in &h.t {
            let ago = (end - l).div_euclid(86400);
            if (0..WINDOW as i64).contains(&ago) {
                out[WINDOW - 1 - ago as usize] += 1;
            }
        }
    }
    if demo && count(hist, id, demo) > 0 {
        for (i, d) in out.iter_mut().enumerate() {
            let r = hash(&format!("{id}{i}"));
            if r % 10 < 7 {
                *d += 1 + (r >> 8) % 6;
            }
        }
    }
    out
}

/// Records a launch and returns the history to save.
pub fn record(hist: &mut HashMap<String, Use>, id: &str) {
    let t = now();
    let h = hist.entry(id.to_string()).or_default();
    h.n += 1;
    h.t.retain(|&x| x > t - WINDOW as i64 * 86400);
    h.t.push(t);
}

pub fn read_history(text: &str) -> HashMap<String, Use> {
    let mut out = HashMap::new();
    if let Ok(serde_json::Value::Object(m)) = serde_json::from_str(text) {
        for (k, v) in m {
            let n = v.get("n").and_then(|n| n.as_f64()).unwrap_or(0.0) as u64;
            let t = v.get("t").and_then(|t| t.as_array()).map(|a| a.iter().filter_map(|x| x.as_f64()).map(|x| x as i64).collect()).unwrap_or_default();
            out.insert(k, Use { n, t });
        }
    }
    out
}

pub fn write_history(hist: &HashMap<String, Use>) -> String {
    let m: serde_json::Map<String, serde_json::Value> = hist.iter().map(|(k, u)| (k.clone(), serde_json::json!({ "n": u.n, "t": u.t }))).collect();
    serde_json::Value::Object(m).to_string()
}

// ---- matching ----------------------------------------------------------------------

/// Where `q` matches `name`, best kind first: 0 prefix, 1 start of a later
/// word, 2 anywhere, 3 letters in order. Returns the kind and the matched
/// character indexes.
pub fn matches(name: &[char], q: &[char]) -> Option<(u8, Vec<usize>)> {
    let run = |at: usize| (at..at + q.len()).collect::<Vec<_>>();
    let find_from = |from: usize| -> Option<usize> { (from..=name.len().saturating_sub(q.len())).find(|&i| i + q.len() <= name.len() && name[i..i + q.len()] == *q) };
    if name.starts_with(q) {
        return Some((0, run(0)));
    }
    let mut at = find_from(0);
    while let Some(a) = at {
        if a > 0 && " -_.".contains(name[a - 1]) {
            return Some((1, run(a)));
        }
        at = find_from(a + 1);
    }
    if let Some(a) = find_from(0) {
        return Some((2, run(a)));
    }
    // Prefer letters that begin at a word ("stu c" is STUdio Code, not
    // viSual sTUdio Code); failing that, the first that fit.
    let walk = |from: usize| -> Option<Vec<usize>> {
        let mut at = vec![];
        for i in from..name.len() {
            if at.len() >= q.len() {
                break;
            }
            if name[i] == q[at.len()] {
                at.push(i);
            }
        }
        (at.len() == q.len()).then_some(at)
    };
    let mut from = 0usize;
    loop {
        if let Some(at) = walk(from) {
            if at[0] == from {
                return Some((3, at));
            }
        }
        match name[from.min(name.len())..].iter().position(|&c| c == ' ') {
            Some(p) => from = from + p + 1,
            None => break,
        }
    }
    walk(0).map(|at| (3, at))
}

/// Up to `limit` of (entry index, lit) best first; an empty query lists the most used.
pub fn search(list: &[Entry], hist: &HashMap<String, Use>, demo: bool, query: &str, limit: usize) -> Vec<(usize, Vec<usize>)> {
    let q: Vec<char> = query.trim().to_lowercase().chars().collect();
    let mut hits = vec![];
    for (i, e) in list.iter().enumerate() {
        let m = if q.is_empty() { Some((0, vec![])) } else { matches(&e.name.to_lowercase().chars().collect::<Vec<_>>(), &q) };
        if let Some((kind, lit)) = m {
            hits.push((kind, count(hist, &e.id, demo), i, lit));
        }
    }
    hits.sort_by(|a, b| {
        a.0.cmp(&b.0).then(b.1.cmp(&a.1)).then_with(|| {
            let (x, y) = (&list[a.2].name, &list[b.2].name);
            x.to_lowercase().cmp(&y.to_lowercase()).then(x.cmp(y))
        })
    });
    hits.truncate(limit);
    hits.into_iter().map(|h| (h.2, h.3)).collect()
}

// ---- launching ---------------------------------------------------------------------

pub fn sh_quote(s: &str) -> String {
    if !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_./=:,+@%".contains(c)) {
        return s.to_string();
    }
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// The Hyprland dispatch that starts `e`: the shell line goes to exec_cmd, so
/// the app is Hyprland's child rather than the shell's.
pub fn launch_dispatch(e: &Entry) -> Option<String> {
    let mut argv = e.exec.clone();
    if e.terminal {
        let term = std::env::var("TERMINAL").ok().filter(|t| !t.is_empty()).unwrap_or_else(|| "ghostty".into());
        argv.splice(0..0, [term, "-e".to_string()]);
    }
    if argv.is_empty() {
        return None;
    }
    let mut line = argv.iter().map(|a| sh_quote(a)).collect::<Vec<_>>().join(" ");
    if !e.path.is_empty() {
        line = format!("cd {} && exec {}", sh_quote(&e.path), line);
    }
    Some(exec(&opened(&line, &e.name)))
}

/// A line typed to be run: if it comes to nothing at once, that is said; and
/// how it ended if it took its time (tip::ended).
pub fn heard(line: &str) -> String {
    let name: String = line.split_whitespace().next().unwrap_or("").chars().take(40).collect();
    let say = |s: &str| format!("dotshell msg say {}", sh_quote(&format!("{name} {s}")));
    let ended = format!("dotshell msg ended $s $SECONDS {}", sh_quote(&name));
    format!("sh -c {}; s=$?; if [ $SECONDS -ge 5 ]; then {ended}; else case $s in 0) ;; 127) {} ;; *) {} ;; esac; fi", sh_quote(line), say("was not found"), say("did not work"))
}

/// A line that opens something: if it ends badly at once, that is said.
pub fn opened(line: &str, name: &str) -> String {
    format!("sh -c {} || [ $SECONDS -ge 5 ] || dotshell msg unopened {}", sh_quote(line), sh_quote(name))
}

/// A shell line as a Hyprland dispatch: Hyprland runs it as its own child.
pub fn exec(line: &str) -> String {
    let lua = line.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', " ");
    format!("hl.dsp.exec_cmd(\"{lua}\")")
}

// ---- desktop entries ---------------------------------------------------------------

fn data_dirs() -> Vec<PathBuf> {
    let home = std::env::var("HOME").unwrap_or_default();
    let mut out = vec![std::env::var("XDG_DATA_HOME").ok().filter(|s| !s.is_empty()).map(PathBuf::from).unwrap_or_else(|| Path::new(&home).join(".local/share"))];
    let dirs = std::env::var("XDG_DATA_DIRS").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    for d in dirs.split(':').filter(|d| !d.is_empty()) {
        let p = PathBuf::from(d);
        if !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

fn unescape(v: &str) -> String {
    let mut out = String::new();
    let mut it = v.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('s') => out.push(' '),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some(o) => out.push(o),
            None => {}
        }
    }
    out
}

/// Splits an Exec value into arguments and expands its field codes.
fn exec_args(exec: &str, name: &str, icon: &str, file: &Path) -> Vec<String> {
    let mut args: Vec<String> = vec![];
    let mut cur = String::new();
    let (mut quoted, mut any) = (false, false);
    let mut it = exec.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            '\\' if quoted => {
                if let Some(n) = it.next() {
                    cur.push(n);
                }
            }
            ' ' | '\t' if !quoted => {
                if any || !cur.is_empty() {
                    args.push(std::mem::take(&mut cur));
                }
                any = false;
            }
            _ => cur.push(c),
        }
    }
    if any || !cur.is_empty() {
        args.push(cur);
    }
    let mut out = vec![];
    for a in args {
        match a.as_str() {
            "%f" | "%F" | "%u" | "%U" | "%d" | "%D" | "%n" | "%N" | "%v" | "%m" => {}
            "%i" => {
                if !icon.is_empty() {
                    out.push("--icon".into());
                    out.push(icon.into());
                }
            }
            _ => {
                let mut s = String::new();
                let mut cs = a.chars();
                while let Some(c) = cs.next() {
                    if c != '%' {
                        s.push(c);
                        continue;
                    }
                    match cs.next() {
                        Some('%') => s.push('%'),
                        Some('c') => s.push_str(name),
                        Some('k') => s.push_str(&file.to_string_lossy()),
                        _ => {}
                    }
                }
                out.push(s);
            }
        }
    }
    out
}

/// Some(entry) to show, Some(None) for an id that is hidden, None if not an app.
fn parse(file: &Path, id: String) -> Option<Option<Entry>> {
    let text = std::fs::read_to_string(file).ok()?;
    let mut in_group = false;
    let mut kv: HashMap<&str, &str> = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_group = line == "[Desktop Entry]";
            continue;
        }
        if !in_group || line.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            kv.entry(k.trim()).or_insert(v.trim());
        }
    }
    if kv.get("Hidden") == Some(&"true") {
        return Some(None);
    }
    if kv.get("Type").copied().unwrap_or("Application") != "Application" {
        return None;
    }
    if kv.get("NoDisplay") == Some(&"true") {
        return Some(None);
    }
    let get = |k: &str| kv.get(k).map(|v| unescape(v)).unwrap_or_default();
    let name = get("Name");
    if name.is_empty() {
        return None;
    }
    let icon = get("Icon");
    let exec = exec_args(&get("Exec"), &name, &icon, file);
    Some(Some(Entry { id, terminal: get("Terminal") == "true", path: get("Path"), exec, icon, name, cells: None }))
}

fn walk(dir: &Path, prefix: &str, out: &mut Vec<(String, PathBuf)>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut list: Vec<_> = rd.flatten().collect();
    list.sort_by_key(|e| e.file_name());
    for e in list {
        let name = e.file_name().to_string_lossy().to_string();
        let p = e.path();
        if p.is_dir() {
            walk(&p, &format!("{prefix}{name}-"), out);
        } else if let Some(stem) = name.strip_suffix(".desktop") {
            out.push((format!("{prefix}{stem}"), p));
        }
    }
}

/// Every app to show, the earlier data directory winning for an id. Icons
/// already read are taken from `known` rather than read again.
pub fn load(known: &mut HashMap<String, Option<Cells>>) -> Vec<Entry> {
    let mut seen: HashMap<String, ()> = HashMap::new();
    let mut out = vec![];
    let mut icons = Icons::new();
    for d in data_dirs() {
        let mut files = vec![];
        walk(&d.join("applications"), "", &mut files);
        for (id, path) in files {
            if seen.contains_key(&id) {
                continue;
            }
            match parse(&path, id.clone()) {
                Some(Some(mut e)) => {
                    seen.insert(id, ());
                    e.cells = known.entry(e.icon.clone()).or_insert_with(|| icons.cells(&e.icon)).clone();
                    out.push(e);
                }
                Some(None) => {
                    seen.insert(id, ());
                }
                None => {}
            }
        }
    }
    out
}

// ---- icons -------------------------------------------------------------------------

/// Icon theme lookup: the theme named by QS_ICON_THEME, what it inherits, then hicolor.
pub struct Icons {
    bases: Vec<PathBuf>,
    chain: Vec<String>,
    dirs: HashMap<String, Vec<PathBuf>>,
}

impl Icons {
    pub fn new() -> Icons {
        let home = std::env::var("HOME").unwrap_or_default();
        let mut bases = vec![Path::new(&home).join(".icons")];
        bases.extend(data_dirs().into_iter().map(|d| d.join("icons")));
        let mut me = Icons { bases, chain: vec![], dirs: HashMap::new() };
        let first = std::env::var("QS_ICON_THEME").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "hicolor".into());
        let mut todo = vec![first];
        while let Some(t) = todo.pop() {
            if me.chain.contains(&t) || me.chain.len() > 12 {
                continue;
            }
            let parents = me.inherits(&t);
            me.chain.push(t);
            todo.extend(parents.into_iter().rev());
        }
        if !me.chain.iter().any(|t| t == "hicolor") {
            me.chain.push("hicolor".into());
        }
        me
    }

    fn inherits(&self, theme: &str) -> Vec<String> {
        for b in &self.bases {
            if let Ok(t) = std::fs::read_to_string(b.join(theme).join("index.theme")) {
                if let Some(l) = t.lines().find(|l| l.trim_start().starts_with("Inherits")) {
                    return l.split_once('=').map(|(_, v)| v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()).unwrap_or_default();
                }
                return vec![];
            }
        }
        vec![]
    }

    /// Every folder of a theme that may hold icons.
    fn theme_dirs(&mut self, theme: &str) -> &Vec<PathBuf> {
        if !self.dirs.contains_key(theme) {
            let mut out = vec![];
            for b in &self.bases {
                let root = b.join(theme);
                let Ok(rd) = std::fs::read_dir(&root) else { continue };
                for e in rd.flatten() {
                    let p = e.path();
                    if !p.is_dir() {
                        continue;
                    }
                    out.push(p.clone());
                    if let Ok(sub) = std::fs::read_dir(&p) {
                        out.extend(sub.flatten().map(|s| s.path()).filter(|s| s.is_dir()));
                    }
                }
            }
            self.dirs.insert(theme.to_string(), out);
        }
        &self.dirs[theme]
    }

    /// The best file for an icon name: a scalable one, else the largest bitmap.
    pub fn find(&mut self, name: &str) -> Option<PathBuf> {
        if name.starts_with('/') {
            return Path::new(name).exists().then(|| PathBuf::from(name));
        }
        for t in self.chain.clone() {
            let mut best: Option<(u32, PathBuf)> = None;
            for d in self.theme_dirs(&t).clone() {
                for ext in ["svg", "png"] {
                    let p = d.join(format!("{name}.{ext}"));
                    if !p.exists() {
                        continue;
                    }
                    let size: u32 = if ext == "svg" {
                        100_000
                    } else {
                        let s = d.to_string_lossy();
                        s.rsplit('/').flat_map(|seg| seg.split('x').next().and_then(|n| n.split('@').next()).and_then(|n| n.parse::<u32>().ok())).next().unwrap_or(1)
                    };
                    if best.as_ref().map_or(true, |b| size > b.0) {
                        best = Some((size, p));
                    }
                }
            }
            if let Some((_, p)) = best {
                return Some(p);
            }
        }
        for ext in ["svg", "png", "xpm"] {
            let p = PathBuf::from(format!("/usr/share/pixmaps/{name}.{ext}"));
            if p.exists() {
                return Some(p);
            }
        }
        None
    }

    /// The icon read into an EMBLEM_N grid, or None if it cannot be read.
    pub fn cells(&mut self, name: &str) -> Option<Cells> {
        if name.is_empty() {
            return None;
        }
        let path = self.find(name)?;
        let (px, w, h) = load_rgba(&path, 128)?;
        let pal: Vec<[f32; 3]> = PALETTE.iter().map(|c| [c.0 as f32, c.1 as f32, c.2 as f32]).collect();
        Some(Arc::new(read(&px, w, h, EMBLEM_N, &pal, 12)))
    }
}

/// Straight RGBA of an image file; SVG is drawn at its own size, at least `min` px.
pub fn load_rgba(path: &Path, min: u32) -> Option<(Vec<u8>, usize, usize)> {
    let data = std::fs::read(path).ok()?;
    let svg = path.extension().map_or(false, |e| e == "svg" || e == "svgz");
    if svg {
        use resvg::{tiny_skia as ts, usvg};
        let tree = usvg::Tree::from_data(&data, &usvg::Options::default()).ok()?;
        let size = tree.size();
        let side = size.width().max(size.height()).max(1.0);
        let scale = (min as f32 / side).max(1.0).min(512.0 / side);
        let (w, h) = ((size.width() * scale).ceil().max(1.0) as u32, (size.height() * scale).ceil().max(1.0) as u32);
        let mut pm = ts::Pixmap::new(w, h)?;
        resvg::render(&tree, ts::Transform::from_scale(scale, scale), &mut pm.as_mut());
        let px = pm.pixels().iter().flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        });
        return Some((px.collect(), w as usize, h as usize));
    }
    let img = image::load_from_memory(&data).ok()?.to_rgba8();
    let (w, h) = (img.width() as usize, img.height() as usize);
    Some((img.into_raw(), w, h))
}

/// Emblems.read: each of the n*n cells averages its share of the image.
pub fn read(px: &[u8], w: usize, h: usize, n: usize, pal: &[[f32; 3]], dark: i8) -> Vec<(f32, i8)> {
    let mut out = Vec::with_capacity(n * n);
    for cy in 0..n {
        for cx in 0..n {
            let x0 = cx * w / n;
            let x1 = (x0 + 1).max((cx + 1) * w / n);
            let y0 = cy * h / n;
            let y1 = (y0 + 1).max((cy + 1) * h / n);
            let (mut r, mut g, mut b, mut a) = (0f64, 0f64, 0f64, 0f64);
            let k = ((x1 - x0) * (y1 - y0)) as f64;
            for y in y0..y1.min(h) {
                for x in x0..x1.min(w) {
                    let i = (y * w + x) * 4;
                    let pa = px[i + 3] as f64;
                    r += px[i] as f64 * pa;
                    g += px[i + 1] as f64 * pa;
                    b += px[i + 2] as f64 * pa;
                    a += pa;
                }
            }
            if a < 0.25 * 255.0 * k {
                out.push((0.0, -1));
                continue;
            }
            r /= a;
            g /= a;
            b /= a;
            a /= 255.0 * k;
            let m = r.max(g).max(b).max(1.0);
            let lum = m / 255.0;
            // Match on hue: lift saturated colours to full brightness first,
            // so a dark orange lands on peach rather than on a grey.
            if (m - r.min(g).min(b)) / m > 0.18 {
                r *= 255.0 / m;
                g *= 255.0 / m;
                b *= 255.0 / m;
            }
            let (mut best, mut bd) = (0usize, f64::INFINITY);
            for (p, c) in pal.iter().enumerate() {
                let d = (c[0] as f64 - r).powi(2) + (c[1] as f64 - g).powi(2) + (c[2] as f64 - b).powi(2);
                if d < bd {
                    bd = d;
                    best = p;
                }
            }
            out.push((((0.34 + 0.5 * lum.max(0.35)) * (0.6 + 0.4 * a)) as f32, if lum < 0.22 { dark } else { best as i8 }));
        }
    }
    out
}

/// No icon: a mirrored 5x5 pattern from the name, each block n / 5 dots.
pub fn identicon(name: &str, n: usize, colours: u32) -> Vec<(f32, i8)> {
    let h = hash(name);
    let c = (h % colours) as i8;
    let b = (n / 5) as i64;
    let off = (n as i64 - 5 * b) / 2;
    let mut out = vec![];
    for y in 0..n as i64 {
        for x in 0..n as i64 {
            let ix = (x - off).div_euclid(b);
            let iy = (y - off).div_euclid(b);
            let on = (0..5).contains(&ix) && (0..5).contains(&iy) && (h >> (8 + iy * 3 + ix.min(4 - ix)) as u32) & 1 == 1;
            out.push(if on { (0.84, c) } else { (0.0, -1) });
        }
    }
    out
}

/// The emblem's main hue: the palette colour (of the first ten) with the most weight.
pub fn tint(cells: &[(f32, i8)]) -> Rgba {
    let mut weight = [0f32; 10];
    for &(f, c) in cells {
        if (0..10).contains(&c) {
            weight[c as usize] += f;
        }
    }
    // JS object keys iterate in ascending order; the first maximum wins.
    let mut top: Option<usize> = None;
    for (i, &w) in weight.iter().enumerate() {
        if w > 0.0 && top.map_or(true, |t| w > weight[t]) {
            top = Some(i);
        }
    }
    top.map_or(OVERLAY1, |t| PALETTE[t])
}

#[cfg(test)]
mod tests {
    use super::*;
    fn m(n: &str, q: &str) -> Option<(u8, Vec<usize>)> {
        matches(&n.chars().collect::<Vec<_>>(), &q.chars().collect::<Vec<_>>())
    }
    #[test]
    fn a_line_that_comes_to_nothing_is_told_of() {
        let dir = std::env::temp_dir().join(format!("dotshell-heard-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("dotshell"), "#!/bin/sh\necho \"$@\"\n").unwrap();
        std::fs::set_permissions(dir.join("dotshell"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let path = format!("{}:{}", dir.display(), std::env::var("PATH").unwrap());
        let said_by = |line: &str, path: &str| String::from_utf8(std::process::Command::new("bash").args(["-c", line]).env("PATH", path).stderr(std::process::Stdio::null()).output().unwrap().stdout).unwrap();
        let said = |line: &str| said_by(&heard(line), &path);
        assert_eq!(said("fierfox 'a b' # what"), "msg say fierfox was not found\n");
        assert_eq!(said("ls /nowhere"), "msg say ls did not work\n");
        assert_eq!(said("true"), "");
        assert_eq!(said("echo \"it's\"; exit 0"), "it's\n");
        assert_eq!(said("echo 'open"), "msg say echo did not work\n");
        // (As if five seconds had gone by.)
        let late = |line: &str| said_by(&format!("SECONDS=7; {}", heard(line)), &path);
        assert_eq!((late("true"), late("exit 3")), ("msg ended 0 7 true\n".into(), "msg ended 3 7 exit\n".into()));
        let said = |line: &str| said_by(&opened(line, "It's here.pdf"), &path);
        assert_eq!((said("cd /nowhere && exec true"), said("exec true")), ("msg unopened It's here.pdf\n".into(), String::new()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ranking() {
        assert_eq!(m("firefox", "fire"), Some((0, vec![0, 1, 2, 3])));
        assert_eq!(m("visual studio code", "stu"), Some((1, vec![7, 8, 9])));
        assert_eq!(m("visual studio code", "sual"), Some((2, vec![2, 3, 4, 5])));
        assert_eq!(m("visual studio code", "stu c").map(|r| r.1[0]), Some(7));
        assert_eq!(m("abc", "xyz"), None);
        assert_eq!(exec_args("foo --bar \"a b\" %U", "n", "", Path::new("/x")), vec!["foo", "--bar", "a b"]);
    }
    #[test]
    fn loads() {
        let list = load(&mut HashMap::new());
        eprintln!("{} apps; {:?}", list.len(), list.iter().take(3).map(|e| (&e.id, &e.name, e.cells.is_some(), launch_dispatch(e))).collect::<Vec<_>>());
    }
}
