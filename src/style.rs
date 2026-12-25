//! The one place for colours, sizes, fonts and shared parts. Page files (nav, home, activity, setup_page, first_run,
//! settings_rows) hold no colour or size literals; a test below reads them to check that.

use crate::view::{icon, Icon};
use egui::{Align2, Color32, FontFamily, FontId, Pos2, Rect, Response, RichText, Sense, Stroke, Ui, Vec2};

/// The palette of the app windows: sage and near-white by default, a deep warm dark as a choice.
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
    fn pick(light: u32, dark: u32) -> Color32 {
        let v = if is_light() { light } else { dark };
        Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
    }
    /// window background
    pub fn BG() -> Color32 { pick(0xE8ECD9, 0x1D1F1A) }
    /// large floating panels
    pub fn PANEL() -> Color32 { pick(0xF1F2E8, 0x262823) }
    /// cards
    pub fn RAISED() -> Color32 { pick(0xFDFDF9, 0x2F312B) }
    /// info tiles inside cards
    pub fn TILE() -> Color32 { pick(0xF1F2E8, 0x383B33) }
    /// secondary buttons, dropdown pills
    pub fn PILL() -> Color32 { pick(0xE9EBDD, 0x3B3E36) }
    pub fn HOVER() -> Color32 { pick(0xE2E5D3, 0x44473E) }
    pub fn BORDER() -> Color32 { pick(0xE4E7D6, 0x41443A) }
    pub fn TEXT() -> Color32 { pick(0x262624, 0xEDEEE6) }
    pub fn MUTED() -> Color32 { pick(0x575950, 0xB4B6A9) }
    /// text links, focus rings and highlights that must be readable
    pub fn ACCENT() -> Color32 { pick(0x4A459F, 0xC3C1F7) }
    pub fn ACCENT_HOVER() -> Color32 { pick(0x3D388A, 0xD6D5FA) }
    pub fn ACCENT_PRESSED() -> Color32 { pick(0x322E73, 0xAEABF0) }
    pub fn ON_ACCENT() -> Color32 { pick(0xFFFFFF, 0x1D1F1A) }
    /// the soft accent fill
    pub fn LAVENDER() -> Color32 { pick(0xB4B2F2, 0x9B98E6) }
    pub fn ON_LAVENDER() -> Color32 { pick(0x262624, 0x1D1F1A) }
    /// the one dark button of a card
    pub fn PRIMARY() -> Color32 { pick(0x303030, 0xEDEEE6) }
    pub fn PRIMARY_HOVER() -> Color32 { pick(0x454545, 0xD8DACD) }
    pub fn ON_PRIMARY() -> Color32 { pick(0xFFFFFF, 0x1D1F1A) }
    pub fn RECORD() -> Color32 { pick(0x9C3328, 0xB9473C) }
    pub fn SUCCESS() -> Color32 { pick(0x23693F, 0x8FD3A6) }
    pub fn WARNING() -> Color32 { pick(0x8A4B12, 0xEFB57A) }
    pub fn ERROR() -> Color32 { pick(0x9C3328, 0xF2A099) }
    pub fn SHADOW() -> Color32 {
        if is_light() { Color32::from_rgba_premultiplied(8, 10, 4, 0x14) } else { Color32::from_rgba_premultiplied(0, 0, 0, 0x60) }
    }
    // pills: (fill, text)
    pub fn LAV_BG() -> Color32 { pick(0xE9E8FB, 0x34325A) }
    pub fn LAV_FG() -> Color32 { pick(0x4A459F, 0xD0CEFA) }
    pub fn MINT_BG() -> Color32 { pick(0xDDF3E4, 0x22402E) }
    pub fn PEACH_BG() -> Color32 { pick(0xFBE9D8, 0x4A3520) }
    pub fn ROSE_BG() -> Color32 { pick(0xFAE0DE, 0x4C2926) }
    /// the finished-task card
    pub fn DONE_BG() -> Color32 { pick(0xEEF7F0, 0x23352A) }
    pub fn DONE_BORDER() -> Color32 { pick(0xC9E0D1, 0x2F4A3C) }
    pub fn TINT() -> Color32 { LAV_BG() }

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

