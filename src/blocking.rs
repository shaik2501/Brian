//! Safe ways to wait for async work from synchronous code. Tokio panics ("Cannot start a runtime from within a
//! runtime") when `block_on` is called on a thread that is already running one, so every sync helper that needs async
//! work goes through `block_on` here: inside a runtime it runs the work on its own short-lived thread.
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Run a future to completion from sync code, whether or not the calling thread is inside a tokio runtime.
pub fn block_on<F>(f: F) -> F::Output
where
    F: Future + Send,
    F::Output: Send,
{
    let go = move || {
        tokio::runtime::Builder::new_current_thread().enable_all().build().expect("tokio runtime").block_on(f)
    };
    if tokio::runtime::Handle::try_current().is_ok() {
        std::thread::scope(|s| s.spawn(go).join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
    } else {
        go()
    }
}

/// The HTTP client to use here. A pooled connection is driven by the runtime that opened it, and on a
/// single-thread runtime (as `block_on` makes) nothing drives it between calls: a request from another runtime that
/// picks it up hangs until its timeout. So only the multi-thread runtime uses the shared, pooled client.
pub fn http_client(shared: &'static std::sync::OnceLock<reqwest::Client>, build: fn() -> reqwest::Client) -> reqwest::Client {
    use tokio::runtime::{Handle, RuntimeFlavor};
    if Handle::try_current().is_ok_and(|h| h.runtime_flavor() == RuntimeFlavor::MultiThread) {
        shared.get_or_init(build).clone()
    } else {
        build()
    }
}

/// Like `block_on` but on an existing runtime (the connector runtime).
pub fn block_on_rt<F>(rt: &tokio::runtime::Runtime, f: F) -> F::Output
where
    F: Future + Send,
    F::Output: Send,
{
    if tokio::runtime::Handle::try_current().is_ok() {
        std::thread::scope(|s| s.spawn(|| rt.block_on(f)).join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
    } else {
        rt.block_on(f)
    }
}

/// Run blocking work on its own thread and wait for it from async code without blocking the runtime, giving up when
/// `stop` is set or `limit` passes. The thread is left to finish by its own socket timeouts.
pub async fn run_cancellable<T, F>(stop: &AtomicBool, limit: Duration, f: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    let (tx, mut rx) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("brian-blocking".into())
        .spawn(move || {
            let _ = tx.send(f());
        })
        .map_err(|e| e.to_string())?;
    let t = Instant::now();
    loop {
        match rx.try_recv() {
            Ok(v) => return Ok(v),
            Err(tokio::sync::oneshot::error::TryRecvError::Closed) => return Err("the helper stopped unexpectedly".into()),
            Err(_) => {}
        }
        if stop.load(Ordering::SeqCst) {
            return Err("stopped".into());
        }
        if t.elapsed() > limit {
            return Err("timed out".into());
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_on_works_outside_and_inside_a_runtime() {
        assert_eq!(block_on(async { 1 + 1 }), 2);
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let v = rt.block_on(async { block_on(async { 5 }) });
        assert_eq!(v, 5);
    }

    #[test]
    fn cancellable_stops_and_times_out() {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        rt.block_on(async {
            let stop = AtomicBool::new(false);
            assert_eq!(run_cancellable(&stop, Duration::from_secs(2), || 7).await, Ok(7));
            let r = run_cancellable(&stop, Duration::from_millis(200), || std::thread::sleep(Duration::from_secs(2))).await;
            assert_eq!(r.unwrap_err(), "timed out");
            stop.store(true, Ordering::SeqCst);
            let r = run_cancellable(&stop, Duration::from_secs(5), || std::thread::sleep(Duration::from_secs(1))).await;
            assert_eq!(r.unwrap_err(), "stopped");
        });
    }
}

#[cfg(test)]
mod wiring_tests {
    fn prod(src: &str) -> &str {
        src.split("#[cfg(test)]").next().unwrap_or(src)
    }

    #[test]
    fn sync_helpers_reachable_from_a_job_never_build_their_own_runtime() {
        for (name, src) in [
            ("cdp.rs", include_str!("cdp.rs")),
            ("memmon.rs", include_str!("memmon.rs")),
            ("local.rs", include_str!("local.rs")),
            ("gemini.rs", include_str!("gemini.rs")),
            ("remote.rs", include_str!("remote.rs")),
        ] {
            let p = prod(src);
            assert!(!p.contains("Builder::new_current_thread"), "{name} builds a runtime that panics inside a running one; use crate::blocking::block_on");
        }
        assert!(!prod(include_str!("mcp.rs")).contains("rt().block_on("), "mcp.rs must use blocking::block_on_rt");
        assert!(include_str!("agent.rs").contains("cdp_task(sh"), "page tools run through the cancellable helper");
    }
}

#[cfg(test)]
mod after26_tests {
    use crate::tools;

    #[test]
    fn tour_visits_every_page_section_and_the_first_run_screen() {
        let s = crate::ui::tour_stops();
        assert_eq!(s.iter().filter(|x| !x.0.starts_with("setup-")).count(), 2 + crate::pages::Page::TOP.len() - 1 + crate::view::Section::ALL.len());
        assert!(s.iter().any(|x| x.3 && x.0 == "setup-speech-downloading") && s.iter().any(|x| x.0 == "setup-ready-done"));
        assert!(s.iter().any(|x| x.3 && x.0 == "first-run"));
        assert!(!s.iter().any(|x| x.0 == "settings-advanced" || x.0 == "usage"), "both are gone");
        assert_eq!(s.iter().any(|x| x.0 == "remote-control"), cfg!(feature = "remote"));
    }

    #[test]
    fn tools_and_prompt_paragraphs_follow_the_job() {
        let names = |v: &serde_json::Value| v[0]["functionDeclarations"].as_array().unwrap().iter().map(|d| d["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        let full = {
            tools::set_job_command("");
            tools::set_monitors(true);
            (names(&tools::declarations()), tools::declarations().to_string().len(), crate::agent::system_text().len())
        };
        assert!(full.0.contains(&"files".to_string()) && full.0.contains(&"switch_monitor".to_string()) && full.0.contains(&"wait_for_reply".to_string()));
        tools::set_job_command("press the Archive later button on the practice page");
        tools::set_monitors(false);
        let small = (names(&tools::declarations()), tools::declarations().to_string().len(), crate::agent::system_text().len());
        for gone in ["files", "switch_monitor", "wait_for_reply"] {
            assert!(!small.0.contains(&gone.to_string()), "{gone}");
        }
        assert!(small.0.contains(&"click_element".to_string()) && small.0.contains(&"open_item".to_string()) && small.0.contains(&"launch_app".to_string()));
        assert!(small.1 < full.1 && small.2 < full.2);
        let sys = crate::agent::system_text();
        assert!(!sys.contains("MONITORS:") && !sys.contains("CHAT JOBS:") && !sys.contains("FILES:"));
        println!("PROMPT SIZE bytes: all tools {} decls + {} system; this job {} decls + {} system", full.1, full.2, small.1, small.2);
        // a file job gets the files tool and its paragraph back
        tools::set_job_command("copy report.pdf to my Documents folder");
        assert!(names(&tools::declarations()).contains(&"files".to_string()) && crate::agent::system_text().contains("FILES:"));
        tools::set_job_command("");
        tools::set_monitors(true);
    }

    #[test]
    fn request_counts_line_has_all_four_counters() {
        let l = crate::gemini::request_counts();
        for k in ["total=", "retries=", "hedges=", "fast_503_switches="] {
            assert!(l.contains(k), "{l}");
        }
    }
}
