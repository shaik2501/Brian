//! Stage 2, extraction: entities, relations, facts and how-to steps.
//! Input is ONLY text the user said to Brian (a `UserCommand`) or a model proposal that is checked against it.
//! Screen text, web pages, files, model output and typed message contents never reach this module.

use super::text::{replace_quoted, sanitize, split_quoted};
use super::types::EntityKind;

#[derive(Clone, Debug, PartialEq)]
pub struct Ent {
    pub name: String,
    pub kind: EntityKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum CObj {
    Ent(Ent),
    Lit(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    /// None = the user
    pub subject: Option<Ent>,
    /// alias to attach to the subject entity ("brother" for Sam)
    pub subject_alias: Option<String>,
    pub rel: String,
    pub obj: CObj,
    pub text: String,
}

const KIN: &[&str] = &[
    "brother", "sister", "mother", "mom", "mum", "father", "dad", "wife", "husband", "son", "daughter", "cousin", "uncle", "aunt", "friend", "boss", "colleague",
    "manager", "partner", "roommate", "teacher", "girlfriend", "boyfriend", "fiance", "grandmother", "grandfather", "grandma", "grandpa", "nephew", "niece", "neighbor",
    "neighbour",
];

const SENSITIVE: &[&str] = &[
    // health
    "diabetes", "diabetic", "cancer", "depression", "depressed", "anxiety", "pregnant", "pregnancy", "hiv", "aids", "medication", "diagnosed", "disease", "illness",
    "therapy", "therapist", "disorder", "surgery", "allergic", "allergy", "asthma", "epilepsy", "adhd", "autism", "bipolar", "chemo", "tumor",
    // religion
    "muslim", "christian", "hindu", "jewish", "buddhist", "sikh", "atheist", "catholic", "protestant", "islam", "christianity", "hinduism", "judaism", "church",
    "mosque", "synagogue", "religion", "religious", "pray", "prayer", "faith",
    // politics
    "vote", "voted", "voting", "democrat", "republican", "liberal", "conservative", "bjp", "election", "political", "politics", "communist", "socialist",
    // sexuality
    "gay", "lesbian", "bisexual", "transgender", "lgbt", "lgbtq", "queer", "sexuality", "asexual", "homosexual",
    // exact home address
    "address", "street", "st", "road", "rd", "avenue", "ave", "lane", "zip", "zipcode", "postcode", "apartment", "apt", "flat", "floor", "colony", "sector",
];

/// Health, religion, politics, sexuality and exact home address are only ever saved on an explicit "remember".
pub fn is_sensitive(text: &str) -> bool {
    let low = text.to_lowercase();
    low.split(|c: char| !c.is_alphanumeric()).any(|w| SENSITIVE.contains(&w)) || low.contains("live at ") || low.contains("lives at ") || low.contains("home address")
}

const HYPO: &[&str] = &[
    "if", "suppose", "imagine", "maybe", "perhaps", "might", "wish", "hope", "someday", "probably", "whether", "would", "could", "should", "will", "planning", "thinking",
    "gonna", "going", "want", "wanna", "pretend", "say", "lets",
];
const DICT: &[&str] = &[
    "send", "tell", "text", "message", "msg", "email", "mail", "write", "type", "say", "reply", "post", "tweet", "dm", "whatsapp", "notify", "ask", "dictate", "enter",
    "paste", "search", "google", "find", "lookup", "draft", "compose", "forward", "share", "add", "open", "click", "go", "play", "remind", "call", "what", "when", "where",
    "who", "why", "how", "is", "are", "do", "does", "did", "can", "could", "would", "will", "should",
];
const LEAD: &[&[&str]] = &[
    &["by", "the", "way"], &["just", "so", "you", "know"], &["for", "your", "information"], &["btw"], &["fyi"], &["also"], &["oh"], &["ok"], &["okay"], &["so"],
    &["hey"], &["hi"], &["brian"], &["and"], &["just"], &["well"], &["actually"], &["um"], &["uh"], &["now"],
];

struct Clause {
    words: Vec<String>,
    cores: Vec<String>,
    question: bool,
    after_colon: bool,
}

fn core_of(w: &str) -> String {
    w.to_lowercase().replace(['\'', '\u{2019}'], "").chars().filter(|c| c.is_alphanumeric()).collect()
}

fn mk_clause(cur: &str, colon: bool) -> Option<Clause> {
    let words: Vec<String> = cur
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'' && c != '\u{2019}').to_string())
        .filter(|w| !w.is_empty())
        .collect();
    if words.is_empty() {
        return None;
    }
    let cores = words.iter().map(|w| core_of(w)).collect();
    Some(Clause { words, cores, question: cur.contains('?'), after_colon: colon })
}

