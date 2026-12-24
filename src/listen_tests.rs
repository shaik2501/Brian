use super::*;

const C: usize = crate::vad::CHUNK;

/// chunks of (count, probability) through a segmenter; the lengths of the utterances it gave
fn run(seg: &mut Segmenter, parts: &[(usize, f32)]) -> Vec<usize> {
    let mut out = Vec::new();
    for (n, p) in parts {
        for _ in 0..*n {
            if let Some(u) = seg.feed(&[*p; C], *p) {
                out.push(u.len());
            }
        }
    }
    out
}

#[test]
fn an_utterance_keeps_400_ms_from_before_and_ends_after_quiet() {
    let mut s = Segmenter::new(500);
    let got = run(&mut s, &[(100, 0.0), (20, 0.9), (30, 0.0)]);
    let quiet = (MIN_END_MS as usize).div_ceil(32);
    assert_eq!(got, [(PRE_CHUNKS + 20 + quiet) * C]);
    assert!(PRE_CHUNKS * C >= RATE * 4 / 10);
    assert!(run(&mut s, &[(200, 0.0)]).is_empty(), "silence is never an utterance");
    assert!(run(&mut s, &[(2, 0.9), (60, 0.0)]).is_empty(), "a click is not speech");
    assert!(!s.in_speech());
}

#[test]
fn one_utterance_is_at_most_30_seconds() {
    let mut s = Segmenter::new(500);
    let got = run(&mut s, &[(2000, 0.9)]);
    assert_eq!(got[0], 30 * RATE);
}

fn idle<'a>() -> Situation<'a> {
    Situation::default()
}

#[test]
fn a_command_needs_the_name_first() {
    let cmd = |t: &str| Act::Command(t.into());
    for (t, rest) in [("Brian, open Notepad.", "open Notepad."), ("Hey Brian open Notepad", "open Notepad"), ("Okay, Brian, what time is it?", "what time is it?"), ("Bryan open gmail", "open gmail"), ("Brain, open gmail", "open gmail"), ("Brain, what time is it?", "what time is it?"), ("Ryan open gmail", "open gmail"), ("Brand, search for cats", "search for cats"), ("Ban please close the tab", "please close the tab")] {
        assert_eq!(gate(t, &idle()), cmd(rest), "{t}");
    }
    for t in ["open Notepad", "I told Brian to open Notepad", "Brain surgery is hard.", "Brain cells need sleep", "Brain, heart and lungs all work together", "Brand new shoes for the party", "Ryan is opening a shop next week", "Ryan said he would call", "Ban the use of plastic bags", "Brand loyalty takes years", "Ryan, how are you?", "allow it", "deny", "", "..."] {
        assert_eq!(gate(t, &idle()), Act::Drop, "{t}");
    }
}

#[test]
fn the_name_alone_takes_the_next_speech_for_8_seconds() {
    for t in ["Brian.", "Hey Brian", "Brian?"] {
        assert_eq!(gate(t, &idle()), Act::Yes, "{t}");
    }
    let t0 = Instant::now();
    let mut s = Session::new(t0);
    assert!(!s.after_yes(t0));
    s.note(&Act::Yes, t0);
    assert!(s.after_yes(t0 + Duration::from_secs(7)));
    assert!(!s.after_yes(t0 + Duration::from_secs(9)));
    assert_eq!(gate("open notepad", &Situation { after_yes: true, ..idle() }), Act::Command("open notepad".into()));
    s.note(&Act::Command("x".into()), t0 + Duration::from_secs(2));
    assert!(!s.after_yes(t0 + Duration::from_secs(3)), "used once");
}

#[test]
fn while_a_job_runs_only_the_name_gets_through() {
    let busy = Situation { busy: true, ..idle() };
    assert_eq!(gate("Brian, stop.", &busy), Act::Stop);
    assert_eq!(gate("Brian, stop.", &idle()), Act::Stop, "never a command for the model");
    assert_eq!(gate("Hey Brian, cancel", &busy), Act::Stop);
    assert_eq!(gate("Brian, use the other tab", &busy), Act::Correct("use the other tab".into()));
    for t in ["stop", "use the other tab", "no"] {
        assert_eq!(gate(t, &busy), Act::Drop, "{t}");
    }
}

