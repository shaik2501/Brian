//! The setup screen: one step at a time, each opened by the one before it passing its check. `SetupUi` and `Info` are
//! all the screen shows, so `draw` can also be rendered without a window from made-up states.
use super::*;
use crate::fetch::{self, FetchError};
use crate::settings::KeySource;
use crate::setup::{self, Component, KeyCheck, Marks, Step};
use crate::setup_record::{self as record, Record, State};
use crate::stt::CheckError;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

#[path = "first_run.rs"]
mod first_run;
#[path = "setup_page.rs"]
mod setup_page;
#[path = "key_list.rs"]
mod key_list;

const MIC_SECS: u64 = 6;
pub(super) const BUSY: &str = "Brian is working on a job. Wait for it to finish or press Stop, then change this.";

/// Everything the screen asks of the computer, so that tests can stand in for the parts that need one.
pub(super) struct Backend {
    mics: fn() -> Vec<String>,
    speech_check: fn(&Path, &Path, &str) -> Result<(), CheckError>,
    after_speech: fn(&Settings),
    vad_check: fn() -> Result<(), String>,
    transcribe: fn(&[u8], &Settings) -> Result<String, ()>,
    component: fn(&'static Component) -> &'static Component,
    nvidia: fn() -> bool,
    /// a wav that stands in for the microphone
    record_file: Option<PathBuf>,
    local_http: bool,
    memory: fn(&Settings) -> setup::MemoryCheck,
    /// the voice engine makes one word into memory; no sound
    voice_check: fn(&Settings) -> Result<(), String>,
    /// where the settings and the record are kept; None = beside brian.exe
    dir: Option<PathBuf>,
}

impl Default for Backend {
    fn default() -> Self {
        let test = test_instance();
        Backend {
            mics: audio::input_devices,
            speech_check: crate::stt::check,
            after_speech: crate::stt::restart,
            vad_check: || crate::vad::check().map_err(|e| e.to_string()),
            transcribe: |w, s| crate::blocking::block_on(crate::stt::transcribe(w, s)).map_err(|_| ()),
            component: |c| c,
            nvidia: || crate::stt::nvidia_listed(true),
            record_file: test.then(|| std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join("mic.wav")))).flatten(),
            local_http: test,
            memory: setup::check_memory_model,
            voice_check: |s| crate::tts::find(s).and_then(|p| crate::tts::check(&p, &s.voice_name)),
            dir: None,
        }
    }
}

impl Backend {
    fn record_dir(&self) -> PathBuf {
        self.dir.clone().unwrap_or_else(|| Settings::path().parent().map(Path::to_path_buf).unwrap_or_default())
    }
}

/// What the screen is shown with: the shared settings and whether a job is running.
pub(super) struct Env {
    pub(super) settings: Arc<RwLock<Settings>>,
    pub(super) ctx: egui::Context,
    pub(super) busy: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Fix {
    None,
    Runtime,
    MicPrivacy,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) enum Check {
    #[default]
    Idle,
    Busy(String),
    Passed(String),
    Failed(String, Fix),
    /// left for later: neither passed nor an error
    Later(String),
}

impl Check {
    fn passed(&self) -> bool {
        matches!(self, Check::Passed(_))
    }
    fn busy(&self) -> bool {
        matches!(self, Check::Busy(_))
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Download {
    name: String,
    done: u64,
    total: u64,
    left_secs: Option<u64>,
    unpacking: bool,
}

struct Job {
    step: Step,
    cancel: Arc<AtomicBool>,
    state: Arc<Mutex<Download>>,
}

enum Msg {
    Key(u32, KeyCheck, String),
    /// the check of one saved key
    KeyAt(u64, KeyCheck, bool),
    Local(Result<(), String>),
    Speech(Result<(String, String), CheckError>),
    Vad(Result<(), String>),
    Mic(Check, &'static str),
    Memory(setup::MemoryCheck),
    Voice(Result<(), String>),
    Installed(Step, Result<(), FetchError>),
    Folder(PathBuf),
}

#[derive(Default)]
pub(super) struct SetupUi {
    /// cards of the Setup page the user opened or closed against what they do by themselves
    flipped: std::collections::HashSet<usize>,
    /// the Voice card's button was pressed: the app opens Settings > Voice
    pub(super) want_voice: bool,
    /// the app opens the short guide: the setup was just finished, or "Guide" was pressed
    pub(super) want_guide: bool,
    /// that wish came from finishing the setup
    first_guide: bool,
    /// whether the step on screen had passed at the last frame
    was_done: Option<(Step, bool)>,
    backend: Arc<Backend>,
    /// the settings changed: the app has to take them over
    pub(super) saved: bool,
    pub(super) error: Option<String>,
    notice: Option<&'static str>,
    mics: Vec<String>,
    record: Record,
    /// the cheap looks of the Setup page, taken again after anything changes
    present: Option<[Option<bool>; 6]>,
    keys_ui: key_list::KeysUi,
    key_gen: u32,
    model_pick: Option<&'static str>,
    folder_pick: Option<PathBuf>,
    step: Step,
    entered: bool,
    /// shown again by someone who had already finished: it blocks nothing and can be closed
    pub(super) reopened: bool,
    /// moving on by itself past the steps that already pass, until one does not
    resume: bool,
    key: String,
    show_key: bool,
    local_open: bool,
    key_check: Check,
    speech: Check,
    mic: Check,
    vad: Check,
    memory: Check,
    search: Check,
    voice_busy: bool,
    speech_missing: Vec<&'static Component>,
    vad_missing: Vec<&'static Component>,
    job: Option<Job>,
    recording: Option<(Option<Recorder>, Instant)>,
    inbox: Arc<Mutex<Vec<Msg>>>,
}

/// What the screen needs to know from outside.
#[derive(Default)]
pub(super) struct Info {
    marks: Marks,
    reopened: bool,
    key_source: Option<KeySource>,
    current_model: String,
    english: bool,
    /// "Working. Checked ..." for the step shown, when there is something to say
    line: Option<Check>,
    rows: Vec<Row>,
    key_saved: bool,
    keys: Vec<crate::keys::KeyRow>,
    in_use: Option<String>,
    local_model: String,
    tools: String,
    everything: String,
    mics: Vec<String>,
    mic: String,
    talk_key: String,
    /// the last button of the setup opens the short guide
    guide_next: bool,
}

pub(super) struct Row {
    name: &'static str,
    state: State,
    checked: Option<String>,
}

enum Act {
    OpenVoice,
    Guide,
    Flip(usize),
    Open2(usize),
    CheckRow(usize),
    CheckAll,
    CancelKey,
    KeyAddOpen,
    KeyCheckOne(u64),
    KeyUse(u64),
    /// ask for a new name, or whether to remove; (None, None) closes the question
    KeyAsk(Option<(u64, String)>, Option<u64>),
    KeyRename(u64, String),
    KeyRemove(u64, Option<u64>),
    PickModel(&'static str),
    Go(Step),
    Later,
    Close,
    Finish,
    Open(&'static str),
    CheckKey,
    CheckLocal,
    Install,
    Cancel,
    Recheck,
    ChangeFolder,
    PickMic(String),
    TestMic,
    StopMic,
    CheckMemory,
    CheckSearch,
}

/// The record's word for a key check.
fn key_word(k: &KeyCheck) -> &'static str {
    match k {
        KeyCheck::Works => record::OK,
        KeyCheck::LimitReached => "limit",
        KeyCheck::Slow => "slow",
        KeyCheck::WrongKey => "wrong-key",
        KeyCheck::NoInternet => "no-internet",
        KeyCheck::NotAllowed => "not-allowed",
        KeyCheck::ModelUnavailable => "model",
        KeyCheck::Timeout => "timeout",
        KeyCheck::ServerBusy => "busy",
        KeyCheck::Other(_) => "error",
    }
}

fn mb(n: u64) -> u64 {
    (n + 500_000) / 1_000_000
}

fn progress_text(d: &Download) -> String {
    if d.unpacking {
        return format!("Unpacking {}", d.name);
    }
    let pct = if d.total > 0 { d.done * 100 / d.total } else { 0 };
    let left = match d.left_secs {
        Some(s) if s >= 90 => format!(", about {} min left", (s + 30) / 60),
        Some(s) => format!(", about {s} s left"),
        None => String::new(),
    };
    format!("{}: {} of {} MB ({pct}%){left}", d.name, mb(d.done), mb(d.total))
}

// ---------------------------------------------------------------- drawing

fn muted(ui: &mut egui::Ui, t: &str) {
    view::label_muted(ui, t);
}

fn text(ui: &mut egui::Ui, t: &str) {
    ui.add(egui::Label::new(t).wrap());
}

fn status(ui: &mut egui::Ui, c: &Check) {
    let (ic, col, t) = match c {
        Check::Idle => return,
        Check::Busy(t) => (view::Icon::Dots, MUTED(), t),
        Check::Passed(t) => (view::Icon::Check, SUCCESS(), t),
        Check::Failed(t, _) => (view::Icon::Warn, ERROR(), t),
        Check::Later(t) => (view::Icon::Dots, MUTED(), t),
    };
    ui.horizontal_top(|ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::new(18.0, 18.0), egui::Sense::hover());
        view::icon(ui.painter(), ic, r.center(), 8.0, col);
        ui.add(egui::Label::new(RichText::new(t).color(col)).wrap());
    });
}

fn small_button(ui: &mut egui::Ui, label: &str, enabled: bool) -> bool {
    view::button(ui, label, view::Btn::Secondary, None, enabled, None).clicked()
}

/// The line of step names; a finished step has a check mark and can be opened again.
fn steps_line(ui: &mut egui::Ui, step: Step, info: &Info, acts: &mut Vec<Act>) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
        for s in Step::ALL {
            let open = info.reopened || info.marks.can_open(s);
            let done = open && info.marks.passed[s.index()];
            let font = egui::FontId::proportional(13.5);
            let col = if s == step { TEXT() } else { MUTED() };
            let galley = ui.painter().layout_no_wrap(s.name().to_string(), font, col);
            let mark = if done { 18.0 } else { 0.0 };
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(galley.size().x + mark + 16.0, 28.0), if open { egui::Sense::click() } else { egui::Sense::hover() });
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, open, s.name()));
            let p = ui.painter();
            if s == step {
                p.rect_filled(rect, view::R_CTRL, TINT());
            } else if open && resp.hovered() {
                p.rect_filled(rect, view::R_CTRL, HOVER());
            }
            if resp.has_focus() {
                p.rect_stroke(rect, view::R_CTRL, egui::Stroke::new(2.0, ACCENT()), egui::StrokeKind::Inside);
            }
            if done {
                view::icon(p, view::Icon::Check, Pos2::new(rect.left() + 15.0, rect.center().y), 7.0, SUCCESS());
            }
            p.galley(Pos2::new(rect.left() + 8.0 + mark, rect.center().y - galley.size().y / 2.0), galley, col);
            if resp.clicked() {
                acts.push(Act::Go(s));
            }
        }
    });
}