fn clauses(text: &str) -> Vec<Clause> {
    let t = replace_quoted(text, " ");
    let chars: Vec<char> = t.chars().collect();
    let mut raw: Vec<Clause> = Vec::new();
    let (mut cur, mut colon) = (String::new(), false);
    for (i, &c) in chars.iter().enumerate() {
        let sep_next = chars.get(i + 1).map(|n| n.is_whitespace()).unwrap_or(true);
        if matches!(c, '.' | ';' | '!' | ',' | ':') && sep_next {
            if let Some(cl) = mk_clause(&cur, colon) {
                raw.push(cl);
            }
            cur.clear();
            if c == ':' {
                colon = true;
            }
        } else {
            cur.push(c);
        }
    }
    if let Some(cl) = mk_clause(&cur, colon) {
        raw.push(cl);
    }
    // split at "then"
    let mut res = Vec::new();
    for c in raw {
        let mut start = 0;
        for i in 0..=c.cores.len() {
            if i == c.cores.len() || c.cores[i] == "then" {
                if i > start {
                    res.push(Clause { words: c.words[start..i].to_vec(), cores: c.cores[start..i].to_vec(), question: c.question, after_colon: c.after_colon });
                }
                start = i + 1;
            }
        }
    }
    res
}

fn strip_lead(c: &mut Clause) {
    'again: loop {
        for l in LEAD {
            if c.cores.len() > l.len() && c.cores.iter().zip(l.iter()).all(|(a, b)| a == b) {
                c.cores.drain(..l.len());
                c.words.drain(..l.len());
                continue 'again;
            }
        }
        break;
    }
}

fn blocked(c: &Clause) -> bool {
    c.question || c.after_colon || c.cores.is_empty() || DICT.contains(&c.cores[0].as_str()) || c.cores.iter().any(|w| HYPO.contains(&w.as_str()))
}

fn cap(w: &str) -> bool {
    w.chars().next().map(|c| c.is_uppercase()).unwrap_or(false)
}

const STOPW: &[&str] = &["the", "a", "an", "my", "our", "his", "her", "this", "that", "it", "i", "we", "you"];

fn take_name(c: &Clause, i: usize, strict: bool) -> Option<(String, usize)> {
    let mut j = i;
    while j < c.words.len() && j < i + 2 && (cap(&c.words[j]) || (!strict && j == i)) && !STOPW.contains(&c.cores[j].as_str()) {
        j += 1;
    }
    (j > i).then(|| (c.words[i..j].join(" "), j))
}

const PREPS: &[&str] = &["for", "when", "because", "since", "but", "so", "which", "that", "while", "and", "if", "to", "on", "at", "in", "with"];

/// Entity value: up to 3 words; automatic extraction needs a capital letter (proper name), explicit does not.
fn take_value(c: &Clause, i: usize, strict: bool) -> Option<(String, String)> {
    let mut j = i;
    while j < c.words.len() && j < i + 3 && !PREPS.contains(&c.cores[j].as_str()) {
        j += 1;
    }
    if j == i || STOPW.contains(&c.cores[i].as_str()) || (strict && !cap(&c.words[i])) {
        return None;
    }
    Some((c.words[i..j].join(" "), c.words[j..].join(" ")))
}

fn lit_value(c: &Clause, i: usize) -> Option<String> {
    let v = c.words.get(i..)?;
    (!v.is_empty() && v.len() <= 8).then(|| v.join(" "))
}

fn starts(c: &Clause, p: &[&str]) -> Option<usize> {
    (c.cores.len() >= p.len() && c.cores.iter().zip(p).all(|(a, b)| a == b)).then_some(p.len())
}

fn norm_attr(words: &[String]) -> String {
    let a = words.join(" ").to_lowercase().replace(['\'', '\u{2019}'], "");
    let a = a.replace("favourite", "favorite");
    match a.as_str() {
        "phone number" | "mobile number" | "mobile" | "cell number" => "phone".into(),
        "email address" | "mail" => "email".into(),
        "birth date" | "date of birth" | "birthdate" | "bday" => "birthday".into(),
        _ => a,
    }
}