/// Windows' "Animation effects" switch is off.
pub fn windows_animations_off() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS};
    let mut on = windows::core::BOOL(1);
    let read = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut on as *mut _ as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    read.is_ok() && !on.as_bool()
}

// ---------------------------------------------------------------- sizes

pub const S1: f32 = 4.0;
pub const S2: f32 = 8.0;
pub const S3: f32 = 12.0;
pub const S4: f32 = 16.0;
pub const S6: f32 = 24.0;
/// gap between the floating panels
pub const GAP: f32 = 10.0;
pub const R_CTRL: f32 = 8.0;
pub const R_TILE: f32 = 12.0;
pub const R_CARD: f32 = 18.0;
pub const R_PANEL: f32 = 24.0;
pub const BUTTON_H: f32 = 36.0;

pub const T_PAGE: f32 = 26.0;
pub const T_SECTION: f32 = 17.0;
pub const T_CARD: f32 = 15.0;
pub const T_BODY: f32 = 14.0;
pub const T_MUTED: f32 = 13.0;

pub const ZERO: f32 = 0.0;
pub const ICON_CIRCLE: f32 = 44.0;
pub const SIDEBAR_W: f32 = 168.0;
pub const SIDEBAR_W_COLLAPSED: f32 = 68.0;
/// below this window width the sidebar folds to icons on its own
pub const NARROW: f32 = 640.0;
/// the first-run column
pub const COLUMN_W: f32 = 560.0;
/// the settings section list, and the width under which it becomes capsules on top
pub const SECTIONS_W: f32 = 150.0;
pub const SECTIONS_NARROW: f32 = 520.0;
pub const FIELD_W: f32 = 220.0;
/// the bento grid's row height and the last job's strip
pub const GRID_ROW: f32 = 124.0;
/// motion, in seconds
pub const MOTION: f32 = 0.14;
/// how long a notice stays
pub const NOTICE_SECS: f32 = 5.0;

// ---------------------------------------------------------------- fonts

const SEMI: &str = "semibold";
/// how far Segoe UI's glyphs move, as a part of the font size (negative = up)
const SEGOE_LIFT: f32 = -0.13;

/// Segoe UI from Windows' font folder, regular and semibold; the built-in font stays as the fallback.
pub fn install_fonts(ctx: &egui::Context) {
    static FILES: std::sync::OnceLock<(Option<Vec<u8>>, Option<Vec<u8>>)> = std::sync::OnceLock::new();
    let (regular, semi) = FILES.get_or_init(|| {
        let dir = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into())).join("Fonts");
        (std::fs::read(dir.join("segoeui.ttf")).ok(), std::fs::read(dir.join("seguisb.ttf")).ok())
    });
    let mut f = egui::FontDefinitions::default();
    // Segoe UI's tall ascent puts its letters low in a line box: this one shift centres them everywhere
    let tweak = egui::FontTweak { y_offset_factor: SEGOE_LIFT, ..Default::default() };
    if let Some(b) = regular {
        f.font_data.insert("segoe".into(), egui::FontData::from_owned(b.clone()).tweak(tweak.clone()).into());
        f.families.entry(FontFamily::Proportional).or_default().insert(0, "segoe".into());
    }
    let mut list = f.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    if let Some(b) = semi {
        f.font_data.insert("segoe-semi".into(), egui::FontData::from_owned(b.clone()).tweak(tweak).into());
        list.insert(0, "segoe-semi".into());
    }
    f.families.insert(FontFamily::Name(SEMI.into()), list);
    ctx.set_fonts(f);
}

fn semi_family(ctx: &egui::Context) -> FontFamily {
    let fam = FontFamily::Name(SEMI.into());
    if ctx.fonts(|f| f.definitions().families.contains_key(&fam)) { fam } else { FontFamily::Proportional }
}

pub fn semi(ui: &Ui, size: f32) -> FontId {
    FontId::new(size, semi_family(ui.ctx()))
}

