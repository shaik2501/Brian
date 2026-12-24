//! Answers to Brian's open questions ("Which profile?", "Which file?"). Pure functions, tested without a desktop.
//! An answer picks one of the offered choices, cancels the job, is too close to call (ask again, never guess), or is
//! the user's own words, which go to the model as their newest instruction. An answer is never permission.

use crate::soundlike;

#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    /// "cancel", "stop", "never mind": end the job
    Cancel,
    /// the index of the chosen option
    Choice(usize),
    /// two or more options fit about equally well: ask again
    Unsure(Vec<usize>),
    /// anything else: passed on as what the user said
    Free(String),
}

const CANCEL: &[&str] = &["cancel", "stop", "never mind", "nevermind", "forget it", "abort", "quit", "leave it", "leave it alone", "no thanks", "stop it", "cancel it", "cancel that", "stop that"];
const FILLER: &[&str] = &[
    "choose", "pick", "select", "use", "the", "a", "an", "please", "i", "want", "go", "with", "for", "its", "it", "profile", "user", "account", "lets", "let", "take", "say", "would", "like", "to", "is", "as", "be", "me", "my", "um", "uh", "ok", "okay", "s",
];

/// Lower-case words; everything that is not a letter or digit separates words ("it's" becomes "it s").
fn words(s: &str) -> Vec<String> {
    s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect()
}

fn ordinal(core: &[String], n: usize) -> Option<usize> {
    let named = [("first", 0usize), ("1st", 0), ("second", 1), ("2nd", 1), ("third", 2), ("3rd", 2), ("fourth", 3), ("4th", 3), ("fifth", 4), ("5th", 4), ("two", 1), ("three", 2), ("four", 3), ("five", 4)];
    let extra = ["one", "number", "option", "choice", "item", "tile", "button", "please"];
    let mut found: Option<usize> = None;
    for w in core {
        if let Some((_, i)) = named.iter().find(|(k, _)| k == w) {
            found = Some(*i);
        } else if w == "last" {
            found = n.checked_sub(1);
        } else if let Ok(d) = w.parse::<usize>() {
            found = d.checked_sub(1);
        } else if !extra.contains(&w.as_str()) {
            return None;
        }
    }
    // "one", "number one"
    if found.is_none() && core.iter().any(|w| w == "one") {
        found = Some(0);
    }
    found.filter(|i| *i < n)
}

/// A choice without what is shown after it in brackets: "marlow finch (blue)" is heard as its name.
fn bare(c: &str) -> &str {
    c.split(" (").next().unwrap_or(c)
}

/// Two or more choices fit: names that differ only in capitals are told apart by "all small" or "capital".
fn between(text: &str, names: &[&str], hits: Vec<usize>) -> Reply {
    if hits.len() == 1 {
        return Reply::Choice(hits[0]);
    }
    match soundlike::by_case(text, names, &hits) {
        Some(i) => Reply::Choice(i),
        None => Reply::Unsure(hits),
    }
}

/// What the user's answer means for these choices. With no choices the answer is free text (or a cancel).
pub fn classify(text: &str, choices: &[String]) -> Reply {
    classify_how(text, choices).0
}

