//! What a job may do to the main window. A job never shows, resizes, moves, raises or focuses it, with two
//! exceptions: an open window lying over the window Brian works in goes behind that window, and a question or
//! permission that the bubble cannot show brings the window up, without the focus.

use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;

/// How long the bubble gets to come up before the window stands in for it.
const BUBBLE_GRACE: Duration = Duration::from_millis(1200);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WinState {
    /// closed to the tray
    pub hidden: bool,
    pub minimized: bool,
    pub maximized: bool,
    /// overlaps the window Brian works in and is in front of it
    pub over_work: bool,
}

impl WinState {
    pub fn on_screen(&self) -> bool {
        !self.hidden && !self.minimized
    }
}

/// Where a job stands, as far as the window is concerned.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Moment {
    /// the job starts, is done, failed or was cancelled
    Edge,
    /// Brian is acting
    Working,
    /// a question or a permission waits
    Waiting,
}

/// The only things a job can send to the main window. None of them takes the focus, moves or resizes it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WinCmd {
    Show,
    Unminimize,
    Raise,
    Behind,
}

pub fn window_cmds(m: Moment, w: WinState, bubble_can_show: bool) -> Vec<WinCmd> {
    let mut v = Vec::new();
    match m {
        Moment::Edge => {}
        Moment::Waiting if !bubble_can_show => {
            if w.hidden {
                v.push(WinCmd::Show);
            }
            if w.minimized {
                v.push(WinCmd::Unminimize);
            }
            v.push(WinCmd::Raise);
        }
        Moment::Working | Moment::Waiting => {
            if w.on_screen() && w.over_work {
                v.push(WinCmd::Behind);
            }
        }
    }
    v
}

/// When the window stands in for the bubble: once per question, and again if it is closed or minimised.
#[derive(Default)]
pub struct Stand {
    since: Option<Instant>,
    done: bool,
}

impl Stand {
    /// Another question: it gets its own turn.
    pub fn reset(&mut self) {
        *self = Stand::default();
    }

    pub fn due(&mut self, now: Instant, pending: bool, bubble_on: bool, bubble_shown: bool, on_screen: bool) -> bool {
        if !pending || (bubble_on && bubble_shown) {
            self.reset();
            return false;
        }
        if self.done && on_screen {
            self.since = None;
            return false;
        }
        let since = *self.since.get_or_insert(now);
        if bubble_on && now.duration_since(since) < BUBBLE_GRACE {
            return false;
        }
        self.since = None;
        self.done = true;
        true
    }
}

// ---------------------------------------------------------------- the real window

pub fn visible(h: HWND) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::IsWindowVisible;
    unsafe { IsWindowVisible(h).as_bool() }
}

/// The window as it is now. `work` (0 = none) is the window Brian works in.
pub fn state(h: HWND, hidden_to_tray: bool, work: isize) -> WinState {
    use windows::Win32::UI::WindowsAndMessaging::{IsIconic, IsZoomed};
    let (minimized, maximized) = unsafe { (IsIconic(h).as_bool(), IsZoomed(h).as_bool()) };
    let hidden = hidden_to_tray || !visible(h);
    let over_work = !hidden && !minimized && work != 0 && work != h.0 as isize && lies_over(h, HWND(work as *mut _));
    WinState { hidden, minimized, maximized, over_work }
}

fn lies_over(h: HWND, work: HWND) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetWindow, GetWindowRect, IsIconic, GW_HWNDNEXT};
    let (mut a, mut b) = (Default::default(), Default::default());
    unsafe {
        if !visible(work) || IsIconic(work).as_bool() || GetWindowRect(h, &mut a).is_err() || GetWindowRect(work, &mut b).is_err() {
            return false;
        }
        if !overlaps((a.left, a.top, a.right, a.bottom), (b.left, b.top, b.right, b.bottom)) {
            return false;
        }
        // in front of it: the working window comes later going down the stack
        let mut next = h;
        for _ in 0..2000 {
            match GetWindow(next, GW_HWNDNEXT) {
                Ok(n) if n == work => return true,
                Ok(n) => next = n,
                Err(_) => return false,
            }
        }
    }
    false
}

fn overlaps(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32)) -> bool {
    a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3
}

