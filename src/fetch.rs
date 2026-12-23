//! Downloading the helpers the setup installs: https only, a fixed size and SHA-256, resumable, into a `.part` file
//! first. Unpacking uses Windows' own tar.exe into a fresh folder. No request carries anything about the user.
use crate::setup::Component;
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Component as PathPart, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Room kept free beyond what a download needs.
pub const MARGIN: u64 = 200_000_000;

#[derive(Debug, PartialEq, Eq)]
pub enum FetchError {
    Refused,
    Offline,
    Lost,
    Http(u16),
    TooLong,
    BadHash,
    NoSpace { need: u64, free: u64 },
    Cancelled,
    Disk(String),
    Archive(String),
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FetchError::Refused => write!(f, "The download address was refused (it was not a secure https address)."),
            FetchError::Offline => write!(f, "The download site could not be reached. Check your internet connection."),
            FetchError::Lost => write!(f, "The connection was lost. Try again to continue where it stopped."),
            FetchError::Http(n) => write!(f, "The download site answered with error {n}."),
            FetchError::TooLong => write!(f, "The file is larger than it should be, so it was thrown away."),
            FetchError::BadHash => write!(f, "The downloaded file was damaged or changed, so it was thrown away."),
            FetchError::NoSpace { need, free } => write!(f, "Not enough free disk space: {} MB needed, {} MB free.", need / 1_000_000, free / 1_000_000),
            FetchError::Cancelled => write!(f, "Cancelled."),
            FetchError::Disk(e) => write!(f, "Could not write to the folder: {e}"),
            FetchError::Archive(e) => write!(f, "Could not unpack the file: {e}"),
        }
    }
}

fn disk(e: std::io::Error) -> FetchError {
    FetchError::Disk(e.kind().to_string())
}

/// https only; in a test instance also plain http to 127.0.0.1.
pub fn url_allowed(u: &reqwest::Url, local_http: bool) -> bool {
    u.scheme() == "https" || (local_http && u.scheme() == "http" && u.host_str() == Some("127.0.0.1"))
}

pub fn free_space(dir: &Path) -> Option<u64> {
    use windows::core::HSTRING;
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let mut at = dir;
    while !at.is_dir() {
        at = at.parent()?;
    }
    let mut free = 0u64;
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(at.as_os_str()), Some(&mut free), None, None).ok()? };
    Some(free)
}

/// Bytes needed on the drive: what is still to be downloaded, the unpacked files and a margin.
pub fn space_needed(size: u64, have: u64, unpacked: u64) -> u64 {
    size.saturating_sub(have) + unpacked + MARGIN
}

pub struct Request<'a> {
    pub url: &'a str,
    pub size: u64,
    pub sha256: &'a str,
    pub unpacked: u64,
}

impl<'a> From<&'a Component> for Request<'a> {
    fn from(c: &'a Component) -> Request<'a> {
        Request { url: c.url, size: c.size, sha256: c.sha256, unpacked: c.unpacked }
    }
}

fn part_of(dest: &Path) -> PathBuf {
    let mut n = dest.file_name().unwrap_or_default().to_os_string();
    n.push(".part");
    dest.with_file_name(n)
}

fn file_hash(p: &Path, h: &mut Sha256) -> std::io::Result<u64> {
    let mut f = std::fs::File::open(p)?;
    let mut buf = vec![0u8; 1 << 20];
    let mut n = 0u64;
    loop {
        let k = f.read(&mut buf)?;
        if k == 0 {
            return Ok(n);
        }
        h.update(&buf[..k]);
        n += k as u64;
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Download to `dest`. Call from a thread of its own. `free` is the drive's free space, when it could be read.
pub fn download(r: &Request, dest: &Path, local_http: bool, free: Option<u64>, cancel: &AtomicBool, progress: &mut dyn FnMut(u64)) -> Result<(), FetchError> {
    let url = reqwest::Url::parse(r.url).map_err(|_| FetchError::Refused)?;
    if !url_allowed(&url, local_http) {
        return Err(FetchError::Refused);
    }
    if let Some(d) = dest.parent() {
        std::fs::create_dir_all(d).map_err(disk)?;
    }
    let part = part_of(dest);
    let mut have = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    if have > r.size {
        std::fs::remove_file(&part).map_err(disk)?;
        have = 0;
    }
    if let Some(free) = free {
        let need = space_needed(r.size, have, r.unpacked);
        if free < need {
            return Err(FetchError::NoSpace { need, free });
        }
    }
    let mut hash = Sha256::new();
    if have > 0 {
        have = file_hash(&part, &mut hash).map_err(disk)?;
    }
    if have < r.size {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(disk)?;
        have = rt.block_on(stream(url, r.size, &part, have, &mut hash, local_http, cancel, progress))?;
    }
    if have != r.size {
        return Err(FetchError::Lost);
    }
    if !hex(&hash.finalize()).eq_ignore_ascii_case(r.sha256) {
        let _ = std::fs::remove_file(&part);
        return Err(FetchError::BadHash);
    }
    std::fs::rename(&part, dest).map_err(disk)
}

#[allow(clippy::too_many_arguments)]
async fn stream(url: reqwest::Url, size: u64, part: &Path, mut have: u64, hash: &mut Sha256, local_http: bool, cancel: &AtomicBool, progress: &mut dyn FnMut(u64)) -> Result<u64, FetchError> {
    let policy = reqwest::redirect::Policy::custom(move |a| if a.previous().len() < 10 && url_allowed(a.url(), local_http) { a.follow() } else { a.error("refused redirect") });
    let client = reqwest::Client::builder().redirect(policy).connect_timeout(Duration::from_secs(20)).build().map_err(|_| FetchError::Offline)?;
    let mut req = client.get(url);
    if have > 0 {
        req = req.header("Range", format!("bytes={have}-"));
    }
    let sent = tokio::time::timeout(Duration::from_secs(60), req.send()).await.map_err(|_| FetchError::Offline)?;
    let mut resp = sent.map_err(|e| if e.is_redirect() { FetchError::Refused } else { FetchError::Offline })?;
    let status = resp.status().as_u16();
    let resumed = have > 0 && status == 206 && resp.headers().get("content-range").and_then(|v| v.to_str().ok()).is_some_and(|v| v.starts_with(&format!("bytes {have}-")));
    if !resumed {
        if status != 200 {
            return Err(FetchError::Http(status));
        }
        // the server sent the whole file: start again
        *hash = Sha256::new();
        have = 0;
    }
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(false).open(part).map_err(disk)?;
    f.set_len(have).map_err(disk)?;
    f.seek(SeekFrom::Start(have)).map_err(disk)?;
    let mut quiet = std::time::Instant::now();
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(FetchError::Cancelled);
        }
        let chunk = match tokio::time::timeout(Duration::from_millis(300), resp.chunk()).await {
            Err(_) if quiet.elapsed() > Duration::from_secs(60) => return Err(FetchError::Lost),
            Err(_) => continue,
            Ok(c) => c.map_err(|_| FetchError::Lost)?,
        };
        let Some(chunk) = chunk else { return Ok(have) };
        quiet = std::time::Instant::now();
        if have + chunk.len() as u64 > size {
            drop(f);
            let _ = std::fs::remove_file(part);
            return Err(FetchError::TooLong);
        }
        f.write_all(&chunk).map_err(disk)?;
        hash.update(&chunk);
        have += chunk.len() as u64;
        progress(have);
    }
}

