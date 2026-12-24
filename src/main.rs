#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod agent;
mod draw;
mod draw_run;
mod paint;
mod screenlock;
mod watch;
mod screenmap;
mod mapcmd;
mod ownwin;
mod webjob;
mod formfill;
#[cfg(test)]
mod simdesk;
#[cfg(test)]
mod gmail_sim_tests;
mod blocking;
mod files;
mod routines;
mod uicache;
mod memguard;
mod memmon;
#[cfg(feature = "remote")]
mod remote;
#[cfg(not(feature = "remote"))]
#[path = "remote_off.rs"]
mod remote;
mod cdp;
mod ocr;
mod everything;
mod vad;
mod settings_bubble;
mod settings_connectors;
mod settings_memory;
mod settings_parts;
mod settings_rules;
mod settings_skills;
mod settings_voice;
mod skills;
mod mcp;
mod pages;
mod usage;
mod memory_routines;
mod history;
mod export;
mod keys;
mod rules;
mod memory;
mod apps;
mod audio;
mod net;
mod bubble;
mod answer;
mod iconmake;
mod idle;
mod listen;
mod runlog;
mod single;
mod preview;
mod view;
mod gemini;
mod hotkey;
mod input;
mod instant;
mod liquid;
mod liquid_preview;
mod brain;
mod chatjob;
mod fields;
mod guard;
mod helpers;
mod keyflow;
mod local;
mod perms;
mod profiles;
mod target;
mod tray;
mod winlist;
mod playing;
mod snapshot;
mod statecheck;
mod choice;
mod clickguard;
mod userinput;
mod plain;
mod overlay;

mod safety;
mod hearing;
mod soundlike;
mod standing;
mod screen;
mod settings;
mod setup;
mod setup_record;
mod style;
mod nav;
mod home;
mod activity;
mod settings_rows;
mod fetch;
mod speech;
mod stt;
mod reply;
mod speak;
mod tts;
mod tools;
mod uia;
mod ui;

use std::sync::{Arc, RwLock};

