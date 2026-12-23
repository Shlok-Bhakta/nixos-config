// What there is in a film's file: when its pictures are, and which of them
// can be read without another.
//
// A recorder writes a picture when something changes, and says when in whole
// milliseconds. So a picture has the sixtieth nearest to that, as ffmpeg's
// own `fps` counts, and is there until the next one's.
//
// Another film than Take's may be anything: turned, with pixels that are not
// square, with colours of another kind or of none it speaks of, and with
// times that begin anywhere.
use super::eyes::Kid;
use super::pieces::RATE;
use crate::take::child;
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Reel {
    pub path: PathBuf,
    /// As it is seen.
    pub size: (u32, u32),
    /// How many sixtieths it is long.
    pub long: u32,
    /// Its pictures in the order they are seen: when, in seconds as the file
    /// has it, in sixtieths from the first, and whether it stands alone.
    pub times: Vec<f64>,
    slots: Vec<u32>,
    pub keys: Vec<u32>,
    /// As ffmpeg names the way its colours are made.
    pub matrix: &'static str,
    /// Its light goes further than a screen's (a phone's, as a rule): how
    /// ffmpeg names the way that is said.
    pub bright: Option<&'static str>,
    pub sound: bool,
    /// Where its file's time begins: ffmpeg counts from there what it is told
    /// to pass over.
    pub start: f64,
    /// It is not as Take makes them, whatever its size: it has to be made so.
    pub other: bool,
    /// Its colours go to the last bit, as a picture's do.
    pub full: bool,
    /// It does not say how its colours are made.
    pub unsaid: bool,
    /// Its times are whole milliseconds: two parts of its sound that go on
    /// where the other ends do not quite.
    pub coarse: bool,
    pub stamp: Option<Stamp>,
}

/// Which file that is, and as of when.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stamp {
    id: (u64, u64),
    size: u64,
    when: (i64, i64),
}

impl Stamp {
    pub fn of(path: &Path) -> Option<Stamp> {
        use std::os::unix::fs::MetadataExt;
        let m = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
        Some(Stamp { id: (m.dev(), m.ino()), size: m.len(), when: (m.mtime(), m.mtime_nsec()) })
    }
}

/// What ffmpeg reads as well, and is none.
const NONE: [&str; 5] = ["image2", "hls", "dash", "concat", "tty"];

/// How a film may be made that says nothing of it: as players take it.
fn guess((w, h): (u32, u32)) -> &'static str {
    if w >= 1280 || h >= 720 { "bt709" } else { "smpte170m" }
}

/// A field of one of ffprobe's lines.
fn get(l: &str, k: &str) -> Option<String> {
    l.split('|').find_map(|f| f.strip_prefix(k)?.strip_prefix('=').map(String::from))
}

impl Reel {
    #[cfg(test)]
    pub fn read(path: &Path) -> Option<Reel> {
        Reel::ask(path, &Kid::default())
    }

