//! "Do it on the primary screen": for that whole job Brian sends no click, key or focus change anywhere else.
//! Screens are told apart by the primary one (it holds the origin) and by position, never by size.
use std::sync::Mutex;

pub type Rect = (i32, i32, i32, i32);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Named {
    Primary,
    Number(usize),
    Other,
    Left,
    Right,
}

/// The screen a command names, as people say it: "primary", "main", "first", "second", "other screen", "window 2".
pub fn named(cmd: &str) -> Option<Named> {
    let l = cmd.to_lowercase();
    let w: Vec<&str> = l.split(|c: char| !c.is_alphanumeric()).filter(|x| !x.is_empty()).collect();
    let number = |x: &str| match x {
        "1" | "one" => Some(1),
        "2" | "two" => Some(2),
        "3" | "three" => Some(3),
        _ => None,
    };
    for (i, x) in w.iter().enumerate() {
        let screen = matches!(*x, "screen" | "monitor" | "display");
        if screen {
            match i.checked_sub(1).map(|p| w[p]) {
                Some("primary" | "main" | "first") => return Some(Named::Primary),
                Some("second" | "secondary") => return Some(Named::Number(2)),
                Some("third") => return Some(Named::Number(3)),
                Some("other") => return Some(Named::Other),
                Some("left") => return Some(Named::Left),
                Some("right") => return Some(Named::Right),
                _ => {}
            }
        }
        // "screen 2", "monitor one", and "window 2" (people's word for the second screen)
        if screen || (*x == "window" && i.checked_sub(1).map_or(true, |p| matches!(w[p], "on" | "in" | "to" | "use"))) {
            if let Some(n) = w.get(i + 1).and_then(|n| number(n)) {
                return Some(if n == 1 { Named::Primary } else { Named::Number(n) });
            }
        }
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Choice {
    pub index: usize,
    /// what to call it: "primary screen", "second screen" ...
    pub name: &'static str,
    /// only one screen is connected and another one was named
    pub only_one: bool,
}

/// Marks a refusal because what is needed is on another screen: Brian then asks the user.
pub const ELSEWHERE: &str = "is only on the other screen";

/// Test instances only (BRIAN_TEST_NO_INPUT): no focus change is ever sent, so a failed screen check shows in the log.
pub fn dry_run() -> bool {
    std::env::var("BRIAN_TEST_INSTANCE").ok().and_then(|s| crate::single::test_suffix(&s)).is_some() && std::env::var_os("BRIAN_TEST_NO_INPUT").is_some()
}

pub const ONLY_ONE: &str = "Only one screen is connected, so I'm using this one.";

fn holds(r: Rect, p: (i32, i32)) -> bool {
    p.0 >= r.0 && p.0 < r.2 && p.1 >= r.1 && p.1 < r.3
}

/// Which monitor that is. `user` is the monitor the user is on now.
pub fn resolve(n: Named, mons: &[Rect], user: Option<usize>) -> Option<Choice> {
    if mons.is_empty() {
        return None;
    }
    let primary = mons.iter().position(|m| holds(*m, (0, 0))).unwrap_or(0);
    let mut others: Vec<usize> = (0..mons.len()).filter(|i| *i != primary).collect();
    others.sort_by_key(|i| (mons[*i].0, mons[*i].1));
    if others.is_empty() {
        return Some(Choice { index: 0, name: "only screen", only_one: !matches!(n, Named::Primary) });
    }
    let by_x = |i: &usize| (mons[*i].0, mons[*i].1);
    let (index, name) = match n {
        Named::Primary => (primary, "primary screen"),
        Named::Number(k) => (others[k.saturating_sub(2).min(others.len() - 1)], if k == 2 { "second screen" } else { "third screen" }),
        Named::Other => {
            let u = user.unwrap_or(primary);
            ((0..mons.len()).find(|i| *i != u).unwrap_or(primary), "other screen")
        }
        Named::Left => ((0..mons.len()).min_by_key(by_x)?, "left screen"),
        Named::Right => ((0..mons.len()).max_by_key(by_x)?, "right screen"),
    };
    Some(Choice { index, name, only_one: false })
}

/// A window belongs to the screen that holds its centre.
pub fn window_on(mon: Rect, win: Rect) -> bool {
    holds(mon, ((win.0 + win.2) / 2, (win.1 + win.3) / 2))
}

pub fn point_on(mon: Rect, p: (i32, i32)) -> bool {
    holds(mon, p)
}

static LOCK: Mutex<Option<(usize, Rect, &'static str)>> = Mutex::new(None);

pub fn set(l: Option<(usize, Rect, &'static str)>) {
    *LOCK.lock().unwrap_or_else(|e| e.into_inner()) = l;
}

pub fn get() -> Option<(usize, Rect, &'static str)> {
    *LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn refusal(what: &str) -> anyhow::Error {
    let name = get().map_or("named screen", |l| l.2);
    anyhow::anyhow!("{what}: it is not on the {name}, and the user asked to stay there. Do not go to the other screen; ask_user what to do if what you need is only there.")
}

pub fn allows_point(x: i32, y: i32) -> bool {
    get().map_or(true, |(_, m, _)| point_on(m, (x, y)))
}

/// A window's rectangle; a minimised one counts where it will come back.
fn window_rect(id: isize) -> Option<Rect> {
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowPlacement, GetWindowRect, IsIconic, WINDOWPLACEMENT};
    let h = HWND(id as *mut _);
    unsafe {
        if IsIconic(h).as_bool() {
            let mut wp = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            GetWindowPlacement(h, &mut wp).ok()?;
            let r = wp.rcNormalPosition;
            return Some((r.left, r.top, r.right, r.bottom));
        }
        let mut r = RECT::default();
        GetWindowRect(h, &mut r).ok()?;
        Some((r.left, r.top, r.right, r.bottom))
    }
}

pub fn allows_window(id: isize) -> bool {
    get().map_or(true, |(_, m, _)| window_rect(id).is_some_and(|r| window_on(m, r)))
}

pub fn check_point(x: i32, y: i32) -> anyhow::Result<()> {
    if allows_point(x, y) { Ok(()) } else { Err(refusal("not pressed")) }
}

/// Keys go to the window in front.
pub fn check_front() -> anyhow::Result<()> {
    if get().is_none() || allows_window(crate::apps::fg().0 as isize) { Ok(()) } else { Err(refusal("nothing was typed or pressed")) }
}

/// The key combination for the log: named keys and shortcuts only, never what is being typed.
pub fn key_label(spec: &str) -> String {
    let parts: Vec<String> = spec.split('+').map(|p| p.trim().to_lowercase()).filter(|p| !p.is_empty()).collect();
    let typed = parts.iter().rev().skip(1).all(|p| p == "shift") && parts.last().map_or(true, |p| p.chars().count() == 1);
    if typed { "a character".into() } else { parts.join("+").chars().take(40).collect() }
}

/// "chrome.exe on the primary screen" / "... on the screen at -1920,0": the process and screen, never a title.
pub fn describe_window(id: isize) -> String {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    if id == 0 {
        return "no window".into();
    }
    let h = HWND(id as *mut _);
    let exe = crate::apps::exe_of(h);
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    let screen = unsafe {
        if GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() {
            if mi.dwFlags & 1 != 0 { "the primary screen".to_string() } else { format!("the screen at {},{}", mi.rcMonitor.left, mi.rcMonitor.top) }
        } else {
            "an unknown screen".to_string()
        }
    };
    format!("{} on {screen}", if exe.is_empty() { "unknown process" } else { &exe })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// a main screen and a bigger one to its left (negative coordinates)
    const MONS: [Rect; 2] = [(-2560, -200, 0, 1240), (0, 0, 1920, 1080)];

    #[test]
    fn screens_as_people_say_them() {
        for t in ["delete it on the primary screen", "On the main monitor, open Chrome", "use the first display", "open notepad on screen 1", "on window one please"] {
            assert_eq!(named(t), Some(Named::Primary), "{t}");
        }
        for t in ["on the second screen", "open it on window 2", "on monitor two"] {
            assert_eq!(named(t), Some(Named::Number(2)), "{t}");
        }
        assert_eq!(named("play it on the other screen"), Some(Named::Other));
        for t in ["open the second window", "go to the main page", "open window 2 of the report", "display the first result", "scroll down"] {
            assert_eq!(named(t), None, "{t}");
        }
    }

    #[test]
    fn primary_is_found_by_position_not_size() {
        assert_eq!(resolve(Named::Primary, &MONS, Some(0)).unwrap().index, 1);
        assert_eq!(resolve(Named::Number(2), &MONS, Some(1)).unwrap().index, 0);
        assert_eq!(resolve(Named::Other, &MONS, Some(0)).unwrap().index, 1);
        assert_eq!(resolve(Named::Other, &MONS, Some(1)).unwrap().index, 0);
        assert_eq!(resolve(Named::Left, &MONS, None).unwrap().index, 0);
        let one = resolve(Named::Other, &MONS[1..], Some(0)).unwrap();
        assert!(one.index == 0 && one.only_one);
        assert!(!resolve(Named::Primary, &MONS[1..], None).unwrap().only_one);
    }

    #[test]
    fn points_and_windows_off_the_screen_are_refused() {
        let p = MONS[1];
        assert!(point_on(p, (5, 5)) && !point_on(p, (-5, 5)) && !point_on(p, (1920, 5)));
        assert!(window_on(p, (-100, 0, 500, 400)) && !window_on(p, (-900, 0, 100, 400)));
        assert!(window_on(MONS[0], (-900, -150, 100, 400)));
    }

    #[test]
    fn keys_are_logged_by_name_and_typing_never_is() {
        assert_eq!(key_label("Ctrl+L"), "ctrl+l");
        assert_eq!(key_label("enter"), "enter");
        for t in ["a", "shift+a", "7", "+"] {
            assert_eq!(key_label(t), "a character", "{t}");
        }
    }
}
