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
    /// Bluetooth adapter and devices.
    pub bt: crate::bt::Bt,
    /// The media player.
    pub media: crate::media::Media,
    /// Which dropdown is open, on which monitor, under which x.
    pub open: Option<Open>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Open {
    pub panel: String,
    pub monitor: String,
    pub x: f32,
    /// Opened from nothing rather than switched from another dropdown.
    pub fresh: bool,
}

pub const PANELS: [&str; 9] = ["Notif", "Wifi", "Sound", "Bt", "Clock", "Music", "Sys", "Body", "Phone"];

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
                Device { name: "a".into(), label: "Headphones".into(), active: true },
                Device { name: "b".into(), label: "Speakers".into(), active: false },
                Device { name: "c".into(), label: "HDMI".into(), active: false },
            ],
            sources: vec![
                Device { name: "d".into(), label: "Built-in mic".into(), active: true },
                Device { name: "e".into(), label: "USB mic".into(), active: false },
            ],
            listeners: vec!["Firefox".into()],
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
        };
        st
    }
}

fn demo_net() -> crate::net::Net {
    use crate::net::{Net, Network, Vpn};
    let n = |ssid: &str, signal, secure, active, known| Network { ssid: ssid.into(), signal, secure, enterprise: false, active, known };
    let v = |name: &str, kind: &str, active| Vpn { name: name.into(), kind: kind.into(), active };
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
    }
}

fn demo_bt() -> crate::bt::Bt {
    use crate::bt::{Bt, Device};
    let d = |name: &str, connected, battery| Device { path: String::new(), name: name.into(), connected, paired: true, battery };
    Bt {
        present: true,
        on: true,
        scanning: false,
        devices: vec![d("Headphones", true, 0.8), d("Keyboard", true, 1.0), d("Mouse", false, -1.0), d("Phone", false, -1.0)],
    }
}
