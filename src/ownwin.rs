//! The browser window Brian opened in the current job, and the only rule under which Brian closes it by itself:
//! it carries this job's mark, it was in no list of earlier windows, it has exactly one tab, and that tab is still
//! blank. Anything that cannot be read leaves the window open.

use std::sync::Mutex;
use windows::core::w;
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{GetPropW, PostMessageW, SetPropW, WM_CLOSE};

/// What is kept about the job's own window.
#[derive(Default)]
pub struct Job {
    serial: usize,
    own: isize,
    earlier: Vec<isize>,
    /// a launch that is to replace the own window: the window replaced, and the windows there before the launch
    pending: Option<(isize, Vec<isize>)>,
}

impl Job {
    /// A new job, or the end of one: nothing from before counts any more.
    pub fn clear(&mut self) {
        *self = Job { serial: self.serial + 1, ..Default::default() };
    }
}

/// One look at a window.
pub struct Look {
    pub mark: usize,
    pub title: String,
    pub tabs: Option<usize>,
    pub address: Option<String>,
}

/// The real windows, or made-up ones in the tests.
pub trait Desk {
    fn mark(&mut self, id: isize, serial: usize) -> bool;
    fn mark_of(&mut self, id: isize) -> usize;
    fn look(&mut self, id: isize) -> Look;
    fn close(&mut self, id: isize);
}

fn blank(l: &Look) -> bool {
    let t = l.title.trim().to_lowercase();
    let title = t.starts_with("about:blank") || t.starts_with("new tab");
    let address = l.address.as_deref().map_or(true, |a| {
        let a = a.trim().to_lowercase();
        a.is_empty() || a == "about:blank" || a.trim_end_matches('/') == "chrome://newtab" || a.trim_end_matches('/') == "chrome://new-tab-page"
    });
    title && address
}

impl Job {
    pub fn own(&self) -> isize {
        self.own
    }

    /// Brian opened `id` just now; `earlier` are the windows that were there before it was asked for.
    pub fn remember(&mut self, d: &mut dyn Desk, id: isize, earlier: Vec<isize>) {
        self.own = 0;
        if id != 0 && !earlier.contains(&id) && d.mark(id, self.serial + 1) {
            self.own = id;
            self.earlier = earlier;
        }
    }

    /// Is `id` the window Brian opened in this job? A new window under an old handle carries no mark.
    pub fn is_own(&self, d: &mut dyn Desk, id: isize) -> bool {
        id != 0 && id == self.own && !self.earlier.contains(&id) && d.mark_of(id) == self.serial + 1
    }

    fn may_close(&self, d: &mut dyn Desk, id: isize) -> bool {
        if id == 0 || id != self.own || self.earlier.contains(&id) {
            return false;
        }
        let l = d.look(id);
        l.mark == self.serial + 1 && l.tabs == Some(1) && blank(&l)
    }

    /// Close the own window if it is still an unused blank one. It is looked at twice, the second time right
    /// before the close.
    pub fn close_if_blank(&mut self, d: &mut dyn Desk, id: isize) -> bool {
        if !(self.may_close(d, id) && self.may_close(d, id)) {
            return false;
        }
        d.close(id);
        self.own = 0;
        true
    }

    pub fn replacing(&mut self, old: isize, before: Vec<isize>) {
        self.pending = Some((old, before));
    }

    /// Another action starts, or the awaited window did not come: no later window stands in for it.
    pub fn forget_pending(&mut self) {
        self.pending = None;
    }

    /// The window now worked in, after a launch. When it is the awaited new one, the replaced window is closed
    /// (if still unused) and the new one becomes the own window. True: the old one was closed.
    pub fn adopted(&mut self, d: &mut dyn Desk, now: isize, stopped: bool) -> bool {
        let Some((old, before)) = self.pending.take() else { return false };
        if stopped || now == 0 || now == old || before.contains(&now) {
            return false;
        }
        let closed = self.close_if_blank(d, old);
        self.remember(d, now, before);
        closed
    }
}

pub static JOB: Mutex<Job> = Mutex::new(Job { serial: 0, own: 0, earlier: Vec::new(), pending: None });

pub fn job() -> std::sync::MutexGuard<'static, Job> {
    JOB.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct Screen;

fn hw(id: isize) -> HWND {
    HWND(id as *mut _)
}

impl Desk for Screen {
    fn mark(&mut self, id: isize, serial: usize) -> bool {
        // a window property goes away with its window, so it cannot pass on to a later one with the same handle
        unsafe { SetPropW(hw(id), w!("BrianOwnWindow"), Some(HANDLE(serial as *mut _))) }.is_ok()
    }

    fn mark_of(&mut self, id: isize) -> usize {
        unsafe { GetPropW(hw(id), w!("BrianOwnWindow")) }.0 as usize
    }

    fn look(&mut self, id: isize) -> Look {
        Look {
            mark: self.mark_of(id),
            tabs: crate::uia::tab_count(hw(id)),
            address: crate::uia::address_of(hw(id)),
            title: crate::apps::title_of(hw(id)),
        }
    }

