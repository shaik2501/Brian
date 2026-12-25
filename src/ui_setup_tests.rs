//! A scripted click-through of the real setup screen with egui's own input events and no window. The key goes to a
//! pretend model, the downloads come from a small server here with made-up files, and only the speech check, the
//! voice detector check, the transcription and the microphone have stand-ins.
use super::*;
use crate::setup::net_tests::in_child;
use egui::accesskit::{Node, Role};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::AtomicU32;
use std::sync::OnceLock;

const KEY: &str = "made-up-key-0123456789abcdefghij";
const OLD_KEY: &str = "made-up-old-key-zyxwvutsrqponmlk";

static FAKE: OnceLock<Vec<&'static Component>> = OnceLock::new();
static REJECT: AtomicBool = AtomicBool::new(false);
static SLOW: AtomicBool = AtomicBool::new(false);
static RESUMED: AtomicU32 = AtomicU32::new(0);

fn serve(files: Vec<(String, Vec<u8>)>, l: TcpListener) {
    let files = Arc::new(files);
    std::thread::spawn(move || {
        for c in l.incoming().flatten() {
            let files = files.clone();
            std::thread::spawn(move || {
                let mut c = c;
                let mut r = BufReader::new(c.try_clone().unwrap());
                let (mut first, mut from, mut len) = (String::new(), 0usize, 0usize);
                loop {
                    let mut line = String::new();
                    if r.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    let low = line.to_lowercase();
                    if let Some(v) = low.strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap_or(0);
                    }
                    if let Some(v) = low.strip_prefix("range: bytes=") {
                        from = v.trim().trim_end_matches('-').parse().unwrap_or(0);
                    }
                    if first.is_empty() {
                        first = line;
                    }
                }
                let _ = r.read_exact(&mut vec![0; len]);
                let path = first.split_whitespace().nth(1).unwrap_or("").to_string();
                if let Some((_, body)) = files.iter().find(|(n, _)| path == format!("/files/{n}")) {
                    let status = if from > 0 {
                        RESUMED.fetch_add(1, Ordering::SeqCst);
                        format!("206 Partial Content\r\nContent-Range: bytes {from}-{}/{}", body.len() - 1, body.len())
                    } else {
                        "200 OK".into()
                    };
                    let _ = write!(c, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len() - from);
                    for part in body[from..].chunks(8_000) {
                        if c.write_all(part).is_err() {
                            break;
                        }
                        if SLOW.load(Ordering::SeqCst) {
                            std::thread::sleep(Duration::from_millis(100));
                        }
                    }
                    return;
                }
                let (status, text) = if REJECT.load(Ordering::SeqCst) {
                    (400, r#"{"error":{"message":"API key not valid."}}"#)
                } else if first.starts_with("GET") {
                    (200, r#"{"models":[]}"#)
                } else {
                    (200, r#"{"candidates":[{"content":{"role":"model","parts":[{"text":"OK"}]}}]}"#)
                };
                let _ = write!(c, "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
            });
        }
    });
}

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

fn fake_component(c: &'static Component) -> &'static Component {
    // a test without the made-up downloads: the same part, with an address nothing answers at
    FAKE.get().and_then(|v| v.iter().find(|f| f.id == c.id).copied()).unwrap_or_else(|| {
        &*Box::leak(Box::new(Component { id: c.id, name: c.name, url: "http://127.0.0.1:9/none", size: c.size, sha256: c.sha256, licence: c.licence, from: c.from, unpacked: c.unpacked, wanted: c.wanted, only_wanted: c.only_wanted, target: c.target }))
    })
}

/// Made-up files under the real names, served locally.
fn make_world(dir: &Path) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
    let mut files = Vec::new();
    let mut parts = Vec::new();
    for id in ["whisper-cpu", "model-small", "model-turbo", "silero", "onnxruntime"] {
        let c = setup::component(id);
        let body = match c.wanted {
            Some(wanted) => {
                let src = dir.join(format!("zip-{id}"));
                std::fs::create_dir_all(src.join("Release")).unwrap();
                std::fs::write(src.join("Release").join(wanted), b"made up").unwrap();
                let zip = dir.join(format!("{id}.zip"));
                let tar = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join(r"System32\tar.exe");
                assert!(std::process::Command::new(tar).args(["-a", "-cf"]).arg(&zip).arg("-C").arg(&src).arg("Release").status().unwrap().success());
                std::fs::read(zip).unwrap()
            }
            None => (0..400_000u32).map(|i| (i % 251) as u8).collect(),
        };
        let sha = <sha2::Sha256 as sha2::Digest>::digest(&body).iter().map(|b| format!("{b:02x}")).collect::<String>();
        parts.push(&*Box::leak(Box::new(Component { id: c.id, name: c.name, url: leak(format!("{base}/files/{}", c.file_name())), size: body.len() as u64, sha256: leak(sha), licence: c.licence, from: c.from, unpacked: 0, wanted: c.wanted, only_wanted: c.only_wanted, target: c.target })));
        files.push((c.file_name().to_string(), body));
    }
    FAKE.set(parts).ok().unwrap();
    serve(files, l);
    base
}

fn backend(dir: &Path) -> Backend {
    std::fs::write(dir.join("mic.wav"), b"made up").unwrap();
    Backend {
        mics: || vec!["Test microphone".to_string()],
        speech_check: |d, m, _| if crate::stt::find_server(d).is_some() && m.is_file() { Ok(()) } else { Err(CheckError::Missing) },
        after_speech: |_| {},
        vad_check: || Ok(()),
        transcribe: |_, _| Ok("hello there".to_string()),
        component: fake_component,
        nvidia: || false,
        record_file: Some(dir.join("mic.wav")),
        local_http: true,
        memory: |_| setup::MemoryCheck::NotInstalled,
        voice_check: |_| Ok(()),
        dir: Some(dir.to_path_buf()),
    }
}

struct Screen {
    ui: SetupUi,
    env: Env,
    ctx: egui::Context,
    time: f64,
    nodes: Vec<Node>,
    /// the Setup page of a finished setup, rather than the running setup
    page: bool,
}

impl Screen {
    fn new(dir: &Path, settings: Settings) -> Screen {
        let ctx = egui::Context::default();
        crate::view::apply_theme(&ctx);
        ctx.enable_accesskit();
        let env = Env { settings: Arc::new(RwLock::new(settings)), ctx: ctx.clone(), busy: false };
        let ui = SetupUi { backend: Arc::new(backend(dir)), ..Default::default() };
        let mut s = Screen { ui, env, ctx, time: 1.0, nodes: Vec::new(), page: false };
        s.frame(vec![]);
        s
    }

    fn frame(&mut self, events: Vec<egui::Event>) {
        self.time += 0.1;
        let mut raw = egui::RawInput { events, time: Some(self.time), ..Default::default() };
        raw.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 1600.0)));
        let (ui_state, env, page) = (&mut self.ui, &self.env, self.page);
        let mut out = self.ctx.run_ui(raw, |ui| {
            if page && !ui_state.is_open() {
                ui_state.overview(ui, env);
            } else {
                ui_state.show(ui, env);
            }
        });
        out.textures_delta.clear();
        if let Some(t) = out.platform_output.accesskit_update {
            self.nodes = t.nodes.into_iter().map(|(_, n)| n).collect();
        }
    }

    /// Everything a screen reader would be told.
    fn text(&self) -> String {
        self.nodes.iter().map(|n| format!("{} {}\n", n.label().unwrap_or(""), n.value().unwrap_or(""))).collect()
    }

    fn wait(&mut self, what: &str) {
        let start = Instant::now();
        while !self.text().contains(what) {
            assert!(start.elapsed() < Duration::from_secs(30), "never showed {what:?}:\n{}", self.text());
            std::thread::sleep(Duration::from_millis(20));
            self.frame(vec![]);
        }
    }

    fn button(&self, label: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.label() == Some(label) && matches!(n.role(), Role::Button | Role::RadioButton))
    }

    fn enabled(&self, label: &str) -> bool {
        self.button(label).is_some_and(|n| !n.is_disabled())
    }

    fn at(&mut self, p: Pos2) {
        let click = |pressed| egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        self.frame(vec![egui::Event::PointerMoved(p)]);
        self.frame(vec![click(true)]);
        self.frame(vec![click(false)]);
        self.frame(vec![]);
        self.frame(vec![]);
    }

    /// Press the nth enabled button with this name.
    fn click_nth(&mut self, label: &str, nth: usize) {
        self.frame(vec![]);
        let found: Vec<_> = self.nodes.iter().filter(|n| n.label() == Some(label) && matches!(n.role(), Role::Button | Role::RadioButton) && !n.is_disabled()).filter_map(|n| n.bounds()).collect();
        let mut found = found;
        // top to bottom: the tree's own order says nothing
        found.sort_by(|a, b| a.y0.total_cmp(&b.y0).then(a.x0.total_cmp(&b.x0)));
        let b = *found.get(nth).unwrap_or_else(|| panic!("no enabled button {label:?}:\n{}", self.text()));
        self.at(Pos2::new(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32));
    }

    fn click(&mut self, label: &str) {
        self.click_nth(label, 0);
    }

    fn type_key(&mut self, text: &str) {
        let b = self.nodes.iter().find(|n| n.role() == Role::PasswordInput).or_else(|| self.nodes.iter().find(|n| n.role() == Role::TextInput)).and_then(|n| n.bounds()).expect("the key field");
        self.at(Pos2::new(b.x0 as f32 + 20.0, ((b.y0 + b.y1) / 2.0) as f32));
        self.frame(vec![egui::Event::Text(text.to_string())]);
        self.frame(vec![]);
        assert!(!self.text().contains(text), "the typed key is readable on the screen");
    }

    fn saved(&self, dir: &Path) -> Option<Settings> {
        std::fs::read_to_string(dir.join("settings.toml")).ok().and_then(|t| Settings::from_toml(&t))
    }
}

