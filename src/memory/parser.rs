//! Local command parser for memory commands. No model call, forgiving about speech recognition, and strict about
//! ordinary commands: "remember to click save", "open Remember The Milk" and "search for how to remember names"
//! are NOT memory commands. When it is ambiguous the answer is `NotMemory`.

use super::time::{civil_from_days, days_from_civil, weekday};

#[derive(Clone, Debug, PartialEq)]
pub enum DateSpec {
    Today,
    Yesterday,
    /// 0 = Sunday; the most recent such day (today counts); "last friday" is a week back when it is today
    Weekday(u32, bool),
    Ymd { y: Option<i32>, m: u32, d: u32 },
    /// "5/3/2026": day first or month first?
    Ambiguous,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Parsed {
    NotMemory,
    RememberFact(String),
    RememberHowTo { name: Option<String> },
    Recall { topic: Option<String> },
    History(DateSpec),
    LastTime(String),
    ForgetTopic(String),
    ForgetThat,
    ForgetEverything,
    ForgetRecent,
    SkipEpisode,
}

fn core(w: &str) -> String {
    w.to_lowercase().replace(['\'', '\u{2019}'], "").chars().filter(|c| c.is_alphanumeric()).collect()
}

const FILL: &[&str] = &["please", "hey", "hi", "ok", "okay", "brian", "bryan", "brion", "can", "could", "would", "will", "you", "kindly", "just", "now", "also", "and", "then", "so", "uh", "um"];

struct Words<'a> {
    raw: Vec<&'a str>,
    c: Vec<String>,
}

