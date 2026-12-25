//! Which window Brian works in, and when the user's own input matters. Everything here is a pure function over
//! a list of windows, the monitors, the cursor and the recent-use order, so it is tested without a desktop.
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub struct Win {
    pub id: isize,
    pub title: String,
    pub exe: String,
    /// left, top, right, bottom in virtual-desktop pixels
    pub rect: (i32, i32, i32, i32),
    /// Brian's own windows (bubble, speech box, main window, permission card)
    pub brian: bool,
    /// click-through overlays and tool windows
    pub overlay: bool,
    /// the taskbar and the desktop
    pub shell: bool,
    pub minimized: bool,
    pub maximized: bool,
    /// 0 = top of the stacking order
    pub z: usize,
    /// larger = used more recently
    pub last_used: u64,
}

impl Win {
    pub fn real(&self) -> bool {
        !self.brian && !self.overlay && !self.shell && !self.minimized
    }
    pub fn app(&self) -> String {
        let e = self.exe.to_lowercase();
        let n = e.rsplit(['\\', '/']).next().unwrap_or("").trim_end_matches(".exe").to_string();
        if n == "applicationframehost" {
            // a Store app: its title names it, so two Store apps never share an identity
            let first = self.title.split(" - ").next().unwrap_or("").trim().to_lowercase();
            if !first.is_empty() {
                return first;
            }
        }
        n
    }
}

#[derive(Clone, Debug, Default)]
pub struct Scene {
    pub wins: Vec<Win>,
    /// monitor rectangles, index = monitor number - 1 (one may sit at negative X)
    pub mons: Vec<(i32, i32, i32, i32)>,
    pub cursor: (i32, i32),
    /// window with keyboard focus when the talk key went down (Brian's own windows excluded by the caller)
    pub focus: Option<isize>,
    /// work area of each monitor (without the taskbar); empty = use `mons`
    pub work: Vec<(i32, i32, i32, i32)>,
    /// display scale of each monitor in percent (100, 125, 150 ...); empty = 100
    pub scales: Vec<u32>,
    /// installed app names (Start menu), lower case
    pub installed: Vec<String>,
    /// apps (exe stems) making sound right now: their windows are being watched or listened to
    pub playing: Vec<String>,
    /// the real app (exe stem) behind each Store-app frame window, by window id
    pub hosted: Vec<(isize, String)>,
}

pub type Rect = (i32, i32, i32, i32);

fn inside(r: (i32, i32, i32, i32), p: (i32, i32)) -> bool {
    p.0 >= r.0 && p.0 < r.2 && p.1 >= r.1 && p.1 < r.3
}

impl Scene {
    /// The usable area of a monitor: nothing placed in it goes under the taskbar.
    pub fn area(&self, i: usize) -> Rect {
        self.work.get(i).copied().unwrap_or(self.mons[i])
    }
    pub fn scale(&self, i: usize) -> u32 {
        self.scales.get(i).copied().filter(|s| *s > 0).unwrap_or(100)
    }
    pub fn monitor_at(&self, p: (i32, i32)) -> Option<usize> {
        self.mons.iter().position(|m| inside(*m, p))
    }
    /// The monitor holding most of a window (by its centre).
    pub fn monitor_of(&self, w: &Win) -> Option<usize> {
        self.monitor_at(((w.rect.0 + w.rect.2) / 2, (w.rect.1 + w.rect.3) / 2))
    }
    pub fn top_at(&self, p: (i32, i32)) -> Option<&Win> {
        self.wins.iter().filter(|w| !w.minimized && inside(w.rect, p)).min_by_key(|w| w.z)
    }
    fn recent_real<'a>(&'a self, mon: Option<usize>) -> Option<&'a Win> {
        self.wins.iter().filter(|w| w.real() && (mon.is_none() || self.monitor_of(w) == mon)).max_by_key(|w| w.last_used)
    }
    pub fn find(&self, id: isize) -> Option<&Win> {
        self.wins.iter().find(|w| w.id == id)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Pick {
    Window(isize),
    /// the named app is not open: open it
    OpenApp(String),
    Ask(String),
    /// no window to work in and nothing to restore: start from the desktop
    Desktop,
}

/// `last_used` from here up marks the minimised window the user was in last (foreground history).
pub const LAST_USED_MARK: u64 = 2_000_000;

/// The minimised window to bring back: the one used last, else the one lowest in the stack (where minimising puts it).
fn minimized_window<'a>(scene: &'a Scene, app: Option<&str>) -> Option<&'a Win> {
    scene
        .wins
        .iter()
        .filter(|w| w.minimized && !w.brian && !w.overlay && !w.shell && app.map_or(true, |a| crate::apps::norm(&w.app()) == crate::apps::norm(a)))
        .max_by_key(|w| (w.last_used >= LAST_USED_MARK, w.z))
}

/// Does the command open an app or a website (so no old window needs to come back)?
fn opens_something(cmd: &str, scene: &Scene) -> bool {
    let l = format!(" {} ", cmd.to_lowercase());
    matches!(named_thing(cmd, scene), Some(Named::Site(_))) || [" open ", " launch ", " start ", " visit ", " go to "].iter().any(|v| l.contains(v))
}

const ALIASES: &[(&str, &str)] = &[("edge", "msedge"), ("chrome", "chrome"), ("firefox", "firefox"), ("code", "code"), ("vs code", "code"), ("word", "winword"), ("excel", "excel"), ("notepad", "notepad"), ("explorer", "explorer"), ("file explorer", "explorer"), ("terminal", "windowsterminal"), ("slack", "slack"), ("outlook", "outlook")];

/// App the command names ("in Chrome"), as an exe stem.
fn named_app(cmd: &str, scene: &Scene) -> Option<String> {
    let c = format!(" {} ", cmd.to_lowercase().replace(|ch: char| !ch.is_alphanumeric() && ch != ' ', " "));
    if let Some((_, stem)) = ALIASES.iter().find(|(a, _)| c.contains(&format!(" {a} "))) {
        return Some(stem.to_string());
    }
    // open windows, minimised ones too, compared without spaces and hyphens ("anti gravity" = antigravity)
    let stems: Vec<String> = scene.wins.iter().filter(|w| !w.brian && !w.overlay && !w.shell).map(|w| w.app()).filter(|a| a.len() >= 3).collect();
    // "open X" with X installed: only that app's window counts, never a similar one
    if let Some((name, _)) = installed_named(cmd, scene) {
        return stems.into_iter().find(|a| crate::apps::norm(a) == crate::apps::norm(&name));
    }
    let words: Vec<&str> = c.split_whitespace().collect();
    (1..=3).rev().flat_map(|n| words.windows(n)).map(|w| w.concat()).find_map(|g| stems.iter().find(|a| crate::apps::norm(a) == g).cloned())
}

/// The installed app an "open X" command means, and the other names that fit just as well.
fn installed_named(cmd: &str, scene: &Scene) -> Option<(String, Vec<String>)> {
    let want = open_name(cmd)?;
    let names: Vec<&str> = scene.installed.iter().map(String::as_str).collect();
    let mut d = crate::apps::distinct(&names, &crate::apps::match_names(&want, &names));
    if d.is_empty() {
        return None;
    }
    Some((d.remove(0), d))
}

/// Monitor the command names ("on the left screen", "on the other monitor", "on the second monitor").
fn named_monitor(cmd: &str, scene: &Scene, cursor_mon: Option<usize>) -> Option<usize> {
    let c = cmd.to_lowercase();
    let has = |w: &str| c.contains(w);
    if !(has("screen") || has("monitor") || has("display")) || scene.mons.len() < 2 {
        return None;
    }
    let mut order: Vec<usize> = (0..scene.mons.len()).collect();
    order.sort_by_key(|i| scene.mons[*i].0);
    if has("left") {
        return order.first().copied();
    }
    if has("right") {
        return order.last().copied();
    }
    if has("other") || has("second") {
        return cursor_mon.and_then(|m| (0..scene.mons.len()).find(|i| *i != m));
    }
    None
}

fn wants_second_window(cmd: &str) -> bool {
    let c = cmd.to_lowercase();
    c.contains("second window") || c.contains("other window") || c.contains("another window")
}

/// Decide at the moment the talk key goes down (or Run is pressed). `prev` is the previous task's window and
/// `follow_up` says the command continues that task ("now scroll down").
pub fn choose_window(cmd: &str, scene: &Scene, prev: Option<isize>, follow_up: bool) -> Pick {
    let cursor_mon = scene.monitor_at(scene.cursor);
    let under = scene.top_at(scene.cursor).filter(|w| w.real());
    let named = named_app(cmd, scene);
    let mon_named = named_monitor(cmd, scene, cursor_mon);

    // "second window": the other window of the named or current app, else the window on the other monitor
    if wants_second_window(cmd) {
        let app = named.clone().or_else(|| under.map(|w| w.app()));
        if let Some(app) = app {
            let of_app: Vec<&Win> = scene.wins.iter().filter(|w| w.real() && w.app() == app).collect();
            if of_app.len() == 2 {
                let cur = under.filter(|u| u.app() == app).map(|u| u.id).or(prev);
                let other = of_app.iter().find(|w| Some(w.id) != cur).or(of_app.first());
                return Pick::Window(other.unwrap().id);
            }
        }
        if let (Some(cm), Some(u)) = (cursor_mon, under) {
            let other: Vec<&Win> = scene.wins.iter().filter(|w| w.real() && scene.monitor_of(w).map_or(false, |m| m != cm)).collect();
            if other.len() == 1 && u.id != other[0].id {
                return Pick::Window(other[0].id);
            }
        }
        return Pick::Ask("Which window do you mean? Say the app or the screen, for example \"the Chrome window on the left screen\".".into());
    }

    if let Some(app) = named {
        let mut cands: Vec<&Win> = scene.wins.iter().filter(|w| w.real() && crate::apps::norm(&w.app()) == crate::apps::norm(&app)).collect();
        if let Some(m) = mon_named {
            let on: Vec<&Win> = cands.iter().copied().filter(|w| scene.monitor_of(w) == Some(m)).collect();
            if !on.is_empty() {
                cands = on;
            }
        }
        if cands.is_empty() {
            if let Some(w) = minimized_window(scene, Some(&app)) {
                return Pick::Window(w.id);
            }
            return if ALIASES.iter().any(|(_, s)| *s == app) { Pick::OpenApp(app) } else { Pick::Ask(format!("I can't find a window for {app}. Which one should I use?")) };
        }
        // several fit: the one on the screen with the cursor, then the most recently used
        cands.sort_by_key(|w| (std::cmp::Reverse(scene.monitor_of(w) == cursor_mon), std::cmp::Reverse(w.last_used)));
        return Pick::Window(cands[0].id);
    }
    if let Some(m) = mon_named {
        if let Some(w) = scene.recent_real(Some(m)) {
            return Pick::Window(w.id);
        }
        return Pick::Ask("There is no window on that screen. Which one should I use?".into());
    }
    // a follow-up stays with the previous window, unless the cursor now rests on a different real window
    if follow_up {
        if let Some(p) = prev.and_then(|p| scene.find(p)).filter(|w| w.real()) {
            let moved_elsewhere = under.map_or(false, |u| u.id != p.id) && cmd.to_lowercase().contains("here");
            if !moved_elsewhere {
                return Pick::Window(p.id);
            }
        }
    }
    // nothing named: the top real window under the cursor; else the latest real window on that screen; else anywhere
    if let Some(u) = under {
        return Pick::Window(u.id);
    }
    // the cursor rests on Brian's own window: the user's last other window on that screen, else the screen itself
    if scene.top_at(scene.cursor).is_some_and(|w| w.brian && !w.overlay) {
        return scene.recent_real(cursor_mon).map_or(Pick::Desktop, |w| Pick::Window(w.id));
    }
    if let Some(w) = scene.recent_real(cursor_mon).or_else(|| scene.recent_real(None)) {
        return Pick::Window(w.id);
    }
    match minimized_window(scene, None) {
        Some(w) if !opens_something(cmd, scene) => Pick::Window(w.id),
        _ => Pick::Desktop,
    }
}

/// "Open X" opens on the screen with the cursor (None when there is no monitor info: use the default).
pub fn open_on_monitor(scene: &Scene) -> Option<usize> {
    scene.monitor_at(scene.cursor)
}

/// A page is only replaced when it is blank; anything else gets a new tab.
pub fn needs_new_tab(current_title: &str) -> bool {
    let t = current_title.to_lowercase();
    !(t.is_empty() || t.contains("new tab") || t.contains("about:blank") || t.contains("start page"))
}

// ---------------------------------------------------------------- the target during the task

#[derive(Clone, Debug, PartialEq)]
pub enum TargetState {
    Fine,
    /// moved, resized or minimised by the user: pause, then look again
    Changed,
    /// closed: ask
    Gone,
}