/// As `classify`; true when the choice was found by how the words sound, so it is Brian's guess.
pub fn classify_how(text: &str, choices: &[String]) -> (Reply, bool) {
    let free = || (Reply::Free(text.trim().to_string()), false);
    let toks = words(text);
    if toks.is_empty() {
        return free();
    }
    let key = toks.join(" ");
    let names: Vec<&str> = choices.iter().map(|c| c.as_str()).collect();
    // a tapped button carries the text it showed
    if let Some(i) = soundlike::told_apart(choices).iter().position(|l| l == text.trim()) {
        return (Reply::Choice(i), false);
    }
    let ctoks: Vec<Vec<String>> = choices.iter().map(|c| words(c)).collect();
    let exact: Vec<usize> = (0..ctoks.len()).filter(|i| !ctoks[*i].is_empty() && ctoks[*i].join(" ") == key).collect();
    if !exact.is_empty() {
        return (between(text, &names, exact), false);
    }
    if toks.len() <= 4 && CANCEL.iter().any(|c| key == *c || key.starts_with(&format!("{c} "))) {
        return (Reply::Cancel, false);
    }
    // only which of two twins: the one of that case, when the whole list has exactly one such
    match soundlike::twin_answer(text) {
        // "the other one" says which only to who knows what was just offered
        Some(None) => return free(),
        Some(Some(lower)) => {
            let shown: Vec<&str> = names.iter().map(|n| bare(n)).collect();
            let (any, fits) = soundlike::twins_of_case(&shown, lower);
            if any {
                return match fits.as_slice() {
                    [one] => (Reply::Choice(*one), false),
                    _ => free(),
                };
            }
        }
        None => {}
    }
    let core: Vec<String> = toks.iter().filter(|t| !FILLER.contains(&t.as_str())).cloned().collect();
    if core.is_empty() {
        return free();
    }
    if let Some(i) = ordinal(&core, choices.len()) {
        return (Reply::Choice(i), false);
    }
    // every word of a choice is among the words said
    let mut hits: Vec<usize> = ctoks.iter().enumerate().filter(|(_, c)| !c.is_empty() && c.iter().all(|t| core.contains(t) || toks.contains(t))).map(|(i, _)| i).collect();
    if hits.len() > 1 {
        // "ivy nook" names the longer choice, not "ivy"
        let longest = hits.iter().map(|i| ctoks[*i].len()).max().unwrap_or(0);
        hits.retain(|i| ctoks[*i].len() == longest);
    }
    if !hits.is_empty() {
        return (between(text, &names, hits), false);
    }
    // how it sounds (speech recognition spells names wrongly). Addresses and numbers are never guessed.
    let said = soundlike::without_case_words(&core.join(" "));
    if said.is_empty() {
        // "all small" alone, to a question about two names that differ only in capitals
        let twins: Vec<usize> = (0..names.len()).filter(|i| (0..names.len()).any(|j| j != *i && soundlike::same_name(names[*i], names[j]))).collect();
        return match soundlike::by_case(text, &names, &twins) {
            Some(i) if !twins.is_empty() => (Reply::Choice(i), false),
            _ => free(),
        };
    }
    let longest = ctoks.iter().map(Vec::len).max().unwrap_or(0);
    if said.split(' ').count() > (longest + 3).min(8) || names.iter().any(|n| soundlike::private_like(n)) {
        return free();
    }
    let shown: Vec<&str> = names.iter().map(|n| bare(n)).collect();
    match soundlike::best(&said, &shown, soundlike::ANSWER) {
        soundlike::Best::Clear(i) => (Reply::Choice(i), true),
        soundlike::Best::Close(v) => (between(text, &shown, v), true),
        soundlike::Best::None => free(),
    }
}

/// The choice an unclear answer sounds closest to, however faintly: two answers that agree on it settle it.
pub fn closest(text: &str, choices: &[String]) -> Option<usize> {
    let core: Vec<String> = words(text).into_iter().filter(|t| !FILLER.contains(&t.as_str())).collect();
    let said = soundlike::without_case_words(&core.join(" "));
    let shown: Vec<&str> = choices.iter().map(|n| bare(n)).collect();
    if said.is_empty() || said.split(' ').count() > 8 || shown.iter().any(|n| soundlike::private_like(n)) {
        return None;
    }
    let r = soundlike::ranked(&said, &shown);
    let &(first, top) = r.first()?;
    let next = r.iter().find(|(i, _)| !soundlike::same_name(shown[*i], shown[first])).map_or(0.0, |x| x.1);
    if top < 0.35 || top - next < 0.04 {
        return None;
    }
    let group: Vec<usize> = r.iter().map(|x| x.0).filter(|i| soundlike::same_name(shown[*i], shown[first])).collect();
    if group.len() == 1 {
        Some(first)
    } else {
        soundlike::by_case(text, &shown, &group)
    }
}

/// The question after two that did not settle it: what was heard, and the choices by number.
pub fn numbered_line(heard: &str, labels: &[String]) -> String {
    let list: Vec<String> = labels.iter().enumerate().map(|(i, l)| format!("{}: {l}", i + 1)).collect();
    let say = match labels.len() {
        1 => "one",
        2 => "one or two",
        _ => "one, two or three, or the number you want",
    };
    format!("I heard \"{}\" and can't tell which you mean. {}. Please say {say}.", heard.trim(), list.join(". "))
}

/// A screen element name that asks for a PIN or password: Brian never types it; the user does.
pub fn asks_for_secret(names: &[&str]) -> bool {
    names.iter().any(|n| {
        let w = words(n);
        w.iter().any(|x| matches!(x.as_str(), "pin" | "passcode" | "password" | "passwd"))
    })
}

/// The question, spoken or shown, when two options are too close to call.
pub fn ask_again_line(choices: &[String], close: &[usize]) -> String {
    let names: Vec<&str> = close.iter().filter_map(|i| choices.get(*i)).map(|s| s.as_str()).collect();
    format!("I wasn't sure which one you meant: {}. Please say or tap one.", names.join(" or "))
}

#[cfg(test)]
mod twin_answer_tests {
    use super::*;

