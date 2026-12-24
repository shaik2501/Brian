use crate::tools::Action;

/// (word, category id)
const CLICK_WORDS: &[(&str, &str)] = &[
    ("delete", "delete"), ("remove", "delete"),
    ("send", "send"), ("submit", "send"), ("confirm", "send"),
    ("pay", "pay"), ("buy", "pay"), ("purchase", "pay"), ("order", "pay"), ("transfer", "pay"),
    ("uninstall", "uninstall"), ("format", "uninstall"),
    ("sign out", "signout"), ("log out", "signout"), ("logout", "signout"), ("signout", "signout"),
    ("account", "signin"), ("sign in", "signin"), ("log in", "signin"), ("login", "signin"), ("switch account", "signin"),
];
const CMD_PATTERNS: &[&str] = &[
    "rm ", "rm -", "del ", "rmdir", "rd /s", "format ", "remove-item", "shutdown", "reg delete",
    "diskpart", "mkfs", "restart-computer", "stop-computer", "clear-disk", "taskkill",
];

/// A risky action: category id (for "ask once" scoping), a human label, the reason, and for shell commands the exact text.
#[derive(Clone, Debug, PartialEq)]
pub struct Risk {
    pub category: &'static str,
    pub reason: String,
    pub command: Option<String>,
}

pub fn category_label(id: &str) -> &'static str {
    match id {
        "delete" => "delete",
        "send" => "send/submit",
        "pay" => "pay/buy",
        "signin" => "sign in/account",
        "signout" => "sign out",
        "uninstall" => "uninstall/format",
        "shell" => "shell command",
        "permanent_delete" => "permanent delete",
        "close" => "close a window or tab",
        _ => "risky action",
    }
}

fn has_word(hay: &str, w: &str) -> bool {
    let mut start = 0;
    while let Some(i) = hay[start..].find(w) {
        let a = start + i;
        let b = a + w.len();
        let before = hay[..a].chars().next_back().map_or(true, |c| !c.is_alphanumeric());
        let after = hay[b..].chars().next().map_or(true, |c| !c.is_alphanumeric());
        if before && after {
            return true;
        }
        start = b;
    }
    false
}

/// Phrases about passwords, security, recovery and payment details: changing these always asks.
const SENSITIVE_PHRASES: &[(&str, &str)] = &[
    ("change password", "signin"), ("reset password", "signin"), ("new password", "signin"), ("security settings", "signin"), ("two-step", "signin"), ("two factor", "signin"), ("2-step", "signin"),
    ("recovery email", "signin"), ("recovery phone", "signin"), ("recovery code", "signin"), ("recovery option", "signin"),
    ("payment method", "pay"), ("payment details", "pay"), ("billing", "pay"), ("card number", "pay"),
];

/// Words that only mean the risky thing in some wordings: "Sort order", "Order by", "Format text" are harmless.
fn harmless_here(word: &str, t: &str) -> bool {
    match word {
        // whole words only: "Begin order" and "Join order" are not "in order"; an ordering action always asks
        "order" => {
            let acts = ["place order", "confirm order", "submit order", "complete order", "finish order", "order now", "pay and order", "review order"];
            !acts.iter().any(|a| has_word(t, a)) && ["sort order", "order by", "in order", "order of", "sorted order", "order history", "my orders"].iter().any(|p| has_word(t, p))
        }
        "format" => !["drive", "disk", "usb", "partition", "volume", "sd card", "memory card", "c:", "d:", "e:"].iter().any(|k| t.contains(k)),
        _ => false,
    }
}

/// "profile" asks only where it means choosing or switching an account or browser profile, signing in as someone,
/// or removing one. "Save profile" and "View profile" on an ordinary form do not ask because of that word.
fn profile_risk(t: &str) -> bool {
    (has_word(t, "profile") || has_word(t, "profiles")) && ["switch", "choose", "select", "change", "add", "another", "other", "guest", "sign in", "log in", "who's", "who is", "manage", "browser", "person", "delete", "remove", "sign out"].iter().any(|k| t.contains(k))
}

/// Risk of a piece of text that names a click target (also used to keep risky wording out of instant commands).
pub fn risky_text(target: &str) -> Option<Risk> {
    let t = target.to_lowercase();
    if let Some((p, c)) = SENSITIVE_PHRASES.iter().find(|(p, _)| t.contains(p)) {
        return Some(Risk { category: c, reason: format!("click on \"{target}\" changes sensitive details ({p})"), command: None });
    }
    if profile_risk(&t) {
        return Some(Risk { category: "signin", reason: format!("click on \"{target}\" looks risky (profile)"), command: None });
    }
    CLICK_WORDS.iter().find(|(w, _)| has_word(&t, w) && !harmless_here(w, &t)).map(|(w, c)| Risk {
        category: c,
        reason: format!("click on \"{target}\" looks risky ({w})"),
        command: None,
    })
}

/// UIA control type id -> the kind names used in the element list.
pub fn kind_of_ct(ct: i32) -> Option<&'static str> {
    Some(match ct {
        50000 => "Button",
        50005 => "Link",
        50004 => "Edit",
        50003 => "ComboBox",
        50002 => "CheckBox",
        50013 => "Radio",
        50011 => "MenuItem",
        50019 => "Tab",
        50007 => "ListItem",
        50024 => "TreeItem",
        _ => return None,
    })
}

/// Ticking a box, picking a list item, opening a dropdown, focusing a field and switching tabs only change a
/// choice; they do not send, pay or delete by themselves, whatever the label says.
fn is_choice_control(kind: &str) -> bool {
    matches!(kind, "CheckBox" | "Radio" | "ListItem" | "ComboBox" | "Edit" | "Tab")
}

/// Web menus often expose actions as list items. A list item that is, or begins with, one of these verbs asks;
/// an option such as "Pay monthly" in a dropdown does not.
fn list_item_is_action(label: &str) -> Option<Risk> {
    let t = label.trim().to_lowercase();
    const VERBS: &[&str] = &["delete", "remove", "log out", "logout", "sign out", "send", "submit", "uninstall", "confirm", "transfer", "purchase", "buy now", "pay now", "empty trash", "empty bin"];
    let first = VERBS.iter().find(|v| t == **v || (t.starts_with(**v) && t[v.len()..].chars().next().map_or(true, |c| !c.is_alphanumeric())))?;
    let mut r = risky_text(label)?;
    r.reason = format!("the list item \"{label}\" is an action ({first})");
    Some(r)
}