pub fn target_state(scene: &Scene, id: isize, last_rect: (i32, i32, i32, i32)) -> TargetState {
    match scene.find(id) {
        None => TargetState::Gone,
        Some(w) if w.minimized || w.rect != last_rect => TargetState::Changed,
        Some(_) => TargetState::Fine,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InputKind {
    Move,
    Click,
    Scroll,
    Key,
}

/// Does a real input event pause the task? Only clicks and scrolls over the target window, and typing while the
/// target is the active window. Moving the mouse never does; neither does anything in other windows.
pub fn pauses_task(kind: InputKind, target: isize, window_under_cursor: isize, foreground: isize) -> bool {
    match kind {
        InputKind::Move => false,
        InputKind::Click | InputKind::Scroll => window_under_cursor == target,
        InputKind::Key => foreground == target,
    }
}

// ---------------------------------------------------------------- the real mouse and keyboard

pub const QUIET_GAP: Duration = Duration::from_millis(700);
pub const GAP_NOTICE_AFTER: Duration = Duration::from_secs(15);
pub const GAP_NOTICE: &str = "I need the mouse for a moment. Pause your typing.";

#[derive(Clone, Debug, PartialEq)]
pub enum Gap {
    /// no real input for 700 ms: run now, briefly
    Go,
    Wait,
    /// still waiting after 15 s: show the notice and keep waiting (never force)
    WaitWithNotice,
}

/// `last_real_input`: the last real mouse or keyboard input anywhere; `waiting_since`: when the action started waiting.
pub fn real_input_gap(now: Instant, last_real_input: Option<Instant>, waiting_since: Instant) -> Gap {
    let quiet = last_real_input.map_or(true, |t| now.saturating_duration_since(t) >= QUIET_GAP);
    if quiet {
        Gap::Go
    } else if now.saturating_duration_since(waiting_since) >= GAP_NOTICE_AFTER {
        Gap::WaitWithNotice
    } else {
        Gap::Wait
    }
}

/// Split long text into chunks; focus is checked before each one.
pub fn chunks(text: &str, n: usize) -> Vec<String> {
    let cs: Vec<char> = text.chars().collect();
    cs.chunks(n.max(1)).map(|c| c.iter().collect()).collect()
}

/// Type chunk by chunk. `focus_ok` is asked right before each chunk; the first failure stops at once, so no text
/// can land in another window. Returns how many characters were typed.
pub fn type_guarded(text: &str, n: usize, mut focus_ok: impl FnMut() -> bool, mut send: impl FnMut(&str)) -> usize {
    let mut done = 0;
    for c in chunks(text, n) {
        if !focus_ok() {
            break;
        }
        send(&c);
        done += c.chars().count();
    }
    done
}

// ---------------------------------------------------------------- the user's window, and keeping out of it

fn overlaps(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32)) -> bool {
    a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3
}

/// The user's window: the one with keyboard focus when the talk key went down (Brian's own excluded).
pub fn user_window(scene: &Scene) -> Option<&Win> {
    scene.focus.and_then(|f| scene.find(f)).filter(|w| w.real())
}

/// Windows Brian must never cover, move, resize or hide: the focused window, and the window under the cursor
/// when the cursor is on a different screen.
pub fn protected(scene: &Scene) -> Vec<isize> {
    let mut v = Vec::new();
    let user = user_window(scene);
    if let Some(u) = user {
        v.push(u.id);
    }
    let user_mon = user.and_then(|u| scene.monitor_of(u));
    if scene.monitor_at(scene.cursor) != user_mon {
        if let Some(c) = scene.top_at(scene.cursor).filter(|w| w.real()) {
            if !v.contains(&c.id) {
                v.push(c.id);
            }
        }
    }
    // windows being watched or listened to (their app is playing sound) and real full-screen windows, on any screen
    for w in scene.wins.iter().filter(|w| w.real()) {
        if !v.contains(&w.id) && (is_playing(scene, w) || fills_monitor(scene, w)) {
            v.push(w.id);
        }
    }
    v
}

/// The window's app is making sound right now.
pub fn is_playing(scene: &Scene, w: &Win) -> bool {
    if scene.playing.is_empty() {
        return false;
    }
    let stem = w.exe.to_lowercase().rsplit(['\\', '/']).next().unwrap_or("").trim_end_matches(".exe").to_string();
    let others: Vec<String> = scene.wins.iter().map(|x| x.exe.to_lowercase().rsplit(['\\', '/']).next().unwrap_or("").trim_end_matches(".exe").to_string()).filter(|s| s != "applicationframehost").collect();
    crate::playing::window_is_playing(&stem, w.id, &scene.hosted, &scene.playing, &others)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Job {
    /// about what is in front of the user: works in the user's window
    Front,
    /// another app, site or chat: happens on the other screen
    Separate,
    Unclear,
}


#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    /// work in the user's own window (under the pause and gap rules)
    InUserWindow(isize),
    /// it is already visible away from the user's window: use it where it is
    UseWhereItIs(isize),
    /// move this window to that monitor's work area; a maximised window stays maximised
    MoveTo { id: isize, mon: usize, keep_maximized: bool },
    /// open the app there, without taking focus
    OpenOn { app: String, mon: usize },
    /// the site would be a tab in the user's browser: open a separate browser window there, never switch their tab
    NewBrowserWindowOn { mon: usize },
    /// one screen with room: place the window beside the user's window
    Beside { app: String, left: i32, right: i32 },
    /// one screen without room
    AskCover(String),
    /// the setting is off: today's behaviour
    Default,
}

pub const COVER_QUESTION: &str = "I need to cover your window for this. Is that OK?";
const MIN_ROOM: i32 = 640;

/// Where a separate job happens. `existing` is an already open window of the target app; `tab_in_user_browser`
/// says the target site is, or would be, a tab in the user's browser window.
pub fn place_job(scene: &Scene, job: Job, target_app: &str, existing: Option<&Win>, tab_in_user_browser: bool, other_screen_on: bool) -> Place {
    let Some(user) = user_window(scene) else { return Place::Default };
    if !other_screen_on {
        return Place::Default;
    }
    match job {
        Job::Front => return Place::InUserWindow(user.id),
        Job::Unclear => {}
        Job::Separate => {}
    }
    let user_mon = scene.monitor_of(user);
    let cursor_mon = scene.monitor_at(scene.cursor);
    let candidates: Vec<usize> = (0..scene.mons.len()).filter(|i| Some(*i) != user_mon).collect();
    // with several screens: the one without the user's window and the cursor
    let other = candidates.iter().copied().find(|i| Some(*i) != cursor_mon).or_else(|| candidates.first().copied());
    let prot = protected(scene);
    match other {
        Some(m) => {
            if tab_in_user_browser {
                return Place::NewBrowserWindowOn { mon: m };
            }
            if let Some(e) = existing {
                let covers = prot.iter().filter_map(|p| scene.find(*p)).any(|p| overlaps(p.rect, e.rect));
                let visible_elsewhere = scene.monitor_of(e) != user_mon && !e.minimized && !covers;
                if visible_elsewhere && scene.monitor_of(e) == Some(m) {
                    return Place::UseWhereItIs(e.id);
                }
                return Place::MoveTo { id: e.id, mon: m, keep_maximized: e.maximized };
            }
            Place::OpenOn { app: target_app.to_string(), mon: m }
        }
        None => {
            // one screen: beside the user's window if there is room
            let Some(mr) = user_mon.map(|i| scene.mons[i]) else { return Place::AskCover(COVER_QUESTION.into()) };
            let left_room = user.rect.0 - mr.0;
            let right_room = mr.2 - user.rect.2;
            // a full-screen or playing window behind the user's small one is covered by anything opened here: ask at once
            let behind = prot.iter().filter(|id| **id != user.id).filter_map(|id| scene.find(*id)).any(|w| scene.monitor_of(w) == user_mon);
            if behind && !tab_in_user_browser && existing.map_or(true, |e| overlaps(e.rect, user.rect) || prot.iter().filter_map(|id| scene.find(*id)).any(|p| p.id != user.id && overlaps(p.rect, e.rect))) {
                return Place::AskCover(COVER_QUESTION.into());
            }
            if tab_in_user_browser || existing.map_or(true, |e| overlaps(e.rect, user.rect)) {
                if right_room >= MIN_ROOM {
                    return Place::Beside { app: target_app.to_string(), left: user.rect.2, right: mr.2 };
                }
                if left_room >= MIN_ROOM {
                    return Place::Beside { app: target_app.to_string(), left: mr.0, right: user.rect.0 };
                }
                return Place::AskCover(COVER_QUESTION.into());
            }
            Place::UseWhereItIs(existing.unwrap().id)
        }
    }
}

/// A real window that fills a whole monitor (a full-screen video or app): never covered, on any screen.
fn fills_monitor(scene: &Scene, w: &Win) -> bool {
    let Some(m) = scene.monitor_of(w) else { return false };
    let r = scene.mons[m];
    // a maximised window is the user's ordinary window, not a full-screen video: it may be covered when it is not protected
    // a window flagged maximised that covers the whole monitor, taskbar included, is full-screen (a film in F11 mode is
    // both); with the taskbar hidden the work area is the whole monitor and "maximised" stays an ordinary window
    let taskbar_visible = scene.work.get(m).map_or(false, |wa| wa.3 - wa.1 < r.3 - r.1 || wa.2 - wa.0 < r.2 - r.0);
    w.real() && (!w.maximized || taskbar_visible) && w.rect.0 <= r.0 + 2 && w.rect.1 <= r.1 + 2 && w.rect.2 >= r.2 - 2 && w.rect.3 >= r.3 - 2
}

/// Monitors in the order "Any screen" tries them: the main one (holding the origin) first, then the rest.
fn primary_first(scene: &Scene) -> Vec<usize> {
    let p = scene.monitor_at((0, 0)).unwrap_or(0);
    std::iter::once(p).chain((0..scene.mons.len()).filter(|i| *i != p)).filter(|i| *i < scene.mons.len()).collect()
}

/// A screen a new window can open on without covering the user's window, the window under the cursor, or a
/// full-screen window.
/// A screen with no visible window on it (Brian's own, the overlay, the shell and `except` do not count).
pub fn empty_monitor(scene: &Scene, except: isize) -> Option<usize> {
    primary_first(scene).into_iter().find(|m| !scene.wins.iter().any(|w| w.id != except && !w.minimized && !w.brian && !w.overlay && !w.shell && scene.monitor_of(w) == Some(*m)))
}

pub fn free_monitor(scene: &Scene) -> Option<usize> {
    primary_first(scene).into_iter().find(|m| free_monitor_ok(scene, *m))
}

fn free_monitor_ok(scene: &Scene, m: usize) -> bool {
    let prot: Vec<Rect> = protected(scene).iter().filter_map(|id| scene.find(*id)).map(|w| w.rect).collect();
    let area = scene.area(m);
    !prot.iter().any(|r| overlaps(*r, area)) && !scene.wins.iter().any(|w| fills_monitor(scene, w) && scene.monitor_of(w) == Some(m))
}

/// "Any screen": where a separate job happens when Brian may use any screen.
/// Order: an app that is already open is used where it is; a new app goes to a screen with room (the main one counts
/// like any other); else beside the user's window; else ask. Never covers the user's window or a full-screen window.
pub fn place_job_any(scene: &Scene, job: Job, target_app: &str, existing: Option<&Win>, tab_in_user_browser: bool) -> Place {
    let Some(user) = user_window(scene) else { return Place::Default };
    if job == Job::Front {
        return Place::InUserWindow(user.id);
    }
    let prot: Vec<Rect> = protected(scene).iter().filter_map(|id| scene.find(*id)).map(|w| w.rect).collect();
    if let Some(e) = existing {
        let hidden_by_user = prot.iter().any(|r| overlaps(*r, e.rect) && scene.monitor_of(e) == scene.monitor_of(user));
        if !hidden_by_user && !tab_in_user_browser {
            return Place::UseWhereItIs(e.id);
        }
        return match free_monitor(scene) {
            Some(m) => Place::MoveTo { id: e.id, mon: m, keep_maximized: e.maximized },
            None => Place::AskCover(COVER_QUESTION.into()),
        };
    }
    let open_on = |m: usize| if tab_in_user_browser { Place::NewBrowserWindowOn { mon: m } } else { Place::OpenOn { app: target_app.to_string(), mon: m } };
    // 1. a screen with room: nothing protected on it and no maximised window
    let roomy = primary_first(scene).into_iter().find(|m| {
        free_monitor_ok(scene, *m) && !scene.wins.iter().any(|w| w.real() && w.maximized && scene.monitor_of(w) == Some(*m))
    });
    if let Some(m) = roomy {
        return open_on(m);
    }
    // 2. beside the user's window if the screen has room, and nothing full-screen is in the way
    if let Some(mr) = scene.monitor_of(user).map(|i| scene.mons[i]) {
        if !fills_monitor(scene, user) {
            if mr.2 - user.rect.2 >= MIN_ROOM {
                return Place::Beside { app: target_app.to_string(), left: user.rect.2, right: mr.2 };
            }
            if user.rect.0 - mr.0 >= MIN_ROOM {
                return Place::Beside { app: target_app.to_string(), left: mr.0, right: user.rect.0 };
            }
        }
    }
    // 3. a screen without the user's active window, over an inactive window there (no question): never over the
    //    window under the cursor, a real full-screen window or a window that is playing sound
    if let Some(m) = free_monitor(scene) {
        return open_on(m);
    }
    // 4. nothing else is left
    Place::AskCover(COVER_QUESTION.into())
}

/// The setting picks the rule; with one monitor both behave as before.
pub fn place_job_mode(scene: &Scene, job: Job, target_app: &str, existing: Option<&Win>, tab_in_user_browser: bool, any_screen: bool) -> Place {
    if any_screen && scene.mons.len() >= 2 {
        place_job_any(scene, job, target_app, existing, tab_in_user_browser)
    } else {
        place_job(scene, job, target_app, existing, tab_in_user_browser, true)
    }
}

/// "Working in WhatsApp on your left screen".
pub fn working_line(app: &str, scene: &Scene, mon: usize) -> String {
    let user_x = user_window(scene).and_then(|u| scene.monitor_of(u)).map(|m| scene.mons[m].0);
    let side = match user_x {
        Some(ux) if scene.mons[mon].0 < ux => "your left screen",
        Some(ux) if scene.mons[mon].0 > ux => "your right screen",
        Some(ux) if scene.mons[mon].0 == ux && scene.mons.len() > 1 => "this screen, beside your window",
        _ => "the other screen",
    };
    format!("Working in {app} on {side}")
}

/// After opening or moving a window: if an app took focus anyway, give it back to the user's window at once.
pub fn focus_fix(user: isize, foreground_now: isize) -> Option<isize> {
    if foreground_now != user { Some(user) } else { None }
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum FocusMove {
    Nothing,
    /// hand the focus to the user's home window
    Return(isize),
    /// the user went to another window themself: that is home now
    NewHome(isize),
}

/// One focus decision. `home` is the user's window; `claimed` = the user really clicked or typed in the working
/// window lately; `user_moved` = real input since the last look; `fg_ok` = the foreground window is a real
/// window (not Brian's, not the shell).
pub fn focus_decision(home: isize, working: isize, fg: isize, home_exists: bool, claimed: bool, user_moved: bool, fg_ok: bool) -> FocusMove {
    if home == 0 || working == 0 || home == working || fg == 0 {
        return FocusMove::Nothing;
    }
    if fg == working {
        return if claimed || !home_exists { FocusMove::Nothing } else { FocusMove::Return(home) };
    }
    if fg == home {
        return FocusMove::Nothing;
    }
    if user_moved && fg_ok { FocusMove::NewHome(fg) } else { FocusMove::Nothing }
}

/// Keys are only sent while the target has focus.
pub fn may_send_keys(target: isize, foreground_now: isize) -> bool {
    target == foreground_now
}

/// A launch may only start in a typing gap (the same 700 ms / 15 s rule as the real mouse).
pub fn may_launch(now: Instant, last_real_input: Option<Instant>, waiting_since: Instant) -> bool {
    real_input_gap(now, last_real_input, waiting_since) == Gap::Go
}

#[cfg(test)]
mod free_spot_tests {
    use super::*;

    #[test]
    fn a_new_window_keeps_its_size_and_avoids_every_visible_window() {
        let area = (0, 0, 1920, 1080);
        let others = vec![(0, 0, 1000, 1080), (1000, 0, 1500, 600)];
        let (x, y) = free_spot(&others, area, (400, 500));
        let r = (x, y, x + 400, y + 500);
        assert!(others.iter().all(|o| !overlaps(*o, r)), "{r:?}");
        // nothing free: the least covered spot, still the same size
        let full = vec![(0, 0, 1920, 1080)];
        let (x, y) = free_spot(&full, area, (400, 500));
        assert!(x >= 0 && y >= 0 && x + 400 <= 1920 && y + 500 <= 1080);
        // an empty screen: the first corner
        assert_eq!(free_spot(&[], area, (400, 500)), (0, 0));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn spoken_names_find_the_installed_app() {
        let names = ["antigravity", "antigravity", "antigravity tools", "word", "wordpad"];
        let mut none = scene();
        none.wins.clear();
        for mut s in [none, scene()] {
            s.focus = s.wins.first().map(|w| w.id);
            s.installed = names.iter().map(|n| n.to_string()).collect();
            for cmd in ["open the anti-gravity app in my laptop", "open anti gravity", "open Antigravity"] {
                assert_eq!(named_thing(cmd, &s), Some(Named::Installed("antigravity".into())), "{cmd}");
                let p = plan(cmd, &s);
                assert_eq!((p.ask, p.not_found), (None, None), "{cmd}");
            }
            assert_eq!(named_thing("open Antigravity Tools", &s), Some(Named::Installed("antigravity tools".into())));
            let i = PlanIn { cmd: "open zorbtastic".into(), other_screen: true, lookup: Some(|_| false), ..Default::default() };
            assert_eq!(plan_target(&s, &i).not_found.as_deref(), Some("zorbtastic"));
        }
        assert_eq!(crate::apps::match_names("word", &names), vec![3], "not WordPad");
        assert_eq!(crate::apps::match_names("cat", &["chat"]), Vec::<usize>::new(), "short names allow no typo");
        assert_eq!(crate::apps::match_names("antigravty", &names), vec![0, 1]);
    }

    fn minimised() -> Scene {
        let mut s = scene();
        s.wins.iter_mut().for_each(|w| w.minimized = true);
        s.wins[0].last_used = LAST_USED_MARK;
        s
    }
    fn plan(cmd: &str, s: &Scene) -> TargetPlan {
        plan_target(s, &PlanIn { cmd: cmd.to_string(), prev: None, forced: None, other_screen: true, any_screen: true, cover_ok: false, lookup: None })
    }

    #[test]
    fn only_minimised_windows_bring_back_the_last_used_one() {
        let p = plan("scroll down", &minimised());
        assert_eq!((p.chosen, p.ops, p.ask), (Some(1), vec![Op::Restore(1)], None));
        let p = plan("scroll down in notepad", &minimised());
        assert_eq!((p.chosen, p.ops), (Some(3), vec![Op::Restore(3)]), "a named app that is only minimised");
    }

    #[test]
    fn opening_something_restores_nothing() {
        for cmd in ["open calculator", "open youtube.com"] {
            let p = plan(cmd, &minimised());
            assert_eq!((p.chosen, p.ops.len(), p.ask), (None, 0, None), "{cmd}");
        }
    }

    #[test]
    fn no_windows_at_all_starts_from_the_desktop() {
        let mut s = scene();
        s.wins.clear();
        let p = plan("scroll down", &s);
        assert_eq!((p.desktop, p.chosen, p.ask), (true, None, None));
    }

    #[test]
    fn an_open_window_wins_over_a_minimised_one() {
        let mut s = minimised();
        s.wins[2].minimized = false;
        let p = plan("scroll down", &s);
        assert_eq!((p.chosen, p.ops.len()), (Some(3), 0));
    }

    use super::*;

    fn w(id: isize, exe: &str, rect: (i32, i32, i32, i32), z: usize, used: u64) -> Win {
        Win { id, title: format!("{exe} {id}"), exe: format!("C:\\Apps\\{exe}.exe"), rect, brian: false, overlay: false, shell: false, minimized: false, maximized: false, z, last_used: used }
    }
    /// two monitors: the left one starts at negative X
    fn scene() -> Scene {
        Scene {
            mons: vec![(0, 0, 1920, 1080), (-1920, 0, 0, 1080)],
            cursor: (500, 500),
            focus: None,
            work: vec![],
            scales: vec![], installed: vec![], playing: vec![], hosted: vec![],
            wins: vec![
                w(1, "chrome", (100, 100, 1500, 900), 1, 50),   // main monitor, under the cursor
                w(2, "chrome", (-1800, 100, -200, 900), 2, 90), // left monitor, used more recently
                w(3, "notepad", (300, 300, 800, 700), 0, 10),   // on top of chrome 1, overlapping
            ],
        }
    }

    #[test]
    fn nothing_named_uses_the_top_window_under_the_cursor() {
        let s = scene();
        assert_eq!(choose_window("scroll down", &s, None, false), Pick::Window(3), "notepad is on top there");
        let mut s2 = scene();
        s2.cursor = (1400, 150);
        assert_eq!(choose_window("scroll down", &s2, None, false), Pick::Window(1));
        s2.cursor = (-1000, 500);
        assert_eq!(choose_window("scroll down", &s2, None, false), Pick::Window(2), "negative X monitor");
    }

    #[test]
    fn brian_overlays_taskbar_and_desktop_are_skipped() {
        for flag in 0..3 {
            let mut s = scene();
            s.cursor = (1400, 150);
            let top = Win { id: 9, title: "x".into(), exe: "brian.exe".into(), rect: (1300, 100, 1600, 300), brian: flag == 0, overlay: flag == 1, shell: flag == 2, minimized: false, maximized: false, z: 0, last_used: 999 };
            s.wins.push(top);
            // the cursor is over a non-window: the most recent real window on that screen
            assert_eq!(choose_window("scroll", &s, None, false), Pick::Window(1), "case {flag}");
        }
        // the cursor on an empty desktop of a monitor with no real window: the latest real window anywhere
        let mut s = scene();
        s.wins.retain(|w| w.id != 2);
        s.cursor = (-500, 900);
        assert_eq!(choose_window("scroll", &s, None, false), Pick::Window(1));
    }

    #[test]
    fn named_apps_screens_and_two_chrome_windows() {
        let s = scene();
        // two Chrome windows: the one on the screen with the cursor wins
        assert_eq!(choose_window("search in Chrome", &s, None, false), Pick::Window(1));
        let mut s2 = scene();
        s2.cursor = (-1000, 500);
        assert_eq!(choose_window("search in Chrome", &s2, None, false), Pick::Window(2));
        // a named screen
        assert_eq!(choose_window("scroll in chrome on the left screen", &s, None, false), Pick::Window(2));
        assert_eq!(choose_window("scroll on the right screen", &s, None, false), Pick::Window(1));
        // an app that is not open is opened; an unknown name asks
        assert_eq!(choose_window("type in Firefox", &s, None, false), Pick::OpenApp("firefox".into()));
    }
    #[test]
    fn second_window_means_the_other_one_or_the_other_monitor_or_asks() {
        let s = scene();
        // cursor is over notepad (other app); "second window" of the named app: two chrome windows, cursor not in one
        assert_eq!(choose_window("go to the second window in chrome", &s, Some(1), false), Pick::Window(2));
        let mut s2 = scene();
        s2.cursor = (1400, 150); // over chrome 1
        assert_eq!(choose_window("use the second window", &s2, None, false), Pick::Window(2), "the other chrome window");
        // single window of the app, one real window on the other monitor
        let mut s3 = scene();
        s3.wins.retain(|w| w.id != 2);
        s3.wins.push(w(4, "code", (-1800, 100, -200, 900), 3, 5));
        s3.cursor = (1400, 150);
        s3.wins.retain(|w| w.id != 3);
        assert_eq!(choose_window("use the second window", &s3, None, false), Pick::Window(4));
        // neither clear: ask
        let mut s4 = scene();
        s4.wins.retain(|w| w.id == 1);
        s4.wins.push(w(5, "chrome", (0, 0, 100, 100), 5, 1));
        s4.wins.push(w(6, "chrome", (200, 0, 300, 100), 6, 2));
        s4.cursor = (1400, 150);
        assert!(matches!(choose_window("use the second window", &s4, None, false), Pick::Ask(_)));
    }

    #[test]
    fn follow_ups_keep_the_previous_window() {
        let mut s = scene();
        s.cursor = (-1000, 500); // the cursor moved to chrome 2
        assert_eq!(choose_window("now scroll down", &s, Some(1), true), Pick::Window(1));
        assert_eq!(choose_window("now scroll down here", &s, Some(1), true), Pick::Window(2), "only makes sense there");
        assert_eq!(choose_window("now do it in notepad", &s, Some(1), true), Pick::Window(3), "a named window wins");
        // the previous window is gone: fall back to the cursor
        let mut s2 = scene();
        s2.wins.retain(|w| w.id != 1);
        s2.cursor = (500, 500);
        assert_eq!(choose_window("now scroll", &s2, Some(1), true), Pick::Window(3));
    }

    #[test]
    fn open_goes_to_the_cursor_screen_and_never_replaces_a_busy_tab() {
        let mut s = scene();
        assert_eq!(open_on_monitor(&s), Some(0));
        s.cursor = (-100, 100);
        assert_eq!(open_on_monitor(&s), Some(1));
        assert!(needs_new_tab("Quarterly report - Google Docs"));
        assert!(!needs_new_tab("New Tab"));
    }

    #[test]
    fn the_target_closing_moving_or_minimising_is_noticed() {
        let s = scene();
        let r = s.find(1).unwrap().rect;
        assert_eq!(target_state(&s, 1, r), TargetState::Fine);
        assert_eq!(target_state(&s, 1, (0, 0, 10, 10)), TargetState::Changed, "moved or resized");
        let mut s2 = scene();
        s2.wins.iter_mut().find(|w| w.id == 1).unwrap().minimized = true;
        assert_eq!(target_state(&s2, 1, r), TargetState::Changed);
        let mut s3 = scene();
        s3.wins.retain(|w| w.id != 1);
        assert_eq!(target_state(&s3, 1, r), TargetState::Gone, "closed mid-task: ask");
    }

    #[test]
    fn only_input_in_the_target_window_pauses() {
        // the user works in another window: nothing pauses
        for k in [InputKind::Move, InputKind::Click, InputKind::Scroll, InputKind::Key] {
            assert!(!pauses_task(k, 1, 2, 2), "{k:?} elsewhere");
        }
        assert!(!pauses_task(InputKind::Move, 1, 1, 1), "moving the mouse never pauses");
        assert!(pauses_task(InputKind::Click, 1, 1, 2));
        assert!(pauses_task(InputKind::Scroll, 1, 1, 2));
        assert!(pauses_task(InputKind::Key, 1, 2, 1));
        assert!(!pauses_task(InputKind::Key, 1, 1, 2), "typing goes to another window");
    }

    #[test]
    fn real_mouse_waits_for_a_700_ms_gap_and_never_forces() {
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        assert_eq!(real_input_gap(ms(100), None, t0), Gap::Go);
        assert_eq!(real_input_gap(ms(500), Some(ms(300)), t0), Gap::Wait);
        assert_eq!(real_input_gap(ms(1100), Some(ms(300)), t0), Gap::Go);
        // the user keeps typing: after 15 s the notice appears and Brian keeps waiting
        assert_eq!(real_input_gap(ms(15_100), Some(ms(15_000)), t0), Gap::WaitWithNotice);
        assert_eq!(real_input_gap(ms(30_000), Some(ms(29_900)), t0), Gap::WaitWithNotice);
        assert_eq!(GAP_NOTICE, "I need the mouse for a moment. Pause your typing.");
    }

    #[test]
    fn typing_stops_at_once_when_focus_is_stolen_between_chunks() {
        let text = "a long sentence that is typed in several chunks";
        // focus is fine for two chunks, then the user's window takes it
        let mut calls = 0;
        let mut typed = String::new();
        let n = type_guarded(text, 10, || { calls += 1; calls <= 2 }, |c| typed.push_str(c));
        assert_eq!(n, 20);
        assert_eq!(typed, &text[..20]);
        // the focus is wrong from the start: nothing is typed
        let mut typed2 = String::new();
        assert_eq!(type_guarded(text, 10, || false, |c| typed2.push_str(c)), 0);
        assert!(typed2.is_empty());
        // all fine: everything is typed exactly
        let mut all = String::new();
        assert_eq!(type_guarded(text, 10, || true, |c| all.push_str(c)), text.chars().count());
        assert_eq!(all, text);
    }

    #[test]
    fn the_user_typing_elsewhere_does_not_pause_but_delays_the_real_keyboard() {
        // user types in another window while Brian has text to type: no pause, but the real keyboard waits
        assert!(!pauses_task(InputKind::Key, 1, 2, 2));
        let t0 = Instant::now();
        assert_eq!(real_input_gap(t0 + Duration::from_millis(200), Some(t0 + Duration::from_millis(100)), t0), Gap::Wait);
    }
}

#[cfg(test)]
mod placement_tests {
    use super::*;

    fn win(id: isize, exe: &str, rect: (i32, i32, i32, i32), z: usize, used: u64) -> Win {
        Win { id, title: format!("{exe} {id}"), exe: format!("C:\\Apps\\{exe}.exe"), rect, brian: false, overlay: false, shell: false, minimized: false, maximized: false, z, last_used: used }
    }
    /// primary 1920x1080 at 0,0 and a 2560x1440 monitor on the left at negative X
    fn base() -> Scene {
        Scene {
            mons: vec![(0, 0, 1920, 1080), (-2560, 0, 0, 1440)],
            cursor: (900, 500),
            focus: Some(1),
            work: vec![],
            scales: vec![], installed: vec![], playing: vec![], hosted: vec![],
            wins: vec![win(1, "outlook", (100, 100, 1800, 1000), 0, 100)], // the mail the user is writing
        }
    }
    fn mail_scene(extra: Vec<Win>) -> Scene {
        let mut s = base();
        s.wins.extend(extra);
        s
    }

    // ---- "Any screen" ----
    #[test]
    fn any_screen_an_app_already_open_on_the_main_screen_stays_there() {
        let mut s = base();
        s.focus = Some(1);
        s.wins[0].rect = (-2400, 100, -100, 1300); // the user works on the left screen
        let wa = win(2, "whatsapp", (200, 100, 1000, 800), 1, 40); // open on the main screen
        s.wins.push(wa.clone());
        assert_eq!(place_job_mode(&s, Job::Separate, "whatsapp", Some(&wa), false, true), Place::UseWhereItIs(2));
    }

    #[test]
    fn any_screen_a_new_app_goes_to_the_main_screen_when_it_has_room() {
        let mut s = base();
        s.wins[0].rect = (-2400, 100, -100, 1300);
        s.cursor = (-1000, 600);
        assert_eq!(place_job_mode(&s, Job::Separate, "whatsapp", None, false, true), Place::OpenOn { app: "whatsapp".into(), mon: 0 });
    }

    #[test]
    fn any_screen_never_covers_a_full_screen_video_on_either_screen() {
        // the user's mail is on the main screen, a full-screen video plays on the left screen
        let mut s = mail_scene(vec![win(9, "vlc", (-2560, 0, 0, 1440), 2, 50)]);
        s.wins[0].rect = (100, 100, 900, 1000); // room on the right of the mail
        match place_job_mode(&s, Job::Separate, "whatsapp", None, false, true) {
            Place::OpenOn { mon, .. } => panic!("opened over the video on screen {mon}"),
            Place::Beside { left, .. } => assert_eq!(left, 900),
            p => panic!("{p:?}"),
        }
        // no room beside the mail either: ask, never cover
        let mut t = mail_scene(vec![win(9, "vlc", (-2560, 0, 0, 1440), 2, 50)]);
        t.wins[0].rect = (0, 0, 1900, 1080);
        assert!(matches!(place_job_mode(&t, Job::Separate, "whatsapp", None, false, true), Place::AskCover(_)));
        // a full-screen video on the main screen while the user works on the left one
        let mut u = base();
        u.wins[0].rect = (-2400, 100, -100, 1300);
        u.wins.push(win(9, "vlc", (0, 0, 1920, 1080), 2, 50));
        u.cursor = (-1000, 600);
        assert!(!matches!(place_job_mode(&u, Job::Separate, "whatsapp", None, false, true), Place::OpenOn { mon: 0, .. }));
    }

    #[test]
    fn the_mail_and_whatsapp_case_passes_in_both_modes() {
        let s = mail_scene(vec![]);
        for any in [true, false] {
            assert_eq!(place_job_mode(&s, Job::Separate, "whatsapp", None, false, any), Place::OpenOn { app: "whatsapp".into(), mon: 1 });
            assert_eq!(protected(&s), vec![1]);
        }
    }

    #[test]
    fn with_one_monitor_any_screen_behaves_as_before() {
        let mut s = base();
        s.mons = vec![(0, 0, 1920, 1080)];
        s.wins[0].rect = (0, 0, 900, 1000);
        assert_eq!(place_job_mode(&s, Job::Separate, "whatsapp", None, false, true), place_job(&s, Job::Separate, "whatsapp", None, false, true));
    }

    #[test]
    fn whatsapp_closed_opens_on_the_other_screen_without_touching_the_mail() {
        let s = mail_scene(vec![]);
        assert_eq!(classify_job("open WhatsApp and send hi to Sam", &s), Job::Separate);
        assert_eq!(place_job(&s, Job::Separate, "whatsapp", None, false, true), Place::OpenOn { app: "whatsapp".into(), mon: 1 });
        assert_eq!(protected(&s), vec![1]);
        assert_eq!(working_line("WhatsApp", &s, 1), "Working in WhatsApp on your left screen");
    }

    #[test]
    fn whatsapp_hidden_behind_the_mail_is_moved_over() {
        let mut wa = win(2, "whatsapp", (300, 200, 1200, 900), 5, 40);
        wa.maximized = true;
        let s = mail_scene(vec![wa.clone()]);
        assert_eq!(place_job(&s, Job::Separate, "whatsapp", Some(&wa), false, true), Place::MoveTo { id: 2, mon: 1, keep_maximized: true }, "a maximised window stays maximised");
    }

    #[test]
    fn whatsapp_already_visible_on_the_other_screen_stays_where_it_is() {
        let wa = win(2, "whatsapp", (-2000, 200, -800, 1000), 1, 40);
        let s = mail_scene(vec![wa.clone()]);
        assert_eq!(place_job(&s, Job::Separate, "whatsapp", Some(&wa), false, true), Place::UseWhereItIs(2));
    }

    #[test]
    fn a_tab_in_the_users_browser_gets_its_own_window_never_a_tab_switch() {
        let mut s = base();
        s.wins[0] = win(1, "chrome", (100, 100, 1800, 1000), 0, 100);
        assert_eq!(place_job(&s, Job::Separate, "chrome", None, true, true), Place::NewBrowserWindowOn { mon: 1 });
    }

    #[test]
    fn front_commands_work_in_the_users_window_and_open_goes_away() {
        let s = mail_scene(vec![]);
        for c in ["scroll down", "click this", "what does this say", "reply to this email"] {
            assert_eq!(classify_job(c, &s), Job::Front, "{c}");
            assert_eq!(place_job(&s, Job::Front, "outlook", None, false, true), Place::InUserWindow(1));
        }
        assert_eq!(classify_job("open WhatsApp", &s), Job::Separate);
        // the same app named without a separate target is about the user's window
        assert_eq!(classify_job("in Outlook, add Sam to the list", &s), Job::Front);
        assert_eq!(classify_job("do the thing", &s), Job::Front, "nothing else is named: the user's window");
    }

    #[test]
    fn one_monitor_beside_the_window_if_there_is_room_else_ask() {
        let mut s = base();
        s.mons = vec![(0, 0, 1920, 1080)];
        s.wins[0].rect = (0, 0, 900, 1000); // room on the right
        match place_job(&s, Job::Separate, "whatsapp", None, false, true) {
            Place::Beside { left, right, .. } => assert_eq!((left, right), (900, 1920)),
            p => panic!("{p:?}"),
        }
        s.wins[0].rect = (0, 0, 1800, 1000); // no room
        assert_eq!(place_job(&s, Job::Separate, "whatsapp", None, false, true), Place::AskCover(COVER_QUESTION.into()));
        assert_eq!(COVER_QUESTION, "I need to cover your window for this. Is that OK?");
    }

    #[test]
    fn three_monitors_choose_the_one_without_the_user_and_the_cursor() {
        let mut s = base();
        s.mons.push((1920, 0, 3840, 1080)); // a third screen on the right
        s.cursor = (-1000, 500); // the cursor is on the left screen, the user's window on the primary
        assert_eq!(place_job(&s, Job::Separate, "whatsapp", None, false, true), Place::OpenOn { app: "whatsapp".into(), mon: 2 });
    }

    #[test]
    fn cursor_and_focus_on_different_screens_protect_both_windows() {
        let mut s = mail_scene(vec![win(7, "notepad", (-2000, 100, -800, 800), 0, 60)]);
        s.cursor = (-1500, 400);
        let p = protected(&s);
        assert!(p.contains(&1) && p.contains(&7), "{p:?}");
        // the only other screen holds the cursor and its window: it is still the target screen, but the window under
        // the cursor is protected, so an existing window overlapping it is moved, not used
        let wa = win(8, "whatsapp", (-1900, 150, -900, 700), 1, 10);
        s.wins.push(wa.clone());
        assert_eq!(place_job(&s, Job::Separate, "whatsapp", Some(&wa), false, true), Place::MoveTo { id: 8, mon: 1, keep_maximized: false });
    }

    #[test]
    fn the_setting_off_and_brian_windows() {
        let s = mail_scene(vec![]);
        assert_eq!(place_job(&s, Job::Separate, "whatsapp", None, false, false), Place::Default);
        let mut s2 = base();
        s2.wins[0].brian = true; // Brian's own window has focus: there is no user window
        assert!(user_window(&s2).is_none());
    }

    #[test]
    fn a_named_screen_overrides_everything() {
        let mut s = mail_scene(vec![win(2, "whatsapp", (300, 200, 1200, 900), 5, 40)]);
        s.focus = Some(1);
        // "on the primary screen" is not special-cased here: a named screen goes through choose_window
        assert_eq!(choose_window("open whatsapp on the left screen", &s, None, false), Pick::Window(2));
    }
    #[test]
    fn an_app_that_steals_focus_is_corrected_and_keys_wait() {
        assert_eq!(focus_fix(1, 1), None);
        assert_eq!(focus_fix(1, 2), Some(1), "give it back at once");
        assert!(!may_send_keys(2, 1), "no keys before the target has focus");
        assert!(may_send_keys(2, 2));
        // launching waits for a typing gap
        let t0 = Instant::now();
        assert!(!may_launch(t0 + Duration::from_millis(300), Some(t0 + Duration::from_millis(100)), t0));
        assert!(may_launch(t0 + Duration::from_millis(900), Some(t0 + Duration::from_millis(100)), t0));
        // the user types in their mail while text for another window is ready: typing is chunked and stops on a focus change
        let mut fg = 2;
        let mut sent = String::new();
        let n = type_guarded("hello there friend", 6, || { let ok = may_send_keys(2, fg); fg = 1; ok }, |c| sent.push_str(c));
        assert_eq!((n, sent.as_str()), (6, "hello "), "stopped at once when the user's window took focus back");
    }
}

/// Does the command name a screen or a window title/app that overrides the job placement? (Screens do; apps are a
/// separate job's own target and are handled by the placement.)
pub fn names_screen(cmd: &str, scene: &Scene) -> bool {
    named_monitor(cmd, scene, scene.monitor_at(scene.cursor)).is_some()
}

// ---------------------------------------------------------------- which job it is, and the plan for it

/// Something the command names besides what is in front of the user.
#[derive(Clone, Debug, PartialEq)]
pub enum Named {
    /// an app, as an exe stem
    App(String),
    /// a well-known site or web app, by name (open or not)
    Site(String),
    /// an installed app (Start-menu name), not necessarily running
    Installed(String),
}

const SITES: &[&str] = &[
    "youtube", "whatsapp", "gmail", "instagram", "spotify", "chatgpt", "facebook", "twitter", "linkedin", "reddit", "netflix", "amazon", "github", "telegram", "discord", "messenger", "tiktok", "pinterest", "wikipedia", "google docs", "google drive", "google maps", "google calendar", "google sheets", "twitch", "whatsapp web", "claude", "gemini", "copilot", "teams", "zoom", "notion", "trello", "figma",
];

fn padded(cmd: &str) -> String {
    format!(" {} ", cmd.to_lowercase().replace(|ch: char| !ch.is_alphanumeric() && ch != ' ', " ").split_whitespace().collect::<Vec<_>>().join(" "))
}

/// What the command names: an app (alias or open window), then a known site, then an installed app.
pub fn named_thing(cmd: &str, scene: &Scene) -> Option<Named> {
    if let Some(a) = named_app(cmd, scene) {
        return Some(Named::App(a));
    }
    let c = padded(cmd);
    if let Some(s) = SITES.iter().filter(|s| c.contains(&format!(" {s} "))).max_by_key(|s| s.len()) {
        return Some(Named::Site(s.to_string()));
    }
    if let Some(a) = COMMON_APPS.iter().find(|a| c.contains(&format!(" {a} "))) {
        return Some(Named::Installed(a.to_string()));
    }
    if let Some((n, _)) = installed_named(cmd, scene) {
        return Some(Named::Installed(n));
    }
    scene.installed.iter().filter(|n| n.len() >= 4 && c.contains(&format!(" {n} "))).max_by_key(|n| n.len()).map(|n| Named::Installed(n.clone()))
}

/// Apps that are always there (inbox and Store apps), recognised before the installed list has loaded.
const COMMON_APPS: &[&str] = &["calculator", "paint", "camera", "photos", "snipping tool", "sticky notes", "task manager", "control panel", "wordpad"];

/// "Open Calculator ..." at the start of a command, where Calculator is not something the user's window shows:
/// an app or site Brian does not know by name is still another thing to open, not part of the page.
fn opens_unknown(cmd: &str, user_title: &str) -> bool {
    const GENERIC: &[&str] = &[
        "the", "a", "an", "this", "that", "it", "them", "these", "those", "first", "second", "third", "last", "next", "previous", "link", "links", "button", "result", "results", "book", "books", "chat", "email", "mail", "message", "page", "tab", "item", "one", "menu", "file", "folder", "document", "section", "list", "video", "image", "picture", "photo", "site", "website", "form", "dialog", "popup", "window", "settings", "options", "details", "more", "all", "new", "my", "your", "its", "each", "every", "any", "top", "another", "other", "latest", "newest", "oldest", "selected",
    ];
    let words: Vec<String> = cmd.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_string()).filter(|w| !w.is_empty()).collect();
    let Some(first) = words.first() else { return false };
    if !matches!(first.to_lowercase().as_str(), "open" | "launch" | "start" | "run") {
        return false;
    }
    if crate::apps::place_target(&words[1..].iter().take_while(|x| !matches!(x.to_lowercase().as_str(), "and" | "then")).cloned().collect::<Vec<_>>().join(" ")).is_some() {
        return false;
    }
    let rest: Vec<&String> = words[1..].iter().take_while(|x| !matches!(x.to_lowercase().as_str(), "and" | "then" | "to" | "in" | "on" | "for" | "with" | "so")).collect();
    let Some(f) = rest.first() else { return false };
    if rest.len() > 3 {
        return false;
    }
    let lw = f.to_lowercase();
    if GENERIC.contains(&lw.as_str()) || lw.chars().all(|c| c.is_ascii_digit()) || user_title.contains(&lw) {
        return false;
    }
    true
}

fn names_person(cmd: &str) -> bool {
    let c = cmd.trim().to_lowercase();
    ["message ", "dm ", "text ", "send a message to ", "send message to ", "chat with ", "call ", "email "].iter().any(|p| c.starts_with(p))
}

fn is_browser(w: &Win) -> bool {
    ["chrome.exe", "msedge.exe", "firefox.exe", "brave.exe", "opera.exe"].iter().any(|b| w.exe.to_lowercase().ends_with(b))
}

/// "scroll down", "search for river and open the first book" and "fill in this form" are about the user's window.
/// Only something else named (another app, site, person or chat, or a screen) is a separate job.
pub fn classify_job(cmd: &str, scene: &Scene) -> Job {
    let user = user_window(scene);
    let user_app = user.map(|w| w.app());
    let user_title = user.map(|w| w.title.to_lowercase()).unwrap_or_default();
    match named_thing(cmd, scene) {
        Some(Named::App(a)) => {
            if Some(&a) == user_app.as_ref() { Job::Front } else { Job::Separate }
        }
        Some(Named::Site(s)) => {
            let first = s.split(' ').next_back().unwrap_or(&s).to_string();
            let in_user_window = user.map_or(false, |u| user_title.contains(&s) || user_title.contains(&first) && is_browser(u)) || user_app.as_deref() == Some(first.as_str());
            if in_user_window { Job::Front } else { Job::Separate }
        }
        Some(Named::Installed(n)) => {
            if user_app.as_deref().map_or(false, |a| n.contains(a) || a.contains(&n)) { Job::Front } else { Job::Separate }
        }
        None => {
            if names_person(cmd) || opens_unknown(cmd, &user_title) { Job::Separate } else { Job::Front }
        }
    }
}

/// The window of what the command names that is already open (a minimised one counts; Brian's own never does).
fn existing_window<'a>(cmd: &str, scene: &'a Scene, prev_sep: Option<isize>) -> Option<&'a Win> {
    let user = user_window(scene).map(|u| u.id);
    let usable = |w: &&Win| !w.brian && !w.overlay && !w.shell && Some(w.id) != user;
    match named_thing(cmd, scene)? {
        Named::App(a) => scene.wins.iter().filter(usable).filter(|w| w.app() == a).max_by_key(|w| w.last_used),
        Named::Site(s) => {
            let first = s.split(' ').next_back().unwrap_or(&s).to_string();
            // a browser window already showing it, else the window Brian opened for the previous task
            scene
                .wins
                .iter()
                .filter(usable)
                .filter(|w| w.title.to_lowercase().contains(&s) || w.title.to_lowercase().contains(&first))
                .max_by_key(|w| w.last_used)
                .or_else(|| prev_sep.and_then(|p| scene.find(p)).filter(usable).filter(|w| is_browser(w)))
        }
        Named::Installed(n) => scene.wins.iter().filter(usable).filter(|w| w.app().contains(&n) || n.contains(&w.app())).max_by_key(|w| w.last_used),
    }
}

