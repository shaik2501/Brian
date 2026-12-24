//! Brian's voice: Kokoro through the sherpa-onnx C API (1.x engine, loaded at runtime by full path), on the CPU.
//! A worker thread makes the audio piece by piece and a second thread plays it, so speech starts after the first
//! piece and never blocks anything. What is said is decided in speak.rs.

use crate::settings::Settings;
use anyhow::{anyhow, Result};
use std::collections::{HashMap, VecDeque};
use std::ffi::{c_char, c_void, CString};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

/// Engine threads: the fastest first sound in the measurements (see tests::measure_delays).
pub const THREADS: i32 = 8;
/// How long after its own voice the microphone is still ignored (device buffer and room echo).
pub const TAIL_MS: u64 = 600;
/// An open output device is closed after this long without sound.
const DEVICE_IDLE: Duration = Duration::from_secs(10);

/// Speaker ids 0..53 in the order of the model's own `speaker_names` metadata (v1.0).
pub const SPEAKER_NAMES: [&str; 54] = [
    "af_alloy", "af_aoede", "af_bella", "af_heart", "af_jessica", "af_kore", "af_nicole", "af_nova", "af_river", "af_sarah", "af_sky",
    "am_adam", "am_echo", "am_eric", "am_fenrir", "am_liam", "am_michael", "am_onyx", "am_puck", "am_santa",
    "bf_alice", "bf_emma", "bf_isabella", "bf_lily", "bm_daniel", "bm_fable", "bm_george", "bm_lewis",
    "ef_dora", "em_alex", "ff_siwis", "hf_alpha", "hf_beta", "hm_omega", "hm_psi", "if_sara", "im_nicola",
    "jf_alpha", "jf_gongitsune", "jf_nezumi", "jf_tebukuro", "jm_kumo", "pf_dora", "pm_alex", "pm_santa",
    "zf_xiaobei", "zf_xiaoni", "zf_xiaoxiao", "zf_xiaoyi", "zm_yunjian", "zm_yunxi", "zm_yunxia", "zm_yunyang", "em_santa",
];

/// Read `speaker_names` from the ONNX metadata (protobuf string in the tail of the file).
fn parse_meta_names(tail: &[u8]) -> Option<Vec<String>> {
    let key = b"speaker_names";
    let pos = tail.windows(key.len()).rposition(|w| w == key)? + key.len();
    // next field: tag 0x12, varint length, value
    let mut i = pos;
    if *tail.get(i)? != 0x12 {
        return None;
    }
    i += 1;
    let (mut len, mut shift) = (0usize, 0);
    loop {
        let b = *tail.get(i)?;
        i += 1;
        len |= ((b & 0x7f) as usize) << shift;
        shift += 7;
        if b & 0x80 == 0 {
            break;
        }
    }
    let s = std::str::from_utf8(tail.get(i..i + len)?).ok()?;
    Some(s.split(',').map(|x| x.to_string()).collect())
}

fn read_model_names(model_dir: &Path) -> Option<Vec<String>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(model_dir.join("model.onnx")).ok()?;
    let len = f.metadata().ok()?.len();
    let n = 64 * 1024u64.min(len);
    f.seek(SeekFrom::Start(len - n)).ok()?;
    let mut b = vec![0u8; n as usize];
    f.read_exact(&mut b).ok()?;
    parse_meta_names(&b)
}

// ---------------------------------------------------------------- where the files are

#[derive(Clone, Debug)]
pub struct Paths {
    pub model: PathBuf,
    pub engine_lib: PathBuf,
}

/// The one place that looks for the voice files. Err is the plain reason shown in Settings.
pub fn find(s: &Settings) -> Result<Paths, String> {
    let root = PathBuf::from(s.kokoro_dir.trim());
    let p = Paths { model: root.join("model"), engine_lib: root.join("engine-1.13.8").join("lib") };
    let model = ["model.onnx", "voices.bin", "tokens.txt"].iter().all(|f| p.model.join(f).is_file()) && p.model.join("espeak-ng-data").is_dir();
    let engine = ["sherpa-onnx-c-api.dll", "onnxruntime.dll"].iter().all(|f| p.engine_lib.join(f).is_file());
    match (model, engine) {
        (true, true) => Ok(p),
        (false, _) => Err("The voice files (Kokoro) are not on this computer, so replies are shown as text only.".into()),
        (true, false) => Err("The voice engine (sherpa-onnx) is not on this computer, so replies are shown as text only.".into()),
    }
}

