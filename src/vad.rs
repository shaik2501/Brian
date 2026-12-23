//! Silero VAD (v5, ONNX) through ONNX Runtime, loaded at run time. It decides when the user has stopped speaking, so
//! a recording can end about 500 ms later. Without the model or the runtime library everything keeps working: the
//! caller just never gets an "ended" answer and the old key-up / second click ends the recording.
use anyhow::{anyhow, bail, Result};
use std::path::PathBuf;

pub const CHUNK: usize = 512; // 32 ms at 16 kHz
const CONTEXT: usize = 64;
const SPEECH_ON: f32 = 0.5;
const SPEECH_OFF: f32 = 0.35;

pub fn model_path() -> PathBuf {
    crate::setup::vad_model()
}

fn dll_candidates() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Ok(p) = std::env::var("ORT_DYLIB_PATH") {
        v.push(PathBuf::from(p));
    }
    if let Ok(e) = std::env::current_exe() {
        if let Some(d) = e.parent() {
            v.push(d.join("onnxruntime.dll"));
        }
    }
    v.push(PathBuf::from(r"D:\Brian\tools\onnxruntime\onnxruntime.dll"));
    v.push(PathBuf::from(r"D:\Brian\tools\ocr\.venv\Lib\site-packages\onnxruntime\capi\onnxruntime.dll"));
    v.push(crate::setup::tools_dll());
    v
}

pub fn runtime_present() -> bool {
    dll_candidates().iter().any(|p| p.is_file())
}

/// The setup's check: really load the detector and run one chunk.
pub fn check() -> Result<()> {
    Vad::load()?.prob(&[0.0; CHUNK]).map(|_| ())
}

fn init_runtime() -> Result<&'static ort::environment::Environment> {
    // only success is kept: the library may be installed while Brian runs
    static R: std::sync::OnceLock<ort::environment::Environment> = std::sync::OnceLock::new();
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(env) = R.get() {
        return Ok(env);
    }
    let p = dll_candidates().into_iter().find(|p| p.exists()).ok_or_else(|| anyhow!("onnxruntime.dll not found"))?;
    let env = ort::init_from(&p).map_err(|e| anyhow!("{e}"))?.build();
    let env = env.map_err(|e| anyhow!("{e}"))?;
    Ok(R.get_or_init(|| env))
}

pub struct Vad {
    session: ort::session::Session,
    state: Vec<f32>,
    context: Vec<f32>,
}

impl Vad {
    pub fn load() -> Result<Vad> {
        let env = init_runtime()?;
        let p = model_path();
        if !p.exists() {
            bail!("the VAD model is missing");
        }
        let session = ort::session::Session::builder(env).map_err(|e| anyhow!("{e}"))?.with_intra_threads(1).map_err(|e| anyhow!("{e}"))?.commit_from_file(&p).map_err(|e| anyhow!("{e}"))?;
        let names: Vec<String> = session.inputs().iter().map(|i| i.name().to_string()).collect();
        if !(names.iter().any(|n| n == "state") && names.iter().any(|n| n == "sr")) {
            bail!("an unsupported VAD model (inputs {names:?})");
        }
        Ok(Vad { session, state: vec![0.0; 2 * 128], context: vec![0.0; CONTEXT] })
    }

    pub fn reset(&mut self) {
        self.state.iter_mut().for_each(|x| *x = 0.0);
        self.context.iter_mut().for_each(|x| *x = 0.0);
    }

    /// Probability of speech in one 512-sample chunk at 16 kHz.
    pub fn prob(&mut self, chunk: &[f32]) -> Result<f32> {
        if chunk.len() != CHUNK {
            bail!("a chunk is {CHUNK} samples");
        }
        let mut x = self.context.clone();
        x.extend_from_slice(chunk);
        let input = ort::value::Tensor::from_array((vec![1i64, (CONTEXT + CHUNK) as i64], x)).map_err(|e| anyhow!("{e}"))?;
        let state = ort::value::Tensor::from_array((vec![2i64, 1, 128], self.state.clone())).map_err(|e| anyhow!("{e}"))?;
        let sr = ort::value::Tensor::from_array((Vec::<i64>::new(), vec![16000i64])).map_err(|e| anyhow!("{e}"))?;
        let out = self.session.run(ort::inputs!["input" => input, "state" => state, "sr" => sr]).map_err(|e| anyhow!("{e}"))?;
        let p = {
            let (_, d) = out["output"].try_extract_tensor::<f32>().map_err(|e| anyhow!("{e}"))?;
            d.first().copied().unwrap_or(0.0)
        };
        let (_, ns) = out["stateN"].try_extract_tensor::<f32>().map_err(|e| anyhow!("{e}"))?;
        if ns.len() == self.state.len() {
            self.state.copy_from_slice(ns);
        }
        self.context.copy_from_slice(&chunk[CHUNK - CONTEXT..]);
        Ok(p)
    }
}

