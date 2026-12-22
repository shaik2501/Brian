//! Instant commands: whole-command patterns that Brian runs locally, without a model call.
//! Anything that does not match a known pattern EXACTLY goes to Gemini unchanged.

use crate::agent::PointerKind;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub enum Intent {
    OpenApp(String),
    OpenSite { name: String, url: String, kw: String },
    Search { engine: &'static str, query: String },
    SwitchTab(String),
    FocusApp(String),
    Scroll { down: bool },
    Keys { keys: &'static str, label: &'static str },
    /// a Windows Settings page by name ("open the display settings"): opened through its ms-settings address, never by keys
    Settings(String),
    /// a well-known place ("open downloads", "open the recycle bin"): File Explorer opens it, no model call
    Place(String),
}

/// "open downloads", "open my documents folder", "recycle bin", "this pc".
pub fn place_request(s: &str) -> Option<String> {
    let l = s.trim().trim_end_matches(['.', '!', '?']).to_lowercase();
    let mut r = l.as_str();
    for pre in ["please ", "can you ", "could you "] {
        r = r.strip_prefix(pre).unwrap_or(r);
    }
    let mut had_verb = false;
    for pre in ["open up ", "open ", "show me ", "show ", "go to ", "take me to ", "bring up "] {
        if let Some(x) = r.strip_prefix(pre) {
            r = x;
            had_verb = true;
            break;
        }
    }
    if !had_verb {
        return None;
    }
    crate::apps::place_target(r).map(|k| k.to_string())
}

/// "open the display settings", "show bluetooth settings", "go to sound settings", "display settings".
pub fn settings_request(s: &str) -> Option<String> {
    let l = s.trim().trim_end_matches(['.', '!', '?']).to_lowercase();
    let mut r = l.as_str();
    for pre in ["please ", "can you ", "could you "] {
        r = r.strip_prefix(pre).unwrap_or(r);
    }
    for pre in ["open up ", "open ", "show me ", "show ", "go to ", "take me to ", "bring up "] {
        r = r.strip_prefix(pre).unwrap_or(r);
    }
    r = r.strip_prefix("the ").unwrap_or(r);
    r = r.strip_prefix("windows ").filter(|x| x.contains("settings")).unwrap_or(r);
    let page = r.strip_suffix(" settings").or_else(|| r.strip_suffix(" settings page"))?;
    crate::apps::settings_page_uri(page.trim())?;
    Some(page.trim().to_string())
}

impl Intent {
    pub fn label(&self) -> String {
        match self {
            Intent::OpenApp(a) => format!("open app {a}"),
            Intent::OpenSite { name, .. } => format!("open site {name}"),
            Intent::Search { engine, query } => format!("search {engine} for {query}"),
            Intent::SwitchTab(t) => format!("switch to {t} tab"),
            Intent::FocusApp(a) => format!("focus {a}"),
            Intent::Scroll { down } => format!("scroll {}", if *down { "down" } else { "up" }),
            Intent::Keys { label, .. } => label.to_string(),
            Intent::Settings(p) => format!("open {p} settings"),
            Intent::Place(p) => format!("open {p}"),
        }
    }
    fn is_open_or_search(&self) -> bool {
        matches!(self, Intent::OpenApp(_) | Intent::OpenSite { .. } | Intent::Search { .. } | Intent::Settings(_) | Intent::Place(_))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Parsed {
    pub intent: Intent,
    /// What is left for the model after a clean "open/search ... and <rest>" split.
    pub rest: Option<String>,
}

const FILLERS: &[&str] = &[
    "hey brian", "hi brian", "okay brian", "ok brian", "brian", "i want you to", "i'd like you to", "could you", "can you",
    "would you", "will you", "please", "okay", "ok", "hey", "so",
];

const VERBS: &[&str] = &[
    "play", "click", "open", "press", "select", "watch", "go", "scroll", "type", "search", "find", "tell", "read", "pick", "choose",
    "like", "subscribe", "add", "start", "launch", "switch", "close", "send", "download", "check", "show", "look",
];

/// Lowercase-insensitive cleanup that keeps the original casing: trims punctuation, leading fillers, trailing "please".
fn normalize(text: &str) -> String {
    let mut s = text.trim().to_string();
    loop {
        let before = s.len();
        s = s.trim().trim_end_matches(|c: char| ".?!,;:".contains(c)).trim().to_string();
        let l = s.to_ascii_lowercase();
        for f in FILLERS {
            if l.starts_with(f) && l[f.len()..].chars().next().map_or(false, |c| c == ' ' || c == ',') {
                s = s[f.len()..].trim_start_matches(|c: char| c == ',' || c == ' ').to_string();
                break;
            }
        }
        let l = s.to_ascii_lowercase();
        for t in [" please", " for me", " now"] {
            if l.ends_with(t) {
                s.truncate(s.len() - t.len());
                break;
            }
        }
        if s.len() == before {
            break;
        }
    }
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn strip_prefix_ci<'a>(s: &'a str, p: &str) -> Option<&'a str> {
    if s.len() >= p.len() && s.is_char_boundary(p.len()) && s[..p.len()].eq_ignore_ascii_case(p) { Some(&s[p.len()..]) } else { None }
}

fn strip_suffix_ci<'a>(s: &'a str, p: &str) -> Option<&'a str> {
    if s.len() >= p.len() && s.is_char_boundary(s.len() - p.len()) && s[s.len() - p.len()..].eq_ignore_ascii_case(p) { Some(&s[..s.len() - p.len()]) } else { None }
}

