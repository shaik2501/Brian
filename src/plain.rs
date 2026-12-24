//! Plain words for permission questions, the spoken question and the activity list. No coordinates, counts,
//! "looks risky" or exe names in brackets; the raw form goes to the Details log only.
use crate::safety::Risk;
use crate::tools::Action;

/// Marks an activity description that is already plain (the list shows it unchanged).
pub const PLAIN_MARK: char = '\u{2}';

pub fn browser_name(exe: &str) -> Option<&'static str> {
    match exe.to_lowercase().as_str() {
        "chrome.exe" => Some("Chrome"),
        "msedge.exe" => Some("Edge"),
        "firefox.exe" => Some("Firefox"),
        "brave.exe" => Some("Brave"),
        "opera.exe" => Some("Opera"),
        "vivaldi.exe" => Some("Vivaldi"),
        _ => None,
    }
}

/// A stored app for people: "chrome.exe" is "Chrome". Old history entries are named the same way when shown.
pub fn app_name(exe: &str) -> String {
    let e = exe.trim();
    if let Some(b) = browser_name(e) {
        return b.to_string();
    }
    let low = e.to_lowercase();
    if low.ends_with(".exe") || low.starts_with("pkg:") {
        crate::perms::friendly_place(e)
    } else {
        e.to_string()
    }
}

/// "Brian practice page - Google Chrome" -> "Brian practice page".
fn page_name(title: &str) -> String {
    let t = title.trim();
    for suffix in [" - Google Chrome", " - Microsoft Edge", " - Mozilla Firefox", " - Brave", " - Opera", " - Vivaldi"] {
        if let Some(p) = t.strip_suffix(suffix) {
            return p.trim().to_string();
        }
    }
    t.to_string()
}

/// Where the action lands, in words: "Brian practice page (Chrome)", "Notepad", or "an app I can't identify".
pub fn place_label(exe: &str, title: &str, place: Option<&str>) -> String {
    if exe.trim().is_empty() || place.is_none() && browser_name(exe).is_none() {
        return "a window I can't identify".into();
    }
    if let Some(b) = browser_name(exe) {
        let page = page_name(title);
        let name = if !page.is_empty() {
            page
        } else if let Some(p) = place {
            crate::perms::friendly_place(p)
        } else {
            return format!("a {b} tab I can't identify");
        };
        return format!("{name} ({b})");
    }
    crate::perms::friendly_place(exe)
}

/// A button name as a person would say it: no trailing "button"/"link", no repeated phrase, no stray quotes.
pub fn clean_target(t: &str) -> String {
    let mut s = t.trim().trim_matches(|c| c == '"' || c == '\'' || c == '[' || c == ']').trim().to_string();
    loop {
        let low = s.to_lowercase();
        let mut cut = None;
        for w in [" button", " link", " menu item", " icon", " tab"] {
            if low.ends_with(w) && s.len() > w.len() {
                cut = Some(w.len());
                break;
            }
        }
        match cut {
            Some(n) => s.truncate(s.len() - n),
            None => break,
        }
        s = s.trim().trim_matches(|c| c == '"' || c == '\'').trim().to_string();
    }
    // "Send message Send message" -> "Send message"
    let words: Vec<&str> = s.split_whitespace().collect();
    if words.len() >= 2 && words.len() % 2 == 0 {
        let h = words.len() / 2;
        if words[..h].iter().zip(&words[h..]).all(|(a, b)| a.eq_ignore_ascii_case(b)) {
            return words[..h].join(" ");
        }
    }
    words.join(" ")
}

/// "To: a@b.com" / "Amount: $5" from the facts read off the screen, empty when there are none.
pub fn facts_line(facts: &[String]) -> String {
    let to: Vec<&str> = facts.iter().filter(|f| f.contains('@')).map(|s| s.as_str()).take(3).collect();
    let amt: Vec<&str> = facts.iter().filter(|f| !f.contains('@')).map(|s| s.as_str()).take(3).collect();
    let mut parts = Vec::new();
    if !to.is_empty() {
        parts.push(format!("To: {}", to.join(", ")));
    }
    if !amt.is_empty() {
        parts.push(format!("Amount: {}", amt.join(", ")));
    }
    parts.join("\n")
}

