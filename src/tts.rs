//! Brian's voice: Kokoro through the sherpa-onnx C API (1.x engine, loaded at runtime by full path).
//! Everything runs on CPU. Synthesis happens sentence by sentence on a worker thread and the audio is
//! queued to a cpal output stream, so speech starts after the first sentence and never blocks actions.

use anyhow::{anyhow, Result};
use std::collections::{HashMap, VecDeque};
use std::ffi::{c_char, c_void, CString};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// ---------------------------------------------------------------- voice table

pub struct LangInfo {
    pub code: char,
    pub label: &'static str,
    pub accent: &'static str,
    /// Kokoro `lang` hint (espeak voice) for the engine.
    pub kokoro_lang: &'static str,
    pub lexicon: Option<&'static str>,
    pub sample: &'static str,
    /// Whisper language code used to verify the sample.
    pub whisper: &'static str,
}

pub const LANGS: [LangInfo; 9] = [
    LangInfo { code: 'a', label: "English", accent: "American", kokoro_lang: "en-US", lexicon: Some("lexicon-us-en.txt"), sample: "Hi, I'm Brian. I opened your email and everything looks fine.", whisper: "en" },
    LangInfo { code: 'b', label: "English", accent: "British", kokoro_lang: "en-GB-x-rp", lexicon: Some("lexicon-gb-en.txt"), sample: "Hello, I'm Brian. Your email has been sent, and the draft is closed.", whisper: "en" },
    LangInfo { code: 'e', label: "Spanish", accent: "Spanish", kokoro_lang: "es", lexicon: None, sample: "Hola, soy Brian. He abierto tu correo y todo está bien.", whisper: "es" },
    LangInfo { code: 'f', label: "French", accent: "French", kokoro_lang: "fr", lexicon: None, sample: "Bonjour, je suis Brian. J'ai ouvert votre courrier et tout va bien.", whisper: "fr" },
    LangInfo { code: 'h', label: "Hindi", accent: "Indian", kokoro_lang: "hi", lexicon: None, sample: "नमस्ते, मैं ब्रायन हूँ। मैंने आपका ईमेल खोल दिया है।", whisper: "hi" },
    LangInfo { code: 'i', label: "Italian", accent: "Italian", kokoro_lang: "it", lexicon: None, sample: "Ciao, sono Brian. Ho aperto la tua posta e va tutto bene.", whisper: "it" },
    LangInfo { code: 'j', label: "Japanese", accent: "Japanese", kokoro_lang: "ja", lexicon: None, sample: "こんにちは、ブライアンです。メールを開きました。", whisper: "ja" },
    LangInfo { code: 'p', label: "Portuguese", accent: "Brazilian", kokoro_lang: "pt-BR", lexicon: None, sample: "Olá, eu sou o Brian. Abri o seu e-mail e está tudo bem.", whisper: "pt" },
    LangInfo { code: 'z', label: "Mandarin", accent: "Chinese", kokoro_lang: "zh", lexicon: Some("lexicon-zh.txt"), sample: "你好，我是布莱恩。我已经打开了你的邮件。", whisper: "zh" },
];

/// Speaker ids 0..53 in the order of the model's own `speaker_names` metadata (v1.0).
pub const SPEAKER_NAMES: [&str; 54] = [
    "af_alloy", "af_aoede", "af_bella", "af_heart", "af_jessica", "af_kore", "af_nicole", "af_nova", "af_river", "af_sarah", "af_sky",
    "am_adam", "am_echo", "am_eric", "am_fenrir", "am_liam", "am_michael", "am_onyx", "am_puck", "am_santa",
    "bf_alice", "bf_emma", "bf_isabella", "bf_lily", "bm_daniel", "bm_fable", "bm_george", "bm_lewis",
    "ef_dora", "em_alex", "ff_siwis", "hf_alpha", "hf_beta", "hm_omega", "hm_psi", "if_sara", "im_nicola",
    "jf_alpha", "jf_gongitsune", "jf_nezumi", "jf_tebukuro", "jm_kumo", "pf_dora", "pm_alex", "pm_santa",
    "zf_xiaobei", "zf_xiaoni", "zf_xiaoxiao", "zf_xiaoyi", "zm_yunjian", "zm_yunxi", "zm_yunxia", "zm_yunyang", "em_santa",
];

