//! The downloader against a small server of our own on 127.0.0.1, with made-up files.
use super::*;
use std::io::{BufRead, BufReader};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy)]
enum Mode {
    /// honours Range
    Good,
    /// always sends the whole file
    NoRange,
    /// the first request is cut off half way
    DropOnce,
    Extra,
    Redirect,
}

/// Returns the address and the Range header of each request.
fn serve(body: Vec<u8>, mode: Mode) -> (String, Arc<Mutex<Vec<Option<String>>>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}/file.bin", l.local_addr().unwrap().port());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for (n, c) in l.incoming().enumerate() {
            let Ok(mut c) = c else { break };
            let mut r = BufReader::new(c.try_clone().unwrap());
            let mut range = None;
            loop {
                let mut line = String::new();
                if r.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                if let Some(v) = line.to_lowercase().strip_prefix("range:") {
                    range = Some(v.trim().to_string());
                }
            }
            log.lock().unwrap().push(range.clone());
            let from: usize = range.as_deref().and_then(|v| v.strip_prefix("bytes=")?.strip_suffix('-')?.parse().ok()).unwrap_or(0);
            let head = |status: &str, len: usize, extra: &str| format!("HTTP/1.1 {status}\r\nContent-Length: {len}\r\n{extra}Connection: close\r\n\r\n");
            let _ = match mode {
                Mode::Redirect => c.write_all(head("302 Found", 0, "Location: http://localhost:9/other\r\n").as_bytes()),
                Mode::DropOnce if n == 0 => c.write_all(head("200 OK", body.len(), "").as_bytes()).and_then(|_| c.write_all(&body[..body.len() / 2])),
                Mode::Good | Mode::DropOnce if from > 0 => {
                    let cr = format!("Content-Range: bytes {from}-{}/{}\r\n", body.len() - 1, body.len());
                    c.write_all(head("206 Partial Content", body.len() - from, &cr).as_bytes()).and_then(|_| c.write_all(&body[from..]))
                }
                Mode::Extra => c.write_all(head("200 OK", body.len() + 5, "").as_bytes()).and_then(|_| c.write_all(&body)).and_then(|_| c.write_all(b"extra")),
                _ => c.write_all(head("200 OK", body.len(), "").as_bytes()).and_then(|_| c.write_all(&body)),
            };
        }
    });
    (url, seen)
}

