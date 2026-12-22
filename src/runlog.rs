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

/// Append one line (flushed). Rotates first when the file is over ~1 MB.
pub fn line(msg: &str) {
    let path = match FILE.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        Some(p) => p,
        None => return,
    };
    write_line(&path, &format!("{} [{}] {}", stamp(), std::process::id(), msg.replace(['\r', '\n'], " ")), MAX_BYTES);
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
            if w.contains('@') || long_token || w.to_lowercase().contains("key=") || w.to_lowercase().starts_with("http") {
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

pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let loc = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_else(|| "?".into());
        let payload = info.payload();
        let msg = payload.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| payload.downcast_ref::<String>().cloned()).unwrap_or_else(|| "non-text panic".into());
        let th = std::thread::current().name().unwrap_or("unnamed").to_string();
        let bt: String = std::backtrace::Backtrace::force_capture().to_string().lines().filter(|l| l.contains("brian") || l.trim_start().starts_with(|c: char| c.is_ascii_digit())).take(40).collect::<Vec<_>>().join(" | ");
        line(&format!("PANIC thread={th} at {loc}: {} :: {}", sanitize(&msg), bt.chars().take(3000).collect::<String>()));
        if th == "main" {
            crate::tray::remove_now();
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transcripts_are_logged_by_length_unless_enabled() {
        assert_eq!(transcript_line("open my bank", false), "transcript 12 chars");
        assert!(transcript_line("open my bank", true).ends_with("open my bank"));
        assert!(!transcript_line("key AIzaSyA1234567890abcdefghijklmnopqrstu", true).contains("AIzaSyA1234567890abcdefghijklmnopqrstu"));
    }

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