/// A choice control whose own effect is the risky one, or a consent box.
fn choice_with_own_effect(label: &str) -> Option<Risk> {
    let t = label.to_lowercase();
    const OWN: &[(&str, &str)] = &[
        ("delete my account", "delete"), ("delete account", "delete"), ("delete all", "delete"), ("delete my data", "delete"),
        ("automatic payment", "pay"), ("automatic payments", "pay"), ("auto-pay", "pay"), ("autopay", "pay"), ("auto pay", "pay"), ("auto-renew", "pay"), ("auto renew", "pay"),
        ("automatic renewal", "pay"), ("enable payments", "pay"), ("save my card", "pay"), ("save card", "pay"),
    ];
    if let Some((w, c)) = OWN.iter().find(|(w, _)| t.contains(w)) {
        return Some(Risk { category: c, reason: format!("the control \"{label}\" has a risky effect itself ({w})"), command: None });
    }
    const CONSENT: &[&str] = &["i agree", "agree to", "terms", "conditions", "consent", "i accept", "accept the", "privacy policy", "i understand", "i authorize", "i authorise"];
    if CONSENT.iter().any(|w| t.contains(w)) {
        return Some(Risk { category: "send", reason: format!("\"{label}\" is a consent or terms box"), command: None });
    }
    None
}

/// Some(risk) if the action should be confirmed by the user.
pub fn risky(a: &Action) -> Option<Risk> {
    risky_for(a, None)
}

/// Like `risky`, with the type of the control the action lands on (None = unknown, which keeps today's rules).
pub fn risky_for(a: &Action, kind: Option<&str>) -> Option<Risk> {
    match a {
        Action::Click { target, .. } => match kind {
            Some("ListItem") => list_item_is_action(target).or_else(|| choice_with_own_effect(target)),
            Some(k) if is_choice_control(k) => choice_with_own_effect(target),
            _ => risky_text(target),
        },
        Action::TypeText { text, .. } => {
            let t = text.to_lowercase();
            let t = t.trim_start();
            CMD_PATTERNS
                .iter()
                .find(|p| t.starts_with(*p) || t.contains(&format!("; {p}")) || t.contains(&format!("&& {p}")) || t.contains(&format!("| {p}")))
                .map(|_| Risk {
                    category: "shell",
                    reason: format!("typing what looks like a shell command: {}", text.chars().take(80).collect::<String>()),
                    command: Some(text.trim().to_lowercase()),
                })
        }
        Action::PressKeys { keys } => {
            let k = keys.to_lowercase().replace(' ', "");
            let parts: Vec<&str> = k.split('+').collect();
            if parts.contains(&"shift") && (parts.contains(&"delete") || parts.contains(&"del")) {
                Some(Risk { category: "permanent_delete", reason: "shift+delete permanently deletes files".into(), command: None })
            } else if crate::clickguard::close_key(keys) {
                Some(Risk { category: "close", reason: format!("{} closes a window or tab", keys.trim()), command: None })
            } else {
                None
            }
        }
        _ => None,
    }
}

// ---------------------------------------------------------------- Enter and newlines, and what is really under the point

/// What the keyboard focus is on, for judging Enter, Ctrl+Enter and typed newlines.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FieldCtx {
    /// exe of the window that gets the keys
    pub app: String,
    pub title: String,
    pub field_name: String,
    /// "Edit", "Document", "ComboBox", ... or "" when unknown
    pub field_kind: String,
    /// false when the focused element could not be read
    pub readable: bool,
    /// a Send / Post / Reply / Comment / Publish button is listed in the same window
    pub send_button: bool,
    /// the window has a button that would pay, delete or submit (the form's likely default button)
    pub risky_default: Option<Risk>,
    /// the page address or place of the working window, when readable
    pub site: String,
}

/// Desktop messaging, mail and AI-assistant apps, by exe name (exact stem).
const MESSENGER_EXES: &[&str] = &["whatsapp", "telegram", "slack", "teams", "ms-teams", "discord", "signal", "skype", "viber", "wechat", "line", "thunderbird", "outlook", "olk", "hxoutlook", "chatgpt", "claude", "antigravity", "messenger", "zoom"];
/// Messaging, mail, social and AI-chat sites, by host.
const MESSENGER_HOSTS: &[&str] = &[
    "web.whatsapp.com", "whatsapp.com", "mail.google.com", "gmail.com", "outlook.live.com", "outlook.office.com", "outlook.office365.com", "app.slack.com", "slack.com", "discord.com", "web.telegram.org", "telegram.org", "teams.microsoft.com", "teams.live.com", "messenger.com", "instagram.com", "facebook.com", "linkedin.com", "x.com", "twitter.com", "reddit.com", "mail.yahoo.com", "proton.me", "mail.proton.me", "chatgpt.com", "chat.openai.com", "claude.ai", "gemini.google.com", "copilot.microsoft.com", "perplexity.ai", "signal.org",
];
/// The name a messenger page uses for itself in a window title ("... - Gmail", "WhatsApp").
const MESSENGER_NAMES: &[&str] = &["whatsapp", "telegram", "slack", "teams", "microsoft teams", "discord", "messenger", "instagram", "gmail", "outlook", "facebook", "linkedin", "twitter", "reddit", "chatgpt", "claude", "gemini", "copilot", "perplexity", "signal", "yahoo mail", "proton mail", "messages"];
/// Desktop editors where Enter is a new line.
const EDITORS: &[&str] = &["code", "cursor", "notepad", "notepad++", "winword", "wordpad", "devenv", "sublime_text", "idea64", "pycharm64", "excel", "powerpnt", "onenote", "obsidian", "windowsterminal", "cmd", "powershell", "pwsh", "wt"];
/// Web document editors: by host, or by the name at the end of the title.
const DOC_HOSTS: &[&str] = &["docs.google.com", "sheets.google.com", "slides.google.com", "notion.so", "notion.site", "word.office.com", "excel.office.com", "onedrive.live.com", "officeapps.live.com", "office.live.com", "overleaf.com", "coda.io", "dropbox.com", "paper.dropbox.com", "hackmd.io", "etherpad.org"];
const DOC_TITLES: &[&str] = &["google docs", "google sheets", "google slides", "notion", "word", "excel", "powerpoint", "word online", "overleaf"];

fn stem(app: &str) -> String {
    app.to_lowercase().rsplit(['\\', '/']).next().unwrap_or("").trim_end_matches(".exe").to_string()
}

fn is_browser_app(app: &str) -> bool {
    matches!(stem(app).as_str(), "chrome" | "msedge" | "firefox" | "brave" | "opera" | "vivaldi" | "arc")
}

fn host_of(site: &str) -> String {
    let s = site.trim().to_lowercase();
    let s = s.split("://").last().unwrap_or("").to_string();
    s.split(['/', '?', '#']).next().unwrap_or("").trim_start_matches("www.").to_string()
}

fn host_matches(site: &str, list: &[&str]) -> bool {
    let h = host_of(site);
    !h.is_empty() && list.iter().any(|d| h == *d || h.ends_with(&format!(".{d}")))
}

fn words_of(s: &str) -> Vec<String> {
    s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect()
}

