//! Made-up keys only, against a pretend model on 127.0.0.1.
use super::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;

const A: &str = "pretend-only-key-aaaaaaaaaaaaaaaaaaaaQQa1";
const B: &str = "pretend-only-key-bbbbbbbbbbbbbbbbbbbbWWb2";

fn two() -> Settings {
    let mut s = Settings { api_key: A.into(), ..Default::default() };
    add(&mut s, "Spare", B).unwrap();
    s
}

#[test]
fn old_files_load_as_main_key_and_round_trip() {
    let s = Settings::from_toml(&format!("api_key = \"{A}\"\n")).unwrap();
    let r = rows(&s);
    assert_eq!((r.len(), r[0].name.as_str(), r[0].in_use, r[0].ends.as_str()), (1, "Main key", true, "ends in ...QQa1"));
    assert_eq!(in_use_line(&s).as_deref(), Some("Main key, ends in ...QQa1"));
    let two = two();
    let t = toml::to_string_pretty(&two).unwrap();
    let back = Settings::from_toml(&t).unwrap();
    assert_eq!((back.keys.clone(), back.key_id, back.api_key.as_str()), (two.keys.clone(), 1, A));
    assert!(Settings::from_toml("").unwrap().keys.is_empty());
    assert!(!toml::to_string_pretty(&Settings::default()).unwrap().contains("key_id"));
}

#[test]
fn add_rename_use_remove() {
    let mut s = two();
    assert!(add(&mut s, "x", &format!(" {B} ")).unwrap_err().contains("Spare"), "no duplicates");
    assert!(add(&mut s, "x", "two words").is_err());
    assert!(remove(&mut s, 1, None).is_err(), "removing the one in use asks which is next");
    rename(&mut s, 2, "Work").unwrap();
    assert!(rename(&mut s, 2, " ").is_err());
    use_key(&mut s, 2).unwrap();
    assert_eq!(s.api_key, B);
    use_key(&mut s, 1).unwrap();
    remove(&mut s, 1, Some(2)).unwrap();
    assert_eq!((s.api_key.as_str(), s.key_id, s.keys.len()), (B, 2, 1));
    assert!(remove(&mut s, 2, None).is_err(), "the only key stays");
    // a page that sets api_key directly changes the key in use and keeps its name
    s.api_key = A.into();
    normalize(&mut s);
    assert_eq!((s.keys.len(), s.keys[0].name.as_str(), s.keys[0].key.0.as_str()), (1, "Work", A));
    record_check(&mut s, 2, &KeyCheck::LimitReached, 5);
    assert_eq!((s.keys[0].state, s.keys[0].checked), (KeyState::Works, 5));
    record_check(&mut s, 2, &KeyCheck::ServerBusy, 6);
    assert_eq!(s.keys[0].state, KeyState::Works);
    record_check(&mut s, 2, &KeyCheck::WrongKey, 7);
    assert_eq!(s.keys[0].state, KeyState::Refused);
}

#[test]
fn debug_output_never_holds_a_key() {
    let s = two();
    let text = format!("{s:?} {s:#?} {:?} {:?} {:?}", s.keys, rows(&s), Failover::Next(Secret(A.into())));
    assert!(!text.contains(A) && !text.contains(B) && !text.contains("aaaaaaaa"), "{text}");
    assert!(text.contains("Spare"));
}