#[derive(Clone, Debug)]
pub struct VoiceInfo {
    pub id: i32,
    pub name: String,
    pub friendly: String,
    pub lang: char,
    pub female: bool,
    pub best: bool,
}

pub fn lang_info(code: char) -> Option<&'static LangInfo> {
    LANGS.iter().find(|l| l.code == code)
}

pub fn friendly_name(name: &str) -> String {
    let base = name.split('_').nth(1).unwrap_or(name);
    let mut c = base.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => base.to_string(),
    }
}

/// Voices from the model's real speaker names. With a mismatching table the caller falls back to numbered voices.
pub fn voices_from_names(names: &[String]) -> Vec<VoiceInfo> {
    names
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let lang = n.chars().next().unwrap_or('a');
            let female = n.chars().nth(1) == Some('f');
            VoiceInfo { id: i as i32, name: n.clone(), friendly: friendly_name(n), lang, female, best: n == "af_heart" || n == "af_bella" }
        })
        .collect()
}

/// Numbered fallback used when the model's speaker count does not match the table.
pub fn numbered_voices(n: usize) -> Vec<VoiceInfo> {
    (0..n).map(|i| VoiceInfo { id: i as i32, name: format!("voice_{i}"), friendly: format!("Voice {}", i + 1), lang: 'a', female: false, best: false }).collect()
}

/// Read `speaker_names` from the ONNX metadata (protobuf string in the tail of the file).
pub fn parse_meta_names(tail: &[u8]) -> Option<Vec<String>> {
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

pub fn read_model_names(model_dir: &Path) -> Option<Vec<String>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(model_dir.join("model.onnx")).ok()?;
    let len = f.metadata().ok()?.len();
    let n = 64 * 1024u64.min(len);
    f.seek(SeekFrom::Start(len - n)).ok()?;
    let mut b = vec![0u8; n as usize];
    f.read_exact(&mut b).ok()?;
    parse_meta_names(&b)
}

/// True when the model's names equal the built-in table (so friendly names and languages can be trusted).
pub fn table_matches(names: &[String]) -> bool {
    names.len() == SPEAKER_NAMES.len() && names.iter().zip(SPEAKER_NAMES.iter()).all(|(a, b)| a == b)
}

/// Languages whose sample was synthesized through this engine and transcribed back by Whisper (see report).
pub const OFFERED_LANGS: &[char] = &['a', 'b', 'e', 'f', 'h', 'i', 'p', 'z'];

// ---------------------------------------------------------------- text preparation

/// Make a line fit for speech: no URLs, paths, keys or markup; short.
pub fn clean_text(s: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for w in s.split_whitespace() {
        let wl = w.trim_matches(|c: char| "()[]<>\"'`,;:".contains(c));
        let lower = wl.to_lowercase();
        if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("www.") {
            out.push("the page".into());
        } else if is_path(wl) {
            out.push("the file".into());
        } else if wl.len() >= 24 && wl.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') && wl.chars().any(|c| c.is_ascii_digit()) {
            continue; // key / token / id
        } else {
            out.push(w.to_string());
        }
    }
    let mut t = out.join(" ");
    t = t.replace(['*', '_', '`', '#', '|', '~'], "").replace("  ", " ");
    t = t.chars().filter(|c| !is_emoji(*c)).collect();
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.chars().count() > 240 {
        // cut at a sentence/word boundary
        let cut: String = t.chars().take(240).collect();
        let end = cut.rfind(|c| c == '.' || c == '!' || c == '?').map(|i| i + 1).or_else(|| cut.rfind(' ')).unwrap_or(cut.len());
        return cut[..end].trim_end_matches(|c: char| c == ',' || c == ' ').to_string();
    }
    t
}

fn is_path(w: &str) -> bool {
    let b = w.as_bytes();
    (b.len() > 3 && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/') && b[0].is_ascii_alphabetic())
        || w.starts_with("\\\\")
        || (w.matches('/').count() >= 2 && !w.contains(' ') && w.starts_with('/'))
        || w.matches('\\').count() >= 2
}

fn is_emoji(c: char) -> bool {
    matches!(c as u32, 0x1F300..=0x1FAFF | 0x2600..=0x27BF | 0xFE0F | 0x200D)
}

/// Split into speakable chunks: sentences, and a long first sentence is cut at a comma so sound starts early.
pub fn split_sentences(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = s.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        cur.push(c);
        let end = matches!(c, '.' | '!' | '?' | '。' | '！' | '？') && chars.get(i + 1).map_or(true, |n| n.is_whitespace());
        if end {
            let t = cur.trim().to_string();
            if !t.is_empty() {
                out.push(t);
            }
            cur.clear();
        }
    }
    let t = cur.trim().to_string();
    if !t.is_empty() {
        out.push(t);
    }
    if let Some(first) = out.first().cloned() {
        if first.chars().count() > 70 {
            if let Some(i) = first.char_indices().filter(|(_, c)| *c == ',').map(|(i, _)| i).find(|i| *i >= 20) {
                out[0] = first[i + 1..].trim().to_string();
                out.insert(0, first[..=i].trim().to_string());
            }
        }
    }
    out
}

