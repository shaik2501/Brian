//! Local Whisper transcription via a hidden whisper-server.exe child (kept loaded on the GPU).
use crate::helpers::Helper;
use crate::settings::Settings;
use anyhow::{anyhow, Result};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const PROMPT: &str = "Brian, Chrome, YouTube, Gmail, Notepad, tab, search, click, open, type, scroll";

#[derive(Clone, Debug)]
enum State {
    NotStarted,
    /// stopped to free memory; the next voice command starts it again
    Idle,
    Starting,
    Ready(u16),
    Failed(String),
}

fn state() -> &'static Mutex<State> {
    static S: OnceLock<Mutex<State>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(State::NotStarted))
}

fn child_slot() -> &'static Mutex<Option<Helper>> {
    static C: OnceLock<Mutex<Option<Helper>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(None))
}

/// whisper-server.exe in this folder or a subfolder.
pub fn find_server(dir: &Path) -> Option<PathBuf> {
    find_exe(dir, 0)
}

fn find_exe(dir: &Path, depth: u32) -> Option<PathBuf> {
    if depth > 4 {
        return None;
    }
    let rd = std::fs::read_dir(dir).ok()?;
    let mut subs = Vec::new();
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            subs.push(p);
        } else if p.file_name().map_or(false, |n| n.eq_ignore_ascii_case("whisper-server.exe")) {
            return Some(p);
        }
    }
    subs.into_iter().find_map(|d| find_exe(&d, depth + 1))
}

fn free_port() -> Result<u16> {
    let l = std::net::TcpListener::bind("127.0.0.1:0")?;
    Ok(l.local_addr()?.port())
}

fn http() -> reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    crate::blocking::http_client(&C, || {
        reqwest::Client::builder()
            .no_proxy()
            .http1_only()
            .tcp_nodelay(true)
            .pool_max_idle_per_host(2)
            .timeout(Duration::from_secs(30))
            .build()
            .expect("stt client")
    })
}

fn launch(s: &Settings) -> Result<u16> {
    let (dir, model) = crate::setup::whisper_place(s);
    let exe = find_exe(&dir, 0).ok_or_else(|| anyhow!("whisper-server.exe not found under {}", dir.display()))?;
    if !model.is_file() {
        return Err(anyhow!("Whisper model not found: {}", model.display()));
    }
    // discover supported flags
    let help = Command::new(&exe)
        .arg("--help")
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .output()
        .map(|o| format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
        .unwrap_or_default();
    look_for_card();
    let here = CARD_HERE.load(Ordering::SeqCst);
    HERE_AT_LAUNCH.store(here, Ordering::SeqCst);
    ON_CPU.store(false, Ordering::SeqCst);
    let threads = if here && CARD_KNOWN.load(Ordering::SeqCst) { 4 } else { cpu_threads(std::thread::available_parallelism().map_or(4, |n| n.get())) };
    let port = free_port()?;
    let mut cmd = Command::new(&exe);
    cmd.current_dir(exe.parent().unwrap_or(&dir))
        .arg("-m").arg(&model)
        .arg("--host").arg("127.0.0.1")
        .arg("--port").arg(port.to_string())
        .arg("-l").arg(if s.whisper_language.trim().is_empty() { "en" } else { s.whisper_language.trim() })
        .arg("-t").arg(threads.to_string());
    // flash attention: explicit enable flag only exists in builds where it is off by default
    if help.contains("--flash-attn") && !help.contains("--no-flash-attn") {
        cmd.arg("-fa");
    }
    if help.contains("--prompt") {
        cmd.arg("--prompt").arg(PROMPT);
    }
    let mut child = cmd.creation_flags(CREATE_NO_WINDOW).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn()?;
    if let Some(err) = child.stderr.take() {
        std::thread::Builder::new()
            .name("whisper-output".into())
            .spawn(move || {
                use std::io::BufRead;
                let mut r = std::io::BufReader::new(err);
                let mut line = Vec::new();
                while matches!(r.read_until(b'\n', &mut line), Ok(n) if n > 0) {
                    if let Some(cpu) = gpu_line(&String::from_utf8_lossy(&line)) {
                        ON_CPU.store(cpu, Ordering::SeqCst);
                        if cpu {
                            crate::runlog::line("whisper is running without the graphics card");
                        }
                    }
                    line.clear();
                }
            })
            .ok();
    }
    *child_slot().lock().unwrap() = Some(Helper::adopt(child, &exe.to_string_lossy()));
    Ok(port)
}

/// Recordings being transcribed right now: the server is never stopped under them.
static IN_USE: AtomicUsize = AtomicUsize::new(0);
/// Listening without the key is on: the server is not stopped then either.
static LISTENING: AtomicBool = AtomicBool::new(false);

pub fn set_listening(on: bool) {
    LISTENING.store(on, Ordering::SeqCst);
}

/// Can speech be transcribed on this computer? Err is what to tell the user.
pub fn local_available(s: &Settings) -> std::result::Result<(), &'static str> {
    if s.stt != "whisper" {
        return Err("I can't listen: speech recognition is set to Gemini, and listening only uses the one on this computer.");
    }
    let (dir, model) = crate::setup::whisper_place(s);
    if find_exe(&dir, 0).is_none() || !model.is_file() {
        return Err("I can't listen: speech recognition on this computer isn't installed (Whisper or its model is missing).");
    }
    wake(s);
    start(s);
    if matches!(*state().lock().unwrap(), State::Failed(_)) {
        return Err("I can't listen: speech recognition on this computer could not start.");
    }
    Ok(())
}

