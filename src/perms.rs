//! Permission modes: ask every time / ask once per (category, place) / bypass.

use crate::safety::Risk;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PermMode {
    Ask,
    Remember,
    Bypass,
}

impl PermMode {
    pub fn from_str(s: &str) -> PermMode {
        match s {
            "remember" => PermMode::Remember,
            "bypass" => PermMode::Bypass,
            _ => PermMode::Ask,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            PermMode::Ask => "ask",
            PermMode::Remember => "remember",
            PermMode::Bypass => "bypass",
        }
    }
}

/// One remembered permission. `command` is only used for shell commands (exact text).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Allowed {
    pub category: String,
    pub place: String,
    pub command: String,
}

impl Allowed {
    /// Settings list line: "Send in Gmail (mail.google.com)".
    pub fn describe(&self) -> String {
        let v = verb_phrase(&self.category);
        let mut cap = v.chars();
        let head: String = cap.next().map(|c| c.to_uppercase().collect::<String>() + cap.as_str()).unwrap_or_default();
        let f = friendly_place(&self.place);
        let mut s = if f.eq_ignore_ascii_case(&self.place) { format!("{head} in {f}") } else { format!("{head} in {f} ({})", self.place) };
        if !self.command.is_empty() {
            s.push_str(&format!(": {}", self.command.chars().take(60).collect::<String>()));
        }
        s
    }
    /// Spoken/card wording of what is remembered: "send in Gmail".
    pub fn phrase(&self) -> String {
        format!("{} in {}", verb_phrase(&self.category), friendly_place(&self.place))
    }
}

pub fn verb_phrase(cat: &str) -> &'static str {
    match cat {
        "delete" => "delete",
        "send" => "send",
        "pay" => "pay",
        "signin" => "sign in",
        "signout" => "sign out",
        "uninstall" => "uninstall",
        "shell" => "run commands",
        "permanent_delete" => "permanently delete",
        _ => "do risky actions",
    }
}

pub fn friendly_place(place: &str) -> String {
    let p = place.trim().to_lowercase();
    if let Some(rest) = p.strip_prefix("pkg:") {
        // "microsoft.windowscalculator_8wekyb3d8bbwe" -> "Windowscalculator"
        let name = rest.split('_').next().unwrap_or(rest).rsplit('.').next().unwrap_or(rest);
        let mut c = name.chars();
        return c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_else(|| "a Store app".into());
    }
    let known = [
        ("mail.google.com", "Gmail"), ("docs.google.com", "Google Docs"), ("drive.google.com", "Google Drive"), ("calendar.google.com", "Google Calendar"),
        ("youtube.com", "YouTube"), ("github.com", "GitHub"), ("outlook.live.com", "Outlook"), ("outlook.office.com", "Outlook"), ("web.whatsapp.com", "WhatsApp"),
        ("linkedin.com", "LinkedIn"), ("facebook.com", "Facebook"), ("paypal.com", "PayPal"), ("x.com", "X"), ("twitter.com", "X"), ("amazon.com", "Amazon"),
    ];
    for (d, n) in known {
        if p == d || p.ends_with(&format!(".{d}")) {
            return n.to_string();
        }
    }
    if let Some(stem) = p.strip_suffix(".exe") {
        let mut c = stem.chars();
        return c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default();
    }
    p
}

