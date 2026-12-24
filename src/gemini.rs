use anyhow::{anyhow, Result};
use serde_json::Value;
use std::{sync::OnceLock, time::Duration};

const REAL_BASE: &str = "https://generativelanguage.googleapis.com/v1beta";

/// The address of a local pretend model for tests: only with BRIAN_TEST_INSTANCE set and a host of exactly 127.0.0.1.
pub fn test_model_url() -> Option<String> {
    std::env::var("BRIAN_TEST_INSTANCE").ok().filter(|s| !s.trim().is_empty())?;
    let u = std::env::var("BRIAN_TEST_MODEL_URL").ok()?;
    accept_test_url(&u)
}

fn accept_test_url(u: &str) -> Option<String> {
    let rest = u.strip_prefix("http://127.0.0.1:")?;
    let port: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    let after = &rest[port.len()..];
    if port.is_empty() || !(after.is_empty() || after.starts_with('/')) {
        return None;
    }
    Some(format!("http://127.0.0.1:{port}{}", after.trim_end_matches('/')))
}

fn base() -> String {
    test_model_url().unwrap_or_else(|| REAL_BASE.to_string())
}

/// The key header value: the real key goes only to Google; a local pretend model gets a dummy word.
fn key_for_send(key: &str) -> String {
    // unit tests may tell their made-up keys apart at the pretend model
    if test_model_url().is_some() && !(cfg!(test) && key.starts_with("pretend-only-")) { "test-dummy-key".to_string() } else { key.to_string() }
}

#[cfg(test)]
mod test_url_tests {
    use super::accept_test_url;
    #[test]
    fn only_the_loopback_address_is_accepted() {
        assert_eq!(accept_test_url("http://127.0.0.1:8765").as_deref(), Some("http://127.0.0.1:8765"));
        assert_eq!(accept_test_url("http://127.0.0.1:8765/v1beta/").as_deref(), Some("http://127.0.0.1:8765/v1beta"));
        for bad in ["http://localhost:8765", "http://127.0.0.1.evil.com:80", "http://127.0.0.1@evil.com:80", "https://127.0.0.1:8765", "http://127.0.0.1", "http://127.0.0.1:80evil", "http://10.0.0.1:80"] {
            assert_eq!(accept_test_url(bad), None, "{bad}");
        }
    }
}

fn client() -> reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    crate::blocking::http_client(&C, || {
        reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .pool_idle_timeout(Duration::from_secs(120))
            .build()
            .expect("http client")
    })
}

#[derive(Debug)]
pub struct ApiError {
    pub status: u16,
    pub message: String,
}
impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Gemini HTTP {}: {}", self.status, self.message)
    }
}
impl std::error::Error for ApiError {}

async fn parse(resp: reqwest::Response) -> Result<Value> {
    let status = resp.status();
    let text = resp.text().await.map_err(|e| anyhow!("reading response: {}", e.without_url()))?;
    if !status.is_success() {
        let msg = serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| v["error"]["message"].as_str().map(String::from))
            .unwrap_or_else(|| text.chars().take(300).collect());
        return Err(ApiError { status: status.as_u16(), message: msg }.into());
    }
    serde_json::from_str(&text).map_err(|e| anyhow!("invalid JSON from Gemini: {e}"))
}

fn retryable(status: u16) -> bool {
    matches!(status, 0 | 429 | 500 | 503 | 504)
}

fn retry_delay(msg_body: &str) -> Option<u64> {
    // Google RetryInfo: "retryDelay": "2s" / "0.5s"
    let v: Value = serde_json::from_str(msg_body).ok()?;
    for d in v["error"]["details"].as_array()? {
        if let Some(s) = d["retryDelay"].as_str() {
            let secs: f64 = s.trim_end_matches('s').parse().ok()?;
            return Some((secs * 1000.0) as u64);
        }
    }
    None
}

fn without_key(msg: String, key: &str) -> String {
    if key.len() < 8 { msg } else { msg.replace(key, "[key]") }
}

/// (error, how long Google asks to wait, whether Google refused the key itself)
type Failed = (ApiError, Option<u64>, bool);