// ---------------------------------------------------------------- reactions (fillers)

pub const FILLERS: [&str; 4] = ["Oh,", "Hmm,", "Alright,", "Okay,"];

#[derive(Default)]
pub struct FillerState {
    last_was_filler: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum LineKind {
    Ack,
    Done,
    Question,
    Permission,
    Error,
}

impl FillerState {
    /// Maybe prefix a filler: about one in three lines, never twice in a row, never on errors or permission prompts.
    /// `roll` and `pick` are random numbers in 0..1 (injected so this is testable).
    pub fn apply(&mut self, kind: LineKind, text: &str, roll: f32, pick: f32, enabled: bool) -> String {
        let eligible = enabled && matches!(kind, LineKind::Ack | LineKind::Done | LineKind::Question);
        let starts_filler = FILLERS.iter().any(|f| text.starts_with(f)) || text.starts_with("Okay") || text.starts_with("Alright") || text.starts_with("Sure");
        if eligible && !self.last_was_filler && !starts_filler && roll < 0.34 {
            self.last_was_filler = true;
            let f = FILLERS[((pick * FILLERS.len() as f32) as usize).min(FILLERS.len() - 1)];
            let mut t = text.to_string();
            if let Some(c) = t.get(..1) {
                // keep names / proper nouns: only lower-case a leading "The/I/Your..." style word
                if matches!(t.split_whitespace().next().unwrap_or(""), "I" | "The" | "Your" | "It" | "That" | "This" | "Done" | "I've" | "I'm") {
                    let first = c.to_lowercase();
                    if t.starts_with("I ") || t.starts_with("I'") || t.starts_with("I've") || t.starts_with("I'm") {
                        // keep "I"
                    } else {
                        t.replace_range(..1, &first);
                    }
                }
            }
            return format!("{f} {t}");
        }
        self.last_was_filler = starts_filler && eligible || (self.last_was_filler && false) || starts_filler && matches!(kind, LineKind::Ack);
        if !(starts_filler && eligible) {
            self.last_was_filler = false;
        }
        text.to_string()
    }
}

pub const ACKS: [&str; 5] = ["Okay, on it.", "Sure, one moment.", "Alright, let me do that.", "On it.", "Got it."];

/// Short spoken form of a `done` summary.
pub fn spoken_summary(summary: &str) -> String {
    let unverified = summary.contains("(unverified)");
    let s = summary.replace("(unverified)", "");
    let mut t = clean_text(s.trim());
    if t.is_empty() {
        t = "Done.".into();
    }
    let sents = split_sentences(&t);
    let mut keep: Vec<String> = Vec::new();
    let mut len = 0;
    for x in sents {
        len += x.chars().count();
        keep.push(x);
        if keep.len() >= 2 || len > 140 {
            break;
        }
    }
    let mut out = keep.join(" ");
    if unverified {
        out.push_str(" I couldn't fully confirm it.");
    }
    out
}

pub fn error_line(err: &str) -> String {
    let l = err.to_lowercase();
    if l.contains("api key") {
        "I need a Gemini API key first. You can add it in Settings.".into()
    } else if l.contains("blocked") {
        "That request was blocked, so I couldn't do it.".into()
    } else if l.contains("429") || l.contains("quota") || l.contains("rate") {
        "I've hit a usage limit. Please try again in a moment.".into()
    } else {
        "Sorry, something went wrong.".into()
    }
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

pub struct Engine {
    tts: *const c_void,
    destroy: DestroyFn,
    generate: GenFn,
    free_audio: FreeFn,
    pub rate: u32,
    pub speakers: i32,
    pub key: String,
    _keep: Vec<CString>,
}

unsafe impl Send for Engine {}

impl Drop for Engine {
    fn drop(&mut self) {
        unsafe { (self.destroy)(self.tts) }
    }
}

#[derive(Clone)]
pub struct Paths {
    pub model: PathBuf,
    pub engine_lib: PathBuf,
}

impl Paths {
    pub fn from_root(root: &str) -> Paths {
        let r = PathBuf::from(root);
        Paths { model: r.join("model"), engine_lib: r.join("engine-1.13.8").join("lib") }
    }
    pub fn check(&self) -> Result<()> {
        for f in ["model.onnx", "voices.bin", "tokens.txt"] {
            if !self.model.join(f).is_file() {
                return Err(anyhow!("Kokoro file missing: {}", self.model.join(f).display()));
            }
        }
        for f in ["sherpa-onnx-c-api.dll", "onnxruntime.dll"] {
            if !self.engine_lib.join(f).is_file() {
                return Err(anyhow!("Kokoro engine file missing: {}", self.engine_lib.join(f).display()));
            }
        }
        Ok(())
    }
}

fn load_lib(path: &Path) -> Result<windows::Win32::Foundation::HMODULE> {
    use windows::core::PCWSTR;
    use windows::Win32::System::LibraryLoader::{LoadLibraryExW, LOAD_WITH_ALTERED_SEARCH_PATH};
    let w: Vec<u16> = path.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
    unsafe { LoadLibraryExW(PCWSTR(w.as_ptr()), None, LOAD_WITH_ALTERED_SEARCH_PATH).map_err(|e| anyhow!("LoadLibrary {}: {e}", path.display())) }
}

impl Engine {
    pub fn load(p: &Paths, lang: &LangInfo, threads: i32) -> Result<Engine> {
        use windows::core::PCSTR;
        use windows::Win32::System::LibraryLoader::GetProcAddress;
        p.check()?;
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
        let spk_fn: IntFn = sym!("SherpaOnnxOfflineTtsNumSpeakers", IntFn);
        let generate: GenFn = sym!("SherpaOnnxOfflineTtsGenerate", GenFn);
        let free_audio: FreeFn = sym!("SherpaOnnxDestroyOfflineTtsGeneratedAudio", FreeFn);

        let cs = |s: &str| CString::new(s).unwrap();
        let mut keep: Vec<CString> = Vec::new();
        let mut c = |s: String, keep: &mut Vec<CString>| -> Cstr {
            keep.push(cs(&s));
            keep.last().unwrap().as_ptr()
        };
        let m = &p.model;
        let model = c(m.join("model.onnx").to_string_lossy().into(), &mut keep);
        let voices = c(m.join("voices.bin").to_string_lossy().into(), &mut keep);
        let tokens = c(m.join("tokens.txt").to_string_lossy().into(), &mut keep);
        let data_dir = c(m.join("espeak-ng-data").to_string_lossy().into(), &mut keep);
        let dict_dir = c(m.join("dict").to_string_lossy().into(), &mut keep);
        let lexicon: Cstr = match lang.lexicon {
            Some(l) if m.join(l).is_file() => c(m.join(l).to_string_lossy().into(), &mut keep),
            _ => std::ptr::null(),
        };
        let lang_c = c(lang.kokoro_lang.to_string(), &mut keep);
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
        let speakers = unsafe { spk_fn(tts) };
        Ok(Engine { tts, destroy, generate, free_audio, rate, speakers, key: lang.kokoro_lang.to_string(), _keep: keep })
    }

    /// Synthesize one chunk of text. Samples are mono f32 at `self.rate`.
    pub fn synth(&self, text: &str, sid: i32, speed: f32) -> Result<Vec<f32>> {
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

// ---------------------------------------------------------------- playback + worker

struct Shared {
    gen: AtomicU64,
    queue: Mutex<VecDeque<f32>>,
    synth_busy: AtomicBool,
    last_active_ms: AtomicU64,
    ready: AtomicBool,
    failed: Mutex<Option<String>>,
    volume: AtomicU32,
    out_rate: AtomicU32,
    start: Instant,
    voices: Mutex<Vec<VoiceInfo>>,
    first_sound_ms: AtomicU64,
}

pub struct Speak {
    pub text: String,
    pub sid: i32,
    pub lang: char,
    pub speed: f32,
    pub volume: f32,
}

enum Msg {
    Say(u64, Speak),
    /// A job started: have the engine for this language loaded before the first reply.
    Warm(char),
    Quit,
}

pub struct Tts {
    tx: Sender<Msg>,
    sh: Arc<Shared>,
}

static GLOBAL: std::sync::OnceLock<Arc<Shared>> = std::sync::OnceLock::new();

/// Is Brian audibly speaking (or about to) right now, or did it stop within `tail_ms`? Used so Brian never records itself.
pub fn speaking_within(tail_ms: u64) -> bool {
    match GLOBAL.get() {
        Some(s) => s.synth_busy.load(Ordering::Relaxed) || !s.queue.lock().unwrap().is_empty() || {
            let now = s.start.elapsed().as_millis() as u64;
            now.saturating_sub(s.last_active_ms.load(Ordering::Relaxed)) < tail_ms
        },
        None => false,
    }
}

/// Stop any speech immediately (no-op when TTS was never started).
pub fn stop_all() {
    if let Some(s) = GLOBAL.get() {
        s.gen.fetch_add(1, Ordering::SeqCst);
        s.queue.lock().unwrap().clear();
        s.last_active_ms.store(s.start.elapsed().as_millis() as u64, Ordering::Relaxed);
    }
}

fn resample_linear(x: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || x.is_empty() {
        return x.to_vec();
    }
    let ratio = from as f64 / to as f64;
    let n = (x.len() as f64 / ratio) as usize;
    (0..n)
        .map(|i| {
            let p = i as f64 * ratio;
            let i0 = p as usize;
            let f = (p - i0 as f64) as f32;
            let a = x[i0.min(x.len() - 1)];
            let b = x[(i0 + 1).min(x.len() - 1)];
            a + (b - a) * f
        })
        .collect()
}

impl Tts {
    /// Load the engine in the background and start the output stream. Never blocks the caller.
    pub fn start(root: String, threads: i32) -> Tts {
        let (tx, rx) = channel::<Msg>();
        let sh = Arc::new(Shared {
            gen: AtomicU64::new(0),
            queue: Mutex::new(VecDeque::new()),
            synth_busy: AtomicBool::new(false),
            last_active_ms: AtomicU64::new(0),
            ready: AtomicBool::new(false),
            failed: Mutex::new(None),
            volume: AtomicU32::new(1.0f32.to_bits()),
            out_rate: AtomicU32::new(48_000),
            start: Instant::now(),
            voices: Mutex::new(Vec::new()),
            first_sound_ms: AtomicU64::new(0),
        });
        let _ = GLOBAL.set(sh.clone());
        let s2 = sh.clone();
        std::thread::Builder::new()
            .name("brian-tts".into())
            .spawn(move || worker(root, threads, rx, s2))
            .ok();
        let s3 = sh.clone();
        std::thread::Builder::new().name("brian-tts-out".into()).spawn(move || player(s3)).ok();
        Tts { tx, sh }
    }

    pub fn ready(&self) -> bool {
        self.sh.ready.load(Ordering::Relaxed)
    }
    pub fn failure(&self) -> Option<String> {
        self.sh.failed.lock().unwrap().clone()
    }
    pub fn voices(&self) -> Vec<VoiceInfo> {
        self.sh.voices.lock().unwrap().clone()
    }
    pub fn is_speaking(&self) -> bool {
        speaking_within(0)
    }
    pub fn say(&self, s: Speak) {
        self.stop();
        let g = self.sh.gen.load(Ordering::SeqCst);
        self.sh.volume.store(s.volume.clamp(0.0, 2.0).to_bits(), Ordering::Relaxed);
        let _ = self.tx.send(Msg::Say(g, s));
    }
    /// Queue after the current speech instead of replacing it.
    pub fn say_after(&self, s: Speak) {
        let g = self.sh.gen.load(Ordering::SeqCst);
        self.sh.volume.store(s.volume.clamp(0.0, 2.0).to_bits(), Ordering::Relaxed);
        let _ = self.tx.send(Msg::Say(g, s));
    }
    pub fn stop(&self) {
        stop_all();
    }
    /// Reload the engine in the background if it was freed while idle. Speaks nothing.
    pub fn warm(&self, lang: char) {
        let _ = self.tx.send(Msg::Warm(lang));
    }
    pub fn first_sound_ms(&self) -> u64 {
        self.sh.first_sound_ms.load(Ordering::Relaxed)
    }
}

impl Drop for Tts {
    fn drop(&mut self) {
        stop_all();
        let _ = self.tx.send(Msg::Quit);
    }
}

fn worker(root: String, threads: i32, rx: Receiver<Msg>, sh: Arc<Shared>) {
    let paths = Paths::from_root(&root);
    if let Err(e) = paths.check() {
        *sh.failed.lock().unwrap() = Some(e.to_string());
        return;
    }
    // voices from the model's own metadata; the built-in table must match it
    let names = read_model_names(&paths.model).unwrap_or_default();
    let list = if table_matches(&names) { voices_from_names(&names) } else { numbered_voices(names.len().max(1)) };
    *sh.voices.lock().unwrap() = list;
    let mut engine: Option<Engine> = None;
    let mut cache: HashMap<(i32, String, u32), Vec<f32>> = HashMap::new();
    let mut loaded_once = false;
    let idle = crate::idle::limit(crate::idle::VOICE_IDLE, "BRIAN_TEST_VOICE_IDLE_SECS");
    // the last time the engine was asked for; playback that ends later counts too (speaking_within)
    let mut used = Instant::now();
    loop {
        let msg = match rx.recv_timeout(Duration::from_secs(1).min(idle)) {
            Ok(m) => m,
            Err(RecvTimeoutError::Timeout) => {
                if crate::idle::due(engine.is_some(), speaking_within(idle.as_millis() as u64), used.elapsed(), idle) {
                    engine = None;
                    sh.queue.lock().unwrap().shrink_to_fit();
                    crate::runlog::line("voice engine unloaded (idle)");
                }
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => break,
        };
        used = Instant::now();
        let (code, say) = match msg {
            Msg::Say(g, s) => {
                if sh.gen.load(Ordering::SeqCst) != g {
                    continue;
                }
                (s.lang, Some((g, s)))
            }
            // an engine that is already loaded stays as it is: a warm-up never swaps languages
            Msg::Warm(_) if engine.is_some() => continue,
            Msg::Warm(l) => (l, None),
            Msg::Quit => break,
        };
        let lang = lang_info(code).unwrap_or(&LANGS[0]);
        if engine.as_ref().map_or(true, |e| e.key != lang.kokoro_lang) {
            let t = Instant::now();
            engine = None;
            match Engine::load(&paths, lang, threads) {
                Ok(e) => {
                    if !loaded_once {
                        let n = sh.voices.lock().unwrap().len() as i32;
                        if e.speakers != n {
                            eprintln!("tts: engine reports {} speakers, table has {n}; using numbered voices", e.speakers);
                            *sh.voices.lock().unwrap() = numbered_voices(e.speakers.max(1) as usize);
                        }
                    }
                    eprintln!("tts: loaded {} in {} ms", lang.kokoro_lang, t.elapsed().as_millis());
                    crate::runlog::line(&format!("voice engine loaded in {} ms", t.elapsed().as_millis()));
                    sh.out_rate.load(Ordering::Relaxed);
                    engine = Some(e);
                    loaded_once = true;
                    sh.ready.store(true, Ordering::Relaxed);
                }
                Err(e) => {
                    *sh.failed.lock().unwrap() = Some(e.to_string());
                    continue;
                }
            }
        }
        used = Instant::now();
        let Some((gen, sp)) = say else { continue };
        let eng = engine.as_ref().unwrap();
        sh.synth_busy.store(true, Ordering::Relaxed);
        let t0 = Instant::now();
        let mut first = true;
        let short = sp.text.chars().count() <= 40;
        for chunk in split_sentences(&clean_text(&sp.text)) {
            if sh.gen.load(Ordering::SeqCst) != gen {
                break;
            }
            let ck = (sp.sid, chunk.clone(), sp.speed.to_bits());
            let samples = if short { cache.get(&ck).cloned() } else { None };
            let samples = match samples {
                Some(s) => s,
                None => match eng.synth(&chunk, sp.sid, sp.speed) {
                    Ok(s) => {
                        if short && cache.len() < 64 {
                            cache.insert(ck, s.clone());
                        }
                        s
                    }
                    Err(e) => {
                        eprintln!("tts: {e}");
                        break;
                    }
                },
            };
            if sh.gen.load(Ordering::SeqCst) != gen {
                break;
            }
            let out = resample_linear(&samples, eng.rate, sh.out_rate.load(Ordering::Relaxed));
            sh.queue.lock().unwrap().extend(out);
            if first {
                sh.first_sound_ms.store(t0.elapsed().as_millis() as u64, Ordering::Relaxed);
                first = false;
            }
        }
        sh.synth_busy.store(false, Ordering::Relaxed);
        sh.last_active_ms.store(sh.start.elapsed().as_millis() as u64, Ordering::Relaxed);
    }
}

fn player(sh: Arc<Shared>) {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    let host = cpal::default_host();
    let Some(dev) = host.default_output_device() else {
        *sh.failed.lock().unwrap() = Some("no audio output device".into());
        return;
    };
    let Ok(cfg) = dev.default_output_config() else { return };
    let channels = cfg.channels() as usize;
    sh.out_rate.store(cfg.sample_rate(), Ordering::Relaxed);
    let s2 = sh.clone();
    let stream_cfg: cpal::StreamConfig = cfg.config();
    let err = |e| eprintln!("tts output: {e}");
    let stream = match cfg.sample_format() {
        cpal::SampleFormat::F32 => dev.build_output_stream(
            stream_cfg,
            move |data: &mut [f32], _| fill(data, channels, &s2),
            err,
            None,
        ),
        _ => {
            *sh.failed.lock().unwrap() = Some("unsupported output sample format".into());
            return;
        }
    };
    let Ok(stream) = stream else {
        *sh.failed.lock().unwrap() = Some("could not open the audio output".into());
        return;
    };
    let _ = stream.play();
    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}

fn fill(data: &mut [f32], channels: usize, sh: &Shared) {
    let vol = f32::from_bits(sh.volume.load(Ordering::Relaxed));
    let mut q = sh.queue.lock().unwrap();
    let mut played = false;
    for frame in data.chunks_mut(channels.max(1)) {
        let s = q.pop_front().map(|v| { played = true; v * vol }).unwrap_or(0.0);
        for o in frame.iter_mut() {
            *o = s;
        }
    }
    if played {
        sh.last_active_ms.store(sh.start.elapsed().as_millis() as u64, Ordering::Relaxed);
    }
}

// ---------------------------------------------------------------- dev: --say

pub fn say_to_wav(root: &str, text: &str, voice: &str, out: &str, threads: i32) -> Result<()> {
    let paths = Paths::from_root(root);
    paths.check()?;
    let names = read_model_names(&paths.model).ok_or_else(|| anyhow!("could not read speaker names from the model"))?;
    let sid = names.iter().position(|n| n == voice).ok_or_else(|| anyhow!("unknown voice '{voice}'"))? as i32;
    let lang = lang_info(voice.chars().next().unwrap_or('a')).unwrap_or(&LANGS[0]);
    let t = Instant::now();
    let eng = Engine::load(&paths, lang, threads)?;
    let load_ms = t.elapsed().as_millis();
    let t = Instant::now();
    let mut all: Vec<f32> = Vec::new();
    let mut first_ms = 0;
    for (i, chunk) in split_sentences(&clean_text(text)).iter().enumerate() {
        all.extend(eng.synth(chunk, sid, 1.0)?);
        if i == 0 {
            first_ms = t.elapsed().as_millis();
        }
    }
    let synth_ms = t.elapsed().as_millis();
    let spec = hound::WavSpec { channels: 1, sample_rate: eng.rate, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut w = hound::WavWriter::create(out, spec)?;
    for s in &all {
        w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16)?;
    }
    w.finalize()?;
    println!("voice {voice} (sid {sid}) load {load_ms} ms, synthesis {synth_ms} ms (first sentence {first_ms} ms), audio {:.2} s", all.len() as f64 / eng.rate as f64);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_has_54_and_ids_match_metadata_order() {
        assert_eq!(SPEAKER_NAMES.len(), 54);
        assert_eq!(SPEAKER_NAMES[3], "af_heart");
        assert_eq!(SPEAKER_NAMES[30], "ff_siwis");
        assert_eq!(SPEAKER_NAMES[31], "hf_alpha");
        let v = voices_from_names(&SPEAKER_NAMES.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(v.iter().filter(|x| x.lang == 'a' && x.female).count(), 11);
        assert_eq!(v.iter().filter(|x| x.lang == 'a' && !x.female).count(), 9);
        assert_eq!(v.iter().filter(|x| x.lang == 'b').count(), 8);
        assert_eq!(v.iter().filter(|x| x.lang == 'z').count(), 8);
        assert_eq!(v.iter().filter(|x| x.best).count(), 2);
        assert_eq!(v[3].friendly, "Heart");
    }

    #[test]
    fn metadata_parse_and_mismatch() {
        let list = SPEAKER_NAMES.join(",");
        let mut blob = b"xx speaker_names".to_vec();
        blob.push(0x12);
        blob.push(list.len() as u8 & 0x7f | 0x80);
        blob.push((list.len() >> 7) as u8);
        blob.extend_from_slice(list.as_bytes());
        blob.push(b'Q');
        let names = parse_meta_names(&blob).unwrap();
        assert!(table_matches(&names));
        let mut bad = names.clone();
        bad.pop();
        assert!(!table_matches(&bad));
        assert_eq!(numbered_voices(3)[2].friendly, "Voice 3");
    }

    #[test]
    fn real_model_metadata_if_present() {
        let p = Path::new(r"D:\SetUp-files\Kokoro\model");
        if p.join("model.onnx").is_file() {
            let n = read_model_names(p).expect("names");
            assert!(table_matches(&n), "model speaker names differ from the table");
        }
    }

    #[test]
    fn cleanup() {
        assert_eq!(clean_text("Open https://example.com/a?b=1 now"), "Open the page now");
        assert_eq!(clean_text("Saved to C:\\Users\\me\\file.txt ok"), "Saved to the file ok");
        assert_eq!(clean_text("see /home/me/x.txt please"), "see the file please");
        assert_eq!(clean_text("key sk-abcdefghijklmnopqrstuvwx1234 end"), "key end");
        assert_eq!(clean_text("**Done** 🎉 sent"), "Done sent");
        let long = "word ".repeat(100);
        assert!(clean_text(&long).chars().count() <= 240);
    }

    #[test]
    fn sentences_and_early_first_chunk() {
        assert_eq!(split_sentences("One. Two! Three?"), vec!["One.", "Two!", "Three?"]);
        let s = split_sentences("I opened your inbox and found the message from Sara, then I clicked reply for you.");
        assert!(s.len() >= 2 && s[0].ends_with(','));
    }

    #[test]
    fn filler_rules() {
        let mut f = FillerState::default();
        // roll above the threshold: never a filler
        assert_eq!(f.apply(LineKind::Done, "Your email was sent.", 0.9, 0.0, true), "Your email was sent.");
        // eligible and rolled
        let a = f.apply(LineKind::Done, "Your email was sent.", 0.1, 0.0, true);
        assert!(a.starts_with("Oh, "), "{a}");
        // never twice in a row
        let b = f.apply(LineKind::Done, "Your email was sent.", 0.1, 0.0, true);
        assert!(!FILLERS.iter().any(|x| b.starts_with(x)), "{b}");
        // none on errors or permission prompts, or when disabled
        let mut g = FillerState::default();
        assert_eq!(g.apply(LineKind::Error, "Sorry.", 0.0, 0.0, true), "Sorry.");
        assert_eq!(g.apply(LineKind::Permission, "Should I send it?", 0.0, 0.0, true), "Should I send it?");
        assert_eq!(g.apply(LineKind::Done, "Done.", 0.0, 0.0, false), "Done.");
        // roughly one in three
        let mut h = FillerState::default();
        let n = (0..300).filter(|i| { let r = (*i as f32 * 0.6180339) % 1.0; let o = h.apply(LineKind::Done, "Your file is open.", r, r, true); FILLERS.iter().any(|x| o.starts_with(x)) }).count();
        assert!((60..=130).contains(&n), "{n}");
    }

    #[test]
    fn summaries_and_errors() {
        assert_eq!(spoken_summary("Opened YouTube (unverified)"), "Opened YouTube I couldn't fully confirm it.");
        let long = spoken_summary("I opened it. I clicked it. I scrolled. I typed.");
        assert_eq!(long, "I opened it. I clicked it.");
        assert!(error_line("No Gemini API key: set it in Settings").contains("API key"));
        assert!(!error_line("HTTP 500 https://x.y/z").contains("http"));
    }

    #[test]
    fn speech_stops_on_demand() {
        // without a started engine, stop is a harmless no-op and nothing is reported as speaking
        stop_all();
        assert!(!speaking_within(0));
    }

    #[test]
    fn resampling_length() {
        let x = vec![0.0f32; 24000];
        assert_eq!(resample_linear(&x, 24000, 48000).len(), 48000);
    }
}