/// The first or last part of a window title ("Inbox (3) - a@b.com - Gmail" -> "gmail"), without counters.
fn title_ends(title: &str) -> Vec<String> {
    let parts: Vec<&str> = title.split([' ']).collect::<Vec<_>>();
    let _ = parts;
    let norm = title.replace(" \u{2013} ", " - ").replace(" | ", " - ").replace(" \u{2014} ", " - ");
    let segs: Vec<String> = norm.split(" - ").map(|p| p.trim().to_lowercase()).filter(|p| !p.is_empty()).collect();
    let clean = |p: &String| words_of(p).into_iter().filter(|w| !w.chars().all(|c| c.is_ascii_digit()) && !["web", "app", "desktop", "online", "inbox", "for"].contains(&w.as_str())).collect::<Vec<_>>().join(" ");
    let mut v = Vec::new();
    if let Some(f) = segs.first() {
        v.push(clean(f));
    }
    if let Some(l) = segs.last() {
        v.push(clean(l));
    }
    v
}

/// A messenger, mail or AI-chat app or site. Desktop apps by exe name; browsers by address when readable, else the
/// app-name position of the title. A page or file merely called "Signal processing" is not one.
pub fn known_messenger(app: &str, title: &str, site: &str) -> bool {
    let st = stem(app);
    if !is_browser_app(app) {
        return MESSENGER_EXES.contains(&st.as_str()) || st.starts_with("whatsapp") || st.starts_with("telegram");
    }
    if !host_of(site).is_empty() && host_of(site).contains('.') {
        return host_matches(site, MESSENGER_HOSTS);
    }
    title_ends(title).iter().any(|e| MESSENGER_NAMES.contains(&e.as_str()))
}

fn is_doc_editor(app: &str, title: &str, site: &str) -> bool {
    let st = stem(app);
    if !is_browser_app(app) {
        return EDITORS.contains(&st.as_str());
    }
    if host_of(site).contains('.') {
        return host_matches(site, DOC_HOSTS);
    }
    title.to_lowercase().rsplit(" - ").next().map_or(false, |l| DOC_TITLES.contains(&l.trim()))
}

fn name_suggests_message(name: &str) -> bool {
    let w = words_of(name);
    ["message", "messages", "reply", "comment", "comments", "post", "chat", "compose", "prompt", "ask", "caption", "dm"].iter().any(|k| w.iter().any(|x| x == k))
}

/// A search or address field: judged by whole words. "Search messages" is a search; "Message Findlay" is not.
pub(crate) fn name_is_search(name: &str) -> bool {
    let w = words_of(name);
    let has = |k: &str| w.iter().any(|x| x == k);
    ["search", "find", "filter", "address", "url", "omnibox"].iter().any(|k| has(k))
}

/// Enter, Ctrl+Enter and friends submit; Shift+Enter and Alt+Enter only add a line or open properties.
pub fn is_submit_key(keys: &str) -> bool {
    let k = keys.to_lowercase().replace(' ', "");
    matches!(k.as_str(), "enter" | "return" | "ctrl+enter" | "ctrl+return" | "ctrl+shift+enter" | "cmd+enter" | "numpadenter")
}

pub fn has_newline(text: &str) -> bool {
    text.contains('\n') || text.contains('\r')
}

/// Would Enter (or a typed newline) send something? Asks in message composers, and for Enter in a form whose
/// default button is risky. Search boxes, address bars, filters, documents and code editors never ask.
/// `ctx` describes the WORKING window (never whatever happens to be in front).
pub fn enter_risk(ctx: &FieldCtx) -> Option<Risk> {
    let send = |why: String| Some(Risk { category: "send", reason: why, command: None });
    let messenger = known_messenger(&ctx.app, &ctx.title, &ctx.site);
    let search = ctx.readable && name_is_search(&ctx.field_name);
    let composer_name = name_suggests_message(&ctx.field_name);
    if !messenger && is_doc_editor(&ctx.app, &ctx.title, &ctx.site) {
        // the document body never asks; its comment box does
        return if ctx.readable && composer_name && !search { send(format!("Enter would send what is typed in \"{}\"", ctx.field_name)) } else { None };
    }
    if !ctx.readable {
        return if messenger { send("Enter may send a message here and the focused field can't be read".into()) } else { None };
    }
    if search {
        return None;
    }
    if let Some(r) = &ctx.risky_default {
        return Some(Risk { category: r.category, reason: format!("Enter may press the form's \"{}\" button", r.reason), command: None });
    }
    // in a messaging or mail app any focused field that isn't clearly a search or address field asks (any language)
    if messenger || composer_name || ctx.send_button {
        return send(format!("Enter would send what is typed in \"{}\"", if ctx.field_name.is_empty() { "the message field" } else { &ctx.field_name }));
    }
    None
}