fn site_table(name: &str) -> Option<(&'static str, &'static str, &'static str)> {
    // (canonical name, url, title keyword)
    Some(match name {
        "youtube" => ("youtube", "https://www.youtube.com", "youtube"),
        "gmail" | "google mail" => ("gmail", "https://mail.google.com", "gmail"),
        "google" => ("google", "https://www.google.com", "google"),
        "github" => ("github", "https://github.com", "github"),
        "google drive" | "drive" => ("google drive", "https://drive.google.com", "drive"),
        "google docs" => ("google docs", "https://docs.google.com", "docs"),
        "google maps" | "maps" => ("google maps", "https://maps.google.com", "maps"),
        "google calendar" | "calendar" => ("google calendar", "https://calendar.google.com", "calendar"),
        "netflix" => ("netflix", "https://www.netflix.com", "netflix"),
        "reddit" => ("reddit", "https://www.reddit.com", "reddit"),
        "wikipedia" => ("wikipedia", "https://www.wikipedia.org", "wikipedia"),
        "amazon" => ("amazon", "https://www.amazon.com", "amazon"),
        "linkedin" => ("linkedin", "https://www.linkedin.com", "linkedin"),
        "twitter" => ("twitter", "https://twitter.com", "twitter"),
        "chatgpt" => ("chatgpt", "https://chatgpt.com", "chatgpt"),
        "claude" => ("claude", "https://claude.ai", "claude"),
        "stack overflow" | "stackoverflow" => ("stack overflow", "https://stackoverflow.com", "stack overflow"),
        _ => return None,
    })
}

fn domain_like(x: &str) -> bool {
    if x.contains(' ') || !x.contains('.') || x.starts_with('.') || x.ends_with('.') {
        return false;
    }
    if !x.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-') {
        return false;
    }
    x.rsplit('.').next().map_or(false, |t| t.len() >= 2 && t.chars().all(|c| c.is_ascii_alphabetic()))
}

fn url_encode(q: &str) -> String {
    let mut o = String::new();
    for b in q.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => o.push(b as char),
            b' ' => o.push('+'),
            _ => o.push_str(&format!("%{b:02X}")),
        }
    }
    o
}

pub fn search_url(engine: &str, q: &str) -> String {
    match engine {
        "youtube" => format!("https://www.youtube.com/results?search_query={}", url_encode(q)),
        _ => format!("https://www.google.com/search?q={}", url_encode(q)),
    }
}

fn strip_articles(x: &str) -> &str {
    let mut x = x.trim();
    for a in ["the ", "a ", "an "] {
        if let Some(r) = strip_prefix_ci(x, a) {
            x = r.trim();
        }
    }
    x
}

fn strip_noun_suffix(x: &str) -> String {
    let mut x = x.trim().to_string();
    for suf in [" website", " site", " app", " application", " program", " page"] {
        if let Some(r) = strip_suffix_ci(&x, suf) {
            x = r.trim().to_string();
        }
    }
    x
}

fn engine_of(x: &str) -> Option<&'static str> {
    match x.trim().to_ascii_lowercase().as_str() {
        "youtube" | "you tube" => Some("youtube"),
        "google" => Some("google"),
        _ => None,
    }
}

