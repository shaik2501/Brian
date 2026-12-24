//! Settings > Voice as rows. Every change is saved at once (`SAct::VoiceChanged`).
use crate::settings_parts as parts;
use crate::style::{self, pal, Btn};
use crate::view::{Icon, SAct, SettingsCtx};
use egui::Ui;

fn slider_row(ui: &mut Ui, name: &str, value: &mut f32, range: std::ops::RangeInclusive<f32>) -> bool {
    let mut done = false;
    style::row(ui, name, "", style::FIELD_W, |ui| {
        // left to right inside the row's right-hand side: the rail, then its value
        ui.allocate_ui_with_layout(egui::Vec2::new(style::FIELD_W, style::BUTTON_H), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.spacing_mut().slider_width = style::FIELD_W - style::SIDEBAR_W_COLLAPSED;
            // the rail must show against the white panel
            ui.visuals_mut().widgets.inactive.bg_fill = pal::HOVER();
            ui.visuals_mut().selection.bg_fill = pal::PRIMARY();
            let r = ui.add(egui::Slider::new(value, range).fixed_decimals(2).trailing_fill(true));
            r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Slider, true, name));
            // saved when the drag ends, not at every step of it
            done = r.drag_stopped() || (r.changed() && !r.dragged());
        });
    });
    done
}

pub fn section(ui: &mut Ui, c: &mut SettingsCtx, acts: &mut Vec<SAct>) {
    style::muted(ui, &format!("Hold {} and speak, or double-click the bubble to talk hands-free. Replies are always shown as text.", c.talk_label));
    let e = &mut *c.edit;
    let before = (e.mic_device.clone(), e.free_idle_memory);
    let mic = if e.mic_device.is_empty() { "Default microphone".to_string() } else { e.mic_device.clone() };
    style::row(ui, "Microphone", "", style::FIELD_W, |ui| {
        style::dropdown(ui, "vmic", &mic, style::FIELD_W - style::S6, |ui| {
            ui.selectable_value(&mut e.mic_device, String::new(), "Default microphone");
            for m in c.mics {
                ui.selectable_value(&mut e.mic_device, m.clone(), m);
            }
        });
    });
    parts::switch_row(ui, "Free memory when idle", "On: speech recognition is unloaded after 10 minutes without use, and your first command after that is slower. Off: it stays ready, unless memory runs low and it can load again quickly.", &mut e.free_idle_memory, true);
    if before != (e.mic_device.clone(), e.free_idle_memory) {
        acts.push(SAct::VoiceChanged);
    }

    parts::head(ui, "Spoken replies");
    let ok = c.voice_reason.is_none();
    let line = c.voice_reason.unwrap_or("Results, questions and permission questions are said. During a call or a full-screen video they are only shown.");
    let mut on = e.speak_replies && ok;
    if parts::switch_row(ui, "Speak replies out loud", line, &mut on, ok) {
        e.speak_replies = on;
        acts.push(SAct::VoiceChanged);
    }
    if !ok {
        return;
    }
    if let Some(note) = c.voice_note {
        ui.add_space(style::S2);
        parts::warn(ui, &format!("Not speaking now: {note}"));
    }
    let mut changed = false;
    style::row(ui, "Voice", "", style::FIELD_W, |ui| {
        style::dropdown(ui, "voice_name", &crate::speak::voice_label(&e.voice_name), style::FIELD_W - style::S6, |ui| {
            for v in crate::speak::VOICES {
                changed |= ui.selectable_value(&mut e.voice_name, v.to_string(), crate::speak::voice_label(v)).changed();
            }
        });
    });
    changed |= slider_row(ui, "Speed", &mut e.voice_speed, 0.7..=1.3);
    changed |= slider_row(ui, "Volume", &mut e.voice_volume, 0.1..=1.5);
    style::row(ui, "Hear the voice", "", style::FIELD_W, |ui| {
        if style::button(ui, "Play a sample", Btn::Secondary, Some(Icon::Play), true, None).clicked() {
            acts.push(SAct::PlaySample);
        }
    });
    if changed {
        acts.push(SAct::VoiceChanged);
    }
}