#[test]
fn listening_ends_when_told_with_the_name() {
    for t in ["Brian, and listening", "Brian, end listening.", "Brian stop listening", "Hey Brian, stop listening please"] {
        assert_eq!(gate(t, &idle()), Act::End, "{t}");
        assert_eq!(gate(t, &Situation { busy: true, ..idle() }), Act::End, "{t}");
    }
    assert_eq!(gate("stop listening", &idle()), Act::Drop);
}

#[test]
fn a_question_with_choices_takes_only_a_choice() {
    let ch = vec!["Gray".to_string(), "Blue".to_string()];
    let q = Situation { question: Some(&ch), busy: true, ..idle() };
    for t in ["gray", "Gray.", "the blue one, please", "Brian, blue"] {
        assert!(matches!(gate(t, &q), Act::Answer(_)), "{t}");
    }
    for t in ["I painted the fence gray yesterday", "gray or blue", "what about green", "yes"] {
        assert_eq!(gate(t, &q), Act::Drop, "{t}");
    }
    assert_eq!(gate("Brian, open the folder first", &q), Act::Correct("open the folder first".into()));
    assert_eq!(gate("Brian, stop", &q), Act::Stop);
}

#[test]
fn a_question_the_job_ended_on_is_answered_without_the_name() {
    let ch = vec!["Gray".to_string(), "Blue".to_string()];
    let q = Situation { question: Some(&ch), ..idle() };
    assert_eq!(gate("blue", &q), Act::Answer("Blue".into()));
    assert_eq!(gate("the sky was nice", &q), Act::Drop);
    assert_eq!(gate("Brian, open notepad", &q), Act::Command("open notepad".into()));
}

#[test]
fn an_open_question_needs_the_name_only_while_something_plays() {
    let none: Vec<String> = Vec::new();
    let q = Situation { question: Some(&none), busy: true, ..idle() };
    assert_eq!(gate("call it shopping list", &q), Act::Answer("call it shopping list".into()));
    let p = Situation { question: Some(&none), busy: true, playing: true, ..idle() };
    assert_eq!(gate("call it shopping list", &p), Act::Drop);
    assert_eq!(gate("Brian, call it shopping list", &p), Act::Answer("call it shopping list".into()));
}

#[test]
fn no_permission_without_the_real_name() {
    let desc = "Send the email to Sam?";
    let card = Situation { card: Some((desc, true)), busy: true, ..idle() };
    for t in ["allow", "allow it", "yes", "yes, allow it", "go ahead", "send it", "always allow", "Ryan, allow it", "Brand, allow it", "Ban allow it", "Ryan, go ahead", "I said allow it to Brian"] {
        let a = gate(t, &card);
        assert_ne!(a, Act::Allow, "{t}");
        assert!(matches!(a, Act::NeedsName | Act::Drop), "{t}: {a:?}");
    }
    assert_eq!(gate("allow it", &card), Act::NeedsName);
    for t in ["Brian, allow it.", "Hey Brian, yes", "Bryan allow it", "Brain, allow it"] {
        assert_eq!(gate(t, &card), Act::Allow, "{t}");
    }
    // a card that appeared while the words were being said had not been seen
    assert_eq!(gate("Brian, allow it", &Situation { card: Some((desc, false)), ..idle() }), Act::NeedsName);
    for t in ["deny", "Deny.", "no", "don't allow", "Brian, deny", "Brian, don't send it", "Ryan, deny"] {
        assert_eq!(gate(t, &card), Act::Deny, "{t}");
    }
    for t in ["I don't know about that", "that was not what she said", "the weather is nice"] {
        assert_eq!(gate(t, &card), Act::Drop, "{t}");
    }
    // the name alone or "yes" after it never allows
    assert_ne!(gate("yes", &Situation { card: Some((desc, true)), after_yes: true, ..idle() }), Act::Allow);
}

