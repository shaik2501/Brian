//! The floating "Brian bubble": a small draggable mascot (orb with eyes in front of a 4-point star)
//! drawn with tiny-skia into a per-pixel-alpha layered window. Excluded from screen capture, and the
//! input layer hides it for the instant of a real click that would land on it.

use crate::overlay::{load_font, paint};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicPtr, AtomicU32, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use tiny_skia::{
    Color, FillRule, FilterQuality, GradientStop, LinearGradient, LineCap, LineJoin, Paint, PathBuilder, Pattern, Pixmap, PixmapPaint,
    Point, RadialGradient, SpreadMode, Stroke, Transform,
};
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, GetMonitorInfoW, MonitorFromPoint, ReleaseDC,
    SelectObject, HDC, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS,
    HBITMAP, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetDoubleClickTime, ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Window size in logical px. The fully open star is 140 px; the rest is room for float, shadow, overshoot.
pub(crate) const WIN: f32 = 190.0;
const STAR_FULL: f32 = 58.0; // half extent at t = 1
const ORB_R: f32 = 26.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BubbleState {
    Idle,
    Listening,
    Busy,
    Speaking,
    Muted,
}

#[derive(Clone, Copy, Debug)]
pub enum BubbleEvent {
    Click,
    DoubleClick,
    Hide,
    OpenMain,
    Quit,
    DragEnd(i32, i32),
    ToggleListening,
}

struct Drag {
    start_cursor: POINT,
    start_pos: (i32, i32),
    moved: bool,
}

struct Shared {
    want_open: AtomicBool,
    reduce: AtomicBool,
    state: AtomicU8,
    level: AtomicU32,
    /// the microphone is on for listening without the talk key
    listening: std::sync::atomic::AtomicBool,
    flash: AtomicU8,
    pointer: Mutex<Option<(i32, i32)>>,
    events: Mutex<Vec<BubbleEvent>>,
    pos: Mutex<(i32, i32)>,
    drag: Mutex<Option<Drag>>,
    pending_click: Mutex<Option<Instant>>,
    last_click: Mutex<Option<Instant>>,
    wake: Box<dyn Fn() + Send + Sync>,
    // published for the input layer
    hwnd: AtomicIsize,
    cx: AtomicI32,
    cy: AtomicI32,
    half: AtomicI32,
    shown: AtomicBool,
    suppressed: AtomicBool,
    bits: AtomicPtr<u8>,
    size: AtomicI32,
}

impl Shared {
    fn push(&self, e: BubbleEvent) {
        self.events.lock().unwrap().push(e);
        (self.wake)();
    }
}

static GLOBAL: OnceLock<Arc<Shared>> = OnceLock::new();

pub struct Bubble {
    sh: Arc<Shared>,
}

impl Bubble {
    pub fn start(initial_pos: Option<(i32, i32)>, wake: Box<dyn Fn() + Send + Sync>) -> Bubble {
        let sh = Arc::new(Shared {
            want_open: AtomicBool::new(false),
            reduce: AtomicBool::new(false),
            state: AtomicU8::new(0),
            level: AtomicU32::new(0),
            listening: Default::default(),
            flash: AtomicU8::new(0),
            pointer: Mutex::new(None),
            events: Mutex::new(Vec::new()),
            pos: Mutex::new(initial_pos.unwrap_or((i32::MIN, i32::MIN))),
            drag: Mutex::new(None),
            pending_click: Mutex::new(None),
            last_click: Mutex::new(None),
            wake,
            hwnd: AtomicIsize::new(0),
            cx: AtomicI32::new(0),
            cy: AtomicI32::new(0),
            half: AtomicI32::new(0),
            shown: AtomicBool::new(false),
            suppressed: AtomicBool::new(false),
            bits: AtomicPtr::new(std::ptr::null_mut()),
            size: AtomicI32::new(0),
        });
        let _ = GLOBAL.set(sh.clone());
        let t = sh.clone();
        std::thread::Builder::new()
            .name("brian-bubble".into())
            .spawn(move || {
                if let Err(e) = run(t) {
                    eprintln!("bubble: {e}");
                }
            })
            .ok();
        Bubble { sh }
    }
    pub fn set_open(&self, open: bool) {
        self.sh.want_open.store(open, Ordering::Relaxed);
    }
    pub fn set_reduce_motion(&self, r: bool) {
        self.sh.reduce.store(r, Ordering::Relaxed);
    }
    pub fn set_state(&self, s: BubbleState) {
        self.sh.state.store(s as u8, Ordering::Relaxed);
    }
    pub fn set_listening(&self, on: bool) {
        self.sh.listening.store(on, Ordering::Relaxed);
    }
    pub fn set_level(&self, l: f32) {
        self.sh.level.store(l.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }
    pub fn pointer(&self, p: Option<(i32, i32)>) {
        *self.sh.pointer.lock().unwrap() = p;
    }
    pub fn flash_done(&self) {
        self.sh.flash.store(1, Ordering::Relaxed);
    }
    pub fn flash_error(&self) {
        self.sh.flash.store(2, Ordering::Relaxed);
    }
    pub fn poll(&self) -> Vec<BubbleEvent> {
        std::mem::take(&mut *self.sh.events.lock().unwrap())
    }
}

// ---- input-layer guard ----

pub struct HideGuard(Arc<Shared>, HWND);

impl Drop for HideGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = SetWindowPos(
                self.1,
                None,
                0,
                0,
                0,
                0,
                SWP_SHOWWINDOW | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        self.0.suppressed.store(false, Ordering::Relaxed);
    }
}

