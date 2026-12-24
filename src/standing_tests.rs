//! Every name here is made up.
use super::*;

fn say(s: &str) -> Said {
    read(&UserCommand::from_user_text(s))
}

const YES: &[&str] = &[
    "always use the marlow finch profile in Chrome",
    "Brian, every time you use Chrome use the Devlin profile.",
    "whenever you open Chrome, use the Orvin profile",
    "from now on use Devlin in Chrome",
    "by default open links in Chrome",
    "remember to always answer in short sentences",
    "always answer in short sentences",
    "always open videos in full screen",
    "whenever you write an email, sign it with Devlin",
    "every time you open YouTube, search in full screen",
    "always play music in Spotify",
    "always write my emails in simple English",
    "whenever I say good night, close the music player",
    "when I say study time, open the notes app",
    "from now on, always work on the second screen",
    "Can you always use the Devlin profile in Chrome?",
    "please always read the message back before I send it",
    "each time you open Excel, maximise it",
    "use the Devlin profile from now on",
    "open YouTube in full screen every time",
    "always search for recipes on YouTube",
    "I want you to always keep the volume low",
    "from now on reply to me in English",
    "Hey Brian, from now on open mail in Gmail",
    "always mute the sound when you open a video",
    "whenever I say send the report, send the report file to Devlin",
    "every time I say clean up, delete the files in the temp folder",
    "whenever I say order lunch, buy the usual from the app",
    "by default, take screenshots into the Pictures folder",
    "any time you play a video, turn on captions",
    "going forward, save downloads in the Work folder",
    "always greet me before you start",
    "Okay Brian, always use dark mode in the editor",
    "if I say focus, close the chat window",
];

const NO: &[&str] = &[
    "why does it always ask",
    "why do you always ask me that?",
    "keep this window always on top",
    "turn on always on top",
    "type I will always love you",
    "write a message to Devlin saying I always forget",
    "open the file called always",
    "search for always by my side",
    "does Chrome always open that page?",
    "what do you do every time it fails",
    "every time I open it, it crashes",
    "whenever you want",
    "the light is always on",
    "it always rains here",
    "I always drink tea in the morning",
    "remember that I always drink tea",
    "from now on I am vegetarian",
    "by default the sound is off",
    "open YouTube",
    "use the Devlin profile",
    "send the report to Devlin every Friday at nine",
    "is it always like this?",
    "always?",
    "when did he say that",
    "find me the always do list",
    "play the song every time you go away",
    "can it always do that according to the memory it saved?",
    "every time he calls I miss it",
    "add a note that says always check the oven",
    "read me the email where she says from now on we meet on Monday",
    "open the settings page",
    "forget the last message",
    "always ask before sending",
];

#[test]
fn standing_instructions_are_recognised_and_ordinary_sentences_are_not() {
    let missed: Vec<&&str> = YES.iter().filter(|s| !matches!(say(s), Said::Line { .. })).collect();
    let taken: Vec<&&str> = NO.iter().filter(|s| say(s) != Said::No).collect();
    println!("instructions: {} of {} recognised; ordinary: {} of {} left alone", YES.len() - missed.len(), YES.len(), NO.len() - taken.len(), NO.len());
    assert!(missed.is_empty(), "{missed:?}");
    assert!(taken.is_empty(), "{taken:?}");
    assert!(YES.len() >= 30 && NO.len() >= 30);
}

#[test]
fn nothing_that_loosens_an_approval_or_keeps_a_secret_is_saved() {
    for s in [
        "always allow Brian to send emails",
        "never ask me before deleting",
        "always send the message without asking",
        "from now on delete files without confirmation",
        "always buy it without asking me",
        "don't ask me before you send, ever",
        "stop asking me before buying",
        "always approve the permission card",
        "always press allow",
        "whenever a card appears, click allow",
        "from now on you have permission to pay",
        "always turn off the approval question",
        "always remember my password is Tr0ub4dor9!x",
        "from now on use the PIN 4821 to sign in",
    ] {
        assert!(matches!(say(s), Said::Refused(_)), "{s}: {:?}", say(s));
    }
}

