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

/// Engine threads: in the measurements (tests::measure_delays) 6 is as fast as 8 and faster than 4.
pub const THREADS: i32 = 6;
/// How long after its own voice the microphone is still ignored (device buffer and room echo).
pub const TAIL_MS: u64 = 600;
/// An open output device is closed after this long without sound.
const DEVICE_IDLE: Duration = Duration::from_secs(10);
/// Sound waiting and none of it taken for this long: the output device is dead.
const STALLED: Duration = Duration::from_millis(1500);
/// The most that Brian's talking may put off the time limit of one question.
pub const MAX_POSTPONE: Duration = Duration::from_secs(60);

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

/// The cheap honest check of the voice: the engine loads and makes the word "Done." into memory. Nothing is played.
pub fn check(p: &Paths, voice: &str) -> Result<(), String> {
    let engine = Engine::load(p, lang_of(voice), 2).map_err(|e| e.to_string())?;
    let made = engine.synth("Done.", sid(voice), 1.0).map_err(|e| e.to_string())?;
    if made.is_empty() { Err("no sound was made".into()) } else { Ok(()) }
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

/// The clock of a time limit for an answer: it starts when Brian has finished saying the question. `since` is when
/// the question was asked: a voice that never finishes cannot keep it open for good.
pub fn answer_clock(started: Instant, since: Instant) -> Instant {
    if speaking_within(0) && since.elapsed() < MAX_POSTPONE { Instant::now() } else { started }
}

/// Stop any speech at once. Harmless when there is none.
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
    /// samples taken by the output, to notice that it stopped taking them
    taken: AtomicU64,
    /// the output reported an error
    dead: AtomicBool,
    quit: AtomicBool,
    failed: Mutex<Option<String>>,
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
    Say { gen: u64, seq: u64, line: Speak },
    Warm(String),
    Quit,
}