pub fn regular(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn strong(ui: &Ui, t: impl Into<String>, size: f32) -> RichText {
    RichText::new(t).font(semi(ui, size)).color(TEXT())
}

pub fn heading(ui: &mut Ui, t: &str, size: f32) {
    let r = strong(ui, t, size);
    ui.add(egui::Label::new(r).wrap());
}

pub fn body(ui: &mut Ui, t: &str) {
    ui.add(egui::Label::new(RichText::new(t).size(T_BODY).color(TEXT())).wrap());
}

pub fn muted(ui: &mut Ui, t: &str) {
    ui.add(egui::Label::new(RichText::new(t).size(T_MUTED).color(MUTED())).wrap());
}

pub fn gap(ui: &mut Ui, s: f32) {
    ui.add_space(s);
}

// ---------------------------------------------------------------- surfaces

pub fn panel() -> egui::Frame {
    egui::Frame::new().fill(PANEL()).corner_radius(R_PANEL).inner_margin(egui::Margin::same(S4 as i8))
}

pub fn card_frame() -> egui::Frame {
    let shadow = egui::Shadow { offset: [0, 2], blur: 8, spread: 0, color: SHADOW() };
    egui::Frame::new().fill(RAISED()).corner_radius(R_CARD).inner_margin(egui::Margin::same(S4 as i8)).shadow(shadow)
}

/// A card as wide as its place.
pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui)
    }).inner
}

pub fn tile<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new().fill(TILE()).corner_radius(R_TILE).inner_margin(egui::Margin::same(S3 as i8)).show(ui, add).inner
}

/// The bar above a page: its name, and at the right what `right` adds (right to left).
pub fn heading_bar(ui: &mut Ui, title: &str, right: impl FnOnce(&mut Ui)) {
    panel().inner_margin(egui::Margin::symmetric(S6 as i8, S3 as i8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.set_height(BUTTON_H + S1);
            let t = strong(ui, title, T_PAGE);
            ui.label(t);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), right);
        });
    });
}

/// The big panel a page's content lives in, filling the rest of the window.
pub fn content<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    panel().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.set_height(ui.available_height());
        add(ui)
    }).inner
}

// ---------------------------------------------------------------- buttons and links

#[derive(Clone, Copy, PartialEq)]
pub enum Btn {
    Primary,
    Secondary,
    Quiet,
    /// a dangerous thing: rose words on a quiet pill
    Danger,
}

pub fn button(ui: &mut Ui, label: &str, kind: Btn, ic: Option<Icon>, enabled: bool, width: Option<f32>) -> Response {
    let font = semi(ui, T_BODY);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font.clone(), Color32::PLACEHOLDER);
    let icw = if ic.is_some() { 16.0 + S2 } else { 0.0 };
    let w = width.unwrap_or(galley.size().x + icw + 2.0 * S4).max(BUTTON_H);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, BUTTON_H), if enabled { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    let down = enabled && resp.is_pointer_button_down_on();
    let hov = enabled && resp.hovered();
    let (fill, fg) = match (kind, enabled) {
        (Btn::Quiet | Btn::Danger, false) => (Color32::TRANSPARENT, MUTED()),
        (_, false) => (PILL(), MUTED()),
        (Btn::Primary, _) => (if down || hov { PRIMARY_HOVER() } else { PRIMARY() }, ON_PRIMARY()),
        (Btn::Secondary, _) => (if down || hov { HOVER() } else { PILL() }, TEXT()),
        (Btn::Quiet, _) => (if down || hov { HOVER() } else { Color32::TRANSPARENT }, TEXT()),
        (Btn::Danger, _) => (if down || hov { ROSE_BG() } else { Color32::TRANSPARENT }, ERROR()),
    };
    let p = ui.painter();
    let round = rect.height() / 2.0;
    p.rect_filled(rect, round, fill);
    if resp.has_focus() {
        p.rect_stroke(rect.expand(2.0), round + 2.0, Stroke::new(2.0, ACCENT()), egui::StrokeKind::Outside);
    }
    let mut x = rect.center().x - (galley.size().x + icw) / 2.0;
    if let Some(i) = ic {
        icon(p, i, Pos2::new(x + 8.0, rect.center().y), 8.0, fg);
        x += icw;
    }
    p.galley(Pos2::new(x, rect.center().y - galley.size().y / 2.0), galley, fg);
    resp
}

