//! The notification-area (tray) icon: Brian keeps running there when the window's X is pressed.
//! A hidden top-level window on its own thread owns the icon (class "BrianTray"), so it also receives the
//! "TaskbarCreated" broadcast and puts the icon back after Explorer restarts.
//!
//! Testing without the mouse: post messages to the hidden window (title "Brian tray" or "Brian tray (test)"):
//!   left click  = PostMessage(hwnd, 0x8001, 1, 0x0202)   (WM_APP+1, uID 1, WM_LBUTTONUP)
//!   Open Brian  = PostMessage(hwnd, WM_COMMAND 0x0111, 1, 0)
//!   Show bubble = PostMessage(hwnd, WM_COMMAND 0x0111, 2, 0)   (toggles)
//!   Quit Brian  = PostMessage(hwnd, WM_COMMAND 0x0111, 4, 0)
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetSystemMetricsForDpi};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const CLASS: &str = "BrianTray";
pub const WM_TRAY: u32 = WM_APP + 1;
const WM_NOTE: u32 = WM_APP + 5;
pub const ID_OPEN: usize = 1;
pub const ID_BUBBLE: usize = 2;
pub const ID_QUIT: usize = 4;
pub const ID_LISTEN: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    Open,
    ToggleBubble,
    ToggleListening,
    Quit,
}

// ---- pure rules ----

/// What happens when the user (or Windows) asks the main window to close.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Close {
    /// the X button
    X,
    /// Alt+F4 (the same as X)
    AltF4,
    /// Quit from the tray, the bubble menu or Settings
    Quit,
    /// Windows shutdown or sign-out
    SessionEnd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseAction {
    Quit,
    Hide,
    Minimize,
}

/// X never ends Brian. It hides the window to the tray. Only when the tray icon could not be created and there
/// is no bubble either, hiding would leave Brian running and unreachable, so the window minimises instead.
/// Busy and a waiting question change nothing here (a waiting question is shown by the speech box or the window).
pub fn close_decision(c: Close, bubble_on: bool, tray_ok: bool, _busy: bool, _question_waiting: bool) -> CloseAction {
    match c {
        Close::Quit | Close::SessionEnd => CloseAction::Quit,
        Close::X | Close::AltF4 => {
            if tray_ok || bubble_on {
                CloseAction::Hide
            } else {
                CloseAction::Minimize
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuItem {
    pub id: usize,
    pub label: &'static str,
    pub checked: bool,
    pub separator_before: bool,
}

pub fn menu_items(bubble_on: bool, listening: bool) -> Vec<MenuItem> {
    vec![
        MenuItem { id: ID_OPEN, label: "Open Brian", checked: false, separator_before: false },
        MenuItem { id: ID_LISTEN, label: listen_label(listening), checked: false, separator_before: false },
        MenuItem { id: ID_BUBBLE, label: "Show bubble", checked: bubble_on, separator_before: false },
        MenuItem { id: ID_QUIT, label: "Quit Brian", checked: false, separator_before: true },
    ]
}

pub fn event_for_command(id: usize) -> Option<TrayEvent> {
    match id {
        ID_OPEN => Some(TrayEvent::Open),
        ID_BUBBLE => Some(TrayEvent::ToggleBubble),
        ID_LISTEN => Some(TrayEvent::ToggleListening),
        ID_QUIT => Some(TrayEvent::Quit),
        _ => None,
    }
}

pub fn listen_label(listening: bool) -> &'static str {
    if listening { "End listening" } else { "Start listening" }
}

static LISTENING: AtomicBool = AtomicBool::new(false);

pub fn set_listening(on: bool) {
    LISTENING.store(on, Ordering::SeqCst);
}

/// The tooltip with listening without the talk key: it says so whenever the microphone is on.
pub fn tip_now(recording: bool, listening: bool, busy: bool, error: bool) -> &'static str {
    if listening && busy && !recording && !error {
        "Brian: working, listening"
    } else {
        status_tip(recording || listening, busy, error)
    }
}

/// The notification about the tray icon is shown once, ever.
pub fn note_due(already_shown: bool, tray_ok: bool) -> bool {
    !already_shown && tray_ok
}

pub const NOTE_TEXT: &str = "Brian is still running. Right-click the star near the clock to quit.";

pub fn tooltip(test_instance: Option<&str>) -> &'static str {
    if test_instance.is_some() { "Brian (test)" } else { "Brian" }
}

/// What the tray's callback message means. `lparam` low word is the mouse message (or a NIN_ code).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    Open,
    Menu,
    Ignore,
}