#[derive(Clone, Copy)]
pub struct Lang {
    espeak: &'static str,
    lexicon: &'static str,
}

pub fn lang_of(voice: &str) -> Lang {
    if voice.starts_with('b') { Lang { espeak: "en-GB-x-rp", lexicon: "lexicon-gb-en.txt" } } else { Lang { espeak: "en-US", lexicon: "lexicon-us-en.txt" } }
}

/// The model's speaker number; an unknown name gets the default voice.
pub fn sid(voice: &str) -> i32 {
    let at = |v: &str| SPEAKER_NAMES.iter().position(|n| *n == v);
    at(voice).or_else(|| at(crate::speak::DEFAULT_VOICE)).unwrap_or(0) as i32
}

// ---------------------------------------------------------------- sherpa-onnx FFI (layouts from the 1.13.8 c-api.h)

type Cstr = *const c_char;

#[repr(C)]
struct VitsCfg { model: Cstr, lexicon: Cstr, tokens: Cstr, data_dir: Cstr, noise_scale: f32, noise_scale_w: f32, length_scale: f32, dict_dir: Cstr }
#[repr(C)]
struct MatchaCfg { acoustic_model: Cstr, vocoder: Cstr, lexicon: Cstr, tokens: Cstr, data_dir: Cstr, noise_scale: f32, length_scale: f32, dict_dir: Cstr }
#[repr(C)]
struct KokoroCfg { model: Cstr, voices: Cstr, tokens: Cstr, data_dir: Cstr, length_scale: f32, dict_dir: Cstr, lexicon: Cstr, lang: Cstr }
#[repr(C)]
struct KittenCfg { model: Cstr, voices: Cstr, tokens: Cstr, data_dir: Cstr, length_scale: f32 }
#[repr(C)]
struct ZipvoiceCfg { tokens: Cstr, encoder: Cstr, decoder: Cstr, vocoder: Cstr, data_dir: Cstr, lexicon: Cstr, feat_scale: f32, t_shift: f32, target_rms: f32, guidance_scale: f32 }
#[repr(C)]
struct PocketCfg { lm_flow: Cstr, lm_main: Cstr, encoder: Cstr, decoder: Cstr, text_conditioner: Cstr, vocab_json: Cstr, token_scores_json: Cstr, voice_embedding_cache_capacity: i32 }
#[repr(C)]
struct SupertonicCfg { duration_predictor: Cstr, text_encoder: Cstr, vector_estimator: Cstr, vocoder: Cstr, tts_json: Cstr, unicode_indexer: Cstr, voice_style: Cstr }
#[repr(C)]
struct ModelCfg {
    vits: VitsCfg,
    num_threads: i32,
    debug: i32,
    provider: Cstr,
    matcha: MatchaCfg,
    kokoro: KokoroCfg,
    kitten: KittenCfg,
    zipvoice: ZipvoiceCfg,
    pocket: PocketCfg,
    supertonic: SupertonicCfg,
}
#[repr(C)]
struct TtsCfg { model: ModelCfg, rule_fsts: Cstr, max_num_sentences: i32, rule_fars: Cstr, silence_scale: f32 }
#[repr(C)]
struct GenAudio { samples: *const f32, n: i32, sample_rate: i32 }

type CreateFn = unsafe extern "C" fn(*const TtsCfg) -> *const c_void;
type DestroyFn = unsafe extern "C" fn(*const c_void);
type IntFn = unsafe extern "C" fn(*const c_void) -> i32;
type GenFn = unsafe extern "C" fn(*const c_void, Cstr, i32, f32) -> *const GenAudio;
type FreeFn = unsafe extern "C" fn(*const GenAudio);

struct Engine {
    tts: *const c_void,
    destroy: DestroyFn,
    generate: GenFn,
    free_audio: FreeFn,
    pub rate: u32,
    pub key: String,
    _keep: Vec<CString>,
}

unsafe impl Send for Engine {}

impl Drop for Engine {
    fn drop(&mut self) {
        unsafe { (self.destroy)(self.tts) }
    }
}

fn load_lib(path: &Path) -> Result<windows::Win32::Foundation::HMODULE> {
    use windows::core::PCWSTR;
    use windows::Win32::System::LibraryLoader::{LoadLibraryExW, LOAD_WITH_ALTERED_SEARCH_PATH};
    let w: Vec<u16> = path.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
    unsafe { LoadLibraryExW(PCWSTR(w.as_ptr()), None, LOAD_WITH_ALTERED_SEARCH_PATH).map_err(|e| anyhow!("LoadLibrary {}: {e}", path.display())) }
}

