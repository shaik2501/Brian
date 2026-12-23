//! Brian's interface: theme, icons, buttons and every screen as a pure function of plain data.
//! `ui.rs` owns the state and feeds these; `--ui-preview` renders the same functions offscreen.

use crate::perms::{Allowed, PermMode};
use crate::settings::Settings;
use crate::tts::{self, VoiceInfo};
use egui::{Color32, FontFamily, FontId, Pos2, Rect, Response, RichText, Sense, Stroke, TextStyle, Ui, Vec2};

/// The dark palette (the original): the floating speech box keeps it, whatever the app theme is.
pub mod dark {
    use egui::Color32;
    pub const BG: Color32 = Color32::from_rgb(0x14, 0x17, 0x1C);
    pub const PANEL: Color32 = Color32::from_rgb(0x1A, 0x1E, 0x25);
    pub const RAISED: Color32 = Color32::from_rgb(0x22, 0x28, 0x32);
    pub const HOVER: Color32 = Color32::from_rgb(0x2A, 0x32, 0x3F);
    pub const BORDER: Color32 = Color32::from_rgb(0x3A, 0x42, 0x52);
    pub const TEXT: Color32 = Color32::from_rgb(0xEA, 0xEE, 0xF5);
    pub const MUTED: Color32 = Color32::from_rgb(0xA3, 0xAC, 0xBD);
    pub const ACCENT: Color32 = Color32::from_rgb(0x7F, 0xA6, 0xF5);
    pub const ACCENT_HOVER: Color32 = Color32::from_rgb(0x9C, 0xBA, 0xF8);
    pub const ACCENT_PRESSED: Color32 = Color32::from_rgb(0x4C, 0x7D, 0xEB);
    pub const ACCENT_DEEP: Color32 = Color32::from_rgb(0x18, 0x53, 0xCF);
    pub const ON_ACCENT: Color32 = Color32::from_rgb(0x0C, 0x12, 0x1E);
    pub const RECORD: Color32 = Color32::from_rgb(0xB9, 0x47, 0x3C);
    pub const SUCCESS: Color32 = Color32::from_rgb(0x74, 0xC2, 0x8A);
    pub const WARNING: Color32 = Color32::from_rgb(0xE0, 0xB0, 0x5A);
    pub const ERROR: Color32 = Color32::from_rgb(0xEF, 0x8D, 0x80);
    pub const SHADOW: Color32 = Color32::from_rgba_premultiplied(0x07, 0x08, 0x0A, 0x99);
}

/// The palette of the app windows: light (warm off-white) by default, dark as a choice. One calm accent, muted
/// status colours, no gradients or glow. Text on the accent is AA contrast.
#[allow(non_snake_case)]
pub mod pal {
    use egui::Color32;
    use std::sync::atomic::{AtomicBool, Ordering};

    static LIGHT: AtomicBool = AtomicBool::new(true);
    pub fn set_light(on: bool) {
        LIGHT.store(on, Ordering::Relaxed);
    }
    pub fn is_light() -> bool {
        LIGHT.load(Ordering::Relaxed)
    }
    fn pick(light: Color32, dark: Color32) -> Color32 {
        if is_light() { light } else { dark }
    }
    const fn c(r: u8, g: u8, b: u8) -> Color32 {
        Color32::from_rgb(r, g, b)
    }
    /// window background
    pub fn BG() -> Color32 { pick(c(0xF6, 0xF4, 0xEF), super::dark::BG) }
    /// sidebar and quiet panels
    pub fn PANEL() -> Color32 { pick(c(0xEF, 0xEC, 0xE5), super::dark::PANEL) }
    /// cards and controls
    pub fn RAISED() -> Color32 { pick(c(0xFF, 0xFF, 0xFF), super::dark::RAISED) }
    pub fn HOVER() -> Color32 { pick(c(0xEA, 0xE7, 0xDF), super::dark::HOVER) }
    pub fn BORDER() -> Color32 { pick(c(0xE4, 0xE1, 0xDA), super::dark::BORDER) }
    pub fn TEXT() -> Color32 { pick(c(0x22, 0x21, 0x1F), super::dark::TEXT) }
    pub fn MUTED() -> Color32 { pick(c(0x66, 0x63, 0x5D), super::dark::MUTED) }
    pub fn ACCENT() -> Color32 { pick(c(0x3F, 0x6F, 0xB5), super::dark::ACCENT) }
    pub fn ACCENT_HOVER() -> Color32 { pick(c(0x35, 0x5F, 0x9E), super::dark::ACCENT_HOVER) }
    pub fn ACCENT_PRESSED() -> Color32 { pick(c(0x2D, 0x52, 0x88), super::dark::ACCENT_PRESSED) }
    pub fn ACCENT_DEEP() -> Color32 { pick(c(0x2D, 0x52, 0x88), super::dark::ACCENT_DEEP) }
    pub fn ON_ACCENT() -> Color32 { pick(c(0xFF, 0xFF, 0xFF), super::dark::ON_ACCENT) }
    pub fn RECORD() -> Color32 { pick(c(0xB3, 0x41, 0x2F), super::dark::RECORD) }
    pub fn SUCCESS() -> Color32 { pick(c(0x28, 0x72, 0x47), super::dark::SUCCESS) }
    pub fn WARNING() -> Color32 { pick(c(0x94, 0x59, 0x0B), super::dark::WARNING) }
    pub fn ERROR() -> Color32 { pick(c(0xB3, 0x41, 0x2F), super::dark::ERROR) }
    pub fn SHADOW() -> Color32 { pick(Color32::from_rgba_premultiplied(0, 0, 0, 0x16), super::dark::SHADOW) }
    /// A quiet tint for the current sidebar item and hover rows.
    pub fn TINT() -> Color32 { pick(c(0xE3, 0xEA, 0xF4), c(0x24, 0x2E, 0x42)) }
    /// A deeper panel for hover on the sidebar.
    pub fn PANEL_HOVER() -> Color32 { pick(c(0xE8, 0xE4, 0xDB), c(0x1D, 0x22, 0x2A)) }

    /// Windows' own choice (apps theme): true = light.
    pub fn system_is_light() -> bool {
        use windows::core::w;
        use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
        let mut v: u32 = 1;
        let mut n = 4u32;
        unsafe {
            let r = RegGetValueW(HKEY_CURRENT_USER, w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"), w!("AppsUseLightTheme"), RRF_RT_REG_DWORD, None, Some(&mut v as *mut u32 as *mut _), Some(&mut n));
            if r.is_err() { true } else { v != 0 }
        }
    }

    /// "light", "dark" or "system" as the palette to use.
    pub fn choose(appearance: &str) {
        set_light(match appearance {
            "dark" => false,
            "system" => system_is_light(),
            _ => true,
        });
    }
}
use pal::*;

/// Spacing and radius scale.
pub const S1: f32 = 4.0;
pub const S2: f32 = 8.0;
pub const S3: f32 = 12.0;
pub const S4: f32 = 16.0;
pub const S6: f32 = 24.0;
pub const R_CTRL: f32 = 8.0;
pub const R_CARD: f32 = 12.0;

pub fn apply_theme(ctx: &egui::Context) {
    let mut v = if pal::is_light() { egui::Visuals::light() } else { egui::Visuals::dark() };
    v.override_text_color = None;
    v.panel_fill = BG();
    v.window_fill = PANEL();
    v.extreme_bg_color = BG();
    v.faint_bg_color = PANEL();
    v.window_stroke = Stroke::new(1.0, BORDER());
    v.window_corner_radius = egui::CornerRadius::same(R_CARD as u8);
    v.menu_corner_radius = egui::CornerRadius::same(R_CTRL as u8);
    v.window_shadow = egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: SHADOW() };
    v.popup_shadow = egui::Shadow { offset: [0, 4], blur: 16, spread: 0, color: SHADOW() };
    v.selection.bg_fill = Color32::from_rgba_unmultiplied(ACCENT().r(), ACCENT().g(), ACCENT().b(), 89);
    v.selection.stroke = Stroke::new(2.0, ACCENT_HOVER()); // keyboard focus ring
    v.hyperlink_color = ACCENT();
    v.warn_fg_color = WARNING();
    v.error_fg_color = ERROR();
    let r = egui::CornerRadius::same(R_CTRL as u8);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = PANEL();
    w.noninteractive.bg_stroke = Stroke::new(1.0, BORDER());
    w.noninteractive.fg_stroke = Stroke::new(1.0, TEXT());
    w.noninteractive.corner_radius = r;
    w.inactive.bg_fill = RAISED();
    w.inactive.weak_bg_fill = RAISED();
    w.inactive.bg_stroke = Stroke::new(1.0, BORDER());
    w.inactive.fg_stroke = Stroke::new(1.0, TEXT());
    w.inactive.corner_radius = r;
    w.hovered.bg_fill = HOVER();
    w.hovered.weak_bg_fill = HOVER();
    w.hovered.bg_stroke = Stroke::new(1.0, MUTED());
    w.hovered.fg_stroke = Stroke::new(1.0, TEXT());
    w.hovered.corner_radius = r;
    w.active.bg_fill = BORDER();
    w.active.weak_bg_fill = BORDER();
    w.active.bg_stroke = Stroke::new(1.0, ACCENT());
    w.active.fg_stroke = Stroke::new(1.0, TEXT());
    w.active.corner_radius = r;
    w.open.bg_fill = RAISED();
    w.open.weak_bg_fill = RAISED();
    w.open.corner_radius = r;
    ctx.set_visuals(v);
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = Vec2::new(S2, S2);
        s.spacing.button_padding = Vec2::new(S3, 7.0);
        s.spacing.interact_size.y = 32.0;
        s.spacing.text_edit_width = 240.0;
        s.spacing.slider_width = 200.0;
        s.text_styles = [
            (TextStyle::Heading, FontId::new(20.0, FontFamily::Proportional)),
            (TextStyle::Body, FontId::new(14.5, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(14.5, FontFamily::Proportional)),
            (TextStyle::Small, FontId::new(13.0, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(14.0, FontFamily::Monospace)),
        ]
        .into();
    });
}

// ---------------------------------------------------------------- icons (drawn, one stroke weight)

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Check,
    Cross,
    Warn,
    Mic,
    MicOff,
    Speaker,
    Play,
    Square,
    Gear,
    Info,
    Back,
    Ear,
    Dots,
}

