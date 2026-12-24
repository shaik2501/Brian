//! The real window list for `target.rs`, plus moving a window without activating it and giving focus back.
use crate::{apps, screen, target::{Scene, Win}};
use windows::core::BOOL;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, POINT, RECT};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};

fn hw(id: isize) -> HWND {
    HWND(id as *mut _)
}

/// Top-level window of a handle (the handle itself when it has no parent).
pub fn root(id: isize) -> isize {
    unsafe { GetAncestor(hw(id), GA_ROOT).0 as isize }
}

pub fn exists(id: isize) -> bool {
    unsafe { IsWindow(Some(hw(id))).as_bool() }
}

/// Everything `target.rs` needs: windows front to back, monitors, the cursor and the window with keyboard focus
/// (Brian's own windows are never "the user's window").
pub fn scene() -> Scene {
    unsafe extern "system" fn cb(h: HWND, lp: LPARAM) -> BOOL {
        let v = unsafe { &mut *(lp.0 as *mut Vec<Win>) };
        unsafe {
            // hidden windows never belong in the scene (see `keep_window`): don't touch them at all
            if !IsWindowVisible(h).as_bool() {
                return BOOL(1);
            }
            let title = apps::title_of(h);
            let class = apps::class_of(h);
            let shell = matches!(class.as_str(), "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "Progman" | "WorkerW");
            let mut cloaked = 0u32;
            let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut _, 4);
            if !crate::target::keep_window(IsWindowVisible(h).as_bool(), cloaked != 0, !title.is_empty(), shell) {
                return BOOL(1);
            }
            let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
            let overlay = (ex & WS_EX_TRANSPARENT.0 != 0 && ex & WS_EX_LAYERED.0 != 0) || ex & WS_EX_TOOLWINDOW.0 != 0 || ex & WS_EX_NOACTIVATE.0 != 0;
            let mut r = RECT::default();
            if GetWindowRect(h, &mut r).is_err() {
                return BOOL(1);
            }
            // the visible frame (without the invisible resize borders) for overlap checks
            let mut fr = RECT::default();
            if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut fr as *mut RECT as *mut _, std::mem::size_of::<RECT>() as u32).is_ok() && fr.right > fr.left {
                r = fr;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(h, Some(&mut pid));
            let z = v.len();
            v.push(Win {
                id: h.0 as isize,
                title,
                exe: apps::exe_of(h),
                rect: (r.left, r.top, r.right, r.bottom),
                brian: pid == GetCurrentProcessId() || apps::exe_of(h).eq_ignore_ascii_case("brian.exe"),
                overlay,
                shell,
                minimized: IsIconic(h).as_bool(),
                maximized: IsZoomed(h).as_bool(),
                z,
                last_used: 1_000_000 - z as u64,
            });
        }
        BOOL(1)
    }
    let mut wins: Vec<Win> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut wins as *mut Vec<Win> as isize));
    }
    // tests only: behave as if no window were open
    if std::env::var("BRIAN_TEST_INSTANCE").ok().and_then(|s| crate::single::test_suffix(&s)).is_some() && std::env::var_os("BRIAN_TEST_NO_WINDOWS").is_some() {
        wins.clear();
    }
    // foreground history: mark the minimised window the user was in last
    if let Some(last) = apps::last_external().map(|h| root(h.0 as isize)) {
        if let Some(w) = wins.iter_mut().find(|w| w.id == last && w.minimized) {
            w.last_used = crate::target::LAST_USED_MARK;
        }
    }
    let mons: Vec<(i32, i32, i32, i32)> = screen::monitors().unwrap_or_default().iter().map(|m| (m.x, m.y, m.x + m.w as i32, m.y + m.h as i32)).collect();
    let mut work = Vec::new();
    let mut scales = Vec::new();
    for m in &mons {
        unsafe {
            let hm = MonitorFromPoint(POINT { x: (m.0 + m.2) / 2, y: (m.1 + m.3) / 2 }, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            if GetMonitorInfoW(hm, &mut mi).as_bool() {
                work.push((mi.rcWork.left, mi.rcWork.top, mi.rcWork.right, mi.rcWork.bottom));
            } else {
                work.push(*m);
            }
            let (mut dx, mut dy) = (96u32, 96u32);
            let _ = GetDpiForMonitor(hm, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            scales.push((dx * 100 / 96).max(100));
        }
    }
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    let fg = root(apps::fg().0 as isize);
    let focus = wins.iter().find(|w| w.id == fg && !w.brian).map(|w| w.id).or_else(|| apps::last_external().map(|h| root(h.0 as isize)));
    let playing = if mons.len() >= 2 { crate::playing::playing_apps() } else { Vec::new() };
    let hosted: Vec<(isize, String)> = if playing.is_empty() {
        Vec::new()
    } else {
        wins.iter().filter(|w| w.exe.to_lowercase().ends_with("applicationframehost.exe")).filter_map(|w| crate::playing::hosted_exe(w.id).map(|e| (w.id, e))).collect()
    };
    Scene { wins, mons, cursor: (p.x, p.y), focus, work, scales, installed: installed_apps(), playing, hosted }
}

static INSTALLED: std::sync::OnceLock<std::sync::Arc<std::sync::Mutex<Vec<String>>>> = std::sync::OnceLock::new();

/// Start loading the installed-app names in the background (Start-menu shortcuts first, then Store/packaged apps
/// through the shell's own app list). Never blocks; `installed_apps()` returns what is loaded so far.
pub fn preload_installed() {
    if INSTALLED.get().is_some() {
        return;
    }
    let cell = INSTALLED.get_or_init(|| std::sync::Arc::new(std::sync::Mutex::new(Vec::new()))).clone();
    std::thread::spawn(move || {
        let mut v = start_menu_names();
        v.sort();
        v.dedup();
        *cell.lock().unwrap() = v.clone();
        // Store apps (Calculator, WhatsApp ...) have no .lnk file: ask the shell for its app list
        let mut packaged = packaged_app_names();
        v.append(&mut packaged);
        v.sort();
        v.dedup();
        *cell.lock().unwrap() = v;
    });
}

/// The installed-app names, loaded now (tests and tools; the app uses the background load).
pub fn installed_now() -> Vec<String> {
    let mut v = start_menu_names();
    v.append(&mut packaged_app_names());
    v.sort();
    v.dedup();
    v
}

pub fn installed_apps() -> Vec<String> {
    preload_installed();
    INSTALLED.get().map(|c| c.lock().unwrap().clone()).unwrap_or_default()
}

fn start_menu_names() -> Vec<String> {
    fn walk(dir: &std::path::Path, depth: u32, out: &mut Vec<String>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() && depth < 2 {
                walk(&p, depth + 1, out);
            } else if p.extension().map_or(false, |x| x.eq_ignore_ascii_case("lnk")) {
                if let Some(n) = p.file_stem().and_then(|s| s.to_str()) {
                    let n = n.to_lowercase();
                    if !n.contains("uninstall") && n.len() >= 4 {
                        out.push(n);
                    }
                }
            }
        }
    }
    let mut v = Vec::new();
    for base in [std::env::var("ProgramData").ok().map(|p| format!("{p}\\Microsoft\\Windows\\Start Menu\\Programs")), std::env::var("APPDATA").ok().map(|p| format!("{p}\\Microsoft\\Windows\\Start Menu\\Programs"))].into_iter().flatten() {
        walk(std::path::Path::new(&base), 0, &mut v);
    }
    v
}

