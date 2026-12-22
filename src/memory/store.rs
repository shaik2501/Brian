//! Stage 4, storage: human-readable files, atomic writes, one .bak, schema version, recovery.
//! All disk writes run on a background thread; the callers never wait for the disk.

use serde::de::DeserializeOwned;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

pub enum Job {
    /// atomic replace; keeps the previous file as .bak
    Write { path: PathBuf, data: Vec<u8> },
    /// atomic replace, and the .bak becomes the new content too (nothing old stays on disk)
    Scrub { path: PathBuf, data: Vec<u8> },
    Append { path: PathBuf, line: Vec<u8> },
    Remove(PathBuf),
    Flush(Sender<()>),
    Stop,
}

pub struct Writer {
    tx: Mutex<Sender<Job>>,
    err: Arc<Mutex<Option<String>>>,
    handle: Mutex<Option<JoinHandle<()>>>,
}

fn tmp_of(p: &Path) -> PathBuf {
    let mut s = p.as_os_str().to_os_string();
    s.push(".tmp");
    PathBuf::from(s)
}

pub fn bak_of(p: &Path) -> PathBuf {
    let mut s = p.as_os_str().to_os_string();
    s.push(".bak");
    PathBuf::from(s)
}

fn write_tmp(path: &Path, data: &[u8]) -> std::io::Result<PathBuf> {
    let tmp = tmp_of(path);
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(data)?;
    f.flush()?;
    f.sync_all()?;
    Ok(tmp)
}

/// temp file, flush, (copy to .bak), rename over the target.
pub fn atomic_write(path: &Path, data: &[u8], keep_bak: bool) -> std::io::Result<()> {
    let tmp = write_tmp(path, data)?;
    if keep_bak && path.exists() {
        let _ = std::fs::copy(path, bak_of(path));
    }
    std::fs::rename(&tmp, path)
}

fn run(job: Job, err: &Arc<Mutex<Option<String>>>) -> bool {
    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let res = match job {
        Job::Write { path, data } => atomic_write(&path, &data, true).map_err(|e| (name(&path), e)),
        Job::Scrub { path, data } => atomic_write(&path, &data, false).and_then(|_| atomic_write(&bak_of(&path), &data, false)).map_err(|e| (name(&path), e)),
        Job::Append { path, line } => std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .and_then(|mut f| {
                f.write_all(&line)?;
                f.flush()
            })
            .map_err(|e| (name(&path), e)),
        Job::Remove(p) => match std::fs::remove_file(&p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err((name(&p), e)),
            _ => Ok(()),
        },
        Job::Flush(tx) => {
            let _ = tx.send(());
            Ok(())
        }
        Job::Stop => return false,
    };
    let mut g = err.lock().unwrap_or_else(|e| e.into_inner());
    match res {
        Ok(()) => {}
        Err((n, e)) => *g = Some(format!("Brian could not save {n} ({}). Memory still works until Brian closes.", e.kind())),
    }
    true
}

impl Writer {
    pub fn start() -> Writer {
        let (tx, rx) = channel::<Job>();
        let err = Arc::new(Mutex::new(None));
        let e2 = err.clone();
        let h = std::thread::Builder::new()
            .name("memory-writer".into())
            .spawn(move || {
                while let Ok(j) = rx.recv() {
                    if !run(j, &e2) {
                        break;
                    }
                }
            })
            .ok();
        Writer { tx: Mutex::new(tx), err, handle: Mutex::new(h) }
    }
    pub fn send(&self, j: Job) {
        let _ = self.tx.lock().unwrap_or_else(|e| e.into_inner()).send(j);
    }
    /// Wait until everything queued so far is on disk (tests, shutdown).
    pub fn flush(&self) {
        let (t, r) = channel();
        self.send(Job::Flush(t));
        let _ = r.recv_timeout(Duration::from_secs(10));
    }
    pub fn last_error(&self) -> Option<String> {
        self.err.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        self.send(Job::Stop);
        if let Some(h) = self.handle.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = h.join();
        }
    }
}

pub enum Loaded<T> {
    Value(T),
    /// the main file was damaged; the value comes from the .bak and should be written back
    Restored(T),
    Missing,
    /// damaged, set aside, nothing usable: start empty
    Empty,
}

fn set_aside(path: &Path, unix: i64) -> Option<PathBuf> {
    let mut s = path.as_os_str().to_os_string();
    s.push(format!(".corrupt-{unix}"));
    let to = PathBuf::from(s);
    std::fs::rename(path, &to).ok().map(|_| to)
}

fn parse_versioned<T: DeserializeOwned>(bytes: &[u8], max_schema: u32) -> Result<T, &'static str> {
    let v: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| "damaged")?;
    let schema = v.get("schema").and_then(|s| s.as_u64()).unwrap_or(0) as u32;
    if schema > max_schema {
        return Err("newer");
    }
    serde_json::from_value(v).map_err(|_| "damaged")
}

/// Load a versioned JSON file. A damaged file is renamed (never overwritten), the .bak is tried, Brian starts either way.
pub fn load_json<T: DeserializeOwned>(path: &Path, max_schema: u32, unix: i64, notes: &mut Vec<String>) -> Loaded<T> {
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let bak = bak_of(path);
    match std::fs::read(path) {
        Ok(bytes) => match parse_versioned::<T>(&bytes, max_schema) {
            Ok(v) => Loaded::Value(v),
            Err(why) => {
                let aside = set_aside(path, unix);
                let where_ = aside.and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string())).unwrap_or_else(|| "a copy".into());
                if why == "newer" {
                    notes.push(format!("{name} was written by a newer Brian, so it was set aside as {where_} and left untouched."));
                } else {
                    notes.push(format!("{name} was damaged and was set aside as {where_}."));
                }
                match std::fs::read(&bak).ok().and_then(|b| parse_versioned::<T>(&b, max_schema).ok()) {
                    Some(v) => {
                        notes.push(format!("Brian restored {name} from its backup."));
                        Loaded::Restored(v)
                    }
                    None => {
                        notes.push(format!("No usable backup of {name}: it starts empty."));
                        Loaded::Empty
                    }
                }
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => match std::fs::read(&bak).ok().and_then(|b| parse_versioned::<T>(&b, max_schema).ok()) {
            Some(v) => {
                notes.push(format!("{name} was missing; Brian restored it from its backup."));
                Loaded::Restored(v)
            }
            None => Loaded::Missing,
        },
        Err(_) => {
            notes.push(format!("{name} could not be read; it starts empty and the file is left alone."));
            Loaded::Empty
        }
    }
}

