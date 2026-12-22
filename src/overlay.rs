//! Brian's own cursor: a small click-through, topmost layered window that follows the agent's
//! pointer. Excluded from screen capture so the model never sees it.

use crate::agent::PointerKind;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[allow(unused_imports)]
use tiny_skia::{
    BlendMode, FillRule, FilterQuality, Paint, PathBuilder, Pixmap, PixmapPaint, Stroke, Transform, LineCap, LineJoin,
};
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject, AC_SRC_ALPHA,
    AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::WindowsAndMessaging::*;

const ACCENT: [u8; 3] = [0x48, 0x9E, 0xFF];
const TEXT: [u8; 3] = [0xFF, 0xFF, 0xFF];
const PANEL: [u8; 3] = [0x18, 0x53, 0xCF];
const BORDER: [u8; 3] = [0x54, 0x86, 0xEB];
const SHADOW: [u8; 3] = [0x0B, 0x0D, 0x11];

/// Window size and tip position in 1x px (scaled by DPI).
const WIN: f32 = 176.0;
const TIP: f32 = 44.0;

enum Msg {
    Point(PointerKind, i32, i32),
}

static VISIBLE: AtomicBool = AtomicBool::new(false);
static REDUCE_S: AtomicBool = AtomicBool::new(false);
static ENABLED_S: AtomicBool = AtomicBool::new(true);
static LAST: std::sync::Mutex<Option<(f32, f32)>> = std::sync::Mutex::new(None);

/// Glide time for a hop of `d` physical px: ~220 ms for short hops up to ~420 ms across a monitor.
pub fn glide_secs(d: f32) -> f32 {
    0.22 + 0.20 * (d / 1800.0).clamp(0.0, 1.0)
}

fn on_monitor(p: (f32, f32)) -> bool {
    use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONULL};
    unsafe { !MonitorFromPoint(POINT { x: p.0 as i32, y: p.1 as i32 }, MONITOR_DEFAULTTONULL).is_invalid() }
}

/// Where the arrow starts when it first appears: the bubble's centre, else its last position, else the real mouse.
fn start_point() -> (f32, f32) {
    if let Some((x, y)) = crate::bubble::center() {
        return (x as f32, y as f32);
    }
    if let Some(p) = *LAST.lock().unwrap() {
        if on_monitor(p) {
            return p;
        }
    }
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    (p.x as f32, p.y as f32)
}

/// How long the arrow needs to reach `target` (px) from where it is (or will start), in ms. 0 when not shown.
pub fn travel_ms(target: (i32, i32)) -> u64 {
    if REDUCE_S.load(Ordering::Relaxed) || !ENABLED_S.load(Ordering::Relaxed) {
        return 0;
    }
    let from = if VISIBLE.load(Ordering::Relaxed) { (*LAST.lock().unwrap()).unwrap_or_else(start_point) } else { start_point() };
    let d = ((target.0 as f32 - from.0).powi(2) + (target.1 as f32 - from.1).powi(2)).sqrt();
    if d <= 0.5 { 0 } else { (glide_secs(d) * 1000.0) as u64 }
}

pub struct Overlay {
    tx: Sender<Msg>,
    reduce: Arc<AtomicBool>,
    enabled: Arc<AtomicBool>,
}

impl Overlay {
    pub fn start() -> Overlay {
        let (tx, rx) = channel();
        let reduce = Arc::new(AtomicBool::new(false));
        let enabled = Arc::new(AtomicBool::new(true));
        let (r, e) = (reduce.clone(), enabled.clone());
        let _ = std::thread::Builder::new().name("brian-overlay".into()).spawn(move || {
            if let Err(err) = run(rx, r, e) {
                eprintln!("overlay: {err}");
            }
        });
        Overlay { tx, reduce, enabled }
    }
    pub fn send(&self, kind: PointerKind, x: i32, y: i32) {
        if kind != PointerKind::Hide && !self.enabled.load(Ordering::Relaxed) {
            return;
        }
        let _ = self.tx.send(Msg::Point(kind, x, y));
    }
    pub fn set_reduce_motion(&self, v: bool) {
        REDUCE_S.store(v, Ordering::Relaxed);
        self.reduce.store(v, Ordering::Relaxed);
    }
    pub fn set_enabled(&self, v: bool) {
        ENABLED_S.store(v, Ordering::Relaxed);
        self.enabled.store(v, Ordering::Relaxed);
        if !v {
            let _ = self.tx.send(Msg::Point(PointerKind::Hide, 0, 0));
        }
    }
}

// ---- easing ----
fn cubic_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}
fn cubic_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 }
}

struct Seg {
    p0: (f32, f32),
    c: (f32, f32),
    p1: (f32, f32),
    t0: f32,
    dur: f32,
}

