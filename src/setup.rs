//! The first-run setup, without the screen: the order of its steps, the gate that keeps commands out until it is
//! finished, where each helper program or model is looked for, what can be downloaded, and what the answers to the
//! Gemini key check mean.
use crate::settings::Settings;
use std::path::{Path, PathBuf};

/// Shown wherever a command is refused because the setup is not finished.
pub const FINISH_FIRST: &str = "Finish the setup first";

/// May commands run? People who finished (or, in older versions, skipped) the welcome screen are not asked again.
pub fn ready(s: &Settings) -> bool {
    s.onboarded
}

// ---------------------------------------------------------------- the steps

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Step {
    #[default]
    Key,
    Speech,
    Mic,
    Vad,
    Extras,
    Ready,
}

impl Step {
    pub const ALL: [Step; 6] = [Step::Key, Step::Speech, Step::Mic, Step::Vad, Step::Extras, Step::Ready];

    pub fn name(self) -> &'static str {
        match self {
            Step::Key => "Gemini key",
            Step::Speech => "Speech",
            Step::Mic => "Microphone",
            Step::Vad => "Hands-free",
            Step::Extras => "Extras",
            Step::Ready => "Ready",
        }
    }

    /// The name kept in the settings for a step left for later; None for a step that cannot be left.
    pub fn id(self) -> Option<&'static str> {
        match self {
            Step::Speech => Some("speech"),
            Step::Mic => Some("microphone"),
            Step::Vad => Some("hands-free"),
            _ => None,
        }
    }

    pub fn index(self) -> usize {
        Step::ALL.iter().position(|s| *s == self).unwrap_or(0)
    }
}

/// What has passed its check now, and what was left for later.
#[derive(Clone, Copy, Debug, Default)]
pub struct Marks {
    pub passed: [bool; 6],
    pub later: [bool; 6],
}

impl Marks {
    /// The step no longer holds anything back. The extras never do.
    pub fn done(&self, s: Step) -> bool {
        match s {
            Step::Extras => true,
            Step::Ready => self.can_finish(),
            _ => self.passed[s.index()] || (s.id().is_some() && self.later[s.index()]),
        }
    }
    pub fn can_open(&self, s: Step) -> bool {
        Step::ALL.iter().take(s.index()).all(|x| self.done(*x))
    }
    pub fn can_finish(&self) -> bool {
        [Step::Key, Step::Speech, Step::Mic, Step::Vad].iter().all(|x| self.done(*x))
    }
}

/// The names of the steps left for later, for the Settings page.
pub fn later_names(s: &Settings) -> Vec<&'static str> {
    Step::ALL.iter().filter(|x| x.id().is_some_and(|id| s.setup_later.iter().any(|l| l == id))).map(|x| x.name()).collect()
}

// ---------------------------------------------------------------- where things are

/// Can files be made here? Found out by making (and removing) a file of our own.
fn writable(dir: &Path) -> bool {
    let p = dir.join(format!(".brian-write-test-{}", std::process::id()));
    match std::fs::OpenOptions::new().write(true).create_new(true).open(&p) {
        Ok(_) => {
            let _ = std::fs::remove_file(&p);
            true
        }
        Err(_) => false,
    }
}

/// `tools` beside brian.exe, or under the user's local app data when that folder cannot be written.
pub fn default_tools(exe_dir: &Path, local_app_data: Option<&Path>) -> PathBuf {
    let beside = exe_dir.join("tools");
    let ok = if beside.is_dir() { writable(&beside) } else { writable(exe_dir) };
    match local_app_data {
        Some(l) if !ok => l.join("Brian").join("tools"),
        _ => beside,
    }
}

pub fn tools_dir(s: &Settings) -> PathBuf {
    if !s.tools_dir.trim().is_empty() {
        return PathBuf::from(s.tools_dir.trim());
    }
    #[cfg(test)]
    if let Some(p) = std::env::var_os("BRIAN_TEST_TOOLS") {
        return PathBuf::from(p);
    }
    let exe = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_else(|| PathBuf::from("."));
    default_tools(&exe, std::env::var_os("LOCALAPPDATA").map(PathBuf::from).as_deref())
}