/// Names of the apps in the shell's AppsFolder (what the Start menu lists, Store apps included), via Get-StartApps.
fn packaged_app_names() -> Vec<String> {
    use std::os::windows::process::CommandExt;
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", "Get-StartApps | ForEach-Object { $_.Name }"])
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .output();
    let Ok(o) = out else { return vec![] };
    String::from_utf8_lossy(&o.stdout).lines().map(|l| l.trim().to_lowercase()).filter(|n| n.len() >= 4 && !n.contains("uninstall")).collect()
}

/// Apply one planned operation. Nothing here activates a window.
pub fn apply(op: &crate::target::Op) {
    use crate::target::Op;
    match op {
        Op::Restore(id) => unsafe {
            let _ = ShowWindow(hw(*id), SW_SHOWNOACTIVATE);
        },
        Op::MoveToArea { id, area, src_scale, dst_scale, keep_maximized } => {
            move_to_area(*id, *area, *src_scale, *dst_scale, *keep_maximized);
        }
        Op::MoveToRect { id, left, right, area } => {
            move_to_rect(*id, *left, *right, *area);
        }
        Op::Raise(id) => raise(*id),
        Op::GiveFocusBack(id) => {
            if let Some(fix) = crate::target::focus_fix(*id, root(apps::fg().0 as isize)) {
                restore_focus(fix);
            }
        }
    }
}