/// The question as shown on the card: one plain sentence, then the recipient/amount line when one is visible.
pub fn ask_text(action: &Action, risk: &Risk, exe: &str, title: &str, place: Option<&str>, facts: &[String]) -> String {
    let at = place_label(exe, title, place);
    let q = match action {
        Action::Click { button, count, target, .. } => {
            let name = clean_target(target);
            let how = if button == "right" {
                "Right-click"
            } else if *count >= 2 {
                "Double-click"
            } else {
                "Press"
            };
            if name.is_empty() {
                if how == "Press" { format!("Press a button I can't read the name of on {at}?") } else { format!("{how} something I can't read the name of on {at}?") }
            } else {
                format!("{how} \"{name}\" on {at}?")
            }
        }
        Action::TypeText { text, .. } => format!("Type this command in {at}?\n{}", text.trim()),
        Action::PressKeys { keys } if risk.category == "permanent_delete" => format!("Permanently delete the selected items in {at} ({})?", keys.trim()),
        Action::PressKeys { keys } => format!("Press {} in {at}?", keys.trim()),
        _ => format!("Do something I can't describe in {at}?"),
    };
    let f = facts_line(facts);
    if f.is_empty() || matches!(action, Action::TypeText { .. }) { q } else { format!("{q}\n{f}") }
}

/// The question for Enter or a typed line break that would send what is in the focused field.
/// `Send "text" to Name in Chrome?`. The recipient is only named when it could be read; otherwise the card says
/// so plainly. The field's name is not shown here (it goes to the Details log).
pub fn ask_text_enter(action: &Action, exe: &str, title: &str, place: Option<&str>, field_text: &str, recipient: Option<&str>) -> String {
    let at = match browser_name(exe) {
        Some(b) => b.to_string(),
        None => place_label(exe, title, place),
    };
    let who = match recipient.map(str::trim).filter(|r| !r.is_empty()) {
        Some(r) => format!(" to {}", clean_target(r)),
        None => String::new(),
    };
    let unread = if recipient.map_or(true, |r| r.trim().is_empty()) { "\nI can't read who this chat is with." } else { "" };
    let cut = |s: &str| -> String { s.trim().chars().take(300).collect() };
    match action {
        Action::TypeText { text: typed, .. } => format!("Type \"{}\" with a line break, which may send it{who} in {at}?{unread}", cut(typed)),
        _ if field_text.trim().is_empty() => format!("Send what is in the message field{who} in {at}?{unread}"),
        _ => format!("Send \"{}\"{who} in {at}?{unread}", cut(field_text)),
    }
}

/// The open chat's name, only when it can be read: in a desktop app the one window-title part that is neither the app nor the
/// browser, or else the one heading on the page that is not part of the title. Never a guess.
pub fn recipient_from(title: &str, app_exe: &str, headings: &[String]) -> Option<String> {
    let app = app_exe.to_lowercase().trim_end_matches(".exe").to_string();
    let norm = title.replace(" \u{2013} ", " - ").replace(" \u{2014} ", " - ").replace(" | ", " - ");
    let segs: Vec<String> = norm.split(" - ").map(|s| { let t = s.trim(); let t = if t.starts_with('(') { t.split_once(')').map_or(t, |x| x.1.trim()) } else { t }; t.to_string() }).filter(|s| !s.is_empty()).collect();
    let generic = |s: &str| {
        let l = s.to_lowercase();
        let w: Vec<&str> = l.split(|c: char| !c.is_alphanumeric()).filter(|x| !x.is_empty() && !x.chars().all(|c| c.is_ascii_digit())).collect();
        w.is_empty() || browser_name(app_exe).map_or(false, |b| l.contains(&b.to_lowercase())) || l.contains("google chrome") || l.contains("microsoft edge") || (!app.is_empty() && w.iter().all(|x| *x == app || *x == "web" || *x == "desktop"))
    };
    let rest: Vec<&String> = segs.iter().filter(|s| !generic(s)).collect();
    let ok = |s: &str| s.chars().count() >= 2 && s.chars().count() <= 40;
    if browser_name(app_exe).is_none() && segs.len() > 1 && rest.len() == 1 && ok(rest[0]) {
        return Some(rest[0].clone());
    }
    let in_title = |h: &str| segs.iter().any(|s| s.eq_ignore_ascii_case(h.trim()) || s.to_lowercase().contains(&h.trim().to_lowercase()));
    let hs: Vec<&String> = headings.iter().filter(|h| ok(h.trim()) && !in_title(h)).collect();
    let mut uniq: Vec<&String> = Vec::new();
    for h in hs {
        if !uniq.iter().any(|u| u.trim().eq_ignore_ascii_case(h.trim())) {
            uniq.push(h);
        }
    }
    if uniq.len() == 1 {
        return Some(uniq[0].trim().to_string());
    }
    None
}