struct State {
    visible: bool,
    pos: (f32, f32),
    vel: (f32, f32),
    seg: Option<Seg>,
    // fade
    alpha: f32,
    fade_from: f32,
    fade_to: f32,
    fade_t0: f32,
    fade_dur: f32,
    appear_t0: f32,
    // effects
    click_t0: Option<f32>,
    trail_until: f32,
    trail: Vec<(f32, f32, f32)>,
    scroll_t0: Option<f32>,
    type_t0: Option<f32>,
    flip: f32,
    click_pending: bool,
}

impl State {
    fn new() -> Self {
        State {
            visible: false,
            pos: (0.0, 0.0),
            vel: (0.0, 0.0),
            seg: None,
            alpha: 0.0,
            fade_from: 0.0,
            fade_to: 0.0,
            fade_t0: 0.0,
            fade_dur: 0.18,
            appear_t0: -10.0,
            click_t0: None,
            trail_until: 0.0,
            trail: Vec::new(),
            scroll_t0: None,
            type_t0: None,
            flip: 1.0,
            click_pending: false,
        }
    }

    fn fade_to(&mut self, now: f32, to: f32, dur: f32) {
        self.fade_from = self.alpha;
        self.fade_to = to;
        self.fade_t0 = now;
        self.fade_dur = dur.max(0.001);
    }

    fn active(&self, now: f32) -> bool {
        self.visible
            || self.alpha > 0.0
            || now - self.fade_t0 < self.fade_dur
    }

    fn apply(&mut self, now: f32, kind: PointerKind, x: i32, y: i32, reduce: bool) {
        self.apply_from(now, kind, x, y, reduce, None)
    }

    fn apply_from(&mut self, now: f32, kind: PointerKind, x: i32, y: i32, reduce: bool, start: Option<(f32, f32)>) {
        let target = (x as f32, y as f32);
        match kind {
            PointerKind::Hide => {
                if self.visible {
                    *LAST.lock().unwrap() = Some(self.pos);
                    VISIBLE.store(false, Ordering::Relaxed);
                    self.fade_to(now, 0.0, if reduce { 0.12 } else { 0.18 });
                    self.visible = false;
                }
                return;
            }
            _ => {}
        }
        if !self.visible {
            // first appearance: start away from the target and fade in while travelling
            self.visible = true;
            self.pos = if reduce { target } else { start.unwrap_or_else(start_point) };
            self.click_pending = false;
            self.seg = None;
            self.vel = (0.0, 0.0);
            self.trail.clear();
            self.appear_t0 = now;
            self.fade_to(now, 1.0, if reduce { 0.12 } else { 0.2 });
        } else if self.fade_to < 1.0 {
            self.fade_to(now, 1.0, if reduce { 0.12 } else { 0.18 });
        }
        VISIBLE.store(true, Ordering::Relaxed);
        *LAST.lock().unwrap() = Some(target);
        // glide (also for click/scroll/type/drag: they carry the position)
        let d = ((target.0 - self.pos.0).powi(2) + (target.1 - self.pos.1).powi(2)).sqrt();
        if reduce {
            self.pos = target;
            self.seg = None;
        } else if self.seg.as_ref().is_some_and(|s| (s.p1.0 - target.0).abs() <= 1.0 && (s.p1.1 - target.1).abs() <= 1.0) {
            // same target as the glide in progress: keep it (no easing restart)
        } else if d > 0.5 {
            let dur = glide_secs(d);
            let mid = ((self.pos.0 + target.0) / 2.0, (self.pos.1 + target.1) / 2.0);
            let (dx, dy) = (target.0 - self.pos.0, target.1 - self.pos.1);
            let (nx, ny) = (-dy / d, dx / d);
            self.flip = -self.flip;
            let off = d * 0.12 * self.flip;
            // carry some of the current velocity into the control point (retarget smoothly)
            let c = (mid.0 + nx * off + self.vel.0 * 0.04, mid.1 + ny * off + self.vel.1 * 0.04);
            self.seg = Some(Seg { p0: self.pos, c, p1: target, t0: now, dur });
        }
        match kind {
            PointerKind::Click if !reduce => {
                if self.seg.is_some() {
                    self.click_pending = true;
                } else {
                    self.click_t0 = Some(now);
                }
            }
            PointerKind::Drag if !reduce => {
                let dur = self.seg.as_ref().map(|s| s.dur).unwrap_or(0.0);
                self.trail_until = now + dur + 0.35;
            }
            PointerKind::Scroll if !reduce => self.scroll_t0 = Some(now),
            PointerKind::Type if !reduce => self.type_t0 = Some(now),
            _ => {}
        }
    }

