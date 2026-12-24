//! Vectors: the embedder trait, a loopback-only HTTP client, a deterministic fake, and the compact vector file.
//! Text stays the source of truth. Vectors can always be rebuilt, and vectors of different models are never mixed.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{IpAddr, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Duration;

pub trait Embedder: Send + Sync {
    /// Identifies the model. Vectors made by another id are never compared with these.
    fn model_id(&self) -> String;
    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, String>;
    /// With this many records stored, is a search by meaning worth loading a model for?
    fn worth_loading(&self, _stored: usize) -> bool {
        true
    }
    /// May new records be embedded now, after this long without a job?
    fn batch_due(&self, _quiet: Duration) -> bool {
        true
    }
}

pub fn fnv(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let (mut d, mut na, mut nb) = (0f32, 0f32, 0f32);
    for (x, y) in a.iter().zip(b) {
        d += x * y;
        na += x * x;
        nb += y * y;
    }
    if na == 0.0 || nb == 0.0 {
        0.0
    } else {
        d / (na.sqrt() * nb.sqrt())
    }
}

// ------------------------------------------------------------------ fake embedder (tests)

/// Deterministic bag-of-hashed-words embedder. Words in the same synonym group share a bucket, which gives
/// "semantic" matches without any shared word.
pub struct FakeEmbedder {
    pub dim: usize,
    pub model: String,
    groups: Vec<Vec<String>>,
    pub online: AtomicBool,
    pub delay_ms: AtomicUsize,
    pub calls: AtomicUsize,
    pub texts_seen: Mutex<Vec<String>>,
}

impl FakeEmbedder {
    pub fn new(model: &str, dim: usize) -> FakeEmbedder {
        FakeEmbedder { dim, model: model.into(), groups: vec![], online: AtomicBool::new(true), delay_ms: AtomicUsize::new(0), calls: AtomicUsize::new(0), texts_seen: Mutex::new(vec![]) }
    }
    pub fn with_groups(mut self, groups: &[&[&str]]) -> FakeEmbedder {
        self.groups = groups.iter().map(|g| g.iter().flat_map(|w| super::text::tokens(w)).collect()).collect();
        self
    }
    pub fn vec_of(&self, text: &str) -> Vec<f32> {
        let mut v = vec![0f32; self.dim];
        for t in super::text::content_tokens(text) {
            let key = self.groups.iter().find(|g| g.contains(&t)).map(|g| g[0].clone()).unwrap_or(t);
            v[(fnv(&key) % self.dim as u64) as usize] += 1.0;
        }
        let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        if n > 0.0 {
            v.iter_mut().for_each(|x| *x /= n);
        }
        v
    }
}

impl Embedder for FakeEmbedder {
    fn model_id(&self) -> String {
        self.model.clone()
    }
    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let d = self.delay_ms.load(Ordering::SeqCst);
        if d > 0 {
            std::thread::sleep(Duration::from_millis(d as u64));
        }
        if !self.online.load(Ordering::SeqCst) {
            return Err("embedder offline".into());
        }
        self.texts_seen.lock().unwrap().extend(texts.iter().cloned());
        Ok(texts.iter().map(|t| self.vec_of(t)).collect())
    }
}

// ------------------------------------------------------------------ loopback HTTP client

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Api {
    /// POST /api/embed {"model","input":[..]} -> {"embeddings":[[..]]}
    Ollama,
    /// POST /v1/embeddings {"model","input":[..]} -> {"data":[{"index","embedding"}]}
    OpenAi,
}

pub struct HttpEmbedder {
    host: String,
    port: u16,
    path: String,
    api: Api,
    model: String,
    timeout: Duration,
}