fn set_dpi_aware() {
    use windows::Win32::UI::HiDpi::*;
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

fn attach_console() {
    use windows::Win32::System::Console::*;
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

fn main() -> anyhow::Result<()> {
    runlog::install_panic_hook();
    set_dpi_aware();
    let args: Vec<String> = std::env::args().collect();
    let settings = Settings::load();
    if let Some(i) = args.iter().position(|a| a == "--setup-pictures") {
        attach_console();
        let dir = args.get(i + 1).cloned().unwrap_or_else(|| "setup-pictures".into());
        return ui::setup_pictures(&dir);
    }
    if let Some(i) = args.iter().position(|a| a == "--bubble-preview") {
        attach_console();
        let out = args.get(i + 1).cloned().unwrap_or_else(|| "bubble-preview.png".into());
        bubble::preview(&out)?;
        println!("saved {out}");
        return Ok(());
    }
    if let Some(i) = args.iter().position(|a| a == "--make-icon") {
        attach_console();
        let dir = args.get(i + 1).cloned().unwrap_or_else(|| "assets".into());
        return iconmake::make(&dir);
    }
    if let Some(i) = args.iter().position(|a| a == "--liquid-preview") {
        attach_console();
        let dir = args.get(i + 1).cloned().unwrap_or_else(|| "liquid-preview".into());
        return liquid_preview::run(&dir);
    }
    if args.iter().any(|a| a == "--bubble-demo") {
        attach_console();
        return ui::bubble_demo();
    }
    // --ui-tour <folder>: the real window, every page and Settings tab, saved from the app's own renderer. Use with
    // BRIAN_TEST_INSTANCE=<name> so it runs beside the real Brian. Nothing is sent to Gemini; no voice, mic or hotkeys.
    let tour_dir = args.iter().position(|a| a == "--ui-tour").and_then(|i| args.get(i + 1).cloned());
    if let Some(d) = &tour_dir {
        attach_console();
        let _ = ui::TOUR_DIR.set(d.clone());
    }
    if let Some(i) = args.iter().position(|a| a == "--ui-preview") {
        attach_console();
        let dir = args.get(i + 1).cloned().unwrap_or_else(|| "ui-preview".into());
        return ui::ui_preview(&dir);
    }
    if let Some(i) = args.iter().position(|a| a == "--focus-selftest-windows") {
        std::process::exit(agent::focus_selftest_windows(&args[i + 1..]));
    }
    if args.iter().any(|a| a == "--focus-selftest") {
        attach_console();
        std::process::exit(agent::focus_selftest(&settings));
    }
    if args.iter().any(|a| a == "--cursor-selftest") {
        attach_console();
        return overlay::selftest();
    }
    if let Some(i) = args.iter().position(|a| a == "--cursor-preview") {
        attach_console();
        let out = args.get(i + 1).cloned().unwrap_or_else(|| "cursor-preview.png".into());
        overlay::preview(&out)?;
        println!("saved {out}");
        return Ok(());
    }
    if let Some(i) = args.iter().position(|a| a == "--wav") {
        attach_console();
        let files: Vec<String> = args[i + 1..].iter().take_while(|a| !a.starts_with("--")).cloned().collect();
        if files.is_empty() {
            println!("[error] --wav needs at least one file");
            std::process::exit(1);
        }
        let mut s = settings.clone();
        s.stt = "whisper".into();
        stt::start(&s);
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
        let t = std::time::Instant::now();
        if let Err(e) = rt.block_on(stt::ready()) {
            println!("[error] {e}");
            std::process::exit(1);
        }
        println!("[timing] server ready {} ms (startup incl. warm-up {} ms)", t.elapsed().as_millis(), stt::startup_ms().unwrap_or(0));
        for path in files {
            let wav = std::fs::read(&path).map_err(|e| anyhow::anyhow!("reading {path}: {e}"))?;
            let t = std::time::Instant::now();
            match rt.block_on(stt::transcribe_timed(&wav, &s)) {
                Ok((text, tm)) => {
                    println!("[heard] {text}");
                    println!("[timing] stt {} ms (ready-wait {} ms, request {} ms) {path}", t.elapsed().as_millis(), tm.ready_wait_ms, tm.request_ms);
                }
                Err(e) => println!("[error] {path}: {e}"),
            }
        }
        return Ok(());
    }
    // developer check of the microphone: records through the talk key's Recorder, keeps no audio, prints the facts
    if let Some(i) = args.iter().position(|a| a == "--mic-check") {
        attach_console();
        let secs: f32 = args.get(i + 1).and_then(|v| v.parse().ok()).unwrap_or(5.0);
        let dev = settings.mic_device.clone();
        let rec = match audio::Recorder::start(&dev) {
            Ok(r) => r,
            Err(e) => {
                println!("mic-check: could not open the microphone: {e}");
                return Ok(());
            }
        };
        let end = std::time::Instant::now() + std::time::Duration::from_secs_f32(secs.clamp(0.5, 60.0));
        let mut cur = 0usize;
        while std::time::Instant::now() < end {
            let _ = rec.new_audio_16k(&mut cur);
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let (res, st) = rec.stop_with_stats();
        println!("{}", st.line());
        if let Err(e) = res {
            println!("mic-check result: {e}");
        }
        return Ok(());
    }
    if let Some(i) = args.iter().position(|a| a == "--text") {
        attach_console();
        // headless runs write brian.log and last-job.log too
        runlog::init(runlog::log_dir());
        let cmd = args.get(i + 1).cloned().unwrap_or_default();
        // optional: work in the open window whose title contains this text (tests do not depend on the mouse)
        if let Some(j) = args.iter().position(|a| a == "--window") {
            if let Some(t) = args.get(j + 1) {
                std::env::set_var("BRIAN_TARGET_WINDOW", t);
            }
        }
        // test option, repeatable: each --answer "<text>" answers the next question Brian asks, in order
        let scripted: Vec<String> = args.iter().enumerate().filter(|(_, a)| a.as_str() == "--answer").filter_map(|(k, _)| args.get(k + 1).cloned()).collect();
        if !scripted.is_empty() {
            agent::set_scripted_answers(scripted);
        }
        let reduce_motion = settings.reduce_motion;
    apps::start_foreground_tracker();
    stt::start(&settings);
        let sh = Arc::new(RwLock::new(settings));
        let h = agent::AgentHandle::spawn(sh, Box::new(|| {}));
        // Show Brian's cursor in headless runs too, so tests look like the GUI.
        let cursor = overlay::Overlay::start();
        cursor.set_reduce_motion(reduce_motion);
        if !h.run(agent::Command::Text(cmd)) {
            println!("[error] {}", setup::FINISH_FIRST);
            std::process::exit(1);
        }
        loop {
            std::thread::sleep(std::time::Duration::from_millis(50));
            for e in h.try_events() {
                use agent::AgentEvent::*;
                match e {
                    Status(s) => println!("[status] {s}"),
                    Heard(s) => println!("[heard] {s}"),
                    Log(s) => println!("[log] {s}"),
                    Notice(s) => println!("[notice] {s}"),
                    Action { step, desc, ok, ms } => println!("[step {step}] {} {desc} ({ms} ms)", if ok { "OK " } else { "ERR" }),
                    ModelLatency { step, ms } => println!("[step {step}] model {ms} ms"),
                    ConfirmTimedOut(_) => println!("[confirm] timed out, denied"),
                    NeedsConfirm { id, desc, .. } => {
                        if args.iter().any(|a| a == "--confirm-stdin") {
                            // test option: show the card, read "allow" or "deny" from stdin; anything else (or end of input) denies
                            println!("[confirm] {desc}");
                            println!("[confirm] type allow or deny, then Enter (default: deny)");
                            let mut line = String::new();
                            let _ = std::io::stdin().read_line(&mut line);
                            let allow = confirm_answer(&line);
                            println!("[confirm] {}", if allow { "allowed once" } else { "denied" });
                            h.control(agent::Control::Confirm(id, allow));
                        } else {
                            println!("[confirm] {desc} -> auto-deny in headless mode");
                            h.control(agent::Control::Confirm(id, false));
                        }
                    }
                    Done { summary, steps, total_ms } => {
                        println!("[done] {summary} ({steps} steps, {:.1}s)", total_ms as f64 / 1000.0);
                        println!("[requests] {}", gemini::request_counts());
                        // Let the cursor's fade-out finish before exiting.
                        std::thread::sleep(std::time::Duration::from_millis(300));
                        return Ok(());
                    }
                    Pointer { x, y, kind } => {
                        println!("[cursor] {kind:?} at ({x},{y})");
                        cursor.send(kind, x, y);
                    }
                    Error(m) => {
                        println!("[error] {m}");
                        println!("[requests] {}", gemini::request_counts());
                        // let the job's trace reach last-job.log before the process ends
                        std::thread::sleep(std::time::Duration::from_millis(300));
                        std::process::exit(1);
                    }
                }
            }
        }
    }
    if args.iter().any(|a| a == "--list-models") {
        attach_console();
        let key = settings.resolve_api_key().ok_or_else(|| anyhow::anyhow!("no API key found"))?;
        for m in gemini::list_models_blocking(&key)? {
            println!("{m}");
        }
        return Ok(());
    }
        // GUI mode from here on: one Brian per user, taken before whisper, the mic and the hotkeys start
    runlog::init(runlog::log_dir());
    runlog::line(&format!("start version={}", env!("CARGO_PKG_VERSION")));
    if let Some(s) = std::env::var("BRIAN_TEST_INSTANCE").ok().and_then(|s| single::test_suffix(&s)) {
        runlog::line(&format!("test instance {s}"));
    }
    let (mutex_name, event_name) = single::names();
    let instance = match single::acquire(&mutex_name, &event_name) {
        single::Acquire::First(i) => i,
        single::Acquire::Second => {
            runlog::line("exit: another Brian is already running; asked it to show itself");
            return Ok(());
        }
    };
    install_session_end_logger();
    helpers::clean_up_at_start(&settings);
    apps::start_foreground_tracker();
    if tour_dir.is_none() {
        stt::start(&settings);
        audio::warm_start(&settings.mic_device, settings.mic_preroll);
    }
    // The GUI constructs the AgentHandle itself (needs egui ctx repaint) per DESIGN.md.
    let r = ui::run(settings, instance);
    runlog::line(&format!("exit: window loop ended ({})", if r.is_ok() { "ok" } else { "error" }));
    r
}

fn install_session_end_logger() {
    use windows::core::BOOL;
    use windows::Win32::System::Console::SetConsoleCtrlHandler;
    unsafe extern "system" fn handler(kind: u32) -> BOOL {
        if kind == 5 || kind == 6 {
            runlog::line("exit: Windows is ending the session (logoff or shutdown)");
            tray::remove_now();
        }
        BOOL(0) // never handled here, so Windows is never blocked
    }
    unsafe {
        let _ = SetConsoleCtrlHandler(Some(handler), true);
    }
}

use settings::Settings;


/// "allow" (or "a", "yes", "y") allows this one action; everything else denies.
fn confirm_answer(line: &str) -> bool {
    matches!(line.trim().to_lowercase().as_str(), "allow" | "a" | "yes" | "y")
}

#[cfg(test)]
mod confirm_stdin_tests {
    #[test]
    fn only_an_explicit_allow_allows() {
        assert!(super::confirm_answer("allow\n") && super::confirm_answer(" Y "));
        for no in ["", "deny", "maybe", "always", "allow always", "\n"] {
            assert!(!super::confirm_answer(no), "{no:?}");
        }
    }
}
