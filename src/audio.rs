//! Microphone capture -> 16 kHz mono 16-bit WAV bytes.
//! With `mic_preroll` the stream stays open and only a ~1.5 s ring buffer is kept in memory;
//! nothing is stored or sent unless a Recorder is active (push-to-talk held).

use anyhow::{anyhow, Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Sample, SampleFormat};
use std::io::Cursor;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

const TARGET_RATE: u32 = 16_000;
const RING_SECS: f32 = 1.5;
const PREROLL_SECS: f32 = 0.3;
const TAIL_MS: u64 = 250;
const SILENCE_MARGIN_S: f32 = 0.2;

struct Buf {
    samples: Vec<f32>, // mono at `rate`
    base: u64,         // absolute index of samples[0]
    recording: bool,
}

struct EngShared {
    buf: Mutex<Buf>,
    rate: u32,
    level: AtomicU32,
    failed: AtomicBool,
    /// harmless stream hiccups (xruns and the like); the recording goes on
    glitches: AtomicU32,
    name: String,
}

/// What a stream error means for the recording.
#[derive(Debug, PartialEq, Clone, Copy)]
pub(crate) enum Sev {
    /// a data discontinuity or a refused priority boost: keep recording
    Glitch,
    /// the stream is gone: reopen it
    Fatal,
}

pub(crate) fn severity(kind: cpal::ErrorKind) -> Sev {
    use cpal::ErrorKind as K;
    match kind {
        K::Xrun | K::RealtimeDenied | K::DeviceChanged => Sev::Glitch,
        _ => Sev::Fatal,
    }
}

/// Count a stream error; only one that really ends the stream sets `failed`.
fn note_error(sh: &EngShared, kind: cpal::ErrorKind) -> Sev {
    let s = severity(kind);
    match s {
        Sev::Glitch => {
            sh.glitches.fetch_add(1, Ordering::SeqCst);
        }
        Sev::Fatal => sh.failed.store(true, Ordering::SeqCst),
    }
    s
}

struct Engine {
    shared: Arc<EngShared>,
    device: String,
    stop_tx: mpsc::Sender<()>,
}

fn engine_slot() -> &'static Mutex<Option<Engine>> {
    static E: std::sync::OnceLock<Mutex<Option<Engine>>> = std::sync::OnceLock::new();
    E.get_or_init(|| Mutex::new(None))
}

pub struct Recorder {
    cur: Mutex<Cur>,
    keep_open: bool,
    device: String,
    started: std::time::Instant,
}

/// The stream being recorded from now, and the sound kept from streams that died earlier in the same recording.
struct Cur {
    shared: Arc<EngShared>,
    start_abs: u64,
    /// earlier sound at 16 kHz mono
    earlier: Vec<f32>,
    /// glitches counted on streams already replaced
    glitches: u32,
    reopened: u32,
    /// the stream died and could not be opened again
    dead: bool,
}

/// The facts of one recording, with no spoken words in them.
#[derive(Debug, Clone)]
pub struct Stats {
    pub held_s: f32,
    pub recorded_s: f32,
    pub peak_db: f32,
    pub glitches: u32,
    pub reopened: u32,
    pub mic: String,
}

impl Stats {
    pub fn line(&self) -> String {
        let far_less = self.held_s >= 1.0 && self.recorded_s < self.held_s * 0.6;
        format!(
            "mic: key held {:.1}s, recorded {:.1}s, loudest {:.0} dB, {} glitch(es), {} reopen(s), microphone '{}'{}",
            self.held_s,
            self.recorded_s,
            self.peak_db,
            self.glitches,
            self.reopened,
            self.mic,
            if far_less { " - FAR LESS WAS RECORDED THAN THE KEY WAS HELD" } else { "" }
        )
    }
}

fn peak_db(s: &[f32]) -> f32 {
    let p = s.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    if p <= 0.0 { -99.0 } else { 20.0 * p.log10() }
}

pub fn input_devices() -> Vec<String> {
    let host = cpal::default_host();
    match host.input_devices() {
        Ok(it) => it.filter_map(|d| d.description().ok().map(|x| x.name().to_string())).collect(),
        Err(_) => Vec::new(),
    }
}

