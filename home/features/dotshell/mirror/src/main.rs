// dotmirror: the iPhone's screen in a window you can use. CoreDevice's display
// service sends H.265 over RTP; ffmpeg decodes it (VA-API when it can) into
// frames the window shows. The pointer touches, the wheel swipes, keys type,
// Escape or a right click is the home button.
//
//   dotmirror                  the phone on a cable if there is one, else
//                              over the network (RemotePairing, found with
//                              Bonjour, as Xcode does)
//   dotmirror --host IP        also try the phone at IP (say its tailnet
//                              address) when Bonjour doesn't find it, on
//                              --port N or the port it last answered on
//   dotmirror --remote-pairing F   a RemotePairing record other than
//                              ~/.local/state/dotshell/iphone-remote.plist
//   dotmirror --setup          once, with the phone on a cable: trust, save
//                              the pairing records, allow Wi-Fi
//   dotmirror --discover       where the phone is on the network and
//                              whether it answers (pairs nothing)
//   dotmirror --probe          whether a picture gets through, and how much
//                              of it: counts packets for a few seconds, shows
//                              and keeps nothing. With --host only that way.
//
// --pairing F (lockdown's record) is still accepted and ignored: the phone
// won't run CoreDevice's tunnel over a lockdown connection on Wi-Fi, so the
// network route needs RemotePairing's own record, made on the cable.
//
// The screen stream needs Apple's developer disk image mounted on the phone.
// It is mounted on connect when missing (it stays until the phone restarts),
// from Xcode's copy in ~/.local/share/dotmirror/iOS_DDI (Xcode puts it in
// /Library/Developer/DeveloperDiskImages/iOS_DDI on a Mac).
// dotshell's dot font, for the status while there's no picture yet.
#[path = "../../rs/src/art.rs"]
mod art;
mod stream;
mod wireless;

use idevice::{
    IdeviceService, RsdService,
    core_device::{
        HevcDepacketizer, RtpPacket,
        hid::{ButtonState, IndigoHidClient, TOUCHSCREEN_STATE_CONTACT, TOUCHSCREEN_STATE_RELEASE, UniversalHidServiceClient},
    },
    core_device_proxy::CoreDeviceProxy,
    lockdown::LockdownClient,
    mobile_image_mounter::ImageMounter,
    provider::IdeviceProvider,
    remote_pairing::RpPairingFile,
    rsd::RsdHandshake,
    tcp::handle::AdapterHandle,
    usbmuxd::{Connection, UsbmuxdAddr, UsbmuxdConnection},
};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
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

/// Decoded frames are this square box; the phone's picture sits centred in
/// it, upright or on its side, padded with PAD (which the picture is found by,
/// and which is never drawn).
const FW: u32 = 1040;
const FH: u32 = 1040;
const PAD: u32 = 0x00ff_00ff;
/// The window's long side to begin with.
const LONG: u32 = 1040;
/// Catppuccin Mocha crust, around the picture.
const CRUST: u32 = 0x0011_111b;
/// Mocha subtext0, for the status line.
const SUBTEXT: u32 = 0x00a6_adc8;
/// And mauve, for what can be done.
const MAUVE: u32 = 0x00cb_a6f7;

/// Draws `s` in the dot font (uppercase, 2 px dots on a 3 px pitch, as on
/// the bar), word-wrapped and centred in a `w`x`h` buffer.
fn dot_text(buf: &mut [u32], w: u32, h: u32, s: &str, color: u32) {
    const PITCH: u32 = 3;
    const CELL: u32 = 7 * PITCH;
    let per_line = ((w.saturating_sub(48)) / CELL).max(8) as usize;
    // A second line of its own is what can be done about it.
    let mut lines: Vec<(String, u32, u32)> = vec![];
    for (i, part) in s.to_uppercase().lines().enumerate() {
        let first = lines.len();
        let (color, gap) = if i == 0 { (color, 0) } else { (MAUVE, 26) };
        for word in part.split_whitespace() {
            match lines[first..].last_mut() {
                Some(l) if l.0.chars().count() + 1 + word.chars().count() <= per_line => {
                    l.0.push(' ');
                    l.0.push_str(word);
                }
                last => {
                    let gap = if last.is_none() { gap } else { 0 };
                    lines.push((word.to_string(), color, gap));
                }
            }
        }
    }
    let line_h = 8 * PITCH + 12;
    let total = lines.iter().map(|l| l.2 + line_h).sum::<u32>();
    let mut y0 = h.saturating_sub(total) / 2;
    for (line, color, gap) in lines {
        y0 += gap;
        let n = line.chars().count() as u32;
        let lw = (n * 7).saturating_sub(2) * PITCH;
        let x0 = w.saturating_sub(lw) / 2;
        for (i, ch) in line.chars().enumerate() {
            for (gy, row) in art::glyph(ch).iter().enumerate() {
                for gx in 0..7u32 {
                    if row >> gx & 1 == 0 {
                        continue;
                    }
                    let px = (x0 + (i as u32 * 7 + gx).saturating_sub(1) * PITCH) as usize;
                    let py = (y0 + gy as u32 * PITCH) as usize;
                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        let (x, y) = (px + dx, py + dy);
                        if x < w as usize && y < h as usize {
                            buf[y * w as usize + x] = color;
                        }
                    }
                }
            }
        }
        y0 += line_h;
    }
}