/// A click can be judged by what the model said, what is really under the point, and the listed element;
/// the riskiest wins. Returns the risk and, when it came from a real name, that name (shown on the card).
pub fn click_risk_ctx(a: &Action, kind: Option<&str>, under: Option<&str>, listed: Option<&str>) -> Option<(Risk, Option<String>)> {
    let Action::Click { target, .. } = a else { return None };
    let rank = |r: &Risk| match r.category {
        "pay" => 5,
        "delete" | "permanent_delete" => 4,
        "uninstall" => 4,
        "send" => 3,
        "signout" => 2,
        _ => 1,
    };
    let mut best: Option<(Risk, Option<String>)> = risky_for(a, kind).map(|r| (r, None));
    for name in [under, listed].into_iter().flatten().filter(|n| !n.trim().is_empty()) {
        let probe = Action::Click { x: 0, y: 0, button: "left".into(), count: 1, target: name.to_string() };
        if let Some(r) = risky_for(&probe, kind) {
            if best.as_ref().map_or(true, |(b, _)| rank(&r) > rank(b)) {
                best = Some((r, Some(name.to_string())));
            }
        }
    }
    let _ = target;
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    fn click(t: &str) -> Action {
        Action::Click { x: 1, y: 1, button: "left".into(), count: 1, target: t.into() }
    }
    #[test]
    fn choice_controls_are_not_send_pay_or_delete_by_their_label() {
        let r = |t: &str, k: &str| risky_for(&click(t), Some(k));
        // the live false alarm
        assert!(r("Send me the staff newsletter", "CheckBox").is_none());
        assert!(r("Email me about order updates", "CheckBox").is_none());
        assert!(r("Pay monthly", "Radio").is_none());
        assert!(r("Pay monthly", "ListItem").is_none(), "a dropdown option");
        assert!(r("Annual plan", "ListItem").is_none(), "picking a list item");
        assert!(r("Send to everyone", "ComboBox").is_none(), "opening a dropdown");
        assert!(r("Send", "Edit").is_none(), "focusing a field");
        assert!(r("Submit", "Tab").is_none(), "switching tabs");
        // the control's own effect, and consent boxes, still ask
        assert_eq!(r("Delete my account", "CheckBox").unwrap().category, "delete");
        assert_eq!(r("Enable automatic payments", "CheckBox").unwrap().category, "pay");
        assert!(r("I agree to the terms and conditions", "CheckBox").is_some());
        assert!(r("I accept the privacy policy", "Radio").is_some());
        // buttons, links and menu items keep asking exactly as before
        for k in ["Button", "Link", "MenuItem", "TreeItem"] {
            assert_eq!(r("Send", k).unwrap().category, "send", "{k}");
            assert_eq!(r("Submit", k).unwrap().category, "send", "{k}");
            assert_eq!(r("Delete", k).unwrap().category, "delete", "{k}");
        }
        assert!(r("Search", "Button").is_none());
        // an unknown control type asks, as today
        assert_eq!(risky_for(&click("Send me the staff newsletter"), None).unwrap().category, "send");
        assert_eq!(risky(&click("Send me the staff newsletter")).unwrap().category, "send");
        // Enter is judged with the focused field (see `enter_risk`), not by `risky_for`
        assert!(risky_for(&Action::PressKeys { keys: "enter".into() }, None).is_none());
        assert_eq!(kind_of_ct(50002), Some("CheckBox"));
        assert_eq!(kind_of_ct(50013), Some("Radio"));
        assert_eq!(kind_of_ct(12345), None);
    }
    #[test]
    fn profile_asks_only_for_accounts_and_not_for_plain_forms() {
        for ok in ["Save profile", "View profile", "Edit profile", "Update profile", "Profile"] {
            assert!(risky(&click(ok)).is_none(), "{ok}");
        }
        for ask in ["Switch profile", "Choose a profile", "Add another profile", "Delete profile", "Remove profile", "Sign in to your profile", "Manage browser profiles", "Guest profile"] {
            assert!(risky(&click(ask)).is_some(), "{ask}");
        }
        // other risky words on the same button still count
        assert_eq!(risky(&click("Save profile and send")).unwrap().category, "send");
        assert!(risky(&click("Delete profile")).is_some());
        // passwords, security, recovery and payment details ask
        for ask in ["Change password", "Reset password", "Security settings", "Recovery email", "Payment method", "Billing details"] {
            assert!(risky(&click(ask)).is_some(), "{ask}");
        }
        // ordinary uses of whole words that look risky
        assert!(risky(&click("Sort order")).is_none());
        assert!(risky(&click("Order by date")).is_none());
        assert!(risky(&click("Format text")).is_none());
        assert_eq!(risky(&click("Format drive")).unwrap().category, "uninstall");
        assert_eq!(risky(&click("Place order")).unwrap().category, "pay");
    }
    #[test]
    fn categories() {
        assert_eq!(risky(&click("Send")).unwrap().category, "send");
        assert_eq!(risky(&click("Delete forever")).unwrap().category, "delete");
        assert_eq!(risky(&click("Buy now")).unwrap().category, "pay");
        assert_eq!(risky(&click("Sign out")).unwrap().category, "signout");
        assert_eq!(risky(&click("Account settings")).unwrap().category, "signin");
        assert!(risky(&click("Search")).is_none());
        let sh = risky(&Action::TypeText { text: "rm -rf /tmp".into(), replace: false }).unwrap();
        assert_eq!((sh.category, sh.command.as_deref()), ("shell", Some("rm -rf /tmp")));
        assert_eq!(risky(&Action::PressKeys { keys: "shift+delete".into() }).unwrap().category, "permanent_delete");
    }
}

#[cfg(test)]
mod enter_tests {
    use super::*;
    fn ctx(app: &str, title: &str, name: &str, kind: &str) -> FieldCtx {
        FieldCtx { app: app.into(), title: title.into(), field_name: name.into(), field_kind: kind.into(), readable: true, ..Default::default() }
    }
    fn click(t: &str) -> Action {
        Action::Click { x: 1, y: 1, button: "left".into(), count: 1, target: t.into() }
    }
    #[test]
    fn enter_in_a_message_composer_asks() {
        assert_eq!(enter_risk(&ctx("WhatsApp.exe", "WhatsApp", "Type a message", "Edit")).unwrap().category, "send");
        assert!(enter_risk(&ctx("slack.exe", "Slack - team", "Message #general", "Edit")).is_some());
        assert!(enter_risk(&ctx("chrome.exe", "Inbox - Gmail", "Message Body", "Document")).is_some());
        assert!(enter_risk(&ctx("chrome.exe", "Some page", "Add a comment", "Edit")).is_some(), "name suggests a comment");
        let mut c = ctx("chrome.exe", "A forum", "Your answer", "Document");
        c.send_button = true;
        assert!(enter_risk(&c).is_some(), "a Post button belongs to it");
        // the form whose default button is risky
        let mut f = ctx("chrome.exe", "Checkout", "Full name", "Edit");
        f.risky_default = Some(Risk { category: "pay", reason: "Place order".into(), command: None });
        assert_eq!(enter_risk(&f).unwrap().category, "pay");
    }
    #[test]
    fn enter_in_search_boxes_documents_and_editors_does_not_ask() {
        assert!(enter_risk(&ctx("chrome.exe", "Google", "Search", "Edit")).is_none());
        assert!(enter_risk(&ctx("chrome.exe", "Page", "Address and search bar", "Edit")).is_none());
        assert!(enter_risk(&ctx("chrome.exe", "Table", "Filter results", "Edit")).is_none());
        assert!(enter_risk(&ctx("Code.exe", "main.rs - Visual Studio Code", "Editor content", "Document")).is_none());
        assert!(enter_risk(&ctx("notepad.exe", "Untitled", "Text editor", "Document")).is_none());
        assert!(enter_risk(&ctx("WINWORD.EXE", "Report", "Page 1 content", "Document")).is_none());
        assert!(enter_risk(&ctx("chrome.exe", "Settings", "Display name", "Edit")).is_none(), "an ordinary form field");
    }
    #[test]
    fn an_unreadable_field_asks_only_in_a_known_messenger() {
        let mut c = ctx("WhatsApp.exe", "WhatsApp", "", "");
        c.readable = false;
        assert!(enter_risk(&c).is_some());
        c.app = "paint.exe".into();
        c.title = "Untitled - Paint".into();
        assert!(enter_risk(&c).is_none());
    }
    #[test]
    fn which_keys_submit() {
        for k in ["Enter", "return", "Ctrl+Enter", "ctrl + enter", "Ctrl+Shift+Enter"] {
            assert!(is_submit_key(k), "{k}");
        }
        for k in ["shift+enter", "alt+enter", "tab", "escape", "ctrl+a"] {
            assert!(!is_submit_key(k), "{k}");
        }
        assert!(has_newline("line one\nline two") && has_newline("a\r\nb") && !has_newline("one line"));
    }
    #[test]
    fn a_vague_description_over_a_real_send_or_delete_button_asks() {
        for vague in ["here", "ok", "the button", ""] {
            let (r, name) = click_risk_ctx(&click(vague), Some("Button"), Some("Send"), None).unwrap_or_else(|| panic!("{vague}"));
            assert_eq!(r.category, "send");
            assert_eq!(name.as_deref(), Some("Send"), "the card shows the real name");
        }
        let (r, name) = click_risk_ctx(&click("the button"), Some("Button"), Some("Export"), Some("Delete all")).unwrap();
        assert_eq!((r.category, name.as_deref()), ("delete", Some("Delete all")));
        // the riskier of the two wins
        let (r, _) = click_risk_ctx(&click("Send"), Some("Button"), Some("Pay now"), None).unwrap();
        assert_eq!(r.category, "pay");
        // nothing risky anywhere
        assert!(click_risk_ctx(&click("Open"), Some("Button"), Some("Cancel"), Some("Help")).is_none());
        // the choice-control rule still applies to the real name
        assert!(click_risk_ctx(&click("tick it"), Some("CheckBox"), Some("Send me the staff newsletter"), None).is_none());
    }
    #[test]
    fn list_items_that_are_actions_ask_and_dropdown_options_do_not() {
        for ask in ["Delete", "Log out", "Send", "Delete conversation", "Remove from list", "Sign out"] {
            assert!(risky_for(&click(ask), Some("ListItem")).is_some(), "{ask}");
        }
        for ok in ["Pay monthly", "Monthly plan", "Annual", "Sending options"] {
            assert!(risky_for(&click(ok), Some("ListItem")).is_none(), "{ok}");
        }
    }
    #[test]
    fn order_words_match_whole_words_only() {
        for ask in ["Begin order", "Join order", "Place order", "Confirm order", "Order now"] {
            assert!(risky_text(ask).is_some(), "{ask}");
        }
        for ok in ["Sort order", "Order by date", "Put in order", "Order history"] {
            assert!(risky_text(ok).is_none(), "{ok}");
        }
    }
}