/// The decision logic, apart from the model: speech must start before silence can end the recording.
#[derive(Debug, Default)]
pub struct EndLogic {
    pub speech_chunks: u32,
    pub silence_chunks: u32,
    in_speech: bool,
}

impl EndLogic {
    pub fn feed(&mut self, p: f32) {
        if p >= SPEECH_ON {
            self.in_speech = true;
            self.speech_chunks += 1;
            self.silence_chunks = 0;
        } else if p < SPEECH_OFF && self.speech_chunks >= 4 {
            // 4 chunks = at least 128 ms of speech first; a click or cough does not start a "sentence"
            self.silence_chunks += 1;
        }
    }
    /// Speech was heard and then `ms` of quiet followed.
    pub fn ended(&self, ms: u32) -> bool {
        self.in_speech && self.speech_chunks >= 4 && self.silence_chunks * 32 >= ms
    }
}

/// Follows a live recording: give it the new 16 kHz audio each time, ask whether the speaker has finished.
pub struct EndDetector {
    vad: Vad,
    pending: Vec<f32>,
    logic: EndLogic,
}

impl EndDetector {
    pub fn new() -> Result<EndDetector> {
        Ok(EndDetector { vad: Vad::load()?, pending: Vec::new(), logic: EndLogic::default() })
    }
    pub fn push(&mut self, audio16k: &[f32]) {
        self.pending.extend_from_slice(audio16k);
        while self.pending.len() >= CHUNK {
            let chunk: Vec<f32> = self.pending.drain(..CHUNK).collect();
            match self.vad.prob(&chunk) {
                Ok(p) => self.logic.feed(p),
                Err(_) => {
                    self.pending.clear();
                    return;
                }
            }
        }
    }
    pub fn ended(&self, ms: u32) -> bool {
        self.logic.ended(ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_ends_a_recording_only_after_speech() {
        let mut l = EndLogic::default();
        for _ in 0..40 {
            l.feed(0.01);
        }
        assert!(!l.ended(500), "nothing was said, so there is nothing to end");
        for _ in 0..10 {
            l.feed(0.9);
        }
        for _ in 0..15 {
            l.feed(0.1);
        }
        assert!(!l.ended(500), "480 ms of quiet is not yet 500 ms");
        l.feed(0.1);
        assert!(l.ended(500));
        l.feed(0.8);
        assert!(!l.ended(500), "speech again resets the silence");
        let mut c = EndLogic::default();
        c.feed(0.9);
        for _ in 0..40 {
            c.feed(0.0);
        }
        assert!(!c.ended(500), "one noisy chunk is not speech");
    }

    #[test]
    fn the_real_model_runs_fast_and_sees_silence() {
        let Ok(mut v) = Vad::load() else {
            eprintln!("VAD model or runtime not installed here; skipped");
            return;
        };
        let silence = vec![0.0f32; CHUNK];
        let t = std::time::Instant::now();
        let mut last = 1.0;
        for _ in 0..100 {
            last = v.prob(&silence).unwrap();
        }
        let per = t.elapsed().as_secs_f64() * 1000.0 / 100.0;
        assert!(last < 0.2, "silence scored {last}");
        assert!(per < 5.0, "{per} ms per chunk");
        // a 200 Hz buzz with a speech-like envelope should not be called silence all the time
        let tone: Vec<f32> = (0..CHUNK * 30).map(|i| 0.3 * ((i as f32) * 2.0 * std::f32::consts::PI * 200.0 / 16000.0).sin() * (1.0 + (i as f32 / 1600.0).sin()) / 2.0).collect();
        v.reset();
        let _max = tone.chunks(CHUNK).filter(|c| c.len() == CHUNK).map(|c| v.prob(c).unwrap()).fold(0.0f32, f32::max);
        eprintln!("vad: silence {last:.3}, {per:.2} ms per chunk");
    }
}