/// Something is on its way: a light going round a ring of eight dots, over
/// the words in the middle.
fn ring(buf: &mut [u32], w: u32, h: u32, turn: f32) {
    const PLACES: [(i32, i32); 8] = [(-1, -1), (0, -1), (1, -1), (1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0)];
    let mix = |c: u32, a: f32| [16, 8, 0].iter().fold(0, |p, s| p | (((CRUST >> s & 255) as f32 * (1.0 - a) + (c >> s & 255) as f32 * a) as u32) << s);
    for (i, (dx, dy)) in PLACES.iter().enumerate() {
        let behind = (turn * 8.0 - i as f32).rem_euclid(8.0) / 8.0;
        let c = mix(SUBTEXT, 0.14 + 0.86 * (1.0 - behind).powf(1.8));
        for (x, y) in (0..16).map(|k| (k % 4, k / 4)) {
            let (x, y) = (w as i32 / 2 + dx * 7 - 2 + x, h as i32 / 2 - 80 + dy * 7 + y);
            if x >= 0 && y >= 0 && x < w as i32 && y < h as i32 {
                buf[(y * w as i32 + x) as usize] = c;
            }
        }
    }
}

/// What the window asks of the phone.
enum Input {
    Touch(bool, f32, f32),
    Swipe(f32, f32, f32),
    Key(u64, bool),
    Home,
    /// The window closed (or we were told to stop): hang up first.
    Quit,
}

/// The latest decoded frame and the phone's own picture size.
#[derive(Default)]
struct Shared {
    frame: Option<Vec<u32>>,
    /// Where the picture is in the frame box: x, y, width, height.
    content: Option<(u32, u32, u32, u32)>,
    /// The decoder lost a reference frame: the picture won't move again
    /// until a keyframe comes.
    broken: bool,
    status: String,
    /// When the last of the video came.
    heard: Option<std::time::Instant>,
    /// Closing on purpose: no "went away" notice.
    closing: bool,
    /// It did not work out, or is over: nothing moves any more.
    over: bool,
}

enum Wake {
    Frame,
    Gone,
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let flag = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let opts = Opts {
        host: flag("--host"),
        port: flag("--port").and_then(|p| p.parse().ok()),
        record: flag("--remote-pairing").map(PathBuf::from).unwrap_or_else(wireless::record_path),
    };
    if args.iter().any(|a| a == "--discover") {
        let host = opts.host.as_deref().and_then(|h| h.parse().ok());
        tokio::runtime::Runtime::new().expect("tokio").block_on(wireless::report(&opts.record, host, opts.port));
        return;
    }
    if args.iter().any(|a| a == "--probe") {
        if let Err(e) = tokio::runtime::Runtime::new().expect("tokio").block_on(probe(&opts)) {
            eprintln!("dotmirror: {e}");
            std::process::exit(1);
        }
        return;
    }
    if args.iter().any(|a| a == "--setup") {
        let rt = tokio::runtime::Runtime::new().expect("tokio");
        match rt.block_on(setup(&opts.record)) {
            Ok(path) => println!("dotmirror: set up. Pairing records in {path} and {}; the phone takes Wi-Fi connections now.", opts.record.display()),
            Err(e) => {
                eprintln!("dotmirror: {e}");
                std::process::exit(1);
            }
        }
        return;
    }

    // One mirror at a time: launching another brings the open one forward.
    // The lock goes with the process, however it ends.
    let lock_path = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("dotmirror.lock");
    let _lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&lock_path).ok().and_then(|f| match f.try_lock() {
        Ok(()) => Some(f),
        Err(std::fs::TryLockError::WouldBlock) => {
            // Hyprland's Lua config takes Lua for dispatch.
            let _ = Command::new("hyprctl").args(["dispatch", r#"hl.dsp.focus({ window = "class:^(dotmirror)$" })"#]).output();
            std::process::exit(0);
        }
        Err(_) => None,
    });
    let event_loop = EventLoop::<Wake>::with_user_event().build().expect("no display");
    let proxy = event_loop.create_proxy();
    let shared = Arc::new(Mutex::new(Shared { status: "Connecting…".into(), ..Default::default() }));
    let (tx, mut rx) = mpsc::unbounded_channel::<Input>();
    let quit = tx.clone();

    {
        let shared = shared.clone();
        let proxy = proxy.clone();
        std::thread::spawn(move || {
            let rt = tokio::runtime::Runtime::new().expect("tokio");
            // Killed (pkill, logout): hang up like a window close would.
            {
                let shared = shared.clone();
                rt.spawn(async move {
                    let Ok(mut term) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) else { return };
                    term.recv().await;
                    hang_up(&shared, &quit);
                });
            }
            // (Something moves for as long as there is nothing to see.)
            {
                let (shared, proxy) = (shared.clone(), proxy.clone());
                rt.spawn(async move {
                    loop {
                        tokio::time::sleep(Duration::from_millis(60)).await;
                        let (nothing, over) = { let s = shared.lock().unwrap(); (s.frame.is_none(), s.over) };
                        if over || nothing && proxy.send_event(Wake::Frame).is_err() {
                            break;
                        }
                    }
                });
            }
            // Lost on the way (the laptop or the phone went to another
            // network): found again, by whichever way there is now.
            let mut tries = 0;
            loop {
                let Err(e) = rt.block_on(phone(&opts, shared.clone(), proxy.clone(), &mut rx)) else { break };
                eprintln!("dotmirror: {e}");
                let mut s = shared.lock().unwrap();
                if s.closing {
                    break;
                }
                // (One that never came is not lost: that is said, and stays.)
                if s.frame.take().is_some() {
                    tries = 1;
                } else if (1..AGAIN.len()).contains(&tries) {
                    tries += 1;
                } else {
                    s.status = e;
                    break;
                }
                s.status = "Lost the phone. Finding it again…".into();
                (s.content, s.broken) = (None, false);
                drop(s);
                let _ = proxy.send_event(Wake::Frame);
                std::thread::sleep(AGAIN[tries - 1]);
            }
            let _ = proxy.send_event(Wake::Gone);
            // The window may stay, with why it is over: killed, it goes at once.
            rt.block_on(async {
                if let Ok(mut term) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
                    term.recv().await;
                    std::process::exit(0);
                }
            });
        });
    }

    let mut app = App { window: None, surface: None, shared, tx, pointer: (0.0, 0.0), down: false, size: (LONG * 6 / 13, LONG), landscape: None, over: false, since: std::time::Instant::now() };
    let _ = event_loop.run_app(&mut app);
}

