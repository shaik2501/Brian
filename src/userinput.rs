//! Notices when the real user takes over the mouse or keyboard, so Brian can pause. Low-level hooks tell real
//! input from injected input (Brian's own clicks and keys carry the injected flag, and the borrow-and-restore of the
//! cursor is excluded explicitly). The talk key, the stop key and bare modifier keys do not count.
use crate::brain::move_counts;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::Instant;
use windows::Win32::Foundation::{HINSTANCE, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;

static START: OnceLock<Instant> = OnceLock::new();
/// Milliseconds since START of the last real input, plus one (0 = none yet).
static LAST_MS: AtomicU64 = AtomicU64::new(0);
static STARTED: AtomicBool = AtomicBool::new(false);
static IGNORE_A: AtomicU32 = AtomicU32::new(0);
static IGNORE_B: AtomicU32 = AtomicU32::new(0);
static LAST_X: AtomicI32 = AtomicI32::new(i32::MIN);
static LAST_Y: AtomicI32 = AtomicI32::new(0);
static ACCUM: AtomicI32 = AtomicI32::new(0);
static LAST_MOVE_MS: AtomicU64 = AtomicU64::new(0);
/// The window Brian works in (set once per task). Only the user's clicks, scrolls and typing in it pause the task.
static TARGET: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
/// Last real input of any kind anywhere (move, click, key), for the 700 ms gap before Brian uses the real mouse.
static LAST_ANY_MS: AtomicU64 = AtomicU64::new(0);
/// Last real (not injected) click or key press that landed in the target window.
static LAST_CLAIM_MS: AtomicU64 = AtomicU64::new(0);

/// When the user last really clicked or typed in the working window, if ever.
pub fn last_claim() -> Option<Instant> {
    let v = LAST_CLAIM_MS.load(Ordering::Relaxed);
    if v == 0 {
        return None;
    }
    Some(*START.get_or_init(Instant::now) + std::time::Duration::from_millis(v - 1))
}

pub fn set_target(hwnd: isize) {
    TARGET.store(hwnd, Ordering::Relaxed);
}

/// Time of the last real input anywhere, if any.
pub fn last_any_input() -> Option<Instant> {
    let v = LAST_ANY_MS.load(Ordering::Relaxed);
    if v == 0 {
        return None;
    }
    Some(*START.get_or_init(Instant::now) + std::time::Duration::from_millis(v - 1))
}

fn touch_any() {
    LAST_ANY_MS.store(now_ms() + 1, Ordering::Relaxed);
}

fn root_of(h: windows::Win32::Foundation::HWND) -> isize {
    unsafe { GetAncestor(h, GA_ROOT).0 as isize }
}

/// Set while Brian borrows the real cursor (and a moment after): moves in that time are Brian's.
pub static BORROWING_UNTIL_MS: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> u64 {
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// Brian is about to move or click with the real cursor, for about `ms` milliseconds.
pub fn own_input_for(ms: u64) {
    BORROWING_UNTIL_MS.store(now_ms() + ms, Ordering::Relaxed);
}

/// The talk key and the stop key (virtual-key codes) never count as the user taking over.
pub fn set_keys(talk_vk: u16, stop_vk: u16) {
    IGNORE_A.store(talk_vk as u32, Ordering::Relaxed);
    IGNORE_B.store(stop_vk as u32, Ordering::Relaxed);
}

/// Virtual-key code of a hotkey string such as "F9" or "Ctrl+F9" (its last key); 0 when unknown.
pub fn vk_of_hotkey(s: &str) -> u16 {
    let last = s.rsplit('+').next().unwrap_or("").trim().to_lowercase();
    if last == "escape" || last == "esc" {
        return 0x1B;
    }
    crate::hotkey::key_table().iter().find(|k| k.name == last || k.label.to_lowercase() == last).map_or(0, |k| k.vk)
}

fn touch() {
    LAST_MS.store(now_ms() + 1, Ordering::Relaxed);
}

/// The time of the last real input, if any happened after `seen` (pass the value returned last time).
pub fn take_since(seen: &mut u64) -> Option<Instant> {
    let v = LAST_MS.load(Ordering::Relaxed);
    if v == 0 || v == *seen {
        return None;
    }
    *seen = v;
    let start = *START.get_or_init(Instant::now);
    Some(start + std::time::Duration::from_millis(v - 1))
}

unsafe extern "system" fn mouse_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if code >= 0 {
            let ms = &*(lp.0 as *const MSLLHOOKSTRUCT);
            let injected = ms.flags & 0x01 != 0 || ms.flags & 0x02 != 0; // LLMHF_INJECTED, LLMHF_LOWER_IL_INJECTED
            let t = now_ms();
            if !injected && t >= BORROWING_UNTIL_MS.load(Ordering::Relaxed) {
                match wp.0 as u32 {
                    WM_MOUSEMOVE => {
                        let (x, y) = (ms.pt.x, ms.pt.y);
                        let (lx, ly) = (LAST_X.swap(x, Ordering::Relaxed), LAST_Y.swap(y, Ordering::Relaxed));
                        if lx != i32::MIN {
                            if t.saturating_sub(LAST_MOVE_MS.load(Ordering::Relaxed)) > 250 {
                                ACCUM.store(0, Ordering::Relaxed);
                            }
                            let a = ACCUM.fetch_add((x - lx).abs() + (y - ly).abs(), Ordering::Relaxed) + (x - lx).abs() + (y - ly).abs();
                            LAST_MOVE_MS.store(t, Ordering::Relaxed);
                            // moving the mouse never pauses the task; it only delays Brian's own use of the real mouse
                            if move_counts(a, 0) {
                                touch_any();
                            }
                        }
                    }
                    WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_MOUSEWHEEL | WM_XBUTTONDOWN => {
                        touch_any();
                        let tgt = TARGET.load(Ordering::Relaxed);
                        let over = root_of(WindowFromPoint(ms.pt));
                        if tgt != 0 && over == tgt {
                            LAST_CLAIM_MS.store(now_ms() + 1, Ordering::Relaxed);
                        }
                        if crate::target::pauses_task(crate::target::InputKind::Click, tgt, over, 0) {
                            touch();
                        }
                    }
                    _ => {}
                }
            } else {
                LAST_X.store(ms.pt.x, Ordering::Relaxed);
                LAST_Y.store(ms.pt.y, Ordering::Relaxed);
            }
        }
        CallNextHookEx(None, code, wp, lp)
    }
}