fn push_mono<T: Sample>(data: &[T], channels: usize, sh: &EngShared, conv: impl Fn(T) -> f32) {
    let ch = channels.max(1);
    let mut b = sh.buf.lock().unwrap();
    let mut acc = 0.0f32;
    let mut n = 0usize;
    for frame in data.chunks(ch) {
        let sum: f32 = frame.iter().map(|s| conv(*s)).sum();
        let m = sum / frame.len() as f32;
        acc += m * m;
        n += 1;
        b.samples.push(m);
    }
    if !b.recording {
        let cap = (sh.rate as f32 * RING_SECS) as usize;
        if b.samples.len() > cap {
            let excess = b.samples.len() - cap;
            b.samples.drain(..excess);
            b.base += excess as u64;
        }
    }
    drop(b);
    if n > 0 {
        sh.level.store(((acc / n as f32).sqrt()).to_bits(), Ordering::Relaxed);
    }
}

fn open_engine(device_name: &str) -> Result<Engine> {
    let (ready_tx, ready_rx) = mpsc::channel::<Result<Arc<EngShared>, String>>();
    let (stop_tx, stop_rx) = mpsc::channel::<()>();
    let dev = device_name.to_string();
    std::thread::Builder::new()
        .name("brian-mic".into())
        .spawn(move || {
            let built = (|| -> Result<(cpal::Stream, Arc<EngShared>)> {
                let host = cpal::default_host();
                let device = if dev.trim().is_empty() {
                    host.default_input_device().ok_or_else(|| anyhow!("no default microphone found"))?
                } else {
                    host.input_devices()?
                        .find(|d| d.description().map(|x| x.name() == dev).unwrap_or(false))
                        .or_else(|| host.default_input_device())
                        .ok_or_else(|| anyhow!("microphone '{dev}' not found"))?
                };
                let cfg = device.default_input_config().context("reading mic config")?;
                let rate = cfg.sample_rate();
                let channels = cfg.channels() as usize;
                let fmt = cfg.sample_format();
                let stream_cfg: cpal::StreamConfig = cfg.into();
                let mic_name = device.description().map(|x| x.name().to_string()).unwrap_or_default();
                let sh = Arc::new(EngShared {
                    buf: Mutex::new(Buf { samples: Vec::with_capacity(rate as usize * 4), base: 0, recording: false }),
                    rate,
                    level: AtomicU32::new(0),
                    failed: AtomicBool::new(false),
                    glitches: AtomicU32::new(0),
                    name: mic_name,
                });
                let (s1, f1) = (sh.clone(), sh.clone());
                let err_fn = move |e: cpal::Error| {
                    if note_error(&f1, e.kind()) == Sev::Fatal {
                        eprintln!("audio stream error: {e}");
                    }
                };
                let stream = match fmt {
                    SampleFormat::F32 => device.build_input_stream(stream_cfg.clone(), move |d: &[f32], _| push_mono(d, channels, &s1, |x| x), err_fn, None)?,
                    SampleFormat::I16 => device.build_input_stream(stream_cfg.clone(), move |d: &[i16], _| push_mono(d, channels, &s1, |x| x as f32 / 32768.0), err_fn, None)?,
                    SampleFormat::U16 => device.build_input_stream(stream_cfg.clone(), move |d: &[u16], _| push_mono(d, channels, &s1, |x| (x as f32 - 32768.0) / 32768.0), err_fn, None)?,
                    other => return Err(anyhow!("unsupported sample format {other:?}")),
                };
                stream.play().context("starting mic stream")?;
                Ok((stream, sh))
            })();
            match built {
                Ok((stream, sh)) => {
                    let _ = ready_tx.send(Ok(sh.clone()));
                    // keep the stream alive on this thread until told to stop (or it fails)
                    loop {
                        match stop_rx.recv_timeout(Duration::from_millis(500)) {
                            Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                            Err(mpsc::RecvTimeoutError::Timeout) => {
                                if sh.failed.load(Ordering::SeqCst) {
                                    break;
                                }
                            }
                        }
                    }
                    drop(stream);
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(format!("{e}")));
                }
            }
        })?;
    let shared = ready_rx.recv_timeout(Duration::from_secs(10)).map_err(|_| anyhow!("microphone did not start"))?.map_err(|e| anyhow!(e))?;
    Ok(Engine { shared, device: device_name.to_string(), stop_tx })
}

fn shutdown_engine() {
    if let Some(e) = engine_slot().lock().unwrap().take() {
        let _ = e.stop_tx.send(());
    }
}