/// Ends the screen session before leaving. The phone treats screen sharing
/// as a call; left open, it keeps the microphone (dictation, voice memos)
/// after the window is gone. The stream loop stops the media stream on Quit;
/// if it isn't there yet (still connecting), leave after a moment anyway.
fn hang_up(shared: &Arc<Mutex<Shared>>, tx: &mpsc::UnboundedSender<Input>) {
    shared.lock().unwrap().closing = true;
    let _ = tx.send(Input::Quit);
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(3));
        std::process::exit(0);
    });
}

/// How long after losing the phone it is looked for, and then again.
const AGAIN: [Duration; 6] = [Duration::from_millis(300), Duration::from_secs(1), Duration::from_secs(2), Duration::from_secs(4), Duration::from_secs(8), Duration::from_secs(8)];
/// No video for so long: is the phone still there?
const SILENT: Duration = Duration::from_secs(4);
/// On mobile data the phone keeps its door shut: how often it is tried again
/// (a Wi-Fi may be joined any moment), and for how long.
const SHUT_LOOK: Duration = Duration::from_secs(3);
const SHUT_FOR: Duration = Duration::from_secs(600);

/// What the command line asks.
struct Opts {
    host: Option<String>,
    port: Option<u16>,
    /// The RemotePairing record, for Wi-Fi.
    record: PathBuf,
}

/// How the phone is reached. Both give the same tunnel and service list.
enum Route {
    Usb(Box<dyn IdeviceProvider>),
    /// RemotePairing at this address, proved with this record.
    Wifi(SocketAddr, RpPairingFile),
}

/// The tunnel along `route`, and on Wi-Fi the control connection it was
/// opened on, kept as long as the tunnel.
async fn open(route: &mut Route) -> Result<(AdapterHandle, RsdHandshake, Option<wireless::Control>), String> {
    match route {
        Route::Usb(provider) => tunnel(&**provider).await.map(|(a, h)| (a, h, None)),
        Route::Wifi(addr, record) => wireless::tunnel(*addr, record).await.map(|(a, h, c)| (a, h, Some(c))).map_err(|f| f.message()),
    }
}

/// Says something while the window has no picture: in the window and as a
/// notification, since it may need a hand on the phone.
fn tell(shared: &Mutex<Shared>, wake: &EventLoopProxy<Wake>, s: &str) {
    shared.lock().unwrap().status = s.into();
    let _ = wake.send_event(Wake::Frame);
    let _ = Command::new("notify-send").args(["-a", "Phone screen", "Phone screen", s]).status();
}

fn home() -> std::path::PathBuf {
    std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_default()
}

async fn usb_phone() -> Option<idevice::usbmuxd::UsbmuxdDevice> {
    let mut mux = UsbmuxdConnection::default().await.ok()?;
    mux.get_devices().await.ok()?.into_iter().find(|d| d.connection_type == Connection::Usb)
}

/// Once, over USB: lockdown's part of `setup`, then RemotePairing's (for
/// Wi-Fi) through the USB tunnel. The phone may ask to trust twice.
async fn setup(record: &std::path::Path) -> Result<String, String> {
    let path = setup_lockdown().await?;
    let dev = usb_phone().await.ok_or("The iPhone went away from USB")?;
    let provider = dev.to_provider(UsbmuxdAddr::from_env_var().unwrap_or_default(), "dotmirror");
    let (mut adapter, handshake) = tunnel(&provider).await?;
    let say = |s: &str| {
        println!("dotmirror: {s}");
        let _ = Command::new("notify-send").args(["-a", "Phone screen", "Phone screen", s]).status();
    };
    wireless::pair_over_usb(&mut adapter, &handshake, &provider, record, &say).await.map_err(|e| format!("pairing for Wi-Fi: {e}"))?;
    if let Some(r) = wireless::read_record(record) {
        wireless::remember_addr(&r).await;
    }
    Ok(path)
}

/// Once, over USB: pair (the phone asks Trust This Computer?), keep the
/// record where dotshell looks, let lockdown take Wi-Fi connections, and
/// mount the disk image.
async fn setup_lockdown() -> Result<String, String> {
    let mut mux = UsbmuxdConnection::default().await.map_err(|e| format!("usbmuxd: {e:?}"))?;
    let dev = mux
        .get_devices()
        .await
        .map_err(|e| format!("usbmuxd: {e:?}"))?
        .into_iter()
        .find(|d| d.connection_type == Connection::Usb)
        .ok_or("No iPhone on USB: plug it in with a cable and unlock it")?;
    let provider = dev.to_provider(UsbmuxdAddr::from_env_var().unwrap_or_default(), "dotmirror");
    let mut ld = LockdownClient::connect(&provider).await.map_err(|e| format!("lockdown: {e:?}"))?;

    // The record usbmuxd already holds, if the phone still honours it;
    // otherwise pair afresh, which puts Trust This Computer? on the phone.
    let known = match provider.get_pairing_file().await {
        Ok(pf) if ld.start_session(&pf).await.is_ok() => Some(pf),
        _ => None,
    };
    let pf = match known {
        Some(pf) => pf,
        None => {
            println!("dotmirror: tap Trust on the phone and enter its passcode");
            let mut ld2 = LockdownClient::connect(&provider).await.map_err(|e| format!("lockdown: {e:?}"))?;
            let buid = mux.get_buid().await.map_err(|e| format!("usbmuxd: {e:?}"))?;
            let mut pf = ld2.pair(uuid::Uuid::new_v4().to_string().to_uppercase(), buid, Some("dotmirror")).await.map_err(|e| format!("pairing (did you tap Trust?): {e:?}"))?;
            pf.udid = Some(dev.udid.clone());
            mux.save_pair_record(&dev.udid, pf.clone().serialize().map_err(|e| format!("{e:?}"))?).await.map_err(|e| format!("usbmuxd: {e:?}"))?;
            ld = LockdownClient::connect(&provider).await.map_err(|e| format!("lockdown: {e:?}"))?;
            ld.start_session(&pf).await.map_err(|e| format!("session: {e:?}"))?;
            pf
        }
    };
    ld.set_value("EnableWifiConnections", plist::Value::Boolean(true), Some("com.apple.mobile.wireless_lockdown"))
        .await
        .map_err(|e| format!("allowing Wi-Fi connections: {e:?}"))?;

    let dir = home().join(".local/state/dotshell");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join("iphone.plist");
    let mut pf = pf;
    pf.udid = pf.udid.or(Some(dev.udid.clone()));
    std::fs::write(&path, pf.serialize().map_err(|e| format!("{e:?}"))?).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    ensure_ddi(&provider).await?;
    Ok(path.display().to_string())
}