fn download_list(ui: &mut egui::Ui, list: &[&Component], go: &str, info: &Info, busy: bool, acts: &mut Vec<Act>) {
    text(ui, "Install will download:");
    for c in list {
        text(ui, &format!("{}: {} MB from {}, {} licence", c.name, mb(c.size), c.from, c.licence));
    }
    ui.add_space(view::S1);
    muted(ui, &format!("Into the folder {}", info.tools));
    ui.horizontal_wrapped(|ui| {
        if view::button(ui, go, view::Btn::Primary, None, !busy, Some(96.0)).clicked() {
            acts.push(Act::Install);
        }
        if !info.reopened && small_button(ui, "Change folder", !busy) {
            acts.push(Act::ChangeFolder);
        }
    });
}

fn download_progress(ui: &mut egui::Ui, d: &Download, acts: &mut Vec<Act>) {
    let f = if d.total > 0 { (d.done as f32 / d.total as f32).clamp(0.0, 1.0) } else { 0.0 };
    crate::style::progress(ui, f, ACCENT());
    text(ui, &progress_text(d));
    if small_button(ui, "Cancel", !d.unpacking) {
        acts.push(Act::Cancel);
    }
}

/// An installable step (speech, hands-free): the downloads, their progress, and the check.
fn install_part(ui: &mut egui::Ui, s: &SetupUi, step: Step, missing: &[&Component], check: &Check, info: &Info, acts: &mut Vec<Act>) {
    let job = s.job.as_ref().filter(|j| j.step == step).map(|j| j.state.lock().unwrap().clone());
    if let Some(d) = job {
        download_progress(ui, &d, acts);
        return;
    }
    status(ui, check);
    if missing.is_empty() && *check == Check::Idle && small_button(ui, "Check again", true) {
        acts.push(Act::Recheck);
    }
    if !missing.is_empty() {
        let go = if matches!(check, Check::Failed(..)) { "Try again" } else { "Install" };
        download_list(ui, missing, go, info, s.job.is_some(), acts);
        return;
    }
    if let Check::Failed(_, fix) = check {
        ui.horizontal_wrapped(|ui| {
            if *fix == Fix::Runtime && small_button(ui, "Get the Microsoft runtime", true) {
                acts.push(Act::Open(setup::VC_URL));
            }
            if small_button(ui, "Check again", true) {
                acts.push(Act::Recheck);
            }
        });
    }
}

fn key_step(ui: &mut egui::Ui, s: &mut SetupUi, info: &Info, acts: &mut Vec<Act>) {
    text(ui, "Brian uses Google's Gemini to see your screen and decide what to do. You need your own key. It is free.");
    key_list::draw(ui, s, info, acts);
    if info.reopened {
        return;
    }
    ui.add_space(view::S2);
    if !s.local_open {
        if view::button(ui, "Use a local model instead", view::Btn::Quiet, None, true, None).clicked() {
            s.local_open = true;
        }
    } else {
        muted(ui, &format!("For strong computers only. Ollama must be running here and have the model {}.", info.local_model));
        if small_button(ui, "Check local model", !s.key_check.busy()) {
            acts.push(Act::CheckLocal);
        }
    }
}

/// "Show" beside a key field.
fn show_toggle(ui: &mut egui::Ui, on: &mut bool) {
    crate::style::toggle(ui, on, "Show", true);
    if ui.add(egui::Label::new("Show").sense(egui::Sense::click())).clicked() {
        *on = !*on;
    }
}

fn speech_choice(ui: &mut egui::Ui, s: &SetupUi, info: &Info, acts: &mut Vec<Act>) {
    let chosen = s.model_pick.map(|id| setup::component(id).file_name().to_string()).unwrap_or_else(|| info.current_model.clone());
    for (id, name) in [("model-turbo", "Accurate (large turbo)"), ("model-small", "Small and fast (small English)")] {
        let c = setup::component(id);
        if ui.radio(chosen.ends_with(c.file_name()), format!("{name}, {} MB", mb(c.size))).clicked() {
            acts.push(Act::PickModel(id));
        }
    }
    if !info.english {
        muted(ui, "Small and fast understands English only.");
    }
    muted(ui, "The speech program that works now stays in use until the new one passes.");
    let folder = s.folder_pick.as_ref().map_or_else(|| info.tools.clone(), |p| p.to_string_lossy().into_owned());
    muted(ui, &format!("Downloads go into {folder}"));
    if small_button(ui, "Change folder", s.job.is_none()) {
        acts.push(Act::ChangeFolder);
    }
}

/// `later`: draw "Do this later" beside the step's button.
fn mic_step(ui: &mut egui::Ui, s: &SetupUi, info: &Info, acts: &mut Vec<Act>, later: &mut bool) {
    text(ui, "Pick a microphone, press Test and say a few words. Brian shows what it heard. The recording stays on this computer and is thrown away.");
    if info.mics.is_empty() {
        status(ui, &Check::Failed("No microphone was found. Plug one in, or do this later and type your commands.".into(), Fix::None));
        ui.horizontal(|ui| {
            if small_button(ui, "Check again", true) {
                acts.push(Act::Recheck);
            }
            later_button(ui, later, acts);
        });
        return;
    }
    let cur = if info.mic.is_empty() { "Default microphone".to_string() } else { info.mic.clone() };
    let w = ui.available_width().min(380.0);
    egui::ComboBox::from_id_salt("setup_mic").width(w).truncate().selected_text(cur).show_ui(ui, |ui| {
        if ui.selectable_label(info.mic.is_empty(), "Default microphone").clicked() {
            acts.push(Act::PickMic(String::new()));
        }
        for m in &info.mics {
            if ui.selectable_label(info.mic == *m, m).clicked() {
                acts.push(Act::PickMic(m.clone()));
            }
        }
    });
    ui.horizontal(|ui| {
        if s.recording.is_some() {
            if view::button(ui, "Stop", view::Btn::Primary, Some(view::Icon::Square), true, Some(96.0)).clicked() {
                acts.push(Act::StopMic);
            }
        } else if view::button(ui, "Test", view::Btn::Primary, Some(view::Icon::Mic), !s.mic.busy(), Some(96.0)).clicked() {
            acts.push(Act::TestMic);
        }
        later_button(ui, later, acts);
    });
    status(ui, &s.mic);
    if let Check::Failed(_, Fix::MicPrivacy) = s.mic {
        if small_button(ui, "Open microphone settings", true) {
            acts.push(Act::Open("ms-settings:privacy-microphone"));
        }
    }
}

fn later_button(ui: &mut egui::Ui, later: &bool, acts: &mut Vec<Act>) {
    if *later && small_button(ui, "Do this later", true) {
        acts.push(Act::Later);
    }
}

