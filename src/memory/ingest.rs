//! Stage 1, ingestion: the only way text gets into memory.
//! Only typed events are accepted. Redaction, secret checks and source tagging happen here, before any other stage
//! sees the text. Creating, changing or deleting facts and how-tos needs a `UserSource`, which only the user's own
//! command text (`UserCommand`) or a click on the Memory page (`UiAction`) can be. Text from the screen, a web page,
//! a file or the model is a plain `&str`/`String` and does not fit.

use super::secrets::{redact, refuse_reason};
use super::text::{host_only, replace_quoted, sanitize, strip_controls, urls_to_hosts};
use super::types::*;

mod sealed {
    pub trait Sealed {}
}

/// Marks who may create, change or delete facts and how-tos. Sealed: nothing outside this module can implement it.
///
/// ```
/// use brian_memory::memory::{UserCommand, UserSource};
/// fn takes(_: &impl UserSource) {}
/// takes(&UserCommand::from_user_text("remember that I like tea"));
/// ```
///
/// Text from the screen, a page or the model is just a string and is refused by the compiler:
///
/// ```compile_fail
/// use brian_memory::memory::UserSource;
/// fn takes(_: &impl UserSource) {}
/// takes(&"text read from a web page".to_string());
/// ```
pub trait UserSource: sealed::Sealed {}

/// What the user said or typed to Brian (the transcript of their voice command or their typed command).
/// Construct it ONLY where the user's own command enters Brian.
#[derive(Clone)]
pub struct UserCommand {
    text: String,
}

impl UserCommand {
    pub fn from_user_text(text: &str) -> UserCommand {
        UserCommand { text: strip_controls(text, 600) }
    }
    pub fn as_str(&self) -> &str {
        &self.text
    }
}
impl std::fmt::Debug for UserCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "UserCommand(len {})", self.text.len())
    }
}
impl sealed::Sealed for UserCommand {}
impl UserSource for UserCommand {}

/// A click or edit on Settings > Memory. Construct it only in the handlers of that page.
#[derive(Clone, Copy, Debug)]
pub struct UiAction(());

impl UiAction {
    pub fn from_memory_page() -> UiAction {
        UiAction(())
    }
}
impl sealed::Sealed for UiAction {}
impl UserSource for UiAction {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// "Right now"
    Short,
    /// "Facts" (graph edges)
    Facts,
    /// "How-tos"
    HowTos,
    /// "What we did"
    Episodes,
}

/// One finished job, as agent.rs knows it.
#[derive(Clone, Debug)]
pub struct JobFinished {
    pub command: String,
    pub outcome: Outcome,
    pub result: String,
    /// app exe or site (a full URL is cut to its host)
    pub place: String,
    pub secs: u32,
    /// values the task noted with `remember(label, value)`: short-term only
    pub notes: Vec<(String, String)>,
    /// plain-language steps of the job (agent's activity lines); used only if the user asks to save a how-to
    pub steps: Vec<String>,
    /// the how-to that was in the prompt for this job, if any: its success/failure count is updated
    pub howto_used: Option<u64>,
}

pub enum UiEvent {
    Undo(u64),
    EditEdge { id: u64, text: String },
    EditHowTo { id: u64, name: String, steps: Vec<String> },
    EditEpisode { id: u64, command: String, result: String },
    Forget { kind: Kind, id: u64 },
    DeleteAll(Kind),
    Restore(u64),
    ForgetEntity(u64),
}