/// A frameless link ("More details"): underlined on hover, hand cursor, Tab and Enter.
pub fn link(ui: &mut Ui, label: &str) -> Response {
    let galley = ui.painter().layout_no_wrap(label.to_string(), regular(T_MUTED), ACCENT());
    let (rect, resp) = ui.allocate_exact_size(galley.size() + Vec2::new(S1, S1), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    let pos = rect.center() - galley.size() / 2.0;
    let p = ui.painter();
    if resp.hovered() {
        p.hline(pos.x..=pos.x + galley.size().x, pos.y + galley.size().y, Stroke::new(1.0, ACCENT()));
    }
    if resp.has_focus() {
        p.rect_stroke(rect.expand(1.0), R_CTRL, Stroke::new(2.0, ACCENT()), egui::StrokeKind::Outside);
    }
    p.galley(pos, galley, ACCENT());
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn more_link(ui: &mut Ui, open: bool) -> bool {
    link(ui, if open { "Less details" } else { "More details" }).clicked()
}

// ---------------------------------------------------------------- pills, tabs, toggle

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tone {
    Lavender,
    Mint,
    Peach,
    Rose,
    Neutral,
}

impl Tone {
    pub fn colors(self) -> (Color32, Color32) {
        match self {
            Tone::Lavender => (LAV_BG(), LAV_FG()),
            Tone::Mint => (MINT_BG(), SUCCESS()),
            Tone::Peach => (PEACH_BG(), WARNING()),
            Tone::Rose => (ROSE_BG(), ERROR()),
            Tone::Neutral => (PILL(), MUTED()),
        }
    }
    /// The colour of a plain mark (a dot, a ring) of this tone.
    pub fn mark(self) -> Color32 {
        match self {
            Tone::Lavender => LAVENDER(),
            _ => self.colors().1,
        }
    }
}

pub fn pill(ui: &mut Ui, label: &str, tone: Tone) -> Response {
    let (bg, fg) = tone.colors();
    let font = semi(ui, T_MUTED);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, fg);
    let (rect, resp) = ui.allocate_exact_size(galley.size() + Vec2::new(2.0 * S3 - S1, S2), Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, label));
    ui.painter().rect_filled(rect, rect.height() / 2.0, bg);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, fg);
    resp
}

/// A capsule tab with an optional count.
pub fn capsule(ui: &mut Ui, label: &str, count: Option<usize>, chosen: bool) -> Response {
    capsule_padded(ui, label, count, chosen, S3, "  ")
}

/// A capsule with less air, for a row of many.
pub fn capsule_tight(ui: &mut Ui, label: &str, count: Option<usize>, chosen: bool) -> Response {
    capsule_padded(ui, label, count, chosen, S2, " ")
}

fn capsule_padded(ui: &mut Ui, label: &str, count: Option<usize>, chosen: bool, pad: f32, between: &str) -> Response {
    let text = match count {
        Some(n) => format!("{label}{between}{n}"),
        None => label.to_string(),
    };
    let fg = if chosen { ON_PRIMARY() } else { TEXT() };
    let galley = ui.painter().layout_no_wrap(text, regular(T_BODY), fg);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(galley.size().x + 2.0 * pad, BUTTON_H - S1), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, chosen, label));
    let p = ui.painter();
    let round = rect.height() / 2.0;
    p.rect_filled(rect, round, if chosen { PRIMARY() } else if resp.hovered() { HOVER() } else { RAISED() });
    if resp.has_focus() {
        p.rect_stroke(rect.expand(2.0), round + 2.0, Stroke::new(2.0, ACCENT()), egui::StrokeKind::Outside);
    }
    p.galley(rect.center() - galley.size() / 2.0, galley, fg);
    resp
}