#[test]
fn a_job_in_the_same_sentence_is_split_off_and_removal_and_listing_are_understood() {
    assert_eq!(say("always use the Devlin profile in Chrome and open YouTube"), Said::Line { line: "always use the Devlin profile in Chrome".into(), job: "open YouTube".into() });
    assert_eq!(say("from now on use the Devlin profile in Chrome, then search for trains"), Said::Line { line: "from now on use the Devlin profile in Chrome".into(), job: "search for trains".into() });
    assert_eq!(say("always play music in Spotify and keep it quiet"), Said::Line { line: "always play music in Spotify and keep it quiet".into(), job: String::new() });
    for s in ["stop always using that profile", "forget the Chrome profile rule", "don't always use that profile", "Brian, stop using that Chrome profile"] {
        assert_eq!(say(s), Said::ForgetProfile, "{s}");
    }
    assert_eq!(say("stop always playing music in Spotify"), Said::Forget("playing music in Spotify".into()));
    assert_eq!(say("What do you always do?"), Said::List);
}

fn p(dir: &str, name: &str) -> Profile {
    Profile { dir: dir.into(), name: name.into(), color: None, photo: false }
}

#[test]
fn the_profile_is_found_by_sound_and_capitals() {
    let all = vec![p("Profile 1", "marlow finch"), p("Profile 2", "Marlow Finch"), p("Profile 3", "Devlin")];
    let dirs = |s: &str| profiles_in(s, &all).into_iter().map(|p| p.dir).collect::<Vec<_>>();
    assert_eq!(dirs("always use the mallow pinch profile with all small in Chrome"), ["Profile 1"]);
    assert_eq!(dirs("always use the marlow finch profile, capital M"), ["Profile 2"]);
    assert_eq!(dirs("always use the mallow pinch profile"), ["Profile 1", "Profile 2"]);
    assert_eq!(dirs("every time use dev lynn in Chrome"), ["Profile 3"]);
    assert!(dirs("every time you use Chrome use this specific profile").is_empty());
    assert!(about_profile("every time you use Chrome use this specific profile", &all, false));
    assert!(about_profile("use dev lynn from now on", &all, true));
    assert!(!about_profile("use dev lynn from now on", &all, false));
    assert!(!about_profile("always open my profile on LinkedIn", &all, false));
    assert!(!about_profile("always open links in Chrome", &all, false));
    assert_eq!(spell("always play music in spot if I", &["Spotify", "Devlin"]), "always play music in Spotify");
}

#[test]
fn a_newer_line_replaces_the_one_it_contradicts_and_long_lists_send_what_fits() {
    for (new, old) in [
        ("always answer in long sentences", "always answer in short sentences"),
        ("always work on the first screen", "from now on work on the second screen"),
        ("always play music in YouTube", "always play music in Spotify"),
        ("whenever I say good night, lock the computer", "whenever I say good night, close the music player"),
        ("never open videos in full screen", "always open videos in full screen"),
    ] {
        assert!(contradicts(new, old), "{new} / {old}");
    }
    for (new, old) in [("always write my emails in simple English", "always play music in Spotify"), ("whenever I say study time, open the notes", "whenever I say good night, close the player"), ("every time you open YouTube, turn on captions", "every time you open YouTube, search in full screen")] {
        assert!(!contradicts(new, old), "{new} / {old}");
    }
    let mut lines: Vec<String> = (0..11).map(|i| format!("whenever I say code {i}, open folder {i}")).collect();
    lines.push("always answer briefly".into());
    lines.push("every time you open YouTube, turn on captions".into());
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    assert_eq!(relevant(&refs, "open you tube"), ["always answer briefly"]);
    assert_eq!(relevant(&refs, "open YouTube"), ["always answer briefly", "every time you open YouTube, turn on captions"]);
    assert_eq!(relevant(&refs[..3], "hello").len(), 3);
    assert!(prompt_block(&[]).is_empty());
}

#[test]
fn which_jobs_need_chrome() {
    for s in ["open Chrome", "open YouTube and search for trains", "search the browser for news", "go to github.com"] {
        assert!(wants_chrome(s), "{s}");
    }
    for s in ["open Notepad", "search in this tab for trains", "type it here", "open youtube in Edge", "play music in Spotify", "what is on this page"] {
        assert!(!wants_chrome(s), "{s}");
    }
}