pub fn icon(p: &egui::Painter, ic: Icon, c: Pos2, r: f32, col: Color32) {
    let st = Stroke::new((r * 0.17).max(1.5), col);
    let l = |a: (f32, f32), b: (f32, f32)| p.line_segment([Pos2::new(c.x + a.0 * r, c.y + a.1 * r), Pos2::new(c.x + b.0 * r, c.y + b.1 * r)], st);
    let pt = |x: f32, y: f32| Pos2::new(c.x + x * r, c.y + y * r);
    match ic {
        Icon::Check => {
            l((-0.6, 0.05), (-0.15, 0.5));
            l((-0.15, 0.5), (0.65, -0.45));
        }
        Icon::Cross => {
            l((-0.5, -0.5), (0.5, 0.5));
            l((0.5, -0.5), (-0.5, 0.5));
        }
        Icon::Warn => {
            p.add(egui::Shape::closed_line(vec![pt(0.0, -0.8), pt(0.85, 0.65), pt(-0.85, 0.65)], st));
            l((0.0, -0.25), (0.0, 0.22));
            p.circle_filled(pt(0.0, 0.46), r * 0.09, col);
        }
        Icon::Mic | Icon::MicOff => {
            p.rect_stroke(Rect::from_center_size(pt(0.0, -0.2), Vec2::new(r * 0.7, r * 1.1)), r * 0.35, st, egui::StrokeKind::Middle);
            p.add(egui::Shape::line(vec![pt(-0.6, 0.05), pt(-0.55, 0.3), pt(0.0, 0.55), pt(0.55, 0.3), pt(0.6, 0.05)], st));
            l((0.0, 0.55), (0.0, 0.85));
            if ic == Icon::MicOff {
                l((-0.8, -0.8), (0.8, 0.8));
            }
        }
        Icon::Speaker => {
            p.add(egui::Shape::closed_line(vec![pt(-0.8, -0.25), pt(-0.4, -0.25), pt(0.0, -0.65), pt(0.0, 0.65), pt(-0.4, 0.25), pt(-0.8, 0.25)], st));
            p.add(egui::Shape::line(vec![pt(0.35, -0.35), pt(0.55, 0.0), pt(0.35, 0.35)], st));
            p.add(egui::Shape::line(vec![pt(0.6, -0.65), pt(0.95, 0.0), pt(0.6, 0.65)], st));
        }
        Icon::Play => {
            p.add(egui::Shape::convex_polygon(vec![pt(-0.4, -0.6), pt(0.6, 0.0), pt(-0.4, 0.6)], col, Stroke::NONE));
        }
        Icon::Square => {
            p.rect_filled(Rect::from_center_size(c, Vec2::splat(r * 1.0)), 2.0, col);
        }
        Icon::Gear => {
            p.circle_stroke(c, r * 0.35, st);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::FRAC_PI_4;
                let (s, co) = a.sin_cos();
                l((co * 0.65, s * 0.65), (co * 0.9, s * 0.9));
            }
            p.circle_stroke(c, r * 0.7, Stroke::new(st.width, col));
        }
        Icon::Info => {
            p.circle_stroke(c, r * 0.85, st);
            l((0.0, -0.05), (0.0, 0.45));
            p.circle_filled(pt(0.0, -0.4), r * 0.09, col);
        }
        Icon::Back => {
            l((0.55, 0.0), (-0.6, 0.0));
            l((-0.6, 0.0), (-0.05, -0.55));
            l((-0.6, 0.0), (-0.05, 0.55));
        }
        Icon::Ear => {
            p.add(egui::Shape::line(vec![pt(-0.3, 0.7), pt(-0.55, 0.15), pt(-0.5, -0.4), pt(0.0, -0.8), pt(0.55, -0.4), pt(0.45, 0.1), pt(0.1, 0.35), pt(0.0, 0.7)], st));
        }
        Icon::Dots => {
            for x in [-0.55, 0.0, 0.55] {
                p.circle_filled(pt(x, 0.0), r * 0.13, col);
            }
        }
    }
}

// ---------------------------------------------------------------- buttons

#[derive(Clone, Copy, PartialEq)]
pub enum Btn {
    Primary,
    Secondary,
    Quiet,
}

pub fn button(ui: &mut Ui, label: &str, kind: Btn, ic: Option<Icon>, enabled: bool, width: Option<f32>) -> Response {
    let font = FontId::new(14.5, FontFamily::Proportional);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, Color32::WHITE);
    let icw = if ic.is_some() { 18.0 + S2 } else { 0.0 };
    let w = width.unwrap_or(galley.size().x + icw + 2.0 * S4).max(44.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 36.0), if enabled { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    let down = enabled && resp.is_pointer_button_down_on();
    let hov = enabled && resp.hovered();
    let (fill, stroke, fg) = match (kind, enabled) {
        (_, false) => (RAISED(), Stroke::new(1.0, BORDER()), Color32::from_rgb(0x8A, 0x93, 0xA4)),
        (Btn::Primary, _) => (if down { ACCENT_PRESSED() } else if hov { ACCENT_HOVER() } else { ACCENT() }, Stroke::NONE, ON_ACCENT()),
        (Btn::Secondary, _) => (if down { BORDER() } else if hov { HOVER() } else { RAISED() }, Stroke::new(1.0, if hov { MUTED() } else { BORDER() }), TEXT()),
        (Btn::Quiet, _) => (if down { BORDER() } else if hov { RAISED() } else { Color32::TRANSPARENT }, Stroke::NONE, TEXT()),
    };
    let p = ui.painter();
    p.rect(rect, R_CTRL, fill, stroke, egui::StrokeKind::Inside);
    if resp.has_focus() {
        p.rect_stroke(rect.expand(2.0), R_CTRL + 2.0, Stroke::new(2.0, TEXT()), egui::StrokeKind::Outside);
    }
    let galley = ui.painter().layout_no_wrap(label.to_string(), FontId::new(14.5, FontFamily::Proportional), fg);
    let total = galley.size().x + icw;
    let mut x = rect.center().x - total / 2.0;
    if let Some(i) = ic {
        icon(p, i, Pos2::new(x + 9.0, rect.center().y), 9.0, fg);
        x += icw;
    }
    p.galley(Pos2::new(x, rect.center().y - galley.size().y / 2.0), galley, fg);
    resp
}

pub fn card(fill: Color32, stroke: Stroke) -> egui::Frame {
    egui::Frame::new().fill(fill).stroke(stroke).corner_radius(R_CARD).inner_margin(egui::Margin::same(S3 as i8))
}

pub fn label_muted(ui: &mut Ui, t: &str) {
    ui.add(egui::Label::new(RichText::new(t).color(MUTED())).wrap());
}

fn meter(ui: &mut Ui, level: f32, w: f32, active: bool) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 8.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 4.0, BG());
    p.rect_stroke(rect, 4.0, Stroke::new(1.0, BORDER()), egui::StrokeKind::Inside);
    if active {
        let f = (level * 3.0).clamp(0.0, 1.0);
        if f > 0.01 {
            p.rect_filled(Rect::from_min_size(rect.min, Vec2::new((rect.width() * f).max(8.0), 8.0)), 4.0, ACCENT());
        }
    }
}

// ---------------------------------------------------------------- face (live bubble character)

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Face {
    Idle,
    Working,
    Listening,
    Hearing,
    Speaking,
    Muted,
    Done,
    Error,
}

pub fn face_image(f: Face, px: u32) -> egui::ColorImage {
    use crate::bubble::{render, Look};
    let mut pm = tiny_skia::Pixmap::new(px, px).unwrap();
    let mut lk = Look::default();
    match f {
        Face::Idle => {}
        Face::Working => {
            lk.look = (1.5, 0.0);
            lk.rot = 45.0;
        }
        Face::Listening => lk.eye_h = 1.15,
        Face::Hearing => {
            lk.eye_h = 1.15;
            lk.orb = 1.07;
        }
        Face::Speaking => {
            lk.orb = 1.05;
            lk.eye_h = 1.05;
        }
        Face::Muted => lk.blink = 1.0,
        Face::Done => lk.happy = true,
        Face::Error => lk.sq = (1.05, 0.94),
    }
    render(&mut pm, &lk, px as f32 / 128.0);
    egui::ColorImage::from_rgba_premultiplied([px as usize, px as usize], pm.data())
}

// ---------------------------------------------------------------- main screen

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum RowKind {
    Heard,
    Ok,
    Fail,
    Info,
    Latency,
    Done,
    Error,
    Ignored,
}

pub struct ViewRow<'a> {
    pub kind: RowKind,
    pub text: &'a str,
    pub detail: &'a str,
    pub alpha: f32,
}

pub struct ConfirmInfo<'a> {
    pub id: u64,
    pub desc: &'a str,
    pub remember: Option<&'a str>,
    pub hint: &'a str,
}

#[derive(Clone, Debug, PartialEq)]
pub enum UiAct {
    Run,
    Stop,
    OpenSettings,
    AllowAlways(u64),
    Allow(u64),
    Deny(u64),
    Continue,
    UndoSaved(u64),
    DismissSaved,
}

pub struct MainView<'a> {
    pub face: Option<&'a egui::TextureHandle>,
    pub state: Face,
    pub status: &'a str,
    pub ptt: &'a str,
    pub recording: bool,
    pub busy: bool,
    pub bypass: bool,
    pub hotkey_err: Option<&'a str>,
    pub waiting_answer: bool,
    /// What Brian says, shown here when the bubble is off.
    pub say: Option<(crate::speech::BoxKind, &'a str)>,
    pub level: f32,
    pub confirm: Option<ConfirmInfo<'a>>,
    pub rows: &'a [ViewRow<'a>],
    pub details: &'a mut bool,
    pub input: &'a mut String,
    pub gear_rect: &'a mut Rect,
    pub reduce_motion: bool,
    /// a fact Brian just saved, with its undo id
    pub saved: Option<(u64, &'a str)>,
}

fn status_icon(face: Face) -> (Icon, Color32) {
    match face {
        Face::Idle => (Icon::Check, MUTED()),
        Face::Working => (Icon::Dots, ACCENT()),
        Face::Listening => (Icon::Ear, ACCENT()),
        Face::Hearing => (Icon::Mic, ACCENT()),
        Face::Speaking => (Icon::Speaker, ACCENT()),
        Face::Muted => (Icon::MicOff, WARNING()),
        Face::Done => (Icon::Check, SUCCESS()),
        Face::Error => (Icon::Cross, ERROR()),
    }
}

