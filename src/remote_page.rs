//! The Remote control page (only built with the `remote` feature; it has no sidebar entry in the released app).
use crate::view::{button, card, label_muted, pal::*, Btn, Icon, S1, S2, S3};
use egui::{Color32, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};

fn heading(ui: &mut Ui, title: &str, sub: &str) {
    ui.label(RichText::new(title).size(22.0).strong().color(TEXT()));
    label_muted(ui, sub);
    ui.add_space(S3);
}

// ---------------------------------------------------------------- Remote control

#[cfg(feature = "remote")]
#[derive(Clone, Default)]
pub struct RemoteView {
    pub running: bool,
    pub error: Option<String>,
    /// (QR text, seconds left) of the live code; None when there is none or it ran out
    pub code: Option<(String, u64)>,
    pub expired: bool,
    pub status: String,
    pub address: String,
    pub fingerprint: String,
    /// (id, name, paired, last used, online now)
    pub devices: Vec<(u64, String, String, String, bool)>,
    pub remote_job: Option<String>,
}

#[cfg(feature = "remote")]
pub enum RemoteAct {
    Toggle(bool),
    NewCode,
    Remove(u64),
    Rename(u64, String),
    Stop,
    TurnOff,
}

#[cfg(feature = "remote")]
fn qr(ui: &mut Ui, text: &str) {
    let Ok(code) = qrcode::QrCode::new(text.as_bytes()) else {
        label_muted(ui, "Could not draw the code.");
        return;
    };
    let n = code.width();
    let cells = code.to_colors();
    let px = 6.0;
    let quiet = 2.0;
    let side = (n as f32 + 2.0 * quiet) * px;
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 4.0, Color32::WHITE);
    for y in 0..n {
        for x in 0..n {
            if cells[y * n + x] == qrcode::Color::Dark {
                let r = Rect::from_min_size(rect.min + Vec2::new((x as f32 + quiet) * px, (y as f32 + quiet) * px), Vec2::splat(px));
                p.rect_filled(r, 0.0, Color32::BLACK);
            }
        }
    }
}

#[cfg(feature = "remote")]
pub fn remote_page(ui: &mut Ui, v: &RemoteView) -> Option<RemoteAct> {
    let mut act = None;
    heading(ui, "Remote control", "Send Brian a command from your phone, on your home Wi-Fi only. Off unless you turn it on.");
    egui::ScrollArea::vertical().id_salt("remote").auto_shrink([false, false]).show(ui, |ui| {
        ui.set_width(ui.available_width());
        card(RAISED(), Stroke::new(1.0, BORDER())).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let mut on = v.running;
            if ui.checkbox(&mut on, "Allow phone control").changed() {
                act = Some(RemoteAct::Toggle(on));
            }
            if let Some(e) = &v.error {
                ui.add_space(S1);
                ui.label(RichText::new(e).color(ERROR()).size(13.5));
            } else if !v.running {
                label_muted(ui, "Phone control is off. Nothing is listening.");
            }
            if let Some(j) = &v.remote_job {
                ui.add_space(S1);
                ui.label(RichText::new(format!("Running a command from {j}")).color(WARNING()));
                ui.horizontal(|ui| {
                    if button(ui, "Stop", Btn::Secondary, None, true, None).clicked() {
                        act = Some(RemoteAct::Stop);
                    }
                    if button(ui, "Turn off remote", Btn::Quiet, None, true, None).clicked() {
                        act = Some(RemoteAct::TurnOff);
                    }
                });
            }
        });
        if v.running {
            ui.add_space(S2);
            card(RAISED(), Stroke::new(1.0, BORDER())).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("Pair a phone").size(15.0).strong());
                match &v.code {
                    Some((payload, left)) => {
                        ui.add_space(S1);
                        ui.vertical_centered(|ui| qr(ui, payload));
                        ui.vertical_centered(|ui| {
                            ui.label(RichText::new(format!("Expires in {}:{:02}", left / 60, left % 60)).color(MUTED()));
                        });
                    }
                    None => {
                        label_muted(ui, if v.expired { "Code expired." } else { "No code yet." });
                    }
                }
                ui.add_space(S1);
                label_muted(ui, &v.status);
                if button(ui, "New QR code", Btn::Secondary, None, true, None).clicked() {
                    act = Some(RemoteAct::NewCode);
                }
            });
            ui.add_space(S2);
            card(RAISED(), Stroke::new(1.0, BORDER())).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("Connection").size(15.0).strong());
                label_muted(ui, &format!("Phone page: https://{} \u{b7} Home Wi-Fi only", v.address));
                ui.add_space(S1);
                label_muted(ui, "What to expect: the phone shows a one-time warning that the connection is not private, because Brian made its own certificate. Compare this fingerprint with the one in the phone's certificate details, then continue. Do not install any certificate.");
                ui.label(RichText::new(&v.fingerprint).monospace().size(12.0));
                ui.add_space(S1);
                label_muted(ui, "Windows Firewall may ask once whether Brian may listen. Allow it for private networks only. Brian never changes firewall rules itself.");
            });
        }
        ui.add_space(S2);
        card(RAISED(), Stroke::new(1.0, BORDER())).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Paired phones").size(15.0).strong());
            if v.devices.is_empty() {
                label_muted(ui, "No phone is paired.");
            }
            for (id, name, paired, last, online) in &v.devices {
                ui.horizontal(|ui| {
                    // a painted circle (a font glyph can draw as an empty box)
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                    if *online {
                        ui.painter().circle_filled(rect.center(), 5.0, SUCCESS());
                    } else {
                        ui.painter().circle_stroke(rect.center(), 4.5, egui::Stroke::new(1.5, MUTED()));
                    }
                    ui.label(RichText::new(name).strong());
                    if *online {
                        label_muted(ui, "Online now");
                    }
                });
                ui.horizontal(|ui| {
                    let key = egui::Id::new(("remote-rename", *id));
                    let mut text = ui.data_mut(|d| d.get_temp::<String>(key)).unwrap_or_else(|| name.clone());
                    ui.add(egui::TextEdit::singleline(&mut text).desired_width(180.0).char_limit(40));
                    let changed = text.trim() != name && !text.trim().is_empty();
                    if button(ui, "Rename", Btn::Quiet, None, changed, None).clicked() {
                        act = Some(RemoteAct::Rename(*id, text.trim().to_string()));
                        ui.data_mut(|d| d.remove::<String>(key));
                    } else {
                        ui.data_mut(|d| d.insert_temp(key, text));
                    }
                });
                label_muted(ui, &format!("Paired {paired}. Last used {last}."));
                if button(ui, "Remove", Btn::Quiet, None, true, None).clicked() {
                    act = Some(RemoteAct::Remove(*id));
                }
                ui.add_space(S1);
            }
        });
    });
    act
}