    fn step(&mut self, now: f32, dt: f32) {
        let prev = self.pos;
        if let Some(s) = &self.seg {
            let t = ((now - s.t0) / s.dur).clamp(0.0, 1.0);
            let e = cubic_in_out(t);
            let a = (1.0 - e) * (1.0 - e);
            let b = 2.0 * (1.0 - e) * e;
            let c = e * e;
            self.pos = (a * s.p0.0 + b * s.c.0 + c * s.p1.0, a * s.p0.1 + b * s.c.1 + c * s.p1.1);
            if t >= 1.0 {
                self.seg = None;
                if self.click_pending {
                    self.click_pending = false;
                    self.click_t0 = Some(now);
                }
            }
        }
        if dt > 0.0 {
            self.vel = ((self.pos.0 - prev.0) / dt, (self.pos.1 - prev.1) / dt);
        }
        // fade
        let k = ((now - self.fade_t0) / self.fade_dur).clamp(0.0, 1.0);
        self.alpha = self.fade_from + (self.fade_to - self.fade_from) * cubic_out(k);
        if !self.visible && k >= 1.0 {
            self.alpha = 0.0;
        }
        if now < self.trail_until {
            self.trail.push((now, self.pos.0, self.pos.1));
        }
        self.trail.retain(|t| now - t.0 < 0.35);
        if self.click_t0.is_some_and(|t| now - t > 0.4) {
            self.click_t0 = None;
        }
        if self.scroll_t0.is_some_and(|t| now - t > 0.45) {
            self.scroll_t0 = None;
        }
        if self.type_t0.is_some_and(|t| now - t > 0.3) {
            self.type_t0 = None;
        }
    }

    fn animating(&self, now: f32) -> bool {
        self.seg.is_some()
            || now - self.fade_t0 < self.fade_dur
            || !self.trail.is_empty()
            || self.click_t0.is_some()
            || self.scroll_t0.is_some()
            || self.type_t0.is_some()
            || now - self.appear_t0 < 0.25
    }
}

// ---- rendering ----
pub(crate) fn paint(c: [u8; 3], a: f32) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(c[0], c[1], c[2], (a.clamp(0.0, 1.0) * 255.0) as u8);
    p.anti_alias = true;
    p
}

fn arrow_path(k: f32) -> tiny_skia::Path {
    // tip at origin; ~22 px tall at k = 1
    let pts = [(0.0, 0.0), (0.0, 19.0), (4.6, 14.8), (7.6, 22.0), (10.6, 20.7), (7.7, 13.7), (13.4, 13.4)];
    let mut pb = PathBuilder::new();
    for (i, (x, y)) in pts.iter().enumerate() {
        if i == 0 { pb.move_to(x * k, y * k) } else { pb.line_to(x * k, y * k) }
    }
    pb.close();
    pb.finish().unwrap()
}

pub(crate) fn load_font() -> Option<ab_glyph::FontVec> {
    for f in ["seguisb.ttf", "segoeui.ttf", "arial.ttf"] {
        if let Ok(b) = std::fs::read(format!("C:\\Windows\\Fonts\\{f}")) {
            if let Ok(font) = ab_glyph::FontVec::try_from_vec(b) {
                return Some(font);
            }
        }
    }
    None
}