/// True when the text contains a connective followed by an action verb (a possible multi-part command).
fn has_split(q: &str) -> bool {
    !split_points(q).is_empty()
}

/// (byte position of the connective, connective length) for each connective that starts a new action.
fn split_points(n: &str) -> Vec<(usize, usize)> {
    let l = n.to_ascii_lowercase();
    let mut out = Vec::new();
    for (conn, then_type) in [(" and then ", true), (" then ", true), (" and ", false)] {
        let mut from = 0;
        while let Some(i) = l[from..].find(conn) {
            let pos = from + i;
            let right = &l[pos + conn.len()..];
            let first = right.split_whitespace().next().unwrap_or("");
            if !right.trim().is_empty() && (then_type || VERBS.contains(&first)) && !out.iter().any(|(p, _)| *p == pos) {
                out.push((pos, conn.len()));
            }
            from = pos + conn.len();
        }
    }
    out.sort();
    out
}

fn keys(k: &'static str, label: &'static str) -> Option<Intent> {
    Some(Intent::Keys { keys: k, label })
}

/// Match one WHOLE command (already normalized).
fn parse_whole(s: &str) -> Option<Intent> {
    let l = s.to_ascii_lowercase();
    // fixed phrases
    match l.as_str() {
        "scroll down" | "scroll down a bit" | "scroll down a little" => return Some(Intent::Scroll { down: true }),
        "scroll up" | "scroll up a bit" | "scroll up a little" => return Some(Intent::Scroll { down: false }),
        "page down" => return keys("pagedown", "page down"),
        "page up" => return keys("pageup", "page up"),
        "go to the top" | "scroll to the top" | "go to top" | "scroll to top" | "top of the page" => return keys("ctrl+home", "go to top"),
        "go to the bottom" | "scroll to the bottom" | "go to bottom" | "scroll to bottom" | "bottom of the page" => return keys("ctrl+end", "go to bottom"),
        "go back" | "back" | "navigate back" | "go back a page" => return keys("alt+left", "go back"),
        "go forward" | "forward" | "navigate forward" => return keys("alt+right", "go forward"),
        "refresh" | "reload" | "refresh the page" | "reload the page" | "refresh page" | "reload page" => return keys("f5", "refresh"),
        "new tab" | "open a new tab" | "open new tab" | "open a tab" => return keys("ctrl+t", "new tab"),
        "volume up" | "turn the volume up" | "turn up the volume" | "increase the volume" | "increase volume" => return keys("volumeup", "volume up"),
        "volume down" | "turn the volume down" | "turn down the volume" | "decrease the volume" | "decrease volume" | "lower the volume" => {
            return keys("volumedown", "volume down")
        }
        "mute" | "unmute" | "mute the volume" | "toggle mute" | "mute sound" => return keys("volumemute", "mute"),
        "play" | "pause" | "resume" | "play pause" | "play/pause" | "pause the video" | "pause video" | "play the video" | "resume the video" | "pause the music" | "resume the music" => {
            return keys("playpause", "play/pause")
        }
        _ => {}
    }

    if let Some(p) = settings_request(s) {
        return Some(Intent::Settings(p));
    }
    if let Some(p) = place_request(s) {
        return Some(Intent::Place(p));
    }
    // search forms
    // "search youtube for Q", "search on youtube for Q"
    for pre in ["search ", "search on ", "search in "] {
        if let Some(rest) = strip_prefix_ci(s, pre) {
            let rl = rest.to_ascii_lowercase();
            for eng in ["youtube", "google"] {
                if let Some(q) = rl.strip_prefix(eng).and_then(|r| r.strip_prefix(" for ")) {
                    let off = rest.len() - q.len();
                    return mk_search(engine_of(eng)?, &rest[off..]);
                }
            }
        }
    }
    // "search for Q on youtube|google"
    if let Some(rest) = strip_prefix_ci(s, "search for ") {
        for (suf, eng) in [(" on youtube", "youtube"), (" on google", "google"), (" in youtube", "youtube"), (" in google", "google")] {
            if let Some(q) = strip_suffix_ci(rest, suf) {
                return mk_search(eng, q);
            }
        }
    }
    // "open youtube and search for Q", "go to google and search Q"
    for pre in ["open ", "go to ", "launch ", "start "] {
        if let Some(rest) = strip_prefix_ci(s, pre) {
            let rl = rest.to_ascii_lowercase();
            for eng in ["youtube", "google"] {
                for conn in [" and search for ", " and search ", " and then search for ", " and then search ", " then search for ", " then search "] {
                    let head = format!("{eng}{conn}");
                    if rl.starts_with(&head) {
                        return mk_search(engine_of(eng)?, &rest[head.len()..]);
                    }
                }
            }
        }
    }

    // switch to the X tab
    for pre in ["switch to ", "go to ", "open ", "show "] {
        if let Some(rest) = strip_prefix_ci(s, pre) {
            if let Some(x) = strip_suffix_ci(rest, " tab") {
                let x = strip_articles(x);
                if !x.is_empty() && x.split_whitespace().count() <= 5 && !x.eq_ignore_ascii_case("new") && !x.eq_ignore_ascii_case("a") {
                    return Some(Intent::SwitchTab(x.to_string()));
                }
            }
        }
    }
    // switch to / focus a running app
    for pre in ["switch to ", "focus on ", "focus "] {
        if let Some(rest) = strip_prefix_ci(s, pre) {
            let x = strip_noun_suffix(strip_articles(rest));
            let x = strip_suffix_ci(&x, " window").unwrap_or(&x).trim().to_string();
            if !x.is_empty() && x.split_whitespace().count() <= 3 && x.chars().all(|c| c.is_alphanumeric() || c == ' ' || c == '.' || c == '-') {
                return Some(Intent::FocusApp(x));
            }
        }
    }
    // open / go to a site; open an app
    for (pre, sites_only) in [("open ", false), ("launch ", false), ("start ", false), ("go to ", true), ("navigate to ", true), ("goto ", true)] {
        if let Some(rest) = strip_prefix_ci(s, pre) {
            let x = strip_noun_suffix(strip_articles(rest));
            let xl = x.to_ascii_lowercase();
            if x.is_empty() {
                return None;
            }
            if let Some((name, url, kw)) = site_table(&xl) {
                return Some(Intent::OpenSite { name: name.into(), url: url.into(), kw: kw.into() });
            }
            if domain_like(&xl) {
                let kw = xl.trim_start_matches("www.").split('.').next().unwrap_or("").to_string();
                return Some(Intent::OpenSite { name: xl.clone(), url: format!("https://{xl}"), kw });
            }
            if !sites_only && x.split_whitespace().count() <= 3 && x.chars().all(|c| c.is_alphanumeric() || c == ' ' || c == '.' || c == '-' || c == '+') {
                return Some(Intent::OpenApp(x));
            }
            return None;
        }
    }
    None
}