/// Open the mic ring buffer at app start when `mic_preroll` is on.
pub fn warm_start(device_name: &str, preroll: bool) {
    if !preroll {
        return;
    }
    let mut slot = engine_slot().lock().unwrap();
    if slot.is_none() {
        match open_engine(device_name) {
            Ok(e) => *slot = Some(e),
            Err(e) => eprintln!("mic pre-roll unavailable: {e}"),
        }
    }
}

impl Recorder {
    pub fn start(device_name: &str) -> Result<Recorder> {
        let keep_cfg = crate::settings::Settings::load().mic_preroll;
        // pre-roll that overlaps Brian's own voice is left out, so it never records itself
        let preroll = keep_cfg && !crate::tts::speaking_within(crate::tts::TAIL_MS);
        let mut slot = engine_slot().lock().unwrap();
        let reopen = match slot.as_ref() {
            Some(e) => e.shared.failed.load(Ordering::SeqCst) || (e.device != device_name && !device_name.is_empty()),
            None => true,
        };
        if reopen {
            if let Some(e) = slot.take() {
                let _ = e.stop_tx.send(());
            }
            *slot = Some(open_engine(device_name)?);
        }
        let mut cur = Cur { shared: slot.as_ref().unwrap().shared.clone(), start_abs: 0, earlier: Vec::new(), glitches: 0, reopened: 0, dead: false };
        drop(slot);
        let shared = cur.shared.clone();
        let mut b = shared.buf.lock().unwrap();
        let pre = if preroll { (shared.rate as f32 * PREROLL_SECS) as usize } else { 0 };
        let total = b.base + b.samples.len() as u64;
        cur.start_abs = (total.saturating_sub(pre as u64)).max(b.base);
        b.recording = true;
        drop(b);
        Ok(Recorder { cur: Mutex::new(cur), keep_open: keep_cfg, device: device_name.to_string(), started: std::time::Instant::now() })
    }

    /// The stream died while the key is held: keep what was heard, open it again and carry on in the same recording.
    fn heal(&self) {
        let mut c = self.cur.lock().unwrap();
        if c.dead || !c.shared.failed.load(Ordering::SeqCst) {
            return;
        }
        {
            let mut b = c.shared.buf.lock().unwrap();
            let from = (c.start_abs.saturating_sub(b.base)) as usize;
            let part = b.samples[from.min(b.samples.len())..].to_vec();
            b.recording = false;
            let rate = c.shared.rate;
            drop(b);
            let r = resample(&part, rate, TARGET_RATE);
            c.earlier.extend(r);
        }
        let old_glitches = c.shared.glitches.load(Ordering::SeqCst);
        c.glitches += old_glitches;
        shutdown_engine();
        match open_engine(&self.device) {
            Ok(e) => {
                let sh = e.shared.clone();
                *engine_slot().lock().unwrap() = Some(e);
                let mut b = sh.buf.lock().unwrap();
                b.recording = true;
                c.start_abs = b.base + b.samples.len() as u64;
                drop(b);
                c.shared = sh;
                c.reopened += 1;
                crate::runlog::line("microphone stream ended while recording; opened it again and kept the earlier sound");
            }
            Err(e) => {
                c.dead = true;
                crate::runlog::line(&format!("microphone stream ended while recording and could not be opened again: {}", crate::runlog::sanitize(&e.to_string())));
            }
        }
    }

    /// Audio recorded since the last call, at 16 kHz (for the speech-end detector). `cursor` counts device samples.
    pub fn new_audio_16k(&self, cursor: &mut usize) -> Vec<f32> {
        self.heal();
        let c = self.cur.lock().unwrap();
        let b = c.shared.buf.lock().unwrap();
        let mut from = (c.start_abs.saturating_sub(b.base)) as usize + *cursor;
        if from > b.samples.len() {
            // a new stream after a reopen starts with a shorter buffer
            *cursor = 0;
            from = (c.start_abs.saturating_sub(b.base)) as usize;
        }
        if from >= b.samples.len() {
            return Vec::new();
        }
        let part = b.samples[from..].to_vec();
        *cursor += part.len();
        let rate = c.shared.rate;
        drop(b);
        drop(c);
        resample(&part, rate, TARGET_RATE)
    }

    /// Current RMS level (0..1, typically <0.5), updated per audio callback.
    pub fn level(&self) -> f32 {
        self.heal();
        f32::from_bits(self.cur.lock().unwrap().shared.level.load(Ordering::Relaxed))
    }

    pub fn stop(self) -> Result<Vec<u8>> {
        self.stop_with_stats().0
    }

