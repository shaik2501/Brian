//! The activity history: one line per job, built in code from the step log and the end of the job. It never calls
//! a model. Secrets are redacted with the memory module's filter; there are no screenshots.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: u64,
    pub ts: i64,
    pub command: String,
    pub app: String,
    pub window: String,
    /// Done, Stopped, Denied or Failed
    pub outcome: String,
    pub steps: u32,
    pub secs: u32,
    /// Gemini, Local or Gemini + local
    pub engine: String,
    pub tokens: u64,
    pub actions: Vec<String>,
    /// the paired phone that gave the command (empty = given at this computer)
    #[serde(default)]
    pub device: String,
}

pub fn clean(s: &str, max: usize) -> String {
    let r = crate::memory::secrets::redact(s);
    r.chars().filter(|c| !c.is_control()).take(max).collect()
}

/// A short list of what was done, in plain words (the step labels), without repeats of the same line.
pub fn summarize_actions(steps: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for s in steps {
        let t = clean(s.trim(), 120);
        if t.is_empty() || out.last() == Some(&t) {
            continue;
        }
        out.push(t);
        if out.len() >= 12 {
            break;
        }
    }
    out
}

pub fn path() -> PathBuf {
    let mut p = crate::settings::Settings::path();
    p.set_file_name("history.jsonl");
    p
}

pub fn load() -> Vec<Entry> {
    let mut v: Vec<Entry> = Vec::new();
    if let Ok(t) = std::fs::read_to_string(path()) {
        for l in t.lines() {
            if let Ok(e) = serde_json::from_str::<Entry>(l) {
                v.push(e);
            }
        }
    }
    v
}

pub fn write_all(v: &[Entry]) {
    let t: String = v.iter().filter_map(|e| serde_json::to_string(e).ok()).map(|l| l + "\n").collect();
    let _ = std::fs::write(path(), t);
}

pub fn append(mut e: Entry) {
    use std::io::Write;
    let all = load();
    e.id = all.iter().map(|x| x.id).max().unwrap_or(0) + 1;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path()) {
        let _ = writeln!(f, "{}", serde_json::to_string(&e).unwrap_or_default());
    }
}

pub fn delete(id: u64) {
    let v: Vec<Entry> = load().into_iter().filter(|e| e.id != id).collect();
    write_all(&v);
}

pub fn delete_all() {
    write_all(&[]);
}

/// Search words (all must appear) and an outcome filter ("" = all).
pub fn filter<'a>(v: &'a [Entry], q: &str, outcome: &str) -> Vec<&'a Entry> {
    let words: Vec<String> = q.to_lowercase().split_whitespace().map(String::from).collect();
    v.iter()
        .rev()
        .filter(|e| outcome.is_empty() || e.outcome.eq_ignore_ascii_case(outcome))
        .filter(|e| {
            let hay = format!("{} {} {} {} {}", e.command, e.app, e.window, e.outcome, e.actions.join(" ")).to_lowercase();
            words.iter().all(|w| hay.contains(w))
        })
        .collect()
}

/// A readable date and time (local) for an entry.
pub fn when(ts: i64, tz_min: i32) -> String {
    let day = crate::usage::day_key(ts, tz_min);
    let s = (ts + tz_min as i64 * 60).rem_euclid(86400);
    format!("{day} {:02}:{:02}", s / 3600, (s % 3600) / 60)
}

/// The list as markdown ("md") or plain text.
pub fn export(v: &[&Entry], markdown: bool, tz_min: i32) -> String {
    let mut s = String::new();
    if markdown {
        s.push_str("# Brian activity\n\n");
    }
    for e in v {
        if markdown {
            s.push_str(&format!("## {}: {}\n\n- Result: {} ({}, {} s)\n- App: {}{}\n- Engine: {}, tokens: {}\n", when(e.ts, tz_min), e.command, e.outcome, crate::pages::plural(e.steps as u64, "step"), e.secs, e.app, if e.window.is_empty() { String::new() } else { format!(" - {}", e.window) }, e.engine, e.tokens));
            for a in &e.actions {
                s.push_str(&format!("  - {a}\n"));
            }
            s.push('\n');
        } else {
            s.push_str(&format!("{}  {}  [{}]  {}, {} s, {}, {}\n", when(e.ts, tz_min), e.command, e.outcome, crate::pages::plural(e.steps as u64, "step"), e.secs, e.engine, crate::pages::plural(e.tokens, "token")));
            for a in &e.actions {
                s.push_str(&format!("    - {a}\n"));
            }
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(id: u64, cmd: &str, out: &str) -> Entry {
        Entry { id, ts: 1_766_400_000 + id as i64, command: cmd.into(), app: "chrome.exe".into(), window: "Lofi - YouTube".into(), outcome: out.into(), steps: 3, secs: 12, engine: "Gemini".into(), tokens: 4200, device: String::new(), actions: vec!["Opened Chrome".into(), "Typed 'lofi'".into(), "Pressed Enter".into()] }
    }

    #[test]
    fn search_filter_and_export() {
        let v = vec![e(1, "play lofi", "Done"), e(2, "open mail", "Stopped"), e(3, "send hello", "Denied")];
        assert_eq!(filter(&v, "play", "").len(), 1);
        assert_eq!(filter(&v, "", "stopped").len(), 1);
        assert_eq!(filter(&v, "typed enter", "").len(), 3, "the actions are searchable too");
        assert_eq!(filter(&v, "", "")[0].id, 3, "newest first");
        let all: Vec<&Entry> = v.iter().collect();
        let md = export(&all, true, 0);
        assert!(md.starts_with("# Brian activity") && md.contains("Typed 'lofi'") && md.contains("Gemini, tokens: 4200"));
        let txt = export(&all, false, 0);
        assert!(txt.contains("[Done]") && txt.contains("12 s") && txt.contains("3 steps"));
    }

    #[test]
    fn secrets_are_redacted_and_actions_are_short() {
        let c = clean("my card is 4111 1111 1111 1111 ok", 200);
        assert!(!c.contains("4111 1111 1111 1111"), "{c}");
        let acts = summarize_actions(&["Opened Chrome".into(), "Opened Chrome".into(), "".into(), "Typed 'x'".into()]);
        assert_eq!(acts, vec!["Opened Chrome", "Typed 'x'"]);
        let many: Vec<String> = (0..30).map(|i| format!("step {i}")).collect();
        assert_eq!(summarize_actions(&many).len(), 12);
    }

    #[test]
    fn dates_read_well() {
        assert_eq!(when(1_766_447_999, 120), "2025-12-23 01:59");
    }
}