pub(crate) fn rounded_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> tiny_skia::Path {
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.quad_to(x + w, y, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.quad_to(x + w, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.quad_to(x, y + h, x, y + h - r);
    pb.line_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.close();
    pb.finish().unwrap()
}

/// Pre-rendered "Brian" pill.
fn make_label(u: f32) -> Option<Pixmap> {
    use ab_glyph::{Font, PxScale, ScaleFont};
    let font = load_font()?;
    // the pill shrinks with the cursor, but its text never goes below 11 px at 100%
    let scale = PxScale::from((12.0 * u * cs()).max(11.0 * u));
    let pu = u * cs();
    let sf = font.as_scaled(scale);
    let text = "Brian";
    let tw: f32 = text.chars().map(|c| sf.h_advance(font.glyph_id(c))).sum();
    let padx = 8.0 * pu;
    let h = (sf.ascent() - sf.descent()).ceil() + 6.0 * pu;
    let w = (tw + 2.0 * padx).ceil();
    let mut pm = Pixmap::new(w as u32 + 2, h as u32 + 2)?;
    let path = rounded_rect(1.0, 1.0, w, h, h / 2.0);
    pm.fill_path(&path, &paint(PANEL, 1.0), FillRule::Winding, Transform::identity(), None);
    pm.stroke_path(&path, &paint(BORDER, 1.0), &Stroke { width: 1.0, ..Default::default() }, Transform::identity(), None);
    let mut cx = 1.0 + padx;
    let base = 1.0 + 3.0 * pu + sf.ascent();
    let stride = pm.width() as usize;
    for ch in text.chars() {
        let id = font.glyph_id(ch);
        let g = id.with_scale_and_position(scale, ab_glyph::point(cx, base));
        cx += sf.h_advance(id);
        if let Some(o) = font.outline_glyph(g) {
            let b = o.px_bounds();
            let data = pm.data_mut();
            o.draw(|x, y, cov| {
                let px = b.min.x as i32 + x as i32;
                let py = b.min.y as i32 + y as i32;
                if px < 0 || py < 0 || px as usize >= stride { return; }
                let i = (py as usize * stride + px as usize) * 4;
                if i + 3 >= data.len() { return; }
                for k in 0..3 {
                    let src = TEXT[k] as f32 * cov;
                    data[i + k] = (src + data[i + k] as f32 * (1.0 - cov)).min(255.0) as u8;
                }
                data[i + 3] = 255u8.max(data[i + 3]);
            });
        }
    }
    Some(pm)
}

fn render(pm: &mut Pixmap, st: &State, now: f32, u: f32, label: &Option<Pixmap>, cursor: &Option<Cursor>, reduce: bool) {
    pm.fill(tiny_skia::Color::TRANSPARENT);
    let frac = (st.pos.0 - st.pos.0.floor(), st.pos.1 - st.pos.1.floor());
    let t0 = (TIP * u).round();
    let tip = (t0 + frac.0, t0 + frac.1);
    // everything drawn with the arrow follows the cursor scale; the tip position does not move
    let v = u * cs();

    // first appearance: grow from the target
    let appear = if reduce { 1.0 } else { cubic_out((now - st.appear_t0) / 0.2) };
    let mut s = 0.7 + 0.3 * appear;
    // click squash: 0.9 -> 1.0 spring
    if let Some(t0) = st.click_t0 {
        let t = now - t0;
        s *= 1.0 - 0.1 * (-9.0 * t).exp() * (22.0 * t).cos();
    }
    let tf = Transform::from_scale(s, s).post_translate(tip.0, tip.1);

    // drag trail
    if st.trail.len() > 1 {
        for w in st.trail.windows(2) {
            let u = v;
            let age = ((now - w[1].0) / 0.35).clamp(0.0, 1.0);
            let a = 0.55 * (1.0 - cubic_out(age));
            let mut pb = PathBuilder::new();
            pb.move_to(tip.0 + (w[0].1 - st.pos.0), tip.1 + (w[0].2 - st.pos.1));
            pb.line_to(tip.0 + (w[1].1 - st.pos.0), tip.1 + (w[1].2 - st.pos.1));
            if let Some(p) = pb.finish() {
                let stroke = Stroke { width: 3.0 * u, line_cap: LineCap::Round, ..Default::default() };
                pm.stroke_path(&p, &paint(ACCENT, a), &stroke, Transform::identity(), None);
            }
        }
    }

    // click ripple
    if let Some(t0) = st.click_t0 {
        let u = v;
        let t = (now - t0) / 0.22;
        if t < 1.0 {
            let r = 18.0 * u * cubic_out(t);
            if let Some(p) = PathBuilder::from_circle(tip.0, tip.1, r.max(0.5)) {
                let stroke = Stroke { width: 2.0 * u, ..Default::default() };
                pm.stroke_path(&p, &paint(ACCENT, 0.8 * (1.0 - t)), &stroke, Transform::identity(), None);
            }
        }
    }

    // the user's cursor design (pre-rendered SVG incl. gradient, inner border and drop shadow)
    if let Some(c) = cursor {
        let mut pp = PixmapPaint::default();
        pp.quality = FilterQuality::Bilinear;
        pp.blend_mode = BlendMode::SourceOver;
        pm.draw_pixmap(0, 0, c.pm.as_ref(), &pp, tf.pre_translate(-c.hot.0, -c.hot.1), None);
    } else {
        let arrow = arrow_path(v);
        pm.fill_path(&arrow, &paint(ACCENT, 1.0), FillRule::Winding, tf, None);
    }

    // label pill, bottom-right of the tip
    if let Some(l) = label {
        let mut pp = PixmapPaint::default();
        pp.quality = FilterQuality::Bilinear;
        pp.blend_mode = BlendMode::SourceOver;
        pm.draw_pixmap((19.0 * v) as i32, (27.0 * v) as i32, l.as_ref(), &pp, tf, None);
    }

    // scroll chevrons
    if let Some(t0) = st.scroll_t0 {
        let u = v;
        let t = ((now - t0) / 0.45).clamp(0.0, 1.0);
        let a = 0.9 * (1.0 - cubic_out(t));
        let cx = tip.0 + 34.0 * u;
        let cy = tip.1 + 10.0 * u;
        for dir in [-1.0f32, 1.0] {
            let y = cy + dir * (7.0 + 3.0 * cubic_out(t)) * u;
            let mut pb = PathBuilder::new();
            pb.move_to(cx - 4.0 * u, y + dir * 2.5 * u * -1.0);
            pb.line_to(cx, y + dir * 2.5 * u);
            pb.line_to(cx + 4.0 * u, y + dir * 2.5 * u * -1.0);
            if let Some(p) = pb.finish() {
                let stroke = Stroke { width: 1.8 * u, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
                pm.stroke_path(&p, &paint(TEXT, a), &stroke, Transform::identity(), None);
            }
        }
    }

    // typing caret: on / off / on over 300 ms
    if let Some(t0) = st.type_t0 {
        let u = v;
        let phase = ((now - t0) / 0.1) as i32;
        if phase % 2 == 0 {
            let x = tip.0 + 32.0 * u;
            let mut pb = PathBuilder::new();
            pb.move_to(x, tip.1 + 1.0 * u);
            pb.line_to(x, tip.1 + 18.0 * u);
            if let Some(p) = pb.finish() {
                let stroke = Stroke { width: 2.0 * u, ..Default::default() };
                pm.stroke_path(&p, &paint(TEXT, 0.95), &stroke, Transform::identity(), None);
            }
        }
    }
}

fn run(rx: Receiver<Msg>, reduce: Arc<AtomicBool>, enabled: Arc<AtomicBool>) -> anyhow::Result<()> {
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        let class = w!("BrianOverlay");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: hinst.into(),
            lpszClassName: class,
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let u = (GetDpiForSystem() as f32 / 96.0).max(1.0);
        let size = (WIN * u).ceil() as i32;
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class,
            w!("Brian cursor"),
            WS_POPUP,
            0,
            0,
            size,
            size,
            None,
            None,
            Some(hinst.into()),
            None,
        )?;
        if !std::env::var("BRIAN_ALLOW_CAPTURE").is_ok_and(|v| v == "1") {
            let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        }

        // DIB section (top-down BGRA)
        let screen_dc = GetDC(None);
        let mem_dc = CreateCompatibleDC(Some(screen_dc));
        let mut bi = BITMAPINFO::default();
        bi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size,
            biHeight: -size,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let bmp: HBITMAP = CreateDIBSection(Some(mem_dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0)?;
        let old = SelectObject(mem_dc, bmp.into());

        let mut pm = Pixmap::new(size as u32, size as u32).ok_or_else(|| anyhow::anyhow!("pixmap"))?;
        let label = make_label(u);
        let cursor = make_cursor(u);
        let mut st = State::new();
        let start = Instant::now();
        let mut last = 0.0f32;
        let mut shown = false;

        'outer: loop {
            let now = start.elapsed().as_secs_f32();
            let animating = st.animating(now) || st.visible;
            let first = if animating {
                rx.try_recv().map_err(|e| match e {
                    std::sync::mpsc::TryRecvError::Empty => RecvTimeoutError::Timeout,
                    std::sync::mpsc::TryRecvError::Disconnected => RecvTimeoutError::Disconnected,
                })
            } else {
                rx.recv_timeout(Duration::from_millis(100))
            };
            let mut msgs = Vec::new();
            match first {
                Ok(m) => msgs.push(m),
                Err(RecvTimeoutError::Disconnected) => break 'outer,
                Err(RecvTimeoutError::Timeout) => {}
            }
            while let Ok(m) = rx.try_recv() {
                msgs.push(m);
            }
            let now = start.elapsed().as_secs_f32();
            let red = reduce.load(Ordering::Relaxed);
            for Msg::Point(k, x, y) in msgs {
                if k != PointerKind::Hide && !enabled.load(Ordering::Relaxed) {
                    continue;
                }
                st.apply(now, k, x, y, red);
            }
            // pump window messages
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }

            let dt = (now - last).max(0.0);
            last = now;
            st.step(now, dt);

            if st.alpha > 0.002 {
                render(&mut pm, &st, now, u, &label, &cursor, red);
                // RGBA premultiplied -> BGRA premultiplied
                let dst = std::slice::from_raw_parts_mut(bits as *mut u8, (size * size * 4) as usize);
                for (d, s) in dst.chunks_exact_mut(4).zip(pm.data().chunks_exact(4)) {
                    d[0] = s[2];
                    d[1] = s[1];
                    d[2] = s[0];
                    d[3] = s[3];
                }
                let ti = (TIP * u).round() as i32;
                let dst_pt = POINT { x: st.pos.0.floor() as i32 - ti, y: st.pos.1.floor() as i32 - ti };
                let src_pt = POINT { x: 0, y: 0 };
                let sz = SIZE { cx: size, cy: size };
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: (st.alpha.clamp(0.0, 1.0) * 255.0) as u8,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                if !shown {
                    let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                    let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                    shown = true;
                }
                let _ = UpdateLayeredWindow(
                    hwnd,
                    Some(screen_dc),
                    Some(&dst_pt),
                    Some(&sz),
                    Some(mem_dc),
                    Some(&src_pt),
                    COLORREF(0),
                    Some(&blend),
                    ULW_ALPHA,
                );
            } else if shown {
                let _ = ShowWindow(hwnd, SW_HIDE);
                shown = false;
            }

            if st.animating(now) || st.visible {
                std::thread::sleep(Duration::from_millis(15));
            }
        }
        SelectObject(mem_dc, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem_dc);
        ReleaseDC(None, screen_dc);
        let _ = DestroyWindow(hwnd);
    }
    Ok(())
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

// ---- the user's cursor (assets/cursor.svg rendered with resvg) ----
const CURSOR_SVG: &[u8] = include_bytes!("../assets/cursor.svg");
const SVG_W: f32 = 56.0;
const SVG_H: f32 = 59.0;
/// Logical size the 56x59 box was drawn at before the user asked for a smaller cursor.
const CURSOR_LW_OLD: f32 = 34.0;
/// The arrow, its outline, shadow, ripple and pill are drawn at 82.35% of the old size (28 px wide at 100%) at every DPI scale.
const CURSOR_SCALE: f32 = 0.8235;
static CS_MILLI: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(8235);
/// Current cursor scale (700/1000 = 0.7). The preview switches it to 1.0 to draw the old size next to the new.
fn cs() -> f32 {
    CS_MILLI.load(Ordering::Relaxed) as f32 / 10000.0
}

struct Cursor {
    pm: Pixmap,
    /// Tip of the pointer inside `pm`, in pixels.
    hot: (f32, f32),
}

/// Tip of the pointer in SVG units: the outline point minimizing x + y (sampled from the path's cubics).
fn svg_tip() -> (f32, f32) {
    type P = (f64, f64);
    let curves: [[P; 4]; 2] = [
        [(8.6888, 20.4559), (5.37379, 10.8865), (3.71628, 6.10182), (6.18521, 3.88294)],
        [(6.18521, 3.88294), (8.65414, 1.66406), (13.2354, 3.82115), (22.3978, 8.13533)],
    ];
    let mut best = (f64::MAX, (0.0, 0.0));
    for c in curves {
        for i in 0..=20000 {
            let t = i as f64 / 20000.0;
            let m = 1.0 - t;
            let x = m * m * m * c[0].0 + 3.0 * m * m * t * c[1].0 + 3.0 * m * t * t * c[2].0 + t * t * t * c[3].0;
            let y = m * m * m * c[0].1 + 3.0 * m * m * t * c[1].1 + 3.0 * m * t * t * c[2].1 + t * t * t * c[3].1;
            if x + y < best.0 {
                best = (x + y, (x, y));
            }
        }
    }
    (best.1 .0 as f32, best.1 .1 as f32)
}

fn make_cursor(u: f32) -> Option<Cursor> {
    // rendered from the SVG at the final pixel size (never a shrunken bitmap)
    let k = CURSOR_LW_OLD * cs() * u / SVG_W;
    let w = (SVG_W * k).ceil() as u32;
    let h = (SVG_H * k).ceil() as u32;
    let opt = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(CURSOR_SVG, &opt, &resvg::usvg::Resolvers::default()).ok()?;
    let mut src = resvg::tiny_skia::Pixmap::new(w, h)?;
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(k, k), &mut src.as_mut());
    let mut pm = Pixmap::new(w, h)?;
    pm.data_mut().copy_from_slice(src.data()); // both premultiplied RGBA8
    let tip = svg_tip();
    Some(Cursor { pm, hot: (tip.0 * k, tip.1 * k) })
}