/// The on/off switch: Space and Enter work, a screen reader hears a check box named `name`.
pub fn toggle(ui: &mut Ui, on: &mut bool, name: &str, enabled: bool) -> Response {
    let size = Vec2::new(40.0, 22.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let state = *on;
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::CheckBox, enabled, state, name));
    // the window sets the time: MOTION, or nothing with reduced motion
    let t = ui.ctx().animate_bool(resp.id, state);
    let p = ui.painter();
    let round = rect.height() / 2.0;
    let track = if !enabled { BORDER() } else if state { PRIMARY() } else { HOVER() };
    p.rect_filled(rect, round, track);
    if !state {
        p.rect_stroke(rect, round, Stroke::new(1.0, MUTED()), egui::StrokeKind::Inside);
    }
    let x = egui::lerp(rect.left() + round..=rect.right() - round, t);
    let knob = if !enabled { PANEL() } else if state { ON_PRIMARY() } else { MUTED() };
    p.circle_filled(Pos2::new(x, rect.center().y), round - 4.0, knob);
    if resp.has_focus() {
        p.rect_stroke(rect.expand(2.0), round + 2.0, Stroke::new(2.0, ACCENT()), egui::StrokeKind::Outside);
    }
    resp
}

// ---------------------------------------------------------------- rows

/// A settings row: name and one muted line at the left, one control at the right, a thin line under it.
/// Returns true when the name was clicked (a toggle's label flips it).
pub fn row(ui: &mut Ui, name: &str, line: &str, control_w: f32, control: impl FnOnce(&mut Ui)) -> bool {
    let mut clicked = false;
    ui.add_space(S2);
    // too narrow for a name beside its control: the control goes under it
    if ui.available_width() < control_w + SECTIONS_W {
        clicked = ui.add(egui::Label::new(strong(ui, name, T_BODY)).wrap().sense(Sense::click())).clicked();
        if !line.is_empty() {
            muted(ui, line);
        }
        ui.horizontal_wrapped(control);
        ui.add_space(S2);
        hline(ui);
        return clicked;
    }
    ui.horizontal(|ui| {
        let left = (ui.available_width() - control_w - S4).max(SIDEBAR_W_COLLAPSED);
        ui.vertical(|ui| {
            ui.set_width(left);
            // a name on its own stands level with its control
            if line.is_empty() {
                ui.add_space((BUTTON_H - T_BODY) / 2.0 - S1);
            }
            let r = strong(ui, name, T_BODY);
            clicked = ui.add(egui::Label::new(r).wrap().sense(Sense::click())).clicked();
            if !line.is_empty() {
                muted(ui, line);
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), control);
    });
    ui.add_space(S2);
    hline(ui);
    clicked
}

/// A row whose control is a toggle. True when it changed.
pub fn toggle_row(ui: &mut Ui, name: &str, line: &str, on: &mut bool) -> bool {
    let before = *on;
    let mut flipped = *on;
    let clicked = row(ui, name, line, 44.0, |ui| {
        toggle(ui, &mut flipped, name, true);
    });
    if clicked {
        flipped = !flipped;
    }
    *on = flipped;
    before != flipped
}

pub fn hline(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rect, ZERO, BORDER());
}

/// A dropdown with the shape of a pill.
pub fn dropdown<R>(ui: &mut Ui, id: &str, selected: &str, width: f32, add: impl FnOnce(&mut Ui) -> R) {
    ui.scope(|ui| {
        let v = &mut ui.style_mut().visuals.widgets;
        for w in [&mut v.inactive, &mut v.hovered, &mut v.active, &mut v.open] {
            w.corner_radius = egui::CornerRadius::same((BUTTON_H / 2.0) as u8);
            w.weak_bg_fill = PILL();
            w.bg_stroke = Stroke::NONE;
        }
        ui.spacing_mut().interact_size.y = BUTTON_H - S1;
        egui::ComboBox::from_id_salt(id).width(width).truncate().selected_text(selected).show_ui(ui, add);
    });
}

// ---------------------------------------------------------------- marks

fn arc(p: &egui::Painter, c: Pos2, r: f32, frac: f32, st: Stroke) {
    let n = (64.0 * frac).ceil().max(1.0) as usize;
    let pts = (0..=n)
        .map(|i| {
            let a = std::f32::consts::TAU * (frac * i as f32 / n as f32) - std::f32::consts::FRAC_PI_2;
            Pos2::new(c.x + r * a.cos(), c.y + r * a.sin())
        })
        .collect();
    p.add(egui::Shape::line(pts, st));
}

