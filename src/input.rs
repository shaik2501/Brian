use anyhow::{anyhow, Result};
use std::{thread::sleep, time::Duration};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetGUIThreadInfo, GetWindowThreadProcessId, SendMessageTimeoutW, SetCursorPos, GUITHREADINFO, SMTO_ABORTIFHUNG};

/// Maps normalized 0-1000 coordinates to physical pixels of the captured monitor.
pub fn to_px(x: i64, y: i64, sx: i32, sy: i32, sw: u32, sh: u32) -> (i32, i32) {
    let x = x.clamp(0, 1000) as f64;
    let y = y.clamp(0, 1000) as f64;
    let px = sx + ((x / 1000.0) * (sw as f64 - 1.0)).round() as i32;
    let py = sy + ((y / 1000.0) * (sh as f64 - 1.0)).round() as i32;
    (px, py)
}

/// Carried by every key and mouse event Brian sends, so that a watcher can tell them from any other software's.
pub const OWN_MARK: usize = 0x4252_4E31;

fn send(inputs: &[INPUT]) -> Result<()> {
    let n = unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) };
    if n as usize != inputs.len() {
        return Err(anyhow!("SendInput injected {n}/{} events", inputs.len()));
    }
    Ok(())
}

fn mouse_input(flags: MOUSE_EVENT_FLAGS, data: i32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: data as u32, dwFlags: flags, time: 0, dwExtraInfo: OWN_MARK },
        },
    }
}

fn key_input(vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: OWN_MARK },
        },
    }
}

pub fn move_to(x: i32, y: i32) -> Result<()> {
    crate::userinput::own_input_for(150);
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    unsafe { SetCursorPos(x, y) }.map_err(|e| anyhow!("SetCursorPos: {e}"))?;
    // Mixed-DPI setups can clamp/scale SetCursorPos; verify and fall back to absolute SendInput.
    let mut p = POINT::default();
    if unsafe { GetCursorPos(&mut p) }.is_ok() && ((p.x - x).abs() > 2 || (p.y - y).abs() > 2) {
        move_virtual(x, y)?;
    }
    Ok(())
}

fn button_flags(button: &str) -> (MOUSE_EVENT_FLAGS, MOUSE_EVENT_FLAGS) {
    match button {
        "right" => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        "middle" => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
        _ => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
    }
}

pub fn click(x: i32, y: i32, button: &str, count: u32) -> Result<()> {
    crate::screenlock::check_point(x, y)?;
    log_click(x, y);
    let _bg = crate::bubble::hide_if_over(x, y);
    let _bx = crate::speech::hide_if_over(x, y);
    move_to(x, y)?;
    sleep(Duration::from_millis(15));
    let (d, u) = button_flags(button);
    for _ in 0..count.clamp(1, 3) {
        send(&[mouse_input(d, 0), mouse_input(u, 0)])?;
        sleep(Duration::from_millis(30));
    }
    Ok(())
}

pub fn drag(x1: i32, y1: i32, x2: i32, y2: i32) -> Result<()> {
    crate::screenlock::check_point(x1, y1)?;
    crate::screenlock::check_point(x2, y2)?;
    log_click(x1, y1);
    let _bg = crate::bubble::hide_if_over(x1, y1);
    let _bg2 = crate::bubble::hide_if_over(x2, y2);
    let _bx1 = crate::speech::hide_if_over(x1, y1);
    let _bx2 = crate::speech::hide_if_over(x2, y2);
    move_to(x1, y1)?;
    sleep(Duration::from_millis(30));
    send(&[mouse_input(MOUSEEVENTF_LEFTDOWN, 0)])?;
    let steps = 10;
    for i in 1..=steps {
        let nx = x1 + (x2 - x1) * i / steps;
        let ny = y1 + (y2 - y1) * i / steps;
        sleep(Duration::from_millis(15));
        move_to(nx, ny)?;
    }
    sleep(Duration::from_millis(30));
    send(&[mouse_input(MOUSEEVENTF_LEFTUP, 0)])
}

pub fn scroll(x: i32, y: i32, notches: i32) -> Result<()> {
    crate::screenlock::check_point(x, y)?;
    move_to(x, y)?;
    sleep(Duration::from_millis(15));
    // positive notches = down => negative wheel delta
    send(&[mouse_input(MOUSEEVENTF_WHEEL, -notches * 120)])
}

/// Which process and screen a click lands on, so an incident can be explained later. Never a title.
pub fn log_click(x: i32, y: i32) {
    crate::runlog::line(&format!("click -> {}", crate::screenlock::describe_window(crate::apps::root_at_point(x, y))));
}

/// The text area that has the focus when it is a RichEdit control (Notepad, WordPad). The newest Notepad drops or
/// repeats letters that arrive as fast key presses, so there every letter is handed over and waited for.
fn focused_richedit() -> Option<HWND> {
    unsafe {
        let mut pid = 0u32;
        let thread = GetWindowThreadProcessId(crate::apps::fg(), Some(&mut pid));
        let mut info = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        GetGUIThreadInfo(thread, &mut info).ok()?;
        let mut class = [0u16; 64];
        let n = GetClassNameW(info.hwndFocus, &mut class).max(0) as usize;
        is_richedit(&String::from_utf16_lossy(&class[..n])).then_some(info.hwndFocus)
    }
}

