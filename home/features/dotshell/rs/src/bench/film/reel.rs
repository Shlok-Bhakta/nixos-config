// What there is in a film's file: when its pictures are, and which of them
// can be read without another.
//
// A recorder writes a picture when something changes, and says when in whole
// milliseconds. So a picture has the sixtieth nearest to that, as ffmpeg's
// own `fps` counts, and is there until the next one's.
use super::pieces::RATE;
use crate::take::child;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Reel {
    pub path: PathBuf,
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
    pub sound: bool,
}

impl Reel {
    pub fn read(path: &Path) -> Option<Reel> {
        let out = child::tool("ffprobe")
            .args(["-v", "error", "-show_entries", "stream=index,codec_type,width,height,color_space:packet=stream_index,pts_time,flags:format=start_time,duration", "-of", "compact"])
            .arg(path)
            .stderr(std::process::Stdio::null())
            .output()
            .ok()?;
        Reel::parse(path, &String::from_utf8_lossy(&out.stdout))
    }

    fn parse(path: &Path, said: &str) -> Option<Reel> {
        let get = |l: &str, k: &str| l.split('|').find_map(|f| f.strip_prefix(k)?.strip_prefix('=').map(String::from));
        let stream = said.lines().find(|l| l.starts_with("stream|") && get(l, "codec_type").as_deref() == Some("video"))?;
        let index = get(stream, "index")?;
        let size = (get(stream, "width")?.parse().ok()?, get(stream, "height")?.parse().ok()?);
        let mut all: Vec<(f64, bool)> = said
            .lines()
            .filter(|l| l.starts_with("packet|") && get(l, "stream_index").as_ref() == Some(&index))
            .filter_map(|l| Some((get(l, "pts_time")?.parse().ok()?, get(l, "flags").is_some_and(|f| f.starts_with('K')))))
            .collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        let first = all.first()?.0;
        let slot = |t: f64| ((t - first) * RATE as f64).round() as u32;
        let slots: Vec<u32> = all.iter().map(|p| slot(p.0)).collect();
        // (It lasts from the first of anything on, which may be its sound.)
        let film = |k: &str| said.lines().find(|l| l.starts_with("format|")).and_then(|l| get(l, k)?.parse::<f64>().ok());
        let ends = film("start_time").unwrap_or(first) + film("duration").unwrap_or(0.0);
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
            sound: said.lines().any(|l| l.starts_with("stream|") && get(l, "codec_type").as_deref() == Some("audio")),
            matrix: match get(stream, "color_space").as_deref() {
                Some("smpte170m" | "bt470bg") => "smpte170m",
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

    /// From where on ffmpeg is to read so that picture `k` is the first it
    /// gives. (A little before: times are rounded on the way.)
    pub fn before(&self, k: u32) -> f64 {
        let t = self.times[k as usize];
        let gap = if k == 0 { 0.0 } else { (t - self.times[k as usize - 1]) / 2.0 };
        (t - gap.min(0.004)).max(0.0)
    }
}

#[cfg(test)]
pub fn parse(said: &str) -> Option<Reel> {
    Reel::parse(Path::new("x.mp4"), said)
}