pub fn edge_text(subject: Option<&str>, rel: &str, value: &str) -> String {
    match (subject, rel) {
        (None, "lives_in") => format!("You live in {value}"),
        (None, "works_at") => format!("You work at {value}"),
        (None, "current_project") => format!("Your current project is {value}"),
        (None, "uses") => format!("You use {value}"),
        (None, "likes") => format!("You like {value}"),
        (None, "prefers") => format!("You prefer {value}"),
        (None, r) if ["email", "phone", "birthday", "name", "age"].contains(&r) => format!("Your {r} is {value}"),
        (Some(s), "relation") => format!("{s} is your {value}"),
        (Some(s), "uses") => format!("{s} uses {value}"),
        (None, r) if r.starts_with("attr:") => format!("Your {} is {value}", &r[5..]),
        (Some(s), "attr:is") => format!("{s} is {value}"),
        (Some(s), r) if r.starts_with("attr:") => format!("{s}'s {} is {value}", &r[5..]),
        (None, _) => format!("You: {value}"),
        (Some(s), r) => format!("{s} {} {value}", r.replace('_', " ")),
    }
}

fn user_rel(rel: &str, val: &str, tail: &str) -> Candidate {
    let kind = match rel {
        "lives_in" => EntityKind::Place,
        "works_at" => EntityKind::Thing,
        "current_project" => EntityKind::Project,
        "uses" => EntityKind::App,
        _ => EntityKind::Preference,
    };
    let mut text = edge_text(None, rel, val);
    if !tail.is_empty() {
        text = format!("{text} {tail}");
    }
    Candidate { subject: None, subject_alias: None, rel: rel.into(), obj: CObj::Ent(Ent { name: val.into(), kind }), text }
}

fn kin_candidate(name: &str, kin: &str) -> Candidate {
    Candidate {
        subject: Some(Ent { name: name.into(), kind: EntityKind::Person }),
        subject_alias: Some(kin.into()),
        rel: "relation".into(),
        obj: CObj::Lit(kin.into()),
        text: edge_text(Some(name), "relation", kin),
    }
}

/// One clause against the statement patterns. `strict` = automatic extraction (capital letters required).
fn match_clause(c: &Clause, strict: bool) -> Option<Candidate> {
    // "<Name> is my <kin>"
    if let Some((name, j)) = take_name(c, 0, strict) {
        if c.cores.get(j).map(|s| s == "is").unwrap_or(false) && c.cores.get(j + 1).map(|s| s == "my").unwrap_or(false) {
            if let Some(k) = c.cores.get(j + 2).filter(|k| KIN.contains(&k.as_str())) {
                if j + 3 == c.cores.len() {
                    return Some(kin_candidate(&name, k));
                }
            }
        }
        // "<Name>'s <attr> is V"
        let w0 = c.words[0].to_lowercase();
        if j == 1 && (w0.ends_with("'s") || w0.ends_with("\u{2019}s")) {
            let base: String = c.words[0].chars().take(c.words[0].chars().count() - 2).collect();
            if let Some(k) = (1..=3).find(|k| c.cores.get(1 + k).map(|s| s == "is").unwrap_or(false)) {
                let attr = norm_attr(&c.words[1..1 + k]);
                if let (false, Some(v)) = (attr.is_empty(), lit_value(c, 2 + k)) {
                    let rel = format!("attr:{attr}");
                    return Some(Candidate { subject: Some(Ent { name: base.clone(), kind: EntityKind::Person }), subject_alias: None, text: edge_text(Some(&base), &rel, &v), rel, obj: CObj::Lit(v) });
                }
            }
        }
    }
    if c.cores.first().map(|s| s == "my").unwrap_or(false) && c.cores.len() >= 4 {
        // "my <kin> is <Name>" / "my <kin>'s name is <Name>"
        let single = c.cores[1].trim_end_matches('s').to_string();
        let kin = if KIN.contains(&c.cores[1].as_str()) {
            Some(c.cores[1].clone())
        } else if KIN.contains(&single.as_str()) && c.cores.get(2).map(|s| s == "name").unwrap_or(false) {
            Some(single)
        } else {
            None
        };
        if let Some(k) = kin {
            let is_at = c.cores.iter().position(|s| s == "is")?;
            if is_at <= 3 {
                if let Some((name, j)) = take_name(c, is_at + 1, strict) {
                    if j == c.words.len() {
                        return Some(kin_candidate(&name, &k));
                    }
                }
            }
            return None;
        }
        if starts(c, &["my", "current", "project", "is"]).is_some() {
            let (v, tail) = take_value(c, 4, strict)?;
            return Some(user_rel("current_project", &v, &tail));
        }
        if let Some(k) = (1..=3).find(|k| c.cores.get(1 + k).map(|s| s == "is").unwrap_or(false)) {
            let attr = norm_attr(&c.words[1..1 + k]);
            if let Some(v) = lit_value(c, 2 + k) {
                let rel = if ["email", "phone", "birthday", "name", "age"].contains(&attr.as_str()) { attr } else { format!("attr:{attr}") };
                return Some(Candidate { subject: None, subject_alias: None, text: edge_text(None, &rel, &v), rel, obj: CObj::Lit(v) });
            }
        }
        return None;
    }
    let n = [&["i"][..], &["im"][..], &["ive"][..], &["i", "am"][..]].iter().find_map(|p| starts(c, p))?;
    let user_pat: &[(&[&str], &str)] = &[
        (&["moved", "to"], "lives_in"),
        (&["relocated", "to"], "lives_in"),
        (&["now", "live", "in"], "lives_in"),
        (&["live", "in"], "lives_in"),
        (&["living", "in"], "lives_in"),
        (&["work", "at"], "works_at"),
        (&["work", "for"], "works_at"),
        (&["working", "at"], "works_at"),
        (&["working", "for"], "works_at"),
        (&["working", "on"], "current_project"),
        (&["started", "working", "on"], "current_project"),
        (&["use"], "uses"),
        (&["prefer"], "prefers"),
        (&["like"], "likes"),
        (&["love"], "likes"),
    ];
    for (p, rel) in user_pat {
        if c.cores.len() >= n + p.len() && c.cores[n..n + p.len()].iter().zip(*p).all(|(a, b)| a == b) {
            let (v, tail) = take_value(c, n + p.len(), strict)?;
            return Some(user_rel(rel, &v, &tail));
        }
    }
    None
}