fn mk_search(engine: &'static str, q: &str) -> Option<Intent> {
    let q = q.trim();
    if q.is_empty() || has_split(q) {
        return None;
    }
    Some(Intent::Search { engine, query: q.to_string() })
}

/// Parse a command. Whole-command match first; otherwise a clean "open/search ... and <next action>" split.
pub fn parse(text: &str) -> Option<Parsed> {
    let n = normalize(text);
    if n.is_empty() {
        return None;
    }
    if let Some(intent) = parse_whole(&n) {
        return Some(Parsed { intent, rest: None });
    }
    for (pos, len) in split_points(&n).into_iter().rev() {
        let (left, right) = (n[..pos].trim(), n[pos + len..].trim());
        if right.is_empty() {
            continue;
        }
        if let Some(intent) = parse_whole(left) {
            if intent.is_open_or_search() {
                return Some(Parsed { intent, rest: Some(right.to_string()) });
            }
        }
    }
    None
}

// ---- execution ----

fn is_browser_exe(e: &str) -> bool {
    ["chrome.exe", "msedge.exe", "firefox.exe", "brave.exe", "opera.exe", "vivaldi.exe"].iter().any(|b| e.eq_ignore_ascii_case(b))
}

fn wait_for(stopped: &dyn Fn() -> bool, ms: u64, mut f: impl FnMut() -> bool) -> bool {
    let t = Instant::now();
    while t.elapsed() < Duration::from_millis(ms) {
        if f() {
            return true;
        }
        if stopped() {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    f()
}

fn title_has(kw: &str) -> bool {
    let (t, e) = crate::apps::foreground_info();
    if e.eq_ignore_ascii_case("brian.exe") {
        return false;
    }
    let k = kw.to_lowercase();
    t.to_lowercase().contains(&k) || e.to_lowercase().contains(&k.replace(' ', ""))
}

/// Run an intent and verify it locally. Ok(description) on verified success, Err(reason) otherwise.
pub fn execute(it: &Intent, stopped: &dyn Fn() -> bool, pointer: &dyn Fn(i32, i32, PointerKind), lead_ms: u64) -> Result<String, String> {
    let e = |x: anyhow::Error| x.to_string();
    match it {
        Intent::OpenSite { name, url, kw } => {
            crate::apps::open_url(url, None).map_err(e)?;
            if wait_for(stopped, 5000, || { let (t, ex) = crate::apps::foreground_info(); is_browser_exe(&ex) && t.to_lowercase().contains(&kw.to_lowercase()) }) {
                Ok(format!("opened {name}"))
            } else {
                Err(format!("{name} did not show up in the foreground"))
            }
        }
        Intent::Search { engine, query } => {
            crate::apps::open_url(&search_url(engine, query), None).map_err(e)?;
            if wait_for(stopped, 5000, || { let (t, ex) = crate::apps::foreground_info(); is_browser_exe(&ex) && t.to_lowercase().contains(engine) }) {
                Ok(format!("searched {engine} for \"{query}\""))
            } else {
                Err(format!("the {engine} results did not show up"))
            }
        }
        Intent::OpenApp(name) => {
            if !crate::apps::app_exact(name) {
                return Err(format!("no confident match for an installed app named '{name}'"));
            }
            crate::apps::launch_app(name).map_err(e)?;
            let hint = name.to_lowercase().replace(' ', "");
            let alt = if hint == "calculator" { "calc".to_string() } else { hint.clone() };
            if wait_for(stopped, 3000, || title_has(&hint) || title_has(name) || title_has(&alt)) {
                Ok(format!("opened {name}"))
            } else {
                Err(format!("{name} is not in the foreground after launching"))
            }
        }
        Intent::SwitchTab(x) => {
            let names = crate::uia::tab_names(x);
            if names.len() != 1 {
                return Err(format!("{} tabs match '{x}' (need exactly one)", names.len()));
            }
            if let Some((cx, cy)) = crate::uia::tab_center(x) {
                let ms = crate::overlay::travel_ms((cx, cy));
                pointer(cx, cy, PointerKind::Move);
                let until = Instant::now() + Duration::from_millis(if ms == 0 { 0 } else { (ms + 30).max(lead_ms) });
                while Instant::now() < until && !stopped() {
                    std::thread::sleep(Duration::from_millis(15));
                }
                pointer(cx, cy, PointerKind::Click);
            }
            crate::uia::select_tab(x).map_err(e)?;
            let want = names[0].to_lowercase();
            if wait_for(stopped, 1500, || crate::apps::foreground_info().0.to_lowercase().contains(&want)) {
                Ok(format!("switched to tab '{}'", names[0]))
            } else {
                Err(format!("tab '{}' did not become active", names[0]))
            }
        }
        Intent::FocusApp(x) => {
            let k = x.to_lowercase();
            let m: Vec<_> = crate::apps::windows_list()
                .into_iter()
                .filter(|(h, t)| {
                    let ex = crate::apps::exe_of(*h);
                    !ex.eq_ignore_ascii_case("brian.exe") && (t.to_lowercase().contains(&k) || ex.to_lowercase().trim_end_matches(".exe") == k)
                })
                .collect();
            if m.len() != 1 {
                return Err(format!("{} windows match '{x}' (need exactly one)", m.len()));
            }
            crate::apps::focus_window(x).map_err(e)?;
            if wait_for(stopped, 1500, || title_has(&k)) {
                Ok(format!("focused {x}"))
            } else {
                Err(format!("{x} is not in the foreground"))
            }
        }
        Intent::Scroll { down } => {
            crate::apps::restore_external().map_err(e)?;
            let (x, y) = crate::apps::foreground_center().unwrap_or((600, 400));
            let sel = sel_at(x, y);
            let before = crate::screen::thumb(sel).ok();
            pointer(x, y, PointerKind::Scroll);
            // borrow-and-restore: the user's real mouse goes back where it was
            crate::input::with_restore(|| crate::input::scroll(x, y, if *down { 5 } else { -5 })).map_err(e)?;
            let dir = if *down { "down" } else { "up" };
            if moved(sel, before, stopped) {
                Ok(format!("scrolled {dir}"))
            } else {
                Err(format!("{NO_CHANGE}already at the {}, or this page can't scroll", if *down { "bottom" } else { "top" }))
            }
        }
        Intent::Settings(page) => crate::apps::open_item(None, Some(page)).map(|_| format!("opened the {page} settings")).map_err(e),
        Intent::Place(p) => crate::apps::open_place(p).map_err(e),
        Intent::Keys { keys, label } => {
            let media = keys.starts_with("volume") || *keys == "playpause";
            if !media {
                crate::apps::restore_external().map_err(e)?;
            }
            let scrolly = matches!(*keys, "pagedown" | "pageup" | "ctrl+home" | "ctrl+end");
            let sel = crate::apps::foreground_center().map(|(x, y)| sel_at(x, y));
            let before = if scrolly { sel.and_then(|s| crate::screen::thumb(s).ok()) } else { None };
            crate::input::press_keys(keys).map_err(e)?;
            if scrolly {
                if let Some(sel) = sel {
                    if !moved(sel, before, stopped) {
                        let end = if matches!(*keys, "pageup" | "ctrl+home") { "top" } else { "bottom" };
                        return Err(format!("{NO_CHANGE}already at the {end}, or this page can't scroll"));
                    }
                }
            }
            Ok(label.to_string())
        }
    }
}

/// Prefix of an Err that is a final answer ("nothing happened"), not a reason to ask the model.
pub const NO_CHANGE: &str = "NOCHANGE:";

fn sel_at(x: i32, y: i32) -> crate::screen::Sel {
    match crate::screen::monitors() {
        Ok(m) => crate::screen::Sel::Index(crate::screen::monitor_at(&m, x, y).unwrap_or_else(|| crate::screen::primary_index(&m))),
        Err(_) => crate::screen::Sel::Index(0),
    }
}

/// Did the screen change within ~700 ms?
fn moved(sel: crate::screen::Sel, before: Option<Vec<u8>>, stopped: &dyn Fn() -> bool) -> bool {
    let Some(b) = before else { return true }; // cannot tell: do not claim failure
    let t = Instant::now();
    while t.elapsed() < Duration::from_millis(700) {
        std::thread::sleep(Duration::from_millis(100));
        if let Ok(a) = crate::screen::thumb(sel) {
            if crate::screen::thumb_changed(&b, &a) {
                return true;
            }
        }
        if stopped() {
            break;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn whole(s: &str) -> Intent {
        let p = parse(s).unwrap_or_else(|| panic!("no match: {s}"));
        assert!(p.rest.is_none(), "unexpected split: {s}");
        p.intent
    }

    #[test]
    fn positives() {
        assert_eq!(whole("Open YouTube."), Intent::OpenSite { name: "youtube".into(), url: "https://www.youtube.com".into(), kw: "youtube".into() });
        assert_eq!(whole("hey Brian, please open gmail"), Intent::OpenSite { name: "gmail".into(), url: "https://mail.google.com".into(), kw: "gmail".into() });
        assert!(matches!(whole("go to github"), Intent::OpenSite { .. }));
        assert!(matches!(whole("open example.com"), Intent::OpenSite { ref url, .. } if url == "https://example.com"));
        assert_eq!(whole("Launch Notepad"), Intent::OpenApp("Notepad".into()));
        assert_eq!(whole("can you open the calculator app please"), Intent::OpenApp("calculator".into()));
        assert_eq!(whole("search youtube for lofi beats"), Intent::Search { engine: "youtube", query: "lofi beats".into() });
        assert_eq!(whole("search for rust lifetimes on google"), Intent::Search { engine: "google", query: "rust lifetimes".into() });
        assert_eq!(whole("open youtube and search for Cats and Dogs"), Intent::Search { engine: "youtube", query: "Cats and Dogs".into() });
        assert_eq!(whole("switch to the gmail tab"), Intent::SwitchTab("gmail".into()));
        assert_eq!(whole("switch to spotify"), Intent::FocusApp("spotify".into()));
        assert_eq!(whole("Scroll down."), Intent::Scroll { down: true });
        assert_eq!(whole("open the display settings"), Intent::Settings("display".into()));
        assert_eq!(whole("show bluetooth settings"), Intent::Settings("bluetooth".into()));
        assert_eq!(whole("Open the Display settings."), Intent::Settings("display".into()));
        assert!(settings_request("open the zorb settings").is_none() && settings_request("open settings").is_none());
        assert_eq!(whole("page up"), Intent::Keys { keys: "pageup", label: "page up" });
        assert_eq!(whole("go to the bottom"), Intent::Keys { keys: "ctrl+end", label: "go to bottom" });
        assert_eq!(whole("go back"), Intent::Keys { keys: "alt+left", label: "go back" });
        assert_eq!(whole("refresh the page"), Intent::Keys { keys: "f5", label: "refresh" });
        assert_eq!(whole("new tab"), Intent::Keys { keys: "ctrl+t", label: "new tab" });
        assert_eq!(whole("volume up"), Intent::Keys { keys: "volumeup", label: "volume up" });
        assert_eq!(whole("mute"), Intent::Keys { keys: "volumemute", label: "mute" });
        assert_eq!(whole("pause"), Intent::Keys { keys: "playpause", label: "play/pause" });
    }

    #[test]
    fn near_misses_go_to_the_model() {
        for s in [
            "open chrome and do my taxes and email them",
            "search for cats",
            "search youtube for",
            "scroll down to the pricing section",
            "play the new taylor swift song",
            "go to settings",
            "open",
            "open the pod bay doors and wait for further orders ok",
            "switch to",
            "mute the tab and also the other one",
            "go back to the previous email and reply",
            "type hello world",
            "what is the weather",
        ] {
            assert!(parse(s).is_none(), "should not match: {s}");
        }
    }

    #[test]
    fn risky_commands_never_match() {
        for s in [
            "close the tab", "close chrome", "delete all my files", "delete the email", "send the email", "send this message to bob", "buy it now",
            "uninstall spotify", "format the drive", "sign out", "log in", "empty the recycle bin", "close all tabs", "shut down the computer",
            "open cmd and run del /s *",
        ] {
            assert!(parse(s).is_none(), "should not match: {s}");
        }
    }

    #[test]
    fn clean_splits() {
        let p = parse("open youtube and play the first video").unwrap();
        assert!(matches!(p.intent, Intent::OpenSite { .. }));
        assert_eq!(p.rest.as_deref(), Some("play the first video"));
        let p = parse("search youtube for cats and play the first video").unwrap();
        assert_eq!(p.intent, Intent::Search { engine: "youtube", query: "cats".into() });
        assert_eq!(p.rest.as_deref(), Some("play the first video"));
        let p = parse("open notepad then type hello").unwrap();
        assert_eq!(p.intent, Intent::OpenApp("notepad".into()));
        assert_eq!(p.rest.as_deref(), Some("type hello"));
        let p = parse("open youtube and search for lofi and click the first result").unwrap();
        assert_eq!(p.intent, Intent::Search { engine: "youtube", query: "lofi".into() });
        assert_eq!(p.rest.as_deref(), Some("click the first result"));
        // the query itself contains "and" without a following action verb: not a split
        let p = parse("search google for salt and pepper").unwrap();
        assert_eq!(p.intent, Intent::Search { engine: "google", query: "salt and pepper".into() });
        assert!(p.rest.is_none());
    }

    #[test]
    fn splits_only_after_open_or_search() {
        assert!(parse("scroll down and click the button").is_none());
        assert!(parse("go back and send the email").is_none());
    }

    #[test]
    fn urls() {
        assert_eq!(search_url("youtube", "a b&c"), "https://www.youtube.com/results?search_query=a+b%26c");
        assert_eq!(search_url("google", "x"), "https://www.google.com/search?q=x");
    }
}

#[cfg(test)]
mod place_tests {
    use super::*;
    #[test]
    fn known_places_open_without_the_model() {
        for (s, k) in [("open downloads", "downloads"), ("Open my downloads folder.", "downloads"), ("open the recycle bin", "recycle bin"), ("open this pc", "this pc"), ("show documents", "documents"), ("please open desktop", "desktop")] {
            assert_eq!(place_request(s).as_deref(), Some(k), "{s}");
            assert_eq!(parse(s).map(|p| p.intent), Some(Intent::Place(k.into())), "{s}");
        }
        assert_eq!(place_request("downloads"), None);
        assert_eq!(place_request("open the first download link"), None);
    }
}