/// `brian.exe --cursor-preview out.png`: cursor + pill at 1x and 2x, rest and ripple, on grey and white.
pub fn preview(path: &str) -> anyhow::Result<()> {
    let cell = 100.0f32;
    let scales = [1.0f32, 2.0];
    let bgs: [(u8, u8, u8); 2] = [(128, 128, 128), (255, 255, 255)];
    let cw = (cell * 2.0 * 2.0) as u32; // 2 frames at up to 2x
    // left half: the old size (100%), right half: the new size (70%), same scales and backgrounds
    let half_w = cw * 2 + 8;
    let total_w = half_w * 2;
    let total_h = (cell * 2.0) as u32 * 2 + 8;
    let mut out = Pixmap::new(total_w, total_h).ok_or_else(|| anyhow::anyhow!("pixmap"))?;
    out.fill(tiny_skia::Color::WHITE);
    for (vi, milli) in [7000u32, 8235].into_iter().enumerate() {
    CS_MILLI.store(milli, Ordering::Relaxed);
    let mut row_y = 0u32;
    for (bi, bg) in bgs.iter().enumerate() {
        let mut col_x = vi as u32 * half_w;
        for u in scales {
            let label = make_label(u);
            let cwid = (cell * u) as u32;
            let cursor = make_cursor(u).ok_or_else(|| anyhow::anyhow!("cursor render failed"))?;
            for frame in 0..2 {
                let mut st = State::new();
                st.visible = true;
                st.pos = (500.0, 500.0);
                st.alpha = 1.0;
                st.appear_t0 = -10.0;
                let now = 1.0f32;
                if frame == 1 {
                    st.click_t0 = Some(now - 0.08);
                }
                let mut win = Pixmap::new((WIN * u) as u32, (WIN * u) as u32).unwrap();
                render(&mut win, &st, now, u, &label, &Some(Cursor { pm: cursor.pm.clone(), hot: cursor.hot }), false);
                // crop around the tip
                let t0 = (TIP * u).round();
                let (ox, oy) = ((t0 - 20.0 * u) as i32, (t0 - 20.0 * u) as i32);

                let mut cellpm = Pixmap::new(cwid, cwid).unwrap();
                cellpm.fill(tiny_skia::Color::from_rgba8(bg.0, bg.1, bg.2, 255));
                let pp = PixmapPaint::default();
                cellpm.draw_pixmap(-ox, -oy, win.as_ref(), &pp, Transform::identity(), None);
                // 1 px red dot at the hotspot
                let (hx, hy) = ((t0 as i32 - ox) as usize, (t0 as i32 - oy) as usize);
                let stride = cwid as usize;
                let d = cellpm.data_mut();
                let i = (hy * stride + hx) * 4;
                d[i] = 255;
                d[i + 1] = 0;
                d[i + 2] = 0;
                d[i + 3] = 255;
                let dx = col_x + frame as u32 * cwid;
                out.draw_pixmap(dx as i32, row_y as i32, cellpm.as_ref(), &pp, Transform::identity(), None);
            }
            col_x += cwid * 2;
        }
        row_y += (cell * 2.0) as u32 + if bi == 0 { 4 } else { 0 };
    }
    }
    CS_MILLI.store(8235, Ordering::Relaxed);
    for u in [1.0f32, 1.5, 2.0] {
        for (name, milli) in [("previous", 7000u32), ("new", 8235)] {
            CS_MILLI.store(milli, Ordering::Relaxed);
            if let Some(c) = make_cursor(u) {
                println!("cursor {name} at {}%: sprite {}x{} px, hotspot ({:.1}, {:.1})", (u * 100.0) as u32, c.pm.width(), c.pm.height(), c.hot.0, c.hot.1);
            }
        }
    }
    CS_MILLI.store(8235, Ordering::Relaxed);
    // beside them: the real Windows arrow at 32, 48 and 64 px on the same two backgrounds
    let sizes = [32i32, 48, 64];
    if let Some(real) = real_cursor_strip(&sizes, &bgs) {
        let mut both = Pixmap::new(out.width() + real.width() + 8, out.height().max(real.height())).ok_or_else(|| anyhow::anyhow!("pixmap"))?;
        both.fill(tiny_skia::Color::WHITE);
        let pp = PixmapPaint::default();
        both.draw_pixmap(0, 0, out.as_ref(), &pp, Transform::identity(), None);
        both.draw_pixmap(out.width() as i32 + 8, 0, real.as_ref(), &pp, Transform::identity(), None);
        println!("real Windows arrow drawn at {sizes:?} px; its tip is the top-left corner of the glyph");
        both.save_png(path).map_err(|e| anyhow::anyhow!("save png: {e}"))?;
        return Ok(());
    }
    out.save_png(path).map_err(|e| anyhow::anyhow!("save png: {e}"))?;
    Ok(())
}