fn extras_step(ui: &mut egui::Ui, s: &SetupUi, info: &Info, acts: &mut Vec<Act>) {
    text(ui, "These are optional. Brian works without them, and you can add them later.");
    ui.add_space(view::S2);
    ui.label(RichText::new("Faster file search").strong());
    muted(ui, &format!("Get the portable Everything and the ES command line tool, and put everything.exe and es.exe into {}", info.everything));
    ui.horizontal_wrapped(|ui| {
        if small_button(ui, "Open download page", true) {
            acts.push(Act::Open(setup::EVERYTHING_URL));
        }
        if small_button(ui, "Check file search", true) {
            acts.push(Act::CheckSearch);
        }
    });
    status(ui, &s.search);
    ui.add_space(view::S3);
    ui.label(RichText::new("Better memory").strong());
    muted(ui, "Install Ollama, then run this command in a terminal (about 620 MB):");
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(setup::PULL_COMMAND).monospace());
        if small_button(ui, "Copy command", true) {
            ui.ctx().copy_text(setup::PULL_COMMAND.to_string());
        }
    });
    ui.horizontal_wrapped(|ui| {
        if small_button(ui, "Open Ollama page", true) {
            acts.push(Act::Open(setup::OLLAMA_URL));
        }
        if small_button(ui, "Check memory", !s.memory.busy()) {
            acts.push(Act::CheckMemory);
        }
    });
    status(ui, &s.memory);
}

fn ready_step(ui: &mut egui::Ui, info: &Info) {
    for (step, what) in [(Step::Key, "Gemini key: Brian can see and act"), (Step::Speech, "Speech: what you say is turned into text here"), (Step::Mic, "Microphone: you can talk to Brian"), (Step::Vad, "Hands-free: you can start with \"Brian\"")] {
        let ok = info.marks.passed[step.index()];
        status(ui, &if ok { Check::Passed(what.to_string()) } else { Check::Later(format!("{}: Not set up", step.name())) });
    }
    ui.add_space(view::S3);
    text(ui, "Two things to try:");
    text(ui, "\"Open Notepad and write a shopping list: milk, bread, eggs.\"");
    text(ui, "\"Search the web for the weather in London tomorrow.\"");
    muted(ui, &format!("Type in the box on Home, or hold {} and speak.", info.talk_key));
}

fn heading(step: Step) -> &'static str {
    match step {
        Step::Key => "Add your Gemini key",
        Step::Speech => "Install speech recognition",
        Step::Mic => "Test your microphone",
        Step::Vad => "Hands-free listening",
        Step::Extras => "Extras",
        Step::Ready => "Brian is ready",
    }
}

fn content(ui: &mut egui::Ui, s: &mut SetupUi, info: &Info, step: Step, acts: &mut Vec<Act>) {
    match step {
        Step::Key => key_step(ui, s, info, acts),
        Step::Speech => {
            text(ui, "Brian turns your voice into text on this computer, with Whisper.");
            if info.reopened {
                speech_choice(ui, s, info, acts);
            }
            install_part(ui, s, step, &s.speech_missing, &s.speech, info, acts);
        }
        Step::Mic => mic_step(ui, s, info, acts, &mut false),
        Step::Vad => {
            text(ui, "Hands-free listening lets you say \"Brian\" instead of pressing a key. It needs a small voice detector.");
            install_part(ui, s, step, &s.vad_missing, &s.vad, info, acts);
        }
        Step::Extras => extras_step(ui, s, info, acts),
        Step::Ready => ready_step(ui, info),
    }
}

/// The first run as the column of steps; a step opened again from the Setup page on its own.
fn draw(ui: &mut egui::Ui, s: &mut SetupUi, info: &Info) -> Vec<Act> {
    if !s.reopened {
        return first_run::draw(ui, s, info);
    }
    let mut acts = Vec::new();
    // a short window gives its height to the step, not to the title
    let tall = ui.available_height() >= 520.0;
    if tall || s.reopened {
        ui.horizontal(|ui| {
            if tall {
                ui.label(RichText::new("Set up Brian").size(22.0).strong());
            }
            if s.reopened {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if view::button(ui, "Close", view::Btn::Secondary, None, true, None).clicked() {
                        acts.push(Act::Close);
                    }
                });
            }
        });
    }
    if let Some(n) = s.notice {
        status(ui, &Check::Failed(n.to_string(), Fix::None));
    }
    steps_line(ui, s.step, info, &mut acts);
    ui.separator();
    let step = s.step;
    let h = ui.available_height().max(100.0);
    ui.scope(|ui| {
        // a bar that stays in sight when there is more below
        ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
        egui::ScrollArea::vertical().id_salt(("setup", step.index())).max_height(h).auto_shrink([false, false]).show(ui, |ui| {
        ui.set_width(ui.available_width().min(560.0));
        ui.spacing_mut().item_spacing.y = view::S2;
        ui.label(RichText::new(heading(step)).size(17.0).strong());
        if let Some(l) = &info.line {
            status(ui, l);
        }
        content(ui, s, info, step, &mut acts);
    });
    });
    acts
}

// ---------------------------------------------------------------- doing

fn open(target: &str) {
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    unsafe {
        ShellExecuteW(None, w!("open"), &HSTRING::from(target), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

/// Windows' own folder chooser (on a thread of its own).
fn pick_folder() -> Option<PathBuf> {
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, SIGDN_FILESYSPATH};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        d.SetOptions(d.GetOptions().ok()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
        d.Show(main_window()).ok()?;
        let name = d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = name.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(name.0 as *const _));
        path
    }
}

/// Has Windows' privacy setting turned the microphone off for desktop apps?
fn mic_blocked() -> bool {
    use windows::core::{w, HSTRING};
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let base = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone";
    let denied = |root, key: &str| {
        let mut buf = [0u16; 16];
        let mut n = 32u32;
        let r = unsafe { RegGetValueW(root, &HSTRING::from(key), w!("Value"), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut n)) };
        r.is_ok() && String::from_utf16_lossy(&buf).trim_end_matches('\0') == "Deny"
    };
    denied(HKEY_CURRENT_USER, base) || denied(HKEY_LOCAL_MACHINE, base) || denied(HKEY_CURRENT_USER, &format!(r"{base}\NonPackaged"))
}

fn blocked_check() -> Check {
    Check::Failed("Windows is blocking the microphone. Turn on microphone access for desktop apps, then test again.".into(), Fix::MicPrivacy)
}

fn silent_check() -> Check {
    Check::Failed("I heard only silence. Check that the right microphone is picked and not muted, then speak right after pressing Test.".into(), Fix::None)
}

impl SetupUi {
    fn save_settings(&mut self, env: &Env, f: impl FnOnce(&mut Settings)) {
        // changed and saved under one lock: nothing done meanwhile (a key refused or removed) is undone
        let done = {
            let mut s = env.settings.write().unwrap();
            f(&mut s);
            match &self.backend.dir {
                Some(d) => toml::to_string_pretty(&*s).map_err(anyhow::Error::from).and_then(|t| Ok(std::fs::write(d.join("settings.toml"), t)?)),
                None => s.save(),
            }
        };
        if let Err(e) = done {
            self.error = Some(format!("Brian could not save its settings ({e}). Move Brian to a folder you can write to, not Program Files."));
        }
        self.saved = true;
        self.present = None;
    }

    fn note(&mut self, id: &str, result: &str) {
        let d = self.backend.record_dir();
        self.record.set(&d, id, result);
        self.present = None;
    }

    /// Changes wait while a job runs.
    fn refused(&mut self, env: &Env) -> bool {
        self.notice = env.busy.then_some(BUSY);
        env.busy
    }

    fn send(&self, env: &Env, work: impl FnOnce() -> Msg + Send + 'static) {
        let inbox = self.inbox.clone();
        let ctx = env.ctx.clone();
        std::thread::Builder::new()
            .name("brian-setup".into())
            .spawn(move || {
                let m = work();
                inbox.lock().unwrap().push(m);
                ctx.request_repaint();
            })
            .ok();
    }

    fn check_key(&mut self, env: &Env) {
        let s = env.settings.read().unwrap().clone();
        let typed = self.key.trim().to_string();
        if !typed.is_empty() && self.refused(env) {
            return;
        }
        let Some(key) = Some(typed.clone()).filter(|k| !k.is_empty()).or_else(|| s.resolve_api_key()) else {
            self.key_check = Check::Failed("No key is saved.".into(), Fix::None);
            return;
        };
        self.key_check = Check::Busy("Checking the key".into());
        self.key_gen += 1;
        let gen = self.key_gen;
        self.send(env, move || Msg::Key(gen, setup::check_key(&key, &s.model), typed));
    }

