// Volume over the PulseAudio protocol (PipeWire serves it). One socket only
// listens for change events; a second answers queries and takes changes.
// No processes, no polling.
use pulseaudio::protocol::{self as pa, Command};
use std::ffi::CString;
use std::io::BufReader;
use std::os::unix::net::UnixStream;
use std::sync::mpsc;

pub enum Ask {
    Read,
    Step(f32),
    ToggleMute,
}

struct Conn {
    sock: BufReader<UnixStream>,
    version: u16,
    seq: u32,
}

impl Conn {
    fn open(name: &str) -> Option<Conn> {
        let path = pulseaudio::socket_path_from_env()?;
        let mut sock = BufReader::new(UnixStream::connect(path).ok()?);
        let cookie = pulseaudio::cookie_path_from_env().and_then(|p| std::fs::read(p).ok()).unwrap_or_default();
        let auth = pa::AuthParams { version: pa::MAX_VERSION, supports_shm: false, supports_memfd: false, cookie };
        pa::write_command_message(sock.get_mut(), 0, &Command::Auth(auth), pa::MAX_VERSION).ok()?;
        let (_, reply) = pa::read_reply_message::<pa::AuthReply>(&mut sock, pa::MAX_VERSION).ok()?;
        let version = pa::MAX_VERSION.min(reply.version);
        let mut props = pa::Props::new();
        props.set(pa::Prop::ApplicationName, CString::new(name).unwrap());
        pa::write_command_message(sock.get_mut(), 1, &Command::SetClientName(props), version).ok()?;
        pa::read_reply_message::<pa::SetClientNameReply>(&mut sock, version).ok()?;
        Some(Conn { sock, version, seq: 2 })
    }

    fn next(&mut self) -> u32 {
        self.seq += 1;
        self.seq
    }

    fn sink(&mut self) -> Option<pa::SinkInfo> {
        let seq = self.next();
        let q = pa::GetSinkInfo { index: None, name: Some(CString::new("@DEFAULT_SINK@").unwrap()) };
        pa::write_command_message(self.sock.get_mut(), seq, &Command::GetSinkInfo(q), self.version).ok()?;
        pa::read_reply_message::<pa::SinkInfo>(&mut self.sock, self.version).ok().map(|r| r.1)
    }

    fn level(&mut self) -> Option<(f32, bool)> {
        let s = self.sink()?;
        let ch = s.cvolume.channels();
        let avg = ch.iter().map(|v| v.as_u32() as f32).sum::<f32>() / ch.len().max(1) as f32;
        Some((avg / pa::Volume::NORM.as_u32() as f32, s.muted))
    }

    fn step(&mut self, by: f32) -> Option<()> {
        let s = self.sink()?;
        let mut v = pa::ChannelVolume::empty();
        for c in s.cvolume.channels() {
            let now = c.as_u32() as f32 / pa::Volume::NORM.as_u32() as f32;
            let to = (now + by).clamp(0.0, 1.0);
            v.push(pa::Volume::from_u32_clamped((to * pa::Volume::NORM.as_u32() as f32).round() as u32));
        }
        let seq = self.next();
        let p = pa::SetDeviceVolumeParams { device_index: Some(s.index), device_name: None, volume: v };
        pa::write_command_message(self.sock.get_mut(), seq, &Command::SetSinkVolume(p), self.version).ok()?;
        pa::read_ack_message(&mut self.sock).ok().map(|_| ())
    }

    fn toggle_mute(&mut self) -> Option<()> {
        let s = self.sink()?;
        let seq = self.next();
        let p = pa::SetDeviceMuteParams { device_index: Some(s.index), device_name: None, mute: !s.muted };
        pa::write_command_message(self.sock.get_mut(), seq, &Command::SetSinkMute(p), self.version).ok()?;
        pa::read_ack_message(&mut self.sock).ok().map(|_| ())
    }
}

/// Starts the audio threads. `send` gets (volume 0-1, muted) whenever it changes.
pub fn start(send: impl Fn(f32, bool) + Send + Clone + 'static) -> mpsc::Sender<Ask> {
    let (tx, rx) = mpsc::channel::<Ask>();
    let worker_send = send.clone();
    std::thread::spawn(move || {
        let mut conn: Option<Conn> = None;
        for ask in rx {
            for _ in 0..2 {
                if conn.is_none() {
                    conn = Conn::open("dotshell");
                }
                let Some(c) = conn.as_mut() else { break };
                let ok = match ask {
                    Ask::Read => c.level().map(|(v, m)| worker_send(v, m)),
                    Ask::Step(by) => c.step(by).and_then(|_| c.level()).map(|(v, m)| worker_send(v, m)),
                    Ask::ToggleMute => c.toggle_mute().and_then(|_| c.level()).map(|(v, m)| worker_send(v, m)),
                };
                if ok.is_some() {
                    break;
                }
                // Server restarted: reconnect once and retry.
                conn = None;
            }
        }
    });
    let poke = tx.clone();
    std::thread::spawn(move || loop {
        if let Some(mut c) = Conn::open("dotshell-events") {
            let _ = poke.send(Ask::Read);
            let mask = pa::SubscriptionMask::SINK | pa::SubscriptionMask::SERVER;
            let seq = c.next();
            if pa::write_command_message(c.sock.get_mut(), seq, &Command::Subscribe(mask), c.version).is_ok()
                && pa::read_ack_message(&mut c.sock).is_ok()
            {
                while let Ok((_, cmd)) = pa::read_command_message(&mut c.sock, c.version) {
                    if let Command::SubscribeEvent(_) = cmd {
                        let _ = poke.send(Ask::Read);
                    }
                }
            }
        }
        std::thread::sleep(std::time::Duration::from_secs(5));
    });
    tx
}
