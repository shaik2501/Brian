//! egui front end for Brian: owns the state (agent, voice, talk key, speech box) and feeds `view.rs`.

use crate::brain;
use crate::agent::{AgentEvent, AgentHandle, Command, Control};
use crate::audio::{self, Recorder};
use crate::bubble::{Bubble, BubbleEvent, BubbleState};
use crate::hotkey::{HotkeyEvent, Hotkeys};
use crate::overlay::Overlay;
use crate::speech::{BoxKind, Content, Life, PermContent, SpeechBox, SpeechEvent};
use crate::perms::PermMode;
use crate::settings::Settings;
use crate::reply::{self, LineKind};
use crate::view::{self, pal::*, ConfirmInfo, Face, MainView, RowKind, SAct, Section, SettingsCtx, UiAct, ViewRow };
use crate::activity;
use crate::home::HomeData;
use crate::style;
use egui::{Pos2, Rect, RichText, Vec2};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

const MARGIN: f32 = 16.0;

#[path = "ui_voice.rs"]
mod voicing;
#[path = "ui_listen.rs"]
mod listening;
#[path = "ui_window.rs"]
mod windowing;
#[path = "ui_setup.rs"]
mod setup_screen;
#[path = "ui_myvoice.rs"]
mod my_voice;
#[path = "guide.rs"]
pub(crate) mod guide;
#[cfg(test)]
#[path = "ui_settings_tests.rs"]
mod settings_tests;

pub fn run(settings: Settings, instance: crate::single::Instance) -> anyhow::Result<()> {
    let icon = {
        let img = view::face_image(Face::Idle, 128);
        let mut rgba = Vec::with_capacity(128 * 128 * 4);
        for p in img.pixels() {
            let a = p.a() as f32 / 255.0;
            let un = |c: u8| if a > 0.0 { ((c as f32 / a).min(255.0)) as u8 } else { 0 };
            rgba.extend_from_slice(&[un(p.r()), un(p.g()), un(p.b()), p.a()]);
        }
        egui::IconData { rgba, width: 128, height: 128 }
    };
    let mut viewport = egui::ViewportBuilder::default().with_title("Brian").with_inner_size([900.0, 760.0]).with_min_inner_size([380.0, 480.0]).with_icon(icon);
    // never "active" to winit: it would activate the window again on every later change (a reveal).
    // A normal launch asks for the focus once instead (see `launch_focus`).
    viewport = viewport.with_active(false);
    if let Some((x, y)) = test_window_at() {
        viewport = viewport.with_position([x, y]);
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    // DX12 on the integrated GPU only, so the drivers of every other backend and GPU stay out of the process.
    // If that can't start, once more with the default setup, so Brian always opens.
    let parts = std::rc::Rc::new(std::cell::RefCell::new(Some((settings, instance))));
    let start = |options: eframe::NativeOptions| {
        let parts = parts.clone();
        eframe::run_native(
        "Brian",
        options,
        Box::new(move |cc| {
            let (settings, instance) = parts.borrow_mut().take().ok_or("the window was already set up")?;
            view::pal::choose(&crate::settings::Settings::load().appearance);
            view::apply_theme(&cc.egui_ctx);
            remember_window(cc);
            exclude_from_capture(cc);
            if let Some(rs) = &cc.wgpu_render_state {
                // A GPU error (for example a surface size problem) is logged, not fatal.
                rs.device.on_uncaptured_error(std::sync::Arc::new(|e| crate::runlog::line(&format!("GPU error (ignored): {e}"))));
            }
            let ctx2 = cc.egui_ctx.clone();
            instance.listen(move || {
                SHOW_REQUEST.store(true, std::sync::atomic::Ordering::SeqCst);
                ctx2.request_repaint();
            });
            let ctx3 = cc.egui_ctx.clone();
            let test = std::env::var("BRIAN_TEST_INSTANCE").ok().and_then(|s| crate::single::test_suffix(&s)).is_some();
            if test_window_at().is_none() {
                crate::tray::start(test, Box::new(move || ctx3.request_repaint()));
            }
            Ok(Box::new(BrianApp::new(cc, settings)))
        }),
        )
    };
    let mut r = start(dx12_only(options.clone()));
    // only when the window never got as far as the app: a later error must not open Brian twice
    if let Err(e) = &r {
        if parts.borrow().is_some() {
            crate::runlog::line(&format!("DX12 did not start ({}); using the default graphics setup", crate::runlog::sanitize(&e.to_string())));
            r = start(options);
        }
    }
    // every way out of the GUI takes the tray icon away
    crate::tray::remove_now();
    r.map_err(|e| anyhow::anyhow!("gui: {e}"))
}

/// Test instances only: `BRIAN_TEST_WINDOW_AT=x,y` opens the window there without taking the focus or a tray icon.
fn test_window_at() -> Option<(f32, f32)> {
    std::env::var("BRIAN_TEST_INSTANCE").ok().and_then(|s| crate::single::test_suffix(&s))?;
    let v = std::env::var("BRIAN_TEST_WINDOW_AT").ok()?;
    let (x, y) = v.split_once(',')?;
    Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
}

/// Why the main window is shown or changed.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Why {
    Launch,
    Tray,
    Bubble,
    SecondLaunch,
    Card,
    Question,
    JobStart,
    JobEnd,
}

/// Whether the main window may take the keyboard focus: only when the user asked to see it.
fn may_activate(why: Why) -> bool {
    matches!(why, Why::Launch | Why::Tray | Why::Bubble | Why::SecondLaunch)
}

/// The main window (0 before it exists).
static MAIN_WINDOW: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

fn remember_window(cc: &eframe::CreationContext<'_>) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    if let Ok(h) = cc.window_handle() {
        if let RawWindowHandle::Win32(w) = h.as_raw() {
            MAIN_WINDOW.store(w.hwnd.get(), std::sync::atomic::Ordering::SeqCst);
        }
    }
}

fn main_window() -> Option<windows::Win32::Foundation::HWND> {
    let h = MAIN_WINDOW.load(std::sync::atomic::Ordering::SeqCst);
    (h != 0).then(|| windows::Win32::Foundation::HWND(h as *mut _))
}

fn window_visible() -> bool {
    main_window().is_some_and(windowing::visible)
}

/// The same options with only a DX12 instance, on the discrete GPU when there is one.
fn dx12_only(mut options: eframe::NativeOptions) -> eframe::NativeOptions {
    use eframe::{egui_wgpu::WgpuSetup, wgpu};
    // test instances only: pretend DX12 has no adapter, to exercise the fallback
    let test = std::env::var("BRIAN_TEST_INSTANCE").ok().and_then(|s| crate::single::test_suffix(&s)).is_some();
    let refuse = test && std::env::var_os("BRIAN_TEST_NO_DX12").is_some();
    if let WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup {
        setup.instance_descriptor.backends = wgpu::Backends::DX12;
        setup.power_preference = wgpu::PowerPreference::HighPerformance;
        setup.native_adapter_selector = Some(Arc::new(move |adapters, surface| {
            let pick = adapters
                .iter()
                .filter(|a| !refuse && surface.map_or(true, |s| a.is_surface_supported(s)))
                // never the software renderer: the default setup does better than that
                .filter(|a| a.get_info().device_type != wgpu::DeviceType::Cpu)
                .min_by_key(|a| a.get_info().device_type != wgpu::DeviceType::DiscreteGpu)
                .cloned()
                .ok_or_else(|| "no DX12 graphics adapter".to_string())?;
            let info = pick.get_info();
            crate::runlog::line(&format!("graphics: {:?} on {}", info.backend, info.name));
            Ok(pick)
        }));
    }
    options
}

/// Set by `--ui-tour <folder>` before the window opens.
pub static TOUR_DIR: std::sync::OnceLock<String> = std::sync::OnceLock::new();

static TOUR_SHOT: std::sync::Mutex<Option<std::sync::Arc<egui::ColorImage>>> = std::sync::Mutex::new(None);

/// One stop of the tour: (image name, page, settings section, first-run screen).
pub fn tour_stops() -> Vec<(String, crate::pages::Page, view::Section, bool)> {
    use crate::pages::Page;
    let mut v = vec![("first-run".to_string(), Page::Home, view::Section::General, true), ("home".to_string(), Page::Home, view::Section::General, false)];
    for p in [Page::Activity, #[cfg(feature = "remote")] Page::Remote] {
        v.push((p.label().to_lowercase().replace(' ', "-"), p, view::Section::General, false));
    }
    for s in view::Section::ALL {
        v.push((format!("settings-{}", s.label().to_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join("-")), Page::Settings, s, false));
    }
    for n in setup_screen::SAMPLES {
        v.push((format!("setup-{n}"), Page::Setup, view::Section::General, true));
    }
    v
}

/// Every state of the setup screen as pictures, drawn without a window (`--setup-pictures <folder>`).
pub fn setup_pictures(dir: &str) -> anyhow::Result<()> {
    setup_screen::pictures(dir)
}

/// Walks the real window through every stop, in the light and then the dark theme, saving what the app's own
/// renderer drew (the window itself is never captured from the screen). Nothing is sent anywhere.
pub struct Tour {
    dir: String,
    stops: Vec<(String, crate::pages::Page, view::Section, bool)>,
    pass: usize,
    i: usize,
    wait: u32,
    asked: bool,
    started: bool,
}

impl Tour {
    fn new(dir: String) -> Tour {
        let _ = std::fs::create_dir_all(&dir);
        Tour { dir, stops: tour_stops(), pass: 0, i: 0, wait: 0, asked: false, started: false }
    }
    fn onboarding(&self) -> bool {
        self.stops.get(self.i).is_some_and(|s| s.3)
    }
    fn stop_name(&self) -> &str {
        self.stops.get(self.i).map_or("", |s| s.0.strip_prefix("setup-").unwrap_or("key-empty"))
    }
    fn theme(&self) -> &'static str {
        if self.pass == 0 { "light" } else { "dark" }
    }
}

impl BrianApp {
    fn tour_tick(&mut self, ctx: &egui::Context) {
        let Some(mut t) = self.tour.take() else { return };
        ctx.request_repaint();
        self.window_hidden = false;
        if t.i >= t.stops.len() {
            t.pass += 1;
            t.i = 0;
            t.started = false;
            if t.pass >= 2 {
                crate::runlog::line("ui tour finished");
                println!("[tour] done: images in {}", t.dir);
                crate::tray::remove_now();
                std::process::exit(0);
            }
        }
        if !t.started {
            let (_, page, section, _) = t.stops[t.i].clone();
            self.settings.write().unwrap().appearance = t.theme().into();
            self.section = section;
            self.page = crate::pages::Page::Home;
            self.go_page(page);
            self.section = section;
            t.started = true;
            t.wait = 8;
            t.asked = false;
        } else if t.wait > 0 {
            t.wait -= 1;
        } else if !t.asked {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(|img| {
                *TOUR_SHOT.lock().unwrap_or_else(|e| e.into_inner()) = Some(img);
            })));
            t.asked = true;
        } else {
            let shot = TOUR_SHOT.lock().unwrap_or_else(|e| e.into_inner()).take();
            if let Some(img) = shot {
                let (w, h) = (img.size()[0] as u32, img.size()[1] as u32);
                let bytes: Vec<u8> = img.pixels().iter().flat_map(|p| p.to_array()).collect();
                if let Some(buf) = image::RgbaImage::from_raw(w, h, bytes) {
                    let name = format!("{}/{}-{:02}-{}.png", t.dir, t.theme(), t.i + 1, t.stops[t.i].0);
                    let _ = buf.save(&name);
                    println!("[tour] saved {name}");
                }
                t.i += 1;
                t.started = false;
            }
        }
        self.tour = Some(t);
    }
}

fn capture_allowed() -> bool {
    // Developer switch: BRIAN_ALLOW_CAPTURE=1 keeps the window visible to screenshots/recordings.
    std::env::var("BRIAN_ALLOW_CAPTURE").is_ok_and(|v| v == "1")
}

fn exclude_from_capture(cc: &eframe::CreationContext<'_>) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE};
    if capture_allowed() {
        return;
    }
    if let Ok(h) = cc.window_handle() {
        if let RawWindowHandle::Win32(w) = h.as_raw() {
            let hwnd = HWND(w.hwnd.get() as *mut _);
            if crate::snapshot::test_self_only() {
                crate::snapshot::TEST_WINDOW.store(hwnd.0 as isize, std::sync::atomic::Ordering::SeqCst);
                return;
            }
            unsafe {
                let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
            }
        }
    }
}

// ---- log ----
#[derive(Clone, PartialEq)]
enum Kind {
    Heard,
    Action(bool),
    Latency,
    Info,
    Done,
    Error,
    Ignored,
}
struct Row {
    kind: Kind,
    text: String,
    detail: String,
    born: f64,
}

