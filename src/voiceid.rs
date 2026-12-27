//! The voice check: does a sentence sound like the person who taught Brian their voice? A small speaker model
//! (WeSpeaker ResNet34, ONNX) turns speech into 256 numbers; the same person's numbers point the same way. Everything
//! stays on this computer: only the numbers are kept, protected with Windows' own data protection, never the sound.
//! It keeps other people and the television from giving commands. It is not a lock: a recording can fool it.
use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

/// What the user reads aloud to teach Brian their voice.
pub const SENTENCES: [&str; 5] = [
    "Brian, open Chrome and search for the weather tomorrow.",
    "I use my computer every day to write, study and watch films.",
    "Brian, find my notes from last Monday and put them on the desktop.",
    "Yesterday we walked to the market and bought apples, bread and tea.",
    "Brian, allow it. Brian, stop. Brian, play some music.",
];

pub fn model_path() -> PathBuf {
    crate::setup::speaker_model()
}

/// The model file and the runtime library are both here.
pub fn model_ready() -> bool {
    model_path().is_file() && crate::vad::runtime_present()
}

static GENERATION: AtomicU64 = AtomicU64::new(0);

/// Call after the voice is saved or forgotten, so a running listening session takes it up.
pub fn changed() {
    GENERATION.fetch_add(1, Ordering::SeqCst);
}

pub fn generation() -> u64 {
    GENERATION.load(Ordering::SeqCst)
}

// ---------------------------------------------------------------- the sound as the model wants it

const RATE: usize = 16_000;
const FRAME: usize = 400; // 25 ms
const HOP: usize = 160; // 10 ms
const FFT: usize = 512;
const BINS: usize = 80;
const DIM: usize = 256;

fn mel(f: f64) -> f64 {
    1127.0 * (1.0 + f / 700.0).ln()
}

/// The window and the mel filters, made once. A filter is (first power bin, its weights).
struct Tables {
    window: [f64; FRAME],
    bank: Vec<(usize, Vec<f64>)>,
}

fn tables() -> &'static Tables {
    static T: OnceLock<Tables> = OnceLock::new();
    T.get_or_init(|| {
        let mut window = [0.0; FRAME];
        for (k, w) in window.iter_mut().enumerate() {
            *w = 0.54 - 0.46 * (2.0 * std::f64::consts::PI * k as f64 / (FRAME - 1) as f64).cos();
        }
        let (lo, hi) = (mel(20.0), mel(8000.0));
        let d = (hi - lo) / (BINS + 1) as f64;
        let bank = (0..BINS)
            .map(|b| {
                let (l, c, r) = (lo + b as f64 * d, lo + (b + 1) as f64 * d, lo + (b + 2) as f64 * d);
                let all: Vec<f64> = (0..FFT / 2).map(|i| mel(i as f64 * RATE as f64 / FFT as f64)).map(|f| ((f - l) / (c - l)).min((r - f) / (r - c)).max(0.0)).collect();
                let first = all.iter().position(|w| *w > 0.0).unwrap_or(0);
                let end = all.iter().rposition(|w| *w > 0.0).map_or(first, |i| i + 1);
                (first, all[first..end].to_vec())
            })
            .collect();
        Tables { window, bank }
    })
}

/// Radix-2 FFT in place; the length is a power of two.
fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let angle = -2.0 * std::f64::consts::PI / len as f64;
        for k in 0..len / 2 {
            let (wi, wr) = (angle * k as f64).sin_cos();
            for a in (k..n).step_by(len) {
                let b = a + len / 2;
                let (tr, ti) = (re[b] * wr - im[b] * wi, re[b] * wi + im[b] * wr);
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
            }
        }
        len <<= 1;
    }
}

/// Kaldi's filter bank with each bin's mean over time taken away: (frames, frames x 80 values).
fn fbank(samples: &[f32]) -> (usize, Vec<f32>) {
    if samples.len() < FRAME {
        return (0, Vec::new());
    }
    let t = tables();
    let frames = 1 + (samples.len() - FRAME) / HOP;
    let mut out = vec![0.0f64; frames * BINS];
    for (i, row) in out.chunks_mut(BINS).enumerate() {
        let mut f = [0.0f64; FRAME];
        for (a, s) in f.iter_mut().zip(&samples[i * HOP..i * HOP + FRAME]) {
            *a = *s as f64 * 32768.0;
        }
        let mean = f.iter().sum::<f64>() / FRAME as f64;
        f.iter_mut().for_each(|x| *x -= mean);
        let (mut re, mut im) = ([0.0f64; FFT], [0.0f64; FFT]);
        for k in 0..FRAME {
            re[k] = (f[k] - 0.97 * f[k.saturating_sub(1)]) * t.window[k];
        }
        fft(&mut re, &mut im);
        for (v, (first, weights)) in row.iter_mut().zip(&t.bank) {
            let power: f64 = weights.iter().enumerate().map(|(k, w)| w * (re[first + k] * re[first + k] + im[first + k] * im[first + k])).sum();
            *v = power.max(f32::EPSILON as f64).ln();
        }
    }
    for b in 0..BINS {
        let mean = (0..frames).map(|i| out[i * BINS + b]).sum::<f64>() / frames as f64;
        (0..frames).for_each(|i| out[i * BINS + b] -= mean);
    }
    (frames, out.into_iter().map(|x| x as f32).collect())
}