    /// Like `stop`, plus the facts of the recording.
    pub fn stop_with_stats(self) -> (Result<Vec<u8>>, Stats) {
        let (r, stats) = self.stop_quiet();
        crate::runlog::line(&stats.line());
        (r, stats)
    }

    /// As `stop_with_stats`, writing nothing about it into the log (the setup's microphone test).
    pub fn stop_quiet(self) -> (Result<Vec<u8>>, Stats) {
        let held = self.started.elapsed().as_secs_f32();
        std::thread::sleep(Duration::from_millis(TAIL_MS)); // don't clip the last word
        self.heal();
        let (shared, dead, earlier, glitches0, reopened, mono) = {
            let mut c = self.cur.lock().unwrap();
            let mut b = c.shared.buf.lock().unwrap();
            b.recording = false;
            let from = (c.start_abs.saturating_sub(b.base)) as usize;
            let out = b.samples[from.min(b.samples.len())..].to_vec();
            let keep = (c.shared.rate as f32 * RING_SECS) as usize;
            if b.samples.len() > keep {
                let excess = b.samples.len() - keep;
                b.samples.drain(..excess);
                b.base += excess as u64;
            }
            drop(b);
            (c.shared.clone(), c.dead, std::mem::take(&mut c.earlier), c.glitches, c.reopened, out)
        };
        if !self.keep_open || shared.failed.load(Ordering::SeqCst) {
            shutdown_engine(); // a dead stream is opened again on the next press
        }
        let rate = shared.rate;
        let mut all = earlier;
        all.extend(resample(&mono, rate, TARGET_RATE));
        let stats = Stats {
            held_s: held,
            recorded_s: all.len() as f32 / TARGET_RATE as f32,
            peak_db: peak_db(&all),
            glitches: glitches0 + shared.glitches.load(Ordering::SeqCst),
            reopened,
            mic: shared.name.clone(),
        };
        let r = if dead && all.len() < (TARGET_RATE as f32 * 0.25) as usize {
            Err(anyhow!("The microphone stopped. Please try again."))
        } else {
            Self::finish(all)
        };
        (r, stats)
    }

    /// 16 kHz mono samples to WAV bytes (silence trimmed, level normalised).
    pub(crate) fn finish(mut res: Vec<f32>) -> Result<Vec<u8>> {
        let prep_t = std::time::Instant::now();
        let secs = res.len() as f32 / TARGET_RATE as f32;
        if secs < 0.25 {
            return Err(anyhow!("recording too short ({secs:.2}s); hold the key while speaking"));
        }
        trim_silence(&mut res);
        if res.len() < (TARGET_RATE as f32 * 0.25) as usize {
            return Err(anyhow!("Didn't catch that (no speech detected)"));
        }
        normalize(&mut res);
        let spec = hound::WavSpec { channels: 1, sample_rate: TARGET_RATE, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut cursor = Cursor::new(Vec::<u8>::new());
        {
            let mut w = hound::WavWriter::new(&mut cursor, spec)?;
            for s in res {
                w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16)?;
            }
            w.finalize()?;
        }
        LAST_PREP_MS.store(prep_t.elapsed().as_millis() as u64, Ordering::Relaxed);
        Ok(cursor.into_inner())
    }
}

/// A microphone stream of its own for listening without the key: only the last second and a half is ever in memory,
/// and it does not disturb the talk key's recordings.
/// How loud the hands-free stream is right now (RMS), as f32 bits. One number for the bubble; no sound is kept.
static STREAM_LEVEL: AtomicU32 = AtomicU32::new(0);

pub fn listening_level() -> f32 {
    f32::from_bits(STREAM_LEVEL.load(Ordering::Relaxed))
}

pub struct Stream16k {
    engine: Engine,
    cursor: u64,
    resampler: Chunked,
}

impl Stream16k {
    pub fn open(device_name: &str) -> Result<Stream16k> {
        let engine = open_engine(device_name)?;
        let resampler = Chunked::new(engine.shared.rate);
        Ok(Stream16k { engine, cursor: 0, resampler })
    }
    /// The sound since the last call, at 16 kHz; None when the stream has failed.
    pub fn read(&mut self) -> Option<Vec<f32>> {
        if self.engine.shared.failed.load(Ordering::SeqCst) {
            STREAM_LEVEL.store(0, Ordering::Relaxed);
            return None;
        }
        STREAM_LEVEL.store(self.engine.shared.level.load(Ordering::Relaxed), Ordering::Relaxed);
        let b = self.engine.shared.buf.lock().unwrap();
        let from = (self.cursor.saturating_sub(b.base) as usize).min(b.samples.len());
        let part = b.samples[from..].to_vec();
        self.cursor = b.base + b.samples.len() as u64;
        drop(b);
        Some(self.resampler.push(&part))
    }
}