#[cfg(test)]
mod enter_tests_2 {
    use super::*;
    fn ctx(app: &str, title: &str, site: &str, name: &str, kind: &str) -> FieldCtx {
        FieldCtx { app: app.into(), title: title.into(), site: site.into(), field_name: name.into(), field_kind: kind.into(), readable: true, ..Default::default() }
    }
    #[test]
    fn any_field_in_a_messenger_asks_in_any_language() {
        assert!(enter_risk(&ctx("WhatsApp.exe", "WhatsApp", "", "Type to Sam", "Edit")).is_some());
        assert!(enter_risk(&ctx("chrome.exe", "(2) WhatsApp", "web.whatsapp.com", "Escribe un mensaje", "Edit")).is_some());
        assert!(enter_risk(&ctx("slack.exe", "Slack", "", "", "ComboBox")).is_some());
        // but a clear search field in the same app does not
        assert!(enter_risk(&ctx("WhatsApp.exe", "WhatsApp", "", "Search or start a new chat", "Edit")).is_none());
        assert!(enter_risk(&ctx("slack.exe", "Slack", "", "Search messages", "Edit")).is_none(), "search wins over the word messages");
    }
    #[test]
    fn search_is_judged_by_whole_words() {
        assert!(enter_risk(&ctx("chrome.exe", "Chat - Gmail", "mail.google.com", "Message Findlay", "Edit")).is_some());
        assert!(enter_risk(&ctx("WhatsApp.exe", "WhatsApp", "", "Query team", "Edit")).is_some(), "query inside a chat name");
        assert!(enter_risk(&ctx("WhatsApp.exe", "WhatsApp", "", "Find in chat", "Edit")).is_none());
    }
    #[test]
    fn document_editors_do_not_ask_for_enter_in_the_body_but_their_comment_box_does() {
        for (app, title, site) in [("chrome.exe", "Plan - Google Docs", "docs.google.com"), ("chrome.exe", "Notes - Notion", "notion.so"), ("chrome.exe", "Report - Word", ""), ("WINWORD.EXE", "Report", "")] {
            let mut c = ctx(app, title, site, "Document body", "Document");
            c.send_button = true; // Share / Comment buttons exist
            assert!(enter_risk(&c).is_none(), "{title}");
            let mut cm = ctx(app, title, site, "Add a comment", "Edit");
            cm.send_button = true;
            assert!(enter_risk(&cm).is_some(), "{title} comment box");
        }
    }
    #[test]
    fn messengers_are_recognised_by_exe_address_or_title_position_not_substring() {
        assert!(known_messenger("WhatsApp.exe", "WhatsApp", ""));
        assert!(known_messenger("chrome.exe", "anything", "https://mail.google.com/mail/u/0/"));
        assert!(known_messenger("chrome.exe", "Inbox (3) - me@x.com - Gmail", ""));
        assert!(known_messenger("chrome.exe", "(2) WhatsApp", ""));
        assert!(!known_messenger("chrome.exe", "Signal processing - Wikipedia", ""));
        assert!(!known_messenger("chrome.exe", "Gemini constellation - Wikipedia", ""));
        assert!(!known_messenger("chrome.exe", "Signal processing notes.pdf", "example.org"));
        assert!(!known_messenger("notepad.exe", "Gmail notes.txt", ""), "a file called Gmail in an editor");
        let mut c = ctx("chrome.exe", "Signal processing - Wikipedia", "", "Edit summary", "Edit");
        c.readable = true;
        assert!(enter_risk(&c).is_none());
    }
}

// ---------------------------------------------------------------- profile / account pickers inside apps

#[derive(Debug, PartialEq)]
pub enum ProfileClick {
    /// not a profile picker, or not a profile tile
    No,
    /// a profile tile, but only one exists or the user named it: fine to click (never saved in a routine)
    Allowed,
    /// several profiles and the user did not name one: ask which
    Ask(Vec<String>),
}

const PROFILE_MARKERS: [&str; 12] = [
    "who's watching", "who is watching", "choose profile", "select profile", "choose your profile", "who's using", "manage profiles", "add profile", "edit profiles", "edit profile", "add person", "add user",
];
const NOT_TILES: [&str; 16] = ["back", "close", "minimize", "maximize", "restore", "help", "settings", "search", "cancel", "done", "ok", "exit", "skip", "next", "continue", "menu"];

/// Names that belong to the browser or app chrome, never to a profile picker's tiles.
const CHROME_UI: [&str; 22] = ["forward", "reload", "refresh", "view site information", "bookmark this tab", "you", "chrome", "tab search", "new tab", "close tab", "address and search bar", "side panel", "extensions", "home", "search tabs", "minimize", "maximize", "restore", "close", "microsoft edge", "profile 1", "customize and control google chrome"];

/// Words a picker may put around a profile's name ("Open marlow finch profile").
const BEFORE_NAME: [&str; 10] = ["open", "select", "choose", "use", "switch", "to", "continue", "as", "profile", "the"];
const AFTER_NAME: [&str; 2] = ["profile", "account"];

/// The name in a tile's text, spelt as it is there. A shown label such as "(small letters)" is no part of a name.
pub fn tile_name(s: &str) -> String {
    let mut s = s.trim();
    if let Some(i) = s.rfind(" (") {
        let tail = &s[i + 2..];
        if tail == "small letters)" || tail.starts_with("capital ") && tail.ends_with(')') {
            s = &s[..i];
        }
    }
    let w: Vec<&str> = s.split_whitespace().collect();
    let is = |list: &[&str], t: &str| list.contains(&t.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase().as_str());
    match (w.iter().position(|t| !is(&BEFORE_NAME, t)), w.iter().rposition(|t| !is(&AFTER_NAME, t))) {
        (Some(a), Some(b)) if a <= b => w[a..=b].join(" "),
        _ => s.to_string(),
    }
}

