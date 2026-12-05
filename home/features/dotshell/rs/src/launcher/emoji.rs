// The emoji list and how the launcher searches it. The recently picked lead
// the grid before any search.
use std::collections::HashMap;

#[allow(dead_code)]
#[path = "emoji_data.rs"]
mod data;
pub use data::LIST;

/// [character, name, extra search words, group]
pub type Emoji = (&'static str, &'static str, &'static str, u8);

/// char -> (picks, last pick in unix seconds).
pub type Uses = HashMap<String, (u64, i64)>;

pub fn read_uses(text: &str) -> Uses {
    let mut out = Uses::new();
    if let Ok(serde_json::Value::Object(m)) = serde_json::from_str(text) {
        for (k, v) in m {
            let n = v.get("n").and_then(|n| n.as_f64()).unwrap_or(0.0) as u64;
            let t = v.get("t").and_then(|t| t.as_f64()).unwrap_or(0.0) as i64;
            out.insert(k, (n, t));
        }
    }
    out
}

pub fn write_uses(u: &Uses) -> String {
    let m: serde_json::Map<String, serde_json::Value> = u.iter().map(|(k, (n, t))| (k.clone(), serde_json::json!({ "n": n, "t": t }))).collect();
    serde_json::Value::Object(m).to_string()
}

pub fn search(uses: &Uses, query: &str) -> Vec<&'static Emoji> {
    let q = query.trim().to_lowercase();
    let words: Vec<&str> = q.split_whitespace().collect();
    if words.is_empty() {
        let mut recent: Vec<(&String, i64)> = uses.iter().map(|(k, v)| (k, v.1)).collect();
        // Newest first; ties keep the order they were stored in.
        recent.sort_by(|a, b| b.1.cmp(&a.1));
        recent.truncate(26);
        let mut out: Vec<&'static Emoji> = recent.iter().filter_map(|(c, _)| LIST.iter().find(|e| e.0 == c.as_str())).collect();
        out.extend(LIST.iter().filter(|e| !recent.iter().any(|(c, _)| c.as_str() == e.0)));
        return out;
    }
    // Every word must match; an exact name wins, a name that starts with the
    // first word beats one that only contains it, and keywords come last.
    let mut hits: Vec<(i32, u64, usize)> = vec![];
    for (i, e) in LIST.iter().enumerate() {
        let mut score = 0;
        for w in &words {
            match e.1.find(w) {
                Some(0) => {}
                Some(at) if e.1.as_bytes()[at - 1] == b' ' => score += 1,
                Some(_) => score += 2,
                None if e.2.contains(w) => score += 3,
                None => {
                    score = -1;
                    break;
                }
            }
        }
        if score >= 0 {
            // The emoji called exactly what was typed comes first: "fire" is 🔥.
            if e.1 == q {
                score = -1;
            }
            hits.push((score, uses.get(e.0).map_or(0, |u| u.0), i));
        }
    }
    hits.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
    hits.into_iter().map(|h| &LIST[h.2]).collect()
}
