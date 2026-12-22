// The Bluetooth page's own: every device worth listing, and the search that
// breathes while the adapter looks for more.
use super::kit::{self, Row, FG, GOLD, LILAC, MUT};
use super::settings::{order, Part};
use super::Panel;
use crate::art;
use crate::bt::Ask;
use crate::state::State;
use crate::ui::Ui;
use crate::view::{Cx, Out};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Bt {
    /// When breathing started, and when it ends once the search stops.
    pulse: Option<(Instant, Option<Instant>)>,
    /// The devices as shown, and whether someone is on them.
    order: Vec<String>,
    held: bool,
}

const BREATH_MS: f32 = 1200.0;

/// Opacity through one breath: down to 0.45 over 600 ms, back over 600 ms.
fn breath(ms: f32) -> f32 {
    0.725 + 0.275 * (ms / BREATH_MS * std::f32::consts::TAU).cos()
}

impl Part for Bt {
    fn list(&mut self, ui: &mut Ui, st: &State) {
        for i in order(&mut self.order, st.bt.devices.iter().map(|d| d.path.as_str()), self.held) {
            let d = &st.bt.devices[i];
            let value = if d.battery >= 0.0 { format!("{:.0}%", 100.0 * d.battery) } else { String::new() };
            let mark = if d.connected { (FG, true) } else { (LILAC.a(0.6), false) };
            kit::row(ui, &Row { id: &format!("dev:{}", d.path), mark: Some(mark), name: &d.name, value: &value, on: d.connected, ..Default::default() });
        }
    }

    fn hold(&mut self, on: bool) {
        self.held = on;
    }

    /// The search.
    fn corner(&mut self, ui: &mut Ui, st: &State) {
        if !st.bt.on {
            self.pulse = None;
            return;
        }
        let now = ui.now;
        let ms = |since: Instant| now.saturating_duration_since(since).as_secs_f32() * 1000.0;
        match (&mut self.pulse, st.bt.scanning) {
            (None, true) => self.pulse = Some((now, None)),
            (Some((_, end)), true) => *end = None,
            // Stopped mid-breath: finish this one.
            (Some((since, end @ None)), false) => {
                let n = (ms(*since) / BREATH_MS).ceil().max(1.0);
                *end = Some(*since + Duration::from_millis((n * BREATH_MS) as u64));
            }
            _ => {}
        }
        if self.pulse.is_some_and(|p| p.1.is_some_and(|end| now >= end)) {
            self.pulse = None;
        }
        let a = self.pulse.map_or(1.0, |(since, _)| breath(ms(since)));
        kit::press(ui, "scan", ui.x, ui.y, art::SEARCH, 2.6, if st.bt.scanning { GOLD } else { MUT }.a(a), false);
    }
}

impl Panel for Bt {
    fn ui(&mut self, _: &mut Ui, _: &State) {}

    fn click(&mut self, id: &str, cx: &mut Cx) {
        let ask = match id {
            "power" => Some(Ask::TogglePower),
            "scan" => Some(Ask::ToggleScan),
            _ => id.strip_prefix("dev:").and_then(|p| cx.st.bt.devices.iter().find(|d| d.path == p)).map(|d| Ask::Toggle(d.path.clone())),
        };
        if let Some(a) = ask {
            cx.out.push(Out::Bt(a));
        }
    }

    fn animating(&self, _: Instant) -> bool {
        self.pulse.is_some()
    }
}