async fn generate_once(key: &str, model: &str, body: &Value, timeout_s: u64) -> std::result::Result<Value, Failed> {
    if cap_reached() {
        return Err((ApiError { status: CAP_STATUS, message: format!("request cap reached ({} requests, BRIAN_MAX_REQUESTS)", request_cap().unwrap_or(0)) }, None, false));
    }
    record(model);
    let url = format!("{}/models/{model}:generateContent", base());
    let resp = client()
        .post(url)
        .header("x-goog-api-key", key_for_send(key))
        .timeout(Duration::from_secs(timeout_s.max(1)))
        .json(body)
        .send()
        .await
        .map_err(|e| {
            let kind = if e.is_timeout() { "request timed out" } else { "network error" };
            (ApiError { status: 0, message: format!("{kind} ({})", e.without_url()) }, None, false)
        })?;
    let status = resp.status();
    let text = match resp.text().await {
        Ok(t) => t,
        Err(e) => {
            let kind = if e.is_timeout() { "response timed out" } else { "read error" };
            return Err((ApiError { status: 0, message: format!("{kind} ({})", e.without_url()) }, None, false));
        }
    };
    if !status.is_success() {
        let msg = serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| v["error"]["message"].as_str().map(String::from))
            .unwrap_or_else(|| text.chars().take(300).collect());
        if status.as_u16() == 429 {
            crate::usage::record_429();
        }
        let delay = if status.as_u16() == 429 { retry_delay(&text) } else { None };
        let dead = crate::keys::refused(status.as_u16(), &text);
        return Err((ApiError { status: status.as_u16(), message: without_key(msg, key) }, delay, dead));
    }
    let v: Value = serde_json::from_str(&text).map_err(|e| (ApiError { status: 0, message: format!("invalid JSON from Gemini: {e}") }, None, false))?;
    crate::usage::record_gemini(model, &v);
    Ok(v)
}

/// generateContent with up to 2 retries (backoff 400 ms, 1200 ms) on 429/500/503/504/timeout.
/// Every outbound call to Google counts here, so a test can prove local mode makes none.
pub static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub async fn generate(key: &str, model: &str, body: &Value, timeout_s: u64, on_retry: &(dyn Fn(String) + Sync)) -> Result<Value> {
    CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let backoff = [400u64, 1200];
    let mut attempt = 0;
    let mut key = crate::keys::follow(key);
    loop {
        match generate_once(&key, model, body, timeout_s).await {
            Ok(v) => return Ok(v),
            Err((e, rd, dead)) => {
                if dead {
                    match crate::keys::fail_over(&key) {
                        crate::keys::Failover::Next(k) => {
                            crate::runlog::line("Gemini refused the key; carrying on with the next saved one");
                            key = k.0;
                            continue;
                        }
                        crate::keys::Failover::NoneLeft => return Err(all_refused()),
                        crate::keys::Failover::NotSaved => return Err(e.into()),
                    }
                }
                if e.status == 429 {
                    let m = e.message.to_lowercase();
                    if m.contains("quota") || m.contains("exceeded") || m.contains("resource_exhausted") {
                        let d = rd.unwrap_or(30_000).clamp(1_000, 60_000);
                        mark_exhausted(model, Duration::from_millis(d));
                        return Err(e.into());
                    }
                }
                if e.status == 503 && BACKUP_READY.load(std::sync::atomic::Ordering::SeqCst) {
                    // busy ("high demand"): the backup model is tried at once instead of paying for retries here
                    REQ_FAST503.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    return Err(e.into());
                }
                if attempt < backoff.len() && retryable(e.status) {
                    REQ_RETRIES.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    let mut wait = backoff[attempt];
                    if let Some(d) = rd {
                        if d <= 3000 {
                            wait = d;
                        }
                    }
                    on_retry(format!("{model}: {e} - retry {}/2 in {wait} ms", attempt + 1));
                    tokio::time::sleep(Duration::from_millis(wait)).await;
                    attempt += 1;
                } else {
                    return Err(e.into());
                }
            }
        }
    }
}

fn all_refused() -> anyhow::Error {
    // 401 is not a status the model chain switches on, so the job stops here
    ApiError { status: 401, message: crate::keys::ALL_REFUSED.into() }.into()
}

pub async fn list_models(key: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let mut token: Option<String> = None;
    loop {
        let mut url = format!("{}/models?pageSize=200", base());
        if let Some(t) = &token {
            url.push_str(&format!("&pageToken={t}"));
        }
        let resp = client().get(url).header("x-goog-api-key", key_for_send(key)).send().await.map_err(|e| anyhow!("network error: {}", e.without_url()))?;
        let v = parse(resp).await?;
        if let Some(arr) = v["models"].as_array() {
            for m in arr {
                let ok = m["supportedGenerationMethods"]
                    .as_array()
                    .map(|a| a.iter().any(|x| x == "generateContent"))
                    .unwrap_or(false);
                if ok {
                    if let Some(n) = m["name"].as_str() {
                        out.push(n.strip_prefix("models/").unwrap_or(n).to_string());
                    }
                }
            }
        }
        match v["nextPageToken"].as_str() {
            Some(t) if !t.is_empty() => token = Some(t.to_string()),
            _ => break,
        }
    }
    Ok(out)
}