pub fn main_screen(ui: &mut Ui, v: &mut MainView) -> Vec<UiAct> {
    let mut acts = Vec::new();
    // header: the live character is the focal point when idle and shrinks to a compact header with activity
    let compact_goal = !v.rows.is_empty() || v.busy || v.confirm.is_some() || v.recording || v.say.is_some();
    let t = ui.ctx().animate_bool_with_time_and_easing(ui.id().with("hdr_compact"), compact_goal, if v.reduce_motion { 0.0 } else { 0.28 }, egui::emath::easing::cubic_out);
    let lerp = |a: f32, b: f32| a + (b - a) * t;
    let status_txt = if v.status == "Idle" { "Ready" } else { v.status };
    let (hrect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), lerp(184.0, 56.0)), Sense::hover());
    let fs = lerp(136.0, 52.0);
    let fc = Pos2::new(lerp(hrect.center().x, hrect.left() + fs / 2.0), lerp(hrect.top() + fs / 2.0 + 8.0, hrect.top() + fs / 2.0 + 2.0));
    if let Some(tex) = v.face {
        egui::Image::new((tex.id(), Vec2::splat(fs))).paint_at(ui, Rect::from_center_size(fc, Vec2::splat(fs)));
    }
    let (ic, icol) = status_icon(v.state);
    let sfont = FontId::new(15.0, FontFamily::Proportional);
    {
        let p = ui.painter();
        // idle: status centred under the character
        let a_idle = 1.0 - t * 2.0;
        if a_idle > 0.02 {
            let g = p.layout_no_wrap(status_txt.to_string(), sfont.clone(), TEXT().linear_multiply(a_idle));
            let total = g.size().x + 24.0;
            let y = hrect.top() + 136.0 + 28.0;
            let x0 = hrect.center().x - total / 2.0;
            icon(p, ic, Pos2::new(x0 + 9.0, y), 8.0, icol.linear_multiply(a_idle));
            p.galley(Pos2::new(x0 + 24.0, y - g.size().y / 2.0), g, TEXT());
        }
        // active: name and status beside the character
        let a_act = t * 2.0 - 1.0;
        if a_act > 0.02 {
            let x = hrect.left() + 52.0 + 14.0;
            p.text(Pos2::new(x, hrect.top() + 14.0), egui::Align2::LEFT_CENTER, "Brian", FontId::new(20.0, FontFamily::Proportional), TEXT().linear_multiply(a_act));
            icon(p, ic, Pos2::new(x + 9.0, hrect.top() + 40.0), 8.0, icol.linear_multiply(a_act));
            p.text(Pos2::new(x + 24.0, hrect.top() + 40.0), egui::Align2::LEFT_CENTER, status_txt, sfont, TEXT().linear_multiply(a_act));
        }
    }

    if v.bypass {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
            icon(ui.painter(), Icon::Warn, r.center(), 8.0, WARNING());
            ui.label(RichText::new("Bypass is on. Brian will not ask before risky actions.").color(WARNING()).size(13.0));
        });
    }
    if let Some(e) = v.hotkey_err {
        ui.label(RichText::new(e).color(WARNING()));
    }
    ui.add_space(S1);

    talk_line(ui, v);
    ui.add_space(S1);
    if let Some((k, t)) = v.say {
        say_card(ui, k, t);
    }

    ui.horizontal(|ui| {
        let (stop_w, run_w) = (88.0, 72.0);
        let paused = v.status.starts_with("Paused");
        let cont_w = if paused { 100.0 + S2 } else { 0.0 };
        let te_w = (ui.available_width() - stop_w - run_w - cont_w - 2.0 * S2).max(80.0);
        let te = ui.add_sized([te_w, 36.0], egui::TextEdit::singleline(v.input).hint_text("Or type a command").margin(Vec2::new(S3, 8.0)));
        let enter = te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("rect_text_field"), te.rect));
        let can = !v.busy && !v.recording && !v.input.trim().is_empty();
        let run_btn = button(ui, "Run", Btn::Primary, None, can, Some(run_w));
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("rect_run"), run_btn.rect));
        if run_btn.clicked() || (enter && can) {
            acts.push(UiAct::Run);
            te.request_focus();
        }
        if paused && button(ui, "Continue", Btn::Primary, None, true, Some(100.0)).clicked() {
            acts.push(UiAct::Continue);
        }
        if button(ui, "Stop", Btn::Secondary, Some(Icon::Square), v.busy, Some(stop_w)).clicked() {
            acts.push(UiAct::Stop);
        }
    });

    if let Some(cf) = &v.confirm {
        permission_card(ui, cf, &mut acts);
    }
    if let Some((id, text)) = v.saved {
        ui.add_space(S1);
        card(RAISED(), Stroke::new(1.0, BORDER())).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.add(egui::Label::new(RichText::new(clip(text, 120)).size(14.0)).wrap());
                if button(ui, "Undo", Btn::Secondary, None, true, None).clicked() {
                    acts.push(UiAct::UndoSaved(id));
                }
                if button(ui, "OK", Btn::Quiet, None, true, None).clicked() {
                    acts.push(UiAct::DismissSaved);
                }
            });
        });
    }

    ui.add_space(S1);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Activity").size(16.0).strong());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.checkbox(v.details, "Details");
        });
    });
    activity(ui, v);
    acts
}

#[derive(Clone, Debug, PartialEq)]
pub enum PermBtn {
    Once,
    Deny,
    Always(String),
}

/// The buttons of a permission card, in order: "Allow once" first (the primary one), then Deny, then the smaller
/// "Always allow", only when the permission mode and the kind of action offer it (`remember` is Some).
pub fn perm_buttons(id: u64, remember: Option<&str>) -> Vec<(UiAct, PermBtn)> {
    let mut v = vec![(UiAct::Allow(id), PermBtn::Once), (UiAct::Deny(id), PermBtn::Deny)];
    if let Some(r) = remember {
        v.push((UiAct::AllowAlways(id), PermBtn::Always(r.to_string())));
    }
    v
}

pub fn permission_card(ui: &mut Ui, cf: &ConfirmInfo, acts: &mut Vec<UiAct>) {
    card(RAISED(), Stroke::new(1.5, WARNING())).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
            icon(ui.painter(), Icon::Warn, r.center(), 10.0, WARNING());
            ui.label(RichText::new("Brian needs your OK").size(16.0).strong().color(WARNING()));
        });
        ui.add(egui::Label::new(RichText::new(cf.desc).color(TEXT())).wrap());
        if !cf.hint.is_empty() {
            ui.add(egui::Label::new(RichText::new(cf.hint).size(13.0).color(MUTED())).wrap());
        }
        ui.horizontal_wrapped(|ui| {
            for b in perm_buttons(cf.id, cf.remember) {
                let (label, kind, ic, w) = match &b.1 {
                    PermBtn::Once => ("Allow once".to_string(), Btn::Primary, Some(Icon::Check), None),
                    PermBtn::Deny => ("Deny".to_string(), Btn::Secondary, Some(Icon::Cross), Some(88.0)),
                    PermBtn::Always(r) => (format!("Always allow to {r}"), Btn::Quiet, None, None),
                };
                if button(ui, &label, kind, ic, true, w).clicked() {
                    acts.push(b.0.clone());
                }
            }
        });
    });
}

/// Raw technical lines (timings, "Asked: ..." details) are shown only with Details on.
pub fn row_visible(kind: RowKind, details: bool) -> bool {
    details || !matches!(kind, RowKind::Latency | RowKind::Info)
}

fn activity(ui: &mut Ui, v: &MainView) {
    let rows: Vec<&ViewRow> = v.rows.iter().filter(|r| row_visible(r.kind, *v.details)).collect();
    egui::ScrollArea::vertical().auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if rows.is_empty() {
            ui.add_space(S2);
            label_muted(ui, &format!("Nothing yet. Hold {} and speak, or type a command above.", v.ptt));
        }
        for r in rows {
            ui.scope(|ui| {
                ui.set_opacity(r.alpha.clamp(0.0, 1.0));
                row(ui, r, *v.details);
            });
        }
    });
}

fn row(ui: &mut Ui, r: &ViewRow, details: bool) {
    let (ic, col, label) = match r.kind {
        RowKind::Heard => (Some(Icon::Mic), TEXT(), "You said"),
        RowKind::Ok => (Some(Icon::Check), SUCCESS(), "Done"),
        RowKind::Fail => (Some(Icon::Cross), ERROR(), "Failed"),
        RowKind::Error => (Some(Icon::Warn), ERROR(), "Error"),
        RowKind::Done => (Some(Icon::Check), SUCCESS(), "Finished"),
        RowKind::Ignored => (Some(Icon::Ear), MUTED(), "Not acted on"),
        RowKind::Info => (Some(Icon::Info), MUTED(), "Info"),
        RowKind::Latency => (None, MUTED(), "Timing"),
    };
    let _ = label;
    if r.kind == RowKind::Done {
        card(Color32::from_rgb(0x1F, 0x2E, 0x27), Stroke::new(1.0, Color32::from_rgb(0x2F, 0x4A, 0x3C))).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let mut lines = r.text.lines();
            ui.horizontal_top(|ui| {
                let (rc, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                icon(ui.painter(), Icon::Check, rc.center(), 9.0, SUCCESS());
                ui.add(egui::Label::new(RichText::new(lines.next().unwrap_or("Done").trim_start_matches("Done: ")).color(TEXT()).size(15.5)).wrap());
            });
            if details {
                for l in lines {
                    ui.label(RichText::new(l).size(13.0).color(MUTED()));
                }
            }
        });
        return;
    }
    ui.horizontal_top(|ui| {
        let (rc, _) = ui.allocate_exact_size(Vec2::new(20.0, 20.0), Sense::hover());
        if let Some(i) = ic {
            icon(ui.painter(), i, rc.center(), 8.0, col);
        }
        let txt_owned = if details && !r.detail.is_empty() { format!("{} ({})", r.text, r.detail) } else { r.text.to_string() };
        let txt = txt_owned.trim_start_matches("Failed: ");
        let c = if matches!(r.kind, RowKind::Latency | RowKind::Info | RowKind::Ignored) { MUTED() } else { TEXT() };
        ui.add(egui::Label::new(RichText::new(txt).color(c).size(if r.kind == RowKind::Latency { 13.0 } else { 14.5 })).wrap());
    });
}

/// Ellipsize long text so a card stays bounded (used by the main screen's log lines).
pub fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut t: String = s.chars().take(max.saturating_sub(1)).collect();
    t.truncate(t.trim_end().len());
    t.push('…');
    t
}

// ---------------------------------------------------------------- settings

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Section {
    General,
    Voice,
    Permissions,
    Bubble,
    Memory,
    Rules,
    Connectors,
    Skills,
    Advanced,
}

impl Section {
    pub const ALL: [Section; 9] = [Section::General, Section::Voice, Section::Permissions, Section::Bubble, Section::Memory, Section::Rules, Section::Connectors, Section::Skills, Section::Advanced];
    pub fn label(&self) -> &'static str {
        match self {
            Section::General => "General",
            Section::Voice => "Voice",
            Section::Permissions => "Permissions",
            Section::Bubble => "Bubble & cursor",
            Section::Memory => "Memory",
            Section::Rules => "Rules",
            Section::Connectors => "Connectors",
            Section::Skills => "Skills",
            Section::Advanced => "Advanced",
        }
    }
}

/// What the Memory page shows: a snapshot of the lists, taken only while that page is open.
#[derive(Default)]
pub struct MemView {
    pub short: Vec<crate::memory::ShortView>,
    pub episodes: Vec<crate::memory::Episode>,
    pub facts: Vec<crate::memory::FactGroup>,
    pub archived: Vec<crate::memory::Edge>,
    pub howtos: Vec<crate::memory::HowTo>,
    pub counts: crate::memory::Counts,
    pub write_error: Option<String>,
}

/// The Rules page: the builder, the free-text box, a delete waiting for its confirmation, the command to test.
pub struct RulesUi {
    pub effect: crate::rules::Effect,
    pub what: crate::rules::What,
    pub target: String,
    pub editing: Option<u64>,
    pub confirm_delete: Option<u64>,
    pub text: String,
    /// free text that looks like a rule that can be enforced: asked before it is turned into one
    pub suggest: Option<(crate::rules::Effect, crate::rules::What, String, String)>,
    pub test: String,
}

impl Default for RulesUi {
    fn default() -> RulesUi {
        RulesUi { effect: crate::rules::Effect::Never, what: crate::rules::What::Open, target: String::new(), editing: None, confirm_delete: None, text: String::new(), suggest: None, test: String::new() }
    }
}

/// An edit in progress and a "delete all" waiting for its confirmation.
#[derive(Default)]
pub struct MemUi {
    pub edit: Option<(crate::memory::Kind, u64, String, String)>,
    pub confirm_all: Option<crate::memory::Kind>,
}

#[derive(Default)]
pub struct VoiceUi {
    pub filter: u8, // 0 all, 1 female, 2 male
    pub lang: Option<char>,
    pub search: String,
}

