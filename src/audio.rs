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
    shared: Arc<EngShared>,
    start_abs: u64,
    keep_open: bool,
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
                let sh = Arc::new(EngShared {
                    buf: Mutex::new(Buf { samples: Vec::with_capacity(rate as usize * 4), base: 0, recording: false }),
                    rate,
                    level: AtomicU32::new(0),
                    failed: AtomicBool::new(false),
                });
                let (s1, f1) = (sh.clone(), sh.clone());
                let err_fn = move |e| {
                    eprintln!("audio stream error: {e}");
                    f1.failed.store(true, Ordering::SeqCst);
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
        // pre-roll that overlaps Brian's own speech is discarded so it never records itself
        let preroll = keep_cfg && !crate::tts::speaking_within(700);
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
        let shared = slot.as_ref().unwrap().shared.clone();
        drop(slot);
        let mut b = shared.buf.lock().unwrap();
        let pre = if preroll { (shared.rate as f32 * PREROLL_SECS) as usize } else { 0 };
        let total = b.base + b.samples.len() as u64;
        let start_abs = (total.saturating_sub(pre as u64)).max(b.base);
        b.recording = true;
        drop(b);
        Ok(Recorder { shared, start_abs, keep_open: keep_cfg })
    }

    /// Audio recorded since the last call, at 16 kHz (for the speech-end detector). `cursor` counts device samples.
    pub fn new_audio_16k(&self, cursor: &mut usize) -> Vec<f32> {
        let b = self.shared.buf.lock().unwrap();
        let from = (self.start_abs.saturating_sub(b.base)) as usize + *cursor;
        if from >= b.samples.len() {
            return Vec::new();
        }
        let part = b.samples[from..].to_vec();
        *cursor += part.len();
        drop(b);
        resample(&part, self.shared.rate, TARGET_RATE)
    }

    /// Current RMS level (0..1, typically <0.5), updated per audio callback.
    pub fn level(&self) -> f32 {
        f32::from_bits(self.shared.level.load(Ordering::Relaxed))
    }

    pub fn stop(self) -> Result<Vec<u8>> {
        std::thread::sleep(Duration::from_millis(TAIL_MS)); // don't clip the last word
        let mono = {
            let mut b = self.shared.buf.lock().unwrap();
            b.recording = false;
            let from = (self.start_abs - b.base) as usize;
            let out = b.samples[from.min(b.samples.len())..].to_vec();
            let keep = (self.shared.rate as f32 * RING_SECS) as usize;
            if b.samples.len() > keep {
                let excess = b.samples.len() - keep;
                b.samples.drain(..excess);
                b.base += excess as u64;
            }
            out
        };
        if !self.keep_open {
            shutdown_engine();
        }
        if self.shared.failed.load(Ordering::SeqCst) {
            shutdown_engine(); // reopen on next press
        }
        let prep_t = std::time::Instant::now();
        let rate = self.shared.rate;
        let secs = mono.len() as f32 / rate as f32;
        if secs < 0.25 {
            return Err(anyhow!("recording too short ({secs:.2}s); hold the key while speaking"));
        }
        let mut res = resample(&mono, rate, TARGET_RATE);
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