/// A ring filled to `frac`, with a short text in the middle.
pub fn ring(ui: &mut Ui, frac: f32, col: Color32, center: &str, side: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
    let thick = side / 10.0;
    let r = side / 2.0 - thick / 2.0;
    let font = semi(ui, (side / 4.2).max(T_MUTED - 2.0));
    let p = ui.painter();
    p.circle_stroke(rect.center(), r, Stroke::new(thick, BORDER()));
    if frac > 0.0 {
        arc(p, rect.center(), r, frac.min(1.0), Stroke::new(thick, col));
    }
    p.text(rect.center(), Align2::CENTER_CENTER, center, font, TEXT());
    resp
}

/// One dot per thing, at most `max`, then "+n".
pub fn dots(ui: &mut Ui, tones: &[Tone], max: usize) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(S1);
        for t in tones.iter().take(max) {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
            let col = if *t == Tone::Neutral { MUTED() } else { t.mark() };
            ui.painter().circle_filled(r.center(), 5.0, col);
        }
        if tones.len() > max {
            ui.label(RichText::new(format!("+{}", tones.len() - max)).size(T_MUTED).color(MUTED()));
        }
    });
}

pub fn progress(ui: &mut Ui, frac: f32, col: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), S2), Sense::hover());
    ui.painter().rect_filled(rect, S1, BORDER());
    if frac > 0.0 {
        let mut f = rect;
        f.set_width((rect.width() * frac.min(1.0)).max(S2));
        ui.painter().rect_filled(f, S1, col);
    }
}

/// The round badge with an icon (sidebar, setup rows, step numbers).
pub fn circle_icon(p: &egui::Painter, c: Pos2, side: f32, fill: Color32, fg: Color32, ic: Icon) {
    p.circle_filled(c, side / 2.0, fill);
    icon(p, ic, c, side / 4.4, fg);
}

pub fn star(p: &egui::Painter, c: Pos2, r: f32, col: Color32) {
    let pt = |i: usize| {
        let a = std::f32::consts::FRAC_PI_4 * i as f32 - std::f32::consts::FRAC_PI_2;
        let len = if i % 2 == 0 { r } else { r * 0.38 };
        Pos2::new(c.x + len * a.cos(), c.y + len * a.sin())
    };
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(c, col);
    for i in 0..8 {
        mesh.colored_vertex(pt(i), col);
    }
    for i in 0..8u32 {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % 8);
    }
    p.add(egui::Shape::mesh(mesh));
    // a mesh has hard edges: a thin anti-aliased outline of the same colour smooths them
    p.add(egui::Shape::closed_line((0..8).map(pt).collect(), Stroke::new(1.0, col)));
}

/// Brian's small star badge.
pub fn badge(ui: &mut Ui, side: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
    ui.painter().circle_filled(rect.center(), side / 2.0, LAVENDER());
    star(ui.painter(), rect.center(), side / 3.0, ON_LAVENDER());
}

// ---------------------------------------------------------------- search, empty state, notice

/// The full-width search pill: magnifier, clear button, Ctrl+F.
pub fn search(ui: &mut Ui, query: &mut String, hint: &str) {
    let id = ui.id().with("search");
    if ui.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::F)) {
        ui.memory_mut(|m| m.request_focus(id));
    }
    let focused = ui.memory(|m| m.has_focus(id));
    let stroke = Stroke::new(if focused { 2.0 } else { 1.0 }, if focused { ACCENT() } else { BORDER() });
    egui::Frame::new().fill(RAISED()).stroke(stroke).corner_radius(R_CARD).inner_margin(egui::Margin::symmetric(S3 as i8, S2 as i8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        // a row of a known height, so that everything in it is centred on one line
        ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), S6), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(S4 + S1), Sense::hover());
            let w = ui.available_width() - BUTTON_H;
            // as tall as the row, so the words are level with the magnifier
            let te = ui.add_sized([w, S6], egui::TextEdit::singleline(query).id(id).hint_text(hint).desired_width(w).vertical_align(egui::Align::Center).frame(egui::Frame::NONE));
            // the magnifier is drawn on the words' own centre line
            let c = Pos2::new(r.center().x, te.rect.center().y);
            let st = Stroke::new(1.6, MUTED());
            ui.painter().circle_stroke(c - Vec2::splat(1.5), 5.5, st);
            ui.painter().line_segment([c + Vec2::splat(2.5), c + Vec2::splat(7.0)], st);
            if !query.is_empty() {
                let (r, resp) = ui.allocate_exact_size(Vec2::splat(S4 + S1), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Clear search"));
                icon(ui.painter(), Icon::Cross, r.center(), 7.0, MUTED());
                if resp.clicked() {
                    query.clear();
                }
            }
        });
    });
}