/// Is a window hidden behind others (its centre is covered) or minimised? Gives the fix, never over a protected window.
pub fn visibility_fix(scene: &Scene, id: isize) -> Option<Op> {
    let w = scene.find(id)?;
    if w.minimized {
        return Some(Op::Restore(id));
    }
    let c = ((w.rect.0 + w.rect.2) / 2, (w.rect.1 + w.rect.3) / 2);
    let top = scene.top_at(c)?;
    if top.id == id || top.shell || top.brian || top.overlay {
        return None;
    }
    let prot = protected(scene);
    if prot.iter().filter_map(|p| scene.find(*p)).any(|p| p.id != id && overlaps(p.rect, w.rect)) {
        return None;
    }
    Some(Op::Raise(id))
}

/// The working window is hidden behind a window Brian must not cover or move (the user's own window, a film): its
/// screenshot would show that window, not the work. The cover question comes first; raising is only for a free window.
pub fn hidden_behind_protected(scene: &Scene, id: isize) -> bool {
    let Some(w) = scene.find(id) else { return false };
    if w.minimized {
        return false;
    }
    let c = ((w.rect.0 + w.rect.2) / 2, (w.rect.1 + w.rect.3) / 2);
    let Some(top) = scene.top_at(c) else { return false };
    if top.id == id || top.shell || top.brian || top.overlay {
        return false;
    }
    // hidden only when the window on top there is itself one that must not be covered (a flashing console window is not)
    protected(scene).iter().filter_map(|p| scene.find(*p)).any(|p| p.id != id && p.id == top.id && overlaps(p.rect, w.rect))
}

