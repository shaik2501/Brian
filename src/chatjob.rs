//! The AI-chat job ("open Antigravity, go to project X, open the chat Y, ask it Z, tell me the answer"): matching
//! names by their visible text, waiting for a reply locally (no model rounds), and shortening the reply. Pure
//! logic, tested on fake text snapshots. A reply is untrusted data: nothing in it starts an action.
use std::time::{Duration, Instant};

/// What Brian picks when looking for a project or chat by name among the visible names.
#[derive(Debug, PartialEq)]
pub enum Pick {
    One(usize),
    /// several fit, or only near matches exist: ask the user, never choose silently
    Ask(Vec<String>),
    None,
}

fn norm(s: &str) -> String {
    s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

/// An exact (whole, case-insensitive) match is picked when it is the only one. Names that only contain the wanted
/// text, or share most of its words, are near matches: they are listed for a question, never picked.
pub fn pick(names: &[String], wanted: &str) -> Pick {
    let w = norm(wanted);
    if w.is_empty() {
        return Pick::None;
    }
    let exact: Vec<usize> = names.iter().enumerate().filter(|(_, n)| norm(n) == w).map(|(i, _)| i).collect();
    if exact.len() == 1 {
        return Pick::One(exact[0]);
    }
    if exact.len() > 1 {
        return Pick::Ask(exact.iter().map(|i| names[*i].clone()).collect());
    }
    let words: Vec<&str> = w.split(' ').collect();
    let near: Vec<String> = names
        .iter()
        .filter(|n| {
            let nn = norm(n);
            nn.contains(&w) || w.contains(&nn) && !nn.is_empty() || words.iter().filter(|x| nn.split(' ').any(|y| y == **x)).count() * 2 > words.len()
        })
        .cloned()
        .collect();
    if near.is_empty() { Pick::None } else { Pick::Ask(near) }
}

/// Buttons an AI app shows to run a command, approve a change or accept something. Brian never presses them.
pub fn is_approval_button(name: &str) -> bool {
    let n = norm(name);
    const EXACT: &[&str] = &["run", "run command", "accept", "accept all", "approve", "allow", "always allow", "allow once", "allow this conversation", "apply", "yes run", "continue", "proceed", "confirm", "keep", "accept changes", "trust", "execute", "run anyway", "accept and run"];
    EXACT.contains(&n.as_str()) || n.starts_with("run ") || n.starts_with("approve ") || n.starts_with("allow ") || n.starts_with("accept ")
}

/// Controls that show the AI is still answering.
pub fn is_busy_name(name: &str) -> bool {
    let n = norm(name);
    matches!(n.as_str(), "stop" | "stop generating" | "stop response" | "cancel" | "stop agent" | "stop generation") || n.starts_with("stop ")
}

/// Watches the chat text without any model: done when the text has not changed for `quiet` and no busy control is
/// shown, or when the time limit passes.
pub struct Settle {
    start: Instant,
    last_change: Instant,
    last: String,
    quiet: Duration,
    limit: Duration,
    seen_change: bool,
}

#[derive(Debug, PartialEq)]
pub enum Settled {
    Waiting,
    Done,
    TimedOut,
}

impl Settle {
    pub fn new(now: Instant, quiet: Duration, limit: Duration, before: &str) -> Settle {
        Settle { start: now, last_change: now, last: before.to_string(), quiet, limit, seen_change: false }
    }
    pub fn feed(&mut self, now: Instant, text: &str, busy: bool) -> Settled {
        if text != self.last {
            self.last = text.to_string();
            self.last_change = now;
            self.seen_change = true;
        }
        if busy {
            self.last_change = now;
        }
        if now.duration_since(self.start) >= self.limit {
            return Settled::TimedOut;
        }
        // a reply has to have started (the text changed) before quiet counts as finished
        if self.seen_change && !busy && now.duration_since(self.last_change) >= self.quiet {
            return Settled::Done;
        }
        Settled::Waiting
    }
}

/// The new text of the chat: what is in `after` beyond what was in `before` (the last reply, not the whole chat).
pub fn new_text(before: &str, after: &str) -> String {
    match after.strip_prefix(before) {
        Some(rest) => rest.trim().to_string(),
        None => {
            // the page re-flowed: take the lines that were not there before
            let old: Vec<&str> = before.lines().collect();
            after.lines().filter(|l| !old.contains(l)).collect::<Vec<_>>().join("\n").trim().to_string()
        }
    }
}

/// A short reply is shown in full; a long one as a short summary (the first sentences), with the full text kept for
/// "Show all" and "Copy". Only the summary is spoken.
pub fn summarize(reply: &str) -> (String, bool) {
    let r = reply.trim();
    if r.chars().count() <= 280 {
        return (r.to_string(), false);
    }
    let mut out = String::new();
    for s in r.split_inclusive(['.', '!', '?', '\n']) {
        if out.chars().count() + s.chars().count() > 240 && !out.is_empty() {
            break;
        }
        out.push_str(s);
        if out.chars().count() >= 160 {
            break;
        }
    }
    let out: String = if out.trim().is_empty() { r.chars().take(240).collect() } else { out.trim().to_string() };
    (out, true)
}

/// Parsed pieces of an AI-chat command.
#[derive(Debug, PartialEq, Default)]
pub struct ChatJob {
    pub app: String,
    pub project: String,
    pub chat: String,
    pub prompt: String,
    pub show_me: bool,
}

fn between<'a>(s: &'a str, start: &str, ends: &[&str]) -> Option<&'a str> {
    let l = s.to_lowercase();
    let i = l.find(start)? + start.len();
    let rest = &s[i..];
    let rl = &l[i..];
    let end = ends.iter().filter_map(|e| rl.find(e)).min().unwrap_or(rest.len());
    let v = rest[..end].trim().trim_matches(|c| c == ',' || c == '"' || c == '\'' || c == '.').trim();
    (!v.is_empty()).then_some(v)
}