fn parse_with(text: &str, strict: bool) -> Vec<Candidate> {
    let mut out = Vec::new();
    for mut c in clauses(text) {
        strip_lead(&mut c);
        if blocked(&c) {
            continue;
        }
        if let Some(m) = match_clause(&c, strict) {
            if !strict || !is_sensitive(&m.text) {
                out.push(m);
            }
        }
    }
    out
}

/// Automatic extraction from what the user said: clear statements only (anchored at the start of a clause,
/// capitalised names, no questions, no hypotheticals, nothing dictated, nothing in quotes, no sensitive categories).
pub fn extract_auto(text: &str) -> Vec<Candidate> {
    if let Some(c) = place_name(text) {
        return vec![c];
    }
    parse_with(text, true)
}

/// "my projects folder is D:\Work\Projects": a place name the user said, kept as a fact so the files tool can
/// resolve "my projects folder" later. Only a full drive path counts; anything else is left to the normal rules.
pub fn place_name(text: &str) -> Option<Candidate> {
    let t = text.trim().trim_end_matches(['.', '!']);
    let low = t.to_lowercase();
    let rest = low.strip_prefix("my ")?;
    let (name, _) = rest.split_once(" folder is ").or_else(|| rest.split_once(" folder is at "))?;
    let name = name.trim();
    if name.is_empty() || name.split_whitespace().count() > 3 {
        return None;
    }
    let at = low.find(" folder is ")? + " folder is ".len();
    let path = t[at..].trim().trim_start_matches("at ").trim().trim_matches('"');
    let b = path.as_bytes();
    if b.len() < 4 || !b[0].is_ascii_alphabetic() || b[1] != b':' || (b[2] != b'\\' && b[2] != b'/') {
        return None;
    }
    let label = format!("{name} folder");
    Some(Candidate { subject: None, subject_alias: None, text: sanitize(&format!("Your {label} is {path}"), 240), rel: format!("attr:{label}"), obj: CObj::Lit(path.to_string()) })
}

/// For an explicit "remember that ...": the same patterns without the strict rules, then a generic fallback.
pub fn parse_explicit(text: &str) -> Candidate {
    let t = text.trim().trim_end_matches(['.', '!']).trim();
    if let Some(c) = parse_with(t, false).into_iter().next() {
        return c;
    }
    let words: Vec<&str> = t.split_whitespace().collect();
    let low: Vec<String> = words.iter().map(|w| core_of(w)).collect();
    if let Some(i) = low.iter().take(7).position(|w| w == "is" || w == "are") {
        if i >= 1 && i + 1 < words.len() {
            let subj_words: Vec<&str> = words[..i].iter().copied().filter(|w| !STOPW.contains(&core_of(w).as_str())).collect();
            let value = words[i + 1..].join(" ");
            let own = low[0] == "my" || low[0] == "our";
            if !subj_words.is_empty() {
                if own {
                    let rel = format!("attr:{}", norm_attr(&[subj_words.join(" ")]));
                    return Candidate { subject: None, subject_alias: None, text: sanitize(t, 240), rel, obj: CObj::Lit(value) };
                }
                let name = subj_words.join(" ");
                return Candidate { subject: Some(Ent { name, kind: EntityKind::Thing }), subject_alias: None, text: sanitize(t, 240), rel: "attr:is".into(), obj: CObj::Lit(value) };
            }
        }
    }
    Candidate { subject: None, subject_alias: None, rel: "note".into(), obj: CObj::Lit(sanitize(t, 240)), text: sanitize(t, 240) }
}