/// Carry one command out on the real window. winit is told separately about Show and Unminimize.
pub fn apply(h: HWND, cmd: WinCmd, work: isize) {
    use windows::Win32::UI::WindowsAndMessaging::{SetWindowPos, ShowWindow, HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_SHOWNA, SW_SHOWNOACTIVATE};
    let flags = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE;
    unsafe {
        match cmd {
            // as it was: a maximised window stays maximised
            WinCmd::Show => {
                let _ = ShowWindow(h, SW_SHOWNA);
            }
            // winit would use SW_RESTORE, which takes the focus
            WinCmd::Unminimize => {
                let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            }
            WinCmd::Raise => {
                let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
                let _ = SetWindowPos(h, Some(HWND_NOTOPMOST), 0, 0, 0, 0, flags);
            }
            WinCmd::Behind => {
                let _ = SetWindowPos(h, Some(HWND(work as *mut _)), 0, 0, 0, 0, flags);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn states() -> Vec<(&'static str, WinState)> {
        let base = WinState::default();
        vec![
            ("hidden", WinState { hidden: true, ..base }),
            ("minimised", WinState { minimized: true, ..base }),
            ("maximised", WinState { maximized: true, ..base }),
            ("maximised over the work", WinState { maximized: true, over_work: true, ..base }),
            ("open", base),
            ("open over the work", WinState { over_work: true, ..base }),
        ]
    }

    #[test]
    fn a_job_leaves_the_window_alone_in_every_state() {
        use Moment::*;
        use WinCmd::*;
        for (name, w) in states() {
            for bubble in [true, false] {
                let behind = if w.over_work { vec![Behind] } else { vec![] };
                for (event, m) in [("job start", Edge), ("done", Edge), ("error", Edge), ("cancel", Edge)] {
                    assert_eq!(window_cmds(m, w, bubble), [], "{name}, bubble {bubble}, {event}");
                }
                assert_eq!(window_cmds(Working, w, bubble), behind, "{name}, bubble {bubble}, action");
                for event in ["question", "permission"] {
                    let want = if bubble {
                        behind.clone()
                    } else if w.hidden {
                        vec![Show, Raise]
                    } else if w.minimized {
                        vec![Unminimize, Raise]
                    } else {
                        vec![Raise]
                    };
                    assert_eq!(window_cmds(Waiting, w, bubble), want, "{name}, bubble {bubble}, {event}");
                }
            }
        }
    }

    #[test]
    fn the_window_stands_in_only_when_the_bubble_cannot_show_the_question() {
        let t = Instant::now();
        let later = t + BUBBLE_GRACE;
        let mut s = Stand::default();
        assert!(!s.due(t, true, true, true, false) && !s.due(later, true, true, true, false), "the bubble shows it");
        assert!(!s.due(t, false, false, false, false), "nothing waits");
        // bubble off: at once, also for an open window that may be behind the work
        assert!(s.due(t, true, false, false, true));
        assert!(!s.due(later, true, false, false, true), "once");
        assert!(s.due(later, true, false, false, false), "closed or minimised again");
        // bubble on but not on screen: after a moment
        s.reset();
        assert!(!s.due(t, true, true, false, false));
        assert!(s.due(later, true, true, false, false));
    }

    #[test]
    fn overlap_is_more_than_touching() {
        assert!(overlaps((0, 0, 10, 10), (5, 5, 20, 20)));
        assert!(!overlaps((0, 0, 10, 10), (10, 0, 20, 10)));
    }

    /// Nothing outside the user's own ways in shows, moves, resizes or focuses the window.
    #[test]
    fn no_other_code_shows_moves_or_focuses_the_window() {
        let code = [include_str!("ui.rs"), include_str!("ui_listen.rs"), include_str!("ui_voice.rs"), include_str!("ui_setup.rs")].concat();
        for never in ["InnerSize(", "OuterPosition(", "WindowLevel", "Maximized("] {
            let used = code.lines().filter(|l| l.contains("ViewportCommand::") && l.contains(never)).count();
            assert_eq!(used, 0, "{never}");
        }
        // show_window (bubble, tray, second launch), a normal launch, and the stand-in for the bubble
        for (cmd, n) in [("ViewportCommand::Visible(true)", 2), ("ViewportCommand::Minimized(false)", 2), ("ViewportCommand::Focus", 2)] {
            assert_eq!(code.matches(cmd).count(), n, "{cmd}");
        }
    }
}
