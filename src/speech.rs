//! The speech box: a small layered window beside the bubble that shows what Brian says, the words it heard,
//! errors, a short "Listening..." while the talk key is held, and permission questions with Allow / Deny.
//!
//! Sizing rule (the lesson from the call-bar crash): the box size is computed from the measured text only,
//! in logical pixels, with hard limits. It never reads the window's current size. All of that is pure
//! (`layout_text`, `layout_perm`, `place`) and unit-tested, including a 2,000-frame feedback simulation.
//! The window itself is drawn with tiny-skia into a per-pixel-alpha layered window, like the bubble, never
//! takes focus, is excluded from screen capture and is hidden for the instant of Brian's own clicks.

use crate::overlay::{load_font, paint, rounded_rect};
/// The box is always light, whatever the app's or Windows' theme: the app's light palette, fixed.
mod pal {
    use egui::Color32;
    const fn c(r: u8, g: u8, b: u8) -> Color32 {
        Color32::from_rgb(r, g, b)
    }
    pub const RAISED: Color32 = c(0xFF, 0xFF, 0xFF);
    pub const PANEL: Color32 = c(0xFF, 0xFF, 0xFF);
    pub const HOVER: Color32 = c(0xEA, 0xE7, 0xDF);
    pub const BORDER: Color32 = c(0xD6, 0xD3, 0xCC);
    pub const TEXT: Color32 = c(0x22, 0x21, 0x1F);
    pub const MUTED: Color32 = c(0x5C, 0x59, 0x53);
    pub const ACCENT: Color32 = c(0x3F, 0x6F, 0xB5);
    pub const ACCENT_HOVER: Color32 = c(0x2D, 0x52, 0x88);
    pub const ON_ACCENT: Color32 = c(0xFF, 0xFF, 0xFF);
    pub const WARNING: Color32 = c(0x94, 0x59, 0x0B);
    pub const ERROR: Color32 = c(0xB3, 0x41, 0x2F);
}
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicPtr, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use tiny_skia::{FillRule, Pixmap, PixmapPaint, PathBuilder, Stroke, Transform};
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, GetMonitorInfoW, MonitorFromPoint, ReleaseDC, SelectObject, AC_SRC_ALPHA,
    AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForSystem, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::*;

