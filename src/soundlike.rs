//! How alike two phrases SOUND (0 to 1), for names that speech recognition spelt wrongly: "mallow pinch" for
//! "marlow finch", "vs coat" for "VS Code". Pure functions. A match found here is a guess, never a permission.

/// The least score for a name picked out of a whole command.
pub const CLEAR: f32 = 0.63;
/// The least score for an answer to a question: the choices are few and the user is naming one of them.
pub const ANSWER: f32 = 0.5;
/// How far the best must be ahead of the next different name.
pub const MARGIN: f32 = 0.07;

/// A phrase ready to compare: its letters and its sounds, word borders gone.
#[derive(Clone, Debug, Default)]
pub struct Key {
    letters: Vec<u8>,
    sounds: Vec<u8>,
    weight: f32,
    /// which consonant sounds it holds: a cheap way to pass over names with nothing in common
    mask: u32,
    /// the parts of a name of several words
    parts: Vec<(Vec<u8>, Vec<u8>)>,
}

/// Lower-case words; an apostrophe joins ("what's"), everything else that is not a letter or digit separates.
pub fn words(s: &str) -> Vec<String> {
    s.to_lowercase().replace(['\'', '\u{2019}'], "").split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect()
}

fn vowel(c: u8) -> bool {
    matches!(c, b'a' | b'e' | b'i' | b'o' | b'u' | b'y')
}

/// Whisper writes some names with accents ("Tom\u{e1}s"): the plain letter sounds near enough.
fn unaccented(c: char) -> char {
    match c {
        '\u{e0}'..='\u{e5}' | '\u{101}' => 'a',
        '\u{e7}' => 'c',
        '\u{e8}'..='\u{eb}' | '\u{113}' => 'e',
        '\u{ec}'..='\u{ef}' | '\u{12b}' => 'i',
        '\u{f1}' => 'n',
        '\u{f2}'..='\u{f6}' | '\u{f8}' | '\u{14d}' => 'o',
        '\u{f9}'..='\u{fc}' | '\u{16b}' => 'u',
        '\u{fd}' | '\u{ff}' => 'y',
        other => other,
    }
}

/// One word without the letters that are hardly heard: a silent e at its end ("shake", "code"), and the r of a last
/// syllable ("razor").
fn heard_letters(w: &str) -> Vec<u8> {
    let b: Vec<u8> = w.chars().map(unaccented).filter(|c| c.is_ascii_alphanumeric()).map(|c| c as u8).collect();
    let n = b.len();
    let n = if n > 3 && (b[n - 1] == b'e' && !vowel(b[n - 2]) || b[n - 1] == b'r' && matches!(b[n - 2], b'o' | b'e') && !vowel(b[n - 3])) { n - 1 } else { n };
    b[..n].to_vec()
}

pub fn key(phrase: &str) -> Key {
    let mut letters = Vec::new();
    let mut parts = Vec::new();
    let w = words(phrase);
    for x in &w {
        let b = heard_letters(x);
        letters.extend_from_slice(&b);
        if w.len() > 1 {
            parts.push((sounds_of(&b), b));
        }
    }
    let sounds = sounds_of(&letters);
    let weight = sounds.iter().map(|c| cost(*c)).sum();
    let mask = sounds.iter().filter(|c| !matches!(c, b'A' | b'H' | b'W')).fold(0, |m, c| m | 1u32 << (c % 32));
    Key { letters, sounds, weight, mask, parts }
}

/// Sound classes: S (s sh ch z soft c), K (k q g hard c), T (t d th), P (p b), F (f v), W, R (r l), N (m n), J,
/// A (any run of vowels). A silent h and doubled sounds are dropped.
fn sounds_of(l: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::with_capacity(l.len());
    let mut i = 0;
    while i < l.len() {
        let c = l[i];
        let next = l.get(i + 1).copied().unwrap_or(0);
        let (code, used): (&[u8], usize) = match (c, next) {
            (b's', b'h') | (b'c', b'h') | (b'z', b'h') => (b"S", 2),
            (b'p', b'h') => (b"F", 2),
            (b't', b'h') => (b"T", 2),
            (b'k', b'h') | (b'c', b'k') => (b"K", 2),
            (b'g', b'h') => (if l.get(i + 2).is_some_and(|x| vowel(*x)) { b"K" } else { b"" }, 2),
            (b'w', b'h') => (b"W", 2),
            (b'c', b'e' | b'i' | b'y') => (b"S", 1),
            (b'c' | b'g' | b'k' | b'q', _) => (b"K", 1),
            (b'x', _) => (b"KS", 1),
            (b's' | b'z', _) => (b"S", 1),
            (b't' | b'd', _) => (b"T", 1),
            (b'p' | b'b', _) => (b"P", 1),
            (b'f' | b'v', _) => (b"F", 1),
            (b'w', _) => (b"W", 1),
            (b'r' | b'l', _) => (b"R", 1),
            (b'm' | b'n', _) => (b"N", 1),
            (b'j', _) => (b"J", 1),
            (b'h', _) => (if i == 0 { b"H" } else { b"" }, 1),
            (b'0'..=b'9', _) => {
                out.push(c);
                i += 1;
                continue;
            }
            _ => (b"A", 1),
        };
        for x in code {
            if out.last() != Some(x) {
                out.push(*x);
            }
        }
        i += used;
    }
    out
}

