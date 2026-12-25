use super::*;

#[test]
fn steps_open_in_order_and_only_the_key_cannot_wait() {
    let mut m = Marks::default();
    assert!(m.can_open(Step::Key) && !m.can_open(Step::Speech) && !m.can_finish());
    m.later[Step::Key.index()] = true;
    assert!(!m.done(Step::Key), "there is no later for the key");
    m.passed[Step::Key.index()] = true;
    assert!(m.can_open(Step::Speech) && !m.can_open(Step::Mic));
    m.later[Step::Speech.index()] = true;
    assert!(m.can_open(Step::Mic) && !m.can_open(Step::Vad));
    m.passed[Step::Mic.index()] = true;
    assert!(m.can_open(Step::Vad) && !m.can_open(Step::Extras) && !m.can_open(Step::Ready));
    m.later[Step::Vad.index()] = true;
    assert!(m.can_open(Step::Extras) && m.can_open(Step::Ready) && m.can_finish(), "the extras never block");
    assert_eq!(Step::Key.id(), None);
}

#[test]
fn an_existing_user_sees_no_change() {
    let old = Settings::from_toml("onboarded = true\nwhisper_dir = \"C:\\\\Old\\\\Whisper\"\n").unwrap();
    assert!(ready(&old));
    assert!(old.tools_dir.is_empty() && old.setup_later.is_empty() && later_names(&old).is_empty());
    assert_eq!(old.whisper_dir, r"C:\Old\Whisper");
    assert!(!ready(&Settings::default()), "a new user is not ready");
}

#[test]
fn every_way_of_giving_a_command_asks_the_gate() {
    let agent = include_str!("agent.rs");
    let run = &agent[agent.find("pub fn run(&self, cmd: Command)").unwrap()..];
    assert!(run[..300].contains("crate::setup::ready"), "the one place where jobs start");
    let ui = include_str!("ui.rs");
    for name in ["fn begin_talk(&mut self)", "fn submit_text(&mut self)", "crate::remote::RemoteEvent::Command { text, device } =>"] {
        let at = ui.find(name).unwrap_or_else(|| panic!("{name}"));
        assert!(ui[at..at + 500].contains("self.gated()"), "{name}");
    }
    let listen = include_str!("ui_listen.rs");
    let at = listen.find("pub(super) fn toggle_listening").unwrap();
    assert!(listen[at..at + 400].contains("self.gated()"), "hands-free listening");
    assert!(include_str!("remote.rs").contains("s.live.setup_needed"), "the phone is told at once");
    assert!(include_str!("main.rs").contains("FINISH_FIRST"), "the command line too");
}

#[test]
fn key_answers_are_told_apart() {
    let cases = [
        (400, "API key not valid. Please pass a valid API key.", KeyCheck::WrongKey),
        (401, "unauthenticated", KeyCheck::WrongKey),
        (403, "Your API key was reported as leaked.", KeyCheck::WrongKey),
        (403, "Permission denied", KeyCheck::NotAllowed),
        (400, "User location is not supported for the API use.", KeyCheck::NotAllowed),
        (404, "models/x is not found", KeyCheck::ModelUnavailable),
        (429, "Resource has been exhausted", KeyCheck::LimitReached),
        (0, "network error: error sending request", KeyCheck::NoInternet),
        (0, "request timed out", KeyCheck::Timeout),
        (503, "high demand", KeyCheck::ServerBusy),
        (400, "something else", KeyCheck::Other(400)),
    ];
    for (status, text, want) in cases {
        assert_eq!(classify(status, text), want, "{status} {text}");
    }
    assert!(KeyCheck::Works.passed() && KeyCheck::LimitReached.passed() && !KeyCheck::ModelUnavailable.passed());
}

#[test]
fn no_message_holds_the_key_or_what_google_sent() {
    let secret = "AIzaMadeUpNotARealKey123";
    for status in [0, 400, 401, 403, 404, 429, 500, 418] {
        let m = classify(status, &format!("bad key {secret}")).message();
        assert!(!m.contains(secret) && !m.contains("bad key"), "{m}");
    }
    assert_eq!(check_key("two words", "m"), KeyCheck::WrongKey, "refused before anything is sent");
}

