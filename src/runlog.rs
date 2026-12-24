//! Run log: logs\brian.log beside the exe (rotated at 5 MB, one old file kept).
//! Only fixed, non-sensitive lines are written: start, exit reason, panics (sanitised). Never commands,
//! transcripts, screen text, e-mail contents or keys.

use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

const MAX_BYTES: u64 = 5_000_000;
static FILE: Mutex<Option<PathBuf>> = Mutex::new(None);

pub fn log_dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("logs"))).unwrap_or_else(|| PathBuf::from("logs"))
}

pub fn init(dir: PathBuf) {
    let _ = std::fs::create_dir_all(&dir);
    *FILE.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir.join("brian.log"));
}

fn stamp() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as i64;
    let (days, rem) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    // civil from days (Howard Hinnant)
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

// ---- per-job trace: every line logged while a job runs is also kept for last-job.log and the day's jobs file ----
static JOB: Mutex<Option<(String, Vec<String>)>> = Mutex::new(None);
/// 0 = off, 1 = normal, 2 = verbose
static LEVEL: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(1);

pub fn set_level(l: &str) {
    LEVEL.store(match l { "off" => 0, "verbose" => 2, _ => 1 }, std::sync::atomic::Ordering::Relaxed);
}
pub fn verbose() -> bool {
    LEVEL.load(std::sync::atomic::Ordering::Relaxed) >= 2
}

/// May the job logs hold what the user typed or said?
static TEXT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// This job's command and typed texts, taken out of every line while TEXT is off.
static PRIVATE: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn set_text_logging(on: bool) {
    TEXT.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Text of the user's that log lines must not repeat (a command, an answer, something typed).
pub fn private(text: &str) {
    let t = text.trim().replace(['\r', '\n'], " ");
    if t.chars().count() >= 3 {
        let mut p = PRIVATE.lock().unwrap_or_else(|e| e.into_inner());
        if !p.contains(&t) {
            p.push(t);
            // longest first, so a part never hides the whole
            p.sort_by_key(|x| std::cmp::Reverse(x.len()));
        }
    }
}

fn scrub(line: &str) -> String {
    let mut out = line.to_string();
    if !TEXT.load(std::sync::atomic::Ordering::Relaxed) {
        for t in PRIVATE.lock().unwrap_or_else(|e| e.into_inner()).iter() {
            out = out.replace(t.as_str(), &format!("<{} chars>", t.chars().count()));
            // a line cut short may hold only the start of it
            let start: String = t.chars().take(24).collect();
            if start.len() < t.len() {
                if let Some(i) = out.find(&start) {
                    out.truncate(i);
                    out.push_str("<text cut>");
                }
            }
        }
    }
    out
}

/// Start a job trace. `input` is the command; it is written only when text logging is on.
pub fn job_begin(id: &str, input: &str, engine: &str) {
    PRIVATE.lock().unwrap_or_else(|e| e.into_inner()).clear();
    private(input);
    let shown = if TEXT.load(std::sync::atomic::Ordering::Relaxed) { crate::memory::secrets::redact(input) } else { format!("<{} chars>", input.chars().count()) };
    let first = format!("{} job {id} input={shown} engine={engine}", stamp());
    *JOB.lock().unwrap_or_else(|e| e.into_inner()) = Some((id.to_string(), vec![first]));
}

/// Finish: write last-job.log (overwritten) and append the trace to the day's jobs file.
pub fn job_end(outcome: &str, ms: u128) {
    let Some((id, mut lines)) = JOB.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
    lines.push(format!("{} job {id} outcome={} total={ms}ms", stamp(), scrub(&crate::memory::secrets::redact(outcome))));
    if LEVEL.load(std::sync::atomic::Ordering::Relaxed) == 0 {
        return;
    }
    let Some(dir) = FILE.lock().unwrap_or_else(|e| e.into_inner()).clone().and_then(|p| p.parent().map(|d| d.to_path_buf())) else { return };
    write_job_files(&dir, &lines);
}

pub fn write_job_files(dir: &std::path::Path, lines: &[String]) {
    let _ = std::fs::write(dir.join("last-job.log"), lines.join("\n") + "\n");
    let day = stamp().chars().take(10).collect::<String>();
    let p = dir.join(format!("jobs-{day}.log"));
    for l in lines {
        write_line(&p, l, MAX_BYTES);
    }
    write_line(&p, "", MAX_BYTES);
}

pub fn last_job_text() -> String {
    std::fs::read_to_string(log_dir().join("last-job.log")).unwrap_or_default()
}

/// Append one line (flushed). Rotates first when the file is over ~5 MB.
pub fn line(msg: &str) {
    if LEVEL.load(std::sync::atomic::Ordering::Relaxed) == 0 {
        return;
    }
    let msg = &scrub(&msg.replace(['\r', '\n'], " "));
    if let Some((_, v)) = JOB.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        if v.len() < 5000 {
            v.push(format!("{} {}", stamp(), crate::memory::secrets::redact(&msg.replace(['\r', '\n'], " "))));
        }
    }
    let path = match FILE.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        Some(p) => p,
        None => return,
    };
    write_line(&path, &line_text(msg), MAX_BYTES);
}

