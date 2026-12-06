// dotmirror: the iPhone's screen in a window you can use. CoreDevice's display
// service sends H.265 over RTP; ffmpeg decodes it (VA-API when it can) into
// frames the window shows. The pointer touches, the wheel swipes, keys type,
// Escape or a right click is the home button.
//
//   dotmirror                          the first phone usbmuxd knows (USB, or
//                                      a Wi-Fi paired one)
//   dotmirror --host IP --pairing F    over the network with a pairing file
mod stream;

use idevice::{
    IdeviceService, RsdService,
    core_device::{
        HevcDepacketizer, RtpPacket,
        hid::{ButtonState, IndigoHidClient, TOUCHSCREEN_STATE_CONTACT, TOUCHSCREEN_STATE_RELEASE, UniversalHidServiceClient},
    },
    core_device_proxy::CoreDeviceProxy,
    pairing_file::PairingFile,
    provider::{IdeviceProvider, TcpProvider},
    rsd::RsdHandshake,
    usbmuxd::{UsbmuxdAddr, UsbmuxdConnection},
};
use std::io::{BufRead, BufReader, Read, Write};
use std::num::NonZeroU32;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

/// Decoded frames are this box; the phone's picture sits centred in it.
const FW: u32 = 480;
const FH: u32 = 1040;
/// Catppuccin Mocha crust, around the picture.
const CRUST: u32 = 0x0011_111b;

/// What the window asks of the phone.
enum Input {
    Touch(bool, f32, f32),
    Swipe(f32, f32, f32),
    Key(u64, bool),
    Home,
}

/// The latest decoded frame and the phone's own picture size.
#[derive(Default)]
struct Shared {
    frame: Option<Vec<u32>>,
    source: Option<(u32, u32)>,
    status: String,
}

enum Wake {
    Frame,
    Gone,
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let flag = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let (host, pairing) = (flag("--host"), flag("--pairing"));

    let event_loop = EventLoop::<Wake>::with_user_event().build().expect("no display");
    let proxy = event_loop.create_proxy();
    let shared = Arc::new(Mutex::new(Shared { status: "Connecting…".into(), ..Default::default() }));
    let (tx, rx) = mpsc::unbounded_channel::<Input>();

    {
        let shared = shared.clone();
        let proxy = proxy.clone();
        std::thread::spawn(move || {
            let rt = tokio::runtime::Runtime::new().expect("tokio");
            if let Err(e) = rt.block_on(phone(host, pairing, shared.clone(), proxy.clone(), rx)) {
                eprintln!("dotmirror: {e}");
                shared.lock().unwrap().status = e;
            }
            let _ = proxy.send_event(Wake::Gone);
        });
    }

    let mut app = App { window: None, surface: None, shared, tx, pointer: (0.0, 0.0), down: false, size: (FW, FH) };
    let _ = event_loop.run_app(&mut app);
}

async fn provider(host: Option<String>, pairing: Option<String>) -> Result<Box<dyn IdeviceProvider>, String> {
    if let (Some(host), Some(pairing)) = (host, pairing) {
        let addr = host.parse().map_err(|e| format!("bad host: {e}"))?;
        let pairing_file = PairingFile::read_from_file(&pairing).map_err(|e| format!("pairing file: {e:?}"))?;
        return Ok(Box::new(TcpProvider { addr, scope_id: None, pairing_file, label: "dotmirror".into() }));
    }
    let mut mux = UsbmuxdConnection::default().await.map_err(|e| format!("usbmuxd: {e:?}"))?;
    let devs = mux.get_devices().await.map_err(|e| format!("usbmuxd: {e:?}"))?;
    let dev = devs.into_iter().next().ok_or("No iPhone: plug it in once, or pass --host and --pairing")?;
    Ok(Box::new(dev.to_provider(UsbmuxdAddr::from_env_var().unwrap_or_default(), "dotmirror")))
}

