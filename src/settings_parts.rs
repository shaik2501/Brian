//! Small parts shared by the Settings sections that are rows, lists and forms.
use crate::style::{self, pal::*, Btn};
use egui::{RichText, Sense, Ui};

/// The head of a page opened from a section: Back, then its name. True when Back was pressed.
pub fn back(ui: &mut Ui, title: &str) -> bool {
    let mut back = false;
    ui.horizontal_wrapped(|ui| {
        back = style::button(ui, "Back", Btn::Secondary, None, true, None).clicked();
        ui.add_space(style::S2);
        let t = style::strong(ui, title, style::T_CARD);
        ui.label(t);
    });
    ui.add_space(style::S2);
    back
}

/// A toggle row that can be greyed out. True when it changed.
pub fn switch_row(ui: &mut Ui, name: &str, line: &str, on: &mut bool, enabled: bool) -> bool {
    let before = *on;
    let mut state = *on;
    let clicked = style::row(ui, name, line, style::ICON_CIRCLE, |ui| {
        style::toggle(ui, &mut state, name, enabled);
    });
    if clicked && enabled {
        state = !state;
    }
    *on = state;
    before != state
}

/// One entry of a long list: closed it shows its title and one line, "More details" opens the rest.
pub fn entry(ui: &mut Ui, title: &str, line: &str, open: bool, body: impl FnOnce(&mut Ui)) -> bool {
    let mut flip = false;
    style::tile(ui, |ui| {
        ui.set_width(ui.available_width());
        let t = style::strong(ui, title, style::T_BODY);
        flip = ui.add(egui::Label::new(t).wrap().sense(Sense::click())).clicked();
        if !line.is_empty() {
            style::muted(ui, line);
        }
        if open {
            ui.add_space(style::S1);
            body(ui);
            ui.add_space(style::S1);
        }
        flip |= style::more_link(ui, open);
    });
    flip
}

/// A form field: its question above, then the box.
pub fn input(ui: &mut Ui, label: &str, value: &mut String, hint: &str, rows: usize, password: bool) {
    if !label.is_empty() {
        ui.add(egui::Label::new(style::strong(ui, label, style::T_BODY)).wrap());
    }
    let edit = if rows > 1 { egui::TextEdit::multiline(value).desired_rows(rows) } else { egui::TextEdit::singleline(value).password(password) };
    let r = ui.add(edit.hint_text(hint).desired_width(f32::INFINITY).margin(egui::Vec2::new(style::S3, style::S2)));
    let name = if label.is_empty() { hint } else { label };
    r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextInput, true, name));
    ui.add_space(style::S1);
}

/// A warning sentence that wraps.
pub fn warn(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(style::T_MUTED).color(WARNING())).wrap());
}

/// A sub-heading inside a section.
pub fn head(ui: &mut Ui, text: &str) {
    ui.add_space(style::S4);
    let t = style::strong(ui, text, style::T_CARD);
    ui.add(egui::Label::new(t).wrap());
}
