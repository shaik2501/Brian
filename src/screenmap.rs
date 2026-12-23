//! The screen map: the element list and picture of the working window, taken again in the background when the
//! watcher sees that a change has settled. A change inside an element's area makes that entry stale. In memory only.
use crate::watch::{self, Change, Rect};
use crate::{apps, screen, uia, winlist};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The most controls kept; a page with this many is not acted on from the map (a second match could be missing).
pub const FULL: usize = 300;
const MAX_AGE: Duration = Duration::from_secs(30);
const BETWEEN: Duration = Duration::from_secs(3);

#[derive(Debug, PartialEq)]
pub struct Freshness {
    /// nothing in the window changed but video and spinners, and no element's area changed
    pub list: bool,
    /// nothing on the screen changed at all
    pub picture: bool,
    pub stale: Vec<bool>,
}

pub fn freshness(window: Rect, elems: &[Rect], changes: Option<&[Change]>) -> Freshness {
    let Some(c) = changes else {
        return Freshness { list: false, picture: false, stale: vec![true; elems.len()] };
    };
    let stale: Vec<bool> = elems.iter().map(|e| c.iter().any(|c| watch::overlaps(c.rect, *e))).collect();
    let list = !c.iter().any(|c| !c.noisy && watch::overlaps(c.rect, window)) && !stale.iter().any(|s| *s);
    Freshness { list, picture: c.is_empty(), stale }
}

struct Map {
    hwnd: isize,
    title: String,
    window: Rect,
    mon: Rect,
    elems: Vec<uia::Elem>,
    frame: screen::Frame,
    seq: u64,
    at: Instant,
    shape: (u32, u8),
}
// the UIA elements are free-threaded (the element scan already hands them between threads)
unsafe impl Send for Map {}

static MAP: Mutex<Option<Map>> = Mutex::new(None);
/// held while the background scan runs, so a job's own scan does not collide with it
pub static SCAN: Mutex<()> = Mutex::new(());
static LOOK: AtomicBool = AtomicBool::new(false);
static STARTED: AtomicBool = AtomicBool::new(false);
static SHAPE: Mutex<(u32, u8)> = Mutex::new((1280, 70));

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Look again as soon as the screen is still (a job ended, an app opened).
pub fn look_ahead() {
    LOOK.store(true, Ordering::SeqCst);
}

pub fn clear() {
    *lock(&MAP) = None;
}

fn current<T>(hwnd: isize, mon: Rect, f: impl FnOnce(&Map, &Freshness) -> Option<T>) -> Option<T> {
    let g = lock(&MAP);
    let m = g.as_ref()?;
    if m.hwnd != hwnd || m.mon != mon || watch::watching() != Some(mon) || m.at.elapsed() > MAX_AGE {
        return None;
    }
    if winlist::rect_of(hwnd) != m.window || apps::title_of(windows::Win32::Foundation::HWND(hwnd as *mut _)) != m.title {
        return None;
    }
    let rects: Vec<Rect> = m.elems.iter().map(|e| e.rect).collect();
    let changes = watch::with_log(|l| l.since(m.seq))?;
    f(m, &freshness(m.window, &rects, changes.as_deref()))
}

/// The whole element list of the window, when it is still true.
pub fn elements(hwnd: isize, mon: Rect) -> Option<Vec<uia::Elem>> {
    current(hwnd, mon, |m, f| (f.list && !m.elems.is_empty()).then(|| m.elems.iter().map(clone_elem).collect()))
}

/// The picture for the model, when the screen has not changed since it was taken.
pub fn picture(hwnd: isize, mon: Rect, max_width: u32, quality: u8) -> Option<screen::Frame> {
    current(hwnd, mon, |m, f| (f.picture && m.shape == (max_width, quality)).then(|| m.frame.clone()))
}

fn clone_elem(e: &uia::Elem) -> uia::Elem {
    uia::Elem { id: e.id, ctype: e.ctype, name: e.name.clone(), cx: e.cx, cy: e.cy, rect: e.rect, el: e.el.clone(), dialog: e.dialog, synthetic: e.synthetic }
}