/// One tiny request for the setup's key check: no retries. Status 0 means no answer arrived.
pub async fn probe(key: &str, model: &str) -> std::result::Result<(), (u16, String)> {
    let body = serde_json::json!({"contents": [{"role": "user", "parts": [{"text": "Reply with OK"}]}], "generationConfig": {"maxOutputTokens": 8}});
    generate_once(key, model, &body, 20).await.map(|_| ()).map_err(|(e, _, _)| (e.status, e.message))
}

/// Blocking helper for the GUI (Test key button).
pub fn list_models_blocking(key: &str) -> Result<Vec<String>> {
    crate::blocking::block_on(list_models(key))
}

// ---- client-side rate limiting (per model, sliding 60 s window, shared for the app session) ----
use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::Instant;

#[derive(Default)]
struct ModelBudget {
    times: VecDeque<Instant>,
    blocked_until: Option<Instant>,
}

fn budgets() -> &'static Mutex<HashMap<String, ModelBudget>> {
    static B: OnceLock<Mutex<HashMap<String, ModelBudget>>> = OnceLock::new();
    B.get_or_init(|| Mutex::new(HashMap::new()))
}

fn prune(b: &mut ModelBudget, now: Instant) {
    while b.times.front().map_or(false, |t| now.duration_since(*t) >= Duration::from_secs(60)) {
        b.times.pop_front();
    }
    if b.blocked_until.map_or(false, |u| u <= now) {
        b.blocked_until = None;
    }
}

/// How long until this model may be called again (zero = has budget now).
pub fn wait_time(model: &str, rpm: u32) -> Duration {
    let now = Instant::now();
    let mut g = budgets().lock().unwrap();
    let b = g.entry(model.to_string()).or_default();
    prune(b, now);
    let mut w = Duration::ZERO;
    if let Some(u) = b.blocked_until {
        w = w.max(u.duration_since(now));
    }
    if rpm > 0 && b.times.len() >= rpm as usize {
        let oldest = b.times[b.times.len() - rpm as usize];
        w = w.max((oldest + Duration::from_secs(60)).saturating_duration_since(now));
    }
    w
}

pub fn has_budget(model: &str, rpm: u32) -> bool {
    wait_time(model, rpm).is_zero()
}

/// Requests sent to Google by this process, for test runs: total (every HTTP call), retries inside `generate`, hedges.
pub static REQ_TOTAL: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
pub static REQ_RETRIES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
pub static REQ_HEDGES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// 503 replies that moved straight to the backup model.
pub static REQ_FAST503: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// While a backup model is available, a 503 is not retried on the same model.
pub static BACKUP_READY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Test instances: BRIAN_MAX_REQUESTS=N stops sending after N requests.
pub fn request_cap() -> Option<usize> {
    std::env::var("BRIAN_MAX_REQUESTS").ok().and_then(|v| v.trim().parse().ok())
}

pub fn cap_reached() -> bool {
    request_cap().is_some_and(|c| REQ_TOTAL.load(std::sync::atomic::Ordering::SeqCst) >= c)
}

pub fn request_counts() -> String {
    use std::sync::atomic::Ordering::SeqCst;
    format!("total={} retries={} hedges={} fast_503_switches={}", REQ_TOTAL.load(SeqCst), REQ_RETRIES.load(SeqCst), REQ_HEDGES.load(SeqCst), REQ_FAST503.load(SeqCst))
}

pub const CAP_STATUS: u16 = 499;

fn record(model: &str) {
    REQ_TOTAL.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let mut g = budgets().lock().unwrap();
    g.entry(model.to_string()).or_default().times.push_back(Instant::now());
}

pub fn mark_exhausted(model: &str, d: Duration) {
    let mut g = budgets().lock().unwrap();
    g.entry(model.to_string()).or_default().blocked_until = Some(Instant::now() + d);
}

/// Cheap request to establish the TLS connection on the shared client (not counted against rpm).
pub async fn warm_up() {
    CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let _ = client().head("https://generativelanguage.googleapis.com/").timeout(Duration::from_secs(8)).send().await;
}

// ---- streaming (SSE) ----
pub struct SseStream {
    resp: reqwest::Response,
    buf: Vec<u8>,
}