/// The activity-list line for a denied or refused action, already plain.
pub fn activity_line(question: &str, suffix: &str) -> String {
    let first = question.lines().next().unwrap_or("").trim_end_matches('?');
    format!("{PLAIN_MARK}{suffix}: {first}")
}

/// What Brian says and logs when the user (click, voice, X) or the clock said no: the whole task ends.
pub fn denied_summary(category: &str, timed_out: bool) -> String {
    let what = match category {
        "send" => "send it",
        "delete" | "permanent_delete" => "delete it",
        "pay" => "pay",
        "signin" => "sign in",
        "signout" => "sign out",
        "uninstall" => "uninstall it",
        "shell" => "run it",
        "close" => "close it",
        _ => "do that",
    };
    if timed_out { format!("I didn't hear back, so I didn't {what}.") } else { format!("Okay, I didn't {what}.") }
}

/// True for the summaries `denied_summary` makes.
pub fn is_denied_summary(s: &str) -> bool {
    s.starts_with("Okay, I didn't ") || s.starts_with("I didn't hear back")
}

#[cfg(test)]
mod tests {
    use super::*;
    fn risk(c: &'static str) -> Risk {
        Risk { category: c, reason: "x".into(), command: None }
    }
    fn click(t: &str) -> Action {
        Action::Click { x: 84, y: 346, button: "left".into(), count: 1, target: t.into() }
    }
    fn no_raw(s: &str) {
        for bad in ["x1", "(84", "looks risky", ".exe", "[", "left click", "click_element"] {
            assert!(!s.contains(bad), "{bad} in {s}");
        }
    }
    #[test]
    fn the_send_example() {
        let t = ask_text(&click("Send message button"), &risk("send"), "chrome.exe", "Brian practice page - Google Chrome", Some("localhost"), &["test@example.com".into()]);
        assert_eq!(t, "Press \"Send message\" on Brian practice page (Chrome)?\nTo: test@example.com");
        no_raw(&t);
    }
    #[test]
    fn every_category_reads_plainly() {
        let cases = [("delete", "Delete forever button"), ("send", "Send"), ("pay", "Buy now"), ("signin", "Sign in"), ("signout", "Sign out"), ("uninstall", "Uninstall link"), ("other", "Format")];
        for (c, name) in cases {
            let t = ask_text(&click(name), &risk(c), "notepad.exe", "x", Some("notepad.exe"), &[]);
            assert!(t.starts_with("Press \"") && t.ends_with("on Notepad?"), "{t}");
            no_raw(&t);
            assert!(!t.contains("button\"") && !t.contains("link\""), "{t}");
        }
        let shell = ask_text(&Action::TypeText { text: "rm -rf /tmp/x".into(), replace: false }, &risk("shell"), "windowsterminal.exe", "", Some("windowsterminal.exe"), &[]);
        assert_eq!(shell, "Type this command in Windowsterminal?\nrm -rf /tmp/x");
        let pd = ask_text(&Action::PressKeys { keys: "shift+delete".into() }, &risk("permanent_delete"), "explorer.exe", "", Some("explorer.exe"), &[]);
        assert_eq!(pd, "Permanently delete the selected items in Explorer (shift+delete)?");
    }
    #[test]
    fn unnamed_and_unknown() {
        let t = ask_text(&click(""), &risk("send"), "chrome.exe", "Page - Google Chrome", Some("a.com"), &[]);
        assert_eq!(t, "Press a button I can't read the name of on Page (Chrome)?");
        let u = ask_text(&click("Send"), &risk("send"), "", "", None, &[]);
        assert_eq!(u, "Press \"Send\" on a window I can't identify?");
        let r = ask_text(&Action::Click { x: 1, y: 1, button: "right".into(), count: 1, target: "Delete".into() }, &risk("delete"), "notepad.exe", "", Some("notepad.exe"), &[]);
        assert!(r.starts_with("Right-click \"Delete\""));
    }
    #[test]
    fn amounts_and_doubled_names() {
        assert_eq!(clean_target("Send message Send message button"), "Send message");
        assert_eq!(clean_target("\"Pay\" button"), "Pay");
        let t = ask_text(&click("Pay"), &risk("pay"), "chrome.exe", "Shop - Google Chrome", Some("shop.com"), &["$25.00".into(), "a@b.com".into()]);
        assert!(t.ends_with("To: a@b.com\nAmount: $25.00"), "{t}");
    }
    #[test]
    fn denied_wording() {
        assert_eq!(denied_summary("send", false), "Okay, I didn't send it.");
        assert_eq!(denied_summary("pay", false), "Okay, I didn't pay.");
        assert_eq!(denied_summary("send", true), "I didn't hear back, so I didn't send it.");
        for c in ["delete", "send", "pay", "signin", "signout", "uninstall", "shell", "permanent_delete", "other"] {
            assert!(is_denied_summary(&denied_summary(c, false)) && is_denied_summary(&denied_summary(c, true)));
        }
        assert_eq!(activity_line("Press \"Send\" on A (Chrome)?\nTo: x@y.com", "Denied"), "\u{2}Denied: Press \"Send\" on A (Chrome)");
    }
}