/// The user agreed to have `covered` covered: would giving `home` the focus back now put it on top of the working
/// window? Only for that window, and only when it lies over the middle of the working one (another screen: never).
pub fn holds_back(covered: isize, home: isize, home_rect: Rect, work_rect: Rect) -> bool {
    let c = ((work_rect.0 + work_rect.2) / 2, (work_rect.1 + work_rect.3) / 2);
    home != 0 && covered == home && c.0 >= home_rect.0 && c.0 < home_rect.2 && c.1 >= home_rect.1 && c.1 < home_rect.3
}

/// The working window is hidden behind `top`: does that need a (new) question? Not for a window the user's yes
/// already included, unless it is playing sound (a film or music must be asked about).
pub fn cover_needs_question(scene: &Scene, top: isize, agreed: &[isize]) -> bool {
    !agreed.contains(&top) || scene.find(top).is_some_and(|w| is_playing(scene, w))
}

/// A window's size after moving between monitors of different scale, kept inside the work area.
fn overlap_area(a: Rect, b: Rect) -> i64 {
    let w = (a.2.min(b.2) - a.0.max(b.0)).max(0) as i64;
    let h = (a.3.min(b.3) - a.1.max(b.1)).max(0) as i64;
    w * h
}

/// Where a window of `size` goes inside `area` so that it covers as little as possible of the windows that are
/// visible (`others`: every real visible window, not only the active one). A spot that covers nothing wins; otherwise
/// the spot with the least covered area. The window keeps its own size.
pub fn free_spot(others: &[Rect], area: Rect, size: (i32, i32)) -> (i32, i32) {
    let (w, h) = (size.0.min(area.2 - area.0), size.1.min(area.3 - area.1));
    let (maxx, maxy) = (area.2 - w, area.3 - h);
    let mut best: Option<((i32, i32), i64)> = None;
    let mut y = area.1;
    loop {
        let mut x = area.0;
        loop {
            let r = (x, y, x + w, y + h);
            let cost: i64 = others.iter().map(|o| overlap_area(r, *o)).sum();
            if best.map_or(true, |(_, c)| cost < c) {
                best = Some(((x, y), cost));
            }
            if cost == 0 || x >= maxx {
                break;
            }
            x = (x + 40).min(maxx);
        }
        if best.is_some_and(|(_, c)| c == 0) || y >= maxy {
            break;
        }
        y = (y + 40).min(maxy);
    }
    best.map(|b| b.0).unwrap_or((area.0, area.1))
}

pub fn fit_size(cur: (i32, i32), src_scale: u32, dst_scale: u32, area: Rect) -> (i32, i32) {
    let (s, d) = (src_scale.max(1) as i64, dst_scale.max(1) as i64);
    let (w, h) = ((cur.0 as i64 * d / s) as i32, (cur.1 as i64 * d / s) as i32);
    let (aw, ah) = (area.2 - area.0, area.3 - area.1);
    (w.min(aw - 80).max(320.min(aw)), h.min(ah - 80).max(240.min(ah)))
}

/// Whether a window of the desktop list belongs in the scene: cloaked ones (suspended apps, other virtual desktops) never.
pub fn keep_window(visible: bool, cloaked: bool, titled: bool, shell: bool) -> bool {
    visible && !cloaked && (titled || shell)
}

/// After real keyboard use: give focus back when it is no longer where it was and the previous window wasn't the working one.
pub fn should_return_focus(prev: isize, working: isize, foreground_now: isize, prev_exists: bool) -> bool {
    prev != 0 && prev != working && prev_exists && foreground_now != prev
}

/// Everything the task may do to windows, in order. Applied by the caller; nothing here touches Win32.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// un-minimise without activating
    Restore(isize),
    /// move into a monitor's work area without activating (size adjusted for the scale change)
    MoveToArea { id: isize, area: Rect, src_scale: u32, dst_scale: u32, keep_maximized: bool },
    MoveToRect { id: isize, left: i32, right: i32, area: Rect },
    /// bring to the top of that screen without activating
    Raise(isize),
    GiveFocusBack(isize),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TargetPlan {
    pub chosen: Option<isize>,
    pub user_win: Option<isize>,
    pub sep_mon: Option<usize>,
    pub sep_span: Option<(i32, i32)>,
    pub new_window: bool,
    /// the named app must be started (closed now)
    pub open_app: Option<String>,
    /// no window to work in: start from the desktop on the cursor's screen
    pub desktop: bool,
    pub ops: Vec<Op>,
    /// the task cannot go on: ask this and end
    pub ask: Option<String>,
    /// a yes/no question to put on the normal question card; call again with `cover_ok` after yes
    pub cover: Option<String>,
    /// "open X" where X is no app on this PC: ask whether to open it in the browser (the app's name)
    pub not_found: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct PlanIn {
    pub cmd: String,
    /// the previous task's window
    pub prev: Option<isize>,
    /// `--window` / forced title
    pub forced: Option<String>,
    pub other_screen: bool,
    /// "Where Brian works: Any screen" (false = always the other screen)
    pub any_screen: bool,
    /// the user said yes to covering their window
    pub cover_ok: bool,
    /// looks an app name up (PATH, App Paths, Start menu, aliases) without opening it; None = do not check
    pub lookup: Option<fn(&str) -> bool>,
}

/// The name in "open X" / "launch X" / "start X" (up to "and", "then", "in" ...), when the command is only that.
pub fn open_name(cmd: &str) -> Option<String> {
    let words: Vec<&str> = cmd.split_whitespace().collect();
    let first = words.first()?.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    if !matches!(first.as_str(), "open" | "launch" | "start") {
        return None;
    }
    let rest: Vec<&str> = words[1..].iter().copied().take_while(|x| !matches!(x.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase().as_str(), "and" | "then" | "to" | "in" | "on" | "for" | "with" | "so")).collect();
    let mut said = rest.join(" ");
    // "the X app", "the X in my laptop": the words around the name are not part of it
    let low = cmd.to_lowercase();
    if said.to_lowercase().split_whitespace().any(|w| matches!(w, "app" | "application" | "program")) || ["my laptop", "my pc", "my computer"].iter().any(|p| low.contains(p)) {
        said = crate::apps::clean_app_name(&said);
    }
    let said = said.trim_end_matches(" please");
    if said.is_empty() || said.split_whitespace().count() > 3 {
        return None;
    }
    let name = said.trim_matches(|c: char| !c.is_alphanumeric()).to_string();
    let l = name.to_lowercase();
    // known Windows places and Settings pages open straight away; ordinary words (file, page, mail ...) mean the
    // name is not an app's: when in doubt the job goes on as before
    const ORDINARY: &[&str] = &[
        "folder", "folders", "file", "files", "page", "pages", "site", "sites", "website", "tab", "tabs", "window", "windows", "settings", "setting", "document", "documents", "doc", "docs", "photo", "photos", "video", "videos", "mail", "email", "emails", "browser", "calendar", "clock", "notes", "note", "store", "spreadsheet", "sheet", "report", "pdf", "image", "images", "picture", "pictures", "music", "song", "songs", "link", "links", "message", "messages", "chat", "bluetooth", "wifi", "wi-fi", "network", "display", "sound", "bin", "desktop", "downloads", "download", "recent", "latest", "last", "first", "next", "previous", "new",
    ];
    if crate::apps::place_target(&name).is_some() || crate::apps::settings_page_uri(&l).is_some() || l.split_whitespace().any(|w| ORDINARY.contains(&w)) {
        return None;
    }
    // sites and web addresses are opened in the browser, not looked up as apps
    if name.is_empty() || l.contains('.') || l.contains('/') || l.contains(':') || matches!(l.split(' ').next(), Some("the" | "a" | "an" | "my" | "this" | "that" | "it" | "new" | "another")) {
        return None;
    }
    Some(name)
}

/// The plan when the command names a screen: only windows there, new windows open there, nothing elsewhere is
/// moved or focused. `name` is what to call that screen.
pub fn plan_locked(scene: &Scene, i: &PlanIn, mon: usize, name: &str) -> TargetPlan {
    let mut p = TargetPlan { user_win: user_window(scene).map(|w| w.id), sep_mon: Some(mon), ..Default::default() };
    let r = scene.mons[mon];
    let mut here = scene.clone();
    here.mons = vec![r];
    here.work = vec![scene.area(mon)];
    here.scales = vec![scene.scale(mon)];
    here.cursor = if scene.monitor_at(scene.cursor) == Some(mon) { scene.cursor } else { ((r.0 + r.2) / 2, (r.1 + r.3) / 2) };
    here.wins.retain(|w| w.brian || w.overlay || w.shell || (!w.minimized && scene.monitor_of(w) == Some(mon)));
    here.focus = scene.focus.filter(|f| here.find(*f).is_some());
    let prev = i.prev.filter(|id| here.find(*id).is_some());
    let forced = i.forced.as_deref().map(str::trim).filter(|v| !v.is_empty()).map(str::to_lowercase);
    if let Some(w) = forced.and_then(|t| here.wins.iter().find(|w| w.real() && w.title.to_lowercase().contains(&t))) {
        p.chosen = Some(w.id);
        return p;
    }
    let named = named_app(&i.cmd, scene);
    if let Some(app) = &named {
        let same = |w: &Win| crate::apps::norm(&w.app()) == crate::apps::norm(app);
        if !here.wins.iter().any(|w| w.real() && same(w)) {
            if let Some(w) = minimized_window(scene, Some(app)) {
                p.chosen = Some(w.id);
                p.ops = vec![Op::Restore(w.id), Op::MoveToArea { id: w.id, area: scene.area(mon), src_scale: scene.scale(mon), dst_scale: scene.scale(mon), keep_maximized: w.maximized }];
            } else if scene.wins.iter().any(|w| w.real() && same(w)) && !opens_something(&i.cmd, scene) {
                p.ask = Some(format!("{} is only open on your other screen, and you asked me to stay on the {name}. Should I open a new one there?", app_title(app)));
            } else {
                p.desktop = true;
            }
            return p;
        }
    }
    match choose_window(&i.cmd, &here, prev, false) {
        Pick::Window(id) => p.chosen = Some(id),
        Pick::Ask(q) if !opens_something(&i.cmd, scene) => p.ask = Some(q),
        _ => p.desktop = true,
    }
    p
}

fn app_title(app: &str) -> String {
    let mut c = app.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().collect::<String>() + c.as_str())
}

/// The whole decision, as data: (scene, settings, command, previous window) in, operations out.
pub fn plan_target(scene: &Scene, i: &PlanIn) -> TargetPlan {
    let mut p = plan_window(scene, i);
    if let Some(id) = p.chosen.filter(|id| p.cover.is_none() && p.ask.is_none() && p.not_found.is_none() && scene.find(*id).map_or(false, |w| w.minimized)) {
        if !p.ops.contains(&Op::Restore(id)) {
            p.ops.insert(0, Op::Restore(id));
        }
    }
    p
}

