//! The page names and icons, and the Usage and Remote control pages (no longer in the sidebar). Light or dark through `pal`.
use crate::usage::{Counts, Store};
use crate::view::{button, card, label_muted, pal::*, Btn, Icon, S1, S2, S3};
use egui::{Color32, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Home,
    Activity,
    Usage,
    #[cfg(feature = "remote")]
    Remote,
    Setup,
    Settings,
}

impl Page {
    #[cfg(feature = "remote")]
    pub const TOP: [Page; 4] = [Page::Home, Page::Activity, Page::Usage, Page::Remote];
    #[cfg(not(feature = "remote"))]
    pub const TOP: [Page; 3] = [Page::Home, Page::Activity, Page::Usage];
    pub fn label(&self) -> &'static str {
        match self {
            Page::Home => "Home",
            Page::Activity => "Activity",
            Page::Usage => "Usage",
            #[cfg(feature = "remote")]
            Page::Remote => "Remote control",
            Page::Setup => "Setup",
            Page::Settings => "Settings",
        }
    }
    pub fn icon(&self) -> SideIcon {
        match self {
            Page::Home => SideIcon::Home,
            Page::Activity => SideIcon::List,
            Page::Usage => SideIcon::Chart,
            #[cfg(feature = "remote")]
            Page::Remote => SideIcon::Phone,
            Page::Setup => SideIcon::Steps,
            Page::Settings => SideIcon::Base(Icon::Gear),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum SideIcon {
    Home,
    List,
    Chart,
    Phone,
    Steps,
    Collapse,
    Expand,
    Base(Icon),
}

pub(crate) fn side_icon(p: &egui::Painter, ic: SideIcon, c: Pos2, r: f32, col: Color32) {
    let st = Stroke::new((r * 0.17).max(1.5), col);
    if ic == SideIcon::Steps {
        // a short checklist: two ticks and two lines
        for dy in [-0.45f32, 0.45] {
            let y = c.y + dy * r;
            p.add(egui::Shape::line(vec![Pos2::new(c.x - 0.9 * r, y), Pos2::new(c.x - 0.6 * r, y + 0.3 * r), Pos2::new(c.x - 0.15 * r, y - 0.3 * r)], st));
            p.line_segment([Pos2::new(c.x + 0.15 * r, y), Pos2::new(c.x + 0.9 * r, y)], st);
        }
        return;
    }
    let l = |a: (f32, f32), b: (f32, f32)| p.line_segment([Pos2::new(c.x + a.0 * r, c.y + a.1 * r), Pos2::new(c.x + b.0 * r, c.y + b.1 * r)], st);
    match ic {
        SideIcon::Base(i) => crate::view::icon(p, i, c, r, col),
        SideIcon::Steps => {}
        SideIcon::Collapse => {
            l((0.35, -0.6), (-0.3, 0.0));
            l((-0.3, 0.0), (0.35, 0.6));
        }
        SideIcon::Expand => {
            l((-0.35, -0.6), (0.3, 0.0));
            l((0.3, 0.0), (-0.35, 0.6));
        }
        SideIcon::Phone => {
            l((-0.45, -0.85), (0.45, -0.85));
            l((-0.45, 0.85), (0.45, 0.85));
            l((-0.45, -0.85), (-0.45, 0.85));
            l((0.45, -0.85), (0.45, 0.85));
            l((-0.12, 0.62), (0.12, 0.62));
        }
        SideIcon::Home => {
            l((-0.8, 0.1), (0.0, -0.7));
            l((0.0, -0.7), (0.8, 0.1));
            l((-0.55, 0.0), (-0.55, 0.75));
            l((0.55, 0.0), (0.55, 0.75));
            l((-0.55, 0.75), (0.55, 0.75));
        }
        SideIcon::List => {
            for y in [-0.5, 0.0, 0.5] {
                l((-0.7, y), (-0.45, y));
                l((-0.15, y), (0.75, y));
            }
        }
        SideIcon::Chart => {
            l((-0.7, 0.7), (0.75, 0.7));
            l((-0.45, 0.6), (-0.45, 0.0));
            l((0.0, 0.6), (0.0, -0.5));
            l((0.45, 0.6), (0.45, -0.2));
        }
    }
}

/// The line at the bottom of the sidebar.
pub fn footer_line(engine: &str, used: u64, limit: u32) -> String {
    footer(engine, used, limit, false).0
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Level {
    Normal,
    Amber,
    Red,
}

/// The sidebar footer and its colour: amber from 80 % of the daily limit, red at 100 %.
pub fn footer(engine: &str, used: u64, limit: u32, backup: bool) -> (String, Level) {
    if engine == "local" {
        return ("Using local model".into(), Level::Normal);
    }
    if limit > 0 && used >= limit as u64 {
        return (if backup { "Gemini limit reached, using local model".into() } else { format!("Gemini limit reached: {used} / {limit}") }, Level::Red);
    }
    let lvl = if limit > 0 && used * 100 >= limit as u64 * 80 { Level::Amber } else { Level::Normal };
    (format!("Gemini today: {used} / {limit}"), lvl)
}

/// "1 request", "2 requests".
pub fn plural(n: u64, one: &str) -> String {
    if n == 1 { format!("{n} {one}") } else { format!("{n} {one}s") }
}

// ---------------------------------------------------------------- shared bits

fn heading(ui: &mut Ui, title: &str, sub: &str) {
    ui.label(RichText::new(title).size(22.0).strong().color(TEXT()));
    label_muted(ui, sub);
    ui.add_space(S3);
}

pub fn bar(ui: &mut Ui, frac: f32, col: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width().min(420.0), 8.0), Sense::hover());
    ui.painter().rect_filled(rect, 4.0, BORDER());
    let mut f = rect;
    f.set_width(rect.width() * frac.clamp(0.0, 1.0));
    ui.painter().rect_filled(f, 4.0, col);
}

fn fmt_n(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1e6)
    } else if n >= 10_000 {
        format!("{:.0}k", n as f64 / 1e3)
    } else {
        n.to_string()
    }
}