#[test]
fn only_a_refused_key_counts_as_dead() {
    let body = |m: &str, r: &str| format!(r#"{{"error":{{"message":"{m}","details":[{{"reason":"{r}"}}]}}}}"#);
    for (status, b) in [
        (400, body("API key not valid. Please pass a valid API key.", "API_KEY_INVALID")),
        (400, body("API key expired. Please renew the API key.", "API_KEY_INVALID")),
        (401, body("Request had invalid authentication credentials.", "")),
        (403, body("Your API key was reported as leaked. Please use another API key.", "")),
        (403, body("The API key is disabled.", "")),
    ] {
        assert!(refused(status, &b), "{status} {b}");
    }
    for (status, b) in [
        (429, body("Resource has been exhausted (RESOURCE_EXHAUSTED). Your API key quota is exceeded.", "")),
        (503, body("The model is overloaded.", "")),
        (500, body("API key not valid", "")),
        (0, "request timed out".to_string()),
        (400, body("User location is not supported for the API use.", "")),
        (400, body("Invalid thinking level", "")),
        (403, body("Permission denied: billing is disabled for this project.", "BILLING_DISABLED")),
        (403, body("Generative Language API has not been used in this project or it is disabled.", "SERVICE_DISABLED")),
        (403, body("You do not have permission to use this model.", "")),
        (404, body("model is not found", "")),
    ] {
        assert!(!refused(status, &b), "{status} {b}");
    }
}

#[test]
fn a_running_job_moves_to_the_backup_key_only_when_the_key_is_refused() {
    if !crate::setup::net_tests::in_child("keys::tests::a_running_job_moves_to_the_backup_key_only_when_the_key_is_refused", &[]) {
        return;
    }
    let dir = std::env::temp_dir().join(format!("brian-keys-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    crate::runlog::init(dir.clone());
    // what the server does for key A, and for key B
    let mode = Arc::new(Mutex::new((200u16, 200u16)));
    let seen: Arc<Mutex<Vec<char>>> = Default::default();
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
                let a = head.contains(A);
                log.lock().unwrap().push(if a { 'A' } else if head.contains(B) { 'B' } else { '?' });
                let (ma, mb) = *m.lock().unwrap();
                let status = if a { ma } else { mb };
                let text = match status {
                    1 => {
                        std::thread::sleep(std::time::Duration::from_secs(5));
                        return;
                    }
                    400 => r#"{"error":{"message":"API key not valid. Please pass a valid API key.","details":[{"reason":"API_KEY_INVALID"}]}}"#.to_string(),
                    429 => r#"{"error":{"message":"You exceeded your current quota (RESOURCE_EXHAUSTED)."}}"#.to_string(),
                    503 => r#"{"error":{"message":"overloaded"}}"#.to_string(),
                    403 => r#"{"error":{"message":"You do not have permission to use this model."}}"#.to_string(),
                    _ if head.contains("alt=sse") => "data: {\"candidates\":[]}\n\n".to_string(),
                    _ => r#"{"candidates":[{"content":{"parts":[{"text":"OK"}]}}]}"#.to_string(),
                };
                let _ = write!(c, "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
            });
        }
    });
    unsafe {
        std::env::set_var("BRIAN_TEST_INSTANCE", "keys");
        std::env::set_var("BRIAN_TEST_MODEL_URL", &url);
    }
    let live = Arc::new(RwLock::new(two()));
    install(live.clone());
    let said: Mutex<String> = Default::default();
    let ask = |model: &str| {
        let got = crate::blocking::block_on(crate::gemini::generate(A, model, &serde_json::json!({}), 1, &|m| said.lock().unwrap().push_str(&m)));
        let got = got.map(|_| ()).map_err(|e| format!("{e} {e:?}"));
        crate::runlog::line(&format!("{got:?}"));
        got
    };
    let order = || seen.lock().unwrap().drain(..).collect::<String>();
    // a limit, a busy server, a timeout and a model refusal never switch
    for (n, status) in [429u16, 503, 1, 403].into_iter().enumerate() {
        *mode.lock().unwrap() = (status, 200);
        assert!(ask(&format!("model-{n}")).is_err());
        let o = order();
        assert!(!o.is_empty() && o.chars().all(|c| c == 'A'), "{status}: {o}");
        assert_eq!(live.read().unwrap().api_key, A);
        assert_eq!(take_notice(), None);
    }
    // the key is refused: the same request carries on with the backup, and says so once
    *mode.lock().unwrap() = (400, 200);
    assert_eq!(ask("m"), Ok(()));
    assert_eq!(order(), "AB");
    assert!(take_notice().is_some_and(|n| n.contains("Main key") && n.contains("Spare") && !n.contains(A) && !n.contains(B)));
    {
        let s = live.read().unwrap();
        assert_eq!((s.api_key.as_str(), s.key_id, s.keys[0].state), (B, 2, KeyState::Refused));
    }
    // the job still holds the old key: it goes straight to the new one
    assert_eq!(ask("m"), Ok(()));
    assert_eq!((order(), take_notice()), ("B".to_string(), None));
    // the streaming path does the same
    *live.write().unwrap() = two();
    let stream = || crate::blocking::block_on(async { crate::gemini::stream_open(A, "m", &serde_json::json!({}), 5).await.map(|_| ()).map_err(|e| format!("{e} {e:?}")) });
    assert_eq!(stream(), Ok(()));
    assert_eq!(order(), "AB");
    assert!(take_notice().is_some());
    // every key refused: one clear line, each key tried once
    *live.write().unwrap() = two();
    *mode.lock().unwrap() = (400, 400);
    let e = ask("m").unwrap_err();
    assert!(e.contains(ALL_REFUSED), "{e}");
    assert_eq!(order(), "AB");
    let e = stream().unwrap_err();
    assert!(e.contains(ALL_REFUSED), "{e}");
    assert!(order().len() <= 1, "no loop");
    let logged = std::fs::read_to_string(dir.join("brian.log")).unwrap_or_default();
    let all = format!("{logged}{}{e}{:?}", said.lock().unwrap(), live.read().unwrap());
    assert!(logged.contains("Gemini") && !all.contains(A) && !all.contains(B), "{all}");
    let _ = std::fs::remove_dir_all(&dir);
}