impl Engine {
    fn load(p: &Paths, lang: Lang, threads: i32) -> Result<Engine> {
        use windows::core::PCSTR;
        use windows::Win32::System::LibraryLoader::GetProcAddress;
                // onnxruntime first, by full path, so Windows' own copy is never picked up
        load_lib(&p.engine_lib.join("onnxruntime.dll"))?;
        let _ = load_lib(&p.engine_lib.join("onnxruntime_providers_shared.dll"));
        let h = load_lib(&p.engine_lib.join("sherpa-onnx-c-api.dll"))?;
        macro_rules! sym {
            ($n:expr, $t:ty) => {{
                let name = CString::new($n).unwrap();
                let f = unsafe { GetProcAddress(h, PCSTR(name.as_ptr() as *const u8)) }.ok_or_else(|| anyhow!("missing symbol {}", $n))?;
                unsafe { std::mem::transmute::<_, $t>(f) }
            }};
        }
        let create: CreateFn = sym!("SherpaOnnxCreateOfflineTts", CreateFn);
        let destroy: DestroyFn = sym!("SherpaOnnxDestroyOfflineTts", DestroyFn);
        let rate_fn: IntFn = sym!("SherpaOnnxOfflineTtsSampleRate", IntFn);
        let generate: GenFn = sym!("SherpaOnnxOfflineTtsGenerate", GenFn);
        let free_audio: FreeFn = sym!("SherpaOnnxDestroyOfflineTtsGeneratedAudio", FreeFn);

        let cs = |s: &str| CString::new(s).unwrap();
        let mut keep: Vec<CString> = Vec::new();
        let c = |s: String, keep: &mut Vec<CString>| -> Cstr {
            keep.push(cs(&s));
            keep.last().unwrap().as_ptr()
        };
        let m = &p.model;
        let model = c(m.join("model.onnx").to_string_lossy().into(), &mut keep);
        let voices = c(m.join("voices.bin").to_string_lossy().into(), &mut keep);
        let tokens = c(m.join("tokens.txt").to_string_lossy().into(), &mut keep);
        let data_dir = c(m.join("espeak-ng-data").to_string_lossy().into(), &mut keep);
        let dict_dir = c(m.join("dict").to_string_lossy().into(), &mut keep);
        let lexicon: Cstr = if m.join(lang.lexicon).is_file() { c(m.join(lang.lexicon).to_string_lossy().into(), &mut keep) } else { std::ptr::null() };
        let lang_c = c(lang.espeak.to_string(), &mut keep);
        let provider = c("cpu".into(), &mut keep);
        let mut cfg: TtsCfg = unsafe { std::mem::zeroed() };
        cfg.model.num_threads = threads;
        cfg.model.provider = provider;
        cfg.model.kokoro = KokoroCfg { model, voices, tokens, data_dir, length_scale: 1.0, dict_dir, lexicon, lang: lang_c };
        cfg.max_num_sentences = 1;
        let tts = unsafe { create(&cfg) };
        if tts.is_null() {
            return Err(anyhow!("sherpa-onnx could not create the Kokoro engine"));
        }
        let rate = unsafe { rate_fn(tts) } as u32;
        Ok(Engine { tts, destroy, generate, free_audio, rate, key: lang.espeak.to_string(), _keep: keep })
    }

    /// Synthesize one chunk of text. Samples are mono f32 at `self.rate`.
    fn synth(&self, text: &str, sid: i32, speed: f32) -> Result<Vec<f32>> {
        let t = CString::new(text.replace('\0', "")).map_err(|e| anyhow!("{e}"))?;
        unsafe {
            let a = (self.generate)(self.tts, t.as_ptr(), sid, speed);
            if a.is_null() {
                return Err(anyhow!("synthesis failed"));
            }
            let v = std::slice::from_raw_parts((*a).samples, (*a).n.max(0) as usize).to_vec();
            (self.free_audio)(a);
            Ok(v)
        }
    }
}

// ---------------------------------------------------------------- is Brian talking?

/// The running voice, for the parts of the program that must not hear it.
static CURRENT: Mutex<Weak<Shared>> = Mutex::new(Weak::new());
/// When Brian's voice was last heard, in ms since `clock()` plus one (0 = never).
static LAST_SOUND: AtomicU64 = AtomicU64::new(0);

fn clock() -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

fn current() -> Option<Arc<Shared>> {
    CURRENT.lock().unwrap().upgrade()
}

