use super::*;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn p(pid: u32, parent: u32, start: u64, exe: &str) -> Proc {
    Proc { pid, parent, start, exe: exe.into(), connected: false }
}

fn rec(pid: u32, start: u64, exe: &str, owner_pid: u32, owner_start: u64) -> Record {
    Record { pid, start, exe: exe.into(), owner_pid, owner_start }
}

#[test]
fn a_recorded_helper_is_ended_only_when_all_three_match_and_the_owner_is_gone() {
    let procs = [p(10, 1, 100, r"D:\o\ollama.exe"), p(11, 10, 110, r"D:\o\lib\llama-server.exe"), p(20, 1, 50, r"C:\b\brian.exe")];
    let l = |r: Record| leftovers(&[r], &procs, None);
    assert_eq!(l(rec(10, 100, r"d:\O\OLLAMA.EXE", 99, 1)), vec![10, 11], "with its child");
    assert_eq!(l(rec(10, 100, r"D:\o\ollama.exe", 20, 49)), vec![10, 11], "the owner's number is reused: the owner is gone");
    assert!(l(rec(10, 100, r"D:\o\ollama.exe", 20, 50)).is_empty(), "the owner is running");
    assert!(l(rec(10, 101, r"D:\o\ollama.exe", 99, 1)).is_empty(), "another start time");
    assert!(l(rec(10, 100, r"C:\other\ollama.exe", 99, 1)).is_empty(), "another program");
    assert!(l(rec(12, 100, r"D:\o\ollama.exe", 99, 1)).is_empty(), "another number");
}

#[test]
fn a_program_a_leftover_helper_started_from_elsewhere_is_never_ended() {
    let procs = [
        p(10, 1, 100, r"D:\o\ollama.exe"),
        p(11, 10, 110, r"D:\O\lib\llama-server.exe"),
        p(12, 10, 120, r"C:\Program Files\Editor\editor.exe"),
        p(13, 11, 130, r"C:\Windows\notepad.exe"),
        p(14, 10, 140, r"D:\other\tool.exe"),
    ];
    assert_eq!(leftovers(&[rec(10, 100, r"D:\o\ollama.exe", 99, 1)], &procs, None), vec![10, 11]);
}

/// A pretend connector (cmd) that opens a pretend user program (ping).
#[test]
fn a_connector_ends_alone_and_what_it_opened_lives_on() {
    let job = Job::alone().unwrap();
    let mut c = pretend();
    assert!(job.add(&c));
    assert!(wait_for(|| !children_of(c.id()).is_empty()));
    let user = children_of(c.id())[0].clone();
    drop(job); // what happens when Brian quits or dies
    assert!(wait_for(|| matches!(c.try_wait(), Ok(Some(_)))), "the connector is gone");
    std::thread::sleep(Duration::from_millis(300));
    assert!(identity(user.pid).is_some_and(|i| i.0 == user.start), "the user's program is not");
    assert!(end(&user));
}

#[test]
fn without_a_record_only_an_orphaned_idle_llama_server_of_brians_ollama_is_ended() {
    let ls = r"D:\OllamaModels\lib\ollama\llama-server.exe";
    let dir = Some(r"D:\OllamaModels");
    let l = |v: &[Proc]| leftovers(&[], v, dir);
    assert_eq!(l(&[p(5, 4, 100, ls)]), vec![5]);
    assert_eq!(l(&[p(5, 4, 100, ls), p(4, 1, 200, r"C:\x.exe")]), vec![5], "the parent's number is reused");
    assert!(l(&[p(5, 4, 100, ls), p(4, 1, 50, r"D:\OllamaModels\ollama.exe")]).is_empty(), "the parent is running");
    assert!(l(&[p(5, 4, 100, ls), p(4, 1, 0, "")]).is_empty(), "a parent we may not look at is running");
    assert!(l(&[Proc { connected: true, ..p(5, 4, 100, ls) }]).is_empty(), "somebody is using it");
    assert!(l(&[p(5, 4, 100, r"C:\Users\u\Ollama\lib\ollama\llama-server.exe")]).is_empty(), "another Ollama's");
    assert!(l(&[p(5, 4, 100, r"D:\OllamaModels2\llama-server.exe")]).is_empty());
    assert!(l(&[p(5, 4, 100, r"D:\OllamaModels\ollama.exe")]).is_empty(), "Ollama itself is never ended without a record");
    assert!(leftovers(&[], &[p(5, 4, 100, ls)], None).is_empty());
}

/// A pretend helper that starts a pretend child (cmd running ping), hidden.
fn pretend() -> Child {
    Command::new("cmd").args(["/c", "ping -n 60 127.0.0.1"]).creation_flags(0x0800_0000).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap()
}

fn children_of(pid: u32) -> Vec<Proc> {
    processes().into_iter().filter(|p| p.parent == pid && p.exe.to_lowercase().ends_with("ping.exe")).collect()
}