/// To the top of the stacking order without activating or moving it.
pub fn raise(id: isize) {
    unsafe {
        let _ = SetWindowPos(hw(id), Some(HWND_TOP), 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE);
    }
}

/// Move a window onto a monitor without activating it. A maximised window stays maximised there.
pub fn move_to_monitor(id: isize, mon: (i32, i32, i32, i32), keep_maximized: bool) -> bool {
    move_to_area(id, mon, 100, 100, keep_maximized)
}

/// Put a window's normal rectangle in place without activating it, even when it is maximised (SW_SHOWNOACTIVATE
/// through the window placement; SW_RESTORE and SW_MAXIMIZE would both take the focus).
fn place_noactivate(h: HWND, r: (i32, i32, i32, i32)) -> bool {
    unsafe {
        let mut wp = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        if GetWindowPlacement(h, &mut wp).is_err() {
            return false;
        }
        wp.showCmd = SW_SHOWNOACTIVATE.0 as u32;
        wp.rcNormalPosition = RECT { left: r.0, top: r.1, right: r.2, bottom: r.3 };
        SetWindowPlacement(h, &wp).is_ok()
    }
}

/// Move into a monitor's work area (never under the taskbar) without activating; size follows the scale change.
/// A maximised window gets the whole work area as its size instead of being maximised again (which would activate it).
pub fn move_to_area(id: isize, mon: (i32, i32, i32, i32), src_scale: u32, dst_scale: u32, keep_maximized: bool) -> bool {
    unsafe {
        let h = hw(id);
        let was_max = IsZoomed(h).as_bool();
        let mut wp = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        let mut r = RECT::default();
        let have = if was_max && GetWindowPlacement(h, &mut wp).is_ok() {
            r = wp.rcNormalPosition;
            true
        } else {
            GetWindowRect(h, &mut r).is_ok()
        };
        if !have {
            return false;
        }
        let (w, hh) = crate::target::fit_size((r.right - r.left, r.bottom - r.top), src_scale, dst_scale, mon);
        let target = if keep_maximized && was_max {
            (mon.0, mon.1, mon.2, mon.3)
        } else {
            // the window keeps its own size and goes where it covers the least of what is visible
            let others: Vec<crate::target::Rect> = scene().wins.iter().filter(|o| o.id != id && o.real() && !o.minimized).map(|o| o.rect).collect();
            let (x, y) = crate::target::free_spot(&others, mon, (w, hh));
            (x, y, x + w, y + hh)
        };
        if was_max {
            return place_noactivate(h, target);
        }
        // the window has no z-order change here; `raise` brings it up afterwards
        SetWindowPos(h, None, target.0, target.1, target.2 - target.0, target.3 - target.1, SWP_NOACTIVATE | SWP_NOZORDER).is_ok()
    }
}

/// Put a window into a rectangle (beside the user's window on a single screen), without activating it.
pub fn move_to_rect(id: isize, left: i32, right: i32, mon: (i32, i32, i32, i32)) -> bool {
    unsafe {
        let h = hw(id);
        // keep the app's own size where it fits the gap; never stretch it to the height of the screen or to another window's size
        let mut cur = RECT::default();
        let (cw, ch) = if GetWindowRect(h, &mut cur).is_ok() { (cur.right - cur.left, cur.bottom - cur.top) } else { (right - left, mon.3 - mon.1) };
        let gap = (right - left).max(320);
        let (w, hh) = (cw.min(gap).max(320.min(gap)), ch.min(mon.3 - mon.1).max(240.min(mon.3 - mon.1)));
        let rect = (left, mon.1, left + w, mon.1 + hh);
        if IsZoomed(h).as_bool() {
            return place_noactivate(h, rect);
        }
        SetWindowPos(h, None, rect.0, rect.1, rect.2 - rect.0, rect.3 - rect.1, SWP_NOACTIVATE | SWP_NOZORDER).is_ok()
    }
}

