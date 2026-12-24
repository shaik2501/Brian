//! The real drawing board: Windows 11 Paint (tools and colours through UI Automation, strokes with the real mouse)
//! or, for another drawing app, the area the model names. Every stroke is checked first: same window, in front,
//! not covered, not moved; Escape and Stop release the button at once.
use crate::draw::{self, Colour, Rect, Style};
use crate::draw_run::{self, Board, Halt, Report};
use crate::{apps, input, screen, userinput, winlist};
use image::RgbImage;
use std::thread::sleep;
use std::time::{Duration, Instant};
use windows::core::BSTR;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Accessibility::*;

/// The colours of Paint's own palette, by the names its swatches have.
const PALETTE: [(&str, Colour); 20] = [
    ("Black", [0, 0, 0]), ("Grey 50%", [127, 127, 127]), ("Dark red", [136, 0, 21]), ("Red", [237, 28, 36]), ("Orange", [255, 127, 39]),
    ("Yellow", [255, 242, 0]), ("Green", [34, 177, 76]), ("Turquoise", [0, 162, 232]), ("Indigo", [63, 72, 204]), ("Purple", [163, 73, 164]),
    ("White", [255, 255, 255]), ("Grey 25%", [195, 195, 195]), ("Brown", [185, 122, 87]), ("Rose", [255, 174, 201]), ("Gold", [255, 201, 14]),
    ("Light yellow", [239, 228, 176]), ("Lime", [181, 230, 29]), ("Light turquoise", [153, 217, 234]), ("Blue-grey", [112, 146, 190]), ("Lavender", [200, 191, 231]),
];

fn nearest_palette(c: Colour) -> (&'static str, Colour) {
    let want = draw::lab(c);
    *PALETTE.iter().min_by(|a, b| draw::delta(draw::lab(a.1), want).total_cmp(&draw::delta(draw::lab(b.1), want))).unwrap()
}

/// A swatch name compared: "Gray-50%" and "Grey 50%" are the same.
fn plain_name(n: &str) -> String {
    n.to_lowercase().replace("gray", "grey").chars().filter(|c| c.is_alphanumeric()).collect()
}

// ---- the mouse ----

pub trait Mouse {
    fn to(&mut self, x: i32, y: i32) -> Result<(), String>;
    fn button(&mut self, down: bool) -> Result<(), String>;
}

struct RealMouse;

impl Mouse for RealMouse {
    fn to(&mut self, x: i32, y: i32) -> Result<(), String> {
        input::pointer(x, y).map_err(|e| e.to_string())
    }
    fn button(&mut self, down: bool) -> Result<(), String> {
        input::left_button(down).map_err(|e| e.to_string())
    }
}

/// The pressed button: released when this goes away, also on an early return and on a panic.
struct Pen<'a, M: Mouse>(&'a mut M);

impl<M: Mouse> Drop for Pen<'_, M> {
    fn drop(&mut self) {
        if self.0.button(false).is_err() {
            let _ = self.0.button(false);
        }
    }
}

/// Press at the first point, move along the others, release. `keep` is asked before the press and before every
/// move: Ok(false) = the user used the mouse (the stroke is to be made again), Err = stop.
pub fn drag_path<M: Mouse>(m: &mut M, pts: &[(i32, i32)], keep: &mut dyn FnMut() -> Result<bool, Halt>) -> Result<bool, Halt> {
    let Some(first) = pts.first() else { return Ok(true) };
    if !keep()? {
        return Ok(false);
    }
    m.to(first.0, first.1).map_err(Halt::Failed)?;
    sleep(Duration::from_millis(2));
    let pen = Pen(m);
    pen.0.button(true).map_err(Halt::Failed)?;
    sleep(Duration::from_millis(4));
    for s in pts.windows(2) {
        let (dx, dy) = (s[1].0 - s[0].0, s[1].1 - s[0].1);
        let steps = ((dx.abs().max(dy.abs()) + draw::POINT_PX - 1) / draw::POINT_PX).max(1);
        for i in 1..=steps {
            if !keep()? {
                return Ok(false);
            }
            pen.0.to(s[0].0 + dx * i / steps, s[0].1 + dy * i / steps).map_err(Halt::Failed)?;
            sleep(Duration::from_millis(draw::POINT_MS));
        }
    }
    sleep(Duration::from_millis(4));
    drop(pen);
    sleep(Duration::from_millis(2));
    Ok(true)
}