fn wait_for(mut f: impl FnMut() -> bool) -> bool {
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(10) {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

fn helper_with_child() -> (Child, u32) {
    let c = pretend();
    let id = c.id();
    (c, id)
}

#[test]
fn stopping_or_dropping_a_helper_ends_its_children_and_nothing_else() {
    let mut other = pretend(); // stands for a program the user started
    for drop_it in [false, true] {
        let (c, id) = helper_with_child();
        // tied before the child exists, as with Ollama and its llama-server
        let mut h = Helper::adopt(c, "cmd.exe");
        assert!(wait_for(|| !children_of(id).is_empty()));
        let kid = children_of(id)[0].clone();
        if drop_it {
            drop(h); // closing the job is also what happens when Brian dies
        } else {
            h.stop();
        }
        assert!(wait_for(|| identity(kid.pid).is_none_or(|i| i.0 != kid.start)), "the child is gone too");
    }
    assert!(matches!(other.try_wait(), Ok(None)));
    let kids = children_of(other.id());
    let _ = other.kill();
    let _ = other.wait();
    for k in kids {
        end(&k);
    }
}

#[test]
fn a_leftover_is_ended_at_the_next_start() {
    let path = std::env::temp_dir().join(format!("brian-helpers-cleanup-{}.json", std::process::id()));
    let mut c = pretend();
    let (start, exe) = identity(c.id()).unwrap();
    assert!(wait_for(|| !children_of(c.id()).is_empty()));
    let kid = children_of(c.id())[0].clone();
    let procs = || processes().into_iter().filter(|p| p.pid == c.id() || p.pid == kid.pid).collect::<Vec<_>>();
    // owner still running (this test): left alone
    let (mine, _) = identity(std::process::id()).unwrap();
    save(&path, &[rec(c.id(), start, &exe, std::process::id(), mine)]);
    let mut with_me = procs();
    with_me.push(p(std::process::id(), 0, mine, "test"));
    assert_eq!(clean_up(&path, &with_me, None), 0);
    assert_eq!(load(&path).len(), 1);
    // owner gone
    save(&path, &[rec(c.id(), start, &exe, std::process::id(), mine + 1)]);
    let seen = procs();
    assert_eq!(clean_up(&path, &seen, None), 2);
    assert!(wait_for(|| matches!(c.try_wait(), Ok(Some(_)))));
    assert!(load(&path).is_empty());
    let _ = std::fs::remove_file(path);
}

#[test]
fn what_is_started_is_written_down() {
    let path = std::env::temp_dir().join(format!("brian-helpers-record-{}.json", std::process::id()));
    let mut c = pretend();
    record(&path, c.id(), "cmd.exe");
    let v = load(&path);
    assert_eq!(v.len(), 1);
    assert_eq!((v[0].pid, v[0].owner_pid), (c.id(), std::process::id()));
    assert!(v[0].exe.to_lowercase().ends_with("cmd.exe") && v[0].start > 0 && v[0].owner_start > 0);
    wait_for(|| !children_of(c.id()).is_empty());
    let kids = children_of(c.id());
    let _ = c.kill();
    let _ = c.wait();
    kids.iter().for_each(|k| {
        end(k);
    });
    let _ = std::fs::remove_file(path);
}

#[test]
fn an_established_connection_is_seen() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let _c = std::net::TcpStream::connect(l.local_addr().unwrap()).unwrap();
    let _a = l.accept().unwrap();
    assert!(processes().iter().any(|p| p.pid == std::process::id() && p.connected));
}

/// The real Ollama on a free port of its own, started and stopped by this test.
#[test]
#[ignore]
fn real_ollama_unloads_the_helper_and_takes_its_llama_server_with_it() {
    use crate::memory::{Api, Embedder, HttpEmbedder};
    let s = crate::settings::Settings::default();
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let home = std::env::temp_dir().join("brian-real-ollama");
    for sub in ["local", "tmp"] {
        std::fs::create_dir_all(home.join(sub)).unwrap();
    }
    let start = || {
        let mut c = Command::new(&s.ollama_exe);
        c.arg("serve").envs(crate::local::child_env(&s.ollama_models_dir, true, "15m"));
        for k in ["USERPROFILE", "HOME"] {
            c.env(k, &home);
        }
        c.env("OLLAMA_HOST", format!("127.0.0.1:{port}")).env("LOCALAPPDATA", home.join("local")).env("TEMP", home.join("tmp")).env("TMP", home.join("tmp"));
        let child = c.creation_flags(0x0800_0000).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        let h = Helper::adopt(child, &s.ollama_exe);
        assert!(wait_for(|| !crate::net::nothing_listening(port)));
        h
    };
    let runners = |of: u32| processes().into_iter().filter(|p| p.parent == of && p.exe.to_lowercase().ends_with("llama-server.exe")).collect::<Vec<_>>();
    let ask = |t: &str| {
        let e = HttpEmbedder::new(&format!("http://127.0.0.1:{port}"), Api::Ollama, &s.embed_model, Duration::from_secs(60)).unwrap();
        let at = Instant::now();
        let n = e.embed(&[t.to_string()]).unwrap()[0].len();
        println!("embed: {} ms, {n} numbers", at.elapsed().as_millis());
    };
    crate::memmon::configure(&crate::settings::Settings { memory_helper_idle_secs: 3, ..s.clone() });
    let h = start();
    ask("where is my tax file");
    ask("where is my tax file again");
    assert_eq!(runners(h.id()).len(), 1);
    let t = Instant::now();
    assert!(wait_for(|| runners(h.id()).is_empty()), "unloaded after its idle time");
    println!("unloaded after {} ms", t.elapsed().as_millis());
    ask("after the unload");
    let r = runners(h.id())[0].clone();
    drop(h);
    assert!(wait_for(|| identity(r.pid).is_none_or(|i| i.0 != r.start)), "llama-server ends with its Ollama");
    crate::memmon::configure(&s);
}