/// A folder and an environment of the test's own; None in the parent process.
fn scenario(name: &str) -> Option<(PathBuf, Settings)> {
    let full = format!("ui::setup_screen::tests::{name}");
    let dir = std::env::temp_dir().join(format!("brian-clicks-{name}-{}", std::process::id()));
    if std::env::var("BRIAN_TEST_CHILD").as_deref() != Ok(full.as_str()) {
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let d = dir.to_string_lossy().into_owned();
        let tools = format!("{d}\\tools");
        in_child(&full, &[("BRIAN_TEST_DIR", d.as_str()), ("BRIAN_TEST_TOOLS", tools.as_str()), ("BRIAN_TEST_INSTANCE", "clicks"), ("USERPROFILE", d.as_str()), ("GEMINI_API_KEY", ""), ("ORT_DYLIB_PATH", "")]);
        let _ = std::fs::remove_dir_all(&dir);
        return None;
    }
    let dir = PathBuf::from(std::env::var_os("BRIAN_TEST_DIR").unwrap());
    let base = make_world(&dir);
    unsafe { std::env::set_var("BRIAN_TEST_MODEL_URL", &base) };
    crate::runlog::init(dir.clone());
    let s = Settings { tools_dir: dir.join("tools").to_string_lossy().into_owned(), whisper_dir: dir.join("nowhere").to_string_lossy().into_owned(), embed_url: "http://127.0.0.1:9".into(), ..Default::default() };
    Some((dir, s))
}