    /// The buttons of the key list; false when `a` is not one of them.
    fn key_act(&mut self, env: &Env, a: &Act) -> bool {
        match a {
            Act::KeyAddOpen => {
                self.keys_ui = key_list::KeysUi { adding: true, ..Default::default() };
                self.key.clear();
                self.key_check = Check::Idle;
            }
            Act::CancelKey => {
                self.keys_ui = Default::default();
                self.key.clear();
                self.key_check = Check::Idle;
                self.key_gen += 1;
            }
            Act::KeyAsk(rename, remove) => {
                self.keys_ui.renaming = rename.clone();
                self.keys_ui.removing = *remove;
                self.keys_ui.said = None;
            }
            Act::KeyCheckOne(id) => {
                let s = env.settings.read().unwrap().clone();
                if let Some(key) = crate::keys::value(&s, *id) {
                    let id = *id;
                    self.keys_ui.said = Some((id, Check::Busy("Checking the key".into())));
                    self.send(env, move || Msg::KeyAt(id, setup::check_key(&key, &s.model), false));
                }
            }
            Act::KeyRename(id, name) => {
                let mut r = Ok(());
                self.save_settings(env, |s| r = crate::keys::rename(s, *id, name));
                match r {
                    Ok(()) => self.keys_ui.renaming = None,
                    Err(e) => self.keys_ui.said = Some((*id, Check::Failed(e, Fix::None))),
                }
            }
            Act::KeyUse(id) if !self.refused(env) => {
                let settings = env.settings.read().unwrap().clone();
                let refused = crate::keys::rows(&settings).iter().any(|k| k.id == *id && k.state == crate::keys::KeyState::Refused);
                match crate::keys::value(&settings, *id).filter(|_| refused) {
                    Some(key) => {
                        let id = *id;
                        self.keys_ui.said = Some((id, Check::Busy("Checking the key".into())));
                        self.send(env, move || Msg::KeyAt(id, setup::check_key(&key, &settings.model), true));
                    }
                    None => self.switch_key(env, *id, None),
                }
            }
            Act::KeyRemove(gone, Some(next)) if !self.refused(env) => self.switch_key(env, *next, Some(*gone)),
            Act::KeyRemove(id, None) if !self.refused(env) => {
                let mut r = Ok(());
                self.save_settings(env, |s| r = crate::keys::remove(s, *id, None));
                self.keys_ui = Default::default();
                if let Err(e) = r {
                    self.keys_ui.said = Some((*id, Check::Failed(e, Fix::None)));
                }
            }
            Act::KeyUse(_) | Act::KeyRemove(..) => {}
            _ => return false,
        }
        true
    }

    /// Make `id` the key in use, removing `remove` with it if asked.
    fn switch_key(&mut self, env: &Env, id: u64, remove: Option<u64>) {
        let mut r = Ok(());
        let mut state = None;
        self.save_settings(env, |s| {
            r = match remove {
                Some(gone) => crate::keys::remove(s, gone, Some(id)),
                None => crate::keys::use_key(s, id),
            };
            state = crate::keys::rows(s).into_iter().find(|k| k.in_use).map(|k| k.state);
        });
        self.keys_ui = Default::default();
        self.key_check = Check::Idle;
        match r {
            // what is known about the key now in use, never what was known about the last one
            Ok(()) => match state {
                Some(crate::keys::KeyState::Works) => self.note("key", record::OK),
                Some(crate::keys::KeyState::Refused) => self.note("key", "wrong-key"),
                _ => {
                    let d = self.backend.record_dir();
                    self.record.forget(&d, "key");
                }
            },
            Err(e) => self.keys_ui.said = Some((id, Check::Failed(e, Fix::None))),
        }
    }

    fn check_local(&mut self, env: &Env) {
        if self.refused(env) {
            return;
        }
        let model = env.settings.read().unwrap().local_model.clone();
        self.key_check = Check::Busy("Asking Ollama".into());
        self.send(env, move || {
            let ok = crate::blocking::block_on(crate::local::model_installed(&model));
            Msg::Local(if ok { Ok(()) } else { Err(format!("Ollama does not answer on this computer, or does not have the model {model}.")) })
        });
    }

    /// The speech plan with what the user picked on a reopened step (kept apart from what works now).
    fn plan(&self, env: &Env) -> (Settings, setup::SpeechPlan) {
        let mut s = env.settings.read().unwrap().clone();
        let mut tools = setup::tools_dir(&s);
        if let Some(f) = &self.folder_pick {
            tools = f.clone();
            s.whisper_dir = tools.join("whisper").to_string_lossy().into_owned();
        }
        let mut plan = setup::speech_plan_with(&s, &tools, (self.backend.nvidia)(), self.model_pick);
        plan.missing = plan.missing.into_iter().map(self.backend.component).collect();
        (s, plan)
    }

    fn check_speech(&mut self, env: &Env) {
        let (s, plan) = self.plan(env);
        self.speech_missing = plan.missing.clone();
        if !plan.missing.is_empty() {
            return;
        }
        self.speech = Check::Busy("Starting the speech program and sending it a test recording. This can take a minute.".into());
        let check = self.backend.speech_check;
        self.send(env, move || {
            let r = check(&plan.dir, &plan.model, &s.whisper_language);
            Msg::Speech(r.map(|_| (plan.dir.to_string_lossy().into_owned(), plan.model_setting())))
        });
    }

    fn check_vad(&mut self, env: &Env) {
        self.vad_missing = setup::vad_missing().into_iter().map(self.backend.component).collect();
        if !self.vad_missing.is_empty() {
            return;
        }
        self.vad = Check::Busy("Loading the voice detector".into());
        let check = self.backend.vad_check;
        self.send(env, move || Msg::Vad(check()));
    }

    fn check_search(&mut self) {
        let ok = crate::everything::available();
        self.search = if ok { Check::Passed("File search is installed.".into()) } else { Check::Failed("everything.exe and es.exe are not both in that folder.".into(), Fix::None) };
        self.note("search", if ok { record::OK } else { "missing" });
    }

    fn check_memory(&mut self, env: &Env) {
        let s = env.settings.read().unwrap().clone();
        let busy = if crate::net::nothing_listening(11434) { "Starting Ollama. This can take a minute." } else { "Asking Ollama" };
        self.memory = Check::Busy(busy.into());
        let check = self.backend.memory;
        self.send(env, move || Msg::Memory(check(&s)));
    }

    /// Only on "Check all" or the voice's own button: it loads the voice engine.
    fn check_voice(&mut self, env: &Env) {
        let s = env.settings.read().unwrap().clone();
        if self.voice_busy || !s.speak_replies || crate::tts::find(&s).is_err() {
            return;
        }
        self.voice_busy = true;
        let check = self.backend.voice_check;
        self.send(env, move || Msg::Voice(check(&s)));
    }

    /// First time the screen is shown: in the first run, run the checks, so that a half-done setup carries on where
    /// it was. A step opened again only looks, and checks on a click.
    fn enter(&mut self, env: &Env) {
        self.entered = true;
        self.mics = (self.backend.mics)();
        self.record = Record::load(&self.backend.record_dir());
        let s = env.settings.read().unwrap().clone();
        if self.reopened {
            self.speech_missing = self.plan(env).1.missing;
            self.vad_missing = setup::vad_missing().into_iter().map(self.backend.component).collect();
            return;
        }
        self.resume = true;
        if s.vision_engine == "local" {
            self.check_local(env);
        } else if s.resolve_api_key().is_some() {
            self.check_key(env);
        }
        self.check_speech(env);
        self.check_vad(env);
        if s.setup_mic_ok && !self.mics.is_empty() {
            self.mic = Check::Passed("The microphone was tested before.".into());
        }
        if crate::everything::available() {
            self.check_search();
        }
    }

    /// Open one step of a finished setup; it blocks nothing and can be closed.
    pub(super) fn open_step(&mut self, step: Step) {
        self.close();
        self.reopened = true;
        self.step = step;
    }

    fn close(&mut self) {
        if let Some(j) = &self.job {
            j.cancel.store(true, Ordering::SeqCst);
        }
        *self = SetupUi { backend: self.backend.clone(), saved: self.saved, error: self.error.take(), ..Default::default() };
    }

    /// The Setup entry of the sidebar was pressed: show the list, looking again.
    pub(super) fn open_page(&mut self) {
        if self.reopened {
            self.close();
        } else {
            self.present = None;
        }
    }

    pub(super) fn is_open(&self) -> bool {
        self.reopened
    }

    fn marks(&self, env: &Env) -> Marks {
        self.marks_with(&env.settings.read().unwrap())
    }

    fn marks_with(&self, settings: &Settings) -> Marks {
        let later = &settings.setup_later;
        let u = self;
        let mut m = Marks::default();
        for (step, c) in [(Step::Key, &u.key_check), (Step::Speech, &u.speech), (Step::Mic, &u.mic), (Step::Vad, &u.vad)] {
            m.passed[step.index()] = c.passed();
            m.later[step.index()] = step.id().is_some_and(|id| later.iter().any(|l| l == id));
        }
        m
    }

    fn passed_step(&mut self, env: &Env, step: Step) {
        let Some(id) = step.id() else { return };
        if env.settings.read().unwrap().setup_later.iter().any(|l| l == id) {
            self.save_settings(env, |s| s.setup_later.retain(|l| l != id));
        }
    }