/// The device side: tunnel, screen stream into ffmpeg, frames out, input in.
async fn phone(host: Option<String>, pairing: Option<String>, shared: Arc<Mutex<Shared>>, wake: EventLoopProxy<Wake>, mut rx: mpsc::UnboundedReceiver<Input>) -> Result<(), String> {
    let provider = provider(host, pairing).await?;
    let core = CoreDeviceProxy::connect(&*provider).await.map_err(|e| format!("CoreDevice: {e:?} (Developer Mode on?)"))?;
    let rsd_port = core.tunnel_info().server_rsd_port;
    let mut adapter = core.create_software_tunnel().map_err(|e| format!("tunnel: {e:?}"))?.to_async_handle();
    let rsd = adapter.connect(rsd_port).await.map_err(|e| format!("RSD: {e:?}"))?;
    let mut handshake = RsdHandshake::new(rsd).await.map_err(|e| format!("RSD handshake: {e:?}"))?;

    let mut session = stream::start_screen_media_stream(&mut adapter, &mut handshake, 1).await?;
    let video = session.video_udp;
    let _audio = session.audio_udp;
    // Input only lands while the stream runs (dtuhidd's gate).
    tokio::time::sleep(Duration::from_millis(300)).await;
    let mut touch = UniversalHidServiceClient::connect_rsd(&mut adapter, &mut handshake).await.map_err(|e| format!("touch: {e:?}"))?;
    let mut keys = IndigoHidClient::connect_rsd(&mut adapter, &mut handshake).await.map_err(|e| format!("keys: {e:?}"))?;
    shared.lock().unwrap().status = "Waiting for the picture…".into();

    // ffmpeg: Annex-B HEVC in, fixed-size BGRA frames out.
    let mut ff = Command::new("ffmpeg")
        .args(["-loglevel", "info", "-hide_banner", "-fflags", "nobuffer", "-flags", "low_delay", "-hwaccel", "auto", "-f", "hevc", "-i", "pipe:0"])
        .args(["-vf", &format!("scale={FW}:{FH}:force_original_aspect_ratio=decrease:flags=bicubic,pad={FW}:{FH}:(ow-iw)/2:(oh-ih)/2:color=0x11111b")])
        .args(["-pix_fmt", "bgra", "-f", "rawvideo", "pipe:1"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("ffmpeg: {e}"))?;
    let mut ff_in = ff.stdin.take().unwrap();
    let mut ff_out = ff.stdout.take().unwrap();
    let ff_err = ff.stderr.take().unwrap();

    // The phone's picture size, from ffmpeg's description of the input.
    {
        let shared = shared.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(ff_err).lines().map_while(Result::ok) {
                if line.contains("Video: hevc") {
                    if let Some(size) = line.split([',', ' ']).find_map(|t| {
                        let (w, h) = t.split_once('x')?;
                        Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?))
                    }) {
                        shared.lock().unwrap().source = Some(size);
                    }
                }
            }
        });
    }
    // Frames out.
    {
        let shared = shared.clone();
        let wake = wake.clone();
        std::thread::spawn(move || {
            let mut buf = vec![0u8; (FW * FH * 4) as usize];
            while ff_out.read_exact(&mut buf).is_ok() {
                let px: Vec<u32> = buf.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], 0])).collect();
                {
                    let mut s = shared.lock().unwrap();
                    s.frame = Some(px);
                    s.status.clear();
                }
                if wake.send_event(Wake::Frame).is_err() {
                    break;
                }
            }
        });
    }
    // Video in: RTP to Annex-B, written to ffmpeg off the async threads.
    let (vtx, vrx) = std::sync::mpsc::channel::<Vec<u8>>();
    std::thread::spawn(move || {
        while let Ok(b) = vrx.recv() {
            if ff_in.write_all(&b).and_then(|_| ff_in.flush()).is_err() {
                break;
            }
        }
    });

    let mut depack = HevcDepacketizer::new();
    loop {
        tokio::select! {
            dg = video.recv() => {
                let Ok(dg) = dg else { break };
                if let Some(pkt) = RtpPacket::parse(&dg.data) {
                    depack.push(pkt.sequence_number, pkt.timestamp, pkt.payload);
                    let out = depack.take_output();
                    if !out.is_empty() && vtx.send(out).is_err() {
                        break;
                    }
                }
            }
            ask = rx.recv() => {
                let Some(ask) = ask else { break };
                let r = match ask {
                    Input::Touch(on, x, y) => touch.send_touchscreen(if on { TOUCHSCREEN_STATE_CONTACT } else { TOUCHSCREEN_STATE_RELEASE }, norm(x), norm(y), None).await,
                    Input::Swipe(x, y, dy) => swipe(&mut touch, x, y, dy).await,
                    Input::Key(usage, down) => keys.send_keyboard(usage, if down { ButtonState::Down } else { ButtonState::Up }).await,
                    Input::Home => match keys.send_button(0x0C, 0x40, ButtonState::Down).await {
                        Ok(()) => {
                            tokio::time::sleep(Duration::from_millis(80)).await;
                            keys.send_button(0x0C, 0x40, ButtonState::Up).await
                        }
                        e => e,
                    },
                };
                if let Err(e) = r {
                    eprintln!("dotmirror: input: {e:?}");
                }
            }
        }
    }
    let _ = session.client.stop_media_stream().await;
    let _ = ff.kill();
    Err("The phone went away".into())
}