/// The entries that are the chosen name: the exact spelling first; only if there is none, ignoring case. More than
/// one means it can't be told which.
pub fn matching(entries: &[&str], chosen: &str) -> Vec<usize> {
    let (raw, bare) = (chosen.trim(), tile_name(chosen));
    if raw.is_empty() {
        return Vec::new();
    }
    let tier = |t: usize, e: &str| match t {
        0 => e.trim() == raw,
        1 => tile_name(e) == bare,
        2 => e.trim().to_lowercase() == raw.to_lowercase(),
        _ => tile_name(e).to_lowercase() == bare.to_lowercase(),
    };
    (0..4).map(|t| (0..entries.len()).filter(|i| tier(t, entries[*i])).collect::<Vec<_>>()).find(|v| !v.is_empty()).unwrap_or_default()
}

fn overlaps(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32)) -> bool {
    a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3
}

/// Where the chosen profile's tile is, one entry for each place on the screen (a button and its picture are one).
/// One = that is it; none = not listed; several = the user must be asked.
pub fn chosen_tiles(elems: &[((i32, i32, i32, i32), &str, &str)], chosen: &str) -> Vec<usize> {
    let find = |tiles_only: bool| {
        let among: Vec<usize> = (0..elems.len()).filter(|i| !tiles_only || !page_tiles(&[(elems[*i].1, elems[*i].2)]).is_empty()).collect();
        let names: Vec<&str> = among.iter().map(|i| elems[*i].2).collect();
        matching(&names, chosen).into_iter().map(|k| among[k]).collect::<Vec<_>>()
    };
    let mut hits = find(true);
    if hits.is_empty() {
        hits = find(false);
    }
    let mut places: Vec<usize> = Vec::new();
    for h in hits {
        if !places.iter().any(|p| overlaps(elems[*p].0, elems[h].0)) {
            places.push(h);
        }
    }
    places
}

/// Is this a "who is using this" screen?
pub fn on_picker(title: &str, names: &[&str]) -> bool {
    std::iter::once(title).chain(names.iter().copied()).any(|n| {
        let n = n.to_lowercase();
        PROFILE_MARKERS.iter().any(|m| n.contains(m))
    })
}

/// The first of the names on a card, when the user said none of them: the card then says where this goes.
pub fn unsaid_name(said: &str, names: &[String]) -> Option<String> {
    let said_words = crate::soundlike::words(said);
    if said_words.is_empty() {
        return None;
    }
    let among = |n: &String| {
        let w = crate::soundlike::words(n);
        !w.is_empty() && w.iter().all(|w| said_words.contains(w))
    };
    if names.iter().any(among) {
        return None;
    }
    names.first().cloned()
}

/// The tiles of a picker, from the page itself: no browser buttons or tabs, no "Add" / "New" / "Manage" tiles.
/// `elems` = (control type, name); an empty list means the tiles could not be read (ask without a list).
pub fn page_tiles(elems: &[(&str, &str)]) -> Vec<String> {
    let mut tiles: Vec<String> = Vec::new();
    for (ct, n) in elems {
        let n = n.trim();
        let l = n.to_lowercase();
        let words: Vec<&str> = l.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
        if n.is_empty() || tile_name(n).chars().count() > 25 || NOT_TILES.contains(&l.as_str()) || CHROME_UI.contains(&l.as_str()) {
            continue;
        }
        if words.iter().any(|w| matches!(*w, "tab" | "tabs" | "add" | "new" | "create" | "manage" | "edit" | "bookmark" | "address")) || PROFILE_MARKERS.iter().any(|m| l.contains(m)) {
            continue;
        }
        // two profiles may differ only in capitals: both are kept
        if matches!(*ct, "Button" | "ListItem" | "Hyperlink" | "Image" | "Group" | "Custom") && !tiles.iter().any(|x| x == n) {
            tiles.push(n.to_string());
        }
    }
    tiles
}

/// The command names the tile `clicked`: as written or as it sounds. Of two names that differ only in capitals, the
/// words "all small" or "capital" must say which.
fn said_tile(command: &str, tiles: &[String], clicked: &str) -> bool {
    let mut bare: Vec<String> = Vec::new();
    for t in tiles {
        let t = tile_name(t);
        if !bare.contains(&t) {
            bare.push(t);
        }
    }
    let names: Vec<&str> = bare.iter().map(String::as_str).collect();
    let clicked = tile_name(clicked);
    let clicked = clicked.as_str();
    let [at] = matching(&names, clicked)[..] else { return false };
    let twins: Vec<usize> = (0..names.len()).filter(|i| crate::soundlike::same_name(names[*i], names[at])).collect();
    let pick = |v: &[usize]| if v.len() == 1 { v.first().copied() } else { crate::soundlike::by_case(command, &names, v) };
    if has_word(&command.to_lowercase(), &clicked.to_lowercase()) {
        return pick(&twins) == Some(at);
    }
    crate::soundlike::scan(command, &names, 3).iter().any(|h| h.names.contains(&at) && pick(&h.names) == Some(at))
}

/// Is this screen a "who is using this" picker, and is `clicked` one of its profile tiles?
/// `elems` = (control type, name) of what the screen offers; `title` = the window title; `command` = what the user said.
pub fn profile_click(elems: &[(&str, &str)], title: &str, command: &str, clicked: &str) -> ProfileClick {
    let low = |s: &str| s.to_lowercase();
    let is_marker = |n: &str| {
        let n = low(n);
        PROFILE_MARKERS.iter().any(|m| n.contains(m))
    };
    let t = low(title);
    let picker = PROFILE_MARKERS.iter().any(|m| t.contains(m)) || elems.iter().any(|(_, n)| is_marker(n));
    if !picker || clicked.trim().is_empty() || is_marker(clicked) {
        return ProfileClick::No;
    }
    let tiles = page_tiles(elems);
    if !tiles.iter().any(|x| x.eq_ignore_ascii_case(clicked.trim())) {
        return ProfileClick::No;
    }
    if tiles.len() <= 1 || said_tile(command, &tiles, clicked) {
        return ProfileClick::Allowed;
    }
    ProfileClick::Ask(tiles)
}

#[cfg(test)]
#[path = "safety_twin_tests.rs"]
mod twin_tests;

#[cfg(test)]
mod heard_profile_tests {
    use super::*;

    fn picker() -> Vec<((i32, i32, i32, i32), &'static str, &'static str)> {
        vec![((0, 0, 400, 60), "Text", "Who's watching?"), ((0, 100, 100, 200), "Button", "marlow finch"), ((110, 100, 210, 200), "Button", "Marlow Finch"), ((220, 100, 320, 200), "Button", "Devlin")]
    }

