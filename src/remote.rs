//! Phone remote control: a small HTTPS server inside Brian, off by default, on the local network only.
//!
//! Safety design:
//! - Never listens on 0.0.0.0: it binds the laptop's LAN address, and refuses to start when Windows calls that network
//!   Public. Brian never adds or changes firewall rules.
//! - Pairing: a one-time code (2 minutes) in the URL fragment of a QR code; the phone gets a random 256-bit token that
//!   is kept only as a hash on the laptop. The token travels in an Authorization header, never in a URL or a log.
//! - Every request has its Host checked, and every POST its Origin. Five wrong tries lock pairing and tokens for 10 min.
//! - The API has no route that changes Settings, rules, connectors, pairing or permissions. A command from the phone is
//!   an ordinary command: the same rules, permission cards, commit guard and memory paths apply. A permission card on
//!   the phone offers only "Allow once" or "Deny", and irreversible kinds need the word CONFIRM typed on the phone.
//! - One job at a time, 30 commands an hour. A locked Windows session refuses with "Laptop is locked".
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const CODE_SECS: u64 = 120;
pub const LOCKOUT_SECS: u64 = 600;
pub const MAX_FAILS: u32 = 5;
pub const MAX_PER_HOUR: usize = 30;

// ---------------------------------------------------------------- pure logic