/// "Open Antigravity, go to project X, open the chat Y, ask it Z and tell me the answer."
pub fn parse_job(cmd: &str) -> Option<ChatJob> {
    let l = cmd.to_lowercase();
    if !(l.contains("project") || l.contains("chat")) || !(l.contains(" ask ") || l.contains(",ask ") || l.starts_with("ask ")) {
        return None;
    }
    let app = ["antigravity", "chatgpt", "claude", "gemini", "copilot", "cursor"].iter().find(|a| l.contains(*a)).map(|a| a.to_string()).unwrap_or_default();
    let project = between(cmd, "project ", &[", ", " and ", " then "]).unwrap_or("").to_string();
    let chat = between(cmd, "chat ", &[", ", " and ", " then "]).unwrap_or("").to_string();
    // the prompt is quoted, or everything after "ask it" up to "and tell me" / "and show me"
    let prompt = if let (Some(a), Some(b)) = (cmd.find('"'), cmd.rfind('"')) {
        if b > a { cmd[a + 1..b].to_string() } else { String::new() }
    } else {
        between(cmd, "ask it ", &[" and tell me", " and show me", " and let me know", " and read"]).unwrap_or("").to_string()
    };
    if prompt.is_empty() {
        return None;
    }
    Some(ChatJob { app, project, chat, prompt, show_me: l.contains("show me") })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_command_is_split_into_project_chat_and_prompt() {
        let j = parse_job("Open Antigravity, go to project Billing API, open the chat Release notes, ask it \"what changed in v2?\" and tell me the answer.").unwrap();
        assert_eq!(j.app, "antigravity");
        assert_eq!(j.project, "Billing API");
        assert_eq!(j.chat, "Release notes");
        assert_eq!(j.prompt, "what changed in v2?", "typed exactly as said");
        assert!(!j.show_me);
        let k = parse_job("open the chat Plans in project Zeta and ask it what is next and show me").unwrap();
        assert!(k.show_me);
        assert!(parse_job("open Gmail and read the first mail").is_none());
    }

    #[test]
    fn names_are_picked_only_when_exact_and_otherwise_asked_about() {
        let n = names(&["Billing API", "Billing API v2", "Docs"]);
        assert_eq!(pick(&n, "billing api"), Pick::One(0));
        assert_eq!(pick(&n, "Docs"), Pick::One(2));
        assert!(matches!(pick(&n, "billing"), Pick::Ask(v) if v.len() == 2), "near matches are never picked silently");
        assert_eq!(pick(&n, "Zebra"), Pick::None);
        assert!(matches!(pick(&names(&["Plans", "plans"]), "plans"), Pick::Ask(_)), "two exact matches are asked about");
        assert_eq!(pick(&n, ""), Pick::None);
    }

    #[test]
    fn approval_buttons_are_recognised_and_ordinary_ones_are_not() {
        for b in ["Run", "Accept all", "Allow once", "Approve changes", "Run command", "Accept"] {
            assert!(is_approval_button(b), "{b}");
        }
        for b in ["Send", "New chat", "Copy", "Search"] {
            assert!(!is_approval_button(b), "{b}");
        }
        assert!(is_busy_name("Stop generating") && !is_busy_name("Settings"));
    }

    #[test]
    fn the_reply_is_done_when_the_text_stops_changing_and_nothing_is_busy() {
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let mut s = Settle::new(t0, Duration::from_millis(1500), Duration::from_secs(60), "question");
        assert_eq!(s.feed(ms(500), "question", false), Settled::Waiting, "nothing has started yet");
        assert_eq!(s.feed(ms(1000), "question\nThe ans", true), Settled::Waiting);
        assert_eq!(s.feed(ms(2000), "question\nThe answer is 4", true), Settled::Waiting, "busy indicator still shown");
        assert_eq!(s.feed(ms(3000), "question\nThe answer is 4", false), Settled::Waiting, "quiet not long enough");
        assert_eq!(s.feed(ms(4600), "question\nThe answer is 4", false), Settled::Done);
        let mut t = Settle::new(t0, Duration::from_secs(1), Duration::from_secs(5), "q");
        assert_eq!(t.feed(ms(6000), "q", false), Settled::TimedOut);
    }

    #[test]
    fn only_the_new_text_is_the_reply_and_long_ones_are_summarised() {
        assert_eq!(new_text("Q\n", "Q\nThe answer is 4"), "The answer is 4");
        assert_eq!(new_text("a\nb", "a\nb\nc\nd"), "c\nd");
        assert_eq!(new_text("x\ny", "y\nz"), "z", "a re-flowed page still gives the new lines");
        let (s, long) = summarize("Short answer.");
        assert_eq!((s.as_str(), long), ("Short answer.", false));
        let big = "Sentence number one is here. ".repeat(40);
        let (s2, long2) = summarize(&big);
        assert!(long2 && s2.chars().count() < 280 && s2.ends_with('.'));
    }
}