fn escape_down() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    unsafe { (GetAsyncKeyState(0x1B) as u16) & 0x8000 != 0 }
}

// ---- Paint's controls ----

fn elements(hwnd: isize) -> Vec<(i32, String, IUIAutomationElement)> {
    let Ok(a) = crate::uia::auto() else { return Vec::new() };
    unsafe {
        let Ok(root) = a.ElementFromHandle(HWND(hwnd as *mut _)) else { return Vec::new() };
        let Ok(all) = a.CreateTrueCondition() else { return Vec::new() };
        let Ok(found) = root.FindAll(TreeScope_Descendants, &all) else { return Vec::new() };
        (0..found.Length().unwrap_or(0))
            .filter_map(|i| found.GetElement(i).ok())
            .map(|e| (e.CurrentControlType().map_or(0, |c| c.0), e.CurrentName().map(|b| String::from_utf16_lossy(&b)).unwrap_or_default(), e))
            .collect()
    }
}

const EDIT: i32 = 50004;
const SLIDER: i32 = 50015;

/// Invoke, select or toggle; never a real click.
fn press(e: &IUIAutomationElement) -> bool {
    unsafe {
        if let Ok(p) = e.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) {
            if p.Invoke().is_ok() {
                return true;
            }
        }
        if let Ok(p) = e.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId) {
            if p.Select().is_ok() {
                return true;
            }
        }
        e.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId).is_ok_and(|p| p.Toggle().is_ok())
    }
}

fn write(e: &IUIAutomationElement, text: &str) -> bool {
    unsafe {
        let _ = e.SetFocus();
        e.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId).is_ok_and(|p| p.SetValue(&BSTR::from(text)).is_ok())
    }
}

fn button(hwnd: isize, name: &dyn Fn(&str) -> bool) -> Option<IUIAutomationElement> {
    elements(hwnd).into_iter().find(|(_, n, e)| name(&n.to_lowercase()) && unsafe { e.CurrentIsEnabled().is_ok_and(|b| b.as_bool()) }).map(|x| x.2)
}

fn choose_exact(hwnd: isize, c: Colour) -> Result<(), String> {
    let open = button(hwnd, &|n| n.starts_with("edit colo") || n.starts_with("add a colo") || n.starts_with("more colo")).ok_or("there is no Edit colours button")?;
    if !press(&open) {
        return Err("Edit colours could not be opened".into());
    }
    let t = Instant::now();
    let set = loop {
        sleep(Duration::from_millis(120));
        let edits: Vec<(String, IUIAutomationElement)> = elements(hwnd).into_iter().filter(|x| x.0 == EDIT).map(|x| (x.1.to_lowercase(), x.2)).collect();
        if let Some(hex) = edits.iter().find(|x| x.0.contains("hex")) {
            break write(&hex.1, &format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2]));
        }
        let rgb: Vec<Option<&(String, IUIAutomationElement)>> = ["red", "green", "blue"].iter().map(|w| edits.iter().find(|x| x.0.starts_with(w))).collect();
        if rgb.iter().all(Option::is_some) {
            break rgb.iter().zip(c).all(|(e, v)| write(&e.unwrap().1, &v.to_string()));
        }
        if t.elapsed() > Duration::from_millis(2500) {
            break false;
        }
    };
    sleep(Duration::from_millis(100));
    // Escape is Brian's stop key: the dialog is only ever left by its own buttons
    let name = if set { "ok" } else { "cancel" };
    let done = button(hwnd, &|n| n == name).is_some_and(|b| press(&b));
    sleep(Duration::from_millis(250));
    if set && done { Ok(()) } else { Err("the colour fields could not be filled in".into()) }
}

