// The words as text again: in lines from top to bottom, with what was
// indented indented and what stood in columns in columns. No letter is
// guessed at; only the curly quotes that the reader has for straight ones
// are made straight.

/// A word, where it stands in the picture: left, top, right, bottom.
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub at: [f32; 4],
    pub text: String,
    /// The line it was read in.
    line: [u32; 3],
}

impl Word {
    /// Whether its middle is in there.
    pub fn within(&self, r: [f32; 4]) -> bool {
        let (x, y) = ((self.at[0] + self.at[2]) / 2.0, (self.at[1] + self.at[3]) / 2.0);
        x >= r[0] && x <= r[2] && y >= r[1] && y <= r[3]
    }

    /// One that is a line of its own.
    pub fn alone(at: [f32; 4], text: String, n: u32) -> Word {
        Word { at, text, line: [n, 0, 0] }
    }

    /// So far to the right in a larger picture, in the block of that number
    /// and on.
    pub fn moved(mut self, x: f32, blocks: u32) -> Word {
        (self.at[0], self.at[2]) = (self.at[0] + x, self.at[2] + x);
        self.line[0] += blocks;
        self
    }
}

/// Less sure than this (of 100) of a sign or two, and it was an icon or an
/// edge; a long word it is unsure of is one with a letter wrong. And if it is
/// this sure of no real word and of few of the others, there are none: it
/// reads something into everything.
const SURE: f32 = 30.0;
const ANY: f32 = 60.0;

/// Tesseract's table, one word a row. The page was `times` as large as the
/// picture, which is `high`, and had `rim` round it.
pub fn words(tsv: &str, times: f32, rim: f32, high: f32) -> Vec<Word> {
    let (mut sure_of, mut a_word) = (0, false);
    // Each line: how many letters, how sure of them, and whether it is at the
    // upper or lower edge.
    let mut lines: Vec<([u32; 3], f32, f32, bool)> = vec![];
    let word = |l: &str| {
        let f: Vec<&str> = l.splitn(12, '\t').collect();
        if f.len() < 12 || f[0] != "5" || f[11].trim().is_empty() {
            return None;
        }
        let (sure, letters) = (f[10].parse::<f32>().ok()?, f[11].chars().filter(|c| c.is_alphanumeric()).count());
        if sure < SURE && letters < 3 {
            return None;
        }
        sure_of += usize::from(sure >= ANY && letters > 0);
        a_word |= sure >= ANY && letters >= 3;
        let n = |i: usize| f[i].parse::<f32>().ok();
        let (x, y) = ((n(6)? - rim) / times, (n(7)? - rim) / times);
        let at = [x, y, x + n(8)? / times, y + n(9)? / times];
        let text = f[11].trim().replace(['\u{201c}', '\u{201d}'], "\"").replace(['\u{2018}', '\u{2019}'], "'");
        let line = [f[2].parse().ok()?, f[3].parse().ok()?, f[4].parse().ok()?];
        let long = text.chars().count() as f32;
        if lines.last().is_none_or(|l| l.0 != line) {
            lines.push((line, 0.0, 0.0, false));
        }
        let l = lines.last_mut()?;
        (l.1, l.2, l.3) = (l.1 + long, l.2 + long * sure, l.3 || at[1] < 1.0 || at[3] > high - 1.0);
        Some(Word { at, text, line })
    };
    let mut words: Vec<Word> = tsv.lines().filter_map(word).collect();
    // One the box went through the middle of is read as something else.
    words.retain(|w| !lines.iter().any(|l| l.0 == w.line && l.3 && l.2 < ANY * l.1));
    if a_word || sure_of > 0 && sure_of * 2 >= words.len() { words } else { vec![] }
}

struct Row {
    top: f32,
    foot: f32,
    words: Vec<Word>,
}

fn middle(mut v: Vec<f32>) -> Option<f32> {
    v.sort_by(f32::total_cmp);
    v.get(v.len() / 2).copied()
}

/// Two windows beside each other, and between which x. A table's columns
/// stand on the same lines, and are none.
pub fn cut(words: &[Word]) -> Option<f32> {
    let high = middle(words.iter().map(|w| w.at[3] - w.at[1]).collect())?.max(1.0);
    let mut by_x: Vec<&Word> = words.iter().collect();
    by_x.sort_by(|a, b| a.at[0].total_cmp(&b.at[0]));
    let mut end = by_x[0].at[2];
    for (i, w) in by_x.iter().enumerate() {
        if w.at[0] - end > 1.5 * high {
            let (left, right) = by_x.split_at(i);
            // Each line there, and the one nearest to it here.
            let (mut lines, mut off, mut seen) = (0, 0, vec![]);
            for r in right.iter().filter(|r| r.text.chars().any(char::is_alphanumeric)) {
                if seen.contains(&r.line) {
                    continue;
                }
                let apart = |l: &&&Word| (l.at[1] - r.at[1]).abs().min((l.at[3] - r.at[3]).abs());
                if let Some(d) = left.iter().filter(|l| l.at[1] < r.at[3] && l.at[3] > r.at[1]).map(|l| apart(&l)).min_by(f32::total_cmp) {
                    seen.push(r.line);
                    lines += 1;
                    off += usize::from(d > 0.3 * high);
                }
            }
            if off >= 3 && off * 4 >= lines {
                return Some((end + w.at[0]) / 2.0);
            }
        }
        end = end.max(w.at[2]);
    }
    None
}