/// 0..1 to the digitizer's 0..65535.
fn norm(v: f32) -> u16 {
    (v.clamp(0.0, 1.0) * 65535.0).round() as u16
}

/// A wheel notch as a short finger swipe from where the pointer is.
async fn swipe(touch: &mut UniversalHidServiceClient<Box<dyn idevice::ReadWrite>>, x: f32, y: f32, dy: f32) -> Result<(), idevice::IdeviceError> {
    const STEPS: u32 = 6;
    for i in 0..=STEPS {
        let yy = y + dy * i as f32 / STEPS as f32;
        touch.send_touchscreen(TOUCHSCREEN_STATE_CONTACT, norm(x), norm(yy), None).await?;
        tokio::time::sleep(Duration::from_millis(8)).await;
    }
    touch.send_touchscreen(TOUCHSCREEN_STATE_RELEASE, norm(x), norm(y + dy), None).await
}

struct App {
    window: Option<Rc<Window>>,
    surface: Option<softbuffer::Surface<Rc<Window>, Rc<Window>>>,
    shared: Arc<Mutex<Shared>>,
    tx: mpsc::UnboundedSender<Input>,
    pointer: (f64, f64),
    down: bool,
    size: (u32, u32),
}

impl App {
    /// Where the frame box sits in the window: scale and offset.
    fn fit(&self) -> (f32, f32, f32) {
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        let k = (w / FW as f32).min(h / FH as f32);
        (k, (w - FW as f32 * k) / 2.0, (h - FH as f32 * k) / 2.0)
    }

    /// The pointer in the phone's own 0..1 coordinates, if it is on the picture.
    fn on_phone(&self) -> Option<(f32, f32)> {
        let (k, ox, oy) = self.fit();
        let (fx, fy) = ((self.pointer.0 as f32 - ox) / k, (self.pointer.1 as f32 - oy) / k);
        let (sw, sh) = self.shared.lock().unwrap().source?;
        // The picture inside the frame box (ffmpeg letterboxes it).
        let s = (FW as f32 / sw as f32).min(FH as f32 / sh as f32);
        let (pw, ph) = (sw as f32 * s, sh as f32 * s);
        let (px, py) = ((FW as f32 - pw) / 2.0, (FH as f32 - ph) / 2.0);
        let (u, v) = ((fx - px) / pw, (fy - py) / ph);
        ((0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v)).then_some((u, v))
    }

    fn draw(&mut self) {
        let (w, h) = self.size;
        let fit = self.fit();
        let Some(surface) = self.surface.as_mut() else { return };
        let (Some(nw), Some(nh)) = (NonZeroU32::new(w), NonZeroU32::new(h)) else { return };
        if surface.resize(nw, nh).is_err() {
            return;
        }
        let Ok(mut buf) = surface.buffer_mut() else { return };
        let shared = self.shared.lock().unwrap();
        match &shared.frame {
            Some(frame) => {
                // Nearest-neighbour into the window, crust around it.
                let (k, ox, oy) = fit;
                for y in 0..h {
                    let fy = ((y as f32 - oy) / k) as i32;
                    let row = &mut buf[(y * w) as usize..((y + 1) * w) as usize];
                    if fy < 0 || fy >= FH as i32 {
                        row.fill(CRUST);
                        continue;
                    }
                    let src = &frame[(fy as u32 * FW) as usize..((fy as u32 + 1) * FW) as usize];
                    for (x, px) in row.iter_mut().enumerate() {
                        let fx = ((x as f32 - ox) / k) as i32;
                        *px = if fx < 0 || fx >= FW as i32 { CRUST } else { src[fx as usize] };
                    }
                }
            }
            None => buf.fill(CRUST),
        }
        drop(shared);
        let _ = buf.present();
    }
}

