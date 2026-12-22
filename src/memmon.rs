//! Memory monitor and guard wiring: reads free GPU memory (NVML, loaded from the driver at run time) and free RAM
//! (GlobalMemoryStatusEx), asks `memguard` what to do before a heavy part loads, and applies the answer. It only
//! unloads Brian's own parts (the embedder through Ollama keep_alive 0); it never closes the user's apps.
use crate::memguard::{self, Loaded, Part, Plan, Reading};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub gpu_total_mb: u64,
    pub gpu_used_mb: u64,
    pub ram_total_mb: u64,
    pub ram_free_mb: u64,
    pub gpu_known: bool,
    pub at: Option<Instant>,
}

static CACHE: Mutex<Option<Snapshot>> = Mutex::new(None);
static NOTICES: Mutex<Vec<String>> = Mutex::new(Vec::new());
static SPILL_SAID: AtomicBool = AtomicBool::new(false);
static LOW_RAM_SAID: AtomicBool = AtomicBool::new(false);
static SMALL_IMAGES: AtomicBool = AtomicBool::new(false);
static EMBED_CPU: AtomicBool = AtomicBool::new(false);
/// What the guard may do: settings "memory_guard" (on by default).
static ENABLED: AtomicBool = AtomicBool::new(true);

pub fn configure(s: &crate::settings::Settings) {
    ENABLED.store(s.memory_guard, Ordering::SeqCst);
}
pub fn enabled() -> bool {
    ENABLED.load(Ordering::SeqCst)
}
pub fn small_images() -> bool {
    SMALL_IMAGES.load(Ordering::SeqCst)
}
pub fn embed_on_cpu() -> bool {
    EMBED_CPU.load(Ordering::SeqCst)
}

fn say_once(flag: &AtomicBool, text: String) {
    if !flag.swap(true, Ordering::SeqCst) {
        NOTICES.lock().unwrap().push(text);
    }
}

/// Notices for the window to show (at most a few, each once).
pub fn take_notices() -> Vec<String> {
    std::mem::take(&mut *NOTICES.lock().unwrap())
}

#[repr(C)]
#[derive(Default)]
struct NvmlMemory {
    total: u64,
    free: u64,
    used: u64,
}

fn nvml() -> Option<(u64, u64)> {
    use windows::core::{s, w};
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    unsafe {
        let lib = LoadLibraryW(w!("nvml.dll")).ok()?;
        let init = GetProcAddress(lib, s!("nvmlInit_v2"))?;
        let get = GetProcAddress(lib, s!("nvmlDeviceGetHandleByIndex_v2"))?;
        let info = GetProcAddress(lib, s!("nvmlDeviceGetMemoryInfo"))?;
        let init: extern "C" fn() -> i32 = std::mem::transmute(init);
        let get: extern "C" fn(u32, *mut *mut core::ffi::c_void) -> i32 = std::mem::transmute(get);
        let info: extern "C" fn(*mut core::ffi::c_void, *mut NvmlMemory) -> i32 = std::mem::transmute(info);
        if init() != 0 {
            return None;
        }
        let mut h = std::ptr::null_mut();
        if get(0, &mut h) != 0 {
            return None;
        }
        let mut m = NvmlMemory::default();
        if info(h, &mut m) != 0 {
            return None;
        }
        Some((m.total / 1_048_576, m.used / 1_048_576))
    }
}

fn ram() -> (u64, u64) {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    if unsafe { GlobalMemoryStatusEx(&mut m) }.is_ok() {
        (m.ullTotalPhys / 1_048_576, m.ullAvailPhys / 1_048_576)
    } else {
        (0, u64::MAX / 4)
    }
}

/// A fresh reading at most every 2 seconds.
pub fn snapshot() -> Snapshot {
    let mut c = CACHE.lock().unwrap();
    if let Some(s) = c.as_ref() {
        if s.at.is_some_and(|t| t.elapsed() < Duration::from_secs(2)) {
            return s.clone();
        }
    }
    let (rt, rf) = ram();
    let g = nvml();
    let s = Snapshot { gpu_total_mb: g.map_or(0, |x| x.0), gpu_used_mb: g.map_or(0, |x| x.1), ram_total_mb: rt, ram_free_mb: rf, gpu_known: g.is_some(), at: Some(Instant::now()) };
    *c = Some(s.clone());
    s
}

pub fn reading() -> Reading {
    let s = snapshot();
    Reading { gpu_free_mb: if s.gpu_known { s.gpu_total_mb.saturating_sub(s.gpu_used_mb) } else { u64::MAX / 4 }, ram_free_mb: s.ram_free_mb }
}

/// The three apps using the most memory (names and sizes only), from tasklist.
pub fn heavy_apps() -> Vec<(String, u64)> {
    use std::os::windows::process::CommandExt;
    let Ok(o) = std::process::Command::new("tasklist").args(["/fo", "csv", "/nh"]).creation_flags(0x0800_0000).output() else { return vec![] };
    parse_tasklist(&String::from_utf8_lossy(&o.stdout))
}

pub fn parse_tasklist(text: &str) -> Vec<(String, u64)> {
    let mut by: std::collections::HashMap<String, u64> = Default::default();
    for l in text.lines() {
        let f: Vec<&str> = l.trim().trim_matches('"').split("\",\"").collect();
        if f.len() < 5 {
            continue;
        }
        let kb: u64 = f[4].replace(['.', ',', ' ', '\u{a0}'], "").trim_end_matches('K').trim_end_matches('k').trim().parse().unwrap_or(0);
        let name = f[0].trim_end_matches(".exe").to_string();
        *by.entry(name).or_default() += kb / 1024;
    }
    let mut v: Vec<(String, u64)> = by.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1));
    v.truncate(3);
    v
}