pub struct SettingsCtx<'a> {
    pub edit: &'a mut Settings,
    pub models: &'a [String],
    pub mics: &'a [String],
    pub show_key: &'a mut bool,
    pub testing: bool,
    pub test_msg: Option<(bool, &'a str)>,
    pub save_msg: Option<(bool, &'a str)>,
    pub live_mode: PermMode,
    pub allowed: &'a [Allowed],
    pub bypass_confirm: bool,
    pub voices: &'a [VoiceInfo],
    pub voice_ui: &'a mut VoiceUi,
    pub playing: Option<&'a str>,
    pub tts_note: &'a str,
    pub reduce_motion: &'a mut bool,
    pub show_cursor: &'a mut bool,
    pub bubble_on: &'a mut bool,
    pub talk_label: &'a str,
    pub pick: PickView<'a>,
    pub pick_msg: Option<(bool, &'a str)>,
    pub mem: &'a MemView,
    pub mem_ui: &'a mut MemUi,
    pub rules_ui: &'a mut RulesUi,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PickView<'a> {
    Idle,
    Capturing,
    Warn(&'a str),
}

#[derive(Clone, Debug, PartialEq)]
pub enum SAct {
    Save,
    Close,
    TestKey,
    SetMode(PermMode),
    RequestBypass,
    ConfirmBypass,
    CancelBypass,
    RemoveAllowed(usize),
    ClearAllowed,
    Quit,
    Play(String),
    StopPlay,
    VoiceChanged,
    CursorToggled,
    BubbleToggled,
    TalkCapture,
    TalkCancel,
    TalkReset,
    TalkWarnYes,
    TalkWarnNo,
    ForgetRecent,
    MemEditFact(u64, String),
    MemEditEpisode(u64, String, String),
    MemEditHowTo(u64, String, Vec<String>),
    MemDelete(crate::memory::Kind, u64),
    RoutineDelete(String),
    MemDeleteEntity(u64),
    MemDeleteAll(crate::memory::Kind),
    MemRestore(u64),
}

fn field(ui: &mut Ui, label: &str) {
    ui.label(RichText::new(label).size(13.0).color(MUTED()));
}

pub fn settings_page(ui: &mut Ui, section: &mut Section, c: &mut SettingsCtx) -> Vec<SAct> {
    let mut acts = Vec::new();
    ui.horizontal(|ui| {
        if button(ui, "Back", Btn::Quiet, Some(Icon::Back), true, None).clicked() {
            acts.push(SAct::Close);
        }
        ui.label(RichText::new("Settings").size(20.0).strong());
    });
    ui.add_space(S1);
    let footer_h = 52.0;
    let body_h = (ui.available_height() - footer_h).max(120.0);
    let wide = ui.available_width() >= 470.0;
    if wide {
        let full_w = ui.available_width();
        ui.allocate_ui(Vec2::new(full_w, body_h), |ui| ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(Vec2::new(150.0, body_h), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_width(150.0);
                for s in Section::ALL {
                    let sel = *section == s;
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(150.0, 34.0), Sense::click());
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, s.label()));
                    let p = ui.painter();
                    if sel {
                        p.rect_filled(rect, R_CTRL, RAISED());
                        p.rect_filled(Rect::from_min_size(rect.min + Vec2::new(0.0, 7.0), Vec2::new(3.0, 20.0)), 1.5, ACCENT());
                    } else if resp.hovered() {
                        p.rect_filled(rect, R_CTRL, HOVER());
                    }
                    if resp.has_focus() {
                        p.rect_stroke(rect, R_CTRL, Stroke::new(2.0, TEXT()), egui::StrokeKind::Inside);
                    }
                    p.text(Pos2::new(rect.left() + 14.0, rect.center().y), egui::Align2::LEFT_CENTER, s.label(), FontId::new(14.5, FontFamily::Proportional), if sel { TEXT() } else { MUTED() });
                    if resp.clicked() {
                        *section = s;
                    }
                }
            });
            let x = ui.cursor().left() + 2.0;
            let top = ui.cursor().top();
            ui.painter().line_segment([Pos2::new(x, top), Pos2::new(x, top + body_h)], Stroke::new(1.0, BORDER()));
            ui.add_space(S3);
            ui.vertical(|ui| {
                section_body(ui, *section, c, body_h, &mut acts);
            });
        }));
    } else {
        ui.horizontal_wrapped(|ui| {
            for s in Section::ALL {
                if ui.selectable_label(*section == s, RichText::new(s.label()).size(13.5)).clicked() {
                    *section = s;
                }
            }
        });
        section_body(ui, *section, c, (body_h - 40.0).max(100.0), &mut acts);
    }
    ui.add_space(S1);
    ui.horizontal(|ui| {
        if button(ui, "Save", Btn::Primary, None, true, Some(96.0)).clicked() {
            acts.push(SAct::Save);
        }
        if button(ui, "Close", Btn::Secondary, None, true, Some(96.0)).clicked() {
            acts.push(SAct::Close);
        }
        if let Some((ok, m)) = c.save_msg {
            let (i, col) = if ok { (Icon::Check, SUCCESS()) } else { (Icon::Cross, ERROR()) };
            let (r, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
            icon(ui.painter(), i, r.center(), 8.0, col);
            ui.label(RichText::new(m).color(col));
        }
    });
    acts
}

fn section_body(ui: &mut Ui, s: Section, c: &mut SettingsCtx, h: f32, acts: &mut Vec<SAct>) {
    egui::ScrollArea::vertical().id_salt(("settings", s as u8)).max_height(h).auto_shrink([false, false]).show(ui, |ui| {
        ui.set_width(ui.available_width());
        match s {
            Section::General => general(ui, c, acts),
            Section::Voice => voice(ui, c, acts),
            Section::Permissions => permissions(ui, c, acts),
            Section::Bubble => bubble_section(ui, c, acts),
            Section::Memory => memory_section(ui, c, acts),
            Section::Rules => rules_section(ui, c),
            Section::Connectors => crate::connpages::connectors_section(ui),
            Section::Skills => crate::connpages::skills_section(ui),
            Section::Advanced => advanced(ui, c),
        }
    });
}

fn general(ui: &mut Ui, c: &mut SettingsCtx, acts: &mut Vec<SAct>) {
    let e = &mut *c.edit;
    field(ui, "Appearance");
    ui.horizontal(|ui| {
        for (v, l) in [("light", "Light"), ("dark", "Dark"), ("system", "Match Windows")] {
            if ui.selectable_label(e.appearance == v, l).clicked() {
                e.appearance = v.to_string();
            }
        }
    });
    field(ui, "Gemini API key");
    ui.add(egui::TextEdit::singleline(&mut e.api_key).password(!*c.show_key).desired_width(ui.available_width().min(360.0)).hint_text("Uses GEMINI_API_KEY if empty").margin(Vec2::new(S3, 8.0)));
    ui.horizontal(|ui| {
        ui.checkbox(c.show_key, "Show");
        if button(ui, "Test key", Btn::Secondary, None, !c.testing, None).clicked() {
            acts.push(SAct::TestKey);
        }
    });
    if c.testing {
        label_muted(ui, "Testing the key");
    }
    if let Some((ok, m)) = c.test_msg {
        ui.label(RichText::new(format!("{} {m}", if ok { "Works:" } else { "Failed:" })).color(if ok { SUCCESS() } else { ERROR() }));
    }
    field(ui, "Model");
    ui.horizontal(|ui| {
        let mw = (ui.available_width() - if c.models.is_empty() { 0.0 } else { 110.0 }).clamp(120.0, 300.0);
        ui.add(egui::TextEdit::singleline(&mut e.model).desired_width(mw).margin(Vec2::new(S3, 8.0)));
        if !c.models.is_empty() {
            egui::ComboBox::from_id_salt("models").selected_text("Choose").show_ui(ui, |ui| {
                for m in c.models {
                    if ui.selectable_label(e.model == *m, m).clicked() {
                        e.model = m.clone();
                    }
                }
            });
        }
    });
    field(ui, "Microphone");
    egui::ComboBox::from_id_salt("mic")
        .width(300.0)
        .selected_text(if e.mic_device.is_empty() { "Default input".to_string() } else { e.mic_device.clone() })
        .show_ui(ui, |ui| {
            if ui.selectable_label(e.mic_device.is_empty(), "Default input").clicked() {
                e.mic_device.clear();
            }
            for d in c.mics {
                if ui.selectable_label(e.mic_device == *d, d).clicked() {
                    e.mic_device = d.clone();
                }
            }
        });
    talk_key_row(ui, c.pick, c.talk_label, c.pick_msg, acts);
    ui.add_space(S1);
    ui.checkbox(&mut e.always_on_top_while_running, "Shrink to a corner bar while running");
    ui.checkbox(c.reduce_motion, "Reduce motion");
    ui.checkbox(&mut e.instant_commands, "Run simple commands instantly (open, switch, scroll)");
    ui.checkbox(&mut e.local_verify, "Verify results on this computer before asking Gemini again");
    ui.checkbox(&mut e.pause_on_input, "Pause when I use the window Brian is working in");
    field(ui, "Where Brian works");
    egui::ComboBox::from_id_salt("where_works").selected_text(if e.where_brian_works == "other" { "Always the other screen" } else { "Any screen" }).show_ui(ui, |ui| {
        ui.selectable_value(&mut e.where_brian_works, "any".to_string(), "Any screen");
        ui.selectable_value(&mut e.where_brian_works, "other".to_string(), "Always the other screen");
    });
    label_muted(ui, "Any screen: Brian uses the screen where an app is already open, or one with room. It never covers your window or a full-screen video, and never takes your keyboard.");
    ui.add_space(S1);
    field(ui, "Which brain looks at the screen");
    let (engine_name, engine_note) = match e.vision_engine.as_str() {
        "local" => ("On this computer", "Nothing is sent to Google, not even your voice. It needs the local model installed and uses the graphics card, so it is slower. If a task gets stuck, Brian stops and tells you."),
        "gemini_then_local" => ("Gemini, with this computer as backup (recommended)", "Brian uses Gemini. If Gemini is busy or offline, the next steps use the local model for 2 minutes, then Brian goes back to Gemini. Needs the local model installed."),
        _ => ("Gemini", "Brian sends screenshots to Google Gemini over the internet. This is the fastest. In this mode nothing is ever kept on this computer's graphics card."),
    };
    egui::ComboBox::from_id_salt("vision_engine").selected_text(engine_name).show_ui(ui, |ui| {
        ui.selectable_value(&mut e.vision_engine, "gemini_then_local".to_string(), "Gemini, with this computer as backup (recommended)");
        ui.selectable_value(&mut e.vision_engine, "gemini".to_string(), "Gemini");
        ui.selectable_value(&mut e.vision_engine, "local".to_string(), "On this computer");
    });
    label_muted(ui, engine_note);
    ui.checkbox(&mut e.smart_when_stuck, "Use a stronger free model for a moment when a step keeps failing");
    label_muted(ui, "What Brian remembers is on the Memory page.");
    ui.add_space(S2);
    if button(ui, "Quit Brian", Btn::Secondary, Some(Icon::Cross), true, None).clicked() {
        acts.push(SAct::Quit);
    }
    label_muted(ui, "Closing the window (X) hides Brian to the star icon near the clock; it keeps running. Right-click that icon, or use Quit here, to end Brian.");
}