/// Mounts the developer disk image unless one is mounted already.
async fn ensure_ddi(provider: &dyn IdeviceProvider) -> Result<(), String> {
    let mut mounter = ImageMounter::connect(provider).await.map_err(|e| format!("image mounter: {e:?}"))?;
    if mounter.lookup_image("Personalized").await.is_ok() {
        return Ok(());
    }
    let manifest = ddi_manifest()?;
    // The image and trust cache the manifest names for this phone's chip.
    let mut ld = LockdownClient::connect(provider).await.map_err(|e| format!("lockdown: {e:?}"))?;
    let pf = provider.get_pairing_file().await.map_err(|e| format!("pairing file: {e:?}"))?;
    ld.start_session(&pf).await.map_err(|e| format!("session: {e:?}"))?;
    let chip = ld.get_value(Some("UniqueChipID"), None).await.ok().and_then(|v| v.as_unsigned_integer()).ok_or("no UniqueChipID")?;
    let ap = ld.get_value(Some("ChipID"), None).await.ok().and_then(|v| v.as_unsigned_integer());
    let (image, trust) = ddi_pick(&manifest, ap)?;
    // Apple signs the image for this one phone, so this needs the internet.
    mounter.mount_personalized(provider, image, trust, &manifest, None, chip).await.map_err(|e| format!("mounting the disk image: {e:?}"))
}

/// The same through the tunnel, for Wi-Fi, where there's no lockdown to
/// go through: mounts ours, first taking down an older one if it's there
/// (this is only called when the screen service is missing).
async fn ddi_over_tunnel(adapter: &mut AdapterHandle, handshake: &mut RsdHandshake) -> Result<(), String> {
    let manifest = ddi_manifest()?;
    let mut mounter = ImageMounter::connect_rsd(adapter, handshake).await.map_err(|e| format!("image mounter: {e:?}"))?;
    if mounter.lookup_image("Personalized").await.is_ok() {
        let _ = mounter.unmount_image("/System/Developer").await;
        mounter = ImageMounter::connect_rsd(adapter, handshake).await.map_err(|e| format!("image mounter: {e:?}"))?;
    }
    // The phone tells RSD its chip; lockdown's tunnelled twin knows too.
    let prop = |k: &str| handshake.properties.get(k).and_then(|v| v.as_unsigned_integer());
    let (mut chip, mut ap) = (prop("UniqueChipID"), prop("ChipID"));
    if chip.is_none() {
        let mut ld = LockdownClient::connect_rsd(adapter, handshake).await.map_err(|e| format!("lockdown: {e:?}"))?;
        chip = ld.get_value(Some("UniqueChipID"), None).await.ok().and_then(|v| v.as_unsigned_integer());
        ap = ap.or(ld.get_value(Some("ChipID"), None).await.ok().and_then(|v| v.as_unsigned_integer()));
    }
    let chip = chip.ok_or("no UniqueChipID")?;
    let (image, trust) = ddi_pick(&manifest, ap)?;
    mounter.mount_personalized_rsd(adapter, handshake, image, trust, &manifest, None, chip).await.map_err(|e| format!("mounting the disk image: {e:?}"))
}

fn ddi_dir() -> std::path::PathBuf {
    home().join(".local/share/dotmirror/iOS_DDI/Restore")
}

fn ddi_manifest() -> Result<Vec<u8>, String> {
    let dir = ddi_dir();
    std::fs::read(dir.join("BuildManifest.plist")).map_err(|_| format!("no disk image in {} (copy Xcode's iOS_DDI there)", dir.display()))
}

/// The image and trust cache the manifest names for the phone's chip.
fn ddi_pick(manifest: &[u8], ap: Option<u64>) -> Result<(Vec<u8>, Vec<u8>), String> {
    let dir = ddi_dir();
    let bm: plist::Dictionary = plist::from_bytes(manifest).map_err(|e| format!("BuildManifest: {e}"))?;
    let ids = bm.get("BuildIdentities").and_then(|v| v.as_array()).ok_or("BuildManifest: no identities")?;
    let path_of = |id: &plist::Value, key: &str| -> Option<String> {
        id.as_dictionary()?.get("Manifest")?.as_dictionary()?.get(key)?.as_dictionary()?.get("Info")?.as_dictionary()?.get("Path")?.as_string().map(str::to_string)
    };
    let chip_of = |id: &plist::Value| -> Option<u64> {
        let s = id.as_dictionary()?.get("ApChipID")?.as_string()?;
        u64::from_str_radix(s.trim_start_matches("0x"), 16).ok()
    };
    let id = ids.iter().find(|id| ap.is_some() && chip_of(id) == ap).or_else(|| ids.iter().find(|id| path_of(id, "PersonalizedDMG").is_some())).ok_or("BuildManifest: no image for this phone")?;
    let image = path_of(id, "PersonalizedDMG").ok_or("BuildManifest: no PersonalizedDMG")?;
    let trust = path_of(id, "LoadableTrustCache").ok_or("BuildManifest: no LoadableTrustCache")?;
    let image = std::fs::read(dir.join(&image)).map_err(|e| format!("{image}: {e}"))?;
    let trust = std::fs::read(dir.join(&trust)).map_err(|e| format!("{trust}: {e}"))?;
    Ok((image, trust))
}

