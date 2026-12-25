//! The guide, drawn and clicked with egui's own input events and no window.
use super::*;
use egui::accesskit::{Node, Role};

const ALL: Machine = Machine { nvidia: true, speech: true, speech_on_card: true, voice_detector: true, search: true };

struct Screen {
    ctx: egui::Context,
    g: Guide,
    s: Settings,
    time: f64,
    size: Vec2,
    nodes: Vec<Node>,
    acts: Vec<Act>,
}

impl Screen {
    fn new(page: usize, reopened: bool, machine: Machine, s: Settings) -> Screen {
        let ctx = egui::Context::default();
        crate::view::apply_theme(&ctx);
        ctx.enable_accesskit();
        let mut v = Screen { ctx, g: Guide { page, reopened, machine }, s, time: 1.0, size: Vec2::new(900.0, 1400.0), nodes: Vec::new(), acts: Vec::new() };
        v.frame(vec![]);
        v.frame(vec![]);
        v
    }

    fn frame(&mut self, events: Vec<egui::Event>) {
        self.time += 0.1;
        let mut raw = egui::RawInput { events, time: Some(self.time), ..Default::default() };
        raw.screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size));
        let (g, s, acts) = (self.g, &self.s, &mut self.acts);
        let mut out = self.ctx.run_ui(raw, |ui| acts.extend(draw(ui, &g, s)));
        out.textures_delta.clear();
        if let Some(t) = out.platform_output.accesskit_update {
            self.nodes = t.nodes.into_iter().map(|(_, n)| n).collect();
        }
    }

    fn text(&self) -> String {
        self.nodes.iter().map(|n| format!("{} {}\n", n.label().unwrap_or(""), n.value().unwrap_or(""))).collect()
    }

    fn button(&self, label: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.label() == Some(label) && n.role() == Role::Button)
    }

    fn click(&mut self, label: &str) -> Option<Act> {
        let b = self.button(label).unwrap_or_else(|| panic!("no button {label:?}:\n{}", self.text())).bounds().unwrap();
        let p = egui::Pos2::new(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
        let press = |pressed| egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        self.acts.clear();
        self.frame(vec![egui::Event::PointerMoved(p)]);
        self.frame(vec![press(true)]);
        self.frame(vec![press(false)]);
        self.acts.first().copied()
    }
}