impl HttpEmbedder {
    /// Only `http://` to a loopback address (127.0.0.0/8, ::1, or the name localhost) is accepted.
    /// Memory text is never sent anywhere else: there is no way to configure another host.
    pub fn new(base_url: &str, api: Api, model: &str, timeout: Duration) -> Result<HttpEmbedder, String> {
        let rest = base_url.trim().strip_prefix("http://").ok_or("The embedding server must be an http:// address on this computer (127.0.0.1).")?;
        let (hostport, base_path) = match rest.find('/') {
            Some(i) => (&rest[..i], rest[i..].trim_end_matches('/')),
            None => (rest, ""),
        };
        let (host, port) = if let Some(r) = hostport.strip_prefix('[') {
            let (h, p) = r.split_once(']').ok_or("bad address")?;
            (h.to_string(), p.strip_prefix(':').and_then(|p| p.parse().ok()).unwrap_or(80))
        } else {
            match hostport.rsplit_once(':') {
                Some((h, p)) => (h.to_string(), p.parse::<u16>().map_err(|_| "bad port")?),
                None => (hostport.to_string(), 80),
            }
        };
        let ok = host.eq_ignore_ascii_case("localhost") || host.parse::<IpAddr>().map(|ip| ip.is_loopback()).unwrap_or(false);
        if !ok {
            return Err("Refused: memory text is only ever sent to a server on this computer (127.0.0.1).".into());
        }
        let path = format!("{}{}", base_path, if api == Api::Ollama { "/api/embed" } else { "/v1/embeddings" });
        Ok(HttpEmbedder { host, port, path, api, model: model.into(), timeout })
    }

    fn post(&self, body: &str) -> Result<Vec<u8>, String> {
        let addrs: Vec<_> = (self.host.as_str(), self.port).to_socket_addrs().map_err(|_| "cannot resolve".to_string())?.collect();
        if addrs.is_empty() || addrs.iter().any(|a| !a.ip().is_loopback()) {
            return Err("Refused: the address is not on this computer.".into());
        }
        // nothing listening on a loopback address: fail at once instead of waiting for the connection to time out
        if addrs.iter().all(|a| a.ip().is_ipv4() && crate::net::nothing_listening(a.port())) {
            return Err("embedder unreachable (nothing listens on that port)".into());
        }
        let mut addrs = addrs;
        addrs.sort_by_key(|a| a.is_ipv6());
        let mut last_err = String::from("embedder unreachable");
        let mut conn = None;
        for a in &addrs {
            match TcpStream::connect_timeout(a, self.timeout.min(Duration::from_millis(300))) {
                Ok(c) => {
                    conn = Some(c);
                    break;
                }
                Err(e) => last_err = format!("embedder unreachable ({})", e.kind()),
            }
        }
        let mut s = conn.ok_or(last_err)?;
        s.set_read_timeout(Some(self.timeout)).ok();
        s.set_write_timeout(Some(self.timeout)).ok();
        let req = format!("POST {} HTTP/1.1\r\nHost: {}:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", self.path, self.host, self.port, body.len(), body);
        s.write_all(req.as_bytes()).map_err(|e| format!("embedder write failed ({})", e.kind()))?;
        let mut buf = Vec::new();
        s.take(64 * 1024 * 1024).read_to_end(&mut buf).map_err(|e| format!("embedder read failed ({})", e.kind()))?;
        let split = buf.windows(4).position(|w| w == b"\r\n\r\n").ok_or("bad response")?;
        let head = String::from_utf8_lossy(&buf[..split]).to_string();
        let status: u16 = head.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
        if status != 200 {
            return Err(format!("embedder answered {status}"));
        }
        let body = &buf[split + 4..];
        if head.to_lowercase().contains("transfer-encoding: chunked") {
            let (mut out, mut i) = (Vec::new(), 0);
            loop {
                let nl = body[i..].windows(2).position(|w| w == b"\r\n").ok_or("bad chunk")? + i;
                let n = usize::from_str_radix(String::from_utf8_lossy(&body[i..nl]).trim(), 16).map_err(|_| "bad chunk")?;
                if n == 0 {
                    break;
                }
                out.extend_from_slice(body.get(nl + 2..nl + 2 + n).ok_or("bad chunk")?);
                i = nl + 2 + n + 2;
            }
            Ok(out)
        } else {
            Ok(body.to_vec())
        }
    }
}

