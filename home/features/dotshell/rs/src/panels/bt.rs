// BtPanel.qml: power, the devices worth listing, and the search button that
// breathes while the adapter looks for devices.
use super::wifi::{check, empty, small_meter, Trail};
use super::Panel;
use crate::art;
use crate::bt::Ask;
use crate::state::State;
use crate::theme::*;
use crate::ui::dots::icon_sized_size;
use crate::ui::Ui;
use crate::view::{Cx, Out};
use std::time::{Duration, Instant};

pub struct Bt {
    /// When breathing started, and when it ends once the search stops.
    pulse: Option<(Instant, Option<Instant>)>,
}

impl Bt {
    pub fn new(_: &mut State) -> Bt {
        Bt { pulse: None }
    }
}

const BREATH_MS: f32 = 1200.0;

fn in_out_sine(t: f32) -> f32 {
    -((std::f32::consts::PI * t).cos() - 1.0) / 2.0
}

/// Opacity through one breath: down to 0.45 over 600 ms, back over 600 ms.
fn breath(ms: f32) -> f32 {
    let t = ms % BREATH_MS;
    if t < 600.0 {
        1.0 - 0.55 * in_out_sine(t / 600.0)
    } else {
        0.45 + 0.55 * in_out_sine((t - 600.0) / 600.0)
    }
}

impl Panel for Bt {
    fn ui(&mut self, ui: &mut Ui, st: &State) {
        let bt = &st.bt;
        let right = ui.x + ui.w;
        let (y, h) = ui.section("", art::BT, TEXT, false);
        ui.toggle("power", right - 34.0, y + (h - 18.0) / 2.0, bt.on, MAUVE);
        if !bt.on {
            return;
        }
        for (i, d) in bt.devices.iter().enumerate() {
            let row = ui.row(&format!("dev{i}"), &d.name, "", d.connected, true);
            let mut t = Trail::new(row);
            if d.battery >= 0.0 {
                small_meter(ui, &mut t, d.battery, GREEN);
            }
            if d.connected {
                check(ui, &mut t);
            }
        }
        if bt.devices.is_empty() {
            empty(ui, "NO DEVICES");
        }

        let now = Instant::now();
        let ms = |since: Instant| now.duration_since(since).as_secs_f32() * 1000.0;
        match (&mut self.pulse, bt.scanning) {
            (None, true) => self.pulse = Some((now, None)),
            (Some((_, end)), true) => *end = None,
            // Stopped mid-breath: finish this one (alwaysRunToEnd).
            (Some((since, end @ None)), false) => {
                let n = (ms(*since) / BREATH_MS).ceil().max(1.0);
                *end = Some(*since + Duration::from_millis((n * BREATH_MS) as u64));
            }
            _ => {}
        }
        if let Some((_, Some(end))) = self.pulse {
            if now >= end {
                self.pulse = None;
            }
        }
        let opacity = self.pulse.map_or(1.0, |(since, _)| breath(ms(since)));
        let y = ui.footer();
        let (w, _) = icon_sized_size(art::SEARCH, 2.0, 1.0);
        let c = if bt.scanning { MAUVE } else { SUBTEXT0 };
        let c = c.a(opacity);
        ui.icon_button("scan", right - 4.0 - w, y, art::SEARCH, c);
        ui.advance(icon_sized_size(art::SEARCH, 2.0, 1.0).1);
    }

    fn click(&mut self, id: &str, cx: &mut Cx) {
        let bt = &cx.st.bt;
        let ask = match id {
            "power" => Some(Ask::TogglePower),
            "scan" => Some(Ask::ToggleScan),
            _ => id.strip_prefix("dev").and_then(|i| i.parse::<usize>().ok()).and_then(|i| bt.devices.get(i)).map(|d| Ask::Toggle(d.path.clone())),
        };
        if let Some(a) = ask {
            cx.out.push(Out::Bt(a));
        }
    }

    fn animating(&self, _: Instant) -> bool {
        self.pulse.is_some()
    }
}