    #[test]
    fn natural_ways_of_telling_twins_apart() {
        let small = ["the one with all small", "the one that is all small letters", "the small one", "the lowercase one please", "not the capital one", "not the big one", "the lower case one", "all small"];
        let big = ["the one with the capital M", "with the big letters", "the capital one", "not the small one", "no, the uppercase one", "capital M please"];
        for (a, b) in [("marlow finch", "Marlow Finch"), ("Marlow Finch", "marlow finch")] {
            let at = |want: &str, list: &[&str]| list.iter().position(|n| *n == want).unwrap();
            for list in [vec![a, b], vec!["Devlin", a, "Orvin", b], vec!["Devlin", a, b]] {
                let c: Vec<String> = list.iter().map(|s| s.to_string()).collect();
                for t in small {
                    assert_eq!(classify(t, &c), Reply::Choice(at("marlow finch", &list)), "{t} {list:?}");
                }
                for t in big {
                    assert_eq!(classify(t, &c), Reply::Choice(at("Marlow Finch", &list)), "{t} {list:?}");
                }
            }
        }
        // as the save question lists them
        let labels = ["marlow finch (no colour) number 1".to_string(), "Marlow Finch (no colour) number 2".to_string()];
        assert_eq!(classify("the small one", &labels), Reply::Choice(0));
    }

    #[test]
    fn what_must_not_pick_a_twin() {
        let c: Vec<String> = ["marlow finch", "Marlow Finch", "Devlin"].iter().map(|s| s.to_string()).collect();
        for t in ["a small video", "the small window", "open the big folder", "small screen please", "the capital of France", "play the lowercase song", "no, the other one", "the other one", "small and capital"] {
            assert!(!matches!(classify(t, &c), Reply::Choice(_)), "{t}: {:?}", classify(t, &c));
        }
        // two pairs of twins: which pair is not said
        let two: Vec<String> = ["robin", "Robin", "devlin", "Devlin"].iter().map(|s| s.to_string()).collect();
        assert!(!matches!(classify("the small one", &two), Reply::Choice(_)));
        // no twins: nothing to tell apart
        assert!(!matches!(classify("the small one", &["Ivy".to_string(), "Nook".to_string()]), Reply::Choice(_)));
    }
}