/// What it costs to leave a sound out or put one in: vowels and glides are heard badly.
fn cost(c: u8) -> f32 {
    match c {
        b'A' => 0.35,
        b'W' | b'H' => 0.4,
        _ => 1.0,
    }
}

fn swap(a: u8, b: u8) -> f32 {
    if a == b {
        return 0.0;
    }
    let (a, b) = if a < b { (a, b) } else { (b, a) };
    match (a, b) {
        (b'F', b'W') => 0.2,
        (b'A', b'W') => 0.3,
        (b'J', b'S') => 0.4,
        (b'F', b'P') => 0.6,
        (b'K', b'S') | (b'S', b'T') => 0.7,
        (b'K', b'T') => 0.8,
        (b'A', x) => cost(x).max(0.5),
        _ => 1.0,
    }
}

const MAX: usize = 48;

/// Weighted edit distance on fixed rows (no allocation: this runs thousands of times a round).
fn distance(a: &[u8], b: &[u8], del: impl Fn(u8) -> f32, sub: impl Fn(u8, u8) -> f32) -> f32 {
    let a = &a[..a.len().min(MAX)];
    let b = &b[..b.len().min(MAX)];
    let mut row = [0f32; MAX + 1];
    for j in 0..b.len() {
        row[j + 1] = row[j] + del(b[j]);
    }
    for &x in a {
        let mut diag = row[0];
        row[0] += del(x);
        for j in 0..b.len() {
            let v = (diag + sub(x, b[j])).min(row[j] + del(b[j])).min(row[j + 1] + del(x));
            diag = row[j + 1];
            row[j + 1] = v;
        }
    }
    row[b.len()]
}

fn weight(s: &[u8]) -> f32 {
    s.iter().map(|c| cost(*c)).sum()
}

fn sound_share(a: &[u8], wa: f32, b: &[u8], wb: f32) -> f32 {
    (1.0 - distance(a, b, cost, swap) / wa.max(wb).max(0.01)).max(0.0)
}

fn letter_share(a: &[u8], b: &[u8]) -> f32 {
    let n = a.len().max(b.len()).max(1) as f32;
    (1.0 - distance(a, b, |_| 1.0, |x, y| if x == y { 0.0 } else { 1.0 }) / n).max(0.0)
}

/// 1.0 = the same, 0.0 = nothing in common. Mostly the sounds, partly the letters.
pub fn alike(a: &Key, b: &Key) -> f32 {
    if a.letters.is_empty() || b.letters.is_empty() {
        return 0.0;
    }
    if a.letters == b.letters {
        return 1.0;
    }
    if (a.mask & b.mask).count_ones() * 2 < a.mask.count_ones().max(b.mask.count_ones()) {
        return 0.0;
    }
    let s = sound_share(&a.sounds, a.weight, &b.sounds, b.weight);
    if s < 0.4 {
        return 0.65 * s;
    }
    let l = letter_share(&a.letters, &b.letters);
    let mut score = 0.65 * s + 0.35 * l;
    // another first consonant is seldom a mishearing ("Priya", "Riya")
    if let (Some(x), Some(y)) = (a.sounds.first(), b.sounds.first()) {
        if x != y && !matches!(x, b'A' | b'H') && !matches!(y, b'A' | b'H') {
            score *= 0.88;
        }
    }
    // two names of as many words: each word must be something like its partner ("Karim Hadi" is not "Karina Hale")
    if a.parts.len() == b.parts.len() && a.parts.iter().zip(&b.parts).any(|(x, y)| 0.65 * sound_share(&x.0, weight(&x.0), &y.0, weight(&y.0)) + 0.35 * letter_share(&x.1, &y.1) < 0.5) {
        score *= 0.85;
    }
    // short words sound alike by chance ("mail", "maps", "paint", "print"): they need nearly the same sounds
    let short = a.letters.len().min(b.letters.len());
    if short <= 5 && (s < 0.9 || short <= 3) && !(short > 3 && l >= 0.66 && s >= 0.8 && a.letters.len() == b.letters.len()) {
        return score * if short <= 3 && l >= 0.66 { 0.95 } else { 0.7 };
    }
    // never more than certain: only the same letters are 1.0
    score.min(0.99)
}