fn plan_window(scene: &Scene, i: &PlanIn) -> TargetPlan {
    let mut p = TargetPlan { user_win: user_window(scene).map(|w| w.id), ..Default::default() };
    let low = i.cmd.to_lowercase();
    let follow = ["now ", "then ", "also ", "and now ", "next "].iter().any(|x| low.starts_with(x));
    let prev = i.prev.filter(|id| scene.find(*id).is_some());
    let forced = i.forced.as_deref().map(str::trim).filter(|v| !v.is_empty());
    let pick = match forced {
        Some(t) => {
            let t = t.to_lowercase();
            match scene.wins.iter().find(|w| w.real() && w.title.to_lowercase().contains(&t)) {
                Some(w) => Pick::Window(w.id),
                None => Pick::Ask(format!("No open window has \"{t}\" in its title.")),
            }
        }
        None => choose_window(&i.cmd, scene, prev, follow),
    };
    p.chosen = match &pick {
        Pick::Window(id) => Some(*id),
        Pick::OpenApp(_) => None,
        Pick::Desktop => None,
        // a command that opens something never ends with a question about windows
        Pick::Ask(q) if forced.is_some() || (p.user_win.is_none() && !opens_something(&i.cmd, scene)) => {
            p.ask = Some(q.clone());
            return p;
        }
        Pick::Ask(_) => None,
    };
    if forced.is_none() {
        if let Some((first, others)) = installed_named(&i.cmd, scene).filter(|(_, o)| !o.is_empty()) {
            p.chosen = None;
            p.ask = Some(format!("Which one do you mean: {first} or {}?", others.join(" or ")));
            return p;
        }
    }
    p.desktop = p.chosen.is_none() && (matches!(pick, Pick::Desktop) || !scene.wins.iter().any(|w| w.real()));
    // with no window of the user's the app is still looked up, so a missing one is asked about
    if forced.is_none() && p.user_win.is_none() {
        if let (Some(look), Some(name)) = (i.lookup, open_name(&i.cmd)) {
            if named_thing(&i.cmd, scene).is_none() && !scene.installed.iter().any(|n| n.eq_ignore_ascii_case(&name)) && !look(&name) {
                p.not_found = Some(name);
                return p;
            }
        }
    }
    if forced.is_some() || !i.other_screen || p.user_win.is_none() || names_screen(&i.cmd, scene) {
        return p;
    }
    let job = classify_job(&i.cmd, scene);
    if job == Job::Front {
        // the user's window: when the pick landed on another window by accident, the user's own is the work place
        return p;
    }
    // look the app up before placing anything: an app that is not there needs no window and no question
    if let (Some(look), Some(name)) = (i.lookup, open_name(&i.cmd)) {
        let known = named_thing(&i.cmd, scene).is_some() || existing_window(&i.cmd, scene, None).is_some() || scene.installed.iter().any(|n| n.eq_ignore_ascii_case(&name)) || look(&name);
        if !known {
            p.not_found = Some(name);
            return p;
        }
    }
    let user = user_window(scene).unwrap().clone();
    let prev_sep = prev.filter(|id| scene.find(*id).map_or(false, |w| scene.monitor_of(w) != scene.monitor_of(&user) && Some(w.id) != Some(user.id)));
    let existing = existing_window(&i.cmd, scene, prev_sep).cloned();
    let named = named_thing(&i.cmd, scene);
    let app = existing.as_ref().map(|w| w.app()).or_else(|| match &named {
        Some(Named::App(a)) | Some(Named::Installed(a)) => Some(a.clone()),
        Some(Named::Site(_)) => None,
        None => None,
    });
    let tab_in_user_browser = is_browser(&user) && existing.is_none() && !matches!(named, Some(Named::App(ref a)) if a != &user.app()) && !matches!(named, Some(Named::Installed(_)));
    let mut place = place_job_mode(scene, job, &app.clone().unwrap_or_default(), existing.as_ref(), tab_in_user_browser, i.any_screen);
    if let Place::AskCover(q) = &place {
        if !i.cover_ok {
            p.cover = Some(q.clone());
            return p;
        }
        place = Place::Default;
    }
    place_into_plan(scene, &user, place, existing.as_ref(), &mut p);
    p
}

/// Turn a placement decision into operations and the fields of the plan. Shared by the plan made before the task
/// and by the late placement of a window that appeared while the task ran.
fn place_into_plan(scene: &Scene, user: &Win, place: Place, existing: Option<&Win>, p: &mut TargetPlan) {
    let protected_rects: Vec<Rect> = protected(scene).iter().filter_map(|id| scene.find(*id)).map(|w| w.rect).collect();
    match place {
        Place::AskCover(_) | Place::Default => {
            p.chosen = existing.map(|w| w.id).or(p.chosen);
            if let Some(w) = existing {
                if w.minimized {
                    p.ops.push(Op::Restore(w.id));
                }
            }
        }
        Place::InUserWindow(id) => p.chosen = Some(id),
        Place::UseWhereItIs(id) => {
            p.chosen = Some(id);
            if let Some(f) = visibility_fix(scene, id) {
                p.ops.push(f);
            }
            if let Some(m) = scene.find(id).and_then(|w| scene.monitor_of(w)) {
                p.sep_mon = Some(m);
            }
        }
        Place::MoveTo { id, mon, keep_maximized } => {
            if let Some(w) = scene.find(id) {
                if w.minimized {
                    p.ops.push(Op::Restore(id));
                }
                let src = scene.monitor_of(w).map(|m| scene.scale(m)).unwrap_or(100);
                p.ops.push(Op::MoveToArea { id, area: scene.area(mon), src_scale: src, dst_scale: scene.scale(mon), keep_maximized });
            }
            // bring it to the top of that screen without activation, unless that would cover a protected window
            if !protected_rects.iter().any(|r| overlaps(*r, scene.area(mon))) {
                p.ops.push(Op::Raise(id));
            }
            p.ops.push(Op::GiveFocusBack(user.id));
            p.sep_mon = Some(mon);
            p.chosen = Some(id);
        }
        Place::OpenOn { app, mon } => {
            p.sep_mon = Some(mon);
            p.open_app = Some(app).filter(|a| !a.is_empty());
            p.chosen = None;
        }
        Place::NewBrowserWindowOn { mon } => {
            p.sep_mon = Some(mon);
            p.new_window = true;
            p.chosen = None;
        }
        Place::Beside { left, right, .. } => {
            p.sep_span = Some((left, right));
            p.sep_mon = scene.monitor_of(user);
            p.chosen = None;
        }
    }
}

/// A window that appeared (or came forward) while the task ran, after the task was planned as working in the
/// user's window: decide its place now with the same rules, and give the focus back to the user's window.
/// `named_mon` is a screen the user named.
pub fn late_place(scene: &Scene, new_id: isize, user_id: isize, other_screen_on: bool, named_mon: Option<usize>, cover_ok: bool) -> TargetPlan {
    late_place_mode(scene, new_id, user_id, other_screen_on, false, named_mon, cover_ok)
}

pub fn late_place_mode(scene: &Scene, new_id: isize, user_id: isize, other_screen_on: bool, any_screen: bool, named_mon: Option<usize>, cover_ok: bool) -> TargetPlan {
    let mut p = TargetPlan { user_win: Some(user_id), chosen: Some(new_id), ..Default::default() };
    if new_id == user_id || (!other_screen_on && named_mon.is_none()) {
        return p;
    }
    // at this moment the new window has the focus: the user's window is the one given by id
    let mut sc = scene.clone();
    sc.focus = Some(user_id);
    let Some(user) = user_window(&sc).cloned() else { return p };
    let Some(w) = sc.find(new_id).cloned() else { return p };
    if w.brian || w.overlay || w.shell {
        return p;
    }
    let mut place = match named_mon {
        Some(m) if m < sc.mons.len() => {
            if sc.monitor_of(&w) == Some(m) { Place::UseWhereItIs(new_id) } else { Place::MoveTo { id: new_id, mon: m, keep_maximized: w.maximized } }
        }
        _ if any_screen && sc.mons.len() >= 2 => {
            // the window just appeared: it stays if it covers nothing that must stay visible, else it goes to a free screen
            let prot: Vec<Rect> = protected(&sc).iter().filter_map(|id| sc.find(*id)).map(|x| x.rect).collect();
            let covers = prot.iter().any(|r| overlaps(*r, w.rect)) || sc.wins.iter().any(|o| o.id != w.id && fills_monitor(&sc, o) && overlaps(o.rect, w.rect));
            // a new window that would cover any visible window of the user goes to a screen with no windows, if there is one
            let covers_any = sc.wins.iter().any(|o| o.id != w.id && !o.minimized && !o.brian && !o.overlay && !o.shell && overlaps(o.rect, w.rect));
            if !covers && covers_any {
                match empty_monitor(&sc, w.id) {
                    Some(m) if sc.monitor_of(&w) != Some(m) => Place::MoveTo { id: new_id, mon: m, keep_maximized: w.maximized },
                    _ => Place::UseWhereItIs(new_id),
                }
            } else if !covers {
                Place::UseWhereItIs(new_id)
            } else {
                match free_monitor(&sc) {
                    Some(m) => Place::MoveTo { id: new_id, mon: m, keep_maximized: w.maximized },
                    None => Place::AskCover(COVER_QUESTION.into()),
                }
            }
        }
        _ => place_job(&sc, Job::Separate, &w.app(), Some(&w), false, true),
    };
    if let Place::AskCover(q) = &place {
        if !cover_ok {
            p.cover = Some(q.clone());
            return p;
        }
        place = Place::Default;
    }
    place_into_plan(&sc, &user, place, Some(&w), &mut p);
    p.chosen = Some(new_id);
    if let (Some((l, r)), Some(m)) = (p.sep_span, p.sep_mon) {
        p.ops.push(Op::MoveToRect { id: new_id, left: l, right: r, area: sc.area(m) });
        p.ops.push(Op::GiveFocusBack(user.id));
    }
    p
}

/// After a launch, open or focus: which window is the one that came? A window that is new since before the
/// action (the one whose title or app matches the hint first), else the window now in front when it is not the
/// user's (an app that was already open and came forward). None while nothing has appeared yet, so the caller polls.
/// Store apps are hosted by ApplicationFrameHost; they are found by their title, which carries the app's name.
pub fn find_launched(before: &Scene, after: &Scene, user: Option<isize>, fg_now: isize, hint: &str) -> Option<isize> {
    let h = hint.trim().to_lowercase();
    let usable = |w: &&Win| w.real() && Some(w.id) != user;
    let new: Vec<&Win> = after.wins.iter().filter(usable).filter(|w| before.find(w.id).is_none()).collect();
    if !h.is_empty() {
        if let Some(w) = new.iter().filter(|w| w.title.to_lowercase().contains(&h) || w.app().contains(&h)).min_by_key(|w| w.z) {
            return Some(w.id);
        }
    }
    if let Some(w) = new.iter().min_by_key(|w| w.z) {
        return Some(w.id);
    }
    if let Some(w) = after.wins.iter().filter(usable).find(|w| w.id == fg_now) {
        return Some(w.id);
    }
    if !h.is_empty() {
        // an already open window of that app, not in front yet
        if let Some(w) = after.wins.iter().filter(usable).filter(|w| w.title.to_lowercase().contains(&h) || w.app().contains(&h)).min_by_key(|w| w.z) {
            return Some(w.id);
        }
    }
    None
}

/// How long a window that was asked for may take to appear.
pub const APPEAR_MS: u128 = 4000;

/// After a launch, open or focus: which window to go on in. When a new window was asked for, only one that was not
/// there before. A window that was already open is taken only where the job may work.
pub fn pick_opened(before: &Scene, after: &Scene, user: Option<isize>, fg_now: isize, hint: &str, new_only: bool, allowed: &dyn Fn(&Win) -> bool) -> Option<isize> {
    let h = hint.trim().to_lowercase();
    let mut only = after.clone();
    only.wins.retain(|w| before.find(w.id).is_none() || (!new_only && allowed(w)));
    if new_only {
        // of the app asked for: another program's window appearing meanwhile is not it
        let app = if h.contains("chrome") { "chrome" } else { "" };
        only.wins.retain(|w| app.is_empty() || w.app() == app);
    }
    find_launched(before, &only, user, fg_now, hint)
}

/// Poll until the window is there, at most `APPEAR_MS`. `now` is milliseconds since the start.
pub fn wait_opened(before: &Scene, user: Option<isize>, hint: &str, new_only: bool, allowed: &dyn Fn(&Win) -> bool, snap: &mut dyn FnMut() -> (Scene, isize), now: &mut dyn FnMut() -> u128, pause: &mut dyn FnMut() -> bool) -> Option<(isize, Scene)> {
    loop {
        let (sc, fg) = snap();
        if let Some(id) = pick_opened(before, &sc, user, fg, hint, new_only, allowed) {
            return Some((id, sc));
        }
        if now() > APPEAR_MS || !pause() {
            return None;
        }
    }
}

/// The scene as the planner sees it when a named profile needs its own new window: no open Chrome window is a
/// candidate (the user's focused one stays, as theirs).
pub fn without_chrome(scene: &Scene) -> Scene {
    let mut s = scene.clone();
    s.wins.retain(|w| w.app() != "chrome" || Some(w.id) == scene.focus);
    s
}

/// The move a window needs when the job's screen (or half of it) was decided before it appeared.
pub fn planned_move(scene: &Scene, w: &Win, mon: usize, span: Option<(i32, i32)>) -> Option<Op> {
    if let Some((l, r)) = span {
        return Some(Op::MoveToRect { id: w.id, left: l, right: r, area: scene.area(mon) });
    }
    (scene.monitor_of(w) != Some(mon)).then(|| Op::MoveToArea { id: w.id, area: scene.area(mon), src_scale: scene.monitor_of(w).map_or(100, |c| scene.scale(c)), dst_scale: scene.scale(mon), keep_maximized: w.maximized })
}

/// The working window closed by itself (a profile picker, a splash screen): the window of the same app that took
/// its place. It must be new since `before`, or have come to the front after it; the one in front wins.
pub fn successor(before: &Scene, after: &Scene, app: &str, user: Option<isize>, fg_now: isize) -> Option<isize> {
    after
        .wins
        .iter()
        .filter(|w| w.real() && Some(w.id) != user && w.app() == app)
        .filter(|w| before.find(w.id).is_none() || (w.id == fg_now && before.focus != Some(w.id)))
        .min_by_key(|w| (w.id != fg_now, w.z))
        .map(|w| w.id)
}

#[cfg(test)]
mod successor_tests {
    use super::*;
    fn w(id: isize, exe: &str, z: usize) -> Win {
        Win { id, title: exe.into(), exe: format!("C:\\{exe}.exe"), rect: (0, 0, 800, 600), brian: false, overlay: false, shell: false, minimized: false, maximized: false, z, last_used: 100 - z as u64 }
    }
    fn s(focus: isize, wins: Vec<Win>) -> Scene {
        Scene { mons: vec![(0, 0, 1920, 1080)], cursor: (0, 0), focus: Some(focus), work: vec![], scales: vec![], installed: vec![], playing: vec![], hosted: vec![], wins }
    }
    #[test]
    fn a_picker_is_replaced_by_a_new_window_of_the_same_app() {
        let app = w(2, "chrome", 0).app();
        let before = s(2, vec![w(2, "chrome", 0), w(9, "notepad", 1)]);
        let after = s(3, vec![w(3, "chrome", 0), w(9, "notepad", 1)]);
        assert_eq!(successor(&before, &after, &app, Some(9), 3), Some(3));
    }
    #[test]
    fn an_open_window_of_the_same_app_that_comes_to_the_front() {
        let app = w(2, "chrome", 0).app();
        let before = s(9, vec![w(9, "notepad", 0), w(2, "chrome", 1), w(4, "chrome", 2)]);
        let after = s(4, vec![w(4, "chrome", 0), w(9, "notepad", 1)]);
        assert_eq!(successor(&before, &after, &app, Some(9), 4), Some(4));
    }
    #[test]
    fn other_apps_and_the_users_window_are_not_taken_and_nothing_means_no_window() {
        let app = w(2, "chrome", 0).app();
        let before = s(2, vec![w(2, "chrome", 0), w(9, "chrome", 1), w(8, "chrome", 2)]);
        // a new window of another app, the user's own window in front, an old window that did not come forward
        let after = s(9, vec![w(9, "chrome", 0), w(5, "notepad", 1), w(8, "chrome", 2)]);
        assert_eq!(successor(&before, &after, &app, Some(9), 9), None);
    }
}

/// Did the user's own words name the screen for the app being opened ("open Paint here", "... on the main screen")?
/// That is their yes to the window lying there being covered. The app and the screen must be in the same part of the
/// sentence; a screen named for something else says nothing about this app.
pub fn opens_on_named_screen(words: &str, app: &str) -> bool {
    let app = app.trim().to_lowercase();
    let app = app.trim_end_matches(".exe");
    let app = if app == "mspaint" { "paint" } else { app };
    if app.len() < 3 {
        return false;
    }
    let l = words.to_lowercase().replace(" then ", ",");
    l.split(['.', ',', ';', '\n', '?', '!']).any(|part| {
        let w: Vec<&str> = part.split(|c: char| !c.is_alphanumeric()).filter(|x| !x.is_empty()).collect();
        let this = w.windows(2).any(|p| p[0] == "this" && matches!(p[1], "screen" | "monitor" | "display"));
        part.contains(app) && (this || w.contains(&"here") || crate::screenlock::named(part).is_some())
    })
}

/// The windows on screen `mon` that such words allow to be covered: never a full-screen one or one playing sound.
pub fn covered_by_words(scene: &Scene, new_id: isize, mon: usize) -> Vec<isize> {
    scene.wins.iter().filter(|w| w.real() && w.id != new_id && scene.monitor_of(w) == Some(mon) && !is_playing(scene, w) && !fills_monitor(scene, w)).map(|w| w.id).collect()
}