/// Ordinary text in the speech box (or in the main window when the bubble is off).
struct BoxItem {
    content: Content,
    life: Option<Life>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Pick {
    Idle,
    Capturing(Instant),
    Warn(global_hotkey::hotkey::HotKey),
}

type ModelsResult = Arc<Mutex<Option<Result<Vec<String>, String>>>>;

struct BrianApp {
    settings: Arc<RwLock<Settings>>,
    edit: Settings,
    agent: AgentHandle,
    overlay: Overlay,
    bubble: Bubble,
    bubble_on: bool,
    show_cursor: bool,
    hotkeys: Option<Hotkeys>,
    hotkey_err: Option<String>,
    recorder: Option<Recorder>,
    key_talk: bool,
    // the recording that is running is a spoken answer to a waiting permission question
    answer_mode: bool,
    /// the talk key was pressed during a task with no question waiting: the recording is a correction
    correction_mode: bool,
    /// the permission card that was on screen when the talk key went down
    talk_card: Option<u64>,
    /// words waiting to be run as the next command, once no job is running
    next_command: Option<String>,
    card_hint: bool,
    test_wav: Option<Vec<u8>>,
    corr_tx: std::sync::mpsc::Sender<Result<String, String>>,
    corr_rx: std::sync::mpsc::Receiver<Result<String, String>>,
    /// what the user is typing as the answer to an open question
    answer_text: String,
    /// the open question already shown and spoken
    asked: Option<String>,
    last_stop: Option<Instant>,
    answer_tx: std::sync::mpsc::Sender<Result<String, String>>,
    answer_rx: std::sync::mpsc::Receiver<Result<String, String>>,
    // speech box
    speech: SpeechBox,
    item: Option<BoxItem>,
    perm_note: Option<String>,
    last_box_tick: Instant,
    // talk key picker
    pick: Pick,
    pick_msg: Option<(bool, String)>,
    pick_keys: Vec<bool>,
    ctx: egui::Context,
    reveal: bool,
    /// a normal launch still has to ask for the focus
    launch_focus: bool,
    /// the window stands in for the bubble while a question waits
    stand: windowing::Stand,
    /// Brian has started working: the window it works in is known
    acting: bool,
    /// the working window the main window was last put behind
    behind_done: isize,
    /// the user asked for the window during this job: it stays where they put it
    opened_in_job: bool,
    /// the window that had the focus before a maximised window had to be shown
    give_back: Option<(isize, Instant)>,
    input: String,
    status: String,
    log: Vec<Row>,
    confirm: Option<(u64, String, Option<String>)>,
    bypass_confirm: bool,
    busy: bool,
    /// the "graphics card is off" line has been shown since Brian started
    slow_said: bool,
    details: bool,
    // voice
    acked: bool,
    stopped: bool,
    denied: bool,
    rng: u64,
    // visuals
    reduce_motion: bool,
    level: f32,
    faces: HashMap<u8, egui::TextureHandle>,
    flash: Option<(Face, Instant)>,
    /// listening without the talk key (off at every start)
    listening: Option<listening::Listening>,
    /// spoken replies (only while "Speak replies out loud" is on, or a sample plays)
    voice: Option<crate::tts::Tts>,
    stop_key_on: bool,
    listen_muted: Arc<std::sync::atomic::AtomicBool>,
    tap: crate::listen::TalkTap,
    card_since: Option<(u64, Instant)>,
    // settings page
    page: crate::pages::Page,
    theme_applied: String,
    hist: Vec<crate::history::Entry>,
    /// the kind of risk behind the open card ("" = unknown, which counts as irreversible)
    confirm_kind: String,
    /// true while a command is being recorded (the idle watcher reads it)
    mic_open: Arc<std::sync::atomic::AtomicBool>,
    /// `--ui-tour <folder>`: visit every page and save an image of each
    tour: Option<Tour>,
    hist_at: Option<Instant>,
    hist_ui: activity::State,
    /// what Home's grid shows, looked up every few seconds while it is up
    home: HomeData,
    home_at: Option<Instant>,
    /// the live view is up: a job runs, or its result was not closed yet
    live: bool,
    job_from: usize,
    /// the small card at the top right, with the file it can show
    notice: Option<(bool, String, Option<std::path::PathBuf>, Instant)>,
    /// a save of the activity list that is running
    export_rx: Option<std::sync::mpsc::Receiver<Result<std::path::PathBuf, String>>>,
    alert_at: Option<Instant>,
    setup: setup_screen::SetupUi,
    /// Settings > Voice, "Your voice"
    my_voice: my_voice::MyVoice,
    /// when Windows' lock was last looked at while teaching
    teach_looked: Instant,
    /// the short guide, while it is open (see guide.rs)
    guide: Option<guide::Guide>,
    vad: Option<crate::vad::EndDetector>,
    vad_cursor: usize,
    hands_free: bool,
    section: Section,
    mem_ui: view::MemUi,
    rules_ui: view::RulesUi,
    /// a fact Brian just saved ("Saved: ..."), shown with an Undo until dismissed
    saved: Option<(u64, String)>,
    gear_rect: Rect,
    show_key: bool,
    models: Vec<String>,
    mics: Vec<String>,
    models_res: ModelsResult,
    testing: bool,
    test_msg: Option<(bool, String)>,
    window_hidden: bool,
    quitting: bool,
}

impl BrianApp {
    fn new(cc: &eframe::CreationContext<'_>, settings: Settings) -> Self {
        let ctx = cc.egui_ctx.clone();
        let (talk, stop) = (settings.push_to_talk.clone(), settings.stop_key.clone());
        let edit = settings.clone();
        let (bon, bpos) = (settings.bubble, settings.bubble_pos);
        let shared = Arc::new(RwLock::new(settings));
        let agent = AgentHandle::spawn(shared.clone(), Box::new(move || ctx.request_repaint()));
        let (hotkeys, hotkey_err) = match Hotkeys::new(&talk, &stop) {
            Ok(h) => (Some(h), None),
            Err(e) => (None, Some(format!("Hotkeys unavailable: {e}"))),
        };
        let (answer_tx, answer_rx) = std::sync::mpsc::channel();
        let (corr_tx, corr_rx) = std::sync::mpsc::channel();
        let recording = Arc::new(std::sync::atomic::AtomicBool::new(false));
        if TOUR_DIR.get().is_none() {
            crate::stt::watch_idle(shared.clone(), recording.clone());
        }
        let mut app = Self {
            settings: shared,
            edit,
            agent,
            bubble: {
                let c2 = cc.egui_ctx.clone();
                let b = Bubble::start(bpos, Box::new(move || c2.request_repaint()));
                b.set_open(bon);
                b
            },
            bubble_on: bon,
            overlay: Overlay::start(),
            show_cursor: true,
            hotkeys,
            hotkey_err,
            recorder: None,
            key_talk: false,
            answer_mode: false,
            correction_mode: false,
            talk_card: None,
            next_command: None,
            card_hint: false,
            test_wav: None,
            corr_tx,
            corr_rx,
            answer_text: String::new(),
            asked: None,
            last_stop: None,
            answer_tx,
            answer_rx,
            speech: {
                let c2 = cc.egui_ctx.clone();
                SpeechBox::start(Box::new(move || c2.request_repaint()))
            },
            item: None,
            perm_note: None,
            last_box_tick: Instant::now(),
            pick: Pick::Idle,
            pick_msg: None,
            pick_keys: vec![false; 256],
            ctx: cc.egui_ctx.clone(),
            reveal: false,
            launch_focus: may_activate(Why::Launch) && test_window_at().is_none(),
            stand: Default::default(),
            acting: false,
            behind_done: 0,
            opened_in_job: false,
            give_back: None,
            input: String::new(),
            status: "Idle".into(),
            log: Vec::new(),
            confirm: None,
            bypass_confirm: false,
            busy: false,
            details: false,
            acked: false,
            stopped: false,
            denied: false,
            rng: 0x9E3779B97F4A7C15 ^ std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1),
            reduce_motion: style::windows_animations_off(),
            level: 0.0,
            faces: HashMap::new(),
            flash: None,
            page: crate::pages::Page::Home,
            theme_applied: String::new(),
            hist: Vec::new(),
            confirm_kind: String::new(),
            tour: TOUR_DIR.get().map(|d| Tour::new(d.clone())),
            hist_at: None,
            hist_ui: activity::State::default(),
            home: HomeData::default(),
            home_at: None,
            live: false,
            job_from: 0,
            notice: None,
            export_rx: None,
            alert_at: None,
            setup: Default::default(),
            my_voice: Default::default(),
            teach_looked: Instant::now(),
            guide: None,
            vad: None,
            vad_cursor: 0,
            hands_free: false,
            section: Section::General,
            mem_ui: view::MemUi::default(),
            rules_ui: view::RulesUi::default(),
            saved: None,
            gear_rect: Rect::NOTHING,
            show_key: false,
            models: Vec::new(),
            mics: audio::input_devices(),
            models_res: Arc::new(Mutex::new(None)),
            testing: false,
            test_msg: None,
            window_hidden: false,
            quitting: false,
            mic_open: recording,
            slow_said: false,
            listening: None,
            voice: None,
            stop_key_on: false,
            listen_muted: Default::default(),
            tap: Default::default(),
            card_since: None,
        };
        app
    }

