//! Brian's interface: theme, icons, buttons and every screen as a pure function of plain data.
//! `ui.rs` owns the state and feeds these; `--ui-preview` renders the same functions offscreen.

use crate::perms::{Allowed, PermMode};
use crate::settings::Settings;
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

pub use crate::style::{button, pal, Btn, R_CARD, R_CTRL, S1, S2, S3, S4, S6};
use pal::*;

pub fn apply_theme(ctx: &egui::Context) {
    crate::style::install_fonts(ctx);
    let mut v = if pal::is_light() { egui::Visuals::light() } else { egui::Visuals::dark() };
    v.override_text_color = None;
    v.panel_fill = BG();
    v.window_fill = RAISED();
    v.extreme_bg_color = RAISED();
    v.faint_bg_color = TILE();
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
            (TextStyle::Heading, FontId::new(17.0, FontFamily::Proportional)),
            (TextStyle::Body, FontId::new(14.0, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(14.0, FontFamily::Proportional)),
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
    ToggleListening,
    Run,
    Stop,
    OpenSettings,
    AllowAlways(u64),
    Allow(u64),
    Deny(u64),
    Continue,
    UndoSaved(u64),
    DismissSaved,
    /// a part of the Setup page (usize::MAX: the page itself)
    OpenPart(usize),
    OpenActivity,
    OpenMemory,
    OpenPermissions,
    OpenJob(u64),
    SetVoice(bool),
    CloseResult,
}

pub struct MainView<'a> {
    /// what the grid shows
    pub data: &'a crate::home::HomeData,
    /// a finished result is still up
    pub live: bool,
    pub face: Option<&'a egui::TextureHandle>,
    pub state: Face,
    pub status: &'a str,
    /// speech is slow right now (graphics card off), in one plain line
    pub slow_note: Option<&'a str>,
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
    /// listening without the talk key is on
    pub standby: bool,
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
    crate::style::card(ui, |ui| {
        ui.horizontal(|ui| {
            crate::style::pill(ui, "Brian needs your OK", crate::style::Tone::Peach);
        });
        ui.add_space(S2);
        ui.add(egui::Label::new(RichText::new(cf.desc).color(TEXT())).wrap());
        if !cf.hint.is_empty() {
            ui.add(egui::Label::new(RichText::new(cf.hint).size(13.0).color(MUTED())).wrap());
        }
        ui.add_space(S1);
        ui.horizontal_wrapped(|ui| {
            for b in perm_buttons(cf.id, cf.remember) {
                let (label, kind, ic, w) = match &b.1 {
                    PermBtn::Once => ("Allow once".to_string(), Btn::Primary, Some(Icon::Check), None),
                    PermBtn::Deny => ("Deny".to_string(), Btn::Secondary, Some(Icon::Cross), Some(96.0)),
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

pub(crate) fn row(ui: &mut Ui, r: &ViewRow, details: bool) {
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
        card(DONE_BG(), Stroke::new(1.0, DONE_BORDER())).show(ui, |ui| {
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
    pub reduce_motion: &'a mut bool,
    pub show_cursor: &'a mut bool,
    pub bubble_on: &'a mut bool,
    pub talk_label: &'a str,
    /// why replies cannot be spoken on this computer; None when they can
    pub voice_reason: Option<&'a str>,
    /// why the last reply was only shown although speaking is on
    pub voice_note: Option<&'a str>,
    pub pick: PickView<'a>,
    pub pick_msg: Option<(bool, &'a str)>,
    pub mem: &'a MemView,
    pub mem_ui: &'a mut MemUi,
    pub rules_ui: &'a mut RulesUi,
    /// something on the page differs from what is saved (the sections that still have a Save button)
    pub dirty: bool,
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
    /// General changed something: save it now
    GeneralChanged,
    Close,
    TestKey,
    SetMode(PermMode),
    RequestBypass,
    ConfirmBypass,
    CancelBypass,
    RemoveAllowed(usize),
    ClearAllowed,
    Quit,
    VoiceChanged,
    PlaySample,
    CursorToggled,
    BubbleToggled,
    TalkCapture,
    TalkCancel,
    TalkReset,
    TalkWarnYes,
    TalkWarnNo,
    ShowSetup,
    ChangeKey,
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
    use crate::style;
    let mut acts = Vec::new();
    ui.spacing_mut().item_spacing.y = style::GAP;
    style::heading_bar(ui, "Settings", |_| {});
    let margin = if ui.available_width() < style::SECTIONS_NARROW { S2 } else { S4 };
    style::panel().fill(RAISED()).inner_margin(egui::Margin::same(margin as i8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.set_height(ui.available_height());
        // General and Permissions save at once; the others keep their Save button, shown after a change
        let saves_itself = matches!(*section, Section::General | Section::Permissions);
        let footer_h = if !saves_itself && (c.dirty || c.save_msg.is_some()) { style::BUTTON_H + style::GAP } else { style::ZERO };
        let body_h = (ui.available_height() - footer_h).max(120.0);
        if ui.available_width() >= style::SECTIONS_NARROW {
            let full_w = ui.available_width();
            ui.allocate_ui(Vec2::new(full_w, body_h), |ui| ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(Vec2::new(style::SECTIONS_W, body_h), egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.set_width(style::SECTIONS_W);
                    ui.spacing_mut().item_spacing.y = S1;
                    for s in Section::ALL {
                        let sel = *section == s;
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(style::SECTIONS_W, style::BUTTON_H), Sense::click());
                        resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, sel, s.label()));
                        let p = ui.painter();
                        let round = rect.height() / 2.0;
                        if sel || resp.hovered() {
                            p.rect_filled(rect, round, if sel { PANEL() } else { TILE() });
                        }
                        if resp.has_focus() {
                            p.rect_stroke(rect, round, Stroke::new(2.0, ACCENT()), egui::StrokeKind::Inside);
                        }
                        let font = if sel { style::semi(ui, style::T_BODY) } else { style::regular(style::T_BODY) };
                        ui.painter().text(Pos2::new(rect.left() + S4, rect.center().y), egui::Align2::LEFT_CENTER, s.label(), font, if sel { TEXT() } else { MUTED() });
                        if resp.clicked() {
                            *section = s;
                        }
                    }
                });
                let x = ui.cursor().left() + S1;
                let top = ui.cursor().top();
                ui.painter().line_segment([Pos2::new(x, top), Pos2::new(x, top + body_h)], Stroke::new(1.0, BORDER()));
                ui.add_space(S4);
                ui.vertical(|ui| {
                    section_body(ui, *section, c, body_h, &mut acts);
                });
            }));
        } else {
            ui.horizontal_wrapped(|ui| {
                for s in Section::ALL {
                    if style::capsule(ui, s.label(), None, *section == s).clicked() {
                        *section = s;
                    }
                }
            });
            let h = (ui.available_height() - footer_h).max(100.0);
            section_body(ui, *section, c, h, &mut acts);
        }
        if footer_h > style::ZERO {
            ui.horizontal(|ui| {
                if c.dirty && button(ui, "Save", Btn::Primary, None, true, Some(96.0)).clicked() {
                    acts.push(SAct::Save);
                }
                if let Some((ok, m)) = c.save_msg {
                    let (i, col) = if ok { (Icon::Check, SUCCESS()) } else { (Icon::Cross, ERROR()) };
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                    icon(ui.painter(), i, r.center(), 8.0, col);
                    ui.label(RichText::new(m).color(col));
                }
            });
        }
    });
    acts
}

fn section_body(ui: &mut Ui, s: Section, c: &mut SettingsCtx, h: f32, acts: &mut Vec<SAct>) {
    egui::ScrollArea::vertical().id_salt(("settings", s as u8)).max_height(h).auto_shrink([false, false]).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let title = crate::style::strong(ui, s.label(), crate::style::T_SECTION);
        ui.label(title);
        match s {
            Section::General => crate::settings_rows::general(ui, c, acts),
            Section::Voice => voice(ui, c, acts),
            Section::Permissions => crate::settings_rows::permissions(ui, c, acts),
            Section::Bubble => bubble_section(ui, c, acts),
            Section::Memory => memory_section(ui, c, acts),
            Section::Rules => rules_section(ui, c),
            Section::Connectors => crate::connpages::connectors_section(ui),
            Section::Skills => crate::connpages::skills_section(ui),
            Section::Advanced => advanced(ui, c, acts),
        }
    });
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
    label_muted(ui, &format!("How Brian listens and speaks. Hold {} and speak, or double-click the bubble to talk hands-free. Replies are always shown as text.", c.talk_label));
    ui.add_space(S1);
    let e = &mut *c.edit;
    let before = (e.mic_device.clone(), e.free_idle_memory);
    ui.horizontal(|ui| {
        field(ui, "Microphone");
        let cur = if e.mic_device.is_empty() { "Default microphone".to_string() } else { e.mic_device.clone() };
        egui::ComboBox::from_id_salt("vmic").selected_text(cur).show_ui(ui, |ui| {
            ui.selectable_value(&mut e.mic_device, String::new(), "Default microphone");
            for m in c.mics {
                ui.selectable_value(&mut e.mic_device, m.clone(), m);
            }
        });
    });
    ui.checkbox(&mut e.free_idle_memory, "Free memory when idle");
    if before != (e.mic_device.clone(), e.free_idle_memory) {
        acts.push(SAct::VoiceChanged);
    }
    ui.add_space(S2);
    spoken_replies(ui, c, acts);
}

fn spoken_replies(ui: &mut Ui, c: &mut SettingsCtx, acts: &mut Vec<SAct>) {
    let ok = c.voice_reason.is_none();
    let e = &mut *c.edit;
    ui.label(RichText::new("Spoken replies").size(16.0).strong());
    let mut on = e.speak_replies && ok;
    if ui.add_enabled(ok, egui::Checkbox::new(&mut on, "Speak replies out loud")).changed() {
        e.speak_replies = on;
        acts.push(SAct::VoiceChanged);
    }
    if let Some(why) = c.voice_reason {
        label_muted(ui, why);
        return;
    }
    label_muted(ui, "Results, questions and permission questions are said. During a call or a full-screen video they are only shown.");
    if let Some(note) = c.voice_note {
        ui.label(RichText::new(note).color(WARNING()));
    }
    let mut changed = false;
    ui.horizontal(|ui| {
        field(ui, "Voice");
        egui::ComboBox::from_id_salt("voice_name").width(220.0).selected_text(crate::speak::voice_label(&e.voice_name)).show_ui(ui, |ui| {
            for v in crate::speak::VOICES {
                changed |= ui.selectable_value(&mut e.voice_name, v.to_string(), crate::speak::voice_label(v)).changed();
            }
        });
    });
    ui.horizontal(|ui| {
        field(ui, "Speed");
        changed |= ui.add(egui::Slider::new(&mut e.voice_speed, 0.7..=1.3).fixed_decimals(2)).changed();
    });
    ui.horizontal(|ui| {
        field(ui, "Volume");
        changed |= ui.add(egui::Slider::new(&mut e.voice_volume, 0.1..=1.5).fixed_decimals(2)).changed();
    });
    if button(ui, "Play a sample", Btn::Secondary, Some(Icon::Play), true, None).clicked() {
        acts.push(SAct::PlaySample);
    }
    if changed {
        acts.push(SAct::VoiceChanged);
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

fn advanced(ui: &mut Ui, c: &mut SettingsCtx, acts: &mut Vec<SAct>) {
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
    ui.checkbox(&mut e.log_commands, "Write typed commands and typed text into the job logs");
    label_muted(ui, "Off for new installs. With both off, the job logs hold only how long each text was.");
    ui.horizontal(|ui| {
        if button(ui, "Open logs folder", Btn::Secondary, None, true, None).clicked() {
            let _ = std::process::Command::new("explorer.exe").arg(crate::runlog::log_dir()).spawn();
        }
        if button(ui, "Copy last job log", Btn::Secondary, None, true, None).clicked() {
            ui.ctx().copy_text(crate::runlog::last_job_text());
        }
    });
    ui.add_space(S1);
    if button(ui, "Open Setup", Btn::Quiet, None, true, None).clicked() {
        acts.push(SAct::ShowSetup);
    }
    ui.checkbox(&mut e.routines_on, "Replay saved routines when I repeat a typed command");
    if button(ui, "Forget all routines", Btn::Quiet, None, true, None).clicked() {
        crate::routines::save_to(&crate::routines::path(), &[]);
    }
    ui.add_space(S1);
    let col = ui.available_width() * 0.55; // long labels wrap in a narrow window
    egui::Grid::new("adv").num_columns(2).max_col_width(col).spacing([S3, S2]).show(ui, |ui| {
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
        #[cfg(feature = "remote")]
        ui.label("Phone remote port (advanced)");
        #[cfg(feature = "remote")]
        ui.add(egui::DragValue::new(&mut e.remote_port).range(1024..=65535));
        #[cfg(feature = "remote")]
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
    fn the_finished_card_is_readable_in_both_themes() {
        for light in [true, false] {
            pal::set_light(light);
            // what is written on it: the summary, the details under it, the tick
            for (fg, least) in [(TEXT(), 7.0), (MUTED(), 4.5), (SUCCESS(), 4.5)] {
                assert!(ratio(fg, DONE_BG()) >= least, "light={light} {fg:?} = {}", ratio(fg, DONE_BG()));
            }
            assert_eq!(lum(DONE_BG()) > 0.5, light, "a light surface in the light theme");
        }
        pal::set_light(true);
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
        assert!(ratio(ON_PRIMARY(), PRIMARY()) >= 4.5 && ratio(ON_PRIMARY(), PRIMARY_HOVER()) >= 4.5);
        for t in [crate::style::Tone::Lavender, crate::style::Tone::Mint, crate::style::Tone::Peach, crate::style::Tone::Rose] {
            let (bg, fg) = t.colors();
            assert!(ratio(fg, bg) >= 4.5, "light={light} {t:?} pill = {}", ratio(fg, bg));
        }
        for bg in [TILE(), PILL()] {
            assert!(ratio(TEXT(), bg) >= 4.5 && ratio(MUTED(), bg) >= 4.5, "light={light} {bg:?}");
        }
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

/// "Hold F9 and speak" with the user's real key.
pub fn talk_prompt(key: &str) -> String {
    format!("Hold {key} and speak")
}

/// What Brian says, in the main window (used when the bubble is off).
pub(crate) fn say_card(ui: &mut Ui, kind: crate::speech::BoxKind, text: &str) {
    use crate::speech::BoxKind as K;
    let (ic, col) = match kind {
        K::Error => (Icon::Cross, ERROR()),
        K::Listening => (Icon::Ear, ACCENT()),
        K::Heard => (Icon::Mic, MUTED()),
        K::Progress => (Icon::Dots, MUTED()),
        K::Say => (Icon::Speaker, ACCENT()),
    };
    crate::style::card(ui, |ui| {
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
