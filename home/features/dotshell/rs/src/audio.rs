// Sound over the PulseAudio protocol (PipeWire serves it). One socket only
// listens for change events; a second answers queries and takes changes.
// No processes, no polling.
use pulseaudio::protocol::{self as pa, Command};
use std::ffi::CString;
use std::io::BufReader;
use std::os::unix::net::UnixStream;
use std::sync::mpsc;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Device {
    pub name: String,
    pub label: String,
    pub active: bool,
}

/// Everything the bar and the Sound dropdown show.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Sound {
    pub volume: f32,
    pub muted: bool,
    pub mic_volume: f32,
    pub mic_muted: bool,
    pub sinks: Vec<Device>,
    pub sources: Vec<Device>,
    /// Apps recording from a microphone right now.
    pub listeners: Vec<String>,
}

#[derive(Clone, Debug)]
pub enum Ask {
    Read,
    Step(f32),
    SetVolume(f32),
    ToggleMute,
    SetMicVolume(f32),
    ToggleMicMute,
    UseSink(String),
    UseSource(String),
}

struct Conn {
    sock: BufReader<UnixStream>,
    version: u16,
    seq: u32,
}

fn s(c: &CString) -> String {
    c.to_string_lossy().into_owned()
}

fn level(v: &pa::ChannelVolume) -> f32 {
    let ch = v.channels();
    ch.iter().map(|v| v.as_u32() as f32).sum::<f32>() / ch.len().max(1) as f32 / pa::Volume::NORM.as_u32() as f32
}

fn volume_like(v: &pa::ChannelVolume, to: f32) -> pa::ChannelVolume {
    let mut out = pa::ChannelVolume::empty();
    for _ in v.channels() {
        out.push(pa::Volume::from_u32_clamped((to.clamp(0.0, 1.0) * pa::Volume::NORM.as_u32() as f32).round() as u32));
    }
    out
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

    fn ask<T: pa::CommandReply>(&mut self, cmd: Command) -> Option<T> {
        self.seq += 1;
        pa::write_command_message(self.sock.get_mut(), self.seq, &cmd, self.version).ok()?;
        pa::read_reply_message::<T>(&mut self.sock, self.version).ok().map(|r| r.1)
    }

    fn act(&mut self, cmd: Command) -> Option<()> {
        self.seq += 1;
        pa::write_command_message(self.sock.get_mut(), self.seq, &cmd, self.version).ok()?;
        pa::read_ack_message(&mut self.sock).ok().map(|_| ())
    }

    fn read(&mut self) -> Option<Sound> {
        let server: pa::ServerInfo = self.ask(Command::GetServerInfo)?;
        let def_sink = server.default_sink_name.as_ref().map(s).unwrap_or_default();
        let def_source = server.default_source_name.as_ref().map(s).unwrap_or_default();
        let sinks: Vec<pa::SinkInfo> = self.ask(Command::GetSinkInfoList)?;
        let sources: Vec<pa::SourceInfo> = self.ask(Command::GetSourceInfoList)?;
        let outputs: Vec<pa::SourceOutputInfo> = self.ask(Command::GetSourceOutputInfoList).unwrap_or_default();
        let mut snd = Sound::default();
        for k in &sinks {
            let name = s(&k.name);
            if name == def_sink {
                snd.volume = level(&k.cvolume);
                snd.muted = k.muted;
            }
            snd.sinks.push(Device { label: k.description.as_ref().map(s).unwrap_or_else(|| name.clone()), active: name == def_sink, name });
        }
        // Monitors of outputs are not microphones.
        let mics: Vec<_> = sources.iter().filter(|k| k.monitor_of_sink_index.is_none()).collect();
        for k in &mics {
            let name = s(&k.name);
            if name == def_source {
                snd.mic_volume = level(&k.cvolume);
                snd.mic_muted = k.muted;
            }
            snd.sources.push(Device { label: k.description.as_ref().map(s).unwrap_or_else(|| name.clone()), active: name == def_source, name });
        }
        for o in &outputs {
            if mics.iter().any(|m| m.index == o.source_index) && !o.corked {
                let app = o.props.get(pa::Prop::ApplicationName).map(|b| String::from_utf8_lossy(b).trim_end_matches('\0').to_string()).unwrap_or_else(|| s(&o.name));
                snd.listeners.push(app);
            }
        }
        Some(snd)
    }

    fn sink(&mut self) -> Option<pa::SinkInfo> {
        self.ask(Command::GetSinkInfo(pa::GetSinkInfo { index: None, name: Some(CString::new("@DEFAULT_SINK@").unwrap()) }))
    }
    fn source(&mut self) -> Option<pa::SourceInfo> {
        self.ask(Command::GetSourceInfo(pa::GetSourceInfo { index: None, name: Some(CString::new("@DEFAULT_SOURCE@").unwrap()) }))
    }

    fn apply(&mut self, a: &Ask) -> Option<()> {
        match a {
            Ask::Read => Some(()),
            Ask::Step(by) => {
                let k = self.sink()?;
                let to = if k.muted { 0.0 } else { level(&k.cvolume) } + by;
                self.set_sink(&k, to)
            }
            Ask::SetVolume(v) => {
                let k = self.sink()?;
                self.set_sink(&k, *v)
            }
            Ask::ToggleMute => {
                let k = self.sink()?;
                self.act(Command::SetSinkMute(pa::SetDeviceMuteParams { device_index: Some(k.index), device_name: None, mute: !k.muted }))
            }
            Ask::SetMicVolume(v) => {
                let k = self.source()?;
                let vol = volume_like(&k.cvolume, *v);
                self.act(Command::SetSourceVolume(pa::SetDeviceVolumeParams { device_index: Some(k.index), device_name: None, volume: vol }))
            }
            Ask::ToggleMicMute => {
                let k = self.source()?;
                self.act(Command::SetSourceMute(pa::SetDeviceMuteParams { device_index: Some(k.index), device_name: None, mute: !k.muted }))
            }
            Ask::UseSink(n) => self.act(Command::SetDefaultSink(CString::new(n.as_str()).ok()?)),
            Ask::UseSource(n) => self.act(Command::SetDefaultSource(CString::new(n.as_str()).ok()?)),
        }
    }

    // Setting the volume unmutes, as the panel's slider did.
    fn set_sink(&mut self, k: &pa::SinkInfo, to: f32) -> Option<()> {
        if k.muted {
            self.act(Command::SetSinkMute(pa::SetDeviceMuteParams { device_index: Some(k.index), device_name: None, mute: false }))?;
        }
        let vol = volume_like(&k.cvolume, to);
        self.act(Command::SetSinkVolume(pa::SetDeviceVolumeParams { device_index: Some(k.index), device_name: None, volume: vol }))
    }
}