/// Is Brian speaking (or about to), or did it stop less than `tail_ms` ago? Used so Brian never hears itself.
pub fn speaking_within(tail_ms: u64) -> bool {
    if current().is_some_and(|s| s.speaking()) {
        return true;
    }
    let last = LAST_SOUND.load(Ordering::SeqCst);
    last != 0 && clock().saturating_sub(last) < tail_ms
}

/// Stop any speech at once. Harmless when there is none.
#[cfg(test)]
pub fn stop_all() {
    if let Some(s) = current() {
        s.stop();
    }
}

// ---------------------------------------------------------------- the worker and the player

struct Shared {
    gen: AtomicU64,
    queue: Mutex<VecDeque<f32>>,
    rate: AtomicU32,
    volume: AtomicU32,
    /// lines asked for and lines finished (or thrown away)
    asked: AtomicU64,
    done: AtomicU64,
    loaded: AtomicBool,
    quit: AtomicBool,
    failed: Mutex<Option<String>>,
    /// from asking for the latest line to its first piece being ready, in ms
    first_ms: AtomicU64,
}

impl Shared {
    fn speaking(&self) -> bool {
        self.done.load(Ordering::SeqCst) < self.asked.load(Ordering::SeqCst) || !self.queue.lock().unwrap().is_empty()
    }
    fn stop(&self) {
        let was = self.speaking();
        self.gen.fetch_add(1, Ordering::SeqCst);
        self.queue.lock().unwrap().clear();
        self.done.fetch_max(self.asked.load(Ordering::SeqCst), Ordering::SeqCst);
        if was {
            LAST_SOUND.store(clock(), Ordering::SeqCst);
        }
    }
}

pub struct Speak {
    pub text: String,
    pub voice: String,
    pub speed: f32,
    pub volume: f32,
    /// "Play a sample": said even when something else is going on
    pub sample: bool,
}

enum Msg {
    Say { gen: u64, seq: u64, at: Instant, line: Speak },
    Warm(String),
    Quit,
}

/// Where the sound goes.
#[derive(Clone)]
pub enum Output {
    Device,
    /// no sound at all: the samples that "play", at the speed a device would take them (tests)
    Silent(Arc<Mutex<Vec<f32>>>),
}

/// The speakers, except in tests and test instances, which never make a sound.
pub fn default_output() -> Output {
    let test = std::env::var("BRIAN_TEST_INSTANCE").ok().and_then(|s| crate::single::test_suffix(&s)).is_some();
    if cfg!(test) || test { Output::Silent(Default::default()) } else { Output::Device }
}

/// Asked just before a line is said (never for a sample).
pub type Gate = fn(&str) -> bool;

pub fn surroundings_gate(line: &str) -> bool {
    crate::speak::may_talk(crate::speak::surroundings(), line)
}

pub struct Tts {
    tx: Sender<Msg>,
    sh: Arc<Shared>,
    player: std::thread::Thread,
}

impl Tts {
    /// Starts the two threads. Nothing is loaded until `warm` or `say`.
    pub fn start(paths: Paths, threads: i32, output: Output, gate: Gate, idle: Duration) -> Tts {
        let (tx, rx) = channel::<Msg>();
        let sh = Arc::new(Shared {
            gen: AtomicU64::new(0),
            queue: Mutex::new(VecDeque::new()),
            rate: AtomicU32::new(24_000),
            volume: AtomicU32::new(1.0f32.to_bits()),
            asked: AtomicU64::new(0),
            done: AtomicU64::new(0),
            loaded: AtomicBool::new(false),
            quit: AtomicBool::new(false),
            failed: Mutex::new(None),
            first_ms: AtomicU64::new(0),
        });
        *CURRENT.lock().unwrap() = Arc::downgrade(&sh);
        let s2 = sh.clone();
        let player = std::thread::Builder::new().name("brian-tts-out".into()).spawn(move || player(s2, output)).expect("thread").thread().clone();
        let (s3, p2) = (sh.clone(), player.clone());
        std::thread::Builder::new().name("brian-tts".into()).spawn(move || worker(paths, threads, rx, s3, p2, gate, idle)).ok();
        Tts { tx, sh, player }
    }

