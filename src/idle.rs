//! When to free what is not being used: the voice engine and, if asked, the Whisper server.

use std::time::Duration;

/// The voice engine is unloaded after this long without speaking.
pub const VOICE_IDLE: Duration = Duration::from_secs(5 * 60);
/// Whisper is stopped after this long without a voice command ("Free memory when idle").
pub const WHISPER_IDLE: Duration = Duration::from_secs(10 * 60);

/// With memory short, Whisper is stopped after this long without a voice command.
pub const WHISPER_LOW_IDLE: Duration = Duration::from_secs(3 * 60);

/// The idle time: `real`, unless a test instance shortens it with `var` (seconds).
pub fn limit(real: Duration, var: &str) -> Duration {
    let test = std::env::var("BRIAN_TEST_INSTANCE").ok().and_then(|s| crate::single::test_suffix(&s)).is_some();
    pick(real, test, std::env::var(var).ok().as_deref())
}

fn pick(real: Duration, test_instance: bool, raw: Option<&str>) -> Duration {
    match raw.and_then(|r| r.trim().parse::<u64>().ok()) {
        Some(s) if test_instance && s > 0 => Duration::from_secs(s),
        _ => real,
    }
}

/// Loaded, nothing using it, and quiet for long enough.
pub fn due(loaded: bool, in_use: bool, quiet: Duration, limit: Duration) -> bool {
    loaded && !in_use && quiet >= limit
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_decisions() {
        let s = Duration::from_secs;
        assert!(!due(true, false, s(299), VOICE_IDLE));
        assert!(due(true, false, s(300), VOICE_IDLE));
        assert!(!due(true, true, s(9999), VOICE_IDLE), "never while in use");
        assert!(!due(false, false, s(9999), VOICE_IDLE), "nothing to free");
        assert!(!due(true, false, s(599), WHISPER_IDLE));
        assert!(due(true, false, s(600), WHISPER_IDLE));
    }

    #[test]
    fn test_override_needs_a_test_instance() {
        assert_eq!(pick(VOICE_IDLE, false, Some("3")), VOICE_IDLE);
        assert_eq!(pick(VOICE_IDLE, true, Some("3")), Duration::from_secs(3));
        assert_eq!(pick(VOICE_IDLE, true, Some("0")), VOICE_IDLE);
        assert_eq!(pick(VOICE_IDLE, true, None), VOICE_IDLE);
    }
}