// ---------------------------------------------------------------- content

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoxKind {
    Say,
    Error,
    Listening,
    Heard,
    Progress,
    /// a question the job waits on: every choice stays readable
    Question,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PermContent {
    pub id: u64,
    pub desc: String,
    pub remember: Option<String>,
    /// "Hold F9 and say allow or deny", or the "I didn't catch that" retry line.
    pub hint: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    Text { kind: BoxKind, text: String },
    Perm(PermContent),
    /// "Screenshot saved", with a small preview and two buttons
    Saved(crate::snapshot::Saved),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SpeechEvent {
    Allow(u64),
    Deny(u64),
    /// the buttons of the screenshot card
    OpenSaved,
    ShowSaved,
    Close,
}

/// How long ordinary text stays after the speech ended: about 60 ms per character, 4 s minimum, 12 s maximum.
pub fn linger_ms(chars: usize) -> u64 {
    (chars as u64 * 60).clamp(4000, 12000)
}

/// Countdown for ordinary text. It does not run while Brian is still speaking it or while the mouse is over it.
#[derive(Clone, Debug)]
pub struct Life {
    remaining_ms: f64,
    awaiting_speech_ms: f64,
}

impl Life {
    pub fn new(chars: usize, will_speak: bool) -> Life {
        Life { remaining_ms: linger_ms(chars) as f64, awaiting_speech_ms: if will_speak { 3000.0 } else { 0.0 } }
    }
    /// Advance by `dt_ms`; false once the text should go. `speaking` is whether Brian's voice is playing now.
    pub fn tick(&mut self, dt_ms: f64, speaking: bool, hovered: bool) -> bool {
        if speaking {
            self.awaiting_speech_ms = 0.0; // it started; wait for it to end
            return true;
        }
        if self.awaiting_speech_ms > 0.0 {
            self.awaiting_speech_ms -= dt_ms; // the voice is still being prepared
            return true;
        }
        if hovered {
            return true;
        }
        self.remaining_ms -= dt_ms;
        self.remaining_ms > 0.0
    }
}

// ---------------------------------------------------------------- measuring and layout (pure)

pub trait Measure {
    fn width(&self, s: &str, size: f32) -> f32;
}

impl Measure for ab_glyph::FontVec {
    fn width(&self, s: &str, size: f32) -> f32 {
        use ab_glyph::{Font, PxScale, ScaleFont};
        let sf = self.as_scaled(PxScale::from(size));
        s.chars().map(|c| sf.h_advance(self.glyph_id(c))).sum()
    }
}

pub const MAX_W: f32 = 340.0;
pub const MIN_W: f32 = 120.0;
pub const PAD: f32 = 12.0;
pub const GUTTER: f32 = 16.0; // room for the close button
pub const TEXT_SIZE: f32 = 14.0;
pub const SMALL_SIZE: f32 = 12.5;
pub const LINE_H: f32 = 19.0;
pub const SMALL_LINE_H: f32 = 17.0;
pub const MAX_LINES: usize = 5;
pub const POINTER: f32 = 9.0;
pub const BTN_H: f32 = 32.0;
pub const MIN_H: f32 = 38.0;
pub const MAX_H_FLOOR: f32 = 140.0;
pub const RADIUS: f32 = 12.0;

pub type R4 = (f32, f32, f32, f32); // x, y, w, h (logical, relative to the box rectangle)

#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub size: f32,
    pub color: [u8; 3],
}

#[derive(Clone, Debug, PartialEq)]
pub struct BoxLayout {
    pub w: f32,
    pub h: f32,
    pub runs: Vec<Run>,
    pub close: R4,
    pub allow: Option<(R4, String)>,
    pub deny: Option<R4>,
    pub perm: bool,
    pub deny_label: &'static str,
    /// a small picture and where it goes
    pub preview: Option<(R4, std::sync::Arc<crate::snapshot::Preview>)>,
    /// The permission text did not fit even at the largest allowed height and had to be ellipsized.
    pub cut: bool,
}

fn rgb(c: egui::Color32) -> [u8; 3] {
    [c.r(), c.g(), c.b()]
}

/// Word-wrap `text` to `max_w`; explicit newlines break; a word wider than the line is split.
pub fn wrap(m: &dyn Measure, text: &str, size: f32, max_w: f32) -> Vec<String> {
    let mut out = Vec::new();
    for para in text.split('\n') {
        let mut line = String::new();
        for word in para.split_whitespace() {
            let cand = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if m.width(&cand, size) <= max_w {
                line = cand;
                continue;
            }
            if !line.is_empty() {
                out.push(std::mem::take(&mut line));
            }
            let mut rest = word.to_string();
            while m.width(&rest, size) > max_w {
                let mut cut = String::new();
                for ch in rest.chars() {
                    let mut t = cut.clone();
                    t.push(ch);
                    if m.width(&t, size) > max_w && !cut.is_empty() {
                        break;
                    }
                    cut = t;
                }
                let n = cut.chars().count().max(1);
                out.push(cut);
                rest = rest.chars().skip(n).collect();
                if rest.is_empty() {
                    break;
                }
            }
            line = rest;
        }
        out.push(line);
    }
    while out.len() > 1 && out.last().is_some_and(|l| l.is_empty()) {
        out.pop();
    }
    out
}

/// Fit `line` plus an ellipsis into `max_w`.
pub fn ellipsize(m: &dyn Measure, line: &str, size: f32, max_w: f32) -> String {
    let mut t: String = line.trim_end().to_string();
    while !t.is_empty() && m.width(&format!("{t}\u{2026}"), size) > max_w {
        t.pop();
    }
    format!("{}\u{2026}", t.trim_end())
}

fn kind_color(k: BoxKind) -> [u8; 3] {
    match k {
        BoxKind::Say | BoxKind::Heard | BoxKind::Question => rgb(pal::TEXT),
        BoxKind::Error => rgb(pal::ERROR),
        BoxKind::Listening => rgb(pal::ACCENT),
        BoxKind::Progress => rgb(pal::MUTED),
    }
}

fn text_area_w() -> f32 {
    MAX_W - 2.0 * PAD - GUTTER
}

/// Layout for ordinary text: at most `MAX_LINES` lines, then an ellipsis. Depends only on the text.
pub fn layout_text(m: &dyn Measure, kind: BoxKind, text: &str) -> BoxLayout {
    let shown = if kind == BoxKind::Heard { format!("\u{201C}{}\u{201D}", text.trim()) } else { text.trim().to_string() };
    let shown = if shown.is_empty() { "\u{2026}".to_string() } else { shown };
    let mut lines = wrap(m, &shown, TEXT_SIZE, text_area_w());
    if lines.len() > MAX_LINES {
        lines.truncate(MAX_LINES);
        let last = lines.pop().unwrap_or_default();
        lines.push(ellipsize(m, &format!("{last} \u{2026}"), TEXT_SIZE, text_area_w()));
    }
    let widest = lines.iter().map(|l| m.width(l, TEXT_SIZE)).fold(0.0f32, f32::max);
    let w = (widest + 2.0 * PAD + GUTTER).clamp(MIN_W, MAX_W);
    let h = (lines.len() as f32 * LINE_H + 2.0 * PAD - (LINE_H - TEXT_SIZE)).max(MIN_H);
    let col = kind_color(kind);
    let runs = lines
        .into_iter()
        .enumerate()
        .map(|(i, l)| Run { text: l, x: PAD, y: PAD - 2.0 + i as f32 * LINE_H, size: TEXT_SIZE, color: col })
        .collect();
    BoxLayout { w, h, runs, close: (w - 22.0, 6.0, 16.0, 16.0), allow: None, deny: None, perm: false, deny_label: "Deny", preview: None, cut: false }
}

/// A question and, after a blank line, its choices and how to answer. It grows up to `max_h`; when that is not
/// enough the question is shortened, never the choices.
pub fn layout_question(m: &dyn Measure, text: &str, max_h: f32) -> BoxLayout {
    let area = text_area_w();
    let (head, tail) = text.trim().rsplit_once("\n\n").unwrap_or((text.trim(), ""));
    let mut lines = wrap(m, head, TEXT_SIZE, area);
    let tail = if tail.is_empty() { Vec::new() } else { wrap(m, tail, TEXT_SIZE, area) };
    let fit = ((max_h.max(MAX_H_FLOOR) - 2.0 * PAD) / LINE_H).floor().max(2.0) as usize;
    let room = fit.saturating_sub(tail.len()).max(1);
    let cut = lines.len() > room;
    if cut {
        lines.truncate(room);
        let last = lines.pop().unwrap_or_default();
        lines.push(ellipsize(m, &format!("{last} \u{2026}"), TEXT_SIZE, area));
    }
    lines.extend(tail);
    let h = (lines.len() as f32 * LINE_H + 2.0 * PAD - (LINE_H - TEXT_SIZE)).max(MIN_H);
    let col = kind_color(BoxKind::Question);
    let runs = lines.into_iter().enumerate().map(|(i, l)| Run { text: l, x: PAD, y: PAD - 2.0 + i as f32 * LINE_H, size: TEXT_SIZE, color: col }).collect();
    BoxLayout { w: MAX_W, h, runs, close: (MAX_W - 22.0, 6.0, 16.0, 16.0), allow: None, deny: None, perm: false, deny_label: "Deny", preview: None, cut }
}

/// Layout for a permission card. It grows to hold the whole question (recipient, amount, site) up to
/// `max_h`; only then are the explanatory lines dropped, and last of all the question itself is ellipsized.
pub fn layout_perm(m: &dyn Measure, p: &PermContent, max_h: f32) -> BoxLayout {
    let max_h = max_h.max(MAX_H_FLOOR);
    let area = MAX_W - 2.0 * PAD;
    let desc_all = wrap(m, p.desc.trim(), TEXT_SIZE, area);
    let rem_text = p.remember.as_ref().map(|r| format!("Allow only does it once. To stop asking to {r}, use \"Always allow\" in the Brian window."));
    let rem_all = rem_text.as_ref().map(|t| wrap(m, t, SMALL_SIZE, area)).unwrap_or_default();
    let hint_all = if p.hint.is_empty() { Vec::new() } else { wrap(m, &p.hint, SMALL_SIZE, area) };
    let title_h = LINE_H + 4.0;
    let fixed = 2.0 * PAD + title_h + 8.0 + BTN_H;
    let height = |d: usize, r: usize, hn: usize| fixed + d as f32 * LINE_H + if r > 0 { 4.0 + r as f32 * SMALL_LINE_H } else { 0.0 } + if hn > 0 { 4.0 + hn as f32 * SMALL_LINE_H } else { 0.0 };
    let (mut d, mut r, mut hn) = (desc_all.len(), rem_all.len(), hint_all.len());
    let mut cut = false;
    if height(d, r, hn) > max_h {
        hn = 0;
    }
    if height(d, r, hn) > max_h {
        r = 0;
    }
    if height(d, r, hn) > max_h {
        let room = ((max_h - fixed) / LINE_H).floor().max(1.0) as usize;
        d = room.min(d);
        cut = d < desc_all.len();
    }
    let mut desc: Vec<String> = desc_all.iter().take(d).cloned().collect();
    if cut {
        if let Some(l) = desc.pop() {
            desc.push(ellipsize(m, &format!("{l} \u{2026}"), TEXT_SIZE, area));
        }
    }
    let mut runs = Vec::new();
    let mut y = PAD - 1.0;
    runs.push(Run { text: "Brian needs your OK".into(), x: PAD, y, size: TEXT_SIZE, color: rgb(pal::WARNING) });
    y += title_h;
    for l in desc {
        runs.push(Run { text: l, x: PAD, y, size: TEXT_SIZE, color: rgb(pal::TEXT) });
        y += LINE_H;
    }
    if r > 0 {
        y += 4.0;
        for l in rem_all.iter().take(r) {
            runs.push(Run { text: l.clone(), x: PAD, y, size: SMALL_SIZE, color: rgb(pal::WARNING) });
            y += SMALL_LINE_H;
        }
    }
    if hn > 0 {
        y += 4.0;
        for l in hint_all.iter().take(hn) {
            runs.push(Run { text: l.clone(), x: PAD, y, size: SMALL_SIZE, color: rgb(pal::MUTED) });
            y += SMALL_LINE_H;
        }
    }
    y += 8.0;
    let bw = (area - 8.0) / 2.0;
    let label = "Allow once";
    let h = y + BTN_H + PAD;
    BoxLayout {
        w: MAX_W,
        h: h.min(max_h.max(MAX_H_FLOOR)),
        runs,
        close: (MAX_W - 22.0, 6.0, 16.0, 16.0),
        allow: Some(((PAD, y, bw, BTN_H), label.to_string())),
        deny: Some((PAD + bw + 8.0, y, bw, BTN_H)),
        perm: true,
        deny_label: "Deny",
        preview: None,
        cut,
    }
}

/// The screenshot card: title, preview, file name, "Open" and "Show in folder".
pub fn layout_saved(m: &dyn Measure, s: &crate::snapshot::Saved) -> BoxLayout {
    let area = MAX_W - 2.0 * PAD;
    let (pw, ph) = (s.preview.w as f32, s.preview.h as f32);
    let mut runs = vec![Run { text: "Screenshot saved".into(), x: PAD, y: PAD - 1.0, size: TEXT_SIZE, color: rgb(pal::TEXT) }];
    let top = PAD + LINE_H + 4.0;
    let mut y = top + ph + 6.0;
    let name = if m.width(&s.name, SMALL_SIZE) > area { ellipsize(m, &s.name, SMALL_SIZE, area) } else { s.name.clone() };
    runs.push(Run { text: name, x: PAD, y, size: SMALL_SIZE, color: rgb(pal::MUTED) });
    y += SMALL_LINE_H + 8.0;
    let bw = (area - 8.0) / 2.0;
    BoxLayout {
        w: MAX_W,
        h: y + BTN_H + PAD,
        runs,
        close: (MAX_W - 22.0, 6.0, 16.0, 16.0),
        allow: Some(((PAD, y, bw, BTN_H), "Open".to_string())),
        deny: Some((PAD + bw + 8.0, y, bw, BTN_H)),
        deny_label: "Show in folder",
        preview: Some(((PAD, top, pw, ph), s.preview.clone())),
        perm: false,
        cut: false,
    }
}

pub fn layout(m: &dyn Measure, c: &Content, max_h: f32) -> BoxLayout {
    match c {
        Content::Text { kind: BoxKind::Question, text } => layout_question(m, text, max_h),
        Content::Text { kind, text } => layout_text(m, *kind, text),
        Content::Perm(p) => layout_perm(m, p, max_h),
        Content::Saved(s) => layout_saved(m, s),
    }
}

// ---------------------------------------------------------------- placement (pure)

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rc {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// The box is to the right of the bubble; its pointer is on its left edge.
    Right,
    /// The box is to the left of the bubble; its pointer is on its right edge.
    Left,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub x: i32,
    pub y: i32,
    pub side: Side,
    /// Where the pointer tip sits, in window pixels from the window's top.
    pub tip_y: i32,
}

/// Put a window of `win` px (pointer included) beside the bubble, on the side with the most room, flipping
/// when it would not fit, and always fully inside `work` (the work area of the bubble's monitor).
/// `bubble` is (centre x, centre y, half size) in screen px.
pub fn place(bubble: (i32, i32, i32), work: Rc, win: (i32, i32), gap: i32) -> Placed {
    let (cx, cy, half) = bubble;
    let (ww, wh) = (win.0.min(work.right - work.left).max(1), win.1.min(work.bottom - work.top).max(1));
    let room_r = work.right - (cx + half) - gap;
    let room_l = (cx - half) - gap - work.left;
    let mut side = if room_r >= room_l { Side::Right } else { Side::Left };
    let fits = |s: Side| (if s == Side::Right { room_r } else { room_l }) >= ww;
    if !fits(side) {
        let other = if side == Side::Right { Side::Left } else { Side::Right };
        if fits(other) {
            side = other;
        }
    }
    let x = match side {
        Side::Right => cx + half + gap,
        Side::Left => cx - half - gap - ww,
    };
    let x = x.clamp(work.left, (work.right - ww).max(work.left));
    let y = (cy - wh / 2).clamp(work.top, (work.bottom - wh).max(work.top));
    let tip_y = (cy - y).clamp(14, (wh - 14).max(14));
    Placed { x, y, side, tip_y }
}

// ---------------------------------------------------------------- drawing (software; also used by the previews)

fn blend_glyph_run(pm: &mut Pixmap, font: &ab_glyph::FontVec, text: &str, x: f32, y: f32, size: f32, col: [u8; 3], alpha: f32) {
    use ab_glyph::{Font, PxScale, ScaleFont};
    let scale = PxScale::from(size);
    let sf = font.as_scaled(scale);
    let mut cx = x;
    let base = y + sf.ascent();
    let (wpx, hpx) = (pm.width() as i32, pm.height() as i32);
    let data = pm.data_mut();
    for ch in text.chars() {
        let id = font.glyph_id(ch);
        let g = id.with_scale_and_position(scale, ab_glyph::point(cx, base));
        cx += sf.h_advance(id);
        if let Some(o) = font.outline_glyph(g) {
            let b = o.px_bounds();
            o.draw(|gx, gy, cov| {
                let (px, py) = (b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32);
                if px < 0 || py < 0 || px >= wpx || py >= hpx {
                    return;
                }
                let a = (cov * alpha).clamp(0.0, 1.0);
                let i = ((py * wpx + px) * 4) as usize;
                let inv = 1.0 - a;
                data[i] = (col[0] as f32 * a + data[i] as f32 * inv) as u8;
                data[i + 1] = (col[1] as f32 * a + data[i + 1] as f32 * inv) as u8;
                data[i + 2] = (col[2] as f32 * a + data[i + 2] as f32 * inv) as u8;
                data[i + 3] = (255.0 * a + data[i + 3] as f32 * inv) as u8;
            });
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Close,
    Allow,
    Deny,
}

/// The screenshot card's buttons sit where "Allow" and "Deny" are.
fn saved_event(h: Hit) -> Option<SpeechEvent> {
    match h {
        Hit::Allow => Some(SpeechEvent::OpenSaved),
        Hit::Deny => Some(SpeechEvent::ShowSaved),
        Hit::Close => None,
    }
}

/// Pixel size of the window for a layout at scale `u` (box plus the pointer on one side).
pub fn window_px(l: &BoxLayout, u: f32) -> (i32, i32) {
    (((l.w + POINTER) * u).ceil() as i32, (l.h * u).ceil() as i32)
}

/// Draw the box (no animation transform) into a fresh pixmap of `window_px` size.
pub fn render_box(font: &ab_glyph::FontVec, l: &BoxLayout, u: f32, side: Side, tip_y: i32, hover: Option<Hit>) -> Pixmap {
    let (ww, wh) = window_px(l, u);
    let mut pm = Pixmap::new(ww.max(1) as u32, wh.max(1) as u32).unwrap();
    let x0 = if side == Side::Right { POINTER * u } else { 0.0 };
    let (bw, bh) = (l.w * u, l.h * u);
    let fill = if l.perm { pal::RAISED } else { pal::PANEL };
    let border = if l.perm { rgb(pal::WARNING) } else { rgb(pal::BORDER) };
    // soft shadow
    let mut sp = paint([0, 0, 0], 0.16);
    sp.anti_alias = true;
    pm.fill_path(&rounded_rect(x0, 2.0 * u, bw, bh - 2.0 * u, RADIUS * u), &sp, FillRule::Winding, Transform::identity(), None);
    pm.fill_path(&rounded_rect(x0, 0.0, bw, bh - 1.0, RADIUS * u), &paint(rgb(fill), 1.0), FillRule::Winding, Transform::identity(), None);
    // pointer toward the bubble
    let ty = (tip_y as f32).clamp(RADIUS * u + 6.0 * u, (bh - RADIUS * u - 6.0 * u).max(RADIUS * u + 6.0 * u));
    let mut pb = PathBuilder::new();
    if side == Side::Right {
        pb.move_to(x0 + 1.0, ty - 7.0 * u);
        pb.line_to(0.0, ty);
        pb.line_to(x0 + 1.0, ty + 7.0 * u);
    } else {
        pb.move_to(x0 + bw - 1.0, ty - 7.0 * u);
        pb.line_to(x0 + bw + POINTER * u, ty);
        pb.line_to(x0 + bw - 1.0, ty + 7.0 * u);
    }
    let pointer_edges = pb.clone().finish();
    pb.close();
    let stroke = Stroke { width: if l.perm { 1.5 * u } else { u }, ..Default::default() };
    if let Some(p) = pb.finish() {
        pm.fill_path(&p, &paint(rgb(fill), 1.0), FillRule::Winding, Transform::identity(), None);
    }
    pm.stroke_path(&rounded_rect(x0 + 0.5, 0.5, bw - 1.0, bh - 2.0, RADIUS * u), &paint(border, 1.0), &stroke, Transform::identity(), None);
    // the pointer's two outer edges in the border colour, and the box edge hidden where the pointer joins
    if let Some(p) = pointer_edges {
        pm.stroke_path(&p, &paint(border, 1.0), &Stroke { width: stroke.width, line_join: tiny_skia::LineJoin::Round, ..Default::default() }, Transform::identity(), None);
        let ex = if side == Side::Right { x0 + 0.5 } else { x0 + bw - 0.5 };
        let mut sb = PathBuilder::new();
        sb.move_to(ex, ty - 5.5 * u);
        sb.line_to(ex, ty + 5.5 * u);
        if let Some(sp) = sb.finish() {
            pm.stroke_path(&sp, &paint(rgb(fill), 1.0), &Stroke { width: stroke.width + 1.5 * u, ..Default::default() }, Transform::identity(), None);
        }
    }
    for r in &l.runs {
        blend_glyph_run(&mut pm, font, &r.text, x0 + r.x * u, r.y * u, r.size * u, r.color, 1.0);
    }
    if let Some(((px, py, pw, ph), img)) = &l.preview {
        if let Some(mut small) = Pixmap::new(img.w.max(1), img.h.max(1)) {
            // the preview is opaque, so RGBA is already premultiplied
            for (d, s) in small.data_mut().chunks_exact_mut(4).zip(img.rgba.chunks_exact(4)) {
                d.copy_from_slice(&[s[0], s[1], s[2], 255]);
            }
            let tf = Transform::from_translate(x0 + px * u, py * u).pre_concat(Transform::from_scale(pw * u / img.w.max(1) as f32, ph * u / img.h.max(1) as f32));
            pm.draw_pixmap(0, 0, small.as_ref(), &PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() }, tf, None);
            pm.stroke_path(&rounded_rect(x0 + px * u, py * u, pw * u, ph * u, 2.0 * u), &paint(rgb(pal::BORDER), 1.0), &Stroke { width: u, ..Default::default() }, Transform::identity(), None);
        }
    }
    // close button: a small x
    {
        let (cx, cy, cw, ch) = l.close;
        let col = if hover == Some(Hit::Close) { rgb(pal::TEXT) } else { rgb(pal::MUTED) };
        if hover == Some(Hit::Close) {
            pm.fill_path(&rounded_rect(x0 + cx * u, cy * u, cw * u, ch * u, 5.0 * u), &paint(rgb(pal::HOVER), 1.0), FillRule::Winding, Transform::identity(), None);
        }
        let (mx, my, d) = (x0 + (cx + cw / 2.0) * u, (cy + ch / 2.0) * u, 3.6 * u);
        let mut pb = PathBuilder::new();
        pb.move_to(mx - d, my - d);
        pb.line_to(mx + d, my + d);
        pb.move_to(mx + d, my - d);
        pb.line_to(mx - d, my + d);
        if let Some(p) = pb.finish() {
            pm.stroke_path(&p, &paint(col, 1.0), &Stroke { width: 1.6 * u, line_cap: tiny_skia::LineCap::Round, ..Default::default() }, Transform::identity(), None);
        }
    }
    // buttons
    let button = |pm: &mut Pixmap, r: R4, label: &str, primary: bool, hot: bool| {
        let (bx, by, bwid, bht) = (x0 + r.0 * u, r.1 * u, r.2 * u, r.3 * u);
        let (bg, fg, bd) = if primary {
            (if hot { rgb(pal::ACCENT_HOVER) } else { rgb(pal::ACCENT) }, rgb(pal::ON_ACCENT), rgb(pal::ACCENT))
        } else {
            (if hot { rgb(pal::HOVER) } else { rgb(pal::RAISED) }, rgb(pal::TEXT), rgb(pal::BORDER))
        };
        pm.fill_path(&rounded_rect(bx, by, bwid, bht, 8.0 * u), &paint(bg, 1.0), FillRule::Winding, Transform::identity(), None);
        pm.stroke_path(&rounded_rect(bx + 0.5, by + 0.5, bwid - 1.0, bht - 1.0, 8.0 * u), &paint(bd, 1.0), &Stroke { width: u, ..Default::default() }, Transform::identity(), None);
        let tw = Measure::width(font, label, 14.0 * u);
        blend_glyph_run(pm, font, label, bx + (bwid - tw) / 2.0, by + (bht - 14.0 * u * 1.25) / 2.0 - 0.5 * u, 14.0 * u, fg, 1.0);
    };
    if let Some((r, label)) = &l.allow {
        button(&mut pm, *r, label, true, hover == Some(Hit::Allow));
    }
    if let Some(r) = l.deny {
        button(&mut pm, r, l.deny_label, false, hover == Some(Hit::Deny));
    }
    pm
}

fn hit_test(l: &BoxLayout, u: f32, side: Side, px: i32, py: i32) -> Option<Hit> {
    let x0 = if side == Side::Right { POINTER * u } else { 0.0 };
    let (lx, ly) = ((px as f32 - x0) / u, py as f32 / u);
    let inside = |r: R4, pad: f32| lx >= r.0 - pad && lx <= r.0 + r.2 + pad && ly >= r.1 - pad && ly <= r.1 + r.3 + pad;
    if inside(l.close, 3.0) {
        return Some(Hit::Close);
    }
    if l.allow.as_ref().is_some_and(|(r, _)| inside(*r, 0.0)) {
        return Some(Hit::Allow);
    }
    if l.deny.is_some_and(|r| inside(r, 0.0)) {
        return Some(Hit::Deny);
    }
    None
}

// ---------------------------------------------------------------- the window

struct Shared {
    content: Mutex<Option<Content>>,
    gen: AtomicU64,
    reduce: AtomicBool,
    hover: AtomicBool,
    events: Mutex<Vec<SpeechEvent>>,
    wake: Box<dyn Fn() + Send + Sync>,
    hwnd: AtomicIsize,
    rect: [AtomicI32; 4], // left, top, right, bottom of the shown window
    shown: AtomicBool,
    suppressed: AtomicBool,
    bits: AtomicPtr<u8>,
    size: [AtomicI32; 2],
    // the current layout, for hit testing from the window procedure
    live: Mutex<Option<(BoxLayout, f32, Side, Option<u64>)>>,
    hover_hit: Mutex<Option<Hit>>,
    dirty: AtomicBool,
}

static GLOBAL: OnceLock<Arc<Shared>> = OnceLock::new();

pub struct SpeechBox {
    sh: Arc<Shared>,
}

impl SpeechBox {
    pub fn start(wake: Box<dyn Fn() + Send + Sync>) -> SpeechBox {
        let sh = Arc::new(Shared {
            content: Mutex::new(None),
            gen: AtomicU64::new(1),
            reduce: AtomicBool::new(false),
            hover: AtomicBool::new(false),
            events: Mutex::new(Vec::new()),
            wake,
            hwnd: AtomicIsize::new(0),
            rect: [AtomicI32::new(0), AtomicI32::new(0), AtomicI32::new(0), AtomicI32::new(0)],
            shown: AtomicBool::new(false),
            suppressed: AtomicBool::new(false),
            bits: AtomicPtr::new(std::ptr::null_mut()),
            size: [AtomicI32::new(0), AtomicI32::new(0)],
            live: Mutex::new(None),
            hover_hit: Mutex::new(None),
            dirty: AtomicBool::new(false),
        });
        let _ = GLOBAL.set(sh.clone());
        let t = sh.clone();
        std::thread::Builder::new()
            .name("brian-speech".into())
            .spawn(move || {
                if let Err(e) = run(t) {
                    crate::runlog::line(&format!("speech box: {e}"));
                }
            })
            .ok();
        SpeechBox { sh }
    }

    /// Show this content (or None to shrink back into the bubble).
    pub fn set(&self, c: Option<Content>) {
        let mut g = self.sh.content.lock().unwrap();
        if *g != c {
            *g = c;
            self.sh.gen.fetch_add(1, Ordering::SeqCst);
        }
    }
    pub fn set_reduce_motion(&self, r: bool) {
        self.sh.reduce.store(r, Ordering::Relaxed);
    }
    /// The mouse is over the box (ordinary text then stays).
    pub fn hovered(&self) -> bool {
        self.sh.hover.load(Ordering::Relaxed)
    }
    pub fn poll(&self) -> Vec<SpeechEvent> {
        std::mem::take(&mut *self.sh.events.lock().unwrap())
    }
}

pub struct HideGuard(Arc<Shared>, HWND);

impl Drop for HideGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = SetWindowPos(self.1, None, 0, 0, 0, 0, SWP_SHOWWINDOW | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
        self.0.suppressed.store(false, Ordering::Relaxed);
    }
}

/// If a real click at (x, y) by Brian would land on the box, hide it until the guard is dropped.
pub fn hide_if_over(x: i32, y: i32) -> Option<HideGuard> {
    let sh = GLOBAL.get()?;
    if !sh.shown.load(Ordering::Relaxed) {
        return None;
    }
    let r: Vec<i32> = sh.rect.iter().map(|a| a.load(Ordering::Relaxed)).collect();
    if x < r[0] - 4 || x > r[2] + 4 || y < r[1] - 4 || y > r[3] + 4 {
        return None;
    }
    let hwnd = HWND(sh.hwnd.load(Ordering::Relaxed) as *mut _);
    sh.suppressed.store(true, Ordering::Relaxed);
    unsafe {
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_HIDEWINDOW | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
    std::thread::sleep(Duration::from_millis(15));
    Some(HideGuard(sh.clone(), hwnd))
}

/// Work area and DPI scale of the monitor that holds screen point (x, y).
pub fn monitor_of(x: i32, y: i32) -> (Rc, f32) {
    unsafe {
        let mon = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let work = if GetMonitorInfoW(mon, &mut mi).as_bool() {
            Rc { left: mi.rcWork.left, top: mi.rcWork.top, right: mi.rcWork.right, bottom: mi.rcWork.bottom }
        } else {
            Rc { left: 0, top: 0, right: 1920, bottom: 1080 }
        };
        let (mut dx, mut dy) = (0u32, 0u32);
        let u = if GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).is_ok() && dx > 0 { dx as f32 / 96.0 } else { GetDpiForSystem() as f32 / 96.0 };
        (work, u.clamp(1.0, 4.0))
    }
}

fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// Duration of the grow / shrink animation. Must stay under 220 ms.
pub const ANIM_SECS: f32 = 0.18;

fn run(sh: Arc<Shared>) -> anyhow::Result<()> {
    let font = load_font().ok_or_else(|| anyhow::anyhow!("no UI font found"))?;
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        let class = w!("BrianSpeech");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: hinst.into(),
            lpszClassName: class,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let hwnd = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, class, w!("Brian speech"), WS_POPUP, 0, 0, 10, 10, None, None, Some(hinst.into()), None)?;
        if !std::env::var("BRIAN_ALLOW_CAPTURE").is_ok_and(|v| v == "1") {
            let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        }
        sh.hwnd.store(hwnd.0 as isize, Ordering::Relaxed);
        let screen_dc = GetDC(None);
        let mem_dc = CreateCompatibleDC(Some(screen_dc));
        let mut bmp: Option<(HBITMAP, windows::Win32::Graphics::Gdi::HGDIOBJ, i32, i32)> = None;

        let mut last_geom: Option<(i32, i32, i32)> = None;
        let mut cur_gen = 0u64;
        let mut content: Option<Content> = None; // what is drawn (kept while shrinking away)
        let mut lay: Option<BoxLayout> = None;
        let mut lay_key = (0.0f32, 0.0f32);
        let mut s = 0.0f32; // 0 hidden .. 1 fully grown
        let mut shown = false;
        let mut last = std::time::Instant::now();
        let mut cached: Option<(Pixmap, Option<Hit>, Side, i32, f32)> = None;

        'outer: loop {
            let dt = last.elapsed().as_secs_f32().min(0.1);
            last = std::time::Instant::now();
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                if m.message == WM_QUIT {
                    break 'outer;
                }
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
            let red = sh.reduce.load(Ordering::Relaxed);
            let geom_now = crate::bubble::geometry();
            if geom_now.is_some() {
                last_geom = geom_now;
            }
            let geom = geom_now;
            let want = geom.is_some() && sh.content.lock().unwrap().is_some();
            let g = sh.gen.load(Ordering::SeqCst);
            if g != cur_gen {
                cur_gen = g;
                if let Some(c) = sh.content.lock().unwrap().clone() {
                    content = Some(c);
                    lay = None;
                }
            }
            // animate
            let target = if want { 1.0 } else { 0.0 };
            if red {
                s = target;
            } else {
                let step = dt / ANIM_SECS;
                s = if target > s { (s + step).min(1.0) } else { (s - step).max(0.0) };
            }
            if s <= 0.0 && !want {
                if shown {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                    shown = false;
                    sh.shown.store(false, Ordering::Relaxed);
                    sh.hover.store(false, Ordering::Relaxed);
                }
                if !want && sh.content.lock().unwrap().is_none() {
                    content = None;
                    lay = None;
                }
                std::thread::sleep(Duration::from_millis(30));
                continue;
            }
            let (Some(c), Some((cx, cy, half))) = (content.as_ref(), last_geom) else {
                std::thread::sleep(Duration::from_millis(20));
                continue;
            };
            let (work, u) = monitor_of(cx, cy);
            let max_h = 0.6 * (work.bottom - work.top) as f32 / u;
            if lay.is_none() || (lay_key.0 - u).abs() > 0.001 || (lay_key.1 - max_h).abs() > 1.0 {
                lay = Some(layout(&font, c, max_h));
                lay_key = (u, max_h);
                cached = None;
            }
            let l = lay.as_ref().unwrap();
            let (ww, wh) = window_px(l, u);
            let pl = place((cx, cy, half), work, (ww, wh), (6.0 * u) as i32);
            let hover_hit = *sh.hover_hit.lock().unwrap();
            if sh.dirty.swap(false, Ordering::Relaxed) {
                cached = None;
            }
            let stale = match &cached {
                Some((pm, h, side, ty, uu)) => pm.width() as i32 != ww || pm.height() as i32 != wh || *h != hover_hit || *side != pl.side || *ty != pl.tip_y || (*uu - u).abs() > 0.001,
                None => true,
            };
            if stale {
                cached = Some((render_box(&font, l, u, pl.side, pl.tip_y, hover_hit), hover_hit, pl.side, pl.tip_y, u));
            }
            *sh.live.lock().unwrap() = Some((l.clone(), u, pl.side, match c { Content::Perm(p) => Some(p.id), _ => None }));
            // (re)create the DIB when the window size changes
            if bmp.as_ref().map_or(true, |b| b.2 != ww || b.3 != wh) {
                if let Some((hb, old, _, _)) = bmp.take() {
                    SelectObject(mem_dc, old);
                    let _ = DeleteObject(hb.into());
                }
                let mut bi = BITMAPINFO::default();
                bi.bmiHeader = BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: ww, biHeight: -wh, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() };
                let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
                let hb: HBITMAP = CreateDIBSection(Some(mem_dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0)?;
                let old = SelectObject(mem_dc, hb.into());
                sh.bits.store(bits as *mut u8, Ordering::Relaxed);
                sh.size[0].store(ww, Ordering::Relaxed);
                sh.size[1].store(wh, Ordering::Relaxed);
                bmp = Some((hb, old, ww, wh));
            }
            // composite with the grow/shrink transform about the pointer tip
            let mut out = Pixmap::new(ww as u32, wh as u32).unwrap();
            let e = ease_out(s);
            let k = 0.35 + 0.65 * e;
            let ax = if pl.side == Side::Right { 0.0 } else { ww as f32 };
            let ay = pl.tip_y as f32;
            let tf = Transform::from_translate(ax, ay).pre_concat(Transform::from_scale(k, k)).pre_concat(Transform::from_translate(-ax, -ay));
            let pp = PixmapPaint { opacity: e, quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() };
            out.draw_pixmap(0, 0, cached.as_ref().unwrap().0.as_ref(), &pp, if red || s >= 1.0 { Transform::identity() } else { tf }, None);
            let bits = sh.bits.load(Ordering::Relaxed);
            let dst = std::slice::from_raw_parts_mut(bits, (ww * wh * 4) as usize);
            for (d, s4) in dst.chunks_exact_mut(4).zip(out.data().chunks_exact(4)) {
                d[0] = s4[2];
                d[1] = s4[1];
                d[2] = s4[0];
                d[3] = s4[3];
            }
            let dst_pt = POINT { x: pl.x, y: pl.y };
            let sz = SIZE { cx: ww, cy: wh };
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
            let _ = UpdateLayeredWindow(hwnd, Some(screen_dc), Some(&dst_pt), Some(&sz), Some(mem_dc), Some(&POINT { x: 0, y: 0 }), COLORREF(0), Some(&blend), ULW_ALPHA);
            sh.rect[0].store(pl.x, Ordering::Relaxed);
            sh.rect[1].store(pl.y, Ordering::Relaxed);
            sh.rect[2].store(pl.x + ww, Ordering::Relaxed);
            sh.rect[3].store(pl.y + wh, Ordering::Relaxed);
            if !shown {
                if !sh.suppressed.load(Ordering::Relaxed) {
                    let _ = ShowWindow(hwnd, SW_SHOWNA);
                }
                shown = true;
                sh.shown.store(true, Ordering::Relaxed);
            }
            std::thread::sleep(Duration::from_millis(14));
        }
        if let Some((hb, old, _, _)) = bmp.take() {
            SelectObject(mem_dc, old);
            let _ = DeleteObject(hb.into());
        }
        let _ = DeleteDC(mem_dc);
        ReleaseDC(None, screen_dc);
        let _ = DestroyWindow(hwnd);
    }
    Ok(())
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        let Some(sh) = GLOBAL.get() else { return DefWindowProcW(hwnd, msg, wp, lp) };
        let client = |lp: LPARAM| ((lp.0 & 0xFFFF) as i16 as i32, ((lp.0 >> 16) & 0xFFFF) as i16 as i32);
        let hit_at = |x: i32, y: i32| -> Option<Hit> {
            let live = sh.live.lock().unwrap();
            let (l, u, side, _) = live.as_ref()?;
            hit_test(l, *u, *side, x, y)
        };
        match msg {
            WM_MOUSEACTIVATE => return LRESULT(3), // MA_NOACTIVATE
            WM_NCHITTEST => {
                let (x, y) = ((lp.0 & 0xFFFF) as i16 as i32, ((lp.0 >> 16) & 0xFFFF) as i16 as i32);
                let mut r = RECT::default();
                let _ = GetWindowRect(hwnd, &mut r);
                let (lx, ly) = (x - r.left, y - r.top);
                let (ww, wh) = (sh.size[0].load(Ordering::Relaxed), sh.size[1].load(Ordering::Relaxed));
                let bits = sh.bits.load(Ordering::Relaxed);
                if bits.is_null() || lx < 0 || ly < 0 || lx >= ww || ly >= wh {
                    return LRESULT(-1);
                }
                let a = *bits.add(((ly * ww + lx) * 4 + 3) as usize);
                return if a >= 40 { LRESULT(1) } else { LRESULT(-1) };
            }
            WM_MOUSEMOVE => {
                if !sh.hover.swap(true, Ordering::Relaxed) {
                    let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                    let _ = TrackMouseEvent(&mut t);
                    (sh.wake)();
                }
                let (x, y) = client(lp);
                let h = hit_at(x, y);
                let mut cur = sh.hover_hit.lock().unwrap();
                if *cur != h {
                    *cur = h;
                }
                return LRESULT(0);
            }
            0x02A3 => {
                // WM_MOUSELEAVE
                sh.hover.store(false, Ordering::Relaxed);
                *sh.hover_hit.lock().unwrap() = None;
                (sh.wake)();
                return LRESULT(0);
            }
            WM_LBUTTONUP => {
                let (x, y) = client(lp);
                let id = sh.live.lock().unwrap().as_ref().and_then(|l| l.3);
                match hit_at(x, y) {
                    Some(h @ (Hit::Allow | Hit::Deny)) if matches!(*sh.content.lock().unwrap(), Some(Content::Saved(_))) => sh.events.lock().unwrap().extend(saved_event(h)),
                    Some(Hit::Close) => sh.events.lock().unwrap().push(SpeechEvent::Close),
                    Some(Hit::Allow) => {
                        if let Some(i) = id {
                            sh.events.lock().unwrap().push(SpeechEvent::Allow(i));
                        }
                    }
                    Some(Hit::Deny) => {
                        if let Some(i) = id {
                            sh.events.lock().unwrap().push(SpeechEvent::Deny(i));
                        }
                    }
                    None => return LRESULT(0),
                }
                (sh.wake)();
                return LRESULT(0);
            }
            _ => {}
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    #[test]
    #[ignore]
    fn render_light_box_pictures() {
        let font = load_font().expect("font");
        let long = "I looked through your downloads and found three invoices from last month. The newest one is from the electricity company and is due on Friday. I left the files where they are and did not change anything.";
        let perm = Content::Perm(PermContent { id: 1, desc: "Send this message?\nTo: Sam\nAre we still on for lunch tomorrow?".into(), remember: Some("send messages to Sam".into()), hint: "Hold F9 and say allow or deny".into() });
        let short = Content::Text { kind: BoxKind::Say, text: "Done. Notepad is open.".into() };
        let long = Content::Text { kind: BoxKind::Say, text: long.into() };
        for (name, c, hover) in [("short", short, None), ("long", long, None), ("permission", perm, Some(Hit::Deny))] {
            let l = layout(&font, &c, 600.0);
            let pm = render_box(&font, &l, 1.5, Side::Right, 40, hover);
            let (w, h) = (pm.width(), pm.height());
            // over a white window on the left and a dark one on the right
            let mut out = Pixmap::new(2 * w + 60, h + 40).unwrap();
            out.fill(tiny_skia::Color::from_rgba8(255, 255, 255, 255));
            out.fill_path(&rounded_rect(w as f32 + 30.0, 0.0, w as f32 + 30.0, h as f32 + 40.0, 0.0), &paint([20, 23, 28], 1.0), FillRule::Winding, Transform::identity(), None);
            for x in [15, w as i32 + 45] {
                out.draw_pixmap(x, 20, pm.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
            }
            out.save_png(format!(r"E:\Brian\bench\live44\box-{name}.png")).unwrap();
        }
    }

    use super::*;

    /// 7 px per character, so layouts are deterministic without a system font.
    struct Mono;
    impl Measure for Mono {
        fn width(&self, s: &str, size: f32) -> f32 {
            s.chars().count() as f32 * size * 0.5
        }
    }

    const LONG: &str = "Okay, I found three unread messages in your inbox. The first is from Sam about Friday's plan, the second is a receipt from the pharmacy, the third is a newsletter about gardening, and the fourth is a long note from your landlord about the new parking rules for the building. Which one should I open?";

    #[test]
    fn text_is_limited_to_five_lines_and_340_wide() {
        let l = layout_text(&Mono, BoxKind::Say, LONG);
        assert!(l.w <= MAX_W && l.w >= MIN_W);
        assert_eq!(l.runs.len(), MAX_LINES);
        assert!(l.runs.last().unwrap().text.ends_with('\u{2026}'), "{:?}", l.runs.last());
        let short = layout_text(&Mono, BoxKind::Say, "YouTube is open");
        assert_eq!(short.runs.len(), 1);
        assert!(short.w < MAX_W);
        for r in &l.runs {
            assert!(Mono.width(&r.text, r.size) <= text_area_w() + 0.5, "{}", r.text);
        }
        let empty = layout_text(&Mono, BoxKind::Say, "   ");
        assert!(empty.h >= MIN_H);
    }

    #[test]
    fn a_huge_unbroken_word_is_split_and_bounded() {
        let l = layout_text(&Mono, BoxKind::Error, &"x".repeat(5000));
        assert_eq!(l.runs.len(), MAX_LINES);
        assert!(l.w <= MAX_W && l.h < 200.0);
    }

    fn perm(desc: &str, remember: Option<&str>) -> PermContent {
        PermContent { id: 7, desc: desc.into(), remember: remember.map(|s| s.into()), hint: "Hold F9 and say allow or deny".into() }
    }

    #[test]
    fn permission_text_is_never_cut_when_it_fits() {
        let desc = "Send the email \"Friday plan\" to sam@example.com and priya.natarajan@example.org from Gmail, with the attachment budget-2026.xlsx, and charge $1,249.00 to the card on file.";
        let l = layout_perm(&Mono, &perm(desc, Some("send in Gmail")), 0.6 * 1080.0);
        assert!(!l.cut);
        let joined: String = l.runs.iter().map(|r| r.text.clone()).collect::<Vec<_>>().join(" ");
        for must in ["sam@example.com", "priya.natarajan@example.org", "$1,249.00", "budget-2026.xlsx", "Gmail"] {
            assert!(joined.contains(must), "{must} missing from {joined}");
        }
        assert!(l.h > 150.0, "the card grew: {}", l.h);
        assert!(l.allow.is_some() && l.deny.is_some());
        // buttons are always inside the card
        let (r, _) = l.allow.clone().unwrap();
        assert!(r.1 + r.3 <= l.h);
    }

    #[test]
    fn permission_card_is_capped_at_sixty_percent_and_keeps_buttons() {
        let desc = "Send this to everyone: ".to_string() + &"a very long recipient list entry, ".repeat(80);
        let max = 0.6 * 1080.0;
        let l = layout_perm(&Mono, &perm(&desc, Some("send in Gmail")), max);
        assert!(l.h <= max + 0.5, "{}", l.h);
        assert!(l.cut);
        let (r, _) = l.allow.clone().unwrap();
        assert!(r.1 + r.3 <= l.h + 0.5, "Allow stays visible");
        // on a tiny screen the floor applies
        let tiny = layout_perm(&Mono, &perm("Delete the file", None), 10.0);
        assert!(tiny.h >= 100.0 && tiny.h <= MAX_H_FLOOR + 0.5);
    }

    #[test]
    fn size_depends_on_text_only_and_converges_at_every_scale() {
        // Feed each decided window size back as "the current size" for 2,000 frames: the layout must not move.
        let scenarios: Vec<(&str, Content)> = vec![
            ("short", Content::Text { kind: BoxKind::Say, text: "YouTube is open".into() }),
            ("long", Content::Text { kind: BoxKind::Say, text: LONG.into() }),
            ("perm", Content::Perm(perm("Send the email to Sam from Gmail.", Some("send in Gmail")))),
        ];
        for u in [1.0f32, 1.25, 1.5, 2.0] {
            for (name, c) in &scenarios {
                let first = layout(&Mono, c, 648.0);
                let (w0, h0) = window_px(&first, u);
                let mut cur = (w0, h0);
                let mut peak = (0, 0);
                for f in 0..2000 {
                    // the previous window size is available to the "frame" but must not influence the result
                    let _prev_logical = (cur.0 as f32 / u, cur.1 as f32 / u);
                    let l = layout(&Mono, c, 648.0);
                    let now = window_px(&l, u);
                    if f > 3 {
                        assert_eq!(now, cur, "{name} @{u} drifted at frame {f}");
                    }
                    cur = now;
                    peak = (peak.0.max(now.0), peak.1.max(now.1));
                }
                assert_eq!(cur, (w0, h0));
                assert!(peak.0 as f32 <= (MAX_W + POINTER) * u + 1.0, "{name} @{u} width {}", peak.0);
                assert!(peak.1 as f32 <= 648.0 * u + 1.0, "{name} @{u} height {}", peak.1);
            }
        }
        // content changes and shrinks again
        let long = layout(&Mono, &scenarios[1].1, 648.0);
        let short = layout(&Mono, &scenarios[0].1, 648.0);
        assert!(short.h < long.h && short.w < long.w);
    }

    fn work() -> Rc {
        Rc { left: 0, top: 0, right: 1920, bottom: 1040 }
    }

    fn inside(p: &Placed, win: (i32, i32), w: Rc) -> bool {
        p.x >= w.left && p.y >= w.top && p.x + win.0 <= w.right && p.y + win.1 <= w.bottom
    }

    #[test]
    fn placement_picks_the_roomier_side_and_flips_at_edges() {
        let win = (349, 120);
        // bubble near the right edge: box goes left
        let p = place((1800, 500, 64), work(), win, 6);
        assert_eq!(p.side, Side::Left);
        assert!(inside(&p, win, work()));
        assert!(p.x + win.0 <= 1800 - 64);
        // bubble near the left edge: box goes right
        let p = place((100, 500, 64), work(), win, 6);
        assert_eq!(p.side, Side::Right);
        assert!(p.x >= 100 + 64);
        // top edge and bottom edge clamp vertically, pointer follows the bubble
        let p = place((960, 5, 64), work(), win, 6);
        assert_eq!(p.y, 0);
        assert!(p.tip_y >= 14 && p.tip_y < win.1);
        let p = place((960, 1035, 64), work(), win, 6);
        assert_eq!(p.y, 1040 - 120);
        assert!(p.tip_y <= win.1 - 14);
        // roomier side wins in the middle: slightly left of centre -> box on the right
        assert_eq!(place((900, 500, 64), work(), win, 6).side, Side::Right);
        assert_eq!(place((1000, 500, 64), work(), win, 6).side, Side::Left);
    }

    #[test]
    fn placement_on_a_monitor_with_negative_coordinates() {
        let left_mon = Rc { left: -1920, top: -200, right: 0, bottom: 880 };
        let win = (349, 300);
        for cx in [-1900, -1500, -960, -400, -20] {
            for cy in [-190, 100, 400, 870] {
                let p = place((cx, cy, 64), left_mon, win, 6);
                assert!(inside(&p, win, left_mon), "bubble ({cx},{cy}) -> {p:?}");
            }
        }
        let p = place((-100, 300, 64), left_mon, win, 6);
        assert_eq!(p.side, Side::Left);
        // a window larger than the work area is shrunk to fit, never placed outside
        let p = place((-960, 300, 64), left_mon, (5000, 5000), 6);
        assert!(p.x >= left_mon.left && p.y >= left_mon.top);
    }

    #[test]
    fn linger_and_life_timing() {
        assert_eq!(linger_ms(5), 4000);
        assert_eq!(linger_ms(100), 6000);
        assert_eq!(linger_ms(10_000), 12000);
        let mut l = Life::new(5, false);
        // counts down only when quiet
        assert!(l.tick(3900.0, false, false));
        assert!(l.tick(5000.0, true, false), "still speaking: stays");
        assert!(l.tick(5000.0, false, true), "mouse over: stays");
        assert!(l.tick(50.0, false, false));
        assert!(!l.tick(100.0, false, false));
        // voice on: waits for the speech to start, but not forever
        let mut v = Life::new(5, true);
        assert!(v.tick(2000.0, false, false));
        assert!(v.tick(1500.0, false, false), "gave up waiting for speech, now counting");
        assert!(v.tick(3000.0, false, false));
        assert!(!v.tick(3000.0, false, false));
    }

    /// Allow and Deny hit areas, as client pixels (what WM_LBUTTONDOWN/UP carry), both pointer sides and two scales.
    #[test]
    fn allow_and_deny_hit_areas_on_both_sides() {
        let l = layout_perm(&Mono, &perm("Press \"Send message\" on Brian practice page (Chrome)?\nTo: test@example.com", None), 2000.0);
        assert_eq!(l.w, MAX_W);
        let (a, _) = l.allow.clone().unwrap();
        let d = l.deny.unwrap();
        assert_eq!((a.2, a.3, d.2, d.3), (154.0, 32.0, 154.0, 32.0));
        for u in [1.0f32, 1.5] {
            let (ww, wh) = window_px(&l, u);
            assert_eq!(ww, ((MAX_W + POINTER) * u).ceil() as i32);
            for side in [Side::Right, Side::Left] {
                let x0 = if side == Side::Right { POINTER * u } else { 0.0 };
                let centre = |r: R4| (x0 + (r.0 + r.2 / 2.0) * u, (r.1 + r.3 / 2.0) * u);
                let (ax, ay) = centre(a);
                let (dx, dy) = centre(d);
                println!("scale {u} pointer {:?}: window {ww}x{wh}; Allow centre {:.1} from left, {:.1} from bottom; Deny centre {:.1} from left, {:.1} from bottom", side, ax, wh as f32 - ay, dx, wh as f32 - dy);
                assert_eq!(hit_test(&l, u, side, ax.round() as i32, ay.round() as i32), Some(Hit::Allow));
                assert_eq!(hit_test(&l, u, side, dx.round() as i32, dy.round() as i32), Some(Hit::Deny));
                // the two buttons never overlap and the gap between them is nothing
                let gap = ((ax + dx) / 2.0).round() as i32;
                assert_eq!(hit_test(&l, u, side, gap, ay.round() as i32), None);
                // the pointer strip is not a button
                let strip = if side == Side::Right { 2 } else { ww - 2 };
                assert_eq!(hit_test(&l, u, side, strip, ay.round() as i32), None);
                // every pixel of each button hits it
                for (r, want) in [(a, Hit::Allow), (d, Hit::Deny)] {
                    for fx in [0.1f32, 0.5, 0.9] {
                        for fy in [0.1f32, 0.5, 0.9] {
                            let px = (x0 + (r.0 + r.2 * fx) * u) as i32;
                            let py = ((r.1 + r.3 * fy) * u) as i32;
                            assert_eq!(hit_test(&l, u, side, px, py), Some(want));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn animation_is_quick() {
        assert!(ANIM_SECS < 0.22);
    }

    #[test]
    fn hit_testing_finds_buttons_and_close() {
        let l = layout_perm(&Mono, &perm("Send the email.", None), 600.0);
        let (r, _) = l.allow.clone().unwrap();
        let u = 1.5;
        let x0 = POINTER * u;
        let hit = |lx: f32, ly: f32| hit_test(&l, u, Side::Right, (x0 + lx * u) as i32, (ly * u) as i32);
        assert_eq!(hit(r.0 + 5.0, r.1 + 5.0), Some(Hit::Allow));
        let d = l.deny.unwrap();
        assert_eq!(hit(d.0 + 5.0, d.1 + 5.0), Some(Hit::Deny));
        assert_eq!(hit(l.close.0 + 8.0, l.close.1 + 8.0), Some(Hit::Close));
        assert_eq!(hit(30.0, 30.0), None);
    }
}

#[cfg(test)]
mod saved_card_tests {
    use super::*;

    struct Mono;
    impl Measure for Mono {
        fn width(&self, s: &str, size: f32) -> f32 {
            s.chars().count() as f32 * size * 0.5
        }
    }

    #[test]
    fn the_screenshot_card_holds_the_preview_the_name_and_two_buttons() {
        let preview = std::sync::Arc::new(crate::snapshot::Preview { w: 260, h: 140, rgba: vec![200; 260 * 140 * 4] });
        let s = crate::snapshot::Saved { path: "x.png".into(), name: "Brian 2026-12-23 14-05-12.png".into(), w: 1000, h: 500, preview };
        let l = layout(&Mono, &Content::Saved(s), 600.0);
        assert_eq!(l.runs[0].text, "Screenshot saved");
        assert!(l.runs.iter().any(|r| r.text.ends_with(".png")));
        let (open, label) = l.allow.clone().unwrap();
        assert_eq!((label.as_str(), l.deny_label), ("Open", "Show in folder"));
        assert!(matches!(saved_event(Hit::Allow), Some(SpeechEvent::OpenSaved)));
        assert!(matches!(saved_event(Hit::Deny), Some(SpeechEvent::ShowSaved)));
        let (pr, _) = l.preview.clone().unwrap();
        assert!(pr.1 + pr.3 <= open.1 && open.1 + open.3 <= l.h && pr.0 + pr.2 <= l.w);
    }
}
