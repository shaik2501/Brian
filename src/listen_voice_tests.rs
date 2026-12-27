//! "Only listen to my voice": what each voice may do, and the listening path with it on.
use super::*;

fn every_act() -> Vec<Act> {
    let t = || "x".to_string();
    let all = vec![Act::Drop, Act::Yes, Act::End, Act::Stop, Act::Command(t()), Act::Correct(t()), Act::Answer(t()), Act::Allow, Act::Deny, Act::NeedsName, Act::Unclear(t()), Act::NotSure, Act::NotYou];
    // a new kind of act does not compile until it is listed above
    for a in &all {
        match a {
            Act::Drop | Act::Yes | Act::End | Act::Stop | Act::Command(_) | Act::Correct(_) | Act::Answer(_) | Act::Allow | Act::Deny | Act::NeedsName | Act::Unclear(_) | Act::NotSure | Act::NotYou => {}
        }
    }
    all
}

#[test]
fn what_each_voice_may_do() {
    for act in every_act() {
        let name = format!("{act:?}");
        let again = || every_act().into_iter().find(|a| format!("{a:?}") == name).unwrap();
        assert_eq!(by_voice(again(), Voice::Sure), act);
        let not_sure = by_voice(again(), Voice::NotSure);
        assert_ne!(not_sure, Act::Allow, "{name}");
        assert_eq!(not_sure, if act == Act::Allow { Act::NotSure } else { again() });
        let other = by_voice(again(), Voice::Other);
        if matches!(act, Act::Stop | Act::Deny | Act::End) {
            assert_eq!(other, act);
        } else {
            assert_eq!(other, Act::Drop, "{name}");
        }
        let unsure = by_voice(again(), Voice::Unsure);
        assert_ne!(unsure, Act::Allow, "{name}");
        match act {
            Act::Stop | Act::Deny | Act::End | Act::Drop => assert_eq!(unsure, act),
            Act::Allow | Act::NotSure => assert_eq!(unsure, Act::NotSure),
            Act::Yes | Act::Command(_) | Act::Correct(_) | Act::Answer(_) | Act::NeedsName | Act::Unclear(_) | Act::NotYou => assert_eq!(unsure, Act::NotYou, "{name}"),
        }
    }
}

#[test]
fn another_voice_cannot_allow_but_can_stop_and_deny() {
    let card = Situation { card: Some(("Press \"Send\" on Gmail?", true)), busy: true, ..Default::default() };
    let other = |t: &str| by_voice(gate(t, &card), Voice::Other);
    assert_eq!(other("Brian, allow it."), Act::Drop);
    assert_eq!(other("Brian, open Chrome."), Act::Drop);
    assert_eq!(other("Brian, stop."), Act::Stop);
    assert_eq!(other("deny"), Act::Deny);
    assert_eq!(other("Brian, end listening."), Act::End);
    // the user with a low score gets the hint, never an allow
    assert_eq!(by_voice(gate("Brian, allow it.", &card), Voice::Unsure), Act::NotSure);
}

#[test]
fn what_is_done_with_a_checked_sentence() {
    for urgent in [false, true] {
        assert_eq!(admit(Who::Me, true, 9.0, urgent), Admit::Hear(Voice::Sure));
        assert_eq!(admit(Who::Me, false, 1.0, urgent), Admit::Hear(Voice::NotSure));
    }
    assert_eq!(admit(Who::Unsure, false, 1.0, false), Admit::NotYou);
    assert_eq!(admit(Who::NotMe, false, 1.0, false), Admit::Silent);
    assert_eq!(admit(Who::Unsure, false, 3.0, true), Admit::Hear(Voice::Unsure));
    assert_eq!(admit(Who::NotMe, false, 3.0, true), Admit::Hear(Voice::Other));
    assert_eq!(admit(Who::Unsure, false, 3.1, true), Admit::NotYou);
    assert_eq!(admit(Who::NotMe, false, 3.1, true), Admit::Silent);
}