/// The last voice command (or server start).
static USED: Mutex<Option<Instant>> = Mutex::new(None);

struct InUse;

impl InUse {
    fn new() -> InUse {
        IN_USE.fetch_add(1, Ordering::SeqCst);
        InUse
    }
}

impl Drop for InUse {
    fn drop(&mut self) {
        touch();
        IN_USE.fetch_sub(1, Ordering::SeqCst);
    }
}

fn touch() {
    *USED.lock().unwrap() = Some(Instant::now());
}

/// A voice command begins (talk key, double-click, phone audio): start the server again if it was stopped to free
/// memory. The recording is transcribed once it is ready.
pub fn wake(s: &Settings) {
    touch();
    let st = state().lock().unwrap().clone();
    // loads while the user is still speaking; a recording made meanwhile waits for it
    if matches!(st, State::Idle) || (s.free_idle_memory && matches!(st, State::Failed(_))) {
        crate::runlog::line("whisper starting again");
        start(s);
    }
}

/// The last load: how long it took and whether it ran on the graphics card.
static LAST_LOAD: Mutex<Option<(u128, bool)>> = Mutex::new(None);
/// A server that took longer than this to load is not stopped to save memory.
const QUICK_LOAD_MS: u128 = 4000;

/// The graphics card is there and in use, as far as known now.
fn card_now() -> bool {
    CARD_KNOWN.load(Ordering::SeqCst) && CARD_HERE.load(Ordering::SeqCst) && !ON_CPU.load(Ordering::SeqCst)
}

fn quick_to_reload(last: Option<(u128, bool)>, card: bool) -> bool {
    card && last.is_some_and(|(ms, on_card)| on_card && ms < QUICK_LOAD_MS)
}

/// One look at the idle rule. With the setting off, a server stopped earlier comes back.
fn idle_tick(s: &Settings, recording: bool, limit: Duration) {
    idle_tick_with(s, recording, limit, false, Duration::MAX);
}

/// `low`: memory is short, so a server quiet for `low_limit` is stopped too (also while listening: speech wakes it),
/// but only one that is quick to load again.
/// The "Free memory when idle" setting keeps its own rule and limit.
fn idle_tick_with(s: &Settings, recording: bool, limit: Duration, low: bool, low_limit: Duration) {
    // without the card a load is slow: one stopped for memory is then loaded again before it is needed
    if !s.free_idle_memory && (!low || !card_now()) {
        let idle = matches!(*state().lock().unwrap(), State::Idle);
        if idle {
            start(s);
        }
        return;
    }
    let mut st = state().lock().unwrap();
    let quiet = USED.lock().unwrap().map_or(Duration::ZERO, |t| t.elapsed());
    let ready = matches!(*st, State::Ready(_));
    let busy = recording || IN_USE.load(Ordering::SeqCst) > 0;
    let by_setting = s.free_idle_memory && crate::idle::due(ready, busy || LISTENING.load(Ordering::SeqCst), quiet, limit);
    let by_memory = low && quick_to_reload(*LAST_LOAD.lock().unwrap(), card_now()) && crate::idle::due(ready, busy || JOB_BUSY.load(Ordering::SeqCst), quiet, low_limit);
    if !by_setting && !by_memory {
        return;
    }
    // taken out under the state lock, so a restart can't have its new child killed
    child_slot().lock().unwrap().take();
    *st = State::Idle;
    crate::runlog::line(if by_setting { "whisper stopped (idle)" } else { "whisper stopped (low memory)" });
}

/// Memory is short and something else needs it now: stop a server that has been quiet for `quiet`.
pub fn free_for_low_memory(quiet: Duration) {
    idle_tick_with(&Settings::default(), false, Duration::MAX, true, quiet);
}