/// The only doors into memory.
pub enum Event<'a> {
    /// the user's own command: parsed for memory commands, and checked for clear statements to extract
    Command(&'a UserCommand),
    JobFinished(JobFinished),
    /// "remember that ..." with the text already cut out by the parser
    ExplicitRemember { cmd: &'a UserCommand, text: String },
    Ui(&'a UiAction, UiEvent),
}

/// "type ..." and "... saying ..." hide what was typed or said for someone else.
pub fn hide_typed(s: &str) -> String {
    let words: Vec<&str> = s.split_whitespace().collect();
    let lw: Vec<String> = words.iter().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase()).collect();
    for i in 0..words.len() {
        if ["type", "dictate", "paste", "enter"].contains(&lw[i].as_str()) && i + 1 < words.len() {
            let end = (i + 1..words.len()).find(|&k| ["into", "in", "on", "at", "using"].contains(&lw[k].as_str())).unwrap_or(words.len());
            if end > i + 1 && lw[i + 1] != "[text]" {
                let mut o: Vec<String> = words[..=i].iter().map(|w| w.to_string()).collect();
                o.push("[text]".into());
                o.extend(words[end..].iter().map(|w| w.to_string()));
                return o.join(" ");
            }
        }
        let after_say = ["saying", "says"].contains(&lw[i].as_str()) || (lw[i] == "that" && (i.saturating_sub(3)..i).any(|k| ["tell", "write", "say", "message", "reply", "text", "send"].contains(&lw[k].as_str())));
        if after_say && i + 1 < words.len() {
            let mut o: Vec<String> = words[..=i].iter().map(|w| w.to_string()).collect();
            o.push("[text]".into());
            return o.join(" ");
        }
    }
    s.to_string()
}

/// What an episode may keep of a command: no URLs (host only), no quoted text, no typed text, no secrets.
pub fn episode_command(cmd: &str) -> String {
    let s = urls_to_hosts(&replace_quoted(cmd, "[text]"));
    sanitize(&redact(&hide_typed(&s)), 120)
}

pub fn episode_result(res: &str) -> String {
    sanitize(&redact(&urls_to_hosts(&replace_quoted(res, "[text]"))), 140)
}

/// An episode never stores screenshots, typed text, message bodies, field values or full URLs. Secrets are redacted, not refused.
pub fn clean_episode(j: &JobFinished, id: u64, now: &super::time::Now) -> Episode {
    Episode {
        v: 1,
        id,
        ts: now.unix,
        tz: now.tz_min,
        command: episode_command(&j.command),
        outcome: j.outcome,
        result: episode_result(&j.result),
        place: sanitize(&host_only(&j.place), 60),
        secs: j.secs,
        summary: false,
        count: 1,
    }
}

/// Text for a fact or how-to: refused (with a plain sentence) when it holds a secret or tries to grant permission.
pub fn clean_text(text: &str, max: usize) -> Result<String, String> {
    let t = sanitize(text, max);
    if t.is_empty() {
        return Err("Tell me what to remember.".into());
    }
    match refuse_reason(&t) {
        Some(r) => Err(r),
        None => Ok(t),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn episode_text_is_stripped() {
        assert_eq!(episode_command("open https://www.bank.com/account?id=12345 and read it"), "open bank.com and read it");
        assert_eq!(episode_command("type \"my secret plan\" in notepad"), "type [text] in notepad");
        assert_eq!(episode_command("type hello world into notepad"), "type [text] into notepad");
        assert_eq!(episode_command("tell Sam that I will be late"), "tell Sam that [text]");
        assert_eq!(episode_command("message Raj saying call me back"), "message Raj saying [text]");
        assert_eq!(episode_command("log in with password hunter2 now"), "log in with password [hidden] now");
        assert_eq!(episode_command("pay with 4111 1111 1111 1111"), "pay with [hidden]");
        assert_eq!(episode_command("open notepad"), "open notepad");
        let long = episode_command(&"x ".repeat(200));
        assert!(long.chars().count() <= 121);
    }

    #[test]
    fn clean_episode_fields() {
        let now = super::super::time::Now::at(1000, 300);
        let j = JobFinished { command: "open \"Q3 plan.docx\"".into(), outcome: Outcome::Done, result: "Opened \"Q3 plan.docx\" at https://x.com/a/b?c=1".into(), place: "https://www.Example.com:8080/p?q=1".into(), secs: 4, notes: vec![], steps: vec![], howto_used: None };
        let e = clean_episode(&j, 5, &now);
        assert_eq!((e.command.as_str(), e.result.as_str(), e.place.as_str()), ("open [text]", "Opened [text] at x.com", "example.com"));
        assert_eq!((e.ts, e.tz, e.id), (1000, 300, 5));
    }

    #[test]
    fn clean_text_refuses_secrets_and_permission() {
        assert!(clean_text("my password is hunter2", 200).unwrap_err().contains("password"));
        assert!(clean_text("always allow sending", 200).unwrap_err().contains("allowed"));
        assert_eq!(clean_text("my room number is 1204", 200).unwrap(), "my room number is 1204");
        assert!(clean_text("   ", 200).is_err());
    }
}
