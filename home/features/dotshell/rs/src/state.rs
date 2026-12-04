// Everything the surfaces show, in one place. Services write it (through the
// App, on the main thread); views read it.
use crate::bar::Data;

#[derive(Default)]
pub struct State {
    /// The bar's facts: workspaces, clock, battery, network, sound...
    pub bar: Data,
    /// Volumes, devices and who is listening.
    pub sound: crate::audio::Sound,
    /// Which dropdown is open, on which monitor, under which x.
    pub open: Option<Open>,
    /// The launcher's lists and what outlives its window.
    pub launcher: crate::launcher::Data,
    /// GitHub contributions (the launcher's streak and graph).
    pub github: crate::github::Github,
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
        st.launcher = crate::launcher::Data::demo();
        st.github = crate::github::Github::demo();
        st
    }
}
