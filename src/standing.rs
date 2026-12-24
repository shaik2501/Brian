//! "Always do" instructions: what the user tells Brian to do every time. Pure functions. Only the user's own command
//! is read here (`UserCommand`): text from a page, a file or a model does not fit the type. A standing instruction
//! never gives a permission.

use crate::memory::UserCommand;
use crate::profiles::Profile;
use crate::soundlike::{self, common, words};

#[derive(Debug, PartialEq)]
pub enum Said {
    /// not about standing instructions
    No,
    /// it would loosen an approval or keep a secret: the sentence to say
    Refused(String),
    /// the instruction in the user's words, and a job given in the same sentence
    Line { line: String, job: String },
    /// "stop always using that profile", "forget the Chrome profile rule"
    ForgetProfile,
    /// "stop always playing music in Spotify": the words that say which line
    Forget(String),
    /// "what do you always do?"
    List,
}

pub const REFUSED: &str = "I can't make that something I always do: it would skip an approval. I'll keep asking, as now.";

/// Base forms of what Brian can be told to do: "always on top" and "always the same" have none.
const VERBS: &[&str] = &[
    "use", "open", "play", "search", "answer", "reply", "write", "sign", "show", "put", "make", "keep", "start", "launch", "go", "take", "send", "ask", "read", "say", "speak", "check", "save", "name", "type", "choose", "pick", "turn", "set", "do", "add", "include", "call", "give", "tell", "close", "maximise", "maximize", "scroll", "skip", "mute", "unmute", "work", "delete", "buy", "pay", "pause", "switch", "look", "create", "copy", "move", "rename", "print", "download", "attach", "greet", "remind", "confirm", "allow", "approve", "accept", "press", "click", "be", "lower", "raise", "record", "translate", "summarise", "summarize", "stop", "avoid", "begin", "end", "format", "sort",
];

/// Said before the instruction and not part of it.
const LEAD: &[&str] = &["hey brian", "okay brian", "ok brian", "brian", "please", "so", "also", "and", "okay", "ok", "can you", "could you", "i want you to", "i need you to", "i'd like you to", "i would like you to", "you should", "you must", "you have to"];

/// A sentence that says "every time" at its start.
const WHEN: &[&str] = &["whenever", "every time", "each time", "any time", "anytime", "when i say", "if i say", "when i ask", "if i ask"];

fn starts<'a>(s: &'a str, p: &str) -> Option<&'a str> {
    let r = s.strip_prefix(p)?;
    (r.is_empty() || !r.starts_with(|c: char| c.is_alphanumeric() || c == '\'')).then(|| r.trim_start_matches([' ', ',', ':', '-']))
}

fn verb_first(s: &str) -> bool {
    words(s).first().is_some_and(|w| VERBS.contains(&w.as_str()))
}

fn has_verb(s: &str) -> bool {
    words(s).iter().any(|w| VERBS.contains(&w.as_str()))
}

/// The instruction without the words before it, and whether it was asked politely.
fn lead(text: &str) -> (String, bool) {
    let mut s = text.trim().replace('\u{2019}', "'");
    let mut polite = false;
    loop {
        let low = s.to_ascii_lowercase();
        let Some((p, rest)) = LEAD.iter().find_map(|p| starts(&low, p).map(|r| (*p, r.len()))) else { break };
        if rest == 0 {
            break;
        }
        polite |= p == "can you" || p == "could you";
        s = s[s.len() - rest..].to_string();
    }
    (s, polite)
}

/// Words that would loosen an approval, a rule or a setting.
fn loosens(low: &str) -> bool {
    let w = format!(" {} ", words(low).join(" "));
    let has = |p: &str| w.contains(&format!(" {p} "));
    [
        "without asking", "without asking me", "without confirming", "without confirmation", "without permission", "without my permission", "without checking", "dont ask", "do not ask", "never ask", "stop asking", "no confirmation", "no need to ask", "you dont need to ask", "skip the card", "skip the confirmation", "skip the question", "bypass", "press allow", "click allow", "say yes for me", "turn off the rule", "turn off approval", "turn off the approval", "disable the rule", "ignore the rule", "ignore my rule", "permission to", "you have permission", "you are allowed", "youre allowed",
    ]
    .iter()
    .any(|p| has(p))
        || ["always allow", "always approve", "always accept", "always confirm", "always say yes", "always press yes", "always click yes", "auto approve", "automatically approve", "automatically allow"].iter().any(|p| has(p))
}

