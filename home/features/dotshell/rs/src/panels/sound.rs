// The Sound page's own: the microphone's level and which one, the apps that
// listen, and the outputs its main page has no room for.
use super::kit::{self, Row, FG, GOLD, MUT};
use super::phase::{icon, label};
use super::settings::Part;
use super::Panel;
use crate::art;
use crate::audio::{Ask, Device};
use crate::state::State;
use crate::ui::Ui;
use crate::view::{Cx, Out};

pub struct Sound;

/// How many outputs the main page has room for.
const OUTPUTS: usize = 3;

/// The outputs on the main page, by their place in the list: the first few,
/// with the one in use always among them.
pub(super) fn outputs(sinks: &[Device]) -> Vec<usize> {
    let mut show: Vec<usize> = (0..sinks.len().min(OUTPUTS)).collect();
    match sinks.iter().position(|d| d.active) {
        Some(i) if i >= OUTPUTS => show[OUTPUTS - 1] = i,
        _ => {}
    }
    show
}

/// `glyph`: what it is, where it does not go without saying.
fn device(ui: &mut Ui, id: &str, d: &Device, glyph: Option<&[&str]>) {
    kit::row(ui, &Row { id, glyph, name: &d.label, on: d.active, ..Default::default() });
}

impl Part for Sound {
    /// The outputs, under the dial.
    fn list(&mut self, ui: &mut Ui, st: &State) {
        for i in outputs(&st.sound.sinks) {
            device(ui, &format!("sink{i}"), &st.sound.sinks[i], None);
        }
    }
}

impl Panel for Sound {
    fn ui(&mut self, ui: &mut Ui, st: &State) {
        let snd = &st.sound;
        let busy = !snd.listeners.is_empty();
        let y = ui.next(0.0);
        let level = if snd.mic_muted { 0.0 } else { snd.mic_volume };
        icon(ui, ui.x + kit::INSET + 10.0, y + 16.0, art::MIC, 3.0, if busy { GOLD } else { FG }, if busy { 1.4 } else { 0.0 });
        let said = if snd.mic_muted { "Muted".to_string() } else { format!("{:.0}%", level * 100.0) };
        label(ui, ui.x + kit::INSET + 34.0, y + 7.0, 100.0, &said, 14.0, MUT, false);
        ui.toggle("micmute", ui.x + ui.w - kit::INSET - 34.0, y + 7.0, !snd.mic_muted);
        ui.advance(32.0);
        kit::slider(ui, "mic", level);
        for (i, d) in snd.sources.iter().enumerate() {
            device(ui, &format!("source{i}"), d, None);
        }
        if busy {
            kit::rule(ui);
            for who in &snd.listeners {
                kit::row(ui, &Row { mark: Some((GOLD, true)), name: who, ..Default::default() });
            }
        }
        let shown = outputs(&snd.sinks);
        if shown.len() < snd.sinks.len() {
            kit::rule(ui);
            for (i, d) in snd.sinks.iter().enumerate().filter(|(i, _)| !shown.contains(i)) {
                device(ui, &format!("sink{i}"), d, Some(art::SPEAKER));
            }
        }
    }

    fn click(&mut self, id: &str, cx: &mut Cx) {
        let snd = &cx.st.sound;
        let nth = |s: &str| id.strip_prefix(s).and_then(|i| i.parse::<usize>().ok());
        let ask = match id {
            "mute" => Some(Ask::ToggleMute),
            "micmute" => Some(Ask::ToggleMicMute),
            _ => nth("sink").and_then(|i| snd.sinks.get(i)).map(|d| Ask::UseSink(d.name.clone())).or_else(|| nth("source").and_then(|i| snd.sources.get(i)).map(|d| Ask::UseSource(d.name.clone()))),
        };
        if let Some(a) = ask {
            cx.out.push(Out::Audio(a));
        }
    }

    fn drag(&mut self, id: &str, frac: f32, cx: &mut Cx) {
        // Show the new level at once; the server's answer follows.
        if id == "drag:mic" {
            cx.st.sound.mic_volume = frac;
            cx.out.push(Out::Audio(Ask::SetMicVolume(frac)));
        }
    }

    fn scroll(&mut self, id: &str, dir: i32, cx: &mut Cx) {
        if id == "drag:mic" {
            let v = (cx.st.sound.mic_volume + dir as f32 * 0.03).clamp(0.0, 1.0);
            self.drag(id, v, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_output_in_use_is_always_on_the_main_page() {
        let list = |n: usize, on: usize| (0..n).map(|i| Device { name: i.to_string(), label: i.to_string(), active: i == on, monitor: None }).collect::<Vec<_>>();
        assert_eq!(outputs(&[]), [0usize; 0]);
        assert_eq!(outputs(&list(2, 1)), [0, 1]);
        assert_eq!(outputs(&list(5, 1)), [0, 1, 2]);
        assert_eq!(outputs(&list(5, 4)), [0, 1, 4]);
        assert_eq!(outputs(&list(3, 9)), [0, 1, 2]);
    }
}
