//! The real drawing board: Windows 11 Paint (tools and colours through UI Automation, strokes with the real mouse)
//! or, for another drawing app, the area the model names. Every stroke is checked first: same window, in front,
//! not covered, not moved; Escape and Stop release the button at once.
use crate::draw::{self, Colour, Rect, Style};
use crate::draw_run::{self, Board, Halt, Report};
use crate::{apps, input, screen, userinput, winlist};
use image::RgbImage;
use std::thread::sleep;
use std::time::{Duration, Instant};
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
    sleep(Duration::from_millis(6));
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
    sleep(Duration::from_millis(6));
    drop(pen);
    sleep(Duration::from_millis(6));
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

const BUTTON: i32 = 50000;
const RADIO: i32 = 50013;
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

/// Paint's controls, looked up once while no dialog is open: asking UI Automation for the window's elements while
/// "Edit colors" is open freezes Paint for good.
#[derive(Default)]
struct Tools {
    edit: Option<(i32, i32)>,
    color1: Option<(i32, i32)>,
    brush: Option<IUIAutomationElement>,
    pencil: Option<IUIAutomationElement>,
    size: Option<IUIAutomationElement>,
    swatches: Vec<(String, IUIAutomationElement)>,
    /// something was done in the window: Undo is enabled
    undo: bool,
}

fn centre(e: &IUIAutomationElement) -> Option<(i32, i32)> {
    let r = unsafe { e.CurrentBoundingRectangle().ok()? };
    (r.right > r.left).then_some(((r.left + r.right) / 2, (r.top + r.bottom) / 2))
}

/// What UI Automation says about one control.
struct Seen {
    kind: i32,
    name: String,
    id: String,
}

#[derive(Default, Debug, PartialEq)]
struct Picked {
    edit: Option<usize>,
    color1: Option<usize>,
    brush: Option<usize>,
    pencil: Option<usize>,
    size: Option<usize>,
    undo: Option<usize>,
}

/// Which of the window's controls are which: by AutomationId first, by kind and name second. "Brushes" is also the
/// name of a Group that can do nothing: only the RadioButton (or the split button's id) is the brush.
fn pick(seen: &[Seen]) -> Picked {
    let find = |f: &dyn Fn(&Seen, &str) -> bool| seen.iter().position(|e| f(e, &e.name.to_lowercase()));
    let by_id = |id: &str| seen.iter().position(|e| e.id == id);
    Picked {
        edit: find(&|e, n| e.kind == BUTTON && n.starts_with("edit colo")),
        color1: find(&|_, n| n.starts_with("color 1") || n.starts_with("colour 1")),
        brush: by_id("BrushesSplitButton").or_else(|| find(&|e, n| e.kind == RADIO && n.starts_with("brush"))),
        pencil: by_id("PencilTool").or_else(|| find(&|e, n| e.kind == BUTTON && n.starts_with("pencil"))),
        size: find(&|e, n| e.kind == SLIDER && n.contains("size")).or_else(|| find(&|e, n| e.kind == SLIDER && !n.contains("zoom") && !n.contains("opacity"))),
        undo: find(&|e, n| e.kind == BUTTON && (n == "undo" || n.starts_with("undo ("))),
    }
}

fn look_up(hwnd: isize) -> Tools {
    let all = elements(hwnd);
    let seen: Vec<Seen> = all.iter().map(|(kind, name, e)| Seen { kind: *kind, name: name.clone(), id: unsafe { e.CurrentAutomationId().map(|b| String::from_utf16_lossy(&b)).unwrap_or_default() } }).collect();
    let p = pick(&seen);
    let get = |i: Option<usize>| i.map(|i| all[i].2.clone());
    let palette: Vec<String> = PALETTE.iter().map(|p| plain_name(p.0)).collect();
    Tools {
        edit: get(p.edit).as_ref().and_then(centre),
        color1: get(p.color1).as_ref().and_then(centre),
        brush: get(p.brush),
        pencil: get(p.pencil),
        size: get(p.size),
        swatches: all.iter().filter(|x| palette.contains(&plain_name(&x.1))).map(|x| (plain_name(&x.1), x.2.clone())).collect(),
        undo: get(p.undo).is_some_and(|e| unsafe { e.CurrentIsEnabled().is_ok_and(|b| b.as_bool()) }),
    }
}

