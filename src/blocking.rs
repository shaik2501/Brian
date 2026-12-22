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