// ---------------------------------------------------------------- Usage

pub struct UsageView<'a> {
    pub store: &'a Store,
    pub today: String,
    pub month: String,
    pub per_minute: usize,
    pub rpm: u32,
    pub rpd: u32,
    pub last_429: Option<String>,
    pub engine: &'a str,
    pub mem: crate::memmon::Snapshot,
}

pub enum UsageAct {
    SaveLimits(u32, u32),
}

pub fn usage_page(ui: &mut Ui, v: &UsageView, limits: &mut (u32, u32)) -> Option<UsageAct> {
    let mut act = None;
    heading(ui, "Usage", "What Brian has used of Gemini. Google sets the limits per project; AI Studio shows yours, so they are editable here.");
    egui::ScrollArea::vertical().id_salt("usage").auto_shrink([false, false]).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let today = v.store.today(&v.today);
        card(RAISED(), Stroke::new(1.0, BORDER())).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Today").size(15.0).strong());
            if today.is_empty() {
                label_muted(ui, "No Gemini requests yet today.");
            }
            for (m, c) in &today {
                ui.add_space(S1);
                ui.label(RichText::new(m).size(14.0));
                bar(ui, c.requests as f32 / v.rpd.max(1) as f32, if c.requests * 100 >= v.rpd as u64 * 80 { WARNING() } else { ACCENT() });
                label_muted(ui, &format!("{} of {} requests, {} left. Tokens: {} ({} in, {} out, {} thinking).", c.requests, v.rpd, crate::usage::left_today(c.requests, v.rpd), fmt_n(c.total), fmt_n(c.prompt), fmt_n(c.output), fmt_n(c.thinking)));
            }
            let local = v.store.local.get(&v.today).copied().unwrap_or(0);
            ui.add_space(S1);
            ui.label(RichText::new("Local model (free)").size(14.0));
            label_muted(ui, &format!("{} today. They count no Gemini tokens.", plural(local, "request")));
        });
        ui.add_space(S2);
        card(RAISED(), Stroke::new(1.0, BORDER())).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Right now").size(15.0).strong());
            bar(ui, v.per_minute as f32 / v.rpm.max(1) as f32, if v.per_minute as u32 * 100 >= v.rpm * 80 { WARNING() } else { ACCENT() });
            label_muted(ui, &format!("{} of {} requests in the last minute.", v.per_minute, v.rpm));
            match &v.last_429 {
                Some(t) => label_muted(ui, &format!("The last \"too many requests\" answer from Google was at {t}.")),
                None => label_muted(ui, "Google has not turned a request down."),
            }
        });
        ui.add_space(S2);
        card(RAISED(), Stroke::new(1.0, BORDER())).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Memory").size(15.0).strong());
            if v.mem.gpu_known {
                bar(ui, v.mem.gpu_used_mb as f32 / v.mem.gpu_total_mb.max(1) as f32, if v.mem.gpu_used_mb * 100 >= v.mem.gpu_total_mb * 90 { WARNING() } else { ACCENT() });
                label_muted(ui, &format!("Graphics memory: {} of {} MB in use.", v.mem.gpu_used_mb, v.mem.gpu_total_mb));
            } else {
                label_muted(ui, "Graphics memory: not readable on this computer.");
            }
            let used = v.mem.ram_total_mb.saturating_sub(v.mem.ram_free_mb);
            bar(ui, used as f32 / v.mem.ram_total_mb.max(1) as f32, if v.mem.ram_free_mb < crate::memguard::LOW_RAM_MB { WARNING() } else { ACCENT() });
            label_muted(ui, &format!("Memory: {} of {} MB in use, {} MB free.", used, v.mem.ram_total_mb, v.mem.ram_free_mb));
            label_muted(ui, "Before the local model or a helper loads, Brian checks there is room, frees its own idle parts first, and never closes your apps. Turn this off in Settings > Voice (Check memory before loading models).");
        });
        ui.add_space(S2);
        let month = v.store.month(&v.month);
        card(RAISED(), Stroke::new(1.0, BORDER())).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("This month").size(15.0).strong());
            if month.is_empty() {
                label_muted(ui, "Nothing yet this month.");
            }
            for (m, c) in &month {
                label_muted(ui, &format!("{m}: {}, {}", plural(c.requests, "request"), plural(c.total, "token")));
            }
            let total: Counts = month.values().fold(Counts::default(), |mut a, c| {
                a.requests += c.requests;
                a.total += c.total;
                a
            });
            if month.len() > 1 {
                label_muted(ui, &format!("All models: {}, {}", plural(total.requests, "request"), plural(total.total, "token")));
            }
        });
        ui.add_space(S2);
        card(RAISED(), Stroke::new(1.0, BORDER())).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Limits").size(15.0).strong());
            label_muted(ui, "The free tier is about 15 per minute and 500 per day for gemini-3.1-flash-lite. Change these to what AI Studio shows for your project.");
            ui.horizontal(|ui| {
                ui.label("Per minute");
                ui.add(egui::DragValue::new(&mut limits.0).range(1..=100_000));
                ui.label("Per day");
                ui.add(egui::DragValue::new(&mut limits.1).range(1..=10_000_000));
                if button(ui, "Save limits", Btn::Secondary, None, true, None).clicked() {
                    act = Some(UsageAct::SaveLimits(limits.0, limits.1));
                }
            });
            if v.engine == "local" {
                label_muted(ui, "Local mode is on: nothing is sent to Gemini.");
            }
        });
    });
    act
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_footer_line() {
        assert_eq!(footer_line("gemini", 37, 500), "Gemini today: 37 / 500");
        assert_eq!(footer_line("local", 37, 500), "Using local model");
        assert_eq!(footer_line("gemini_then_local", 0, 500), "Gemini today: 0 / 500");
    }

    #[test]
    fn the_collapse_choice_is_saved() {
        let mut s = crate::settings::Settings::default();
        assert!(!s.sidebar_collapsed);
        s.sidebar_collapsed = true;
        let t = toml::to_string(&s).unwrap();
        assert!(crate::settings::Settings::from_toml(&t).unwrap().sidebar_collapsed);
        assert_eq!(crate::settings::Settings::default().appearance, "light", "light is the default");
    }

    #[test]
    fn every_open_settings_path_lands_on_the_settings_page() {
        assert_eq!(page_for_open_settings(), Page::Settings);
        assert_eq!(Page::TOP.iter().chain([Page::Setup, Page::Settings].iter()).count(), if cfg!(feature = "remote") { 6 } else { 5 });
        assert_eq!(Page::Settings.label(), "Settings");
    }
}

/// The page the gear button, the tray and every old "open Settings" path go to.
pub fn page_for_open_settings() -> Page {
    Page::Settings
}

#[cfg(test)]
mod more_tests {
    use super::*;
    #[test]
    fn plurals_and_footer_levels() {
        assert_eq!(plural(1, "request"), "1 request");
        assert_eq!(plural(0, "step"), "0 steps");
        assert_eq!(plural(2, "token"), "2 tokens");
        assert_eq!(footer("gemini", 399, 500, false).1, Level::Normal);
        assert_eq!(footer("gemini", 400, 500, false).1, Level::Amber);
        assert_eq!(footer("gemini", 500, 500, true), ("Gemini limit reached, using local model".to_string(), Level::Red));
        assert_eq!(footer("local", 900, 500, false).1, Level::Normal);
    }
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