    /// Results from the checks and downloads; the app calls this every tick, whatever page is shown.
    pub(super) fn pump(&mut self, env: &Env) {
        let msgs: Vec<Msg> = std::mem::take(&mut *self.inbox.lock().unwrap());
        for m in msgs {
            match m {
                Msg::Key(gen, k, typed) => {
                    if gen != self.key_gen {
                        continue; // cancelled
                    }
                    self.key_check = if k.passed() { Check::Passed(k.message()) } else { Check::Failed(k.message(), Fix::None) };
                    // a new key that fails says nothing about the one in use
                    if typed.is_empty() || k.passed() {
                        self.note("key", key_word(&k));
                    }
                    let local = env.settings.read().unwrap().vision_engine == "local";
                    let now = crate::memory::Now::system().unix;
                    if typed.is_empty() {
                        // the key in use was checked
                        let saved = !env.settings.read().unwrap().api_key.is_empty();
                        if saved {
                            self.save_settings(env, |s| {
                                crate::keys::normalize(s);
                                let id = s.key_id;
                                crate::keys::record_check(s, id, &k, now);
                                if k.passed() && local {
                                    s.vision_engine = "gemini".into();
                                }
                            });
                        } else if k.passed() && local {
                            self.save_settings(env, |s| s.vision_engine = "gemini".into());
                        }
                    } else if k.passed() {
                        // only a key that passed is kept
                        let name = self.keys_ui.name.clone();
                        // in the first run the key just typed is the one to use
                        let first_run = !env.settings.read().unwrap().onboarded;
                        self.save_settings(env, |s| {
                            crate::keys::normalize(s);
                            let id = match crate::keys::add(s, &name, &typed) {
                                Ok(id) => Some(id),
                                Err(_) => s.keys.iter().find(|x| x.key.0 == typed).map(|x| x.id),
                            };
                            if let Some(id) = id {
                                crate::keys::record_check(s, id, &k, now);
                                if first_run {
                                    let _ = crate::keys::use_key(s, id);
                                }
                            }
                            if s.vision_engine == "local" {
                                s.vision_engine = "gemini".into();
                            }
                        });
                        self.key.clear();
                        self.keys_ui = Default::default();
                    }
                }
                Msg::KeyAt(id, k, then_use) => {
                    let now = crate::memory::Now::system().unix;
                    let mut in_use = false;
                    self.save_settings(env, |s| {
                        crate::keys::record_check(s, id, &k, now);
                        in_use = s.key_id == id;
                    });
                    let said = if k.passed() { Check::Passed(k.message()) } else { Check::Failed(k.message(), Fix::None) };
                    if in_use {
                        self.note("key", key_word(&k));
                        self.key_check = said.clone();
                    }
                    self.keys_ui.said = Some((id, said.clone()));
                    // "Use this key" on a refused one: only now that it passes
                    if then_use && k.passed() && !self.refused(env) {
                        self.switch_key(env, id, None);
                        self.keys_ui.said = Some((id, said));
                    }
                }
                Msg::Local(Ok(())) => {
                    self.key_check = Check::Passed("The local model is ready.".into());
                    self.note("key", record::OK);
                    self.save_settings(env, |s| s.vision_engine = "local".into());
                }
                Msg::Local(Err(e)) => self.key_check = Check::Failed(e, Fix::None),
                Msg::Speech(Ok((dir, model))) => {
                    self.speech = Check::Passed("Speech recognition works.".into());
                    self.note("speech", record::OK);
                    self.model_pick = None;
                    self.folder_pick = None;
                    let (first, changed) = {
                        let s = env.settings.read().unwrap();
                        (!s.onboarded, s.whisper_dir != dir || s.whisper_model != model)
                    };
                    // a mere "Check again" of what is in use changes nothing
                    if first || changed {
                        self.save_settings(env, |s| {
                            s.whisper_dir = dir;
                            s.whisper_model = model;
                            s.stt = "whisper".into();
                        });
                        (self.backend.after_speech)(&env.settings.read().unwrap().clone());
                    }
                    self.passed_step(env, Step::Speech);
                }
                Msg::Speech(Err(e)) => {
                    self.note("speech", match e {
                        CheckError::Missing => "missing",
                        CheckError::NeedsRuntime => "runtime",
                        CheckError::Stopped => "stopped",
                        CheckError::NoAnswer => "no-answer",
                    });
                    self.speech = Check::Failed(e.to_string(), if e == CheckError::NeedsRuntime { Fix::Runtime } else { Fix::None });
                }
                Msg::Vad(Ok(())) => {
                    self.vad = Check::Passed("Hands-free listening works.".into());
                    self.note("hands-free", record::OK);
                    self.passed_step(env, Step::Vad);
                }
                Msg::Vad(Err(e)) => {
                    self.note("hands-free", "load-failed");
                    crate::runlog::line(&format!("setup: voice detector did not load: {}", crate::runlog::sanitize(&e)));
                    self.vad = Check::Failed("The voice detector did not load. Usually Windows is missing the Microsoft Visual C++ runtime.".into(), Fix::Runtime);
                }
                Msg::Mic(c, result) => {
                    let ok = c.passed();
                    self.mic = c;
                    self.note("microphone", result);
                    if ok {
                        self.save_settings(env, |s| s.setup_mic_ok = true);
                        self.passed_step(env, Step::Mic);
                    }
                }
                Msg::Memory(r) => {
                    use setup::MemoryCheck as M;
                    // someone who had it working, or nearly, is told what broke; anyone else just has not set it up
                    let had = self.record.get("memory").is_some_and(|e| matches!(e.result.as_str(), record::OK | "not-installed" | "no-model"));
                    self.note("memory", match r {
                        M::Ready => record::OK,
                        M::NotInstalled | M::ModelMissing if !had => "not-set-up",
                        M::NotInstalled => "not-installed",
                        M::ModelMissing => "no-model",
                        M::DidNotStart => "not-started",
                        M::NoAnswer => "not-answering",
                    });
                    self.memory = match r {
                        M::Ready => Check::Passed(r.message()),
                        M::NotInstalled | M::ModelMissing => Check::Later(r.message()),
                        _ => Check::Failed(r.message(), Fix::None),
                    }
                }
                Msg::Voice(r) => {
                    self.voice_busy = false;
                    if let Err(e) = &r {
                        crate::runlog::line(&format!("setup: the voice check failed: {}", crate::runlog::sanitize(e)));
                    }
                    self.note("voice", if r.is_ok() { record::OK } else { "voice-failed" });
                }
                Msg::Installed(step, r) => {
                    self.job = None;
                    match r {
                        Ok(()) if step == Step::Speech => self.check_speech(env),
                        Ok(()) => self.check_vad(env),
                        Err(e) => {
                            let c = Check::Failed(e.to_string(), Fix::None);
                            if step == Step::Speech {
                                self.speech_missing = self.plan(env).1.missing;
                                self.speech = c;
                            } else {
                                self.vad_missing = setup::vad_missing().into_iter().map(self.backend.component).collect();
                                self.vad = c;
                            }
                        }
                    }
                }
                Msg::Folder(p) => {
                    if self.reopened {
                        // used for this step only; nothing is saved until the check passes there
                        self.folder_pick = Some(p);
                    } else {
                        self.save_settings(env, |s| s.tools_dir = p.to_string_lossy().into_owned());
                    }
                    self.speech = Check::Idle;
                    self.vad = Check::Idle;
                    self.check_speech(env);
                    if !self.reopened {
                        self.check_vad(env);
                    }
                }
            }
        }
    }

    fn install(&mut self, env: &Env) {
        if self.job.is_some() || self.refused(env) {
            return;
        }
        let step = self.step;
        let list = match step {
            Step::Speech => self.speech_missing.clone(),
            Step::Vad => self.vad_missing.clone(),
            _ => return,
        };
        if list.is_empty() {
            return;
        }
        let tools = self.folder_pick.clone().filter(|_| step == Step::Speech).unwrap_or_else(|| setup::tools_dir(&env.settings.read().unwrap()));
        let cancel = Arc::new(AtomicBool::new(false));
        let total: u64 = list.iter().map(|c| c.size).sum();
        let state = Arc::new(Mutex::new(Download { name: list[0].name.to_string(), total, ..Default::default() }));
        self.job = Some(Job { step, cancel: cancel.clone(), state: state.clone() });
        if step == Step::Speech {
            self.speech = Check::Idle;
        } else {
            self.vad = Check::Idle;
        }
        let ctx = env.ctx.clone();
        let local_http = self.backend.local_http;
        self.send(env, move || {
            let mut before = 0;
            let started = Instant::now();
            // bytes that were already on disk do not count towards the speed
            let mut base = None;
            let mut r = Ok(());
            for c in list {
                {
                    let mut d = state.lock().unwrap();
                    d.name = c.name.to_string();
                    d.unpacking = false;
                }
                r = fetch::install(
                    c,
                    &tools,
                    local_http,
                    &cancel,
                    &mut |n| {
                        let done = before + n;
                        let from = *base.get_or_insert(done);
                        let secs = started.elapsed().as_secs_f64();
                        let mut d = state.lock().unwrap();
                        d.done = done;
                        d.left_secs = (secs > 3.0 && done > from).then(|| ((total - done.min(total)) as f64 / ((done - from) as f64 / secs)) as u64);
                        drop(d);
                        ctx.request_repaint_after(Duration::from_millis(200));
                    },
                    &mut || {
                        state.lock().unwrap().unpacking = true;
                        ctx.request_repaint();
                    },
                );
                if r.is_err() {
                    break;
                }
                before += c.size;
            }
            Msg::Installed(step, r)
        });
    }

    /// The setup's microphone test is recording.
    pub(super) fn mic_recording(&self) -> bool {
        self.recording.is_some()
    }

