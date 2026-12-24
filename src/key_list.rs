//! The list of Gemini keys (section 7): in the Setup page's opened key card, on the key step opened from it, and in
//! the first run. A key is shown by name and its last four characters only.
use super::*;
use crate::keys::{self, KeyRow, KeyState};
use crate::style::{self, Btn, Tone};

#[derive(Default)]
pub(super) struct KeysUi {
    pub(super) adding: bool,
    pub(super) name: String,
    pub(super) renaming: Option<(u64, String)>,
    pub(super) removing: Option<u64>,
    /// what the last check or change of one key said
    pub(super) said: Option<(u64, Check)>,
}

/// "Checked today 07:37", "Checked yesterday", "Checked 2 Dec 2026" or "Not checked yet".
pub(super) fn checked_text(checked: i64, now: i64, tz_min: i32) -> String {
    if checked == 0 {
        return "Not checked yet".into();
    }
    let clock = crate::history::when(checked, tz_min).rsplit(' ').next().unwrap_or("").to_string();
    match crate::activity::day_name(checked, now, tz_min).as_str() {
        "Today" => format!("Checked today {clock}"),
        "Yesterday" => "Checked yesterday".into(),
        date => format!("Checked {date}"),
    }
}

fn state_word(s: KeyState) -> (&'static str, Tone) {
    match s {
        KeyState::Works => ("Works", Tone::Mint),
        KeyState::Refused => ("Refused by Google", Tone::Rose),
        KeyState::Unchecked => ("Not checked", Tone::Neutral),
    }
}

fn one(ui: &mut egui::Ui, s: &mut SetupUi, info: &Info, k: &KeyRow, acts: &mut Vec<Act>) {
    let now = crate::memory::Now::system();
    style::tile(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            style::heading(ui, &k.name, style::T_BODY);
            style::muted(ui, &k.ends);
            let (word, tone) = state_word(k.state);
            style::pill(ui, word, tone);
            if k.in_use {
                style::pill(ui, "In use", Tone::Lavender);
            }
        });
        style::muted(ui, &checked_text(k.checked, now.unix, now.tz_min));
        if let Some((id, text)) = s.keys_ui.renaming.as_mut().filter(|r| r.0 == k.id) {
            let id = *id;
            ui.horizontal_wrapped(|ui| {
                let r = ui.add(egui::TextEdit::singleline(text).desired_width(style::FIELD_W));
                r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextInput, true, "New name"));
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if style::button(ui, "Save name", Btn::Primary, None, true, None).clicked() || enter {
                    acts.push(Act::KeyRename(id, text.clone()));
                }
                if style::button(ui, "Keep the name", Btn::Secondary, None, true, None).clicked() {
                    acts.push(Act::KeyAsk(None, None));
                }
            });
        } else if s.keys_ui.removing == Some(k.id) {
            if k.in_use {
                // a refused key is offered only when there is nothing else
                let good = info.keys.iter().any(|o| o.id != k.id && o.state != KeyState::Refused);
                let only = if good { "" } else { " Google refused every other saved key." };
                style::body(ui, &format!("Remove \"{}\"? It is the key in use: choose which key Brian uses instead.{only}", k.name));
                ui.horizontal_wrapped(|ui| {
                    for o in info.keys.iter().filter(|o| o.id != k.id && (!good || o.state != KeyState::Refused)) {
                        if style::button(ui, &format!("Use {} and remove", o.name), Btn::Danger, None, true, None).clicked() {
                            acts.push(Act::KeyRemove(k.id, Some(o.id)));
                        }
                    }
                });
            } else {
                style::body(ui, &format!("Remove \"{}\"? Brian forgets this key.", k.name));
                if style::button(ui, "Yes, remove", Btn::Danger, None, true, None).clicked() {
                    acts.push(Act::KeyRemove(k.id, None));
                }
            }
            if style::button(ui, "Keep it", Btn::Secondary, None, true, None).clicked() {
                acts.push(Act::KeyAsk(None, None));
            }
        } else {
            ui.horizontal_wrapped(|ui| {
                let busy = matches!(&s.keys_ui.said, Some((_, Check::Busy(_))));
                if style::button(ui, "Check", Btn::Secondary, None, !busy, None).clicked() {
                    acts.push(Act::KeyCheckOne(k.id));
                }
                if !k.in_use && style::button(ui, "Use this key", Btn::Secondary, None, true, None).clicked() {
                    acts.push(Act::KeyUse(k.id));
                }
                if style::button(ui, "Rename", Btn::Quiet, None, true, None).clicked() {
                    acts.push(Act::KeyAsk(Some((k.id, k.name.clone())), None));
                }
                if info.keys.len() > 1 && style::button(ui, "Remove", Btn::Danger, None, true, None).clicked() {
                    acts.push(Act::KeyAsk(None, Some(k.id)));
                }
            });
        }
        if let Some((_, c)) = s.keys_ui.said.as_ref().filter(|x| x.0 == k.id) {
            status(ui, c);
        }
    });
}

/// The field for a new key. `another`: a list exists already, so the new one has a name of its own.
fn form(ui: &mut egui::Ui, s: &mut SetupUi, info: &Info, another: bool, acts: &mut Vec<Act>) {
    if small_button(ui, "Get a free key", true) {
        acts.push(Act::Open(setup::KEY_URL));
    }
    let w = ui.available_width().min(380.0);
    if another {
        let r = ui.add(egui::TextEdit::singleline(&mut s.keys_ui.name).hint_text("Name, for example Spare").desired_width(w));
        r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextInput, true, "Name of the key"));
    }
    let hint = if info.key_saved && !another { "A key is already saved" } else { "Paste your key here" };
    let edit = ui.add(egui::TextEdit::singleline(&mut s.key).password(!s.show_key).hint_text(hint).desired_width(w).margin(Vec2::new(view::S3, 8.0)));
    let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    let can = !s.key_check.busy() && (!s.key.trim().is_empty() || (info.key_saved && !another && !info.reopened));
    ui.horizontal_wrapped(|ui| {
        let go = if another { "Check and add" } else { "Check key" };
        if view::button(ui, go, view::Btn::Primary, None, can, None).clicked() || (enter && can) {
            acts.push(Act::CheckKey);
        }
        show_toggle(ui, &mut s.show_key);
        if another && small_button(ui, "Cancel", true) {
            acts.push(Act::CancelKey);
        }
    });
    muted(ui, setup::PRIVACY_LINE);
}

pub(super) fn draw(ui: &mut egui::Ui, s: &mut SetupUi, info: &Info, acts: &mut Vec<Act>) {
    match &info.in_use {
        Some(line) => style::body(ui, line),
        None => style::body(ui, "No key is saved."),
    }
    for k in &info.keys {
        one(ui, s, info, k, acts);
    }
    if info.keys.is_empty() {
        form(ui, s, info, false, acts);
    } else if s.keys_ui.adding {
        form(ui, s, info, true, acts);
    } else if small_button(ui, "Add key", true) {
        acts.push(Act::KeyAddOpen);
    }
    status(ui, &s.key_check);
    if !info.keys.is_empty() {
        style::muted(ui, keys::BACKUP_NOTE);
    }
}
