//! "Your voice": every state drawn and clicked, the switch rules, teaching with a made-up microphone and voice check.
//! No real microphone, model, saved voice or settings file is touched.
use super::*;
use crate::settings_voice::{NOT_A_LOCK, PRIVATE_LINE, SURE, SWITCH, TEACH_AGAIN};
use egui::accesskit::{Node, Role};
use std::cell::RefCell;
use std::collections::VecDeque;

/// What the stand-ins do and what was asked of them.
#[derive(Default)]
struct Fake {
    ready: bool,
    exists: bool,
    no_ears: bool,
    no_mic: bool,
    /// the detector: speech was heard / it has ended
    speech: bool,
    done: bool,
    /// what the voice check says to the next sentences (empty = fine)
    embed: VecDeque<Result<(), &'static str>>,
    /// what the comparing says next (empty = fine)
    print: VecDeque<usize>,
    mics_open: usize,
    opened: usize,
    printed: usize,
    saved: usize,
    forgotten: usize,
    part: Option<&'static Component>,
    tools: std::path::PathBuf,
}

thread_local!(static FAKE: RefCell<Fake> = RefCell::new(Fake::default()));

fn fake<T>(f: impl FnOnce(&mut Fake) -> T) -> T {
    FAKE.with(|x| f(&mut x.borrow_mut()))
}

struct FakeTake;
impl Take for FakeTake {
    fn heard(&mut self) -> Vec<f32> {
        vec![0.06; 512]
    }
    fn all(&mut self) -> Vec<f32> {
        vec![0.2; 16_000]
    }
}
impl Drop for FakeTake {
    fn drop(&mut self) {
        fake(|f| f.mics_open -= 1);
    }
}

struct FakeEars;
impl Ears for FakeEars {
    fn push(&mut self, _: &[f32]) {}
    fn ended(&self, quiet: u32) -> bool {
        fake(|f| if quiet == 0 { f.speech } else { f.done })
    }
}

fn backend() -> Backend {
    Backend {
        ready: || fake(|f| f.ready),
        missing: || fake(|f| f.part.into_iter().collect()),
        tools: |_| fake(|f| f.tools.clone()),
        local_http: true,
        exists: || fake(|f| f.exists),
        open_mic: |_| {
            fake(|f| {
                if f.no_mic {
                    return Err("The microphone could not be opened.".to_string());
                }
                f.mics_open += 1;
                f.opened += 1;
                Ok(Box::new(FakeTake) as Box<dyn Take>)
            })
        },
        ears: || fake(|f| (!f.no_ears).then(|| Box::new(FakeEars) as Box<dyn Ears>)),
        embedder: || {
            let script = Mutex::new(fake(|f| std::mem::take(&mut f.embed)));
            Arc::new(move |_| match script.lock().unwrap().pop_front() {
                Some(Err(e)) => Err(Bad::Again(e.to_string())),
                _ => Ok(vec![1.0; 256]),
            })
        },
        print: |takes| {
            fake(|f| {
                assert_eq!(takes.len(), SENTENCES.len());
                f.printed += 1;
                match f.print.pop_front() {
                    Some(i) => Err(i),
                    None => Ok(Print { takes }),
                }
            })
        },
        save: |_| {
            fake(|f| {
                f.saved += 1;
                f.exists = true;
                Ok(())
            })
        },
        forget: || {
            fake(|f| {
                f.forgotten += 1;
                f.exists = false;
                Ok(())
            })
        },
    }
}

fn voice() -> MyVoice {
    fake(|f| {
        *f = Fake { ready: true, speech: true, done: true, ..Default::default() };
    });
    MyVoice { backend: backend(), ..Default::default() }
}

/// A teaching under way, with a clock of its own.
struct Run {
    v: MyVoice,
    edit: Settings,
    now: Instant,
    saved: bool,
}

impl Run {
    fn start(mut v: MyVoice) -> Run {
        let mut edit = Settings::default();
        let now = Instant::now();
        v.act(MyAct::Teach, &mut edit, None, now, &egui::Context::default());
        assert!(v.teaching());
        Run { v, edit, now, saved: false }
    }
    fn tick(&mut self, ahead: Duration) {
        self.now += ahead;
        self.saved |= self.v.tick(self.now, &mut self.edit);
    }
    fn number(&self) -> usize {
        match self.v.view() {
            YourVoice::Teaching { number, .. } => number,
            other => panic!("not teaching: {other:?}"),
        }
    }
    fn note(&self) -> Option<String> {
        match self.v.view() {
            YourVoice::Teaching { note, .. } => note,
            _ => None,
        }
    }
    /// The beat, the sentence, and the wait for its numbers.
    fn say(&mut self) {
        self.tick(BEAT);
        assert!(self.v.recording());
        self.tick(Duration::from_millis(100));
        self.checked();
    }
    fn checked(&mut self) {
        let end = Instant::now() + Duration::from_secs(5);
        while matches!(self.v.view(), YourVoice::Teaching { step: TeachStep::Checking, .. }) {
            assert!(Instant::now() < end);
            std::thread::sleep(Duration::from_millis(1));
            self.tick(Duration::ZERO);
        }
    }
}