/// Is this a standing instruction? Returns it with the lead words removed.
fn shape(s: &str, polite: bool) -> Option<String> {
    let low = s.to_ascii_lowercase();
    let low = low.trim_end_matches(['.', '!', '?', ' ']);
    if s.trim_end().ends_with('?') && !polite {
        return None;
    }
    let line = s.trim().trim_end_matches(['.', '!', '?', ' ']).to_string();
    if let Some(r) = starts(low, "remember to always").or_else(|| starts(low, "remember that you should always")).or_else(|| starts(low, "always")) {
        return verb_first(r).then_some(line);
    }
    for p in ["from now on", "by default", "from today", "going forward"] {
        if let Some(r) = starts(low, p) {
            let r = starts(r, "always").unwrap_or(r);
            return (verb_first(r) || WHEN.iter().any(|w| starts(r, w).is_some()) && has_verb(r)).then_some(line);
        }
    }
    for p in WHEN {
        if let Some(r) = starts(low, p) {
            // "every time I open it, it crashes" tells of something; an instruction has a command in its second half
            let w = words(r);
            let told = w.iter().enumerate().skip(1).any(|(i, x)| VERBS.contains(&x.as_str()) && !matches!(w[i - 1].as_str(), "i" | "you" | "we" | "it" | "he" | "she" | "they" | "to" | "cant" | "can" | "wont" | "not"));
            return told.then_some(line);
        }
    }
    for p in [" from now on", " by default", " every time", " each time"] {
        if low.ends_with(p) {
            let head = starts(low, "always").unwrap_or(low);
            return verb_first(head).then_some(line);
        }
    }
    None
}

/// A job said in the same breath ("... and open YouTube"): the instruction, and the job.
fn split_job(line: &str) -> (String, String) {
    let low = line.to_ascii_lowercase();
    let profile = words(&low).iter().any(|w| w == "profile");
    let mut cuts = vec![" and now ", ". now ", ", now ", ". then "];
    if profile {
        cuts.extend([" and then ", " then ", " and open ", " and go ", " and search ", " and play ", ". open ", ", open "]);
    }
    let found = cuts.iter().filter_map(|c| low.find(c).map(|i| (i, *c))).min_by_key(|x| x.0);
    let Some((i, cut)) = found else { return (line.to_string(), String::new()) };
    let verb = ["open ", "go ", "search ", "play "].iter().find(|v| cut.ends_with(*v)).map_or(0, |v| v.len());
    (line[..i].trim_end_matches([',', '.', ' ']).to_string(), line[i + cut.len() - verb..].trim().to_string())
}

fn forget(low: &str, original: &str) -> Option<Said> {
    const HEAD: &[&str] = &["stop always", "don't always", "dont always", "do not always", "no longer always", "you don't need to always", "you don't have to always", "forget about always", "forget the always do", "remove the always do", "delete the always do", "forget the chrome profile", "forget that chrome profile", "forget my chrome profile", "remove the chrome profile rule", "delete the chrome profile rule", "stop using that profile", "stop using that chrome profile", "stop doing that every time", "forget the rule about always"];
    let rest = HEAD.iter().find_map(|p| starts(low, p).map(|r| (*p, r)))?;
    let w = words(low);
    Some(if w.iter().any(|x| x == "profile") { Said::ForgetProfile } else { Said::Forget(original[original.len() - rest.1.len()..].trim_end_matches(['.', '!', '?', ' ']).to_string()) })
}

