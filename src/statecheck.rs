//! A done that only says what was clicked is not a result. When the command asks for a state (turn on/off, enable,
//! disable), the element list shows whether it came true: a switch's toggle state, or the button that would still
//! offer the change ("Turn on sync" still there = not done). Pure functions, tested without a desktop.

/// One element as the check sees it.
#[derive(Clone, Debug)]
pub struct Seen {
    pub name: String,
    /// toggle state when the element has one: Some(true) = on
    pub toggle: Option<bool>,
}

/// What the command asks for: (wanted state on?, subject words), e.g. "turn on sync" -> (true, ["sync"]).
pub fn wanted_state(cmd: &str) -> Option<(bool, Vec<String>)> {
    let low: String = cmd.to_lowercase().chars().map(|c| if c.is_alphanumeric() || c == ' ' || c == '\'' { c } else { ' ' }).collect();
    let words: Vec<&str> = low.split_whitespace().collect();
    const STOP: &[&str] = &["and", "then", "in", "at", "for", "on", "off", "so", "to", "please", "now", "again", "of", "from", "when", "if"];
    const SKIP: &[&str] = &["the", "my", "a", "an", "this", "that", "it", "up", "option", "setting", "feature", "button", "switch", "toggle"];
    let take = |from: usize| -> Vec<String> {
        words[from..].iter().take_while(|w| !STOP.contains(*w)).filter(|w| !SKIP.contains(*w)).take(3).map(|w| w.to_string()).collect()
    };
    for (i, w) in words.iter().enumerate() {
        let want = match *w {
            "enable" | "activate" => Some(true),
            "disable" | "deactivate" => Some(false),
            "turn" | "switch" | "toggle" => match words.get(i + 1) {
                Some(&"on") => Some(true),
                Some(&"off") => Some(false),
                _ => None,
            },
            _ => None,
        };
        if let Some(on) = want {
            let from = if matches!(*w, "turn" | "switch" | "toggle") { i + 2 } else { i + 1 };
            let subj = take(from);
            if !subj.is_empty() {
                return Some((on, subj));
            }
        }
        // "turn sync on" / "switch notifications off"
        if matches!(*w, "turn" | "switch") {
            if let Some(end) = words[i + 1..].iter().take(4).position(|x| *x == "on" || *x == "off") {
                let on = words[i + 1 + end] == "on";
                let subj: Vec<String> = words[i + 1..i + 1 + end].iter().filter(|x| !SKIP.contains(*x)).map(|x| x.to_string()).collect();
                if !subj.is_empty() {
                    return Some((on, subj));
                }
            }
        }
    }
    None
}

/// None = the state is reached or cannot be told (accept the done); Some(text) = a PROBLEM line for the model.
pub fn state_problem(on: bool, subject: &[String], seen: &[Seen]) -> Option<String> {
    let has = |n: &str| subject.iter().all(|s| n.contains(s.as_str()));
    let subj = subject.join(" ");
    let mut proof = false;
    for e in seen {
        let n = e.name.to_lowercase();
        if !has(&n) {
            continue;
        }
        if let Some(t) = e.toggle {
            if t == on {
                proof = true;
            } else {
                return Some(problem(on, &subj, &format!("the switch '{}' still shows {}", e.name, if t { "On" } else { "Off" })));
            }
        }
        // a button or label that still offers the change, or states the old state
        let offers_change = if on { n.starts_with("turn on") || n.starts_with("enable") || n.starts_with("switch on") || n.starts_with("activate") } else { n.starts_with("turn off") || n.starts_with("disable") || n.starts_with("switch off") || n.starts_with("deactivate") };
        let says_old = if on { n.contains(" is off") || n.contains(" are off") || n.contains(" is disabled") || n.contains(" is paused") } else { n.contains(" is on") || n.contains(" are on") || n.contains(" is enabled") };
        let offers_back = if on { n.starts_with("turn off") || n.starts_with("disable") || n.starts_with("switch off") } else { n.starts_with("turn on") || n.starts_with("enable") || n.starts_with("switch on") };
        let says_new = if on { n.contains(" is on") || n.contains(" are on") || n.contains(" is enabled") } else { n.contains(" is off") || n.contains(" are off") || n.contains(" is disabled") };
        if offers_change || says_old {
            return Some(problem(on, &subj, &format!("'{}' is still on the page", e.name)));
        }
        if offers_back || says_new {
            proof = true;
        }
    }
    let _ = proof;
    None
}

fn problem(on: bool, subj: &str, why: &str) -> String {
    format!(
        "PROBLEM (detected by Brian): the command asks to turn {subj} {}, but {why}, so it did not take effect. Your last click did not do it; do something different (another button, a confirm step, the page's own settings) and call done only when the page shows the new state.",
        if on { "on" } else { "off" }
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn s(n: &str, t: Option<bool>) -> Seen {
        Seen { name: n.into(), toggle: t }
    }
    #[test]
    fn reads_the_wanted_state() {
        assert_eq!(wanted_state("turn on sync"), Some((true, vec!["sync".into()])));
        assert_eq!(wanted_state("Please turn off the notifications in Chrome"), Some((false, vec!["notifications".into()])));
        assert_eq!(wanted_state("turn sync on"), Some((true, vec!["sync".into()])));
        assert_eq!(wanted_state("enable dark mode and close it"), Some((true, vec!["dark".into(), "mode".into()])));
        assert_eq!(wanted_state("disable bluetooth"), Some((false, vec!["bluetooth".into()])));
        assert_eq!(wanted_state("open calculator"), None);
        assert_eq!(wanted_state("click the button"), None);
    }
    #[test]
    fn a_switch_in_the_wrong_state_is_a_problem() {
        let p = state_problem(true, &["sync".into()], &[s("Sync", Some(false))]);
        assert!(p.unwrap().starts_with("PROBLEM"));
        assert!(state_problem(true, &["sync".into()], &[s("Sync", Some(true))]).is_none());
        assert!(state_problem(false, &["sync".into()], &[s("Sync", Some(true))]).is_some());
    }
    #[test]
    fn the_button_that_still_offers_the_change_is_a_problem() {
        let p = state_problem(true, &["sync".into()], &[s("Turn on sync", None), s("Settings", None)]);
        assert!(p.is_some());
        assert!(state_problem(true, &["sync".into()], &[s("Turn off sync", None)]).is_none());
        assert!(state_problem(false, &["sync".into()], &[s("Turn on sync", None)]).is_none());
        assert!(state_problem(false, &["sync".into()], &[s("Turn off sync", None)]).is_some());
    }
    #[test]
    fn nothing_to_judge_accepts_the_done() {
        assert!(state_problem(true, &["sync".into()], &[s("Home", None)]).is_none());
        assert!(state_problem(true, &["sync".into()], &[]).is_none());
    }
    #[test]
    fn status_text_counts() {
        assert!(state_problem(true, &["sync".into()], &[s("Sync is off", None)]).is_some());
        assert!(state_problem(true, &["sync".into()], &[s("Sync is on", None)]).is_none());
    }
}