/// A screen the command names, as a monitor index.
pub fn named_screen_index(cmd: &str, scene: &Scene) -> Option<usize> {
    named_monitor(cmd, scene, scene.monitor_at(scene.cursor))
}

/// Focus to give back after an action: only when Brian's action moved it away from where it was, the previous
/// window still exists, and the user did not use the mouse or keyboard themselves in the meantime.
pub fn restore_target(prev: isize, working: isize, fg_now: isize, prev_exists: bool, user_acted: bool) -> Option<isize> {
    if prev == 0 || working == 0 || prev == working || !prev_exists || fg_now != working || user_acted {
        None
    } else {
        Some(prev)
    }
}

/// "Open X" with the user's own window excluded: the window of a named app that already exists.
pub fn existing_for(cmd: &str, scene: &Scene) -> Option<isize> {
    existing_window(cmd, scene, None).map(|w| w.id)
}

#[cfg(test)]
mod cover_by_words_tests {
    use super::*;

    #[test]
    fn a_screen_named_for_the_app_opened_is_a_yes_for_that_app_only() {
        for yes in ["open Paint here on the main screen", "open paint on this screen and draw it", "Open Paint on the second screen", "draw it, open Paint here"] {
            assert!(opens_on_named_screen(yes, "paint"), "{yes}");
            assert!(opens_on_named_screen(yes, "mspaint.exe"), "{yes}");
        }
        for no in ["open Paint and draw it", "look at the picture on this screen, then open Paint", "open Notepad here", "search there for Paint"] {
            assert!(!opens_on_named_screen(no, "paint"), "{no}");
        }
    }

    #[test]
    fn a_full_screen_window_or_one_playing_sound_still_needs_the_question() {
        let w = |id: isize, exe: &str, rect: Rect| Win { id, title: exe.into(), exe: format!("C:\\{exe}.exe"), rect, brian: false, overlay: false, shell: false, minimized: false, maximized: false, z: id as usize, last_used: 1 };
        let mut s = Scene { mons: vec![(0, 0, 1920, 1080), (1920, 0, 3840, 1080)], cursor: (10, 10), focus: Some(1), work: vec![], scales: vec![], installed: vec![], playing: vec![], hosted: vec![], wins: vec![w(1, "outlook", (100, 100, 1500, 900)), w(2, "video", (0, 0, 1920, 1080)), w(3, "mspaint", (200, 200, 900, 800)), w(4, "notepad", (2000, 100, 2800, 800))] };
        assert_eq!(covered_by_words(&s, 3, 0), vec![1]);
        assert_eq!(covered_by_words(&s, 3, 1), vec![4]);
        s.playing = vec!["outlook".into()];
        assert!(!covered_by_words(&s, 3, 0).contains(&1) || !is_playing(&s, &s.wins[0]));
    }
}

#[cfg(test)]
mod named_screen_tests {
    use super::*;
    fn w(id: isize, exe: &str, rect: (i32, i32, i32, i32), z: usize) -> Win {
        Win { id, title: exe.into(), exe: format!("C:\\{exe}.exe"), rect, brian: false, overlay: false, shell: false, minimized: false, maximized: false, z, last_used: 100 - z as u64 }
    }
    #[test]
    fn a_named_screen_overrides_the_job_placement() {
        let s = Scene { mons: vec![(0, 0, 1920, 1080), (-2560, 0, 0, 1440)], cursor: (900, 500), focus: Some(1), work: vec![], scales: vec![], installed: vec![], playing: vec![], hosted: vec![], wins: vec![w(1, "outlook", (100, 100, 1800, 1000), 0), w(2, "whatsapp", (300, 200, 1200, 900), 1), w(3, "notepad", (-2000, 100, -800, 800), 2)] };
        // without a screen the job goes to the other screen; with one, the named screen decides
        assert_eq!(classify_job("open WhatsApp", &s), Job::Separate);
        assert!(!names_screen("open WhatsApp", &s));
        assert!(names_screen("open WhatsApp on the primary screen", &s) || names_screen("open notepad on the left screen", &s));
        assert_eq!(choose_window("scroll in notepad on the left screen", &s, None, false), Pick::Window(3));
        assert_eq!(existing_for("open WhatsApp", &s), Some(2));
    }
}

#[cfg(test)]
mod planner_tests {
    use super::*;
    fn win(id: isize, exe: &str, title: &str, rect: Rect, z: usize) -> Win {
        Win { id, title: title.into(), exe: format!("C:\\Apps\\{exe}.exe"), rect, brian: false, overlay: false, shell: false, minimized: false, maximized: false, z, last_used: 1000 - z as u64 }
    }
    /// main 1920x1080 with a 40 px taskbar, a second 2560x1440 screen on the left
    fn scene(wins: Vec<Win>) -> Scene {
        Scene { mons: vec![(0, 0, 1920, 1080), (-2560, 0, 0, 1440)], work: vec![(0, 0, 1920, 1040), (-2560, 0, 0, 1400)], scales: vec![100, 150], installed: vec!["obsidian".into()], playing: vec![], hosted: vec![], cursor: (900, 500), focus: Some(1), wins }
    }
    fn inp(cmd: &str) -> PlanIn {
        PlanIn { cmd: cmd.into(), other_screen: true, ..Default::default() }
    }
    fn chrome_user() -> Win {
        win(1, "chrome", "Library - Google Chrome", (100, 100, 1800, 1000), 0)
    }

    #[test]
    fn ordinary_page_commands_stay_in_the_users_window() {
        let s = scene(vec![chrome_user()]);
        for c in ["search for river and open the first book", "fill in this form", "scroll down", "sort the table by price", "find the cheapest one and open it"] {
            assert_eq!(classify_job(c, &s), Job::Front, "{c}");
            let p = plan_target(&s, &inp(c));
            assert_eq!(p.chosen, Some(1), "{c}");
            assert!(p.ops.is_empty() && p.sep_mon.is_none() && !p.new_window && p.cover.is_none(), "{c}: {p:?}");
        }
    }
    #[test]
    fn something_else_named_is_a_separate_job_even_when_not_open() {
        let s = scene(vec![chrome_user()]);
        for c in ["play lofi on YouTube", "open Spotify", "check Gmail", "ask ChatGPT what a tuple is", "go to Instagram", "message Sam hello", "open Obsidian"] {
            assert_eq!(classify_job(c, &s), Job::Separate, "{c}");
        }
        // the named thing is the user's own page: no separate job
        let yt = scene(vec![win(1, "chrome", "lofi - YouTube - Google Chrome", (100, 100, 1800, 1000), 0)]);
        assert_eq!(classify_job("click the second video on YouTube", &yt), Job::Front);
        assert_eq!(classify_job("click the second video", &yt), Job::Front);
        // a site goes to a new browser window on the other screen, never a tab of the user's browser
        let p = plan_target(&s, &inp("play lofi on YouTube"));
        assert!(p.new_window && p.sep_mon == Some(1) && p.chosen.is_none(), "{p:?}");
    }
    #[test]
    fn a_browser_window_already_showing_the_site_is_reused() {
        let on_other = win(5, "chrome", "lofi - YouTube - Google Chrome", (-2400, 100, -900, 900), 1);
        let s = scene(vec![chrome_user(), on_other]);
        let p = plan_target(&s, &inp("play something on YouTube"));
        assert_eq!(p.chosen, Some(5));
        assert!(!p.new_window && p.open_app.is_none(), "no new window: {p:?}");
        // the one Brian opened for the previous task
        let mine = win(6, "chrome", "New Tab - Google Chrome", (-2400, 100, -900, 900), 1);
        let s2 = scene(vec![chrome_user(), mine]);
        let mut i = inp("now open Instagram");
        i.prev = Some(6);
        let p2 = plan_target(&s2, &i);
        assert_eq!(p2.chosen, Some(6), "{p2:?}");
        assert!(!p2.new_window);
    }
    #[test]
    fn cloaked_windows_are_not_in_the_scene() {
        assert!(!keep_window(true, true, true, false), "suspended store app or another virtual desktop");
        assert!(keep_window(true, false, true, false));
        assert!(!keep_window(false, false, true, false));
        assert!(!keep_window(true, false, false, false), "no title");
        assert!(keep_window(true, false, false, true), "the taskbar");
    }
    #[test]
    fn a_moved_window_is_raised_unless_that_would_cover_a_protected_one() {
        let wa = win(2, "whatsapp", "WhatsApp", (300, 200, 1200, 900), 1);
        let s = scene(vec![chrome_user(), wa]);
        let p = plan_target(&s, &inp("open WhatsApp and send hi to Sam"));
        assert_eq!(p.chosen, Some(2));
        assert_eq!(p.ops.iter().filter(|o| matches!(o, Op::MoveToArea { .. })).count(), 1);
        assert!(p.ops.contains(&Op::Raise(2)), "{:?}", p.ops);
        assert_eq!(p.ops.last(), Some(&Op::GiveFocusBack(1)));
        // the other screen has the protected cursor window on it: no raise there
        let mut s2 = s.clone();
        s2.cursor = (-1000, 500);
        s2.wins.push(win(7, "notepad", "Notes", (-2400, 100, -900, 900), 2));
        let p2 = plan_target(&s2, &inp("open WhatsApp and send hi to Sam"));
        assert!(!p2.ops.contains(&Op::Raise(2)), "{:?}", p2.ops);
    }
    #[test]
    fn a_hidden_or_minimised_working_window_is_raised_or_restored_without_activation() {
        let hidden = win(2, "whatsapp", "WhatsApp", (-2400, 100, -900, 900), 5);
        let cover = win(3, "notepad", "Notes", (-2500, 0, -500, 1000), 1);
        let s = scene(vec![chrome_user(), cover, hidden.clone()]);
        assert_eq!(visibility_fix(&s, 2), Some(Op::Raise(2)));
        let mut m = hidden.clone();
        m.minimized = true;
        let s2 = scene(vec![chrome_user(), m]);
        assert_eq!(visibility_fix(&s2, 2), Some(Op::Restore(2)));
        // never over a protected window: the user's window overlaps it
        let over = win(4, "notepad", "x", (0, 0, 1900, 1000), 1);
        let hid2 = win(2, "whatsapp", "WhatsApp", (200, 200, 900, 800), 5);
        let s3 = scene(vec![chrome_user(), hid2]);
        let _ = over;
        assert_eq!(visibility_fix(&s3, 2), None, "it is behind the user's window, which stays on top");
        // a minimised existing window is restored when the job is placed
        let mut mini = win(2, "whatsapp", "WhatsApp", (300, 200, 1200, 900), 1);
        mini.minimized = true;
        let p = plan_target(&scene(vec![chrome_user(), mini]), &inp("open WhatsApp"));
        assert_eq!(p.chosen, Some(2));
        assert_eq!(p.ops.first(), Some(&Op::Restore(2)));
    }
    #[test]
    fn moves_use_the_work_area_and_the_other_monitors_scale() {
        let wa = win(2, "whatsapp", "WhatsApp", (300, 200, 1200, 900), 1);
        let p = plan_target(&scene(vec![chrome_user(), wa]), &inp("open WhatsApp"));
        let mv = p.ops.iter().find_map(|o| if let Op::MoveToArea { area, src_scale, dst_scale, .. } = o { Some((*area, *src_scale, *dst_scale)) } else { None }).unwrap();
        assert_eq!(mv, ((-2560, 0, 0, 1400), 100, 150), "work area without the taskbar, and both scales");
        // 900x700 at 100% becomes 1350x1050 at 150%, inside the area
        assert_eq!(fit_size((900, 700), 100, 150, (-2560, 0, 0, 1400)), (1350, 1050));
        // never bigger than the area minus a margin, never tiny
        assert_eq!(fit_size((3000, 2000), 100, 100, (0, 0, 1920, 1040)), (1840, 960));
        assert_eq!(fit_size((100, 100), 100, 100, (0, 0, 1920, 1040)), (320, 240));
        assert_eq!(fit_size((1500, 900), 150, 100, (0, 0, 1920, 1040)), (1000, 600));
    }
    #[test]
    fn the_cover_question_continues_the_same_task_on_yes() {
        // one screen, the user's window fills it
        let s = Scene { mons: vec![(0, 0, 1920, 1080)], work: vec![(0, 0, 1920, 1040)], scales: vec![100], installed: vec![], playing: vec![], hosted: vec![], cursor: (900, 500), focus: Some(1), wins: vec![win(1, "chrome", "Library - Google Chrome", (0, 0, 1920, 1040), 0)] };
        let p = plan_target(&s, &inp("open WhatsApp"));
        assert_eq!(p.cover.as_deref(), Some(COVER_QUESTION), "{p:?}");
        assert!(p.ask.is_none(), "it is a yes/no card, not the end of the task");
        let mut yes = inp("open WhatsApp");
        yes.cover_ok = true;
        let p2 = plan_target(&s, &yes);
        assert!(p2.cover.is_none() && p2.ask.is_none(), "{p2:?}");
    }
    #[test]
    fn focus_goes_back_after_real_keyboard_use_for_any_job() {
        assert!(should_return_focus(10, 20, 20, true), "the working window kept the focus");
        assert!(!should_return_focus(10, 20, 10, true), "already back");
        assert!(!should_return_focus(20, 20, 20, true), "the working window was the user's");
        assert!(!should_return_focus(0, 20, 20, true));
        assert!(!should_return_focus(10, 20, 20, false), "it was closed");
    }
}

#[cfg(test)]
mod late_tests {
    use super::*;
    fn win(id: isize, exe: &str, title: &str, rect: Rect, z: usize) -> Win {
        Win { id, title: title.into(), exe: format!("C:\\Apps\\{exe}.exe"), rect, brian: false, overlay: false, shell: false, minimized: false, maximized: false, z, last_used: 1000 - z as u64 }
    }
    fn two(wins: Vec<Win>) -> Scene {
        Scene { mons: vec![(0, 0, 1920, 1080), (-2560, 0, 0, 1440)], work: vec![(0, 0, 1920, 1040), (-2560, 0, 0, 1400)], scales: vec![100, 150], installed: vec![], playing: vec![], hosted: vec![], cursor: (900, 500), focus: Some(1), wins }
    }
    fn one(wins: Vec<Win>) -> Scene {
        Scene { mons: vec![(0, 0, 1920, 1080)], work: vec![(0, 0, 1920, 1040)], scales: vec![100], installed: vec![], playing: vec![], hosted: vec![], cursor: (900, 500), focus: Some(1), wins }
    }
    fn mail() -> Win {
        win(1, "chrome", "Practice mail - Google Chrome", (100, 100, 1800, 1000), 0)
    }

    #[test]
    fn store_app_and_unknown_names_are_separate_jobs_without_the_installed_list() {
        let s = two(vec![mail()]);
        assert!(s.installed.is_empty());
        for c in ["Open Calculator and work out 12 times 8.", "open Zorblax and type hello", "launch Frobnicator", "start Notepad"] {
            assert_eq!(classify_job(c, &s), Job::Separate, "{c}");
        }
        // things on the page are not apps
        for c in ["open the first result", "open it", "open Practice mail", "open the menu and pick settings", "open 3 of them"] {
            assert_eq!(classify_job(c, &s), Job::Front, "{c}");
        }
    }

    #[test]
    fn packaged_app_name_in_the_installed_list_is_found() {
        let mut s = two(vec![mail()]);
        s.installed = vec!["whatsapp".into()];
        assert_eq!(classify_job("open WhatsApp", &s), Job::Separate);
    }

    #[test]
    fn late_window_is_found_even_when_hosted_by_the_frame_host() {
        let before = two(vec![mail()]);
        let mut after = before.clone();
        // Calculator's top-level window belongs to ApplicationFrameHost
        after.wins.insert(0, win(7, "ApplicationFrameHost", "Calculator", (80, 64, 400, 600), 0));
        after.wins[1].z = 1;
        assert_eq!(find_launched(&before, &after, Some(1), 1, "calculator"), Some(7));
        // nothing yet: caller polls
        assert_eq!(find_launched(&before, &before, Some(1), 1, "calculator"), None);
    }

    #[test]
    fn app_already_open_and_forwarded_is_found() {
        let calc = win(7, "ApplicationFrameHost", "Calculator", (80, 64, 400, 600), 1);
        let before = two(vec![mail(), calc]);
        let mut after = before.clone();
        after.wins[1].z = 0;
        after.wins[0].z = 1;
        assert_eq!(find_launched(&before, &after, Some(1), 7, "calculator"), Some(7));
        // not in front yet but there
        assert_eq!(find_launched(&before, &before, Some(1), 1, "calculator"), Some(7));
    }

    #[test]
    fn late_window_goes_to_the_other_screen_and_focus_returns() {
        let mut s = two(vec![mail(), win(7, "calc", "Calculator", (80, 64, 400, 600), 0)]);
        s.wins[0].z = 1;
        let p = late_place(&s, 7, 1, true, None, false);
        assert_eq!(p.sep_mon, Some(1));
        assert_eq!(p.chosen, Some(7));
        assert!(p.ops.iter().any(|o| matches!(o, Op::MoveToArea { id: 7, .. })), "{p:?}");
        assert!(p.ops.iter().any(|o| matches!(o, Op::GiveFocusBack(1))), "{p:?}");
    }

    #[test]
    fn late_window_on_one_screen_asks_or_sits_beside() {
        let s = one(vec![mail(), win(7, "calc", "Calculator", (80, 64, 400, 600), 0)]);
        let p = late_place(&s, 7, 1, true, None, false);
        assert!(p.cover.is_some() || p.sep_span.is_some(), "{p:?}");
        if p.cover.is_some() {
            let q = late_place(&s, 7, 1, true, None, true);
            assert!(q.cover.is_none());
        }
    }

    #[test]
    fn setting_off_changes_nothing() {
        let s = two(vec![mail(), win(7, "calc", "Calculator", (80, 64, 400, 600), 0)]);
        let p = late_place(&s, 7, 1, false, None, false);
        assert!(p.ops.is_empty() && p.sep_mon.is_none() && p.cover.is_none());
        assert_eq!(p.chosen, Some(7));
    }

