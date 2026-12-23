//! The setup screen: one step at a time, each opened by the one before it passing its check. `SetupUi` and `Info` are
//! all the screen shows, so `draw` can also be rendered without a window from made-up states.
use super::*;
use crate::fetch::{self, FetchError};
use crate::setup::{self, Component, KeyCheck, Marks, Step};
use crate::stt::CheckError;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

const MIC_SECS: u64 = 6;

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
    Key(KeyCheck, String),
    Local(Result<(), String>),
    Speech(Result<(String, String), CheckError>),
    Vad(Result<(), String>),
    Mic(Check),
    Memory(Result<(), String>),
    Installed(Step, Result<(), FetchError>),
    Folder(PathBuf),
}

#[derive(Default)]
pub(super) struct SetupUi {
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
    key_saved: bool,
    local_model: String,
    tools: String,
    everything: String,
    mics: Vec<String>,
    mic: String,
    talk_key: String,
}

enum Act {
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
            let open = info.marks.can_open(s);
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
        if small_button(ui, "Change folder", !busy) {
            acts.push(Act::ChangeFolder);
        }
    });
}

fn download_progress(ui: &mut egui::Ui, d: &Download, acts: &mut Vec<Act>) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width().min(420.0), 8.0), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 4.0, BORDER());
    let f = if d.total > 0 { (d.done as f32 / d.total as f32).clamp(0.0, 1.0) } else { 0.0 };
    p.rect_filled(Rect::from_min_size(rect.min, Vec2::new(rect.width() * f, rect.height())), 4.0, ACCENT());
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
    if small_button(ui, "Get a free key", true) {
        acts.push(Act::Open(setup::KEY_URL));
    }
    let hint = if info.key_saved { "A key is already saved" } else { "Paste your key here" };
    let w = ui.available_width().min(380.0);
    let edit = ui.add(egui::TextEdit::singleline(&mut s.key).password(!s.show_key).hint_text(hint).desired_width(w).margin(Vec2::new(view::S3, 8.0)));
    let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    let can = !s.key_check.busy() && (info.key_saved || !s.key.trim().is_empty());
    ui.horizontal(|ui| {
        if view::button(ui, "Check key", view::Btn::Primary, None, can, None).clicked() || (enter && can) {
            acts.push(Act::CheckKey);
        }
        ui.checkbox(&mut s.show_key, "Show");
    });
    status(ui, &s.key_check);
    ui.add_space(view::S2);
    muted(ui, setup::PRIVACY_LINE);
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

