//! The rules of speaking: which voices are offered, what is said aloud and in which words, and when Brian keeps
//! quiet. No sound and no engine here (see tts.rs).

/// The voice used unless the user picks another one.
pub const DEFAULT_VOICE: &str = "am_onyx";

/// The English voices offered in Settings, the default first.
pub const VOICES: [&str; 28] = [
    "am_onyx", "am_adam", "am_echo", "am_eric", "am_fenrir", "am_liam", "am_michael", "am_puck", "am_santa",
    "bm_daniel", "bm_fable", "bm_george", "bm_lewis",
    "af_alloy", "af_aoede", "af_bella", "af_heart", "af_jessica", "af_kore", "af_nicole", "af_nova", "af_river", "af_sarah", "af_sky",
    "bf_alice", "bf_emma", "bf_isabella", "bf_lily",
];

/// "Onyx (American, male)"
pub fn voice_label(name: &str) -> String {
    let (kind, base) = name.split_once('_').unwrap_or(("am", name));
    let mut c = base.chars();
    let first = c.next().map(|f| f.to_uppercase().collect::<String>()).unwrap_or_default();
    let accent = if kind.starts_with('b') { "British" } else { "American" };
    let who = if kind.ends_with('f') { "female" } else { "male" };
    format!("{first}{} ({accent}, {who})", c.as_str())
}

pub const SAMPLE: &str = "Hi, I'm Brian. I opened your email and everything looks fine.";

/// Short lines made ahead of time so they come at once.
pub const READY_LINES: [&str; 3] = ["Done.", "Okay.", "I can't do that."];

const SECRET_WORDS: [&str; 18] = ["password", "passwords", "passcode", "passcodes", "code", "codes", "pin", "pins", "otp", "otps", "secret", "secrets", "key", "keys", "credential", "credentials", "token", "cvv"];
const DETAILS: &str = "The details are on the screen.";
/// A result longer than this is not read out while something else is playing.
pub const SHORT_WHILE_PLAYING: usize = 80;

/// The words to say for a line that is shown: no links, paths, markup, addresses, codes or passwords, and only the
/// first `sentences` of a long one. None when there is nothing to say.
pub fn speakable(text: &str, sentences: usize) -> Option<String> {
    let text = text.replace("(unverified)", "");
    // judged on the whole reply, before any of it is cut: the value may be in the next sentence or line
    if carries_a_secret(&text) {
        return Some(DETAILS.into());
    }
    let mut parts: Vec<String> = Vec::new();
    for line in text.lines() {
        let line = unlink(line.trim().trim_start_matches(['-', '*', '•', '>', '#']).trim());
        if line.is_empty() {
            continue;
        }
        // line by line, so a long list is cut by the sentence count and not by clean_text's length limit
        for s in sentences_of(&line) {
            parts.push(s);
            if parts.len() >= sentences {
                break;
            }
        }
        if parts.len() >= sentences {
            break;
        }
    }
    let mut out: Vec<String> = Vec::new();
    let mut len = 0;
    for s in parts {
        let s = hide_private(&crate::reply::clean_text(&s));
        let s = s.replace('&', " and ").replace(['→', '>', '<', '[', ']', '{', '}', '^', '=', '\\', '•'], " ");
        let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
        if !s.chars().any(|c| c.is_alphanumeric()) {
            continue;
        }
        len += s.chars().count();
        out.push(if s.ends_with(['.', '!', '?', ':', ',']) { s } else { format!("{s}.") });
        if len > 160 {
            break;
        }
    }
    (!out.is_empty()).then(|| out.join(" "))
}

