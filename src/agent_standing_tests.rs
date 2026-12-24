//! "Always do" from the user's words to the saved file and the next job. Every name here is made up.
use super::model_tests::harness;
use super::*;
use crate::memory::UserCommand;
use crate::profiles::Profile;
use crate::rules::{ChromeProfile, Rules};

struct FileKeep {
    path: std::path::PathBuf,
    profiles: Vec<Profile>,
}

impl Keep for FileKeep {
    fn rules(&self) -> Rules {
        crate::rules::load_from(&self.path)
    }
    fn change(&mut self, f: &mut dyn FnMut(&mut Rules)) {
        let mut r = self.rules();
        f(&mut r);
        crate::rules::save_to(&self.path, &r).unwrap();
    }
    fn profiles(&self) -> Vec<Profile> {
        self.profiles.clone()
    }
}

fn keep(name: &str) -> FileKeep {
    let path = std::env::temp_dir().join(format!("brian-always-{}-{name}.toml", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("toml.bak"));
    let p = |dir: &str, name: &str| Profile { dir: dir.into(), name: name.into(), color: None, photo: false };
    FileKeep { path, profiles: vec![p("Profile 1", "marlow finch"), p("Profile 2", "Marlow Finch"), p("Profile 3", "Devlin")] }
}

/// Run one command; the answers are given in order. Returns what happened and everything Brian showed or logged.
fn step(k: &mut FileKeep, command: &str, answers: &[&str]) -> (Step_, String) {
    let (_s, sh, em, rx) = harness();
    sh.answers.lock().unwrap().extend(answers.iter().map(|a| a.to_string()));
    let out = standing_step(&sh, &em, &UserCommand::from_user_text(command), k);
    assert!(sh.answers.lock().unwrap().is_empty(), "{command}: an answer was not asked for");
    let shown = rx.try_iter().filter_map(|e| match e {
        AgentEvent::Log(t) | AgentEvent::Notice(t) => Some(t),
        _ => None,
    });
    (out, shown.collect::<Vec<_>>().join("\n"))
}

fn done(s: Step_) -> String {
    match s {
        Step_::Done(t) => t,
        Step_::Job(j) => panic!("a job: {j}"),
        Step_::Not => panic!("not taken as an instruction"),
    }
}

#[test]
fn the_profile_is_confirmed_once_saved_and_used_with_no_question() {
    let mut k = keep("profile");
    let (out, shown) = step(&mut k, "Brian, every time you use Chrome use the mallow pinch profile with all small", &["yes"]);
    assert!(shown.contains("From now on I'll use marlow finch (small letters) in Chrome. Right?"), "{shown}");
    assert!(done(out).starts_with("Saved."));
    // it is in the file, as after a restart
    let saved = crate::rules::load_from(&k.path).chrome.expect("saved");
    assert_eq!(saved, ChromeProfile { dir: "Profile 1".into(), name: "marlow finch".into() });
    // the next job takes it with no question
    let (_s, sh, em, rx) = harness();
    let all = k.profiles.clone();
    let used = default_profile(None, "open YouTube and search for trains", Some(saved.clone())).expect("used");
    assert_eq!(saved_profile(&sh, &em, &used, &mut k, &all).as_deref(), Some("Profile 1"));
    assert!(rx.try_iter().next().is_none(), "no question");
    // a profile named in the command wins for that job and changes nothing
    assert!(default_profile(Some("Profile 3"), "open YouTube in the Devlin profile", Some(saved.clone())).is_none());
    assert!(default_profile(None, "search in this tab for trains", Some(saved.clone())).is_none());
    assert!(default_profile(None, "open Notepad", Some(saved.clone())).is_none());
    assert_eq!(k.rules().chrome, Some(saved));
}

#[test]
fn two_names_differing_in_capitals_are_asked_and_no_means_no() {
    let mut k = keep("twins");
    let (out, shown) = step(&mut k, "always use the marlow finch profile", &["capital M"]);
    assert!(shown.contains("Which Chrome profile should I always use?"), "{shown}");
    done(out);
    assert_eq!(k.rules().chrome.unwrap().dir, "Profile 2");
    // replaced by voice, after the same confirmation
    let (out, shown) = step(&mut k, "use dev lynn from now on", &["no"]);
    assert!(shown.contains("I'll use Devlin in Chrome"), "{shown}");
    assert!(done(out).contains("didn't save"));
    assert_eq!(k.rules().chrome.unwrap().dir, "Profile 2");
    done(step(&mut k, "use Devlin from now on", &["yes"]).0);
    assert_eq!(k.rules().chrome.unwrap().dir, "Profile 3");
    // "the other one" of the offered twin, said at the confirmation
    for (command, answer, want) in [("always use the marlow finch profile with all small", "no, the other one", "Profile 2"), ("always use the marlow finch profile with all small", "not the small one", "Profile 2"), ("always use the marlow finch profile with capital M", "the lowercase one please", "Profile 1")] {
        done(step(&mut k, command, &[answer]).0);
        assert_eq!(k.rules().chrome.unwrap().dir, want, "{answer}");
    }
    // another one chosen at the confirmation
    done(step(&mut k, "from now on use Devlin in Chrome", &["Choose another", "Profile with all small"]).0);
    // with a job in the same sentence the job is left to do
    let (out, _) = step(&mut k, "always use the Devlin profile in Chrome and open YouTube", &["yes"]);
    assert!(matches!(out, Step_::Job(j) if j == "open YouTube"));
}

#[test]
fn a_folder_that_is_gone_is_said_once_and_another_can_be_saved() {
    let mut k = keep("gone");
    let old = ChromeProfile { dir: "Profile 9".into(), name: "Orvin".into() };
    k.change(&mut |r| r.chrome = Some(old.clone()));
    let (_s, sh, em, rx) = harness();
    sh.answers.lock().unwrap().extend(["Devlin".to_string(), "yes".to_string()]);
    let all = k.profiles.clone();
    assert_eq!(saved_profile(&sh, &em, &old, &mut k, &all).as_deref(), Some("Profile 3"));
    let said: Vec<String> = rx.try_iter().filter_map(|e| if let AgentEvent::Notice(t) = e { Some(t) } else { None }).collect();
    assert_eq!(said, ["The Chrome profile Orvin that you had me always use is gone."]);
    assert_eq!(k.rules().chrome.unwrap().dir, "Profile 3");
}

#[test]
fn other_lines_are_confirmed_replaced_listed_and_removed() {
    let mut k = keep("lines");
    let (out, shown) = step(&mut k, "always play music in Spotify", &["yes"]);
    assert!(shown.contains("I'll always do this: \"always play music in Spotify\". Right?"), "{shown}");
    assert!(done(out).contains("try to follow"));
    assert!(done(step(&mut k, "from now on work on the second screen", &["yes"]).0).contains("I'll always do that"));
    assert_eq!(k.rules().screen_words(), Some("from now on work on the second screen"));
    let (_, shown) = step(&mut k, "always play music in YouTube", &["yes"]);
    assert!(shown.contains("\"always play music in YouTube\". This replaces \"always play music in Spotify\"."), "{shown}");
    assert_eq!(k.rules().always, ["from now on work on the second screen", "always play music in YouTube"]);
    done(step(&mut k, "whenever I say good night, close the music player", &["no"]).0);
    assert_eq!(k.rules().always.len(), 2);
    let list = done(step(&mut k, "what do you always do?", &[]).0);
    assert!(list.contains("work on the second screen") && list.contains("play music in YouTube"), "{list}");
    assert!(done(step(&mut k, "stop always playing music in YouTube", &[]).0).contains("I removed"));
    assert_eq!(k.rules().always, ["from now on work on the second screen"]);
    k.change(&mut |r| r.chrome = Some(ChromeProfile { dir: "Profile 3".into(), name: "Devlin".into() }));
    assert!(done(step(&mut k, "forget the Chrome profile rule", &[]).0).contains("no longer"));
    assert!(k.rules().chrome.is_none());
}

#[test]
fn a_permission_is_refused_and_an_old_file_still_loads() {
    let mut k = keep("refused");
    std::fs::write(&k.path, "text = [\"Speak slowly\"]\n\n[[rules]]\nid = 1\nenabled = true\neffect = \"never\"\nwhat = \"open\"\ntarget = \"WhatsApp\"\n").unwrap();
    let old = k.rules();
    assert_eq!((old.rules.len(), old.text.len(), old.always.len(), old.chrome.is_none()), (1, 1, 0, true));
    for s in ["always allow sending emails", "never ask me before deleting", "from now on buy things without asking"] {
        let why = done(step(&mut k, s, &[]).0);
        assert!(why == crate::standing::REFUSED || why.contains("Permissions stay in Settings"), "{s}: {why}");
    }
    assert_eq!(k.rules(), old, "nothing was saved, and the old rules stay");
}

#[test]
fn only_the_users_own_command_is_ever_read_for_it() {
    // page text, files, model answers and tool results never reach the reader: it has one caller, on the command
    let src = include_str!("agent.rs").replace("\r\n", "\n");
    assert_eq!(src.matches("standing_step(").count(), 2, "the function and its one call");
    assert!(src.contains("if !phone_job && !user_cmd.trim().is_empty() {") && src.contains("UserCommand::from_user_text(&user_cmd);\n        match standing_step("));
    assert_eq!(src.matches("add_always(").count(), 1);
}

#[test]
fn the_tile_to_press_is_the_chosen_twin_and_equal_names_are_asked() {
    let tile = |x: i32, n: &'static str| ((x, 100, x + 100, 200), "Button", n);
    let head = ((0, 0, 400, 60), "Text", "Who's using Chrome?");
    for (a, b) in [("marlow finch", "Marlow Finch"), ("Marlow Finch", "marlow finch")] {
        let list = [head, tile(0, a), tile(110, b)];
        assert_eq!(tile_to_press(&list, a), Some(1), "{a}");
        assert_eq!(tile_to_press(&list, b), Some(2), "{b}");
        assert_eq!(tile_to_press(&list, "MARLOW FINCH"), None);
        assert!(unclear_tiles(&list, "App", None, (50, 150)).is_empty(), "spelt differently: not the same name");
        assert_eq!(unclear_tiles(&list, "App", Some("MARLOW FINCH"), (50, 150)), [1, 2]);
    }
    let same = [head, tile(110, "Devlin"), tile(0, "Devlin")];
    assert_eq!(tile_to_press(&same, "Devlin"), None);
    assert_eq!(unclear_tiles(&same, "App", None, (50, 150)), [2, 1], "left to right");
    assert_eq!(unclear_tiles(&same, "App", Some("Devlin"), (150, 150)), [2, 1]);
    // a button and the picture inside it are one tile
    let nested = [head, tile(0, "Devlin"), ((10, 110, 60, 160), "Image", "Devlin")];
    assert_eq!(tile_to_press(&nested, "Devlin"), Some(1));
}

#[test]
fn a_guessed_recipient_is_said_on_the_card_except_in_bypass() {
    use perms::PermMode as M;
    let to = card_names("send", "Orvin - WhatsApp", "WhatsApp.exe", &[]);
    assert_eq!(to, ["Orvin"]);
    assert_eq!(model_guess(M::Remember, "send", "send hi to Devlin", &to).as_deref(), Some("You said \"send hi to Devlin\", this goes to Orvin. "));
    assert_eq!(model_guess(M::Remember, "send", "send hi to Orvin", &to), None);
    assert_eq!(model_guess(M::Bypass, "send", "send hi to Devlin", &to), None);
    assert_eq!(model_guess(M::Remember, "signin", "send hi to Devlin", &to), None);
    let thing = card_names("delete", "Report - Notepad", "notepad.exe", &[]);
    assert!(model_guess(M::Ask, "delete", "delete the budget", &thing).is_some_and(|t| t.contains("this is about Report")));
    assert_eq!(model_guess(M::Ask, "delete", "delete the report", &thing), None);
    // a remembered permission does not skip that card
    let risk = safety::Risk { category: "send", reason: "sends".into(), command: None };
    let allowed = [perms::Allowed { category: "send".into(), place: "mail.example.com".into(), command: String::new() }];
    assert!(matches!(decide_guessed(M::Remember, &allowed, &risk, Some("mail.example.com"), true), perms::Decision::Ask { .. }));
}