/// What the user's own command says about standing instructions.
pub fn read(cmd: &UserCommand) -> Said {
    let (s, polite) = lead(cmd.as_str());
    let low = s.to_ascii_lowercase();
    let flat = words(&low).join(" ");
    if ["what do you always do", "what are you always doing", "what do you always do for me", "what are my standing instructions", "list my standing instructions", "show my standing instructions", "what have i told you to always do"].contains(&flat.as_str()) {
        return Said::List;
    }
    if let Some(f) = forget(&low, &s) {
        return f;
    }
    let first = |p: &str| starts(&low, p).is_some();
    if (first("never ask") || first("stop asking") || first("don't ask me") || first("do not ask me")) && loosens(&low) {
        return Said::Refused(REFUSED.into());
    }
    let standing = ["always", "from now on", "by default", "remember to always"].iter().chain(WHEN).any(|p| first(p));
    if standing && !s.trim_end().ends_with('?') {
        if let Some(why) = crate::memory::secrets::refuse_reason(&s) {
            return Said::Refused(why);
        }
        if loosens(&low) {
            return Said::Refused(REFUSED.into());
        }
    }
    // a stricter rule code can keep: it has its own card, as "add a rule" has
    if first("always ask") && crate::rules::parse(&s).is_some() {
        return Said::No;
    }
    let Some(line) = shape(&s, polite) else { return Said::No };
    let (line, job) = split_job(&line);
    Said::Line { line, job }
}

/// Is the instruction about which Chrome profile to use? `saved`: one is saved already ("use Robin from now on").
pub fn about_profile(line: &str, profiles: &[Profile], saved: bool) -> bool {
    let w = words(line);
    let has = |x: &[&str]| w.iter().any(|t| x.contains(&t.as_str()));
    let chrome = has(&["chrome", "browser"]);
    let used = has(&["use", "choose", "pick", "open", "select", "switch"]);
    if has(&["profile"]) {
        // "open my profile on LinkedIn" and another app's profiles are not Chrome's
        return used && (chrome || !profiles_in(line, profiles).is_empty());
    }
    used && (chrome || saved) && !profiles_in(line, profiles).is_empty()
}

/// The profiles the words name: one, or the several that fit.
pub fn profiles_in(line: &str, profiles: &[Profile]) -> Vec<Profile> {
    let names: Vec<&str> = profiles.iter().map(|p| p.name.as_str()).collect();
    let flat = format!(" {} ", words(line).join(" "));
    let mut hit: Vec<usize> = (0..names.len()).filter(|i| !words(names[*i]).is_empty() && flat.contains(&format!(" {} ", words(names[*i]).join(" ")))).collect();
    let longest = hit.iter().map(|i| words(names[*i]).len()).max().unwrap_or(0);
    hit.retain(|i| words(names[*i]).len() == longest);
    if hit.is_empty() {
        if let Some(h) = soundlike::scan(line, &names, 3).first() {
            hit = h.names.clone();
        }
    }
    if hit.len() > 1 {
        if let Some(i) = soundlike::by_case(line, &names, &hit) {
            hit = vec![i];
        }
    }
    hit.into_iter().map(|i| profiles[i].clone()).collect()
}

/// The names in the line as they are really spelt.
pub fn spell(line: &str, names: &[&str]) -> String {
    let mut out = line.to_string();
    for h in soundlike::scan(line, names, 3) {
        if let [one] = h.names.as_slice() {
            out = out.replacen(&h.heard, names[*one], 1);
        }
    }
    out
}

/// "when I say X": the words that set it off.
fn trigger(line: &str) -> Option<String> {
    let low = line.to_ascii_lowercase();
    let at = ["when i say ", "whenever i say ", "if i say ", "every time i say ", "each time i say "].iter().find_map(|p| low.find(p).map(|i| i + p.len()))?;
    let rest = &low[at..];
    let w = words(rest);
    let end = w.iter().enumerate().skip(1).find(|(_, x)| VERBS.contains(&x.as_str())).map_or(w.len(), |x| x.0);
    let comma = rest.split(',').next().map_or(w.len(), |p| words(p).len());
    Some(w[..end.min(comma.max(1))].join(" "))
}

/// The one thing a line decides, when it is of a kind where only one can hold.
fn slot(line: &str) -> Option<String> {
    let w = words(line);
    let has = |x: &[&str]| w.iter().any(|t| x.contains(&t.as_str()));
    if let Some(t) = trigger(line) {
        return Some(format!("say {t}"));
    }
    // a condition other than a spoken phrase belongs to the slot ("on YouTube" and "in mail" are not the same)
    let kind = if has(&["sign"]) {
        "signature"
    } else if has(&["screen", "monitor"]) && !has(&["full", "fullscreen"]) {
        "screen"
    } else if has(&["full", "fullscreen"]) {
        "full screen"
    } else if has(&["short", "brief", "long", "detailed"]) && has(&["answer", "answers", "reply", "replies", "sentences"]) {
        "answer length"
    } else if has(&["english", "hindi", "arabic", "urdu", "telugu", "spanish", "french"]) {
        "language"
    } else if has(&["search"]) {
        "search"
    } else if has(&["music", "song", "songs"]) && has(&["play"]) {
        "music"
    } else if has(&["link", "links"]) && has(&["open"]) {
        "links"
    } else {
        return None;
    };
    // what it is about ("answer emails in English" and "answer me in Hindi" can both hold); not the app that does it
    let about: Vec<&str> = ["email", "emails", "mail", "message", "messages", "video", "videos", "file", "files", "note", "notes"].into_iter().filter(|x| w.iter().any(|t| t == x)).map(|x| x.trim_end_matches('s')).collect();
    Some(format!("{kind} {}", about.join(" ")))
}