    fn rand(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng >> 40) as f32 / (1u64 << 24) as f32
    }

    fn t(&self, secs: f32) -> f32 {
        if self.reduce_motion { 0.0 } else { secs }
    }

    fn push_log(&mut self, kind: Kind, text: String, now: f64, delay: f64) {
        self.log.push(Row { kind, text, detail: String::new(), born: now + delay });
        if self.log.len() > 500 {
            self.log.remove(0);
            self.job_from = self.job_from.saturating_sub(1);
        }
    }

    fn log_now(&mut self, kind: Kind, text: String) {
        self.log.push(Row { kind, text, detail: String::new(), born: 0.0 });
    }

    // ---- voice ----

    /// Show a short reply in the speech box.
    fn say(&mut self, kind: LineKind, text: &str) {
        let shown = self.confirm.is_none();
        self.show_text(if kind == LineKind::Error { BoxKind::Error } else { BoxKind::Say }, text);
        if shown && crate::speak::kind_is_spoken(kind) {
            self.speak(crate::speak::speakable(text, 2));
        }
    }

    /// Put ordinary text in the box. A waiting permission card has priority and is never replaced.
    fn show_text(&mut self, kind: BoxKind, text: &str) {
        if self.confirm.is_some() || text.trim().is_empty() {
            return;
        }
        if kind == BoxKind::Progress {
            // one short line that updates in place; it never replaces something Brian said or you heard
            let ok = match self.item.as_ref().map(|i| &i.content) {
                None => true,
                Some(Content::Text { kind: k, .. }) => matches!(k, BoxKind::Progress | BoxKind::Heard | BoxKind::Listening),
                Some(_) => false,
            };
            if !ok {
                return;
            }
        }
        let life = match kind {
            BoxKind::Listening | BoxKind::Progress => None,
            _ => Some(Life::new(text.chars().count(), false)),
        };
        self.item = Some(BoxItem { content: Content::Text { kind, text: text.to_string() }, life });
    }

    /// A screenshot saved by the job that just ended: its card takes the text's place.
    fn show_saved_card(&mut self) {
        if let Some(s) = crate::snapshot::take_card().filter(|_| self.confirm.is_none()) {
            let life = Some(Life::new(200, false));
            self.item = Some(BoxItem { content: Content::Saved(s), life });
        }
    }

    // ---- talking ----

    /// The talk key went down (or the bubble was double-clicked). Idle: record a command. A permission
    /// question waiting: record an answer. Busy with nothing to answer: ignored, as before.
    fn begin_talk(&mut self) {
        self.stop_voice(); // never record Brian's own voice
        if self.teaching() || self.recorder.is_some() || matches!(self.pick, Pick::Capturing(_)) || self.gated() {
            return;
        }
        self.answer_mode = self.confirm.is_some();
        self.talk_card = self.confirm.as_ref().map(|c| c.0);
        // busy with no question waiting: what the user says now is a correction to the running task
        self.correction_mode = self.busy && self.confirm.is_none();
        // at once: listening must not hear what the key is recording
        self.listen_muted.store(true, std::sync::atomic::Ordering::SeqCst);
        self.start_recording();
    }

    fn end_talk(&mut self) {
        self.stop_recording();
    }

    /// Test instances only: `say.wav` next to the program goes through the same path as a real recording.
    fn test_speech_tick(&mut self, ctx: &egui::Context) {
        if !std::env::var("BRIAN_TEST_INSTANCE").ok().and_then(|s| crate::single::test_suffix(&s)).is_some() {
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(100));
        // `type.txt` is a typed command, so a test never has to touch the window (which would give it the focus)
        let typed = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join("type.txt"))).filter(|p| p.is_file() && !self.busy && self.recorder.is_none());
        if let Some(t) = typed.and_then(|p| std::fs::read_to_string(&p).ok().filter(|_| std::fs::remove_file(&p).is_ok())) {
            self.input = t.trim_start_matches('\u{feff}').trim().to_string();
            self.submit_text();
        }
        // `listen.txt` presses "Start listening" / "End listening" without touching the window
        if std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join("listen.txt"))).is_some_and(|p| std::fs::remove_file(p).is_ok()) {
            self.listening_switch();
        }
        let Some(path) = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join("say.wav"))) else { return };
        if self.teaching() || self.recorder.is_some() || !path.is_file() {
            return;
        }
        let Ok(wav) = std::fs::read(&path) else { return };
        if std::fs::remove_file(&path).is_err() {
            return;
        }
        self.test_wav = Some(wav);
        self.begin_talk();
        self.end_talk();
    }

    fn start_recording(&mut self) {
        // a test's wav file stands in for the microphone
        if self.recorder.is_some() || self.test_wav.is_some() {
            return;
        }
        let dev = self.settings.read().unwrap().mic_device.clone();
        // a Whisper server stopped to free memory starts loading now, while the user speaks
        crate::stt::wake(&self.settings.read().unwrap().clone());
        match Recorder::start(&dev) {
            Ok(r) => {
                self.mic_open.store(true, std::sync::atomic::Ordering::SeqCst);
                self.recorder = Some(r);
                self.vad_cursor = 0;
                self.vad = if vad_applies(self.hands_free, self.settings.read().unwrap().vad_end_ms) { crate::vad::EndDetector::new().ok() } else { None };
                self.status = "Listening".into();
                self.show_text(BoxKind::Listening, "Listening\u{2026}");
            }
            Err(e) => {
                self.answer_mode = false;
                self.correction_mode = false;
                self.log_now(Kind::Error, format!("Failed: microphone: {e}"));
                self.say(LineKind::Error, "I couldn't open the microphone.");
            }
        }
    }

    /// The speaker has been quiet long enough after speaking: end the recording as if the key went up.
    fn vad_tick(&mut self) {
        let ms = self.settings.read().unwrap().vad_end_ms;
        let (Some(r), Some(d)) = (self.recorder.as_ref(), self.vad.as_mut()) else { return };
        if !vad_applies(self.hands_free, ms) {
            return;
        }
        let new = r.new_audio_16k(&mut self.vad_cursor);
        d.push(&new);
        if d.ended(ms) {
            crate::runlog::line("recording ended by the speech-end detector");
            self.stop_recording();
        }
    }

    fn stop_recording(&mut self) {
        self.vad = None;
        self.hands_free = false;
        let test = self.test_wav.take();
        let recorder = self.recorder.take();
        if test.is_none() && recorder.is_none() {
            return;
        }
        self.mic_open.store(false, std::sync::atomic::Ordering::SeqCst);
        self.said_to_brian();
        if matches!(self.item.as_ref().map(|i| &i.content), Some(Content::Text { kind: BoxKind::Listening, .. })) {
            self.item = None;
        }
        let answering = std::mem::take(&mut self.answer_mode);
        let correcting = std::mem::take(&mut self.correction_mode);
        let stopped = match (test, recorder) {
            (Some(w), _) => Ok(w),
            (None, Some(r)) => r.stop(),
            (None, None) => return,
        };
        match &stopped {
            Ok(w) => crate::runlog::line(&format!("recording {} bytes", w.len())),
            Err(e) => crate::runlog::line(&format!("recording failed: {}", crate::runlog::sanitize(&e.to_string()))),
        }
        match stopped {
            Ok(wav) if answering => self.spawn_answer(wav),
            // the job may have ended while the user spoke: the transcript is still used (see corrections_tick)
            Ok(wav) if correcting && (self.busy || self.settings.read().unwrap().stt == "whisper") => self.spawn_correction(wav),
            Ok(wav) => {
                self.status = "Sending".into();
                self.new_task();
                self.agent.run(Command::Voice { wav });
            }
            Err(e) => {
                self.status = if self.busy { self.status.clone() } else { "Idle".into() };
                self.log_now(Kind::Error, format!("Failed: {e}"));
                if answering {
                    self.perm_note = Some(retry_line(&self.talk_key()));
                } else if e.to_string().starts_with("The microphone stopped") {
                    self.show_text(BoxKind::Error, "The microphone stopped. Please try again.");
                } else {
                    self.show_text(BoxKind::Error, "I didn't catch that. Hold the key while you speak.");
                }
            }
        }
    }

    /// Transcribe a spoken answer on a helper thread; the result comes back through `answer_rx`.
    fn spawn_answer(&mut self, wav: Vec<u8>) {
        let s = self.settings.read().unwrap().clone();
        if s.stt != "whisper" {
            self.perm_note = Some("Answering by voice needs local speech recognition. Use Allow or Deny.".into());
            return;
        }
        let tx = self.answer_tx.clone();
        let ctx = self.ctx.clone();
        std::thread::Builder::new()
            .name("brian-answer-stt".into())
            .spawn(move || {
                let r = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|e| e.to_string())
                    .and_then(|rt| rt.block_on(crate::stt::transcribe_timed(&wav, &s)).map(|(t, _)| t).map_err(|e| e.to_string()));
                if let Ok(t) = &r {
                    crate::runlog::transcript(t, s.log_transcripts);
                }
                let _ = tx.send(r);
                ctx.request_repaint();
            })
            .ok();
    }

    /// Transcribe a correction on a helper thread. It has its own channel and can only become a correction:
    /// it can never answer a permission question.
    fn spawn_correction(&mut self, wav: Vec<u8>) {
        let s = self.settings.read().unwrap().clone();
        if s.stt != "whisper" {
            self.show_text(BoxKind::Say, "Correcting by voice needs local speech recognition.");
            return;
        }
        let tx = self.corr_tx.clone();
        let ctx = self.ctx.clone();
        std::thread::Builder::new()
            .name("brian-correction-stt".into())
            .spawn(move || {
                let r = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|e| e.to_string())
                    .and_then(|rt| rt.block_on(crate::stt::transcribe_timed(&wav, &s)).map(|(t, _)| t).map_err(|e| e.to_string()));
                if let Ok(t) = &r {
                    crate::runlog::transcript(t, s.log_transcripts);
                }
                let _ = tx.send(r);
                ctx.request_repaint();
            })
            .ok();
    }

    /// A question the job is waiting on: show it, say it once, and show the choices as buttons.
    fn question_tick(&mut self) {
        let q = self.agent.open_question();
        match (&q, &self.asked) {
            (Some((text, choices)), prev) if prev.as_deref() != Some(text.as_str()) => {
                self.asked = Some(text.clone());
                self.stand.reset();
                // the box shows the question itself while it is open (see `box_tick`)
                self.item = None;
                if self.confirm.is_none() {
                    self.speak(crate::speak::speakable(text, 3));
                }
            }
            (None, Some(_)) => {
                self.asked = None;
                self.answer_text.clear();
            }
            _ => {}
        }
    }

    /// The open question with one button per choice and a box to type the answer. An answer is never a yes to a risky action.
    fn question_panel(&mut self, ui: &mut egui::Ui) {
        let Some((q, choices)) = self.agent.open_question() else { return };
        ui.add_space(8.0);
        ui.label(RichText::new(&q).size(15.0));
        if let Some(h) = self.question_hint(&choices) {
            ui.label(RichText::new(h).size(13.0).color(MUTED()));
        }
        let mut picked: Option<String> = None;
        ui.horizontal_wrapped(|ui| {
            for c in &choices {
                if view::button(ui, c, view::Btn::Secondary, None, true, None).clicked() {
                    picked = Some(c.clone());
                }
            }
        });
        let mut typed = std::mem::take(&mut self.answer_text);
        ui.horizontal(|ui| {
            let r = ui.add(egui::TextEdit::singleline(&mut typed).hint_text("Type your answer").desired_width(260.0));
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let can = !typed.trim().is_empty();
            if view::button(ui, "Send", view::Btn::Primary, None, can, None).clicked() || (enter && can) {
                picked = Some(typed.trim().to_string());
            }
        });
        if picked.is_some() {
            typed.clear();
        }
        self.answer_text = typed;
        if let Some(a) = picked {
            self.stop_voice();
            self.agent.control(Control::Answer(a));
        }
    }

    fn corrections_tick(&mut self) {
        while let Ok(r) = self.corr_rx.try_recv() {
            match r {
                Ok(text) if text.trim().is_empty() => {}
                Ok(text) if self.confirm.is_some() => self.handle_spoken_answer(&text),
                Ok(text) if self.busy => {
                    self.show_text(BoxKind::Heard, &text);
                    self.agent.control(Control::Correct(text));
                }
                Ok(text) => self.queue_command(&text),
                Err(e) => self.log_now(Kind::Error, format!("Failed: {e}")),
            }
        }
    }

    /// Speech is never dropped: with no job left to hear it, it is the next command.
    fn queue_command(&mut self, text: &str) {
        crate::runlog::line("speech after the job ended: used as the next command");
        let t = self.next_command.take().map_or_else(|| text.to_string(), |a| format!("{a} {text}"));
        self.next_command = Some(t);
    }

    fn next_command_tick(&mut self) {
        if !self.stopped {
            for t in self.agent.take_corrections() {
                if !self.busy {
                    self.queue_command(&t);
                }
            }
        }
        if self.busy || self.agent.is_busy() || self.recorder.is_some() {
            return;
        }
        if let Some(t) = self.next_command.take() {
            self.show_text(BoxKind::Heard, &t);
            self.new_task();
            self.agent.run(Command::Text(t));
        }
    }

    /// While a card waits, Whisper listens for the answer words.
    fn card_hint_tick(&mut self) {
        let waiting = self.confirm.is_some();
        if waiting != self.card_hint {
            self.card_hint = waiting;
            // this exact text makes Whisper hear a bare "allow", and still hear "hello" as hello
            let words: &[&str] = if waiting { &["Say allow or deny. Allow", "allow it", "allow once", "deny", "yes", "no."] } else { &[] };
            crate::stt::set_hint(words.iter().map(|w| w.to_string()).collect());
        }
    }

    fn talk_key(&self) -> String {
        crate::hotkey::display_hotkey(&self.settings.read().unwrap().push_to_talk)
    }

    /// Spoken answers that arrived. Only ever answers the waiting question; never starts or queues a command.
    fn answers_tick(&mut self) {
        while let Ok(r) = self.answer_rx.try_recv() {
            match r {
                Ok(text) => self.handle_spoken_answer(&text),
                Err(e) => {
                    self.log_now(Kind::Error, format!("Failed: {e}"));
                    if self.confirm.is_some() {
                        self.perm_note = Some(retry_line(&self.talk_key()));
                    }
                }
            }
        }
    }

    fn handle_spoken_answer(&mut self, text: &str) {
        if text.trim().is_empty() {
            return;
        }
        let Some((id, desc, _)) = self.confirm.clone() else {
            // the card is gone: the words are not lost
            if self.busy {
                self.show_text(BoxKind::Heard, text);
                self.agent.control(Control::Correct(text.to_string()));
            } else {
                self.queue_command(text);
            }
            return;
        };
        let answer = card_answer(text, &desc, self.talk_card == Some(id));
        let word = match answer {
            VoiceAnswer::Allow => "allow",
            VoiceAnswer::Deny => "deny",
            VoiceAnswer::Retry => "unclear",
        };
        crate::runlog::line(&format!("card answer: {word}, {} words", text.split_whitespace().count()));
        match answer {
            VoiceAnswer::Allow => {
                self.answer_permission(id, true, true);
                if crate::answer::says_always(text) {
                    self.say(LineKind::Permission, "Okay, just this once. Always allowing is done in the Brian window.");
                }
            }
            VoiceAnswer::Deny => self.answer_permission(id, false, true),
            VoiceAnswer::Retry => {
                self.log_now(Kind::Ignored, format!("Heard, not acted on: {text}"));
                self.perm_note = Some(format!("I heard \"{}\". Say \"yes, allow it\" or \"deny\".", text.trim()));
                self.agent.control(Control::Rearm);
            }
        }
    }

    fn new_task(&mut self) {
        self.stop_voice();
        self.live = true;
        self.launch_focus = false;
        self.acting = false;
        self.behind_done = 0;
        self.opened_in_job = false;
        self.job_from = self.log.len();
        self.acked = false;
        self.stopped = false;
        self.denied = false;
    }

    fn submit_text(&mut self) {
        let t = self.input.trim().to_string();
        if t.is_empty() || self.busy || self.recorder.is_some() || self.gated() {
            return;
        }
        self.input.clear();
        self.new_task();
        self.agent.run(Command::Text(t));
    }

    /// One Esc (the stop key): stops the running task and any speech. A recording in progress is left alone.
    fn stop_task(&mut self) {
        self.stopped = true;
        self.stop_voice();
        self.agent.control(Control::Stop);
    }

    /// Esc twice within a second: the task, the speech and any recording.
    fn stop_everything(&mut self) {
        self.stop_task();
        self.answer_mode = false;
        self.correction_mode = false;
        if let Some(r) = self.recorder.take() {
            let _ = r.stop();
            self.mic_open.store(false, std::sync::atomic::Ordering::SeqCst);
            if matches!(self.item.as_ref().map(|i| &i.content), Some(Content::Text { kind: BoxKind::Listening, .. })) {
                self.item = None;
            }
        }
    }

    fn on_stop_key(&mut self) {
        // nothing is running: the key only stops the voice
        if !self.busy && !self.agent.is_busy() {
            self.stop_voice();
            return;
        }
        let now = Instant::now();
        if brain::esc_twice(self.last_stop, now) {
            self.last_stop = None;
            self.stop_everything();
        } else {
            self.last_stop = Some(now);
            self.stop_task();
        }
    }

    // ---- bubble ----

    fn set_bubble(&mut self, on: bool, pos: Option<(i32, i32)>) {
        self.bubble_on = on;
        self.bubble.set_open(on);
        let _ = Settings::change(&self.settings, |s| {
            s.bubble = on;
            if pos.is_some() {
                s.bubble_pos = pos;
            }
        });
        self.edit.bubble = on;
        if pos.is_some() {
            self.edit.bubble_pos = pos;
        }
    }

    fn bubble_tick(&mut self, ctx: &egui::Context) {
        self.bubble.set_reduce_motion(self.reduce_motion);
        let st = if self.recorder.is_some() {
            BubbleState::Listening
        } else if self.busy {
            BubbleState::Busy
        } else {
            BubbleState::Idle
        };
        self.bubble.set_state(st);
        self.bubble.set_listening(self.is_listening());
        crate::tray::set_listening(self.is_listening());
        let err_now = matches!(self.flash, Some((Face::Error, t)) if t.elapsed() < Duration::from_secs(4));
        crate::tray::set_status(crate::tray::tip_now(self.recorder.is_some(), self.is_listening(), self.busy, err_now));
        self.bubble.set_level(self.level);
        for ev in self.bubble.poll() {
            match ev {
                BubbleEvent::Click | BubbleEvent::OpenMain => self.show_window(ctx, Why::Bubble),
                BubbleEvent::Quit => self.quit(ctx, "Quit Brian (bubble menu)"),
                BubbleEvent::DoubleClick => {
                    if self.recorder.is_some() {
                        self.end_talk();
                    } else {
                        // a double-click starts hands-free talking: the speech-end detector may stop it
                        self.hands_free = true;
                        self.begin_talk();
                        if self.recorder.is_none() {
                            self.hands_free = false;
                        }
                    }
                }
                BubbleEvent::Hide => self.set_bubble(false, None),
                BubbleEvent::ToggleListening => self.listening_switch(),
                BubbleEvent::DragEnd(x, y) => {
                    let on = self.bubble_on;
                    self.set_bubble(on, Some((x, y)));
                }
            }
        }
        if self.recorder.is_some() || self.busy {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
    }

    // ---- speech box ----

    fn box_tick(&mut self, ctx: &egui::Context) {
        let dt = self.last_box_tick.elapsed().as_secs_f64() * 1000.0;
        self.last_box_tick = Instant::now();
        let hovered = self.speech.hovered();
        if let Some(item) = self.item.as_mut() {
            if let Some(l) = item.life.as_mut() {
                if !l.tick(dt.min(250.0), crate::tts::speaking_within(0), hovered) {
                    self.item = None;
                }
            }
        }
        self.speech.set_reduce_motion(self.reduce_motion);
        // what the box shows now: the permission card wins, otherwise the current text
        let content = match &self.confirm {
            Some((id, desc, remember)) => Some(Content::Perm(PermContent {
                id: *id,
                desc: view::plain_question(desc),
                remember: remember.clone(),
                hint: self.perm_note.clone().unwrap_or_else(|| self.card_hint_line()),
            })),
            None => {
                let text = self.item.as_ref().map(|i| i.content.clone());
                let listening = matches!(text, Some(Content::Text { kind: BoxKind::Listening, .. }));
                match self.agent.open_question().filter(|_| !listening) {
                    Some((q, choices)) => {
                        let by_voice = self.is_listening() || self.settings.read().unwrap().stt == "whisper";
                        let text = question_text(&q, &choices, by_voice, self.question_hint(&choices));
                        Some(Content::Text { kind: BoxKind::Question, text })
                    }
                    None => text,
                }
            }
        };
        self.speech.set(if self.bubble_on { content } else { None });
        for ev in self.speech.poll() {
            match ev {
                SpeechEvent::Allow(id) => self.answer_permission(id, true, false),
                SpeechEvent::Deny(id) => self.answer_permission(id, false, false),
                SpeechEvent::OpenSaved => crate::snapshot::open_last(false),
                SpeechEvent::ShowSaved => crate::snapshot::open_last(true),
                SpeechEvent::Close => match close_outcome(self.confirm.as_ref().map(|c| c.0)) {
                    CloseOutcome::Deny(id) => {
                        self.log_now(Kind::Info, "Denied: the question was closed without an answer".into());
                        self.answer_permission(id, false, false);
                    }
                    CloseOutcome::Dismiss => {
                        self.stop_voice();
                        // closing a question is a cancel: it is never left waiting unseen
                        if self.agent.open_question().is_some() {
                            self.agent.control(Control::Answer("cancel".into()));
                        }
                        self.item = None;
                    }
                },
            }
        }
        self.window_tick(ctx);
        if self.item.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    // ---- the main window during a job ----

    /// See `ui_window.rs` for what may happen to the window and when.
    fn window_tick(&mut self, ctx: &egui::Context) {
        let asked_to_open = std::mem::take(&mut self.reveal);
        let Some(h) = main_window() else { return };
        if let Some((back, at)) = self.give_back {
            use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, SetForegroundWindow};
            unsafe {
                if GetForegroundWindow() == h {
                    let _ = SetForegroundWindow(windows::Win32::Foundation::HWND(back as *mut _));
                    self.give_back = None;
                } else if at.elapsed() > Duration::from_millis(500) {
                    self.give_back = None;
                }
            }
        }
        let pending = self.confirm.is_some() || self.asked.is_some();
        let shown = crate::bubble::geometry().is_some();
        let bubble_can = self.bubble_on && shown;
        let work = if self.busy && self.acting { crate::winlist::root(crate::apps::effective_fg().0 as isize) } else { 0 };
        let w = windowing::state(h, self.window_hidden, work);
        // the setup refusing a command opens the window the same way
        if self.stand.due(Instant::now(), pending, self.bubble_on, shown, w.on_screen()) || asked_to_open {
            if pending && !self.setup_showing() {
                // the guide steps aside for the question and comes back after it
                let guide = self.guide.take();
                self.go_page(crate::pages::Page::Home);
                self.guide = guide;
            }
            self.stand_in(ctx, h, w);
        } else if (bubble_can || !pending) && !self.opened_in_job && work != self.behind_done {
            let m = if pending { windowing::Moment::Waiting } else { windowing::Moment::Working };
            for c in windowing::window_cmds(m, w, bubble_can) {
                windowing::apply(h, c, work);
                self.behind_done = work;
            }
        }
    }

    /// Bring the window up for something only it can show. The keyboard stays where the user has it.
    fn stand_in(&mut self, ctx: &egui::Context, h: windows::Win32::Foundation::HWND, w: windowing::WinState) {
        use windowing::WinCmd;
        // winit maximises again when told to show a maximised window, and that takes the focus
        if w.maximized && !w.on_screen() {
            let fg = crate::apps::fg().0 as isize;
            self.give_back = (fg != 0 && fg != h.0 as isize).then(|| (fg, Instant::now()));
        }
        for c in windowing::window_cmds(windowing::Moment::Waiting, w, false) {
            windowing::apply(h, c, 0);
            match c {
                WinCmd::Show => ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true)),
                WinCmd::Unminimize => ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false)),
                WinCmd::Raise | WinCmd::Behind => {}
            }
        }
        self.window_hidden = false;
    }

    // ---- talk key picker ----

    fn begin_pick(&mut self) {
        if let Some(h) = self.hotkeys.as_mut() {
            h.begin_capture(); // release the old key so it can be picked again
        } else {
            self.pick_msg = Some((false, "Hotkeys aren't available right now.".into()));
            return;
        }
        self.pick_keys = vec![false; 256];
        // keys already held (for example the Enter that clicked the button) don't count
        for vk in 0..256usize {
            self.pick_keys[vk] = vk_down(vk as u16);
        }
        self.pick = Pick::Capturing(Instant::now());
        self.pick_msg = None;
    }

    fn cancel_pick(&mut self, msg: &str) {
        if matches!(self.pick, Pick::Capturing(_) | Pick::Warn(_)) {
            if let Some(h) = self.hotkeys.as_mut() {
                h.cancel_capture();
            }
            self.pick = Pick::Idle;
            self.pick_msg = if msg.is_empty() { None } else { Some((true, msg.to_string())) };
        }
    }

    fn apply_talk_key(&mut self, hk: global_hotkey::hotkey::HotKey) {
        let Some(h) = self.hotkeys.as_mut() else { return };
        match h.commit_capture(hk) {
            Ok(()) => {
                let spec = crate::hotkey::format_hotkey(&hk);
                match Settings::change(&self.settings, |s| s.push_to_talk = spec.clone()) {
                    Ok(()) => {
                        self.edit.push_to_talk = spec.clone();
                        self.pick_msg = Some((true, format!("Talk key is now {}.", crate::hotkey::display_hotkey(&spec))));
                    }
                    Err(e) => self.pick_msg = Some((false, format!("The key works, but saving failed: {e}"))),
                }
            }
            Err(e) => self.pick_msg = Some((false, e)),
        }
        self.pick = Pick::Idle;
        self.hotkey_err = None;
    }

    fn reset_talk_key(&mut self) {
        if let Some(h) = self.hotkeys.as_mut() {
            h.begin_capture();
        }
        match crate::hotkey::parse_hotkey("F9") {
            Ok(k) => self.apply_talk_key(k),
            Err(e) => self.pick_msg = Some((false, e.to_string())),
        }
    }

    /// While capturing: watch the keyboard directly (works for numpad, Pause, Scroll Lock, Win and the rest).
    fn pick_tick(&mut self, ctx: &egui::Context) {
        let Pick::Capturing(since) = self.pick else { return };
        ctx.request_repaint_after(Duration::from_millis(40));
        if since.elapsed() > Duration::from_secs(10) {
            self.cancel_pick("Cancelled: no key was pressed. Your talk key is unchanged.");
            return;
        }
        let down: Vec<bool> = (0..256u16).map(vk_down).collect();
        let mut hit: Option<u16> = None;
        let mut modifier_only = false;
        for vk in 8..256u16 {
            let now = down[vk as usize];
            let fresh = now && !self.pick_keys[vk as usize];
            if fresh {
                if vk == 0x1B {
                    self.cancel_pick("Cancelled. Your talk key is unchanged.");
                    return;
                }
                if is_modifier_vk(vk) {
                    modifier_only = true;
                } else if hit.is_none() {
                    hit = Some(vk);
                }
            }
        }
        self.pick_keys = down.clone();
        let Some(vk) = hit else {
            if modifier_only {
                self.pick_msg = Some((false, "Add another key.".into()));
            }
            return;
        };
        use global_hotkey::hotkey::{HotKey, Modifiers};
        let mut mods = Modifiers::empty();
        if down[0x11] {
            mods |= Modifiers::CONTROL;
        }
        if down[0x12] {
            mods |= Modifiers::ALT;
        }
        if down[0x10] {
            mods |= Modifiers::SHIFT;
        }
        if down[0x5B] || down[0x5C] {
            mods |= Modifiers::META;
        }
        let Some(code) = crate::hotkey::vk_to_code(vk) else {
            self.pick_msg = Some((false, "That key isn't supported. Try another.".into()));
            return;
        };
        let hk = HotKey::new(if mods.is_empty() { None } else { Some(mods) }, code);
        if let Some(why) = crate::hotkey::reject_reason(&hk) {
            self.pick_msg = Some((false, why.into()));
            return;
        }
        if crate::hotkey::needs_warning(&hk) {
            self.pick = Pick::Warn(hk);
            self.pick_msg = None;
        } else {
            self.apply_talk_key(hk);
        }
    }

    fn answer_permission(&mut self, id: u64, allow: bool, by_voice: bool) {
        self.stop_voice();
        self.agent.control(Control::Confirm(id, allow));
        self.confirm = None;
        self.perm_note = None;
        if !allow {
            self.denied = true;
        }
        if by_voice {
            if allow {
                self.say(LineKind::Permission, "Okay, going ahead.");
            }
        }
    }

    fn apply_acts(&mut self, acts: Vec<UiAct>) {
        for a in acts {
            match a {
                UiAct::UndoSaved(id) => {
                    let ok = self.agent.memory().ui_undo(&crate::memory::UiAction::from_memory_page(), id, &crate::memory::Now::system());
                    self.saved = None;
                    self.log_now(Kind::Info, if ok { "Undone".into() } else { "Could not undo that".into() });
                }
                UiAct::DismissSaved => self.saved = None,
                UiAct::CloseResult => self.live = false,
                UiAct::OpenActivity => self.go_page(crate::pages::Page::Activity),
                UiAct::OpenJob(id) => {
                    self.go_page(crate::pages::Page::Activity);
                    self.hist_ui.query.clear();
                    self.hist_ui.outcome.clear();
                    self.hist_ui.open.insert(id);
                }
                UiAct::OpenPart(i) => {
                    self.go_page(crate::pages::Page::Setup);
                    let s = self.settings.read().unwrap().clone();
                    self.setup.show_part(i, &s, &self.mics);
                }
                UiAct::OpenMemory => {
                    self.go_page(crate::pages::Page::Settings);
                    self.section = Section::Memory;
                    self.mem_ui.page = true;
                }
                UiAct::OpenPermissions => {
                    self.go_page(crate::pages::Page::Settings);
                    self.section = Section::Permissions;
                }
                UiAct::SetVoice(on) => {
                    self.edit = self.settings.read().unwrap().clone();
                    self.edit.speak_replies = on;
                    self.apply_voice_now();
                    self.home_at = None;
                }
                UiAct::Run => self.submit_text(),
                UiAct::Stop => self.stop_task(),
                UiAct::ToggleListening => self.listening_switch(),
                UiAct::Continue => self.agent.control(Control::Continue),
                UiAct::OpenSettings => self.go_page(crate::pages::page_for_open_settings()),
                UiAct::Allow(id) => self.answer_permission(id, true, false),
                UiAct::AllowAlways(id) => {
                    self.agent.control(Control::ConfirmAlways(id));
                    self.confirm = None;
                    self.perm_note = None;
                }
                UiAct::Deny(id) => self.answer_permission(id, false, false),
            }
        }
    }

    // ---- pages ----

    /// Every way to another page goes through here (the gear button, the sidebar, the tray).
    fn go_page(&mut self, p: crate::pages::Page) {
        use crate::pages::Page;
        // before the setup is finished there is no other page
        let p = page_while(self.tour.is_none() && self.setup_showing(), p);
        self.home_at = None;
        // going to a page is leaving the guide
        self.guide = None;
        self.hist_ui.export_open = false;
        if self.page == Page::Settings && p != Page::Settings {
            self.cancel_pick("");
            self.my_voice.leave();
        }
        match p {
            Page::Settings => {
                if self.page != Page::Settings {
                    self.edit = self.settings.read().unwrap().clone();
                    self.mics = audio::input_devices();
                }
            }
            Page::Activity => {
                self.hist = crate::history::load();
                self.hist_at = Some(Instant::now());
            }
            Page::Setup => {
                if self.page != Page::Setup {
                    self.setup.open_page();
                }
            }
            Page::Home => {}
            #[cfg(feature = "remote")]
            Page::Remote => {}
        }
        self.page = p;
    }

    fn sidebar_footer(&self) -> (String, crate::pages::Level) {
        let s = self.settings.read().unwrap();
        let used: u64 = crate::usage::snapshot().today(&crate::usage::day_key(crate::memory::Now::system().unix, crate::memory::Now::system().tz_min)).values().map(|c| c.requests).sum();
        crate::pages::footer(&s.vision_engine, used, s.usage_rpd, s.vision_engine == "gemini_then_local")
    }

    /// At 80 % of the daily limit: one notice and one short spoken line, once a day.
    /// The Remote control page and the phone link: what the page shows, what the phone asked for.
    #[cfg(feature = "remote")]
    fn remote_view(&self) -> crate::pages::RemoteView {
        let now = Instant::now();
        crate::remote::with(|s| {
            let left = s.core.code_left(now);
            let (ip, port) = s.addr.clone().unwrap_or_default();
            let status = match &s.core.status {
                None | Some(crate::remote::PairStatus::Off) => String::new(),
                Some(crate::remote::PairStatus::Waiting) => "Waiting for a phone to scan\u{2026}".into(),
                Some(crate::remote::PairStatus::Pairing(n)) => format!("Pairing with {n}\u{2026}"),
                Some(crate::remote::PairStatus::Paired(n)) => format!("Paired with {n}"),
                Some(crate::remote::PairStatus::Failed(m)) => m.clone(),
            };
            let unix = crate::memory::Now::system().unix;
            crate::pages::RemoteView {
                running: crate::remote::running(),
                error: s.error.clone(),
                code: s.core.code.as_ref().and_then(|(c, _)| left.map(|l| (crate::remote::qr_payload(&ip, port, c), l))),
                expired: s.core.code.is_some() && left.is_none() || matches!(&s.core.status, Some(crate::remote::PairStatus::Failed(m)) if m.starts_with("Code expired")),
                status,
                address: format!("{ip}:{port}"),
                fingerprint: s.fingerprint.clone(),
                devices: s.core.devices.iter().map(|d| (d.id, d.name.clone(), crate::history::when(d.paired_at, 0), crate::history::when(d.last_used, 0), unix - d.last_used < 10)).collect(),
                remote_job: s.live.remote_job.clone(),
            }
        })
    }

    #[cfg(feature = "remote")]
    fn remote_screen(&mut self, ui: &mut egui::Ui) {
        let v = self.remote_view();
        if v.code.is_some() || v.running {
            ui.ctx().request_repaint_after(Duration::from_millis(500));
        }
        match crate::pages::remote_page(ui, &v) {
            Some(crate::pages::RemoteAct::Toggle(true)) => {
                let port = self.settings.read().unwrap().remote_port;
                crate::remote::start_in_background(port);
            }
            Some(crate::pages::RemoteAct::Toggle(false)) | Some(crate::pages::RemoteAct::TurnOff) => crate::remote::stop(),
            Some(crate::pages::RemoteAct::NewCode) => {
                crate::remote::with(|s| s.core.new_code(Instant::now()));
            }
            Some(crate::pages::RemoteAct::Rename(id, name)) => {
                crate::remote::with(|s| s.core.rename(id, &name));
                crate::remote::save_devices();
            }
            Some(crate::pages::RemoteAct::Remove(id)) => {
                crate::remote::with(|s| s.core.remove(id));
                crate::remote::save_devices();
            }
            Some(crate::pages::RemoteAct::Stop) => self.stop_task(),
            None => {}
        }
    }

    /// Every frame: publish what the phone may see, then act on what the phone asked (the same paths as the keyboard).
    #[cfg(feature = "remote")]
    fn remote_tick(&mut self) {
        if !crate::remote::running() {
            return;
        }
        let steps: Vec<String> = self.log.iter().rev().filter(|r| matches!(r.kind, Kind::Action(_) | Kind::Done | Kind::Error)).take(12).map(|r| view::clip(&r.text, 120)).collect::<Vec<_>>().into_iter().rev().collect();
        if !self.busy {
            crate::remote::end_job();
        }
        // the phone sees and answers only cards from jobs it started itself
        let phone_job = crate::remote::job_active();
        let confirm = self.confirm.as_ref().filter(|_| phone_job).map(|(id, d, _)| (*id, view::clip(d, 200), crate::remote::needs_typed_confirm(&self.confirm_kind)));
        let (busy, locked) = (self.busy, crate::remote::session_locked());
        let setup_needed = !crate::setup::ready(&self.settings.read().unwrap());
        // the phone sees and answers a question only in a job it started itself
        let question = if phone_job { self.agent.open_question() } else { None };
        let events = crate::remote::with(|s| {
            s.live.question = question;
            s.live.busy = busy;
            s.live.setup_needed = setup_needed;
            s.live.locked = locked;
            s.live.steps = steps;
            s.live.confirm = confirm;
            if !busy {
                s.live.remote_job = None;
            }
            std::mem::take(&mut s.events)
        });
        for ev in events {
            match ev {
                crate::remote::RemoteEvent::Command { text, device } => {
                    if self.gated() || self.busy || self.teaching() || crate::remote::session_locked() {
                        crate::remote::with(|s| s.live.reserved = false);
                        continue;
                    }
                    crate::runlog::line(&format!("remote command from {device}"));
                    self.show_text(BoxKind::Progress, &format!("Remote command from {device}: {}", view::clip(&text, 80)));
                    self.push_log(Kind::Action(true), format!("Remote command from {device}: {}", view::clip(&text, 80)), 0.0, 0.0);
                    let device_name = device.clone();
                    crate::remote::with(|s| s.live.remote_job = Some(device));
                    self.new_task();
                    crate::remote::set_pending(&device_name);
                    self.agent.run(Command::Text(text));
                    self.busy = true;
                    crate::remote::with(|s| {
                        s.live.busy = true;
                        s.live.reserved = false;
                    });
                }
                crate::remote::RemoteEvent::Stop => self.stop_task(),
                crate::remote::RemoteEvent::Answer { id, allow } => {
                    if crate::remote::job_active() && self.confirm.as_ref().is_some_and(|(cid, _, _)| *cid == id) {
                        self.answer_permission(id, allow, false);
                    }
                }
                crate::remote::RemoteEvent::Reply { text } => {
                    if crate::remote::job_active() && self.agent.open_question().is_some() {
                        self.stop_voice();
                        self.agent.control(Control::Answer(text));
                    }
                }
                crate::remote::RemoteEvent::TurnOff => crate::remote::stop(),
            }
        }
    }

    fn usage_alert_tick(&mut self) {
        if self.alert_at.map_or(false, |t| t.elapsed() < Duration::from_secs(5)) {
            return;
        }
        self.alert_at = Some(Instant::now());
        crate::memmon::check_low_ram();
        for n in crate::memmon::take_notices() {
            self.log_now(Kind::Info, n);
        }
        let (engine, rpd) = {
            let s = self.settings.read().unwrap();
            (s.vision_engine.clone(), s.usage_rpd)
        };
        if engine == "local" {
            return;
        }
        if let Some(line) = crate::usage::alert(rpd) {
            // the counts stay in the log; the box says it in everyday words
            self.log_now(Kind::Info, line);
            self.say(LineKind::Done, "Heads up, I've used most of today's free allowance.");
        }
    }

    fn activity_screen(&mut self, ui: &mut egui::Ui) {
        if self.hist_at.map_or(true, |t| t.elapsed() > Duration::from_secs(3)) {
            self.hist = crate::history::load();
            self.hist_at = Some(Instant::now());
        }
        let now = crate::memory::Now::system();
        let all = std::mem::take(&mut self.hist);
        let act = activity::draw(ui, &all, &mut self.hist_ui, now.unix, now.tz_min);
        self.hist = all;
        match act {
            Some(activity::Act::Delete(id)) => {
                crate::history::delete(id);
                self.hist = crate::history::load();
            }
            Some(activity::Act::DeleteAll) => {
                crate::history::delete_all();
                self.hist.clear();
            }
            Some(activity::Act::Export(kind)) if self.export_rx.is_none() => {
                // what search and the tab show, in that order
                let list: Vec<crate::history::Entry> = crate::history::filter(&self.hist, &self.hist_ui.query, &self.hist_ui.outcome).into_iter().cloned().collect();
                self.export_rx = Some(crate::export::save_in_background(kind, list, crate::export::documents_dir(), now.tz_min));
                self.hist_ui.exporting = true;
            }
            Some(activity::Act::Export(_)) => {}
            None => {}
        }
    }

    fn export_tick(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.export_rx else { return };
        let got = match rx.try_recv() {
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(100));
                return;
            }
            Ok(r) => r,
            Err(_) => Err("Could not save the file.".to_string()),
        };
        self.export_rx = None;
        self.hist_ui.exporting = false;
        let (ok, text, path) = activity::saved_notice(got);
        self.notice = Some((ok, text, path, Instant::now()));
        ctx.request_repaint();
    }

    /// Home's grid from what is on this computer. No check, request, model or microphone is started.
    fn home_data(&self) -> HomeData {
        let s = self.settings.read().unwrap().clone();
        let now = crate::memory::Now::system();
        let day = crate::usage::day_key(now.unix, now.tz_min);
        let used: u64 = crate::usage::snapshot().today(&day).values().map(|c| c.requests).sum();
        let hist = crate::history::load();
        let today = hist.iter().filter(|e| crate::usage::day_key(e.ts, now.tz_min) == day).map(|e| crate::home::outcome_tone(&e.outcome)).collect();
        let last = hist.last().map(|e| crate::home::LastJob { id: e.id, command: e.command.clone(), outcome: e.outcome.clone(), when: format!("{} {}", activity::day_name(e.ts, now.unix, now.tz_min), crate::history::when(e.ts, now.tz_min).rsplit(' ').next().unwrap_or("")) });
        let rules = crate::rules::current();
        HomeData {
            parts: self.setup.home_parts(&s, &self.mics),
            today,
            used,
            limit: s.usage_rpd,
            local: s.vision_engine == "local",
            voice_on: s.speak_replies,
            voice_ok: crate::tts::find(&s).is_ok(),
            voice_name: crate::speak::voice_label(&s.voice_name),
            memory: s.memory_on.then(|| self.agent.memory().counts(&now).facts),
            mode: crate::settings_rows::MODES.iter().find(|m| m.0 == s.mode()).map_or("", |m| m.1),
            mode_means: crate::settings_rows::mode_means(s.mode()),
            rules: rules.rules.len() + rules.text.len(),
            last,
        }
    }

    // ---- events ----

    fn mem_view(&self) -> view::MemView {
        let m = self.agent.memory();
        let now = crate::memory::Now::system();
        view::MemView { short: m.list_short(&now), episodes: m.list_episodes(), facts: m.list_facts(), archived: m.list_archived(), howtos: m.list_howtos(), counts: m.counts(&now), write_error: m.write_error() }
    }

    /// "Saved: ..." notices (with Undo) and questions from memory.
    fn poll_memory_notices(&mut self) {
        for n in self.agent.memory().take_notices() {
            if n.question {
                self.say(LineKind::Question, &n.text);
            } else {
                self.saved = Some((n.id, n.text.clone()));
            }
        }
    }

    fn drain_events(&mut self, now: f64) {
        self.poll_memory_notices();
        let evs = self.agent.try_events();
        let many = evs.len() > 5;
        for (i, ev) in evs.into_iter().enumerate() {
            let delay = if many { 0.0 } else { (i as f64 * 0.04).min(0.2) };
            match ev {
                AgentEvent::Status(s) => {
                    self.acting |= ["Capturing", "Thinking", "Acting", "Instant", "Drawing"].iter().any(|p| s.starts_with(p));
                    if s == "Capturing screen" && !self.acked {
                        self.acked = true;
                        let n = (self.rand() * reply::ACKS.len() as f32) as usize;
                        self.say(LineKind::Ack, reply::ACKS[n.min(reply::ACKS.len() - 1)]);
                    }
                    if let Some(p) = progress_line(&s) {
                        self.show_text(BoxKind::Progress, p);
                    } else if s.starts_with("Drawing:") {
                        self.show_text(BoxKind::Progress, &s);
                    }
                    self.status = s
                }
                AgentEvent::Heard(t) => {
                    self.show_text(BoxKind::Heard, &t);
                    self.push_log(Kind::Heard, t, now, delay)
                }
                AgentEvent::Log(t) => {
                    // the raw form of a question is for Details only: never kept when Details is off
                    if !(t.starts_with("Asked: ") && !self.details) {
                        self.push_log(Kind::Info, t, now, delay)
                    }
                }
                AgentEvent::Action { step, desc, ok, ms } => {
                    let _ = step;
                    self.acting = true;
                    let plain = view::plain_action(&desc, ok);
                    if ok {
                        self.show_text(BoxKind::Progress, &view::clip(&plain, 70));
                    }
                    self.push_log(Kind::Action(ok), plain, now, delay);
                    if let Some(r) = self.log.last_mut() {
                        r.detail = format!("{ms} ms");
                    }
                }
                AgentEvent::ModelLatency { step, ms } => self.push_log(Kind::Latency, format!("Model step {step}: {ms} ms"), now, delay),
                AgentEvent::NeedsConfirm { id, desc, remember, kind } => {
                    self.confirm_kind = kind;
                    self.confirm = Some((id, desc.clone(), remember));
                    self.perm_note = None;
                    self.item = None;
                    self.speak(Some(crate::speak::permission_line(&desc).to_string()));
                    self.stand.reset();
                }
                AgentEvent::ConfirmTimedOut(id) => {
                    if self.confirm.as_ref().is_some_and(|c| c.0 == id) {
                        self.stop_voice();
                        self.confirm = None;
                        self.perm_note = None;
                        self.denied = true;
                        self.log_now(Kind::Info, "No answer in time, so the action was denied".into());
                        // the task ends with its own "I didn't hear back" line
                    }
                }
                AgentEvent::Done { summary: raw, steps, total_ms } => {
                    let summary = view::plain_summary(&raw);
                    if summary != raw {
                        self.push_log(Kind::Info, raw, now, delay);
                    }
                    self.bubble.flash_done();
                    self.flash = Some((Face::Done, Instant::now()));
                    self.confirm = None;
                    let secs = total_ms as f64 / 1000.0;
                    let t = format!("{summary}\n{steps} steps in {secs:.1} s");
                    self.push_log(Kind::Done, t, now, delay);
                    let low = summary.to_lowercase();
                    let stopped = self.stopped || low.starts_with("stopped by user");
                    let denied = self.denied && (low.contains("denied") || low.contains("declin") || low.contains("didn't") || low.contains("did not"));
                    let line = crate::answer::finishing_line(&summary, steps, stopped, denied);
                    let kind = if summary.trim_end().ends_with('?') { LineKind::Question } else { LineKind::Done };
                    if stopped {
                        // the user asked for quiet
                        self.show_text(BoxKind::Say, &line);
                    } else {
                        self.say(kind, &line);
                    }
                    self.show_saved_card();
                }
                AgentEvent::Notice(t) => {
                    let plain = view::plain_notice(&t);
                    if plain.as_deref() != Some(t.as_str()) {
                        self.push_log(Kind::Info, t, now, delay);
                    }
                    if let Some(p) = plain {
                        self.show_text(BoxKind::Progress, &p);
                    }
                }
                AgentEvent::Pointer { x, y, kind } => {
                    self.acting |= kind != crate::agent::PointerKind::Hide;
                    self.bubble.pointer(if kind == crate::agent::PointerKind::Hide { None } else { Some((x, y)) });
                    self.overlay.send(kind, x, y)
                }
                AgentEvent::Error(e) => {
                    self.bubble.flash_error();
                    self.flash = Some((Face::Error, Instant::now()));
                    let plain = view::plain_error(&e);
                    if plain != e {
                        self.push_log(Kind::Info, e, now, delay);
                    }
                    self.push_log(Kind::Error, plain.clone(), now, delay);
                    self.say(LineKind::Error, &plain);
                }
            }
        }
    }

    fn tick_meter(&mut self) {
        let target = if let Some(r) = self.recorder.as_ref() {
            (r.level() * 4.0).clamp(0.0, 1.0)
        } else {
            0.0
        };
        if self.reduce_motion {
            self.level = target;
        } else if target > self.level {
            self.level += (target - self.level) * 0.6;
        } else {
            self.level *= 0.88;
        }
        if self.level < 0.005 {
            self.level = 0.0;
        }
    }

    // ---- screens ----

    fn face_now(&self) -> Face {
        if let Some((f, t)) = &self.flash {
            if t.elapsed() < Duration::from_millis(1800) {
                return *f;
            }
        }
        if self.recorder.is_some() {
            Face::Listening
        } else if self.busy {
            Face::Working
        } else {
            Face::Idle
        }
    }

    fn face_tex(&mut self, ctx: &egui::Context, f: Face) -> egui::TextureHandle {
        self.faces.entry(f as u8).or_insert_with(|| ctx.load_texture(format!("face{}", f as u8), view::face_image(f, 256), egui::TextureOptions::LINEAR)).clone()
    }

    fn main_screen(&mut self, ui: &mut egui::Ui, now: f64) {
        let ctx = ui.ctx().clone();
        let face = self.face_now();
        if self.home_at.map_or(true, |t| t.elapsed() > Duration::from_secs(3)) {
            self.home = self.home_data();
            self.home_at = Some(Instant::now());
        }
        let ptt = self.talk_key();
        let bypass = self.settings.read().unwrap().mode() == PermMode::Bypass;
        let hint = self.perm_note.clone().unwrap_or_default();
        let status = view::plain_status(&self.status);
        let rows: Vec<ViewRow> = self
            .log
            .iter()
            .skip(self.job_from)
            .map(|r| {
                let a = if self.reduce_motion { 1.0 } else { egui::emath::easing::cubic_out(((now - r.born) / 0.18).clamp(0.0, 1.0) as f32) };
                let kind = match r.kind {
                    Kind::Heard => RowKind::Heard,
                    Kind::Action(true) => RowKind::Ok,
                    Kind::Action(false) => RowKind::Fail,
                    Kind::Latency => RowKind::Latency,
                    Kind::Info => RowKind::Info,
                    Kind::Done => RowKind::Done,
                    Kind::Error => RowKind::Error,
                    Kind::Ignored => RowKind::Ignored,
                };
                ViewRow { kind, text: &r.text, detail: &r.detail, alpha: a }
            })
            .collect();
        let animating = rows.iter().any(|r| r.alpha < 1.0);
        let mut details = self.details;
        let mut input = std::mem::take(&mut self.input);
        let mut gear = self.gear_rect;
        let qtext = self.confirm.as_ref().map(|c| view::plain_question(&c.1)).unwrap_or_default();
        let confirm = self.confirm.as_ref().map(|(id, _, r)| ConfirmInfo { id: *id, desc: &qtext, remember: r.as_deref(), hint: &hint });
        let say = if self.bubble_on || self.confirm.is_some() {
            None
        } else {
            match self.item.as_ref().map(|i| &i.content) {
                Some(Content::Text { kind, text }) if *kind != BoxKind::Listening => Some((*kind, text.as_str())),
                _ => None,
            }
        };
        let slow_note = crate::stt::slow_note(&self.settings.read().unwrap());
        let mut v = MainView {
            slow_note,
            data: &self.home,
            live: self.live,
            face: None,
            state: face,
            status: &status,
            ptt: &ptt,
            recording: self.recorder.is_some(),
            busy: self.busy,
            bypass,
            hotkey_err: self.hotkey_err.as_deref(),
            waiting_answer: self.confirm.is_some(),
            level: self.level,
            say,
            confirm,
            rows: &rows,
            details: &mut details,
            input: &mut input,
            gear_rect: &mut gear,
            reduce_motion: self.reduce_motion,
            saved: self.saved.as_ref().map(|(i, t)| (*i, t.as_str())),
            standby: self.is_listening(),
        };
        let acts = crate::home::draw(ui, &mut v);
        drop(v);
        self.details = details;
        self.input = input;
        self.gear_rect = gear;
        if animating {
            ctx.request_repaint();
        }
        self.apply_acts(acts);
        self.question_panel(ui);
    }

    fn set_mode(&mut self, mode: PermMode) {
        let _ = Settings::change(&self.settings, |s| s.permission_mode = mode.as_str().into());
        self.edit.permission_mode = mode.as_str().into();
    }

    fn apply_voice_now(&mut self) {
        let e = self.edit.clone();
        if !e.speak_replies {
            self.stop_voice();
        }
        let _ = Settings::change(&self.settings, |s| {
            s.mic_device = e.mic_device;
            s.free_idle_memory = e.free_idle_memory;
            s.speak_replies = e.speak_replies;
            s.voice_name = e.voice_name;
            s.voice_speed = e.voice_speed;
            s.voice_volume = e.voice_volume;
            s.only_my_voice = e.only_my_voice;
            s.voice_strictness = e.voice_strictness;
        });
    }

    fn settings_screen(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if let Some(res) = self.models_res.lock().unwrap().take() {
            self.testing = false;
            match res {
                Ok(m) => {
                    self.test_msg = Some((true, format!("{} models found.", m.len())));
                    self.models = m;
                }
                Err(e) => self.test_msg = Some((false, format!("Failed: {e}"))),
            }
        }
        let live_mode = self.settings.read().unwrap().mode();
        let allowed = self.settings.read().unwrap().allowed.clone();
        let test_msg = self.test_msg.clone();
        let mut edit = std::mem::take(&mut self.edit);
        let (mut reduce, mut cursor, mut bub) = (self.reduce_motion, self.show_cursor, self.bubble_on);
        let mut show_key = self.show_key;
        let mut section = self.section;
        let talk_label = crate::hotkey::display_hotkey(&self.settings.read().unwrap().push_to_talk);
        let warn_label = match &self.pick {
            Pick::Warn(k) => crate::hotkey::display_hotkey(&crate::hotkey::format_hotkey(k)),
            _ => String::new(),
        };
        let pick_view = match &self.pick {
            Pick::Idle => view::PickView::Idle,
            Pick::Capturing(_) => view::PickView::Capturing,
            Pick::Warn(_) => view::PickView::Warn(&warn_label),
        };
        let pick_msg = self.pick_msg.clone();
        let voice_reason = self.voice_reason(&edit);
        let voice_note = self.voice_note(&edit);
        let mem_view = if section == Section::Memory { self.mem_view() } else { view::MemView::default() };
        let your_voice = if section == Section::Voice { self.my_voice.view() } else { Default::default() };
        let acts = {
            let mut cx = SettingsCtx {
                edit: &mut edit,
                models: &self.models,
                mics: &self.mics,
                show_key: &mut show_key,
                testing: self.testing,
                test_msg: test_msg.as_ref().map(|(o, m)| (*o, m.as_str())),
                live_mode,
                allowed: &allowed,
                bypass_confirm: self.bypass_confirm,
                reduce_motion: &mut reduce,
                show_cursor: &mut cursor,
                talk_label: &talk_label,
                voice_reason: voice_reason.as_deref(),
                voice_note: voice_note.as_deref(),
                pick: pick_view,
                pick_msg: pick_msg.as_ref().map(|(o, m)| (*o, m.as_str())),
                bubble_on: &mut bub,
                mem: &mem_view,
                mem_ui: &mut self.mem_ui,
                rules_ui: &mut self.rules_ui,
                your_voice: &your_voice,
            };
            view::settings_page(ui, &mut section, &mut cx)
        };
        self.edit = edit;
        self.reduce_motion = reduce;
        self.show_key = show_key;
        self.section = section;
        for a in acts {
            match a {
                SAct::GeneralChanged => {
                    let (ok, said) = match Settings::change(&self.settings, |live| crate::settings_rows::apply_general(&self.edit, live)) {
                        Ok(()) => (true, "Saved".to_string()),
                        Err(e) => (false, format!("Could not save: {e}")),
                    };
                    let now = self.settings.read().unwrap().clone();
                    self.agent.apply_settings(&now);
                    self.notice = Some((ok, said, None, Instant::now()));
                }
                SAct::SectionChanged => {
                    let (ok, said) = match Settings::change(&self.settings, |live| crate::settings_bubble::apply(&self.edit, live)) {
                        Ok(()) => (true, "Saved".to_string()),
                        Err(e) => (false, format!("Could not save: {e}")),
                    };
                    let now = self.settings.read().unwrap().clone();
                    self.agent.apply_settings(&now);
                    self.notice = Some((ok, said, None, Instant::now()));
                }
                SAct::Close => {
                    self.cancel_pick("");
                    self.my_voice.leave();
                    self.page = crate::pages::Page::Home;
                }
                SAct::Quit => self.quit(ctx, "Quit Brian (Settings)"),
                SAct::TestKey => {
                    self.testing = true;
                    self.test_msg = None;
                    let key = self.settings.read().unwrap().resolve_api_key().unwrap_or_default();
                    let out = self.models_res.clone();
                    let c = ctx.clone();
                    std::thread::spawn(move || {
                        let r = fetch_models(&key);
                        *out.lock().unwrap() = Some(r);
                        c.request_repaint();
                    });
                }
                SAct::SetMode(m) => {
                    self.bypass_confirm = false;
                    self.set_mode(m);
                }
                SAct::RequestBypass => self.bypass_confirm = true,
                SAct::CancelBypass => self.bypass_confirm = false,
                SAct::ConfirmBypass => {
                    self.bypass_confirm = false;
                    self.set_mode(PermMode::Bypass);
                }
                SAct::RemoveAllowed(i) => {
                    let _ = Settings::change(&self.settings, |s| {
                        if i < s.allowed.len() {
                            s.allowed.remove(i);
                        }
                    });
                    self.edit.allowed = self.settings.read().unwrap().allowed.clone();
                }
                SAct::ClearAllowed => {
                    let _ = Settings::change(&self.settings, |s| s.allowed.clear());
                    self.edit.allowed.clear();
                }
                SAct::VoiceChanged => {
                    self.apply_voice_now();
                    self.notice = Some((true, "Saved".into(), None, Instant::now()));
                }
                SAct::PlaySample => self.play_sample(),
                SAct::MyVoice(a) => self.my_voice_act(a, ctx),
                SAct::ChangeKey => self.change_key(),
                SAct::MemEditFact(id, t) => {
                    if let Err(e) = self.agent.memory().ui_edit_fact(&crate::memory::UiAction::from_memory_page(), id, &t, &crate::memory::Now::system()) {
                        self.log_now(Kind::Info, e);
                    }
                }
                SAct::MemEditEpisode(id, c, r) => {
                    if let Err(e) = self.agent.memory().ui_edit_episode(&crate::memory::UiAction::from_memory_page(), id, &c, &r, &crate::memory::Now::system()) {
                        self.log_now(Kind::Info, e);
                    }
                }
                SAct::MemEditHowTo(id, n, steps) => {
                    if let Err(e) = self.agent.memory().ui_edit_howto(&crate::memory::UiAction::from_memory_page(), id, &n, &steps, &crate::memory::Now::system()) {
                        self.log_now(Kind::Info, e);
                    }
                }
                SAct::RoutineDelete(key) => {
                    let p = crate::routines::path();
                    let mut v = crate::routines::load_from(&p);
                    v.retain(|r| r.key != key);
                    crate::routines::save_to(&p, &v);
                }
                SAct::MemDelete(k, id) => self.agent.memory().ui_delete(&crate::memory::UiAction::from_memory_page(), k, id, &crate::memory::Now::system()),
                SAct::MemDeleteEntity(id) => self.agent.memory().ui_delete_entity(&crate::memory::UiAction::from_memory_page(), id, &crate::memory::Now::system()),
                SAct::MemDeleteAll(k) => self.agent.memory().ui_delete_all(&crate::memory::UiAction::from_memory_page(), k, &crate::memory::Now::system()),
                SAct::MemRestore(id) => self.agent.memory().ui_restore(&crate::memory::UiAction::from_memory_page(), id, &crate::memory::Now::system()),
                SAct::ForgetRecent => {
                    self.agent.forget_recent();
                    self.log_now(Kind::Info, "Forgot the recent tasks".into());
                }
                SAct::CursorToggled => {
                    self.show_cursor = cursor;
                    self.overlay.set_enabled(cursor);
                }
                SAct::BubbleToggled => {
                    self.set_bubble(bub, None);
                    self.notice = Some((true, "Saved".into(), None, Instant::now()));
                }
                SAct::TalkCapture => self.begin_pick(),
                SAct::TalkCancel => self.cancel_pick("Cancelled. Your talk key is unchanged."),
                SAct::TalkReset => self.reset_talk_key(),
                SAct::TalkWarnYes => {
                    if let Pick::Warn(k) = self.pick {
                        self.apply_talk_key(k);
                    }
                }
                SAct::TalkWarnNo => self.cancel_pick("Cancelled. Your talk key is unchanged."),
            }
        }
        if !matches!(self.section, Section::Bubble) {
            self.show_cursor = cursor;
        }
        self.bubble_on = bub;
    }
}