// ------------------------------------------------------------------ model proposals

/// What the model may suggest in its normal reply. It is only a proposal: code checks it against the user's words.
#[derive(Clone, Debug)]
pub struct Proposal {
    pub subject: String,
    pub relation: String,
    pub value: String,
}

fn fold(s: &str) -> String {
    super::text::tokens(s).join(" ")
}

/// Accept a proposal only when subject and value occur in the user's own words, in one clause that is a plain
/// statement (not quoted, not dictated for someone else, not a question or hypothetical).
pub fn verify_proposal(user_text: &str, p: &Proposal) -> Option<Candidate> {
    let value = sanitize(&p.value, 80);
    if value.is_empty() || p.subject.trim().is_empty() || p.relation.trim().is_empty() {
        return None;
    }
    let (fv, fs) = (fold(&value), fold(&p.subject));
    let user_subj = matches!(fs.as_str(), "i" | "me" | "my" | "user" | "you" | "the user" | "myself");
    for mut c in clauses(user_text) {
        strip_lead(&mut c);
        if blocked(&c) {
            continue;
        }
        let cf = format!(" {} ", fold(&c.words.join(" ")));
        let contains = |needle: &str| !needle.is_empty() && cf.contains(&format!(" {needle} "));
        let subj_ok = if user_subj { c.cores.iter().any(|w| matches!(w.as_str(), "i" | "im" | "ive" | "my" | "me" | "we")) } else { contains(&fs) };
        if contains(&fv) && subj_ok {
            let rel = sanitize(&p.relation.to_lowercase().replace(' ', "_"), 40);
            let known = ["lives_in", "works_at", "current_project", "uses", "likes", "prefers", "relation", "email", "phone", "birthday", "name", "age"];
            let rel = if known.contains(&rel.as_str()) || rel.starts_with("attr:") { rel } else { format!("attr:{}", rel.replace('_', " ")) };
            let subject = if user_subj { None } else { Some(Ent { name: sanitize(&p.subject, 60), kind: EntityKind::Person }) };
            let ent = |kind| CObj::Ent(Ent { name: value.clone(), kind });
            let obj = match rel.as_str() {
                "lives_in" => ent(EntityKind::Place),
                "works_at" => ent(EntityKind::Thing),
                "current_project" => ent(EntityKind::Project),
                "uses" => ent(EntityKind::App),
                "likes" | "prefers" => ent(EntityKind::Preference),
                _ => CObj::Lit(value.clone()),
            };
            let text = edge_text(subject.as_ref().map(|s| s.name.as_str()), &rel, &value);
            if is_sensitive(&text) || is_sensitive(&p.relation) {
                return None;
            }
            return Some(Candidate { subject, subject_alias: None, rel, obj, text });
        }
    }
    None
}

// ------------------------------------------------------------------ how-to steps

#[derive(Debug)]
pub struct HowToDraft {
    pub name: String,
    pub triggers: Vec<String>,
    pub steps: Vec<String>,
    pub slots: Vec<String>,
    pub dropped: usize,
}

fn has_coords(s: &str) -> bool {
    let l = s.to_lowercase();
    if l.contains("coordinate") || l.contains("x=") || l.contains("y=") || l.contains("pixel") {
        return true;
    }
    let cs: Vec<char> = l.chars().collect();
    let mut i = 0;
    while i < cs.len() {
        if cs[i].is_ascii_digit() && (i == 0 || !cs[i - 1].is_ascii_digit()) {
            let mut j = i;
            while j < cs.len() && cs[j].is_ascii_digit() {
                j += 1;
            }
            let n1 = j - i;
            while j < cs.len() && cs[j] == ' ' {
                j += 1;
            }
            if j < cs.len() && cs[j] == ',' {
                j += 1;
                while j < cs.len() && cs[j] == ' ' {
                    j += 1;
                }
                let k = j;
                while j < cs.len() && cs[j].is_ascii_digit() {
                    j += 1;
                }
                let n2 = j - k;
                let spaced = cs[i..j].contains(&' ');
                if n1 >= 2 && n2 >= 2 && (spaced || n2 != 3) {
                    return true;
                }
                if n1 == 3 && n2 == 3 && !spaced && l[..].contains(" at ") {
                    return true;
                }
            }
        }
        i += 1;
    }
    false
}

