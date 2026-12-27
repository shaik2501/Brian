//! Settings > Voice as rows. Every change is saved at once (`SAct::VoiceChanged`).
use crate::settings_parts as parts;
use crate::style::{self, pal, pal::{ACCENT, SUCCESS}, Btn};
use crate::view::{Icon, SAct, SettingsCtx};
use egui::{RichText, Ui};

/// What a button of the "Your voice" part asks for (the work is in ui_myvoice.rs).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MyAct {
    Download,
    CancelDownload,
    Teach,
    Done,
    CancelTeach,
    AskForget,
    KeepVoice,
    Forget,
}

/// The "Your voice" part as it is to be drawn.
#[derive(Clone, Debug, PartialEq)]
pub enum YourVoice {
    /// the voice check (or the library it runs on) is not on this computer
    Missing { runtime: bool, progress: Option<(f32, String, bool)>, error: Option<String> },
    NotTaught { error: Option<String> },
    Teaching { number: usize, sentence: &'static str, step: TeachStep, level: f32, heard: bool, note: Option<String>, done_button: bool },
    Saved { asking_forget: bool, just_saved: bool, error: Option<String> },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TeachStep {
    Ready,
    Listening,
    Checking,
}

impl Default for YourVoice {
    fn default() -> Self {
        YourVoice::NotTaught { error: None }
    }
}

pub const SWITCH: &str = "Only listen to my voice";
pub const SURE: &str = "How sure Brian must be";
pub const PRIVATE_LINE: &str = "You read 5 short sentences. It takes about 30 seconds. The recordings are deleted right away and nothing leaves this computer.";
pub const NOT_A_LOCK: &str = "This keeps others from giving commands by accident. It is not a password: a recording of you could fool it.";
pub const TEACH_AGAIN: &str = "Off for now: your saved voice is missing, so it must be taught again.";

fn strictness(v: &str) -> (&'static str, &'static str) {
    match v {
        "relaxed" => ("Relaxed", "Misses you less, but may obey someone who sounds like you."),
        "strict" => ("Strict", "Less likely to obey someone who sounds like you, but misses you more."),
        _ => ("Normal", "A good balance for most people."),
    }
}

fn act(acts: &mut Vec<SAct>, a: MyAct) {
    acts.push(SAct::MyVoice(a));
}

/// One button; true when it was pressed.
fn press(ui: &mut Ui, label: &str, kind: Btn) -> bool {
    style::button(ui, label, kind, None, true, None).clicked()
}

/// The sentence to read and what Brian is doing with it. It takes the whole section while it runs.
fn teaching(ui: &mut Ui, v: &YourVoice, reduce_motion: bool, acts: &mut Vec<SAct>) {
    let YourVoice::Teaching { number, sentence, step, level, heard, note, done_button } = v else { return };
    parts::head(ui, "Teach Brian your voice");
    style::muted(ui, &format!("Sentence {number} of {}. Read it out loud, as you normally speak.", crate::voiceid::SENTENCES.len()));
    ui.add_space(style::S3);
    style::tile(ui, |ui| {
        ui.set_width(ui.available_width());
        let t = style::strong(ui, *sentence, style::T_PAGE);
        ui.add(egui::Label::new(t).wrap());
    });
    ui.add_space(style::S3);
    if let Some(n) = note {
        parts::warn(ui, n);
        ui.add_space(style::S1);
    }
    style::body(ui, match step {
        TeachStep::Ready => "Get ready\u{2026}",
        TeachStep::Listening if *heard => "I can hear you.",
        TeachStep::Listening => "Listening\u{2026}",
        TeachStep::Checking => "One moment\u{2026}",
    });
    // with less motion the bar only says whether something is heard
    let shown = if reduce_motion { f32::from(u8::from(*heard)) } else { *level };
    style::progress(ui, if *step == TeachStep::Listening { shown } else { f32::default() }, ACCENT());
    ui.add_space(style::S3);
    if *done_button {
        style::muted(ui, "Press Done when you have read the sentence.");
    }
    ui.horizontal_wrapped(|ui| {
        if *done_button && style::button(ui, "Done", Btn::Primary, None, *step == TeachStep::Listening, None).clicked() {
            act(acts, MyAct::Done);
        }
        if press(ui, "Cancel", Btn::Secondary) {
            act(acts, MyAct::CancelTeach);
        }
    });
}

fn your_voice(ui: &mut Ui, c: &mut SettingsCtx, acts: &mut Vec<SAct>) {
    let e = &mut *c.edit;
    parts::head(ui, "Your voice");
    // the setting is on in the file but cannot work: it is shown off, and the file is left alone
    let stuck = |ui: &mut Ui, line: &str| {
        let mut off = false;
        parts::switch_row(ui, SWITCH, line, &mut off, false);
    };
    match c.your_voice {
        YourVoice::Missing { runtime, progress, error } => {
            if e.only_my_voice {
                stuck(ui, "Off for now: the voice check is not on this computer.");
            }
            ui.add_space(style::S1);
            // name, size, site and licence as the download list has them
            let what = |id: &str| {
                let c = crate::setup::component(id);
                format!("{}, {} MB from {}, {} licence.", c.name, (c.size + 500_000) / 1_000_000, c.from, c.licence)
            };
            let mut line = format!("To recognise your voice, Brian needs one small file: {}", what("speaker"));
            if *runtime {
                line.push_str(&format!(" It also needs {}", what("onnxruntime")));
            }
            style::body(ui, &line);
            ui.add_space(style::S2);
            if let Some(err) = error {
                parts::warn(ui, err);
                ui.add_space(style::S1);
            }
            match progress {
                Some((frac, text, can_cancel)) => {
                    style::progress(ui, *frac, ACCENT());
                    style::muted(ui, text);
                    if style::button(ui, "Cancel", Btn::Secondary, None, *can_cancel, None).clicked() {
                        act(acts, MyAct::CancelDownload);
                    }
                }
                None => {
                    if press(ui, "Download", Btn::Primary) {
                        act(acts, MyAct::Download);
                    }
                }
            }
        }
        YourVoice::NotTaught { error } => {
            if e.only_my_voice {
                stuck(ui, TEACH_AGAIN);
            }
            ui.add_space(style::S1);
            style::body(ui, PRIVATE_LINE);
            ui.add_space(style::S2);
            if let Some(err) = error {
                parts::warn(ui, err);
                ui.add_space(style::S1);
            }
            if press(ui, "Teach Brian your voice", Btn::Primary) {
                act(acts, MyAct::Teach);
            }
        }
        YourVoice::Teaching { .. } => {}
        YourVoice::Saved { asking_forget, just_saved, error } => {
            if *just_saved {
                ui.add(egui::Label::new(RichText::new("Brian knows your voice now.").size(style::T_BODY).color(SUCCESS())).wrap());
            }
            let before = (e.only_my_voice, e.voice_strictness.clone());
            let line = format!("In nonstop listening, Brian ignores other people and the TV. Anyone can still say stop or deny. Holding {} works for anyone.", c.talk_label);
            parts::switch_row(ui, SWITCH, &line, &mut e.only_my_voice, true);
            let (label, line) = strictness(&e.voice_strictness);
            style::row(ui, SURE, line, style::SECTIONS_W, |ui| {
                style::dropdown(ui, "voice_strictness", label, style::SECTIONS_W - style::S6, |ui| {
                    for v in ["relaxed", "normal", "strict"] {
                        ui.selectable_value(&mut e.voice_strictness, v.to_string(), strictness(v).0);
                    }
                });
            });
            if before != (e.only_my_voice, e.voice_strictness.clone()) {
                acts.push(SAct::VoiceChanged);
            }
            ui.add_space(style::S2);
            if let Some(err) = error {
                parts::warn(ui, err);
                ui.add_space(style::S1);
            }
            if *asking_forget {
                style::body(ui, "Forget your voice? You would have to teach it again.");
                ui.horizontal_wrapped(|ui| {
                    if press(ui, "Yes, forget it", Btn::Primary) {
                        act(acts, MyAct::Forget);
                    }
                    if press(ui, "Keep it", Btn::Secondary) {
                        act(acts, MyAct::KeepVoice);
                    }
                });
            } else {
                ui.horizontal_wrapped(|ui| {
                    if press(ui, "Record again", Btn::Secondary) {
                        act(acts, MyAct::Teach);
                    }
                    if press(ui, "Forget my voice", Btn::Secondary) {
                        act(acts, MyAct::AskForget);
                    }
                });
            }
            ui.add_space(style::S1);
            style::muted(ui, NOT_A_LOCK);
        }
    }
}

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
    if matches!(c.your_voice, YourVoice::Teaching { .. }) {
        // nothing else can be changed or played while the sentences are read
        teaching(ui, c.your_voice, *c.reduce_motion, acts);
        return;
    }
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

    your_voice(ui, c, acts);
    let e = &mut *c.edit;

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
