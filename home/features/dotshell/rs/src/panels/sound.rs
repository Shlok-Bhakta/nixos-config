// SoundPanel.qml: output volume and device, microphone volume and device,
// and who is listening.
use super::Panel;
use crate::art;
use crate::audio::Ask;
use crate::state::State;
use crate::theme::*;
use crate::ui::dots::{icon_sized, icon_sized_size, meter, meter_w, text, text_w, TEXT_H};
use crate::ui::draw::Rgba;
use crate::ui::Ui;
use crate::view::{Cx, Out};

pub struct Sound;

impl Sound {
    pub fn new(_: &mut State) -> Sound {
        let _ = ();
        Sound
    }
}

/// A 22-dot meter you can drag, with its value on the right.
fn slider(ui: &mut Ui, id: &str, level: f32, c: Rgba) {
    let y = ui.next(0.0);
    let x = ui.x + 2.0;
    let (total, dot, gap) = (22, 9.0, 3.0);
    let mw = meter_w(total, dot, gap);
    let label = (level * 100.0).round().to_string();
    let lw = text_w(&label);
    let right = ui.x + ui.w;
    ui.paint(|pm, _| {
        meter(pm, x, y + (TEXT_H - dot) / 2.0, level, total, dot, gap, c);
        text(pm, right - lw, y, &label, TEXT, GLOW, 1);
    });
    ui.hit(x - 8.0, y + (TEXT_H - dot) / 2.0 - 8.0, mw + 16.0, dot + 16.0, format!("drag:{id}"));
    ui.advance(TEXT_H);
}

fn devices(ui: &mut Ui, prefix: &str, list: &[crate::audio::Device]) {
    for (i, d) in list.iter().enumerate() {
        let (x, y, w, h) = ui.row(&format!("{prefix}{i}"), &d.label, "", d.active, true);
        if d.active {
            let (iw, ih) = icon_sized_size(art::CHECK, 2.0, 1.0);
            ui.paint(|pm, _| icon_sized(pm, x + w - 11.0 - iw, y + (h - ih) / 2.0, art::CHECK, 2.0, 1.0, GREEN, GLOW));
        }
    }
}

impl Panel for Sound {
    fn ui(&mut self, ui: &mut Ui, st: &State) {
        let snd = &st.sound;
        let right = ui.x + ui.w;
        let (y, h) = ui.section("", art::SPEAKER, TEXT, false);
        ui.toggle("mute", right - 34.0, y + (h - 18.0) / 2.0, !snd.muted, MAUVE);
        slider(ui, "volume", if snd.muted { 0.0 } else { snd.volume }, MAUVE);
        devices(ui, "sink", &snd.sinks);
        ui.divider(4.0);
        let busy = !snd.listeners.is_empty();
        let (y, h) = ui.section("", art::MIC, if busy { PEACH } else { TEXT }, false);
        ui.toggle("micmute", right - 34.0, y + (h - 18.0) / 2.0, !snd.mic_muted, PEACH);
        slider(ui, "mic", if snd.mic_muted { 0.0 } else { snd.mic_volume }, PEACH);
        devices(ui, "source", &snd.sources);
        if busy {
            let y = ui.footer();
            let x = ui.x + 4.0;
            let who: String = snd.listeners[0].chars().take(16).collect();
            let (iw, ih) = icon_sized_size(art::MIC, 2.0, 1.0);
            ui.paint(|pm, _| {
                icon_sized(pm, x, y + (TEXT_H - ih) / 2.0, art::MIC, 2.0, 1.0, PEACH, GLOW);
                text(pm, x + iw + 10.0, y, &who, OVERLAY1, GLOW, 1);
            });
            ui.advance(TEXT_H);
        }
    }

    fn click(&mut self, id: &str, cx: &mut Cx) {
        let snd = &cx.st.sound;
        let ask = match id {
            "mute" => Some(Ask::ToggleMute),
            "micmute" => Some(Ask::ToggleMicMute),
            _ => {
                if let Some(i) = id.strip_prefix("sink").and_then(|i| i.parse::<usize>().ok()) {
                    snd.sinks.get(i).map(|d| Ask::UseSink(d.name.clone()))
                } else if let Some(i) = id.strip_prefix("source").and_then(|i| i.parse::<usize>().ok()) {
                    snd.sources.get(i).map(|d| Ask::UseSource(d.name.clone()))
                } else {
                    None
                }
            }
        };
        if let Some(a) = ask {
            cx.out.push(Out::Audio(a));
        }
    }

    fn drag(&mut self, id: &str, frac: f32, cx: &mut Cx) {
        // Show the new level at once; the server's answer follows.
        match id {
            "drag:volume" => {
                cx.st.sound.volume = frac;
                cx.st.sound.muted = false;
                cx.out.push(Out::Audio(Ask::SetVolume(frac)));
            }
            "drag:mic" => {
                cx.st.sound.mic_volume = frac;
                cx.out.push(Out::Audio(Ask::SetMicVolume(frac)));
            }
            _ => {}
        }
    }

    fn scroll(&mut self, id: &str, dir: i32, cx: &mut Cx) {
        let s = &cx.st.sound;
        match id {
            "drag:volume" => cx.out.push(Out::Audio(Ask::SetVolume((s.volume + dir as f32 * 0.05).clamp(0.0, 1.0)))),
            "drag:mic" => cx.out.push(Out::Audio(Ask::SetMicVolume((s.mic_volume + dir as f32 * 0.05).clamp(0.0, 1.0)))),
            _ => {}
        }
    }
}