/// The text written to brian.log: secrets removed, one line.
pub fn line_text(msg: &str) -> String {
    format!("{} [{}] {}", stamp(), std::process::id(), crate::memory::secrets::redact(&msg.replace(['\r', '\n'], " ")))
}

pub fn write_line(path: &std::path::Path, text: &str, max: u64) {
    if std::fs::metadata(path).map(|m| m.len() >= max).unwrap_or(false) {
        let old = path.with_extension("log.old");
        let _ = std::fs::remove_file(&old);
        let _ = std::fs::rename(path, &old);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{text}");
        let _ = f.flush();
        let _ = f.sync_data();
    }
}

/// What the log line for a transcript says: the length always, the text only when the user turned that on.
pub fn transcript_line(text: &str, with_text: bool) -> String {
    if with_text {
        format!("transcript {} chars: {}", text.chars().count(), crate::memory::secrets::redact(text))
    } else {
        format!("transcript {} chars", text.chars().count())
    }
}

pub fn transcript(text: &str, with_text: bool) {
    line(&transcript_line(text, with_text));
}

/// Make a panic message safe to store: no addresses, long tokens (keys) or free text beyond a short prefix.
pub fn sanitize(msg: &str) -> String {
    let words: Vec<String> = msg
        .split_whitespace()
        .map(|w| {
            let long_token = w.len() >= 20 && w.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
            if w.contains('@') || long_token || crate::memory::secrets::has_aq_key(w) || w.to_lowercase().contains("key=") || w.to_lowercase().starts_with("http") {
                "<redacted>".to_string()
            } else {
                w.to_string()
            }
        })
        .collect();
    let mut s = words.join(" ");
    if s.chars().count() > 120 {
        s = s.chars().take(120).collect::<String>() + "...";
    }
    s
}

static LAST_PANIC: Mutex<Option<String>> = Mutex::new(None);

/// The last panic (redacted, with file and line), taken once: it goes into the job's trace when the job ends.
pub fn take_last_panic() -> Option<String> {
    LAST_PANIC.lock().unwrap_or_else(|e| e.into_inner()).take()
}

pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let loc = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_else(|| "?".into());
        let payload = info.payload();
        let msg = payload.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| payload.downcast_ref::<String>().cloned()).unwrap_or_else(|| "non-text panic".into());
        let th = std::thread::current().name().unwrap_or("unnamed").to_string();
        let bt: String = std::backtrace::Backtrace::force_capture().to_string().lines().filter(|l| l.contains("brian") || l.trim_start().starts_with(|c: char| c.is_ascii_digit())).take(40).collect::<Vec<_>>().join(" | ");
        let short = format!("panic in thread {th} at {loc}: {}", crate::memory::secrets::redact(&sanitize(&msg)));
        eprintln!("[panic] {short}");
        *LAST_PANIC.lock().unwrap_or_else(|e| e.into_inner()) = Some(short);
        line(&format!("PANIC thread={th} at {loc}: {} :: {}", sanitize(&msg), bt.chars().take(3000).collect::<String>()));
        if th == "main" {
            crate::tray::remove_now();
        }
    }));
}

#[cfg(test)]
mod tests {
    #[test]
    fn brian_log_lines_are_redacted_too() {
        let t = super::line_text("log in with password hunter2 then open mail");
        assert!(!t.contains("hunter2"), "{t}");
        assert!(t.contains("open mail"));
    }

    use super::*;