/// Settings > Rules. Only clicks here can switch off, edit or remove a rule (a `RuleUi` token is needed).
fn rules_section(ui: &mut Ui, c: &mut SettingsCtx) {
    use crate::rules::{self, Effect, RuleUi, What};
    let tok = RuleUi::from_settings_page();
    let cur = rules::current();
    let r = &mut *c.rules_ui;
    ui.label(RichText::new("Rules").size(16.0).strong());
    label_muted(ui, "Rules Brian must never break. They are checked in code before every action. A rule can only make Brian stricter; it never allows what safety or permissions block. They are removed or switched off only here, by clicking.");
    ui.add_space(S2);
    ui.label(RichText::new("Rules that cannot be broken").size(15.0).strong());
    card(RAISED(), Stroke::new(1.0, BORDER())).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if cur.rules.is_empty() {
            label_muted(ui, "No rules yet. Build one below, or say \"add a rule: never open WhatsApp\".");
        }
        for rule in &cur.rules {
            ui.horizontal_wrapped(|ui| {
                let mut on = rule.enabled;
                if ui.checkbox(&mut on, "").changed() {
                    rules::update(|x| x.set_enabled(tok, rule.id, on));
                }
                ui.add(egui::Label::new(RichText::new(rule.text()).size(14.0)).wrap());
                if button(ui, "Edit", Btn::Quiet, None, true, None).clicked() {
                    r.editing = Some(rule.id);
                    r.effect = rule.effect;
                    r.what = rule.what;
                    r.target = rule.target.clone();
                }
                if r.confirm_delete == Some(rule.id) {
                    if button(ui, "Yes, delete", Btn::Primary, None, true, None).clicked() {
                        rules::update(|x| x.remove(tok, rule.id));
                        r.confirm_delete = None;
                    }
                    if button(ui, "Cancel", Btn::Secondary, None, true, None).clicked() {
                        r.confirm_delete = None;
                    }
                } else if button(ui, "Delete", Btn::Quiet, None, true, None).clicked() {
                    r.confirm_delete = Some(rule.id);
                }
            });
        }
    });
    ui.add_space(S2);
    ui.label(RichText::new(if r.editing.is_some() { "Edit the rule" } else { "New rule" }).size(15.0).strong());
    card(RAISED(), Stroke::new(1.0, BORDER())).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("rule_effect").selected_text(if r.effect == Effect::Never { "Never" } else { "Always ask before" }).show_ui(ui, |ui| {
                ui.selectable_value(&mut r.effect, Effect::Never, "Never");
                ui.selectable_value(&mut r.effect, Effect::Ask, "Always ask before");
            });
            egui::ComboBox::from_id_salt("rule_what").selected_text(r.what.label()).show_ui(ui, |ui| {
                for w in What::ALL {
                    ui.selectable_value(&mut r.what, w, w.label());
                }
            });
        });
        ui.add(egui::TextEdit::singleline(&mut r.target).hint_text(r.what.where_hint()).desired_width(f32::INFINITY));
        ui.horizontal(|ui| {
            let ok = r.what == What::Goto && !r.target.trim().is_empty() || r.what != What::Goto && (r.what != What::Files || !r.target.trim().is_empty());
            if button(ui, if r.editing.is_some() { "Save the rule" } else { "Add the rule" }, Btn::Primary, None, ok, None).clicked() {
                let (e, w, t) = (r.effect, r.what, r.target.clone());
                match r.editing.take() {
                    Some(id) => rules::update(|x| x.edit(tok, id, e, w, &t)),
                    None => rules::update(|x| {
                        x.add(e, w, &t);
                    }),
                }
                r.target.clear();
            }
            if r.editing.is_some() && button(ui, "Cancel", Btn::Secondary, None, true, None).clicked() {
                r.editing = None;
                r.target.clear();
            }
        });
        label_muted(ui, "Apps are matched by their program or Store app, websites by their real address and its subdomains, folders after links are resolved. Never by a window title.");
    });
    ui.add_space(S2);
    ui.label(RichText::new("Rules Brian tries to follow").size(15.0).strong());
    card(RAISED(), Stroke::new(1.0, BORDER())).show(ui, |ui| {
        ui.set_width(ui.available_width());
        label_muted(ui, "Brian tries to follow these, but can't promise. They go into what Brian reads, above its memory and below its safety rules.");
        for (i, t) in cur.text.iter().enumerate() {
            ui.horizontal_wrapped(|ui| {
                ui.add(egui::Label::new(RichText::new(t).size(14.0)).wrap());
                if button(ui, "Delete", Btn::Quiet, None, true, None).clicked() {
                    rules::update(|x| x.remove_text(tok, i));
                }
            });
        }
        ui.add(egui::TextEdit::singleline(&mut r.text).hint_text("for example: Always use Chrome").desired_width(f32::INFINITY));
        if button(ui, "Add", Btn::Secondary, None, !r.text.trim().is_empty(), None).clicked() {
            let t = std::mem::take(&mut r.text);
            match rules::parse(&t) {
                Some((e, w, tg)) => r.suggest = Some((e, w, tg, t)),
                None => rules::update(|x| x.add_text(&t)),
            }
        }
        if let Some((e, w, tg, t)) = r.suggest.clone() {
            let shown = rules::Rule { id: 0, enabled: true, effect: e, what: w, target: tg.clone() }.text();
            label_muted(ui, &format!("This sounds like a rule Brian can enforce: \"{shown}\". Make it one that cannot be broken?"));
            ui.horizontal(|ui| {
                if button(ui, "Yes, enforce it", Btn::Primary, None, true, None).clicked() {
                    rules::update(|x| {
                        x.add(e, w, &tg);
                    });
                    r.suggest = None;
                }
                if button(ui, "No, keep it as text", Btn::Secondary, None, true, None).clicked() {
                    rules::update(|x| x.add_text(&t));
                    r.suggest = None;
                }
            });
        }
    });
    ui.add_space(S2);
    ui.label(RichText::new("Test a command").size(15.0).strong());
    card(RAISED(), Stroke::new(1.0, BORDER())).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(egui::TextEdit::singleline(&mut r.test).hint_text("type a command, nothing is run").desired_width(f32::INFINITY));
        if !r.test.trim().is_empty() {
            let hits = cur.explain(&r.test);
            if hits.is_empty() {
                label_muted(ui, "No rule would apply.");
            }
            for h in hits {
                ui.add(egui::Label::new(RichText::new(h).size(14.0)).wrap());
            }
        }
    });
}

fn mem_row(ui: &mut Ui, text: &str, edit: Option<&mut bool>) -> (bool, bool) {
    let mut del = false;
    let mut ed = false;
    ui.horizontal_wrapped(|ui| {
        ui.add(egui::Label::new(RichText::new(clip(text, 110)).size(14.0)).wrap());
        if edit.is_some() && button(ui, "Edit", Btn::Quiet, None, true, None).clicked() {
            ed = true;
        }
        if button(ui, "Delete", Btn::Quiet, None, true, None).clicked() {
            del = true;
        }
    });
    (ed, del)
}

/// "Delete all" with a confirm step.
fn mem_delete_all(ui: &mut Ui, c: &mut SettingsCtx, kind: crate::memory::Kind, acts: &mut Vec<SAct>) {
    if c.mem_ui.confirm_all == Some(kind) {
        label_muted(ui, "Delete everything in this list? This cannot be undone.");
        ui.horizontal(|ui| {
            if button(ui, "Yes, delete all", Btn::Primary, None, true, None).clicked() {
                acts.push(SAct::MemDeleteAll(kind));
                c.mem_ui.confirm_all = None;
            }
            if button(ui, "Cancel", Btn::Secondary, None, true, None).clicked() {
                c.mem_ui.confirm_all = None;
            }
        });
    } else if button(ui, "Delete all", Btn::Secondary, None, true, None).clicked() {
        c.mem_ui.confirm_all = Some(kind);
    }
}

fn mem_edit_box(ui: &mut Ui, c: &mut SettingsCtx, kind: crate::memory::Kind, id: u64, two: bool, acts: &mut Vec<SAct>) -> bool {
    let Some((k, i, a, b)) = c.mem_ui.edit.as_mut() else { return false };
    if *k != kind || *i != id {
        return false;
    }
    ui.add(egui::TextEdit::singleline(a).desired_width(f32::INFINITY));
    if two {
        ui.add(egui::TextEdit::multiline(b).desired_rows(3).desired_width(f32::INFINITY));
    }
    let (a2, b2) = (a.clone(), b.clone());
    let mut done = false;
    ui.horizontal(|ui| {
        if button(ui, "Save", Btn::Primary, None, true, None).clicked() {
            acts.push(match kind {
                crate::memory::Kind::Facts => SAct::MemEditFact(id, a2.clone()),
                crate::memory::Kind::Episodes => SAct::MemEditEpisode(id, a2.clone(), b2.clone()),
                _ => SAct::MemEditHowTo(id, a2.clone(), b2.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect()),
            });
            done = true;
        }
        if button(ui, "Cancel", Btn::Secondary, None, true, None).clicked() {
            done = true;
        }
    });
    if done {
        c.mem_ui.edit = None;
    }
    true
}