fn folder(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("brian-fetch-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

fn made_up() -> Vec<u8> {
    (0..300_000u32).map(|i| (i % 251) as u8).collect()
}

fn hash_of(b: &[u8]) -> String {
    hex(&Sha256::digest(b))
}

fn get(url: &str, size: u64, sha: &str, dest: &Path, free: Option<u64>, cancel: &AtomicBool) -> Result<(), FetchError> {
    download(&Request { url, size, sha256: sha, unpacked: 0 }, dest, true, free, cancel, &mut |_| {})
}

#[test]
fn a_good_download_arrives_and_leaves_no_part_file() {
    let body = made_up();
    let (url, _) = serve(body.clone(), Mode::Good);
    let dest = folder("ok").join("file.bin");
    let mut last = 0;
    let r = Request { url: &url, size: body.len() as u64, sha256: &hash_of(&body), unpacked: 0 };
    download(&r, &dest, true, Some(u64::MAX), &AtomicBool::new(false), &mut |n| last = n).unwrap();
    assert_eq!(std::fs::read(&dest).unwrap(), body);
    assert_eq!(last, body.len() as u64);
    assert!(!part_of(&dest).exists());
}

#[test]
fn a_wrong_hash_and_a_too_long_file_are_thrown_away() {
    let body = made_up();
    let dest = folder("bad").join("file.bin");
    let (url, _) = serve(body.clone(), Mode::Good);
    assert_eq!(get(&url, body.len() as u64, &hash_of(b"other"), &dest, None, &AtomicBool::new(false)), Err(FetchError::BadHash));
    assert!(!dest.exists() && !part_of(&dest).exists());
    let (url, _) = serve(body.clone(), Mode::Extra);
    assert_eq!(get(&url, body.len() as u64, &hash_of(&body), &dest, None, &AtomicBool::new(false)), Err(FetchError::TooLong));
    assert!(!dest.exists() && !part_of(&dest).exists());
}

#[test]
fn a_dropped_connection_is_resumed_with_range() {
    let body = made_up();
    let (url, seen) = serve(body.clone(), Mode::DropOnce);
    let dest = folder("drop").join("file.bin");
    let (size, sha) = (body.len() as u64, hash_of(&body));
    let stop = AtomicBool::new(false);
    assert_eq!(get(&url, size, &sha, &dest, None, &stop), Err(FetchError::Lost));
    let have = std::fs::metadata(part_of(&dest)).unwrap().len();
    assert!(have > 0 && have < size);
    get(&url, size, &sha, &dest, None, &stop).unwrap();
    assert_eq!(std::fs::read(&dest).unwrap(), body);
    assert_eq!(seen.lock().unwrap().last().unwrap().as_deref(), Some(format!("bytes={have}-").as_str()));
}

#[test]
fn a_server_that_ignores_range_restarts_cleanly() {
    let body = made_up();
    let (url, seen) = serve(body.clone(), Mode::NoRange);
    let dest = folder("norange").join("file.bin");
    std::fs::write(part_of(&dest), vec![9u8; 1000]).unwrap();
    get(&url, body.len() as u64, &hash_of(&body), &dest, None, &AtomicBool::new(false)).unwrap();
    assert_eq!(std::fs::read(&dest).unwrap(), body);
    assert_eq!(seen.lock().unwrap()[0].as_deref(), Some("bytes=1000-"));
}

#[test]
fn cancel_no_space_and_refused_addresses() {
    let body = made_up();
    let (url, seen) = serve(body.clone(), Mode::Good);
    let dest = folder("cancel").join("file.bin");
    let (size, sha) = (body.len() as u64, hash_of(&body));
    assert_eq!(get(&url, size, &sha, &dest, None, &AtomicBool::new(true)), Err(FetchError::Cancelled));
    assert!(!dest.exists());
    let before = seen.lock().unwrap().len();
    assert!(matches!(get(&url, size, &sha, &dest, Some(10), &AtomicBool::new(false)), Err(FetchError::NoSpace { .. })));
    assert_eq!(seen.lock().unwrap().len(), before, "nothing was asked for without room for it");
    // plain http is for test instances only, and a redirect to another plain address is refused
    let r = Request { url: &url, size, sha256: &sha, unpacked: 0 };
    assert_eq!(download(&r, &dest, false, None, &AtomicBool::new(false), &mut |_| {}), Err(FetchError::Refused));
    let (moved, _) = serve(body.clone(), Mode::Redirect);
    assert_eq!(get(&moved, size, &sha, &dest, None, &AtomicBool::new(false)), Err(FetchError::Refused));
}

#[test]
fn only_secure_addresses_are_allowed() {
    let u = |s: &str| reqwest::Url::parse(s).unwrap();
    assert!(url_allowed(&u("https://example.com/a"), false));
    assert!(url_allowed(&u("http://127.0.0.1:5/a"), true));
    for bad in ["http://127.0.0.1:5/a", "http://example.com/a", "ftp://example.com/a"] {
        assert!(!url_allowed(&u(bad), false), "{bad}");
    }
    assert!(!url_allowed(&u("http://localhost:5/a"), true));
    assert!(!url_allowed(&u("http://127.0.0.1.example.com/a"), true));
}

fn zip_of(dir: &Path, name: &str, files: &[&str]) -> PathBuf {
    let src = dir.join(format!("{name}-src"));
    for f in files {
        let p = src.join(f);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, format!("made up {f}")).unwrap();
    }
    let zip = dir.join(format!("{name}.zip"));
    let top = files[0].split('/').next().unwrap();
    run_tar(&["-a".as_ref(), "-cf".as_ref(), zip.as_os_str(), "-C".as_ref(), src.as_os_str(), top.as_ref()]).unwrap();
    zip
}

#[test]
fn a_zip_is_unpacked_through_staging() {
    let d = folder("zip");
    let zip = zip_of(&d, "whisper", &["Release/whisper-server.exe", "Release/ggml.dll"]);
    let (staging, dest) = (d.join("staging"), d.join("out").join("bin"));
    unpack(&zip, &staging, "whisper-server.exe", false, &dest).unwrap();
    assert!(dest.join(r"Release\whisper-server.exe").is_file() && dest.join(r"Release\ggml.dll").is_file());
    assert!(!staging.exists(), "staging is cleared");
    // doing it again replaces the files (a repair)
    unpack(&zip, &staging, "whisper-server.exe", false, &dest).unwrap();
    let only = d.join("only");
    unpack(&zip, &staging, "ggml.dll", true, &only).unwrap();
    assert_eq!(std::fs::read_dir(&only).unwrap().count(), 1);
}

#[test]
fn a_wrong_archive_installs_nothing() {
    let d = folder("wrong");
    let zip = zip_of(&d, "other", &["docs/readme.txt"]);
    let (staging, dest) = (d.join("staging"), d.join("out"));
    assert!(matches!(unpack(&zip, &staging, "whisper-server.exe", false, &dest), Err(FetchError::Archive(_))));
    assert!(!dest.exists() && !staging.exists());
    let junk = d.join("junk.zip");
    std::fs::write(&junk, b"not a zip").unwrap();
    assert!(matches!(unpack(&junk, &staging, "x", false, &dest), Err(FetchError::Archive(_))));
    for bad in ["../x", "a/../../x", r"C:\x", "/x", r"\\server\x"] {
        assert!(!stays_inside(bad), "{bad}");
    }
    assert!(stays_inside("Release/whisper-server.exe") && stays_inside("./a"));
}

#[test]
fn install_downloads_a_zip_and_removes_it_afterwards() {
    let d = folder("install");
    let zip = zip_of(&d, "w", &["Release/whisper-server.exe"]);
    let body = std::fs::read(&zip).unwrap();
    let (url, _) = serve(body.clone(), Mode::Good);
    let url: &'static str = Box::leak(format!("{}.zip", url).into_boxed_str());
    let sha: &'static str = Box::leak(hash_of(&body).into_boxed_str());
    let c = Component { id: "t", name: "t", url, size: body.len() as u64, sha256: sha, licence: "MIT", from: "here", unpacked: 1000, wanted: Some("whisper-server.exe"), only_wanted: false, target: r"whisper\bin" };
    let tools = d.join("tools");
    let mut unpacked = false;
    install(&c, &tools, true, &AtomicBool::new(false), &mut |_| {}, &mut || unpacked = true).unwrap();
    assert!(unpacked && tools.join(r"whisper\bin\Release\whisper-server.exe").is_file());
    assert_eq!(std::fs::read_dir(tools.join(".downloads")).unwrap().count(), 0, "our zip and staging are gone");
}