#[test]
fn the_component_table_is_sound() {
    let mut ids = std::collections::HashSet::new();
    for c in &COMPONENTS {
        assert!(ids.insert(c.id), "{}", c.id);
        assert!(c.url.starts_with("https://"), "{}", c.url);
        assert!(c.sha256.len() == 64 && c.sha256.chars().all(|x| x.is_ascii_hexdigit()), "{}", c.id);
        assert!(c.size > 1_000_000 && !c.licence.is_empty() && !c.target.is_empty() && !c.from.is_empty(), "{}", c.id);
        assert_eq!(c.wanted.is_some(), c.url.ends_with(".zip"), "{}", c.id);
        assert_eq!(c.wanted.is_some(), c.unpacked > 0, "{}", c.id);
    }
}

fn folder(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("brian-setup-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

fn touch(p: &Path) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, b"x").unwrap();
}

#[test]
fn a_settings_file_with_explicit_paths_behaves_as_before() {
    let d = folder("explicit");
    let at = |n: &str| d.join(n).to_string_lossy().into_owned();
    let text = format!(
        "onboarded = true\ntools_dir = '{}'\nwhisper_dir = '{}'\nkokoro_dir = '{}'\nollama_exe = '{}'\nollama_models_dir = '{}'\n",
        at("t"), at("w"), at("k"), at("o\\ollama.exe"), at("m")
    );
    let s = Settings::from_toml(&text).unwrap();
    assert_eq!(tools_dir(&s), d.join("t"));
    assert_eq!(whisper_dir(&s), d.join("w"));
    assert_eq!(kokoro_dir(&s), d.join("k"));
    assert_eq!(ollama_exe(&s), at("o\\ollama.exe"));
    assert_eq!(ollama_models_dir(&s), at("m"));
    // the helpers no setting names on its own are found under the named tools folder
    assert_eq!(in_tools(&s, "everything"), d.join("t").join("everything"));
    touch(&d.join("w").join("whisper-server.exe"));
    touch(&d.join("w").join(&s.whisper_model));
    assert_eq!(whisper_place(&s), (d.join("w"), d.join("w").join(&s.whisper_model)));
}

#[test]
fn a_missing_entry_leads_to_the_tools_folder() {
    let d = folder("missing");
    let t = d.join("t");
    let s = Settings::from_toml(&format!("onboarded = true\ntools_dir = '{}'\n", t.display())).unwrap();
    assert_eq!(whisper_dir(&s), t.join("whisper"));
    assert_eq!(kokoro_dir(&s), t.join("kokoro"));
    assert_eq!(PathBuf::from(ollama_exe(&s)), t.join("ollama").join("ollama.exe"));
    assert_eq!(PathBuf::from(ollama_models_dir(&s)), t.join("ollama").join("models"));
    assert_eq!(whisper_place(&s).0, t.join("whisper"));
    // with nothing named at all: the tools folder the setup uses, and no drive is built in
    let new = Settings::default();
    assert!(new.whisper_dir.is_empty() && new.kokoro_dir.is_empty() && new.ollama_exe.is_empty() && new.ollama_models_dir.is_empty() && new.tools_dir.is_empty());
    assert_eq!(whisper_dir(&new), tools_dir(&new).join("whisper"));
}

#[test]
fn the_tools_folder_is_beside_brian_or_in_local_app_data() {
    let d = folder("paths");
    let local = d.join("appdata");
    assert_eq!(default_tools(&d, Some(&local)), d.join("tools"));
    assert_eq!(default_tools(&d.join("no-such-folder"), Some(&local)), local.join("Brian").join("tools"), "a folder that cannot be written");
}