pub fn empty_state(ui: &mut Ui, title: &str, line: &str) {
    ui.add_space(S6 * 2.0);
    ui.vertical_centered(|ui| {
        badge(ui, ICON_CIRCLE);
        ui.add_space(S3);
        heading(ui, title, T_SECTION);
        if !line.is_empty() {
            muted(ui, line);
        }
    });
}

/// The small card at the top right ("Saved"). `action` is an optional button. Returns (close, action pressed).
pub fn notice(ctx: &egui::Context, ok: bool, text: &str, action: Option<&str>) -> (bool, bool) {
    let (mut close, mut act) = (false, false);
    egui::Area::new(egui::Id::new("notice")).order(egui::Order::Foreground).anchor(Align2::RIGHT_TOP, Vec2::new(-S4, S4)).show(ctx, |ui| {
        card_frame().inner_margin(egui::Margin::symmetric(S3 as i8, S2 as i8)).show(ui, |ui| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(S6), Sense::hover());
                let (bg, fg, ic) = if ok { (MINT_BG(), SUCCESS(), Icon::Check) } else { (PEACH_BG(), WARNING(), Icon::Warn) };
                circle_icon(ui.painter(), r.center(), S6, bg, fg, ic);
                // a long line wraps rather than leaving a small window
                let room = (ui.ctx().content_rect().width() - SIDEBAR_W - FIELD_W / 2.0).max(FIELD_W);
                let galley = ui.painter().layout(text.to_string(), regular(T_BODY), TEXT(), room);
                ui.add(egui::Label::new(galley));
                if let Some(a) = action {
                    act = link(ui, a).clicked();
                }
                let (r, resp) = ui.allocate_exact_size(Vec2::splat(S6), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Close notice"));
                icon(ui.painter(), Icon::Cross, r.center(), 6.0, MUTED());
                close = resp.clicked();
            });
        });
    });
    (close, act)
}

// ---------------------------------------------------------------- the bento grid

/// Columns for a width: 4, then 2, then 1.
pub fn columns(width: f32) -> usize {
    if width >= 560.0 { 4 } else if width >= 340.0 { 2 } else { 1 }
}

/// Places tiles that declare (columns, rows) into the first free place. Returns (column, row, columns, rows) each.
pub fn bento(spans: &[(usize, usize)], cols: usize) -> Vec<(usize, usize, usize, usize)> {
    let mut used: Vec<Vec<bool>> = Vec::new();
    let mut out = Vec::new();
    for &(cs, rs) in spans {
        let cs = cs.clamp(1, cols);
        let rs = rs.max(1);
        let mut row = 0;
        'place: loop {
            while used.len() < row + rs {
                used.push(vec![false; cols]);
            }
            for col in 0..=cols - cs {
                if (row..row + rs).all(|r| (col..col + cs).all(|c| !used[r][c])) {
                    for r in row..row + rs {
                        for c in col..col + cs {
                            used[r][c] = true;
                        }
                    }
                    out.push((col, row, cs, rs));
                    break 'place;
                }
            }
            row += 1;
        }
    }
    out
}