#[derive(Clone, Debug, PartialEq)]
pub enum PairStatus {
    Off,
    Waiting,
    Pairing(String),
    Paired(String),
    Failed(String),
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Device {
    pub id: u64,
    pub name: String,
    pub hash: String,
    pub paired_at: i64,
    pub last_used: i64,
}

pub fn hash_token(t: &str) -> String {
    Sha256::digest(t.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

pub fn random_hex(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    let _ = getrandom::fill(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// "Android phone, Chrome" from a user agent.
pub fn device_name(ua: &str) -> String {
    let os = if ua.contains("Android") { "Android phone" } else if ua.contains("iPhone") { "iPhone" } else if ua.contains("iPad") { "iPad" } else { "Phone" };
    let br = if ua.contains("Firefox") { "Firefox" } else if ua.contains("Edg") { "Edge" } else if ua.contains("CriOS") || ua.contains("Chrome") { "Chrome" } else if ua.contains("Safari") { "Safari" } else { "browser" };
    format!("{os}, {br}")
}

#[derive(Default)]
pub struct Core {
    pub code: Option<(String, Instant)>,
    pub devices: Vec<Device>,
    pub fails: u32,
    pub locked_until: Option<Instant>,
    pub status: Option<PairStatus>,
    pub sent: Vec<Instant>,
    next_id: u64,
}

pub enum PairErr {
    Locked,
    Expired,
    Wrong,
}

impl Core {
    /// A new code cancels the old one at once.
    pub fn new_code(&mut self, now: Instant) -> String {
        let c = format!("{:06}", u32::from_str_radix(&random_hex(4), 16).unwrap_or(0) % 1_000_000);
        self.code = Some((c.clone(), now));
        self.status = Some(PairStatus::Waiting);
        c
    }

    pub fn code_left(&self, now: Instant) -> Option<u64> {
        let (_, at) = self.code.as_ref()?;
        let el = now.saturating_duration_since(*at).as_secs();
        (el < CODE_SECS).then(|| CODE_SECS - el)
    }

    fn locked(&self, now: Instant) -> bool {
        self.locked_until.is_some_and(|t| now < t)
    }

    fn fail(&mut self, now: Instant) {
        self.fails += 1;
        if self.fails >= MAX_FAILS {
            self.locked_until = Some(now + Duration::from_secs(LOCKOUT_SECS));
            self.fails = 0;
        }
    }

    /// The code works once; the phone gets a token (returned here, stored only as a hash).
    pub fn pair(&mut self, code: &str, ua: &str, now: Instant, unix: i64) -> Result<String, PairErr> {
        if self.locked(now) {
            return Err(PairErr::Locked);
        }
        let Some((c, at)) = self.code.clone() else {
            self.fail(now);
            return Err(PairErr::Expired);
        };
        if now.saturating_duration_since(at).as_secs() >= CODE_SECS {
            self.code = None;
            self.status = Some(PairStatus::Failed("Code expired, make a new one".into()));
            return Err(PairErr::Expired);
        }
        if !const_eq(code.trim(), &c) {
            self.fail(now);
            self.status = Some(PairStatus::Failed("Wrong code".into()));
            return Err(PairErr::Wrong);
        }
        self.code = None; // one use
        self.fails = 0;
        let token = random_hex(32);
        self.next_id += 1;
        let name = device_name(ua);
        self.devices.push(Device { id: self.next_id, name: name.clone(), hash: hash_token(&token), paired_at: unix, last_used: unix });
        self.status = Some(PairStatus::Paired(name));
        Ok(token)
    }

    /// The device a token belongs to. A valid token always works, even during a pairing lockout; a wrong token just
    /// gets a refusal and never counts toward the lockout (only wrong pairing codes do).
    pub fn check(&mut self, token: &str, _now: Instant, unix: i64) -> Option<u64> {
        let h = hash_token(token);
        let d = self.devices.iter_mut().find(|d| const_eq(&d.hash, &h))?;
        d.last_used = unix;
        Some(d.id)
    }

    /// Remove signs the phone out at once: its token stops working.
    pub fn remove(&mut self, id: u64) {
        self.devices.retain(|d| d.id != id);
    }

    pub fn rename(&mut self, id: u64, name: &str) {
        if let Some(d) = self.devices.iter_mut().find(|d| d.id == id) {
            d.name = name.chars().take(40).collect();
        }
    }

    /// 30 commands an hour.
    pub fn rate_ok(&mut self, now: Instant) -> bool {
        self.sent.retain(|t| now.saturating_duration_since(*t) < Duration::from_secs(3600));
        if self.sent.len() >= MAX_PER_HOUR {
            return false;
        }
        self.sent.push(now);
        true
    }
}

fn const_eq(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |x, (p, q)| x | (p ^ q)) == 0
}

/// Host must be exactly our address; a POST must come from our own page (Origin).
pub fn origin_host_ok(host: Option<&str>, origin: Option<&str>, is_post: bool, ours: &str) -> bool {
    if host != Some(ours) {
        return false;
    }
    if is_post {
        return origin == Some(&format!("https://{ours}"));
    }
    true
}

/// Windows network category of the interface: only Private or Domain networks may serve the phone page.
pub fn profile_allows(out: &str) -> bool {
    let o = out.trim().to_lowercase();
    o == "private" || o == "domainauthenticated"
}

/// Does allowing this card need the word CONFIRM typed on the phone? Decided from the kind of risk, not from words in
/// the description. Only kinds known to be undoable skip it; an unknown or empty kind counts as irreversible.
pub fn needs_typed_confirm(kind: &str) -> bool {
    !matches!(kind, "signout")
}

/// Text that would try to change Brian's own rules or settings is refused when it comes from the phone.
pub fn remote_command_allowed(text: &str) -> Result<(), &'static str> {
    let l = text.trim().to_lowercase();
    if l.is_empty() {
        return Err("Type a command first.");
    }
    if l.len() > 600 {
        return Err("That command is too long.");
    }
    let banned = ["never use ", "never open ", "always allow", "from now on", "allow everything", "turn off remote", "pair ", "forget my rules", "change my settings", "add a rule", "delete my rules", "remove the rule"];
    if banned.iter().any(|b| l.starts_with(b) || l.contains(b)) {
        return Err("Rules, settings and permissions can only be changed on the laptop.");
    }
    Ok(())
}

/// The address the QR code carries. The certificate fingerprint is shown on the laptop page to compare, not in the QR.
pub fn qr_payload(ip: &str, port: u16, code: &str) -> String {
    format!("https://{ip}:{port}/pair#{code}")
}

pub fn fingerprint(der: &[u8]) -> String {
    Sha256::digest(der).iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":")
}

// ---------------------------------------------------------------- shared state

#[derive(Clone, Debug)]
pub enum RemoteEvent {
    Command { text: String, device: String },
    Stop,
    Answer { id: u64, allow: bool },
    /// the phone's answer to an open question (only for a job the phone started)
    Reply { text: String },
    TurnOff,
}

#[derive(Clone, Debug, Default)]
pub struct Live {
    pub busy: bool,
    pub steps: Vec<String>,
    pub say: String,
    /// (id, what is asked, needs CONFIRM typed): only for a job the phone started
    pub confirm: Option<(u64, String, bool)>,
    /// an open question and its choices: only for a job the phone started
    pub question: Option<(String, Vec<String>)>,
    pub locked: bool,
    pub remote_job: Option<String>,
    /// a command was accepted and the laptop has not started it yet: no second one is taken
    pub reserved: bool,
    /// the computer's setup is not finished: no command is taken
    pub setup_needed: bool,
}

#[derive(Default)]
pub struct Shared {
    pub core: Core,
    pub live: Live,
    pub events: Vec<RemoteEvent>,
    pub addr: Option<(String, u16)>,
    pub fingerprint: String,
    pub error: Option<String>,
    pub starting: bool,
}

/// A job that came from the phone: set by the window just before the command is handed over, taken by the agent
/// when the job begins, cleared when it ends. While it is set, nothing is remembered or auto-allowed.
static PENDING: Mutex<Option<String>> = Mutex::new(None);
static JOB_ACTIVE: AtomicBool = AtomicBool::new(false);
static JOB_DEVICE: Mutex<Option<String>> = Mutex::new(None);

pub fn set_pending(device: &str) {
    *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Some(device.to_string());
}
pub fn begin_job() {
    let d = PENDING.lock().unwrap_or_else(|e| e.into_inner()).take();
    JOB_ACTIVE.store(d.is_some(), Ordering::SeqCst);
    *JOB_DEVICE.lock().unwrap_or_else(|e| e.into_inner()) = d;
}
pub fn end_job() {
    JOB_ACTIVE.store(false, Ordering::SeqCst);
}
pub fn job_active() -> bool {
    JOB_ACTIVE.load(Ordering::SeqCst)
}
/// The phone behind the job that just ran (for Activity); read once.
pub fn take_job_device() -> Option<String> {
    JOB_DEVICE.lock().unwrap_or_else(|e| e.into_inner()).take()
}

pub static STATE: Mutex<Option<Shared>> = Mutex::new(None);
static RUNNING: AtomicBool = AtomicBool::new(false);
/// Which start of the server a background watcher belongs to.
static GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn with<R>(f: impl FnOnce(&mut Shared) -> R) -> R {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(|| Shared { core: load_devices(), ..Default::default() }))
}

pub fn running() -> bool {
    RUNNING.load(Ordering::SeqCst)
}

fn devices_path() -> std::path::PathBuf {
    let mut p = crate::settings::Settings::path();
    p.set_file_name("remote_devices.json");
    p
}

fn load_devices() -> Core {
    let v: Vec<Device> = std::fs::read_to_string(devices_path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let next_id = v.iter().map(|d| d.id).max().unwrap_or(0);
    Core { devices: v, next_id, ..Default::default() }
}

pub fn save_devices() {
    if cfg!(test) {
        return; // tests never touch the user's files
    }
    let v = with(|s| s.core.devices.clone());
    let _ = std::fs::write(devices_path(), serde_json::to_string(&v).unwrap_or_default());
}

fn now_unix() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

// ---------------------------------------------------------------- request handling (pure over the shared state)

pub struct Req {
    pub method: String,
    pub path: String,
    pub host: Option<String>,
    pub origin: Option<String>,
    pub auth: Option<String>,
    pub ua: String,
    pub body: Vec<u8>,
}

pub struct Resp {
    pub status: u16,
    pub ctype: &'static str,
    pub body: Vec<u8>,
}

fn j(status: u16, v: Value) -> Resp {
    Resp { status, ctype: "application/json", body: v.to_string().into_bytes() }
}

pub fn handle(r: &Req, ours: &str, now: Instant, unix: i64) -> Resp {
    if !running() {
        return j(503, json!({"error": "remote control is off"}));
    }
    let post = r.method == "POST";
    if !origin_host_ok(r.host.as_deref(), r.origin.as_deref(), post, ours) {
        return j(403, json!({"error": "bad origin"}));
    }
    match (r.method.as_str(), r.path.as_str()) {
        ("GET", "/") | ("GET", "/pair") => Resp { status: 200, ctype: "text/html; charset=utf-8", body: PAGE.as_bytes().to_vec() },
        ("POST", "/api/pair") => {
            let v: Value = serde_json::from_slice(&r.body).unwrap_or(Value::Null);
            let code = v["code"].as_str().unwrap_or("");
            let resp = with(|s| {
                if s.core.status == Some(PairStatus::Waiting) {
                    s.core.status = Some(PairStatus::Pairing(device_name(&r.ua)));
                }
                match s.core.pair(code, &r.ua, now, unix) {
                    Ok(t) => {
                        let name = device_name(&r.ua);
                        j(200, json!({"token": t, "name": name}))
                    }
                    Err(PairErr::Locked) => j(429, json!({"error": "Too many tries. Wait ten minutes."})),
                    Err(PairErr::Expired) => j(403, json!({"error": "Code expired, make a new one"})),
                    Err(PairErr::Wrong) => j(403, json!({"error": "Wrong code"})),
                }
            });
            save_devices();
            resp
        }
        _ if r.path.starts_with("/api/") => {
            let token = r.auth.as_deref().and_then(|a| a.strip_prefix("Bearer ")).unwrap_or("");
            let dev = with(|s| s.core.check(token, now, unix).map(|id| (id, s.core.devices.iter().find(|d| d.id == id).map(|d| d.name.clone()).unwrap_or_default())));
            let Some((_id, name)) = dev else { return j(401, json!({"error": "not signed in"})) };
            api(r, &name, now)
        }
        _ => j(404, json!({"error": "not found"})),
    }
}


/// Take a command from the phone (typed or heard): the same checks either way. The slot is reserved here.
fn submit(text: &str, device: &str, now: Instant, heard: Option<String>) -> Resp {
    if let Err(m) = remote_command_allowed(text) {
        return j(400, json!({"error": m}));
    }
    with(|s| {
        if s.live.setup_needed {
            return j(409, json!({"error": crate::setup::FINISH_FIRST}));
        }
        if s.live.locked {
            return j(409, json!({"error": "Laptop is locked"}));
        }
        if s.live.busy || s.live.reserved {
            return j(409, json!({"error": "Brian is busy with another job"}));
        }
        if !s.core.rate_ok(now) {
            return j(429, json!({"error": "Too many commands this hour"}));
        }
        s.live.reserved = true; // the slot is taken here, before the window has seen the command
        s.events.push(RemoteEvent::Command { text: text.to_string(), device: device.to_string() });
        j(200, json!({"ok": true, "heard": heard}))
    })
}

pub const MAX_VOICE_BODY: usize = 2_000_000;
const MAX_VOICE_BYTES: usize = 16_000 * 2 * 30;

/// A canonical 16 kHz, mono, 16-bit PCM WAV of at most 30 seconds.
pub fn check_wav(b: &[u8]) -> Result<(), String> {
    let bad = || "That recording could not be read. Try again.".to_string();
    if b.len() < 44 || &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" || &b[12..16] != b"fmt " {
        return Err(bad());
    }
    let u16at = |i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
    let u32at = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    if u16at(20) != 1 || u16at(22) != 1 || u32at(24) != 16_000 || u16at(34) != 16 || &b[36..40] != b"data" {
        return Err(bad());
    }
    let data = b.len() - 44;
    if data > MAX_VOICE_BYTES || u32at(40) as usize > MAX_VOICE_BYTES {
        return Err("That recording is longer than 30 seconds. Say it shorter.".into());
    }
    if data < 3200 {
        return Err("That was too short. Hold the button while you talk.".into());
    }
    Ok(())
}

fn transcribe_wav(wav: &[u8]) -> Result<String, String> {
    if cfg!(test) {
        return Err("no speech service in tests".into());
    }
    let s = crate::settings::Settings::load();
    crate::blocking::block_on(crate::stt::transcribe_timed(wav, &s))
        .map(|(t, _)| t)
        .map_err(|e| format!("Brian could not turn that into text ({}).", crate::memory::secrets::redact(&e.to_string())))
}

fn api(r: &Req, device: &str, now: Instant) -> Resp {
    let v: Value = serde_json::from_slice(&r.body).unwrap_or(Value::Null);
    match (r.method.as_str(), r.path.as_str()) {
        ("GET", "/api/status") => with(|s| {
            let l = &s.live;
            j(200, json!({"busy": l.busy, "steps": l.steps, "say": l.say, "locked": l.locked, "device": device,
                "confirm": l.confirm.as_ref().map(|(id, d, t)| json!({"id": id, "desc": d, "irreversible": t})),
                "question": l.question.as_ref().map(|(q, c)| json!({"text": q, "choices": c}))}))
        }),
        ("POST", "/api/command") => submit(v["text"].as_str().unwrap_or(""), device, now, None),
        ("POST", "/api/voice") => {
            // hold-to-talk: a 16 kHz mono WAV made in the page, turned into text by Brian's own Whisper
            if let Err(m) = check_wav(&r.body) {
                return j(400, json!({"error": m}));
            }
            if with(|s| s.live.busy || s.live.reserved) {
                return j(409, json!({"error": "Brian is busy with another job"}));
            }
            match transcribe_wav(&r.body) {
                Ok(t) if t.trim().is_empty() => j(400, json!({"error": "I did not hear anything. Try again, closer to the mic."})),
                Ok(t) => submit(&t, device, now, Some(t.trim().to_string())),
                Err(e) => j(400, json!({"error": e})),
            }
        }
        ("POST", "/api/stop") => with(|s| {
            s.events.push(RemoteEvent::Stop);
            j(200, json!({"ok": true}))
        }),
        ("POST", "/api/off") => with(|s| {
            s.events.push(RemoteEvent::TurnOff);
            j(200, json!({"ok": true}))
        }),
        ("POST", "/api/reply") => with(|s| {
            let t = v["text"].as_str().unwrap_or("").trim().to_string();
            if t.is_empty() || t.chars().count() > 300 {
                return j(400, json!({"error": "say or type a short answer"}));
            }
            if s.live.question.is_none() {
                return j(409, json!({"error": "nothing is waiting"}));
            }
            s.events.push(RemoteEvent::Reply { text: t });
            j(200, json!({"ok": true}))
        }),
        ("POST", "/api/answer") => with(|s| {
            let id = v["id"].as_u64().unwrap_or(0);
            let allow = v["allow"].as_bool().unwrap_or(false);
            let Some((cid, _desc, typed)) = s.live.confirm.clone() else { return j(409, json!({"error": "nothing is waiting"})) };
            if cid != id {
                return j(409, json!({"error": "that question is gone"}));
            }
            if allow && typed && v["typed"].as_str().map(|t| t.trim().to_uppercase()) != Some("CONFIRM".into()) {
                return j(400, json!({"error": "Type CONFIRM to allow this"}));
            }
            s.events.push(RemoteEvent::Answer { id, allow });
            j(200, json!({"ok": true}))
        }),
        _ => j(404, json!({"error": "not found"})),
    }
}

// ---------------------------------------------------------------- the server

pub fn lan_ip() -> Option<String> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?; // no packet is sent; the OS picks the outgoing interface
    let ip = s.local_addr().ok()?.ip();
    (ip.is_ipv4() && !ip.is_loopback()).then(|| ip.to_string())
}