    pub fn ask(path: &Path, kid: &Kid) -> Option<Reel> {
        let stamp = Stamp::of(path)?;
        let mut c = child::tool("ffprobe");
        c.args(["-v", "error", "-show_entries", "stream=index,codec_type,width,height,color_space,color_transfer,color_range,sample_aspect_ratio:stream_side_data=rotation:stream_disposition=attached_pic:packet=stream_index,pts_time,duration_time,flags:format=format_name,start_time,duration", "-of", "compact"]);
        c.arg(path).stderr(std::process::Stdio::null());
        let mut said = vec![];
        kid.start(&mut c)?.read_to_end(&mut said).ok()?;
        kid.stop();
        let mut said = String::from_utf8_lossy(&said).into_owned();
        // (An AVI does not say when they are to be seen, only in which order
        // they are read: then all of them have to be looked at.)
        if said.lines().any(|l| l.starts_with("packet|") && l.contains("pts_time=N/A")) {
            let mut c = child::tool("ffprobe");
            c.args(["-v", "error", "-select_streams", "v:0", "-show_entries", "frame=best_effort_timestamp_time,key_frame", "-of", "compact"]).arg(path).stderr(std::process::Stdio::null());
            let mut seen = String::new();
            kid.start(&mut c)?.read_to_string(&mut seen).ok()?;
            kid.stop();
            let index = said.lines().find(|l| l.contains("codec_type=video")).and_then(|l| get(l, "index"))?;
            let rest: String = said.lines().filter(|l| !l.starts_with("packet|")).flat_map(|l| [l, "\n"]).collect();
            // (Nor always then: it is as far from the last as that was.)
            let (mut t, mut gap) = (0.0, 0.0);
            let mut line = |l: &str| {
                let at = get(l, "best_effort_timestamp_time")?.parse().unwrap_or(t + gap);
                (t, gap) = (at, at - t);
                Some(format!("packet|stream_index={index}|pts_time={at}|flags={}\n", if get(l, "key_frame")? == "1" { 'K' } else { '_' }))
            };
            said = seen.lines().filter_map(&mut line).collect::<String>() + &rest;
        }
        let r = Reel::parse(path, &said)?;
        Some(Reel { stamp: Some(stamp), ..r })
    }

    /// Somebody's own, which may be anything. None: it is no film, or none
    /// that can be seen here.
    pub fn others(path: &Path, kid: &Kid) -> Option<Reel> {
        let mut r = Reel::ask(path, kid)?;
        if r.unsaid {
            r.matrix = if r.bright.is_some() { "bt2020" } else { guess(r.size) };
        }
        r.other |= r.unsaid || r.full || r.bright.is_some();
        // (ffprobe reads what no decoder here may know.)
        let mut c = child::tool("ffmpeg");
        c.args(["-nostdin", "-v", "error", "-i"]).arg(path).args(["-map", "0:v:0", "-frames:v", "1", "-vf", "scale=16:16", "-f", "rawvideo", "-pix_fmt", "rgba", "-"]).stderr(std::process::Stdio::null());
        let mut px = vec![];
        kid.start(&mut c)?.read_to_end(&mut px).ok()?;
        kid.stop();
        (px.len() == 16 * 16 * 4).then_some(r)
    }

    /// It is still the file that was read.
    pub fn there(&self) -> bool {
        self.stamp.is_none_or(|s| Stamp::of(&self.path) == Some(s))
    }