/// The rectangle of a placed tile.
pub fn bento_rect(origin: Pos2, width: f32, cols: usize, row_h: f32, p: (usize, usize, usize, usize)) -> Rect {
    let cw = (width - GAP * (cols as f32 - 1.0)) / cols as f32;
    let min = origin + Vec2::new(p.0 as f32 * (cw + GAP), p.1 as f32 * (row_h + GAP));
    Rect::from_min_size(min, Vec2::new(p.2 as f32 * cw + (p.2 as f32 - 1.0) * GAP, p.3 as f32 * row_h + (p.3 as f32 - 1.0) * GAP))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_files_hold_no_colour_or_size_literals() {
        for (name, src) in [
            ("nav.rs", include_str!("nav.rs")),
            ("home.rs", include_str!("home.rs")),
            ("activity.rs", include_str!("activity.rs")),
            ("setup_page.rs", include_str!("setup_page.rs")),
            ("guide.rs", include_str!("guide.rs")),
            ("first_run.rs", include_str!("first_run.rs")),
            ("settings_rows.rs", include_str!("settings_rows.rs")),
        ] {
            let code = src.split("#[cfg(test)]").next().unwrap();
            for (n, line) in code.lines().enumerate() {
                // halves and doubles of a named size are arithmetic, not sizes
                let mut line = line.split("//").next().unwrap().to_string();
                for f in [" / 2.0", " * 2.0", " / 4.0", "3.0 * ", " * 3.0", " - 1.0", " + 1.0", " * 5.0;", "clamp(0.0, 1.0)"] {
                    line = line.replace(f, "");
                }
                assert!(!line.contains("Color32::from") && !line.contains("Color32::WHITE") && !line.contains("Color32::BLACK"), "{name}:{}: a colour literal: {line}", n + 1);
                // a size is a float: a digit, a point, a digit
                let b: Vec<char> = line.chars().collect();
                let float = (1..b.len().saturating_sub(1)).any(|i| b[i] == '.' && b[i - 1].is_ascii_digit() && b[i + 1].is_ascii_digit());
                assert!(!float, "{name}:{}: a size literal: {line}", n + 1);
            }
        }
    }

    #[test]
    fn the_grid_places_spans_without_overlap_and_folds_to_fewer_columns() {
        let spans = [(2, 2), (2, 1), (1, 1), (1, 1), (1, 1), (1, 1), (2, 1), (4, 1)];
        assert_eq!(bento(&spans, 4), vec![(0, 0, 2, 2), (2, 0, 2, 1), (2, 1, 1, 1), (3, 1, 1, 1), (0, 2, 1, 1), (1, 2, 1, 1), (2, 2, 2, 1), (0, 3, 4, 1)]);
        for cols in [2usize, 1] {
            let placed = bento(&spans, cols);
            let mut cells = std::collections::HashSet::new();
            for (c, r, cs, rs) in placed {
                assert!(c + cs <= cols);
                for y in r..r + rs {
                    for x in c..c + cs {
                        assert!(cells.insert((x, y)), "overlap at {x},{y}");
                    }
                }
            }
        }
        assert_eq!((columns(720.0), columns(400.0), columns(300.0)), (4, 2, 1));
    }

    #[test]
    fn a_toggle_flips_by_click_and_keys_and_says_its_state() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut on = false;
        let mut frame = |events: Vec<egui::Event>, on: &mut bool, focus: bool| {
            let mut out = ctx.run_ui(egui::RawInput { events, ..Default::default() }, |ui| {
                let r = toggle(ui, on, "Speak", true);
                if focus {
                    r.request_focus();
                }
            });
            out.textures_delta.clear();
            out.platform_output.accesskit_update.map(|t| t.nodes.into_iter().find(|(_, n)| n.label() == Some("Speak")).map(|(_, n)| (n.role(), n.toggled())))
        };
        frame(vec![], &mut on, true);
        for key in [egui::Key::Space, egui::Key::Enter] {
            let was = on;
            frame(vec![egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }], &mut on, false);
            assert_ne!(on, was, "{key:?}");
        }
        let said = frame(vec![], &mut on, false).flatten().unwrap();
        assert_eq!(said.0, egui::accesskit::Role::CheckBox);
        assert_eq!(said.1, Some(if on { egui::accesskit::Toggled::True } else { egui::accesskit::Toggled::False }));
    }
}