#[cfg(test)]
mod heard_tests {
    use super::*;
    fn screen() -> Vec<String> {
        ["Orvin", "Devlin", "school.example", "Karim Hadi", "marlow finch", "Marlow Finch", "ivyplayers finch"].iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_real_mishearings_with_all_small_pick_the_small_name_else_ask_between_the_two() {
        for heard in ["mellow finch with all small", "mallow pinch all small", "marley vinge, small letters", "lowercase mallow pinch", "Marlow Finch small m"] {
            assert_eq!(classify(heard, &screen()), Reply::Choice(4), "{heard}");
        }
        for heard in ["mellow finch", "mallow pinch", "marley vinge", "Marlow Finch.", "choose the mallow pinch profile"] {
            assert_eq!(classify(heard, &screen()), Reply::Unsure(vec![4, 5]), "{heard}");
        }
        assert_eq!(classify("capital", &screen()), Reply::Choice(5));
        assert_eq!(classify("all small", &screen()), Reply::Choice(4));
        assert_eq!(classify("mallow pinch capital M", &screen()), Reply::Choice(5));
        assert_eq!(classify("marlow finch (small letters)", &screen()), Reply::Choice(4));
        assert_eq!(classify("Marlow Finch (capital M)", &screen()), Reply::Choice(5));
        assert_eq!(classify_how("devlyn", &screen()), (Reply::Choice(1), true));
        assert_eq!(classify_how("Devlin", &screen()), (Reply::Choice(1), false));
        assert_eq!(classify("kareem hardy", &screen()), Reply::Choice(3));
        assert_eq!(classify("number two", &screen()), Reply::Choice(1));
        assert_eq!(classify("three", &screen()), Reply::Choice(2));
        assert_eq!(classify("one", &screen()), Reply::Choice(0));
    }

    #[test]
    fn numbers_and_addresses_are_never_guessed_and_faint_answers_can_agree() {
        let mail = vec!["devlin@school.example".to_string(), "orvin@school.example".to_string()];
        assert!(matches!(classify("devlyn", &mail), Reply::Free(_)));
        assert_eq!(closest("devlyn", &mail), None);
        assert_eq!(closest("marley vinge all small", &screen()), Some(4));
        assert_eq!(closest("marley vinge", &screen()), None, "two names that differ in capitals: still asked");
        assert_eq!(closest("whatever", &screen()), None);
        assert!(numbered_line("mallow pinch", &screen()[4..6]).contains("1: marlow finch"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ch() -> Vec<String> {
        ["Ivy", "Ivan", "Nook"].iter().map(|s| s.to_string()).collect()
    }
    #[test]
    fn plain_and_chatty_answers_pick_the_choice() {
        for (t, i) in [("Ivy", 0), ("ivy.", 0), ("choose Ivy", 0), ("Please select Ivan", 1), ("use the nook profile", 2), ("nook", 2), ("I want Ivan", 1)] {
            assert_eq!(classify(t, &ch()), Reply::Choice(i), "{t}");
        }
    }
    #[test]
    fn ordinals_pick_by_position() {
        assert_eq!(classify("the first one", &ch()), Reply::Choice(0));
        assert_eq!(classify("second", &ch()), Reply::Choice(1));
        assert_eq!(classify("number 3", &ch()), Reply::Choice(2));
        assert_eq!(classify("the last one", &ch()), Reply::Choice(2));
        assert_eq!(classify("fifth", &ch()), Reply::Free("fifth".into()), "there is no fifth");
    }
    #[test]
    fn ivy_and_ivan_are_never_guessed() {
        // a clear word is taken as said
        assert_eq!(classify("Ivy", &ch()), Reply::Choice(0));
        assert_eq!(classify("Ivan", &ch()), Reply::Choice(1));
        // a garbled word that sits between the two is asked again
        match classify("ivah", &ch()) {
            Reply::Unsure(v) => assert!(v.contains(&0) && v.contains(&1), "{v:?}"),
            r => panic!("{r:?}"),
        }
        // a near miss of exactly one choice is taken
        assert_eq!(classify("nooke", &ch()), Reply::Choice(2));
    }
    #[test]
    fn cancel_words_end_the_job_but_a_choice_named_like_one_wins() {
        for t in ["cancel", "Stop", "never mind", "nevermind", "forget it", "cancel that"] {
            assert_eq!(classify(t, &ch()), Reply::Cancel, "{t}");
        }
        assert_eq!(classify("stop", &["Stop".to_string(), "Go".to_string()]), Reply::Choice(0));
    }
    #[test]
    fn other_words_go_to_the_model() {
        assert_eq!(classify("actually search for Dune first", &ch()), Reply::Free("actually search for Dune first".into()));
        assert_eq!(classify("whatever", &ch()), Reply::Free("whatever".into()));
        assert_eq!(classify("the blue one on the left", &[]), Reply::Free("the blue one on the left".into()));
        assert_eq!(classify("cancel", &[]), Reply::Cancel);
    }
    #[test]
    fn the_longer_choice_wins_over_a_shorter_one_inside_it() {
        let c = vec!["Ivy".to_string(), "Ivy Nook".to_string()];
        assert_eq!(classify("choose ivy nook", &c), Reply::Choice(1));
        assert_eq!(classify("ivy", &c), Reply::Choice(0));
    }
    #[test]
    fn pin_and_password_screens_are_recognised() {
        assert!(asks_for_secret(&["Enter your PIN to continue", "Back"]));
        assert!(asks_for_secret(&["Profile password"]));
        assert!(!asks_for_secret(&["Pinterest", "Spinning wheel", "Search"]));
    }
}

/// The profile the user already named in this job: every answer they gave to a profile question is compared with the
/// names the picker would offer, with the same matching as for a choice. Exactly one distinct name must fit; none or
/// more than one means the picker asks as usual.
pub fn profile_from_answers(answers: &[String], names: &[String]) -> Option<usize> {
    // the names alone, without the words a tile puts around them
    let names: Vec<String> = names.iter().map(|n| crate::safety::tile_name(n)).collect();
    let mut hit: Option<usize> = None;
    for a in answers {
        if let Reply::Choice(i) = classify(a, &names) {
            match hit {
                None => hit = Some(i),
                Some(j) if j == i => {}
                Some(_) => return None,
            }
        }
    }
    hit
}

#[cfg(test)]
mod profile_answer_tests {
    use super::*;
    fn n() -> Vec<String> {
        vec!["Ivy".into(), "Ivan".into(), "Nook".into()]
    }
    #[test]
    fn a_typed_answer_to_an_open_question_picks_the_one_name_it_fits() {
        assert_eq!(profile_from_answers(&["choose Ivy".to_string()], &n()), Some(0));
        assert_eq!(profile_from_answers(&["the third one".to_string()], &n()), Some(2));
    }
    #[test]
    fn nothing_or_two_different_names_means_ask() {
        assert_eq!(profile_from_answers(&[], &n()), None);
        assert_eq!(profile_from_answers(&["whatever you like".to_string()], &n()), None);
        assert_eq!(profile_from_answers(&["Ivy".to_string(), "Nook".to_string()], &n()), None);
        assert_eq!(profile_from_answers(&["Ivy".to_string(), "choose Ivy".to_string()], &n()), Some(0));
    }
}