fn memory_section(ui: &mut Ui, c: &mut SettingsCtx, acts: &mut Vec<SAct>) {
    let mem = c.mem;
    use crate::memory::{EntityKind, Kind};
    ui.label(RichText::new("Memory").size(16.0).strong());
    label_muted(ui, "Brian remembers what you tell it and what it did, on this computer only. It is only background for Brian: it never allows an action, and Brian still asks before anything risky.");
    ui.checkbox(&mut c.edit.memory_on, "Memory on");
    ui.add_enabled_ui(c.edit.memory_on, |ui| {
        ui.checkbox(&mut c.edit.memory_episodes, "Remember what we did");
        ui.checkbox(&mut c.edit.extract_facts, "Learn facts from what I say");
    });
    label_muted(ui, "Facts are only taken from your own words to Brian. Each one shows as \"Saved\" with an Undo. Press Save below to keep these switches.");
    let n = &mem.counts;
    ui.label(RichText::new(format!("{} facts, {} how-tos, {} records, {} KB", n.facts, n.howtos, n.episodes, n.bytes_on_disk / 1024)).color(MUTED()));
    if let Some(e) = &mem.write_error {
        ui.label(RichText::new(format!("Brian could not save its memory: {e}")).color(WARNING()));
    }
    ui.add_space(S2);

    // 1. right now
    ui.label(RichText::new("Right now").size(15.0).strong());
    card(RAISED(), Stroke::new(1.0, BORDER())).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if mem.short.is_empty() {
            label_muted(ui, "Nothing yet. Brian keeps your last few tasks for a few minutes so \"now write to Sam\" works.");
        }
        for s in &mem.short {
            ui.add(egui::Label::new(RichText::new(clip(&format!("{} - {}", s.command, s.result), 110)).size(14.0)).wrap());
        }
        if button(ui, "Forget recent tasks", Btn::Secondary, None, true, None).clicked() {
            acts.push(SAct::ForgetRecent);
        }
    });
    ui.add_space(S2);

    // 2. what we did
    ui.label(RichText::new("What we did").size(15.0).strong());
    card(RAISED(), Stroke::new(1.0, BORDER())).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if mem.episodes.is_empty() {
            label_muted(ui, "Nothing yet.");
        }
        for e in mem.episodes.iter().rev().take(60) {
            if mem_edit_box(ui, c, Kind::Episodes, e.id, true, acts) {
                continue;
            }
            let (ed, del) = mem_row(ui, &format!("{} - {}", e.command, e.result), Some(&mut true));
            if ed {
                c.mem_ui.edit = Some((Kind::Episodes, e.id, e.command.clone(), e.result.clone()));
            }
            if del {
                acts.push(SAct::MemDelete(Kind::Episodes, e.id));
            }
        }
        if !mem.episodes.is_empty() {
            mem_delete_all(ui, c, Kind::Episodes, acts);
        }
    });
    ui.add_space(S2);

    // 3. facts
    ui.label(RichText::new("Facts").size(15.0).strong());
    card(RAISED(), Stroke::new(1.0, BORDER())).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if mem.facts.is_empty() {
            label_muted(ui, "Nothing yet. Say \"remember that Sam is my brother\" and it shows up here.");
        }
        let groups: [(EntityKind, &str); 7] = [
            (EntityKind::Person, "People"),
            (EntityKind::App, "Apps"),
            (EntityKind::Site, "Sites"),
            (EntityKind::Project, "Projects"),
            (EntityKind::Place, "Places"),
            (EntityKind::Thing, "Things"),
            (EntityKind::Preference, "Preferences"),
        ];
        for (ek, title) in groups {
            let list: Vec<&crate::memory::FactGroup> = mem.facts.iter().filter(|g| g.entity.kind == ek).collect();
            if list.is_empty() {
                continue;
            }
            ui.label(RichText::new(title).size(13.0).color(MUTED()));
            for g in list {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(&g.entity.name).strong());
                    if button(ui, "Delete all about this", Btn::Quiet, None, true, None).clicked() {
                        acts.push(SAct::MemDeleteEntity(g.entity.id));
                    }
                });
                for e in &g.current {
                    if mem_edit_box(ui, c, Kind::Facts, e.id, false, acts) {
                        continue;
                    }
                    let (ed, del) = mem_row(ui, &e.text, Some(&mut true));
                    if ed {
                        c.mem_ui.edit = Some((Kind::Facts, e.id, e.text.clone(), String::new()));
                    }
                    if del {
                        acts.push(SAct::MemDelete(Kind::Facts, e.id));
                    }
                }
                let hist: Vec<&crate::memory::Edge> = g.history.iter().collect();
                if !hist.is_empty() {
                    egui::CollapsingHeader::new(RichText::new("History").size(13.0).color(MUTED())).id_salt(("mem_hist", g.entity.id)).show(ui, |ui| {
                        for e in hist {
                            label_muted(ui, &clip(&e.text, 110));
                        }
                    });
                }
            }
        }
        if !mem.archived.is_empty() {
            egui::CollapsingHeader::new(RichText::new("Archived").size(13.0).color(MUTED())).id_salt("mem_archived").show(ui, |ui| {
                for e in &mem.archived {
                    ui.horizontal_wrapped(|ui| {
                        label_muted(ui, &clip(&e.text, 100));
                        if button(ui, "Restore", Btn::Quiet, None, true, None).clicked() {
                            acts.push(SAct::MemRestore(e.id));
                        }
                    });
                }
            });
        }
        if !mem.facts.is_empty() {
            mem_delete_all(ui, c, Kind::Facts, acts);
        }
    });
    ui.add_space(S2);

    // 4. how-tos
    ui.label(RichText::new("How-tos").size(15.0).strong());
    card(RAISED(), Stroke::new(1.0, BORDER())).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if mem.howtos.is_empty() {
            label_muted(ui, "Nothing yet. After a job, say \"remember how to do that\" to keep its steps.");
        }
        for h in &mem.howtos {
            if mem_edit_box(ui, c, Kind::HowTos, h.id, true, acts) {
                continue;
            }
            ui.label(RichText::new(&h.name).strong());
            for (i, st) in h.steps.iter().enumerate() {
                label_muted(ui, &clip(&format!("{}. {}", i + 1, st), 110));
            }
            label_muted(ui, &format!("Worked {} times, failed {} times", h.success, h.failure));
            ui.horizontal(|ui| {
                if button(ui, "Edit", Btn::Quiet, None, true, None).clicked() {
                    c.mem_ui.edit = Some((Kind::HowTos, h.id, h.name.clone(), h.steps.join("\n")));
                }
                if button(ui, "Delete", Btn::Quiet, None, true, None).clicked() {
                    acts.push(SAct::MemDelete(Kind::HowTos, h.id));
                }
            });
        }
        if !mem.howtos.is_empty() {
            mem_delete_all(ui, c, Kind::HowTos, acts);
        }
    });
    ui.add_space(S2);

    // 5. saved routines (steps Brian replays by element name when you repeat a typed command)
    ui.label(RichText::new("Saved routines").size(15.0).strong());
    card(RAISED(), Stroke::new(1.0, BORDER())).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let all = crate::routines::load_from(&crate::routines::path());
        if all.is_empty() {
            label_muted(ui, "Nothing yet. When a typed command succeeds, Brian keeps its steps and replays them next time.");
        }
        for r in &all {
            ui.label(RichText::new(clip(&r.command, 80)).strong());
            label_muted(ui, &format!("{} steps. Worked {} times, failed {} times. A routine that fails twice in a row is dropped.", r.steps.len(), r.ok, r.fails));
            if button(ui, "Delete", Btn::Quiet, None, true, None).clicked() {
                acts.push(SAct::RoutineDelete(r.key.clone()));
            }
        }
    });
}

fn voice(ui: &mut Ui, c: &mut SettingsCtx, acts: &mut Vec<SAct>) {
    let e = &mut *c.edit;
    if ui.checkbox(&mut e.voice_on, "Brian speaks").changed() {
        acts.push(SAct::VoiceChanged);
    }
    if !c.tts_note.is_empty() {
        label_muted(ui, c.tts_note);
    }
    ui.checkbox(&mut e.voice_reactions, "Short reactions (\"Oh,\" \"Hmm,\") now and then");
    ui.horizontal(|ui| {
        field(ui, "Speed");
        if ui.add(egui::Slider::new(&mut e.voice_speed, 0.7..=1.3).fixed_decimals(2)).changed() {
            acts.push(SAct::VoiceChanged);
        }
    });
    ui.horizontal(|ui| {
        field(ui, "Volume");
        if ui.add(egui::Slider::new(&mut e.voice_volume, 0.0..=1.5).fixed_decimals(2)).changed() {
            acts.push(SAct::VoiceChanged);
        }
    });
    ui.add_space(S1);
    ui.label(RichText::new("Voice").size(16.0).strong());
    label_muted(ui, "Brian's replies are in English. Other languages are only for trying a voice.");
    let vu = &mut *c.voice_ui;
    ui.horizontal_wrapped(|ui| {
        for (i, l) in ["All", "Female", "Male"].iter().enumerate() {
            if ui.selectable_label(vu.filter == i as u8, *l).clicked() {
                vu.filter = i as u8;
            }
        }
        let cur = vu.lang.and_then(tts::lang_info).map(|l| format!("{} ({})", l.label, l.accent)).unwrap_or_else(|| "All languages".into());
        egui::ComboBox::from_id_salt("vlang").selected_text(cur).show_ui(ui, |ui| {
            if ui.selectable_label(vu.lang.is_none(), "All languages").clicked() {
                vu.lang = None;
            }
            for l in tts::LANGS.iter().filter(|l| tts::OFFERED_LANGS.contains(&l.code)) {
                if ui.selectable_label(vu.lang == Some(l.code), format!("{} ({})", l.label, l.accent)).clicked() {
                    vu.lang = Some(l.code);
                }
            }
        });
    });
    ui.add(egui::TextEdit::singleline(&mut vu.search).hint_text("Search voices").desired_width(f32::INFINITY).margin(Vec2::new(S3, 8.0)));
    let q = vu.search.trim().to_lowercase();
    let mut any = false;
    for l in tts::LANGS.iter().filter(|l| tts::OFFERED_LANGS.contains(&l.code)) {
        if vu.lang.is_some_and(|x| x != l.code) {
            continue;
        }
        for female in [true, false] {
            if (vu.filter == 1 && !female) || (vu.filter == 2 && female) {
                continue;
            }
            let list: Vec<&VoiceInfo> = c.voices.iter().filter(|v| v.lang == l.code && v.female == female && (q.is_empty() || v.friendly.to_lowercase().contains(&q) || l.label.to_lowercase().contains(&q) || l.accent.to_lowercase().contains(&q))).collect();
            if list.is_empty() {
                continue;
            }
            any = true;
            ui.add_space(S1);
            ui.label(RichText::new(format!("{} ({}) - {}", l.label, l.accent, if female { "Female" } else { "Male" })).size(13.0).color(MUTED()).strong());
            for v in list {
                voice_row(ui, v, l.accent, c.edit.voice_name == v.name, c.playing == Some(v.name.as_str()), acts, &mut c.edit.voice_name);
            }
        }
    }
    if !any {
        ui.add_space(S2);
        label_muted(ui, if c.voices.is_empty() { "No voices available yet. The voice engine has not loaded." } else { "No voices match." });
    }
}

fn voice_row(ui: &mut Ui, v: &VoiceInfo, accent: &str, selected: bool, playing: bool, acts: &mut Vec<SAct>, cur: &mut String) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 38.0), Sense::hover());
    let row = ui.interact(rect, ui.id().with(("vrow", v.id)), Sense::click());
    let play_rect = Rect::from_min_size(Pos2::new(rect.right() - 84.0, rect.top() + 3.0), Vec2::new(80.0, 32.0));
    let pr = ui.interact(play_rect, ui.id().with(("vplay", v.id)), Sense::click());
    row.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &v.friendly));
    let p = ui.painter();
    if selected {
        p.rect(rect, R_CTRL, RAISED(), Stroke::new(1.0, ACCENT()), egui::StrokeKind::Inside);
    } else if row.hovered() {
        p.rect_filled(rect, R_CTRL, HOVER());
    }
    if row.has_focus() {
        p.rect_stroke(rect, R_CTRL, Stroke::new(2.0, TEXT()), egui::StrokeKind::Inside);
    }
    if selected {
        icon(p, Icon::Check, Pos2::new(rect.left() + 16.0, rect.center().y), 8.0, ACCENT());
    }
    let name = p.layout_no_wrap(v.friendly.clone(), FontId::new(14.5, FontFamily::Proportional), TEXT());
    let nw = name.size().x;
    p.galley(Pos2::new(rect.left() + 34.0, rect.center().y - name.size().y / 2.0), name, TEXT());
    let mut x = rect.left() + 34.0 + nw + S2;
    if v.best {
        let t = p.layout_no_wrap("Best quality".into(), FontId::new(12.0, FontFamily::Proportional), ON_ACCENT());
        let r = Rect::from_min_size(Pos2::new(x, rect.center().y - 9.0), Vec2::new(t.size().x + 12.0, 18.0));
        p.rect_filled(r, 9.0, ACCENT());
        p.galley(Pos2::new(r.left() + 6.0, r.center().y - t.size().y / 2.0), t, ON_ACCENT());
        x = r.right() + S2;
    }
    if play_rect.left() - x > 70.0 {
        p.text(Pos2::new(x, rect.center().y), egui::Align2::LEFT_CENTER, accent, FontId::new(13.0, FontFamily::Proportional), MUTED());
    }
    // play button
    let hv = pr.hovered();
    p.rect(play_rect, R_CTRL, if hv { HOVER() } else { RAISED() }, Stroke::new(1.0, if hv { MUTED() } else { BORDER() }), egui::StrokeKind::Inside);
    if pr.has_focus() {
        p.rect_stroke(play_rect.expand(1.0), R_CTRL, Stroke::new(2.0, TEXT()), egui::StrokeKind::Outside);
    }
    icon(p, if playing { Icon::Square } else { Icon::Play }, Pos2::new(play_rect.left() + 16.0, play_rect.center().y), 7.0, TEXT());
    p.text(Pos2::new(play_rect.left() + 30.0, play_rect.center().y), egui::Align2::LEFT_CENTER, if playing { "Stop" } else { "Play" }, FontId::new(13.5, FontFamily::Proportional), TEXT());
    if pr.clicked() {
        acts.push(if playing { SAct::StopPlay } else { SAct::Play(v.name.clone()) });
    } else if row.clicked() && !selected {
        *cur = v.name.clone();
        acts.push(SAct::VoiceChanged);
    }
}