impl<'a> Words<'a> {
    fn new(text: &'a str) -> Words<'a> {
        let mut raw: Vec<&str> = text.split_whitespace().collect();
        let mut c: Vec<String> = raw.iter().map(|w| core(w)).collect();
        let mut s = 0;
        while s + 1 < c.len() && (FILL.contains(&c[s].as_str()) || c[s].is_empty()) {
            s += 1;
        }
        raw.drain(..s);
        c.drain(..s);
        Words { raw, c }
    }
    fn at(&self, i: usize) -> &str {
        self.c.get(i).map(|s| s.as_str()).unwrap_or("")
    }
    fn is(&self, i: usize, alts: &[&str]) -> bool {
        alts.contains(&self.at(i))
    }
    fn tail(&self, from: usize) -> String {
        let t = self.raw.get(from..).unwrap_or(&[]).join(" ");
        t.trim().trim_end_matches(['.', '!', ',', ';', '?']).trim().to_string()
    }
}

const FIRST_PERSON: &[&str] = &["my", "our", "i", "im", "ive", "we", "his", "her", "their", "mine", "me"];
const COPULA: &[&str] = &["is", "are", "means", "lives", "works", "likes", "prefers", "uses", "was"];
const ACTION_VERBS: &[&str] = &[
    "send", "open", "create", "write", "post", "book", "order", "check", "find", "copy", "download", "upload", "share", "schedule", "make", "add", "email", "message", "text", "call", "play",
    "search", "read", "reply", "forward", "log", "print", "update", "fill", "submit", "pay", "back", "clean", "start", "close", "export", "import", "sort", "rename", "move", "delete", "organize",
];
const FILE_WORDS: &[&str] = &["pdf", "docx", "doc", "txt", "png", "jpg", "jpeg", "csv", "xlsx", "html", "file", "copy", "draft", "template", "image", "text", "word", "excel", "zip"];

fn parse_remember(w: &Words) -> Parsed {
    // remember how to do this [as NAME]
    if w.is(1, &["how"]) {
        let mut i = 2;
        if w.is(i, &["to", "i", "you", "we"]) {
            i += 1;
        }
        if w.is(i, &["do", "did", "does", "made", "make", "do it"]) {
            i += 1;
        }
        if w.is(i, &["this", "that", "it"]) {
            i += 1;
            if w.is(i, &["task", "job", "one", "thing"]) {
                i += 1;
            }
            if i >= w.c.len() {
                return Parsed::RememberHowTo { name: None };
            }
            if w.is(i, &["as", "under", "called", "named"]) {
                let n = w.tail(i + 1);
                return if n.is_empty() { Parsed::RememberHowTo { name: None } } else { Parsed::RememberHowTo { name: Some(n) } };
            }
        }
        return Parsed::NotMemory;
    }
    // remember this as NAME
    if w.is(1, &["this", "that"]) && (w.is(2, &["as", "called", "named", "under", "task", "job", "process", "workflow"]) || w.c.len() == 2) {
        let mut i = 2;
        if w.is(i, &["task", "job", "process", "workflow"]) {
            i += 1;
        }
        if w.is(i, &["as", "called", "named", "under"]) {
            let n = w.tail(i + 1);
            if !n.is_empty() {
                return Parsed::RememberHowTo { name: Some(n) };
            }
        }
        return Parsed::NotMemory;
    }
    if w.is(1, &["to", "me", "what", "when", "where", "who", "why", "which", "if", "whether", "how", "it", "all", "everything", "everyone", "anything"]) || w.c.len() < 3 {
        return Parsed::NotMemory;
    }
    if w.is(1, &["that"]) {
        let p = w.tail(2);
        let wc = w.c.len() - 2;
        let has_marker = w.c[2..].iter().take(7).any(|x| COPULA.contains(&x.as_str())) || w.is(2, FIRST_PERSON);
        let cjk = p.chars().any(|c| matches!(c as u32, 0x3040..=0x9FFF)) && p.chars().count() >= 6;
        return if !p.is_empty() && (wc >= 4 || has_marker || cjk) { Parsed::RememberFact(p) } else { Parsed::NotMemory };
    }
    // bare "remember X": only for a statement that is clearly about the user or has a verb of being
    let first_person = w.is(1, FIRST_PERSON);
    let copula = w.c[1..].iter().take(6).any(|x| COPULA.contains(&x.as_str()));
    if (first_person || copula) && w.c.len() >= 4 {
        let p = w.tail(1);
        if !p.is_empty() {
            return Parsed::RememberFact(p);
        }
    }
    Parsed::NotMemory
}

fn parse_save_as(w: &Words) -> Parsed {
    // save this as NAME: only when NAME starts with an action verb and is not a file type
    let mut i = 1;
    if !w.is(i, &["this", "that", "it"]) {
        return Parsed::NotMemory;
    }
    i += 1;
    if w.is(i, &["task", "job", "workflow", "routine"]) {
        i += 1;
    }
    if !w.is(i, &["as", "under", "called", "named"]) {
        return Parsed::NotMemory;
    }
    i += 1;
    let name = w.tail(i);
    let nw: Vec<&str> = name.split_whitespace().collect();
    let last = nw.last().map(|x| core(x)).unwrap_or_default();
    if nw.len() < 2 || name.contains('.') || !ACTION_VERBS.contains(&core(nw[0]).as_str()) || FILE_WORDS.contains(&last.as_str()) {
        return Parsed::NotMemory;
    }
    Parsed::RememberHowTo { name: Some(name) }
}

fn parse_forget(w: &Words) -> Parsed {
    let r = &w.c[1..];
    if r.is_empty() {
        return Parsed::NotMemory;
    }
    let rs: Vec<&str> = r.iter().map(|s| s.as_str()).collect();
    match rs.as_slice() {
        ["everything"] | ["everything", "you", "know" | "remember"] | ["everything", "about", "me"] | ["all", "memory" | "memories"] | ["all", "my" | "your" | "the", "memory" | "memories"] | ["your", "memory"] | ["all", "of", "it", "now"] => {
            return Parsed::ForgetEverything
        }
        ["recent", "tasks"] | ["the", "recent", "tasks"] | ["my", "recent", "tasks"] | ["recent", "task"] => return Parsed::ForgetRecent,
        ["that"] | ["that", "one"] | ["that", "fact"] | ["that", "please"] => return Parsed::ForgetThat,
        // brain.rs already treats these as "stop"
        ["it"] | ["this"] | ["about", "it"] | ["about", "that"] | ["it", "please"] | ["this", "one"] | ["them"] | ["about", "this"] => return Parsed::NotMemory,
        _ => {}
    }
    let mut from = 1;
    if w.is(1, &["about"]) {
        from = 2;
    }
    let topic = w.tail(from);
    let n = topic.split_whitespace().count();
    if n == 0 || n > 10 || w.c.iter().any(|x| x == "then") || w.c.windows(2).any(|p| p[0] == "and" && matches!(p[1].as_str(), "open" | "click" | "go" | "then" | "send")) {
        return Parsed::NotMemory;
    }
    Parsed::ForgetTopic(topic)
}

/// Date words after "what did you do ...". None when other words are in the way (then it is not a history question).
pub fn parse_datespec(words: &[String]) -> Option<DateSpec> {
    const MONTHS: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];
    const DAYS: [&str; 7] = ["sunday", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday"];
    const OK: &[&str] = &["on", "the", "of", "earlier", "this", "please", "again", "so", "far", "for", "at", "in", "th", "st", "nd", "rd"];
    let w: Vec<String> = words.iter().map(|x| x.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase()).filter(|x| !x.is_empty()).collect();
    let mut spec: Option<DateSpec> = None;
    let mut last = false;
    let (mut day, mut month, mut year): (Option<u32>, Option<u32>, Option<i32>) = (None, None, None);
    for x in &w {
        let m3 = |full: &str| x.len() >= 3 && full.starts_with(x.as_str()) && (x.len() == 3 || x == full);
        if x == "today" || x == "tonight" {
            spec = Some(DateSpec::Today);
        } else if x == "yesterday" {
            spec = Some(DateSpec::Yesterday);
        } else if x == "last" {
            last = true;
        } else if let Some(i) = DAYS.iter().position(|d| m3(d)) {
            spec = Some(DateSpec::Weekday(i as u32, last));
        } else if let Some(i) = MONTHS.iter().position(|d| m3(d)) {
            month = Some(i as u32 + 1);
        } else if let Some(iso) = x.split('-').collect::<Vec<_>>().as_slice().get(..3).filter(|p| p.iter().all(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))) {
            let (a, b, c) = (iso[0].parse::<i32>().ok()?, iso[1].parse::<u32>().ok()?, iso[2].parse::<u32>().ok()?);
            if iso[0].len() == 4 && (1..=12).contains(&b) && (1..=31).contains(&c) {
                spec = Some(DateSpec::Ymd { y: Some(a), m: b, d: c });
            } else {
                return None;
            }
        } else if x.contains('/') {
            let p: Vec<&str> = x.split('/').collect();
            if p.len() >= 2 && p.iter().all(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit())) {
                let (a, b): (u32, u32) = (p[0].parse().ok()?, p[1].parse().ok()?);
                let y = p.get(2).and_then(|s| s.parse::<i32>().ok());
                spec = Some(if a > 12 && b <= 12 { DateSpec::Ymd { y, m: b, d: a } } else if b > 12 && a <= 12 { DateSpec::Ymd { y, m: a, d: b } } else if a == b { DateSpec::Ymd { y, m: a, d: b } } else { DateSpec::Ambiguous });
            } else {
                return None;
            }
        } else if x.chars().all(|c| c.is_ascii_digit()) {
            let n: i32 = x.parse().ok()?;
            if x.len() == 4 && (1970..=2100).contains(&n) {
                year = Some(n);
            } else if (1..=31).contains(&n) && day.is_none() {
                day = Some(n as u32);
            } else {
                return None;
            }
        } else if let Some(d) = ["st", "nd", "rd", "th"].iter().find_map(|s| x.strip_suffix(s)).filter(|d| !d.is_empty() && d.chars().all(|c| c.is_ascii_digit())) {
            day = d.parse().ok().filter(|n| (1..=31).contains(n));
            day?;
        } else if !OK.contains(&x.as_str()) {
            return None;
        }
    }
    if let (Some(d), Some(m)) = (day, month) {
        return Some(DateSpec::Ymd { y: year, m, d });
    }
    if day.is_some() || month.is_some() {
        return None;
    }
    spec
}