/// The seam between what the brain is shown (the request body: command, element list, picture) and which brain
/// answers: a reply arrives as events in Gemini's shape, one after another. A streaming connection (Gemini Live)
/// would be a second implementation; whole replies go through `agent::Model`.
pub trait Reply {
    fn event<'a>(&'a mut self) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Option<Value>>> + 'a>>;
}

impl Reply for SseStream {
    fn event<'a>(&'a mut self) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Option<Value>>> + 'a>> {
        Box::pin(self.next())
    }
}

/// Start a reply from the cloud model that arrives in pieces.
pub async fn open_reply(key: &str, model: &str, body: &Value, timeout_s: u64) -> Result<Box<dyn Reply>> {
    Ok(Box::new(stream_open(key, model, body, timeout_s).await?))
}

pub async fn stream_open(key: &str, model: &str, body: &Value, timeout_s: u64) -> Result<SseStream> {
    CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    if cap_reached() {
        return Err(ApiError { status: CAP_STATUS, message: format!("request cap reached ({} requests, BRIAN_MAX_REQUESTS)", request_cap().unwrap_or(0)) }.into());
    }
    let url = format!("{}/models/{model}:streamGenerateContent?alt=sse", base());
    let mut key = crate::keys::follow(key);
    loop {
    record(model);
    let resp = client()
        .post(&url)
        .header("x-goog-api-key", key_for_send(&key))
        .timeout(Duration::from_secs(timeout_s.max(1)))
        .json(body)
        .send()
        .await
        .map_err(|e| ApiError { status: 0, message: format!("stream request failed ({})", e.without_url()) })?;
    let status = resp.status();
    if !status.is_success() {
        let text = resp.text().await.unwrap_or_default();
        let msg = serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| v["error"]["message"].as_str().map(String::from))
            .unwrap_or_else(|| text.chars().take(300).collect());
        if status.as_u16() == 429 {
            let m = msg.to_lowercase();
            if m.contains("quota") || m.contains("exceeded") || m.contains("resource_exhausted") {
                mark_exhausted(model, Duration::from_millis(retry_delay(&text).unwrap_or(30_000).clamp(1_000, 60_000)));
            }
        }
        if crate::keys::refused(status.as_u16(), &text) {
            match crate::keys::fail_over(&key) {
                crate::keys::Failover::Next(k) => {
                    key = k.0;
                    continue;
                }
                crate::keys::Failover::NoneLeft => return Err(all_refused()),
                crate::keys::Failover::NotSaved => {}
            }
        }
        return Err(ApiError { status: status.as_u16(), message: without_key(msg, &key) }.into());
    }
    return Ok(SseStream { resp, buf: Vec::new() });
    }
}

fn take_event(buf: &mut Vec<u8>) -> Option<String> {
    let pos = buf.windows(2).position(|w| w == b"\n\n").map(|p| (p, 2)).or_else(|| buf.windows(4).position(|w| w == b"\r\n\r\n").map(|p| (p, 4)))?;
    let ev: Vec<u8> = buf.drain(..pos.0 + pos.1).collect();
    Some(String::from_utf8_lossy(&ev[..pos.0]).to_string())
}

fn parse_event(ev: &str) -> Result<Option<Value>> {
    let mut data = String::new();
    for line in ev.lines() {
        if let Some(d) = line.strip_prefix("data:") {
            data.push_str(d.trim_start());
        }
    }
    if data.is_empty() || data == "[DONE]" {
        return Ok(None);
    }
    serde_json::from_str(&data).map(Some).map_err(|e| anyhow!("bad SSE JSON: {e}"))
}

impl SseStream {
    /// Next JSON chunk, or None at end of stream.
    pub async fn next(&mut self) -> Result<Option<Value>> {
        loop {
            if let Some(ev) = take_event(&mut self.buf) {
                if let Some(v) = parse_event(&ev)? {
                    return Ok(Some(v));
                }
                continue;
            }
            match self.resp.chunk().await {
                Ok(Some(c)) => self.buf.extend_from_slice(&c),
                Ok(None) => {
                    if self.buf.iter().all(|b| b.is_ascii_whitespace()) {
                        return Ok(None);
                    }
                    let rest = String::from_utf8_lossy(&std::mem::take(&mut self.buf)).to_string();
                    return parse_event(&rest);
                }
                Err(e) => return Err(ApiError { status: 0, message: format!("stream read failed ({})", e.without_url()) }.into()),
            }
        }
    }
}