/// If a real click at (x, y) would land on the bubble, hide it until the guard is dropped.
pub fn hide_if_over(x: i32, y: i32) -> Option<HideGuard> {
    let sh = GLOBAL.get()?;
    if !sh.shown.load(Ordering::Relaxed) {
        return None;
    }
    let (cx, cy, h) = (sh.cx.load(Ordering::Relaxed), sh.cy.load(Ordering::Relaxed), sh.half.load(Ordering::Relaxed));
    if (x - cx).abs() > h || (y - cy).abs() > h {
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

// ---- drawing ----

#[derive(Clone, Copy)]
pub struct Look {
    pub t: f32,
    pub rot: f32,      // extra star rotation, degrees (spin + sway)
    pub orb: f32,      // orb scale
    pub eye_h: f32,    // eye height multiplier
    pub blink: f32,    // 0..1
    pub happy: bool,   // ^ ^ eyes
    pub look: (f32, f32),
    pub off: (f32, f32), // logical px offset (bob, shake)
    pub sq: (f32, f32),  // squash scale
    pub alpha: f32,
    pub scale: f32, // whole-logo scale about the centre
}

impl Default for Look {
    fn default() -> Self {
        Look { t: 1.0, rot: 0.0, orb: 1.0, eye_h: 1.0, blink: 0.0, happy: false, look: (0.0, 0.0), off: (0.0, 0.0), sq: (1.0, 1.0), alpha: 1.0, scale: 1.0 }
    }
}

/// Everything the idle picture and its place depend on, in steps too small to see: equal keys, nothing to redraw.
/// `liquid` is `still_liquid` of the liquid bubble that does not move by itself (0 = the star).
fn frame_key(l: &Look, pos: (i32, i32), alpha: f32, liquid: i32) -> [i32; 17] {
    let q = |v: f32, steps: f32| (v * steps).round() as i32;
    [
        q(l.t, 1000.0), q(l.rot, 10.0), q(l.orb, 500.0), q(l.eye_h, 500.0), q(l.blink, 100.0), l.happy as i32, q(l.look.0, 10.0), q(l.look.1, 10.0),
        q(l.off.0, 10.0), q(l.off.1, 10.0), q(l.sq.0, 500.0), q(l.sq.1, 500.0), q(l.scale, 1000.0), liquid, q(alpha, 255.0), pos.0, pos.1,
    ]
}

// ---- how often a frame is drawn ----

/// About 60 frames a second: something moves quickly.
const FAST_MS: u64 = 15;
/// The liquid bubble while it is quiet: a slow ripple, drawn about 16 times a second (listening can last hours).
const QUIET_MS: u64 = 60;
/// Mic level (after the noise gate) from which someone is speaking.
const SPEECH: f32 = 0.06;

/// Time from one frame to the next. `lively`: melting, speech, a job, a drag, a blink or another short animation.
fn frame_ms(liquid: bool, lively: bool) -> u64 {
    if liquid && !lively { QUIET_MS } else { FAST_MS }
}

/// The hands-free stream's RMS as the bubble's level: the talk key's gain, with the hum of a quiet room cut off.
fn standby_level(rms: f32) -> f32 {
    ((rms * 4.0 - 0.04) / 0.96).clamp(0.0, 1.0)
}

/// What can change the picture of a liquid bubble that stands still (Windows animations off).
fn still_liquid(level: f32) -> i32 {
    1 + (level.clamp(0.0, 1.0) * 64.0).round() as i32
}

/// Sleep, but come back at once for a mouse message, so clicks and dragging stay quick at a low frame rate.
unsafe fn wait_ms(ms: u64) {
    unsafe {
        MsgWaitForMultipleObjects(None, false, ms as u32, QS_ALLINPUT);
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
/// Piecewise-linear through three keys at t = 0, 0.5, 1 (extrapolates past 1).
fn key3(t: f32, a: f32, b: f32, c: f32) -> f32 {
    if t <= 0.5 { lerp(a, b, t * 2.0) } else { lerp(b, c, (t - 0.5) * 2.0) }
}
fn smooth(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn col(c: [u8; 3], a: f32) -> Color {
    Color::from_rgba8(c[0], c[1], c[2], (a.clamp(0.0, 1.0) * 255.0) as u8)
}

pub(crate) fn star_path(r: f32, q: f32, rot_deg: f32) -> tiny_skia::Path {
    let a0 = (-90.0 + rot_deg).to_radians();
    let q4 = std::f32::consts::FRAC_PI_2;
    let tip = |k: i32| {
        let a = a0 + k as f32 * q4;
        (r * a.cos(), r * a.sin())
    };
    let d = 0.32 * r;
    let mut prev_end = (0.0f32, 0.0f32);
    let mut first_pa = (0.0f32, 0.0f32);
    let cap = |pb: &mut PathBuilder, e: (f32, f32), t: (f32, f32), s: (f32, f32)| {
        pb.cubic_to(e.0 + 0.55 * (t.0 - e.0), e.1 + 0.55 * (t.1 - e.1), s.0 + 0.55 * (t.0 - s.0), s.1 + 0.55 * (t.1 - s.1), s.0, s.1);
    }; // fillet size along each side, measured from the tip
    let mut pb = PathBuilder::new();
    let mut first = true;
    for k in 0..4 {
        let (p0, p2) = (tip(k), tip(k + 1));
        let am = a0 + (k as f32 + 0.5) * q4;
        let c = (q * r * am.cos(), q * r * am.sin());
        let (t0, t1) = ((c.0 - p0.0, c.1 - p0.1), (p2.0 - c.0, p2.1 - c.1));
        let l0 = 2.0 * (t0.0 * t0.0 + t0.1 * t0.1).sqrt().max(1e-3);
        let l1 = 2.0 * (t1.0 * t1.0 + t1.1 * t1.1).sqrt().max(1e-3);
        let (a, b) = ((d / l0).min(0.45), 1.0 - (d / l1).min(0.45));
        let pt = |s: f32| {
            let m = 1.0 - s;
            (m * m * p0.0 + 2.0 * m * s * c.0 + s * s * p2.0, m * m * p0.1 + 2.0 * m * s * c.1 + s * s * p2.1)
        };
        let (pa, pbp) = (pt(a), pt(b));
        let dv = (
            (1.0 - a) * t0.0 + a * t1.0,
            (1.0 - a) * t0.1 + a * t1.1,
        );
        let ctrl = (pa.0 + (b - a) * dv.0, pa.1 + (b - a) * dv.1);
        if first {
            pb.move_to(pa.0, pa.1);
            first_pa = pa;
            first = false;
        } else {
            // fillet around tip k: previous curve end -> this curve start, control at the tip
            cap(&mut pb, prev_end, p0, pa);
        }
        pb.quad_to(ctrl.0, ctrl.1, pbp.0, pbp.1);
        prev_end = pbp;
    }
    let (p0, _) = (tip(0), 0);
    let _ = p0;
    // close with the fillet around tip 0
    let t = tip(0);
    let (p2, c) = (tip(1), {
        let am = a0 + 0.5 * q4;
        (q * r * am.cos(), q * r * am.sin())
    });
    let _ = (c, p2);
    cap(&mut pb, prev_end, t, first_pa);
    pb.close();
    pb.finish().unwrap()
}

/// How far (logical px) the outline may move before the blob's cached shadow is drawn again.
const SHADOW_SLACK: f32 = 1.5;

/// The soft shadow under `path`: stacked translucent strokes, offset downward (no glow).
fn draw_shadow(pm: &mut Pixmap, path: &tiny_skia::Path, base: Transform, a: f32) {
    let sh_c = [0x1B, 0x1E, 0x42];
    let off = Transform::from_translate(0.0, 5.0).post_concat(base);
    for i in 0..5 {
        let w = 3.0 + i as f32 * 4.0;
        let st = Stroke { width: w, line_join: LineJoin::Round, ..Default::default() };
        pm.stroke_path(path, &paint(sh_c, 0.045 * a), &st, off, None);
    }
    pm.fill_path(path, &paint(sh_c, 0.10 * a), FillRule::Winding, off, None);
}

/// The body of the star and the blob: white (top-left) to slate (bottom-right), `g` from the centre.
fn body_gradient(g: f32, a: f32) -> Option<tiny_skia::Shader<'static>> {
    let stops = vec![
        GradientStop::new(0.0, col([0xFF, 0xFF, 0xFF], a)),
        GradientStop::new(0.35, col([0xC9, 0xCB, 0xE0], a)),
        GradientStop::new(0.60, col([0x6A, 0x6E, 0x98], a)),
        GradientStop::new(1.0, col([0x4A, 0x4F, 0x7C], a)),
    ];
    LinearGradient::new(Point::from_xy(-g, -g), Point::from_xy(g, g), stops, SpreadMode::Pad, Transform::identity())
}

/// The soft blue tint low in the liquid.
fn tint_gradient(at: Point, a: f32) -> Option<tiny_skia::Shader<'static>> {
    let stops = vec![GradientStop::new(0.0, col([0x86, 0xAC, 0xF6], 0.20 * a)), GradientStop::new(1.0, col([0x86, 0xAC, 0xF6], 0.0))];
    RadialGradient::new(at, 0.0, at, 40.0, stops, SpreadMode::Pad, Transform::identity())
}

/// The orb with its own shadow, without the eyes.
fn draw_orb(pm: &mut Pixmap, orr: f32, base: Transform, a: f32) {
    let orb_off = Transform::from_translate(0.0, 3.0).post_concat(base);
    let orb_path = PathBuilder::from_circle(0.0, 0.0, orr).unwrap();
    for i in 0..4 {
        let st = Stroke { width: 2.0 + i as f32 * 4.0, ..Default::default() };
        pm.stroke_path(&orb_path, &paint([0x14, 0x24, 0x6E], 0.05 * a), &st, orb_off, None);
    }
    let stops = vec![
        GradientStop::new(0.0, col([0xF6, 0xFA, 0xFF], a)),
        GradientStop::new(0.38, col([0x86, 0xAC, 0xF6], a)),
        GradientStop::new(1.0, col([0x4C, 0x7D, 0xEB], a)),
    ];
    let hl = Point::from_xy(-orr * 0.18, -orr * 0.24);
    if let Some(sh) = RadialGradient::new(hl, 0.0, Point::from_xy(0.0, 0.0), orr * 1.12, stops, SpreadMode::Pad, Transform::identity()) {
        let mut p = Paint::default();
        p.shader = sh;
        p.anti_alias = true;
        pm.fill_path(&orb_path, &p, FillRule::Winding, base, None);
    }
}

/// Parts of the settled blob that stay the same from frame to frame, drawn once: listening lasts for hours.
struct Layers {
    size: u32,
    u: f32,
    /// the shadow of the blob as it was at `shadow_of`, as large as the window
    shadow: Pixmap,
    shadow_of: Vec<f32>,
    /// the orb and its shadow, a small square around the centre
    orb: Pixmap,
    /// the body colours and the low tint, as large as the window
    skin: Pixmap,
}

thread_local! {
    static LAYERS: std::cell::RefCell<Option<Layers>> = const { std::cell::RefCell::new(None) };
}

fn with_layers(size: u32, u: f32, f: impl FnOnce(&mut Layers)) {
    LAYERS.with(|cell| {
        let mut cell = cell.borrow_mut();
        if !cell.as_ref().is_some_and(|l| l.size == size && l.u == u) {
            let c = size as f32 / 2.0;
            let shadow = Pixmap::new(size, size).unwrap();
            // an even number of pixels more or less than the window, so the square sits exactly on the centre
            let side = ((2.0 * (ORB_R + 12.0) * u).ceil() as u32 / 2) * 2 + size % 2;
            let mut orb = Pixmap::new(side, side).unwrap();
            let o = side as f32 / 2.0;
            draw_orb(&mut orb, ORB_R, Transform::from_scale(u, u).post_translate(o, o), 1.0);
            let mut skin = Pixmap::new(size, size).unwrap();
            let to_window = Transform::from_scale(u, u).post_translate(c, c);
            let all = tiny_skia::Rect::from_xywh(-c / u, -c / u, size as f32 / u, size as f32 / u).unwrap();
            for shader in [body_gradient(star_radius_full() * 0.62, 1.0), tint_gradient(Point::from_xy(0.0, 30.0), 1.0)].into_iter().flatten() {
                skin.fill_rect(all, &Paint { shader, ..Default::default() }, to_window, None);
            }
            *cell = Some(Layers { size, u, shadow, shadow_of: Vec::new(), orb, skin });
        }
        f(cell.as_mut().unwrap());
    });
}

/// Tip radius of the fully open star, which sizes the body gradient.
fn star_radius_full() -> f32 {
    STAR_FULL * 1.2
}

pub fn render(pm: &mut Pixmap, lk: &Look, u: f32) {
    render_with(pm, lk, u, None)
}

/// `shape`: the liquid outline while the talk key is held or Brian listens (or melting back); None draws the star.
pub fn render_with(pm: &mut Pixmap, lk: &Look, u: f32, shape: Option<&crate::liquid::Shape>) {
    pm.fill(Color::TRANSPARENT);
    let s = pm.width() as f32;
    let t = lk.t.clamp(-0.05, 1.2);
    let c = s / 2.0;
    // local space: origin at the logo centre, logical units scaled by u
    let py_l = 60.0;
    let base = {
        Transform::from_translate(0.0, -py_l)
            .post_scale(lk.sq.0, lk.sq.1)
            .post_translate(0.0, py_l)
            .post_scale(lk.scale, lk.scale)
            .post_scale(u, u)
            .post_translate(c + lk.off.0 * u, c + lk.off.1 * u)
    };

    let r = key3(t, 36.0, 46.0, STAR_FULL).max(8.0) * 1.2;
    let q = key3(t, 0.30, 0.50, 0.16);
    let rot = 90.0 * smooth(t.min(1.0)) + (t - 1.0).max(0.0) * 90.0 + lk.rot;
    let liquid_path = shape.and_then(|s| crate::liquid::path_from_radii(&s.radii));
    let star = match &liquid_path {
        Some(p) => p.clone(),
        None => star_path(r, q, rot),
    };
    let mm = shape.map_or(0.0, |s| s.m.clamp(0.0, 1.0));
    let face = shape.map_or((0.0, 0.0), |s| s.face);
    let a = lk.alpha;

    // (nearly) a resting blob, not moved or scaled: its shadow and orb are copied, not drawn again
    let settled = liquid_path.is_some() && mm > 0.94;
    let plain = lk.scale == 1.0 && lk.sq == (1.0, 1.0) && lk.off == (0.0, 0.0) && a >= 1.0;
    if let (Some(s), true) = (shape, settled && plain) {
        // the quiet outline creeps: its soft shadow is drawn again only when it is 1.5 px behind
        with_layers(pm.width(), u, |l| {
            if l.shadow_of.len() != s.radii.len() || l.shadow_of.iter().zip(&s.radii).any(|(a, b)| (a - b).abs() > SHADOW_SLACK) {
                l.shadow.fill(Color::TRANSPARENT);
                let c = l.size as f32 / 2.0;
                draw_shadow(&mut l.shadow, &star, Transform::from_scale(u, u).post_translate(c, c), 1.0);
                l.shadow_of.clone_from(&s.radii);
            }
            pm.data_mut().copy_from_slice(l.shadow.data());
        });
    } else {
        draw_shadow(pm, &star, base, a);
    }

    // star body: white (top-left) to slate (bottom-right)
    let g = r * 0.62;
    if settled && plain {
        // the settled blob: the body and the tint low in it are one cached picture, clipped to the outline
        with_layers(pm.width(), u, |l| {
            let half = pm.width() as f32 / 2.0;
            let p = Paint {
                shader: Pattern::new(l.skin.as_ref(), SpreadMode::Pad, FilterQuality::Nearest, 1.0, Transform::from_translate(-half, -half).post_scale(1.0 / u, 1.0 / u)),
                anti_alias: true,
                ..Default::default()
            };
            pm.fill_path(&star, &p, FillRule::Winding, base, None);
        });
    } else if let Some(sh) = body_gradient(g, a) {
        let mut p = Paint::default();
        p.shader = sh;
        p.anti_alias = true;
        pm.fill_path(&star, &p, FillRule::Winding, base, None);
        // slightly rounded tips (a blob has none, and its rim is drawn below)
        if !settled {
            let st = Stroke { width: 2.4, line_join: LineJoin::Round, line_cap: LineCap::Round, ..Default::default() };
            pm.stroke_path(&star, &p, &st, base, None);
        }
    }

    // glassy liquid: a soft blue tint low in the body, a highlight that drifts slowly, a darker rim
    if let (Some(s), true) = (shape, mm > 0.01) {
        let clock = s.clock;
        // beside the orb, where it can be seen: it swings over the upper left (and turns round during a job)
        let ang = -2.3 + 0.95 * (0.9 * clock).sin() + s.turn;
        let far = (33.0 + 3.0 * (0.53 * clock).sin()) * mm;
        let hp = Point::from_xy(ang.cos() * far, ang.sin() * far);
        let stops = vec![
            GradientStop::new(0.0, col([0xFF, 0xFF, 0xFF], 0.72 * mm * a)),
            GradientStop::new(0.5, col([0xF2, 0xF3, 0xFF], 0.26 * mm * a)),
            GradientStop::new(1.0, col([0xF2, 0xF3, 0xFF], 0.0)),
        ];
        if let Some(sh) = RadialGradient::new(hp, 0.0, hp, 21.0, stops, SpreadMode::Pad, Transform::identity()) {
            let mut p = Paint::default();
            p.shader = sh;
            p.anti_alias = true;
            pm.fill_path(&star, &p, FillRule::Winding, base, None);
        }
        if !(settled && plain) {
            let lp = Point::from_xy(-ang.cos() * 8.0, 30.0);
            if let Some(sh) = tint_gradient(lp, mm * a) {
                let p = Paint { shader: sh, anti_alias: true, ..Default::default() };
                pm.fill_path(&star, &p, FillRule::Winding, base, None);
            }
        }
        let st = Stroke { width: 1.2, line_join: LineJoin::Round, ..Default::default() };
        pm.stroke_path(&star, &paint([0x3A, 0x3F, 0x6E], 0.18 * mm * a), &st, base, None);
    }

    // orb and face move a little with the liquid
    let base = Transform::from_translate(face.0, face.1).post_concat(base);

    // orb
    if settled && plain && (lk.orb - 1.0).abs() < 0.004 {
        with_layers(pm.width(), u, |l| {
            let at = |f: f32| (pm.width() as i32 - l.orb.width() as i32) / 2 + (f * u).round() as i32;
            let (x, y) = (at(face.0), at(face.1));
            pm.draw_pixmap(x, y, l.orb.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        });
    } else {
        draw_orb(pm, ORB_R * lk.orb, base, a);
    }

    // eyes
    let ink = [0x0E, 0x0E, 0x12];
    let tt = t.clamp(0.0, 1.0);
    let ew = key3(tt, 9.0, 5.8, 5.8);
    let eh = key3(tt, 3.2, 10.0, 15.6) * lk.eye_h;
    let eh = (eh * (1.0 - 0.88 * lk.blink)).max(2.2);
    let dx = key3(tt, 9.5, 7.8, 7.8) * lk.orb;
    let (lx, ly) = lk.look;
    for sgn in [-1.0f32, 1.0] {
        let (cx, cy) = (sgn * dx + lx, -0.5 + ly);
        if lk.happy {
            let mut pb = PathBuilder::new();
            pb.move_to(cx - 5.0, cy + 4.0);
            pb.quad_to(cx, cy - 10.0, cx + 5.0, cy + 4.0);
            let p = pb.finish().unwrap();
            let st = Stroke { width: 3.2, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
            pm.stroke_path(&p, &paint([0x14, 0x24, 0x6E], 0.22 * a), &st, Transform::from_translate(0.0, 1.2).post_concat(base), None);
            pm.stroke_path(&p, &paint(ink, a), &st, base, None);
        } else {
            let rr = (ew.min(eh)) / 2.0;
            let path = crate::overlay::rounded_rect(cx - ew / 2.0, cy - eh / 2.0, ew, eh, rr);
            pm.fill_path(&path, &paint([0x14, 0x24, 0x6E], 0.22 * a), FillRule::Winding, Transform::from_translate(0.0, 1.2).post_concat(base), None);
            pm.fill_path(&path, &paint(ink, a), FillRule::Winding, base, None);
        }
    }
}

// ---- window thread ----

fn ease_out_back(p: f32) -> f32 {
    let c1 = 1.25f32;
    let c3 = c1 + 1.0;
    let x = p - 1.0;
    1.0 + c3 * x * x * x + c1 * x * x
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
}

#[derive(Clone, Copy)]
struct Seg {
    from: f32,
    to: f32,
    t0: f32,
    dur: f32,
    kind: u8, // 0 out-back, 1 out-cubic, 2 in-quad
}

impl Seg {
    fn at(&self, now: f32) -> (f32, bool) {
        if self.dur <= 0.0 {
            return (self.to, true);
        }
        if now < self.t0 {
            return (self.from, false);
        }
        let p = ((now - self.t0) / self.dur).clamp(0.0, 1.0);
        let e = match self.kind {
            0 => ease_out_back(p),
            1 => 1.0 - (1.0 - p).powi(3),
            _ => p * p,
        };
        (lerp(self.from, self.to, e), p >= 1.0)
    }
}

/// Open/close timeline: `s` is the whole-logo scale (0..1), `t` the morph (orb -> star).
/// Open: scale 0 -> 1 (ease-out, ~200 ms), morph starts slightly before the scale ends.
/// Close: morph 1 -> 0, then scale 1 -> 0 (ease-in), slightly overlapped. Retargeting continues from
/// the current values, so toggling mid-way never jumps.
pub struct Timeline {
    pub t: f32,
    pub s: f32,
    pub alpha: f32,
    want: bool,
    red: bool,
    tseg: Option<Seg>,
    sseg: Option<Seg>,
    fade_to: f32,
}

const SCALE_DUR: f32 = 0.2;
const OVERLAP: f32 = 0.05;

impl Timeline {
    pub fn new() -> Self {
        Timeline { t: 0.0, s: 0.0, alpha: 1.0, want: false, red: false, tseg: None, sseg: None, fade_to: 0.0 }
    }
    pub fn open(&mut self, now: f32, red: bool) {
        self.want = true;
        self.red = red;
        if red {
            self.t = 1.0;
            self.s = 1.0;
            self.tseg = None;
            self.sseg = None;
            self.fade_to = 1.0;
            return;
        }
        self.alpha = 1.0;
        self.fade_to = 1.0;
        let sd = SCALE_DUR * (1.0 - self.s).max(0.0);
        self.sseg = (self.s < 0.999).then_some(Seg { from: self.s, to: 1.0, t0: now, dur: sd, kind: 1 });
        let td = 0.7 * (1.0 - self.t).max(0.3);
        let delay = (sd - OVERLAP).max(0.0);
        self.tseg = (self.t < 0.999).then_some(Seg { from: self.t, to: 1.0, t0: now + delay, dur: td, kind: 0 });
    }
    pub fn close(&mut self, now: f32, red: bool) {
        self.want = false;
        self.red = red;
        if red {
            self.tseg = None;
            self.sseg = None;
            self.fade_to = 0.0;
            return;
        }
        let td = 0.4 * self.t.max(0.0);
        self.tseg = (self.t > 0.001).then_some(Seg { from: self.t, to: 0.0, t0: now, dur: td, kind: 2 });
        let delay = if self.t > 0.001 { (td - OVERLAP).max(0.0) } else { 0.0 };
        self.sseg = (self.s > 0.001).then_some(Seg { from: self.s, to: 0.0, t0: now + delay, dur: SCALE_DUR * self.s, kind: 2 });
    }
    pub fn step(&mut self, now: f32, dt: f32) {
        if let Some(sg) = self.tseg {
            let (v, done) = sg.at(now);
            self.t = v;
            if done {
                self.t = sg.to;
                self.tseg = None;
            }
        }
        if let Some(sg) = self.sseg {
            let (v, done) = sg.at(now);
            self.s = v;
            if done {
                self.s = sg.to;
                self.sseg = None;
            }
        }
        if self.red {
            let d = dt / 0.15;
            self.alpha = if self.fade_to > self.alpha { (self.alpha + d).min(1.0) } else { (self.alpha - d).max(0.0) };
        }
    }
    pub fn hidden(&self) -> bool {
        !self.want && if self.red { self.alpha <= 0.0 } else { self.s <= 0.001 && self.sseg.is_none() }
    }
    pub fn active(&self) -> bool {
        self.tseg.is_some() || self.sseg.is_some()
    }
}

fn clamp_pos(pos: (i32, i32), size: i32, u: f32) -> (i32, i32) {
    unsafe {
        let m = ((WIN - STAR_FULL * 2.0) / 2.0 * u) as i32;
        let centre = POINT { x: pos.0 + size / 2, y: pos.1 + size / 2 };
        let mon = MonitorFromPoint(centre, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(mon, &mut mi).as_bool() {
            let r = mi.rcWork;
            let x = pos.0.clamp(r.left - m, (r.right - size + m).max(r.left - m));
            let y = pos.1.clamp(r.top - m, (r.bottom - size + m).max(r.top - m));
            return (x, y);
        }
    }
    pos
}

fn default_pos(size: i32, u: f32) -> (i32, i32) {
    unsafe {
        let mut r = RECT::default();
        let m = ((WIN - STAR_FULL * 2.0) / 2.0 * u) as i32;
        if SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut r as *mut RECT as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)).is_ok() {
            return (r.right - size + m - (16.0 * u) as i32, r.bottom - size + m - (12.0 * u) as i32);
        }
    }
    (100, 100)
}

fn run(sh: Arc<Shared>) -> anyhow::Result<()> {
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        let class = w!("BrianBubble");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: hinst.into(),
            lpszClassName: class,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let u = (GetDpiForSystem() as f32 / 96.0).max(1.0);
        let size = (WIN * u).ceil() as i32;
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class,
            w!("Brian bubble"),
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
        sh.hwnd.store(hwnd.0 as isize, Ordering::Relaxed);
        sh.size.store(size, Ordering::Relaxed);
        sh.half.store((STAR_FULL * 1.1 * u) as i32, Ordering::Relaxed);

        {
            let mut p = sh.pos.lock().unwrap();
            *p = if p.0 == i32::MIN { default_pos(size, u) } else { *p };
            *p = clamp_pos(*p, size, u);
        }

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
        sh.bits.store(bits as *mut u8, Ordering::Relaxed);
        let mut pm = Pixmap::new(size as u32, size as u32).ok_or_else(|| anyhow::anyhow!("pixmap"))?;

        let start = Instant::now();
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ start.elapsed().as_nanos() as u64 ^ std::process::id() as u64);
        let mut last = 0.0f32;
        let mut prev_want = false;
        let mut tl = Timeline::new();
        let mut shown = false;
        let mut drawn: Option<[i32; 17]> = None;
        let mut spin = 0.0f32;
        let mut spin_v = 0.0f32;
        let mut next_blink = 2.0 + rng.next() * 3.0;
        let mut blink_t0 = -10.0f32;
        let mut lv = 0.0f32;
        let mut liq = crate::liquid::Liquid::new();
        let mut look = (0.0f32, 0.0f32);
        let mut done_t0 = -10.0f32;
        let mut err_t0 = -10.0f32;

        'outer: loop {
            let frame_start = Instant::now();
            let now = start.elapsed().as_secs_f32();
            let dt = (now - last).clamp(0.0, 0.1);
            last = now;
            let red = sh.reduce.load(Ordering::Relaxed);

            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                if m.message == WM_QUIT {
                    break 'outer;
                }
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }

            // pending single click (waits out the double-click interval)
            {
                let mut pc = sh.pending_click.lock().unwrap();
                if let Some(t0) = *pc {
                    if t0.elapsed() >= Duration::from_millis(GetDoubleClickTime() as u64 + 40) {
                        *pc = None;
                        drop(pc);
                        sh.push(BubbleEvent::Click);
                    }
                }
            }

            // open / close
            let want = sh.want_open.load(Ordering::Relaxed);
            if want != prev_want {
                prev_want = want;
                if want { tl.open(now, red) } else { tl.close(now, red) }
            }
            tl.step(now, dt);
            let t = tl.t;
            let alpha = tl.alpha;

            if tl.hidden() {
                if shown {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                    shown = false;
                    sh.shown.store(false, Ordering::Relaxed);
                }
                std::thread::sleep(Duration::from_millis(40));
                continue;
            }

            // idle / state motion
            let state = sh.state.load(Ordering::Relaxed);
            let busy = state == BubbleState::Busy as u8;
            let listening = state == BubbleState::Listening as u8;
            let mut lk = Look { t, scale: tl.s, ..Default::default() };

                        if !red {
                let target_v = if busy { 90.0 } else { 0.0 };
                spin_v += (target_v - spin_v) * (1.0 - (-dt * 3.5).exp());
                spin += spin_v * dt;
                if !busy && spin_v < 6.0 {
                    let snap = (spin / 90.0).round() * 90.0;
                    spin += (snap - spin) * (1.0 - (-dt * 6.0).exp());
                }
                if spin > 3600.0 {
                    spin -= 3600.0;
                }
            } else {
                spin = 0.0;
                spin_v = 0.0;
            }
            lk.rot = spin;

            // blink
            if now >= next_blink {
                blink_t0 = now;
                next_blink = now + 3.0 + rng.next() * 3.0;
            }
            let bp = (now - blink_t0) / 0.12;
            if (0.0..1.0).contains(&bp) {
                lk.blink = (std::f32::consts::PI * bp).sin();
            }

            // the microphone is on without the talk key: its level, but not Brian's own voice from the speakers
            let standby = sh.listening.load(Ordering::Relaxed);
            let key_level = if listening { f32::from_bits(sh.level.load(Ordering::Relaxed)) } else { 0.0 };
            let heard = if standby && !red && !crate::tts::speaking_within(crate::tts::TAIL_MS) {
                standby_level(crate::audio::listening_level())
            } else {
                0.0
            };
            // with the key held during listening both hear the same voice: the louder one, so nothing drops
            let level = key_level.max(heard);

            // listening: orb breathes with the mic, eyes taller while the key is held
            lv += (level - lv) * (1.0 - (-dt * 14.0).exp());
            if listening {
                lk.eye_h = 1.12;
            }
            if listening || standby {
                if !red {
                    lk.orb = 1.0 + 0.10 * lv.clamp(0.0, 1.0);
                } else {
                    lk.orb = 1.0 + 0.03 * lv.clamp(0.0, 1.0);
                }
            }

            // liquid bubble while the key is held or Brian listens: the star melts into a blob that ripples with
            // the mic. During a job its waves turn calmly; they stay where they are afterwards (no jump back).
            let blob = listening || standby;
            liq.turn = (liq.turn + (0.5 * spin_v).to_radians() * dt).rem_euclid(std::f32::consts::TAU);
            liq.step(dt, blob, level, red);
            let shape = if liq.active() { Some(liq.shape(lk.rot.to_radians(), red)) } else { None };

            if state == BubbleState::Muted as u8 {
                lk.blink = 1.0;
            }
            if state == BubbleState::Speaking as u8 {
                lk.eye_h = 1.05;
                lk.orb = 1.0 + if red { 0.0 } else { 0.05 * ((now as f32) * 9.0).sin().abs() };
            }

            // eyes follow Brian's cursor while working
            let mut target_look = (0.0f32, 0.0f32);
            if busy && !red {
                if let Some((px, py)) = *sh.pointer.lock().unwrap() {
                    let pos = *sh.pos.lock().unwrap();
                    let (dx, dy) = ((px - pos.0 - size / 2) as f32, (py - pos.1 - size / 2) as f32);
                    let d = (dx * dx + dy * dy).sqrt().max(1.0);
                    let k = (d / (250.0 * u)).min(1.0) * 3.0 / d;
                    target_look = (dx * k, dy * k);
                }
            }
            look.0 += (target_look.0 - look.0) * (1.0 - (-dt * 10.0).exp());
            look.1 += (target_look.1 - look.1) * (1.0 - (-dt * 10.0).exp());
            lk.look = look;

            // done / error flashes
            match sh.flash.swap(0, Ordering::Relaxed) {
                1 => done_t0 = now,
                2 => err_t0 = now,
                _ => {}
            }
            let dp = (now - done_t0) / 0.5;
            if (0.0..1.0).contains(&dp) && !red {
                let sq = (-5.0 * dp).exp() * (std::f32::consts::TAU * 1.5 * dp).sin();
                lk.sq = (1.0 + 0.14 * sq, 1.0 - 0.14 * sq);
            }
            lk.happy = (now - done_t0) < 0.6 && now >= done_t0;
            let ep = (now - err_t0) / 0.4;
            if (0.0..1.0).contains(&ep) && !red {
                lk.off.0 += 6.0 * (ep * std::f32::consts::TAU * 3.0).sin() * (1.0 - ep);
            }


            let lively = listening
                || busy
                || state == BubbleState::Speaking as u8
                || tl.active()
                || liq.melting(blob)
                || level > SPEECH
                || liq.lvl.v > SPEECH
                || bp < 1.0
                || now - done_t0 < 0.7
                || now - err_t0 < 0.5
                || sh.drag.lock().unwrap().is_some();
            let period = frame_ms(shape.is_some(), lively);

            // standing still: no new picture (the liquid moves by itself unless Windows animations are off)
            let still = shape.is_none() || red;
            let liquid = if shape.is_some() { still_liquid(liq.lvl.v) } else { 0 };
            let key = frame_key(&lk, *sh.pos.lock().unwrap(), alpha, liquid);
            if shown && still && drawn == Some(key) {
                wait_ms(if shape.is_some() { QUIET_MS } else { 14 });
                continue;
            }
            drawn = still.then_some(key);

            render_with(&mut pm, &lk, u, shape.as_ref());
            let pos = *sh.pos.lock().unwrap();
            sh.cx.store(pos.0 + size / 2, Ordering::Relaxed);
            sh.cy.store(pos.1 + size / 2, Ordering::Relaxed);
            present(hwnd, (screen_dc, mem_dc), bits, &pm, pos, alpha);
            if !shown {
                if !sh.suppressed.load(Ordering::Relaxed) {
                    let _ = ShowWindow(hwnd, SW_SHOWNA);
                }
                shown = true;
                sh.shown.store(true, Ordering::Relaxed);
            }
            // ~60 fps while something moves quickly, a slow rate for the quiet liquid, the old idle cost for the star
            if shape.is_some() {
                wait_ms(period.saturating_sub(frame_start.elapsed().as_millis() as u64).max(1));
            } else {
                wait_ms(14);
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

/// Copy the picture into the window's bitmap and show it at `pos`.
unsafe fn present(hwnd: HWND, dc: (HDC, HDC), bits: *mut std::ffi::c_void, pm: &Pixmap, pos: (i32, i32), alpha: f32) {
    unsafe {
        let size = pm.width() as i32;
        let dst = std::slice::from_raw_parts_mut(bits as *mut u8, (size * size * 4) as usize);
        for (d, s) in dst.chunks_exact_mut(4).zip(pm.data().chunks_exact(4)) {
            d[0] = s[2];
            d[1] = s[1];
            d[2] = s[0];
            d[3] = s[3];
        }
        let dst_pt = POINT { x: pos.0, y: pos.1 };
        let src_pt = POINT { x: 0, y: 0 };
        let sz = SIZE { cx: size, cy: size };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: (alpha.clamp(0.0, 1.0) * 255.0) as u8,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let _ = UpdateLayeredWindow(hwnd, Some(dc.0), Some(&dst_pt), Some(&sz), Some(dc.1), Some(&src_pt), COLORREF(0), Some(&blend), ULW_ALPHA);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        let Some(sh) = GLOBAL.get() else { return DefWindowProcW(hwnd, msg, wp, lp) };
        match msg {
            WM_MOUSEACTIVATE => return LRESULT(3), // MA_NOACTIVATE
            WM_NCHITTEST => {
                let (x, y) = ((lp.0 & 0xFFFF) as i16 as i32, ((lp.0 >> 16) & 0xFFFF) as i16 as i32);
                let mut r = RECT::default();
                let _ = GetWindowRect(hwnd, &mut r);
                let (lx, ly) = (x - r.left, y - r.top);
                let size = sh.size.load(Ordering::Relaxed);
                let bits = sh.bits.load(Ordering::Relaxed);
                if bits.is_null() || lx < 0 || ly < 0 || lx >= size || ly >= size {
                    return LRESULT(-1); // HTTRANSPARENT
                }
                let a = *bits.add(((ly * size + lx) * 4 + 3) as usize);
                return if a >= 40 { LRESULT(1) } else { LRESULT(-1) };
            }
            WM_LBUTTONDOWN => {
                let mut p = POINT::default();
                let _ = GetCursorPos(&mut p);
                *sh.drag.lock().unwrap() = Some(Drag { start_cursor: p, start_pos: *sh.pos.lock().unwrap(), moved: false });
                SetCapture(hwnd);
                return LRESULT(0);
            }
            WM_MOUSEMOVE => {
                let mut d = sh.drag.lock().unwrap();
                if let Some(dr) = d.as_mut() {
                    let mut p = POINT::default();
                    let _ = GetCursorPos(&mut p);
                    let (dx, dy) = (p.x - dr.start_cursor.x, p.y - dr.start_cursor.y);
                    if dr.moved || dx * dx + dy * dy > 25 {
                        dr.moved = true;
                        *sh.pos.lock().unwrap() = (dr.start_pos.0 + dx, dr.start_pos.1 + dy);
                    }
                }
                return LRESULT(0);
            }
            WM_LBUTTONUP => {
                let _ = ReleaseCapture();
                let dr = sh.drag.lock().unwrap().take();
                if let Some(dr) = dr {
                    if dr.moved {
                        let size = sh.size.load(Ordering::Relaxed);
                        let u = (GetDpiForSystem() as f32 / 96.0).max(1.0);
                        let np = clamp_pos(*sh.pos.lock().unwrap(), size, u);
                        *sh.pos.lock().unwrap() = np;
                        sh.push(BubbleEvent::DragEnd(np.0, np.1));
                    } else {
                        let dct = Duration::from_millis(GetDoubleClickTime() as u64);
                        let mut lc = sh.last_click.lock().unwrap();
                        if lc.is_some_and(|t| t.elapsed() <= dct) {
                            *lc = None;
                            *sh.pending_click.lock().unwrap() = None;
                            drop(lc);
                            sh.push(BubbleEvent::DoubleClick);
                        } else {
                            *lc = Some(Instant::now());
                            *sh.pending_click.lock().unwrap() = Some(Instant::now());
                        }
                    }
                }
                return LRESULT(0);
            }
            WM_RBUTTONUP => {
                if let Ok(menu) = CreatePopupMenu() {
                    let _ = AppendMenuW(menu, MF_STRING, 1, w!("Open Brian"));
                    let label = if sh.listening.load(Ordering::Relaxed) { w!("End listening") } else { w!("Start listening") };
                    let _ = AppendMenuW(menu, MF_STRING, 5, label);
                    let _ = AppendMenuW(menu, MF_STRING, 2, w!("Hide bubble"));
                    let _ = AppendMenuW(menu, MF_STRING, 4, w!("Quit Brian"));
                    let mut p = POINT::default();
                    let _ = GetCursorPos(&mut p);
                    let _ = SetForegroundWindow(hwnd);
                    let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, p.x, p.y, Some(0), hwnd, None);
                    let _ = DestroyMenu(menu);
                    match cmd.0 {
                        1 => sh.push(BubbleEvent::OpenMain),
                        2 => sh.push(BubbleEvent::Hide),
                        5 => sh.push(BubbleEvent::ToggleListening),
                        4 => sh.push(BubbleEvent::Quit),
                        _ => {}
                    }
                }
                return LRESULT(0);
            }
            _ => {}
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

// ---- preview sheet ----

pub(crate) fn draw_text(pm: &mut Pixmap, font: &ab_glyph::FontVec, text: &str, x: f32, y: f32, size: f32) {
    use ab_glyph::{Font, PxScale, ScaleFont};
    let scale = PxScale::from(size);
    let sf = font.as_scaled(scale);
    let mut cx = x;
    let base = y + sf.ascent();
    let stride = pm.width() as usize;
    let h = pm.height() as i32;
    let data = pm.data_mut();
    for ch in text.chars() {
        let id = font.glyph_id(ch);
        let g = id.with_scale_and_position(scale, ab_glyph::point(cx, base));
        cx += sf.h_advance(id);
        if let Some(o) = font.outline_glyph(g) {
            let b = o.px_bounds();
            o.draw(|gx, gy, cov| {
                let (px, py) = (b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32);
                if px < 0 || py < 0 || px as usize >= stride || py >= h {
                    return;
                }
                let i = (py as usize * stride + px as usize) * 4;
                for k in 0..3 {
                    data[i + k] = (235.0 * cov + data[i + k] as f32 * (1.0 - cov)).min(255.0) as u8;
                }
            });
        }
    }
}

pub fn preview(path: &str) -> anyhow::Result<()> {
    let u = 1.5f32;
    let cell = (WIN * u).ceil() as u32;
    let cols = 4u32;
    let rows = 3u32;
    let lab_h = 28u32;
    let u2 = 0.75f32;
    let c2 = (WIN * u2).ceil() as u32;
    let strip_h = c2 + lab_h;
    let mut out = Pixmap::new((cell * cols).max(c2 * 8), (cell + lab_h) * rows + strip_h * 2).ok_or_else(|| anyhow::anyhow!("pixmap"))?;
    out.fill(Color::from_rgba8(0x3D, 0x3D, 0x3D, 255));
    let font = load_font();
    let frames: Vec<(String, Look)> = vec![
        ("t = 0".into(), Look { t: 0.0, ..Default::default() }),
        ("t = 0.25".into(), Look { t: 0.25, ..Default::default() }),
        ("t = 0.5".into(), Look { t: 0.5, ..Default::default() }),
        ("t = 0.75".into(), Look { t: 0.75, ..Default::default() }),
        ("t = 1".into(), Look { t: 1.0, ..Default::default() }),
        ("blink".into(), Look { t: 1.0, blink: 1.0, ..Default::default() }),
        ("listening".into(), Look { t: 1.0, orb: 1.08, eye_h: 1.12, ..Default::default() }),
        ("done".into(), Look { t: 1.0, happy: true, sq: (1.1, 0.9), ..Default::default() }),
        ("hands-free".into(), Look::default()),
    ];
    let mut cellpm = Pixmap::new(cell, cell).unwrap();
    for (i, (name, lk)) in frames.iter().enumerate() {
        let mut liq = crate::liquid::Liquid::new();
        liq.m = 1.0;
        let shape = (name == "hands-free").then(|| liq.shape(0.0, false));
        render_with(&mut cellpm, lk, u, shape.as_ref());
        let (cx, cy) = ((i as u32 % cols) * cell, (i as u32 / cols) * (cell + lab_h));
        out.draw_pixmap(cx as i32, cy as i32, cellpm.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        if let Some(f) = &font {
            draw_text(&mut out, f, name, cx as f32 + 10.0, (cy + cell) as f32 + 4.0, 16.0);
        }
    }
    // open / close strips through the real timeline
    let mut strip = Pixmap::new(c2, c2).unwrap();
    for (si, opening) in [true, false].into_iter().enumerate() {
        let mut tl = Timeline::new();
        if !opening {
            tl.t = 1.0;
            tl.s = 1.0;
            tl.open(0.0, false);
        }
        let total = if opening { SCALE_DUR + 0.7 - OVERLAP } else { 0.4 + SCALE_DUR - OVERLAP };
        if opening { tl.open(0.0, false) } else { tl.close(0.0, false) }
        let y0 = (cell + lab_h) * rows + strip_h * si as u32;
        for k in 0..8 {
            let ms = total * 1000.0 * k as f32 / 7.0;
            tl.step(ms / 1000.0, 0.0);
            let lk = Look { t: tl.t, scale: tl.s, ..Default::default() };
            render(&mut strip, &lk, u2);
            let cx = k as u32 * c2;
            out.draw_pixmap(cx as i32, y0 as i32, strip.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
            if let Some(f) = &font {
                let name = format!("{} {} ms", if opening { "open" } else { "close" }, ms.round() as i32);
                draw_text(&mut out, f, &name, cx as f32 + 6.0, (y0 + c2) as f32 + 4.0, 14.0);
            }
        }
    }
    out.save_png(path).map_err(|e| anyhow::anyhow!("save png: {e}"))?;
    Ok(())
}

/// Centre of the bubble in screen px, if it is currently visible.
pub fn center() -> Option<(i32, i32)> {
    let sh = GLOBAL.get()?;
    if !sh.shown.load(Ordering::Relaxed) {
        return None;
    }
    Some((sh.cx.load(Ordering::Relaxed), sh.cy.load(Ordering::Relaxed)))
}

/// (centre x, centre y, half size) of the bubble in screen px while it is visible; the speech box follows it.
pub fn geometry() -> Option<(i32, i32, i32)> {
    let sh = GLOBAL.get()?;
    if !sh.shown.load(Ordering::Relaxed) {
        return None;
    }
    Some((sh.cx.load(Ordering::Relaxed), sh.cy.load(Ordering::Relaxed), sh.half.load(Ordering::Relaxed)))
}

#[cfg(test)]
mod idle_tests {
    use super::*;
    #[test]
    fn a_still_bubble_is_not_redrawn_and_a_change_is() {
        let still = Look::default();
        let key = frame_key(&still, (10, 10), 1.0, 0);
        // what is left of an easing toward rest is not a change
        assert_eq!(key, frame_key(&Look { look: (1e-6, -1e-6), rot: 0.001, ..Default::default() }, (10, 10), 1.0, 0));
        for moved in [Look { blink: 0.5, ..Default::default() }, Look { rot: 2.0, ..Default::default() }, Look { happy: true, ..Default::default() }] {
            assert_ne!(key, frame_key(&moved, (10, 10), 1.0, 0));
        }
        assert_ne!(key, frame_key(&still, (11, 10), 1.0, 0));
        assert_ne!(key, frame_key(&still, (10, 10), 0.5, 0));
        assert_ne!(key, frame_key(&still, (10, 10), 1.0, still_liquid(0.0)));
    }

    fn blob(level: f32) -> crate::liquid::Liquid {
        let mut l = crate::liquid::Liquid::new();
        for _ in 0..120 {
            l.step(0.016, true, level, false);
        }
        l
    }

    #[test]
    fn listening_draws_nothing_around_the_body() {
        let u = 1.5f32;
        let size = (WIN * u).ceil() as u32;
        let mut pm = Pixmap::new(size, size).unwrap();
        for level in [0.0, 1.0] {
            let shape = blob(level).shape(0.0, false);
            render_with(&mut pm, &Look::default(), u, Some(&shape));
            let body = shape.radii.iter().cloned().fold(0.0, f32::max);
            for y in 0..size {
                for x in 0..size {
                    let d = (x as f32 + 0.5 - size as f32 / 2.0).hypot(y as f32 + 0.5 - size as f32 / 2.0) / u;
                    let p = pm.pixel(x, y).unwrap();
                    // beyond the edge only the soft shadow (it falls 5 px low), and nothing at all further out
                    if d > body + 4.0 {
                        assert!(p.alpha() < 100 && p.blue() < 40, "something at {d}: {p:?}");
                    }
                    if d > body + 18.0 {
                        assert_eq!(p.alpha(), 0, "at {d}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_blob_while_listening_and_the_star_after_it() {
        let mut l = blob(0.0);
        assert!(!l.melting(true) && l.active());
        let r = l.shape(0.0, false).radii;
        let (lo, hi) = r.iter().fold((f32::MAX, 0.0f32), |a, v| (a.0.min(*v), a.1.max(*v)));
        assert!(hi - lo < 16.0, "a blob, no tips: {lo} {hi}");
        l.step(0.016, false, 0.0, false);
        assert!(l.melting(false));
        for _ in 0..200 {
            l.step(0.016, false, 0.0, false);
        }
        assert!(!l.active(), "back to the plain star");
    }

    #[test]
    fn the_quiet_blob_is_drawn_slowly_and_anything_lively_fast() {
        assert_eq!(frame_ms(true, false), QUIET_MS);
        assert_eq!(frame_ms(true, true), FAST_MS);
        assert_eq!(frame_ms(false, false), FAST_MS);
        assert!(QUIET_MS >= 33, "30 frames a second or less while quiet");
        // the hum of a room is silence, speech is not
        assert_eq!(standby_level(0.008), 0.0);
        assert!(standby_level(0.05) > SPEECH);
        assert_eq!(standby_level(1.0), 1.0);
    }

    /// CPU time of one thread doing the bubble's work at its own pace, per second. No window is shown.
    #[test]
    #[ignore]
    fn cpu_of_the_bubble_thread() {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentThread() -> isize;
            fn QueryThreadCycleTime(thread: isize, cycles: *mut u64) -> i32;
        }
        fn cycles() -> u64 {
            let mut c = 0;
            unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut c) };
            c
        }
        // cycles per millisecond, from a short busy spin (GetThreadTimes is too coarse for timed frames)
        let (c0, t0) = (cycles(), Instant::now());
        while t0.elapsed().as_millis() < 300 {}
        let per_ms = (cycles() - c0) as f64 / (t0.elapsed().as_secs_f64() * 1000.0);
        let secs: f32 = std::env::var("CPU_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(10.0);
        for u in [1.0f32, 1.5] {
            unsafe {
                let size = (WIN * u).ceil() as i32;
                let hwnd = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("STATIC"), w!("cpu test"), WS_POPUP, 0, 0, size, size, None, None, None, None).unwrap();
                let screen_dc = GetDC(None);
                let mem_dc = CreateCompatibleDC(Some(screen_dc));
                let mut bi = BITMAPINFO::default();
                bi.bmiHeader = BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: size, biHeight: -size, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() };
                let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
                let bmp = CreateDIBSection(Some(mem_dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
                let old = SelectObject(mem_dc, bmp.into());
                let mut pm = Pixmap::new(size as u32, size as u32).unwrap();
                for (name, listen, speech) in [("idle star", false, false), ("quiet listening", true, false), ("speech", true, true)] {
                    let mut liq = crate::liquid::Liquid::new();
                    if listen {
                        liq = blob(0.0);
                    }
                    let (c0, start) = (cycles(), Instant::now());
                    let (mut last, mut frames, mut drawn) = (0.0f32, 0u32, None);
                    while start.elapsed().as_secs_f32() < secs {
                        let frame = Instant::now();
                        // pump as the window loop does, or the wait would return at once
                        let mut m = MSG::default();
                        while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                            DispatchMessageW(&m);
                        }
                        let now = start.elapsed().as_secs_f32();
                        let dt = now - last;
                        last = now;
                        let level = if speech { crate::liquid_preview::speech_level(now % 4.5) } else { 0.0 };
                        liq.step(dt, listen, level, false);
                        let shape = liq.active().then(|| liq.shape(0.0, false));
                        // a blink every four seconds, as in the window
                        let bp = (now % 4.0) / 0.12;
                        let lk = Look { blink: if bp < 1.0 { (std::f32::consts::PI * bp).sin() } else { 0.0 }, ..Default::default() };
                        let lively = liq.melting(listen) || level > SPEECH || liq.lvl.v > SPEECH || bp < 1.0;
                        let key = frame_key(&lk, (0, 0), 1.0, 0);
                        if shape.is_none() && drawn == Some(key) {
                            wait_ms(14);
                            continue;
                        }
                        drawn = shape.is_none().then_some(key);
                        render_with(&mut pm, &lk, u, shape.as_ref());
                        present(hwnd, (screen_dc, mem_dc), bits, &pm, (0, 0), 1.0);
                        frames += 1;
                        if shape.is_some() {
                            wait_ms(frame_ms(true, lively).saturating_sub(frame.elapsed().as_millis() as u64).max(1));
                        } else {
                            wait_ms(14);
                        }
                    }
                    let wall = start.elapsed().as_secs_f64();
                    let cpu = (cycles() - c0) as f64 / per_ms;
                    println!("{:.0}% {name}: {:.1} ms CPU per second ({:.2}% of one core), {:.1} frames/s", u * 100.0, cpu / wall, cpu / wall / 10.0, frames as f64 / wall);
                }
                SelectObject(mem_dc, old);
                let _ = DeleteObject(bmp.into());
                let _ = DeleteDC(mem_dc);
                ReleaseDC(None, screen_dc);
                let _ = DestroyWindow(hwnd);
            }
        }
    }

    #[test]
    #[ignore]
    fn time_one_bubble_frame() {
        let size = WIN.ceil() as u32;
        let mut pm = Pixmap::new(size, size).unwrap();
        let t = std::time::Instant::now();
        for _ in 0..2000 {
            render_with(&mut pm, &Look::default(), 1.0, None);
        }
        println!("one frame at 100%: {:.3} ms ({size} px)", t.elapsed().as_secs_f64() / 2.0);
    }
}