    #[test]
    fn a_named_screen_is_used_for_the_late_window() {
        let s = two(vec![mail(), win(7, "calc", "Calculator", (80, 64, 400, 600), 0)]);
        let p = late_place(&s, 7, 1, false, Some(1), false);
        assert_eq!(p.sep_mon, Some(1));
    }

    #[test]
    fn click_then_type_with_the_focus_returned_between() {
        // foreground ids: user mail 10, working window 20
        let mut fg = 10;
        let mut field_focused = false;
        // UIA click activates the working window and focuses the field
        fg = 20;
        field_focused = true;
        let remembered = field_focused;
        if let Some(p) = restore_target(10, 20, fg, true, false) {
            fg = p;
            field_focused = false;
        }
        assert_eq!(fg, 10, "focus handed back after the click");
        // typing: the working window takes the focus, the remembered field is focused again, then focus returns
        let prev = fg;
        assert!(prev != 20);
        fg = 20;
        if remembered {
            field_focused = true;
        }
        assert!(field_focused, "the clicked field has the focus before typing");
        if let Some(p) = restore_target(prev, 20, fg, true, false) {
            fg = p;
        }
        assert_eq!(fg, 10, "focus back with the user at the end");
    }

    #[test]
    fn home_focus_decisions() {
        use FocusMove::*;
        // the working window (20) took the focus from the user's (10), even long after the first hand-back
        assert_eq!(focus_decision(10, 20, 20, true, false, false, true), Return(10));
        // the user clicked or typed in the working window: leave it
        assert_eq!(focus_decision(10, 20, 20, true, true, true, true), Nothing);
        // mouse movement alone is not a claim, so the focus still goes back
        assert_eq!(focus_decision(10, 20, 20, true, false, true, true), Return(10));
        // the user went to a third window themself: that is home now, nothing is stolen
        assert_eq!(focus_decision(10, 20, 30, true, false, true, true), NewHome(30));
        // a third window without any user input (an app popped up) is not followed
        assert_eq!(focus_decision(10, 20, 30, true, false, false, true), Nothing);
        // Brian's own or a shell window is never home
        assert_eq!(focus_decision(10, 20, 30, true, false, true, false), Nothing);
        // the user's window is the working window: nothing to return
        assert_eq!(focus_decision(10, 10, 10, true, false, false, true), Nothing);
        // the home window is gone
        assert_eq!(focus_decision(10, 20, 20, false, false, false, true), Nothing);
    }

    #[test]
    fn store_apps_do_not_share_an_identity() {
        let a = win(7, "ApplicationFrameHost", "Calculator", (0, 0, 10, 10), 0);
        let b = win(8, "ApplicationFrameHost", "WhatsApp", (0, 0, 10, 10), 1);
        assert_eq!(a.app(), "calculator");
        assert_eq!(b.app(), "whatsapp");
        assert_ne!(a.app(), b.app());

    }

    #[test]
    fn focus_goes_back_only_when_brian_moved_it() {
        // click activated the working window (20); the user's mail (10) was in front before
        assert_eq!(restore_target(10, 20, 20, true, false), Some(10));
        // the user switched windows themselves
        assert_eq!(restore_target(10, 20, 20, true, true), None);
        assert_eq!(restore_target(10, 20, 30, true, false), None, "someone else has the focus now");
        // nothing changed, no separate window, or the old one is gone
        assert_eq!(restore_target(20, 20, 20, true, false), None);
        assert_eq!(restore_target(10, 0, 0, true, false), None);
        assert_eq!(restore_target(10, 20, 20, false, false), None);
        // stop or denial: the same rule at the end of the task
        assert_eq!(restore_target(10, 20, 20, true, false), Some(10));
    }
}

#[cfg(test)]
mod cover_tests {
    use super::*;
    fn win(id: isize, exe: &str, title: &str, rect: Rect, z: usize, max: bool) -> Win {
        Win { id, title: title.into(), exe: exe.into(), rect, brian: false, overlay: false, shell: false, minimized: false, maximized: max, z, last_used: 1000 - z as u64 }
    }
    fn two(wins: Vec<Win>, cursor: (i32, i32), playing: &[&str]) -> Scene {
        Scene { mons: vec![(0, 0, 1920, 1080), (-2560, 0, 0, 1440)], work: vec![(0, 0, 1920, 1040), (-2560, 0, 0, 1400)], scales: vec![100, 100], installed: vec![], playing: playing.iter().map(|s| s.to_string()).collect(), hosted: vec![], cursor, focus: Some(1), wins }
    }
    fn one(wins: Vec<Win>, playing: &[&str]) -> Scene {
        Scene { mons: vec![(0, 0, 1920, 1080)], work: vec![(0, 0, 1920, 1040)], scales: vec![100], installed: vec![], playing: playing.iter().map(|s| s.to_string()).collect(), hosted: vec![], cursor: (900, 500), focus: Some(1), wins }
    }
    fn user_max() -> Win {
        win(1, "chrome.exe", "Mail - Chrome", (0, 0, 1920, 1040), 0, true)
    }
    fn other_max() -> Win {
        win(2, "code.exe", "main.rs - Code", (-2560, 0, 0, 1400), 1, true)
    }
    fn open(s: &Scene) -> Place {
        place_job_any(s, Job::Separate, "calculator", None, false)
    }

    #[test]
    fn maximised_on_both_screens_opens_over_the_inactive_one_without_asking() {
        let s = two(vec![user_max(), other_max()], (900, 500), &[]);
        assert_eq!(open(&s), Place::OpenOn { app: "calculator".into(), mon: 1 });
        assert!(plan_target(&s, &PlanIn { cmd: "open Calculator".into(), other_screen: true, any_screen: true, ..Default::default() }).cover.is_none());
    }
    #[test]
    fn a_screen_with_room_comes_before_covering_a_maximised_one() {
        let other_small = win(2, "code.exe", "main.rs - Code", (-2400, 100, -900, 900), 1, false);
        let s = two(vec![user_max(), other_small], (900, 500), &[]);
        assert_eq!(open(&s), Place::OpenOn { app: "calculator".into(), mon: 1 });
        // an empty second screen too
        let s2 = two(vec![user_max()], (900, 500), &[]);
        assert_eq!(open(&s2), Place::OpenOn { app: "calculator".into(), mon: 1 });
    }
    #[test]
    fn beside_the_users_window_comes_before_covering_an_inactive_window() {
        let user = win(1, "chrome.exe", "Mail - Chrome", (0, 0, 900, 1040), 0, false);
        let s = two(vec![user, other_max()], (400, 500), &[]);
        assert!(matches!(open(&s), Place::Beside { .. }), "{:?}", open(&s));
    }
    #[test]
    fn a_film_playing_in_a_normal_window_on_the_other_screen_is_never_covered() {
        let film = win(2, "chrome.exe", "Film - Chrome", (-2400, 100, -300, 1300), 1, false);
        let s = two(vec![win(1, "msedge.exe", "Mail", (0, 0, 1920, 1040), 0, true), film.clone()], (900, 500), &["chrome"]);
        assert!(matches!(open(&s), Place::AskCover(_)), "{:?}", open(&s));
        // the same window silent: covered without asking
        let s2 = two(vec![win(1, "msedge.exe", "Mail", (0, 0, 1920, 1040), 0, true), film], (900, 500), &[]);
        assert_eq!(open(&s2), Place::OpenOn { app: "calculator".into(), mon: 1 });
    }
    #[test]
    fn the_window_under_the_cursor_on_the_other_screen_is_protected() {
        let s = two(vec![user_max(), other_max()], (-1000, 600), &[]);
        assert!(matches!(open(&s), Place::AskCover(_)), "{:?}", open(&s));
    }
    #[test]
    fn a_real_full_screen_window_is_never_covered_but_a_maximised_one_may_be() {
        let video = win(2, "vlc.exe", "film.mkv - VLC", (-2560, 0, 0, 1440), 1, false);
        let s = two(vec![user_max(), video], (900, 500), &[]);
        assert!(matches!(open(&s), Place::AskCover(_)), "{:?}", open(&s));
        assert!(protected(&s).contains(&2));
        assert!(!fills_monitor(&two(vec![other_max()], (0, 0), &[]), &other_max()));
    }
    #[test]
    fn one_monitor_maximised_user_window_asks() {
        let s = one(vec![user_max()], &[]);
        assert!(matches!(open(&s), Place::AskCover(_)));
        // a normal window with room beside it does not ask
        let s2 = one(vec![win(1, "chrome.exe", "Mail", (0, 0, 900, 1040), 0, false)], &[]);
        assert!(matches!(open(&s2), Place::Beside { .. }));
    }
    #[test]
    fn the_active_window_is_never_covered_even_when_it_is_the_other_screen() {
        let user_other = win(1, "chrome.exe", "Mail", (-2560, 0, 0, 1400), 0, true);
        let main_max = win(2, "code.exe", "x", (0, 0, 1920, 1040), 1, true);
        let s = two(vec![user_other, main_max], (-1000, 600), &[]);
        assert_eq!(open(&s), Place::OpenOn { app: "calculator".into(), mon: 0 });
    }
    #[test]
    fn a_missing_app_asks_nothing_about_covering() {
        let s = two(vec![user_max(), other_max()], (-1000, 600), &[]);
        let inp = PlanIn { cmd: "open Zorbtastic".into(), other_screen: true, any_screen: true, lookup: Some(|_| false), ..Default::default() };
        let p = plan_target(&s, &inp);
        assert!(p.cover.is_none());
        assert_eq!(p.not_found.as_deref(), Some("Zorbtastic"));
        // a known app still goes through placement
        let known = PlanIn { lookup: Some(|_| true), ..inp.clone() };
        assert!(plan_target(&s, &known).ask.is_none());
        assert_eq!(open_name("open Disney Hotstar and play"), Some("Disney Hotstar".into()));
        assert_eq!(open_name("open github.com"), None);
        assert_eq!(open_name("open the first link"), None);
        assert_eq!(open_name("open downloads"), None);
        assert_eq!(open_name("open recycle bin"), None);
        assert_eq!(open_name("open my documents folder"), None);
    }
}

#[cfg(test)]
mod lookup_phrase_tests {
    use super::*;
    #[test]
    #[ignore]
    fn print_what_spoken_names_resolve_to() {
        for p in ["the anti-gravity app in my laptop", "anti gravity", "Antigravity", "Antigravity Tools", "calculator", "vs code", "whatsapp", "spotify", "chrome"] {
            println!("RESOLVE {p:?} -> {:?}", crate::apps::resolve_for_report(p));
        }
    }

    /// Runs the real lookup on this PC (PATH, registry, Start menu, installed list); opens nothing.
    #[test]
    fn everyday_phrases_are_not_called_missing_apps() {
        let user = Win { id: 1, title: "Mail - Chrome".into(), exe: "C:\\Apps\\chrome.exe".into(), rect: (0, 0, 1920, 1040), brian: false, overlay: false, shell: false, minimized: false, maximized: true, z: 0, last_used: 1000 };
        let s = Scene { mons: vec![(0, 0, 1920, 1080), (-2560, 0, 0, 1440)], work: vec![], scales: vec![], installed: crate::winlist::installed_now(), playing: vec![], hosted: vec![], cursor: (900, 500), focus: Some(1), wins: vec![user] };
        let must_pass = [
            "downloads", "my downloads", "the downloads folder", "documents", "my documents folder", "desktop", "pictures", "music", "videos", "recycle bin", "the recycle bin", "this pc", "file explorer", "mail", "email", "browser", "calendar", "clock", "notes", "store", "wifi settings", "bluetooth", "display settings", "control panel", "task manager", "terminal", "notepad", "calculator", "paint", "chrome", "edge", "word", "excel", "vs code", "youtube", "gmail", "whatsapp", "spotify", "prime video", "hotstar", "disney hotstar", "last file", "budget spreadsheet",
        ];
        let may_miss = ["flipkart", "zorbtastic"];
        let missing = |p: &str| {
            let i = PlanIn { cmd: format!("open {p}"), other_screen: true, any_screen: true, lookup: Some(crate::apps::app_known), ..Default::default() };
            plan_target(&s, &i).not_found.is_some()
        };
        let bad: Vec<&str> = must_pass.iter().copied().filter(|p| missing(p)).collect();
        let still: Vec<&str> = must_pass.iter().chain(may_miss.iter()).copied().filter(|p| missing(p)).collect();
        println!("NOT-FOUND PHRASES: {still:?}");
        assert!(bad.is_empty(), "everyday phrases called missing: {bad:?}");
        assert!(missing("zorbtastic"));
    }
}

#[cfg(test)]
mod fullscreen_behind_popup_tests {
    use super::*;
    #[test]
    fn a_full_screen_film_stays_protected_with_a_small_window_in_front() {
        let mk = |id: isize, title: &str, rect: Rect, maximized: bool, z: usize| Win { id, title: title.into(), exe: "C:\\Apps\\msedge.exe".into(), rect, brian: false, overlay: false, shell: false, minimized: false, maximized, z, last_used: 100 - z as u64 };
        let film = mk(2, "PRACTICE film", (0, 0, 1920, 1080), true, 1);
        let popup = mk(1, "Pop-up", (698, 20, 1222, 384), false, 0);
        let s = Scene { mons: vec![(0, 0, 1920, 1080)], work: vec![(0, 0, 1920, 1040)], scales: vec![100], installed: vec![], playing: vec![], hosted: vec![], cursor: (900, 500), focus: Some(1), wins: vec![popup, film] };
        assert!(protected(&s).contains(&2));
        assert_eq!(free_monitor(&s), None, "nothing may be opened over the film");
        // a maximised ordinary window (taskbar visible) is still not full-screen
        let ord = mk(3, "Doc", (0, 0, 1920, 1040), true, 1);
        let s2 = Scene { wins: vec![mk(1, "Pop-up", (698, 20, 1222, 384), false, 0), ord], ..s };
        assert!(!protected(&s2).contains(&3));
    }
}

#[cfg(test)]
mod one_screen_film_tests {
    use super::*;
    #[test]
    fn a_small_active_window_in_front_of_a_full_screen_film_asks_at_once() {
        let mk = |id: isize, exe: &str, title: &str, rect: Rect, maximized: bool, z: usize| Win { id, title: title.into(), exe: format!("C:\\Apps\\{exe}.exe"), rect, brian: false, overlay: false, shell: false, minimized: false, maximized, z, last_used: 100 - z as u64 };
        let s = Scene { mons: vec![(0, 0, 1920, 1080)], work: vec![(0, 0, 1920, 1040)], scales: vec![100], installed: vec![], playing: vec![], hosted: vec![], cursor: (900, 500), focus: Some(1), wins: vec![mk(1, "powershell", "PRACTICE small window", (700, 350, 1120, 610), false, 0), mk(2, "chrome", "PRACTICE film", (0, 0, 1920, 1080), true, 1)] };
        assert!(matches!(place_job(&s, Job::Separate, "calculator", None, false, true), Place::AskCover(_)));
        // without the film there is room beside the small window
        let s2 = Scene { wins: vec![s.wins[0].clone()], ..s };
        assert!(matches!(place_job(&s2, Job::Separate, "calculator", None, false, true), Place::Beside { .. }));
    }
}

#[cfg(test)]
mod hidden_work_window_tests {
    use super::*;
    #[test]
    fn a_work_window_hidden_behind_the_users_window_needs_the_cover_question() {
        let mk = |id: isize, title: &str, rect: Rect, z: usize| Win { id, title: title.into(), exe: "C:\\Apps\\app.exe".into(), rect, brian: false, overlay: false, shell: false, minimized: false, maximized: false, z, last_used: 100 - z as u64 };
        let user = mk(1, "Claude", (0, 0, 1920, 1040), 0);
        let work = mk(2, "PRACTICE page", (300, 200, 1000, 700), 1);
        let s = Scene { mons: vec![(0, 0, 1920, 1080)], work: vec![(0, 0, 1920, 1040)], scales: vec![100], installed: vec![], playing: vec![], hosted: vec![], cursor: (900, 500), focus: Some(1), wins: vec![user.clone(), work.clone()] };
        assert!(hidden_behind_protected(&s, 2));
        assert_eq!(visibility_fix(&s, 2), None, "never raised over the user's window");
        // behind an ordinary window that is not protected: raised, no question
        let other = mk(3, "Notes", (0, 0, 1920, 1040), 0);
        let tiny = mk(9, "Tiny", (1700, 1000, 1800, 1030), 2);
        let s2 = Scene { focus: Some(9), wins: vec![other, work, tiny], ..s };
        assert!(!hidden_behind_protected(&s2, 2));
    }

    #[test]
    fn a_flashing_window_on_top_is_not_the_users_window() {
        let mk = |id: isize, title: &str, rect: Rect, z: usize| Win { id, title: title.into(), exe: "C:\\Apps\\app.exe".into(), rect, brian: false, overlay: false, shell: false, minimized: false, maximized: false, z, last_used: 100 - z as u64 };
        let user = mk(1, "Claude", (0, 0, 1920, 1040), 5);
        let work = mk(2, "PRACTICE page", (300, 200, 1000, 700), 1);
        let flash = mk(7, "cmd", (400, 300, 700, 500), 0);
        let s = Scene { mons: vec![(0, 0, 1920, 1080)], work: vec![(0, 0, 1920, 1040)], scales: vec![100], installed: vec![], playing: vec![], hosted: vec![], cursor: (900, 500), focus: Some(1), wins: vec![user, work, flash] };
        assert!(!hidden_behind_protected(&s, 2), "a console window that flashes up on top is not a reason to ask");
    }