/// Start the background looker (once). It does nothing unless the watcher is wanted and no job runs.
pub fn start(max_width: u32, quality: u8) {
    *lock(&SHAPE) = (max_width, quality);
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = std::thread::Builder::new().name("brian-map".into()).spawn(|| {
        let mut last = Instant::now() - BETWEEN;
        loop {
            std::thread::sleep(Duration::from_millis(150));
            if !watch::wanted() {
                if !watch::enabled() || !watch::job_running() {
                    clear();
                }
                continue;
            }
            if watch::job_running() {
                continue;
            }
            let hwnd = winlist::root(apps::effective_fg().0 as isize);
            let h = windows::Win32::Foundation::HWND(hwnd as *mut _);
            if hwnd == 0 || apps::exe_of(h).eq_ignore_ascii_case("brian.exe") {
                continue;
            }
            let Some(mon) = monitor_of(hwnd) else { continue };
            watch::ensure(mon);
            // only a change that has settled is looked at
            if watch::with_log(|l| l.still(Instant::now(), Duration::from_millis(300))) != Some(true) {
                continue;
            }
            let asked = LOOK.load(Ordering::SeqCst);
            let shape = *lock(&SHAPE);
            let same = current(hwnd, mon, |_, f| Some(f.list)).unwrap_or(false);
            if (!asked && (same || last.elapsed() < BETWEEN)) || last.elapsed() < Duration::from_millis(500) {
                continue;
            }
            LOOK.store(false, Ordering::SeqCst);
            last = Instant::now();
            refresh(hwnd, mon, shape);
        }
    });
}

/// The screen (as the watcher names it) that holds the middle of a window.
pub fn monitor_of(hwnd: isize) -> Option<Rect> {
    let r = winlist::rect_of(hwnd);
    let mons = screen::monitors().ok()?;
    let i = screen::monitor_at(&mons, (r.0 + r.2) / 2, (r.1 + r.3) / 2)?;
    let m = &mons[i];
    Some((m.x, m.y, m.x + m.w as i32, m.y + m.h as i32))
}

fn refresh(hwnd: isize, mon: Rect, shape: (u32, u8)) {
    let _scan = lock(&SCAN);
    if watch::job_running() {
        return;
    }
    // taken before looking: whatever changes meanwhile makes the entry stale
    let Some(seq) = watch::seq() else { return };
    let h = windows::Win32::Foundation::HWND(hwnd as *mut _);
    let area = (mon.0, mon.1, (mon.2 - mon.0) as u32, (mon.3 - mon.1) as u32);
    let Ok(elems) = uia::collect_in(h, area, FULL, Duration::from_millis(350)) else { return };
    let Some((w, ht, rgba)) = watch::latest(mon) else { return };
    let Ok(frame) = screen::encode(mon.0, mon.1, w, ht, rgba, shape.0, shape.1) else { return };
    *lock(&MAP) = Some(Map { hwnd, title: apps::title_of(h), window: winlist::rect_of(hwnd), mon, elems, frame, seq, at: Instant::now(), shape });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(rect: Rect, noisy: bool) -> Change {
        Change { seq: 1, at: Instant::now(), rect, noisy }
    }

    #[test]
    fn a_change_inside_an_elements_area_makes_that_entry_stale() {
        let window = (0, 0, 1000, 800);
        let elems = [(10, 10, 110, 40), (500, 500, 600, 540)];
        let none = freshness(window, &elems, Some(&[]));
        assert!(none.list && none.picture && none.stale == [false, false]);
        let inside = [change((520, 510, 540, 520), false)];
        let f = freshness(window, &elems, Some(&inside));
        assert!(!f.list && !f.picture && f.stale == [false, true]);
        // a change elsewhere in the window (something new may have appeared) asks for a new list too
        assert!(!freshness(window, &elems, Some(&[change((700, 100, 900, 200), false)])).list);
        // a spinner away from every element leaves the list good, the picture not
        let spin = freshness(window, &elems, Some(&[change((700, 100, 732, 132), true)]));
        assert!(spin.list && !spin.picture);
        // video over an element makes it stale all the same
        assert!(!freshness(window, &elems, Some(&[change((0, 0, 200, 100), true)])).list);
        // another screen changing does not
        assert!(freshness(window, &elems, Some(&[change((2000, 0, 2100, 100), false)])).list);
        assert!(!freshness(window, &elems, None).list);
    }
}
