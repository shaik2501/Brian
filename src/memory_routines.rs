//! The two routine settings at the end of Settings > Memory: the replay switch and "Forget all routines".
use crate::style::{self, Btn};
use crate::view::SettingsCtx;
use egui::Ui;

pub fn settings_memory_routines(ui: &mut Ui, c: &mut SettingsCtx) {
    style::toggle_row(ui, "Replay saved routines when I repeat a typed command", "", &mut c.edit.routines_on);
    let id = egui::Id::new("forget_routines");
    let mut asking = ui.data_mut(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    style::row(ui, "Forget all routines", "Brian works the steps out again next time.", style::FIELD_W, |ui| {
        if asking {
            if style::button(ui, "Cancel", Btn::Secondary, None, true, None).clicked() {
                asking = false;
            }
            if style::button(ui, "Yes, forget", Btn::Danger, None, true, None).clicked() {
                crate::routines::save_to(&crate::routines::path(), &[]);
                asking = false;
            }
        } else if style::button(ui, "Forget all", Btn::Danger, None, true, None).clicked() {
            asking = true;
        }
    });
    ui.data_mut(|d| d.insert_temp(id, asking));
}