fn lang_of(name: &str) -> char {
    name.chars().next().unwrap_or('a')
}

/// Adapter around gemini::list_models; adjust here if its signature changes.
fn fetch_models(key: &str) -> Result<Vec<String>, String> {
    if key.is_empty() {
        return Err("no API key set".into());
    }
    crate::gemini::list_models_blocking(key).map_err(|e| e.to_string())
}


// ---------------------------------------------------------------- spoken answers and small helpers

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoiceAnswer {
    Allow,
    Deny,
    Retry,
}

/// What a spoken sentence means for the waiting question. Unclear, mixed or unrelated speech (including a
/// brand-new command) is `Retry`: it is never queued and never allows anything.
pub fn decide_answer(text: &str, desc: &str) -> VoiceAnswer {
    use crate::answer::{perm_answer, verb_for, PermAnswer};
    match perm_answer(text, verb_for(desc)) {
        PermAnswer::Allow => VoiceAnswer::Allow,
        PermAnswer::Deny => VoiceAnswer::Deny,
        PermAnswer::Unclear => VoiceAnswer::Retry,
    }
}

/// Speech for a waiting card. If the key went down before this card appeared the user had not seen it,
/// so only a clear deny counts.
pub fn card_answer(text: &str, desc: &str, saw_card: bool) -> VoiceAnswer {
    match decide_answer(text, desc) {
        VoiceAnswer::Allow if !saw_card => VoiceAnswer::Retry,
        a => a,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum CloseOutcome {
    Deny(u64),
    Dismiss,
}

/// A waiting question as the box shows it: the question, its numbered choices, and how to answer.
fn question_text(q: &str, choices: &[String], by_voice: bool, hint: Option<&str>) -> String {
    let mut after: Vec<String> = choices.iter().enumerate().map(|(i, c)| format!("{}. {c}", i + 1)).collect();
    if !by_voice {
        after.push("To answer, click the bubble and use the Brian window.".into());
    } else if choices.is_empty() {
        after.push("Hold the talk key to answer.".into());
    } else {
        after.push("Hold the talk key and say one, or its number.".into());
    }
    after.extend(hint.map(str::to_string));
    format!("{}\n\n{}", q.trim(), after.join("\n"))
}

/// The X on the speech box. On a permission card it is a No, never a Yes; on plain text it just dismisses.
pub fn close_outcome(pending_question: Option<u64>) -> CloseOutcome {
    match pending_question {
        Some(id) => CloseOutcome::Deny(id),
        None => CloseOutcome::Dismiss,
    }
}

/// Is a waiting question on screen somewhere the user can answer it?
pub fn perm_visible(window_hidden: bool, bubble_on: bool, bubble_shown: bool) -> bool {
    !window_hidden || (bubble_on && bubble_shown)
}

pub fn busy_hint(stop_key: &str) -> String {
    format!("Brian is busy. Press {stop_key} to stop.")
}

/// "Hold F9 and say allow or deny", with the real key.
pub fn perm_hint(key: &str) -> String {
    format!("Hold {key} and say yes, allow it or deny")
}

fn retry_line(_key: &str) -> String {
    "I didn't catch that. Allow or deny?".into()
}

/// One short line for the box while Brian works. Statuses that say nothing useful return None.
pub fn progress_line(status: &str) -> Option<&'static str> {
    match status {
        "Transcribing" => Some("Listening to what you said\u{2026}"),
        "Getting ready" => Some("Getting ready\u{2026}"),
        "Capturing screen" => Some("Looking at the screen\u{2026}"),
        "Acting" => Some("Working on it\u{2026}"),
        "Paused. I'll continue when you stop." => Some("Paused. I'll continue when you stop."),
        "Paused. Say or click Continue." => Some("Paused. Say or click Continue."),
        s if s.starts_with("Thinking") => Some("Thinking\u{2026}"),
        s if s.starts_with("Waiting for free-tier") => Some("Waiting a moment\u{2026}"),
        _ => None,
    }
}

fn vk_down(vk: u16) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    unsafe { (GetAsyncKeyState(vk as i32) as u16) & 0x8000 != 0 }
}