#[test]
fn whisper_is_planned_by_card_and_reused_when_present() {
    let d = folder("whisper");
    let (conf, tools) = (d.join("conf"), d.join("tools"));
    let mut s = Settings { whisper_dir: conf.to_string_lossy().into_owned(), ..Default::default() };
    let ids = |p: &SpeechPlan| p.missing.iter().map(|c| c.id).collect::<Vec<_>>();
    assert_eq!(ids(&speech_plan(&s, &tools, true)), ["whisper-cuda", "model-turbo"]);
    assert_eq!(ids(&speech_plan(&s, &tools, false)), ["whisper-cpu", "model-small"]);
    s.whisper_language = "auto".into();
    assert_eq!(ids(&speech_plan(&s, &tools, false)), ["whisper-cpu", "model-turbo"]);
    s.whisper_language = "en".into();
    // installed by the setup: found in the tools folder
    touch(&tools.join(r"whisper\bin\Release\whisper-server.exe"));
    touch(&tools.join(r"whisper\ggml-small.en-q5_1.bin"));
    let p = speech_plan(&s, &tools, false);
    assert!(p.missing.is_empty());
    assert_eq!((p.dir.clone(), p.model_setting()), (tools.join("whisper"), "ggml-small.en-q5_1.bin".to_string()));
    s.whisper_model = p.model_setting();
    assert_eq!(whisper_place_in(&s, &tools).0, tools.join("whisper"));
    // an installation of the user's own wins
    touch(&conf.join("whisper-server.exe"));
    touch(&conf.join("ggml-small.en-q5_1.bin"));
    assert_eq!(speech_plan(&s, &tools, false).dir, conf);
    assert_eq!(whisper_place_in(&s, &tools).0, conf);
}

/// Read-only, with the files already on this computer; does nothing elsewhere.
#[test]
fn live_checks_with_the_installed_whisper_and_voice_detector() {
    let s = Settings::default();
    let (dir, model) = whisper_place(&s);
    if crate::stt::find_server(&dir).is_none() || !model.is_file() {
        eprintln!("live check: Whisper is not installed here; skipped");
    } else {
        crate::stt::check(&dir, &model, "en").expect("the speech check passes");
        eprintln!("live check: Whisper started and answered");
    }
    if !vad_missing().is_empty() {
        eprintln!("live check: the voice detector is not installed where tests look; skipped");
    } else {
        crate::vad::check().expect("the hands-free check passes");
        eprintln!("live check: Silero loaded and ran one chunk");
    }
}

#[test]
fn ollama_is_found_where_it_is_and_each_fault_is_told_apart() {
    let d = std::env::temp_dir().join(format!("brian-ollama-{}", std::process::id()));
    let normal = d.join("local").join("Programs").join("Ollama");
    std::fs::create_dir_all(&normal).unwrap();
    let (mine, theirs) = (d.join("ollama.exe"), normal.join("ollama.exe"));
    let local = d.join("local").to_string_lossy().into_owned();
    let find = |c: &std::path::Path| crate::local::find_ollama(&c.to_string_lossy(), Some(&local));
    assert_eq!(find(&mine), None);
    std::fs::write(&theirs, b"x").unwrap();
    // the normal install, without our folders
    assert_eq!(find(&mine), Some((theirs.to_string_lossy().into_owned(), false)));
    std::fs::write(&mine, b"x").unwrap();
    assert_eq!(find(&mine), Some((mine.to_string_lossy().into_owned(), true)));
    assert_eq!(crate::local::find_ollama("", None), None);
    let _ = std::fs::remove_dir_all(&d);

    use MemoryCheck as M;
    assert_eq!(memory_fault(false, false, false), M::NotInstalled);
    assert_eq!(memory_fault(false, false, true), M::DidNotStart);
    assert_eq!(memory_fault(true, false, true), M::ModelMissing);
    assert_eq!(memory_fault(true, true, true), M::NoAnswer);
    assert!(M::ModelMissing.message().contains(PULL_COMMAND));
}

/// Starts the real Ollama as the app does and embeds one word; stops only what it started.
#[test]
#[ignore]
fn real_memory_check() {
    assert!(crate::net::nothing_listening(11434), "something already listens on 11434; not touching it");
    let s = Settings::default();
    crate::local::configure(&s);
    let t = std::time::Instant::now();
    let got = check_memory_model(&s);
    println!("MemoryCheck: {got:?} in {} ms", t.elapsed().as_millis());
    crate::local::shutdown();
    std::thread::sleep(std::time::Duration::from_secs(1));
    println!("stopped: {}", crate::net::nothing_listening(11434));
}