/// Stop the server after a long time without a voice command, when the setting asks for it.
pub fn watch_idle(settings: Arc<RwLock<Settings>>, recording: Arc<AtomicBool>) {
    let limit = crate::idle::limit(crate::idle::WHISPER_IDLE, "BRIAN_TEST_WHISPER_IDLE_SECS");
    let low_limit = crate::idle::limit(crate::idle::WHISPER_LOW_IDLE, "BRIAN_TEST_WHISPER_LOW_SECS");
    let mut tick = 0u32;
    let mut low = false;
    std::thread::Builder::new()
        .name("whisper-idle".into())
        .spawn(move || loop {
            std::thread::sleep(Duration::from_secs(1));
            let s = settings.read().unwrap().clone();
            tick += 1;
            if s.stt == "whisper" && tick % 5 == 0 {
                card_tick(&s, recording.load(Ordering::SeqCst));
            }
            low = crate::memguard::low_ram(low, crate::memmon::ram_free_mb());
            idle_tick_with(&s, recording.load(Ordering::SeqCst), limit, low, low_limit);
        })
        .ok();
}

/// Start the server in the background (idempotent). Safe to call at app start.
pub fn start(s: &Settings) {
    if s.stt != "whisper" {
        return;
    }
    {
        let mut st = state().lock().unwrap();
        if matches!(*st, State::Starting | State::Ready(_)) {
            return;
        }
        *st = State::Starting;
    }
    touch();
    let s = s.clone();
    std::thread::Builder::new()
        .name("whisper-start".into())
        .spawn(move || {
            let res = (|| -> Result<u16> {
                let _ = http(); // build the client (TLS init) before the first real request
                let tl = Instant::now();
                let port = launch(&s)?;
                let t = Instant::now();
                let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
                loop {
                    if let Some(c) = child_slot().lock().unwrap().as_mut() {
                        if let Ok(Some(status)) = c.try_wait() {
                            return Err(anyhow!("whisper-server exited early ({status})"));
                        }
                    }
                    let ok = rt.block_on(async { http().get(format!("http://127.0.0.1:{port}/")).timeout(Duration::from_secs(2)).send().await.is_ok() });
                    if ok {
                        let lang = if s.whisper_language.trim().is_empty() { "en".to_string() } else { s.whisper_language.trim().to_string() };
                        let _ = rt.block_on(async {
                            let part = reqwest::multipart::Part::bytes(silence_wav(0.5)).file_name("warmup.wav").mime_str("audio/wav")?;
                            let form = reqwest::multipart::Form::new().part("file", part).text("response_format", "json").text("temperature", "0.0").text("language", lang);
                            http().post(format!("http://127.0.0.1:{port}/inference")).multipart(form).send().await?.bytes().await?;
                            Ok::<(), anyhow::Error>(())
                        });
                        *STARTUP_MS.lock().unwrap() = Some(tl.elapsed().as_millis());
                        *LAST_LOAD.lock().unwrap() = Some((tl.elapsed().as_millis(), card_now()));
                        return Ok(port);
                    }
                    if t.elapsed() > Duration::from_secs(90) {
                        return Err(anyhow!("whisper-server did not become ready within 90 s"));
                    }
                    std::thread::sleep(Duration::from_millis(60));
                }
            })();
            *state().lock().unwrap() = match res {
                Ok(p) => State::Ready(p),
                Err(e) => State::Failed(format!("{e}")),
            };
        })
        .ok();
}

/// The setup installed or moved Whisper: start the server again with the settings of now.
pub fn restart(s: &Settings) {
    {
        let mut st = state().lock().unwrap();
        child_slot().lock().unwrap().take(); // dropping it ends it
        *st = State::NotStarted;
    }
    start(s);
}

#[derive(Debug, PartialEq, Eq)]
pub enum CheckError {
    Missing,
    /// Windows could not load a runtime library the program needs
    NeedsRuntime,
    Stopped,
    NoAnswer,
}

impl std::fmt::Display for CheckError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            CheckError::Missing => "The speech program or its model is missing.",
            CheckError::NeedsRuntime => "Windows is missing the Microsoft Visual C++ runtime that the speech program needs.",
            CheckError::Stopped => "The speech program started and then stopped.",
            CheckError::NoAnswer => "The speech program did not answer a test recording.",
        })
    }
}

/// The exit code of a program whose DLL is missing (0xC0000135).
const DLL_NOT_FOUND: i32 = 0xC000_0135u32 as i32;

