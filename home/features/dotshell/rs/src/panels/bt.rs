// The Bluetooth page's own: every device worth listing, and the search that
// breathes while the adapter looks for more.
use super::drawer::{self, Drawers, LINE};
use super::kit::{self, Row, FG, GOLD, LILAC, MUT, STEP};
use super::settings::{order, Part};
use super::Panel;
use crate::art;
use crate::bt::Ask;
use crate::state::State;
use crate::theme::RED;
use crate::ui::Ui;
use crate::view::{keys, Cx, Key, Out};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Bt {
    /// When breathing started, and when it ends once the search stops.
    pulse: Option<(Instant, Option<Instant>)>,
    /// The devices as shown, and whether someone is on them.
    order: Vec<String>,
    held: bool,
    /// The device whose drawer is open, and that Forget has been pressed.
    open: Option<String>,
    sure: bool,
    drawers: Drawers,
    /// A light goes round, or something flashes.
    busy: bool,
}

const BREATH_MS: f32 = 1200.0;

/// Opacity through one breath: down to 0.45 over 600 ms, back over 600 ms.
fn breath(ms: f32) -> f32 {
    0.725 + 0.275 * (ms / BREATH_MS * std::f32::consts::TAU).cos()
}

impl Part for Bt {
    fn list(&mut self, ui: &mut Ui, st: &State) {
        let now = ui.now;
        self.drawers.keep(self.open.as_deref().map(|o| (o, LINE)), now);
        self.busy = st.bt.devices.iter().any(|d| d.doing.is_some() || d.failed.is_some_and(|f| now < f.0 + Duration::from_millis(kit::FAIL_MS)));
        for i in order(&mut self.order, st.bt.devices.iter().map(|d| d.path.as_str()), self.held || self.open.is_some()) {
            let d = &st.bt.devices[i];
            let value = if d.battery >= 0.0 { format!("{:.0}%", 100.0 * d.battery) } else { String::new() };
            let mark = if d.connected { (FG, true) } else { (LILAC.a(0.6), false) };
            let k = ui.ease(&format!("doing:{}", d.path), if d.doing.is_some() { 1.0 } else { 0.0 }, kit::HOVER_MS).clamp(0.0, 1.0);
            let (value, tone) = match (d.doing, d.failed) {
                (Some(what), _) => (what, None),
                (_, Some((_, why))) => (why, Some(RED)),
                _ => (value.as_str(), None),
            };
            let mark = (mark.0.a(mark.0.3 * (1.0 - k)), mark.1 && k == 0.0);
            let (x, y, w, h) = kit::row(ui, &Row { id: &format!("dev:{}", d.path), mark: Some(mark), name: &d.name, value, tone, on: d.connected, tail: 26.0, ..Default::default() });
            if k > 0.0 {
                kit::ring(ui, x + kit::INSET + 4.0, y + kit::ROW / 2.0, GOLD, k);
            }
            if let Some((at, _)) = d.failed.filter(|f| now < f.0 + Duration::from_millis(kit::FAIL_MS)) {
                kit::failed(ui, x, y, w, h, at);
            }
            if d.paired {
                kit::press(ui, &format!("more:{}", d.path), x + w - kit::INSET - 5.0, y + h / 2.0, art::MORE, 2.4, MUT.a(0.7), false);
            }
            let sure = self.sure;
            self.drawers.draw(ui, &d.path, &mut |ui| {
                drawer::buttons(ui, 1.0, &[(if d.connected { "Disconnect" } else { "Connect" }, "join", false), (if sure { "Sure?" } else { "Forget" }, "forget", sure)]);
            });
        }
    }

    fn hold(&mut self, on: bool) {
        self.held = on;
    }

    fn away(&mut self) {
        self.open = None;
        self.drawers.clear();
    }

    fn sight(&self, _: &State) -> Option<(f32, f32)> {
        let open = self.open.as_ref()?;
        let i = self.order.iter().position(|n| n == open)?;
        Some((STEP * i as f32, kit::ROW + LINE))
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
        let open = self.open.clone();
        cx.out.push(Out::Changed);
        if let Some(path) = &open {
            match id {
                "forget" if !self.sure => return self.sure = true,
                "forget" => cx.out.push(Out::Bt(Ask::Forget(path.clone()))),
                "join" => cx.out.push(Out::Bt(Ask::Toggle(path.clone()))),
                _ => {}
            }
        }
        (self.open, self.sure) = (id.strip_prefix("more:").filter(|p| open.as_deref() != Some(p)).map(String::from), false);
        let ask = match id {
            "power" => Some(Ask::TogglePower),
            "scan" => Some(Ask::ToggleScan),
            _ => id.strip_prefix("dev:").and_then(|p| cx.st.bt.devices.iter().find(|d| d.path == p)).map(|d| Ask::Toggle(d.path.clone())),
        };
        if let Some(a) = ask {
            cx.out.push(Out::Bt(a));
        }
    }

    fn key(&mut self, k: &Key, cx: &mut Cx) -> bool {
        let shut = k.code == keys::BACKSPACE && self.open.take().is_some();
        if shut {
            cx.out.push(Out::Changed);
        }
        shut
    }

    fn animating(&self, now: Instant) -> bool {
        self.pulse.is_some() || self.busy || self.drawers.busy(now)
    }
}
