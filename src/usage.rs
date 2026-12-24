//! Gemini usage: requests and tokens per model, per day. Counts only (no prompt text, no key), kept in usage.json
//! beside the settings. Local-model calls are free and count no Gemini tokens.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, VecDeque};
use std::sync::Mutex;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Counts {
    pub requests: u64,
    pub prompt: u64,
    pub output: u64,
    pub thinking: u64,
    pub total: u64,
}

impl Counts {
    fn add(&mut self, o: &Counts) {
        self.requests += o.requests;
        self.prompt += o.prompt;
        self.output += o.output;
        self.thinking += o.thinking;
        self.total += o.total;
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Store {
    /// "2026-12-22" -> model -> counts
    pub days: BTreeMap<String, BTreeMap<String, Counts>>,
    /// local requests per day (free)
    #[serde(default)]
    pub local: BTreeMap<String, u64>,
    #[serde(default)]
    pub last_429: Option<i64>,
}

/// The tokens of one Gemini answer (usageMetadata).
pub fn tokens_of(resp: &Value) -> Counts {
    let u = &resp["usageMetadata"];
    let n = |k: &str| u[k].as_u64().unwrap_or(0);
    let (prompt, output, thinking) = (n("promptTokenCount"), n("candidatesTokenCount"), n("thoughtsTokenCount"));
    let total = if n("totalTokenCount") > 0 { n("totalTokenCount") } else { prompt + output + thinking };
    Counts { requests: 1, prompt, output, thinking, total }
}

/// "YYYY-MM-DD" for a unix time in a time zone (minutes east of UTC).
pub fn day_key(unix: i64, tz_min: i32) -> String {
    let days = (unix + tz_min as i64 * 60).div_euclid(86400);
    // civil from days (Howard Hinnant)
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:04}-{:02}-{:02}", if m <= 2 { y + 1 } else { y }, m, d)
}

impl Store {
    pub fn record(&mut self, day: &str, model: &str, c: &Counts) {
        self.days.entry(day.to_string()).or_default().entry(model.to_string()).or_default().add(c);
    }
    pub fn record_local(&mut self, day: &str) {
        *self.local.entry(day.to_string()).or_default() += 1;
    }
    pub fn today(&self, day: &str) -> BTreeMap<String, Counts> {
        self.days.get(day).cloned().unwrap_or_default()
    }
    /// All days that start with "YYYY-MM".
    pub fn month(&self, ym: &str) -> BTreeMap<String, Counts> {
        let mut out: BTreeMap<String, Counts> = BTreeMap::new();
        for (d, m) in self.days.iter().filter(|(d, _)| d.starts_with(ym)) {
            let _ = d;
            for (model, c) in m {
                out.entry(model.clone()).or_default().add(c);
            }
        }
        out
    }
    pub fn total_tokens_today(&self, day: &str) -> u64 {
        self.today(day).values().map(|c| c.total).sum()
    }
}

/// Requests left today for a model against a daily limit.
pub fn left_today(used: u64, limit: u32) -> u64 {
    (limit as u64).saturating_sub(used)
}

pub fn path() -> std::path::PathBuf {
    let mut p = crate::settings::Settings::path();
    p.set_file_name("usage.json");
    p
}

struct Live {
    store: Store,
    /// request times in the last minute (monotonic seconds), for the per-minute meter
    minute: VecDeque<std::time::Instant>,
    loaded: bool,
    alerted_day: String,
    dirty_since: Option<std::time::Instant>,
}

static LIVE: Mutex<Option<Live>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut Live) -> R) -> R {
    let mut g = LIVE.lock().unwrap();
    let l = g.get_or_insert_with(|| Live { store: Store::default(), minute: VecDeque::new(), loaded: false, alerted_day: String::new(), dirty_since: None });
    if !l.loaded {
        l.loaded = true;
        l.store = std::fs::read_to_string(path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    }
    f(l)
}

fn save(l: &mut Live) {
    // writes at most every few seconds; the rest waits for the next record or the exit flush
    if l.dirty_since.map_or(true, |t| t.elapsed().as_secs() >= 3) {
        let _ = std::fs::write(path(), serde_json::to_string(&l.store).unwrap_or_default());
        l.dirty_since = Some(std::time::Instant::now());
    }
}

fn today_key() -> String {
    let n = crate::memory::Now::system();
    day_key(n.unix, n.tz_min)
}

/// A Gemini answer arrived.
pub fn record_gemini(model: &str, resp: &Value) {
    let c = tokens_of(resp);
    let day = today_key();
    with(|l| {
        l.store.record(&day, model, &c);
        l.minute.push_back(std::time::Instant::now());
        save(l);
    });
}

pub fn record_local() {
    let day = today_key();
    with(|l| {
        l.store.record_local(&day);
        save(l);
    });
}

pub fn record_429() {
    let now = crate::memory::Now::system().unix;
    with(|l| {
        l.store.last_429 = Some(now);
        save(l);
    });
}

pub fn flush() {
    with(|l| {
        l.dirty_since = None;
        save(l);
    });
}

pub fn snapshot() -> Store {
    with(|l| l.store.clone())
}

/// Requests in the last 60 seconds.
pub fn per_minute() -> usize {
    with(|l| {
        while l.minute.front().is_some_and(|t| t.elapsed().as_secs() >= 60) {
            l.minute.pop_front();
        }
        l.minute.len()
    })
}

/// Gemini requests made today, all models: the "used" of "Gemini today: x / 500".
pub fn requests_today() -> u64 {
    let day = today_key();
    with(|l| l.store.today(&day).values().map(|c| c.requests).sum())
}

/// The two limits of Settings > General > "Gemini limits". They say what AI Studio shows for the project and drive
/// the footer line and the 80 % notice; the pacing between requests is `rpm_limit`, which is separate.
pub fn set_limits(s: &mut crate::settings::Settings, per_minute: u32, per_day: u32) {
    s.usage_rpm = per_minute.clamp(1, 100_000);
    s.usage_rpd = per_day.clamp(1, 10_000_000);
}

pub fn tokens_today() -> u64 {
    let day = today_key();
    with(|l| l.store.total_tokens_today(&day))
}

/// One line when a model has used 80% of the daily limit (once per day).
pub fn alert(limit_day: u32) -> Option<String> {
    let day = today_key();
    with(|l| {
        if l.alerted_day == day || limit_day == 0 {
            return None;
        }
        let (model, used) = l.store.today(&day).into_iter().map(|(m, c)| (m, c.requests)).max_by_key(|x| x.1)?;
        if used * 100 >= limit_day as u64 * 80 {
            l.alerted_day = day;
            Some(format!("Gemini: {used} of {limit_day} requests used today ({model}). About {} left.", left_today(used, limit_day)))
        } else {
            None
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn tokens_come_from_usage_metadata() {
        let r = json!({"usageMetadata": {"promptTokenCount": 1000, "candidatesTokenCount": 50, "thoughtsTokenCount": 200, "totalTokenCount": 1250}});
        assert_eq!(tokens_of(&r), Counts { requests: 1, prompt: 1000, output: 50, thinking: 200, total: 1250 });
        // no total: the parts are added; no metadata: just the request
        assert_eq!(tokens_of(&json!({"usageMetadata": {"promptTokenCount": 5, "candidatesTokenCount": 1}})).total, 6);
        assert_eq!(tokens_of(&json!({})), Counts { requests: 1, ..Counts::default() });
    }

    #[test]
    fn days_and_months_add_up_per_model() {
        assert_eq!(day_key(0, 0), "1970-01-01");
        assert_eq!(day_key(1_766_400_000, 0), "2025-12-22");
        assert_eq!(day_key(1_766_447_999, 120), "2025-12-23", "the time zone moves the day");
        let mut s = Store::default();
        let c = Counts { requests: 1, prompt: 10, output: 2, thinking: 0, total: 12 };
        s.record("2026-12-21", "flash", &c);
        s.record("2026-12-22", "flash", &c);
        s.record("2026-12-22", "lite", &c);
        s.record("2027-01-01", "flash", &c);
        assert_eq!(s.today("2026-12-22").len(), 2);
        assert_eq!(s.month("2026-12")["flash"].requests, 2);
        assert_eq!(s.total_tokens_today("2026-12-22"), 24);
        s.record_local("2026-12-22");
        assert_eq!(s.local["2026-12-22"], 1);
        assert_eq!(left_today(37, 500), 463);
        assert_eq!(left_today(600, 500), 0);
    }

    #[test]
    fn limits_are_kept_in_range() {
        let mut s = crate::settings::Settings::default();
        set_limits(&mut s, 0, 20_000_000);
        assert_eq!((s.usage_rpm, s.usage_rpd, s.rpm_limit), (1, 10_000_000, 15));
    }

    #[test]
    fn the_store_holds_only_counts() {
        let mut s = Store::default();
        s.record("2026-12-22", "m", &Counts { requests: 1, ..Counts::default() });
        s.last_429 = Some(5);
        let t = serde_json::to_string(&s).unwrap();
        assert!(!t.to_lowercase().contains("key") && !t.contains("prompt text"), "{t}");
        let back: Store = serde_json::from_str(&t).unwrap();
        assert_eq!(back.last_429, Some(5));
    }
}

#[cfg(test)]
mod alert_tests {
    use super::*;
    #[test]
    fn the_alert_fires_once_at_80_percent() {
        let day = today_key();
        with(|l| {
            l.store = Store::default();
            l.alerted_day.clear();
        });
        let c = Counts { requests: 1, ..Counts::default() };
        with(|l| (0..39).for_each(|_| l.store.record(&day, "m", &c)));
        assert!(alert(50).is_none());
        with(|l| l.store.record(&day, "m", &c));
        assert!(alert(50).is_some());
        assert!(alert(50).is_none(), "only once a day");
    }
}