// ---------------------------------------------------------------- unpacking

fn tar() -> PathBuf {
    let root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    root.join("System32").join("tar.exe")
}

fn run_tar(args: &[&std::ffi::OsStr]) -> Result<String, FetchError> {
    use std::os::windows::process::CommandExt;
    let out = std::process::Command::new(tar()).args(args).creation_flags(0x0800_0000).stdin(std::process::Stdio::null()).output().map_err(|e| FetchError::Archive(format!("tar.exe could not run ({})", e.kind())))?;
    if !out.status.success() {
        return Err(FetchError::Archive("it is not a complete zip file".into()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// A name in the archive that stays inside the folder it is unpacked into.
fn stays_inside(name: &str) -> bool {
    let p = Path::new(name);
    !name.contains(':') && p.components().all(|c| matches!(c, PathPart::Normal(_) | PathPart::CurDir))
}

fn files_under(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), FetchError> {
    for e in std::fs::read_dir(dir).map_err(disk)? {
        let e = e.map_err(disk)?;
        let t = e.file_type().map_err(disk)?;
        if t.is_symlink() {
            return Err(FetchError::Archive("it holds a link, which is not allowed".into()));
        }
        if t.is_dir() {
            files_under(&e.path(), out)?;
        } else {
            out.push(e.path());
        }
    }
    Ok(())
}

/// Unpack `zip` through the new folder `staging`, then move the files into `dest`. The staging folder is removed.
pub fn unpack(zip: &Path, staging: &Path, wanted: &str, only_wanted: bool, dest: &Path) -> Result<(), FetchError> {
    let names = run_tar(&["-tf".as_ref(), zip.as_os_str()])?;
    if !names.lines().all(|n| stays_inside(n.trim())) {
        return Err(FetchError::Archive("it tries to write outside its folder".into()));
    }
    // must not exist: everything removed below is something this call made
    std::fs::create_dir(staging).map_err(disk)?;
    let moved = (|| {
        run_tar(&["-xf".as_ref(), zip.as_os_str(), "-C".as_ref(), staging.as_os_str()])?;
        let mut files = Vec::new();
        files_under(staging, &mut files)?;
        let found = files.iter().find(|p| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(wanted))).cloned().ok_or_else(|| FetchError::Archive(format!("{wanted} is not in it")))?;
        std::fs::create_dir_all(dest).map_err(disk)?;
        if only_wanted {
            return std::fs::rename(&found, dest.join(wanted)).map_err(disk);
        }
        // the wanted file last: a half-moved folder is never taken for an installed one
        files.sort_by_key(|p| *p == found);
        for p in files {
            let to = dest.join(p.strip_prefix(staging).map_err(|_| FetchError::Archive("unexpected path".into()))?);
            if let Some(d) = to.parent() {
                std::fs::create_dir_all(d).map_err(disk)?;
            }
            std::fs::rename(&p, &to).map_err(disk)?;
        }
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(staging);
    moved
}

/// Download one component and put it in its place under `tools`.
pub fn install(c: &Component, tools: &Path, local_http: bool, cancel: &AtomicBool, progress: &mut dyn FnMut(u64), unpacking: &mut dyn FnMut()) -> Result<(), FetchError> {
    let downloads = tools.join(".downloads");
    std::fs::create_dir_all(&downloads).map_err(disk)?;
    let free = free_space(tools);
    match c.wanted {
        None => download(&c.into(), &tools.join(c.target), local_http, free, cancel, progress),
        Some(wanted) => {
            let zip = downloads.join(c.file_name());
            download(&c.into(), &zip, local_http, free, cancel, progress)?;
            unpacking();
            let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
            let staging = downloads.join(format!("unpack-{}-{stamp}", c.id));
            let r = unpack(&zip, &staging, wanted, c.only_wanted, &tools.join(c.target));
            let _ = std::fs::remove_file(&zip);
            r
        }
    }
}

#[cfg(test)]
#[path = "fetch_tests.rs"]
mod tests;