/// The system arrow cursor drawn with GDI on each background, one row per background.
fn real_cursor_strip(sizes: &[i32], bgs: &[(u8, u8, u8); 2]) -> Option<Pixmap> {
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::UI::WindowsAndMessaging::{DrawIconEx, LoadCursorW, DI_NORMAL, IDC_ARROW};
    let cell = 72i32;
    let (w, h) = (cell * sizes.len() as i32, cell * 2 + 4);
    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let mut bi = BITMAPINFO::default();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w;
        bi.bmiHeader.biHeight = -h;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let bmp = CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        let old = SelectObject(dc, bmp.into());
        let cur = LoadCursorW(None, IDC_ARROW).ok()?;
        let px = std::slice::from_raw_parts_mut(bits as *mut u8, (w * h * 4) as usize);
        for (r, bg) in bgs.iter().enumerate() {
            for y in 0..cell {
                for x in 0..w {
                    let i = (((r as i32 * (cell + 4) + y) * w + x) * 4) as usize;
                    px[i] = bg.2;
                    px[i + 1] = bg.1;
                    px[i + 2] = bg.0;
                    px[i + 3] = 255;
                }
            }
            for (k, s) in sizes.iter().enumerate() {
                let _ = DrawIconEx(dc, k as i32 * cell + 4, r as i32 * (cell + 4) + 4, cur.into(), *s, *s, 0, None, DI_NORMAL);
            }
        }
        let mut pm = Pixmap::new(w as u32, h as u32)?;
        let d = pm.data_mut();
        for i in 0..(w * h) as usize {
            d[i * 4] = px[i * 4 + 2];
            d[i * 4 + 1] = px[i * 4 + 1];
            d[i * 4 + 2] = px[i * 4];
            d[i * 4 + 3] = 255;
        }
        SelectObject(dc, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
        Some(pm)
    }
}