/// Resolve a date to a local day number. `today` is the local day number now.
pub fn resolve_date(s: &DateSpec, today: i64) -> Option<i64> {
    match s {
        DateSpec::Today => Some(today),
        DateSpec::Yesterday => Some(today - 1),
        DateSpec::Weekday(wd, last) => {
            let back = (weekday(today) as i64 - *wd as i64).rem_euclid(7);
            Some(today - if back == 0 && *last { 7 } else { back })
        }
        DateSpec::Ymd { y, m, d } => {
            let (ty, _, _) = civil_from_days(today);
            let try_year = |yy: i32| {
                let day = days_from_civil(yy, *m, *d);
                (civil_from_days(day) == (yy, *m, *d)).then_some(day)
            };
            match y {
                Some(yy) => try_year(*yy),
                None => try_year(ty).filter(|d| *d <= today).or_else(|| try_year(ty - 1)),
            }
        }
        DateSpec::Ambiguous => None,
    }
}

pub fn parse(text: &str) -> Parsed {
    let w = Words::new(text);
    if w.c.is_empty() {
        return Parsed::NotMemory;
    }
    match w.at(0) {
        "remember" | "remembers" | "rememberthat" => parse_remember(&w),
        "save" | "store" => parse_save_as(&w),
        "forget" => parse_forget(&w),
        "dont" | "do" | "never" => {
            let i = if w.at(0) == "do" && w.is(1, &["not"]) { 2 } else { 1 };
            if w.is(i, &["remember", "save", "record", "log", "keep"]) && w.is(i + 1, &["this", "that"]) && (i + 2 >= w.c.len() || w.is(i + 2, &["one", "job", "task", "time", "please"])) {
                Parsed::SkipEpisode
            } else {
                Parsed::NotMemory
            }
        }
        "what" | "whats" => {
            let s = if w.at(0) == "whats" { 0 } else { 1 };
            // what do you remember [about X]
            if w.is(s, &["do", "did", "have", "would"]) && w.is(s + 1, &["you"]) && w.is(s + 2, &["remember", "remembered", "know"]) && w.at(s + 2) != "know" {
                let topic = if w.is(s + 3, &["about", "on", "regarding"]) { Some(w.tail(s + 4)).filter(|t| !t.is_empty()) } else if s + 3 >= w.c.len() { None } else { return Parsed::NotMemory };
                return Parsed::Recall { topic };
            }
            if w.is(s, &["do"]) && w.is(s + 1, &["you"]) && w.is(s + 2, &["know"]) && w.is(s + 3, &["about"]) && w.is(s + 4, &["me"]) && s + 5 >= w.c.len() {
                return Parsed::Recall { topic: None };
            }
            // what did you do ...
            let did = (w.is(s, &["did", "have"]) && w.is(s + 1, &["you", "we", "i"]) && w.is(s + 2, &["do", "done"])) || (w.is(s, &["did"]) && w.is(s + 1, &["i"]) && w.is(s + 2, &["ask"]));
            if did {
                let mut i = s + 3;
                if w.is(s + 2, &["ask"]) && w.is(i, &["you"]) {
                    i += 1;
                    if w.is(i, &["to"]) {
                        i += 1;
                    }
                    if w.is(i, &["do"]) {
                        i += 1;
                    }
                }
                let rest: Vec<String> = w.raw[i.min(w.raw.len())..].iter().map(|x| x.to_string()).collect();
                return match parse_datespec(&rest) {
                    Some(d) => Parsed::History(d),
                    None => Parsed::NotMemory,
                };
            }
            Parsed::NotMemory
        }
        "when" => {
            // when did I last X / when was the last time I X
            let i = if w.is(1, &["did"]) && w.is(2, &["i", "we", "you"]) && w.is(3, &["last"]) {
                4
            } else if w.is(1, &["was"]) && w.is(2, &["the"]) && w.is(3, &["last"]) && w.is(4, &["time"]) && w.is(5, &["i", "we", "you"]) {
                6
            } else {
                return Parsed::NotMemory;
            };
            let t = w.tail(i);
            let n = t.split_whitespace().count();
            if (1..=10).contains(&n) { Parsed::LastTime(t) } else { Parsed::NotMemory }
        }
        "tell" | "show" | "list" => {
            let mut i = 1;
            if w.is(i, &["me"]) {
                i += 1;
            }
            if w.is(i, &["what"]) && w.is(i + 1, &["you"]) && w.is(i + 2, &["remember"]) {
                let topic = if w.is(i + 3, &["about"]) { Some(w.tail(i + 4)).filter(|t| !t.is_empty()) } else if i + 3 >= w.c.len() { None } else { return Parsed::NotMemory };
                return Parsed::Recall { topic };
            }
            if w.is(i, &["my", "your", "the"]) && w.is(i + 1, &["memory", "memories"]) && i + 2 >= w.c.len() {
                return Parsed::Recall { topic: None };
            }
            Parsed::NotMemory
        }
        _ => Parsed::NotMemory,
    }
}