    fn parse(path: &Path, said: &str) -> Option<Reel> {
        let format = said.lines().find(|l| l.starts_with("format|")).unwrap_or_default();
        let stream = said.lines().find(|l| l.starts_with("stream|") && get(l, "codec_type").as_deref() == Some("video"))?;
        let index = get(stream, "index")?;
        // (A picture, or a song's; or a list of others.)
        if get(stream, "disposition:attached_pic").as_deref() == Some("1") || get(format, "format_name").is_some_and(|f| f.ends_with("_pipe") || NONE.contains(&f.as_str())) {
            return None;
        }
        let has: (u32, u32) = (get(stream, "width")?.parse().ok()?, get(stream, "height")?.parse().ok()?);
        if has.0 == 0 || has.1 == 0 {
            return None;
        }
        let shape = get(stream, "sample_aspect_ratio").and_then(|s| s.split_once(':').and_then(|(a, b)| Some(a.parse::<f64>().ok()? / b.parse::<f64>().ok()?))).filter(|k| k.is_finite() && *k > 0.0).unwrap_or(1.0);
        let turned = stream.split('|').find_map(|f| f.split_once("rotation=")).and_then(|r| r.1.parse::<f64>().ok()).unwrap_or(0.0);
        let wide = ((has.0 as f64 * shape).round() as u32).max(1);
        // (ffmpeg turns it as it reads.)
        let size = if (turned / 90.0).round() as i64 % 2 != 0 { (has.1, wide) } else { (wide, has.1) };
        let mut all: Vec<(f64, bool)> = said
            .lines()
            .filter(|l| l.starts_with("packet|") && get(l, "stream_index").as_ref() == Some(&index))
            // (Some are only there to be read, not to be seen.)
            .filter(|l| !get(l, "flags").is_some_and(|f| f.contains('D')))
            .filter_map(|l| Some((get(l, "pts_time")?.parse().ok()?, get(l, "flags").is_some_and(|f| f.starts_with('K')))))
            .collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        let first = all.first()?.0;
        let slot = |t: f64| ((t - first) * RATE as f64).round() as u32;
        let slots: Vec<u32> = all.iter().map(|p| slot(p.0)).collect();
        // (It lasts from the first of anything on, which may be its sound.
        // Where nothing is at nothing some count what is before it too: then
        // it is as long as its last picture says.)
        let film = |k: &str| get(format, k).and_then(|d| d.parse::<f64>().ok());
        let start = film("start_time");
        let last = said.lines().filter(|l| l.starts_with("packet|") && get(l, "stream_index").as_ref() == Some(&index)).filter_map(|l| Some(get(l, "pts_time")?.parse::<f64>().ok()? + get(l, "duration_time").and_then(|d| d.parse().ok()).unwrap_or(0.0)));
        let ends = if start.is_some_and(|s| s > 0.0005) { last.fold(first, f64::max) } else { start.unwrap_or(first) + film("duration").unwrap_or(0.0) };
        let start = start.unwrap_or(0.0);
        let mut keys: Vec<u32> = (0..all.len() as u32).filter(|i| all[*i as usize].1).collect();
        if keys.first() != Some(&0) {
            keys.insert(0, 0);
        }
        Some(Reel {
            path: path.into(),
            size,
            long: slot(ends).max(slots[slots.len() - 1] + 1),
            times: all.iter().map(|p| p.0).collect(),
            slots,
            keys,
            start,
            other: has != size,
            full: get(stream, "color_range").as_deref() == Some("pc"),
            unsaid: !matches!(get(stream, "color_space").as_deref(), Some("bt709" | "smpte170m" | "bt470bg" | "bt2020nc" | "bt2020c" | "smpte240m" | "fcc")),
            coarse: get(format, "format_name").is_some_and(|f| ["matroska", "flv", "avi", "asf"].iter().any(|n| f.contains(n))),
            stamp: None,
            bright: ["arib-std-b67", "smpte2084"].into_iter().find(|t| get(stream, "color_transfer").as_deref() == Some(*t)),
            sound: said.lines().any(|l| l.starts_with("stream|") && get(l, "codec_type").as_deref() == Some("audio")),
            matrix: match get(stream, "color_space").as_deref() {
                Some("smpte170m" | "bt470bg") => "smpte170m",
                Some("bt2020nc" | "bt2020c") => "bt2020",
                Some("smpte240m") => "smpte240m",
                Some("fcc") => "fcc",
                _ => "bt709",
            },
        })
    }

    /// Which of its pictures is there at `n`: the last one there, of several.
    pub fn picture(&self, n: u32) -> u32 {
        (self.slots.partition_point(|s| *s <= n).max(1) - 1) as u32
    }

    /// When that one comes.
    pub fn slot(&self, k: u32) -> u32 {
        self.slots[(k as usize).min(self.slots.len() - 1)]
    }

    pub fn count(&self) -> u32 {
        self.slots.len() as u32
    }

    pub fn first(&self) -> f64 {
        self.times[0]
    }

    /// How far into the file ffmpeg is to read so that picture `k` is the first it
    /// gives. (A little before: times are rounded on the way.)
    pub fn before(&self, k: u32) -> f64 {
        let t = self.times[k as usize];
        let gap = if k == 0 { 0.0 } else { (t - self.times[k as usize - 1]) / 2.0 };
        (t - gap.min(0.004) - self.start).max(0.0)
    }
}

#[cfg(test)]
pub fn parse(said: &str) -> Option<Reel> {
    Reel::parse(Path::new("x.mp4"), said)
}