/// In reading order, and as text: one window's after the other's.
pub fn lay(words: Vec<Word>) -> (Vec<Word>, String) {
    if words.is_empty() {
        return (words, String::new());
    }
    let Some(x) = cut(&words) else { return pane(words) };
    let (left, right) = words.into_iter().partition(|w| w.at[0] < x);
    let ((mut all, mut text), (more, rest)) = (pane(left), lay(right));
    all.extend(more);
    text += "\n\n";
    text += &rest;
    (all, text)
}

fn pane(words: Vec<Word>) -> (Vec<Word>, String) {
    // Lines as they were read; those beside each other are one.
    let mut lines: Vec<Row> = vec![];
    let mut last = None;
    for w in words {
        if last != Some(w.line) {
            lines.push(Row { top: w.at[1], foot: w.at[3], words: vec![] });
            last = Some(w.line);
        }
        if let Some(r) = lines.last_mut() {
            (r.top, r.foot) = (r.top.min(w.at[1]), r.foot.max(w.at[3]));
            r.words.push(w);
        }
    }
    lines.sort_by(|a, b| (a.top + a.foot).total_cmp(&(b.top + b.foot)));
    let mut rows: Vec<Row> = vec![];
    for l in lines {
        match rows.last_mut() {
            Some(r) if l.foot.min(r.foot) - l.top.max(r.top) > 0.5 * (l.foot - l.top).min(r.foot - r.top) => {
                (r.top, r.foot) = (r.top.min(l.top), r.foot.max(l.foot));
                r.words.extend(l.words);
            }
            _ => rows.push(l),
        }
    }
    rows.iter_mut().for_each(|r| r.words.sort_by(|a, b| a.at[0].total_cmp(&b.at[0])));
    let long = |w: &Word| w.text.chars().count() as f32;
    // A character's width: from one word's start to the next one's where only
    // a space is between them, or that of the words.
    let rough = middle(rows.iter().flat_map(|r| &r.words).filter(|w| long(w) >= 3.0).map(|w| (w.at[2] - w.at[0]) / long(w)).collect()).unwrap_or(8.0).max(1.0);
    // (A word is a little narrower than its characters are wide; how much
    // wider a longer one is says it exactly.)
    let some: Vec<(f32, f32)> = rows.iter().flat_map(|r| &r.words).take(80).map(|w| (long(w), w.at[2] - w.at[0])).collect();
    let slopes = some.iter().enumerate().flat_map(|(i, a)| some[i..].iter().map(move |b| (b.0 - a.0, b.1 - a.1))).filter(|d| d.0.abs() >= 3.0).map(|d| d.1 / d.0).collect();
    let even = middle(slopes).map_or(rough, |s| s.clamp(rough, rough * 1.25));
    let steps: Vec<f32> = rows.iter().flat_map(|r| r.words.windows(2)).filter(|p| long(&p[0]) >= 3.0 && p[1].at[0] - p[0].at[2] < 1.8 * rough).map(|p| (p[1].at[0] - p[0].at[0]) / (long(&p[0]) + 1.0)).collect();
    let wide = if steps.len() < 3 { even } else { middle(steps).unwrap_or(even) }.max(1.0);
    let left = rows.iter().filter_map(|r| r.words.first()).map(|w| w.at[0]).fold(f32::MAX, f32::min);
    let pitch = middle(rows.windows(2).map(|p| (p[1].top + p[1].foot - p[0].top - p[0].foot) / 2.0).collect()).unwrap_or(0.0).max(1.0);
    let mut out = String::new();
    let mut before: Option<(f32, f32)> = None;
    for r in &rows {
        let mid = (r.top + r.foot) / 2.0;
        if let Some((m, _)) = before {
            // (An empty line, or two where there is a wide gap.)
            let gap = ((mid - m) / pitch - 0.6).round().clamp(0.0, 2.0) as usize;
            out.extend(std::iter::repeat_n('\n', 1 + gap));
        }
        before = Some((mid, r.foot));
        let (mut col, mut end) = (0usize, None::<f32>);
        for w in &r.words {
            let to = ((w.at[0] - left) / wide).round().max(0.0) as usize;
            let gap = match end {
                None => to,
                Some(e) if w.at[0] - e < 1.8 * wide => 1,
                Some(_) => to.saturating_sub(col).max(2),
            };
            out.extend(std::iter::repeat_n(' ', gap));
            out += &w.text;
            col += gap + w.text.chars().count();
            end = Some(w.at[2]);
        }
    }
    (rows.into_iter().flat_map(|r| r.words).collect(), out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A table as Tesseract prints it, for these lines of a monospaced font
    /// 8 wide and 20 high, three times as large and with a rim of 20.
    fn table(lines: &[&str]) -> String {
        let mut s = String::from("level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n1\t1\t0\t0\t0\t0\t0\t0\t900\t900\t-1\t\n");
        for (n, l) in lines.iter().enumerate() {
            let mut at = 0;
            for w in l.split(' ') {
                if !w.is_empty() {
                    s += &format!("5\t1\t1\t1\t{n}\t1\t{}\t{}\t{}\t{}\t91.5\t{w}\n", (at * 8 + 1) * 3 + 20, (n * 20 + 4) * 3 + 20, (w.chars().count() * 8 - 2) * 3, 12 * 3);
                }
                at += w.chars().count() + 1;
            }
        }
        s
    }

    #[test]
    fn code_keeps_its_indentation_and_a_table_its_columns() {
        let code = ["fn main() {", "    let v = vec![1, 2];", "", "    for x in v {", "        println!(\"{x}\");", "    }", "}"];
        let (words, text) = lay(words(&table(&code), 3.0, 20.0, 999.0));
        assert_eq!(text, code.join("\n"));
        assert_eq!(words[0].at, [1.0, 4.0, 15.0, 16.0]);
        assert_eq!(words.len(), 16);
        let ls = ["NAME        SIZE   USED", "disk        931G   62%", "home-old    40G    7%"];
        assert_eq!(lay(super::words(&table(&ls), 3.0, 20.0, 999.0)).1, ls.join("\n"));
    }

    #[test]
    fn nothing_and_unsure_things_are_no_words() {
        assert_eq!(lay(words("level\n", 1.0, 0.0, 999.0)), (vec![], String::new()));
        // (A photo's edges, say.)
        assert_eq!(words("5\t1\t1\t1\t1\t1\t5\t5\t9\t9\t41.0\tWwW\n5\t1\t1\t1\t1\t1\t5\t5\t9\t9\t90.0\t|\n", 1.0, 0.0, 999.0), []);
        let t = "5\t1\t1\t1\t1\t1\t5\t5\t9\t9\t12.0\t~\n5\t1\t1\t1\t1\t2\t25\t5\t9\t9\t80.0\t\u{201c}ok\u{2019}\n";
        assert_eq!(lay(words(t, 1.0, 0.0, 999.0)).1, "\"ok'");
    }

    #[test]
    fn a_line_the_box_went_through_is_left_out_if_it_makes_no_sense() {
        let t = |sure: u32, y: u32| format!("5\t1\t1\t1\t1\t1\t5\t5\t40\t9\t90\twhole\n5\t1\t1\t1\t2\t1\t5\t{}\t9\t6\t{sure}\tTTR\n5\t1\t1\t1\t2\t2\t25\t{y}\t30\t9\t{sure}\tmdvales\n", y + 3);
        let read = |sure, y| lay(words(&t(sure, y), 1.0, 0.0, 50.0)).1.split_whitespace().collect::<Vec<_>>().join(" ");
        assert_eq!(read(45, 41), "whole");
        assert_eq!(read(88, 41), "whole TTR mdvales");
        assert_eq!(read(45, 30), "whole TTR mdvales");
    }

    #[test]
    fn two_windows_are_read_one_after_the_other() {
        let window = |block: u32, x: f32, pitch: f32, lines: &[&str]| -> Vec<Word> {
            lines.iter().enumerate().map(|(n, l)| {
                let y = 40.0 + n as f32 * pitch;
                Word { at: [x, y, x + l.len() as f32 * 8.0, y + 12.0], text: l.to_string(), line: [block, 1, n as u32] }
            }).collect()
        };
        let (a, b) = (["ab", "cdefgh", "ijk", "lmno", "pq", "rst", "uvw", "xyz"], ["one", "two", "three", "four", "five", "six", "seven", "eight"]);
        let both = |pitch| [window(1, 10.0, 22.0, &a), window(2, 400.0, pitch, &b)].concat();
        assert_eq!(lay(both(19.0)).1, format!("{}\n\n{}", a.join("\n"), b.join("\n")));
        // On the same lines they are a table's columns.
        assert_eq!(lay(both(22.0)).1.lines().count(), 8);
    }

    #[test]
    fn blocks_side_by_side_are_one_line() {
        let t = "5\t1\t1\t1\t1\t1\t0\t100\t70\t12\t90\tone\n5\t1\t1\t1\t2\t1\t0\t120\t70\t12\t90\ttwo\n5\t1\t2\t1\t1\t1\t300\t102\t70\t12\t90\tthree\n5\t1\t2\t1\t2\t1\t300\t121\t70\t12\t90\tfour\n";
        let text = lay(words(t, 1.0, 0.0, 999.0)).1;
        assert_eq!(text.lines().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).collect::<Vec<_>>(), ["one three", "two four"]);
    }
}
