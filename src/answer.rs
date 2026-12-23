//! Spoken answers and wording: strict allow/deny parsing for a waiting permission question, plus the short
//! first-person lines Brian shows and says. Pure, so every rule is unit-tested.


// ---------------------------------------------------------------- phrase matching

pub fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace('\u{2019}', "'")
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .map(|w| w.to_string())
        .collect()
}

/// How the name at the start was heard. Speech recognition often writes it wrongly.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Heard {
    No,
    /// the name, good enough for anything
    Strong,
    /// "Brand", "Ryan", "Ban": only with a clear command after it, and never for permission
    Weak,
}

const REQUEST_STARTS: [&str; 22] = ["what", "what's", "how", "who", "when", "where", "why", "can", "could", "would", "will", "please", "is", "are", "do", "does", "tell", "give", "add", "remind", "count", "pick"];

/// Verbs that make what follows a clear command.
const COMMANDS: [&str; 34] = [
    "open", "close", "play", "pause", "resume", "search", "find", "show", "type", "click", "scroll", "go", "switch", "turn", "set", "launch", "minimize", "maximize", "copy", "paste", "create", "make", "take", "check", "read", "send", "write", "mute", "unmute", "save", "move", "select", "stop", "end",
];

fn clear_command(rest: &[String]) -> bool {
    let mut w: Vec<&str> = rest.iter().map(|s| s.as_str()).collect();
    loop {
        match w.as_slice() {
            ["please", ..] => {
                w.remove(0);
            }
            ["can" | "could" | "would", "you", ..] => {
                w.drain(..2);
            }
            _ => break,
        }
    }
    match w.as_slice() {
        ["stop" | "pause" | "resume" | "mute" | "unmute"] => true,
        [v, _, ..] => COMMANDS.contains(v),
        _ => false,
    }
}

/// The one matcher for the name: how it was heard at the start (after "hey", "okay" and the like), and the rest of
/// the sentence in its own casing and punctuation.
pub fn heard_name(text: &str) -> (Heard, String) {
    let w = words(text);
    let mut i = 0;
    while i < w.len() && i < 2 && matches!(w[i].as_str(), "hey" | "hi" | "ok" | "okay" | "hello") {
        i += 1;
    }
    let none = (Heard::No, text.trim().to_string());
    let Some(name) = w.get(i) else { return none };
    // where the rest begins in the original text: after the (i+1)th word
    let is_word = |c: char| c.is_alphanumeric() || c == '\'' || c == '\u{2019}';
    let (mut seen, mut inside, mut end) = (0, false, text.len());
    for (at, c) in text.char_indices() {
        if is_word(c) {
            inside = true;
        } else if inside {
            inside = false;
            seen += 1;
            if seen == i + 1 {
                end = at;
                break;
            }
        }
    }
    let after = &text[end..];
    let paused = after.trim_start().starts_with([',', '.', ':', '!', '?', '-']);
    let rest = after.trim_start_matches(|c: char| matches!(c, ',' | '.' | ':' | '!' | '?' | '-') || c.is_whitespace()).to_string();
    let tail = &w[i + 1..];
    let heard = match name.as_str() {
        "brian" | "bryan" | "brayan" | "briana" | "brien" => Heard::Strong,
        // "Brain surgery is hard" and "Brain, heart and lungs" are not for Brian: "Brain" needs a command or an answer
        // after it, or a pause and then the start of a request
        "brain" if tail.is_empty() || clear_command(tail) || matches!(tail[0].as_str(), "allow" | "deny" | "yes" | "no") || (paused && REQUEST_STARTS.contains(&tail[0].as_str())) => Heard::Strong,
        "brand" | "ryan" | "ban" if clear_command(tail) || tail.first().is_some_and(|x| x == "deny") => Heard::Weak,
        _ => Heard::No,
    };
    if heard == Heard::No { none } else { (heard, rest) }
}