/// A wav file's bytes -> 16 kHz mono samples.
pub fn wav_samples(wav: &[u8]) -> Result<Vec<f32>> {
    let mut r = hound::WavReader::new(std::io::Cursor::new(wav))?;
    let spec = r.spec();
    let all: Vec<i16> = r.samples::<i16>().collect::<std::result::Result<_, _>>()?;
    let mono: Vec<f32> = all.chunks(spec.channels.max(1) as usize).map(|c| c.iter().map(|x| *x as f32 / 32768.0).sum::<f32>() / c.len() as f32).collect();
    Ok(crate::audio::resample(&mono, spec.sample_rate, RATE as u32))
}

/// (the loudest 10 ms, as RMS; the seconds from the first sound to the last)
fn loudness_and_span(samples: &[f32]) -> (f32, f32) {
    let rms: Vec<f32> = samples.chunks(HOP).map(|c| (c.iter().map(|x| x * x).sum::<f32>() / c.len() as f32).sqrt()).collect();
    let peak = rms.iter().cloned().fold(0.0f32, f32::max);
    let thr = (peak * 0.08).max(0.004);
    let secs = match (rms.iter().position(|r| *r > thr), rms.iter().rposition(|r| *r > thr)) {
        (Some(a), Some(b)) => (b + 1 - a) as f32 * HOP as f32 / RATE as f32,
        _ => 0.0,
    };
    (peak, secs)
}

/// How long the speech in these samples is, quiet ends left out.
pub fn speech_secs(samples: &[f32]) -> f32 {
    loudness_and_span(samples).1
}

// ---------------------------------------------------------------- the model

/// The loaded model.
pub struct VoiceId {
    session: ort::session::Session,
}

impl VoiceId {
    pub fn load() -> Result<VoiceId> {
        Self::load_from(&model_path())
    }
    pub fn load_from(p: &Path) -> Result<VoiceId> {
        let env = crate::vad::init_runtime()?;
        if !p.is_file() {
            bail!("the voice model is missing");
        }
        let session = ort::session::Session::builder(env).map_err(|e| anyhow!("{e}"))?.with_intra_threads(1).map_err(|e| anyhow!("{e}"))?.commit_from_file(p).map_err(|e| anyhow!("{e}"))?;
        if !(session.inputs().iter().any(|i| i.name() == "feats") && session.outputs().iter().any(|o| o.name() == "embs")) {
            bail!("an unsupported voice model");
        }
        Ok(VoiceId { session })
    }
    /// 16 kHz mono samples -> 256 numbers of length 1.
    pub fn embed(&mut self, samples: &[f32]) -> Result<Vec<f32>> {
        if samples.len() < FRAME {
            bail!("too little sound");
        }
        if samples.iter().any(|x| !x.is_finite()) || samples.iter().all(|x| x.abs() < 1e-4) {
            bail!("no sound");
        }
        let (frames, feats) = fbank(samples);
        let input = ort::value::Tensor::from_array((vec![1i64, frames as i64, BINS as i64], feats)).map_err(|e| anyhow!("{e}"))?;
        let out = self.session.run(ort::inputs!["feats" => input]).map_err(|e| anyhow!("{e}"))?;
        let (_, e) = out["embs"].try_extract_tensor::<f32>().map_err(|e| anyhow!("{e}"))?;
        if e.len() != DIM {
            bail!("the voice model gave {} numbers", e.len());
        }
        unit(e.to_vec()).ok_or_else(|| anyhow!("the voice model gave no usable numbers"))
    }
    /// A recording as `Recorder::finish` makes it -> its numbers.
    pub fn from_wav(&mut self, wav: &[u8]) -> Result<Vec<f32>> {
        self.embed(&wav_samples(wav)?)
    }
}

/// Scaled to length 1; None for all zeros or anything not finite.
fn unit(mut v: Vec<f32>) -> Option<Vec<f32>> {
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if !n.is_finite() || n <= 1e-9 {
        return None;
    }
    v.iter_mut().for_each(|x| *x /= n);
    Some(v)
}

/// The likeness of two sets of numbers of length 1.
pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn mean_of<'a>(takes: impl Iterator<Item = &'a Vec<f32>>) -> Vec<f32> {
    let mut sum: Vec<f32> = Vec::new();
    for t in takes {
        sum.resize(sum.len().max(t.len()), 0.0);
        sum.iter_mut().zip(t).for_each(|(s, x)| *s += x);
    }
    unit(sum.clone()).unwrap_or(sum)
}

const MIN_SPEECH_SECS: f32 = 1.2;