/// A helper's place in the tools folder.
pub fn in_tools(s: &Settings, rel: &str) -> PathBuf {
    tools_dir(s).join(rel)
}

fn current(rel: &str) -> PathBuf {
    in_tools(&Settings::load(), rel)
}

/// A place the settings may name. An empty or missing entry means the tools folder beside brian.exe.
fn named(value: &str, s: &Settings, rel: &str) -> PathBuf {
    if value.trim().is_empty() { in_tools(s, rel) } else { PathBuf::from(value) }
}

pub fn whisper_dir(s: &Settings) -> PathBuf {
    named(&s.whisper_dir, s, "whisper")
}

pub fn kokoro_dir(s: &Settings) -> PathBuf {
    named(s.kokoro_dir.trim(), s, "kokoro")
}

pub fn ollama_exe(s: &Settings) -> String {
    named(&s.ollama_exe, s, r"ollama\ollama.exe").to_string_lossy().into_owned()
}

pub fn ollama_models_dir(s: &Settings) -> String {
    named(&s.ollama_models_dir, s, r"ollama\models").to_string_lossy().into_owned()
}

pub fn vad_model() -> PathBuf {
    current(r"silero-vad\silero_vad.onnx")
}

/// The voice check's model (voiceid.rs).
pub fn speaker_model() -> PathBuf {
    current(r"speaker\voxceleb_resnet34.onnx")
}

/// The runtime library the setup downloads.
pub fn tools_dll() -> PathBuf {
    current(r"onnxruntime\onnxruntime.dll")
}

/// The same library as the OCR helper carries it.
pub fn ocr_dll() -> PathBuf {
    current(r"ocr\.venv\Lib\site-packages\onnxruntime\capi\onnxruntime.dll")
}

pub fn everything_dir() -> PathBuf {
    current("everything")
}

/// Brian's own browser profile.
pub fn cdp_profile() -> PathBuf {
    current("cdp-profile")
}

fn model_in(dir: &Path, model: &str) -> PathBuf {
    let m = PathBuf::from(model);
    if m.is_absolute() { m } else { dir.join(model) }
}

/// The Whisper folder and model file to use: the configured ones when both are there, else those in the tools folder.
pub fn whisper_place_in(s: &Settings, tools: &Path) -> (PathBuf, PathBuf) {
    let dir = if s.whisper_dir.trim().is_empty() { tools.join("whisper") } else { PathBuf::from(&s.whisper_dir) };
    let model = model_in(&dir, &s.whisper_model);
    if crate::stt::find_server(&dir).is_some() && model.is_file() {
        return (dir, model);
    }
    let own = tools.join("whisper");
    let own_model = PathBuf::from(&s.whisper_model).file_name().map(|n| own.join(n)).unwrap_or_default();
    if crate::stt::find_server(&own).is_some() && own_model.is_file() {
        return (own, own_model);
    }
    (dir, model)
}

pub fn whisper_place(s: &Settings) -> (PathBuf, PathBuf) {
    let dir = whisper_dir(s);
    let model = model_in(&dir, &s.whisper_model);
    if crate::stt::find_server(&dir).is_some() && model.is_file() {
        return (dir, model);
    }
    whisper_place_in(s, &tools_dir(s))
}

/// The speech step's plan: what is there already, and what has to be downloaded.
pub struct SpeechPlan {
    /// folder that has whisper-server.exe, or where it will be installed
    pub dir: PathBuf,
    pub model: PathBuf,
    pub missing: Vec<&'static Component>,
}

impl SpeechPlan {
    /// What `whisper_model` should say: the file name when it lies in the folder.
    pub fn model_setting(&self) -> String {
        match (self.model.parent() == Some(self.dir.as_path()), self.model.file_name()) {
            (true, Some(n)) => n.to_string_lossy().into_owned(),
            _ => self.model.to_string_lossy().into_owned(),
        }
    }
}

pub fn speech_plan(s: &Settings, tools: &Path, nvidia: bool) -> SpeechPlan {
    speech_plan_with(s, tools, nvidia, None)
}

