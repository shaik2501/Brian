//! Everything (voidtools) for the files tool: a name index that answers in about 100 ms where walking a big folder
//! takes seconds. Portable copy (see `setup::everything_dir`), no service, no admin, no tray icon. It indexes only the
//! folders the user allowed for files, and every answer is checked against the same allow/deny lists as a walk.
//! If it is missing, still indexing or not answering, the files tool walks the folders as before.
use crate::files::{Entry, Filter, Roots};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub fn dir() -> PathBuf {
    crate::setup::everything_dir()
}

pub fn es_exe() -> PathBuf {
    dir().join("es.exe")
}

pub fn available() -> bool {
    es_exe().exists() && dir().join("everything.exe").exists()
}

struct State {
    roots: Option<Roots>,
    folders: Vec<PathBuf>,
    started_at: Option<Instant>,
    failed_until: Option<Instant>,
}

static ST: Mutex<State> = Mutex::new(State { roots: None, folders: Vec::new(), started_at: None, failed_until: None });

/// The allowed places, set by the files tool before every call.
pub fn set_roots(roots: &Roots, folders: Vec<PathBuf>) {
    let mut s = ST.lock().unwrap();
    s.roots = Some(roots.clone());
    s.folders = folders;
}

/// The ini with only the folder lists replaced (portable settings: no service, no tray, no admin).
pub fn render_ini(text: &str, folders: &[PathBuf]) -> String {
    let n = folders.len();
    let list = |v: &str| vec![v; n].join(",");
    let quoted = folders.iter().map(|f| format!("\"{}\"", f.to_string_lossy().trim_end_matches('\\').replace('\\', "\\\\") + "\\\\")).collect::<Vec<_>>().join(",");
    let set: [(&str, String); 9] = [
        ("folders", quoted),
        ("folder_monitor_changes", list("1")),
        ("folder_buffer_size_list", list("65536")),
        ("folder_rescan_if_full_list", list("0")),
        ("folder_update_types", list("2")),
        ("folder_update_days", list("0")),
        ("folder_update_ats", list("3")),
        ("folder_update_intervals", list("6")),
        ("folder_update_interval_types", list("1")),
    ];
    let mut out = String::new();
    for line in text.lines() {
        let key = line.split('=').next().unwrap_or("");
        match set.iter().find(|(k, _)| *k == key) {
            Some((k, v)) => out.push_str(&format!("{k}={v}\n")),
            None => {
                out.push_str(line);
                out.push('\n');
            }
        }
    }
    for (k, v) in &set {
        if !out.contains(&format!("\n{k}=")) && !out.starts_with(&format!("{k}=")) {
            out.push_str(&format!("{k}={v}\n"));
        }
    }
    out
}

/// The es.exe arguments for a search in `folder`. Names are plain words (quoted), never operators.
pub fn es_args(folder: &Path, f: &Filter) -> Vec<String> {
    let mut a: Vec<String> = vec!["-n".into(), "2000".into(), "-sort".into(), "date-modified-descending".into(), "-path".into(), folder.to_string_lossy().trim_end_matches('\\').to_string()];
    if let Some(k) = &f.kind {
        let exts = crate::files::exts_of(k);
        a.push(format!("ext:{}", exts.join(";")));
    }
    if let Some(n) = &f.name {
        let clean: String = n.chars().filter(|c| !matches!(c, '"' | '<' | '>' | '|' | '*' | '?' | '!')).collect();
        if !clean.trim().is_empty() {
            a.push(format!("\"{}\"", clean.trim()));
        }
    }
    a
}

fn hidden(cmd: &mut Command) -> &mut Command {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000)
}

fn es_ok() -> bool {
    let mut c = Command::new(es_exe());
    hidden(c.arg("-get-everything-version").stdin(Stdio::null()));
    c.output().map(|o| o.status.success()).unwrap_or(false)
}

/// Start Everything hidden if it is not running; false if it cannot be used.
fn ensure_running(s: &mut State) -> bool {
    if es_ok() {
        return true;
    }
    if s.failed_until.is_some_and(|t| t > Instant::now()) || s.folders.is_empty() {
        return false;
    }
    let ini = dir().join("Everything.ini");
    let old = std::fs::read_to_string(&ini).unwrap_or_default();
    let new = render_ini(&old, &s.folders);
    if new != old {
        let _ = std::fs::write(&ini, new);
    }
    let mut c = Command::new(dir().join("everything.exe"));
    hidden(c.arg("-startup").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()));
    if c.spawn().map(|child| crate::helpers::tie(&child, "everything.exe")).is_err() {
        s.failed_until = Some(Instant::now() + Duration::from_secs(300));
        return false;
    }
    s.started_at = Some(Instant::now());
    for _ in 0..30 {
        std::thread::sleep(Duration::from_millis(100));
        if es_ok() {
            return true;
        }
    }
    s.failed_until = Some(Instant::now() + Duration::from_secs(120));
    false
}