impl ApplicationHandler<Wake> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes().with_title("iPhone").with_inner_size(LogicalSize::new(FW, FH)).with_min_inner_size(LogicalSize::new(FW / 3, FH / 3));
        #[cfg(target_os = "linux")]
        let attrs = {
            use winit::platform::wayland::WindowAttributesExtWayland;
            attrs.with_name("dotmirror", "dotmirror")
        };
        let window = Rc::new(el.create_window(attrs).expect("window"));
        let ctx = softbuffer::Context::new(window.clone()).expect("softbuffer");
        self.surface = softbuffer::Surface::new(&ctx, window.clone()).ok();
        let s = window.inner_size();
        self.size = (s.width, s.height);
        self.window = Some(window);
    }

    fn user_event(&mut self, el: &ActiveEventLoop, ev: Wake) {
        match ev {
            Wake::Frame => {
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            Wake::Gone => {
                eprintln!("dotmirror: {}", self.shared.lock().unwrap().status);
                el.exit();
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, ev: WindowEvent) {
        match ev {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(s) => {
                self.size = (s.width, s.height);
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => self.draw(),
            WindowEvent::CursorMoved { position, .. } => {
                self.pointer = (position.x, position.y);
                if self.down {
                    if let Some((u, v)) = self.on_phone() {
                        let _ = self.tx.send(Input::Touch(true, u, v));
                    }
                }
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                let on = state == ElementState::Pressed;
                match self.on_phone() {
                    Some((u, v)) => {
                        self.down = on;
                        let _ = self.tx.send(Input::Touch(on, u, v));
                    }
                    None if !on && self.down => {
                        self.down = false;
                        let _ = self.tx.send(Input::Touch(false, 0.5, 0.5));
                    }
                    None => {}
                }
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Right, .. } => {
                let _ = self.tx.send(Input::Home);
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y * 0.06,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / 900.0,
                };
                if let Some((u, v)) = self.on_phone() {
                    if dy.abs() > 0.001 && !self.down {
                        let _ = self.tx.send(Input::Swipe(u, v, dy.clamp(-0.3, 0.3)));
                    }
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let PhysicalKey::Code(code) = event.physical_key else { return };
                let down = event.state == ElementState::Pressed;
                if code == KeyCode::Escape {
                    if down && !event.repeat {
                        let _ = self.tx.send(Input::Home);
                    }
                    return;
                }
                if let Some(usage) = hid_usage(code) {
                    let _ = self.tx.send(Input::Key(usage, down));
                }
            }
            _ => {}
        }
    }
}

/// A key as its USB HID keyboard usage (page 7).
fn hid_usage(k: KeyCode) -> Option<u64> {
    use KeyCode::*;
    let letters = [KeyA, KeyB, KeyC, KeyD, KeyE, KeyF, KeyG, KeyH, KeyI, KeyJ, KeyK, KeyL, KeyM, KeyN, KeyO, KeyP, KeyQ, KeyR, KeyS, KeyT, KeyU, KeyV, KeyW, KeyX, KeyY, KeyZ];
    if let Some(i) = letters.iter().position(|&l| l == k) {
        return Some(0x04 + i as u64);
    }
    let digits = [Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9, Digit0];
    if let Some(i) = digits.iter().position(|&d| d == k) {
        return Some(0x1E + i as u64);
    }
    Some(match k {
        Enter | NumpadEnter => 0x28,
        Backspace => 0x2A,
        Tab => 0x2B,
        Space => 0x2C,
        Minus => 0x2D,
        Equal => 0x2E,
        BracketLeft => 0x2F,
        BracketRight => 0x30,
        Backslash => 0x31,
        Semicolon => 0x33,
        Quote => 0x34,
        Backquote => 0x35,
        Comma => 0x36,
        Period => 0x37,
        Slash => 0x38,
        CapsLock => 0x39,
        ArrowRight => 0x4F,
        ArrowLeft => 0x50,
        ArrowDown => 0x51,
        ArrowUp => 0x52,
        Delete => 0x4C,
        ControlLeft => 0xE0,
        ShiftLeft => 0xE1,
        AltLeft => 0xE2,
        SuperLeft => 0xE3,
        ControlRight => 0xE4,
        ShiftRight => 0xE5,
        AltRight => 0xE6,
        SuperRight => 0xE7,
        _ => return None,
    })
}