/// Give the keyboard focus back to the user's window.
pub fn restore_focus(id: isize) -> bool {
    exists(id) && apps::activate_unchecked(hw(id))
}

fn exe_path(id: isize) -> Option<String> {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hw(id), Some(&mut pid));
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_FORMAT(0), windows::core::PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(p);
        ok.then(|| String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// Open a URL in a separate browser window (never a tab of the user's window). Returns false if the browser is unknown.
pub fn browser_new_window(browser_window: isize, url: &str) -> bool {
    let Some(path) = exe_path(browser_window) else { return false };
    let low = path.to_lowercase();
    let flag = if low.ends_with("firefox.exe") { "-new-window" } else { "--new-window" };
    let mut c = std::process::Command::new(path);
    if let Some(dir) = crate::profiles::job().filter(|_| low.ends_with("chrome.exe")) {
        c.arg(format!("--profile-directory={dir}"));
    }
    NEW_ASKED.store(true, std::sync::atomic::Ordering::SeqCst);
    c.arg(flag).arg(url).spawn().is_ok()
}

/// A new window was asked for: only a window that was not there before will do.
pub static NEW_ASKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A Chrome window of one profile at `url` (blank without one) (Chrome running or not; no picker).
pub fn open_profile_window(dir: &str, url: Option<&str>) -> bool {
    let url = url.unwrap_or("about:blank");
    if url != "about:blank" && !crate::webjob::web_url(url) {
        return false;
    }
    let Some(path) = crate::apps::program_path("chrome") else { return false };
    NEW_ASKED.store(true, std::sync::atomic::Ordering::SeqCst);
    std::process::Command::new(path.trim_matches('"')).arg(format!("--profile-directory={dir}")).arg("--new-window").arg(url).spawn().is_ok()
}

pub fn is_browser_exe(exe: &str) -> bool {
    ["chrome.exe", "msedge.exe", "firefox.exe", "brave.exe", "opera.exe"].iter().any(|b| exe.eq_ignore_ascii_case(b))
}

/// A pop-up that belongs to another window (a browser's bubble or preview), not a window of its own.
pub fn is_owned(id: isize) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetWindow, GW_OWNER};
    unsafe { GetWindow(hw(id), GW_OWNER) }.is_ok_and(|o| !o.is_invalid())
}

/// A window's rectangle: left, top, right, bottom (zeros if it is gone).
pub fn rect_of(id: isize) -> (i32, i32, i32, i32) {
    use windows::Win32::Foundation::RECT;
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(hw(id), &mut r);
    }
    (r.left, r.top, r.right, r.bottom)
}

#[cfg(test)]
mod silent_window_tests {
    use super::*;
    use std::sync::mpsc::channel;
    use std::time::Duration;
    use windows::core::w;

    /// wgpu keeps a hidden window of Brian's own process on a thread that never pumps messages.
    #[test]
    fn a_window_that_never_answers_does_not_block_scene_or_title() {
        let (made_tx, made_rx) = channel::<isize>();
        let (quit_tx, quit_rx) = channel::<()>();
        let owner = std::thread::spawn(move || unsafe {
            let h = CreateWindowExW(Default::default(), w!("STATIC"), w!("silent test window"), WS_OVERLAPPED, 0, 0, 100, 100, None, None, None, None).unwrap();
            made_tx.send(h.0 as isize).unwrap();
            let _ = quit_rx.recv(); // no message loop
            let _ = DestroyWindow(h);
        });
        let id = made_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        let (done_tx, done_rx) = channel::<String>();
        std::thread::spawn(move || {
            let _ = scene();
            let _ = done_tx.send(apps::title_of(hw(id)));
        });
        let got = done_rx.recv_timeout(Duration::from_secs(2));
        drop(quit_tx);
        owner.join().unwrap();
        assert_eq!(got.expect("scene/title_of blocked on a window that does not answer"), "silent test window");
    }
}