/// Stop the Everything that Brian started (when Brian quits).
pub fn stop() {
    if ST.lock().unwrap().started_at.is_some() {
        let mut c = Command::new(dir().join("everything.exe"));
        hidden(c.arg("-exit").stdin(Stdio::null()));
        let _ = c.status();
    }
}

fn within(folders: &[PathBuf], p: &Path) -> bool {
    let n = |x: &Path| x.to_string_lossy().to_lowercase().trim_end_matches('\\').to_string();
    let pn = n(p);
    folders.iter().any(|f| {
        let fnm = n(f);
        pn == fnm || pn.starts_with(&format!("{fnm}\\"))
    })
}

/// Answer from the index, or None when the caller should walk instead.
pub fn search(folder: &Path, f: &Filter) -> Option<Vec<Entry>> {
    if !available() {
        return None;
    }
    let mut s = ST.lock().unwrap();
    if s.roots.is_none() || !within(&s.folders, folder) {
        return None; // not an indexed place: the index would wrongly say "nothing here"
    }
    // a fresh index is still being built: walk meanwhile
    if s.started_at.is_some_and(|t| t.elapsed() < Duration::from_secs(60)) {
        return None;
    }
    if !ensure_running(&mut s) {
        return None;
    }
    if s.started_at.is_some_and(|t| t.elapsed() < Duration::from_secs(60)) {
        return None;
    }
    let mut c = Command::new(es_exe());
    hidden(c.args(es_args(folder, f)).stdin(Stdio::null()));
    let out = c.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let roots = s.roots.clone()?;
    drop(s);
    let text = String::from_utf8_lossy(&out.stdout);
    let mut v = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let p = PathBuf::from(line);
        if !f.deep && p.parent().map(|x| x.to_string_lossy().to_lowercase().trim_end_matches('\\').to_string()) != Some(folder.to_string_lossy().to_lowercase().trim_end_matches('\\').to_string()) {
            continue;
        }
        // the same allow and deny lists as a walk; links and junctions are resolved first
        if roots.check(line).is_err() {
            continue;
        }
        let Ok(md) = std::fs::metadata(&p) else { continue };
        v.push(Entry { path: p, size: if md.is_dir() { 0 } else { md.len() }, modified: md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0), is_dir: md.is_dir() });
    }
    v.sort_by(|a, b| b.modified.cmp(&a.modified).then(a.path.cmp(&b.path)));
    Some(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ini_gets_only_the_allowed_folders() {
        let ini = "[Everything]\nrun_as_admin=0\nfolders=\"D:\\\\\",\"E:\\\\\"\nfolder_monitor_changes=1,1\nshow_tray_icon=0\n";
        let out = render_ini(ini, &[PathBuf::from(r"D:\Work"), PathBuf::from(r"C:\Users\a\Documents")]);
        assert!(out.contains("folders=\"D:\\\\Work\\\\\",\"C:\\\\Users\\\\a\\\\Documents\\\\\"\n"), "{out}");
        assert!(out.contains("folder_monitor_changes=1,1\n") && out.contains("show_tray_icon=0") && out.contains("run_as_admin=0"));
        assert!(!out.contains("\"E:"), "the old folders are gone");
        let fresh = render_ini("[Everything]\n", &[PathBuf::from(r"D:\Work")]);
        assert!(fresh.contains("folders=\"D:\\\\Work\\\\\""));
    }

    #[test]
    fn search_arguments_are_plain_words() {
        let a = es_args(Path::new(r"D:\Work\"), &Filter { name: Some("rep\"ort | *".into()), kind: Some("pdf".into()), deep: true });
        assert_eq!(a[4..], ["-path", r"D:\Work", "ext:pdf", "\"report\""]);
        let b = es_args(Path::new(r"D:\Work"), &Filter::default());
        assert_eq!(b.len(), 6);
    }

    #[test]
    fn an_unindexed_folder_or_a_missing_index_means_walk() {
        assert!(search(Path::new(r"C:\definitely\not\indexed"), &Filter::default()).is_none());
    }
}