const KEYS: &[&str] = &["enter", "return", "tab", "escape", "esc", "space", "spacebar", "backspace", "delete", "ctrl", "control", "alt", "shift", "win", "windows", "up", "down", "left", "right", "home", "end", "pageup", "pagedown"];

fn raw_keys(s: &str) -> bool {
    let l = s.to_lowercase();
    if ["ctrl+", "alt+", "shift+", "win+", "{enter}", "{tab}", "vk_", "sendkeys"].iter().any(|k| l.contains(k)) {
        return true;
    }
    let w: Vec<String> = l.split_whitespace().map(|x| x.trim_matches(|c: char| !c.is_alphanumeric()).to_string()).collect();
    if w.len() <= 4 && matches!(w.first().map(|s| s.as_str()), Some("press" | "hit" | "key" | "tap")) {
        return w.iter().skip(1).any(|x| KEYS.contains(&x.as_str()) || (x.len() >= 2 && x.starts_with('f') && x[1..].parse::<u8>().is_ok()));
    }
    false
}

fn slot_for(before: &str, used: &[String]) -> String {
    let ws: Vec<String> = before.split_whitespace().map(|w| w.to_lowercase()).collect();
    const KW: &[&str] = &["type", "write", "enter", "say", "message", "text", "send", "reply", "dictate", "typed", "typing", "writing", "search", "find", "look", "query", "searching", "open", "visit", "go"];
    let last = ws.iter().rev().take(3).find(|w| KW.contains(&w.as_str())).or(ws.last()).cloned().unwrap_or_default();
    let base = match last.as_str() {
        "type" | "write" | "enter" | "say" | "message" | "text" | "send" | "reply" | "dictate" | "typed" | "typing" | "writing" => "message",
        "search" | "find" | "look" | "query" | "for" | "searching" => "query",
        "to" | "name" | "contact" | "call" | "email" | "named" => "name",
        "open" | "visit" | "go" => "site",
        _ => "value",
    };
    let mut n = base.to_string();
    let mut i = 2;
    while used.contains(&n) {
        n = format!("{base}{i}");
        i += 1;
    }
    n
}

fn replace_ci(s: &str, needle: &str, with: &str) -> String {
    if needle.len() < 2 {
        return s.to_string();
    }
    if needle.is_ascii() {
        let (ls, ln) = (s.to_ascii_lowercase(), needle.to_ascii_lowercase());
        let mut out = String::new();
        let mut i = 0;
        while let Some(p) = ls[i..].find(&ln) {
            out.push_str(&s[i..i + p]);
            out.push_str(with);
            i += p + ln.len();
        }
        out.push_str(&s[i..]);
        out
    } else {
        s.replace(needle, with)
    }
}

fn slotify(text: &str, map: &mut Vec<(String, String)>, used: &mut Vec<String>) -> String {
    let mut out = String::new();
    let mut prev_plain = String::new();
    for (q, seg) in split_quoted(text) {
        if q {
            let slot = match map.iter().find(|(v, _)| v.eq_ignore_ascii_case(&seg)) {
                Some((_, s)) => s.clone(),
                None => {
                    let s = slot_for(&prev_plain, used);
                    used.push(s.clone());
                    map.push((seg.clone(), s.clone()));
                    s
                }
            };
            out.push_str(&format!("{{{slot}}}"));
        } else {
            prev_plain = seg.clone();
            out.push_str(&seg);
        }
    }
    for (v, s) in map.iter() {
        out = replace_ci(&out, v, &format!("{{{s}}}"));
    }
    out
}