fn is_modifier_vk(vk: u16) -> bool {
    matches!(vk, 0x10 | 0x11 | 0x12 | 0x5B | 0x5C | 0xA0..=0xA5)
}
use crate::tray::{close_decision, Close, CloseAction};

pub static SHOW_REQUEST: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

impl BrianApp {
    fn show_window(&mut self, ctx: &egui::Context, why: Why) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        if may_activate(why) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        self.window_hidden = false;
        self.opened_in_job = true;
    }

    fn quit(&mut self, ctx: &egui::Context, reason: &str) {
        crate::runlog::line(&format!("exit: {reason}"));
        self.agent.forget_recent();
        self.agent.memory().flush();
        crate::mcp::disconnect_all();
        crate::everything::stop();
        crate::usage::flush();
        #[cfg(feature = "remote")]
        crate::remote::stop();
        if self.busy {
            // stop the task first so no action is left half done: the agent checks between actions
            self.stop_task();
            std::thread::sleep(Duration::from_millis(350));
        }
        self.quitting = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    /// Close button, second launch and "never unreachable" rules.
    fn window_rules(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().close_requested()) {
            let cause = if self.quitting { Close::Quit } else { Close::X };
            match close_decision(cause, self.bubble_on, crate::tray::ok(), self.busy, self.confirm.is_some()) {
                CloseAction::Quit => {}
                CloseAction::Minimize => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                    crate::runlog::line("window minimised (X pressed, no tray icon and no bubble)");
                }
                CloseAction::Hide => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                    self.window_hidden = true;
                    crate::runlog::line("window hidden to tray");
                    let shown = self.settings.read().unwrap_or_else(|e| e.into_inner()).hide_note_shown;
                    if crate::tray::note_due(shown, crate::tray::ok()) {
                        let _ = Settings::change(&self.settings, |s| s.hide_note_shown = true);
                        crate::tray::notify(crate::tray::NOTE_TEXT);
                    }
                }
            }
        }
        crate::tray::set_bubble_on(self.bubble_on);
        for ev in crate::tray::poll() {
            match ev {
                crate::tray::TrayEvent::Open => {
                    crate::runlog::line("opened from tray");
                    self.show_window(ctx, Why::Tray);
                }
                crate::tray::TrayEvent::ToggleBubble => self.set_bubble(!self.bubble_on, None),
                crate::tray::TrayEvent::ToggleListening => self.listening_switch(),
                crate::tray::TrayEvent::Quit => {
                    crate::runlog::line("quit from tray");
                    self.quit(ctx, "Quit Brian (tray menu)");
                }
            }
        }
        if SHOW_REQUEST.swap(false, std::sync::atomic::Ordering::SeqCst) {
            crate::runlog::line("second launch asked this window to show");
            self.show_window(ctx, Why::SecondLaunch);
        }

    }
}