/// Choose a tool without ever invoking it (that opens the brush menu).
fn choose_tool(e: &IUIAutomationElement) -> bool {
    unsafe {
        if let Ok(p) = e.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId) {
            return p.CurrentIsSelected().is_ok_and(|b| b.as_bool()) || p.Select().is_ok();
        }
        e.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId).is_ok_and(|p| p.CurrentToggleState().is_ok_and(|s| s == ToggleState_On) || p.Toggle().is_ok())
    }
}

// ---- looking at the canvas ----

/// Where the pointer waits while the canvas is looked at (Paint paints the brush under it): right of the canvas
/// when there is room, else on the empty middle of the status bar.
fn park_point(v: (i32, i32, i32, i32), canvas: Option<Rect>, scale: f32) -> (i32, i32) {
    let s = |d: f32| (d * scale).round() as i32;
    match canvas {
        Some(c) if v.2 - (c.x + c.w) >= s(90.0) => ((c.x + c.w + v.2) / 2, (v.1 + v.3) / 2),
        _ => ((v.0 + v.2) / 2, v.3 - s(12.0)),
    }
}

/// A picture of the window with the pointer out of the way.
fn look(v: (i32, i32, i32, i32), canvas: Option<Rect>, scale: f32) -> Result<RgbImage, String> {
    let p = park_point(v, canvas, scale);
    input::pointer(p.0, p.1).map_err(|e| e.to_string())?;
    sleep(Duration::from_millis(80));
    window_shot(v)
}

// ---- Paint's brush ----

/// Line thickness measured at 100% zoom for sizes of the slider; between them it is interpolated.
const BRUSH: [(u32, u32); 7] = [(1, 2), (4, 5), (8, 9), (12, 13), (20, 21), (30, 38), (40, 55)];

fn brush_thickness(units: u32) -> f32 {
    let u = units.clamp(1, 40);
    let i = BRUSH.iter().position(|b| b.0 >= u).unwrap_or(BRUSH.len() - 1);
    let (hi, lo) = (BRUSH[i], BRUSH[i.saturating_sub(1)]);
    if hi.0 == lo.0 { hi.1 as f32 } else { lo.1 as f32 + (hi.1 - lo.1) as f32 * (u - lo.0) as f32 / (hi.0 - lo.0) as f32 }
}

// ---- Paint's dialogs: seen in the pixels, used by mouse and keys ----

fn window_shot(v: (i32, i32, i32, i32)) -> Result<RgbImage, String> {
    Ok(image::DynamicImage::ImageRgba8(screen::region(v).map_err(|e| e.to_string())?).to_rgb8())
}

/// The blue button of an open dialog (its OK): a wide, low patch of the accent colour that was not there before.
fn accent_button(before: &RgbImage, now: &RgbImage, scale: f32) -> Option<(i32, i32)> {
    let s = |v: f32| (v * scale) as u32;
    let accent = |x: u32, y: u32| {
        let (p, q) = (now.get_pixel(x, y).0, before.get_pixel(x, y).0);
        p[2] > 150 && p[2] as i32 - p[0] as i32 > 90 && (0..3).any(|i| p[i].abs_diff(q[i]) > 20)
    };
    // rows that hold a long run (the letters on the button make short holes)
    let (mut rows, mut best): (Vec<(u32, u32, u32)>, Option<(i32, i32)>) = (Vec::new(), None);
    for y in 0..=now.height() {
        let mut found = None;
        if y < now.height() {
            let (mut start, mut last) = (0, 0);
            let mut open = false;
            for x in 0..=now.width() {
                if x < now.width() && accent(x, y) {
                    if !open || x - last > s(44.0) {
                        start = x;
                        open = true;
                    }
                    last = x;
                }
                if open && (x == now.width() || x - last > s(44.0)) {
                    if (s(180.0)..=s(360.0)).contains(&(last - start)) {
                        found = Some((start, last));
                    }
                    open = false;
                }
            }
        }
        match found {
            Some((a, b)) => rows.push((y, a, b)),
            None => {
                if (s(16.0)..=s(48.0)).contains(&(rows.len() as u32)) && best.is_none() {
                    let m = rows[rows.len() / 2];
                    best = Some((((m.1 + m.2) / 2) as i32, m.0 as i32));
                }
                rows.clear();
            }
        }
    }
    best
}