/// (said the name first, the rest of the sentence with the name and a leading "hey/hi/ok" removed)
pub fn strip_name(text: &str) -> (bool, String) {
    match heard_name(text) {
        (Heard::Strong, rest) => (true, rest),
        _ => (false, text.trim().to_string()),
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum PermAnswer {
    Allow,
    Deny,
    Unclear,
}

const NEGATIONS: [&str; 14] = ["no", "not", "don't", "dont", "never", "stop", "cancel", "deny", "denied", "nope", "wait", "refuse", "reject", "nah"];
const FILLER: [&str; 6] = ["uh", "um", "er", "hmm", "so", "well"];
const LEAD: [&str; 8] = ["okay", "ok", "yes", "yeah", "yep", "sure", "please", "alright"];

/// Decide what a spoken sentence means for a pending permission prompt. `verb` is the pending action's verb
/// ("send", "delete", "buy", ...). Pure and conservative: anything unclear is Unclear.
pub fn perm_answer(text: &str, verb: &str) -> PermAnswer {
    let (_, rest) = strip_name(text);
    let mut w = words(&rest);
    w.retain(|x| !FILLER.contains(&x.as_str()));
    // words that only sound like the answer count when they are all that was said
    match w.join(" ").as_str() {
        "alow" | "a low" | "aloud" | "allowed" => return PermAnswer::Allow,
        "denny" | "the nigh" => return PermAnswer::Deny,
        _ => {}
    }
    if w.len() > 8 {
        return PermAnswer::Unclear;
    }
    // repetition: "allow allow", "deny it deny it"
    w.dedup();
    while w.len() >= 2 && w.len() % 2 == 0 && w[..w.len() / 2] == w[w.len() / 2..] {
        w.truncate(w.len() / 2);
    }
    if w.iter().any(|x| NEGATIONS.contains(&x.as_str()) || x.ends_with("n't")) {
        return if w.len() <= 6 { PermAnswer::Deny } else { PermAnswer::Unclear };
    }
    // A bare "yes" answers the waiting question.
    if matches!(w.iter().map(|x| x.as_str()).collect::<Vec<_>>().as_slice(), ["yes"] | ["yeah"] | ["yep"] | ["yes", "please"] | ["yes", "allow"] | ["yes", "go", "ahead"]) {
        return PermAnswer::Allow;
    }
    while w.first().is_some_and(|x| LEAD.contains(&x.as_str())) {
        w.remove(0);
    }
    while w.last().is_some_and(|x| x == "please") {
        w.pop();
    }
    w.dedup();
    let j = w.join(" ");
    let v = verb.to_lowercase();
    let allow = matches!(
        j.as_str(),
        "allow" | "allow it" | "allow that" | "allow this" | "allow yourself" | "go ahead" | "go ahead and allow" | "i allow" | "i allow it" | "i allow this" | "you can allow" | "you can allow it"
            | "allow once" | "allow it once" | "allow this once" | "allow the permission" | "allow permission" | "always allow" | "always allow it" | "always allow this" | "allow always" | "allow it always"
    ) || (!v.is_empty() && (j == v || j == format!("{v} it") || j == format!("{v} that") || j == format!("go ahead and {v}") || j == format!("go ahead and {v} it")));
    if !allow {
        return PermAnswer::Unclear;
    }
    PermAnswer::Allow
}

/// "Always allow": spoken, it still allows only this once.
pub fn says_always(text: &str) -> bool {
    words(text).iter().any(|w| w == "always")
}

pub fn verb_for(desc: &str) -> &'static str {
    let d = desc.to_lowercase();
    for (k, v) in [("delet", "delete"), ("send", "send"), ("buy", "buy"), ("purchase", "buy"), ("pay", "pay"), ("sign out", "sign out"), ("sign in", "sign in"), ("uninstall", "uninstall"), ("run", "run")] {
        if d.contains(k) {
            return v;
        }
    }
    ""
}

// ---------------------------------------------------------------- state machine


/// One or two short first-person sentences. Success is claimed only when something verified it.
pub fn finishing_line(summary: &str, steps: u32, stopped: bool, denied: bool) -> String {
    if stopped {
        return "Okay, I stopped.".into();
    }
    if denied {
        return if crate::plain::is_denied_summary(summary) { summary.to_string() } else { "Okay, I didn't do that.".into() };
    }
    let unverified = summary.contains("(unverified)");
    let low = summary.to_lowercase();
    let body = crate::reply::spoken_summary(summary);
    let nothing = low.starts_with("nothing moved") || low.contains("couldn't") || low.contains("could not") || low.contains("unable") || low.contains("failed");
    if unverified {
        let mut s = body;
        if !s.ends_with('.') && !s.ends_with('!') {
            s.push('.');
        }
        return s;
    }
    if nothing {
        return body;
    }
    let _ = steps;
    body
}

pub fn permission_question(desc: &str, remember: Option<&str>, uncertain: bool) -> String {
    let desc = desc.trim_start_matches("Confirm needed:").trim();
    let (first, rest) = desc.split_once('\n').unwrap_or((desc, ""));
    let mut s = if first.trim_end().ends_with('?') {
        // already a plain question; the recipient or amount line is read after it
        let mut q = crate::reply::clean_text(first.trim());
        let facts = rest.lines().map(|l| l.trim()).filter(|l| !l.is_empty()).map(|l| if l.starts_with("To:") || l.starts_with("Amount:") { l.replacen(":", "", 1) } else { l.to_string() }).collect::<Vec<_>>().join(". ");
        if !facts.is_empty() {
            q.push(' ');
            q.push_str(&facts);
            q.push('.');
        }
        q
    } else {
        let d = crate::reply::clean_text(first);
        format!("Should I {}?", d.trim_end_matches('.').to_lowercase_first())
    };
    if uncertain {
        s.push_str(" I'm not sure of the exact target, so please check the screen.");
    }
    if let Some(r) = remember {
        s.push_str(&format!(" If you allow it, I won't ask again to {r}."));
    }
    s
}

trait LowerFirst {
    fn to_lowercase_first(&self) -> String;
}
impl LowerFirst for str {
    fn to_lowercase_first(&self) -> String {
        let mut c = self.chars();
        match c.next() {
            Some(f) if self.chars().nth(1).map_or(true, |s| !s.is_uppercase()) => f.to_lowercase().collect::<String>() + c.as_str(),
            _ => self.to_string(),
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use PermAnswer::*;

    #[test]
    fn name_stripping() {
        assert_eq!(strip_name("Brian, open YouTube"), (true, "open YouTube".to_string()));
        assert_eq!(strip_name("Hey Bryan open gmail"), (true, "open gmail".to_string()));
        assert_eq!(strip_name("open youtube"), (false, "open youtube".to_string()));
    }

    #[test]
    fn allow_deny_phrases() {
        for t in ["allow", "Allow it", "okay, allow yourself", "yes", "Yeah", "go ahead", "Brian, allow", "yes, send it", "send it"] {
            assert_eq!(perm_answer(t, "send"), Allow, "{t}");
        }
        assert_eq!(perm_answer("yes, delete it", "send"), Unclear, "verb must match the pending action");
        for t in ["deny", "no", "no don't", "nope", "don't do that", "cancel"] {
            assert_eq!(perm_answer(t, "send"), Deny, "{t}");
        }
        for t in ["", "okay", "maybe", "open youtube and then allow", "allow it but no wait", "hmm let me think about this one", "yes and open gmail", "what"] {
            assert_ne!(perm_answer(t, "send"), Allow, "{t}");
        }
        assert_eq!(perm_answer("open gmail", "send"), Unclear);
    }

    #[test]
    fn finishing_lines_are_honest() {
        assert_eq!(finishing_line("x", 3, true, false), "Okay, I stopped.");
        assert_eq!(finishing_line("x", 3, false, true), "Okay, I didn't do that.");
        assert!(finishing_line("Opened Gmail", 2, false, false).starts_with("Opened Gmail"));
        let q = permission_question("Confirm needed: Send the email to Sam", Some("send in Gmail"), true);
        assert!(q.starts_with("Should I send the email to Sam?") && q.contains("won't ask again"), "{q}");
    }
}

#[cfg(test)]
mod card_words_tests {
    use super::*;

    #[test]
    fn natural_answers() {
        for t in ["Allow once.", "allow it once", "yes allow it", "I allow", "you can allow", "allow the permission", "allow allow", "please allow", "Um, allow it, please.", "allow it, allow it", "always allow", "alow", "a low", "aloud", "Allowed."] {
            assert_eq!(perm_answer(t, "delete"), PermAnswer::Allow, "{t}");
        }
        for t in ["deny it", "deny this", "I deny", "don't allow", "do not allow", "never allow it", "denny", "denied", "the nigh", "allow no don't"] {
            assert_eq!(perm_answer(t, "delete"), PermAnswer::Deny, "{t}");
        }
    }

    #[test]
    fn nothing_unclear_ever_allows() {
        for t in ["", "um", "hello", "okay", "once", "the gray one", "a low battery warning", "read it aloud", "am I allowed", "allow notifications from chrome", "allow once and open gmail", "open the allow list", "hello allow me to explain", "allow them", "low", "lower"] {
            assert_eq!(perm_answer(t, "delete"), PermAnswer::Unclear, "{t}");
        }
    }
}