/// As `speech_plan`, with the model the user picked ("model-turbo" or "model-small").
pub fn speech_plan_with(s: &Settings, tools: &Path, nvidia: bool, picked: Option<&str>) -> SpeechPlan {
    let own = tools.join("whisper");
    let configured = if s.whisper_dir.trim().is_empty() { own.clone() } else { PathBuf::from(&s.whisper_dir) };
    let english = matches!(s.whisper_language.trim(), "" | "en");
    let server_id = if nvidia { "whisper-cuda" } else { "whisper-cpu" };
    let model = component(picked.unwrap_or(if nvidia || !english { "model-turbo" } else { "model-small" }));
    let mut missing = Vec::new();
    let dir = [&configured, &own].into_iter().find(|d| crate::stt::find_server(d).is_some()).cloned().unwrap_or_else(|| {
        missing.push(component(server_id));
        own.clone()
    });
    // the model already named in the settings, then the one this computer would get
    let named = if picked.is_none() { model_in(&configured, &s.whisper_model) } else { configured.join(model.file_name()) };
    let have = [named, configured.join(model.file_name()), own.join(model.file_name())].into_iter().find(|p| p.is_file());
    let model_path = have.unwrap_or_else(|| {
        missing.push(model);
        own.join(model.file_name())
    });
    SpeechPlan { dir, model: model_path, missing }
}

/// The hands-free step's missing downloads.
pub fn vad_missing() -> Vec<&'static Component> {
    let mut v = Vec::new();
    if !vad_model().is_file() {
        v.push(component("silero"));
    }
    if !crate::vad::runtime_present() {
        v.push(component("onnxruntime"));
    }
    v
}

// ---------------------------------------------------------------- what can be downloaded

pub struct Component {
    pub id: &'static str,
    pub name: &'static str,
    pub url: &'static str,
    pub size: u64,
    pub sha256: &'static str,
    pub licence: &'static str,
    /// the site, as shown to the user before the download
    pub from: &'static str,
    /// room needed once unpacked (0 for a plain file)
    pub unpacked: u64,
    /// for a zip: the file that must be in it
    pub wanted: Option<&'static str>,
    /// for a zip: take only the wanted file
    pub only_wanted: bool,
    /// folder under the tools folder (zip), or the file's path under it
    pub target: &'static str,
}

impl Component {
    pub fn file_name(&self) -> &'static str {
        self.url.rsplit('/').next().unwrap_or(self.id)
    }
}

pub const COMPONENTS: [Component; 7] = [
    Component { id: "whisper-cuda", name: "Whisper for NVIDIA cards", url: "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-win-cuda-12.4.0-x64.zip", size: 735_571_214, sha256: "34f872ce724ca1ff0a4afca481853e5ee74250f8cb22153e499f953562846039", licence: "MIT", from: "github.com (ggml-org)", unpacked: 2_200_000_000, wanted: Some("whisper-server.exe"), only_wanted: false, target: r"whisper\bin" },
    Component { id: "whisper-cpu", name: "Whisper for the processor", url: "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-x64.zip", size: 9_168_428, sha256: "ecca07b277d943e9b9f4712856a144b857271a6b333104e511e1988e80db582b", licence: "MIT", from: "github.com (ggml-org)", unpacked: 60_000_000, wanted: Some("whisper-server.exe"), only_wanted: false, target: r"whisper\bin" },
    Component { id: "model-turbo", name: "Speech model (large turbo)", url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-large-v3-turbo-q5_0.bin", size: 574_041_195, sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2", licence: "MIT", from: "huggingface.co (ggerganov)", unpacked: 0, wanted: None, only_wanted: false, target: r"whisper\ggml-large-v3-turbo-q5_0.bin" },
    Component { id: "model-small", name: "Speech model (small English)", url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-small.en-q5_1.bin", size: 190_098_681, sha256: "bfdff4894dcb76bbf647d56263ea2a96645423f1669176f4844a1bf8e478ad30", licence: "MIT", from: "huggingface.co (ggerganov)", unpacked: 0, wanted: None, only_wanted: false, target: r"whisper\ggml-small.en-q5_1.bin" },
    Component { id: "silero", name: "Silero voice detector", url: "https://raw.githubusercontent.com/snakers4/silero-vad/57053ec6ef95ab4704d380e3ff5b98c2f093586c/src/silero_vad/data/silero_vad.onnx", size: 2_204_103, sha256: "f6f4407b41e05e277e7f5cfd9b9ae957b1dfe763c6076a934734c0b448e09b31", licence: "MIT", from: "raw.githubusercontent.com (snakers4)", unpacked: 0, wanted: None, only_wanted: false, target: r"silero-vad\silero_vad.onnx" },
    Component { id: "onnxruntime", name: "ONNX Runtime 1.32.0", url: "https://github.com/microsoft/onnxruntime/releases/download/v1.32.0/onnxruntime-win-x64-1.32.0.zip", size: 96_945_131, sha256: "aaa1d04fcf86bd31e84b90bc0cbde80e632bd0720dcc5d8ba05c4fe45c09d127", licence: "MIT", from: "github.com (microsoft)", unpacked: 600_000_000, wanted: Some("onnxruntime.dll"), only_wanted: true, target: "onnxruntime" },
    Component { id: "speaker", name: "WeSpeaker voice check", url: "https://huggingface.co/Wespeaker/wespeaker-voxceleb-resnet34/resolve/ff1ac5bca8ef11e90662b879aa923979e0bd277b/voxceleb_resnet34.onnx", size: 26_534_127, sha256: "9fea6516d7ad6bf0a76c7689f5a49b65d330fad6dde96c91bb4435ffbfe056a1", licence: "Apache-2.0", from: "huggingface.co (Wespeaker)", unpacked: 0, wanted: None, only_wanted: false, target: r"speaker\voxceleb_resnet34.onnx" },
];

pub fn component(id: &str) -> &'static Component {
    COMPONENTS.iter().find(|c| c.id == id).expect("a listed component")
}