#[test]
fn ten_minutes_without_a_word_to_brian_ends_it() {
    let t0 = Instant::now();
    let mut s = Session::new(t0);
    assert!(!s.quiet_too_long(t0 + Duration::from_secs(599)));
    assert!(s.quiet_too_long(t0 + Duration::from_secs(600)));
    // other talk does not count
    for i in 0..50 {
        s.note(&Act::Drop, t0 + Duration::from_secs(i * 11));
    }
    assert_eq!(s.dropped, 50);
    assert!(s.quiet_too_long(t0 + Duration::from_secs(600)));
    s.note(&Act::Command("x".into()), t0 + Duration::from_secs(500));
    assert!(!s.quiet_too_long(t0 + Duration::from_secs(1000)));
    assert!(s.quiet_too_long(t0 + Duration::from_secs(1100)));
}

#[test]
fn a_hold_is_as_before_a_single_tap_does_not_toggle_a_double_tap_does() {
    let t0 = Instant::now();
    let ms = |n| t0 + Duration::from_millis(n);
    let mut k = TalkTap::default();
    // hold
    assert_eq!(k.press(ms(0)), Tap::Start);
    assert_eq!(k.release(ms(1500)), Tap::Stop);
    assert!(!k.pending());
    // one tap: used like any recording once no second tap came
    assert_eq!(k.press(ms(2000)), Tap::Start);
    assert_eq!(k.release(ms(2100)), Tap::Wait);
    assert_eq!(k.tick(ms(2300)), Tap::Wait);
    assert_eq!(k.tick(ms(2600)), Tap::Stop);
    assert_eq!(k.tick(ms(2700)), Tap::Wait, "only once");
    // two taps: no recording is ever used
    assert_eq!(k.press(ms(3000)), Tap::Start);
    assert_eq!(k.release(ms(3100)), Tap::Wait);
    assert_eq!(k.press(ms(3300)), Tap::Wait);
    assert_eq!(k.release(ms(3400)), Tap::Toggle);
    assert_eq!(k.tick(ms(4000)), Tap::Wait);
    // tap, then hold: a normal recording
    assert_eq!(k.press(ms(5000)), Tap::Start);
    assert_eq!(k.release(ms(5100)), Tap::Wait);
    assert_eq!(k.press(ms(5200)), Tap::Wait);
    assert_eq!(k.release(ms(7000)), Tap::Stop);
}