    #[test]
    fn transcripts_are_logged_by_length_unless_enabled() {
        assert_eq!(transcript_line("open my bank", false), "transcript 12 chars");
        assert!(transcript_line("open my bank", true).ends_with("open my bank"));
        assert!(!transcript_line("key AIzaSyA1234567890abcdefghijklmnopqrstu", true).contains("AIzaSyA1234567890abcdefghijklmnopqrstu"));
    }

    #[test]
    fn a_job_trace_has_its_fields_hides_keys_and_last_job_is_overwritten() {
        let _one = TRACE.lock().unwrap_or_else(|e| e.into_inner());
        let d = std::env::temp_dir().join(format!("brian-trace-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        init(d.clone());
        set_level("normal");
        set_text_logging(true);
        job_begin("j1", "open notepad key AIzaSyA1234567890abcdefghijklmnopqrstu", "gemini");
        line("tool click ok 12ms");
        line("error: key=AIzaSyA1234567890abcdefghijklmnopqrstu rejected");
        job_end("done", 345);
        let t = std::fs::read_to_string(d.join("last-job.log")).unwrap();
        assert!(t.contains("job j1 input=") && t.contains("engine=gemini") && t.contains("tool click ok 12ms") && t.contains("outcome=done total=345ms"));
        assert!(!t.contains("AIzaSyA1234567890abcdefghijklmnopqrstu"), "{t}");
        job_begin("j2", "second", "local");
        job_end("failed: x", 5);
        let t2 = std::fs::read_to_string(d.join("last-job.log")).unwrap();
        assert!(t2.contains("job j2") && !t2.contains("job j1"), "overwritten per job");
        let day = std::fs::read_dir(&d).unwrap().filter_map(|e| e.ok()).any(|e| e.file_name().to_string_lossy().starts_with("jobs-"));
        assert!(day, "the day's file keeps both");
        set_level("off");
        job_begin("j3", "x", "y");
        job_end("done", 1);
        assert!(std::fs::read_to_string(d.join("last-job.log")).unwrap().contains("job j2"), "off writes nothing");
        set_level("normal");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn without_text_logging_the_command_and_typed_text_stay_out() {
        let _one = TRACE.lock().unwrap_or_else(|e| e.into_inner());
        let d = std::env::temp_dir().join(format!("brian-private-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        init(d.clone());
        set_level("normal");
        set_text_logging(false);
        job_begin("p1", "write my secret diary entry about Tuesday", "gemini");
        private("dear diary, today was long and strange");
        line("Instant: write my secret diary entry about Tuesday (3 ms)");
        line("tool type_text error 5ms: type \"dear diary, today was long and strange\": no field");
        line("tool type_text ok 5ms: type \"dear diary, today was long and...");
        line("window choice done in 12 ms");
        job_end("failed: could not write my secret diary entry about Tuesday", 9);
        let mut all = std::fs::read_to_string(d.join("last-job.log")).unwrap();
        all += &std::fs::read_to_string(d.join("brian.log")).unwrap();
        assert!(!all.contains("secret diary") && !all.contains("dear diary"), "{all}");
        assert!(all.contains("input=<41 chars>") && all.contains("window choice done in 12 ms") && all.contains("tool type_text error"), "{all}");
        set_text_logging(true);
        job_begin("p2", "open notepad", "gemini");
        job_end("finished", 1);
        assert!(std::fs::read_to_string(d.join("last-job.log")).unwrap().contains("input=open notepad"));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// the log's settings are shared by the whole program: tests that change them take turns
    static TRACE: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn sanitize_redacts_and_truncates() {
        let s = sanitize("called Option::unwrap on user text pat@example.com with AIzaSyA1234567890abcdefghijklmnop and https://x.y/z");
        assert!(!s.contains("pat@example.com") && !s.contains("AIzaSy") && !s.contains("https://"), "{s}");
        let long = sanitize(&"hello world ".repeat(100));
        assert!(long.chars().count() <= 123);
    }

    #[test]
    fn rotation_keeps_one_old_file() {
        let d = std::env::temp_dir().join(format!("brian-log-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("brian.log");
        for i in 0..40 {
            write_line(&p, &format!("line {i} {}", "x".repeat(40)), 500);
        }
        assert!(p.is_file() && d.join("brian.log.old").is_file());
        assert!(std::fs::metadata(&p).unwrap().len() < 1000);
        assert!(std::fs::read_dir(&d).unwrap().count() == 2, "only one old file");
        let _ = std::fs::remove_dir_all(&d);
    }
}