pub const KEY_URL: &str = "https://aistudio.google.com/apikey";
pub const VC_URL: &str = "https://aka.ms/vs/17/release/vc_redist.x64.exe";
pub const OLLAMA_URL: &str = "https://ollama.com/download/windows";
pub const EVERYTHING_URL: &str = "https://www.voidtools.com/downloads/";
pub const PULL_COMMAND: &str = "ollama pull embeddinggemma";
pub const PRIVACY_LINE: &str = "Brian sends pictures of your screen to Google. On a free key Google may use them and people may review them, so keep nothing confidential on screen.";

// ---------------------------------------------------------------- the Gemini key check

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyCheck {
    Works,
    /// the key is right, but its allowance is used up for now
    LimitReached,
    /// the listing proved the key, but the tiny answer did not come in time, twice
    Slow,
    WrongKey,
    NoInternet,
    NotAllowed,
    ModelUnavailable,
    Timeout,
    ServerBusy,
    Other(u16),
}

impl KeyCheck {
    pub fn passed(self) -> bool {
        matches!(self, KeyCheck::Works | KeyCheck::LimitReached | KeyCheck::Slow)
    }

    /// The words shown. They are fixed text: nothing Google sent, and never the key.
    pub fn message(self) -> String {
        match self {
            KeyCheck::Works => "The key works.".into(),
            KeyCheck::LimitReached => "The key is right, but its free limit is used up for now. You can go on and try commands later.".into(),
            KeyCheck::Slow => "The key is right, but Google was slow just now.".into(),
            KeyCheck::WrongKey => "Google does not accept this key. Copy it again from the key page.".into(),
            KeyCheck::NoInternet => "Google could not be reached. Check your internet connection, then try again.".into(),
            KeyCheck::NotAllowed => "This key may not be used here. Your account or your region does not allow the Gemini API.".into(),
            KeyCheck::ModelUnavailable => "The key is accepted, but the chosen model is not available to it. Change the model in Settings > General.".into(),
            KeyCheck::Timeout => "Google took too long to answer. Try again.".into(),
            KeyCheck::ServerBusy => "Google's servers are busy. Try again in a minute.".into(),
            KeyCheck::Other(n) => format!("Google refused the check (error {n}). Try again."),
        }
    }
}

