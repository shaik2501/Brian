//! The key check end to end against a pretend model on 127.0.0.1, and (ignored, run by hand) the real downloads,
//! the real checks on what was downloaded, and the real key check.
use super::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

/// Run the named test again in a process of its own with `BRIAN_TEST_CHILD` set; true inside that process.
pub(crate) fn in_child(name: &str, extra: &[(&str, &str)]) -> bool {
    if std::env::var("BRIAN_TEST_CHILD").as_deref() == Ok(name) {
        return true;
    }
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([name, "--exact", "--nocapture", "--include-ignored", "--test-threads=1"])
        .env("BRIAN_TEST_CHILD", name)
        .envs(extra.iter().copied())
        .output()
        .unwrap();
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    print!("{text}");
    assert!(out.status.success() && text.contains("1 passed"), "the child test {name} failed");
    false
}

const MADE_UP_KEY: &str = "made-up-key-0123456789abcdefghij";

#[test]
fn the_key_check_end_to_end_against_a_pretend_model() {
    if !in_child("setup::net_tests::the_key_check_end_to_end_against_a_pretend_model", &[]) {
        return;
    }
    let dir = std::env::temp_dir().join(format!("brian-keycheck-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    crate::runlog::init(dir.clone());
    let mode = Arc::new(AtomicU32::new(200));
    let seen = Arc::new(Mutex::new(String::new()));
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
    let (m, log) = (mode.clone(), seen.clone());
    std::thread::spawn(move || {
        for c in l.incoming().flatten() {
            let (m, log) = (m.clone(), log.clone());
            std::thread::spawn(move || {
                let mut c = c;
                let mut r = BufReader::new(c.try_clone().unwrap());
                let (mut head, mut len) = (String::new(), 0usize);
                loop {
                    let mut line = String::new();
                    if r.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    if let Some(v) = line.to_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap_or(0);
                    }
                    head.push_str(&line);
                }
                let mut body = vec![0; len];
                let _ = r.read_exact(&mut body);
                log.lock().unwrap().push_str(&head);
                let mode = m.load(Ordering::SeqCst);
                if mode == 1 || (mode == 8 && !head.starts_with("GET")) {
                    std::thread::sleep(std::time::Duration::from_secs(30));
                }
                let listing = head.starts_with("GET");
                let (status, text) = match mode {
                    400 => (400, r#"{"error":{"message":"API key not valid. Please pass a valid API key.","details":[{"reason":"API_KEY_INVALID"}]}}"#),
                    403 => (403, r#"{"error":{"message":"Permission denied"}}"#),
                    429 => (429, r#"{"error":{"message":"Resource has been exhausted (quota)."}}"#),
                    7 if listing => (200, r#"{"models":[]}"#),
                    7 => (503, r#"{"error":{"message":"overloaded"}}"#),
                    8 if listing => (200, r#"{"models":[]}"#),
                    404 if !listing => (404, r#"{"error":{"message":"model is not found"}}"#),
                    503 => (503, r#"{"error":{"message":"overloaded"}}"#),
                    _ if listing => (200, r#"{"models":[]}"#),
                    _ => (200, r#"{"candidates":[{"content":{"role":"model","parts":[{"text":"OK"}]}}]}"#),
                };
                let _ = write!(c, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
            });
        }
    });
    unsafe {
        std::env::set_var("BRIAN_TEST_INSTANCE", "keycheck");
        std::env::set_var("BRIAN_TEST_MODEL_URL", &url);
    }
    let check = |n: u32, want: KeyCheck| {
        mode.store(n, Ordering::SeqCst);
        let got = check_key(MADE_UP_KEY, "gemini-test-model");
        assert_eq!(got, want, "pretend answer {n}");
        assert!(!got.message().contains(MADE_UP_KEY));
        crate::runlog::line(&format!("setup key check: {got:?}"));
    };
    check(200, KeyCheck::Works);
    check(400, KeyCheck::WrongKey);
    check(403, KeyCheck::NotAllowed);
    check(429, KeyCheck::LimitReached);
    check(404, KeyCheck::ModelUnavailable);
    check(503, KeyCheck::ServerBusy);
    check(1, KeyCheck::Timeout);
    // the listing answers and the tiny answer does not: the key is right, and it is tried once more
    for n in [7, 8] {
        seen.lock().unwrap().clear();
        check(n, KeyCheck::Slow);
        assert_eq!(seen.lock().unwrap().matches("POST ").count(), 2, "one retry");
    }
    assert!(KeyCheck::Slow.passed());
    // nothing listens here
    let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    unsafe { std::env::set_var("BRIAN_TEST_MODEL_URL", format!("http://127.0.0.1:{closed}")) };
    check(200, KeyCheck::NoInternet);
    let requests = seen.lock().unwrap().clone();
    assert!(requests.contains("x-goog-api-key"), "the key goes in a header");
    assert!(!requests.contains(MADE_UP_KEY) && !requests.contains("key="), "never in an address, and a test never sends it");
    let logged = std::fs::read_to_string(dir.join("brian.log")).unwrap();
    assert!(logged.contains("setup key check") && !logged.contains(MADE_UP_KEY), "{logged}");
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------- run by hand

/// Uses the key from GEMINI_API_KEY or the deskdive env file. Prints the result only.
#[test]
#[ignore]
fn real_key_check() {
    assert!(crate::gemini::test_model_url().is_none(), "unset BRIAN_TEST_INSTANCE and BRIAN_TEST_MODEL_URL");
    let s = Settings::default();
    let key = s.resolve_api_key().expect("no key in GEMINI_API_KEY or the deskdive env file");
    println!("KeyCheck: {:?}", check_key(&key, &s.model));
}

#[test]
#[ignore]
fn real_wrong_key_check() {
    assert!(crate::gemini::test_model_url().is_none(), "unset BRIAN_TEST_INSTANCE and BRIAN_TEST_MODEL_URL");
    let got = check_key("invented-wrong-key-000000000000000000", &Settings::default().model);
    println!("KeyCheck: {got:?}");
    assert_eq!(got, KeyCheck::WrongKey);
}

/// The folder the real downloads go to; only under E:\tmp\.
fn real_root() -> PathBuf {
    let v = std::env::var("BRIAN_REAL_TOOLS").expect("set BRIAN_REAL_TOOLS to a folder under E:\\tmp\\");
    assert!(v.to_ascii_lowercase().starts_with("e:\\tmp\\") && v.len() > 7 && !v.contains(".."), "BRIAN_REAL_TOOLS must be a folder under E:\\tmp\\");
    PathBuf::from(v)
}

/// cpu\ and nvidia\ are the two layouts a computer can get; cpu\ also holds the voice detector and its runtime.
const LAYOUT: [(&str, &str); 6] = [("cpu", "whisper-cpu"), ("cpu", "model-small"), ("nvidia", "whisper-cuda"), ("nvidia", "model-turbo"), ("cpu", "silero"), ("cpu", "onnxruntime")];

fn installed(tools: &Path, c: &Component) -> bool {
    match c.wanted {
        None => std::fs::metadata(tools.join(c.target)).is_ok_and(|m| m.len() == c.size),
        Some(w) if c.only_wanted => tools.join(c.target).join(w).is_file(),
        Some(_) => crate::stt::find_server(&tools.join(c.target)).is_some(),
    }
}

#[test]
#[ignore]
fn real_download() {
    let root = real_root();
    let queue = Mutex::new(LAYOUT.to_vec());
    let failed = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..2 {
            scope.spawn(|| loop {
                let next = {
                    let mut q = queue.lock().unwrap();
                    if q.is_empty() {
                        None
                    } else {
                        Some(q.remove(0))
                    }
                };
                let Some((layout, id)) = next else { break };
                let (c, tools) = (component(id), root.join(layout));
                if installed(&tools, c) {
                    println!("{id}: already there");
                    continue;
                }
                let started = std::time::Instant::now();
                let (mut last, mut said) = (std::time::Instant::now(), None);
                let r = crate::fetch::install(c, &tools, false, &std::sync::atomic::AtomicBool::new(false), &mut |n| {
                    let from = *said.get_or_insert(n);
                    if last.elapsed().as_secs() >= 10 {
                        last = std::time::Instant::now();
                        println!("{id}: {} of {} MB, {:.1} MB/s", n / 1_000_000, c.size / 1_000_000, (n - from) as f64 / 1e6 / started.elapsed().as_secs_f64().max(0.1));
                    }
                }, &mut || println!("{id}: unpacking"));
                match r {
                    Ok(()) => println!("{id}: done in {} s", started.elapsed().as_secs()),
                    Err(e) => {
                        println!("{id}: FAILED: {e}");
                        failed.lock().unwrap().push(id);
                    }
                }
            });
        }
    });
    assert!(failed.lock().unwrap().is_empty(), "failed: {:?}", failed.lock().unwrap());
}

/// A spoken wav made by Windows' own speech, written to a file and never played.
fn spoken_wav(root: &Path) -> Vec<u8> {
    let p = root.join("speech.wav");
    if !p.is_file() {
        let script = format!("Add-Type -AssemblyName System.Speech; $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; $f = New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo(16000, [System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen, [System.Speech.AudioFormat.AudioChannel]::Mono); $s.SetOutputToWaveFile('{}', $f); $s.Speak('Open the calculator and add twelve and thirty.'); $s.Dispose()", p.display());
        let st = std::process::Command::new("powershell").args(["-NoProfile", "-Command", &script]).status().unwrap();
        assert!(st.success(), "could not make the speech file");
    }
    std::fs::read(p).unwrap()
}

fn check_speech_layout(layout: &str, nvidia: bool) {
    let root = real_root();
    let tools = root.join(layout);
    let mut s = Settings { whisper_dir: root.join("no-such-folder").to_string_lossy().into_owned(), tools_dir: tools.to_string_lossy().into_owned(), ..Default::default() };
    let plan = speech_plan(&s, &tools, nvidia);
    assert!(plan.missing.is_empty(), "download first: {:?}", plan.missing.iter().map(|c| c.id).collect::<Vec<_>>());
    crate::stt::check(&plan.dir, &plan.model, "en").expect("the speech check passes");
    println!("{layout}: whisper-server started and answered ({})", plan.model.display());
    s.whisper_dir = plan.dir.to_string_lossy().into_owned();
    s.whisper_model = plan.model_setting();
    let wav = spoken_wav(&root);
    crate::stt::restart(&s);
    let text = crate::blocking::block_on(crate::stt::transcribe(&wav, &s)).expect("transcription");
    println!("{layout}: heard \"{text}\"");
    let t = text.to_lowercase();
    assert!(t.contains("calculator") && t.contains("open"), "not sensible: {text}");
}

#[test]
#[ignore]
fn real_check_speech_cpu() {
    check_speech_layout("cpu", false);
}

#[test]
#[ignore]
fn real_check_speech_nvidia() {
    check_speech_layout("nvidia", true);
}

/// In a process of its own with an empty old folder, so only the downloaded files can be found.
#[test]
#[ignore]
fn real_check_voice_detector_and_plans() {
    let root = real_root();
    let empty = root.join("empty-legacy");
    std::fs::create_dir_all(&empty).unwrap();
    let cpu = root.join("cpu");
    if !in_child("setup::net_tests::real_check_voice_detector_and_plans", &[("BRIAN_TEST_LEGACY", empty.to_str().unwrap()), ("BRIAN_TEST_TOOLS", cpu.to_str().unwrap()), ("ORT_DYLIB_PATH", cpu.join(r"onnxruntime\onnxruntime.dll").to_str().unwrap())]) {
        return;
    }
    assert_eq!(vad_model(), cpu.join(r"silero-vad\silero_vad.onnx"));
    let missing: Vec<_> = vad_missing().iter().map(|c| c.id).collect();
    assert!(missing.is_empty(), "missing: {missing:?}");
    crate::vad::check().expect("Silero loads and runs one chunk");
    println!("voice detector: loaded and ran one chunk from {}", cpu.display());
    let s = Settings { whisper_dir: root.join("no-such-folder").to_string_lossy().into_owned(), ..Default::default() };
    for (layout, nvidia) in [("cpu", false), ("nvidia", true)] {
        let p = speech_plan(&s, &root.join(layout), nvidia);
        assert!(p.missing.is_empty(), "{layout}: {:?}", p.missing.iter().map(|c| c.id).collect::<Vec<_>>());
        println!("{layout}: speech plan has nothing left to download");
    }
}

/// The names of the DLLs a Windows program or library imports.
fn imports(p: &Path) -> Vec<String> {
    let d = std::fs::read(p).unwrap();
    let u16_at = |o: usize| u16::from_le_bytes(d[o..o + 2].try_into().unwrap()) as usize;
    let u32_at = |o: usize| u32::from_le_bytes(d[o..o + 4].try_into().unwrap()) as usize;
    let pe = u32_at(0x3c);
    let (sections, opt_size, opt) = (u16_at(pe + 6), u16_at(pe + 20), pe + 24);
    let off = |rva: usize| {
        (0..sections).find_map(|i| {
            let h = opt + opt_size + i * 40;
            let (vsize, va, raw_size, raw) = (u32_at(h + 8), u32_at(h + 12), u32_at(h + 16), u32_at(h + 20));
            (rva >= va && rva < va + vsize.max(raw_size)).then(|| rva - va + raw)
        })
    };
    let rva = u32_at(opt + 112 + 8);
    let mut out = Vec::new();
    let Some(mut o) = off(rva).filter(|_| rva != 0) else { return out };
    while u32_at(o + 12) != 0 {
        let s = off(u32_at(o + 12)).unwrap();
        let end = d[s..].iter().position(|b| *b == 0).unwrap();
        out.push(String::from_utf8_lossy(&d[s..s + end]).to_lowercase());
        o += 20;
    }
    out
}

#[test]
#[ignore]
fn real_dll_imports() {
    let root = real_root();
    let mut files = Vec::new();
    for layout in ["cpu", "nvidia"] {
        let exe = crate::stt::find_server(&root.join(layout).join("whisper")).expect("download first");
        let dir = exe.parent().unwrap().to_path_buf();
        files.push(exe);
        files.extend(std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).filter(|p| {
            let n = p.file_name().unwrap().to_string_lossy().to_lowercase();
            n.ends_with(".dll") && (n.starts_with("ggml") || n.starts_with("whisper"))
        }));
    }
    files.push(root.join(r"cpu\onnxruntime\onnxruntime.dll"));
    for f in files {
        let all = imports(&f);
        let runtime: Vec<_> = all.iter().filter(|n| ["vcruntime140", "msvcp140", "vcomp140"].iter().any(|r| n.starts_with(r))).collect();
        let shipped: Vec<_> = runtime.iter().filter(|n| f.parent().unwrap().join(n.as_str()).is_file()).collect();
        println!("{}\n  imports: {all:?}\n  needs runtime: {runtime:?}; shipped beside it: {shipped:?}", f.display());
    }
}

/// Why a key check can run out of time: a connection made on one runtime, then `check_key` as the app runs it.
/// Prints variants and milliseconds only. Uses 3 generate requests.
#[test]
#[ignore]
fn real_key_check_after_another_runtime() {
    assert!(crate::gemini::test_model_url().is_none(), "unset BRIAN_TEST_INSTANCE and BRIAN_TEST_MODEL_URL");
    let s = Settings::default();
    let key = s.resolve_api_key().expect("no key in GEMINI_API_KEY or the deskdive env file");
    let timed = |what: &str| {
        let t = std::time::Instant::now();
        let got = check_key(&key, &s.model);
        println!("{what}: {got:?} in {} ms", t.elapsed().as_millis());
    };
    let list = |rt: &tokio::runtime::Runtime| {
        let t = std::time::Instant::now();
        let ok = rt.block_on(crate::gemini::list_models(&key)).is_ok();
        println!("  (connection opened: {ok}, {} ms)", t.elapsed().as_millis());
    };
    // 1: the runtime that made the connection is gone
    let gone = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    list(&gone);
    drop(gone);
    timed("after a dropped runtime");
    // 2: it is alive and its threads run (as the agent's)
    let busy = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    list(&busy);
    timed("beside a live multi-thread runtime");
    drop(busy);
    // 3: it is alive but nothing drives it
    let idle = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    list(&idle);
    timed("beside an idle single-thread runtime");
}

/// An idle runtime that holds a pooled connection does not stall a request from another one.
#[test]
fn a_connection_held_by_an_idle_runtime_stalls_nothing() {
    if !in_child("setup::net_tests::a_connection_held_by_an_idle_runtime_stalls_nothing", &[]) {
        return;
    }
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
    std::thread::spawn(move || {
        for c in l.incoming().flatten() {
            std::thread::spawn(move || {
                let mut w = c.try_clone().unwrap();
                let mut r = BufReader::new(c);
                let mut line = String::new();
                // keep the connection open and answer each request on it
                while r.read_line(&mut line).unwrap_or(0) > 0 {
                    if line == "\r\n" {
                        let body = r#"{"models":[]}"#;
                        let _ = write!(w, "HTTP/1.1 200 X\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len());
                    }
                    line.clear();
                }
            });
        }
    });
    unsafe {
        std::env::set_var("BRIAN_TEST_INSTANCE", "idle-runtime");
        std::env::set_var("BRIAN_TEST_MODEL_URL", &url);
    }
    let idle = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    idle.block_on(crate::gemini::list_models(MADE_UP_KEY)).unwrap();
    let limit = std::time::Duration::from_secs(5);
    let got = crate::blocking::block_on(async { tokio::time::timeout(limit, crate::gemini::list_models(MADE_UP_KEY)).await });
    assert!(got.is_ok_and(|r| r.is_ok()), "the second runtime got no answer");
}

/// The listing only (no generate request), across runtimes, against Google.
#[test]
#[ignore]
fn real_listing_across_runtimes() {
    assert!(crate::gemini::test_model_url().is_none(), "unset BRIAN_TEST_INSTANCE and BRIAN_TEST_MODEL_URL");
    let key = Settings::default().resolve_api_key().expect("no key in GEMINI_API_KEY or the deskdive env file");
    let list = |what: &str, rt: Option<&tokio::runtime::Runtime>| {
        let t = std::time::Instant::now();
        let ask = async { tokio::time::timeout(std::time::Duration::from_secs(20), crate::gemini::list_models(&key)).await };
        let got = match rt {
            Some(rt) => rt.block_on(ask),
            None => crate::blocking::block_on(ask),
        };
        let word = match got {
            Ok(Ok(_)) => "answered",
            Ok(Err(_)) => "error",
            Err(_) => "Timeout",
        };
        println!("{what}: {word} in {} ms", t.elapsed().as_millis());
    };
    let idle = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    list("first, on runtime A", Some(&idle));
    list("again on A", Some(&idle));
    list("then on a runtime of its own, A idle", None);
    list("and once more on a new one", None);
    let busy = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    list("on a multi-thread runtime B (as the agent's)", Some(&busy));
    list("then on a runtime of its own, B alive", None);
}

/// With the job log's text switched off, nothing Brian says aloud is written to any log.
#[test]
fn spoken_text_reaches_no_log() {
    if !in_child("setup::net_tests::spoken_text_reaches_no_log", &[]) {
        return;
    }
    let dir = std::env::temp_dir().join(format!("brian-spoken-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    crate::runlog::init(dir.clone());
    crate::runlog::set_text_logging(false);
    crate::runlog::job_begin("1", "a command", "gemini");
    const SAID: &str = "marmalade lighthouse reply";
    // the real voice where its files are here, else a voice that fails to load: both write their log lines
    let paths = crate::tts::find(&Settings::default()).unwrap_or(crate::tts::Paths { model: "Z:/no".into(), engine_lib: "Z:/no".into() });
    let tts = crate::tts::Tts::start(paths, crate::tts::THREADS, crate::tts::Output::Silent(Default::default()), crate::speak::gate, std::time::Duration::from_secs(60));
    for sample in [false, true] {
        tts.say(crate::tts::Speak { text: SAID.into(), voice: "am_onyx".into(), speed: 1.0, volume: 1.0, sample });
        let t = std::time::Instant::now();
        while tts.is_speaking() {
            assert!(t.elapsed().as_secs() < 60, "still talking");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
    crate::runlog::job_end("finished", 1);
    let mut files = 0;
    for f in std::fs::read_dir(&dir).unwrap().flatten() {
        let text = std::fs::read_to_string(f.path()).unwrap();
        files += 1;
        assert!(!text.contains("marmalade"), "{:?}: {text}", f.file_name());
    }
    assert!(files >= 3, "brian.log, last-job.log and the day's jobs file, got {files}");
    let _ = std::fs::remove_dir_all(&dir);
}
