//! The Setup page of a finished setup: one compact card per part, required ones first, each opening in place.
use super::*;
use crate::home::{Mark, Part};
use crate::style::{self, Btn, Tone};

/// The optional parts start here.
const OPTIONAL: usize = 4;
const BUTTON_W: f32 = crate::style::BUTTON_H * 5.0;
pub(super) const VOICE_ROW: usize = 6;

fn short(i: usize) -> &'static str {
    ["Lets Brian see the screen and decide.", "Turns your voice into text here.", "So you can talk to Brian.", "Say \"Brian\" to start.", "Finds files by name at once.", "Helps Brian find memories by meaning. Uses Ollama on this computer.", "Says replies out loud."][i]
}

fn still_works(i: usize) -> &'static str {
    match i {
        4 => "Brian still finds files, only more slowly.",
        5 => "Brian still remembers, by matching words.",
        _ => "Brian still shows its replies as text.",
    }
}

fn what_to_do(i: usize) -> &'static str {
    match i {
        0 => "Check the key again, or change it.",
        1 => "Check again. If it still fails, set speech up again.",
        2 => "Test the microphone and say a few words.",
        3 => "Check again, which offers the download if a file is gone.",
        4 => "Put everything.exe and es.exe in Brian's tools folder, then check again.",
        5 => "Start Ollama with the memory model, then check again.",
        _ => "Open the voice settings.",
    }
}

fn icon_of(i: usize) -> view::Icon {
    [view::Icon::Gear, view::Icon::Ear, view::Icon::Mic, view::Icon::Ear, view::Icon::Info, view::Icon::Dots, view::Icon::Speaker][i]
}

pub(super) fn mark(state: &State) -> Mark {
    match state {
        State::Working | State::Noted(_) => Mark::Working,
        State::Attention(_) => Mark::Attention,
        State::NotSetUp => Mark::NotSetUp,
        State::NotChecked => Mark::NotChecked,
    }
}

/// The same rows as Home's list.
pub(super) fn parts(rows: &[Row]) -> Vec<Part> {
    rows.iter()
        .enumerate()
        .map(|(i, r)| {
            let reason = match &r.state {
                State::Attention(why) => why.to_string(),
                _ => String::new(),
            };
            Part { row: i, name: if i == 4 { "File search" } else { r.name }, mark: mark(&r.state), reason, optional: i >= OPTIONAL }
        })
        .collect()
}

pub(super) fn summary(rows: &[Row]) -> String {
    let parts = parts(rows);
    let bad = parts.iter().filter(|p| p.mark == Mark::Attention).count();
    let mut s = crate::home::summary(&parts);
    match bad {
        0 => {}
        1 => s.push_str(". 1 needs attention"),
        n => s.push_str(&format!(". {n} need attention")),
    }
    s
}

/// The label of a part's one main button, and what it does.
fn main_button(i: usize, row: &Row) -> (String, Act) {
    if i == VOICE_ROW {
        return ("Open voice settings".into(), Act::OpenVoice);
    }
    if row.state == State::NotSetUp {
        return (format!("Set up {}", row.name.to_lowercase()), Act::Open2(i));
    }
    match i {
        0 => ("Change key".into(), Act::Open2(i)),
        1 => ("Change speech".into(), Act::Open2(i)),
        2 => ("Test microphone".into(), Act::Open2(i)),
        _ => ("Check again".into(), Act::CheckRow(i)),
    }
}

/// Is a part's card open: one needing attention opens by itself; a click flips it.
pub(super) fn is_open(row: &Row, flipped: bool) -> bool {
    matches!(row.state, State::Attention(_)) != flipped
}