/// Parse a JSON-lines file line by line. Returns the good items and whether any line was bad.
pub fn load_lines<T: DeserializeOwned>(path: &Path, unix: i64, notes: &mut Vec<String>) -> (Vec<T>, bool) {
    let Ok(bytes) = std::fs::read(path) else { return (Vec::new(), false) };
    let text = String::from_utf8_lossy(&bytes);
    let (mut out, mut bad) = (Vec::new(), 0);
    for l in text.lines().filter(|l| !l.trim().is_empty()) {
        match serde_json::from_str::<T>(l) {
            Ok(v) => out.push(v),
            Err(_) => bad += 1,
        }
    }
    if bad > 0 {
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let mut s = path.as_os_str().to_os_string();
        s.push(format!(".corrupt-{unix}"));
        let _ = std::fs::copy(path, PathBuf::from(&s));
        notes.push(format!("{bad} damaged line(s) in {name} were skipped; the original was kept as {name}.corrupt-{unix}."));
    }
    (out, bad > 0)
}

pub fn dir_size(dir: &Path) -> u64 {
    std::fs::read_dir(dir).map(|rd| rd.filter_map(|e| e.ok()).filter_map(|e| e.metadata().ok()).filter(|m| m.is_file()).map(|m| m.len()).sum()).unwrap_or(0)
}

#[cfg(test)]
pub struct TempDir(pub PathBuf);
#[cfg(test)]
impl TempDir {
    pub fn new(tag: &str) -> TempDir {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!("brian-mem-{tag}-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }
}
#[cfg(test)]
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::{Deserialize, Serialize};

    #[derive(Serialize, Deserialize, Debug, PartialEq)]
    struct F {
        schema: u32,
        items: Vec<String>,
    }

    #[test]
    fn atomic_write_keeps_one_bak_and_no_tmp() {
        let d = TempDir::new("aw");
        let p = d.0.join("a.json");
        atomic_write(&p, b"one", true).unwrap();
        atomic_write(&p, b"two", true).unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"two");
        assert_eq!(std::fs::read(bak_of(&p)).unwrap(), b"one");
        assert!(!tmp_of(&p).exists());
    }

    #[test]
    fn writer_thread_writes_and_scrubs() {
        let d = TempDir::new("wr");
        let p = d.0.join("a.json");
        let w = Writer::start();
        w.send(Job::Write { path: p.clone(), data: b"old secret".to_vec() });
        w.send(Job::Write { path: p.clone(), data: b"mid".to_vec() });
        w.send(Job::Scrub { path: p.clone(), data: b"new".to_vec() });
        w.flush();
        assert_eq!(std::fs::read(&p).unwrap(), b"new");
        assert_eq!(std::fs::read(bak_of(&p)).unwrap(), b"new");
        assert!(w.last_error().is_none());
    }

    #[test]
    fn damaged_file_is_set_aside_and_bak_restores() {
        let d = TempDir::new("dmg");
        let p = d.0.join("a.json");
        std::fs::write(bak_of(&p), serde_json::to_vec(&F { schema: 1, items: vec!["x".into()] }).unwrap()).unwrap();
        std::fs::write(&p, b"{ not json").unwrap();
        let mut notes = vec![];
        match load_json::<F>(&p, 1, 123, &mut notes) {
            Loaded::Restored(f) => assert_eq!(f.items, vec!["x"]),
            _ => panic!("expected restore"),
        }
        assert!(d.0.join("a.json.corrupt-123").exists(), "damaged file must be kept");
        assert!(!p.exists());
        assert!(notes.iter().any(|n| n.contains("damaged")));
    }

    #[test]
    fn damaged_without_bak_starts_empty_and_newer_schema_is_not_touched() {
        let d = TempDir::new("dmg2");
        let p = d.0.join("a.json");
        std::fs::write(&p, b"\xff\xfe garbage").unwrap();
        let mut notes = vec![];
        assert!(matches!(load_json::<F>(&p, 1, 5, &mut notes), Loaded::Empty));
        std::fs::write(&p, br#"{"schema":9,"items":[]}"#).unwrap();
        assert!(matches!(load_json::<F>(&p, 1, 6, &mut notes), Loaded::Empty));
        assert!(d.0.join("a.json.corrupt-6").exists());
        assert!(matches!(load_json::<F>(&d.0.join("none.json"), 1, 1, &mut notes), Loaded::Missing));
    }

    #[test]
    fn bad_lines_are_skipped_and_original_kept() {
        let d = TempDir::new("jl");
        let p = d.0.join("e.jsonl");
        std::fs::write(&p, "{\"a\":1}\nnot json\n{\"a\":2}\n{\"a\":").unwrap();
        let mut notes = vec![];
        let (v, bad) = load_lines::<serde_json::Value>(&p, 9, &mut notes);
        assert_eq!(v.len(), 2);
        assert!(bad);
        assert!(d.0.join("e.jsonl.corrupt-9").exists());
    }
}