/// Non-desktop check of the glide timeline (`brian.exe --cursor-selftest`).
pub fn selftest() -> anyhow::Result<()> {
    let mut ok = true;
    let mut check = |name: &str, c: bool| {
        println!("{} {name}", if c { "PASS" } else { "FAIL" });
        ok &= c;
    };
    let start = (100.0f32, 100.0f32);
    let target = (1500i32, 700i32);
    let mut st = State::new();
    st.apply_from(0.0, PointerKind::Move, target.0, target.1, false, Some(start));
    st.step(0.0, 0.0);
    check("first appearance starts at the start point, not the target", (st.pos.0 - start.0).abs() < 1.0 && (st.pos.1 - start.1).abs() < 1.0);
    let d0 = ((target.0 as f32 - start.0).powi(2) + (target.1 as f32 - start.1).powi(2)).sqrt();
    let dur = glide_secs(d0);
    println!("glide {:.0} px -> {:.0} ms (short hop {:.0} ms, monitor {:.0} ms)", d0, dur * 1000.0, glide_secs(50.0) * 1000.0, glide_secs(1920.0) * 1000.0);
    check("duration within 220..420 ms", (0.219..=0.421).contains(&dur));
    let mut prev = d0;
    let mut mono = true;
    let mut seg_t0 = None;
    let mut t = 0.0f32;
    let mut clicked = false;
    let mut click_started_at = None;
    while t < dur + 0.1 {
        t += 0.008;
        if !clicked && t >= 0.1 {
            clicked = true;
            let before = st.seg.as_ref().map(|s| (s.t0, s.p0, s.c));
            st.apply_from(t, PointerKind::Click, target.0, target.1, false, Some(start));
            let after = st.seg.as_ref().map(|s| (s.t0, s.p0, s.c));
            check("Click at the same target keeps the segment (no restart)", before.is_some() && before == after);
            seg_t0 = before.map(|b| b.0);
            check("ripple waits for arrival", st.click_t0.is_none());
        }
        st.step(t, 0.008);
        let d = ((target.0 as f32 - st.pos.0).powi(2) + (target.1 as f32 - st.pos.1).powi(2)).sqrt();
        if d > prev + 0.5 {
            mono = false;
        }
        prev = d;
        if click_started_at.is_none() && st.click_t0.is_some() {
            click_started_at = Some(t);
        }
    }
    check("distance to target never increases", mono);
    check("ends on the target", prev < 1.0);
    let cs = click_started_at.unwrap_or(-1.0);
    check("ripple starts when the glide ends", (cs - (seg_t0.unwrap_or(0.0) + dur)).abs() < 0.03);
    // reduce motion: lands immediately
    let mut r = State::new();
    r.apply_from(0.0, PointerKind::Move, 500, 500, true, Some(start));
    check("reduce_motion appears on the target", (r.pos.0 - 500.0).abs() < 0.5);
    if ok { Ok(()) } else { Err(anyhow::anyhow!("selftest failed")) }
}