#[cfg(test)]
mod enter_card_tests {
    use super::*;
    fn enter() -> Action {
        Action::PressKeys { keys: "enter".into() }
    }
    #[test]
    fn the_card_names_the_message_and_the_chat_and_not_the_field() {
        let q = ask_text_enter(&enter(), "chrome.exe", "PRACTICE - Chat practice - Google Chrome", Some("example.test"), "I will be ten minutes late.", Some("Tomas Verrin"));
        assert_eq!(q, "Send \"I will be ten minutes late.\" to Tomas Verrin in Chrome?");
        assert!(!q.contains("field") && !q.contains("Enter sends"));
    }
    #[test]
    fn an_unreadable_recipient_is_said_plainly_never_guessed() {
        let q = ask_text_enter(&enter(), "chrome.exe", "Chat - Google Chrome", None, "hello", None);
        assert!(q.starts_with("Send \"hello\" in Chrome?") && q.contains("I can't read who this chat is with."), "{q}");
        assert!(!q.contains(" to "));
    }
    #[test]
    fn the_recipient_is_read_only_when_it_is_unambiguous() {
        // a title with one part that is neither the app nor the browser
        assert_eq!(recipient_from("Tomas Verrin - WhatsApp", "WhatsApp.exe", &[]).as_deref(), Some("Tomas Verrin"));
        assert_eq!(recipient_from("(2) Tomas Verrin - Google Chrome", "chrome.exe", &[]), None, "in a browser the title is the page, not the chat");
        // two unknown parts: not the title; one heading that is not in the title
        assert_eq!(recipient_from("PRACTICE - Chat practice - Google Chrome", "chrome.exe", &["Chat practice".into(), "Tomas Verrin".into()]).as_deref(), Some("Tomas Verrin"));
        // two possible headings: no guess
        assert_eq!(recipient_from("Chat practice - Google Chrome", "chrome.exe", &["Tomas Verrin".into(), "Mia Chen".into()]), None);
        assert_eq!(recipient_from("WhatsApp", "WhatsApp.exe", &[]), None);
    }
}
