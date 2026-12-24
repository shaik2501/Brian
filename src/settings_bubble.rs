//! Settings > Bubble & cursor as rows. Every change takes effect and is saved at once.
use crate::settings_parts as parts;
use crate::style;
use crate::view::{SAct, SettingsCtx};
use egui::Ui;

pub fn section(ui: &mut Ui, c: &mut SettingsCtx, acts: &mut Vec<SAct>) {
    if parts::switch_row(ui, "Show the floating Brian bubble", "Click it to open Brian, double-click to talk, right-click for the menu. Brian never clicks it.", c.bubble_on, true) {
        acts.push(SAct::BubbleToggled);
    }
    if parts::switch_row(ui, "Show Brian's cursor", "Until Brian is closed.", c.show_cursor, true) {
        acts.push(SAct::CursorToggled);
    }
    let e = &mut *c.edit;
    let before = e.cursor_mode.clone();
    style::row(ui, "Cursor mode", "\"Use my mouse\" moves your own pointer instead of showing a second one.", style::FIELD_W, |ui| {
        style::dropdown(ui, "cursor_mode", if e.cursor_mode == "real" { "Use my mouse" } else { "Own cursor" }, style::FIELD_W - style::S6, |ui| {
            ui.selectable_value(&mut e.cursor_mode, "own".to_string(), "Own cursor");
            ui.selectable_value(&mut e.cursor_mode, "real".to_string(), "Use my mouse");
        });
    });
    if e.cursor_mode != before {
        acts.push(SAct::SectionChanged);
    }
}

/// The stored settings Memory and this section change. Nothing else is taken from the page.
pub fn apply(edit: &crate::settings::Settings, live: &mut crate::settings::Settings) {
    live.memory_on = edit.memory_on;
    live.memory_episodes = edit.memory_episodes;
    live.extract_facts = edit.extract_facts;
    live.routines_on = edit.routines_on;
    live.cursor_mode = edit.cursor_mode.clone();
}