pub fn classify(lparam: usize) -> Click {
    match (lparam & 0xFFFF) as u32 {
        0x0202 | 0x0400 | 0x0401 => Click::Open,       // WM_LBUTTONUP, NIN_SELECT, NIN_KEYSELECT
        0x0205 | 0x007B => Click::Menu,                 // WM_RBUTTONUP, WM_CONTEXTMENU
        _ => Click::Ignore,
    }
}

// ---- state shared with the window thread ----

static HWND_V: AtomicIsize = AtomicIsize::new(0);
static OK: AtomicBool = AtomicBool::new(false);
static BUBBLE_ON: AtomicBool = AtomicBool::new(false);
static TB_CREATED: AtomicU32 = AtomicU32::new(0);
static LAST_OPEN: Mutex<Option<std::time::Instant>> = Mutex::new(None);
static EVENTS: Mutex<Vec<TrayEvent>> = Mutex::new(Vec::new());
static NOTE: Mutex<Option<String>> = Mutex::new(None);
static WAKE: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();
static TEST: OnceLock<bool> = OnceLock::new();

/// Is the icon in the notification area right now?
pub fn ok() -> bool {
    OK.load(Ordering::SeqCst)
}

pub fn set_bubble_on(on: bool) {
    BUBBLE_ON.store(on, Ordering::SeqCst);
}

pub fn poll() -> Vec<TrayEvent> {
    std::mem::take(&mut *EVENTS.lock().unwrap_or_else(|e| e.into_inner()))
}

fn push(e: TrayEvent) {
    EVENTS.lock().unwrap_or_else(|e| e.into_inner()).push(e);
    if let Some(w) = WAKE.get() {
        w();
    }
}

/// Show a one-off Windows notification from the tray icon.
pub fn notify(text: &str) {
    let h = HWND_V.load(Ordering::SeqCst);
    if h == 0 {
        return;
    }
    *NOTE.lock().unwrap_or_else(|e| e.into_inner()) = Some(text.to_string());
    unsafe {
        let _ = PostMessageW(Some(HWND(h as *mut _)), WM_NOTE, WPARAM(0), LPARAM(0));
    }
}

/// The tray tooltip for the current state: "Brian: idle", "Brian: listening", "Brian: working", "Brian: error".
pub fn status_tip(listening: bool, busy: bool, error: bool) -> &'static str {
    if error {
        "Brian: error"
    } else if listening {
        "Brian: listening"
    } else if busy {
        "Brian: working"
    } else {
        "Brian: idle"
    }
}

static LAST_TIP: Mutex<&'static str> = Mutex::new("");