impl Drop for Stream16k {
    fn drop(&mut self) {
        STREAM_LEVEL.store(0, Ordering::Relaxed);
        let _ = self.engine.stop_tx.send(());
    }
}

/// Resampling to 16 kHz piece by piece, with enough neighbouring sound that the joins do not click.
struct Chunked {
    rate: u32,
    context: usize,
    step: usize,
    buf: Vec<f32>,
}

impl Chunked {
    fn new(rate: u32) -> Chunked {
        let step = (rate / gcd(rate, TARGET_RATE)).max(1) as usize;
        let context = step * 64usize.div_ceil(step);
        Chunked { rate, context, step, buf: vec![0.0; context] }
    }
    fn push(&mut self, new: &[f32]) -> Vec<f32> {
        self.buf.extend_from_slice(new);
        let n = self.buf.len().saturating_sub(2 * self.context) / self.step * self.step;
        if n == 0 {
            return Vec::new();
        }
        let out = resample(&self.buf[..self.context * 2 + n], self.rate, TARGET_RATE);
        let at = |x: usize| x * TARGET_RATE as usize / self.rate as usize;
        let part = out[at(self.context)..at(self.context) + at(n)].to_vec();
        self.buf.drain(..n);
        part
    }
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// Anti-aliased polyphase resampler: windowed-sinc (Hann) kernels precomputed per output phase.
pub(crate) fn resample(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || input.is_empty() {
        return input.to_vec();
    }
    let g = gcd(from, to);
    let l = (to / g) as usize; // phases
    let m = (from / g) as usize; // input step per output (in 1/l units)
    let scale = (to as f64 / from as f64).min(1.0) * 0.97; // cutoff just below the new Nyquist
    let radius = (12.0 / scale).ceil() as i64;
    let taps = (2 * radius) as usize;
    let mut ker = vec![0f32; l * taps];
    for p in 0..l {
        let frac = p as f64 / l as f64;
        let mut row = vec![0f64; taps];
        let mut sum = 0.0;
        for (j, r) in row.iter_mut().enumerate() {
            let k = j as i64 - radius + 1;
            let t = k as f64 - frac;
            let x = std::f64::consts::PI * scale * t;
            let sinc = if x.abs() < 1e-9 { 1.0 } else { x.sin() / x };
            let win = 0.5 * (1.0 + (std::f64::consts::PI * t / radius as f64).cos());
            *r = sinc * win;
            sum += *r;
        }
        for (j, r) in row.iter().enumerate() {
            ker[p * taps + j] = (*r / sum) as f32;
        }
    }
    let r = radius as usize;
    let mut padded = vec![0f32; input.len() + 2 * r + 2];
    padded[r..r + input.len()].copy_from_slice(input);
    let out_len = input.len() * l / m;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let num = i * m;
        let (n0, p) = (num / l, num % l);
        let seg = &padded[n0 + 1..n0 + 1 + taps];
        let k = &ker[p * taps..(p + 1) * taps];
        let mut acc = 0f32;
        for (a, b) in seg.iter().zip(k) {
            acc += a * b;
        }
        out.push(acc);
    }
    out
}

pub static LAST_PREP_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Trim leading/trailing silence, keeping 200 ms of margin.
fn trim_silence(s: &mut Vec<f32>) {
    let frame = (TARGET_RATE / 100) as usize; // 10 ms
    if s.len() < frame * 4 {
        return;
    }
    let rms: Vec<f32> = s.chunks(frame).map(|c| (c.iter().map(|x| x * x).sum::<f32>() / c.len() as f32).sqrt()).collect();
    let peak = rms.iter().cloned().fold(0.0f32, f32::max);
    let thr = (peak * 0.08).max(0.004);
    let first = rms.iter().position(|r| *r > thr);
    let last = rms.iter().rposition(|r| *r > thr);
    match (first, last) {
        (Some(f), Some(l)) => {
            let margin = (SILENCE_MARGIN_S * 100.0) as usize; // frames
            let a = f.saturating_sub(margin) * frame;
            let b = (((l + 1 + margin) * frame).min(s.len())).max(a);
            *s = s[a..b].to_vec();
        }
        _ => s.clear(),
    }
}