fn mic_step(ui: &mut egui::Ui, s: &SetupUi, info: &Info, acts: &mut Vec<Act>) {
    text(ui, "Pick a microphone, press Test and say a few words. Brian shows what it heard. The recording stays on this computer and is thrown away.");
    if info.mics.is_empty() {
        status(ui, &Check::Failed("No microphone was found. Plug one in, or do this later and type your commands.".into(), Fix::None));
        if small_button(ui, "Check again", true) {
            acts.push(Act::Recheck);
        }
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
    if s.recording.is_some() {
        if view::button(ui, "Stop", view::Btn::Primary, Some(view::Icon::Square), true, Some(96.0)).clicked() {
            acts.push(Act::StopMic);
        }
    } else if view::button(ui, "Test", view::Btn::Primary, Some(view::Icon::Mic), !s.mic.busy(), Some(96.0)).clicked() {
        acts.push(Act::TestMic);
    }
    status(ui, &s.mic);
    if let Check::Failed(_, Fix::MicPrivacy) = s.mic {
        if small_button(ui, "Open microphone settings", true) {
            acts.push(Act::Open("ms-settings:privacy-microphone"));
        }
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
        status(ui, &if ok { Check::Passed(what.to_string()) } else { Check::Failed(format!("{}: Not set up", step.name()), Fix::None) });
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

fn draw(ui: &mut egui::Ui, s: &mut SetupUi, info: &Info) -> Vec<Act> {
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
    steps_line(ui, s.step, info, &mut acts);
    ui.separator();
    let step = s.step;
    let footer = 48.0;
    let h = (ui.available_height() - footer).max(100.0);
    ui.scope(|ui| {
        // a bar that stays in sight when there is more below
        ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
        egui::ScrollArea::vertical().id_salt(("setup", step.index())).max_height(h).auto_shrink([false, false]).show(ui, |ui| {
        ui.set_width(ui.available_width().min(560.0));
        ui.spacing_mut().item_spacing.y = view::S2;
        ui.label(RichText::new(heading(step)).size(17.0).strong());
        match step {
            Step::Key => key_step(ui, s, info, &mut acts),
            Step::Speech => {
                text(ui, "Brian turns your voice into text on this computer, with Whisper.");
                install_part(ui, s, step, &s.speech_missing, &s.speech, info, &mut acts);
            }
            Step::Mic => mic_step(ui, s, info, &mut acts),
            Step::Vad => {
                text(ui, "Hands-free listening lets you say \"Brian\" instead of pressing a key. It needs a small voice detector.");
                install_part(ui, s, step, &s.vad_missing, &s.vad, info, &mut acts);
            }
            Step::Extras => extras_step(ui, s, info, &mut acts),
            Step::Ready => ready_step(ui, info),
        }
    });
    });
    ui.add_space(view::S2);
    ui.horizontal(|ui| {
        let i = step.index();
        if view::button(ui, "Back", view::Btn::Secondary, None, i > 0, Some(80.0)).clicked() {
            acts.push(Act::Go(Step::ALL[i - 1]));
        }
        if step == Step::Ready {
            if view::button(ui, "Start using Brian", view::Btn::Primary, None, info.marks.can_finish(), None).clicked() {
                acts.push(Act::Finish);
            }
        } else {
            if view::button(ui, "Next", view::Btn::Primary, None, info.marks.done(step), Some(80.0)).clicked() {
                acts.push(Act::Go(Step::ALL[i + 1]));
            }
            if step.id().is_some() && !info.marks.passed[i] && view::button(ui, "Do this later", view::Btn::Quiet, None, true, None).clicked() {
                acts.push(Act::Later);
            }
        }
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

impl BrianApp {
    fn save_settings(&mut self, f: impl FnOnce(&mut Settings)) {
        let mut s = self.settings.read().unwrap().clone();
        f(&mut s);
        if let Err(e) = s.save() {
            let m = format!("Brian could not save its settings ({e}). Move Brian to a folder you can write to, not Program Files.");
            self.show_text(BoxKind::Error, &m);
        }
        self.agent.apply_settings(&s);
        // the Settings page edits a copy: keep it in step
        self.edit = s.clone();
        *self.settings.write().unwrap() = s;
    }

    /// The setup is on the Home page now.
    pub(super) fn setup_showing(&self) -> bool {
        match &self.tour {
            Some(t) => t.onboarding(),
            None => self.setup.reopened || !self.settings.read().unwrap().onboarded,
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

    pub(super) fn reopen_setup(&mut self) {
        self.setup = SetupUi { reopened: true, ..Default::default() };
        self.go_page(crate::pages::Page::Home);
    }

    fn setup_send(&self, work: impl FnOnce() -> Msg + Send + 'static) {
        let inbox = self.setup.inbox.clone();
        let ctx = self.ctx.clone();
        std::thread::Builder::new()
            .name("brian-setup".into())
            .spawn(move || {
                let m = work();
                inbox.lock().unwrap().push(m);
                ctx.request_repaint();
            })
            .ok();
    }

    fn check_key(&mut self) {
        let s = self.settings.read().unwrap().clone();
        let typed = self.setup.key.trim().to_string();
        let Some(key) = Some(typed.clone()).filter(|k| !k.is_empty()).or_else(|| s.resolve_api_key()) else { return };
        self.setup.key_check = Check::Busy("Checking the key".into());
        self.setup_send(move || Msg::Key(setup::check_key(&key, &s.model), typed));
    }

    fn check_local(&mut self) {
        let model = self.settings.read().unwrap().local_model.clone();
        self.setup.key_check = Check::Busy("Asking Ollama".into());
        self.setup_send(move || {
            let ok = crate::blocking::block_on(crate::local::model_installed(&model));
            Msg::Local(if ok { Ok(()) } else { Err(format!("Ollama does not answer on this computer, or does not have the model {model}.")) })
        });
    }

    fn check_speech(&mut self) {
        let s = self.settings.read().unwrap().clone();
        let plan = setup::speech_plan(&s, &setup::tools_dir(&s), crate::stt::nvidia_listed(true));
        self.setup.speech_missing = plan.missing.clone();
        if !plan.missing.is_empty() {
            return;
        }
        self.setup.speech = Check::Busy("Starting the speech program and sending it a test recording. This can take a minute.".into());
        self.setup_send(move || {
            let r = crate::stt::check(&plan.dir, &plan.model, &s.whisper_language);
            Msg::Speech(r.map(|_| (plan.dir.to_string_lossy().into_owned(), plan.model_setting())))
        });
    }

    fn check_vad(&mut self) {
        self.setup.vad_missing = setup::vad_missing();
        if !self.setup.vad_missing.is_empty() {
            return;
        }
        self.setup.vad = Check::Busy("Loading the voice detector".into());
        self.setup_send(|| Msg::Vad(crate::vad::check().map_err(|e| e.to_string())));
    }

    fn check_search(&mut self) {
        self.setup.search = if crate::everything::available() { Check::Passed("File search is installed.".into()) } else { Check::Failed("everything.exe and es.exe are not both in that folder.".into(), Fix::None) };
    }

    fn check_memory(&mut self) {
        let s = self.settings.read().unwrap().clone();
        self.setup.memory = Check::Busy("Asking Ollama".into());
        self.setup_send(move || Msg::Memory(setup::check_memory_model(&s)));
    }

    /// First time the screen is shown: run the checks, so that a half-done setup carries on where it was.
    fn enter_setup(&mut self) {
        self.setup.entered = true;
        self.setup.resume = !self.setup.reopened;
        self.mics = audio::input_devices();
        let s = self.settings.read().unwrap().clone();
        if s.vision_engine == "local" {
            self.check_local();
        } else if s.resolve_api_key().is_some() {
            self.check_key();
        }
        self.check_speech();
        self.check_vad();
        if s.setup_mic_ok && !self.mics.is_empty() {
            self.setup.mic = Check::Passed("The microphone was tested before.".into());
        }
        if crate::everything::available() {
            self.check_search();
        }
    }

    fn marks(&self) -> Marks {
        let later = self.settings.read().unwrap().setup_later.clone();
        let u = &self.setup;
        let mut m = Marks::default();
        for (step, c) in [(Step::Key, &u.key_check), (Step::Speech, &u.speech), (Step::Mic, &u.mic), (Step::Vad, &u.vad)] {
            m.passed[step.index()] = c.passed();
            m.later[step.index()] = step.id().is_some_and(|id| later.iter().any(|l| l == id));
        }
        m
    }

    fn passed_step(&mut self, step: Step) {
        let Some(id) = step.id() else { return };
        if self.settings.read().unwrap().setup_later.iter().any(|l| l == id) {
            self.save_settings(|s| s.setup_later.retain(|l| l != id));
        }
    }

    fn setup_inbox(&mut self) {
        let msgs: Vec<Msg> = std::mem::take(&mut *self.setup.inbox.lock().unwrap());
        for m in msgs {
            match m {
                Msg::Key(k, typed) => {
                    self.setup.key_check = if k.passed() { Check::Passed(k.message()) } else { Check::Failed(k.message(), Fix::None) };
                    if k.passed() {
                        // only a key that passed is kept
                        self.save_settings(|s| {
                            if !typed.is_empty() {
                                s.api_key = typed.clone();
                            }
                            if s.vision_engine == "local" {
                                s.vision_engine = "gemini".into();
                            }
                        });
                        self.setup.key.clear();
                    }
                }
                Msg::Local(Ok(())) => {
                    self.setup.key_check = Check::Passed("The local model is ready.".into());
                    self.save_settings(|s| s.vision_engine = "local".into());
                }
                Msg::Local(Err(e)) => self.setup.key_check = Check::Failed(e, Fix::None),
                Msg::Speech(Ok((dir, model))) => {
                    self.setup.speech = Check::Passed("Speech recognition works.".into());
                    self.save_settings(|s| {
                        s.whisper_dir = dir;
                        s.whisper_model = model;
                        s.stt = "whisper".into();
                    });
                    self.passed_step(Step::Speech);
                    crate::stt::restart(&self.settings.read().unwrap().clone());
                }
                Msg::Speech(Err(e)) => self.setup.speech = Check::Failed(e.to_string(), if e == CheckError::NeedsRuntime { Fix::Runtime } else { Fix::None }),
                Msg::Vad(Ok(())) => {
                    self.setup.vad = Check::Passed("Hands-free listening works.".into());
                    self.passed_step(Step::Vad);
                }
                Msg::Vad(Err(e)) => {
                    crate::runlog::line(&format!("setup: voice detector did not load: {}", crate::runlog::sanitize(&e)));
                    self.setup.vad = Check::Failed("The voice detector did not load. Usually Windows is missing the Microsoft Visual C++ runtime.".into(), Fix::Runtime);
                }
                Msg::Mic(c) => {
                    let ok = c.passed();
                    self.setup.mic = c;
                    if ok {
                        self.save_settings(|s| s.setup_mic_ok = true);
                        self.passed_step(Step::Mic);
                    }
                }
                Msg::Memory(r) => {
                    self.setup.memory = match r {
                        Ok(()) => Check::Passed("Better memory is ready.".into()),
                        Err(e) => Check::Failed(e, Fix::None),
                    }
                }
                Msg::Installed(step, r) => {
                    self.setup.job = None;
                    match r {
                        Ok(()) if step == Step::Speech => self.check_speech(),
                        Ok(()) => self.check_vad(),
                        Err(e) => {
                            let c = Check::Failed(e.to_string(), Fix::None);
                            let s = self.settings.read().unwrap().clone();
                            if step == Step::Speech {
                                self.setup.speech_missing = setup::speech_plan(&s, &setup::tools_dir(&s), crate::stt::nvidia_listed(true)).missing;
                                self.setup.speech = c;
                            } else {
                                self.setup.vad_missing = setup::vad_missing();
                                self.setup.vad = c;
                            }
                        }
                    }
                }
                Msg::Folder(p) => {
                    self.save_settings(|s| s.tools_dir = p.to_string_lossy().into_owned());
                    self.setup.speech = Check::Idle;
                    self.setup.vad = Check::Idle;
                    self.check_speech();
                    self.check_vad();
                }
            }
        }
    }

    fn install(&mut self) {
        if self.setup.job.is_some() {
            return;
        }
        let step = self.setup.step;
        let list = match step {
            Step::Speech => self.setup.speech_missing.clone(),
            Step::Vad => self.setup.vad_missing.clone(),
            _ => return,
        };
        if list.is_empty() {
            return;
        }
        let tools = setup::tools_dir(&self.settings.read().unwrap());
        let cancel = Arc::new(AtomicBool::new(false));
        let total: u64 = list.iter().map(|c| c.size).sum();
        let state = Arc::new(Mutex::new(Download { name: list[0].name.to_string(), total, ..Default::default() }));
        self.setup.job = Some(Job { step, cancel: cancel.clone(), state: state.clone() });
        if step == Step::Speech {
            self.setup.speech = Check::Idle;
        } else {
            self.setup.vad = Check::Idle;
        }
        let ctx = self.ctx.clone();
        let test = test_instance();
        self.setup_send(move || {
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
                    test,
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

    fn test_mic(&mut self) {
        if !self.setup.speech.passed() {
            self.setup.mic = Check::Failed("The test needs speech recognition. Finish the Speech step first, or do this later.".into(), Fix::None);
            return;
        }
        // a test instance never opens the real microphone: `mic.wav` next to the program stands in
        let rec = if test_instance() {
            None
        } else {
            match Recorder::start(&self.settings.read().unwrap().mic_device) {
                Ok(r) => Some(r),
                Err(_) => {
                    self.setup.mic = if mic_blocked() { blocked_check() } else { Check::Failed("The microphone could not be opened. Pick another one and try again.".into(), Fix::None) };
                    return;
                }
            }
        };
        self.setup.recording = Some((rec, Instant::now()));
        self.setup.mic = Check::Busy("Listening. Say a few words, then press Stop.".into());
    }

    /// The recording goes to the Whisper on this computer only; neither it nor the words are saved or logged.
    fn stop_mic(&mut self) {
        let Some((rec, _)) = self.setup.recording.take() else { return };
        let s = self.settings.read().unwrap().clone();
        self.setup.mic = Check::Busy("Working out what you said".into());
        self.setup_send(move || {
            let wav = match rec {
                Some(r) => {
                    let (wav, stats) = r.stop_quiet();
                    wav.ok().filter(|_| stats.peak_db > -55.0)
                }
                None => std::env::current_exe().ok().and_then(|p| std::fs::read(p.parent()?.join("mic.wav")).ok()),
            };
            Msg::Mic(match wav {
                None if mic_blocked() => blocked_check(),
                None => silent_check(),
                Some(w) => match crate::blocking::block_on(crate::stt::transcribe(&w, &s)) {
                    Ok(t) if !t.trim().is_empty() => Check::Passed(format!("I heard: \"{}\"", t.trim())),
                    Ok(_) => silent_check(),
                    Err(_) => Check::Failed("Speech recognition did not answer. Try again in a moment.".into(), Fix::None),
                },
            })
        });
    }

    fn info(&self) -> Info {
        let s = self.settings.read().unwrap();
        let tools = setup::tools_dir(&s);
        Info {
            marks: self.marks(),
            key_saved: s.resolve_api_key().is_some(),
            local_model: s.local_model.clone(),
            everything: crate::everything::dir().to_string_lossy().into_owned(),
            tools: tools.to_string_lossy().into_owned(),
            mics: self.mics.clone(),
            mic: s.mic_device.clone(),
            talk_key: self.talk_key(),
        }
    }

    pub(super) fn onboarding_screen(&mut self, ui: &mut egui::Ui) {
        if let Some(t) = &self.tour {
            // the tour shows made-up states and runs no check
            let (mut u, info) = sample(t.stop_name());
            draw(ui, &mut u, &info);
            return;
        }
        if !self.setup.entered {
            self.enter_setup();
        }
        self.setup_inbox();
        if let Some((_, at)) = &self.setup.recording {
            ui.ctx().request_repaint_after(Duration::from_millis(200));
            if at.elapsed() > Duration::from_secs(MIC_SECS) {
                self.stop_mic();
            }
        }
        if self.setup.resume {
            let marks = self.marks();
            let u = &self.setup;
            let busy = match u.step {
                Step::Key => u.key_check.busy(),
                Step::Speech => u.speech.busy(),
                Step::Vad => u.vad.busy(),
                _ => false,
            };
            if marks.done(u.step) && u.step.index() < Step::Extras.index() {
                self.setup.step = Step::ALL[self.setup.step.index() + 1];
                ui.ctx().request_repaint();
            } else if !busy {
                self.setup.resume = false;
            }
        }
        let info = self.info();
        let mut u = std::mem::take(&mut self.setup);
        let acts = draw(ui, &mut u, &info);
        self.setup = u;
        for a in acts {
            self.setup.resume = false;
            match a {
                Act::Go(step) => {
                    if self.marks().can_open(step) {
                        if let Some((rec, _)) = self.setup.recording.take() {
                            if let Some(r) = rec {
                                let _ = r.stop_quiet();
                            }
                            self.setup.mic = Check::Idle;
                        }
                        self.setup.step = step;
                    }
                }
                Act::Later => {
                    if let Some(id) = self.setup.step.id() {
                        self.save_settings(|s| {
                            if !s.setup_later.iter().any(|l| l == id) {
                                s.setup_later.push(id.to_string());
                            }
                        });
                        self.setup.step = Step::ALL[self.setup.step.index() + 1];
                    }
                }
                Act::Close => {
                    if let Some(j) = &self.setup.job {
                        j.cancel.store(true, Ordering::SeqCst);
                    }
                    self.setup = SetupUi::default();
                }
                Act::Finish => {
                    if self.marks().can_finish() {
                        self.save_settings(|s| s.onboarded = true);
                        if self.settings.read().unwrap().onboarded {
                            self.setup = SetupUi::default();
                        }
                    }
                }
                Act::Open(t) => open(t),
                Act::CheckKey => self.check_key(),
                Act::CheckLocal => self.check_local(),
                Act::Install => self.install(),
                Act::Cancel => {
                    if let Some(j) = &self.setup.job {
                        j.cancel.store(true, Ordering::SeqCst);
                    }
                }
                Act::Recheck => match self.setup.step {
                    Step::Speech => self.check_speech(),
                    Step::Vad => self.check_vad(),
                    _ => self.mics = audio::input_devices(),
                },
                Act::ChangeFolder => {
                    let inbox = self.setup.inbox.clone();
                    let ctx = self.ctx.clone();
                    std::thread::spawn(move || {
                        if let Some(p) = pick_folder() {
                            inbox.lock().unwrap().push(Msg::Folder(p));
                            ctx.request_repaint();
                        }
                    });
                }
                Act::PickMic(m) => {
                    self.setup.mic = Check::Idle;
                    self.save_settings(|s| {
                        s.mic_device = m;
                        s.setup_mic_ok = false;
                    });
                }
                Act::TestMic => self.test_mic(),
                Act::StopMic => self.stop_mic(),
                Act::CheckMemory => self.check_memory(),
                Act::CheckSearch => self.check_search(),
            }
        }
    }
}

fn test_instance() -> bool {
    std::env::var("BRIAN_TEST_INSTANCE").ok().and_then(|s| crate::single::test_suffix(&s)).is_some()
}

// ---------------------------------------------------------------- made-up states for the tour and the pictures

pub(super) const SAMPLES: [&str; 21] = [
    "key-empty", "key-checking", "key-error", "key-done", "speech-empty", "speech-downloading", "speech-checking", "speech-error", "speech-done",
    "mic-empty", "mic-checking", "mic-error", "mic-done", "vad-empty", "vad-downloading", "vad-error", "vad-done", "extras-empty", "extras-done", "ready-later", "ready-done",
];

pub(super) fn sample(name: &str) -> (SetupUi, Info) {
    let (step_name, state) = name.split_once('-').unwrap_or((name, "empty"));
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
    let info = Info { marks, key_saved: false, local_model: "holo3.1-4b".into(), tools: r"C:\Apps\Brian\tools".into(), everything: r"C:\Apps\Brian\tools\everything".into(), mics: vec!["Microphone Array (Realtek High Definition Audio)".into()], mic: String::new(), talk_key: "F9".into() };
    (u, info)
}

fn blocked_message() -> String {
    match blocked_check() {
        Check::Failed(m, _) => m,
        _ => String::new(),
    }
}

/// Every setup state, light and dark, at the usual and the smallest window size: drawn without any window.
pub(super) fn pictures(dir: &str) -> anyhow::Result<()> {
    use crate::pages::{self, Page};
    std::fs::create_dir_all(dir)?;
    let mut r = crate::preview::Renderer::new();
    for (theme, light) in [("light", true), ("dark", false)] {
        view::pal::set_light(light);
        view::apply_theme(&r.ctx);
        for (tag, w, h) in [("wide", 900.0f32, 760.0f32), ("small", 380.0, 480.0)] {
            for name in SAMPLES {
                let (mut u, info) = sample(name);
                let collapsed = pages::collapsed_for(w, false);
                let side = if collapsed { pages::SIDEBAR_W_COLLAPSED } else { pages::SIDEBAR_W };
                let img = r.render(w, h, 1.0, |ui| {
                    egui::Panel::left("sidebar").exact_size(side).resizable(false).frame(egui::Frame::new().fill(PANEL()).stroke(egui::Stroke::new(1.0, BORDER()))).show(ui, |ui| {
                        pages::sidebar(ui, Page::Home, collapsed, &("Gemini today: 0 / 500".to_string(), pages::Level::Normal), true);
                    });
                    egui::CentralPanel::default().frame(egui::Frame::new().fill(BG()).inner_margin(egui::Margin::same(MARGIN as i8))).show(ui, |ui| {
                        draw(ui, &mut u, &info);
                    });
                });
                img.save(format!("{dir}/{theme}-{tag}-{name}.png"))?;
            }
        }
    }
    view::pal::set_light(true);
    println!("saved {} pictures in {dir}", SAMPLES.len() * 4);
    Ok(())
}