impl eframe::App for BrianApp {
    /// Runs every tick, also while the window is hidden (eframe skips `ui` then): events, hotkeys, bubble, box.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let now = ctx.input(|i| i.time);
        self.window_rules(ctx);
        self.tour_tick(ctx);
        self.setup_tick();

        let events = self.hotkeys.as_ref().map(|h| h.poll()).unwrap_or_default();
        for ev in events {
            match ev {
                // the talk key does nothing while the sentences are being read
                HotkeyEvent::TalkPressed | HotkeyEvent::TalkReleased if self.teaching() => self.key_talk = false,
                HotkeyEvent::TalkPressed => {
                    crate::runlog::line("hotkey down");
                    self.stop_voice();
                    if !self.key_talk && !matches!(self.pick, Pick::Capturing(_)) {
                        self.key_talk = true;
                        let t = self.tap.press(Instant::now());
                        self.tap_act(t);
                    }
                }
                HotkeyEvent::TalkReleased => {
                    crate::runlog::line("hotkey up");
                    self.key_talk = false;
                    let t = self.tap.release(Instant::now());
                    self.tap_act(t);
                }
                HotkeyEvent::Stop => self.on_stop_key(),
            }
        }
        self.pick_tick(ctx);

        self.drain_events(now);
        let busy = self.agent.is_busy();
        crate::stt::set_job(busy);
        let slow = crate::stt::slow_note(&self.settings.read().unwrap());
        if let Some(note) = slow.filter(|_| !self.slow_said && !busy && self.recorder.is_none() && self.confirm.is_none()) {
            self.slow_said = true;
            self.log_now(Kind::Info, note.to_string());
            self.show_text(BoxKind::Say, note);
        }
        if busy != self.busy {
            self.busy = busy;
            if busy {
                // a job started: have the voice loaded before the first reply
                self.warm_voice();
            }
            if !busy {
                self.confirm = None;
                self.perm_note = None;
                if self.recorder.is_none() {
                    self.status = "Idle".into();
                }
                if matches!(self.item.as_ref().map(|i| &i.content), Some(Content::Text { kind: BoxKind::Progress, .. })) {
                    self.item = None;
                }
            }
        }
        if self.launch_focus {
            // once the window is up (eframe shows it after the first frame)
            if window_visible() {
                self.launch_focus = false;
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            } else {
                ctx.request_repaint_after(Duration::from_millis(16));
            }
        }
        self.answers_tick();
        self.question_tick();
        self.corrections_tick();
        self.card_hint_tick();
        self.next_command_tick();
        self.test_speech_tick(ctx);
        self.listen_tick();
        self.voice_tick();
        self.overlay.set_reduce_motion(self.reduce_motion);
        let motion = self.t(style::MOTION);
        ctx.all_styles_mut(|s| s.animation_time = motion);
        self.bubble_tick(ctx);
        self.box_tick(ctx);
        self.tick_meter();
        self.export_tick(ctx);
        self.usage_alert_tick();
        #[cfg(feature = "remote")]
        self.remote_tick();
        self.vad_tick();
        self.my_voice_tick(ctx);

        if self.busy || self.recorder.is_some() || self.level > 0.0 || self.item.is_some() || self.confirm.is_some() || self.next_command.is_some() || matches!(self.pick, Pick::Capturing(_)) {
            ctx.request_repaint_after(Duration::from_millis(16));
        } else if self.hotkeys.is_some() {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
    }

    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = &root.ctx().clone();
        let now = ctx.input(|i| i.time);
        // light, dark or Windows' choice (applied again only when it changes)
        let want = self.settings.read().unwrap().appearance.clone();
        if want != self.theme_applied {
            view::pal::choose(&want);
            view::apply_theme(ctx);
            self.theme_applied = want;
        }
        use crate::pages::Page;
        if !self.setup_showing() {
            let pref = self.settings.read().unwrap().sidebar_collapsed;
            let collapsed = crate::nav::collapsed_for(ctx.content_rect().width(), pref);
            let target = if collapsed { style::SIDEBAR_W_COLLAPSED } else { style::SIDEBAR_W };
            let rm = self.reduce_motion;
            let sw = ctx.animate_value_with_time(egui::Id::new("sidebar_w"), target, if rm { 0.0 } else { 0.16 });
            let footer = sidebar_line(self.page, self.sidebar_footer());
            if let Some(a) = side_panel(root, sw, self.page, collapsed, &footer) {
                match a {
                    crate::nav::SideAct::Go(p) => self.go_page(p),
                    crate::nav::SideAct::ToggleCollapse => {
                        let _ = Settings::change(&self.settings, |s| s.sidebar_collapsed = !s.sidebar_collapsed);
                    }
                }
            }
        }
        let guide_up = self.guide_up();
        page_area().show(root, |ui| match self.page {
            _ if self.setup_showing() => self.onboarding_screen(ui),
            _ if guide_up => self.guide_screen(ui),
            Page::Settings => self.settings_screen(ui, ctx),
            Page::Activity => self.activity_screen(ui),
            #[cfg(feature = "remote")]
            Page::Remote => self.remote_screen(ui),
            Page::Setup => {
                self.onboarding_screen(ui);
                if std::mem::take(&mut self.setup.want_voice) {
                    self.go_page(Page::Settings);
                    self.section = Section::Voice;
                }
            }
            Page::Home => {
                style::content(ui, |ui| self.main_screen(ui, now));
            }
        });
        // the setup was just finished, or "Guide" was pressed
        if std::mem::take(&mut self.setup.want_guide) {
            self.open_guide();
            ctx.request_repaint();
        }
        // never over a permission card
        if let Some((ok, text, path, at)) = self.notice.clone().filter(|_| self.confirm.is_none()) {
            let (close, show) = style::notice(ctx, ok, &text, path.as_ref().map(|_| "Show in folder"));
            if show {
                if let Some(p) = &path {
                    let _ = std::process::Command::new("explorer.exe").arg(format!("/select,{}", p.display())).spawn();
                }
            }
            let left = style::NOTICE_SECS - at.elapsed().as_secs_f32();
            if close || left <= 0.0 {
                self.notice = None;
            } else {
                ctx.request_repaint_after(Duration::from_secs_f32(left));
            }
        }
    }
}

impl BrianApp {
    fn open_guide(&mut self) {
        // after the setup it ends on Home; asked for again, it goes back to where the user was
        let reopened = !self.setup.finished_now();
        if !reopened {
            self.go_page(crate::pages::Page::Home);
        }
        let s = self.settings.read().unwrap().clone();
        self.guide = Some(guide::Guide { page: 0, reopened, machine: self.setup.machine(&s) });
        // at once, so that a crash or a restart does not bring it back
        guide::mark_seen(&self.setup.marker_dir());
    }

    fn guide_up(&self) -> bool {
        let error = !self.bubble_on && matches!(self.item.as_ref().map(|i| &i.content), Some(Content::Text { kind: BoxKind::Error, .. }));
        self.guide.is_some() && !guide::steps_aside(self.busy || self.agent.is_busy(), self.confirm.is_some(), self.asked.is_some(), self.recorder.is_some(), self.live, error)
    }

    fn guide_screen(&mut self, ui: &mut egui::Ui) {
        let Some(mut g) = self.guide else { return };
        let s = self.settings.read().unwrap().clone();
        let act = style::content(ui, |ui| guide::draw(ui, &g, &s));
        let Some(act) = act else { return };
        ui.ctx().request_repaint();
        match act {
            guide::Act::Next => g.page = 1,
            guide::Act::Back => g.page = 0,
            guide::Act::Close => {
                self.guide = None;
                return;
            }
            _ => {
                let Some((page, step, section)) = guide::destination(act) else { return };
                self.go_page(page);
                if let Some(step) = step {
                    self.setup.open_step(step);
                }
                if let Some(section) = section {
                    self.section = section;
                }
                return;
            }
        }
        self.guide = Some(g);
    }
}