#[test]
fn a_test_wav_is_read_at_16_khz() {
    let p = std::env::temp_dir().join(format!("brian-listen-{}.wav", std::process::id()));
    let spec = hound::WavSpec { channels: 1, sample_rate: 22_050, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut w = hound::WavWriter::create(&p, spec).unwrap();
    for _ in 0..22_050 {
        w.write_sample(1000i16).unwrap();
    }
    w.finalize().unwrap();
    let s = read_wav_16k(&p).unwrap();
    let _ = std::fs::remove_file(&p);
    assert!((s.len() as i32 - 16_000).abs() < 50);
}

/// Dropped speech never reaches a log, the screen, history or a request: the only path out of `heard` for a sentence
/// that is not for Brian returns before anything is done with its words.
#[test]
fn dropped_speech_returns_before_anything_uses_the_words() {
    let src = include_str!("ui_listen.rs");
    let body = &src[src.find("fn heard(").unwrap()..];
    let drop_at = body.find("if act == Act::Drop {").unwrap();
    let before = &body[..drop_at];
    let block = &body[drop_at..drop_at + body[drop_at..].find("return;").unwrap()];
    for used in ["transcript(", "show_text", "log_now", "agent.run", "agent.control", "say("] {
        assert!(!before.contains(used), "{used} before the drop");
        assert!(!block.contains(used), "{used} for dropped speech");
    }
    assert!(!block.contains("text"), "the log line holds only a count");
    // and the threads never write words anywhere
    let threads = &include_str!("listen.rs")[include_str!("listen.rs").find("pub fn start(").unwrap()..];
    assert!(!threads.contains("transcript(") && !threads.contains("File::create") && !threads.contains("fs::write"));
}

#[test]
fn off_at_start_and_only_local_speech_recognition() {
    let ui = include_str!("ui.rs");
    assert!(ui.contains("listening: None,"), "nothing turns it on by itself");
    assert_eq!(ui.matches("start_listening").count(), 0, "only the toggle starts it");
    let s = crate::settings::Settings { stt: "gemini".into(), ..Default::default() };
    assert!(crate::stt::local_available(&s).unwrap_err().contains("on this computer"));
    let s = crate::settings::Settings { stt: "whisper".into(), whisper_dir: "Z:\\no-such-folder".into(), ..Default::default() };
    assert!(crate::stt::local_available(&s).unwrap_err().contains("isn't installed"));
}

/// By hand: `BRIAN_TRACK=a.wav;b.wav cargo test --release tracks -- --ignored --nocapture`. Cuts each track with the
/// real detector, transcribes with the real local Whisper and prints what the gate would do when nothing is going on.
#[test]
#[ignore]
fn tracks() {
    let s = Settings { stt: "whisper".into(), ..Default::default() };
    crate::stt::start(&s);
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let hear = |samples: Vec<f32>| crate::audio::Recorder::finish(samples).ok().map(|w| rt.block_on(crate::stt::transcribe(&w, &s)).unwrap());
    // noise and near-silence must not be heard as the name
    let mut x = 7u32;
    let noise: Vec<f32> = (0..RATE * 4).map(|_| {
        x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
        ((x >> 16) as f32 / 32768.0 - 1.0) * 0.05
    }).collect();
    println!("silence heard as {:?}", hear(vec![0.0; RATE * 4]));
    for level in [0.01, 0.1, 0.5, 2.0, 6.0, 10.0] {
        for secs in [1, 4, 8] {
            let part: Vec<f32> = noise.iter().cycle().take(RATE * secs).map(|v| v * level).collect();
            println!("noise x{level} {secs}s heard as {:?}", hear(part));
        }
    }
    for p in std::env::var("BRIAN_TRACK").unwrap().split(';') {
        println!("== {p}");
        let mut vad = crate::vad::Vad::load().unwrap();
        let mut seg = Segmenter::new(s.vad_end_ms);
        let mut at = 0usize;
        for chunk in read_wav_16k(std::path::Path::new(p)).unwrap().chunks_exact(crate::vad::CHUNK) {
            let prob = vad.prob(chunk).unwrap();
            at += crate::vad::CHUNK;
            if let Some(u) = seg.feed(chunk, prob) {
                vad.reset();
                let start = (at - u.len()) as f32 / RATE as f32;
                let text = hear(u).unwrap_or_default();
                println!("{start:7.1}  {:?}  {text}", gate(&text, &Situation::default()));
            }
        }
    }
}

/// While the talk key records, the listening thread clears what it has and feeds nothing: the words cannot arrive twice.
#[test]
fn the_talk_key_never_makes_a_second_command() {
    let mut s = Segmenter::new(500);
    assert!(run(&mut s, &[(10, 0.9)]).is_empty());
    assert!(s.in_speech());
    s.clear(); // the key goes down
    assert!(!s.in_speech());
    assert!(run(&mut s, &[(60, 0.0)]).is_empty(), "nothing of the half-heard sentence comes out");
    // muted sound is thrown away with whatever was half heard
    let muted = std::sync::atomic::AtomicBool::new(true);
    assert!(super::deaf(&muted));
    assert!(include_str!("listen.rs").contains("ear.push(&muted,"));
    assert!(include_str!("ui_listen.rs").contains("self.listen_muted.store(self.recorder.is_some() || self.key_talk || self.tap.pending()"));
}