/// Peak-normalize to about -3 dBFS when quieter (gain capped at 20x).
fn normalize(s: &mut [f32]) {
    let peak = s.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    let target = 10f32.powf(-3.0 / 20.0);
    if peak > 1e-6 && peak < target {
        let g = (target / peak).min(20.0);
        for x in s.iter_mut() {
            *x *= g;
        }
    }
}

#[cfg(test)]
mod stream_tests {
    use super::*;

    fn fake(rate: u32, samples: Vec<f32>) -> Arc<EngShared> {
        Arc::new(EngShared {
            buf: Mutex::new(Buf { samples, base: 0, recording: true }),
            rate,
            level: AtomicU32::new(0),
            failed: AtomicBool::new(false),
            glitches: AtomicU32::new(0),
            name: "Test mic".into(),
        })
    }

    #[test]
    fn resampling_in_pieces_is_the_same_as_in_one() {
        for rate in [48_000u32, 44_100, 16_000] {
            let x: Vec<f32> = (0..rate as usize).map(|i| 0.4 * (i as f32 * 0.05).sin()).collect();
            let whole = resample(&x, rate, TARGET_RATE);
            let mut c = Chunked::new(rate);
            let pieces: Vec<f32> = x.chunks(1234).flat_map(|p| c.push(p)).collect();
            assert!(pieces.len() > 15_000, "{rate}: {}", pieces.len());
            for (i, v) in pieces.iter().enumerate().skip(200) {
                assert!((v - whole[i]).abs() < 0.01, "{rate} at {i}: {v} {}", whole[i]);
            }
        }
    }

    #[test]
    fn an_xrun_or_refused_priority_does_not_stop_a_recording() {
        let sh = fake(16_000, vec![]);
        assert_eq!(note_error(&sh, cpal::ErrorKind::Xrun), Sev::Glitch);
        assert_eq!(note_error(&sh, cpal::ErrorKind::RealtimeDenied), Sev::Glitch);
        assert!(!sh.failed.load(Ordering::SeqCst));
        assert_eq!(sh.glitches.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_real_device_error_ends_the_stream() {
        let sh = fake(16_000, vec![]);
        assert_eq!(note_error(&sh, cpal::ErrorKind::DeviceNotAvailable), Sev::Fatal);
        assert!(sh.failed.load(Ordering::SeqCst));
        assert_eq!(severity(cpal::ErrorKind::StreamInvalidated), Sev::Fatal);
        assert_eq!(severity(cpal::ErrorKind::BackendError), Sev::Fatal);
    }

    fn rec_with(earlier: Vec<f32>, now: Vec<f32>, dead: bool) -> Recorder {
        let shared = fake(16_000, now);
        Recorder {
            cur: Mutex::new(Cur { shared, start_abs: 0, earlier, glitches: 3, reopened: 1, dead }),
            keep_open: true,
            device: String::new(),
            started: std::time::Instant::now(),
        }
    }

    fn tone(secs: f32) -> Vec<f32> {
        (0..(16_000.0 * secs) as usize).map(|i| 0.3 * (i as f32 * 0.2).sin()).collect()
    }

    #[test]
    fn a_reopened_stream_keeps_the_earlier_sound() {
        let rec = rec_with(tone(1.0), tone(0.5), false);
        let (r, st) = rec.stop_with_stats();
        assert!(r.is_ok(), "{:?}", r.err());
        assert!(st.recorded_s > 1.4 && st.recorded_s < 1.6, "recorded {}", st.recorded_s);
        assert_eq!((st.glitches, st.reopened), (3, 1));
    }

    #[test]
    fn a_stream_that_could_not_be_reopened_says_so() {
        let rec = rec_with(vec![], vec![], true);
        let (r, _) = rec.stop_with_stats();
        assert_eq!(r.unwrap_err().to_string(), "The microphone stopped. Please try again.");
    }

    #[test]
    fn the_stats_line_has_no_words_and_flags_a_short_recording() {
        let st = Stats { held_s: 5.0, recorded_s: 0.4, peak_db: -28.0, glitches: 1, reopened: 0, mic: "Realtek".into() };
        let l = st.line();
        assert!(l.contains("held 5.0s") && l.contains("recorded 0.4s") && l.contains("-28 dB") && l.contains("FAR LESS"));
        let ok = Stats { recorded_s: 4.8, ..st };
        assert!(!ok.line().contains("FAR LESS"));
    }
}