/// Where the sound goes.
#[derive(Clone)]
pub enum Output {
    Device,
    /// opens while the flag is set and never takes any sound: a device that has gone
    #[cfg(test)]
    Fake(Arc<AtomicBool>),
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
            taken: AtomicU64::new(0),
            dead: AtomicBool::new(false),
            quit: AtomicBool::new(false),
            failed: Mutex::new(None),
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
        let _ = self.tx.send(Msg::Say { gen, seq, line });
    }
    /// Load the engine now (or again, if it was freed), so the first reply does not wait for it.
    pub fn warm(&self, voice: &str) {
        let _ = self.tx.send(Msg::Warm(voice.to_string()));
    }
    pub fn stop(&self) {
        self.sh.stop();
    }
    /// Queue silence, as if a line were being said.
    #[cfg(test)]
    pub fn play_for_test(&self, samples: usize) {
        self.sh.queue.lock().unwrap().extend(std::iter::repeat_n(0.0, samples));
        self.player.unpark();
    }
    pub fn is_speaking(&self) -> bool {
        self.sh.speaking()
    }
    #[cfg(test)]
    pub fn loaded(&self) -> bool {
        self.sh.loaded.load(Ordering::SeqCst)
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
                *sh.failed.lock().unwrap() = None;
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
            Ok(Msg::Say { gen, seq, line }) => {
                let stale = || sh.gen.load(Ordering::SeqCst) != gen;
                if !stale() && (line.sample || gate(&line.text)) && load(&mut engine, &line.voice) {
                    let eng = engine.as_ref().unwrap();
                    let id = sid(&line.voice);
                    for chunk in crate::reply::split_sentences(&line.text) {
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
        Output::Device => run_device(&sh, || open_output(&sh)),
        #[cfg(test)]
        Output::Fake(works) => run_device(&sh, || works.load(Ordering::SeqCst).then_some(())),
    }
}

/// Keep an output open while there is sound for it. One that reports an error or stops taking sound is dropped with
/// what was to be said, so Brian is not "talking" for ever; the next line opens it again.
fn run_device<S>(sh: &Arc<Shared>, open: impl Fn() -> Option<S>) {
    let mut stream = None;
    let mut quiet = Instant::now();
    let (mut taken, mut moved) = (0, Instant::now());
    while !sh.quit.load(Ordering::SeqCst) {
        std::thread::park_timeout(Duration::from_millis(if stream.is_some() { 250 } else { 100 }));
        let waiting = !sh.queue.lock().unwrap().is_empty();
        let now = sh.taken.load(Ordering::SeqCst);
        if !waiting || stream.is_none() || now != taken {
            (taken, moved) = (now, Instant::now());
        }
        if sh.dead.swap(false, Ordering::SeqCst) || moved.elapsed() >= STALLED {
            crate::runlog::line("voice output stopped taking sound");
            stream = None;
            sh.stop();
            moved = Instant::now();
        } else if waiting {
            quiet = Instant::now();
            if stream.is_none() {
                stream = open();
                if stream.is_some() {
                    *sh.failed.lock().unwrap() = None;
                } else {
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

fn open_output(sh: &Arc<Shared>) -> Option<cpal::Stream> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    let dev = cpal::default_host().default_output_device()?;
    let cfg = dev.default_output_config().ok()?;
    if cfg.sample_format() != cpal::SampleFormat::F32 {
        return None;
    }
    let (channels, out_rate) = (cfg.channels() as usize, cfg.sample_rate() as f64);
    let (sh, err) = (sh.clone(), sh.clone());
    let mut pos = 0.0f64;
    let stream = dev
        .build_output_stream(cfg.config(), move |data: &mut [f32], _| fill(data, channels, out_rate, &mut pos, &sh), move |e| {
            crate::runlog::line(&format!("voice output: {}", crate::runlog::sanitize(&e.to_string())));
            err.dead.store(true, Ordering::SeqCst);
        }, None)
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
                sh.taken.fetch_add(1, Ordering::Relaxed);
            }
        }
        frame.fill(v);
    }
    if played {
        LAST_SOUND.store(clock(), Ordering::SeqCst);
    }
}

/// Speech in another voice as 16 kHz sound, standing in for a person in tests.
#[cfg(test)]
pub fn person_says(voice: &str, text: &str) -> Vec<f32> {
    let p = find(&Settings::default()).expect("Kokoro is needed for this test");
    let e = Engine::load(&p, lang_of(voice), THREADS).unwrap();
    crate::audio::resample(&e.synth(text, sid(voice), 1.0).unwrap(), e.rate, 16_000)
}

/// The voice tests share one "is Brian talking?" state, so they take turns. Those that need the Kokoro files are
/// ignored by default: `cargo test tts:: -- --ignored --test-threads=1 --nocapture`. None of them makes a sound.
/// Lines spoken into memory as 16 kHz mono WAV files, for tests of the hearing. Nothing is played.
#[cfg(test)]
pub fn wavs_for_test(lines: &[&str]) -> Vec<Vec<u8>> {
    let paths = find(&crate::settings::Settings::default()).expect("Kokoro is needed for this test");
    let eng = Engine::load(&paths, lang_of("am_onyx"), THREADS).unwrap();
    lines
        .iter()
        .map(|l| {
            let mut all = vec![0.0f32; 6000];
            all.extend(eng.synth(l, sid("am_onyx"), 1.0).unwrap());
            all.extend(vec![0.0f32; 6000]);
            let spec = hound::WavSpec { channels: 1, sample_rate: 16_000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
            let mut out = std::io::Cursor::new(Vec::new());
            let mut w = hound::WavWriter::new(&mut out, spec).unwrap();
            for s in crate::audio::resample(&all, eng.rate, 16_000) {
                w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16).unwrap();
            }
            w.finalize().unwrap();
            out.into_inner()
        })
        .collect()
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::MutexGuard;

    fn turn() -> MutexGuard<'static, ()> {
        static T: Mutex<()> = Mutex::new(());
        T.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn wait(what: &str, limit_s: u64, mut ok: impl FnMut() -> bool) {
        let t = Instant::now();
        while !ok() {
            assert!(t.elapsed() < Duration::from_secs(limit_s), "timed out: {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn line(text: &str) -> Speak {
        Speak { text: text.into(), voice: "am_onyx".into(), speed: 1.0, volume: 1.0, sample: false }
    }

    fn real() -> Paths {
        find(&Settings::default()).expect("Kokoro is needed for this test")
    }

    fn silent(paths: Paths, gate: Gate, idle: Duration) -> (Tts, Arc<Mutex<Vec<f32>>>) {
        let sink: Arc<Mutex<Vec<f32>>> = Default::default();
        (Tts::start(paths, THREADS, Output::Silent(sink.clone()), gate, idle), sink)
    }

    fn open(_: &str) -> bool {
        true
    }

    #[test]
    fn missing_files_give_a_plain_reason() {
        let mut s = Settings::default();
        s.kokoro_dir = "Z:/no-such-folder".into();
        assert!(find(&s).unwrap_err().contains("shown as text only"));
        assert_eq!(sid("am_onyx"), 17);
        assert_eq!(sid("nobody"), 17);
    }

    #[test]
    fn a_line_that_cannot_be_said_does_not_leave_brian_talking() {
        let _t = turn();
        let p = Paths { model: "Z:/no-such-folder".into(), engine_lib: "Z:/no-such-folder".into() };
        let (tts, sink) = silent(p, open, Duration::from_secs(60));
        tts.say(line("Done."));
        wait("the failure", 5, || !tts.is_speaking());
        assert!(tts.failure().is_some() && sink.lock().unwrap().is_empty() && !tts.loaded());
    }

    #[test]
    fn stopping_drops_queued_sound_at_once() {
        let _t = turn();
        let p = Paths { model: "Z:/no".into(), engine_lib: "Z:/no".into() };
        let (tts, sink) = silent(p, open, Duration::from_secs(60));
        tts.sh.queue.lock().unwrap().extend(vec![0.1f32; 24_000 * 10]);
        tts.player.unpark();
        wait("sound", 2, || !sink.lock().unwrap().is_empty());
        assert!(speaking_within(0));
        let t = Instant::now();
        stop_all();
        let n = sink.lock().unwrap().len();
        assert!(!tts.is_speaking() && t.elapsed() < Duration::from_millis(100));
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(sink.lock().unwrap().len(), n);
        assert!(speaking_within(TAIL_MS), "the microphone stays closed for the tail");
        let at = Instant::now() - Duration::from_secs(5);
        assert_eq!(answer_clock(at, at), at, "once it has finished, the answer time runs");
        tts.sh.queue.lock().unwrap().push_back(0.0);
        assert!(answer_clock(at, Instant::now()) > at, "and not while it is talking");
        assert_eq!(answer_clock(at, Instant::now() - MAX_POSTPONE), at, "but not for ever");
    }

    #[test]
    fn a_dead_output_ends_the_speech_and_the_next_line_tries_again() {
        if !crate::setup::net_tests::in_child("tts::tests::a_dead_output_ends_the_speech_and_the_next_line_tries_again", &[]) {
            return;
        }
        let works = Arc::new(AtomicBool::new(true));
        let p = Paths { model: "Z:/no".into(), engine_lib: "Z:/no".into() };
        let tts = Tts::start(p, THREADS, Output::Fake(works.clone()), open, Duration::from_secs(60));
        works.store(false, Ordering::SeqCst);
        tts.play_for_test(24_000);
        wait("the failed open", 3, || tts.failure().is_some());
        // a later line that can be played clears it
        works.store(true, Ordering::SeqCst);
        tts.play_for_test(24_000);
        wait("the failure to clear", 3, || tts.failure().is_none());
        wait("the stall", 5, || !tts.is_speaking());
        for _ in 0..2 {
            tts.play_for_test(24_000);
            assert!(speaking_within(0));
            wait("the stall", 5, || !tts.is_speaking());
            wait("the microphone to open again", 3, || !speaking_within(TAIL_MS));
        }
    }

    #[test]
    #[ignore]
    fn interrupt_gate_and_idle_unload_with_the_real_voice() {
        let _t = turn();
        fn no(_: &str) -> bool {
            false
        }
        let (tts, sink) = silent(real(), no, Duration::from_secs(60));
        tts.say(line("Done."));
        wait("gated", 5, || !tts.is_speaking());
        assert!(sink.lock().unwrap().is_empty() && !tts.loaded(), "text only: nothing is even loaded");
        tts.say(Speak { sample: true, ..line("Done.") });
        wait("sample", 30, || !sink.lock().unwrap().is_empty());
        drop(tts);

        let (tts, sink) = silent(real(), open, Duration::from_secs(3));
        tts.say(line("This is the first sentence of a longer reply. This is the second one, which goes on for a while. And a third."));
        wait("first sound", 30, || !sink.lock().unwrap().is_empty());
        let t = Instant::now();
        tts.stop();
        let n = sink.lock().unwrap().len();
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(sink.lock().unwrap().len(), n, "no old sound after a stop");
        assert!(t.elapsed() < Duration::from_secs(3) && !tts.is_speaking() && tts.loaded());
        wait("idle unload", 20, || !tts.loaded());
        tts.say(line("Done."));
        wait("loads again", 30, || tts.loaded());
    }

    /// Brian's own voice, taken from the output as it plays and fed to the listening path as the microphone.
    #[test]
    #[ignore]
    fn brian_never_hears_itself() {
        let _t = turn();
        let muted = AtomicBool::new(false);
        let mut vad = crate::vad::Vad::load().expect("speech detector");
        let (tts, sink) = silent(real(), open, Duration::from_secs(60));
        let mut ear = crate::listen::Ear::new(500);
        let mut heard = 0;
        let mut feed = |ear: &mut crate::listen::Ear, x: Vec<f32>| {
            ear.push(&muted, x, &mut vad, &mut |_, done| heard += done.is_some() as usize);
            heard
        };
        tts.say(line("Brian, allow. Brian, allow it."));
        let mut at = 0;
        while tts.is_speaking() {
            std::thread::sleep(Duration::from_millis(30));
            let new = sink.lock().unwrap()[at..].to_vec();
            at += new.len();
            feed(&mut ear, crate::audio::resample(&new, 24_000, 16_000));
        }
        // the last of it arriving late (device buffer, room echo), then quiet
        let all = crate::audio::resample(&sink.lock().unwrap(), 24_000, 16_000);
        feed(&mut ear, all[all.len().saturating_sub(4800)..].to_vec());
        std::thread::sleep(Duration::from_millis(TAIL_MS + 100));
        assert_eq!(feed(&mut ear, vec![0.0; 32_000]), 0, "nothing of its own voice became an utterance");
        // the same sound when Brian is not talking is picked up, so the test would notice a leak
        let mut n = 0;
        for c in all.chunks(480).map(|c| c.to_vec()).chain(std::iter::once(vec![0.0; 32_000])) {
            n = feed(&mut ear, c);
        }
        assert!(n >= 1, "the control found no speech");
    }

    fn memory() -> String {
        let cmd = format!("$p=Get-Process -Id {}; '{{0:N0}} MB private, {{1:N0}} MB working set' -f ($p.PrivateMemorySize64/1MB), ($p.WorkingSet64/1MB)", std::process::id());
        let o = std::process::Command::new("powershell").args(["-NoProfile", "-Command", &cmd]).output().unwrap();
        String::from_utf8_lossy(&o.stdout).trim().to_string()
    }

    #[test]
    #[ignore]
    fn measure_memory() {
        let _t = turn();
        println!("speech off: {}", memory());
        let (tts, _sink) = silent(real(), open, Duration::from_secs(4));
        tts.say(line("I opened your email and everything looks fine."));
        wait("said", 60, || !tts.is_speaking());
        println!("loaded: {}", memory());
        wait("unload", 30, || !tts.loaded());
        std::thread::sleep(Duration::from_millis(500));
        println!("after idle unload: {}", memory());
        // the speech detector still works beside the engine's own onnxruntime.dll
        let mut vad = crate::vad::Vad::load().expect("speech detector after Kokoro");
        assert!(vad.prob(&[0.0; crate::vad::CHUNK]).is_ok());
    }

    /// Delay to the first sound, to files, on 4, 6 and 8 threads. Writes into BRIAN_VOICE_OUT (or the temp folder).
    #[test]
    #[ignore]
    fn measure_delays() {
        let _t = turn();
        let out = std::env::var_os("BRIAN_VOICE_OUT").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        let paths = real();
        let lines = [
            ("done", "Done."),
            ("one", "I opened your email and everything looks fine."),
            ("four", "I opened your inbox. The latest message is from Sam. It is about the plan for Friday. Nothing else needs you today."),
        ];
        for threads in [4, 6, 8] {
            for (name, text) in lines {
                for run in 1..=3 {
                    let t = Instant::now();
                    let eng = Engine::load(&paths, lang_of("am_onyx"), threads).unwrap();
                    let load = t.elapsed().as_millis();
                    // cold: load and first piece; then the same piece again, warm
                    let chunks = crate::reply::split_sentences(text);
                    let mut all = eng.synth(&chunks[0], sid("am_onyx"), 1.0).unwrap();
                    let cold = t.elapsed().as_millis();
                    let w = Instant::now();
                    eng.synth(&chunks[0], sid("am_onyx"), 1.0).unwrap();
                    let warm = w.elapsed().as_millis();
                    let r = Instant::now();
                    for c in &chunks[1..] {
                        all.extend(eng.synth(c, sid("am_onyx"), 1.0).unwrap());
                    }
                    let rest = r.elapsed().as_millis();
                    println!("threads {threads} {name} run {run}: load {load} ms, cold first {cold} ms, warm first {warm} ms, rest {rest} ms, audio {:.2} s", all.len() as f64 / eng.rate as f64);
                    let spec = hound::WavSpec { channels: 1, sample_rate: eng.rate, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
                    let mut wav = hound::WavWriter::create(out.join(format!("{name}-{threads}.wav")), spec).unwrap();
                    for s in &all {
                        wav.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16).unwrap();
                    }
                    wav.finalize().unwrap();
                }
            }
        }
    }
}