/// A real click or key, only while the drawing window is in front.
fn in_front(hwnd: isize) -> Result<(), String> {
    if escape_down() || winlist::root(apps::fg().0 as isize) != hwnd { Err("the drawing window is not in front".into()) } else { Ok(()) }
}

fn click(hwnd: isize, p: (i32, i32)) -> Result<(), String> {
    in_front(hwnd)?;
    input::click(p.0, p.1, "left", 1).map_err(|e| e.to_string())
}

fn keys(hwnd: isize, k: &str) -> Result<(), String> {
    in_front(hwnd)?;
    input::press_keys(k).map_err(|e| e.to_string())
}

/// "Edit colors", the hex field, Enter; then the "Color 1" circle must show exactly that colour.
fn choose_exact(hwnd: isize, tools: &Tools, c: Colour, scale: f32) -> Result<(), String> {
    let (open, shown) = (tools.edit.ok_or("there is no Edit colours button")?, tools.color1.ok_or("Color 1 was not found")?);
    let has = |p: (i32, i32)| screen::region((p.0, p.1, p.0 + 1, p.1 + 1)).map(|i| i.get_pixel(0, 0).0).is_ok_and(|q| (0..3).all(|i| q[i].abs_diff(c[i]) <= 4));
    let v = visible_rect(hwnd);
    let s = |d: f32| (d * scale).round() as i32;
    let before = window_shot(v)?;
    click(hwnd, open)?;
    let t = Instant::now();
    let ok = loop {
        sleep(Duration::from_millis(40));
        if let Some(p) = accent_button(&before, &window_shot(v)?, scale) {
            break p;
        }
        if t.elapsed() > Duration::from_millis(2500) {
            return Err("the colour dialog did not show".into());
        }
    };
    sleep(Duration::from_millis(100));
    // the dialog's middle, from where its OK button is
    let mid = (v.0 + ok.0 + s(157.0), v.1 + ok.1 - s(283.0));
    click(hwnd, (mid.0 + s(117.0), mid.1 - s(239.0)))?;
    sleep(Duration::from_millis(60));
    keys(hwnd, "ctrl+a")?;
    sleep(Duration::from_millis(30));
    in_front(hwnd)?;
    input::type_text(&format!("{:02X}{:02X}{:02X}", c[0], c[1], c[2]), 12).map_err(|e| e.to_string())?;
    sleep(Duration::from_millis(80));
    keys(hwnd, "enter")?;
    let t = Instant::now();
    while accent_button(&before, &window_shot(v)?, scale).is_some() {
        if t.elapsed() > Duration::from_millis(1500) {
            // Escape is Brian's stop key: the dialog is left by its Cancel button
            click(hwnd, (mid.0 + s(155.0), mid.1 + s(283.0)))?;
            sleep(Duration::from_millis(400));
            return Err("the colour dialog did not close".into());
        }
        sleep(Duration::from_millis(40));
    }
    let t = Instant::now();
    while !has(shown) {
        if t.elapsed() > Duration::from_millis(1000) {
            return Err("the colour did not take".into());
        }
        sleep(Duration::from_millis(50));
    }
    Ok(())
}

/// The new size of an empty canvas: the picture's proportions, as large as what is visible of it.
fn wanted_size(picture: (u32, u32), view: Rect, scale: f32) -> (i32, i32) {
    let aspect = picture.0.max(1) as f32 / picture.1.max(1) as f32;
    let ten = |v: f32| (v / 10.0).floor() as i32 * 10;
    let (max_w, max_h) = (ten((view.w - (80.0 * scale) as i32) as f32).min(1700), ten((view.h + 4) as f32).min(1100));
    let w = ten(max_h as f32 * aspect);
    if w <= max_w { (w, max_h) } else { (max_w, ten(max_w as f32 / aspect)) }
}