fn permissions(ui: &mut Ui, c: &mut SettingsCtx, acts: &mut Vec<SAct>) {
    label_muted(ui, "What Brian may do without asking: delete, send, buy, sign in or out, run commands.");
    let opts = [
        (PermMode::Ask, "Ask every time", "Every risky action asks first, every time."),
        (PermMode::Remember, "Ask once", "Asks the first time. Once you allow it, the same kind of action on the same site or app is not asked again."),
        (PermMode::Bypass, "Bypass permissions", "Never asks. Risky actions run right away."),
    ];
    for (m, label, desc) in opts {
        if ui.radio(c.live_mode == m, RichText::new(label).size(15.0)).clicked() && c.live_mode != m {
            acts.push(if m == PermMode::Bypass { SAct::RequestBypass } else { SAct::SetMode(m) });
        }
        egui::Frame::new().inner_margin(egui::Margin { left: 26, right: 0, top: 0, bottom: 6 }).show(ui, |ui| {
            ui.add(egui::Label::new(RichText::new(desc).size(13.0).color(MUTED())).wrap());
        });
    }
    if c.bypass_confirm {
        card(RAISED(), Stroke::new(1.5, WARNING())).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
                icon(ui.painter(), Icon::Warn, r.center(), 10.0, WARNING());
                ui.add(egui::Label::new(RichText::new("Brian will delete, send, buy and run commands without asking. Esc still stops it.").color(WARNING())).wrap());
            });
            ui.horizontal(|ui| {
                if button(ui, "Turn on", Btn::Primary, None, true, Some(100.0)).clicked() {
                    acts.push(SAct::ConfirmBypass);
                }
                if button(ui, "Cancel", Btn::Secondary, None, true, Some(100.0)).clicked() {
                    acts.push(SAct::CancelBypass);
                }
            });
        });
    }
    ui.add_space(S2);
    ui.label(RichText::new("Allowed permissions").size(16.0).strong());
    label_muted(ui, "Changing this list is only possible with the mouse, never by voice.");
    if c.allowed.is_empty() {
        label_muted(ui, "None yet. Allowing a risky action in \"Ask once\" mode adds it here.");
    }
    for (i, a) in c.allowed.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.add(egui::Label::new(a.describe()).wrap());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if button(ui, "Remove", Btn::Secondary, None, true, Some(84.0)).clicked() {
                    acts.push(SAct::RemoveAllowed(i));
                }
            });
        });
    }
    if !c.allowed.is_empty() && button(ui, "Clear all", Btn::Secondary, None, true, None).clicked() {
        acts.push(SAct::ClearAllowed);
    }
}

fn bubble_section(ui: &mut Ui, c: &mut SettingsCtx, acts: &mut Vec<SAct>) {
    if ui.checkbox(c.bubble_on, "Show the floating Brian bubble").changed() {
        acts.push(SAct::BubbleToggled);
    }
    label_muted(ui, "Click the bubble to open Brian, double-click to talk, right-click for the menu. It is never clicked by Brian.");
    ui.add_space(S2);
    if ui.checkbox(c.show_cursor, "Show Brian's cursor").changed() {
        acts.push(SAct::CursorToggled);
    }
    field(ui, "Cursor mode");
    let e = &mut *c.edit;
    egui::ComboBox::from_id_salt("cursor_mode").selected_text(if e.cursor_mode == "real" { "Use my mouse" } else { "Own cursor" }).show_ui(ui, |ui| {
        ui.selectable_value(&mut e.cursor_mode, "own".to_string(), "Own cursor");
        ui.selectable_value(&mut e.cursor_mode, "real".to_string(), "Use my mouse");
    });
}