fn no_key_in_files(dir: &Path) {
    for f in ["brian.log", "setup-record.toml"] {
        let t = std::fs::read_to_string(dir.join(f)).unwrap_or_default();
        assert!(!t.contains(KEY) && !t.contains(OLD_KEY), "{f} holds a key");
    }
}

#[test]
fn clicking_through_the_whole_setup() {
    let Some((dir, s)) = scenario("clicking_through_the_whole_setup") else { return };
    let mut sc = Screen::new(&dir, s);
    assert!(!sc.enabled("Speech") && !sc.enabled("Check key"), "a later step cannot be opened");
    // a wrong key stays on the first step and nothing is saved
    REJECT.store(true, Ordering::SeqCst);
    sc.type_key(KEY);
    sc.click("Check key");
    sc.wait("Google does not accept this key");
    assert!(!sc.enabled("Speech") && sc.saved(&dir).is_none());
    REJECT.store(false, Ordering::SeqCst);
    sc.click("Check key");
    sc.wait("The key works.");
    assert_eq!(sc.saved(&dir).unwrap().api_key, KEY);
    // speech: install, progress, cancel, install again
    sc.wait("Install will download:");
    assert!(!sc.enabled("Microphone"));
    SLOW.store(true, Ordering::SeqCst);
    sc.click("Install");
    sc.wait("Speech model (small English): ");
    sc.wait(" MB (");
    std::thread::sleep(Duration::from_millis(600));
    sc.click("Cancel");
    sc.wait("Cancelled.");
    assert!(!sc.enabled("Microphone"));
    SLOW.store(false, Ordering::SeqCst);
    sc.click("Try again");
    sc.wait("Speech recognition works.");
    assert!(RESUMED.load(Ordering::SeqCst) >= 1, "the second Install went on where the first stopped");
    // microphone
    sc.wait("Test your microphone");
    assert!(!sc.enabled("Hands-free"));
    sc.click("Test");
    sc.click("Stop");
    sc.wait("I heard: \"hello there\"");
    // hands-free
    sc.wait("Silero voice detector");
    assert!(!sc.enabled("Extras"));
    sc.click("Install");
    sc.wait("Hands-free listening works.");
    // extras are skipped
    sc.wait("These are optional.");
    sc.click("Continue");
    assert!(!setup::ready(&sc.saved(&dir).unwrap()), "no command before the last button");
    assert!(sc.button("Start using Brian").is_none() && !sc.ui.want_guide);
    sc.click("Next: a short guide");
    assert!(sc.ui.want_guide && sc.ui.finished_now(), "the guide follows the setup");
    let end = sc.saved(&dir).unwrap();
    assert!(setup::ready(&end) && end.setup_mic_ok && end.setup_later.is_empty() && !end.log_commands);
    let record = Record::load(&dir);
    for id in ["key", "speech", "microphone", "hands-free"] {
        assert_eq!(record.get(id).map(|e| e.result.as_str()), Some(record::OK), "{id}");
    }
    let said = std::fs::read_to_string(dir.join("brian.log")).unwrap_or_default() + &std::fs::read_to_string(dir.join("setup-record.toml")).unwrap();
    assert!(!said.contains("hello there"));
    no_key_in_files(&dir);
}