/// Low RAM: one notice, once per run, naming the heaviest apps. Nothing is closed.
pub fn check_low_ram() {
    if !enabled() {
        return;
    }
    let r = reading();
    if r.ram_free_mb < memguard::LOW_RAM_MB {
        say_once(&LOW_RAM_SAID, memguard::heavy_apps_notice(heavy_apps()));
    }
}

fn unload(model: &str) {
    if crate::net::nothing_listening(11434) {
        return;
    }
    // Ollama unloads a model when it is asked to generate nothing with keep_alive 0
    {
        let _ = crate::blocking::block_on(async {
            let c = reqwest::Client::builder().timeout(Duration::from_secs(3)).build()?;
            c.post("http://127.0.0.1:11434/api/generate").json(&serde_json::json!({"model": model, "keep_alive": 0})).send().await
        });
    }
}

fn loaded_parts(embed_model: &str) -> Vec<Loaded> {
    vec![Loaded { part: Part::Embedder, gpu_mb: 650, idle: !embed_model.is_empty() }]
}

/// Before the local model's first use. Err = refuse in plain words (never a silent switch to Gemini).
pub fn before_holo(embed_model: &str) -> Result<(), String> {
    if !enabled() {
        return Ok(());
    }
    check_low_ram();
    match memguard::plan(Part::Holo, 3800, 500, reading(), &loaded_parts(embed_model)) {
        Plan::Load => Ok(()),
        Plan::FreeThenLoad(parts) => {
            if parts.contains(&Part::Embedder) {
                unload(embed_model);
            }
            Ok(())
        }
        Plan::SmallerImages => {
            SMALL_IMAGES.store(true, Ordering::SeqCst);
            Ok(())
        }
        Plan::UseCpu | Plan::Skip(_) => Ok(()),
        Plan::Refuse(m) => Err(m),
    }
}

/// Before an embedding: on the CPU when the graphics memory is short.
pub fn before_embed() {
    if !enabled() {
        return;
    }
    let on_cpu = matches!(memguard::plan(Part::Embedder, 650, 300, reading(), &[]), Plan::UseCpu);
    EMBED_CPU.store(on_cpu, Ordering::SeqCst);
}

/// After a local reply: has the model spilled into system RAM (Ollama /api/ps)?
pub async fn spill_check() {
    if !enabled() {
        return;
    }
    if crate::net::nothing_listening(11434) {
        return;
    }
    let Ok(c) = reqwest::Client::builder().timeout(Duration::from_secs(2)).build() else { return };
    let Ok(r) = c.get("http://127.0.0.1:11434/api/ps").send().await else { return };
    let Ok(v) = r.json::<serde_json::Value>().await else { return };
    if spill_in_ps(&v) {
        say_once(&SPILL_SAID, "Local model slowed: low graphics memory".into());
        SMALL_IMAGES.store(true, Ordering::SeqCst);
    }
}

pub fn spill_in_ps(v: &serde_json::Value) -> bool {
    v["models"].as_array().is_some_and(|m| m.iter().any(|x| memguard::spilled(x["size"].as_u64().unwrap_or(0), x["size_vram"].as_u64().unwrap_or(0))))
}

#[cfg(test)]
mod tests {
    #[test]
    fn unload_works_from_inside_a_runtime() {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        rt.block_on(async { super::unload("brian-test-no-such-model") });
    }

    use super::*;
    #[test]
    fn tasklist_is_summed_per_app() {
        let t = "\"chrome.exe\",\"1\",\"Console\",\"1\",\"2.000.000 K\"\n\"chrome.exe\",\"2\",\"Console\",\"1\",\"1.000.000 K\"\n\"a.exe\",\"3\",\"Console\",\"1\",\"10 K\"\n";
        let v = parse_tasklist(t);
        assert_eq!(v[0].0, "chrome");
        assert!(v[0].1 > 2900);
    }
    #[test]
    fn spill_is_read_from_api_ps() {
        assert!(spill_in_ps(&serde_json::json!({"models": [{"size": 4000, "size_vram": 3000}]})));
        assert!(!spill_in_ps(&serde_json::json!({"models": [{"size": 4000, "size_vram": 4000}]})));
        assert!(!spill_in_ps(&serde_json::json!({})));
    }
    #[test]
    fn a_reading_is_sane() {
        let s = snapshot();
        assert!(s.ram_total_mb > 0 && s.ram_free_mb <= s.ram_total_mb);
    }
}

#[cfg(test)]
mod wired_tests {
    /// Each new module must be called from the app, not only from its own tests.
    #[test]
    fn modules_are_called_from_the_app() {
        let local = include_str!("local.rs");
        assert!(local.contains("memmon::before_holo") && local.contains("memmon::spill_check") && local.contains("memmon::before_embed"));
        let ui = include_str!("ui.rs");
        assert!(ui.contains("memmon::check_low_ram") && ui.contains("memmon::snapshot") && ui.contains("memmon::take_notices"));
        let agent = include_str!("agent.rs");
        assert!(agent.contains("memmon::configure") && agent.contains("memmon::small_images"));
        assert!(agent.contains("UI_CACHE") && agent.contains("uicache::signature"));
        assert!(agent.contains("crate::routines::plan") && agent.contains("crate::cdp::locate"));
        assert!(include_str!("memory/vectors.rs").contains("memmon::embed_on_cpu"));
    }
}