impl Embedder for HttpEmbedder {
    fn model_id(&self) -> String {
        format!("{}:{}", if self.api == Api::Ollama { "ollama" } else { "openai" }, self.model)
    }
    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
        if texts.is_empty() {
            return Ok(vec![]);
        }
        let mut body = serde_json::json!({"model": self.model, "input": texts});
        if self.api == Api::Ollama {
            // measured: on the processor with a small context it takes a third of the memory and no graphics memory
            body["options"] = serde_json::json!({"num_gpu": 0, "num_ctx": 512});
            body["keep_alive"] = serde_json::json!(crate::memmon::helper_keep_alive());
        }
        let body = body.to_string();
        let resp = self.post(&body)?;
        let v: serde_json::Value = serde_json::from_slice(&resp).map_err(|_| "embedder sent bad JSON")?;
        let rows: Vec<&serde_json::Value> = match self.api {
            Api::Ollama => v["embeddings"].as_array().ok_or("no embeddings")?.iter().collect(),
            Api::OpenAi => {
                let mut d: Vec<&serde_json::Value> = v["data"].as_array().ok_or("no data")?.iter().collect();
                d.sort_by_key(|x| x["index"].as_u64().unwrap_or(0));
                d.into_iter().map(|x| &x["embedding"]).collect()
            }
        };
        if rows.len() != texts.len() {
            return Err("embedder returned the wrong number of vectors".into());
        }
        let mut out = Vec::new();
        for r in rows {
            let a = r.as_array().ok_or("bad vector")?;
            let f: Vec<f32> = a.iter().map(|x| x.as_f64().unwrap_or(f64::NAN) as f32).collect();
            if f.is_empty() || f.iter().any(|x| !x.is_finite()) || out.first().map(|o: &Vec<f32>| o.len() != f.len()).unwrap_or(false) {
                return Err("embedder returned a bad vector".into());
            }
            out.push(f);
        }
        Ok(out)
    }
}

// ------------------------------------------------------------------ vector file

#[derive(Clone, Copy, Hash, PartialEq, Eq, Debug)]
pub struct VKey {
    /// b'e' edge (fact), b'h' how-to, b'p' episode
    pub kind: u8,
    pub id: u64,
}

#[derive(Clone)]
struct Entry {
    hash: u64,
    scale: f32,
    norm: f32,
    q: Vec<i8>,
}

#[derive(Default)]
pub struct VecStore {
    pub model: String,
    pub dim: usize,
    map: HashMap<VKey, Entry>,
}

const MAGIC: &[u8; 4] = b"BMV1";