/// Image Properties (ctrl+E) on the empty canvas: width and height, Enter. The dialog is found by its blue OK
/// button; nothing is clicked unless that is seen. Returns the canvas as it then shows (screen pixels) and the screen
/// pixels per canvas pixel.
fn resize_canvas(hwnd: isize, want: (i32, i32), scale: f32) -> Result<(Rect, f32), String> {
    let v = visible_rect(hwnd);
    let s = |d: f32| (d * scale).round() as i32;
    let before = window_shot(v)?;
    keys(hwnd, "ctrl+e")?;
    let t = Instant::now();
    let ok = loop {
        sleep(Duration::from_millis(100));
        if let Some(p) = accent_button(&before, &window_shot(v)?, scale) {
            break p;
        }
        if t.elapsed() > Duration::from_millis(2500) {
            return Err("the image size dialog did not show".into());
        }
    };
    // the dialog may still be sliding in: where the button rests
    sleep(Duration::from_millis(400));
    let ok = accent_button(&before, &window_shot(v)?, scale).unwrap_or(ok);
    let ok = (v.0 + ok.0, v.1 + ok.1);
    for (dx, value) in [(-37.0, want.0), (162.0, want.1)] {
        click(hwnd, (ok.0 + s(dx), ok.1 - s(83.0)))?;
        sleep(Duration::from_millis(120));
        keys(hwnd, "ctrl+a")?;
        sleep(Duration::from_millis(60));
        in_front(hwnd)?;
        input::type_text(&value.to_string(), 30).map_err(|e| e.to_string())?;
        sleep(Duration::from_millis(120));
    }
    keys(hwnd, "enter")?;
    sleep(Duration::from_millis(1600));
    let shot = look(v, None, scale)?;
    if accent_button(&before, &shot, scale).is_some() {
        click(hwnd, (ok.0 + s(252.0), ok.1))?;
        sleep(Duration::from_millis(500));
        return Err("the image size dialog did not close".into());
    }
    let white = shown_canvas(&shot, scale).ok_or("the resized canvas was not found")?;
    let zoom = white.w as f32 / want.0 as f32;
    let shape = (white.w as f32 / white.h as f32) / (want.0 as f32 / want.1 as f32);
    if !(0.93..1.08).contains(&shape) || !(0.2..4.0).contains(&zoom) {
        return Err("the canvas did not take the new size".into());
    }
    Ok((Rect { x: v.0 + white.x + 4, y: v.1 + white.y + 4, w: white.w - 8, h: white.h - 8 }, zoom))
}

/// The white of the canvas in a picture of the window, below the toolbar and above the status bar.
fn shown_canvas(shot: &RgbImage, scale: f32) -> Option<Rect> {
    let below = Rect { x: 0, y: shot.height() as i32 / 10, w: shot.width() as i32, h: shot.height() as i32 * 9 / 10 - (30.0 * scale) as i32 };
    draw::largest_white(shot, below)
}

/// A clean canvas that can be drawn on as it is: large enough to show a picture, not so large that Paint lags.
fn usable_as_it_is(white: Rect, scale: f32) -> bool {
    let s = |d: f32| (d * scale) as i32;
    white.w >= s(296.0) && white.h >= s(396.0) && white.w <= s(1710.0) && white.h <= s(1110.0)
}

// ---- the board ----