    fn test_mic(&mut self, env: &Env) {
        crate::tts::stop_all(); // the test must hear the user, not Brian
        let speech_works = self.speech.passed() || (self.reopened && self.speech_missing.is_empty());
        if !speech_works {
            self.mic = Check::Failed("The test needs speech recognition. Finish the Speech step first, or do this later.".into(), Fix::None);
            return;
        }
        // a test never opens the real microphone: a wav file stands in
        let rec = if self.backend.record_file.is_some() {
            None
        } else {
            match Recorder::start(&env.settings.read().unwrap().mic_device) {
                Ok(r) => Some(r),
                Err(_) => {
                    let blocked = mic_blocked();
                    self.mic = if blocked { blocked_check() } else { Check::Failed("The microphone could not be opened. Pick another one and try again.".into(), Fix::None) };
                    self.note("microphone", if blocked { "blocked" } else { "no-microphone" });
                    return;
                }
            }
        };
        self.recording = Some((rec, Instant::now()));
        self.mic = Check::Busy("Listening. Say a few words, then press Stop.".into());
    }

    /// The recording goes to the Whisper on this computer only; neither it nor the words are saved or logged.
    fn stop_mic(&mut self, env: &Env) {
        let Some((rec, _)) = self.recording.take() else { return };
        let s = env.settings.read().unwrap().clone();
        self.mic = Check::Busy("Working out what you said".into());
        let (file, transcribe) = (self.backend.record_file.clone(), self.backend.transcribe);
        self.send(env, move || {
            let wav = match rec {
                Some(r) => {
                    let (wav, stats) = r.stop_quiet();
                    wav.ok().filter(|_| stats.peak_db > -55.0)
                }
                None => file.and_then(|p| std::fs::read(p).ok()),
            };
            let silent = || Msg::Mic(silent_check(), "silence");
            match wav {
                None if mic_blocked() => Msg::Mic(blocked_check(), "blocked"),
                None => silent(),
                Some(w) => match transcribe(&w, &s) {
                    Ok(t) if !t.trim().is_empty() => Msg::Mic(Check::Passed(format!("I heard: \"{}\"", t.trim())), record::OK),
                    Ok(_) => silent(),
                    Err(()) => Msg::Mic(Check::Failed("Speech recognition did not answer. Try again in a moment.".into(), Fix::None), "no-answer"),
                },
            }
        });
    }

    fn look(&self, env: &Env) -> [Option<bool>; 6] {
        let s = env.settings.read().unwrap().clone();
        look_now(&s, !self.mics.is_empty(), (self.backend.nvidia)())
    }

    fn rows(&mut self, env: &Env) -> Vec<Row> {
        let present = match self.present {
            Some(p) => p,
            None => {
                let p = self.look(env);
                self.present = Some(p);
                p
            }
        };
        let s = env.settings.read().unwrap();
        rows_of(&self.record, present, &s)
    }

    /// Home's list: the record and the cheap looks only. Nothing is started, sent or recorded.
    pub(super) fn home_parts(&self, s: &Settings, mics: &[String]) -> Vec<crate::home::Part> {
        let record = Record::load(&self.backend.record_dir());
        setup_page::parts(&rows_of(&record, look_now(s, !mics.is_empty(), (self.backend.nvidia)()), s))
    }

    /// Open one part's card on the Setup page (usize::MAX: just the page).
    pub(super) fn show_part(&mut self, i: usize, s: &Settings, mics: &[String]) {
        self.open_page();
        self.flipped.clear();
        if self.home_parts(s, mics).iter().any(|p| p.row == i && p.mark != crate::home::Mark::Attention) {
            self.flipped.insert(i);
        }
    }

    /// The result line of a finished step that is opened again.
    fn line(&self, env: &Env) -> Option<Check> {
        let id = self.step.id().or((self.step == Step::Key).then_some("key"))?;
        let later = env.settings.read().unwrap().setup_later.iter().any(|l| l == id);
        match self.record.get(id) {
            Some(e) if e.result == record::OK => Some(Check::Later(format!("Worked when checked {}", e.at))),
            Some(e) if record::passed(&e.result) => Some(Check::Later(format!("Worked when checked {}, but {}", e.at, record::reason(&e.result)))),
            Some(e) if e.result == "not-set-up" => Some(Check::Later("Not set up".into())),
            Some(e) => Some(Check::Later(format!("Needed attention when checked {}: {}", e.at, record::reason(&e.result)))),
            None if later => Some(Check::Later("Not set up".into())),
            None => None,
        }
    }

    fn info(&self, env: &Env) -> Info {
        let line = self.line(env);
        let s = env.settings.read().unwrap();
        let tools = setup::tools_dir(&s);
        Info {
            marks: self.marks_with(&s),
            reopened: self.reopened,
            key_source: s.key_source(),
            current_model: s.whisper_model.clone(),
            english: matches!(s.whisper_language.trim(), "" | "en"),
            line,
            rows: Vec::new(),
            key_saved: s.resolve_api_key().is_some(),
            keys: crate::keys::rows(&s),
            in_use: crate::keys::in_use_line(&s).map(|l| format!("Key in use: {l}")),
            local_model: s.local_model.clone(),
            everything: crate::everything::dir().to_string_lossy().into_owned(),
            tools: tools.to_string_lossy().into_owned(),
            mics: self.mics.clone(),
            mic: s.mic_device.clone(),
            talk_key: crate::hotkey::display_hotkey(&s.push_to_talk),
            guide_next: !guide::seen(&self.backend.record_dir()),
        }
    }

    /// The guide wanted now is the one after finishing the setup, not one asked for again.
    pub(super) fn finished_now(&mut self) -> bool {
        std::mem::take(&mut self.first_guide)
    }

    pub(super) fn marker_dir(&self) -> PathBuf {
        self.backend.record_dir()
    }

    /// The guide's looks at this computer: files and the device list only.
    pub(super) fn machine(&self, s: &Settings) -> guide::Machine {
        let tools = setup::tools_dir(s);
        let nvidia = (self.backend.nvidia)();
        let plan = setup::speech_plan(s, &tools, nvidia);
        guide::Machine {
            nvidia,
            speech: plan.missing.is_empty(),
            speech_on_card: crate::stt::find_server(&plan.dir).is_some_and(|exe| exe.with_file_name("ggml-cuda.dll").is_file()),
            voice_detector: setup::vad_missing().is_empty(),
            search: crate::everything::available(),
        }
    }

    /// The Setup page of a finished setup.
    pub(super) fn overview(&mut self, ui: &mut egui::Ui, env: &Env) {
        if !self.entered {
            // only cheap looks here: the key check and the microphone test run on a click
            self.entered = true;
            self.mics = (self.backend.mics)();
            self.record = Record::load(&self.backend.record_dir());
            self.present = None;
        }
        self.pump(env);
        let rows = self.rows(env);
        let info = {
            let s = env.settings.read().unwrap();
            Info { rows, keys: crate::keys::rows(&s), in_use: crate::keys::in_use_line(&s).map(|l| format!("Key in use: {l}")), key_saved: s.resolve_api_key().is_some(), reopened: true, ..Default::default() }
        };
        for a in setup_page::draw(ui, self, &info) {
            if self.key_act(env, &a) {
                continue;
            }
            match a {
                Act::CheckKey => self.check_key(env),
                Act::Flip(i) => {
                    if !self.flipped.remove(&i) {
                        self.flipped.insert(i);
                    }
                }
                Act::OpenVoice => self.want_voice = true,
                Act::Guide => {
                    self.first_guide = false;
                    self.want_guide = true;
                }
                Act::Open2(i) => self.open_step(row_step(i)),
                Act::CheckRow(i) => self.check_row(env, i),
                Act::Open(t) => open(t),
                Act::CheckAll => {
                    for i in [0, 1, 3, 4, 5, setup_page::VOICE_ROW] {
                        self.check_row(env, i);
                    }
                }
                _ => {}
            }
        }
    }

