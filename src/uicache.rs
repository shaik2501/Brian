//! Per-app UI cache: element lists (UIA / OCR / OmniParser results) keyed by window and a layout signature, kept
//! for 10 minutes and capped in size. A changed layout (different signature) is a miss, so stale elements are never used.
use std::collections::HashMap;
use std::time::{Duration, Instant};

pub const TTL: Duration = Duration::from_secs(600);
pub const MAX_BYTES: usize = 20 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub names: Vec<String>,
    pub at: Instant,
}

#[derive(Default)]
pub struct UiCache {
    map: HashMap<(String, u64), Entry>,
}

/// A cheap signature of what a window looks like: its title class and the sorted element names.
pub fn signature(window: &str, names: &[String]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut v: Vec<&String> = names.iter().collect();
    v.sort();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    window.hash(&mut h);
    v.hash(&mut h);
    h.finish()
}

impl UiCache {
    fn bytes(&self) -> usize {
        self.map.values().map(|e| e.names.iter().map(|n| n.len() + 24).sum::<usize>()).sum()
    }

    pub fn put(&mut self, window: &str, sig: u64, names: Vec<String>, now: Instant) {
        self.map.insert((window.to_string(), sig), Entry { names, at: now });
        self.map.retain(|_, e| now.saturating_duration_since(e.at) < TTL);
        while self.bytes() > MAX_BYTES {
            let Some(k) = self.map.iter().min_by_key(|(_, e)| e.at).map(|(k, _)| k.clone()) else { break };
            self.map.remove(&k);
        }
    }

    pub fn get(&self, window: &str, sig: u64, now: Instant) -> Option<&Entry> {
        self.map.get(&(window.to_string(), sig)).filter(|e| now.saturating_duration_since(e.at) < TTL)
    }

    /// The newest unexpired entry of a window, whatever its layout signature.
    pub fn last_for(&self, window: &str, now: Instant) -> Option<Vec<String>> {
        self.map.iter().filter(|((w, _), e)| w == window && now.saturating_duration_since(e.at) < TTL).max_by_key(|(_, e)| e.at).map(|(_, e)| e.names.clone())
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hit_miss_ttl_and_changed_layout() {
        let mut c = UiCache::default();
        let t0 = Instant::now();
        let names: Vec<String> = vec!["Save".into(), "Open".into()];
        let sig = signature("notepad", &names);
        c.put("notepad", sig, names.clone(), t0);
        assert!(c.get("notepad", sig, t0 + Duration::from_secs(5)).is_some());
        assert!(c.get("notepad", signature("notepad", &["Save".into()]), t0).is_none(), "a different layout is a miss");
        assert!(c.get("notepad", sig, t0 + Duration::from_secs(601)).is_none(), "expired");
        assert_eq!(signature("a", &["x".into(), "y".into()]), signature("a", &["y".into(), "x".into()]));
    }
    #[test]
    fn size_is_capped() {
        let mut c = UiCache::default();
        let t0 = Instant::now();
        for i in 0..400u64 {
            c.put("w", i, vec!["x".repeat(200_000)], t0 + Duration::from_millis(i));
        }
        assert!(c.bytes() <= MAX_BYTES);
        assert!(c.len() > 0);
    }
}