/// Is this take good enough to learn from? Err = the plain words to show.
pub fn take_ok(samples: &[f32]) -> std::result::Result<(), &'static str> {
    let (loudest, secs) = loudness_and_span(samples);
    if loudest < 0.01 {
        return Err("That was too quiet. Speak up, or move closer to the microphone.");
    }
    if samples.iter().filter(|x| x.abs() >= 0.999).count() * 200 > samples.len() {
        return Err("That was too loud and came out distorted. Speak a bit softer.");
    }
    if secs < MIN_SPEECH_SECS {
        return Err("That was too short. Say the whole sentence.");
    }
    Ok(())
}

// ---------------------------------------------------------------- the saved voice

const MIN_TAKES: usize = 3;
/// A take less like the others than this is said again.
const ODD_TAKE: f32 = 0.45;
const FILE_VERSION: u32 = 1;
const MODEL_ID: &str = "wespeaker-voxceleb-resnet34";

#[derive(Serialize, Deserialize)]
struct Stored {
    version: u32,
    model: String,
    takes: Vec<Vec<f32>>,
}

/// A saved voice.
#[derive(Clone, Debug, PartialEq)]
pub struct Print {
    pub takes: Vec<Vec<f32>>,
}

/// Each take against the middle of all the others.
fn left_out(takes: &[Vec<f32>]) -> Vec<f32> {
    (0..takes.len()).map(|i| cosine(&takes[i], &mean_of(takes.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, t)| t)))).collect()
}

impl Print {
    /// Err(i): take number i does not sound like the others, so it must be said again. With fewer than 3 takes,
    /// i is the number of takes there are: the one still to be said.
    pub fn from_takes(takes: Vec<Vec<f32>>) -> std::result::Result<Print, usize> {
        if takes.len() < MIN_TAKES {
            return Err(takes.len());
        }
        let scores = left_out(&takes);
        let worst = (0..scores.len()).min_by(|a, b| scores[*a].total_cmp(&scores[*b])).unwrap_or(0);
        // (not `<`: a score that is no number is refused too)
        if !(scores[worst] >= ODD_TAKE) {
            return Err(worst);
        }
        Ok(Print { takes })
    }
    /// The middle of the takes, of length 1.
    pub fn mean(&self) -> Vec<f32> {
        mean_of(self.takes.iter())
    }
    /// How alike the user's own takes are, on average.
    pub fn self_score(&self) -> f32 {
        left_out(&self.takes).iter().sum::<f32>() / self.takes.len().max(1) as f32
    }
    pub fn path() -> PathBuf {
        let mut p = crate::settings::Settings::path();
        p.set_file_name("my_voice.dat");
        p
    }
    pub fn exists() -> bool {
        Self::path().is_file()
    }
    pub fn save(&self) -> Result<()> {
        self.save_at(&Self::path())
    }
    pub fn save_at(&self, p: &Path) -> Result<()> {
        let plain = serde_json::to_vec(&Stored { version: FILE_VERSION, model: MODEL_ID.into(), takes: self.takes.clone() })?;
        let tmp = p.with_extension("tmp");
        std::fs::write(&tmp, crate::mcp::vault::protect(&plain)?)?;
        std::fs::rename(&tmp, p)?;
        Ok(())
    }
    pub fn load() -> Result<Print> {
        Self::load_at(&Self::path())
    }
    pub fn load_at(p: &Path) -> Result<Print> {
        let plain = crate::mcp::vault::unprotect(&std::fs::read(p)?).map_err(|_| anyhow!("the saved voice can't be read"))?;
        let s: Stored = serde_json::from_slice(&plain)?;
        if s.version != FILE_VERSION || s.model != MODEL_ID {
            bail!("the saved voice is from another version");
        }
        if s.takes.len() < MIN_TAKES || s.takes.iter().any(|t| t.len() != DIM || t.iter().any(|x| !x.is_finite()) || t.iter().all(|x| *x == 0.0)) {
            bail!("the saved voice is damaged");
        }
        Ok(Print { takes: s.takes })
    }
    /// Forget the voice: the file is removed.
    pub fn forget() -> Result<()> {
        Self::forget_at(&Self::path())
    }
    pub fn forget_at(p: &Path) -> Result<()> {
        match std::fs::remove_file(p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }
}

// ---------------------------------------------------------------- is it the same person

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    Me,
    Unsure,
    NotMe,
}

/// The score a sentence must reach.
pub fn bar(print: &Print, strictness: &str) -> f32 {
    let base = (print.self_score() - 0.25).clamp(0.35, 0.50);
    match strictness {
        "relaxed" => base - 0.07,
        "strict" => base + 0.07,
        _ => base,
    }
}

/// Very little speech gives a lower score, so it is asked for a little less.
pub fn bar_for(secs: f32, bar: f32) -> f32 {
    if secs < 1.0 {
        bar - 0.05
    } else {
        bar
    }
}

pub fn judge(score: f32, secs: f32, bar: f32) -> Who {
    let need = bar_for(secs, bar);
    if score >= need {
        Who::Me
    } else if score >= need - 0.12 {
        Who::Unsure
    } else {
        Who::NotMe
    }
}

/// Sure enough to allow something: more is asked, and short speech gets no discount.
pub fn sure(score: f32, bar: f32) -> bool {
    score >= bar + 0.05
}

#[cfg(test)]
#[path = "voiceid_tests.rs"]
pub(crate) mod tests;