    /// Say a line in place of whatever is being said.
    pub fn say(&self, line: Speak) {
        self.sh.stop();
        let gen = self.sh.gen.load(Ordering::SeqCst);
        let seq = self.sh.asked.fetch_add(1, Ordering::SeqCst) + 1;
        self.sh.volume.store(line.volume.clamp(0.0, 1.5).to_bits(), Ordering::Relaxed);
        let _ = self.tx.send(Msg::Say { gen, seq, at: Instant::now(), line });
    }
    /// Load the engine now (or again, if it was freed), so the first reply does not wait for it.
    pub fn warm(&self, voice: &str) {
        let _ = self.tx.send(Msg::Warm(voice.to_string()));
    }
    pub fn stop(&self) {
        self.sh.stop();
    }
    pub fn is_speaking(&self) -> bool {
        self.sh.speaking()
    }
    #[cfg(test)]
    pub fn loaded(&self) -> bool {
        self.sh.loaded.load(Ordering::SeqCst)
    }
    #[cfg(test)]
    pub fn first_ms(&self) -> u64 {
        self.sh.first_ms.load(Ordering::SeqCst)
    }
    pub fn failure(&self) -> Option<String> {
        self.sh.failed.lock().unwrap().clone()
    }
}

impl Drop for Tts {
    fn drop(&mut self) {
        self.sh.stop();
        self.sh.quit.store(true, Ordering::SeqCst);
        let _ = self.tx.send(Msg::Quit);
        self.player.unpark();
    }
}

type Cache = HashMap<(i32, String, u32), Vec<f32>>;
const CACHE_LINES: usize = 32;

fn worker(paths: Paths, threads: i32, rx: Receiver<Msg>, sh: Arc<Shared>, player: std::thread::Thread, gate: Gate, idle: Duration) {
    let mut engine: Option<Engine> = None;
    let mut cache: Cache = HashMap::new();
    // ready-made short lines still to make, with the voice they are for
    let mut ahead: Vec<(i32, &str)> = Vec::new();
    let mut used = Instant::now();
    let load = |engine: &mut Option<Engine>, voice: &str| -> bool {
        let lang = lang_of(voice);
        if engine.as_ref().is_some_and(|e| e.key == lang.espeak) {
            return true;
        }
        *engine = None;
        let t = Instant::now();
        let loaded = match read_model_names(&paths.model) {
            Some(n) if n.iter().map(|s| s.as_str()).eq(SPEAKER_NAMES) => Engine::load(&paths, lang, threads),
            _ => Err(anyhow!("the voice model has other voices than expected")),
        };
        match loaded {
            Ok(e) => {
                crate::runlog::line(&format!("voice engine loaded in {} ms", t.elapsed().as_millis()));
                sh.rate.store(e.rate, Ordering::SeqCst);
                *engine = Some(e);
                sh.loaded.store(true, Ordering::SeqCst);
                true
            }
            Err(e) => {
                crate::runlog::line(&format!("voice engine not loaded: {}", crate::runlog::sanitize(&e.to_string())));
                *sh.failed.lock().unwrap() = Some("The voice could not be started, so replies are shown as text only.".into());
                false
            }
        }
    };
    loop {
        let wait = if ahead.is_empty() { idle.min(Duration::from_secs(1)) } else { Duration::from_millis(10) };
        match rx.recv_timeout(wait) {
            Ok(Msg::Warm(voice)) => {
                let fresh = engine.is_none();
                if load(&mut engine, &voice) && fresh {
                    ahead = crate::speak::READY_LINES.iter().map(|l| (sid(&voice), *l)).collect();
                }
                used = Instant::now();
            }
            Ok(Msg::Say { gen, seq, at, line }) => {
                let stale = || sh.gen.load(Ordering::SeqCst) != gen;
                if !stale() && (line.sample || gate(&line.text)) && load(&mut engine, &line.voice) {
                    let eng = engine.as_ref().unwrap();
                    let id = sid(&line.voice);
                    for (i, chunk) in crate::reply::split_sentences(&line.text).into_iter().enumerate() {
                        if stale() {
                            break;
                        }
                        let samples = match synth(eng, &mut cache, &chunk, id, line.speed) {
                            Ok(s) => s,
                            Err(e) => {
                                crate::runlog::line(&format!("voice: {}", crate::runlog::sanitize(&e.to_string())));
                                break;
                            }
                        };
                        {
                            // checked under the queue's lock, so a stop can never be followed by old sound
                            let mut q = sh.queue.lock().unwrap();
                            if stale() {
                                break;
                            }
                            q.extend(samples);
                        }
                        if i == 0 {
                            sh.first_ms.store(at.elapsed().as_millis() as u64, Ordering::SeqCst);
                        }
                        player.unpark();
                    }
                }
                sh.done.fetch_max(seq, Ordering::SeqCst);
                used = Instant::now();
            }
            Ok(Msg::Quit) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                if let (Some(eng), Some((id, l))) = (engine.as_ref(), ahead.pop()) {
                    let _ = synth(eng, &mut cache, l, id, 1.0);
                } else if crate::idle::due(engine.is_some(), speaking_within(idle.as_millis() as u64), used.elapsed(), idle) {
                    engine = None;
                    cache = HashMap::new();
                    ahead.clear();
                    sh.queue.lock().unwrap().shrink_to_fit();
                    sh.loaded.store(false, Ordering::SeqCst);
                    crate::runlog::line("voice engine unloaded (idle)");
                }
            }
        }
    }
}