#[test]
fn five_sentences_then_the_voice_is_saved_and_the_switch_goes_on() {
    let mut r = Run::start(voice());
    for i in 1..=5 {
        assert_eq!(r.number(), i);
        assert!(!r.edit.only_my_voice);
        r.tick(BEAT / 2);
        assert_eq!(fake(|f| f.mics_open), 0, "not before the beat is over");
        r.say();
        assert_eq!(fake(|f| f.mics_open), 0, "the microphone is let go after each sentence");
    }
    assert!(r.saved && !r.v.teaching() && r.edit.only_my_voice);
    assert_eq!(fake(|f| (f.opened, f.saved, f.printed)), (5, 1, 1));
    assert_eq!(r.v.view(), YourVoice::Saved { asking_forget: false, just_saved: true, error: None });
}

#[test]
fn a_bad_take_repeats_the_same_sentence() {
    let v = voice();
    fake(|f| f.embed = [Ok(()), Err("That was too quiet.")].into());
    let mut r = Run::start(v);
    r.say();
    r.say();
    assert_eq!(r.number(), 2);
    assert_eq!(r.note().as_deref(), Some("That was too quiet."));
    r.say();
    assert_eq!(r.number(), 3);
    assert_eq!(r.note(), None);
}

#[test]
fn a_sentence_that_sounds_different_is_the_only_one_said_again() {
    let v = voice();
    fake(|f| f.print = [1].into());
    let mut r = Run::start(v);
    for _ in 0..5 {
        r.say();
    }
    assert_eq!(r.number(), 2);
    assert_eq!(r.note().as_deref(), Some("Sentence 2 sounded different. Say it once more."));
    r.say();
    assert!(r.saved);
    assert_eq!(fake(|f| (f.opened, f.printed)), (6, 2));
}

#[test]
fn after_three_rounds_it_stops_with_plain_words() {
    let v = voice();
    fake(|f| f.print = [0, 4, 0, 2].into());
    let mut r = Run::start(v);
    for _ in 0..8 {
        r.say();
    }
    assert!(!r.v.teaching() && !r.saved && !r.edit.only_my_voice);
    assert_eq!(fake(|f| f.saved), 0);
    assert!(matches!(r.v.view(), YourVoice::NotTaught { error: Some(e) } if e.contains("sound too different")));
}

#[test]
fn silence_is_not_checked_and_fifteen_seconds_end_a_sentence() {
    let v = voice();
    fake(|f| (f.speech, f.done) = (false, false));
    let mut r = Run::start(v);
    r.tick(BEAT);
    r.tick(LONGEST - Duration::from_secs(1));
    assert!(r.v.recording());
    r.tick(Duration::from_secs(1));
    assert_eq!(r.number(), 1);
    assert!(r.note().unwrap().contains("didn't hear you"));
    assert_eq!(fake(|f| f.mics_open), 0);
}

#[test]
fn without_the_detector_a_done_button_ends_the_sentence() {
    let v = voice();
    fake(|f| f.no_ears = true);
    let mut r = Run::start(v);
    assert!(matches!(r.v.view(), YourVoice::Teaching { done_button: true, .. }));
    r.tick(BEAT);
    r.tick(Duration::from_secs(3));
    assert!(r.v.recording());
    r.v.act(MyAct::Done, &mut r.edit, None, r.now, &egui::Context::default());
    r.checked();
    assert_eq!(r.number(), 2);
}

#[test]
fn cancel_drops_everything_and_keeps_the_saved_voice() {
    let v = voice();
    fake(|f| f.exists = true);
    let mut r = Run::start(v);
    r.say();
    r.tick(BEAT);
    assert_eq!(fake(|f| f.mics_open), 1);
    r.v.act(MyAct::CancelTeach, &mut r.edit, None, r.now, &egui::Context::default());
    assert!(!r.v.teaching() && !r.v.recording());
    assert_eq!(fake(|f| (f.mics_open, f.saved, f.forgotten)), (0, 0, 0));
    r.tick(Duration::from_secs(60));
    assert_eq!(fake(|f| f.opened), 2, "nothing starts again");
    assert!(matches!(r.v.view(), YourVoice::Saved { just_saved: false, .. }));
    // and starting over begins at the first sentence
    let r = Run::start(r.v);
    assert_eq!(r.number(), 1);
}