#[test]
fn other_voices_cannot_push_out_the_users_sentence() {
    let u = |voice, n| Utterance { wav: vec![n], started: Instant::now(), playing: false, voice };
    let mut q: VecDeque<_> = [u(Voice::Sure, 1), u(Voice::Unsure, 2), u(Voice::Other, 3), u(Voice::NotSure, 4)].into();
    shed_others(&mut q);
    assert_eq!(q.iter().map(|u| u.wav[0]).collect::<Vec<_>>(), [1, 4]);
}

#[test]
fn with_the_check_on_and_no_saved_voice_listening_does_not_start() {
    assert!(!crate::voiceid::Print::exists());
    let s = Settings { only_my_voice: true, ..Default::default() };
    let got = start(s, Source::Wav("no-such.wav".into()), Default::default(), Box::new(|| {}));
    assert_eq!(got.err().as_deref(), Some(CANT_CHECK));
}

/// The voice is checked before anything is made into words, and another voice never moves the clocks.
#[test]
fn the_check_comes_first() {
    let src = include_str!("listen.rs");
    let thread = &src[src.find("brian-listen-stt").unwrap()..];
    assert!(thread.find("c.check(").unwrap() < thread.find("transcribe(&u.wav)").unwrap());
    let ui = include_str!("ui_listen.rs");
    assert!(ui.contains("let act = listen::by_voice(act, voice);"));
    assert_eq!(ui.matches("session.note(").count(), 1);
    assert!(ui.contains("if own {\n            l.session.note(") || ui.contains("if own {\r\n            l.session.note("));
}

/// The listening threads with the real speech detector and voice model and a stand-in for speech recognition:
/// another voice, then the user's (made wavs, no microphone).
#[test]
#[ignore]
fn real_listening_hears_only_the_user() {
    use crate::voiceid::tests::{MODEL, WAVS};
    let read = |name: &str| read_wav_16k(std::path::Path::new(&format!(r"{WAVS}\{name}.wav"))).unwrap();
    let checker = || {
        let mut m = voiceid::VoiceId::load_from(std::path::Path::new(MODEL)).unwrap();
        let takes = (0..5).map(|i| m.from_wav(&crate::audio::Recorder::finish(read(&format!("adam-{i}"))).unwrap()).unwrap()).collect();
        Checker::new(m, &voiceid::Print::from_takes(takes).unwrap(), "normal")
    };
    for urgent in [false, true] {
        let mut sound = vec![0.0f32; RATE];
        for name in ["bella-6", "adam-6"] {
            sound.extend(read(name));
            sound.extend(vec![0.0; RATE * 2]);
        }
        let p = std::env::temp_dir().join(format!("brian-voice-listen-{}-{urgent}.wav", std::process::id()));
        let spec = hound::WavSpec { channels: 1, sample_rate: RATE as u32, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut w = hound::WavWriter::create(&p, spec).unwrap();
        for x in &sound {
            w.write_sample((x.clamp(-1.0, 1.0) * 32767.0) as i16).unwrap();
        }
        w.finalize().unwrap();
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let c = calls.clone();
        let transcribe: Transcribe = Box::new(move |_| {
            c.fetch_add(1, Ordering::SeqCst);
            Ok("Brian, stop.".into())
        });
        // no speech server: the folder does not exist
        let s = Settings { whisper_dir: r"Z:\no-such-folder".into(), ..Default::default() };
        let l = run(s, Source::Wav(p), Default::default(), Box::new(|| {}), Some(checker()), transcribe).unwrap();
        l.urgent.store(urgent, Ordering::SeqCst);
        let until = Instant::now() + Duration::from_secs_f64(sound.len() as f64 / RATE as f64 + 4.0);
        let mut voices = Vec::new();
        while let Ok(m) = l.rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
            match m {
                Msg::Heard { voice, .. } => voices.push(voice),
                Msg::NotYou => println!("urgent {urgent}: \"not you\""),
                _ => panic!("listening failed"),
            }
        }
        println!("urgent {urgent}: transcribed {}, voices {voices:?}", calls.load(Ordering::SeqCst));
        assert_eq!(calls.load(Ordering::SeqCst), voices.len());
        if urgent {
            assert_eq!(voices.len(), 2);
            assert_eq!(voices[0], Voice::Other);
            assert_ne!(voices[1], Voice::Other);
        } else {
            assert_eq!(voices.len(), 1);
            assert_ne!(voices[0], Voice::Other);
        }
    }
}