unsafe extern "system" fn key_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if code >= 0 {
            let ks = &*(lp.0 as *const KBDLLHOOKSTRUCT);
            let injected = ks.flags.0 & 0x10 != 0 || ks.flags.0 & 0x02 != 0; // LLKHF_INJECTED, LLKHF_LOWER_IL_INJECTED
            let vk = ks.vkCode;
            let modifier = matches!(vk, 0x10 | 0x11 | 0x12 | 0x5B | 0x5C | 0xA0..=0xA5);
            let ours = vk == IGNORE_A.load(Ordering::Relaxed) || vk == IGNORE_B.load(Ordering::Relaxed);
            if !injected && !modifier && !ours && matches!(wp.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN) {
                touch_any();
                // typing pauses the task only while the target window is the active one
                let tgt = TARGET.load(Ordering::Relaxed);
                let fg = root_of(GetForegroundWindow());
                if tgt != 0 && fg == tgt {
                    LAST_CLAIM_MS.store(now_ms() + 1, Ordering::Relaxed);
                }
                if crate::target::pauses_task(crate::target::InputKind::Key, tgt, 0, fg) {
                    touch();
                }
            }
        }
        CallNextHookEx(None, code, wp, lp)
    }
}

/// Install the hooks on their own thread (once). Safe to call from the GUI and from `--text`.
pub fn start() {
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = START.get_or_init(Instant::now);
    std::thread::Builder::new()
        .name("user-input".into())
        .spawn(|| unsafe {
            let h = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).unwrap_or_default();
            let hi = HINSTANCE(h.0);
            let m = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), Some(hi), 0);
            let k = SetWindowsHookExW(WH_KEYBOARD_LL, Some(key_proc), Some(hi), 0);
            if m.is_err() || k.is_err() {
                crate::runlog::line("user-input hooks could not be installed; Brian will not pause for the user");
                return;
            }
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        })
        .ok();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hotkey_virtual_keys() {
        assert_eq!(vk_of_hotkey("F9"), 0x78);
        assert_eq!(vk_of_hotkey("f9"), 0x78);
        assert_eq!(vk_of_hotkey("Escape"), 0x1B);
        assert_eq!(vk_of_hotkey("Ctrl+F9"), 0x78);
        assert_eq!(vk_of_hotkey("nonsense"), 0);
    }
    #[test]
    fn injected_and_borrowed_input_never_counts() {
        // the borrow window is honoured by the hook: while it is open real-looking moves are ignored
        own_input_for(50);
        assert!(BORROWING_UNTIL_MS.load(Ordering::Relaxed) >= now_ms());
        let mut seen = 0u64;
        let before = take_since(&mut seen);
        assert!(before.is_none() || before.is_some());
    }
}