#[test]
fn it_does_not_start_while_something_else_uses_brian_or_the_microphone() {
    for why in [blocked(true, false, false), blocked(false, true, false), blocked(false, false, true)] {
        let mut v = voice();
        v.act(MyAct::Teach, &mut Settings::default(), why, Instant::now(), &egui::Context::default());
        assert!(!v.teaching());
        assert_eq!(v.view(), YourVoice::NotTaught { error: why.map(str::to_string) });
    }
    assert_eq!(blocked(false, false, false), None);
    assert!(!must_cancel(true, false, false, false));
    for c in [must_cancel(false, false, false, false), must_cancel(true, true, false, false), must_cancel(true, false, true, false), must_cancel(true, false, false, true)] {
        assert!(c);
    }
}

#[test]
fn leaving_the_page_cancels_and_a_microphone_that_will_not_open_says_so() {
    let mut r = Run::start(voice());
    r.tick(BEAT);
    r.v.leave();
    assert!(!r.v.teaching() && fake(|f| f.mics_open) == 0);
    let v = voice();
    fake(|f| f.no_mic = true);
    let mut r = Run::start(v);
    r.tick(BEAT);
    assert!(!r.v.teaching());
    assert!(matches!(r.v.view(), YourVoice::NotTaught { error: Some(_) }));
}

// ---------------------------------------------------------------- the drawn page

struct Page {
    ctx: egui::Context,
    v: MyVoice,
    edit: Settings,
    nodes: Vec<Node>,
    acts: Vec<SAct>,
}

fn draw(ui: &mut egui::Ui, v: &MyVoice, edit: &mut Settings, reduce: bool) -> Vec<SAct> {
    let your = v.view();
    let (mut reduce, mut show_key, mut cursor, mut bub) = (reduce, false, true, true);
    let mem = view::MemView::default();
    let (mut mem_ui, mut rules_ui) = (view::MemUi::default(), view::RulesUi::default());
    let mut section = Section::Voice;
    let mut cx = SettingsCtx { edit, models: &[], mics: &[], show_key: &mut show_key, testing: false, test_msg: None, live_mode: PermMode::Remember, allowed: &[], bypass_confirm: false, reduce_motion: &mut reduce, show_cursor: &mut cursor, bubble_on: &mut bub, talk_label: "F9", voice_reason: None, voice_note: None, pick: view::PickView::Idle, pick_msg: None, mem: &mem, mem_ui: &mut mem_ui, rules_ui: &mut rules_ui, your_voice: &your };
    view::settings_page(ui, &mut section, &mut cx)
}

impl Page {
    fn new(v: MyVoice) -> Page {
        let ctx = egui::Context::default();
        view::apply_theme(&ctx);
        ctx.enable_accesskit();
        let mut p = Page { ctx, v, edit: Settings::default(), nodes: vec![], acts: vec![] };
        p.frame(vec![]);
        p
    }
    fn frame(&mut self, events: Vec<egui::Event>) {
        let raw = egui::RawInput { events, screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 3000.0))), ..Default::default() };
        let (v, edit, acts) = (&self.v, &mut self.edit, &mut self.acts);
        let mut out = self.ctx.run_ui(raw, |ui| acts.extend(draw(ui, v, edit, false)));
        out.textures_delta.clear();
        if let Some(t) = out.platform_output.accesskit_update {
            self.nodes = t.nodes.into_iter().map(|(_, n)| n).collect();
        }
        // what the app does with the buttons
        for a in std::mem::take(&mut self.acts) {
            match a {
                SAct::MyVoice(a) => {
                    self.v.act(a, &mut self.edit, None, Instant::now(), &self.ctx);
                }
                other => self.acts.push(other),
            }
        }
    }
    fn node(&self, label: &str) -> Option<&Node> {
        let named = |role| self.nodes.iter().find(|n| n.label() == Some(label) && n.role() == role);
        named(Role::CheckBox).or_else(|| named(Role::Button))
    }
    fn click(&mut self, label: &str) {
        self.frame(vec![]);
        let b = self.node(label).and_then(Node::bounds).unwrap_or_else(|| panic!("no {label}; {:?}", self.texts()));
        let p = egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
        let press = |pressed| egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        self.frame(vec![egui::Event::PointerMoved(p)]);
        self.frame(vec![press(true)]);
        self.frame(vec![press(false)]);
        self.frame(vec![]);
    }
    fn texts(&self) -> Vec<String> {
        self.nodes.iter().flat_map(|n| [n.label(), n.value()]).flatten().map(str::to_string).collect()
    }
    fn shows(&self, t: &str) -> bool {
        self.texts().iter().any(|x| x.contains(t))
    }
    fn switch_is_on(&self) -> bool {
        self.node(SWITCH).expect("the switch").toggled() == Some(egui::accesskit::Toggled::True)
    }
}