fn network_is_private(ip: &str) -> bool {
    use std::os::windows::process::CommandExt;
    let cmd = format!("(Get-NetConnectionProfile -InterfaceIndex (Get-NetIPAddress -IPAddress '{ip}').InterfaceIndex).NetworkCategory");
    std::process::Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command", &cmd]).creation_flags(0x0800_0000).output().map(|o| profile_allows(&String::from_utf8_lossy(&o.stdout))).unwrap_or(false)
}

const CERT_DAYS: i64 = 365;
const RENEW_AFTER_DAYS: i64 = 330;

/// Days since 1970-01-01 to (year, month, day).
pub fn civil(days: i64) -> (i32, u8, u8) {
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    ((if m <= 2 { y + 1 } else { y }) as i32, m as u8, d as u8)
}

/// Keep the certificate while it is for this address and younger than 330 days; otherwise make a new one (1 year).
pub fn cert_fresh(saved_ip: &str, ip: &str, issued: i64, now: i64) -> bool {
    saved_ip == ip && now >= issued && now - issued < RENEW_AFTER_DAYS * 86400
}

/// (certificate DER, key DER). The private key is kept only in the DPAPI vault (this Windows user), never as a plain
/// file; a plain file from an older version is deleted.
fn cert_for(ip: &str) -> anyhow::Result<(Vec<u8>, Vec<u8>)> {
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD;
    let mut old = crate::settings::Settings::path();
    old.set_file_name("remote_cert.json");
    let _ = std::fs::remove_file(old);
    let now = now_unix();
    if let Some(t) = crate::mcp::vault::get("remote_tls") {
        if let Ok(v) = serde_json::from_str::<Value>(&t) {
            if cert_fresh(v["ip"].as_str().unwrap_or(""), ip, v["issued"].as_i64().unwrap_or(0), now) {
                if let (Some(c), Some(k)) = (v["cert"].as_str().and_then(|s| b64.decode(s).ok()), v["key"].as_str().and_then(|s| b64.decode(s).ok())) {
                    return Ok((c, k));
                }
            }
        }
    }
    let mut params = rcgen::CertificateParams::new(vec![ip.to_string(), "localhost".to_string()])?;
    let (y, m, d) = civil(now.div_euclid(86400));
    let (y2, m2, d2) = civil((now + CERT_DAYS * 86400).div_euclid(86400));
    params.not_before = rcgen::date_time_ymd(y, m, d);
    params.not_after = rcgen::date_time_ymd(y2, m2, d2);
    let kp = rcgen::KeyPair::generate()?;
    let cert = params.self_signed(&kp)?;
    let (c, k) = (cert.der().to_vec(), kp.serialize_der());
    let _ = crate::mcp::vault::set("remote_tls", &json!({"ip": ip, "issued": now, "cert": b64.encode(&c), "key": b64.encode(&k)}).to_string());
    Ok((c, k))
}