fn is_richedit(class: &str) -> bool {
    class.to_ascii_lowercase().starts_with("richedit")
}

/// Hand `text` to a RichEdit control letter by letter. Each call returns only when the control has taken the letter.
fn type_into_richedit(hwnd: HWND, text: &str, delay_ms: u64) -> Result<()> {
    const EM_REPLACESEL: u32 = 0x00C2;
    const WM_CHAR: u32 = 0x0102;
    let give = |msg: u32, w: usize, l: isize| -> Result<()> {
        let ok = unsafe { SendMessageTimeoutW(hwnd, msg, WPARAM(w), LPARAM(l), SMTO_ABORTIFHUNG, 2000, None) };
        anyhow::ensure!(ok.0 != 0, "the text area did not take the text");
        Ok(())
    };
    let line_end = [0x0Du16, 0];
    for ch in text.chars().filter(|c| *c != '\r') {
        crate::screenlock::check_front()?;
        if ch == '\n' {
            give(EM_REPLACESEL, 1, line_end.as_ptr() as isize)?;
        } else {
            for u in ch.encode_utf16(&mut [0u16; 2]).iter() {
                give(WM_CHAR, *u as usize, 1)?;
            }
        }
        if delay_ms > 0 {
            sleep(Duration::from_millis(delay_ms));
        }
    }
    Ok(())
}

pub fn type_text(text: &str, delay_ms: u64) -> Result<()> {
    crate::screenlock::check_front()?;
    crate::runlog::line(&format!("type_text -> {}", crate::screenlock::describe_window(crate::apps::fg().0 as isize)));
    if let Some(h) = focused_richedit() {
        return type_into_richedit(h, text, delay_ms);
    }
    for ch in text.chars() {
        let mut buf = [0u16; 2];
        if ch == '\n' {
            press_vk(0x0D, false)?;
        } else if ch == '\t' {
            press_vk(0x09, false)?;
        } else {
            for u in ch.encode_utf16(&mut buf).iter() {
                send(&[
                    key_input(0, *u, KEYEVENTF_UNICODE),
                    key_input(0, *u, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP),
                ])?;
            }
        }
        if delay_ms > 0 {
            sleep(Duration::from_millis(delay_ms));
        }
    }
    Ok(())
}

fn is_extended(vk: u16) -> bool {
    matches!(vk, 0x21..=0x28 | 0x2D | 0x2E | 0x5B | 0x5C | 0x6F | 0x90)
}

fn flags_for(vk: u16, up: bool) -> KEYBD_EVENT_FLAGS {
    let mut f = KEYBD_EVENT_FLAGS(0);
    if is_extended(vk) {
        f |= KEYEVENTF_EXTENDEDKEY;
    }
    if up {
        f |= KEYEVENTF_KEYUP;
    }
    f
}

fn press_vk(vk: u16, _hold: bool) -> Result<()> {
    send(&[key_input(vk, 0, flags_for(vk, false)), key_input(vk, 0, flags_for(vk, true))])
}

fn vk_for(name: &str) -> Result<u16> {
    let n = name.trim().to_lowercase();
    let v = match n.as_str() {
        "ctrl" | "control" => 0x11,
        "shift" => 0x10,
        "alt" | "menu" => 0x12,
        "win" | "windows" | "meta" | "super" | "cmd" => 0x5B,
        "enter" | "return" => 0x0D,
        "tab" => 0x09,
        "esc" | "escape" => 0x1B,
        "space" | "spacebar" => 0x20,
        "backspace" | "back" => 0x08,
        "delete" | "del" => 0x2E,
        "volumeup" => 0xAF,
        "volumedown" => 0xAE,
        "volumemute" => 0xAD,
        "playpause" => 0xB3,
        "insert" | "ins" => 0x2D,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" | "pgup" => 0x21,
        "pagedown" | "pgdn" | "pgdown" => 0x22,
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        "capslock" => 0x14,
        "printscreen" | "prtsc" => 0x2C,
        "plus" => 0xBB,
        "minus" => 0xBD,
        "comma" => 0xBC,
        "period" => 0xBE,
        "slash" => 0xBF,
        "=" => 0xBB,
        "-" => 0xBD,
        "," => 0xBC,
        "." => 0xBE,
        "/" => 0xBF,
        ";" => 0xBA,
        "'" => 0xDE,
        "[" => 0xDB,
        "]" => 0xDD,
        "\\" => 0xDC,
        "`" => 0xC0,
        s if s.len() == 1 => {
            let c = s.as_bytes()[0];
            if c.is_ascii_lowercase() {
                c.to_ascii_uppercase() as u16
            } else if c.is_ascii_digit() {
                c as u16
            } else {
                return Err(anyhow!("unknown key '{name}'"));
            }
        }
        s if s.starts_with('f') && s[1..].parse::<u16>().map(|k| (1..=24).contains(&k)).unwrap_or(false) => {
            0x70 + s[1..].parse::<u16>().unwrap() - 1
        }
        _ => return Err(anyhow!("unknown key '{name}'")),
    };
    Ok(v)
}