/// Starts the audio threads. `send` gets the whole picture whenever it changes.
pub fn start(send: impl Fn(Sound) + Send + Clone + 'static) -> mpsc::Sender<Ask> {
    let (tx, rx) = mpsc::channel::<Ask>();
    std::thread::spawn(move || {
        let mut conn: Option<Conn> = None;
        let mut last: Option<Sound> = None;
        while let Ok(first) = rx.recv() {
            // Coalesce a burst (a drag, an event storm) into one read.
            let mut asks = vec![first];
            while let Ok(a) = rx.try_recv() {
                asks.push(a);
            }
            for _ in 0..2 {
                if conn.is_none() {
                    conn = Conn::open("dotshell");
                }
                let Some(c) = conn.as_mut() else { break };
                let mut ok = true;
                for a in asks.iter().filter(|a| !matches!(a, Ask::Read)) {
                    ok &= c.apply(a).is_some();
                }
                match c.read() {
                    Some(snd) if ok => {
                        if last.as_ref() != Some(&snd) {
                            send(snd.clone());
                            last = Some(snd);
                        }
                        break;
                    }
                    // Server restarted: reconnect once and retry.
                    _ => conn = None,
                }
            }
        }
    });
    let poke = tx.clone();
    std::thread::spawn(move || loop {
        if let Some(mut c) = Conn::open("dotshell-events") {
            let _ = poke.send(Ask::Read);
            let mask = pa::SubscriptionMask::SINK | pa::SubscriptionMask::SOURCE | pa::SubscriptionMask::SOURCE_OUTPUT | pa::SubscriptionMask::SERVER;
            c.seq += 1;
            if pa::write_command_message(c.sock.get_mut(), c.seq, &Command::Subscribe(mask), c.version).is_ok() && pa::read_ack_message(&mut c.sock).is_ok() {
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