fn advanced(ui: &mut Ui, c: &mut SettingsCtx) {
    let e = &mut *c.edit;
    field(ui, "Thinking");
    egui::ComboBox::from_id_salt("thinking").selected_text(e.thinking.clone()).show_ui(ui, |ui| {
        for o in ["off", "minimal", "low"] {
            ui.selectable_value(&mut e.thinking, o.to_string(), o);
        }
    });
    field(ui, "Monitor");
    egui::ComboBox::from_id_salt("monitor").selected_text(e.monitor.clone()).show_ui(ui, |ui| {
        for o in ["follow", "primary", "all"] {
            ui.selectable_value(&mut e.monitor, o.to_string(), o);
        }
    });
    field(ui, "Stop key");
    ui.add(egui::TextEdit::singleline(&mut e.stop_key).desired_width(160.0).margin(Vec2::new(S3, 8.0)));
    ui.add_space(S1);
    field(ui, "Log (technical trace for troubleshooting, stays on this computer)");
    egui::ComboBox::from_id_salt("loglevel").selected_text(e.log_level.clone()).show_ui(ui, |ui| {
        for o in ["off", "normal", "verbose"] {
            ui.selectable_value(&mut e.log_level, o.to_string(), o);
        }
    });
    ui.checkbox(&mut e.log_transcripts, "Write what I say into the log (off by default)");
    ui.horizontal(|ui| {
        if button(ui, "Open logs folder", Btn::Secondary, None, true, None).clicked() {
            let _ = std::process::Command::new("explorer.exe").arg(crate::runlog::log_dir()).spawn();
        }
        if button(ui, "Copy last job log", Btn::Secondary, None, true, None).clicked() {
            ui.ctx().copy_text(crate::runlog::last_job_text());
        }
    });
    ui.add_space(S1);
    if !e.onboarded {
        label_muted(ui, "The welcome setup will show on Home after you press Save.");
    } else if button(ui, "Show the welcome setup again", Btn::Quiet, None, true, None).clicked() {
        e.onboarded = false;
    }
    ui.checkbox(&mut e.routines_on, "Replay saved routines when I repeat a typed command");
    if button(ui, "Forget all routines", Btn::Quiet, None, true, None).clicked() {
        crate::routines::save_to(&crate::routines::path(), &[]);
    }
    ui.add_space(S1);
    egui::Grid::new("adv").num_columns(2).spacing([S3, S2]).show(ui, |ui| {
        let mut num = |ui: &mut Ui, l: &str, w: egui::DragValue| {
            ui.label(l);
            ui.add(w);
            ui.end_row();
        };
        num(ui, "Max steps", egui::DragValue::new(&mut e.max_steps).range(1..=200));
        num(ui, "Time limit per task (seconds)", egui::DragValue::new(&mut e.max_total_secs).range(30..=3600));
        num(ui, "Screenshot max width", egui::DragValue::new(&mut e.screenshot_max_width).range(320..=3840));
        num(ui, "JPEG quality", egui::DragValue::new(&mut e.jpeg_quality).range(10..=100));
        num(ui, "Settle delay (ms)", egui::DragValue::new(&mut e.settle_ms).range(0..=5000));
        num(ui, "Max settle (ms)", egui::DragValue::new(&mut e.max_settle_ms).range(250..=10000));
        num(ui, "Hedge after (ms)", egui::DragValue::new(&mut e.hedge_after_ms).range(0..=60000));
        num(ui, "Requests per minute limit", egui::DragValue::new(&mut e.rpm_limit).range(1..=1000));
        num(ui, "Request timeout (s)", egui::DragValue::new(&mut e.request_timeout_s).range(5..=120));
        num(ui, "Typing delay (ms/char)", egui::DragValue::new(&mut e.type_delay_ms).range(0..=200));
        ui.label("Speech-to-text (restart to apply)");
        egui::ComboBox::from_id_salt("stt").selected_text(e.stt.clone()).show_ui(ui, |ui| {
            for o in ["whisper", "gemini"] {
                ui.selectable_value(&mut e.stt, o.to_string(), o);
            }
        });
        ui.end_row();
        ui.label("Whisper folder");
        ui.add(egui::TextEdit::singleline(&mut e.whisper_dir).desired_width(200.0));
        ui.end_row();
        ui.label("Whisper model file");
        ui.add(egui::TextEdit::singleline(&mut e.whisper_model).desired_width(200.0));
        ui.end_row();
        ui.label("Whisper language (en/auto)");
        ui.add(egui::TextEdit::singleline(&mut e.whisper_language).desired_width(80.0));
        ui.end_row();
        ui.label("Hands-free: stop after silence, ms (0 = off)");
        ui.add(egui::DragValue::new(&mut e.vad_end_ms).range(0..=3000).speed(50.0));
        ui.end_row();
        ui.label("Phone remote port (advanced)");
        ui.add(egui::DragValue::new(&mut e.remote_port).range(1024..=65535));
        ui.end_row();
        ui.label("Check memory before loading models");
        ui.checkbox(&mut e.memory_guard, "");
        ui.end_row();
        ui.label("Free memory when idle");
        ui.vertical(|ui| {
            ui.checkbox(&mut e.free_idle_memory, "");
            ui.add(egui::Label::new(RichText::new("Frees about 900 MB on the graphics card. Your first command after a break is slower.").size(13.0).color(MUTED())).wrap());
        });
        ui.end_row();
        ui.label("Mic pre-roll (restart to apply)");
        ui.checkbox(&mut e.mic_preroll, "");
        ui.end_row();
        ui.label("Kokoro folder");
        ui.add(egui::TextEdit::singleline(&mut e.kokoro_dir).desired_width(200.0));
        ui.end_row();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lum(c: Color32) -> f32 {
        let f = |v: u8| {
            let s = v as f32 / 255.0;
            if s <= 0.03928 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
    }
    fn ratio(a: Color32, b: Color32) -> f32 {
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    #[test]
    fn text_contrast_is_at_least_4_5() {
        for light in [true, false] {
        pal::set_light(light);
        for bg in [BG(), PANEL(), RAISED(), HOVER()] {
            for fg in [TEXT(), MUTED(), SUCCESS(), WARNING(), ERROR()] {
                assert!(ratio(fg, bg) >= 4.5, "{fg:?} on {bg:?} = {}", ratio(fg, bg));
            }
        }
        for fill in [ACCENT(), ACCENT_HOVER(), ACCENT_PRESSED()] {
            assert!(ratio(ON_ACCENT(), fill) >= 4.5, "on accent {fill:?} = {}", ratio(ON_ACCENT(), fill));
        }
        for fill in [RECORD(), Color32::from_rgb(0xA0, 0x3A, 0x31), Color32::from_rgb(0xB1, 0x42, 0x3A)] {
            assert!(ratio(Color32::WHITE, fill) >= 4.5, "white on {fill:?} = {}", ratio(Color32::WHITE, fill));
        }
        assert!(ratio(ACCENT(), BG()) >= 3.0, "focus ring / accent graphics against the background");
        }
        pal::set_light(true);
    }
}

/// Plain-language activity line from the agent's technical action description (no coordinates, no timings).
pub fn plain_action(desc: &str, ok: bool) -> String {
    if let Some(r) = desc.strip_prefix(crate::plain::PLAIN_MARK) {
        return r.to_string();
    }
    let low = desc.to_lowercase();
    let (prefix, core) = if let Some(i) = low.find(" (denied)") {
        ("Denied: ", &desc[..i])
    } else if let Some(i) = low.find(" (refused") {
        ("Refused: ", &desc[..i])
    } else if let Some(i) = low.find(" (not done") {
        ("Not done: ", &desc[..i])
    } else {
        ("", desc)
    };
    // target name in [brackets], then strip coordinates, counts and parenthetical reasons
    let mut target = core.split_once('[').and_then(|(_, r)| r.split_once(']')).map(|(t, _)| t.trim().to_string()).filter(|t| !t.is_empty());
    // click_element 22 [Button] 'Send message': the bracket is the control type, the quoted text is the real name
    if core.starts_with("click_element ") {
        let name = core.split_once(" '").and_then(|(_, r)| r.rsplit_once('\'')).map(|(n, _)| n.trim().to_string());
        target = match name {
            Some(n) if !n.is_empty() => Some(n),
            _ => None,
        };
        if target.is_none() {
            return format!("{prefix}{}", if ok { "Clicked a button I can't read the name of" } else { "Couldn't click a button I can't read the name of" });
        }
    }
    let mut base = core.split('[').next().unwrap_or(core).to_string();
    if let Some(i) = base.find(" at (") {
        base.truncate(i);
    }
    if let Some(i) = base.find(" (") {
        base.truncate(i);
    }
    let words: Vec<&str> = base.split_whitespace().filter(|w| !(w.starts_with('x') && w[1..].chars().all(|c| c.is_ascii_digit()) && w.len() > 1)).collect();
    let mut b = words.join(" ");
    let l = b.to_lowercase();
    if l.ends_with("click") || l.contains(" click") || l.starts_with("click") {
        b = match &target {
            Some(t) => format!("click \"{t}\""),
            None => "click".to_string(),
        };
    } else if let Some(t) = &target {
        b = format!("{b} \"{t}\"");
    }
    let mapped = [("open_url ", "open "), ("launch_app ", "open "), ("focus_window ", "switch to "), ("select_tab ", "switch to tab ")];
    let mut b = b;
    for (k, v) in mapped {
        if let Some(rest) = b.strip_prefix(k) {
            b = format!("{v}{rest}");
            break;
        }
    }
    let cap = |s: &str| {
        let mut c = s.chars();
        c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
    };
    let lower_first = |s: &str| {
        let mut c = s.chars();
        c.next().map(|f| f.to_lowercase().collect::<String>() + c.as_str()).unwrap_or_default()
    };
    if !prefix.is_empty() {
        return format!("{prefix}{b}");
    }
    if ok {
        if b.starts_with("click") {
            format!("Clicked{}", &b[5..])
        } else if let Some(r) = b.strip_prefix("open ") {
            format!("Opened {r}")
        } else if let Some(r) = b.strip_prefix("switch to ") {
            format!("Switched to {r}")
        } else {
            cap(&b)
        }
    } else {
        format!("Couldn't {}", lower_first(&b))
    }
}

#[cfg(test)]
mod plain_tests {
    use super::*;
    #[test]
    fn plain_lines_have_no_numbers_from_timing_or_coordinates() {
        assert_eq!(plain_action("click_element 22 [Button] 'Send message'", true), "Clicked \"Send message\"");
        assert_eq!(plain_action("click_element 22 [Button] 'Send message'", false), "Couldn't click \"Send message\"");
        assert_eq!(plain_action("click_element 7 [Button] ''", true), "Clicked a button I can't read the name of");
        assert!(row_visible(RowKind::Ok, false) && row_visible(RowKind::Fail, false) && row_visible(RowKind::Done, false));
        assert!(!row_visible(RowKind::Info, false) && !row_visible(RowKind::Latency, false), "raw lines only with Details on");
        assert!(row_visible(RowKind::Info, true));
        assert_eq!(plain_action("left click x1 at (400,300) [Send button]", true), "Clicked \"Send button\"");
        assert_eq!(plain_action("left click x1 at (400,300) [Send button]", false), "Couldn't click \"Send button\"");
        assert_eq!(plain_action("scroll the message list (timed out, 2000 ms)", false), "Couldn't scroll the message list");
        assert_eq!(plain_action("click at (1,2) [Delete] (denied)", false), "Denied: click \"Delete\"");
        assert!(!plain_action("type text hello (refused: Brian's own window)", false).contains("own window") || plain_action("type text hello (refused: Brian's own window)", false).starts_with("Refused"));
    }
}

/// The one line that replaces the old buttons: how to talk, and the live state while the key is held.
fn talk_line(ui: &mut Ui, v: &MainView) {
    let stroke = Stroke::new(1.0, if v.recording { RECORD() } else { BORDER() });
    card(if v.recording { RAISED() } else { PANEL() }, stroke).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
            icon(ui.painter(), if v.recording { Icon::Ear } else { Icon::Mic }, r.center(), 11.0, if v.recording { RECORD() } else { ACCENT() });
            ui.vertical(|ui| {
                if v.recording {
                    ui.label(RichText::new("Listening. Release to send").size(16.0).strong());
                } else if v.waiting_answer {
                    ui.label(RichText::new(format!("Hold {} and say allow or deny", v.ptt)).size(16.0).strong());
                } else {
                    ui.label(RichText::new(talk_prompt(v.ptt)).size(16.0).strong());
                }
                let sub = if v.recording {
                    "Speak now.".to_string()
                } else if v.waiting_answer {
                    "Your answer goes to the question below.".to_string()
                } else {
                    "Double-click the bubble to start and stop talking.".to_string()
                };
                ui.label(RichText::new(sub).size(13.0).color(MUTED()));
            });
        });
        if v.recording {
            let w = ui.available_width();
            meter(ui, v.level, w, true);
        }
    });
}

/// "Hold F9 and speak" with the user's real key.
pub fn talk_prompt(key: &str) -> String {
    format!("Hold {key} and speak")
}

/// Settings > General > "Talk key": shows the key; click, press the new one. Applies and saves at once.
pub fn talk_key_row(ui: &mut Ui, pick: PickView, talk_label: &str, pick_msg: Option<(bool, &str)>, acts: &mut Vec<SAct>) {
    field(ui, "Talk key");
    match pick {
        PickView::Idle | PickView::Capturing => {
            let capturing = pick == PickView::Capturing;
            ui.horizontal(|ui| {
                let label = if capturing { "Press any key\u{2026}".to_string() } else { talk_label.to_string() };
                let r = button(ui, &label, if capturing { Btn::Primary } else { Btn::Secondary }, Some(Icon::Mic), true, Some(190.0));
                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("rect_talk_key"), r.rect));
                if r.clicked() {
                    acts.push(if capturing { SAct::TalkCancel } else { SAct::TalkCapture });
                } else if capturing && ui.input(|i| i.pointer.any_pressed()) && !r.hovered() {
                    acts.push(SAct::TalkCancel); // clicking elsewhere cancels
                }
                let is_default = talk_label == "F9";
                if button(ui, "Reset to F9", Btn::Quiet, None, !capturing && !is_default, None).clicked() {
                    acts.push(SAct::TalkReset);
                }
            });
            if capturing {
                label_muted(ui, "Press a key or a combination such as Ctrl+Shift+F9. Esc cancels.");
            } else {
                label_muted(ui, &format!("Hold {} and speak. Esc stops a running task.", talk_label));
            }
        }
        PickView::Warn(k) => {
            card(RAISED(), Stroke::new(1.5, WARNING())).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                    icon(ui.painter(), Icon::Warn, r.center(), 9.0, WARNING());
                    ui.label(RichText::new(format!("Use {k} as the talk key?")).strong().color(WARNING()));
                });
                ui.add(egui::Label::new(RichText::new(crate::hotkey::WARNING_TEXT).color(TEXT())).wrap());
                ui.horizontal(|ui| {
                    if button(ui, "Use it anyway", Btn::Primary, Some(Icon::Check), true, Some(150.0)).clicked() {
                        acts.push(SAct::TalkWarnYes);
                    }
                    if button(ui, "Cancel", Btn::Secondary, Some(Icon::Cross), true, Some(110.0)).clicked() {
                        acts.push(SAct::TalkWarnNo);
                    }
                });
            });
        }
    }
    if let Some((ok, m)) = pick_msg {
        ui.add(egui::Label::new(RichText::new(m).size(13.0).color(if ok { SUCCESS() } else { WARNING() })).wrap());
    }
    ui.add_space(S1);
}

/// What Brian says, in the main window (used when the bubble is off).
fn say_card(ui: &mut Ui, kind: crate::speech::BoxKind, text: &str) {
    use crate::speech::BoxKind as K;
    let (ic, col) = match kind {
        K::Error => (Icon::Cross, ERROR()),
        K::Listening => (Icon::Ear, ACCENT()),
        K::Heard => (Icon::Mic, MUTED()),
        K::Progress => (Icon::Dots, MUTED()),
        K::Say => (Icon::Speaker, ACCENT()),
    };
    card(PANEL(), Stroke::new(1.0, BORDER())).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_top(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
            icon(ui.painter(), ic, Pos2::new(r.center().x, r.top() + 11.0), 9.0, col);
            let c = match kind {
                K::Error => ERROR(),
                K::Progress => MUTED(),
                _ => TEXT(),
            };
            ui.add(egui::Label::new(RichText::new(clip(text, 400)).size(15.0).color(c)).wrap());
        });
    });
}

/// The permission question in plain words: without the "Confirm needed:" prefix.
pub fn plain_question(desc: &str) -> String {
    desc.trim().trim_start_matches("Confirm needed:").trim().to_string()
}

#[cfg(test)]
mod perm_button_tests {
    use super::*;
    #[test]
    fn the_first_button_is_never_an_always_allow() {
        for rem in [None, Some("send in Gmail")] {
            let b = perm_buttons(9, rem);
            assert_eq!(b[0], (UiAct::Allow(9), PermBtn::Once), "Allow once comes first");
            assert_eq!(b[1].1, PermBtn::Deny);
            assert_eq!(b.iter().filter(|x| matches!(x.1, PermBtn::Always(_))).count(), rem.is_some() as usize);
            assert!(!matches!(b[0].1, PermBtn::Always(_)));
        }
    }
}