#[test]
fn a_missing_model_is_one_line_and_a_download_button_and_nothing_starts_by_itself() {
    let v = voice();
    fake(|f| {
        f.ready = false;
        f.part = Some(setup::component("speaker"));
    });
    let p = Page::new(v);
    assert!(p.shows("WeSpeaker voice check, 27 MB from huggingface.co (Wespeaker), Apache-2.0 licence."), "{:?}", p.texts());
    assert!(p.node("Download").is_some() && p.node("Teach Brian your voice").is_none() && p.node(SWITCH).is_none());
    assert!(!p.v.downloading() && !p.shows("It also needs"));
    let mut p = Page::new(p.v);
    p.edit.only_my_voice = true;
    p.frame(vec![]);
    assert!(!p.switch_is_on() && p.edit.only_my_voice, "shown off, the setting left alone");
}

#[test]
fn the_switch_is_never_on_without_a_saved_voice() {
    let mut p = Page::new(voice());
    assert!(p.shows(PRIVATE_LINE) && p.node(SWITCH).is_none());
    p.edit.only_my_voice = true;
    p.frame(vec![]);
    assert!(p.shows(TEACH_AGAIN) && !p.switch_is_on());
    p.click(SWITCH);
    assert!(!p.switch_is_on() && p.edit.only_my_voice && p.acts.is_empty(), "the file is not changed by itself");
}

#[test]
fn a_saved_voice_has_the_switch_the_strictness_and_forget_asks_first() {
    let v = voice();
    fake(|f| f.exists = true);
    let mut p = Page::new(v);
    assert!(!p.switch_is_on());
    assert!(p.shows("Holding F9 works for anyone.") && p.shows(SURE) && p.shows(NOT_A_LOCK));
    p.click(SWITCH);
    assert!(p.edit.only_my_voice && p.switch_is_on());
    assert_eq!(std::mem::take(&mut p.acts), [SAct::VoiceChanged]);
    p.click("Forget my voice");
    assert!(p.shows("Forget your voice?"));
    assert_eq!(fake(|f| f.forgotten), 0, "asks first");
    p.click("Keep it");
    assert!(!p.shows("Forget your voice?") && p.edit.only_my_voice);
    p.click("Forget my voice");
    p.click("Yes, forget it");
    assert_eq!(fake(|f| f.forgotten), 1);
    assert!(!p.edit.only_my_voice, "the switch goes off with the voice");
    p.frame(vec![]);
    assert!(p.node("Teach Brian your voice").is_some());
}

#[test]
fn teaching_shows_only_the_sentence_and_cancel() {
    let v = voice();
    let mut p = Page::new(v);
    p.click("Teach Brian your voice");
    assert!(p.v.teaching());
    p.frame(vec![]);
    assert!(p.shows("Sentence 1 of 5") && p.shows(SENTENCES[0]) && p.node("Cancel").is_some(), "{:?}", p.texts());
    assert!(!p.shows("Spoken replies") && !p.shows("Microphone") && p.node("Done").is_none());
    p.click("Cancel");
    assert!(!p.v.teaching());
}