/// The setup's check: a server of its own is started, given a short recording and stopped.
pub fn check(dir: &Path, model: &Path, lang: &str) -> std::result::Result<(), CheckError> {
    use windows::Win32::System::Diagnostics::Debug::{SetErrorMode, SEM_FAILCRITICALERRORS};
    let exe = find_exe(dir, 0).filter(|_| model.is_file()).ok_or(CheckError::Missing)?;
    let port = free_port().map_err(|_| CheckError::NoAnswer)?;
    let lang = if lang.trim().is_empty() { "en" } else { lang.trim() }.to_string();
    // no Windows error box for a missing DLL: the exit code says it
    unsafe { SetErrorMode(SEM_FAILCRITICALERRORS) };
    let mut child = Command::new(&exe)
        .current_dir(exe.parent().unwrap_or(dir))
        .arg("-m").arg(model)
        .args(["--host", "127.0.0.1", "--port"]).arg(port.to_string())
        .args(["-l", &lang, "-t"]).arg(cpu_threads(std::thread::available_parallelism().map_or(4, |n| n.get())).to_string())
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| CheckError::Stopped)?;
    crate::helpers::tie(&child, &exe.to_string_lossy());
    let r = crate::blocking::block_on(async {
        let t = Instant::now();
        let at = format!("http://127.0.0.1:{port}/");
        while http().get(&at).timeout(Duration::from_secs(2)).send().await.is_err() {
            if let Ok(Some(status)) = child.try_wait() {
                return Err(if status.code() == Some(DLL_NOT_FOUND) { CheckError::NeedsRuntime } else { CheckError::Stopped });
            }
            if t.elapsed() > Duration::from_secs(180) {
                return Err(CheckError::NoAnswer);
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let part = reqwest::multipart::Part::bytes(silence_wav(1.0)).file_name("check.wav").mime_str("audio/wav").map_err(|_| CheckError::NoAnswer)?;
        let form = reqwest::multipart::Form::new().part("file", part).text("response_format", "json").text("language", lang.clone());
        let resp = http().post(format!("{at}inference")).multipart(form).timeout(Duration::from_secs(180)).send().await.map_err(|_| CheckError::NoAnswer)?;
        let body = resp.text().await.map_err(|_| CheckError::NoAnswer)?;
        match serde_json::from_str::<serde_json::Value>(&body) {
            Ok(v) if v["text"].is_string() => Ok(()),
            _ => Err(CheckError::NoAnswer),
        }
    });
    let _ = child.kill();
    let _ = child.wait();
    r
}

async fn wait_ready() -> Result<u16> {
    let t = Instant::now();
    loop {
        match state().lock().unwrap().clone() {
            State::Ready(p) => return Ok(p),
            State::Failed(e) => return Err(anyhow!("Whisper server unavailable: {e}")),
            State::Idle => return Err(anyhow!("Whisper server is stopped")),
            State::NotStarted => return Err(anyhow!("Whisper server not started")),
            State::Starting => {}
        }
        if t.elapsed() > Duration::from_secs(60) {
            return Err(anyhow!("Whisper server still loading"));
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

// ---------------------------------------------------------------- with and without the graphics card

pub const SLOW_NOTE: &str = "Your NVIDIA graphics card is off, so understanding speech is slow. Plug in the charger or turn the card on in Armoury Crate.";

/// An NVIDIA card belongs to this computer / is there right now (cheap device-list reads that do not wake it).
static CARD_KNOWN: AtomicBool = AtomicBool::new(false);
static CARD_HERE: AtomicBool = AtomicBool::new(true);
/// The running server said it found no graphics card; and whether the card was there when it was started.
static ON_CPU: AtomicBool = AtomicBool::new(false);
static HERE_AT_LAUNCH: AtomicBool = AtomicBool::new(true);
/// A job is running: the server is not restarted under it.
static JOB_BUSY: AtomicBool = AtomicBool::new(false);

pub fn set_job(busy: bool) {
    JOB_BUSY.store(busy, Ordering::SeqCst);
}

pub fn nvidia_listed(present_only: bool) -> bool {
    use windows::core::w;
    use windows::Win32::Devices::DeviceAndDriverInstallation::*;
    let class = w!("{4d36e968-e325-11ce-bfc1-08002be10318}"); // display adapters
    let flags = CM_GETIDLIST_FILTER_CLASS | if present_only { CM_GETIDLIST_FILTER_PRESENT } else { 0 };
    let mut len = 0u32;
    unsafe {
        if CM_Get_Device_ID_List_SizeW(&mut len, class, flags) != CR_SUCCESS || len == 0 {
            return false;
        }
        let mut buf = vec![0u16; len as usize];
        if CM_Get_Device_ID_ListW(class, &mut buf, flags) != CR_SUCCESS {
            return false;
        }
        String::from_utf16_lossy(&buf).to_uppercase().contains("VEN_10DE")
    }
}

fn look_for_card() {
    let here = nvidia_listed(true);
    CARD_HERE.store(here, Ordering::SeqCst);
    CARD_KNOWN.store(here || nvidia_listed(false), Ordering::SeqCst);
}

fn slow(known: bool, here: bool, on_cpu: bool) -> bool {
    known && (!here || on_cpu)
}

/// The line to show while speech is being understood without the graphics card.
pub fn slow_note(s: &Settings) -> Option<&'static str> {
    (s.stt == "whisper" && slow(CARD_KNOWN.load(Ordering::SeqCst), CARD_HERE.load(Ordering::SeqCst), ON_CPU.load(Ordering::SeqCst))).then_some(SLOW_NOTE)
}

/// Restart when the card came or went since the server started, and nothing is being said, heard or done.
fn restart_due(ready: bool, here: bool, here_at_launch: bool, occupied: bool) -> bool {
    ready && here != here_at_launch && !occupied
}

fn card_tick(s: &Settings, recording: bool) {
    let was = CARD_HERE.load(Ordering::SeqCst);
    look_for_card();
    let here = CARD_HERE.load(Ordering::SeqCst);
    if was != here {
        crate::runlog::line(if here { "graphics card is back" } else { "graphics card is gone" });
    }
    {
        let mut st = state().lock().unwrap();
        let occupied = recording || JOB_BUSY.load(Ordering::SeqCst) || IN_USE.load(Ordering::SeqCst) > 0;
        if !restart_due(matches!(*st, State::Ready(_)), here, HERE_AT_LAUNCH.load(Ordering::SeqCst), occupied) {
            return;
        }
        child_slot().lock().unwrap().take(); // dropping it ends it
        *st = State::NotStarted;
    }
    crate::runlog::line("whisper starting again for the graphics card change");
    start(s);
}

/// What the server writes about the graphics card as it loads; its output is read to the end so it never blocks.
fn gpu_line(line: &str) -> Option<bool> {
    if line.contains("no GPU found") {
        Some(true)
    } else if line.contains("whisper_backend_init_gpu: using") {
        Some(false)
    } else {
        None
    }
}

/// Without the card: every logical processor (16 beat 8 by a quarter on this laptop), and only as much of the model's 30 s window as the recording needs.
fn cpu_threads(logical: usize) -> usize {
    logical.clamp(4, 16)
}

/// Encoder frames (50 a second) for a recording of this length, never below the floor measured as safe.
fn audio_ctx(wav_len: usize) -> u32 {
    let secs = wav_len.saturating_sub(44) as f32 / 32_000.0;
    (((secs + 1.0) * 50.0) as u32 + 1).clamp(AUDIO_CTX_MIN, 1500)
}
const AUDIO_CTX_MIN: u32 = 768;

/// Whisper's known failure on long or noisy sound: the same words over and over.
pub fn is_repetition_loop(text: &str) -> bool {
    let words: Vec<String> = text.to_lowercase().split_whitespace().map(|w| w.chars().filter(|c| c.is_alphanumeric()).collect::<String>()).filter(|w| !w.is_empty()).collect();
    (1..=8).any(|p| {
        // a single word needs six in a row, a phrase four; either way most of the text
        let need = if p == 1 { 6 } else { 4 };
        let (mut run, mut best) = (0, 0);
        for i in p..words.len() {
            run = if words[i] == words[i - p] { run + 1 } else { 0 };
            best = best.max(run);
        }
        let covered = best + p;
        best > 0 && covered >= need * p && covered * 2 >= words.len()
    })
}

/// (peak, rms) of a 16-bit mono PCM WAV (44-byte header assumed from our own writer).
fn wav_levels(wav: &[u8]) -> (f32, f32) {
    let data = wav.get(44..).unwrap_or(&[]);
    let mut peak = 0f32;
    let mut sum = 0f64;
    let mut n = 0usize;
    for c in data.chunks_exact(2) {
        let v = i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0;
        peak = peak.max(v.abs());
        sum += (v * v) as f64;
        n += 1;
    }
    (peak, if n > 0 { (sum / n as f64).sqrt() as f32 } else { 0.0 })
}

fn clean(text: &str, rms: f32) -> String {
    let t = text.trim().to_string();
    let l = t.to_lowercase();
    let stripped: String = l.chars().filter(|c| c.is_alphanumeric() || c.is_whitespace()).collect::<String>().trim().to_string();
    let bracketed = (t.starts_with('[') && t.ends_with(']')) || (t.starts_with('(') && t.ends_with(')')) || (t.starts_with('*') && t.ends_with('*'));
    if bracketed || l.contains("[blank_audio]") {
        return String::new();
    }
    let ghosts = ["thank you", "thanks for watching", "you", "bye", "thanks", "thank you for watching"];
    if rms < 0.01 && ghosts.contains(&stripped.as_str()) {
        return String::new();
    }
    t
}

static HINT: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Words to listen for while a question with choices is open ("Ivy", "Ivan", "Nook"); empty clears it.
pub fn set_hint(words: Vec<String>) {
    *HINT.lock().unwrap() = words;
}

/// The open choices first, then real names. While a permission card waits, only its own words: nothing may bend them.
fn build_prompt(hint: &[String], names: &[String]) -> String {
    let card = hint.first().is_some_and(|h| h.starts_with("Say allow"));
    let mut words: Vec<&str> = hint.iter().map(String::as_str).collect();
    if !card {
        words.extend(names.iter().map(String::as_str).filter(|n| !hint.iter().any(|h| h == n)));
    }
    if words.is_empty() {
        PROMPT.to_string()
    } else {
        format!("{PROMPT}, {}", words.join(", "))
    }
}

/// What was transcribed lately (memory only), to know that a command was spoken.
static HEARD: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn note_heard(text: &str) {
    let w = crate::soundlike::words(text).join(" ");
    if !w.is_empty() {
        let mut h = HEARD.lock().unwrap();
        h.push(w);
        if h.len() > 6 {
            h.remove(0);
        }
    }
}

/// These words came by voice (they are all of, or a part of, something just heard).
pub fn was_spoken(cmd: &str) -> bool {
    let w = format!(" {} ", crate::soundlike::words(cmd).join(" "));
    w.len() > 2 && HEARD.lock().unwrap().iter().any(|h| format!(" {h} ").contains(&w))
}

pub async fn transcribe(wav: &[u8], s: &Settings) -> Result<String> {
    let text = heard(wav, s).await?;
    Ok(if is_repetition_loop(&text) { String::new() } else { text })
}

/// As `transcribe`, but a repetition loop comes back as it is, so listening can say it did not catch that.
pub async fn heard(wav: &[u8], s: &Settings) -> Result<String> {
    let _using = InUse::new();
    wake(s);
    let port = wait_ready().await?;
    let part = reqwest::multipart::Part::bytes(wav.to_vec()).file_name("audio.wav").mime_str("audio/wav")?;
    let mut form = reqwest::multipart::Form::new()
        .part("file", part)
        .text("response_format", "json")
        .text("temperature", "0.0")
        .text("temperature_inc", "0.0")
        .text("language", if s.whisper_language.trim().is_empty() { "en".to_string() } else { s.whisper_language.trim().to_string() });
    // the choices of an open question and real names help Whisper tell "Ivy" from "Ivan"
    let hint = HINT.lock().unwrap().clone();
    let names = crate::hearing::prompt_names();
    if !hint.is_empty() || !names.is_empty() {
        form = form.text("prompt", build_prompt(&hint, &names));
    }
    if ON_CPU.load(Ordering::SeqCst) || (CARD_KNOWN.load(Ordering::SeqCst) && !CARD_HERE.load(Ordering::SeqCst)) {
        // greedy, and a shorter window: the two that matter on the processor
        form = form.text("audio_ctx", audio_ctx(wav.len()).to_string()).text("beam_size", "1").text("best_of", "1");
    }
    let resp = http().post(format!("http://127.0.0.1:{port}/inference")).multipart(form).send().await.map_err(|e| anyhow!("whisper request failed: {}", e.without_url()))?;
    let status = resp.status();
    let body = resp.text().await.map_err(|e| anyhow!("whisper response: {}", e.without_url()))?;
    if !status.is_success() {
        return Err(anyhow!("whisper HTTP {}: {}", status.as_u16(), body.chars().take(200).collect::<String>()));
    }
    let v: serde_json::Value = serde_json::from_str(&body).map_err(|e| anyhow!("whisper JSON: {e}"))?;
    if let Some(err) = v["error"].as_str() {
        return Err(anyhow!("whisper error: {err}"));
    }
    let text = v["text"].as_str().unwrap_or("").replace('\n', " ");
    let (_, rms) = wav_levels(wav);
    let text = clean(&text.split_whitespace().collect::<Vec<_>>().join(" "), rms);
    note_heard(&text);
    Ok(text)
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SttTiming {
    pub ready_wait_ms: u128,
    pub request_ms: u128,
    pub total_ms: u128,
}

static STARTUP_MS: Mutex<Option<u128>> = Mutex::new(None);

/// Milliseconds from server launch to ready-and-warmed (None until then).
pub fn startup_ms() -> Option<u128> {
    *STARTUP_MS.lock().unwrap()
}

/// Wait until the server is ready (and warmed up).
pub async fn ready() -> Result<()> {
    wait_ready().await.map(|_| ())
}

fn silence_wav(secs: f32) -> Vec<u8> {
    let n = (16_000.0 * secs) as usize;
    let mut v = Vec::with_capacity(44 + n * 2);
    let data = (n * 2) as u32;
    v.extend_from_slice(b"RIFF");
    v.extend_from_slice(&(36 + data).to_le_bytes());
    v.extend_from_slice(b"WAVEfmt ");
    v.extend_from_slice(&16u32.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&16_000u32.to_le_bytes());
    v.extend_from_slice(&32_000u32.to_le_bytes());
    v.extend_from_slice(&2u16.to_le_bytes());
    v.extend_from_slice(&16u16.to_le_bytes());
    v.extend_from_slice(b"data");
    v.extend_from_slice(&data.to_le_bytes());
    v.resize(44 + n * 2, 0);
    v
}

/// Same as `transcribe` but also reports where the time went.
pub async fn transcribe_timed(wav: &[u8], s: &Settings) -> Result<(String, SttTiming)> {
    let t0 = Instant::now();
    let _using = InUse::new();
    wake(s);
    let _ = wait_ready().await?;
    let ready_wait_ms = t0.elapsed().as_millis();
    let t1 = Instant::now();
    let text = transcribe(wav, s).await?;
    Ok((text, SttTiming { ready_wait_ms, request_ms: t1.elapsed().as_millis(), total_ms: t0.elapsed().as_millis() }))
}

#[cfg(test)]
#[path = "stt_names_test.rs"]
mod names_test;

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    /// the tests that set the server's state take turns
    pub(super) static STATE_TESTS: Mutex<()> = Mutex::new(());

    /// The real speech server on a free port of its own: started, stopped by its handle and started again.
    #[test]
    #[ignore]
    fn real_whisper_reload_time_and_end_with_its_handle() {
        let s = Settings::default();
        let _g = STATE_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        for run in 1..=3 {
            *state().lock().unwrap() = State::Idle;
            let t = Instant::now();
            wake(&s);
            crate::blocking::block_on(wait_ready()).unwrap();
            println!("reload {run}: {} ms, on the card: {}", t.elapsed().as_millis(), card_now());
            let pid = child_slot().lock().unwrap().as_ref().unwrap().id();
            touch();
            idle_tick_with(&s, false, Duration::MAX, true, Duration::ZERO);
            if quick_to_reload(*LAST_LOAD.lock().unwrap(), card_now()) {
                assert!(matches!(*state().lock().unwrap(), State::Idle));
            } else {
                println!("slow to load: kept");
                assert!(matches!(*state().lock().unwrap(), State::Ready(_)));
                child_slot().lock().unwrap().take();
            }
            std::thread::sleep(Duration::from_millis(500));
            assert!(crate::helpers::identity(pid).is_none(), "the server is gone");
        }
        *state().lock().unwrap() = State::NotStarted;
    }

    #[test]
    fn repeated_words_are_recognised_as_a_loop() {
        let open = "open ".repeat(130);
        for t in [open.as_str(), "Open, open, open, open, open, open.", "the gray one, the gray one, the gray one, the gray one", "Brian, open my shopping list. Brian, open my shopping list. Brian, open my shopping list. Brian, open my shopping list."] {
            assert!(is_repetition_loop(t), "{t}");
        }
        for t in ["Yes.", "Yes, yes.", "no no no", "Brian, open my shopping list", "open the file and then open the folder and open the link", "scroll down, scroll down, scroll down", "I said go, go, go, go, go, go and they did not move at all until the whistle blew across the whole field"] {
            assert!(!is_repetition_loop(t), "{t}");
        }
    }

    #[test]
    fn without_the_card_it_says_so_and_restarts_when_it_is_back() {
        assert!(slow(true, false, false));
        assert!(slow(true, true, true));
        assert!(!slow(true, true, false));
        assert!(!slow(false, false, true), "a computer with no NVIDIA card is not told to turn one on");
        assert!(restart_due(true, true, false, false), "the card came back");
        assert!(restart_due(true, false, true, false), "the card went");
        assert!(!restart_due(true, true, false, true), "not during a job or a recording");
        assert!(!restart_due(true, true, true, false));
        assert!(!restart_due(false, true, false, false));
        assert_eq!(gpu_line("whisper_backend_init_gpu: no GPU found"), Some(true));
        assert_eq!(gpu_line("whisper_backend_init_gpu: using CUDA0 backend"), Some(false));
        assert_eq!(gpu_line("system_info: n_threads = 4"), None);
        assert_eq!((cpu_threads(16), cpu_threads(32), cpu_threads(2)), (16, 16, 4));
        assert_eq!(audio_ctx(44 + 32_000), AUDIO_CTX_MIN);
        assert_eq!(audio_ctx(44 + 32_000 * 20), 1051);
        assert_eq!(audio_ctx(44 + 32_000 * 60), 1500);
    }

    #[test]
    fn low_memory_stops_an_idle_server_and_it_stays_stopped_until_memory_is_back_or_speech_begins() {
        let _g = STATE_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let s = Settings { whisper_dir: "Z:\\no-such-folder".into(), ..Settings::default() };
        let m = Duration::from_secs(180);
        let ready = || *state().lock().unwrap() = State::Ready(1);
        let is = |idle: bool| assert_eq!(matches!(*state().lock().unwrap(), State::Idle), idle, "{:?}", state().lock().unwrap());
        let card = |here: bool| {
            CARD_KNOWN.store(true, Ordering::SeqCst);
            CARD_HERE.store(here, Ordering::SeqCst);
            ON_CPU.store(false, Ordering::SeqCst);
        };
        card(true);
        // never measured, slow last time, or loaded without the card: kept
        for last in [None, Some((12_500, true)), Some((1_800, false))] {
            *LAST_LOAD.lock().unwrap() = last;
            ready();
            idle_tick_with(&s, false, Duration::MAX, true, Duration::ZERO);
            is(false);
        }
        *LAST_LOAD.lock().unwrap() = Some((1_800, true));
        card(false); // the card went away since
        idle_tick_with(&s, false, Duration::MAX, true, Duration::ZERO);
        is(false);
        // the switch still wins: it stops a slow one too
        idle_tick_with(&Settings { free_idle_memory: true, ..s.clone() }, false, Duration::ZERO, true, Duration::ZERO);
        is(true);
        // stopped for memory, then the card goes: loaded again ahead of use
        idle_tick_with(&s, false, Duration::MAX, true, m);
        assert!(!matches!(*state().lock().unwrap(), State::Idle));
        std::thread::sleep(Duration::from_millis(100));
        card(true);
        ready();
        touch();
        idle_tick_with(&s, false, Duration::MAX, true, m);
        is(false); // used a moment ago
        idle_tick_with(&s, false, Duration::MAX, false, Duration::ZERO);
        is(false); // plenty of memory: nothing changes
        idle_tick_with(&s, true, Duration::MAX, true, Duration::ZERO);
        is(false); // recording
        set_job(true);
        idle_tick_with(&s, false, Duration::MAX, true, Duration::ZERO);
        is(false);
        set_job(false);
        set_listening(true);
        idle_tick_with(&s, false, Duration::MAX, true, Duration::ZERO);
        set_listening(false);
        is(true); // listening does not hold it: speech wakes it
        idle_tick_with(&s, false, Duration::MAX, true, Duration::ZERO);
        is(true); // not started again while memory is low
        wake(&s); // the talk key, the bubble, or speech heard hands-free
        assert!(!matches!(*state().lock().unwrap(), State::Idle));
        *state().lock().unwrap() = State::Idle;
        idle_tick_with(&s, false, Duration::MAX, false, m);
        is(false); // memory is back: loaded again
        std::thread::sleep(Duration::from_millis(100));
        *state().lock().unwrap() = State::NotStarted;
        *LAST_LOAD.lock().unwrap() = None;
        assert!(quick_to_reload(Some((3_999, true)), true) && !quick_to_reload(Some((4_000, true)), true));
    }

    #[test]
    fn a_recording_that_arrives_while_the_server_loads_waits_for_it() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut c, _) = l.accept().unwrap();
            let mut got = Vec::new();
            let mut b = [0u8; 4096];
            // the whole request: the multipart form ends with "--\r\n"
            while !got.ends_with(b"--\r\n") {
                let n = c.read(&mut b).unwrap();
                if n == 0 {
                    break;
                }
                got.extend_from_slice(&b[..n]);
            }
            let body = "{\"text\":\"open notepad\"}";
            write!(c, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        });
        let _g = STATE_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let s = Settings { free_idle_memory: true, ..Settings::default() };
        *state().lock().unwrap() = State::Starting;
        let ready = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            *state().lock().unwrap() = State::Ready(port);
        });
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let (text, t) = rt.block_on(transcribe_timed(&silence_wav(0.5), &s)).unwrap();
        assert_eq!(text, "open notepad");
        assert!(t.ready_wait_ms >= 200, "{}", t.ready_wait_ms);
        ready.join().unwrap();
        server.join().unwrap();

        // not while a recording is being made or transcribed, and not with the setting off
        idle_tick(&s, true, Duration::ZERO);
        {
            let _using = InUse::new();
            idle_tick(&s, false, Duration::ZERO);
        }
        idle_tick(&Settings::default(), false, Duration::ZERO);
        set_listening(true);
        idle_tick(&s, false, Duration::ZERO);
        set_listening(false);
        assert!(matches!(*state().lock().unwrap(), State::Ready(_)));
        idle_tick(&s, false, Duration::from_secs(600));
        assert!(matches!(*state().lock().unwrap(), State::Ready(_)));
        idle_tick(&s, false, Duration::ZERO);
        assert!(matches!(*state().lock().unwrap(), State::Idle));
        // a recording while it is stopped starts it again (here a folder with no server, so the start fails)
        let gone = Settings { whisper_dir: "Z:\\no-such-folder".into(), ..s };
        let e = rt.block_on(transcribe(&silence_wav(0.1), &gone)).unwrap_err().to_string();
        assert!(e.contains("not found"), "{e}");
        *state().lock().unwrap() = State::NotStarted;
    }
}
