// Everything the surfaces show, in one place. Services write it (through the
// App, on the main thread); views read it.
use crate::bar::Data;

#[derive(Default)]
pub struct State {
    /// The bar's facts: workspaces, clock, battery, network, sound...
    pub bar: Data,
    /// Volumes, devices and who is listening.
    pub sound: crate::audio::Sound,
    /// Wi-Fi networks, VPNs, traffic.
    pub net: crate::net::Net,
    pub night: crate::night::Night,
    /// Bluetooth adapter and devices.
    pub bt: crate::bt::Bt,
    /// The media player.
    pub media: crate::media::Media,
    /// A media key was just pressed: what comes of it is told.
    pub media_key: Option<(crate::media::Key, std::time::Instant)>,
    pub sticks: crate::sticks::Sticks,
    /// An application was started and has no window yet.
    pub opening: Option<crate::tip::Opening>,
    /// What was said under the bar lately (tip.rs).
    pub said: crate::tip::Said,
    /// When the last window came.
    pub came: Option<std::time::Instant>,
    /// When each of the last ones did.
    pub windows: std::collections::VecDeque<std::time::Instant>,
    /// What the keys do for now, if not what they always do.
    pub mode: Option<String>,
    pub submap: bool,
    /// What they do is what the note under the bar says.
    pub hinted: bool,
    /// The window that had the focus last, as Hyprland's events call it.
    pub front: String,
    /// Notifications: held, toasts, quiet, the day's log.
    pub notifs: crate::notifs::Notifs,
    /// Our own backlight change, while its echo is still due (ignore readings).
    pub brightness_held: Option<std::time::Instant>,
    /// Hyprland's gaps_out [top, right, bottom, left] (sources::gaps_out).
    pub gaps_out: [i32; 4],
    /// Which dropdown is open, on which monitor, under which x.
    pub open: Option<Open>,
    /// The clock's blind: the bar as today's ruler and the calendar under it.
    pub blind: crate::blind::Blind,
    /// The settings page shown last; the settings button opens on it.
    pub page: String,
    pub weather: crate::weather::Weather,
    /// Calendar events from ICS addresses (calendar.rs), when set up.
    pub calendar: crate::calendar::Calendars,
    /// GitHub contributions (the launcher shows them).
    pub github: crate::github::Github,
    pub machine: crate::machine::Machine,
    pub body: crate::body::Body,
    pub phone: crate::phone::Phone,
    /// iMessage through the Mac (BlueBubbles), when it's set up.
    pub imsg: crate::imsg::Imsg,
    /// Goes up whenever that is another.
    pub imsg_rev: u64,
    /// A fixed "now" (seconds since the epoch) for --shot; None when live.
    pub fixed_now: Option<i64>,
    /// The launcher's lists and what outlives its window.
    pub launcher: crate::launcher::Data,
    /// Left-over things to do that were ticked off (blind/loose.rs).
    pub ticks: crate::blind::loose::Ticks,
    /// The running timer, if any.
    pub timer: crate::timer::Timers,
    pub warn: crate::warn::Warn,
    /// The laptop's screen and those plugged into it.
    pub displays: crate::displays::Displays,
    pub twice: crate::imsg::twice::Twice,
    /// Who is capturing the microphone, a camera or the screen.
    pub privacy: crate::privacy::Privacy,
    /// The volume/brightness pill while it shows.
    pub osd: crate::osd::Osd,
    /// The long commands that run in terminals, for the bar's Pilot Lights.
    pub pilot: crate::pilot::Pilot,
    /// The keyboard that shows while Super is held.
    pub bed: crate::keybed::Bed,
    /// The film of windows, while Alt is held with Tab.
    pub cut: crate::cut::Reel,
    /// The screenshot being taken, and the print of the last one.
    pub contact: crate::contact::Contact,
    /// What is being filmed.
    pub take: crate::take::Take,
    /// The print that is being marked (bench/).
    pub bench: Option<crate::bench::table::Table>,
    /// The films that are being written.
    pub writes: Vec<crate::bench::film::write::Write>,
    /// The pre-lock countdown while it runs.
    pub idle: crate::idle::Idle,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Open {
    /// "Clock", "Notif", or the settings page showing ("Wifi", "Sound",
    /// "Power", "Sys", "Phone", "Body"), so whatever works harder while its
    /// page is open can tell.
    pub panel: String,
    pub monitor: String,
    pub x: f32,
    /// Opened from nothing rather than switched from another dropdown.
    pub fresh: bool,
}


impl State {
    /// The same sample data as Quickshell's DOTSHELL_DEMO=1, for --shot.
    /// Each surface's port adds what it shows.
    pub fn demo() -> State {
        use crate::audio::{Device, Sound};
        use crate::bar::Ws;
        let mut st = State::default();
        let b = &mut st.bar;
        b.ws = (1..=4).map(|i| Ws { id: i, name: i.to_string(), monitor: "DEMO".into(), urgent: false }).collect();
        b.active = vec![("DEMO".into(), 1)];
        b.focused = "DEMO".into();
        b.time = "04:21".into();
        b.cores = vec![1, 0, 0, 2, 0, 1, 0, 0];
        b.battery = 0.81;
        b.brightness = 0.7;
        b.wifi = Some(86);
        b.bt_present = true;
        b.bt_on = true;
        b.media = true;
        b.playing = true;
        b.volume = 0.64;
        st.sound = Sound {
            volume: 0.64,
            muted: false,
            mic_volume: 0.78,
            mic_muted: false,
            sinks: vec![
                Device { name: "a".into(), label: "Headphones".into(), active: true, monitor: Some("a.monitor".into()) },
                Device { name: "b".into(), label: "Speakers".into(), active: false, monitor: None },
                Device { name: "c".into(), label: "HDMI".into(), active: false, monitor: None },
            ],
            sources: vec![
                Device { name: "d".into(), label: "Built-in mic".into(), active: true, monitor: None },
                Device { name: "e".into(), label: "USB mic".into(), active: false, monitor: None },
            ],
            listeners: vec!["Firefox".into()],
            apps: [("Discord", 0.8, false), ("Firefox", 1.0, false), ("Spotify", 0.45, true)].map(|(n, volume, muted)| crate::audio::App { name: n.into(), volume, muted }).to_vec(),
            ..Default::default()
        };
        st.net = demo_net();
        st.bt = demo_bt();
        st.media = crate::media::Media {
            has: true,
            playing: true,
            title: "Night Drive".into(),
            artist: "Low Tide Radio".into(),
            album: "Harbour Lights".into(),
            app: "Spotify".into(),
            length: 238.0,
            position: 102.0,
            can: crate::media::Can { toggle: true, next: true, previous: true, seek: true },
        };
        // The moment the references were taken: Friday 4 December 2026, 4 pm.
        st.fixed_now = Some(crate::when::make(2026, 11, 4, 16) + 21 * 60);
        crate::weather::demo(&mut st);
        crate::github::demo(&mut st);
        crate::machine::demo(&mut st);
        crate::body::demo(&mut st);
        crate::phone::demo(&mut st);
        st.notifs = crate::notifs::Notifs::demo();
        st.launcher = crate::launcher::Data::demo();
        st
    }
}

fn demo_net() -> crate::net::Net {
    use crate::net::{Net, Network, Vpn};
    let n = |ssid: &str, signal, secure, active, known| Network { ssid: ssid.into(), signal, secure, enterprise: false, active, known };
    let v = |name: &str, kind: &str, active| Vpn { name: name.into(), kind: kind.into(), active, ..Default::default() };
    Net {
        wifi_on: true,
        networks: vec![
            n("Lanternhouse 5G", 92, true, true, true),
            n("Lanternhouse", 74, true, false, true),
            n("riverside-guest", 55, false, false, false),
            n("eduroam", 31, true, false, true),
        ],
        vpns: vec![v("home", "wireguard", true), v("work", "vpn", false)],
        wired: false,
        signal: Some(92),
        vpn_on: true,
        // Net.qml's demo sets 51.5 MB/s, but opening the dropdown zeroes the
        // counters and demo mode never reads them, so the reference shows 0.
        down: 0.0,
        up: 0.0,
        ..Default::default()
    }
}

fn demo_bt() -> crate::bt::Bt {
    use crate::bt::{Bt, Device};
    let d = |name: &str, connected, battery| Device { path: name.into(), name: name.into(), connected, paired: true, battery, ..Default::default() };
    Bt {
        present: true,
        on: true,
        scanning: false,
        devices: vec![d("Headphones", true, 0.8), d("Keyboard", true, 1.0), d("Mouse", false, -1.0), d("Phone", false, -1.0)],
        ..Default::default()
    }
}