/// Whole sentences (a long one is not cut at a comma here).
fn sentences_of(s: &str) -> Vec<String> {
    let c: Vec<char> = s.chars().collect();
    let (mut out, mut cur) = (Vec::new(), String::new());
    for (i, &ch) in c.iter().enumerate() {
        cur.push(ch);
        if matches!(ch, '.' | '!' | '?') && c.get(i + 1).map_or(true, |n| n.is_whitespace()) {
            out.push(std::mem::take(&mut cur).trim().to_string());
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

/// "[the page](https://...)" becomes "the page".
fn unlink(s: &str) -> String {
    let mut s = s.to_string();
    while let Some(mid) = s.find("](") {
        let (Some(open), Some(close)) = (s[..mid].rfind('['), s[mid..].find(')')) else { break };
        let label = s[open + 1..mid].to_string();
        s.replace_range(open..mid + close + 1, &label);
    }
    s
}

/// A secret word and, anywhere in the reply, something that may be its value.
fn carries_a_secret(text: &str) -> bool {
    let low = text.to_lowercase().replace("://", " ");
    let words: Vec<&str> = low.split(|c: char| !c.is_alphanumeric()).collect();
    let value = low.chars().any(|c| c.is_ascii_digit()) || low.contains(':') || words.contains(&"is") || words.contains(&"are");
    value && words.iter().any(|w| SECRET_WORDS.contains(w) || *w == "tokens")
}

/// "482 913" and "4111 1111 1111 1111" are one long number.
fn join_split_digits(s: &str) -> String {
    let digits = |w: &str| {
        let core = w.trim_end_matches(['.', ',', '!', '?', ':', ';']);
        !core.is_empty() && core.chars().all(|c| c.is_ascii_digit() || c == '-')
    };
    let words: Vec<&str> = s.split_whitespace().collect();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < words.len() {
        let mut j = i;
        // a mark after a group ends the number
        while j < words.len() && digits(words[j]) && (j == i || words[j - 1].ends_with(|c: char| c.is_ascii_digit())) {
            j += 1;
        }
        if j > i + 1 {
            out.push(words[i..j].concat());
            i = j;
        } else {
            out.push(words[i].to_string());
            i += 1;
        }
    }
    out.join(" ")
}

/// Addresses and long numbers are left out.
fn hide_private(s: &str) -> String {
    join_split_digits(s).split_whitespace()
        .map(|w| {
            let core = w.trim_end_matches(['.', ',', '!', '?', ':', ';']);
            let tail = &w[core.len()..];
            if core.contains('@') && core.contains('.') {
                format!("an address{tail}")
            } else if core.chars().filter(|c| c.is_ascii_digit()).count() >= 6 && !core.starts_with(['$', '€', '£', '₹']) {
                format!("a number{tail}")
            } else {
                w.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A permission card as a short spoken question. It is built from the kind of action only, never from the card's
/// text, so no address, message, password or code can be read out.
pub fn permission_line(desc: &str) -> &'static str {
    let d = desc.to_lowercase();
    let mail = d.contains("mail");
    match crate::answer::verb_for(desc) {
        "send" if mail => "Should I send this email?",
        "send" => "Should I send this message?",
        "delete" => "Should I delete this?",
        "buy" | "pay" => "Should I make this payment?",
        "sign in" => "Should I sign in?",
        "sign out" => "Should I sign out?",
        "uninstall" => "Should I uninstall this?",
        "run" => "Should I run this command?",
        _ => "Can I go ahead with this? The details are on the screen.",
    }
}

/// Which shown lines are also said: the result, a question and an error. Never a step, "on it" or the lines about a
/// permission answer (the permission question itself is said from `permission_line`).
pub fn kind_is_spoken(kind: crate::reply::LineKind) -> bool {
    use crate::reply::LineKind::*;
    matches!(kind, Done | Question | Error)
}

/// The last reply was kept as text because another app had the microphone.
static HELD_FOR_MIC: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Asked just before a line is said.
pub fn gate(line: &str) -> bool {
    let now = surroundings();
    HELD_FOR_MIC.store(now.mic_in_use, std::sync::atomic::Ordering::SeqCst);
    may_talk(now, line)
}

pub fn mic_note_line(app: &str) -> String {
    let who = if app.is_empty() { String::new() } else { format!(" ({app})") };
    format!("Not speaking now: another app is using the microphone{who}.")
}

/// For Settings > Voice: why the last reply was only shown, while that is still so (looked at every 2 s at most).
pub fn mic_note() -> Option<String> {
    use std::time::{Duration, Instant};
    static SEEN: std::sync::Mutex<Option<(Instant, Option<String>)>> = std::sync::Mutex::new(None);
    if !HELD_FOR_MIC.load(std::sync::atomic::Ordering::SeqCst) {
        return None;
    }
    let mut seen = SEEN.lock().unwrap();
    if seen.as_ref().map_or(true, |(at, _)| at.elapsed() >= Duration::from_secs(2)) {
        *seen = Some((Instant::now(), crate::playing::mic_user().map(|a| mic_note_line(&a))));
    }
    seen.as_ref().and_then(|s| s.1.clone())
}

/// What the computer is doing that a voice must not talk over.
#[derive(Clone, Copy, Debug, Default)]
pub struct Surroundings {
    /// a presentation or a full-screen game
    pub presenting: bool,
    pub full_screen: bool,
    /// another app is making sound
    pub playing: bool,
    /// another app has the microphone open (a call)
    pub mic_in_use: bool,
}

/// May this line be said, or is it shown only?
pub fn may_talk(s: Surroundings, line: &str) -> bool {
    !(s.mic_in_use || s.presenting || (s.full_screen && s.playing) || (s.playing && line.chars().count() > SHORT_WHILE_PLAYING))
}

/// Read only: what is going on now.
pub fn surroundings() -> Surroundings {
    use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN};
    let state = unsafe { SHQueryUserNotificationState() }.ok();
    let own = std::env::current_exe().ok().and_then(|p| p.file_stem().map(|s| s.to_string_lossy().to_lowercase()));
    Surroundings {
        presenting: state == Some(QUNS_PRESENTATION_MODE) || state == Some(QUNS_RUNNING_D3D_FULL_SCREEN),
        full_screen: state == Some(QUNS_BUSY),
        playing: crate::playing::playing_apps().iter().any(|a| Some(a) != own.as_ref()),
        mic_in_use: crate::playing::mic_user().is_some(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn onyx_is_first_and_every_voice_is_english() {
        assert_eq!(VOICES[0], DEFAULT_VOICE);
        assert_eq!(voice_label("am_onyx"), "Onyx (American, male)");
        assert_eq!(voice_label("bf_emma"), "Emma (British, female)");
        for v in VOICES {
            assert!(crate::tts::SPEAKER_NAMES.contains(&v) && v.starts_with(['a', 'b']), "{v}");
        }
        assert_eq!(crate::tts::SPEAKER_NAMES[17], "am_onyx");
    }

    #[test]
    fn links_paths_markdown_and_symbols_are_not_read() {
        assert_eq!(speakable("**Done**: see [the page](https://a.b/c?d=1)", 2).unwrap(), "Done: see the page.");
        assert_eq!(speakable("Saved to C:\\Users\\x\\a.txt (unverified)", 2).unwrap(), "Saved to the file.");
        assert_eq!(speakable("- Files & folders -> moved", 2).unwrap(), "Files and folders - moved.");
        assert_eq!(speakable("***", 2), None);
    }

    #[test]
    fn a_long_answer_is_only_its_first_two_sentences() {
        assert_eq!(speakable("One is here. Two is here. Three is here. Four.", 2).unwrap(), "One is here. Two is here.");
        assert_eq!(speakable("First line\nSecond line\nThird line", 2).unwrap(), "First line. Second line.");
    }

    #[test]
    fn private_data_is_not_read() {
        for t in ["Your verification code is 482913.", "The password: hunter2", "Your password is hunter two", "OTP 9931 arrived"] {
            assert_eq!(speakable(t, 2).unwrap(), "The details are on the screen.", "{t}");
        }
        let s = speakable("Sent it to sam.lee@example.com, account 12345678.", 2).unwrap();
        assert_eq!(s, "Sent it to an address, account a number.");
        assert_eq!(speakable("I opened the code editor.", 2).unwrap(), "I opened the code editor.");
        for t in ["The Wi-Fi password is:\nhunter2", "Here is your code. 4829.", "Done. I found it.\nYour passwords are below.\nhunter2", "Recovery codes. 11 22", "The CVV: 123", "Your credentials are admin and swordfish", "Token: abcd"] {
            assert_eq!(speakable(t, 2).unwrap(), "The details are on the screen.", "{t}");
        }
        assert_eq!(speakable("Call 482 913 now.", 2).unwrap(), "Call a number now.");
        assert_eq!(speakable("Pages 4, 5 and 6 are open.", 2).unwrap(), "Pages 4, 5 and 6 are open.");
    }

    #[test]
    fn a_permission_card_is_a_short_question_without_its_contents() {
        for desc in ["Send this email to sam@example.com?\nSubject: the code is 1234", "Send the message \"meet at 5\" to Sam?", "Delete C:\\secret\\a.txt?", "Run del /s /q x?", "Buy this for $40?", "Press the button"] {
            let q = permission_line(desc);
            assert!(!q.contains('@') && !q.chars().any(|c| c.is_ascii_digit()) && !q.contains("Sam") && !q.contains("meet"), "{q}");
            assert!(q.len() < 60, "{q}");
        }
        assert_eq!(permission_line("Send this email to a@b.c?"), "Should I send this email?");
    }

    #[test]
    fn only_results_questions_and_errors_are_said() {
        use crate::reply::LineKind::*;
        for (kind, said) in [(Done, true), (Question, true), (Error, true), (Ack, false), (Permission, false)] {
            assert_eq!(kind_is_spoken(kind), said, "{kind:?}");
        }
        assert_eq!(mic_note_line("discord"), "Not speaking now: another app is using the microphone (discord).");
        assert_eq!(mic_note_line(""), "Not speaking now: another app is using the microphone.");
    }

    #[test]
    fn calls_and_full_screen_videos_get_text_only() {
        let s = Surroundings::default();
        assert!(may_talk(s, "Done."));
        assert!(!may_talk(Surroundings { mic_in_use: true, ..s }, "Done."));
        assert!(!may_talk(Surroundings { presenting: true, ..s }, "Done."));
        assert!(!may_talk(Surroundings { full_screen: true, playing: true, ..s }, "Done."));
        assert!(may_talk(Surroundings { full_screen: true, ..s }, "Done."));
        // music: a short result is fine, a long one is not read over it
        assert!(may_talk(Surroundings { playing: true, ..s }, "Done."));
        assert!(!may_talk(Surroundings { playing: true, ..s }, &"word ".repeat(30)));
    }
}