/// The page a request for `p` leads to: while the first run shows there is no other one.
pub(super) fn page_while(first_run: bool, p: crate::pages::Page) -> crate::pages::Page {
    if first_run {
        crate::pages::Page::Home
    } else {
        p
    }
}

/// Home's Gemini tile says it already, so the sidebar's line is left out there.
fn sidebar_line(page: crate::pages::Page, line: (String, crate::pages::Level)) -> (String, crate::pages::Level) {
    if page == crate::pages::Page::Home { (String::new(), line.1) } else { line }
}

/// The floating sidebar panel.
fn side_panel(root: &mut egui::Ui, width: f32, page: crate::pages::Page, collapsed: bool, footer: &(String, crate::pages::Level)) -> Option<crate::nav::SideAct> {
    let mut act = None;
    let gap = style::GAP as i8;
    let outer = egui::Frame::new().fill(BG()).inner_margin(egui::Margin { left: gap, right: 0, top: gap, bottom: gap });
    egui::Panel::left("sidebar").exact_size(width + style::GAP).resizable(false).show_separator_line(false).frame(outer).show(root, |ui| {
        style::panel().inner_margin(egui::Margin::same(style::S2 as i8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_height(ui.available_height());
            act = crate::nav::sidebar(ui, page, collapsed, footer);
        });
    });
    act
}

fn page_area() -> egui::CentralPanel {
    egui::CentralPanel::default().frame(egui::Frame::new().fill(BG()).inner_margin(egui::Margin::same(style::GAP as i8)))
}

#[cfg(test)]
mod close_tests {
    use super::*;

    #[test]
    fn an_older_copy_of_the_settings_never_brings_back_a_removed_or_refused_key() {
        use crate::keys;
        let mut live = Settings::default();
        keys::add(&mut live, "Main key", "made-up-key-AAAA1111").unwrap();
        let second = keys::add(&mut live, "Spare", "made-up-key-BBBB2222").unwrap();
        let page = live.clone();
        keys::remove(&mut live, second, None).unwrap();
        let first = live.key_id;
        keys::record_check(&mut live, first, &crate::setup::KeyCheck::WrongKey, 5);
        // the ways a page's copy reaches the settings
        let mut saved = live.clone();
        crate::settings_rows::apply_general(&page, &mut saved);
        crate::settings_bubble::apply(&page, &mut saved);
        let mut general = live.clone();
        crate::settings_rows::apply_general(&page, &mut general);
        for s in [saved, general] {
            let rows = keys::rows(&s);
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].state, keys::KeyState::Refused);
        }
    }

    #[test]
    fn home_leaves_the_gemini_line_to_its_tile() {
        use crate::pages::{Level, Page};
        let line = || ("Gemini today: 1 / 500".to_string(), Level::Normal);
        assert!(sidebar_line(Page::Home, line()).0.is_empty());
        assert_eq!(sidebar_line(Page::Activity, line()).0, "Gemini today: 1 / 500");
    }
}

// ---------------------------------------------------------------- --ui-preview

/// Compose a desktop-like canvas with the real bubble and the real speech box beside it.
fn box_shot(font: &ab_glyph::FontVec, c: &Content, u: f32, bubble_right: bool, w: f32, h: f32) -> tiny_skia::Pixmap {
    use crate::speech::{layout, place, render_box, window_px, Measure, Rc};
    let _ = <ab_glyph::FontVec as Measure>::width;
    let (cw, ch) = ((w * u) as i32, (h * u) as i32);
    let mut canvas = tiny_skia::Pixmap::new(cw as u32, ch as u32).unwrap();
    canvas.fill(tiny_skia::Color::from_rgba8(0x2B, 0x2F, 0x36, 255));
    let (bx, by) = (if bubble_right { cw - (170.0 * u) as i32 } else { (170.0 * u) as i32 }, ch / 2);
    let size = (crate::bubble::WIN * u).ceil() as u32;
    let mut b = tiny_skia::Pixmap::new(size, size).unwrap();
    crate::bubble::render(&mut b, &crate::bubble::Look { t: 1.0, ..Default::default() }, u);
    canvas.draw_pixmap(bx - size as i32 / 2, by - size as i32 / 2, b.as_ref(), &tiny_skia::PixmapPaint::default(), tiny_skia::Transform::identity(), None);
    let lay = layout(font, c, 0.6 * h);
    let (ww, wh) = window_px(&lay, u);
    let work = Rc { left: 0, top: 0, right: cw, bottom: ch };
    let p = place((bx, by, (64.0 * u) as i32), work, (ww, wh), (6.0 * u) as i32);
    let bx2 = render_box(font, &lay, u, p.side, p.tip_y, None);
    canvas.draw_pixmap(p.x, p.y, bx2.as_ref(), &tiny_skia::PixmapPaint::default(), tiny_skia::Transform::identity(), None);
    canvas
}

pub fn ui_preview(dir: &str) -> anyhow::Result<()> {
    use view::*;
    std::fs::create_dir_all(dir)?;
    let mut r = crate::preview::Renderer::new();
    let font = crate::overlay::load_font();
    let mut outputs = Vec::new();
    let mut coords = String::new();
    let perm_desc = "Press \"Send message\" on Brian practice page (Chrome)?\nTo: test@example.com";
    for &ppp in &[1.0f32, 1.5] {
        let tag = if ppp == 1.0 { "100" } else { "150" };
        let (w, h) = (560.0, 720.0);
        // settings sections + voice picker + key picker states
        for (name, sec, pick, msg, label) in [
            ("settings-general", Section::General, PickView::Idle, None, "F9"),
            ("settings-general-changed", Section::General, PickView::Idle, Some((true, "Talk key is now Ctrl+Shift+F8.")), "Ctrl+Shift+F8"),
            ("settings-general-capturing", Section::General, PickView::Capturing, Some((false, "Add another key.")), "F9"),
            ("settings-general-warning", Section::General, PickView::Warn("A"), None, "F9"),
            ("settings-general-in-use", Section::General, PickView::Idle, Some((false, "F10 is in use by another app, so Brian kept F9.")), "F9"),
            ("settings-voice", Section::Voice, PickView::Idle, None, "F9"),
            ("settings-permissions", Section::Permissions, PickView::Idle, None, "F9"),
            ("settings-bubble", Section::Bubble, PickView::Idle, None, "F9"),
                    ] {
            let img = render_settings(&mut r, w, h, ppp, sec, pick, msg, label);
            if name == "settings-general" && ppp == 1.0 {
                if let Some(rc) = r.ctx.data(|d| d.get_temp::<Rect>(egui::Id::new("rect_talk_key"))) {
                    coords.push_str(&format!("settings General 560x720: talk-key button: x {:.0}..{:.0}, y {:.0}..{:.0}, centre ({:.0}, {:.0})\n", rc.left(), rc.right(), rc.top(), rc.bottom(), rc.center().x, rc.center().y));
                }
            }
            let p = format!("{dir}/{name}-{tag}.png");
            img.save(&p)?;
            outputs.push(p);
        }
        // the whole General page, taller than the window, to see the settings below the fold
        {
            let img = render_settings(&mut r, w, 1100.0, ppp, Section::General, PickView::Idle, None, "F9");
            let p = format!("{dir}/settings-general-tall-{tag}.png");
            img.save(&p)?;
            outputs.push(p);
        }
        // the speech box beside the bubble: every kind, box on the right and on the left of the bubble
        if let Some(font) = &font {
            use crate::speech::{BoxKind as K, Content as C, PermContent};
            let long = "Okay, I found three unread messages in your inbox. The first is from Sam about Friday's plan, the second is a receipt from the pharmacy, the third is a newsletter about gardening, and the fourth is a long note from your landlord about the new parking rules for the building. Which one should I open?";
            let perm = |remember: Option<&str>, desc: &str| C::Perm(PermContent { id: 1, desc: desc.into(), remember: remember.map(|s| s.to_string()), hint: perm_hint("F9") });
            let items: Vec<(&str, C, f32)> = vec![
                ("short", C::Text { kind: K::Say, text: "YouTube is open.".into() }, 300.0),
                ("long", C::Text { kind: K::Say, text: long.into() }, 360.0),
                ("listening", C::Text { kind: K::Listening, text: "Listening\u{2026}".into() }, 300.0),
                ("heard", C::Text { kind: K::Heard, text: "open YouTube and search for cats".into() }, 300.0),
                ("progress", C::Text { kind: K::Progress, text: "Looking at the screen\u{2026}".into() }, 300.0),
                ("error", C::Text { kind: K::Error, text: "I need a Gemini API key first. You can add it in Settings.".into() }, 300.0),
                ("permission-ask-once", perm(Some("send in Gmail"), perm_desc), 420.0),
                ("permission-ask-always", perm(None, "Delete the 3 selected files from the Downloads folder."), 420.0),
                ("permission-cover-question", perm(None, crate::target::COVER_QUESTION), 420.0),
                ("permission-long", perm(Some("send in Gmail"), "Press \"Send\" on Gmail (Chrome)?\nTo: sam@example.com, priya.natarajan@example.org\nAmount: $1,249.00"), 520.0),
            ];
            for (name, c, hgt) in items {
                for (side, right) in [("box-left-of-bubble", true), ("box-right-of-bubble", false)] {
                    let img = box_shot(font, &c, ppp, right, 720.0, hgt);
                    let p = format!("{dir}/speech-{name}-{side}-{tag}.png");
                    img.save_png(&p).map_err(|e| anyhow::anyhow!("save png: {e}"))?;
                    outputs.push(p);
                }
            }
        }
    }
    newlook(dir, &mut outputs)?;
    std::fs::write(format!("{dir}/coords.txt"), &coords)?;
    print!("{coords}");
    for o in outputs {
        println!("{o}");
    }
    Ok(())
}

// ---------------------------------------------------------------- --bubble-demo

/// Opens only the bubble and the speech box and plays a demo sequence. No microphone, no Whisper, no agent.
/// Drag the bubble to see the box follow it and flip at the screen edges. Right-click the bubble > Quit to end.
pub fn bubble_demo() -> anyhow::Result<()> {
    use crate::speech::{BoxKind as K, Content as C};
    let bubble = Bubble::start(None, Box::new(|| {}));
    bubble.set_open(true);
    let speech = SpeechBox::start(Box::new(|| {}));
    let perm = |id: u64, remember: Option<&str>, desc: &str| C::Perm(PermContent { id, desc: desc.into(), remember: remember.map(|s| s.to_string()), hint: perm_hint("F9") });
    let long = "Okay, I found three unread messages in your inbox. The first is from Sam about Friday's plan, the second is a receipt from the pharmacy, the third is a newsletter about gardening, and the fourth is a long note from your landlord about the new parking rules for the building. Which one should I open?";
    // (label, content, seconds, bubble state)
    let steps: Vec<(&str, Option<C>, f32, BubbleState)> = vec![
        ("short text", Some(C::Text { kind: K::Say, text: "YouTube is open.".into() }), 4.5, BubbleState::Speaking),
        ("long text (5 lines, then an ellipsis)", Some(C::Text { kind: K::Say, text: long.into() }), 8.0, BubbleState::Speaking),
        ("listening while the key is held (liquid bubble, simulated mic)", Some(C::Text { kind: K::Listening, text: "Listening\u{2026}".into() }), 6.0, BubbleState::Listening),
        ("the words it heard", Some(C::Text { kind: K::Heard, text: "open YouTube and search for cats".into() }), 3.5, BubbleState::Busy),
        ("progress line 1", Some(C::Text { kind: K::Progress, text: "Looking at the screen\u{2026}".into() }), 1.8, BubbleState::Busy),
        ("progress line 2 (updates in place)", Some(C::Text { kind: K::Progress, text: "Clicking the search box".into() }), 1.8, BubbleState::Busy),
        ("error", Some(C::Text { kind: K::Error, text: "I need a Gemini API key first. You can add it in Settings.".into() }), 4.5, BubbleState::Idle),
        ("permission with Ask once (click Allow or Deny)", Some(perm(1, Some("send in Gmail"), "Press \"Send message\" on Brian practice page (Chrome)?\nTo: test@example.com")), 25.0, BubbleState::Busy),
        ("permission, long text (the card grows)", Some(perm(2, None, "Press \"Send\" on Gmail (Chrome)?\nTo: sam@example.com, priya.natarajan@example.org\nAmount: $1,249.00")), 25.0, BubbleState::Busy),
        ("nothing: the box shrinks back into the bubble", None, 2.5, BubbleState::Idle),
    ];
    println!("Bubble demo: drag the bubble anywhere; the box follows. Right-click the bubble and choose Quit to end.");
    let t0 = Instant::now();
    let mut round = 0usize;
    'demo: loop {
        for (label, content, secs, state) in &steps {
            println!("[{:>3}s] {label}", t0.elapsed().as_secs());
            speech.set(content.clone());
            bubble.set_state(*state);
            let start = Instant::now();
            let mut life = content.as_ref().and_then(|c| match c {
                C::Text { kind: K::Say | K::Error | K::Heard, text } => Some(Life::new(text.chars().count(), false)),
                _ => None,
            });
            while start.elapsed().as_secs_f32() < *secs {
                let t = start.elapsed().as_secs_f32();
                if *state == BubbleState::Listening {
                    bubble.set_level(crate::liquid_preview::speech_level(t));
                }
                for e in bubble.poll() {
                    if matches!(e, BubbleEvent::Quit | BubbleEvent::Hide) {
                        break 'demo;
                    }
                }
                let mut next = false;
                for e in speech.poll() {
                    match e {
                        SpeechEvent::Allow(id) => {
                            println!("  Allow clicked (question {id})");
                            next = true;
                        }
                        SpeechEvent::Deny(id) => {
                            println!("  Deny clicked (question {id})");
                            next = true;
                        }
                        SpeechEvent::OpenSaved | SpeechEvent::ShowSaved => {}
                        SpeechEvent::Close => {
                            println!("  close clicked");
                            speech.set(None);
                        }
                    }
                }
                if let Some(l) = life.as_mut() {
                    if !l.tick(30.0, false, speech.hovered()) {
                        speech.set(None);
                        life = None;
                    }
                }
                if next {
                    break;
                }
                std::thread::sleep(Duration::from_millis(30));
            }
        }
        round += 1;
        if round >= 20 {
            break;
        }
    }
    speech.set(None);
    bubble.set_open(false);
    std::thread::sleep(Duration::from_millis(400));
    Ok(())
}

#[cfg(test)]
mod answer_tests {
    use super::*;

    const DESC: &str = "Press \"Send message\" on Brian practice page (Chrome)?\nTo: test@example.com";

    #[test]
    fn spoken_answers_to_a_waiting_question() {
        for t in ["allow", "okay, allow yourself", "yes", "Brian, allow", "go ahead", "send it", "yes, send it"] {
            assert_eq!(decide_answer(t, DESC), VoiceAnswer::Allow, "{t}");
        }
        for t in ["deny", "no", "no, don't", "nope", "cancel", "don't do that"] {
            assert_eq!(decide_answer(t, DESC), VoiceAnswer::Deny, "{t}");
        }
    }

    #[test]
    fn unclear_mixed_or_new_commands_never_allow_and_are_never_queued() {
        for t in [
            "",
            "hmm",
            "okay",
            "maybe",
            "open YouTube",
            "open youtube and then allow it",
            "scroll down a bit",
            "yes and also open gmail",
            "allow allow allow allow allow allow allow allow allow",
        ] {
            assert_eq!(decide_answer(t, DESC), VoiceAnswer::Retry, "{t}");
        }
        // a mixed answer never allows (the strict parser treats any negation as a no)
        assert_eq!(decide_answer("allow it but no wait", DESC), VoiceAnswer::Deny);
        // an action word that does not match the pending action does not allow it
        assert_eq!(decide_answer("yes, delete it", DESC), VoiceAnswer::Retry);
    }