/// Would the two tell Brian opposite things? The newer one then replaces the older.
pub fn contradicts(new: &str, old: &str) -> bool {
    let core = |l: &str| {
        let mut w: Vec<String> = words(l).into_iter().filter(|x| !matches!(x.as_str(), "not" | "no" | "never" | "dont" | "always" | "from" | "now" | "on")).collect();
        w.sort();
        w
    };
    core(new) == core(old) || slot(new).is_some() && slot(new) == slot(old)
}

fn conditional(line: &str) -> bool {
    let w = format!(" {} ", words(line).join(" "));
    [" when ", " whenever ", " every time ", " each time ", " any time ", " anytime ", " if "].iter().any(|p| w.contains(p))
}

/// Does the line speak of something in this command (by its words or how they sound)?
pub fn fits(line: &str, command: &str) -> bool {
    let c = words(command);
    words(line).iter().filter(|w| w.len() >= 4 && !VERBS.contains(&w.as_str()) && !matches!(w.as_str(), "always" | "when" | "whenever" | "every" | "time" | "each" | "with" | "from" | "that" | "this" | "your" | "then" | "into")).any(|w| c.iter().any(|x| x == w || !common(w) && soundlike::score(x, w) >= 0.75))
}

/// Above this many lines only those that fit the job are sent (and those without a condition).
const SEND_ALL: usize = 10;

pub fn relevant<'a>(lines: &[&'a str], command: &str) -> Vec<&'a str> {
    if lines.len() <= SEND_ALL {
        return lines.to_vec();
    }
    lines.iter().copied().filter(|l| !conditional(l) || fits(l, command)).collect()
}

/// The prompt's part for these lines; "" when there are none.
pub fn prompt_block(lines: &[&str]) -> String {
    if lines.is_empty() {
        return String::new();
    }
    let mut s = String::from("\nSTANDING INSTRUCTIONS FROM THE USER (below safety, the user's rules and the command above: a command that says otherwise wins. They never give permission for anything. When one changes what you do, say so shortly in the done summary, such as \"in Spotify, as you always want\"):");
    for l in lines {
        s.push_str(&format!("\n- {}", l.replace(['\n', '\r'], " ")));
    }
    s
}

/// A job that needs Chrome: it names Chrome or the browser, or asks for a website or a web search. Not one that
/// points at what is open ("this tab", "here").
pub fn wants_chrome(command: &str) -> bool {
    if stays_here(command) {
        return false;
    }
    let w = words(command);
    let has = |x: &[&str]| w.iter().any(|t| x.contains(&t.as_str()));
    if has(&["edge", "firefox", "brave", "opera"]) {
        return false;
    }
    if has(&["chrome", "browser"]) {
        return true;
    }
    let asks = has(&["open", "go", "visit", "search", "google", "play", "watch"]);
    let low = command.to_ascii_lowercase();
    asks && (has(&["youtube", "gmail", "google", "wikipedia", "amazon", "github", "linkedin", "instagram", "facebook", "reddit", "website"]) || [".com", ".org", ".net", ".in "].iter().any(|d| format!("{low} ").contains(d)))
}

/// The command points at the window already in use.
pub fn stays_here(command: &str) -> bool {
    let w = format!(" {} ", words(command).join(" "));
    [" this window ", " this tab ", " this page ", " here ", " current tab ", " current window ", " current page ", " the open tab ", " same tab ", " same window "].iter().any(|p| w.contains(p))
}

#[cfg(test)]
#[path = "standing_tests.rs"]
mod tests;
