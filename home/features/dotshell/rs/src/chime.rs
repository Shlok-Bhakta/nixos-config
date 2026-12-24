// The sound at the end of a timer: a small bell, made here (so there is no file
// to ship and nothing to load until it rings), written once a session as a WAV
// in memory and played by PipeWire's own player.
use std::path::PathBuf;

const RATE: u32 = 48_000;

/// Strikes of the bell: seconds in, hertz, loudness.
const ONCE: [(f32, f32, f32); 2] = [(0.0, 659.26, 0.8), (0.16, 987.77, 1.0)];

fn strike(out: &mut [f32], at: f32, hz: f32, loud: f32) {
    // A bell's partials are not whole multiples; the high ones die first.
    const PARTIALS: [(f32, f32, f32); 4] = [(1.0, 1.0, 1.1), (2.0, 0.35, 0.7), (3.01, 0.16, 0.35), (5.43, 0.05, 0.15)];
    let from = (at * RATE as f32) as usize;
    for (i, s) in out.iter_mut().skip(from).enumerate() {
        let t = i as f32 / RATE as f32;
        let attack = (t / 0.004).min(1.0);
        for (k, a, life) in PARTIALS {
            *s += loud * a * attack * (-t / (life * 0.45)).exp() * (std::f32::consts::TAU * hz * k * t).sin();
        }
    }
}

/// So many rings, as a WAV.
pub fn wav(rings: usize) -> Vec<u8> {
    let every = 1.5;
    let long = every * rings as f32 + 0.9;
    let mut out = vec![0.0f32; (long * RATE as f32) as usize];
    for r in 0..rings {
        for (at, hz, loud) in ONCE {
            strike(&mut out, r as f32 * every + at, hz, loud);
        }
    }
    let top = out.iter().fold(0.0f32, |m, s| m.max(s.abs())).max(0.001);
    let n = out.len();
    let mut w = Vec::with_capacity(44 + n * 2);
    let data = (n * 2) as u32;
    w.extend(b"RIFF");
    w.extend((36 + data).to_le_bytes());
    w.extend(b"WAVEfmt ");
    w.extend(16u32.to_le_bytes());
    w.extend(1u16.to_le_bytes());
    w.extend(1u16.to_le_bytes());
    w.extend(RATE.to_le_bytes());
    w.extend((RATE * 2).to_le_bytes());
    w.extend(2u16.to_le_bytes());
    w.extend(16u16.to_le_bytes());
    w.extend(b"data");
    w.extend(data.to_le_bytes());
    for (i, s) in out.iter().enumerate() {
        // (Nothing clicks at the end.)
        let fade = ((n - i) as f32 / (RATE as f32 * 0.2)).min(1.0);
        w.extend(((s / top * 0.5 * fade * 32767.0) as i16).to_le_bytes());
    }
    w
}

fn place(rings: usize) -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join(format!("dotshell-chime{rings}.wav")))
}

/// Rings, unless it was told not to. Never in a test: somebody may be asleep.
pub fn ring(rings: usize) {
    if cfg!(test) || !on() {
        return;
    }
    std::thread::spawn(move || {
        let Some(p) = place(rings) else { return };
        if !p.exists() && std::fs::write(&p, wav(rings)).is_err() {
            return;
        }
        let _ = std::process::Command::new("pw-play").args(["--media-role", "Notification"]).arg(&p).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
    });
}

fn off() -> Option<PathBuf> {
    crate::when::state_path("timer-silent")
}

pub fn on() -> bool {
    !off().is_some_and(|p| p.exists())
}

pub fn set(on: bool) {
    if let Some(p) = off() {
        let _ = if on { std::fs::remove_file(p) } else { std::fs::write(p, "") };
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_ring_is_a_real_wav_and_ends_in_silence() {
        let w = super::wav(3);
        assert_eq!((&w[..4], &w[8..16]), (&b"RIFF"[..], &b"WAVEfmt "[..]));
        assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()) as usize, w.len() - 44);
        let s: Vec<i16> = w[44..].chunks(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
        let top = s.iter().map(|s| s.unsigned_abs()).max().unwrap();
        assert!((15000..=16400).contains(&top), "{top}");
        assert!(s[s.len() - 50..].iter().all(|s| s.abs() < 40));
    }
}