impl VecStore {
    pub fn len(&self) -> usize {
        self.map.len()
    }
    pub fn clear(&mut self) {
        self.map.clear();
        self.model.clear();
        self.dim = 0;
    }
    pub fn hash_of(&self, k: VKey) -> Option<u64> {
        self.map.get(&k).map(|e| e.hash)
    }
    pub fn remove(&mut self, k: VKey) {
        self.map.remove(&k);
    }
    pub fn retain(&mut self, f: impl Fn(&VKey) -> bool) {
        self.map.retain(|k, _| f(k));
    }
    /// Stores a vector made by `model`. A different model or size empties the store first: vectors are never mixed.
    pub fn set(&mut self, model: &str, k: VKey, hash: u64, v: &[f32]) {
        if self.model != model || (self.dim != 0 && self.dim != v.len()) {
            self.map.clear();
            self.model = model.into();
        }
        self.dim = v.len();
        let max = v.iter().fold(0f32, |m, x| m.max(x.abs()));
        let scale = if max > 0.0 { max / 127.0 } else { 1.0 };
        let q: Vec<i8> = v.iter().map(|x| (x / scale).round().clamp(-127.0, 127.0) as i8).collect();
        let norm = q.iter().map(|&x| (x as f32 * scale).powi(2)).sum::<f32>().sqrt();
        self.map.insert(k, Entry { hash, scale, norm, q });
    }
    /// Exact cosine search. Query vectors from another model/size are refused (empty result).
    pub fn search(&self, model: &str, q: &[f32], n: usize) -> Vec<(VKey, f32)> {
        if self.model != model || self.dim != q.len() || self.map.is_empty() {
            return vec![];
        }
        let qn = q.iter().map(|x| x * x).sum::<f32>().sqrt();
        if qn == 0.0 {
            return vec![];
        }
        let qmax = q.iter().fold(0f32, |m, x| m.max(x.abs()));
        let qs = if qmax > 0.0 { qmax / 127.0 } else { 1.0 };
        let qq: Vec<i8> = q.iter().map(|x| (x / qs).round().clamp(-127.0, 127.0) as i8).collect();
        let mut r: Vec<(VKey, f32)> = self
            .map
            .iter()
            .filter(|(_, e)| e.norm > 0.0)
            .map(|(k, e)| {
                let d: i32 = e.q.iter().zip(&qq).map(|(&a, &b)| a as i32 * b as i32).sum();
                (*k, d as f32 * e.scale * qs / (e.norm * qn))
            })
            .collect();
        r.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal).then(b.0.id.cmp(&a.0.id)));
        r.truncate(n);
        r
    }
    pub fn to_bytes(&self) -> Vec<u8> {
        let head = serde_json::json!({"model": self.model, "dim": self.dim, "count": self.map.len()}).to_string();
        let mut o = Vec::with_capacity(16 + self.map.len() * (self.dim + 24));
        o.extend_from_slice(MAGIC);
        o.extend_from_slice(&(head.len() as u32).to_le_bytes());
        o.extend_from_slice(head.as_bytes());
        let mut keys: Vec<_> = self.map.keys().copied().collect();
        keys.sort_by_key(|k| (k.kind, k.id));
        for k in keys {
            let e = &self.map[&k];
            o.push(k.kind);
            o.extend_from_slice(&k.id.to_le_bytes());
            o.extend_from_slice(&e.hash.to_le_bytes());
            o.extend_from_slice(&e.scale.to_le_bytes());
            o.extend_from_slice(&e.norm.to_le_bytes());
            o.extend(e.q.iter().map(|&x| x as u8));
        }
        o
    }
    /// None when the file is damaged: vectors are simply rebuilt.
    pub fn from_bytes(b: &[u8]) -> Option<VecStore> {
        if b.len() < 8 || &b[..4] != MAGIC {
            return None;
        }
        let hl = u32::from_le_bytes(b[4..8].try_into().ok()?) as usize;
        let head: serde_json::Value = serde_json::from_slice(b.get(8..8 + hl)?).ok()?;
        let (model, dim, count) = (head["model"].as_str()?.to_string(), head["dim"].as_u64()? as usize, head["count"].as_u64()? as usize);
        let mut s = VecStore { model, dim, map: HashMap::new() };
        let mut i = 8 + hl;
        let rec = 1 + 8 + 8 + 4 + 4 + dim;
        for _ in 0..count {
            let r = b.get(i..i + rec)?;
            let k = VKey { kind: r[0], id: u64::from_le_bytes(r[1..9].try_into().ok()?) };
            let hash = u64::from_le_bytes(r[9..17].try_into().ok()?);
            let scale = f32::from_le_bytes(r[17..21].try_into().ok()?);
            let norm = f32::from_le_bytes(r[21..25].try_into().ok()?);
            s.map.insert(k, Entry { hash, scale, norm, q: r[25..].iter().map(|&x| x as i8).collect() });
            i += rec;
        }
        Some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn serve_once(resp_body: &'static str, delay_ms: u64) -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            if let Ok((mut s, _)) = l.accept() {
                let mut buf = [0u8; 8192];
                let _ = s.read(&mut buf);
                std::thread::sleep(Duration::from_millis(delay_ms));
                let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", resp_body.len(), resp_body).as_bytes());
            }
        });
        port
    }

    #[test]
    fn loopback_only() {
        for u in ["http://192.168.1.5:11434", "http://example.com", "http://10.0.0.1:80", "https://127.0.0.1:11434", "http://8.8.8.8", "http://0.0.0.0:1", "http://localhost.evil.com:80", "ftp://127.0.0.1"] {
            assert!(HttpEmbedder::new(u, Api::Ollama, "m", Duration::from_millis(100)).is_err(), "{u}");
        }
        for u in ["http://127.0.0.1:11434", "http://localhost:11434", "http://[::1]:11434", "http://127.0.0.2:5/base"] {
            assert!(HttpEmbedder::new(u, Api::Ollama, "m", Duration::from_millis(100)).is_ok(), "{u}");
        }
    }

    #[test]
    fn ollama_and_openai_clients_parse_replies() {
        let p = serve_once(r#"{"embeddings":[[1.0,0.0],[0.0,2.0]]}"#, 0);
        let e = HttpEmbedder::new(&format!("http://127.0.0.1:{p}"), Api::Ollama, "nomic", Duration::from_secs(2)).unwrap();
        assert_eq!(e.model_id(), "ollama:nomic");
        let v = e.embed(&["a".into(), "b".into()]).unwrap();
        assert_eq!(v, vec![vec![1.0, 0.0], vec![0.0, 2.0]]);
        let p = serve_once(r#"{"data":[{"index":1,"embedding":[0.0,1.0]},{"index":0,"embedding":[1.0,0.0]}]}"#, 0);
        let e = HttpEmbedder::new(&format!("http://localhost:{p}"), Api::OpenAi, "m", Duration::from_secs(2)).unwrap();
        assert_eq!(e.embed(&["a".into(), "b".into()]).unwrap(), vec![vec![1.0, 0.0], vec![0.0, 1.0]]);
    }

    #[test]
    fn client_times_out_and_reports_bad_answers() {
        let p = serve_once(r#"{"embeddings":[[1.0]]}"#, 800);
        let e = HttpEmbedder::new(&format!("http://127.0.0.1:{p}"), Api::Ollama, "m", Duration::from_millis(150)).unwrap();
        let t = std::time::Instant::now();
        assert!(e.embed(&["a".into()]).is_err());
        assert!(t.elapsed() < Duration::from_millis(600));
        let p = serve_once(r#"{"embeddings":[[1.0]]}"#, 0);
        let e = HttpEmbedder::new(&format!("http://127.0.0.1:{p}"), Api::Ollama, "m", Duration::from_secs(1)).unwrap();
        assert!(e.embed(&["a".into(), "b".into()]).is_err(), "count mismatch");
        let e = HttpEmbedder::new("http://127.0.0.1:1", Api::Ollama, "m", Duration::from_millis(200)).unwrap();
        assert!(e.embed(&["a".into()]).is_err(), "nothing listening");
    }

    #[test]
    fn store_round_trip_search_and_model_change() {
        let f = FakeEmbedder::new("fake-a", 32);
        let mut s = VecStore::default();
        for (i, t) in ["send the report to sam", "dentist on friday", "my brother lives in pune"].iter().enumerate() {
            s.set("fake-a", VKey { kind: b'e', id: i as u64 }, fnv(t), &f.vec_of(t));
        }
        let r = s.search("fake-a", &f.vec_of("report for sam"), 2);
        assert_eq!(r[0].0.id, 0);
        let s2 = VecStore::from_bytes(&s.to_bytes()).unwrap();
        assert_eq!(s2.len(), 3);
        assert_eq!(s2.search("fake-a", &f.vec_of("report for sam"), 1)[0].0.id, 0);
        assert!(s.search("fake-b", &f.vec_of("report"), 3).is_empty(), "other model never compared");
        s.set("fake-b", VKey { kind: b'e', id: 9 }, 1, &[0.5; 16]);
        assert_eq!(s.len(), 1, "new model empties old vectors");
        assert!(VecStore::from_bytes(b"junk").is_none());
        let mut b = s2.to_bytes();
        b.truncate(b.len() - 3);
        assert!(VecStore::from_bytes(&b).is_none());
    }

    #[test]
    fn fake_embedder_synonyms_and_offline() {
        let f = FakeEmbedder::new("m", 64).with_groups(&[&["brother", "sibling"]]);
        let a = f.vec_of("my brother");
        let b = f.vec_of("sibling");
        assert!(cosine(&a, &b) > 0.99);
        assert!(cosine(&f.vec_of("dentist"), &b) < 0.3);
        f.online.store(false, Ordering::SeqCst);
        assert!(f.embed(&["x".into()]).is_err());
    }
}