fn folder(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("brian-guide-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn a_marker_missing_is_unseen_and_one_that_cannot_be_read_is_seen() {
    let d = folder("marker");
    assert!(!seen(&d));
    mark_seen(&d);
    assert!(seen(&d));
    std::fs::remove_file(d.join(MARKER)).unwrap();
    // something in its place that no one can read as text
    std::fs::create_dir(d.join(MARKER)).unwrap();
    assert!(seen(&d));
    std::fs::remove_dir(d.join(MARKER)).unwrap();
    std::fs::write(d.join(MARKER), [0xff, 0xfe, 0x00]).unwrap();
    assert!(seen(&d));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn the_talk_and_stop_keys_shown_are_the_users() {
    let s = Settings { push_to_talk: "ctrl+numpad5".into(), stop_key: "F12".into(), ..Default::default() };
    let v = Screen::new(0, false, ALL, s);
    let t = v.text();
    assert!(t.contains("Hold Ctrl+Numpad 5, speak"), "{t}");
    assert!(t.contains("tap Ctrl+Numpad 5 twice"), "{t}");
    assert!(t.contains("Press F12 to stop"), "{t}");
    assert!(!t.contains("F9"), "{t}");
}

#[test]
fn page_one_says_what_the_settings_do() {
    let asks = Screen::new(0, false, ALL, Settings::default()).text();
    assert!(asks.contains("asks before risky things") && asks.contains("Speech is turned into text here"), "{asks}");
    assert!(!asks.contains("Hands-free needs"), "{asks}");
    let s = Settings { permission_mode: "bypass".into(), stt: "gemini".into(), ..Default::default() };
    let t = Screen::new(0, false, ALL, s).text();
    assert!(t.contains("does not ask before risky things") && t.contains("your voice go to Google") && t.contains("Hands-free needs"), "{t}");
    let s = Settings { vision_engine: "local".into(), ..Default::default() };
    assert!(privacy(&ALL, &s).starts_with("Nothing is sent to Google"));
    assert!(privacy(&Machine::default(), &Settings::default()).contains("your voice go to Google"));
}

#[test]
fn skip_next_back_and_the_last_button() {
    let mut v = Screen::new(0, false, ALL, Settings::default());
    assert!(v.text().contains("1 of 2"));
    assert!(v.button("Start using Brian").is_none() && v.button("Back").is_none());
    assert_eq!(v.click("Skip"), Some(Act::Close));
    assert_eq!(v.click("Next"), Some(Act::Next));
    let mut v = Screen::new(1, false, ALL, Settings::default());
    assert!(v.text().contains("2 of 2") && v.button("Skip").is_none());
    assert_eq!(v.click("Back"), Some(Act::Back));
    assert_eq!(v.click("Start using Brian"), Some(Act::Close));
}

#[test]
fn opened_again_it_only_closes() {
    let mut v = Screen::new(0, true, ALL, Settings::default());
    assert!(v.button("Skip").is_none());
    assert_eq!(v.click("Close"), Some(Act::Close));
    let mut v = Screen::new(1, true, ALL, Settings::default());
    assert!(v.button("Start using Brian").is_none());
    assert_eq!(v.click("Done"), Some(Act::Close));
}

#[test]
fn the_buttons_stay_on_the_smallest_window() {
    for page in [0, 1] {
        let mut v = Screen::new(page, false, ALL, Settings::default());
        v.size = Vec2::new(290.0, 460.0);
        v.frame(vec![]);
        v.frame(vec![]);
        for label in ["Next", "Skip", "Back", "Start using Brian"] {
            if let Some(b) = v.button(label).and_then(|n| n.bounds()) {
                assert!(b.x0 >= 0.0 && b.y0 >= 0.0 && b.x1 <= 290.0 && b.y1 <= 460.0, "{label} {b:?}");
            }
        }
        assert!(v.button(if page == 0 { "Next" } else { "Start using Brian" }).is_some());
    }
}

fn state(m: &Machine, s: &Settings, name: &str) -> State {
    rows(m, s).into_iter().find(|r| r.name.starts_with(name)).unwrap_or_else(|| panic!("{name}")).state
}

#[test]
fn row_states_follow_the_card_the_speech_and_the_search_tool() {
    let s = Settings::default();
    assert_eq!(state(&ALL, &s, "Speech on"), State::On);
    assert_eq!(state(&ALL, &s, "Keep speech"), State::On);
    assert_eq!(state(&ALL, &s, "Faster file"), State::On);
    let no_card = Machine { nvidia: false, speech_on_card: false, ..ALL };
    assert_eq!(state(&no_card, &s, "Speech on"), State::NeedsCard);
    let no_speech = Machine { speech: false, speech_on_card: false, ..ALL };
    assert_eq!(state(&no_speech, &s, "Speech on"), State::Recommended);
    assert_eq!(state(&no_speech, &s, "Keep speech"), State::NotSetUp);
    let processor_build = Machine { speech_on_card: false, ..ALL };
    assert_eq!(state(&processor_build, &s, "Speech on"), State::Recommended);
    assert_eq!(state(&Machine { search: false, ..ALL }, &s, "Faster file"), State::NotSetUp);
    let off = Settings { instant_commands: false, local_verify: false, free_idle_memory: true, hybrid: false, ..Default::default() };
    for name in ["Run simple", "Verify", "Keep speech"] {
        assert_eq!(state(&ALL, &off, name), State::Recommended, "{name}");
    }
    assert_eq!(state(&ALL, &off, "Hybrid"), State::Off);
    assert_eq!(state(&ALL, &Settings { hybrid: true, ..Default::default() }, "Hybrid"), State::On);
}

#[test]
fn recommended_rows_come_first_and_there_are_at_most_six() {
    let s = Settings { local_verify: false, ..Default::default() };
    let r = rows(&Machine::default(), &s);
    assert_eq!(r.len(), 6);
    assert_eq!(r[0].name, "Verify results on this computer");
    assert_eq!(r.last().unwrap().state, State::NeedsCard);
}

#[test]
fn each_rows_button_leads_to_its_place() {
    let s = Settings::default();
    let m = Machine { nvidia: true, ..Default::default() };
    let mut v = Screen::new(1, false, m, s.clone());
    for (label, want) in [
        ("Open setup: Speech on your NVIDIA card", (Page::Setup, Some(Step::Speech), None)),
        ("Open settings: Run simple commands instantly", (Page::Settings, None, Some(Section::General))),
        ("Open setup: Keep speech loaded", (Page::Setup, Some(Step::Speech), None)),
        ("Open settings: Verify results on this computer", (Page::Settings, None, Some(Section::General))),
        ("Open setup: Faster file search", (Page::Setup, Some(Step::Extras), None)),
        ("Open settings: Hybrid mode", (Page::Settings, None, Some(Section::General))),
    ] {
        let a = v.click(label).unwrap_or_else(|| panic!("{label} did nothing"));
        assert!(destination(a) == Some(want), "{label}: {a:?}");
    }
    // speech is here: keeping it loaded is a voice setting
    assert!(rows(&ALL, &s).iter().any(|r| r.name == "Keep speech loaded" && r.act == Act::Voice));
    // speech is here but the voice goes to Google: that is a general setting
    let google = Settings { stt: "gemini".into(), ..Default::default() };
    assert!(rows(&ALL, &google).iter().filter(|r| r.name.contains("speech") || r.name.starts_with("Speech")).all(|r| r.act == Act::General));
}

#[test]
fn a_job_a_card_or_a_question_is_never_covered() {
    assert!(!steps_aside(false, false, false, false, false, false));
    for i in 0..6 {
        let on = |k| k == i;
        assert!(steps_aside(on(0), on(1), on(2), on(3), on(4), on(5)), "{i}");
    }
}