    fn check_row(&mut self, env: &Env, i: usize) {
        match i {
            0 if env.settings.read().unwrap().vision_engine == "local" => self.check_local(env),
            0 => {
                self.key.clear();
                self.check_key(env);
            }
            1 => {
                self.check_speech(env);
                if !self.speech_missing.is_empty() {
                    self.note("speech", "missing");
                }
            }
            3 => {
                self.check_vad(env);
                if !self.vad_missing.is_empty() {
                    self.note("hands-free", "missing");
                }
            }
            4 => self.check_search(),
            5 => self.check_memory(env),
            setup_page::VOICE_ROW => self.check_voice(env),
            _ => {}
        }
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui, env: &Env) {
        if !self.entered {
            self.enter(env);
        }
        self.pump(env);
        if let Some((_, at)) = &self.recording {
            ui.ctx().request_repaint_after(Duration::from_millis(200));
            if at.elapsed() > Duration::from_secs(MIC_SECS) {
                self.stop_mic(env);
            }
        }
        if self.resume {
            let marks = self.marks(env);
            let busy = match self.step {
                Step::Key => self.key_check.busy(),
                Step::Speech => self.speech.busy(),
                Step::Vad => self.vad.busy(),
                _ => false,
            };
            if marks.done(self.step) && self.step.index() < Step::Extras.index() {
                self.step = Step::ALL[self.step.index() + 1];
                ui.ctx().request_repaint();
            } else if !busy {
                self.resume = false;
            }
        }
        // a step that just passed its check folds up and the next one opens
        if !self.reopened {
            let done = self.marks(env).done(self.step);
            if self.was_done == Some((self.step, false)) && done && self.step.index() < Step::Extras.index() {
                self.step = Step::ALL[self.step.index() + 1];
                ui.ctx().request_repaint();
            }
            self.was_done = Some((self.step, self.marks(env).done(self.step)));
        }
        let info = self.info(env);
        let acts = draw(ui, self, &info);
        for a in acts {
            self.resume = false;
            if self.key_act(env, &a) {
                continue;
            }
            match a {
                Act::Go(step) => {
                    if self.reopened || self.marks(env).can_open(step) {
                        if let Some((rec, _)) = self.recording.take() {
                            if let Some(r) = rec {
                                let _ = r.stop_quiet();
                            }
                            self.mic = Check::Idle;
                        }
                        self.notice = None;
                        self.step = step;
                    }
                }
                Act::Later => {
                    if let Some(id) = self.step.id() {
                        self.save_settings(env, |s| {
                            if !s.setup_later.iter().any(|l| l == id) {
                                s.setup_later.push(id.to_string());
                            }
                        });
                        self.step = Step::ALL[self.step.index() + 1];
                    }
                }
                Act::Close => self.close(),
                Act::Finish => {
                    if self.marks(env).can_finish() {
                        // once: never again when the setup is gone through a second time
                        let first = !guide::seen(&self.backend.record_dir());
                        self.save_settings(env, |s| s.onboarded = true);
                        self.close();
                        self.want_guide = first;
                        self.first_guide = first;
                    }
                }
                Act::Open(t) => open(t),
                Act::PickModel(id) => {
                    if !self.refused(env) {
                        self.model_pick = Some(id);
                        self.speech = Check::Idle;
                        self.speech_missing = self.plan(env).1.missing;
                        if self.speech_missing.is_empty() {
                            self.check_speech(env);
                        }
                    }
                }
                Act::CheckKey => self.check_key(env),
                Act::CheckLocal => self.check_local(env),
                Act::Install => self.install(env),
                Act::Cancel => {
                    if let Some(j) = &self.job {
                        j.cancel.store(true, Ordering::SeqCst);
                    }
                }
                Act::Recheck => match self.step {
                    Step::Speech => self.check_speech(env),
                    Step::Vad => self.check_vad(env),
                    _ => self.mics = (self.backend.mics)(),
                },
                Act::ChangeFolder => {
                    if !self.refused(env) {
                        let inbox = self.inbox.clone();
                        let ctx = env.ctx.clone();
                        std::thread::spawn(move || {
                            if let Some(p) = pick_folder() {
                                inbox.lock().unwrap().push(Msg::Folder(p));
                                ctx.request_repaint();
                            }
                        });
                    }
                }
                Act::PickMic(m) => {
                    if !self.refused(env) {
                        self.mic = Check::Idle;
                        self.save_settings(env, |s| {
                            s.mic_device = m;
                            s.setup_mic_ok = false;
                        });
                    }
                }
                Act::TestMic => self.test_mic(env),
                Act::StopMic => self.stop_mic(env),
                Act::CheckMemory => self.check_memory(env),
                Act::CheckSearch => self.check_search(),
                Act::OpenVoice | Act::Guide | Act::Flip(_) | Act::Open2(_) | Act::CheckRow(_) | Act::CheckAll => {}
                // handled by key_act above
                Act::CancelKey | Act::KeyAddOpen | Act::KeyCheckOne(_) | Act::KeyUse(_) | Act::KeyAsk(..) | Act::KeyRename(..) | Act::KeyRemove(..) => {}
            }
        }
    }
}

/// The cheap looks only: files and a saved key. Nothing is started and nothing is sent.
fn look_now(s: &Settings, mic: bool, nvidia: bool) -> [Option<bool>; 6] {
    let key = s.vision_engine == "local" || s.resolve_api_key().is_some();
    let speech = setup::speech_plan(s, &setup::tools_dir(s), nvidia).missing.is_empty();
    [Some(key), Some(speech), Some(mic), Some(setup::vad_missing().is_empty()), Some(crate::everything::available()), None]
}

/// The six checked parts, then the voice: "Working" only after its own check made a word.
fn rows_of(record: &Record, present: [Option<bool>; 6], s: &Settings) -> Vec<Row> {
    let mut v: Vec<Row> = record::ROWS
        .iter()
        .zip(present)
        .map(|((id, name), here)| {
            let e = record.get(id);
            let later = s.setup_later.iter().any(|l| l == id);
            Row { name, state: record::state(e, here, later, s.onboarded), checked: e.map(|e| e.at.clone()) }
        })
        .collect();
    let e = record.get("voice");
    let voice = if !s.speak_replies { State::NotSetUp } else { record::state(e, Some(crate::tts::find(s).is_ok()), false, s.onboarded) };
    v.push(Row { name: "Voice", state: voice, checked: e.map(|e| e.at.clone()) });
    v
}

fn row_step(i: usize) -> Step {
    [Step::Key, Step::Speech, Step::Mic, Step::Vad, Step::Extras, Step::Extras][i.min(5)]
}

impl BrianApp {
    fn setup_env(&self) -> Env {
        Env { settings: self.settings.clone(), ctx: self.ctx.clone(), busy: self.busy || self.agent.is_busy() }
    }

    /// Take over what the setup saved, so that the next job and the Settings page use it (no restart).
    fn setup_after(&mut self) {
        if std::mem::take(&mut self.setup.saved) {
            let s = self.settings.read().unwrap().clone();
            self.agent.apply_settings(&s);
            self.edit = s;
        }
        if let Some(e) = self.setup.error.take() {
            self.show_text(BoxKind::Error, &e);
        }
    }

    pub(super) fn setup_tick(&mut self) {
        if self.tour.is_none() {
            let env = self.setup_env();
            self.setup.pump(&env);
            self.setup_after();
        }
    }

    /// Home shows the setup only until it is finished.
    pub(super) fn setup_showing(&self) -> bool {
        match &self.tour {
            Some(t) => t.onboarding(),
            None => !self.settings.read().unwrap().onboarded,
        }
    }

    /// Before anything that takes a command: true when the setup is not finished, after saying so and opening it.
    pub(super) fn gated(&mut self) -> bool {
        if setup::ready(&self.settings.read().unwrap()) {
            return false;
        }
        self.log_now(Kind::Info, setup::FINISH_FIRST.to_string());
        self.show_text(BoxKind::Say, setup::FINISH_FIRST);
        self.go_page(crate::pages::Page::Home);
        self.window_hidden = false;
        self.reveal = true;
        true
    }

    /// Settings > General "Change key".
    pub(super) fn change_key(&mut self) {
        self.go_page(crate::pages::Page::Setup);
        if self.settings.read().unwrap().onboarded {
            self.setup.open_step(Step::Key);
        }
    }

    /// The Setup page: the running setup until it is finished, then the list, or a step opened from it.
    pub(super) fn onboarding_screen(&mut self, ui: &mut egui::Ui) {
        if let Some(t) = &self.tour {
            // the tour shows made-up states and runs no check
            draw_sample(ui, t.stop_name());
            return;
        }
        let env = self.setup_env();
        if self.settings.read().unwrap().onboarded && !self.setup.is_open() {
            self.setup.overview(ui, &env);
        } else {
            self.setup.show(ui, &env);
        }
        self.setup_after();
    }
}

/// One made-up state, for the tour and the pictures.
fn draw_sample(ui: &mut egui::Ui, name: &str) {
    if let Some(g) = guide_sample(name) {
        crate::style::content(ui, |ui| guide::draw(ui, &g, &Settings::default()));
        return;
    }
    let (mut u, info) = sample(name);
    if name.starts_with("overview") {
        setup_page::draw(ui, &mut u, &info);
    } else {
        draw(ui, &mut u, &info);
    }
}

/// The guide on a made-up computer with an NVIDIA card, and on one without.
fn guide_sample(name: &str) -> Option<guide::Guide> {
    let card = guide::Machine { nvidia: true, speech: true, speech_on_card: true, voice_detector: true, search: false };
    let none = guide::Machine { speech: true, ..Default::default() };
    let (page, machine) = match name {
        "guide-use-nvidia" => (0, card),
        "guide-use-plain" => (0, none),
        "guide-faster-nvidia" => (1, card),
        "guide-faster-plain" => (1, none),
        _ => return None,
    };
    Some(guide::Guide { page, reopened: false, machine })
}

/// Made-up first-run states for the new-look pictures.
pub(super) fn newlook_first_run(ui: &mut egui::Ui, name: &str) {
    let (mut u, mut info) = sample(match name {
        "first-run-key" => "key-empty",
        "first-run-speech" => "speech-downloading",
        "first-run-later" => "mic-empty",
        _ => "ready-later",
    });
    if name == "first-run-later" {
        info.marks.passed[Step::Speech.index()] = false;
        info.marks.later[Step::Speech.index()] = true;
    }
    if info.marks.passed[Step::Key.index()] {
        u.key_check = Check::Passed("The key works.".into());
    }
    draw(ui, &mut u, &info);
}