pub struct PaintBoard<'a> {
    hwnd: isize,
    rect: (i32, i32, i32, i32),
    canvas: Rect,
    paint: bool,
    tools: Tools,
    /// screen pixels per canvas pixel, known after the canvas was resized
    zoom: Option<f32>,
    scale: f32,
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
        let tool = if n == 0 { &self.tools.brush } else { &self.tools.pencil };
        let done = tool.as_ref().is_some_and(choose_tool);
        // Paint still paints with the old size for a moment
        sleep(Duration::from_millis(400));
        // the size slider shows only with a tool that has sizes
        if self.tools.size.is_none() {
            self.tools.size = look_up(self.hwnd).size;
        }
        done
    }

    fn set_size(&mut self, units: u32) -> Result<(), String> {
        if !self.paint {
            return Err("unknown app".into());
        }
        let slider = self.tools.size.as_ref().ok_or("there is no size slider")?;
        unsafe {
            let p = slider.GetCurrentPatternAs::<IUIAutomationRangeValuePattern>(UIA_RangeValuePatternId).map_err(|_| "the size slider cannot be set")?;
            let (lo, hi) = (p.CurrentMinimum().unwrap_or(1.0), p.CurrentMaximum().unwrap_or(50.0));
            let want = (units as f64).clamp(lo, hi);
            p.SetValue(want).map_err(|e| format!("size: {e}"))?;
            sleep(Duration::from_millis(200));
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
            return choose_exact(self.hwnd, &self.tools, c, self.scale).or_else(|_| choose_exact(self.hwnd, &self.tools, c, self.scale)).map(|()| c);
        }
        let (name, colour) = nearest_palette(c);
        let want = plain_name(name);
        let swatch = self.tools.swatches.iter().find(|x| x.0 == want).ok_or_else(|| format!("the palette colour {name} was not found"))?;
        let done = press(&swatch.1);
        sleep(Duration::from_millis(150));
        if done { Ok(colour) } else { Err(format!("the palette colour {name} could not be chosen")) }
    }

    fn brush_px(&self, units: u32) -> Option<f32> {
        self.zoom.map(|z| brush_thickness(units) * z)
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
        let c = self.canvas;
        // the pointer off the canvas, so that no brush preview is in the picture
        let v = visible_rect(self.hwnd);
        let p = park_point(v, Some(c), self.scale);
        input::pointer(p.0, p.1).map_err(|e| Halt::Failed(e.to_string()))?;
        sleep(Duration::from_millis(250));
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

const USED: &str = "not drawn: the canvas can't be used, it is not empty (or not visible), and Brian never draws over a drawing. Ask the user (ask_user) to open a new empty canvas or Paint window; never discard an unsaved drawing";

/// The part of the canvas to draw on, in a picture of the Paint window: the largest pure white rectangle that is
/// right of the floating size and opacity sliders and clear of the toolbar, scroll bars and status bar. The canvas
/// may be larger than the view. Strokes stay inside this rectangle, so nothing that is drawn is ever painted over.
/// `scale`: the window's display scale.
fn canvas_in(shot: &RgbImage, scale: f32) -> Result<Rect, String> {
    let s = |v: f32| (v * scale).round() as i32;
    let (w, h) = (shot.width() as i32, shot.height() as i32);
    let within = Rect { x: s(70.0), y: h / 10, w: w - s(70.0) - s(24.0), h: h - h / 10 - s(44.0) };
    let white = draw::largest_white(shot, within).ok_or(USED)?;
    // the window is known to be untouched; this only asks for a canvas large enough to be seen
    if white.w < s(200.0) || white.h < s(200.0) {
        return Err(USED.into());
    }
    Ok(Rect { x: white.x + 6, y: white.y + 6, w: white.w - 12, h: white.h - 12 })
}

/// A new Paint window nothing was done in yet: not a saved or opened picture, and nothing to undo.
fn untouched(hwnd: isize, tools: &Tools) -> bool {
    apps::title_of(HWND(hwnd as *mut _)).to_lowercase().starts_with("untitled") && !tools.undo
}

/// The empty drawing area (screen pixels) of the window.
fn find_canvas(hwnd: isize, paint: bool, tools: &Tools, area: Option<(i32, i32, i32, i32)>, scale: f32) -> Result<Rect, String> {
    let v = visible_rect(hwnd);
    let shot = look(v, None, scale)?;
    if paint {
        if !untouched(hwnd, tools) {
            return Err(USED.into());
        }
        let c = canvas_in(&shot, scale)?;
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
/// uses the computer; `progress`: percent done; `budget`: the longest the strokes may take (ms).
#[allow(clippy::too_many_arguments)]
pub fn draw_in(hwnd: isize, picture: &RgbImage, style: Style, area: Option<(i32, i32, i32, i32)>, budget: u64, stop: &dyn Fn() -> bool, gate: &mut dyn FnMut() -> Result<(), Halt>, progress: &mut dyn FnMut(u32)) -> Result<Report, String> {
    let exe = apps::exe_of(HWND(hwnd as *mut _)).to_lowercase();
    let exe = exe.rsplit(['\\', '/']).next().unwrap_or("").to_string();
    if exe == "explorer.exe" || exe == "brian.exe" {
        return Err("not drawn: this is not a drawing app. Open Paint first (launch_app paint)".into());
    }
    let paint = exe == "mspaint.exe";
    let scale = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(HWND(hwnd as *mut _)) }.max(96) as f32 / 96.0;
    let v = visible_rect(hwnd);
    if !crate::screenlock::allows_point((v.0 + v.2) / 2, (v.1 + v.3) / 2) {
        return Err("not drawn: the drawing window is on another screen than the one the command names. Move it there (move_window) or open the app there, then call draw_picture again".into());
    }
    // looked up once, while no dialog is open
    let mut tools = if paint { look_up(hwnd) } else { Tools::default() };
    let mut canvas = find_canvas(hwnd, paint, &tools, area, scale)?;
    let mut cursor = windows::Win32::Foundation::POINT::default();
    let had = unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut cursor) }.is_ok();
    let (mut zoom, mut resized) = (None, None);
    let mut held: Vec<Box<dyn std::any::Any>> = Vec::new();
    if paint {
        if tools.edit.is_none() || tools.color1.is_none() {
            tools.brush = None;
            return Err("not drawn: the canvas can't be used, Paint's colour controls were not found in this window (is it too small?). Maximise Paint and call draw_picture again".into());
        }
        // Brian's box must not lie where the dialogs are used
        for p in [((v.0 + v.2) / 2, (v.1 + v.3) / 2), ((v.0 + v.2) / 2, v.3 - (200.0 * scale) as i32)] {
            held.extend(crate::speech::hide_if_over(p.0, p.1).map(|g| Box::new(g) as Box<dyn std::any::Any>));
        }
        // a small canvas in the picture's shape: Paint keeps up with the strokes there, and lags on a large one
        let s = |d: f32| (d * scale).round() as i32;
        let view = Rect { x: v.0 + s(76.0), y: v.1 + s(180.0), w: v.2 - v.0 - s(100.0), h: v.3 - v.1 - s(230.0) };
        if view.w < s(400.0) || view.h < s(300.0) {
            return Err("not drawn: the canvas can't be used, the Paint window is too small. Maximise it and call draw_picture again".into());
        }
        let want = wanted_size(picture.dimensions(), view, scale);
        gate().map_err(|h| h.words())?;
        if stop() {
            return Err("stopped".into());
        }
        // the canvas as it shows now, before anything is opened
        let shown = shown_canvas(&look(v, None, scale)?, scale);
        let near = |a: i32, b: i32| (a - b).abs() <= (10.0 * scale) as i32;
        if shown.is_some_and(|w| near(w.w, (want.0 as f32 * scale) as i32) && near(w.h, (want.1 as f32 * scale) as i32)) {
            // already the wanted size: no dialog
            let w = shown.unwrap();
            (canvas, zoom) = (Rect { x: v.0 + w.x + 4, y: v.1 + w.y + 4, w: w.w - 8, h: w.h - 8 }, Some(w.w as f32 / want.0 as f32));
        } else {
            let before = window_shot(v)?;
            match resize_canvas(hwnd, want, scale) {
                Ok((c, z)) => (canvas, zoom, resized) = (c, Some(z), Some(want)),
                Err(e) => {
                    crate::runlog::line(&format!("draw: the canvas was not resized: {e}"));
                    let shot = look(v, None, scale)?;
                    // something still open over the canvas: nothing is painted on it
                    let open = accent_button(&before, &shot, scale).is_some();
                    let white = shown_canvas(&shot, scale).filter(|w| !open && usable_as_it_is(*w, scale)).ok_or_else(|| format!("not drawn: the canvas can't be used, {e}. Open a new empty Paint window (launch_app paint) and call draw_picture again"))?;
                    canvas = Rect { x: v.0 + white.x + 4, y: v.1 + white.y + 4, w: white.w - 8, h: white.h - 8 };
                }
            }
        }
    }
    crate::runlog::line(&format!("draw: canvas {}x{}, {}", canvas.w, canvas.h, if paint { "Paint" } else { "another app" }));
    let mut board = PaintBoard { hwnd, rect: winlist::rect_of(hwnd), canvas, paint, tools, zoom, scale, stop, gate, progress, hidden: held };
    let mut report = draw_run::draw_on(&mut board, (canvas.w, canvas.h), picture, style, budget);
    drop(board);
    if let Some(w) = resized {
        report.notes.push(format!("The empty canvas was resized to {}x{} to fit the picture; the drawing is not saved", w.0, w.1));
    }
    if had {
        let _ = input::move_to(cursor.x, cursor.y);
    }
    Ok(report)
}

#[cfg(test)]
#[path = "paint_tests.rs"]
mod tests;