/// ffmpeg, which goes with the picture it was for.
struct Decoder(std::process::Child);

impl Drop for Decoder {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

const DISPLAY_SERVICE: &str = "com.apple.coredevice.displayservice";

/// RTP in, Annex-B HEVC out to the decoder, until the stream ends.
async fn read_video(video: idevice::tcp::handle::UdpSocketHandle, vtx: std::sync::mpsc::Sender<Vec<u8>>, shared: Arc<Mutex<Shared>>) {
    let debug = std::env::var_os("DOTMIRROR_DEBUG").is_some();
    let mut depack = HevcDepacketizer::new();
    let (mut pkts, mut bytes, mut last) = (0u64, 0u64, std::time::Instant::now());
    while let Ok(dg) = video.recv().await {
        pkts += 1;
        shared.lock().unwrap().heard = Some(std::time::Instant::now());
        if let Some(pkt) = RtpPacket::parse(&dg.data) {
            depack.push(pkt.sequence_number, pkt.timestamp, pkt.payload);
            let out = depack.take_output();
            bytes += out.len() as u64;
            if !out.is_empty() && vtx.send(out).is_err() {
                break;
            }
        }
        if debug && last.elapsed() > Duration::from_secs(2) {
            eprintln!("dotmirror: {pkts} packets, {bytes} bytes to the decoder");
            last = std::time::Instant::now();
        }
    }
}

/// CoreDevice's tunnel and the services list (RSD) at its far end.
async fn tunnel(provider: &dyn IdeviceProvider) -> Result<(idevice::tcp::handle::AdapterHandle, RsdHandshake), String> {
    let core = CoreDeviceProxy::connect(provider).await.map_err(|e| format!("CoreDevice: {e:?} (Developer Mode on?)"))?;
    let rsd_port = core.tunnel_info().server_rsd_port;
    let mut adapter = core.create_software_tunnel().map_err(|e| format!("tunnel: {e:?}"))?.to_async_handle();
    let rsd = adapter.connect(rsd_port).await.map_err(|e| format!("RSD: {e:?}"))?;
    let handshake = RsdHandshake::new(rsd).await.map_err(|e| format!("RSD handshake: {e:?}"))?;
    Ok((adapter, handshake))
}

/// `dotmirror --probe`: each step to a picture and how long it took, then what
/// comes of the video in a few seconds. Only counted: none of it is decoded.
async fn probe(opts: &Opts) -> Result<(), String> {
    let mut record = wireless::read_record(&opts.record).ok_or("no pairing record")?;
    let host = opts.host.as_deref().map(|h| h.parse::<IpAddr>().map_err(|e| format!("bad --host {h}: {e}"))).transpose()?;
    let addrs = match host {
        Some(h) => vec![SocketAddr::new(h, opts.port.unwrap_or(49152))],
        None => wireless::candidates(&record, None, opts.port).await,
    };
    let t = std::time::Instant::now();
    let (_, (mut adapter, mut handshake, _control)) = wireless::tunnel_any(&addrs, &mut record).await.map_err(|f| f.message())?;
    println!("tunnel up after {} ms, screen service {}", t.elapsed().as_millis(), handshake.services.contains_key(DISPLAY_SERVICE));
    let mut _control = _control;
    if !handshake.services.contains_key(DISPLAY_SERVICE) {
        ddi_over_tunnel(&mut adapter, &mut handshake).await?;
        println!("developer image there after {} ms", t.elapsed().as_millis());
        (_, (adapter, handshake, _control)) = wireless::tunnel_any(&addrs, &mut record).await.map_err(|f| f.message())?;
    }
    let mut session = stream::start_screen_media_stream(&mut adapter, &mut handshake, 1).await?;
    println!("stream asked for after {} ms", t.elapsed().as_millis());
    let (mut n, mut bytes, mut most, mut lost, mut out, mut first, mut next) = (0u32, 0usize, 0usize, 0u32, 0usize, None, None::<u16>);
    let mut depack = HevcDepacketizer::new();
    let end = tokio::time::Instant::now() + Duration::from_secs(8);
    while let Ok(Ok(dg)) = tokio::time::timeout_at(end, session.video_udp.recv()).await {
        first.get_or_insert_with(|| t.elapsed().as_millis());
        (n, bytes, most) = (n + 1, bytes + dg.data.len(), most.max(dg.data.len()));
        if let Some(p) = RtpPacket::parse(&dg.data) {
            // (One that comes late was counted as missing: it is not.)
            match p.sequence_number.wrapping_sub(next.unwrap_or(p.sequence_number)) {
                gap @ 0..0x8000 => {
                    lost += gap as u32;
                    next = Some(p.sequence_number.wrapping_add(1));
                }
                _ => lost = lost.saturating_sub(1),
            }
            depack.push(p.sequence_number, p.timestamp, p.payload);
            out += depack.take_output().len();
        }
    }
    println!("video: {n} packets, {bytes} bytes, longest {most}, {lost} missing, {out} bytes for the decoder, first after {first:?} ms");
    let _ = session.client.stop_media_stream().await;
    Ok(())
}

/// The phone is found and answers, but no picture comes. (It is not for being
/// on another network: over the tailnet, far and slow, it does.)
const NO_PICTURE: &str = "The phone answers, but sends no picture. Unlock it and keep it awake.";

/// The device side: tunnel, screen stream into ffmpeg, frames out, input in.
async fn phone(opts: &Opts, shared: Arc<Mutex<Shared>>, wake: EventLoopProxy<Wake>, rx: &mut mpsc::UnboundedReceiver<Input>) -> Result<(), String> {
    // A Wi-Fi tunnel is made while finding the phone; it's used as is.
    let mut link = None;
    let mut route = match usb_phone().await {
        // On a cable: (re)do the setup, so Wi-Fi works next time. It is quick
        // once done, and the first time it asks the phone to trust this laptop.
        Some(dev) => {
            if !home().join(".local/state/dotshell/iphone.plist").exists() {
                shared.lock().unwrap().status = "Setting up: tap Trust on the phone if it asks".into(); let _ = wake.send_event(Wake::Frame);
                let _ = Command::new("notify-send").args(["-a", "Phone screen", "Phone screen", "Setting up: tap Trust on the phone if it asks"]).status();
            }
            setup_lockdown().await?;
            let provider: Box<dyn IdeviceProvider> = Box::new(dev.to_provider(UsbmuxdAddr::from_env_var().unwrap_or_default(), "dotmirror"));
            shared.lock().unwrap().status = "Preparing the phone…".into();
            let _ = wake.send_event(Wake::Frame);
            ensure_ddi(&*provider).await?;
            Route::Usb(provider)
        }
        // Over the network: RemotePairing with the record made on the cable.
        None => {
            let Some(mut record) = wireless::read_record(&opts.record) else {
                return Err("Wireless isn't set up: plug the phone in once and open Phone screen".into());
            };
            let host = match &opts.host {
                Some(h) => Some(h.parse::<IpAddr>().map_err(|e| format!("bad --host {h}: {e}"))?),
                None => None,
            };
            shared.lock().unwrap().status = "Looking for the phone…".into();
            let _ = wake.send_event(Wake::Frame);
            let since = std::time::Instant::now();
            let (addr, (a, h, c)) = loop {
                let addrs = wireless::candidates(&record, host, opts.port).await;
                if addrs.is_empty() {
                    return Err("Can’t find the phone. Unlock it, and put it on this Wi-Fi or turn on its Tailscale. A cable works too.".into());
                }
                if since.elapsed() < SHUT_LOOK {
                    shared.lock().unwrap().status = "Connecting…".into();
                    let _ = wake.send_event(Wake::Frame);
                }
                match wireless::tunnel_any(&addrs, &mut record).await {
                    Ok(link) => break link,
                    // It may join one any moment: then this goes on by itself.
                    Err(f @ wireless::Failure::Shut(_)) if since.elapsed() < SHUT_FOR => {
                        shared.lock().unwrap().status = f.message();
                        let _ = wake.send_event(Wake::Frame);
                        tokio::time::sleep(SHUT_LOOK).await;
                    }
                    Err(f) => return Err(f.message()),
                }
            };
            link = Some((a, h, Some(c)));
            Route::Wifi(addr, record)
        }
    };
    shared.lock().unwrap().status = "Connecting…".into(); let _ = wake.send_event(Wake::Frame);
    // On Wi-Fi, `_control` is the connection the tunnel was asked for on:
    // held, not used.
    let (mut adapter, mut handshake, mut _control) = match link {
        Some(l) => l,
        None => open(&mut route).await?,
    };
    // On the cable, keep RemotePairing's trust (Wi-Fi's) up to date. Not
    // having it only costs Wi-Fi, so it doesn't stop the screen.
    if let Route::Usb(provider) = &route {
        let say = |s: &str| tell(&shared, &wake, s);
        match wireless::pair_over_usb(&mut adapter, &handshake, &**provider, &opts.record, &say).await {
            Ok(()) => {
                if let Some(record) = wireless::read_record(&opts.record) {
                    tokio::spawn(async move { wireless::remember_addr(&record).await });
                }
            }
            Err(e) => {
                eprintln!("dotmirror: pairing for Wi-Fi: {e}");
                let _ = Command::new("notify-send").args(["-a", "Phone screen", "Phone screen", &format!("Phone screen works on the cable, but Wi-Fi isn't set up: {e}")]).status();
            }
        }
        shared.lock().unwrap().status = "Connecting…".into(); let _ = wake.send_event(Wake::Frame);
    }
    // The screen service comes with the disk image. An older one (from an
    // older Xcode) may be mounted: swap in ours once and look again. On
    // Wi-Fi it may also be missing outright (the phone restarted since).
    if !handshake.services.contains_key(DISPLAY_SERVICE) {
        match &route {
            Route::Usb(provider) => {
                shared.lock().unwrap().status = "Updating the phone's developer image…".into();
                let _ = wake.send_event(Wake::Frame);
                drop(adapter);
                let mut mounter = ImageMounter::connect(&**provider).await.map_err(|e| format!("image mounter: {e:?}"))?;
                let _ = mounter.unmount_image("/System/Developer").await;
                drop(mounter);
                ensure_ddi(&**provider).await?;
            }
            Route::Wifi(..) => {
                // The image goes across the network, so this takes a while.
                shared.lock().unwrap().status = "Preparing the phone: sending the developer image…".into();
                let _ = wake.send_event(Wake::Frame);
                ddi_over_tunnel(&mut adapter, &mut handshake).await?;
                drop(adapter);
                drop(_control);
            }
        }
        (adapter, handshake, _control) = open(&mut route).await?;
        if !handshake.services.contains_key(DISPLAY_SERVICE) {
            return Err("This iPhone has no screen service with the disk image in ~/.local/share/dotmirror/iOS_DDI. It needs the one from a newer Xcode.".into());
        }
    }

    // ffmpeg: Annex-B HEVC in, fixed-size RGB frames out.
    let mut ff = Decoder(Command::new("ffmpeg")
        .args(["-loglevel", "info", "-hide_banner", "-fflags", "nobuffer", "-flags", "low_delay"])
        // Decoded and scaled on the GPU, handed over as RGB: a fraction of
        // the CPU that decoding in software takes.
        .args(["-hwaccel", "vaapi", "-hwaccel_output_format", "vaapi", "-f", "hevc", "-i", "pipe:0"])
        .args(["-vf", &format!("scale_vaapi=w={FW}:h={FH}:force_original_aspect_ratio=decrease:format=rgb0,hwdownload,format=rgb0,pad={FW}:{FH}:(ow-iw)/2:(oh-ih)/2:color=0x{PAD:06x}")])
        // Every frame as it comes: the stream's timestamps would have ffmpeg
        // dropping all but the odd one to keep a constant rate.
        .args(["-fps_mode", "passthrough", "-pix_fmt", "rgb0", "-f", "rawvideo", "pipe:1"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("ffmpeg: {e}"))?);
    let mut ff_in = ff.0.stdin.take().unwrap();
    let mut ff_out = ff.0.stdout.take().unwrap();
    let ff_err = ff.0.stderr.take().unwrap();

    // ffmpeg's own account: printed for DOTMIRROR_DEBUG, and watched for a
    // lost reference frame (a dropped packet), which freezes the picture.
    {
        let shared = shared.clone();
        std::thread::spawn(move || {
            let debug = std::env::var_os("DOTMIRROR_DEBUG").is_some();
            for line in BufReader::new(ff_err).lines().map_while(Result::ok) {
                if debug {
                    eprintln!("ffmpeg: {line}");
                }
                if line.contains("Could not find ref") {
                    shared.lock().unwrap().broken = true;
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
                let px: Vec<u32> = buf.chunks_exact(4).map(|c| u32::from_le_bytes([c[2], c[1], c[0], 0])).collect();
                let content = find_picture(&px);
                {
                    let mut s = shared.lock().unwrap();
                    s.frame = Some(px);
                    s.content = content;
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

    // The first picture is the keyframe everything after builds on, and it
    // comes straight away: be reading before asking for the stream.
    let over_wifi = matches!(route, Route::Wifi(..));
    let no_picture = |e: String| {
        eprintln!("dotmirror: {e}");
        if over_wifi { NO_PICTURE.to_string() } else { e }
    };
    // (Refused, the phone is there and well, and may be only locked.)
    let mut asked = 0;
    let mut session = loop {
        match stream::start_screen_media_stream(&mut adapter, &mut handshake, 1).await {
            Ok(s) => break s,
            Err(e) if e.starts_with(stream::REFUSED) && asked < 20 => {
                asked += 1;
                eprintln!("dotmirror: {e}");
                shared.lock().unwrap().status = "The phone won’t show its screen yet. Unlock it…".into();
                let _ = wake.send_event(Wake::Frame);
                tokio::time::sleep(Duration::from_millis(1500)).await;
            }
            Err(e) => return Err(no_picture(e)),
        }
    };
    let mut reader = tokio::spawn(read_video(session.video_udp, vtx.clone(), shared.clone()));
    // Input only lands while the stream runs (dtuhidd's gate).
    tokio::time::sleep(Duration::from_millis(300)).await;
    let mut touch = UniversalHidServiceClient::connect_rsd(&mut adapter, &mut handshake).await.map_err(|e| format!("touch: {e:?}"))?;
    let mut keys = IndigoHidClient::connect_rsd(&mut adapter, &mut handshake).await.map_err(|e| format!("keys: {e:?}"))?;
    shared.lock().unwrap().status = "Waiting for the picture…".into(); let _ = wake.send_event(Wake::Frame);

    // If the keyframe still went missing, nothing will ever decode: ask
    // for the stream again, which starts with a fresh one.
    let mut since = std::time::Instant::now();
    let mut restarts = 0;
    // (What was pressed while there was nothing to press.)
    while let Ok(ask) = rx.try_recv() {
        if matches!(ask, Input::Quit) {
            let _ = session.client.stop_media_stream().await;
            return Ok(());
        }
    }
    let door = handshake.services.get(DISPLAY_SERVICE).map(|s| s.port);
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    loop {
        tokio::select! {
            _ = &mut reader => {
                eprintln!("dotmirror: the video stopped");
                break;
            }
            _ = tick.tick() => {
                // No picture yet, or a lost frame has stopped it: the stream
                // starts again with a keyframe. (The phone would send one on
                // an RTCP request; this doesn't speak RTCP.)
                let (blank, broken) = {
                    let mut s = shared.lock().unwrap();
                    let b = s.broken;
                    s.broken = false;
                    (s.frame.is_none(), b)
                };
                // Nothing for a while: it may only show nothing (its screen
                // is off), or be gone. A door it has says which, and is only
                // knocked on.
                let still = shared.lock().unwrap().heard.is_none_or(|t| t.elapsed() > SILENT);
                if let (true, false, Some(port)) = (still, blank, door) {
                    if !matches!(tokio::time::timeout(SILENT, adapter.connect(port)).await, Ok(Ok(_))) {
                        return Err("The phone went away".into());
                    }
                    shared.lock().unwrap().heard = Some(std::time::Instant::now());
                }
                let stuck = blank && restarts < 3 && since.elapsed() > Duration::from_secs(4);
                if blank && restarts >= 3 && since.elapsed() > Duration::from_secs(6) {
                    let _ = session.client.stop_media_stream().await;
                    return Err(no_picture("no picture after four tries".into()));
                }
                let lost = broken && !blank && since.elapsed() > Duration::from_secs(2);
                if stuck || lost {
                    if stuck {
                        restarts += 1;
                    }
                    eprintln!("dotmirror: {}; restarting the stream", if stuck { "no picture yet" } else { "lost a frame" });
                    reader.abort();
                    let _ = session.client.stop_media_stream().await;
                    session = stream::start_screen_media_stream(&mut adapter, &mut handshake, 1).await.map_err(no_picture)?;
                    reader = tokio::spawn(read_video(session.video_udp, vtx.clone(), shared.clone()));
                    since = std::time::Instant::now();
                }
            }
            ask = rx.recv() => {
                let Some(ask) = ask else { break };
                let r = match ask {
                    Input::Quit => break,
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
    Err("The phone went away".into())
}

/// 0..1 to the digitizer's 0..65535.
/// The picture's rectangle in the frame box: from the middle row and column,
/// where the padding stops.
fn find_picture(px: &[u32]) -> Option<(u32, u32, u32, u32)> {
    let at = |x: u32, y: u32| px[(y * FW + x) as usize];
    let solid = |c: u32| {
        // Magenta, not black (dark mode is black to the edge); scaling
        // blurs the border a little, hence the slack.
        let (r, g, b) = ((c >> 16) & 0xff, (c >> 8) & 0xff, c & 0xff);
        !(r > 200 && g < 60 && b > 200)
    };
    let (my, mx) = (FH / 2, FW / 2);
    let x0 = (0..FW).find(|&x| solid(at(x, my)))?;
    let x1 = (0..FW).rev().find(|&x| solid(at(x, my)))?;
    let y0 = (0..FH).find(|&y| solid(at(mx, y)))?;
    let y1 = (0..FH).rev().find(|&y| solid(at(mx, y)))?;
    // A picture with dark edges along the middle reads small; only trust
    // the padded axis (one of the two spans is the full box).
    let (w, h) = (x1 + 1 - x0, y1 + 1 - y0);
    Some(if w >= h { (0, y0, FW, h) } else { (x0, 0, w, FH) })
}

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
    /// Which way the picture was last laid out.
    landscape: Option<bool>,
    /// It did not work out, or is over: the window says why.
    over: bool,
    since: std::time::Instant,
}

impl App {
    /// The picture's rectangle in the frame box (the whole box until known).
    fn content(&self) -> (u32, u32, u32, u32) {
        self.shared.lock().unwrap().content.unwrap_or((0, 0, FW, FH))
    }

    /// Where the picture sits in the window: scale and offset.
    fn fit(&self) -> (f32, f32, f32) {
        let (_, _, cw, ch) = self.content();
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        let k = (w / cw as f32).min(h / ch as f32);
        (k, (w - cw as f32 * k) / 2.0, (h - ch as f32 * k) / 2.0)
    }

    /// The pointer in the picture's own 0..1 coordinates, if it is on it.
    fn on_phone(&self) -> Option<(f32, f32)> {
        let (_, _, cw, ch) = self.content();
        let (k, ox, oy) = self.fit();
        let (u, v) = ((self.pointer.0 as f32 - ox) / k / cw as f32, (self.pointer.1 as f32 - oy) / k / ch as f32);
        ((0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v)).then_some((u, v))
    }

    /// Turns the window with the phone: same long side, the picture's shape.
    fn follow_rotation(&mut self) {
        let (_, _, cw, ch) = self.content();
        let landscape = cw > ch;
        if Some(landscape) == self.landscape {
            return;
        }
        self.landscape = Some(landscape);
        let Some(win) = &self.window else { return };
        let scale = win.scale_factor();
        let long = (self.size.0.max(self.size.1) as f64 / scale).max(LONG as f64 / 2.0);
        let short = long * cw.min(ch) as f64 / cw.max(ch) as f64;
        let (w, h) = if landscape { (long, short) } else { (short, long) };
        let _ = win.request_inner_size(LogicalSize::new(w, h));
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
        let (cx, cy, cw, ch) = shared.content.unwrap_or((0, 0, FW, FH));
        match &shared.frame {
            Some(frame) => {
                // Nearest-neighbour from the picture's rectangle, crust around it.
                let (k, ox, oy) = fit;
                for y in 0..h {
                    let fy = ((y as f32 - oy) / k) as i32;
                    let row = &mut buf[(y * w) as usize..((y + 1) * w) as usize];
                    if fy < 0 || fy >= ch as i32 {
                        row.fill(CRUST);
                        continue;
                    }
                    let line = (cy + fy as u32) * FW;
                    for (x, px) in row.iter_mut().enumerate() {
                        let fx = ((x as f32 - ox) / k) as i32;
                        *px = if fx < 0 || fx >= cw as i32 { CRUST } else { frame[(line + cx + fx as u32) as usize] };
                    }
                }
            }
            None => {
                buf.fill(CRUST);
                dot_text(&mut buf, w, h, &shared.status, SUBTEXT);
                if !self.over {
                    ring(&mut buf, w, h, self.since.elapsed().as_secs_f32() / 0.9);
                }
            }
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
        let attrs = Window::default_attributes().with_title("iPhone").with_inner_size(LogicalSize::new(LONG * 6 / 13, LONG)).with_min_inner_size(LogicalSize::new(160, 160));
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
                self.follow_rotation();
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            Wake::Gone => {
                if self.shared.lock().unwrap().closing {
                    el.exit();
                    return;
                }
                // The window stays, says why, and is there for another try.
                self.over = true;
                let mut s = self.shared.lock().unwrap();
                (s.frame, s.over) = (None, true);
                s.status = format!("{}\nClick to try again", s.status.trim_end_matches('.'));
                drop(s);
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, ev: WindowEvent) {
        match ev {
            // Nothing is left to hang up.
            WindowEvent::CloseRequested if self.over => el.exit(),
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } if self.over => {
                // From the start, as it was started. (The lock goes with this one.)
                use std::os::unix::process::CommandExt;
                let mut args = std::env::args_os();
                let e = Command::new(args.next().unwrap_or_else(|| "dotmirror".into())).args(args).exec();
                eprintln!("dotmirror: {e}");
                el.exit();
            }
            WindowEvent::CloseRequested => {
                if let Some(w) = &self.window {
                    w.set_visible(false);
                }
                hang_up(&self.shared, &self.tx);
            }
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