fn part(ui: &mut egui::Ui, s: &SetupUi, i: usize, row: &Row, acts: &mut Vec<Act>) {
    let optional = i >= OPTIONAL;
    let open = is_open(row, s.flipped.contains(&i));
    let tone = match mark(&row.state) {
        Mark::Attention if optional => Tone::Peach,
        m => m.tone(),
    };
    let label = main_button(i, row).0;
    style::card_frame().inner_margin(egui::Margin::symmetric(style::S3 as i8, style::S2 as i8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let narrow = ui.available_width() < style::SECTIONS_NARROW;
        let right = |ui: &mut egui::Ui, acts: &mut Vec<Act>| {
            if style::button(ui, &label, if mark(&row.state) == Mark::Attention && !optional { Btn::Primary } else { Btn::Secondary }, None, true, Some(BUTTON_W)).clicked() {
                acts.push(main_button(i, row).1);
            }
            style::pill(ui, mark(&row.state).word(), tone);
        };
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(style::BUTTON_H), egui::Sense::hover());
            style::circle_icon(ui.painter(), r.center(), style::BUTTON_H, TILE(), TEXT(), icon_of(i));
            let taken = if narrow { style::ZERO } else { BUTTON_W + style::FIELD_W / 2.0 + style::S6 };
            let w = (ui.available_width() - taken).max(style::ICON_CIRCLE);
            let text = ui.allocate_ui_with_layout(Vec2::new(w, style::BUTTON_H), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_width(w);
                ui.spacing_mut().item_spacing.y = style::ZERO;
                ui.style_mut().interaction.selectable_labels = false;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = style::S2;
                    style::heading(ui, row.name, style::T_CARD);
                    if let Some(t) = &row.checked {
                        ui.add(egui::Label::new(RichText::new(format!("Checked {t}")).size(style::T_MUTED).color(MUTED())).truncate());
                    }
                });
                let line = if row.state == State::NotChecked { "Not checked yet" } else { short(i) };
                ui.add(egui::Label::new(RichText::new(line).size(style::T_MUTED).color(MUTED())).wrap());
            });
            let says = format!("{} details", row.name);
            let r = ui.interact(text.response.rect, ui.id().with(("part", i)), egui::Sense::click());
            r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, says.clone()));
            if r.has_focus() {
                ui.painter().rect_stroke(r.rect, style::R_CTRL, egui::Stroke::new(style::S1 / 2.0, ACCENT()), egui::StrokeKind::Outside);
            }
            if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                acts.push(Act::Flip(i));
            }
            if !narrow {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| right(ui, acts));
            }
        });
        if narrow {
            ui.horizontal_wrapped(|ui| right(ui, acts));
        }
        if !open {
            return;
        }
        ui.add_space(style::S1);
        style::tile(ui, |ui| {
            ui.set_width(ui.available_width());
            style::body(ui, &row.state.words());
            if matches!(row.state, State::Attention(_)) {
                style::muted(ui, what_to_do(i));
                if optional {
                    style::muted(ui, still_works(i));
                }
            }
            if i != VOICE_ROW && row.state != State::NotSetUp {
                ui.horizontal_wrapped(|ui| {
                    if i != 2 && !matches!(main_button(i, row).1, Act::CheckRow(_)) && style::button(ui, "Check again", Btn::Secondary, None, true, None).clicked() {
                        acts.push(Act::CheckRow(i));
                    }
                    if matches!(i, 3..=5) && style::button(ui, "Open this step", Btn::Secondary, None, true, None).clicked() {
                        acts.push(Act::Open2(i));
                    }
                });
            }
        });
    });
}

pub(super) fn draw(ui: &mut egui::Ui, s: &SetupUi, info: &Info) -> Vec<Act> {
    let mut acts = Vec::new();
    ui.spacing_mut().item_spacing.y = style::GAP;
    style::heading_bar(ui, "Setup", |ui| {
        if style::button(ui, "Check all", Btn::Primary, Some(view::Icon::Check), true, None).clicked() {
            acts.push(Act::CheckAll);
        }
    });
    style::content(ui, |ui| {
        if let Some(n) = s.notice {
            status(ui, &Check::Failed(n.to_string(), Fix::None));
        }
        egui::ScrollArea::vertical().id_salt("setup-overview").auto_shrink([false, false]).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = style::S2;
            style::body(ui, &summary(&info.rows));
            for (i, row) in info.rows.iter().enumerate() {
                if i == OPTIONAL {
                    ui.add_space(style::S1);
                    style::heading(ui, "Optional", style::T_SECTION);
                }
                part(ui, s, i, row, &mut acts);
            }
            style::muted(ui, "Checking the key uses one request. The microphone is tested only when you press Test.");
        });
    });
    acts
}