    #[test]
    fn a_questions_choices_stay_readable_and_answerable() {
        struct Mono;
        impl crate::speech::Measure for Mono {
            fn width(&self, text: &str, size: f32) -> f32 {
                text.chars().count() as f32 * size * 0.55
            }
        }
        let choices: Vec<String> = ["Ivy", "Ivan", "Nook", "Guest", "Work", "Old laptop"].map(String::from).to_vec();
        let long = "Which of these profiles should I use for this? ".repeat(30);
        let c = Content::Text { kind: BoxKind::Question, text: question_text(&long, &choices, true, None) };
        for max_h in [300.0, 800.0] {
            let l = crate::speech::layout(&Mono, &c, max_h);
            let shown = l.runs.iter().map(|r| r.text.as_str()).collect::<Vec<_>>().join("\n");
            for (i, name) in choices.iter().enumerate() {
                assert!(shown.contains(&format!("{}. {name}", i + 1)), "{max_h}: {shown}");
            }
            assert!(shown.replace('\n', " ").contains("or its number") && l.h <= max_h, "{max_h}: {shown}");
        }
        for (said, i) in [("Ivan", 1), ("number 4", 3), ("the last one", 5)] {
            assert_eq!(crate::choice::classify(said, &choices), crate::choice::Reply::Choice(i), "{said}");
        }
        assert!(question_text("Go on?", &[], false, None).contains("Brian window"));
    }

    #[test]
    fn closing_a_permission_card_is_a_no_and_never_stays_stuck() {
        assert_eq!(close_outcome(Some(7)), CloseOutcome::Deny(7));
        assert_eq!(close_outcome(None), CloseOutcome::Dismiss);
        assert!(perm_visible(false, false, false), "main window visible");
        assert!(perm_visible(true, true, true), "bubble shows it");
        assert!(!perm_visible(true, true, false), "bubble not shown and window hidden: must reveal the window");
        assert!(!perm_visible(true, false, false));
    }

    #[test]
    fn only_the_user_asking_for_the_window_gives_it_the_focus() {
        for why in [Why::Launch, Why::Tray, Why::Bubble, Why::SecondLaunch] {
            assert!(may_activate(why), "{why:?}");
        }
        for why in [Why::Card, Why::Question, Why::JobStart, Why::JobEnd] {
            assert!(!may_activate(why), "{why:?}");
        }
    }

    #[test]
    fn busy_hint_uses_the_real_stop_key() {
        assert_eq!(busy_hint(&crate::hotkey::display_hotkey("Escape")), "Brian is busy. Press Esc to stop.");
    }

    #[test]
    fn hints_follow_the_chosen_key() {
        assert_eq!(perm_hint("F9"), "Hold F9 and say yes, allow it or deny");
        assert_eq!(perm_hint("Ctrl+Shift+F8"), "Hold Ctrl+Shift+F8 and say yes, allow it or deny");
        assert_eq!(view::talk_prompt("Numpad 5"), "Hold Numpad 5 and speak");
        assert_eq!(retry_line("F9"), "I didn't catch that. Allow or deny?");
    }

    #[test]
    fn progress_lines_are_short_and_skip_noise() {
        assert_eq!(progress_line("Capturing screen"), Some("Looking at the screen\u{2026}"));
        assert!(progress_line("Thinking (step 2/20)").is_some());
        assert!(progress_line("Idle").is_none());
        assert!(progress_line("Waiting for confirmation").is_none());
    }
}

/// One settings screen rendered offscreen (used by `--ui-preview` and the layout tests).
#[allow(clippy::too_many_arguments)]
fn render_settings(r: &mut crate::preview::Renderer, w: f32, h: f32, ppp: f32, sec: Section, pick: view::PickView, msg: Option<(bool, &str)>, label: &str) -> image::RgbaImage {
    let mut edit = Settings::default();
    edit.api_key = "preview-not-a-real-key".into();
    let (mut reduce, mut cursor, mut bub, mut show_key) = (false, true, true, false);
    let allowed = vec![crate::perms::Allowed { category: "send".into(), place: "mail.google.com".into(), command: String::new() }];
    let mut section = sec;
    let mem_view = view::MemView::default();
    let mut mem_ui = view::MemUi::default();
    let mut rules_ui = view::RulesUi::default();
    r.render(w, h, ppp, |ui| {
        egui::CentralPanel::default().frame(egui::Frame::new().fill(BG()).inner_margin(egui::Margin::same(MARGIN as i8))).show(ui, |ui| {
            let mut cx = SettingsCtx {
                edit: &mut edit,
                models: &["gemini-3.1-flash-lite".to_string()],
                mics: &["Microphone Array (Realtek)".to_string()],
                show_key: &mut show_key,
                testing: false,
                test_msg: Some((true, "Key works. 42 models found.")),
                live_mode: PermMode::Remember,
                allowed: &allowed,
                bypass_confirm: false,
                reduce_motion: &mut reduce,
                show_cursor: &mut cursor,
                bubble_on: &mut bub,
                talk_label: label,
                voice_reason: None, voice_note: None,
                pick,
                pick_msg: msg,
                mem: &mem_view,
                mem_ui: &mut mem_ui,
                rules_ui: &mut rules_ui,
                your_voice: &Default::default(),
            };
            view::settings_page(ui, &mut section, &mut cx);
        });
    })
}

#[cfg(test)]
mod layout_tests {
    use super::*;
    use view::PickView;

    /// Rightmost column (physical px) holding anything other than the page background, between the title and the footer.
    fn rightmost(img: &image::RgbaImage, ppp: f32) -> u32 {
        let b = crate::view::pal::BG();
        let bg = [b.r(), b.g(), b.b()];
        let (y0, y1) = ((64.0 * ppp) as u32, img.height() - (64.0 * ppp) as u32);
        let mut right = 0;
        for y in y0..y1 {
            for x in (0..img.width()).rev() {
                let p = img.get_pixel(x, y).0;
                if (p[0] as i32 - bg[0] as i32).abs() > 3 || (p[1] as i32 - bg[1] as i32).abs() > 3 || (p[2] as i32 - bg[2] as i32).abs() > 3 {
                    right = right.max(x);
                    break;
                }
            }
        }
        right
    }

    #[test]
    fn every_settings_section_stays_inside_the_right_margin() {
        let mut r = crate::preview::Renderer::new();
        let states: Vec<(PickView, Option<(bool, &str)>)> = vec![
            (PickView::Idle, None),
            (PickView::Capturing, Some((false, "Add another key."))),
            (PickView::Warn("Ctrl+Shift+Numpad 5"), None),
            (PickView::Idle, Some((false, "F10 is in use by another app, so Brian kept F9."))),
        ];
        for &ppp in &[1.0f32, 1.5] {
            for &w in &[560.0f32, 380.0] {
                for sec in Section::ALL {
                    for (pick, msg) in &states {
                        if sec != Section::General && *pick != PickView::Idle {
                            continue;
                        }
                        let img = render_settings(&mut r, w, 720.0, ppp, sec, *pick, *msg, "F9");
                        let limit = ((w - MARGIN) * ppp).round() as u32;
                        let right = rightmost(&img, ppp);
                        assert!(right <= limit + 1, "{sec:?} {pick:?} at {w} px, scale {ppp}: content reaches x={right}, limit {limit}");
                    }
                }
            }
        }
    }
}

/// The speech-end detector ends a recording only in hands-free mode; holding the key ends it on release.
pub fn vad_applies(hands_free: bool, vad_end_ms: u32) -> bool {
    hands_free && vad_end_ms > 0
}

#[cfg(test)]
mod vad_mode_tests {
    use super::vad_applies;
    #[test]
    fn hold_to_talk_never_auto_stops() {
        assert!(!vad_applies(false, 500), "holding the key: release ends it");
        assert!(vad_applies(true, 500));
        assert!(!vad_applies(true, 0), "0 turns it off");
    }
}

/// The new look in made-up states, light and dark, at 900x760 and a small size (and some at 150%), drawn without any window.
fn newlook(dir: &str, outputs: &mut Vec<String>) -> anyhow::Result<()> {
    use crate::home::{LastJob, Mark, Part};
    use crate::pages::Page;
    std::fs::create_dir_all(dir)?;
    let now = 1_798_100_000i64;
    let names = ["Gemini key", "Speech", "Microphone", "Hands-free", "File search", "Better memory", "Voice"];
    let parts = |marks: [Mark; 7]| -> Vec<Part> { marks.iter().enumerate().map(|(i, m)| Part { row: i, name: names[i], mark: *m, reason: if *m == Mark::Attention { "a file it needs is missing".into() } else { String::new() }, optional: i >= 4 }).collect() };
    use Mark::{Attention as A, NotChecked as C, NotSetUp as N, Working as W};
    let last = Some(LastJob { id: 3, command: "Move my three newest PDFs to Documents and tell me their names".into(), outcome: "Done".into(), when: "Today 14:05".into() });
    let fine = HomeData { parts: parts([W, W, W, W, W, N, W]), today: vec![style::Tone::Mint, style::Tone::Mint, style::Tone::Peach, style::Tone::Rose, style::Tone::Neutral, style::Tone::Mint], used: 37, limit: 500, local: false, voice_on: true, voice_ok: true, voice_name: "Heart (American)".into(), memory: Some(42), mode: "Ask once", mode_means: "Asks the first time for each kind of action", rules: 2, last: last.clone() };
    let problem = HomeData { parts: parts([W, A, W, N, W, N, N]), used: 431, voice_ok: false, voice_on: false, ..fine.clone() };
    let new = HomeData { parts: parts([C, C, C, C, N, N, N]), today: vec![], used: 0, memory: Some(0), rules: 0, last: None, voice_on: false, ..fine.clone() };
    let entry = |id: u64, ago: i64, command: &str, outcome: &str| crate::history::Entry { id, ts: now - ago, command: command.into(), app: "chrome.exe".into(), window: "Weather - Google Chrome".into(), outcome: outcome.into(), steps: 3, secs: 14, engine: "Gemini".into(), tokens: 5200, actions: vec!["Opened Chrome".into(), "Typed 'weather in London'".into(), "Pressed Enter".into()], device: String::new() };
    let hist = vec![
        entry(1, 3 * 86400, "Open the settings page", "Stopped"),
        entry(2, 86400 + 600, "Send the report to Sam", "Denied"),
        entry(3, 86400, "Play some calm music", "Failed"),
        entry(4, 4000, "Open Notepad and write a shopping list: milk, bread, eggs, coffee, apples, and remind me about the parcel that is due on Friday afternoon", "Done"),
        entry(5, 100, "Search the web for the weather in London tomorrow", "Done"),
    ];
    let shots = ["home-fine", "home-problem", "home-new", "home-job", "home-permission", "activity-closed", "activity-open", "activity-export", "activity-search", "activity-empty", "setup-fine", "setup-problem", "setup-keys-one", "setup-keys-three", "setup-keys-remove", "activity-saved", "first-run-key", "first-run-speech", "first-run-later", "first-run-ready", "settings-general", "settings-permissions"];
    for (theme, light) in [("light", true), ("dark", false)] {
        for (tag, w, h, ppp) in [("900x760", 900.0f32, 760.0f32, 1.0f32), ("small-420x560", 420.0, 560.0, 1.0), ("150-900x760", 900.0, 760.0, 1.5)] {
            for name in shots {
                // 150%: Home, Setup and the first run, light only
                if ppp != 1.0 && (!light || !["home", "setup", "first"].iter().any(|p| name.starts_with(p))) {
                    continue;
                }
                view::pal::set_light(light);
                let mut r = crate::preview::Renderer::new();
                view::apply_theme(&r.ctx);
                let mut act = activity::State::default();
                match name {
                    "activity-open" => {
                        act.open.insert(5);
                    }
                    "activity-export" => act.export_open = true,
                    "activity-search" => act.query = "notepad".into(),
                    _ => {}
                }
                let mut edit = Settings::default();
                edit.api_key = "preview-not-a-real-key".into();
                let (mut reduce, mut cursor, mut bub, mut show_key) = (false, true, true, false);
                let allowed = vec![crate::perms::Allowed { category: "send".into(), place: "mail.example.com".into(), command: String::new() }];
                let mem_view = view::MemView::default();
                let (mut mem_ui, mut rules_ui) = (view::MemUi::default(), view::RulesUi::default());
                let page = match name.split('-').next().unwrap_or("") {
                    "home" => Page::Home,
                    "activity" => Page::Activity,
                    "setup" => Page::Setup,
                    _ => Page::Settings,
                };
                let img = r.render(w, h, ppp, |root| {
                    if !name.starts_with("first-run") {
                        let collapsed = crate::nav::collapsed_for(w, false);
                        let sw = if collapsed { style::SIDEBAR_W_COLLAPSED } else { style::SIDEBAR_W };
                        side_panel(root, sw, page, collapsed, &sidebar_line(page, ("Gemini today: 37 / 500".to_string(), crate::pages::Level::Normal)));
                    }
                    page_area().show(root, |ui| match page {
                        _ if name.starts_with("first-run") => setup_screen::newlook_first_run(ui, name),
                        Page::Home => {
                            style::content(ui, |ui| {
                                let busy = matches!(name, "home-job" | "home-permission");
                                let data = match name {
                                    "home-problem" => &problem,
                                    "home-new" => &new,
                                    _ => &fine,
                                };
                                let rows = [
                                    ViewRow { kind: RowKind::Heard, text: "Send the report to Sam", detail: "", alpha: 1.0 },
                                    ViewRow { kind: RowKind::Ok, text: "Opened https://mail.example.com", detail: "412 ms", alpha: 1.0 },
                                    ViewRow { kind: RowKind::Ok, text: "Clicked \"Compose\"", detail: "96 ms", alpha: 1.0 },
                                ];
                                let (mut details, mut input, mut gear) = (false, String::new(), Rect::NOTHING);
                                let confirm = (name == "home-permission").then_some(ConfirmInfo { id: 1, desc: "Press \"Send\" on Gmail (Chrome)?\nTo: sam@example.com", remember: Some("send in Gmail"), hint: "Or hold F9 and say yes, allow it or deny." });
                                let mut v = MainView { data, live: false, face: None, state: Face::Idle, status: if busy { "Looking at the screen" } else { "Idle" }, ptt: "F9", slow_note: None, recording: false, busy, bypass: false, hotkey_err: None, waiting_answer: name == "home-permission", level: 0.0, say: None, confirm, rows: if busy { &rows } else { &[] }, details: &mut details, input: &mut input, gear_rect: &mut gear, reduce_motion: true, saved: None, standby: false };
                                crate::home::draw(ui, &mut v);
                            });
                        }
                        Page::Activity => {
                            let list: &[crate::history::Entry] = if name == "activity-empty" { &[] } else { &hist };
                            activity::draw(ui, list, &mut act, now, 0);
                            if name == "activity-saved" {
                                style::notice(ui.ctx(), true, "Saved Brian-activity-2026-12-24.docx in Documents", Some("Show in folder"));
                            }
                        }
                        Page::Setup => setup_screen::newlook_setup(ui, name),
                        _ => {
                            let mut section = if name == "settings-permissions" { Section::Permissions } else { Section::General };
                            let mut cx = SettingsCtx { edit: &mut edit, models: &[], mics: &["Microphone Array (Realtek)".to_string()], show_key: &mut show_key, testing: false, test_msg: None, live_mode: PermMode::Remember, allowed: &allowed, bypass_confirm: false, reduce_motion: &mut reduce, show_cursor: &mut cursor, bubble_on: &mut bub, talk_label: "F9", voice_reason: None, voice_note: None, pick: view::PickView::Idle, pick_msg: None, mem: &mem_view, mem_ui: &mut mem_ui, rules_ui: &mut rules_ui, your_voice: &Default::default() };
                            view::settings_page(ui, &mut section, &mut cx);
                        }
                    });
                });
                let p = format!("{dir}/{theme}-{tag}-{name}.png");
                img.save(&p)?;
                outputs.push(p);
            }
        }
    }
    view::pal::set_light(true);
    Ok(())
}

#[cfg(test)]
#[path = "ui_docs_pictures.rs"]
mod docs_pictures;

#[cfg(test)]
mod newlook_pictures {
    /// Run by hand: BRIAN_NEWLOOK_DIR=<folder> cargo test newlook_pictures -- --ignored
    #[test]
    #[ignore]
    fn newlook_pictures() {
        let dir = std::env::var("BRIAN_NEWLOOK_DIR").expect("BRIAN_NEWLOOK_DIR");
        super::newlook(&dir, &mut Vec::new()).unwrap();
    }
}

#[cfg(test)]
mod card_tests {
    use super::*;

    #[test]
    fn a_card_the_user_had_not_seen_can_only_be_denied() {
        assert_eq!(card_answer("allow", "Delete a file?", true), VoiceAnswer::Allow);
        assert_eq!(card_answer("allow", "Delete a file?", false), VoiceAnswer::Retry);
        assert_eq!(card_answer("deny", "Delete a file?", false), VoiceAnswer::Deny);
    }
}