/// Update the tooltip only when the state changed (no focus is taken; the icon stays the same).
pub fn set_status(tip: &'static str) {
    let h = HWND_V.load(Ordering::SeqCst);
    if h == 0 || !OK.load(Ordering::SeqCst) {
        return;
    }
    {
        let mut l = LAST_TIP.lock().unwrap_or_else(|e| e.into_inner());
        if *l == tip {
            return;
        }
        *l = tip;
    }
    unsafe {
        let mut nid = base_nid(HWND(h as *mut _));
        nid.uFlags = NIF_TIP;
        nid.szTip = wstr::<128>(tip);
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

/// Take the icon away (every exit path calls this; it is harmless to call twice).
pub fn remove_now() {
    let h = HWND_V.load(Ordering::SeqCst);
    if h == 0 {
        return;
    }
    unsafe {
        let nid = base_nid(HWND(h as *mut _));
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    }
    OK.store(false, Ordering::SeqCst);
}

fn wstr<const N: usize>(s: &str) -> [u16; N] {
    let mut a = [0u16; N];
    for (i, c) in s.encode_utf16().take(N - 1).enumerate() {
        a[i] = c;
    }
    a
}

unsafe fn base_nid(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW::default();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = 1;
    nid
}

unsafe fn load_icon() -> HICON {
    unsafe {
        let dpi = GetDpiForSystem().max(96);
        let (cx, cy) = (GetSystemMetricsForDpi(SM_CXSMICON, dpi), GetSystemMetricsForDpi(SM_CYSMICON, dpi));
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        // resource 1 is the star (assets/brian.ico), picked at the size this DPI needs
        if let Ok(h) = LoadImageW(Some(hinst.into()), PCWSTR(1usize as *const u16), IMAGE_ICON, cx, cy, LR_DEFAULTCOLOR) {
            return HICON(h.0);
        }
        LoadIconW(None, IDI_APPLICATION).unwrap_or_default()
    }
}

unsafe fn add_icon(hwnd: HWND) -> bool {
    unsafe {
        let mut nid = base_nid(hwnd);
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_TRAY;
        nid.hIcon = load_icon();
        nid.szTip = wstr::<128>(tooltip(if *TEST.get().unwrap_or(&false) { Some("test") } else { None }));
        let _ = Shell_NotifyIconW(NIM_DELETE, &base_nid(hwnd)); // a stale icon with the same id
        if !Shell_NotifyIconW(NIM_ADD, &nid).as_bool() {
            return false;
        }
        let mut v = base_nid(hwnd);
        v.Anonymous.uVersion = 4; // NOTIFYICON_VERSION_4: keyboard activation and context-menu messages
        let _ = Shell_NotifyIconW(NIM_SETVERSION, &v);
        true
    }
}

/// Start the tray on its own thread. `wake` repaints the GUI when something was clicked.
pub fn start(test_instance: bool, wake: Box<dyn Fn() + Send + Sync>) {
    let _ = WAKE.set(wake);
    let _ = TEST.set(test_instance);
    std::thread::Builder::new().name("tray".into()).spawn(move || unsafe { run(test_instance) }).ok();
}

unsafe fn run(test_instance: bool) {
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let class = w!("BrianTray");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: hinst.into(),
            lpszClassName: class,
            ..Default::default()
        };
        RegisterClassExW(&wc);
        TB_CREATED.store(RegisterWindowMessageW(w!("TaskbarCreated")), Ordering::SeqCst);
        let title = if test_instance { w!("Brian tray (test)") } else { w!("Brian tray") };
        // a hidden top-level window (not message-only) so that it gets the TaskbarCreated broadcast
        let Ok(hwnd) = CreateWindowExW(WS_EX_TOOLWINDOW, class, title, WS_POPUP, 0, 0, 0, 0, None, None, Some(hinst.into()), None) else {
            crate::runlog::line("tray: could not create the hidden window");
            return;
        };
        HWND_V.store(hwnd.0 as isize, Ordering::SeqCst);
        // Explorer may not be ready yet at login: try a few times
        let mut added = false;
        for attempt in 0..6 {
            if add_icon(hwnd) {
                added = true;
                break;
            }
            crate::runlog::line(&format!("tray: icon not added (attempt {})", attempt + 1));
            let mut m = MSG::default();
            let t0 = std::time::Instant::now();
            while t0.elapsed() < std::time::Duration::from_millis(1000) {
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
                std::thread::sleep(std::time::Duration::from_millis(30));
            }
        }
        OK.store(added, Ordering::SeqCst);
        crate::runlog::line(if added { "tray: icon added" } else { "tray: icon could not be created (the window will minimise instead of hiding when the bubble is off)" });
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}

unsafe fn menu(hwnd: HWND) {
    unsafe {
        let Ok(m) = CreatePopupMenu() else { return };
        for it in menu_items(BUBBLE_ON.load(Ordering::SeqCst), LISTENING.load(Ordering::SeqCst)) {
            if it.separator_before {
                let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
            }
            let label: Vec<u16> = it.label.encode_utf16().chain(std::iter::once(0)).collect();
            let flags = if it.checked { MF_STRING | MF_CHECKED } else { MF_STRING };
            let _ = AppendMenuW(m, flags, it.id, PCWSTR(label.as_ptr()));
        }
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        // the menu closes when clicking elsewhere only if our window is in front first, and WM_NULL follows
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(m, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, p.x, p.y, Some(0), hwnd, None);
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(m);
        if cmd.0 != 0 {
            command(cmd.0 as usize);
        }
    }
}

fn command(id: usize) {
    match event_for_command(id) {
        Some(TrayEvent::Open) => {
            crate::runlog::line("tray: opened from tray");
            push(TrayEvent::Open)
        }
        Some(e) => push(e),
        None => {}
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if msg != 0 && msg == TB_CREATED.load(Ordering::SeqCst) {
            // Explorer restarted: put the icon back
            let added = add_icon(hwnd);
            OK.store(added, Ordering::SeqCst);
            crate::runlog::line(if added { "tray: icon re-added after the taskbar was recreated" } else { "tray: re-adding the icon failed" });
            return LRESULT(0);
        }
        match msg {
            WM_TRAY => {
                match classify(lp.0 as usize) {
                    Click::Open => {
                        // a click can arrive as several messages (WM_LBUTTONUP and NIN_SELECT)
                        let mut last = LAST_OPEN.lock().unwrap_or_else(|e| e.into_inner());
                        if last.map_or(true, |t| t.elapsed() > std::time::Duration::from_millis(300)) {
                            *last = Some(std::time::Instant::now());
                            drop(last);
                            command(ID_OPEN);
                        }
                    }
                    Click::Menu => menu(hwnd),
                    Click::Ignore => {}
                }
                LRESULT(0)
            }
            WM_COMMAND => {
                command(wp.0 & 0xFFFF);
                LRESULT(0)
            }
            WM_NOTE => {
                if let Some(t) = NOTE.lock().unwrap_or_else(|e| e.into_inner()).take() {
                    let mut nid = base_nid(hwnd);
                    nid.uFlags = NIF_INFO;
                    nid.szInfoTitle = wstr::<64>("Brian");
                    nid.szInfo = wstr::<256>(&t);
                    nid.dwInfoFlags = NIIF_INFO;
                    let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                remove_now();
                PostQuitMessage(0);
                LRESULT(0)
            }
            // never hold up a shutdown or sign-out
            WM_QUERYENDSESSION => LRESULT(1),
            WM_ENDSESSION => {
                remove_now();
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_decision_table() {
        use CloseAction::*;
        // X and Alt+F4 hide whenever Brian can still be reached, busy or not, question waiting or not
        for c in [Close::X, Close::AltF4] {
            for bubble in [false, true] {
                for busy in [false, true] {
                    for q in [false, true] {
                        assert_eq!(close_decision(c, bubble, true, busy, q), Hide, "{c:?} bubble={bubble} busy={busy} q={q}");
                    }
                }
            }
            // tray failed: the bubble keeps Brian reachable, without it the window minimises
            assert_eq!(close_decision(c, true, false, false, false), Hide);
            assert_eq!(close_decision(c, true, false, true, true), Hide);
            assert_eq!(close_decision(c, false, false, false, false), Minimize);
            assert_eq!(close_decision(c, false, false, true, true), Minimize);
        }
        for bubble in [false, true] {
            for tray in [false, true] {
                assert_eq!(close_decision(Close::Quit, bubble, tray, true, true), Quit);
                assert_eq!(close_decision(Close::SessionEnd, bubble, tray, true, true), Quit);
            }
        }
    }

    #[test]
    fn menu_has_the_tick_and_a_separator_before_quit() {
        let on = menu_items(true, false);
        let off = menu_items(false, true);
        assert_eq!(on.iter().map(|i| i.label).collect::<Vec<_>>(), ["Open Brian", "Start listening", "Show bubble", "Quit Brian"]);
        assert_eq!(off[1].label, "End listening");
        assert!(on[2].checked && !off[2].checked);
        assert!(!on[0].checked && !on[1].checked && !on[3].checked);
        assert!(on[3].separator_before && !on[0].separator_before && !on[2].separator_before);
        assert_eq!(event_for_command(ID_OPEN), Some(TrayEvent::Open));
        assert_eq!(event_for_command(ID_BUBBLE), Some(TrayEvent::ToggleBubble));
        assert_eq!(event_for_command(ID_QUIT), Some(TrayEvent::Quit));
        assert_eq!(event_for_command(ID_LISTEN), Some(TrayEvent::ToggleListening));
        assert_eq!(event_for_command(9), None);
        assert_eq!(tip_now(false, true, false, false), "Brian: listening");
        assert_eq!(tip_now(false, true, true, false), "Brian: working, listening");
        assert_eq!(tip_now(false, false, false, false), "Brian: idle");
    }

    #[test]
    fn the_note_is_shown_only_once() {
        assert!(note_due(false, true));
        assert!(!note_due(true, true));
        assert!(!note_due(false, false), "no tray icon, no notification");
        assert!(NOTE_TEXT.contains("Right-click the star near the clock"));
    }

    #[test]
    fn status_tips_follow_the_state() {
        assert_eq!(status_tip(false, false, false), "Brian: idle");
        assert_eq!(status_tip(true, true, false), "Brian: listening");
        assert_eq!(status_tip(false, true, false), "Brian: working");
        assert_eq!(status_tip(true, true, true), "Brian: error");
    }

    #[test]
    fn tooltips_and_clicks() {
        assert_eq!(tooltip(None), "Brian");
        assert_eq!(tooltip(Some("a")), "Brian (test)");
        assert_eq!(classify(0x0202), Click::Open);
        assert_eq!(classify(0x0400), Click::Open);
        assert_eq!(classify(0x0205), Click::Menu);
        assert_eq!(classify(0x007B), Click::Menu);
        assert_eq!(classify(0x0201), Click::Ignore);
        assert_eq!(classify(0x0203), Click::Ignore);
    }
}