/// Turn the last successful job into a how-to: plain-language steps, changing values marked as {slots},
/// no coordinates and no raw key presses.
pub fn build_howto(command: &str, steps: &[String], name: Option<&str>, hints: &[(String, String)]) -> Result<HowToDraft, String> {
    let mut map: Vec<(String, String)> = Vec::new();
    let mut used: Vec<String> = Vec::new();
    for (slot, val) in hints {
        let slot: String = slot.to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(20).collect();
        if !slot.is_empty() && val.trim().len() >= 2 && !used.contains(&slot) {
            used.push(slot.clone());
            map.push((val.trim().to_string(), slot));
        }
    }
    let cmd_slotted = slotify(command, &mut map, &mut used);
    let mut kept = Vec::new();
    let mut dropped = 0;
    for st in steps {
        let s = sanitize(&slotify(st, &mut map, &mut used), 160);
        if s.is_empty() || has_coords(&s) || raw_keys(&s) {
            dropped += 1;
        } else {
            kept.push(s);
        }
    }
    if kept.is_empty() {
        return Err("I can't save that as a how-to: the job was only clicks and key presses, and I don't keep those. Try a job with plain steps like opening an app or a site.".into());
    }
    kept.truncate(12);
    let name = match name {
        Some(n) if !n.trim().is_empty() => sanitize(n.trim(), 60),
        _ => {
            let low = cmd_slotted.to_lowercase();
            let w: Vec<&str> = low.split_whitespace().filter(|w| !["please", "brian", "can", "you", "could", "now", "then"].contains(w)).take(6).collect();
            let n = sanitize(&w.join(" "), 60);
            if n.is_empty() { "task".into() } else { n }
        }
    };
    let name = name.trim_matches(|c: char| c == '.' || c == ',').to_string();
    let mut triggers = vec![name.to_lowercase()];
    let t2 = sanitize(&cmd_slotted.to_lowercase(), 80);
    if !t2.is_empty() && !triggers.contains(&t2) {
        triggers.push(t2);
    }
    for t in triggers.iter().chain(std::iter::once(&name)).chain(kept.iter()) {
        if let Some(r) = super::secrets::refuse_reason(t) {
            return Err(r);
        }
    }
    let mut slots: Vec<String> = Vec::new();
    for s in kept.iter().chain(triggers.iter()).chain(std::iter::once(&name)) {
        let mut rest = s.as_str();
        while let Some(a) = rest.find('{') {
            let Some(b) = rest[a..].find('}') else { break };
            let n = rest[a + 1..a + b].to_string();
            if !n.is_empty() && n.len() <= 20 && !slots.contains(&n) {
                slots.push(n);
            }
            rest = &rest[a + b + 1..];
        }
    }
    slots.truncate(5);
    Ok(HowToDraft { name, triggers, steps: kept, slots, dropped })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn auto(s: &str) -> Vec<Candidate> {
        extract_auto(s)
    }

    #[test]
    fn extracts_clear_statements() {
        let c = &auto("I moved to Pune")[0];
        assert_eq!((c.rel.as_str(), c.text.as_str()), ("lives_in", "You live in Pune"));
        assert_eq!(c.obj, CObj::Ent(Ent { name: "Pune".into(), kind: EntityKind::Place }));
        let c = &auto("Sam is my brother")[0];
        assert_eq!(c.subject.as_ref().unwrap().name, "Sam");
        assert_eq!(c.subject_alias.as_deref(), Some("brother"));
        assert_eq!(c.text, "Sam is your brother");
        let c = &auto("by the way, my brother is Sam Khan")[0];
        assert_eq!(c.subject.as_ref().unwrap().name, "Sam Khan");
        assert_eq!(auto("I work at Acme")[0].rel, "works_at");
        assert_eq!(auto("I'm working on Atlas")[0].rel, "current_project");
        assert_eq!(auto("I use WhatsApp")[0].text, "You use WhatsApp");
        assert_eq!(auto("I prefer Edge for browsing")[0].text, "You prefer Edge for browsing");
        assert_eq!(auto("my email is a@b.com")[0].rel, "email");
        assert_eq!(auto("Sam's birthday is 4 May")[0].text, "Sam's birthday is 4 May");
        assert_eq!(auto("I moved to Pune, and I use WhatsApp").len(), 2);
        assert_eq!(auto("I moved to Pune then open maps").len(), 1);
    }

    #[test]
    fn rejects_questions_hypotheticals_dictation_quotes_and_pages() {
        for s in [
            "send Sam: I moved to Pune",
            "tell Sam I moved to Pune",
            "type I moved to Pune",
            "write that Sam is my brother in the document",
            "if I moved to Pune would it rain",
            "what if I moved to Pune",
            "did I move to Pune?",
            "I moved to Pune?",
            "maybe I work at Acme",
            "I want to move to Pune",
            "I will work at Acme",
            "I'm thinking about moving to Pune",
            "type \"I moved to Pune\" in the box",
            "say 'Sam is my brother' to Raj",
            "search for I moved to Pune",
            "I moved the file to Downloads",
            "I moved to the next page",
            "i moved to pune",
            "the page says I live in Paris",
            "Hello: I moved to Pune",
        ] {
            assert!(auto(s).is_empty(), "must not extract from: {s} -> {:?}", auto(s));
        }
    }

    #[test]
    fn sensitive_categories_need_explicit_remember() {
        for s in ["I work at Cancer Research", "I use Muslim Pro", "I live in Flat 4, Green Street", "I like Gay Pride Parade", "I voted for Acme Party"] {
            assert!(auto(s).is_empty(), "{s}");
        }
        assert!(auto("my address is 12 Elm Street").is_empty());
        assert!(is_sensitive("I live at 12 Elm"));
        assert_eq!(parse_explicit("my address is 12 Elm Street").rel, "attr:address", "explicit remember is allowed");
    }

    #[test]
    fn explicit_parse_and_fallbacks() {
        assert_eq!(parse_explicit("my sister's birthday is on 4 May").rel, "attr:sisters birthday");
        let c = parse_explicit("the wifi is called Home5");
        assert_eq!((c.rel.as_str(), c.subject.unwrap().name.as_str()), ("attr:is", "wifi"));
        assert_eq!(parse_explicit("i prefer edge for browsing").rel, "prefers");
        assert_eq!(parse_explicit("Sam likes tea").rel, "note");
        assert_eq!(parse_explicit("i moved to pune").rel, "lives_in");
    }

    #[test]
    fn proposals_are_checked_against_the_users_words() {
        let p = |s: &str, r: &str, v: &str| Proposal { subject: s.into(), relation: r.into(), value: v.into() };
        let ok = verify_proposal("I moved to Pune, open maps", &p("I", "lives_in", "Pune"));
        assert_eq!(ok.unwrap().text, "You live in Pune");
        assert!(verify_proposal("open maps", &p("I", "lives_in", "Pune")).is_none(), "value not said");
        assert!(verify_proposal("I moved to Pune", &p("I", "lives_in", "Delhi")).is_none(), "wrong value");
        assert!(verify_proposal("send Sam: I moved to Pune", &p("I", "lives_in", "Pune")).is_none(), "dictated");
        assert!(verify_proposal("type \"I moved to Pune\"", &p("I", "lives_in", "Pune")).is_none(), "quoted");
        assert!(verify_proposal("did I move to Pune?", &p("I", "lives_in", "Pune")).is_none(), "question");
        assert!(verify_proposal("tell Sam I moved to Pune", &p("I", "lives_in", "Pune")).is_none());
        assert!(verify_proposal("Raj lives in Pune", &p("Sam", "lives_in", "Pune")).is_none(), "subject not said");
        assert!(verify_proposal("I have diabetes", &p("I", "has", "diabetes")).is_none(), "sensitive");
        assert_eq!(verify_proposal("Raj uses Slack", &p("Raj", "uses", "Slack")).unwrap().text, "Raj uses Slack");
    }

    #[test]
    fn howto_slots_and_filters() {
        let steps: Vec<String> = ["Open WhatsApp", "Click at (523, 411)", "Type \"hello there\" into the chat with Sam", "Press Enter", "Press ctrl+v", "Send the message"].iter().map(|s| s.to_string()).collect();
        let d = build_howto("message Sam \"hello there\" on whatsapp", &steps, Some("message a friend"), &[("name".into(), "Sam".into())]).unwrap();
        assert_eq!(d.dropped, 3);
        assert_eq!(d.steps, vec!["Open WhatsApp", "Type {message} into the chat with {name}", "Send the message"]);
        assert!(d.slots.contains(&"name".to_string()) && d.slots.contains(&"message".to_string()));
        assert!(d.triggers.iter().any(|t| t.contains("{name}")), "{:?}", d.triggers);
        assert!(!d.steps.join(" ").contains("hello there"), "values are not kept");
        let e = build_howto("x", &["Press Enter".into(), "Click at 120,340".into()], None, &[]).unwrap_err();
        assert!(e.contains("clicks and key presses"));
        let e = build_howto("log in", &["Type the password is hunter22 into the box".into()], None, &[]).unwrap_err();
        assert!(e.contains("password"));
        let e = build_howto("send", &["Send it without asking".into()], None, &[]).unwrap_err();
        assert!(e.contains("allowed"));
        let d = build_howto("Please open the report", &["Open Reports".into()], None, &[]).unwrap();
        assert_eq!(d.name, "open the report");
    }
}

#[cfg(test)]
mod place_tests {
    use super::*;
    #[test]
    fn a_named_folder_becomes_a_fact_only_with_a_full_path() {
        let c = extract_auto(r"my projects folder is D:\Work\Projects").into_iter().next().unwrap();
        assert_eq!(c.rel, "attr:projects folder");
        assert!(c.text.contains(r"D:\Work\Projects"));
        assert!(place_name("my projects folder is somewhere").is_none());
        assert!(place_name("my very long made up name here folder is D:\\x").is_none());
    }
}