    fn close(&mut self, id: isize) {
        unsafe {
            let _ = PostMessageW(Some(hw(id)), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[derive(Clone)]
    struct Win {
        mark: usize,
        title: &'static str,
        tabs: Option<usize>,
        address: Option<&'static str>,
    }

    #[derive(Default)]
    struct Fake {
        wins: HashMap<isize, Win>,
        closed: Vec<isize>,
        /// after this many looks the page is loaded
        loads_after: Option<u32>,
    }

    impl Desk for Fake {
        fn mark(&mut self, id: isize, serial: usize) -> bool {
            self.wins.get_mut(&id).map(|w| w.mark = serial).is_some()
        }
        fn mark_of(&mut self, id: isize) -> usize {
            self.wins[&id].mark
        }
        fn look(&mut self, id: isize) -> Look {
            if let Some(n) = self.loads_after {
                if n == 0 {
                    self.wins.get_mut(&id).unwrap().title = "Inbox - Google Chrome";
                }
                self.loads_after = Some(n.saturating_sub(1));
            }
            let w = self.wins[&id].clone();
            Look { mark: w.mark, title: w.title.into(), tabs: w.tabs, address: w.address.map(String::from) }
        }
        fn close(&mut self, id: isize) {
            self.closed.push(id);
        }
    }

    const BLANK: Win = Win { mark: 0, title: "about:blank - Google Chrome", tabs: Some(1), address: Some("about:blank") };

    /// Window 1 is the user's, window 7 the one Brian opened.
    fn own(w: Win) -> (Job, Fake) {
        let (mut j, mut d) = (Job::default(), Fake::default());
        d.wins.insert(1, BLANK);
        d.wins.insert(7, w);
        j.remember(&mut d, 7, vec![1]);
        (j, d)
    }

    fn closes(w: Win) -> bool {
        let (mut j, mut d) = own(w);
        j.close_if_blank(&mut d, 7)
    }

    #[test]
    fn only_an_unused_blank_window_with_one_tab_is_closed() {
        assert!(closes(BLANK));
        assert!(closes(Win { title: "New Tab - Google Chrome", address: Some(""), ..BLANK }));
        assert!(closes(Win { address: None, ..BLANK }), "title is enough where the address cannot be read");
        assert!(!closes(Win { title: "Compose: draft - Google Chrome", address: Some("mail.example/compose"), ..BLANK }), "a draft");
        assert!(!closes(Win { title: "lofi - YouTube - Google Chrome", ..BLANK }), "a playing video");
        assert!(!closes(Win { address: Some("example.com/form"), ..BLANK }), "a page still loading");
        assert!(!closes(Win { tabs: Some(2), ..BLANK }), "two tabs");
        assert!(!closes(Win { tabs: None, ..BLANK }), "tabs not readable");
        assert!(!closes(Win { title: "", ..BLANK }));
    }

    #[test]
    fn a_page_that_loads_between_the_check_and_the_close_stays() {
        let (mut j, mut d) = own(BLANK);
        d.loads_after = Some(1);
        assert!(!j.close_if_blank(&mut d, 7));
        assert!(d.closed.is_empty());
    }

    #[test]
    fn a_failed_adoption_or_another_job_closes_nothing_later() {
        let (mut j, mut d) = own(BLANK);
        j.replacing(7, vec![1, 7]);
        assert!(!j.adopted(&mut d, 7, false), "the new window did not come");
        d.wins.insert(9, BLANK);
        assert!(!j.adopted(&mut d, 9, false), "a later window does not stand in for it");
        j.replacing(7, vec![1, 7]);
        j.forget_pending();
        assert!(!j.adopted(&mut d, 9, false));
        j.replacing(7, vec![1, 7]);
        j.clear();
        assert!(!j.adopted(&mut d, 9, false) && !j.close_if_blank(&mut d, 7) && !j.is_own(&mut d, 7), "another job");
        assert!(d.closed.is_empty());
        let (mut j, mut d) = own(BLANK);
        d.wins.insert(9, BLANK);
        j.replacing(7, vec![1, 7]);
        assert!(!j.adopted(&mut d, 9, true), "stopped");
    }

    #[test]
    fn the_replaced_blank_window_is_closed_and_the_new_one_taken() {
        let (mut j, mut d) = own(BLANK);
        d.wins.insert(9, Win { title: "YouTube - Google Chrome", ..BLANK });
        j.replacing(7, vec![1, 7]);
        assert!(j.adopted(&mut d, 9, false));
        assert_eq!(d.closed, [7]);
        assert!(j.is_own(&mut d, 9) && !j.close_if_blank(&mut d, 9));
    }

    #[test]
    fn a_reused_handle_and_the_users_window_are_never_closed() {
        let (mut j, mut d) = own(BLANK);
        d.wins.insert(7, BLANK); // gone, and a new blank window under the same handle
        assert!(!j.is_own(&mut d, 7) && !j.close_if_blank(&mut d, 7));
        assert!(!j.close_if_blank(&mut d, 1), "the user's window");
        j.remember(&mut d, 1, vec![1]);
        assert!(!j.close_if_blank(&mut d, 1), "was there before");
        assert!(d.closed.is_empty());
    }
}