/// `status` 0 means no answer arrived; `detail` is the error text, used only to tell cases apart.
pub fn classify(status: u16, detail: &str) -> KeyCheck {
    let d = detail.to_lowercase();
    let bad_key = d.contains("api key not valid") || d.contains("api_key_invalid") || d.contains("api key expired") || d.contains("leaked");
    match status {
        0 if d.contains("timed out") => KeyCheck::Timeout,
        0 => KeyCheck::NoInternet,
        429 => KeyCheck::LimitReached,
        _ if bad_key => KeyCheck::WrongKey,
        401 => KeyCheck::WrongKey,
        403 => KeyCheck::NotAllowed,
        400 if d.contains("location") || d.contains("failed_precondition") || d.contains("free tier") => KeyCheck::NotAllowed,
        404 => KeyCheck::ModelUnavailable,
        500..=599 => KeyCheck::ServerBusy,
        n => KeyCheck::Other(n),
    }
}

/// List the models, then ask the chosen model for one tiny answer.
pub fn check_key(key: &str, model: &str) -> KeyCheck {
    let key = key.trim();
    // a key is one word of plain characters; anything else cannot even be sent
    if key.is_empty() || !key.chars().all(|c| c.is_ascii_graphic()) {
        return KeyCheck::WrongKey;
    }
    crate::blocking::block_on(async {
        let listed = tokio::time::timeout(std::time::Duration::from_secs(20), crate::gemini::list_models(key)).await;
        let limited = match listed {
            Err(_) => return KeyCheck::Timeout,
            Ok(Err(e)) => {
                let status = e.downcast_ref::<crate::gemini::ApiError>().map_or(0, |a| a.status);
                match classify(status, &e.to_string()) {
                    KeyCheck::LimitReached => true,
                    other => return other,
                }
            }
            Ok(Ok(_)) => false,
        };
        // one more try when the answer is slow or the servers are busy
        let mut tries = 0;
        loop {
            tries += 1;
            let got = match crate::gemini::probe(key, model).await {
                Ok(()) if !limited => KeyCheck::Works,
                Ok(()) => KeyCheck::LimitReached,
                Err((status, detail)) => classify(status, &detail),
            };
            if !matches!(got, KeyCheck::Timeout | KeyCheck::ServerBusy) {
                return got;
            }
            if tries == 2 {
                return if limited { KeyCheck::LimitReached } else { KeyCheck::Slow };
            }
        }
    })
}

#[derive(Clone, Debug, PartialEq)]
pub enum MemoryCheck {
    Ready,
    NotInstalled,
    DidNotStart,
    ModelMissing,
    NoAnswer,
}

impl MemoryCheck {
    pub fn message(&self) -> String {
        match self {
            MemoryCheck::Ready => "Better memory is ready.".into(),
            MemoryCheck::NotInstalled => "Ollama is not installed. It is optional.".into(),
            MemoryCheck::DidNotStart => "Ollama is installed but did not start. Start it yourself, then check again.".into(),
            MemoryCheck::ModelMissing => format!("Ollama is running, but the memory model is missing. Run: {PULL_COMMAND}"),
            MemoryCheck::NoAnswer => "The memory model did not answer. Try again in a moment.".into(),
        }
    }
}

/// Ask for one embedding the way the app does, which starts Ollama when it is not running.
pub fn check_memory_model(s: &Settings) -> MemoryCheck {
    use crate::memory::Embedder;
    let Some(e) = crate::local::LocalEmbedder::new(s, true).map(|e| e.patient(s)) else { return MemoryCheck::NoAnswer };
    if e.embed(&["hello".to_string()]).is_ok() {
        return MemoryCheck::Ready;
    }
    let (up, has) = crate::blocking::block_on(async { (crate::local::running().await, crate::local::model_installed(&s.embed_model).await) });
    memory_fault(up, has, crate::local::find_ollama(&ollama_exe(s), std::env::var("LOCALAPPDATA").ok().as_deref()).is_some())
}

pub fn memory_fault(running: bool, has_model: bool, installed: bool) -> MemoryCheck {
    match (running, has_model) {
        (true, false) => MemoryCheck::ModelMissing,
        (true, true) => MemoryCheck::NoAnswer,
        _ if installed => MemoryCheck::DidNotStart,
        _ => MemoryCheck::NotInstalled,
    }
}

#[cfg(test)]
#[path = "setup_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "setup_net_tests.rs"]
pub(crate) mod net_tests;