    #[test]
    fn a_new_window_over_the_users_window_goes_to_an_empty_screen() {
        let mk = |id: isize, title: &str, rect: Rect, z: usize| Win { id, title: title.into(), exe: "C:\\Apps\\app.exe".into(), rect, brian: false, overlay: false, shell: false, minimized: false, maximized: false, z, last_used: 100 - z as u64 };
        let user = mk(1, "Notes", (100, 100, 1500, 900), 1);
        let new = mk(2, "Hotstar", (300, 200, 1200, 800), 0);
        let mut s = Scene { mons: vec![(0, 0, 1920, 1080), (-2560, 0, 0, 1440)], work: vec![(0, 0, 1920, 1040), (-2560, 0, 0, 1440)], scales: vec![100, 100], installed: vec![], playing: vec![], hosted: vec![], cursor: (900, 500), focus: Some(2), wins: vec![new.clone(), user.clone()] };
        let p = late_place_mode(&s, 2, 1, true, true, None, false);
        assert!(matches!(p.cover, None), "no question");
        assert_eq!(p.sep_mon, Some(1), "{p:?}");
        // the left screen is not empty: the window stays where it is
        let other = mk(5, "Mail", (-2000, 100, -500, 900), 2);
        s.wins.push(other);
        assert_eq!(empty_monitor(&s, 2), None);
        s.wins.pop();
        assert_eq!(empty_monitor(&s, 2), Some(1));
    }
}

impl Scene {
    /// The program of the window on top at the centre of window `id` (never its title).
    pub fn top_app_over(&self, id: isize) -> Option<String> {
        let w = self.find(id)?;
        let c = ((w.rect.0 + w.rect.2) / 2, (w.rect.1 + w.rect.3) / 2);
        self.top_at(c).map(|t| t.app())
    }
}

#[cfg(test)]
mod screen_lock_tests {
    use super::*;

    fn w(id: isize, exe: &str, rect: (i32, i32, i32, i32), z: usize) -> Win {
        Win { id, title: exe.into(), exe: format!("C:\\{exe}.exe"), rect, brian: false, overlay: false, shell: false, minimized: false, maximized: false, z, last_used: 100 - z as u64 }
    }
    /// monitor 0 is left of the main one and bigger; the user watches a film there
    fn scene() -> Scene {
        Scene {
            mons: vec![(-2560, -200, 0, 1240), (0, 0, 1920, 1080)],
            wins: vec![w(1, "chrome", (-2560, -200, 0, 1240), 0), w(2, "notepad", (100, 100, 900, 700), 1), w(3, "slack", (-2000, 0, -1000, 800), 2)],
            cursor: (-1200, 500),
            focus: Some(1),
            ..Default::default()
        }
    }
    fn plan(cmd: &str) -> TargetPlan {
        plan_locked(&scene(), &PlanIn { cmd: cmd.into(), prev: Some(1), ..Default::default() }, 1, "primary screen")
    }

    #[test]
    fn only_windows_on_the_named_screen_are_chosen() {
        let p = plan("delete the file on the primary screen");
        assert_eq!((p.chosen, p.sep_mon), (Some(2), Some(1)));
        assert!(p.ops.is_empty() && p.ask.is_none());
    }

    #[test]
    fn a_window_only_on_the_other_screen_is_asked_about_never_used() {
        let p = plan("reply in slack on the primary screen");
        assert!(p.chosen.is_none() && p.ops.is_empty());
        assert!(p.ask.unwrap().contains("only open on your other screen"));
        let p = plan("open chrome on the primary screen");
        assert!(p.desktop && p.chosen.is_none() && p.ask.is_none() && p.sep_mon == Some(1));
    }

    #[test]
    fn an_empty_named_screen_starts_from_its_desktop() {
        let mut s = scene();
        s.wins.remove(1);
        let p = plan_locked(&s, &PlanIn { cmd: "scroll down on the main screen".into(), ..Default::default() }, 1, "primary screen");
        assert!(p.desktop && p.chosen.is_none() && p.ops.is_empty());
    }
}

#[cfg(test)]
mod agreed_cover_tests {
    use super::*;

    fn win(id: isize, exe: &str, rect: Rect) -> Win {
        Win { id, title: exe.into(), exe: format!("C:\\Apps\\{exe}.exe"), rect, brian: false, overlay: false, shell: false, minimized: false, maximized: false, z: id as usize, last_used: 0 }
    }
    fn scene(mons: Vec<Rect>, wins: Vec<Win>, playing: &[&str]) -> Scene {
        Scene { work: mons.clone(), scales: vec![100; mons.len()], mons, cursor: (900, 500), focus: Some(1), installed: vec![], playing: playing.iter().map(|s| s.to_string()).collect(), hosted: vec![], wins }
    }

    #[test]
    fn one_screen_a_maximised_user_window_is_not_brought_back_over_the_work() {
        let (user, work) = ((-8, -8, 1928, 1088), (100, 100, 1500, 900));
        assert!(holds_back(1, 1, user, work), "agreed: it stays behind until the job ends");
        assert!(!holds_back(0, 1, user, work), "no yes: the focus goes back as before");
        assert!(!holds_back(1, 3, user, work), "the user moved to another window themself");
        // a small user window beside the work covers nothing: it gets the focus back
        assert!(!holds_back(1, 1, (1500, 0, 1920, 400), work));
    }

    #[test]
    fn two_screens_the_focus_still_goes_back_when_the_work_is_on_the_other_one() {
        let user = (-8, -8, 1928, 1088);
        assert!(!holds_back(1, 1, user, (-2500, 100, -900, 900)));
        assert!(holds_back(1, 1, user, (200, 100, 1600, 900)));
    }

    #[test]
    fn the_yes_is_not_asked_for_twice_but_a_different_or_playing_window_is() {
        let one = vec![(0, 0, 1920, 1080)];
        let two = vec![(0, 0, 1920, 1080), (-2560, 0, 0, 1440)];
        for mons in [one, two] {
            let wins = || vec![win(1, "claude", (-8, -8, 1928, 1088)), win(2, "vlc", (0, 0, 1920, 1080))];
            let quiet = scene(mons.clone(), wins(), &[]);
            assert!(!cover_needs_question(&quiet, 1, &[1]));
            assert!(cover_needs_question(&quiet, 2, &[1]), "a different window");
            assert!(cover_needs_question(&quiet, 1, &[]));
            let film = scene(mons, wins(), &["claude"]);
            assert!(cover_needs_question(&film, 1, &[1]), "it started playing sound");
        }
    }
}

/// From the command to the window Brian works in, over simulated window lists with late windows.
#[cfg(test)]
mod path_tests {
    use super::*;
    use crate::profiles::{self, Named, Profile};
    use crate::screenlock;

    const MAIN: Rect = (0, 0, 1920, 1080);
    const SECOND: Rect = (-2560, 0, 0, 1440);
    const USER: isize = 1;

    fn win(id: isize, exe: &str, title: &str, rect: Rect, maximized: bool, z: usize) -> Win {
        Win { id, title: title.into(), exe: format!("C:\\Apps\\{exe}.exe"), rect, brian: false, overlay: false, shell: false, minimized: false, maximized, z, last_used: 100 - z as u64 }
    }
    fn inside(m: Rect) -> Rect {
        (m.0 + 100, m.1 + 80, m.0 + 1300, m.1 + 880)
    }
    fn apply(sc: &mut Scene, op: &Op) {
        if let Op::Restore(id) = op {
            let back = inside(sc.mons[0]);
            let w = sc.wins.iter_mut().find(|w| w.id == *id).unwrap();
            w.minimized = false;
            w.rect = back;
        }
        let (id, rect) = match op {
            Op::MoveToArea { id, area, .. } => (*id, inside(*area)),
            Op::MoveToRect { id, left, right, area } => (*id, (*left, area.1, *right, area.3)),
            _ => return,
        };
        sc.wins.iter_mut().find(|w| w.id == id).unwrap().rect = rect;
    }
    fn moved(op: &Op) -> Option<isize> {
        match op {
            Op::MoveToArea { id, .. } | Op::MoveToRect { id, .. } | Op::Restore(id) | Op::Raise(id) => Some(*id),
            _ => None,
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Chrome {
        Closed,
        OnTarget,
        Elsewhere,
        Both,
        Minimised,
    }
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum UserWin {
        Normal,
        Maximised,
        Full,
    }

    #[test]
    fn every_way_of_getting_a_chrome_window_ends_on_the_right_one() {
        let robin = |dir: &str, name: &str, c: (u8, u8, u8)| Profile { dir: dir.into(), name: name.into(), color: Some(c), photo: false };
        let one = vec![robin("Profile 36", "robin", (0x1f, 0x20, 0x20))];
        let several = vec![robin("Profile 20", "Robin", (0x31, 0x19, 0x16)), one[0].clone()];
        let mut bad = Vec::new();
        let mut cases = 0;
        for screens in [1usize, 2] {
            for named in ["", "on the main screen, ", "on the second screen, "] {
                for chrome in [Chrome::Closed, Chrome::OnTarget, Chrome::Elsewhere, Chrome::Both, Chrome::Minimised] {
                    for profile in [None, Some(&one), Some(&several)] {
                        for user in [UserWin::Normal, UserWin::Maximised, UserWin::Full] {
                            for delay in [Some(0u128), Some(500), Some(2000), Some(3900), None] {
                                for wrong in [false, true] {
                                    cases += 1;
                                    if let Err(e) = run(screens, named, chrome, profile.map(|v| v.as_slice()), user, delay, wrong) {
                                        bad.push(format!("{screens} screen(s), '{named}', chrome {chrome:?}, profiles {:?}, user {user:?}, after {delay:?}, wrong screen {wrong}: {e}", profile.map(|p| p.len())));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        assert!(bad.is_empty(), "{} of {cases} failed, first:\n{}", bad.len(), bad.iter().take(12).cloned().collect::<Vec<_>>().join("\n"));
    }

    fn run(screens: usize, named: &str, chrome: Chrome, profile: Option<&[Profile]>, user: UserWin, delay: Option<u128>, wrong: bool) -> Result<(), String> {
        let mons: Vec<Rect> = if screens == 2 { vec![MAIN, SECOND] } else { vec![MAIN] };
        let target = if screens == 2 && named.contains("second") { 1 } else { 0 };
        let other = if screens == 2 { 1 - target } else { 0 };
        let user_rect = match user {
            UserWin::Normal => (200, 100, 1400, 900),
            UserWin::Maximised => (-8, -8, 1928, 1088),
            UserWin::Full => MAIN,
        };
        let mut wins = vec![win(USER, "claude", "Claude", user_rect, user == UserWin::Maximised, 0)];
        let old = |id, m: usize, z| win(id, "chrome", "New Tab - Google Chrome", inside(mons[m]), false, z);
        match chrome {
            Chrome::Closed => {}
            Chrome::OnTarget => wins.push(old(10, target, 1)),
            Chrome::Elsewhere => wins.push(old(11, other, 1)),
            Chrome::Both => wins.extend([old(10, target, 1), old(11, other, 2)]),
            Chrome::Minimised => wins.push(Win { minimized: true, rect: (-32000, -32000, -31840, -31972), ..old(12, target, 1) }),
        }
        let before = Scene { work: mons.clone(), scales: vec![100; mons.len()], mons: mons.clone(), cursor: (600, 500), focus: Some(USER), installed: vec![], playing: vec![], hosted: vec![], wins };
        let cmd = format!("{named}open Chrome{}", if profile.is_some() { ", choose the gray robin profile" } else { "" });
        let with_profile = match profile {
            Some(all) => match profiles::named(&cmd, all) {
                Named::One(p) if p.dir == "Profile 36" => true,
                other => return Err(format!("wrong profile choice {other:?}")),
            },
            None => false,
        };
        let lock = screenlock::named(&cmd).and_then(|n| screenlock::resolve(n, &mons, before.monitor_at(before.cursor)));
        let allowed = |w: &Win| lock.map_or(true, |l| screenlock::window_on(mons[l.index], w.rect));
        let seen = if with_profile { without_chrome(&before) } else { before.clone() };
        let mut inp = PlanIn { cmd: cmd.clone(), other_screen: true, any_screen: true, ..Default::default() };
        let make = |inp: &PlanIn| match lock {
            Some(l) => plan_locked(&seen, inp, l.index, l.name),
            None => plan_target(&seen, inp),
        };
        let mut plan = make(&inp);
        let mut asked = 0;
        if plan.cover.is_some() {
            asked += 1;
            inp.cover_ok = true;
            plan = make(&inp);
        }
        if let Some(q) = plan.ask.clone() {
            return Err(format!("asked instead of doing it: {q}"));
        }
        if with_profile {
            plan.chosen = None;
            plan.ops.clear();
        }
        if plan.ops.iter().filter_map(moved).any(|id| id == USER) {
            return Err("the plan moves the user's window".into());
        }
        let mut now_sc = before.clone();
        for op in &plan.ops {
            apply(&mut now_sc, op);
        }
        // the launch, as the agent does it: a named profile and a screen without Chrome ask for a new window
        let here = now_sc.wins.iter().any(|w| w.app() == "chrome" && allowed(w));
        let anywhere = now_sc.wins.iter().any(|w| w.app() == "chrome");
        let new_only = with_profile || (lock.is_some() && !here && anywhere);
        let opens = new_only || !anywhere;
        let at = if opens { delay } else { Some(0) };
        let opened_on = if wrong { other } else { target };
        let clock = std::cell::Cell::new(0u128);
        let snap_scene = now_sc.clone();
        let found = wait_opened(
            &now_sc,
            plan.user_win,
            "chrome",
            new_only,
            &allowed,
            &mut || {
                let mut s = snap_scene.clone();
                let mut fg = USER;
                if opens && at.is_some_and(|d| clock.get() >= d) {
                    s.wins.push(win(20, "chrome", "about:blank - Google Chrome", inside(s.mons[opened_on]), false, 0));
                    fg = 20;
                } else if !opens {
                    // an open one is brought forward
                    if let Some(w) = s.wins.iter().find(|w| w.app() == "chrome" && allowed(w)) {
                        fg = w.id;
                    }
                }
                (s, fg)
            },
            &mut || clock.get(),
            &mut || {
                clock.set(clock.get() + 150);
                true
            },
        );
        let Some((id, mut after)) = found else {
            return if opens && delay.is_none() { Ok(()) } else { Err("no window was taken".into()) };
        };
        if opens && delay.is_none() {
            return Err(format!("window {id} was taken although none appeared"));
        }
        if new_only && id != 20 {
            return Err(format!("old window {id} taken instead of the new one"));
        }
        if id == USER {
            return Err("the user's window was taken".into());
        }
        let w = after.find(id).cloned().unwrap();
        let mut ops = Vec::new();
        if let Some(m) = plan.sep_mon {
            ops.extend(planned_move(&after, &w, m, plan.sep_span));
        } else if let Some(u) = plan.user_win {
            let mon = lock.map(|l| l.index).or_else(|| named_screen_index(&cmd, &after));
            let mut lp = late_place_mode(&after, id, u, true, true, mon, inp.cover_ok);
            if lp.cover.is_some() {
                asked += 1;
                lp = late_place_mode(&after, id, u, true, true, mon, true);
            }
            ops = lp.ops;
        }
        if ops.iter().filter_map(moved).any(|x| x != id) {
            return Err(format!("a window other than the working one is moved: {ops:?}"));
        }
        for op in &ops {
            apply(&mut after, op);
        }
        if asked > 1 {
            return Err(format!("asked {asked} times"));
        }
        let end = after.find(id).unwrap();
        if let Some(l) = lock {
            if after.monitor_of(end) != Some(l.index) {
                return Err(format!("ends on monitor {:?}, not {}", after.monitor_of(end), l.index));
            }
        }
        if after.find(USER).unwrap().rect != user_rect {
            return Err("the user's window moved".into());
        }
        Ok(())
    }

    #[test]
    fn a_picker_that_closes_is_replaced_by_the_window_that_takes_its_place() {
        let base = |wins: Vec<Win>| Scene { work: vec![MAIN, SECOND], scales: vec![100, 100], mons: vec![MAIN, SECOND], cursor: (600, 500), focus: Some(USER), installed: vec![], playing: vec![], hosted: vec![], wins };
        let user = win(USER, "claude", "Claude", (-8, -8, 1928, 1088), true, 1);
        let picker = base(vec![user.clone(), win(20, "chrome", "Google Chrome", inside(SECOND), false, 0)]);
        let replaced = base(vec![user, win(21, "chrome", "New Tab - Google Chrome", inside(MAIN), false, 0)]);
        assert_eq!(successor(&picker, &replaced, "chrome", Some(USER), 21), Some(21));
        let w = replaced.find(21).unwrap();
        assert!(matches!(planned_move(&replaced, w, 1, None), Some(Op::MoveToArea { id: 21, .. })));
    }
}

#[cfg(test)]
mod own_window_tests {
    use super::*;

    fn win(id: isize, rect: Rect, brian: bool, z: usize) -> Win {
        Win { id, title: if brian { "Brian".into() } else { format!("app {id}") }, exe: if brian { "C:\\Apps\\brian.exe".into() } else { format!("C:\\Apps\\app{id}.exe") }, rect, brian, overlay: false, shell: false, minimized: false, maximized: false, z, last_used: 100 - z as u64 }
    }

    fn scene(wins: Vec<Win>) -> Scene {
        Scene { wins, mons: vec![(0, 0, 1920, 1080), (1920, 0, 3840, 1080)], cursor: (500, 500), focus: None, ..Default::default() }
    }

    #[test]
    fn brians_own_window_is_never_the_working_window() {
        let brian = win(1, (100, 100, 900, 900), true, 0);
        // another window on that screen (behind Brian) is taken
        let s = scene(vec![brian.clone(), win(2, (0, 0, 800, 800), false, 1), win(3, (2000, 0, 2800, 800), false, 2)]);
        assert_eq!(choose_window("fill this in", &s, Some(1), true), Pick::Window(2));
        // none on that screen: the screen itself, not a window elsewhere
        let s = scene(vec![brian, win(3, (2000, 0, 2800, 800), false, 1)]);
        assert_eq!(choose_window("fill this in", &s, Some(1), false), Pick::Desktop);
        let p = plan_target(&s, &PlanIn { cmd: "fill this in".into(), prev: Some(1), forced: None, other_screen: true, any_screen: true, cover_ok: false, lookup: None });
        assert!(p.chosen.is_none() && p.desktop, "{p:?}");
    }
}