/// The Setup page for the pictures: all fine, one problem, or the key card open with its list.
pub(super) fn newlook_setup(ui: &mut egui::Ui, name: &str) {
    let at = || Some(record::now());
    let mut rows: Vec<Row> = record::ROWS.iter().map(|(_, name)| Row { name, state: State::Working, checked: at() }).collect();
    rows.push(Row { name: "Voice", state: State::Working, checked: at() });
    if name == "setup-problem" {
        rows[1].state = State::Attention(record::reason("runtime"));
        rows[5].state = State::NotSetUp;
        rows[5].checked = None;
    }
    let mut u = SetupUi::default();
    let mut info = Info { rows, reopened: true, ..Default::default() };
    if name.starts_with("setup-keys") {
        u.flipped.insert(0);
        info.keys = sample_keys(if name == "setup-keys-one" { 1 } else { 3 });
        info.in_use = Some("Key in use: Main key, ends in ...x7Qa".into());
        info.key_saved = true;
        if name == "setup-keys-remove" {
            u.keys_ui.removing = Some(1);
        }
    }
    setup_page::draw(ui, &mut u, &info);
}

fn test_instance() -> bool {
    std::env::var("BRIAN_TEST_INSTANCE").ok().and_then(|s| crate::single::test_suffix(&s)).is_some()
}

// ---------------------------------------------------------------- made-up states for the tour and the pictures

pub(super) const SAMPLES: [&str; 30] = [
    "guide-use-nvidia", "guide-use-plain", "guide-faster-nvidia", "guide-faster-plain",
    "overview-mixed", "overview-existing", "key-change", "speech-change", "speech-busy",
    "key-empty", "key-checking", "key-error", "key-done", "speech-empty", "speech-downloading", "speech-checking", "speech-error", "speech-done",
    "mic-empty", "mic-checking", "mic-error", "mic-done", "vad-empty", "vad-downloading", "vad-error", "vad-done", "extras-empty", "extras-done", "ready-later", "ready-done",
];

pub(super) fn sample(name: &str) -> (SetupUi, Info) {
    let (step_name, state) = name.split_once('-').unwrap_or((name, "empty"));
    if step_name == "overview" {
        let rows = record::ROWS.iter().enumerate().map(|(i, (_, name))| {
            let (state, at) = match (state, i) {
                ("existing", 5) => (State::NotChecked, None),
                ("existing", 4) => (State::NotSetUp, None),
                ("existing", _) => (State::NotChecked, None),
                (_, 1) => (State::Attention(record::reason("runtime")), Some("24 Dec 2026, 14:05")),
                (_, 3 | 4) => (State::NotSetUp, None),
                _ => (State::Working, Some("24 Dec 2026, 14:05")),
            };
            Row { name, state, checked: at.map(String::from) }
        });
        let mut rows: Vec<Row> = rows.collect();
        rows.push(Row { name: "Voice", state: State::NotChecked, checked: None });
        return (SetupUi::default(), Info { rows, ..Default::default() });
    }
    let step = match step_name {
        "speech" => Step::Speech,
        "mic" => Step::Mic,
        "vad" => Step::Vad,
        "extras" => Step::Extras,
        "ready" => Step::Ready,
        _ => Step::Key,
    };
    let mut marks = Marks::default();
    for s in Step::ALL.iter().take(step.index()) {
        marks.passed[s.index()] = true;
    }
    let done = state == "done";
    marks.passed[step.index()] = done;
    if state == "later" {
        marks.passed[Step::Vad.index()] = false;
        marks.later[Step::Vad.index()] = true;
    }
    let mut u = SetupUi { step, ..Default::default() };
    let check = |busy: &str, error: &str, ok: &str, fix: Fix| match state {
        "checking" => Check::Busy(busy.into()),
        "change" | "busy" => Check::Idle,
        "error" => Check::Failed(error.into(), fix),
        "done" => Check::Passed(ok.into()),
        _ => Check::Idle,
    };
    let list = |ids: &[&str]| ids.iter().map(|i| setup::component(i)).collect::<Vec<_>>();
    match step {
        Step::Key => {
            u.key_check = check("Checking the key", &KeyCheck::WrongKey.message(), &KeyCheck::Works.message(), Fix::None);
            u.local_open = state == "error";
            if matches!(state, "checking" | "error") {
                u.key = "made-up-key-for-the-picture".into();
            }
        }
        Step::Speech => {
            u.speech = check("Starting the speech program and sending it a test recording. This can take a minute.", &CheckError::NeedsRuntime.to_string(), "Speech recognition works.", Fix::Runtime);
            if matches!(state, "empty" | "downloading") {
                u.speech_missing = list(&["whisper-cuda", "model-turbo"]);
            }
        }
        Step::Mic => u.mic = check("Listening. Say a few words, then press Stop.", &blocked_message(), "I heard: \"Hello Brian, can you hear me?\"", Fix::MicPrivacy),
        Step::Vad => {
            u.vad = check("Loading the voice detector", &FetchError::Lost.to_string(), "Hands-free listening works.", Fix::None);
            if matches!(state, "empty" | "downloading" | "error") {
                u.vad_missing = list(&["silero", "onnxruntime"]);
            }
        }
        Step::Extras => {
            if done {
                u.search = Check::Passed("File search is installed.".into());
                u.memory = Check::Passed("Better memory is ready.".into());
            }
        }
        Step::Ready => {}
    }
    if state == "downloading" {
        let d = Download { name: list(&[if step == Step::Speech { "whisper-cuda" } else { "onnxruntime" }])[0].name.into(), done: 312_000_000, total: 1_309_612_409, left_secs: Some(190), unpacking: false };
        u.job = Some(Job { step, cancel: Default::default(), state: Arc::new(Mutex::new(if step == Step::Speech { d } else { Download { done: 41_000_000, total: 99_149_234, left_secs: Some(25), ..d } })) });
    }
    let reopened = matches!(state, "change" | "busy");
    if reopened {
        u.reopened = true;
        u.keys_ui.adding = true;
        u.notice = (state == "busy").then_some(BUSY);
    }
    let info = Info { marks, reopened, key_source: Some(KeySource::Environment), current_model: "ggml-large-v3-turbo-q5_0.bin".into(), english: true, line: reopened.then(|| Check::Later("Worked when checked 24 Dec 2026, 14:05".into())), rows: Vec::new(), key_saved: false, keys: sample_keys(if reopened && step == Step::Key { 1 } else { 0 }), in_use: (reopened && step == Step::Key).then(|| "Key in use: Main key, ends in ...x7Qa".to_string()), local_model: "holo3.1-4b".into(), tools: r"C:\Apps\Brian\tools".into(), everything: r"C:\Apps\Brian\tools\everything".into(), mics: vec!["Microphone Array (Realtek High Definition Audio)".into()], mic: String::new(), talk_key: "F9".into(), guide_next: step == Step::Ready };
    (u, info)
}

/// Made-up rows of the key list.
fn sample_keys(n: usize) -> Vec<crate::keys::KeyRow> {
    use crate::keys::{KeyRow, KeyState};
    let at = crate::memory::Now::system().unix;
    let all = [("Main key", "x7Qa", KeyState::Works, at - 60), ("Spare", "m2Lp", KeyState::Unchecked, 0), ("Old work key", "9dTe", KeyState::Refused, at - 90_000)];
    all.iter().take(n).enumerate().map(|(i, (name, tail, state, checked))| KeyRow { id: i as u64 + 1, name: (*name).into(), ends: format!("ends in ...{tail}"), state: *state, checked: *checked, in_use: i == 0 }).collect()
}

fn blocked_message() -> String {
    match blocked_check() {
        Check::Failed(m, _) => m,
        _ => String::new(),
    }
}

/// Every setup state, light and dark, at the usual and the smallest window size: drawn without any window.
pub(super) fn pictures(dir: &str) -> anyhow::Result<()> {
    use crate::pages::Page;
    std::fs::create_dir_all(dir)?;
    let mut r = crate::preview::Renderer::new();
    for (theme, light) in [("light", true), ("dark", false)] {
        view::pal::set_light(light);
        view::apply_theme(&r.ctx);
        for (tag, w, h) in [("wide", 900.0f32, 760.0f32), ("small", 380.0, 480.0)] {
            for name in SAMPLES {
                let collapsed = crate::nav::collapsed_for(w, false);
                let side = if collapsed { crate::style::SIDEBAR_W_COLLAPSED } else { crate::style::SIDEBAR_W };
                let img = r.render(w, h, 1.0, |ui| {
                    side_panel(ui, side, Page::Setup, collapsed, &("Gemini today: 0 / 500".to_string(), crate::pages::Level::Normal));
                    page_area().show(ui, |ui| draw_sample(ui, name));
                });
                img.save(format!("{dir}/{theme}-{tag}-{name}.png"))?;
            }
        }
    }
    view::pal::set_light(true);
    println!("saved {} pictures in {dir}", SAMPLES.len() * 4);
    Ok(())
}

#[cfg(test)]
#[path = "ui_setup_tests.rs"]
mod tests;