#[test]
fn a_download_fetches_the_file_and_a_failed_one_says_why() {
    let dir = std::env::temp_dir().join(format!("brian-myvoice-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let body = vec![7u8; 4096];
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url: &'static str = Box::leak(format!("http://{}/model.onnx", listener.local_addr().unwrap()).into_boxed_str());
    let sha: &'static str = Box::leak(<sha2::Sha256 as sha2::Digest>::digest(&body).iter().map(|b| format!("{b:02x}")).collect::<String>().into_boxed_str());
    let served = body.clone();
    std::thread::spawn(move || {
        use std::io::{Read, Write};
        if let Ok((mut s, _)) = listener.accept() {
            let _ = s.read(&mut [0; 2048]);
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", served.len());
            let _ = s.write_all(&served);
        }
    });
    let c = setup::component("speaker");
    let made = |url: &'static str, target: &'static str| -> &'static Component { Box::leak(Box::new(Component { id: c.id, name: c.name, url, size: 4096, sha256: sha, licence: c.licence, from: c.from, unpacked: 0, wanted: None, only_wanted: false, target })) };
    let mut v = voice();
    fake(|f| {
        f.ready = false;
        f.tools = dir.clone();
        f.part = Some(made(url, "good.onnx"));
    });
    let wait = |v: &mut MyVoice| {
        let end = Instant::now() + Duration::from_secs(20);
        while v.downloading() {
            assert!(Instant::now() < end);
            std::thread::sleep(Duration::from_millis(5));
            v.tick(Instant::now(), &mut Settings::default());
        }
    };
    v.act(MyAct::Download, &mut Settings::default(), None, Instant::now(), &egui::Context::default());
    assert!(matches!(v.view(), YourVoice::Missing { progress: Some(_), .. }));
    wait(&mut v);
    assert_eq!(std::fs::read(dir.join("good.onnx")).unwrap(), body);
    assert!(matches!(v.view(), YourVoice::Missing { progress: None, error: None, .. }));
    fake(|f| f.part = Some(made("http://127.0.0.1:9/none", "bad.onnx")));
    v.act(MyAct::Download, &mut Settings::default(), None, Instant::now(), &egui::Context::default());
    wait(&mut v);
    assert!(matches!(v.view(), YourVoice::Missing { progress: None, error: Some(_), .. }));
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------- pictures

/// Run by hand: BRIAN_VOICE_SHOTS=<folder> cargo test voice_pictures -- --ignored
#[test]
#[ignore]
fn voice_pictures() {
    let dir = std::env::var("BRIAN_VOICE_SHOTS").expect("BRIAN_VOICE_SHOTS");
    std::fs::create_dir_all(&dir).unwrap();
    type Make = fn() -> (MyVoice, Settings);
    fn taught(on: bool, ask: bool, just: bool) -> (MyVoice, Settings) {
        let mut v = voice();
        fake(|f| f.exists = true);
        v.asking_forget = ask;
        v.just_saved = just;
        (v, Settings { only_my_voice: on, ..Default::default() })
    }
    fn teaching(note: bool, ears: bool) -> (MyVoice, Settings) {
        let v = voice();
        fake(|f| {
            f.no_ears = !ears;
            f.done = false;
        });
        let mut r = Run::start(v);
        r.tick(BEAT);
        r.tick(Duration::from_millis(100));
        if note {
            let t = r.v.teaching.as_mut().unwrap();
            t.at = 4;
            t.note = Some("Sentence 5 sounded different. Say it once more.".into());
        }
        (r.v, r.edit)
    }
    let states: [(&str, Make); 9] = [
        ("1-missing", || {
            let v = voice();
            fake(|f| {
                f.ready = false;
                f.part = Some(setup::component("speaker"));
            });
            (v, Settings::default())
        }),
        ("2-not-taught", || (voice(), Settings::default())),
        ("3-teaching", || teaching(false, true)),
        ("3b-teaching-again-done", || teaching(true, false)),
        ("4-saved", || taught(true, false, false)),
        ("4b-just-saved", || taught(true, false, true)),
        ("4c-forget-asks", || taught(true, true, false)),
        ("5-voice-gone", || (voice(), Settings { only_my_voice: true, ..Default::default() })),
        ("6-downloading", || {
            let mut v = voice();
            fake(|f| f.ready = false);
            let (tx, end) = std::sync::mpsc::channel();
            std::mem::forget(tx);
            v.download = Some(super::Download { cancel: Default::default(), state: Arc::new(Mutex::new(("WeSpeaker voice check", 11_000_000, 26_534_127, false))), end });
            (v, Settings::default())
        }),
    ];
    for (name, make) in states {
        for light in [true, false] {
            for (size, w, h) in [("wide", 900.0, 760.0), ("narrow", 420.0, 900.0)] {
                view::pal::set_light(light);
                let mut r = crate::preview::Renderer::new();
                view::apply_theme(&r.ctx);
                let (v, mut edit) = make();
                let img = r.render(w, h, 1.0, |root| {
                    egui::CentralPanel::default().frame(egui::Frame::new().fill(view::pal::BG()).inner_margin(egui::Margin::same(MARGIN as i8))).show(root, |ui| {
                        draw(ui, &v, &mut edit, false);
                    });
                });
                let theme = if light { "light" } else { "dark" };
                img.save(format!("{dir}/{name}-{theme}-{size}.png")).unwrap();
            }
        }
    }
    view::pal::set_light(true);
}