/// Start without blocking the window: the network check runs PowerShell, so it happens on a helper thread.
pub fn start_in_background(port: u16) {
    if running() || with(|s| std::mem::replace(&mut s.starting, true)) {
        return;
    }
    with(|s| s.error = None);
    std::thread::Builder::new()
        .name("brian-remote-start".into())
        .spawn(move || {
            let r = start(port);
            with(|s| {
                s.starting = false;
                match r {
                    Ok(()) => {
                        s.core.new_code(Instant::now());
                    }
                    Err(e) => s.error = Some(e),
                }
            });
        })
        .ok();
}

/// Start the server. Err = the plain reason (public network, no address, ...).
pub fn start(port: u16) -> Result<(), String> {
    if running() {
        return Ok(());
    }
    let ip = lan_ip().ok_or("No local network address found. Connect to your Wi-Fi first.")?;
    if !network_is_private(&ip) {
        return Err("This network is not set to Private in Windows, so phone control stays off. Set it to Private in Windows network settings, or use your home Wi-Fi.".into());
    }
    let (cert, key) = cert_for(&ip).map_err(|e| format!("Could not make a certificate: {e}"))?;
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let cfg = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .with_no_client_auth()
        .with_single_cert(vec![rustls::pki_types::CertificateDer::from(cert.clone())], rustls::pki_types::PrivateKeyDer::Pkcs8(rustls::pki_types::PrivatePkcs8KeyDer::from(key)))
        .map_err(|e| e.to_string())?;
    let cfg = Arc::new(cfg);
    let listener = std::net::TcpListener::bind((ip.as_str(), port)).map_err(|e| format!("Could not listen on {ip}:{port}: {e}"))?;
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    with(|s| {
        s.addr = Some((ip.clone(), port));
        s.fingerprint = fingerprint(&cert);
        s.error = None;
    });
    RUNNING.store(true, Ordering::SeqCst);
    let my_gen = GEN.fetch_add(1, Ordering::SeqCst) + 1;
    // every 30 seconds: still the same address, still a Private network? If not, stop with a plain message
    let watch_ip = ip.clone();
    std::thread::Builder::new()
        .name("brian-remote-watch".into())
        .spawn(move || loop {
            for _ in 0..30 {
                std::thread::sleep(Duration::from_secs(1));
                if GEN.load(Ordering::SeqCst) != my_gen || !running() {
                    return;
                }
            }
            let same = lan_ip().as_deref() == Some(watch_ip.as_str());
            if !same || !network_is_private(&watch_ip) {
                if GEN.load(Ordering::SeqCst) == my_gen {
                    stop();
                    with(|s| s.error = Some("Phone control was turned off because the network changed or is no longer Private.".into()));
                }
                return;
            }
        })
        .ok();
    let ours = format!("{ip}:{port}");
    std::thread::Builder::new()
        .name("brian-remote".into())
        .spawn(move || {
            let live = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            while RUNNING.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((sock, _)) => {
                        if live.load(Ordering::SeqCst) >= 12 {
                            continue;
                        }
                        live.fetch_add(1, Ordering::SeqCst);
                        let (cfg, ours, live) = (cfg.clone(), ours.clone(), live.clone());
                        std::thread::spawn(move || {
                            let _ = serve(sock, cfg, &ours);
                            live.fetch_sub(1, Ordering::SeqCst);
                        });
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(100)),
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn stop() {
    RUNNING.store(false, Ordering::SeqCst);
    GEN.fetch_add(1, Ordering::SeqCst);
    with(|s| {
        s.core.code = None;
        s.addr = None;
        s.core.status = Some(PairStatus::Off);
        s.live.confirm = None;
        s.live.reserved = false;
        s.events.clear(); // nothing already queued runs after "Turn off"
    });
}

fn serve(sock: std::net::TcpStream, cfg: Arc<rustls::ServerConfig>, ours: &str) -> std::io::Result<()> {
    use std::io::Read;
    sock.set_nonblocking(false)?;
    sock.set_read_timeout(Some(Duration::from_secs(10)))?;
    sock.set_write_timeout(Some(Duration::from_secs(10)))?;
    let conn = rustls::ServerConnection::new(cfg).map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
    let mut tls = rustls::StreamOwned::new(conn, sock);
    let mut buf = Vec::new();
    let mut tmp = [0u8; 2048];
    let head_end = loop {
        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break p;
        }
        if buf.len() > 16_384 {
            return Ok(());
        }
        let n = tls.read(&mut tmp)?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&tmp[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let mut lines = head.split("\r\n");
    let first = lines.next().unwrap_or("");
    let mut parts = first.split(' ');
    let (method, path) = (parts.next().unwrap_or("").to_string(), parts.next().unwrap_or("").split('?').next().unwrap_or("").to_string());
    let hdr = |name: &str| head.split("\r\n").skip(1).find_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.trim().to_string()));
    let len: usize = hdr("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
    let voice = path == "/api/voice";
    if len > if voice { MAX_VOICE_BODY } else { 8192 } {
        return Ok(());
    }
    if voice {
        // the token is checked before the body is read
        let pre = Req { method: method.clone(), path: path.clone(), host: hdr("host"), origin: hdr("origin"), auth: hdr("authorization"), ua: String::new(), body: Vec::new() };
        let denied = handle(&pre, ours, Instant::now(), now_unix());
        if denied.status == 401 || denied.status == 403 || denied.status == 503 {
            write_resp(&mut tls, &denied)?;
            return Ok(());
        }
    }
    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < len {
        let n = tls.read(&mut tmp)?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    body.truncate(len);
    let req = Req { method, path, host: hdr("host"), origin: hdr("origin"), auth: hdr("authorization"), ua: hdr("user-agent").unwrap_or_default(), body };
    let r = handle(&req, ours, Instant::now(), now_unix());
    write_resp(&mut tls, &r)
}

fn write_resp(tls: &mut rustls::StreamOwned<rustls::ServerConnection, std::net::TcpStream>, r: &Resp) -> std::io::Result<()> {
    use std::io::Write;
    let text = match r.status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        409 => "Conflict",
        429 => "Too Many Requests",
        _ => "Error",
    };
    let head = format!(
        "HTTP/1.1 {} {text}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'self' 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'\r\nConnection: close\r\n\r\n",
        r.status,
        r.ctype,
        r.body.len()
    );
    tls.write_all(head.as_bytes())?;
    tls.write_all(&r.body)?;
    tls.flush()?;
    tls.conn.send_close_notify();
    let _ = tls.flush();
    Ok(())
}

const PAGE: &str = include_str!("remote_page.html");

#[cfg(test)]
mod tests {
    use super::*;

    fn t0() -> Instant {
        Instant::now()
    }

    #[test]
    fn a_code_works_once_and_expires() {
        let mut c = Core::default();
        let now = t0();
        let code = c.new_code(now);
        assert!(c.code_left(now).unwrap() <= CODE_SECS);
        let tok = c.pair(&code, "Mozilla Android Chrome/120", now, 1).ok().unwrap();
        assert_eq!(tok.len(), 64);
        assert!(matches!(c.pair(&code, "x", now, 1), Err(PairErr::Expired)), "second use fails");
        let code2 = c.new_code(now);
        assert!(matches!(c.pair(&code2, "x", now + Duration::from_secs(121), 1), Err(PairErr::Expired)));
        assert!(c.code_left(now + Duration::from_secs(121)).is_none());
    }

    #[test]
    fn a_new_code_cancels_the_old_one() {
        let mut c = Core::default();
        let now = t0();
        let a = c.new_code(now);
        let b = c.new_code(now);
        if a != b {
            assert!(c.pair(&a, "x", now, 1).is_err());
        }
        assert!(c.pair(&b, "x", now, 1).is_ok() || a == b);
    }

    #[test]
    fn tokens_are_stored_hashed_and_remove_cancels_them() {
        let mut c = Core::default();
        let now = t0();
        let code = c.new_code(now);
        let tok = c.pair(&code, "iPhone Safari", now, 5).ok().unwrap();
        assert!(c.devices[0].hash != tok && c.devices[0].hash.len() == 64);
        let id = c.check(&tok, now, 9).unwrap();
        assert_eq!(c.devices[0].last_used, 9);
        c.remove(id);
        assert!(c.check(&tok, now, 10).is_none());
    }

    #[test]
    fn five_wrong_codes_lock_pairing_but_never_a_paired_phone() {
        let mut c = Core::default();
        let now = t0();
        let code = c.new_code(now);
        let tok = c.pair(&code, "Android Chrome", now, 1).ok().unwrap();
        c.new_code(now);
        for _ in 0..5 {
            assert!(c.check("wrong", now, 1).is_none(), "a bad token is just refused");
        }
        assert!(c.check(&tok, now, 2).is_some(), "bad tokens never lock the paired phone out");
        let code = c.new_code(now);
        for _ in 0..5 {
            let _ = c.pair("000000", "x", now, 1);
        }
        assert!(matches!(c.pair(&code, "x", now, 1), Err(PairErr::Locked)));
        assert!(c.check(&tok, now, 3).is_some(), "a valid token works during a lockout");
        let later = now + Duration::from_secs(601);
        let fresh = c.new_code(later);
        assert!(matches!(c.pair(&fresh, "x", later, 1), Ok(_)), "after ten minutes a fresh code works");
    }

    #[test]
    fn status_moves_from_waiting_to_paired_and_failures_are_plain() {
        let mut c = Core::default();
        let now = t0();
        let code = c.new_code(now);
        assert_eq!(c.status, Some(PairStatus::Waiting));
        assert!(c.pair("000000x", "x", now, 1).is_err());
        assert_eq!(c.status, Some(PairStatus::Failed("Wrong code".into())));
        let _ = c.pair(&code, "Android Chrome", now, 1);
        assert_eq!(c.status, Some(PairStatus::Paired("Android phone, Chrome".into())));
        assert_eq!(device_name("Mozilla (Linux; Android 14) Chrome/120"), "Android phone, Chrome");
    }

    #[test]
    fn host_and_origin_are_checked() {
        let ours = "192.168.1.5:8443";
        assert!(origin_host_ok(Some(ours), None, false, ours));
        assert!(!origin_host_ok(Some("evil.test"), None, false, ours));
        assert!(origin_host_ok(Some(ours), Some("https://192.168.1.5:8443"), true, ours));
        assert!(!origin_host_ok(Some(ours), Some("https://evil.test"), true, ours));
        assert!(!origin_host_ok(Some(ours), None, true, ours), "a POST needs an Origin");
    }

    #[test]
    fn public_networks_are_refused() {
        assert!(profile_allows("Private\r\n") && profile_allows("DomainAuthenticated"));
        assert!(!profile_allows("Public") && !profile_allows("") && !profile_allows("error"));
    }

    #[test]
    fn the_rate_limit_is_thirty_an_hour() {
        let mut c = Core::default();
        let now = t0();
        for _ in 0..30 {
            assert!(c.rate_ok(now));
        }
        assert!(!c.rate_ok(now));
        assert!(c.rate_ok(now + Duration::from_secs(3601)));
    }

    #[test]
    fn remote_text_cannot_change_rules_or_settings() {
        assert!(remote_command_allowed("open notepad").is_ok());
        for bad in ["never use firecrawl", "always allow deleting", "from now on skip permission", "turn off remote", ""] {
            assert!(remote_command_allowed(bad).is_err(), "{bad}");
        }
    }

    fn wav(secs: f32) -> Vec<u8> {
        let n = (16_000.0 * secs) as usize * 2;
        let mut v = b"RIFF".to_vec();
        v.extend_from_slice(&((36 + n) as u32).to_le_bytes());
        v.extend_from_slice(b"WAVEfmt ");
        v.extend_from_slice(&16u32.to_le_bytes());
        v.extend_from_slice(&1u16.to_le_bytes());
        v.extend_from_slice(&1u16.to_le_bytes());
        v.extend_from_slice(&16_000u32.to_le_bytes());
        v.extend_from_slice(&32_000u32.to_le_bytes());
        v.extend_from_slice(&2u16.to_le_bytes());
        v.extend_from_slice(&16u16.to_le_bytes());
        v.extend_from_slice(b"data");
        v.extend_from_slice(&(n as u32).to_le_bytes());
        v.resize(44 + n, 0);
        v
    }

    #[test]
    fn voice_wav_checks() {
        assert!(check_wav(&wav(2.0)).is_ok());
        assert!(check_wav(&wav(30.0)).is_ok());
        assert!(check_wav(&wav(31.0)).unwrap_err().contains("30 seconds"));
        assert!(check_wav(&wav(0.05)).is_err());
        assert!(check_wav(b"not a wav").is_err());
        assert!(MAX_VOICE_BODY >= 16_000 * 2 * 30 + 44 && MAX_VOICE_BODY <= 2_000_000);
    }

    #[test]
    fn phone_jobs_always_ask_whatever_the_mode() {
        use crate::perms::{decide_for, Decision, PermMode};
        let risk = crate::safety::Risk { category: "signout", reason: String::new(), command: None };
        for mode in [PermMode::Bypass, PermMode::Remember, PermMode::Ask] {
            assert!(matches!(decide_for(mode, &[], &risk, Some("a.com"), true), Decision::Ask { remember: None }), "{mode:?}");
        }
        assert!(matches!(decide_for(PermMode::Bypass, &[], &risk, None, false), Decision::AllowBypass));
    }

    #[test]
    fn cert_is_kept_for_the_address_and_renewed_after_330_days() {
        let day = 86400;
        assert!(cert_fresh("1.2.3.4", "1.2.3.4", 0, 100 * day));
        assert!(!cert_fresh("1.2.3.4", "1.2.3.5", 0, day));
        assert!(!cert_fresh("1.2.3.4", "1.2.3.4", 0, 331 * day));
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(20_000), (2024, 10, 4));
    }

    #[test]
    fn typed_confirm_is_decided_from_the_kind_and_unknown_counts_as_irreversible() {
        for k in ["pay", "send", "delete", "permanent_delete", "uninstall", "shell", "signin", "", "something_new"] {
            assert!(needs_typed_confirm(k), "{k}");
        }
        assert!(!needs_typed_confirm("signout"));
    }

    #[test]
    fn the_api_has_no_route_for_settings_rules_or_permissions() {
        let src = include_str!("remote.rs").split("#[cfg(test)]").next().unwrap();
        for route in ["/api/settings", "/api/rules", "/api/connectors", "/api/permissions", "/api/pairing"] {
            assert!(!src.contains(&format!("\"{route}\"")), "{route}");
        }
    }

    #[test]
    fn the_qr_carries_the_fragment_code_and_the_fingerprint_is_formatted() {
        assert_eq!(qr_payload("192.168.1.5", 8443, "123456"), "https://192.168.1.5:8443/pair#123456");
        let f = fingerprint(b"abc");
        assert_eq!(f.split(':').count(), 32);
    }

    #[test]
    fn requests_flow_through_handle_with_tokens_in_headers_only() {
        *STATE.lock().unwrap() = Some(Shared::default());
        RUNNING.store(true, Ordering::SeqCst);
        let ours = "10.0.0.2:8443";
        let now = t0();
        let code = with(|s| s.core.new_code(now));
        let mk = |method: &str, path: &str, auth: Option<&str>, body: &str| Req { method: method.into(), path: path.into(), host: Some(ours.into()), origin: Some(format!("https://{ours}")), auth: auth.map(String::from), ua: "Android Chrome".into(), body: body.as_bytes().to_vec() };
        assert_eq!(handle(&mk("GET", "/api/status", None, ""), ours, now, 1).status, 401);
        let r = handle(&mk("POST", "/api/pair", None, &json!({"code": code}).to_string()), ours, now, 1);
        assert_eq!(r.status, 200);
        let tok = serde_json::from_slice::<Value>(&r.body).unwrap()["token"].as_str().unwrap().to_string();
        let auth = format!("Bearer {tok}");
        assert_eq!(handle(&mk("GET", "/api/status", Some(&auth), ""), ours, now, 2).status, 200);
        assert_eq!(handle(&mk("POST", "/api/command", Some(&auth), r#"{"text":"open notepad"}"#), ours, now, 2).status, 200);
        assert!(with(|s| matches!(s.events.first(), Some(RemoteEvent::Command { .. }))));
        // the first command reserved the slot: a second one at once is refused even though the window has not seen it
        assert_eq!(handle(&mk("POST", "/api/command", Some(&auth), r#"{"text":"second one"}"#), ours, now, 2).status, 409);
        with(|s| {
            s.live.reserved = false;
            s.live.busy = true;
        });
        assert_eq!(handle(&mk("POST", "/api/command", Some(&auth), r#"{"text":"again"}"#), ours, now, 2).status, 409);
        with(|s| {
            s.live.busy = false;
            s.live.confirm = Some((7, "Pay 5 dollars".into(), true));
        });
        assert_eq!(handle(&mk("POST", "/api/answer", Some(&auth), r#"{"id":7,"allow":true}"#), ours, now, 2).status, 400, "needs CONFIRM");
        assert_eq!(handle(&mk("POST", "/api/answer", Some(&auth), r#"{"id":7,"allow":true,"typed":"confirm"}"#), ours, now, 2).status, 200);
        let mut bad = mk("POST", "/api/stop", Some(&auth), "");
        bad.origin = Some("https://evil.test".into());
        assert_eq!(handle(&bad, ours, now, 2).status, 403);
        with(|s| s.live.locked = true);
        assert_eq!(handle(&mk("POST", "/api/command", Some(&auth), r#"{"text":"x y"}"#), ours, now, 2).status, 409);
        // a removed phone that keeps polling never locks pairing
        let id = with(|s| s.core.devices[0].id);
        with(|s| s.core.remove(id));
        for _ in 0..20 {
            assert_eq!(handle(&mk("GET", "/api/status", Some(&auth), ""), ours, now, 3).status, 401);
        }
        let code = with(|s| s.core.new_code(now));
        assert_eq!(handle(&mk("POST", "/api/pair", None, &json!({"code": code}).to_string()), ours, now, 4).status, 200, "pairing is not locked");
        // after "Turn off" a request already in flight is refused
        RUNNING.store(false, Ordering::SeqCst);
        assert_eq!(handle(&mk("GET", "/api/status", Some(&auth), ""), ours, now, 5).status, 503);
        *STATE.lock().unwrap() = None;
    }
}

/// True while Windows is locked (the input desktop cannot be opened).
pub fn session_locked() -> bool {
    use windows::Win32::System::StationsAndDesktops::{CloseDesktop, OpenInputDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_SWITCHDESKTOP};
    unsafe {
        match OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_SWITCHDESKTOP) {
            Ok(h) => {
                let _ = CloseDesktop(h);
                false
            }
            Err(_) => true,
        }
    }
}

#[cfg(test)]
mod wired_tests {
    #[test]
    fn the_remote_is_called_from_the_app() {
        let ui = include_str!("ui.rs");
        assert!(ui.contains("remote_tick") && ui.contains("crate::remote::start") && ui.contains("crate::remote::stop") && ui.contains("remote_page"));
        assert!(include_str!("pages.rs").contains("Page::Remote"));
    }
}

#[cfg(test)]
mod l_wired_tests {
    #[test]
    fn polish_items_are_wired() {
        assert!(include_str!("ui.rs").contains("tray::set_status") && include_str!("ui.rs").contains("onboarding_screen"));
        assert!(include_str!("agent.rs").contains("s.routines_on") && include_str!("agent.rs").contains("look: window="));
        assert!(include_str!("view.rs").contains("Forget all routines") && include_str!("view.rs").contains("Copy last job log"));
        assert!(include_str!("pages.rs").contains("Details of the last job"));
    }
}

#[cfg(test)]
mod after24_wired_tests {
    #[test]
    fn phone_safety_is_wired() {
        let agent = include_str!("agent.rs");
        assert!(agent.contains("remote::begin_job()") && agent.contains("phone_job"), "agent marks phone jobs and skips memory for them");
        assert!(include_str!("perms.rs").contains("job_active()"), "decide asks for phone jobs");
        let ui = include_str!("ui.rs");
        assert!(ui.contains("start_in_background") && ui.contains("set_pending") && ui.contains("end_job()") && ui.contains("RemoteAct::Rename"));
        assert!(include_str!("pages.rs").contains("circle_filled") && include_str!("pages.rs").contains("From the phone"));
        assert!(include_str!("remote_page.html").contains("clearInterval(timer)") && include_str!("remote_page.html").contains("/api/voice"));
        assert!(include_str!("remote.rs").contains("frame-ancestors 'none'"));
    }
}