#[test]
fn quitting_in_the_middle_and_opening_again_carries_on() {
    let Some((dir, s)) = scenario("quitting_in_the_middle_and_opening_again_carries_on") else { return };
    let mut first = Screen::new(&dir, s);
    first.type_key(KEY);
    first.click("Check key");
    first.wait("The key works.");
    first.wait("Install will download:");
    first.click("Install");
    first.wait("Speech recognition works.");
    let saved = first.saved(&dir).unwrap();
    drop(first);
    let mut again = Screen::new(&dir, saved);
    again.wait("Test your microphone");
    assert!(!again.enabled("Hands-free"));
    again.click("Speech");
    again.wait("Worked when checked");
}

#[test]
fn every_step_that_can_wait_has_do_this_later() {
    let Some((dir, s)) = scenario("every_step_that_can_wait_has_do_this_later") else { return };
    let mut sc = Screen::new(&dir, s);
    assert!(sc.button("Do this later").is_none(), "the key cannot wait");
    sc.type_key(KEY);
    sc.click("Check key");
    sc.wait("The key works.");
    for heading in ["Install speech recognition", "Test your microphone", "Hands-free listening"] {
        sc.wait(heading);
        sc.click("Do this later");
    }
    sc.click("Continue");
    sc.wait("Speech: Not set up");
    // someone who has seen the guide goes through the setup a second time
    crate::ui::guide::mark_seen(&dir);
    sc.frame(vec![]);
    sc.click("Start using Brian");
    assert!(!sc.ui.want_guide, "shown once only");
    let end = sc.saved(&dir).unwrap();
    assert!(setup::ready(&end));
    assert_eq!(end.setup_later, ["speech", "microphone", "hands-free"]);
}