pub fn press_keys(spec: &str) -> Result<()> {
    crate::screenlock::check_front()?;
    crate::runlog::line(&format!("press_keys: {} -> {}", crate::screenlock::key_label(spec), crate::screenlock::describe_window(crate::apps::fg().0 as isize)));
    let parts: Vec<&str> = if spec.trim() == "+" { vec!["+"] } else { spec.split('+').filter(|s| !s.trim().is_empty()).collect() };
    if parts.is_empty() {
        return Err(anyhow!("empty key spec"));
    }
    let vks: Vec<u16> = parts.iter().map(|p| if *p == "+" { Ok(0xBB) } else { vk_for(p) }).collect::<Result<_>>()?;
    for vk in &vks {
        send(&[key_input(*vk, 0, flags_for(*vk, false))])?;
        sleep(Duration::from_millis(8));
    }
    sleep(Duration::from_millis(20));
    for vk in vks.iter().rev() {
        send(&[key_input(*vk, 0, flags_for(*vk, true))])?;
        sleep(Duration::from_millis(8));
    }
    Ok(())
}

/// Enter for one window, as messages in its queue: the keyboard focus stays where it is.
pub fn post_enter(hwnd: isize) {
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CHAR, WM_KEYDOWN, WM_KEYUP};
    if !crate::screenlock::allows_window(hwnd) || crate::screenlock::dry_run() {
        return;
    }
    let h = Some(HWND(hwnd as *mut _));
    let (down, up) = (LPARAM(0x001C_0001), LPARAM(0xC01C_0001u32 as isize));
    unsafe {
        let _ = PostMessageW(h, WM_KEYDOWN, WPARAM(0x0D), down);
        let _ = PostMessageW(h, WM_CHAR, WPARAM(0x0D), down);
        let _ = PostMessageW(h, WM_KEYUP, WPARAM(0x0D), up);
    }
}

/// One mouse point of a drawing stroke (injected, so the user's own input stays tellable from it).
pub fn pointer(x: i32, y: i32) -> Result<()> {
    move_virtual(x, y)
}

pub fn left_button(down: bool) -> Result<()> {
    send(&[mouse_input(if down { MOUSEEVENTF_LEFTDOWN } else { MOUSEEVENTF_LEFTUP }, 0)])
}

/// Absolute move over the whole virtual desktop (works with negative coordinates).
fn move_virtual(x: i32, y: i32) -> Result<()> {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN};
    let (vx, vy, vw, vh) = unsafe {
        (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN), GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN))
    };
    let ax = (((x - vx) as i64 * 65535 + (vw as i64 - 1) / 2) / (vw as i64 - 1).max(1)) as i32;
    let ay = (((y - vy) as i64 * 65535 + (vh as i64 - 1) / 2) / (vh as i64 - 1).max(1)) as i32;
    let inp = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT { dx: ax, dy: ay, mouseData: 0, dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK, time: 0, dwExtraInfo: OWN_MARK },
        },
    };
    send(&[inp])
}

/// Run `f` and put the user's cursor back where it was (best effort, fast).
pub fn with_restore<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    crate::userinput::own_input_for(400);
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut p = POINT::default();
    let had = unsafe { GetCursorPos(&mut p) }.is_ok();
    let r = f();
    if had {
        let _ = move_to(p.x, p.y);
    }
    r
}

/// Fast click for the borrow-and-restore path.
pub fn click_fast(x: i32, y: i32, button: &str, count: u32) -> Result<()> {
    crate::screenlock::check_point(x, y)?;
    log_click(x, y);
    crate::userinput::own_input_for(400);
    let _bg = crate::bubble::hide_if_over(x, y);
    let _bx = crate::speech::hide_if_over(x, y);
    move_to(x, y)?;
    sleep(Duration::from_millis(5));
    let (d, u) = button_flags(button);
    for i in 0..count.clamp(1, 3) {
        if i > 0 {
            sleep(Duration::from_millis(20));
        }
        send(&[mouse_input(d, 0), mouse_input(u, 0)])?;
    }
    Ok(())
}

/// One mouse event with no movement and no button: Windows then lets this process change the front window.
pub fn empty_mouse_event() {
    let _ = send(&[mouse_input(MOUSE_EVENT_FLAGS(0), 0)]);
}    #[test]
    fn only_richedit_controls_get_letters_one_by_one() {
        assert!(super::is_richedit("RichEditD2DPT") && super::is_richedit("RICHEDIT50W"));
        assert!(!super::is_richedit("Edit") && !super::is_richedit("Chrome_RenderWidgetHostHWND") && !super::is_richedit(""));
    }