// ---- the board ----

pub struct PaintBoard<'a> {
    hwnd: isize,
    rect: (i32, i32, i32, i32),
    canvas: Rect,
    paint: bool,
    stop: &'a dyn Fn() -> bool,
    gate: &'a mut dyn FnMut() -> Result<(), Halt>,
    progress: &'a mut dyn FnMut(u32),
    /// Brian's own bubble and box, hidden while they lie on the canvas
    hidden: Vec<Box<dyn std::any::Any>>,
}

impl PaintBoard<'_> {
    fn same_window(&self) -> Result<(), Halt> {
        if (self.stop)() || escape_down() {
            return Err(Halt::Stopped);
        }
        if !winlist::exists(self.hwnd) {
            return Err(Halt::Changed("the drawing window was closed".into()));
        }
        if winlist::root(apps::fg().0 as isize) != self.hwnd {
            return Err(Halt::Changed("another window came to the front".into()));
        }
        if winlist::rect_of(self.hwnd) != self.rect {
            return Err(Halt::Changed("the drawing window was moved or resized".into()));
        }
        Ok(())
    }

    /// Nothing but the drawing window under this point.
    fn uncovered(&mut self, x: i32, y: i32) -> Result<(), Halt> {
        if let Some(g) = crate::bubble::hide_if_over(x, y) {
            self.hidden.push(Box::new(g));
        }
        if let Some(g) = crate::speech::hide_if_over(x, y) {
            self.hidden.push(Box::new(g));
        }
        if apps::root_at_point(x, y) != self.hwnd || !crate::screenlock::allows_point(x, y) {
            return Err(Halt::Changed("something covers the drawing window".into()));
        }
        Ok(())
    }
}