    #[test]
    fn a_name_heard_wrongly_needs_no_question_and_capitals_are_kept_apart() {
        let list: Vec<(&str, &str)> = picker().iter().map(|e| (e.1, e.2)).collect();
        assert_eq!(page_tiles(&list).len(), 3);
        assert_eq!(profile_click(&list, "App", "choose dev lynn", "Devlin"), ProfileClick::Allowed);
        assert_eq!(profile_click(&list, "App", "choose mallow pinch with all small", "marlow finch"), ProfileClick::Allowed);
        for (cmd, tile) in [("choose mallow pinch", "marlow finch"), ("choose marlow finch", "marlow finch"), ("choose mallow pinch with all small", "Marlow Finch"), ("open it", "Devlin")] {
            assert!(matches!(profile_click(&list, "App", cmd, tile), ProfileClick::Ask(_)), "{cmd} / {tile}");
        }
        assert_eq!(profile_ask_needed(&picker(), "App", "choose dev lynn", "Devlin", (250, 150)), None);
        assert_eq!(profile_ask_needed(&picker(), "App", "choose mallow pinch all small", "marlow finch", (50, 150)), None);
        assert!(profile_ask_needed(&picker(), "App", "choose marlow finch", "marlow finch", (50, 150)).is_some());
        assert!(chosen_profile_guard(&picker(), "App", "marlow finch", (50, 150)).is_ok());
        assert!(chosen_profile_guard(&picker(), "App", "marlow finch", (150, 150)).is_err(), "the capital one is another profile");
    }
}

#[cfg(test)]
mod profile_tests {
    use super::*;

    fn picker() -> Vec<(&'static str, &'static str)> {
        vec![("Button", "ivy"), ("Button", "Nook"), ("Button", "Add Profile"), ("Button", "Back")]
    }

    #[test]
    fn several_profiles_ask() {
        match profile_click(&picker(), "Disney+ Hotstar", "open Disney Hotstar and search Dune", "ivy") {
            ProfileClick::Ask(v) => assert_eq!(v, vec!["ivy".to_string(), "Nook".to_string()]),
            o => panic!("{o:?}"),
        }
    }

    #[test]
    fn one_profile_or_a_named_one_is_chosen() {
        let one = vec![("Button", "ivy"), ("Button", "Add Profile")];
        assert_eq!(profile_click(&one, "App", "open it", "ivy"), ProfileClick::Allowed);
        assert_eq!(profile_click(&picker(), "App", "open it as Nook", "Nook"), ProfileClick::Allowed);
    }

    #[test]
    fn ordinary_screens_and_markers_are_not_profile_clicks() {
        assert_eq!(profile_click(&[("Button", "Play"), ("Button", "Pause")], "Player", "x", "Play"), ProfileClick::No);
        assert_eq!(profile_click(&picker(), "App", "x", "Add Profile"), ProfileClick::No);
        assert_eq!(profile_click(&picker(), "App", "x", "Search box"), ProfileClick::No);
    }
}

/// After the user chose a profile, only that tile may be pressed while the "who is using this" screen is up.
/// `elems` = (rectangle, control type, name). `click` = the point about to be clicked. Ok = go ahead; Err = what to tell the model.
pub fn chosen_profile_guard(elems: &[((i32, i32, i32, i32), &str, &str)], title: &str, chosen: &str, click: (i32, i32)) -> Result<(), String> {
    let low = |s: &str| s.to_lowercase();
    let is_marker = |n: &str| {
        let n = low(n);
        PROFILE_MARKERS.iter().any(|m| n.contains(m))
    };
    let t = low(title);
    let picker = PROFILE_MARKERS.iter().any(|m| t.contains(m)) || elems.iter().any(|(_, _, n)| is_marker(n));
    if !picker || chosen.trim().is_empty() {
        return Ok(());
    }
    let tiles = chosen_tiles(elems, chosen);
    if tiles.len() > 1 {
        return Err(format!("not pressed: two tiles fit the profile '{}'. Ask the user which one.", chosen.trim()));
    }
    // the click is on that tile, or on a part of it that carries its name
    let hit = tiles.first().is_some_and(|t| elems.iter().any(|(r, _, n)| click.0 >= r.0 && click.0 < r.2 && click.1 >= r.1 && click.1 < r.3 && overlaps(*r, elems[*t].0) && !matching(&[n], chosen).is_empty()));
    if hit {
        Ok(())
    } else {
        Err(format!("not pressed: the user chose the profile '{}'. Only that tile may be pressed on this screen.", chosen.trim()))
    }
}

#[cfg(test)]
mod chosen_profile_tests {
    use super::*;

    fn screen() -> Vec<((i32, i32, i32, i32), &'static str, &'static str)> {
        vec![
            ((100, 300, 300, 500), "Button", "Ivy"),
            ((350, 300, 550, 500), "Button", "Ivan"),
            ((600, 300, 800, 500), "Button", "Nook"),
            ((850, 300, 1050, 500), "Button", "Add"),
            ((0, 0, 400, 60), "Text", "Who's watching?"),
        ]
    }

    #[test]
    fn only_the_chosen_tile_may_be_pressed_by_coordinates_or_by_element() {
        let s = screen();
        // by coordinates: the centre of Ivy is fine, the others are not, and neither is empty space
        assert!(chosen_profile_guard(&s, "Hotstar", "Ivy", (200, 400)).is_ok());
        assert!(chosen_profile_guard(&s, "Hotstar", "Ivy", (450, 400)).is_err(), "Ivan");
        assert!(chosen_profile_guard(&s, "Hotstar", "Ivy", (700, 400)).is_err(), "Nook");
        assert!(chosen_profile_guard(&s, "Hotstar", "Ivy", (950, 400)).is_err(), "Add");
        assert!(chosen_profile_guard(&s, "Hotstar", "Ivy", (10, 900)).is_err(), "nothing named there");
        // click_element picks the element's centre: the same rule
        let centre = |i: usize| ((s[i].0 .0 + s[i].0 .2) / 2, (s[i].0 .1 + s[i].0 .3) / 2);
        assert!(chosen_profile_guard(&s, "Hotstar", "Ivy", centre(0)).is_ok());
        assert!(chosen_profile_guard(&s, "Hotstar", "Ivy", centre(1)).is_err());
    }

    #[test]
    fn other_screens_are_not_held_back() {
        let page = vec![((0, 0, 500, 40), "Edit", "Search"), ((600, 0, 700, 40), "Button", "Go")];
        assert!(chosen_profile_guard(&page, "Hotstar - Home", "Ivy", (650, 20)).is_ok());
        assert!(chosen_profile_guard(&screen(), "Hotstar", "", (450, 400)).is_ok(), "no choice made: this guard does nothing");
    }
}

