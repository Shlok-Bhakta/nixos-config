// What a film sounds like while it plays: ffmpeg makes the sound of the
// pieces, as it will be in the file, and it goes to the default output over
// PulseAudio's protocol, as the shell's own volume does (audio.rs). No other
// program, no other library.
//
// The picture goes by it: the server says how much of it has been heard, and
// the picture that is due is the one of that moment. Where nothing can be
// played the picture goes by the clock.
use super::eyes::Kid;
use super::graph::{Graph, HERTZ};
use crate::take::child;
use futures_lite::future::block_on;
use pulseaudio::{protocol as pa, AsPlaybackSource, Client};
use std::io::Read;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Two channels of two bytes.
const SECOND: u32 = HERTZ * 4;
/// So much of it waits at the server.
const AHEAD: u32 = SECOND / 12;
/// It has to begin within this.
const SOON: Duration = Duration::from_millis(900);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Clock {
    /// It has not begun.
    Waits,
    /// So many seconds of it had been heard then.
    At(Instant, f64),
    /// Nobody hears it.
    Mute,
}

pub struct Heard {
    clock: Arc<Mutex<Clock>>,
    over: Arc<AtomicBool>,
    kid: Kid,
    began: Instant,
}

impl Heard {
    /// None: there is no sound.
    pub fn new(g: &Graph) -> Option<Heard> {
        let filter = g.sound.clone()?;
        let reads = g.reads.clone();
        let h = Heard { clock: Arc::new(Mutex::new(Clock::Waits)), over: Default::default(), kid: Kid::default(), began: Instant::now() };
        let (clock, over, kid) = (h.clock.clone(), h.over.clone(), h.kid.clone());
        let _ = std::thread::Builder::new().name("heard".into()).spawn(move || {
            let mut c = child::tool("ffmpeg");
            c.args(["-nostdin", "-v", "error", "-copyts"]).args(&reads).args(["-filter_complex", &filter, "-map", "[a]", "-ac", "2", "-ar", &HERTZ.to_string(), "-f", "s16le", "-"]).stderr(Stdio::null());
            if let Some(out) = kid.start(&mut c) {
                let _ = play(out, &clock, &over);
            }
            kid.stop();
            *clock.lock().unwrap_or_else(|e| e.into_inner()) = Clock::Mute;
        });
        Some(h)
    }

    /// How many seconds of it have been heard. None: it says nothing.
    pub fn at(&self, now: Instant) -> Clock {
        match *self.clock.lock().unwrap_or_else(|e| e.into_inner()) {
            Clock::Waits if now.saturating_duration_since(self.began) > SOON => Clock::Mute,
            c => c,
        }
    }
}

impl Drop for Heard {
    fn drop(&mut self) {
        self.over.store(true, Ordering::Relaxed);
        self.kid.over();
    }
}

fn play(mut out: impl Read + Send + 'static, clock: &Mutex<Clock>, over: &Arc<AtomicBool>) -> Option<()> {
    let client = Client::from_env(c"dotshell").ok()?;
    let params = pa::PlaybackStreamParams {
        sample_spec: pa::SampleSpec { format: pa::SampleFormat::S16Le, channels: 2, sample_rate: HERTZ },
        channel_map: pa::ChannelMap::stereo(),
        cvolume: Some(pa::ChannelVolume::norm(2)),
        sink_name: Some(pa::DEFAULT_SINK.to_owned()),
        buffer_attr: pa::stream::BufferAttr { target_length: AHEAD, ..Default::default() },
        flags: pa::stream::StreamFlags { adjust_latency: true, ..Default::default() },
        ..Default::default()
    };
    // (Silent from the moment it is over, whatever is on its way.)
    let off = over.clone();
    let from = move |buf: &mut [u8]| {
        let mut n = 0;
        while n < buf.len() && !off.load(Ordering::Relaxed) {
            match out.read(&mut buf[n..]) {
                Ok(0) | Err(_) => break,
                Ok(k) => n += k,
            }
        }
        n
    };
    let stream = block_on(client.create_playback_stream(params, from.as_playback_source())).ok()?;
    let mut last = -1.0;
    let mut still = 0;
    while !over.load(Ordering::Relaxed) {
        let t = block_on(stream.timing_info()).ok()?;
        let heard = t.read_offset.max(0) as f64 / SECOND as f64 - t.sink_usec as f64 / 1e6;
        if heard > 0.0 && heard > last {
            // (It never goes back; between two times it is asked it goes on.)
            *clock.lock().unwrap_or_else(|e| e.into_inner()) = Clock::At(Instant::now(), heard);
            (last, still) = (heard, 0);
        } else if last > 0.0 {
            // It has all been heard, or the output has gone.
            still += 1;
            if still > 8 {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    let _ = block_on(stream.delete());
    Some(())
}
