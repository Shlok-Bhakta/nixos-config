// The clip on the clipboard, for the window you are in to paste. It goes
// there by wlr-data-control, as wl-copy's does: the shell's own way
// (App::copy) is for a program that has the keyboard, and this one never
// takes it. A reader gets it from a thread, so a slow one holds nothing up.
//
// The compositor is asked with a sync whether it has the clip before anybody
// is told to paste. The bytes stay for as long as they are what is on the
// clipboard, and are let go of with it.
use crate::app::App;
use smithay_client_toolkit::{
    reexports::{
        client::{
            event_created_child,
            globals::GlobalList,
            protocol::wl_callback::{self, WlCallback},
            Connection, Dispatch, Proxy, QueueHandle,
        },
        protocols_wlr::data_control::v1::client::{
            zwlr_data_control_device_v1::{self as device, ZwlrDataControlDeviceV1 as Device},
            zwlr_data_control_manager_v1::ZwlrDataControlManagerV1 as Manager,
            zwlr_data_control_offer_v1::ZwlrDataControlOfferV1 as Offer,
            zwlr_data_control_source_v1::{self as source, ZwlrDataControlSourceV1 as Source},
        },
    },
    seat::SeatState,
    shm::Shm,
};
use std::os::fd::{AsRawFd, OwnedFd};
use std::sync::{Arc, OnceLock};

const PNG: &str = "image/png";
/// As App::copy offers text.
const TEXTS: [&str; 5] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "STRING", "TEXT"];

struct Gift {
    data: Arc<Vec<u8>>,
    /// A picture that is no PNG, as one: made when somebody asks.
    png: OnceLock<Option<Vec<u8>>>,
    mime: Option<&'static str>,
}

#[derive(Default)]
pub struct Hand {
    manager: Option<Manager>,
    /// Only for as long as it is needed: it is told of every copy anybody makes.
    device: Option<Device>,
    given: Option<(Source, Arc<Gift>)>,
    _lock: Option<crate::lock_notify::Notification>,
}

/// Asked of the compositor after a clip was put on the clipboard.
pub struct Landed {
    pub n: u32,
    pub key: u32,
}

/// The notification of the lock that is this module's (contact/ has its own).
pub struct Strip;

impl Hand {
    pub fn new(globals: &GlobalList, qh: &QueueHandle<App>) -> Hand {
        Hand {
            manager: globals.bind(qh, 1..=2, ()).ok(),
            _lock: globals.bind::<crate::lock_notify::Notifier, _, _>(qh, 1..=1, ()).ok().map(|n| n.get_lock_notification(qh, Strip)),
            ..Default::default()
        }
    }

    pub fn ready(&mut self, seats: &SeatState, qh: &QueueHandle<App>) {
        if let (None, Some(m), Some(seat)) = (&self.device, &self.manager, seats.seats().next()) {
            self.device = Some(m.get_data_device(&seat, qh, ()));
        }
    }

    pub fn can(&self) -> bool {
        self.device.is_some()
    }

    /// Nobody holds Super any more.
    pub fn idle(&mut self) {
        if let Some(d) = self.device.take() {
            d.destroy();
        }
    }

    pub fn copy(&mut self, qh: &QueueHandle<App>, data: Arc<Vec<u8>>, mime: Option<&'static str>) -> bool {
        let (Some(m), Some(d)) = (&self.manager, &self.device) else { return false };
        let s = m.create_data_source(qh, ());
        match mime {
            // What it is comes first: the history takes that, and has the
            // same clip then, not another one.
            Some(is) => {
                s.offer(is.into());
                if is != PNG {
                    s.offer(PNG.into());
                }
            }
            None => TEXTS.iter().for_each(|t| s.offer(t.to_string())),
        }
        d.set_selection(Some(&s));
        if let Some((old, _)) = self.given.replace((s, Arc::new(Gift { data, png: OnceLock::new(), mime }))) {
            old.destroy();
        }
        true
    }

    /// Calls clip::landed once the compositor has done all it was asked.
    pub fn tell(&self, shm: &Shm, qh: &QueueHandle<App>, what: Landed) {
        if let Some(b) = shm.wl_shm().backend().upgrade() {
            let c = Connection::from_backend(b);
            c.display().sync(qh, what);
            let _ = c.flush();
        }
    }
}

impl Gift {
    fn as_mime(&self, mime: &str) -> Option<&[u8]> {
        if mime != PNG || self.mime == Some(PNG) {
            return Some(&self.data);
        }
        let png = || {
            let img = image::load_from_memory(&self.data).ok()?;
            let mut out = std::io::Cursor::new(vec![]);
            img.write_to(&mut out, image::ImageFormat::Png).ok()?;
            Some(out.into_inner())
        };
        self.png.get_or_init(png).as_deref()
    }
}

/// All of `data` into a pipe whose reader may be slow, or never come.
fn pour(fd: OwnedFd, data: &[u8]) {
    let raw = fd.as_raw_fd();
    let mut at = 0;
    unsafe {
        let flags = libc::fcntl(raw, libc::F_GETFL);
        libc::fcntl(raw, libc::F_SETFL, flags | libc::O_NONBLOCK);
        while at < data.len() {
            let mut p = libc::pollfd { fd: raw, events: libc::POLLOUT, revents: 0 };
            if libc::poll(&mut p, 1, 10_000) <= 0 {
                return;
            }
            let n = libc::write(raw, data[at..].as_ptr() as *const _, data.len() - at);
            if n > 0 {
                at += n as usize;
            } else if !matches!(std::io::Error::last_os_error().kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted) {
                return;
            }
        }
    }
}

impl Dispatch<Source, ()> for App {
    fn event(app: &mut Self, s: &Source, event: source::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let Some((_, gift)) = app.strip.given.as_ref().filter(|(g, _)| g == s) else { return };
        match event {
            source::Event::Send { mime_type, fd } => {
                let gift = gift.clone();
                let _ = std::thread::Builder::new().name("give".into()).spawn(move || {
                    if let Some(data) = gift.as_mime(&mime_type) {
                        pour(fd, data);
                    }
                });
            }
            // Somebody else's is there now.
            source::Event::Cancelled => {
                s.destroy();
                app.strip.given = None;
            }
            _ => {}
        }
    }
}

impl Dispatch<Device, ()> for App {
    fn event(app: &mut Self, d: &Device, event: device::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            // What others offer is not for this.
            device::Event::Selection { id: Some(o) } | device::Event::PrimarySelection { id: Some(o) } => o.destroy(),
            device::Event::Finished if app.strip.device.as_ref() == Some(d) => app.strip.idle(),
            _ => {}
        }
    }
    event_created_child!(App, Device, [device::EVT_DATA_OFFER_OPCODE => (Offer, ())]);
}

impl Dispatch<Offer, ()> for App {
    fn event(_: &mut Self, _: &Offer, _: <Offer as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<Manager, ()> for App {
    fn event(_: &mut Self, _: &Manager, _: <Manager as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<WlCallback, Landed> for App {
    fn event(app: &mut Self, _: &WlCallback, _: wl_callback::Event, what: &Landed, _: &Connection, _: &QueueHandle<Self>) {
        super::landed(app, what);
    }
}

impl Dispatch<crate::lock_notify::Notification, Strip> for App {
    fn event(app: &mut Self, _: &crate::lock_notify::Notification, event: crate::lock_notify::Event, _: &Strip, _: &Connection, _: &QueueHandle<Self>) {
        if matches!(event, crate::lock_notify::Event::Locked) {
            super::off(app);
        }
    }
}
