//! What the last real check of each setup step found, and when: a small file beside brian.exe. It holds a result
//! word and a time, nothing else (no key, nothing said). A stored result is history, never proof.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

const FILE: &str = "setup-record.toml";

/// The rows of the Setup page, in order: record id and name.
pub const ROWS: [(&str, &str); 6] = [("key", "Gemini key"), ("speech", "Speech"), ("microphone", "Microphone"), ("hands-free", "Hands-free"), ("search", "Faster file search"), ("memory", "Better memory")];

pub const OK: &str = "ok";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Entry {
    pub result: String,
    pub at: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Record(pub BTreeMap<String, Entry>);

impl Record {
    pub fn load(dir: &Path) -> Record {
        std::fs::read_to_string(dir.join(FILE)).ok().and_then(|t| toml::from_str(&t).ok()).unwrap_or_default()
    }
    pub fn set(&mut self, dir: &Path, id: &str, result: &str) {
        self.0.insert(id.to_string(), Entry { result: result.to_string(), at: now() });
        if let Ok(t) = toml::to_string(self) {
            let _ = std::fs::write(dir.join(FILE), t);
        }
    }
    /// Drop what is known about a step, when it no longer says anything about what is in use.
    pub fn forget(&mut self, dir: &Path, id: &str) {
        if self.0.remove(id).is_some() {
            if let Ok(t) = toml::to_string(self) {
                let _ = std::fs::write(dir.join(FILE), t);
            }
        }
    }
    pub fn get(&self, id: &str) -> Option<&Entry> {
        self.0.get(id)
    }
}

/// Local time, such as "24 Dec 2026, 14:05".
pub fn now() -> String {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    let month = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][(t.wMonth.clamp(1, 12) - 1) as usize];
    format!("{} {month} {}, {:02}:{:02}", t.wDay, t.wYear, t.wHour, t.wMinute)
}

/// The plain reason behind a result word.
pub fn reason(result: &str) -> &'static str {
    match result {
        "limit" => "the free limit was used up",
        "wrong-key" => "Google did not accept the key",
        "no-internet" => "Google could not be reached",
        "not-allowed" => "the key may not be used here",
        "model" => "the chosen model is not available to the key",
        "timeout" => "the check took too long",
        "busy" => "Google's servers were busy",
        "missing" => "a file it needs is missing",
        "runtime" => "Windows is missing the Microsoft Visual C++ runtime",
        "stopped" => "the speech program stopped",
        "no-answer" => "the speech program did not answer",
        "load-failed" => "the voice detector did not load",
        "voice-failed" => "the voice engine did not make a sound",
        "blocked" => "Windows is blocking the microphone",
        "silence" => "only silence was heard",
        "no-microphone" => "no microphone was found",
        "not-answering" => "it did not answer",
        "slow" => "Google was slow",
        "not-installed" => "Ollama is not installed",
        "not-started" => "Ollama did not start",
        "no-model" => "the memory model is missing",
        _ => "the last check failed",
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Working,
    /// working, with something worth saying about the last check
    Noted(&'static str),
    NotChecked,
    NotSetUp,
    Attention(&'static str),
}

impl State {
    pub fn words(&self) -> String {
        match self {
            State::Working => "Working".into(),
            State::Noted(n) => format!("Working. At the last check {n}."),
            State::NotChecked => "Not checked yet".into(),
            State::NotSetUp => "Not set up".into(),
            State::Attention(r) => format!("Needs attention: {r}"),
        }
    }
}

/// A check that passed, with or without a note.
pub fn passed(result: &str) -> bool {
    matches!(result, OK | "limit" | "slow")
}

/// `present` is the cheap look made now (files, a saved key); None when only a real check can tell.
/// `later` is a step left for later; `finished` is a computer whose setup is done.
pub fn state(entry: Option<&Entry>, present: Option<bool>, later: bool, finished: bool) -> State {
    match entry {
        Some(e) if present == Some(false) => {
            if passed(&e.result) {
                State::Attention("what it needs is no longer there")
            } else if later {
                State::NotSetUp
            } else {
                State::Attention(reason(&e.result))
            }
        }
        Some(e) if e.result == OK => State::Working,
        Some(e) if passed(&e.result) => State::Noted(reason(&e.result)),
        // optional and never set up: nothing to complain about
        Some(e) if e.result == "not-set-up" => State::NotSetUp,
        Some(e) => State::Attention(reason(&e.result)),
        None if later => State::NotSetUp,
        None => match present {
            Some(true) => State::NotChecked,
            Some(false) => State::NotSetUp,
            None if finished => State::NotChecked,
            None => State::NotSetUp,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(r: &str) -> Entry {
        Entry { result: r.into(), at: "24 Dec 2026, 14:05".into() }
    }

    #[test]
    fn a_slow_or_limited_check_is_working_with_a_note_and_an_unused_extra_is_not_set_up() {
        for r in ["limit", "slow"] {
            let s = state(Some(&entry(r)), Some(true), false, true);
            assert!(s.words().starts_with("Working. At the last check "), "{}", s.words());
        }
        assert_eq!(state(Some(&entry("not-set-up")), None, false, true), State::NotSetUp);
        assert_eq!(state(Some(&entry("not-started")), None, false, true), State::Attention("Ollama did not start"));
    }

    #[test]
    fn a_record_survives_a_restart() {
        let d = std::env::temp_dir().join(format!("brian-record-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let mut r = Record::default();
        r.set(&d, "key", OK);
        r.set(&d, "speech", "runtime");
        let again = Record::load(&d);
        assert_eq!(again, r);
        assert!(again.get("key").unwrap().at.contains(", "), "a date and a time");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn an_existing_user_is_not_told_that_things_are_not_set_up() {
        assert_eq!(state(None, Some(true), false, true), State::NotChecked);
        assert_eq!(state(None, None, false, true), State::NotChecked);
        assert_eq!(state(None, Some(false), false, true), State::NotSetUp);
        assert_eq!(state(None, Some(false), true, true), State::NotSetUp);
    }

    #[test]
    fn something_that_worked_and_is_gone_needs_attention() {
        assert!(matches!(state(Some(&entry(OK)), Some(false), false, true), State::Attention(_)));
        assert_eq!(state(Some(&entry(OK)), Some(true), false, true), State::Working);
        assert_eq!(state(Some(&entry("silence")), Some(true), false, true), State::Attention("only silence was heard"));
    }
}