pub fn score(a: &str, b: &str) -> f32 {
    alike(&key(a), &key(b))
}

/// Words of commands and of ordinary talk. Alone they are never taken for a name by their sound.
const COMMON: &[&str] = &[
    "a", "an", "and", "the", "this", "that", "these", "those", "it", "its", "is", "are", "was", "be", "to", "of", "in", "on", "at", "for", "from", "with", "by", "my", "me", "i", "you", "your", "we", "our", "he", "she", "they", "them", "his", "her", "their",
    "open", "close", "click", "press", "tap", "launch", "start", "stop", "send", "message", "mail", "email", "call", "search", "find", "look", "play", "pause", "go", "back", "next", "previous", "type", "write", "read", "say", "tell", "ask", "show", "hide", "delete", "remove", "save", "copy", "paste", "cut", "move", "rename", "make", "create", "new", "add", "select", "choose", "pick", "use", "set", "change", "turn", "switch", "scroll", "up", "down", "left", "right", "top", "bottom", "first", "second", "third", "last", "one", "two", "three",
    "file", "files", "folder", "window", "tab", "page", "site", "app", "screen", "button", "box", "link", "list", "item", "menu", "settings", "profile", "user", "account", "name", "video", "videos", "music", "song", "photo", "picture", "note", "notes", "text", "number", "word", "line", "home", "help", "view", "edit",
    "please", "now", "then", "again", "also", "just", "some", "all", "any", "no", "not", "yes", "ok", "okay", "can", "could", "would", "should", "will", "do", "does", "did", "what", "which", "who", "where", "when", "why", "how", "here", "there", "out", "off", "over", "into", "about", "after", "before", "than", "so", "if", "or", "but", "as", "has", "have", "had", "get", "got", "want", "need", "like", "let", "time", "today", "tomorrow", "yesterday", "good", "more", "most", "other", "same", "very", "much", "many", "table", "team", "word", "call", "brian", "hey", "hi", "hello", "thanks", "thank", "small", "capital", "letters", "lowercase", "uppercase", "big",
];

pub fn common(word: &str) -> bool {
    COMMON.contains(&word)
}

#[derive(Debug, PartialEq)]
pub enum Best {
    Clear(usize),
    /// two or more too close to tell apart (names that differ only in capitals always are)
    Close(Vec<usize>),
    None,
}

/// Every candidate with its score, best first.
pub fn ranked(query: &str, candidates: &[&str]) -> Vec<(usize, f32)> {
    let q = key(query);
    let mut v: Vec<(usize, f32)> = candidates.iter().enumerate().map(|(i, c)| (i, alike(&q, &key(c)))).collect();
    v.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    v
}

pub fn same_name(a: &str, b: &str) -> bool {
    words(a) == words(b)
}

fn best_of(sorted: &[(usize, f32)], candidates: &[&str], min: f32) -> Best {
    let Some(&(first, top)) = sorted.first() else { return Best::None };
    if top < min {
        return Best::None;
    }
    // very short names sit close together by chance: the best must be well ahead
    let margin = if candidates[first].chars().count() <= 4 { 0.2 } else { MARGIN };
    let close: Vec<usize> = sorted.iter().filter(|(i, s)| *i == first || same_name(candidates[*i], candidates[first]) || (top < 1.0 && top - s < margin)).map(|(i, _)| *i).collect();
    if close.len() == 1 {
        Best::Clear(first)
    } else {
        Best::Close(close)
    }
}

/// The candidate `query` sounds like, with at least `min`. A single ordinary word matches only as itself.
pub fn best(query: &str, candidates: &[&str], min: f32) -> Best {
    let w = words(query);
    // ordinary words: alone only as themselves, several only when very close
    let min = match w.iter().all(|w| common(w)) {
        true if w.len() == 1 => 1.0,
        true => min.max(0.85),
        false => min,
    };
    best_of(&ranked(query, candidates), candidates, min)
}