/// A click (by element or by coordinates) that would pick a profile or account tile the command did not name.
/// Also covers a tile that is not in the element list: the click's own label or the screen's text points to a
/// profile choice. Returns the tile names to ask about (an empty list = ask without choices), or None to go on.
/// `command` is only what the user said for THIS job (never recent tasks).
pub fn profile_ask_needed(elems: &[((i32, i32, i32, i32), &str, &str)], title: &str, command: &str, label: &str, point: (i32, i32)) -> Option<Vec<String>> {
    let low = |s: &str| s.to_lowercase();
    let is_marker = |n: &str| {
        let n = low(n);
        PROFILE_MARKERS.iter().any(|m| n.contains(m))
    };
    let t = low(title);
    let screen_says = PROFILE_MARKERS.iter().any(|m| t.contains(m)) || elems.iter().any(|(_, _, n)| is_marker(n));
    let lab = low(label);
    // "ivy profile": a name plus the word profile (not "my profile", "profile settings", "account settings")
    let lw: Vec<&str> = lab.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let label_says = lw.len() <= 3 && lw.iter().any(|w| matches!(*w, "profile" | "account")) && lw.iter().any(|w| !matches!(*w, "profile" | "account" | "my" | "your" | "view" | "edit" | "manage" | "settings" | "open" | "user" | "button" | "the" | "a" | "switch" | "change" | "add" | "new"));
    if !screen_says && !label_says {
        return None;
    }
    if is_marker(label) {
        return None;
    }
    // the tile under the click, if the list has it
    let under: Option<&str> = elems.iter().filter(|(r, _, n)| !n.trim().is_empty() && point.0 >= r.0 && point.0 < r.2 && point.1 >= r.1 && point.1 < r.3).min_by_key(|(r, _, _)| (r.2 - r.0) as i64 * (r.3 - r.1) as i64).map(|(_, _, n)| *n);
    let name = under.unwrap_or(label).trim().to_string();
    if name.is_empty() || NOT_TILES.contains(&low(&name).as_str()) {
        return None;
    }
    let tiles: Vec<String> = if screen_says { page_tiles(&elems.iter().map(|(_, ct, n)| (*ct, *n)).collect::<Vec<_>>()) } else { Vec::new() };
    let cmd = low(command);
    // the command names the tile (or the label's name): nothing to ask
    let bare = lab.replace("profile", "").replace("account", "").replace("button", "");
    let bare = bare.trim();
    let mut spelt: Vec<String> = tiles.iter().map(|t| tile_name(t)).collect();
    spelt.sort();
    spelt.dedup();
    let twin = spelt.iter().filter(|t| t.to_lowercase() == tile_name(&name).to_lowercase()).count() > 1;
    if said_tile(command, &tiles, &name) || !twin && ((!bare.is_empty() && has_word(&cmd, bare)) || has_word(&cmd, &low(&name))) {
        return None;
    }
    if screen_says && tiles.len() <= 1 && under.is_some() {
        return None;
    }
    Some(tiles)
}

#[cfg(test)]
mod profile_ask_tests {
    use super::*;

    #[test]
    fn a_tile_missing_from_the_list_still_asks_when_the_label_says_profile() {
        // the element list has no tiles at all; the click is labelled "ivy profile"
        let elems: Vec<((i32, i32, i32, i32), &str, &str)> = vec![((0, 0, 400, 60), "Text", "Who's watching?")];
        let r = profile_ask_needed(&elems, "Hotstar", "open Disney Hotstar and search Dune", "ivy profile", (340, 565));
        assert_eq!(r, Some(vec![]));
        // no hint anywhere that this is a profile choice: not stopped
        let page: Vec<((i32, i32, i32, i32), &str, &str)> = vec![((0, 0, 100, 40), "Button", "Go")];
        assert_eq!(profile_ask_needed(&page, "Home", "open x", "Go button", (50, 20)), None);
    }

    #[test]
    fn a_named_profile_or_a_single_one_is_not_asked_about() {
        let picker = vec![((100, 300, 300, 500), "Button", "Ivy"), ((350, 300, 550, 500), "Button", "Nook"), ((0, 0, 400, 60), "Text", "Who's watching?")];
        assert_eq!(profile_ask_needed(&picker, "Hotstar", "open it as Nook", "Nook", (400, 400)), None);
        assert_eq!(profile_ask_needed(&picker, "Hotstar", "open it", "Ivy", (200, 400)), Some(vec!["Ivy".to_string(), "Nook".to_string()]));
    }
}

/// Keys that minimise or hide the user's other windows (show desktop, minimise all, minimise this one, system menu).
/// Brian never presses them: it must not take a window of the user's away.
pub fn hides_windows(keys: &str) -> bool {
    let k = keys.to_lowercase().replace(' ', "");
    let parts: Vec<&str> = k.split('+').collect();
    let win = parts.iter().any(|p| matches!(*p, "win" | "windows" | "meta" | "super"));
    (win && parts.iter().any(|p| matches!(*p, "d" | "m" | "down" | "home" | ","))) || (parts.contains(&"alt") && parts.contains(&"space"))
}

#[cfg(test)]
mod hide_tests {
    use super::hides_windows;
    #[test]
    fn keys_that_minimise_windows_are_refused() {
        for k in ["win+d", "Win + M", "windows+down", "win+home", "alt+space"] {
            assert!(hides_windows(k), "{k}");
        }
        for k in ["win", "win+r", "ctrl+c", "alt+tab", "win+e", "enter"] {
            assert!(!hides_windows(k), "{k}");
        }
    }
}

#[cfg(test)]
mod page_tile_tests {
    use super::*;
    #[test]
    fn browser_buttons_tabs_and_add_are_not_offered() {
        let all: Vec<(&str, &str)> = ["Forward", "Reload", "View site information", "Bookmark this tab", "You", "Chrome", "Ivy", "Ivan", "Nook", "Add", "Tab search", "New Tab"].iter().map(|n| ("Button", *n)).collect();
        assert_eq!(page_tiles(&all), vec!["Ivy".to_string(), "Ivan".to_string(), "Nook".to_string()]);
        assert!(page_tiles(&[("Button", "Back")]).is_empty());
    }
}

/// The element list of a browser window holds only the browser's own buttons and tabs: the page's accessibility tree
/// is built lazily and was not ready yet, so the list should be read again.
pub fn only_browser_chrome(elems: &[(&str, &str)]) -> bool {
    !elems.is_empty()
        && elems.iter().all(|(ct, n)| {
            let l = n.trim().to_lowercase();
            *ct == "Tab" || *ct == "TabItem" || CHROME_UI.contains(&l.as_str()) || NOT_TILES.contains(&l.as_str()) || l == "address and search bar" || l.starts_with("search tabs") || l.contains("memory usage")
        })
}

#[cfg(test)]
mod chrome_only_tests {
    use super::only_browser_chrome;
    #[test]
    fn a_list_with_only_browser_buttons_is_not_the_page() {
        let chrome: Vec<(&str, &str)> = vec![("Button", "Minimize"), ("Button", "Back"), ("Edit", "Address and search bar"), ("Tab", "PRACTICE - Filing box tools - Memory usage - 18.1 MB"), ("Button", "New Tab")];
        assert!(only_browser_chrome(&chrome));
        let mut page = chrome.clone();
        page.push(("Button", "Archive later"));
        assert!(!only_browser_chrome(&page));
        assert!(!only_browser_chrome(&[]));
    }
}