/// One piece of speech; short pieces are kept so they come at once the next time.
fn synth(eng: &Engine, cache: &mut Cache, text: &str, sid: i32, speed: f32) -> Result<Vec<f32>> {
    let key = (sid, text.to_string(), speed.to_bits());
    if let Some(s) = cache.get(&key) {
        return Ok(s.clone());
    }
    let s = eng.synth(text, sid, speed)?;
    if text.chars().count() <= 40 && cache.len() < CACHE_LINES {
        cache.insert(key, s.clone());
    }
    Ok(s)
}

fn player(sh: Arc<Shared>, output: Output) {
    match output {
        Output::Silent(sink) => {
            let mut at = Instant::now();
            while !sh.quit.load(Ordering::SeqCst) {
                std::thread::park_timeout(Duration::from_millis(10));
                let rate = sh.rate.load(Ordering::SeqCst) as f64;
                let mut q = sh.queue.lock().unwrap();
                if q.is_empty() {
                    at = Instant::now();
                    continue;
                }
                let n = ((at.elapsed().as_secs_f64() * rate) as usize).min(q.len());
                if n > 0 {
                    at = Instant::now();
                    sink.lock().unwrap().extend(q.drain(..n));
                    LAST_SOUND.store(clock(), Ordering::SeqCst);
                }
            }
        }
        Output::Device => {
            let mut stream = None;
            let mut quiet = Instant::now();
            while !sh.quit.load(Ordering::SeqCst) {
                std::thread::park_timeout(Duration::from_millis(if stream.is_some() { 500 } else { 100 }));
                if !sh.queue.lock().unwrap().is_empty() {
                    quiet = Instant::now();
                    if stream.is_none() {
                        stream = open_output(&sh);
                        if stream.is_none() {
                            *sh.failed.lock().unwrap() = Some("The speakers could not be opened, so replies are shown as text only.".into());
                            sh.stop();
                        }
                    }
                } else if quiet.elapsed() > DEVICE_IDLE {
                    stream = None;
                }
            }
            drop(stream);
        }
    }
}

fn open_output(sh: &Arc<Shared>) -> Option<cpal::Stream> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    let dev = cpal::default_host().default_output_device()?;
    let cfg = dev.default_output_config().ok()?;
    if cfg.sample_format() != cpal::SampleFormat::F32 {
        return None;
    }
    let (channels, out_rate) = (cfg.channels() as usize, cfg.sample_rate() as f64);
    let sh = sh.clone();
    let mut pos = 0.0f64;
    let stream = dev
        .build_output_stream(cfg.config(), move |data: &mut [f32], _| fill(data, channels, out_rate, &mut pos, &sh), |e| crate::runlog::line(&format!("voice output: {}", crate::runlog::sanitize(&e.to_string()))), None)
        .ok()?;
    stream.play().ok()?;
    Some(stream)
}

/// Copy queued sound to the device, resampled (linear) from the engine's rate.
fn fill(data: &mut [f32], channels: usize, out_rate: f64, pos: &mut f64, sh: &Shared) {
    let vol = f32::from_bits(sh.volume.load(Ordering::Relaxed));
    let step = sh.rate.load(Ordering::Relaxed) as f64 / out_rate;
    let mut q = sh.queue.lock().unwrap();
    let mut played = false;
    for frame in data.chunks_mut(channels.max(1)) {
        let mut v = 0.0;
        if let Some(&a) = q.front() {
            let b = q.get(1).copied().unwrap_or(a);
            v = ((a + (b - a) * *pos as f32) * vol).clamp(-1.0, 1.0);
            played = true;
            *pos += step;
            while *pos >= 1.0 {
                *pos -= 1.0;
                q.pop_front();
            }
        }
        frame.fill(v);
    }
    if played {
        LAST_SOUND.store(clock(), Ordering::SeqCst);
    }
}
