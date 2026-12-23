//! The wording of the short replies Brian shows.

/// Make a line fit for speech: no URLs, paths, keys or markup; short.
pub fn clean_text(s: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for w in s.split_whitespace() {
        let wl = w.trim_matches(|c: char| "()[]<>\"'`,;:".contains(c));
        let lower = wl.to_lowercase();
        if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("www.") {
            out.push("the page".into());
        } else if is_path(wl) {
            out.push("the file".into());
        } else if wl.len() >= 24 && wl.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') && wl.chars().any(|c| c.is_ascii_digit()) {
            continue; // key / token / id
        } else {
            out.push(w.to_string());
        }
    }
    let mut t = out.join(" ");
    t = t.replace(['*', '_', '`', '#', '|', '~'], "").replace("  ", " ");
    t = t.chars().filter(|c| !is_emoji(*c)).collect();
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.chars().count() > 240 {
        // cut at a sentence/word boundary
        let cut: String = t.chars().take(240).collect();
        let end = cut.rfind(|c| c == '.' || c == '!' || c == '?').map(|i| i + 1).or_else(|| cut.rfind(' ')).unwrap_or(cut.len());
        return cut[..end].trim_end_matches(|c: char| c == ',' || c == ' ').to_string();
    }
    t
}

fn is_path(w: &str) -> bool {
    let b = w.as_bytes();
    (b.len() > 3 && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/') && b[0].is_ascii_alphabetic())
        || w.starts_with("\\\\")
        || (w.matches('/').count() >= 2 && !w.contains(' ') && w.starts_with('/'))
        || w.matches('\\').count() >= 2
}

fn is_emoji(c: char) -> bool {
    matches!(c as u32, 0x1F300..=0x1FAFF | 0x2600..=0x27BF | 0xFE0F | 0x200D)
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum LineKind {
    Ack,
    Done,
    Question,
    Permission,
    Error,
}

pub const ACKS: [&str; 5] = ["Okay, on it.", "Sure, one moment.", "Alright, let me do that.", "On it.", "Got it."];

/// Short spoken form of a `done` summary.
pub fn spoken_summary(summary: &str) -> String {
    let unverified = summary.contains("(unverified)");
    let s = summary.replace("(unverified)", "");
    let mut t = clean_text(s.trim());
    if t.is_empty() {
        t = "Done.".into();
    }
    let sents = split_sentences(&t);
    let mut keep: Vec<String> = Vec::new();
    let mut len = 0;
    for x in sents {
        len += x.chars().count();
        keep.push(x);
        if keep.len() >= 2 || len > 140 {
            break;
        }
    }
    let mut out = keep.join(" ");
    if unverified {
        out.push_str(" I couldn't fully confirm it.");
    }
    out
}

pub fn error_line(err: &str) -> String {
    let l = err.to_lowercase();
    if l.contains("api key") {
        "I need a Gemini API key first. You can add it in Settings.".into()
    } else if l.contains("blocked") {
        "That request was blocked, so I couldn't do it.".into()
    } else if l.contains("429") || l.contains("quota") || l.contains("rate") {
        "I've hit a usage limit. Please try again in a moment.".into()
    } else {
        "Sorry, something went wrong.".into()
    }
}


pub fn split_sentences(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = s.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        cur.push(c);
        let end = matches!(c, '.' | '!' | '?' | '。' | '！' | '？') && chars.get(i + 1).map_or(true, |n| n.is_whitespace());
        if end {
            let t = cur.trim().to_string();
            if !t.is_empty() {
                out.push(t);
            }
            cur.clear();
        }
    }
    let t = cur.trim().to_string();
    if !t.is_empty() {
        out.push(t);
    }
    if let Some(first) = out.first().cloned() {
        if first.chars().count() > 70 {
            if let Some(i) = first.char_indices().filter(|(_, c)| *c == ',').map(|(i, _)| i).find(|i| *i >= 20) {
                out[0] = first[i + 1..].trim().to_string();
                out.insert(0, first[..=i].trim().to_string());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summaries_and_errors() {
        assert_eq!(spoken_summary("Opened YouTube (unverified)"), "Opened YouTube I couldn't fully confirm it.");
        let long = spoken_summary("I opened it. I clicked it. I scrolled. I typed.");
        assert_eq!(long, "I opened it. I clicked it.");
        assert!(error_line("No Gemini API key: set it in Settings").contains("API key"));
        assert!(!error_line("HTTP 500 https://x.y/z").contains("http"));
    }
}