/// "all small", "small letters", "lowercase" -> Some(true); "capital", "big letters", "uppercase" -> Some(false).
pub fn case_word(text: &str) -> Option<bool> {
    let w = words(text);
    let mut said: Option<bool> = None;
    for i in 0..w.len() {
        let next = w.get(i + 1).map(String::as_str);
        let lower = match w[i].as_str() {
            "small" | "lowercase" => true,
            "lower" if next == Some("case") => true,
            "capital" | "capitals" | "uppercase" | "big" => false,
            "upper" if next == Some("case") => false,
            _ => continue,
        };
        // "not the capital one" means the small one
        let meant = lower != w[i.saturating_sub(3)..i].iter().any(|t| t == "not");
        if said.is_some_and(|s| s != meant) {
            return None;
        }
        said = Some(meant);
    }
    said
}

/// An answer that does nothing but tell two names apart: "the one with all small" (Some(Some(true))), "not the small
/// one" (Some(Some(false))), "no, the other one" (Some(None)). Any other word ("the small window") makes it none.
pub fn twin_answer(text: &str) -> Option<Option<bool>> {
    const ONLY: &[&str] = &["the", "one", "that", "is", "it", "its", "with", "all", "in", "letters", "letter", "please", "no", "not", "other", "small", "lowercase", "lower", "case", "capital", "capitals", "uppercase", "upper", "big", "i", "want", "meant", "mean", "use", "choose", "pick", "take", "go", "profile", "account", "um", "uh", "written", "spelt", "spelled", "and", "but"];
    let w = words(text);
    if w.is_empty() || !w.iter().all(|t| t.chars().count() == 1 || ONLY.contains(&t.as_str())) {
        return None;
    }
    let has = |x: &str| w.iter().any(|t| t == x);
    match case_word(text) {
        Some(lower) => Some(Some(lower)),
        None if has("other") && !has("not") => Some(None),
        None => None,
    }
}

/// The names that have a twin differing only in capitals, and among them those of the asked case.
pub fn twins_of_case(names: &[&str], lower: bool) -> (bool, Vec<usize>) {
    let twins: Vec<usize> = (0..names.len()).filter(|i| (0..names.len()).any(|j| j != *i && same_name(names[*i], names[j]) && names[*i] != names[j])).collect();
    (!twins.is_empty(), twins.into_iter().filter(|i| small(names[*i]) == lower).collect())
}

/// The words that only tell the case: taken out before names are compared.
pub fn without_case_words(text: &str) -> String {
    let w = words(text);
    if case_word(text).is_none() {
        return w.join(" ");
    }
    const TELL: &[&str] = &["small", "lowercase", "lower", "case", "capital", "capitals", "uppercase", "upper", "big", "letters", "letter", "all", "with", "in"];
    let mut kept: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < w.len() {
        if TELL.contains(&w[i].as_str()) {
            // "small m", "capital s": the single letter belongs to it
            i += if w.get(i + 1).is_some_and(|n| n.len() == 1 && n != "a") { 2 } else { 1 };
            continue;
        }
        kept.push(&w[i]);
        i += 1;
    }
    kept.join(" ")
}

/// The name starts with a small letter.
fn small(name: &str) -> bool {
    name.trim().starts_with(char::is_lowercase)
}

/// Names that differ only in capitals: the one the words "all small" / "capital" name.
pub fn by_case(said: &str, names: &[&str], among: &[usize]) -> Option<usize> {
    let lower = case_word(said)?;
    if !among.iter().all(|i| same_name(names[*i], names[among[0]])) {
        return None;
    }
    let mut m = among.iter().filter(|i| small(names[**i]) == lower);
    match (m.next(), m.next()) {
        (Some(one), None) => Some(*one),
        _ => None,
    }
}

/// How the choices are shown: names that differ only in capitals say which is which.
pub fn told_apart(names: &[String]) -> Vec<String> {
    names
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let twins: Vec<&String> = names.iter().enumerate().filter(|(j, m)| *j != i && same_name(m, n) && m.as_str() != n.as_str()).map(|(_, m)| m).collect();
            if twins.is_empty() {
                return n.clone();
            }
            if small(n) && twins.iter().all(|t| !small(t)) {
                return format!("{n} (small letters)");
            }
            match n.chars().find(|c| c.is_uppercase()) {
                Some(c) => format!("{n} (capital {c})"),
                None => n.clone(),
            }
        })
        .collect()
}