impl Board for PaintBoard<'_> {
    fn ready(&mut self) -> Result<(), Halt> {
        (self.gate)()?;
        self.same_window()
    }

    fn select_tool(&mut self, n: u32) -> bool {
        if !self.paint {
            return n == 0;
        }
        let want = if n == 0 { "brush" } else { "pencil" };
        let done = button(self.hwnd, &|name| name.starts_with(want)).is_some_and(|b| press(&b));
        sleep(Duration::from_millis(200));
        done
    }

    fn set_size(&mut self, units: u32) -> Result<(), String> {
        if !self.paint {
            return Err("unknown app".into());
        }
        let slider = elements(self.hwnd).into_iter().filter(|x| x.0 == SLIDER && !["zoom", "opacity"].iter().any(|w| x.1.to_lowercase().contains(w))).max_by_key(|x| x.1.to_lowercase().contains("size")).ok_or("there is no size slider")?.2;
        unsafe {
            let p = slider.GetCurrentPatternAs::<IUIAutomationRangeValuePattern>(UIA_RangeValuePatternId).map_err(|_| "the size slider cannot be set")?;
            let (lo, hi) = (p.CurrentMinimum().unwrap_or(1.0), p.CurrentMaximum().unwrap_or(50.0));
            let want = (units as f64).clamp(lo, hi);
            p.SetValue(want).map_err(|e| format!("size: {e}"))?;
            sleep(Duration::from_millis(120));
            let now = p.CurrentValue().unwrap_or(-1.0);
            if (now - want).abs() > 1.0 {
                return Err(format!("the size stayed at {now}"));
            }
        }
        Ok(())
    }

    fn set_colour(&mut self, c: Colour, palette: bool) -> Result<Colour, String> {
        if !self.paint {
            return Err("unknown app".into());
        }
        if !palette {
            return choose_exact(self.hwnd, c).map(|()| c);
        }
        let (name, colour) = nearest_palette(c);
        let want = plain_name(name);
        let swatch = elements(self.hwnd).into_iter().find(|x| plain_name(&x.1) == want).ok_or_else(|| format!("the palette colour {name} was not found"))?;
        let done = press(&swatch.2);
        sleep(Duration::from_millis(150));
        if done { Ok(colour) } else { Err(format!("the palette colour {name} could not be chosen")) }
    }

    fn stroke(&mut self, pts: &[(i32, i32)]) -> Result<bool, Halt> {
        self.same_window()?;
        let (cx, cy) = (self.canvas.x, self.canvas.y);
        let screen: Vec<(i32, i32)> = pts.iter().map(|p| (p.0 + cx, p.1 + cy)).collect();
        for s in screen.windows(2) {
            let n = ((s[1].0 - s[0].0).abs().max((s[1].1 - s[0].1).abs()) / 24).max(1);
            for i in 0..=n {
                self.uncovered(s[0].0 + (s[1].0 - s[0].0) * i / n, s[0].1 + (s[1].1 - s[0].1) * i / n)?;
            }
        }
        let since = Instant::now();
        let (hwnd, stop) = (self.hwnd, self.stop);
        let mut keep = || {
            if stop() || escape_down() {
                Err(Halt::Stopped)
            } else if winlist::root(apps::fg().0 as isize) != hwnd {
                Err(Halt::Changed("another window came to the front".into()))
            } else {
                Ok(userinput::last_any_input().is_none_or(|t| t <= since))
            }
        };
        drag_path(&mut RealMouse, &screen, &mut keep)
    }

    fn capture(&mut self) -> Result<RgbImage, Halt> {
        self.same_window()?;
        // the pointer out of the way, so that no brush outline is in the picture
        input::pointer(self.canvas.x - 14, self.canvas.y - 14).map_err(|e| Halt::Failed(e.to_string()))?;
        sleep(Duration::from_millis(300));
        let c = self.canvas;
        let shot = screen::region((c.x, c.y, c.x + c.w, c.y + c.h)).map_err(|e| Halt::Failed(e.to_string()))?;
        Ok(image::DynamicImage::ImageRgba8(shot).to_rgb8())
    }

    fn undo(&mut self) -> Result<(), Halt> {
        self.same_window()?;
        input::press_keys("ctrl+z").map_err(|e| Halt::Failed(e.to_string()))?;
        sleep(Duration::from_millis(300));
        Ok(())
    }

    fn progress(&mut self, percent: u32) {
        (self.progress)(percent)
    }
}

fn visible_rect(hwnd: isize) -> (i32, i32, i32, i32) {
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
    let mut r = windows::Win32::Foundation::RECT::default();
    let ok = unsafe { DwmGetWindowAttribute(HWND(hwnd as *mut _), DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as *mut _, std::mem::size_of_val(&r) as u32) }.is_ok();
    if ok { (r.left, r.top, r.right, r.bottom) } else { winlist::rect_of(hwnd) }
}

const USED: &str = "not drawn: the canvas is not empty (or not fully visible), and Brian never draws over a drawing. Ask the user (ask_user) to open a new empty canvas or Paint window; never discard an unsaved drawing";

/// The part of the canvas to draw on, in a picture of the Paint window: the largest pure white rectangle that is
/// right of the floating size and opacity sliders and clear of the toolbar, scroll bars and status bar. The canvas
/// may be larger than the view. Strokes stay inside this rectangle, so nothing that is drawn is ever painted over.
/// `scale`: the window's display scale.
fn canvas_in(shot: &RgbImage, scale: f32) -> Result<Rect, String> {
    let s = |v: f32| (v * scale).round() as i32;
    let (w, h) = (shot.width() as i32, shot.height() as i32);
    let within = Rect { x: s(70.0), y: h / 10, w: w - s(70.0) - s(24.0), h: h - h / 10 - s(44.0) };
    let white = draw::largest_white(shot, within).ok_or(USED)?;
    // an empty canvas leaves most of the window white; a drawing or an opened picture does not
    if white.w * 10 < w * 3 || white.h * 10 < h * 4 {
        return Err(USED.into());
    }
    Ok(Rect { x: white.x + 6, y: white.y + 6, w: white.w - 12, h: white.h - 12 })
}