#[test]
fn the_guide_never_comes_by_itself_after_the_setup_is_finished() {
    let dir = std::env::temp_dir().join(format!("brian-guide-later-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // finished before this version (no marker), then after it was shown (a restart)
    let finished = Settings { onboarded: true, tools_dir: dir.join("tools").to_string_lossy().into_owned(), ..Default::default() };
    for shown in [false, true] {
        if shown {
            crate::ui::guide::mark_seen(&dir);
        }
        let mut sc = Screen::new(&dir, finished.clone());
        sc.ui = SetupUi { backend: sc.ui.backend.clone(), ..Default::default() };
        sc.page = true;
        for _ in 0..3 {
            sc.frame(vec![]);
        }
        assert!(!sc.ui.want_guide, "marker: {shown}");
        // the quiet button on the Setup page opens it, as often as wanted
        sc.click("Guide");
        assert!(sc.ui.want_guide && !sc.ui.finished_now(), "asked for, so closing goes back");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn changing_things_after_the_setup_keeps_what_works() {
    let Some((dir, mut s)) = scenario("changing_things_after_the_setup_keeps_what_works") else { return };
    s.onboarded = true;
    s.api_key = OLD_KEY.into();
    let mut sc = Screen::new(&dir, s);
    sc.ui = SetupUi { backend: sc.ui.backend.clone(), ..Default::default() };
    sc.page = true;
    sc.frame(vec![]);
    let page = sc.text();
    assert!(page.contains("Not checked yet") && !page.contains(OLD_KEY), "{page}");
    assert!(Record::load(&dir).0.is_empty(), "opening the page checks nothing that costs a request");
    let key = |sc: &Screen| sc.env.settings.read().unwrap().api_key.clone();
    // closed without doing anything: it blocks nothing
    sc.click("Change key");
    sc.wait("Key in use: Main key, ends in ...");
    sc.click("Close");
    assert!(!sc.ui.is_open() && setup::ready(&sc.env.settings.read().unwrap()));
    // a failed new key is not added and the old one stays in use
    sc.click("Change key");
    sc.click("Add key");
    REJECT.store(true, Ordering::SeqCst);
    sc.type_key(KEY);
    sc.click("Check and add");
    sc.wait("Google does not accept this key");
    assert_eq!(key(&sc), OLD_KEY);
    assert!(Record::load(&dir).get("key").is_none(), "a failed new key says nothing about the old one");
    assert_eq!(crate::keys::rows(&sc.env.settings.read().unwrap()).len(), 1);
    // cancel keeps it too, also with a check still on its way
    sc.click("Check and add");
    sc.click("Cancel");
    REJECT.store(false, Ordering::SeqCst);
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(20));
        sc.frame(vec![]);
    }
    assert_eq!(crate::keys::rows(&sc.env.settings.read().unwrap()).len(), 1);
    assert!(!sc.text().contains(OLD_KEY) && !sc.text().contains(KEY));
    // added only after its check passes, and not used until asked
    sc.click("Add key");
    sc.type_key(KEY);
    sc.click("Check and add");
    sc.wait("The key works.");
    let rows = crate::keys::rows(&sc.env.settings.read().unwrap());
    assert_eq!((rows.len(), rows[1].name.as_str(), rows[1].state), (2, "Key 2", crate::keys::KeyState::Works));
    assert_eq!(key(&sc), OLD_KEY);
    // while a job runs the key in use is not changed
    sc.env.busy = true;
    sc.click("Use this key");
    sc.wait(BUSY);
    assert_eq!(key(&sc), OLD_KEY);
    sc.env.busy = false;
    sc.click("Use this key");
    assert_eq!(key(&sc), KEY, "used from now on, without a restart");
    assert_eq!(Record::load(&dir).get("key").unwrap().result, record::OK);
    // removing the key in use asks which is next; the only key cannot be removed
    sc.click_nth("Remove", 1);
    sc.wait("choose which key Brian uses instead");
    sc.click("Use Main key and remove");
    assert_eq!(key(&sc), OLD_KEY);
    let rows = crate::keys::rows(&sc.env.settings.read().unwrap());
    assert_eq!((rows.len(), rows[0].name.as_str()), (1, "Main key"));
    assert!(sc.button("Remove").is_none());
    assert_eq!(sc.saved(&dir).map(|s| s.keys.len()), Some(1), "the removed key is gone from the file too");
    assert!(!sc.text().contains(KEY) && !sc.text().contains(OLD_KEY));
    // rename
    sc.click("Rename");
    sc.click("Keep the name");
    sc.click("Close");
    // hands-free: installed from here, then its files vanish
    sc.click("Set up hands-free");
    sc.wait("Silero voice detector");
    sc.click("Install");
    sc.wait("Hands-free listening works.");
    sc.click("Close");
    sc.wait("Working");
    std::fs::remove_file(dir.join(r"tools\silero-vad\silero_vad.onnx")).unwrap();
    sc.ui.open_page();
    sc.wait("Needs attention: what it needs is no longer there");
    no_key_in_files(&dir);
}

#[test]
fn testing_the_microphone_stops_the_voice_and_nothing_is_said_while_it_records() {
    if !crate::setup::net_tests::in_child("ui::setup_screen::tests::testing_the_microphone_stops_the_voice_and_nothing_is_said_while_it_records", &[]) {
        return;
    }
    let dir = std::env::temp_dir().join(format!("brian-voice-mic-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let on = Settings { speak_replies: true, onboarded: true, ..Settings::default() };
    // switched off, which is the default, nothing is started at all, so nothing is loaded
    assert!(!super::super::voicing::may_start(&Settings { onboarded: true, ..Settings::default() }, false));
    let mut sc = Screen::new(&dir, on.clone());
    let p = crate::tts::Paths { model: "Z:/no".into(), engine_lib: "Z:/no".into() };
    let tts = crate::tts::Tts::start(p, 1, crate::tts::Output::Silent(Default::default()), |_| true, Duration::from_secs(60));
    tts.play_for_test(24_000 * 20);
    assert!(tts.is_speaking());
    sc.ui.speech = Check::Passed(String::new());
    sc.ui.test_mic(&sc.env);
    assert!(!tts.is_speaking(), "the test must hear the person, not Brian");
    assert!(sc.ui.mic_recording());
    assert!(!super::super::voicing::may_start(&on, sc.ui.mic_recording()));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn first_run_has_every_step_in_order_and_no_other_way_out() {
    use crate::pages::Page;
    let fresh = Marks::default();
    assert_eq!(first_run::look(Step::Key, Step::Key, &fresh), first_run::Look::Now);
    for step in &Step::ALL[1..] {
        assert_eq!(first_run::look(*step, Step::Key, &fresh), first_run::Look::Ahead, "{step:?}");
        assert!(!fresh.can_open(*step), "{step:?} cannot be opened before the key");
    }
    assert_eq!(first_run::ring_text(Step::Key, &fresh), "0 of 5 done");
    let mut one = Marks::default();
    one.passed[Step::Key.index()] = true;
    one.later[Step::Speech.index()] = true;
    assert_eq!(first_run::ring_text(Step::Mic, &one), "1 of 5 done", "a skipped step is not a finished one");
    for p in [Page::Activity, Page::Setup, Page::Settings] {
        assert!(super::super::page_while(true, p) == Page::Home, "no other page during the first run");
        assert!(super::super::page_while(false, p) == p, "a finished setup never sees the first run in the way");
    }
}

#[test]
fn opening_home_checks_nothing_and_never_says_working_unchecked() {
    let dir = std::env::temp_dir().join(format!("brian-home-parts-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let ui = SetupUi { backend: Arc::new(backend(&dir)), ..Default::default() };
    let parts = ui.home_parts(&Settings::default(), &[]);
    assert_eq!(parts.len(), 7);
    assert!(parts.iter().all(|p| p.mark != crate::home::Mark::Working));
    assert!(!dir.join("setup-record.toml").exists(), "nothing was checked or written down");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_voice_says_working_only_after_its_own_check() {
    let dir = std::env::temp_dir().join(format!("brian-voice-row-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // made-up voice files, so that the voice counts as installed
    let k = dir.join("kokoro");
    let model = k.join("model");
    let lib = k.join("engine-1.13.8").join("lib");
    std::fs::create_dir_all(model.join("espeak-ng-data")).unwrap();
    std::fs::create_dir_all(&lib).unwrap();
    for f in ["model.onnx", "voices.bin", "tokens.txt"] {
        std::fs::write(model.join(f), b"made up").unwrap();
    }
    for f in ["sherpa-onnx-c-api.dll", "onnxruntime.dll"] {
        std::fs::write(lib.join(f), b"made up").unwrap();
    }
    let settings = Settings { speak_replies: true, kokoro_dir: k.to_string_lossy().into_owned(), onboarded: true, ..Default::default() };
    let mut sc = Screen::new(&dir, settings.clone());
    sc.page = true;
    sc.frame(vec![]);
    let voice = |sc: &Screen| sc.ui.home_parts(&settings, &[]).pop().unwrap().mark;
    assert_eq!(voice(&sc), crate::home::Mark::NotChecked, "opening the page checks nothing");
    sc.ui.check_row(&sc.env, setup_page::VOICE_ROW);
    let start = Instant::now();
    while voice(&sc) != crate::home::Mark::Working {
        assert!(start.elapsed() < Duration::from_secs(30), "the check never finished");
        std::thread::sleep(Duration::from_millis(20));
        sc.ui.pump(&sc.env);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_refused_key_is_not_offered_and_is_checked_before_use() {
    let Some((dir, mut s)) = scenario("a_refused_key_is_not_offered_and_is_checked_before_use") else { return };
    s.onboarded = true;
    s.api_key = OLD_KEY.into();
    crate::keys::normalize(&mut s);
    let spare = crate::keys::add(&mut s, "Spare", KEY).unwrap();
    let third = crate::keys::add(&mut s, "Third", "pretend-only-key-ccccccccccccccccccccccccZZz3").unwrap();
    crate::keys::record_check(&mut s, spare, &crate::setup::KeyCheck::WrongKey, 5);
    let mut sc = Screen::new(&dir, s);
    sc.page = true;
    sc.frame(vec![]);
    let key = |sc: &Screen| sc.env.settings.read().unwrap().api_key.clone();
    sc.click("Change key");
    sc.click_nth("Remove", 0);
    sc.wait("choose which key Brian uses instead");
    assert!(sc.button("Use Third and remove").is_some() && sc.button("Use Spare and remove").is_none());
    assert!(!sc.text().contains("refused every other"));
    sc.click("Keep it");
    // Google still refuses it: it does not become the key in use
    REJECT.store(true, Ordering::SeqCst);
    sc.click_nth("Use this key", 0);
    sc.wait("Google does not accept this key");
    assert_eq!(key(&sc), OLD_KEY);
    REJECT.store(false, Ordering::SeqCst);
    sc.click_nth("Use this key", 0);
    sc.wait("The key works.");
    assert_eq!(key(&sc), KEY);
    // only refused ones left: the question says so
    {
        let mut live = sc.env.settings.write().unwrap();
        let main = crate::keys::rows(&live)[0].id;
        crate::keys::record_check(&mut live, main, &crate::setup::KeyCheck::WrongKey, 6);
        crate::keys::record_check(&mut live, third, &crate::setup::KeyCheck::WrongKey, 6);
    }
    sc.click_nth("Remove", 1);
    sc.wait("Google refused every other saved key.");
}

#[test]
fn the_backup_note_waits_for_a_saved_key() {
    let dir = std::env::temp_dir().join(format!("brian-backup-note-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let sc = Screen::new(&dir, Settings::default());
    assert!(!sc.text().contains(crate::keys::BACKUP_NOTE));
    let mut s = Settings { api_key: "made-up-key-AAAA1111".into(), ..Default::default() };
    crate::keys::normalize(&mut s);
    assert!(Screen::new(&dir, s).text().contains(crate::keys::BACKUP_NOTE));
    let _ = std::fs::remove_dir_all(&dir);
}