pub fn yes_no(text: &str) -> Option<bool> {
    let c: Vec<String> = text.split_whitespace().map(core).filter(|x| !x.is_empty()).collect();
    let j = c.join(" ");
    const YES: &[&str] = &["yes", "yeah", "yep", "yup", "sure", "ok", "okay", "confirm", "do it", "go ahead", "yes please", "yes do it", "yes forget everything", "correct", "affirmative", "please do"];
    const NO: &[&str] = &["no", "nope", "cancel", "stop", "never mind", "nevermind", "dont", "no thanks", "no cancel", "abort", "negative", "dont do it"];
    if YES.contains(&j.as_str()) {
        Some(true)
    } else if NO.contains(&j.as_str()) {
        Some(false)
    } else {
        None
    }
}

#[derive(Debug, PartialEq)]
pub enum Pick {
    One(usize),
    All,
    None,
}

/// "2", "the second one", "number two", "all of them", "none".
pub fn parse_pick(text: &str, n: usize) -> Option<Pick> {
    let c: Vec<String> = text.split_whitespace().map(core).filter(|x| !x.is_empty()).collect();
    if c.is_empty() {
        return None;
    }
    if c.iter().any(|x| matches!(x.as_str(), "all" | "both" | "everything" | "every")) {
        return Some(Pick::All);
    }
    if c.iter().any(|x| matches!(x.as_str(), "none" | "neither" | "cancel" | "nevermind" | "no" | "nope" | "stop")) || c.join(" ").contains("never mind") {
        return Some(Pick::None);
    }
    for x in &c {
        let v = match x.as_str() {
            "1" | "one" | "first" | "1st" => 1,
            "2" | "two" | "second" | "2nd" | "to" | "too" => 2,
            "3" | "three" | "third" | "3rd" => 3,
            "4" | "four" | "fourth" | "4th" | "for" => 4,
            "5" | "five" | "fifth" | "5th" => 5,
            _ => 0,
        };
        if v >= 1 && v <= n {
            return Some(Pick::One(v - 1));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Parsed {
        parse(s)
    }

    #[test]
    fn remember_positives() {
        assert_eq!(p("remember that my sister's birthday is on 4 May"), Parsed::RememberFact("my sister's birthday is on 4 May".into()));
        assert_eq!(p("Please remember that Sam likes tea."), Parsed::RememberFact("Sam likes tea".into()));
        assert_eq!(p("hey Brian, remember my wifi is called Home5"), Parsed::RememberFact("my wifi is called Home5".into()));
        assert_eq!(p("can you remember that I prefer Edge for browsing"), Parsed::RememberFact("I prefer Edge for browsing".into()));
        assert_eq!(p("remember that the meeting room is on floor 3"), Parsed::RememberFact("the meeting room is on floor 3".into()));
        assert_eq!(p("remember how to do this"), Parsed::RememberHowTo { name: None });
        assert_eq!(p("remember how to do this as send the report"), Parsed::RememberHowTo { name: Some("send the report".into()) });
        assert_eq!(p("remember how I did that"), Parsed::RememberHowTo { name: None });
        assert_eq!(p("remember this as send the report"), Parsed::RememberHowTo { name: Some("send the report".into()) });
        assert_eq!(p("save this as send the report"), Parsed::RememberHowTo { name: Some("send the report".into()) });
        assert_eq!(p("Save this task as open the weekly sheet."), Parsed::RememberHowTo { name: Some("open the weekly sheet".into()) });
    }

    #[test]
    fn remember_negatives_are_ordinary_commands() {
        for s in [
            "remember to click save",
            "open Remember The Milk",
            "search for how to remember names",
            "remember the milk",
            "remember me on this site",
            "remember this",
            "remember that",
            "remember that number",
            "remember how to spell necessary",
            "save this as pdf",
            "save this as a draft",
            "save this as report.docx",
            "save this as invoice",
            "save this as send file",
            "save the file",
            "can you save this",
            "how do I remember my password",
            "remember",
            "remember it",
            "I will remember that",
            "tell Sam to remember the keys",
        ] {
            assert_eq!(p(s), Parsed::NotMemory, "{s}");
        }
    }

    #[test]
    fn recall_history_and_last_time() {
        assert_eq!(p("what do you remember"), Parsed::Recall { topic: None });
        assert_eq!(p("what do you remember about Sam"), Parsed::Recall { topic: Some("Sam".into()) });
        assert_eq!(p("what did you remember about my brother?"), Parsed::Recall { topic: Some("my brother".into()) });
        assert_eq!(p("tell me what you remember about Pune"), Parsed::Recall { topic: Some("Pune".into()) });
        assert_eq!(p("show me my memories"), Parsed::Recall { topic: None });
        assert_eq!(p("what did you do today"), Parsed::History(DateSpec::Today));
        assert_eq!(p("what did you do yesterday?"), Parsed::History(DateSpec::Yesterday));
        assert_eq!(p("what have you done earlier today"), Parsed::History(DateSpec::Today));
        assert_eq!(p("what did we do on Monday"), Parsed::History(DateSpec::Weekday(1, false)));
        assert_eq!(p("what did you do on the 5th of March 2026"), Parsed::History(DateSpec::Ymd { y: Some(2026), m: 3, d: 5 }));
        assert_eq!(p("what did you do on March 5"), Parsed::History(DateSpec::Ymd { y: None, m: 3, d: 5 }));
        assert_eq!(p("what did you do on 2026-03-05"), Parsed::History(DateSpec::Ymd { y: Some(2026), m: 3, d: 5 }));
        assert_eq!(p("what did you do on 25/12/2026"), Parsed::History(DateSpec::Ymd { y: Some(2026), m: 12, d: 25 }));
        assert_eq!(p("what did you do on 5/3/2026"), Parsed::History(DateSpec::Ambiguous));
        assert_eq!(p("when did I last send the report"), Parsed::LastTime("send the report".into()));
        assert_eq!(p("when was the last time I opened Excel"), Parsed::LastTime("opened Excel".into()));
        for s in ["what did you do", "what did you do with my file", "what do you know about quantum physics", "what time is it", "when is my flight", "what did you do on the screen"] {
            assert_eq!(p(s), Parsed::NotMemory, "{s}");
        }
    }

    #[test]
    fn forget_and_skip() {
        assert_eq!(p("forget Sam's birthday"), Parsed::ForgetTopic("Sam's birthday".into()));
        assert_eq!(p("forget about the wifi"), Parsed::ForgetTopic("the wifi".into()));
        assert_eq!(p("forget that"), Parsed::ForgetThat);
        assert_eq!(p("forget everything"), Parsed::ForgetEverything);
        assert_eq!(p("forget everything you know"), Parsed::ForgetEverything);
        assert_eq!(p("forget recent tasks"), Parsed::ForgetRecent);
        assert_eq!(p("don't remember this one"), Parsed::SkipEpisode);
        assert_eq!(p("please do not remember this job"), Parsed::SkipEpisode);
        for s in ["forget it", "forget about it", "forget this", "forget", "dont remember me", "forget the first step and then open mail", "don't forget to save", "never mind"] {
            assert_eq!(p(s), Parsed::NotMemory, "{s}");
        }
    }

    #[test]
    fn speech_recognition_noise() {
        assert_eq!(p("  Remember   THAT  my brother  is Sam "), Parsed::RememberFact("my brother is Sam".into()));
        assert_eq!(p("okay brian please forget everything"), Parsed::ForgetEverything);
        assert_eq!(p("what did you do yesterday"), Parsed::History(DateSpec::Yesterday));
        assert_eq!(p("uh remember how to do this as send the report"), Parsed::RememberHowTo { name: Some("send the report".into()) });
    }

    #[test]
    fn dates_resolve() {
        let today = days_from_civil(2026, 12, 22); // Tuesday
        assert_eq!(resolve_date(&DateSpec::Yesterday, today), Some(today - 1));
        assert_eq!(resolve_date(&DateSpec::Weekday(1, false), today), Some(today - 1));
        assert_eq!(resolve_date(&DateSpec::Weekday(2, false), today), Some(today));
        assert_eq!(resolve_date(&DateSpec::Weekday(2, true), today), Some(today - 7));
        assert_eq!(resolve_date(&DateSpec::Ymd { y: None, m: 3, d: 5 }, today), Some(days_from_civil(2026, 3, 5)));
        assert_eq!(resolve_date(&DateSpec::Ymd { y: None, m: 12, d: 25 }, today), Some(days_from_civil(2025, 12, 25)), "not in the future");
        assert_eq!(resolve_date(&DateSpec::Ymd { y: Some(2026), m: 2, d: 30 }, today), None);
        assert_eq!(resolve_date(&DateSpec::Ambiguous, today), None);
    }

    #[test]
    fn answers() {
        assert_eq!(yes_no("Yes please"), Some(true));
        assert_eq!(yes_no("no"), Some(false));
        assert_eq!(yes_no("open chrome"), None);
        assert_eq!(parse_pick("the second one", 3), Some(Pick::One(1)));
        assert_eq!(parse_pick("2", 3), Some(Pick::One(1)));
        assert_eq!(parse_pick("all of them", 3), Some(Pick::All));
        assert_eq!(parse_pick("never mind", 3), Some(Pick::None));
        assert_eq!(parse_pick("third", 2), None);
    }
}
