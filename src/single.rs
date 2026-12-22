//! One Brian per user: a named mutex plus a named event the second launch uses to wake the first.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateEventW, CreateMutexW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE};

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub struct Instance {
    mutex: HANDLE,
    event: HANDLE,
}

unsafe impl Send for Instance {}

pub enum Acquire {
    First(Instance),
    /// Another instance owns the name; it was signalled (when it was listening).
    Second,
}

/// Dev only: `BRIAN_TEST_INSTANCE=<suffix>` runs a separate Brian beside the real one. Only [A-Za-z0-9_-], at most 32
/// characters; anything else (or empty) is ignored.
pub fn test_suffix(raw: &str) -> Option<String> {
    let ok = !raw.is_empty() && raw.len() <= 32 && raw.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    ok.then(|| raw.to_string())
}

pub fn names_for(user: &str, suffix: Option<&str>) -> (String, String) {
    let tail = suffix.map(|s| format!(".test.{s}")).unwrap_or_default();
    (format!("Local\\BrianDesktopAgent.{user}{tail}"), format!("Local\\BrianDesktopAgent.{user}{tail}.show"))
}

pub fn names() -> (String, String) {
    let user = std::env::var("USERNAME").unwrap_or_default();
    let suffix = std::env::var("BRIAN_TEST_INSTANCE").ok().and_then(|s| test_suffix(&s));
    names_for(&user, suffix.as_deref())
}

/// Take the instance mutex. An abandoned mutex (owner crashed) cannot block: the kernel object disappears
/// with its last handle, so creating it again simply succeeds.
pub fn acquire(mutex_name: &str, event_name: &str) -> Acquire {
    unsafe {
        let m = match CreateMutexW(None, false, PCWSTR(w(mutex_name).as_ptr())) {
            Ok(h) => h,
            Err(_) => return Acquire::First(Instance { mutex: HANDLE::default(), event: HANDLE::default() }), // cannot tell: do not refuse to start
        };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(m);
            signal(event_name);
            return Acquire::Second;
        }
        let ev = CreateEventW(None, false, false, PCWSTR(w(event_name).as_ptr())).unwrap_or_default();
        Acquire::First(Instance { mutex: m, event: ev })
    }
}

/// Ask the first instance to show itself. False when nobody is listening.
pub fn signal(event_name: &str) -> bool {
    unsafe {
        match OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(w(event_name).as_ptr())) {
            Ok(h) => {
                let ok = SetEvent(h).is_ok();
                let _ = CloseHandle(h);
                ok
            }
            Err(_) => false,
        }
    }
}

impl Instance {
    /// Call `f` each time a second launch signals. Runs for the life of the process.
    pub fn listen(&self, f: impl Fn() + Send + 'static) {
        if self.event.is_invalid() {
            return;
        }
        let h = self.event.0 as usize;
        std::thread::Builder::new()
            .name("brian-single".into())
            .spawn(move || loop {
                let ev = HANDLE(h as *mut _);
                if unsafe { WaitForSingleObject(ev, 1000) } == WAIT_OBJECT_0 {
                    f();
                } else {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            })
            .ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;

    #[test]
    fn test_instance_suffix_rules() {
        assert_eq!(test_suffix(""), None);
        assert_eq!(test_suffix("dev-1_A"), Some("dev-1_A".into()));
        assert_eq!(test_suffix(&"a".repeat(32)).map(|s| s.len()), Some(32));
        assert_eq!(test_suffix(&"a".repeat(33)), None);
        for bad in ["a b", "a\\b", "a.b", "..\\x", "é", "a\0b", "a/b"] {
            assert_eq!(test_suffix(bad), None, "{bad}");
        }
        let (m, e) = names_for("Sam", None);
        let (tm, te) = names_for("Sam", Some("t1"));
        assert_ne!(m, tm);
        assert_ne!(e, te);
        assert!(tm.ends_with(".test.t1") && te.ends_with(".test.t1.show"));
    }

    #[test]
    fn second_is_refused_and_first_is_signalled_then_name_is_reusable() {
        let n = format!("Local\\BrianTest.{}", std::process::id());
        let e = format!("{n}.show");
        let first = match acquire(&n, &e) {
            Acquire::First(i) => i,
            Acquire::Second => panic!("first launch must win"),
        };
        let hits = Arc::new(AtomicU32::new(0));
        let h2 = hits.clone();
        first.listen(move || {
            h2.fetch_add(1, Ordering::SeqCst);
        });
        assert!(matches!(acquire(&n, &e), Acquire::Second));
        for _ in 0..40 {
            if hits.load(Ordering::SeqCst) > 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        // the owner goes away (as after a crash): the name is free again
        unsafe {
            let _ = CloseHandle(first.mutex);
            let _ = CloseHandle(first.event);
        }
        assert!(matches!(acquire(&n, &e), Acquire::First(_)));
    }
}