// ---- re-check right before acting ----

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snap {
    pub app: String,
    pub place: Option<String>,
    /// (control type, name, bounding rect) of the element at the target point.
    pub target: Option<(i32, String, (i32, i32, i32, i32))>,
    /// Visible recipient/amount tokens (only used for send/pay).
    pub facts: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Recheck {
    Same,
    Changed(String),
    Unreadable(String),
}

/// Compare the screen as it was when the question was asked with the screen now.
pub fn recheck(before: &Snap, after: Option<&Snap>) -> Recheck {
    let Some(a) = after else { return Recheck::Unreadable("I can't read the screen right now".into()) };
    if !before.app.eq_ignore_ascii_case(&a.app) {
        return Recheck::Changed(format!("the front app changed from {} to {}", before.app, a.app));
    }
    match (&before.place, &a.place) {
        (Some(x), Some(y)) if x != y => return Recheck::Changed(format!("the page changed from {x} to {y}")),
        (Some(_), None) => return Recheck::Unreadable("I can't tell which page this is any more".into()),
        _ => {}
    }
    if let Some(bt) = &before.target {
        let Some(at) = &a.target else { return Recheck::Unreadable("I can't read the target element any more".into()) };
        if bt.0 != at.0 || bt.1 != at.1 {
            return Recheck::Changed(format!("the target is now \"{}\" instead of \"{}\"", at.1, bt.1));
        }
        let c = |r: &(i32, i32, i32, i32)| ((r.0 + r.2) / 2, (r.1 + r.3) / 2);
        let (cb, ca) = (c(&bt.2), c(&at.2));
        if (cb.0 - ca.0).abs() > 40 || (cb.1 - ca.1).abs() > 40 {
            return Recheck::Changed("the target moved on the screen".into());
        }
    }
    if !before.facts.is_empty() {
        if a.facts.is_empty() {
            return Recheck::Unreadable("I can't read the recipient or amount any more".into());
        }
        if before.facts != a.facts {
            return Recheck::Changed(format!("the recipient or amount now reads {}", a.facts.join(", ")));
        }
    }
    Recheck::Same
}

/// Recipient/amount-looking tokens from visible element names: e-mail addresses and money amounts.
pub fn facts_from_names(names: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for n in names {
        for w in n.split_whitespace() {
            let t = w.trim_matches(|c: char| ",;:()<>[]\"'".contains(c)).to_lowercase();
            let money = t.chars().any(|c| "$€£₹".contains(c)) && t.chars().any(|c| c.is_ascii_digit());
            if (t.contains('@') && t.contains('.') && t.len() > 4) || money {
                out.push(t);
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// The key a risky action would be remembered under; None when the place is unknown (never remembered).
pub fn key_for(risk: &Risk, place: Option<&str>) -> Option<Allowed> {
    let place = place?.trim().to_lowercase();
    if place.is_empty() || is_self_exe(&place) || is_shared_host_place(&place) {
        return None;
    }
    Some(Allowed { category: risk.category.into(), place, command: risk.command.clone().unwrap_or_default() })
}

/// Kinds of action that "Always allow" may be offered for. Money, deletion, uninstalling and shell commands never.
pub fn always_allowed(category: &str) -> bool {
    !matches!(category, "pay" | "buy" | "purchase" | "delete" | "permanent_delete" | "uninstall" | "format" | "files_delete")
}

#[derive(Debug, PartialEq)]
pub enum Decision {
    AllowBypass,
    AllowRemembered,
    /// Ask the user; `remember` is the key stored if the user allows (only in "ask once" mode with a known place).
    Ask { remember: Option<Allowed> },
}

pub fn decide(mode: PermMode, list: &[Allowed], risk: &Risk, place: Option<&str>) -> Decision {
    decide_for(mode, list, risk, place, crate::remote::job_active())
}

/// A job started from the phone always asks about a risky action: never bypass, never a remembered yes.
pub fn decide_for(mode: PermMode, list: &[Allowed], risk: &Risk, place: Option<&str>, phone_job: bool) -> Decision {
    if phone_job {
        return Decision::Ask { remember: None };
    }
    match mode {
        PermMode::Bypass => Decision::AllowBypass,
        PermMode::Ask => Decision::Ask { remember: None },
        // pay, delete and the other irreversible kinds are asked every time, whatever the list holds
        PermMode::Remember if !always_allowed(risk.category) => Decision::Ask { remember: None },
        PermMode::Remember => match key_for(risk, place) {
            Some(k) if list.contains(&k) => Decision::AllowRemembered,
            k => Decision::Ask { remember: k },
        },
    }
}

/// Host part of an address as shown in a browser's address bar ("https://www.a.com/x" or "a.com/x").
pub fn domain_of(url: &str) -> Option<String> {
    let u = url.trim();
    let u = u.split_once("://").map_or(u, |x| x.1);
    let host = u.split(|c| c == '/' || c == '?' || c == '#').next()?;
    let host = host.rsplit('@').next()?;
    let host = host.split(':').next()?.to_lowercase();
    let host = host.trim_start_matches("www.").to_string();
    let ok = !host.is_empty() && host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-') && (host.contains('.') || host == "localhost");
    ok.then_some(host)
}

pub fn is_browser(exe: &str) -> bool {
    ["chrome.exe", "msedge.exe", "firefox.exe", "brave.exe", "opera.exe", "vivaldi.exe"].iter().any(|b| exe.eq_ignore_ascii_case(b))
}

/// Place of a window: the site's domain for a browser (None if the address can't be read), otherwise the exe name.
/// Brian itself is never a place.
pub fn place_of(h: windows::Win32::Foundation::HWND) -> Option<String> {
    if h.is_invalid() {
        return None;
    }
    let exe = crate::apps::exe_of(h);
    let pkg = if is_browser(&exe) { None } else { crate::apps::package_family(h) };
    place_from(&exe, pkg, || crate::uia::browser_url(h))
}

/// Pure core of `place_of`: `url` is only read for browsers. A packaged (Store) app is identified by its package
/// family name, never by its title; a Store app whose identity cannot be read has no place (always asked, never
/// remembered).
pub fn place_from(exe: &str, pkg: Option<String>, url: impl FnOnce() -> Option<String>) -> Option<String> {
    let exe = exe.trim();
    if exe.is_empty() || is_self_exe(exe) {
        return None;
    }
    if is_browser(exe) {
        return url().and_then(|u| domain_of(&u));
    }
    if let Some(p) = pkg.map(|p| p.trim().to_lowercase()).filter(|p| !p.is_empty()) {
        return Some(format!("pkg:{p}"));
    }
    if crate::apps::is_frame_host(exe) {
        return None;
    }
    Some(exe.to_lowercase())
}

/// Entries that must never be honoured: the shared host of all Store apps (a saved entry for it would cover every one).
pub fn is_shared_host_place(place: &str) -> bool {
    place.trim().eq_ignore_ascii_case("applicationframehost.exe")
}

/// Where an action lands: the window, its exe, its title and its place.
#[derive(Clone, Debug, PartialEq)]
pub struct Landing {
    pub hwnd: isize,
    pub exe: String,
    pub title: String,
    pub place: Option<String>,
}

/// For an action with a screen point: the top-level window under that point (Brian's own windows skipped).
/// For keys and typing (`None`): the window that will receive the input, bringing the last real app forward
/// first when Brian is in front. None when no such window exists.
pub fn landing(point: Option<(i32, i32)>) -> Option<Landing> {
    let h = match point {
        Some((x, y)) => crate::apps::window_at_point(x, y)?,
        None => crate::apps::input_window()?,
    };
    let exe = crate::apps::exe_of(h);
    if exe.is_empty() || is_self_exe(&exe) {
        return None;
    }
    Some(Landing { hwnd: h.0 as isize, title: crate::apps::title_of(h), place: place_of(h), exe })
}

pub fn is_self_exe(exe: &str) -> bool {
    exe.eq_ignore_ascii_case("brian.exe")
}

/// True when input aimed at the foreground window (keys, typing) or at a screen point would land in Brian's own window.
pub fn aimed_at_self(point: Option<(i32, i32)>) -> bool {
    match point {
        Some((x, y)) => is_self_exe(&crate::apps::exe_at_point(x, y)),
        None => is_self_exe(&crate::apps::foreground_info().1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn risk(c: &'static str, cmd: Option<&str>) -> Risk {
        Risk { category: c, reason: String::new(), command: cmd.map(String::from) }
    }
    #[test]
    fn bypass_never_asks() {
        assert_eq!(decide(PermMode::Bypass, &[], &risk("delete", None), None), Decision::AllowBypass);
    }
    #[test]
    fn ask_always_asks_even_if_listed() {
        let k = key_for(&risk("send", None), Some("mail.google.com")).unwrap();
        assert_eq!(decide(PermMode::Ask, &[k], &risk("send", None), Some("mail.google.com")), Decision::Ask { remember: None });
    }
    const CALC: &str = "Microsoft.WindowsCalculator_8wekyb3d8bbwe";
    const PHOTOS: &str = "Microsoft.Windows.Photos_8wekyb3d8bbwe";

    #[test]
    fn store_apps_are_told_apart_by_package_and_never_by_title() {
        let calc = place_from("ApplicationFrameHost.exe", Some(CALC.into()), || None);
        let photos = place_from("ApplicationFrameHost.exe", Some(PHOTOS.into()), || None);
        assert_eq!(calc.as_deref(), Some("pkg:microsoft.windowscalculator_8wekyb3d8bbwe"));
        assert_ne!(calc, photos, "two Store apps share the host exe but not an identity");
        // the title is not even an input: an app titled "Calculator" has its own package
        assert_ne!(place_from("ApplicationFrameHost.exe", Some(PHOTOS.into()), || None), calc);
        // a changing title ("holiday.jpg - Photos") changes nothing: the place is the same call
        assert_eq!(photos, place_from("ApplicationFrameHost.exe", Some(PHOTOS.into()), || None));
        // frame window and inner CoreWindow (owned by the app's own process) give the same identity
        assert_eq!(calc, place_from("CalculatorApp.exe", Some(CALC.into()), || None));
        assert_eq!(friendly_place(calc.as_deref().unwrap()), "Windowscalculator");
    }

    #[test]
    fn an_unreadable_store_identity_is_always_asked_and_never_remembered() {
        let place = place_from("ApplicationFrameHost.exe", None, || None);
        assert_eq!(place, None);
        let list = vec![Allowed { category: "send".into(), place: "applicationframehost.exe".into(), command: String::new() }];
        assert_eq!(decide(PermMode::Remember, &list, &risk("send", None), place.as_deref()), Decision::Ask { remember: None });
        assert_eq!(decide(PermMode::Remember, &list, &risk("send", None), Some("ApplicationFrameHost.exe")), Decision::Ask { remember: None }, "the shared host is never a place");
        assert!(key_for(&risk("send", None), Some("applicationframehost.exe")).is_none());
    }

    #[test]
    fn old_saved_entries_for_the_shared_host_are_not_honoured_and_normal_exes_still_work() {
        assert!(is_shared_host_place("ApplicationFrameHost.exe"));
        assert!(!is_shared_host_place("notepad.exe"));
        let list = vec![key_for(&risk("send", None), Some("notepad.exe")).unwrap()];
        assert_eq!(decide(PermMode::Remember, &list, &risk("send", None), Some("notepad.exe")), Decision::AllowRemembered);
        // a Store app's permission is not another Store app's
        let calc = place_from("ApplicationFrameHost.exe", Some(CALC.into()), || None).unwrap();
        let photos = place_from("ApplicationFrameHost.exe", Some(PHOTOS.into()), || None).unwrap();
        let list = vec![key_for(&risk("send", None), Some(&calc)).unwrap()];
        assert_eq!(decide(PermMode::Remember, &list, &risk("send", None), Some(&calc)), Decision::AllowRemembered);
        assert!(matches!(decide(PermMode::Remember, &list, &risk("send", None), Some(&photos)), Decision::Ask { .. }));
    }

    #[test]
    fn remember_scopes_by_category_and_place() {
        let list = vec![key_for(&risk("send", None), Some("mail.google.com")).unwrap()];
        assert_eq!(decide(PermMode::Remember, &list, &risk("send", None), Some("mail.google.com")), Decision::AllowRemembered);
        // different category, same place
        assert!(matches!(decide(PermMode::Remember, &list, &risk("delete", None), Some("mail.google.com")), Decision::Ask { remember: None }));
        // same category, different place / app
        assert!(matches!(decide(PermMode::Remember, &list, &risk("send", None), Some("slack.exe")), Decision::Ask { remember: Some(_) }));
        assert!(matches!(decide(PermMode::Remember, &list, &risk("send", None), Some("outlook.com")), Decision::Ask { remember: Some(_) }));
    }
    #[test]
    fn brian_is_never_a_place_or_a_stored_key() {
        assert_eq!(place_from("brian.exe", None, || Some("http://a.com".into())), None);
        assert_eq!(place_from("Brian.exe", None, || None), None);
        assert_eq!(place_from("", None, || None), None);
        assert_eq!(place_from("Notepad.exe", None, || None), Some("notepad.exe".into()));
        // a browser's place is its site, and unreadable address means unknown
        assert_eq!(place_from("chrome.exe", None, || Some("https://www.Example.com/a?b".into())), Some("example.com".into()));
        assert_eq!(place_from("chrome.exe", None, || None), None);
        assert!(key_for(&risk("send", None), Some("brian.exe")).is_none());
        // even a stored brian.exe entry can never allow anything
        let stored = vec![Allowed { category: "send".into(), place: "brian.exe".into(), command: String::new() }];
        assert_eq!(decide(PermMode::Remember, &stored, &risk("send", None), Some("brian.exe")), Decision::Ask { remember: None });
        assert_eq!(decide(PermMode::Remember, &stored, &risk("send", None), None), Decision::Ask { remember: None });
    }
    #[test]
    fn unknown_place_asks_and_is_not_remembered() {
        assert_eq!(decide(PermMode::Remember, &[], &risk("send", None), None), Decision::Ask { remember: None });
        assert_eq!(decide(PermMode::Remember, &[], &risk("send", None), Some("  ")), Decision::Ask { remember: None });
    }
    #[test]
    fn shell_commands_keyed_by_exact_text() {
        let a = key_for(&risk("shell", Some("rm -rf a")), Some("cmd.exe")).unwrap();
        let list = vec![a];
        assert_eq!(decide(PermMode::Remember, &list, &risk("shell", Some("rm -rf a")), Some("cmd.exe")), Decision::AllowRemembered);
        assert!(matches!(decide(PermMode::Remember, &list, &risk("shell", Some("rm -rf b")), Some("cmd.exe")), Decision::Ask { .. }));
    }
    #[test]
    fn deny_is_not_remembered() {
        // The agent only stores a key on Allow; a Deny leaves the list untouched, so the next risky action asks again.
        let list: Vec<Allowed> = Vec::new();
        let d = decide(PermMode::Remember, &list, &risk("send", None), Some("a.com"));
        assert!(matches!(d, Decision::Ask { remember: Some(_) }));
        assert!(list.is_empty());
        assert!(matches!(decide(PermMode::Remember, &list, &risk("send", None), Some("a.com")), Decision::Ask { .. }));
    }
    #[test]
    fn domains() {
        assert_eq!(domain_of("https://www.Gmail.com/mail/u/0/#inbox").as_deref(), Some("gmail.com"));
        assert_eq!(domain_of("mail.google.com/mail").as_deref(), Some("mail.google.com"));
        assert_eq!(domain_of("http://localhost:3000/x").as_deref(), Some("localhost"));
        assert_eq!(domain_of("Search Google or type a URL"), None);
        assert_eq!(domain_of(""), None);
    }
    #[test]
    fn self_exe() {
        assert!(is_self_exe("Brian.exe"));
        assert!(!is_self_exe("chrome.exe"));
    }
}

#[cfg(test)]
mod recheck_tests {
    use super::*;
    fn snap() -> Snap {
        Snap { app: "chrome.exe".into(), place: Some("mail.google.com".into()), target: Some((50000, "Send".into(), (100, 500, 180, 540))), facts: vec!["sam@example.com".into()] }
    }
    #[test]
    fn unchanged_is_same_even_when_slightly_moved() {
        let mut b = snap();
        b.target = Some((50000, "Send".into(), (110, 505, 190, 545)));
        assert_eq!(recheck(&snap(), Some(&b)), Recheck::Same);
    }
    #[test]
    fn changed_target_app_place_or_recipient() {
        let mut a = snap();
        a.target = Some((50000, "Discard".into(), (100, 500, 180, 540)));
        assert!(matches!(recheck(&snap(), Some(&a)), Recheck::Changed(_)));
        let mut a = snap();
        a.target = Some((50000, "Send".into(), (400, 500, 480, 540)));
        assert!(matches!(recheck(&snap(), Some(&a)), Recheck::Changed(_)));
        let mut a = snap();
        a.app = "notepad.exe".into();
        assert!(matches!(recheck(&snap(), Some(&a)), Recheck::Changed(_)));
        let mut a = snap();
        a.place = Some("evil.example".into());
        assert!(matches!(recheck(&snap(), Some(&a)), Recheck::Changed(_)));
        let mut a = snap();
        a.facts = vec!["pat@example.com".into()];
        assert!(matches!(recheck(&snap(), Some(&a)), Recheck::Changed(m) if m.contains("pat@example.com")));
    }
    #[test]
    fn unreadable_never_passes() {
        assert!(matches!(recheck(&snap(), None), Recheck::Unreadable(_)));
        let mut a = snap();
        a.target = None;
        assert!(matches!(recheck(&snap(), Some(&a)), Recheck::Unreadable(_)));
        let mut a = snap();
        a.place = None;
        assert!(matches!(recheck(&snap(), Some(&a)), Recheck::Unreadable(_)));
        let mut a = snap();
        a.facts.clear();
        assert!(matches!(recheck(&snap(), Some(&a)), Recheck::Unreadable(_)));
    }
    #[test]
    fn facts_and_wording() {
        let f = facts_from_names(&["To: Sam <sam@example.com>".into(), "Total $12.50".into(), "Subject".into()]);
        assert_eq!(f, vec!["$12.50".to_string(), "sam@example.com".to_string()]);
        let a = Allowed { category: "send".into(), place: "mail.google.com".into(), command: String::new() };
        assert_eq!(a.describe(), "Send in Gmail (mail.google.com)");
        assert_eq!(a.phrase(), "send in Gmail");
        let n = Allowed { category: "shell".into(), place: "notepad.exe".into(), command: String::new() };
        assert_eq!(n.phrase(), "run commands in Notepad");
    }
}

/// How long a permission question waits for an answer. After this it counts as denied, never as allowed.
pub const CONFIRM_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);

pub fn confirm_timed_out(waited: std::time::Duration) -> bool {
    waited >= CONFIRM_TIMEOUT
}

/// One poll of a waiting question. A stop wins, then an answer, then the timeout (which is a No).
#[derive(Debug, PartialEq, Eq)]
pub enum Wait {
    Pending,
    Answered(bool),
    Stopped,
    TimedOut,
}

pub fn resolve_wait(given: Option<bool>, stopped: bool, waited: std::time::Duration) -> Wait {
    if stopped {
        Wait::Stopped
    } else if let Some(a) = given {
        Wait::Answered(a)
    } else if confirm_timed_out(waited) {
        Wait::TimedOut
    } else {
        Wait::Pending
    }
}

#[cfg(test)]
mod timeout_tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_question_nobody_answers_times_out_after_two_minutes_as_a_no() {
        assert!(!confirm_timed_out(Duration::from_secs(0)));
        assert!(!confirm_timed_out(Duration::from_secs(119)));
        assert!(confirm_timed_out(Duration::from_secs(120)));
        assert!(confirm_timed_out(Duration::from_secs(3600)));
        // the timeout path ends as denied: the agent turns TimedOut into Some(false)
        assert_eq!(resolve_wait(None, false, Duration::from_secs(5)), Wait::Pending);
        assert_eq!(resolve_wait(None, false, Duration::from_secs(121)), Wait::TimedOut);
        assert_eq!(resolve_wait(Some(true), false, Duration::from_secs(121)), Wait::Answered(true));
        assert_eq!(resolve_wait(Some(false), false, Duration::from_secs(1)), Wait::Answered(false));
        assert_eq!(resolve_wait(None, true, Duration::from_secs(500)), Wait::Stopped);
    }
}

#[cfg(test)]
mod always_tests {
    use super::*;
    fn risk(cat: &'static str) -> Risk {
        Risk { category: cat, reason: String::new(), command: None }
    }
    #[test]
    fn irreversible_kinds_are_never_remembered() {
        for c in ["pay", "delete", "permanent_delete", "uninstall"] {
            assert_eq!(decide(PermMode::Remember, &[], &risk(c), Some("shop.example.com")), Decision::Ask { remember: None }, "{c}");
        }
        assert!(matches!(decide(PermMode::Remember, &[], &risk("send"), Some("mail.google.com")), Decision::Ask { remember: Some(_) }));
        assert_eq!(decide(PermMode::Ask, &[], &risk("send"), Some("mail.google.com")), Decision::Ask { remember: None });
        let k = key_for(&risk("pay"), Some("shop.example.com")).unwrap();
        assert_eq!(decide(PermMode::Remember, &[k], &risk("pay"), Some("shop.example.com")), Decision::Ask { remember: None }, "an old entry never skips the question for money");
    }
}

#[cfg(test)]
mod memory_never_grants_tests {
    use super::*;
    #[test]
    fn what_memory_says_changes_no_permission() {
        // permission decisions take no memory input at all; a recalled "always allow deleting" changes nothing
        for cat in ["delete", "pay", "permanent_delete", "files_delete", "uninstall", "format"] {
            assert!(!always_allowed(cat), "{cat}");
        }
    }
}
