//! Local Whisper transcription via a hidden whisper-server.exe child (kept loaded on the GPU).
use crate::settings::Settings;
use anyhow::{anyhow, Result};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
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

fn child_slot() -> &'static Mutex<Option<Child>> {
    static C: OnceLock<Mutex<Option<Child>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(None))
}

/// Job handle kept for the whole process lifetime: closing it (exit or crash) kills the server.
static JOB: OnceLock<isize> = OnceLock::new();

fn assign_to_kill_job(child: &Child) {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::JobObjects::*;
    unsafe {
        let job = *JOB.get_or_init(|| {
            match CreateJobObjectW(None, windows::core::PCWSTR::null()) {
                Ok(j) => {
                    let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                    info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                    let _ = SetInformationJobObject(
                        j,
                        JobObjectExtendedLimitInformation,
                        &info as *const _ as *const std::ffi::c_void,
                        std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                    );
                    j.0 as isize
                }
                Err(_) => 0,
            }
        });
        if job != 0 {
            let _ = AssignProcessToJobObject(HANDLE(job as *mut _), HANDLE(child.as_raw_handle() as *mut _));
        }
    }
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

fn http() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    C.get_or_init(|| {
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
    let dir = PathBuf::from(&s.whisper_dir);
    let exe = find_exe(&dir, 0).ok_or_else(|| anyhow!("whisper-server.exe not found under {}", dir.display()))?;
    let model = {
        let m = PathBuf::from(&s.whisper_model);
        if m.is_absolute() { m } else { dir.join(&s.whisper_model) }
    };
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
    let port = free_port()?;
    let mut cmd = Command::new(&exe);
    cmd.current_dir(exe.parent().unwrap_or(&dir))
        .arg("-m").arg(&model)
        .arg("--host").arg("127.0.0.1")
        .arg("--port").arg(port.to_string())
        .arg("-l").arg(if s.whisper_language.trim().is_empty() { "en" } else { s.whisper_language.trim() })
        .arg("-t").arg("4");
    // flash attention: explicit enable flag only exists in builds where it is off by default
    if help.contains("--flash-attn") && !help.contains("--no-flash-attn") {
        cmd.arg("-fa");
    }
    if help.contains("--prompt") {
        cmd.arg("--prompt").arg(PROMPT);
    }
    let child = cmd.creation_flags(CREATE_NO_WINDOW).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    assign_to_kill_job(&child);
    *child_slot().lock().unwrap() = Some(child);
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
    let dir = PathBuf::from(&s.whisper_dir);
    let model = {
        let m = PathBuf::from(&s.whisper_model);
        if m.is_absolute() { m } else { dir.join(&s.whisper_model) }
    };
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
    if matches!(st, State::Idle) || (s.free_idle_memory && matches!(st, State::Failed(_))) {
        crate::runlog::line("whisper starting again");
        start(s);
    }
}

/// One look at the idle rule. With the setting off, a server stopped earlier comes back.
fn idle_tick(s: &Settings, recording: bool, limit: Duration) {
    if !s.free_idle_memory {
        let idle = matches!(*state().lock().unwrap(), State::Idle);
        if idle {
            start(s);
        }
        return;
    }
    let mut st = state().lock().unwrap();
    let quiet = USED.lock().unwrap().map_or(Duration::ZERO, |t| t.elapsed());
    let ready = matches!(*st, State::Ready(_));
    if !crate::idle::due(ready, recording || LISTENING.load(Ordering::SeqCst) || IN_USE.load(Ordering::SeqCst) > 0, quiet, limit) {
        return;
    }
    // taken out under the state lock, so a restart can't have its new child killed
    if let Some(mut c) = child_slot().lock().unwrap().take() {
        let _ = c.kill();
        let _ = c.wait();
    }
    *st = State::Idle;
    crate::runlog::line("whisper stopped (idle)");
}

/// Stop the server after a long time without a voice command, when the setting asks for it.
pub fn watch_idle(settings: Arc<RwLock<Settings>>, recording: Arc<AtomicBool>) {
    let limit = crate::idle::limit(crate::idle::WHISPER_IDLE, "BRIAN_TEST_WHISPER_IDLE_SECS");
    std::thread::Builder::new()
        .name("whisper-idle".into())
        .spawn(move || loop {
            std::thread::sleep(Duration::from_secs(1));
            let s = settings.read().unwrap().clone();
            idle_tick(&s, recording.load(Ordering::SeqCst), limit);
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

fn prompt_now() -> String {
    let h = HINT.lock().unwrap();
    if h.is_empty() {
        PROMPT.to_string()
    } else {
        format!("{PROMPT}, {}", h.join(", "))
    }
}

pub async fn transcribe(wav: &[u8], s: &Settings) -> Result<String> {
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
    // the choices of an open question help Whisper tell "Ivy" from "Ivan"
    if !HINT.lock().unwrap().is_empty() {
        form = form.text("prompt", prompt_now());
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
    Ok(clean(&text.split_whitespace().collect::<Vec<_>>().join(" "), rms))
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
mod tests {
    use super::*;
    use std::io::{Read, Write};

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