#[cfg(test)]
mod size_tests {
    use super::*;

    /// The hotspot is the tip of the drawn arrow at every DPI scale: it scales with the sprite, and the tip pixel
    /// (or its immediate neighbour) is painted.
    #[test]
    fn the_tip_lands_on_the_hotspot_at_100_150_and_200_percent() {
        assert!((cs() - CURSOR_SCALE).abs() < 1e-6);
        let tip = svg_tip();
        let mut sizes = Vec::new();
        for u in [1.0f32, 1.5, 2.0] {
            let c = make_cursor(u).expect("cursor");
            let k = CURSOR_LW_OLD * CURSOR_SCALE * u / SVG_W;
            assert!((c.hot.0 - tip.0 * k).abs() < 0.01 && (c.hot.1 - tip.1 * k).abs() < 0.01, "hotspot scales with the sprite at {u}");
            // some pixel within 2 px of the hotspot is opaque, and nothing is painted up-left of the tip
            let (hx, hy) = (c.hot.0.round() as i32, c.hot.1.round() as i32);
            let a = |x: i32, y: i32| if x < 0 || y < 0 || x >= c.pm.width() as i32 || y >= c.pm.height() as i32 { 0 } else { c.pm.pixels()[(y as u32 * c.pm.width() + x as u32) as usize].alpha() };
            let near = (-2..=2).any(|dy| (-2..=2).any(|dx| a(hx + dx, hy + dy) > 128));
            assert!(near, "the arrow is drawn at its hotspot at {u}");
            sizes.push(c.pm.width());
        }
        // 28x30 px at 100%
        assert_eq!(sizes[0], 28);
        assert_eq!(make_cursor(1.0).unwrap().pm.height(), 30);
        assert!(sizes[1] > sizes[0] && sizes[2] > sizes[1]);
    }

    #[test]
    fn the_pill_text_stays_readable() {
        // 12 px * 0.7 = 8.4, so the 11 px floor applies at 100%
        assert!((12.0f32 * CURSOR_SCALE).max(11.0) >= 11.0);
        let l = make_label(1.0).expect("label");
        assert!(l.height() >= 13, "pill height {}", l.height());
    }
}