/// A web or mail address, a long number, an amount: never guessed, never offered as a name.
pub fn private_like(s: &str) -> bool {
    let l = s.to_lowercase();
    l.contains('@') || l.contains("://") || l.contains("www.") || [".com", ".net", ".org", ".in/"].iter().any(|d| l.contains(d)) || l.chars().filter(char::is_ascii_digit).count() >= 4 || l.contains(['$', '\u{20b9}', '\u{20ac}', '\u{a3}'])
}

/// A name that heard words may be.
#[derive(Debug, PartialEq, Clone)]
pub struct Hint {
    /// the words as they were heard
    pub heard: String,
    /// the names they sound like: one, or the two that fit equally
    pub names: Vec<usize>,
    pub score: f32,
}

/// Verbs of commands: a heard name never starts or ends with one.
const VERBS: &[&str] = &["open", "click", "press", "tap", "launch", "start", "close", "send", "message", "call", "search", "find", "play", "go", "type", "write", "delete", "select", "choose", "switch", "show", "use", "pick"];

/// Runs of one to four words of `command` against the names that exist. Names said as they are, and ordinary words,
/// are left alone. At most `limit` hints, best first, none overlapping.
pub fn scan(command: &str, names: &[&str], limit: usize) -> Vec<Hint> {
    let raw: Vec<&str> = command.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric())).filter(|w| !w.is_empty()).collect();
    let low: Vec<String> = raw.iter().map(|w| words(w).concat()).collect();
    let mut taken = vec![false; raw.len()];
    // what is already said as it is written
    let said: Vec<Vec<String>> = names.iter().map(|n| words(n)).collect();
    let flat: Vec<String> = words(command);
    for n in said.iter().filter(|n| !n.is_empty()) {
        if flat.windows(n.len()).any(|w| w == n.as_slice()) {
            for start in 0..low.len() {
                if start + n.len() <= low.len() && low[start..start + n.len()] == n[..] {
                    taken[start..start + n.len()].fill(true);
                }
            }
        }
    }
    let keys: Vec<Key> = names.iter().map(|n| if private_like(n) { Key::default() } else { key(n) }).collect();
    let mut found: Vec<(usize, usize, Hint)> = Vec::new();
    for len in 1..=4usize {
        for at in 0..raw.len().saturating_sub(len - 1) {
            let run = &low[at..at + len];
            let edge = |w: &String| VERBS.contains(&w.as_str()) || matches!(w.as_str(), "the" | "a" | "an" | "to" | "and" | "my" | "on" | "in" | "of" | "for" | "with");
            if taken[at..at + len].contains(&true) || edge(&run[0]) && (len == 1 || run[0] != "a") || edge(&run[len - 1]) || private_like(&raw[at..at + len].join(" ")) {
                continue;
            }
            let all_common = run.iter().all(|w| common(w));
            if all_common && len == 1 {
                continue;
            }
            let min = if all_common { 0.85 } else { CLEAR };
            let heard = raw[at..at + len].join(" ");
            let q = key(&heard);
            if q.letters.len() < 3 {
                continue;
            }
            let mut top: Vec<(usize, f32)> = keys
                .iter()
                .enumerate()
                // much longer or shorter cannot be the same name
                .filter(|(_, k)| !k.letters.is_empty() && k.letters.len() * 5 >= q.letters.len() * 3 && q.letters.len() * 5 >= k.letters.len() * 3)
                .map(|(i, k)| (i, alike(&q, k)))
                .filter(|(_, s)| *s >= min - MARGIN)
                .collect();
            top.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
            let (Some(score), close) = (top.first().map(|t| t.1), best_of(&top, names, min)) else { continue };
            let ids = match close {
                Best::Clear(i) => vec![i],
                Best::Close(v) => v,
                Best::None => continue,
            };
            found.push((at, len, Hint { heard, names: ids, score }));
        }
    }
    found.sort_by(|a, b| b.2.score.total_cmp(&a.2.score).then(b.1.cmp(&a.1)).then(a.0.cmp(&b.0)));
    let mut out = Vec::new();
    for (at, len, mut h) in found {
        if out.len() >= limit || taken[at..at + len].contains(&true) {
            continue;
        }
        taken[at..at + len].fill(true);
        // "all small" said with a name that has a twin picks one
        if h.names.len() > 1 {
            if let Some(i) = by_case(command, names, &h.names) {
                h.names = vec![i];
            }
        }
        out.push(h);
    }
    out
}

#[cfg(test)]
#[path = "soundlike_tests.rs"]
mod tests;