/// A new Paint window nothing was done in yet: not a saved or opened picture, and nothing to undo.
fn untouched(hwnd: isize) -> bool {
    let title = apps::title_of(HWND(hwnd as *mut _)).to_lowercase();
    title.starts_with("untitled") && button(hwnd, &|n| n == "undo" || n.starts_with("undo (")).is_none()
}

/// The empty drawing area (screen pixels) of the window.
fn find_canvas(hwnd: isize, paint: bool, area: Option<(i32, i32, i32, i32)>) -> Result<Rect, String> {
    let v = visible_rect(hwnd);
    let shot = image::DynamicImage::ImageRgba8(screen::region(v).map_err(|e| e.to_string())?).to_rgb8();
    if paint {
        if !untouched(hwnd) {
            return Err(USED.into());
        }
        let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(HWND(hwnd as *mut _)) };
        let c = canvas_in(&shot, (dpi.max(96) as f32) / 96.0)?;
        return Ok(Rect { x: c.x + v.0, y: c.y + v.1, ..c });
    }
    let a = area.ok_or("not drawn: give the empty drawing area of this app as x1, y1, x2, y2")?;
    let r = Rect { x: a.0.max(v.0), y: a.1.max(v.1), w: a.2.min(v.2) - a.0.max(v.0), h: a.3.min(v.3) - a.1.max(v.1) };
    if r.w < 120 || r.h < 120 {
        return Err("not drawn: that drawing area is too small".into());
    }
    let (share, main) = draw::painted_share(&shot, Rect { x: r.x - v.0, y: r.y - v.1, ..r });
    if share > 0.005 || main.iter().any(|c| *c < 200) {
        return Err(USED.into());
    }
    Ok(r)
}

/// Draw the picture in the window `hwnd`, which is in front. `stop`: the Stop button; `gate`: waits while the user
/// uses the computer; `progress`: percent done.
#[allow(clippy::too_many_arguments)]
pub fn draw_in(hwnd: isize, picture: &RgbImage, style: Style, area: Option<(i32, i32, i32, i32)>, stop: &dyn Fn() -> bool, gate: &mut dyn FnMut() -> Result<(), Halt>, progress: &mut dyn FnMut(u32)) -> Result<Report, String> {
    let exe = apps::exe_of(HWND(hwnd as *mut _)).to_lowercase();
    let exe = exe.rsplit(['\\', '/']).next().unwrap_or("").to_string();
    if exe == "explorer.exe" || exe == "brian.exe" {
        return Err("not drawn: this is not a drawing app. Open Paint first (launch_app paint)".into());
    }
    let paint = exe == "mspaint.exe";
    let canvas = find_canvas(hwnd, paint, area)?;
    let mut cursor = windows::Win32::Foundation::POINT::default();
    let had = unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut cursor) }.is_ok();
    crate::runlog::line(&format!("draw: canvas {}x{}, {}", canvas.w, canvas.h, if paint { "Paint" } else { "another app" }));
    let mut board = PaintBoard { hwnd, rect: winlist::rect_of(hwnd), canvas, paint, stop, gate, progress, hidden: Vec::new() };
    let report = draw_run::draw_on(&mut board, (canvas.w, canvas.h), picture, style);
    drop(board);
    if had {
        let _ = input::move_to(cursor.x, cursor.y);
    }
    Ok(report)
}

#[cfg(test)]
#[path = "paint_tests.rs"]
mod tests;
