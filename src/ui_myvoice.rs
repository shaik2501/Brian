//! Settings > Voice, "Your voice": getting the voice check, teaching Brian the voice, forgetting it. The drawing is in
//! settings_voice.rs. The recordings exist only in memory, are never transcribed or logged, and are dropped as soon as
//! their numbers have been worked out.
use super::*;
use crate::settings_voice::{MyAct, TeachStep, YourVoice};
use crate::setup::{self, Component};
use crate::voiceid::{self, Print, VoiceId, SENTENCES};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};

/// Silence before each sentence; also long enough for the last recording to let go of the microphone.
const BEAT: Duration = Duration::from_millis(900);
/// Quiet that ends a sentence (the last one has short pauses).
const QUIET_MS: u32 = 900;
const LONGEST: Duration = Duration::from_secs(15);
/// How often one sentence or another may be asked for again because it sounded different.
const ROUNDS: usize = 3;
/// A level (0 to 1) above this is a voice, not the room.
const HEARD: f32 = 0.15;

/// One sentence being recorded. Dropping it lets go of the microphone.
pub(super) trait Take {
    /// The 16 kHz sound since the last call.
    fn heard(&mut self) -> Vec<f32>;
    /// The whole sentence.
    fn all(&mut self) -> Vec<f32>;
}

/// Says when the speaker has stopped.
pub(super) trait Ears {
    fn push(&mut self, sound: &[f32]);
    fn ended(&self, quiet_ms: u32) -> bool;
}

/// Why a take gave no numbers: say it again, or give up.
pub(super) enum Bad {
    Again(String),
    Stop(String),
}

pub(super) type Embed = Arc<dyn Fn(Vec<f32>) -> Result<Vec<f32>, Bad> + Send + Sync>;

/// Everything outside this screen; tests put their own in its place.
pub(super) struct Backend {
    pub ready: fn() -> bool,
    pub missing: fn() -> Vec<&'static Component>,
    pub tools: fn(&Settings) -> std::path::PathBuf,
    pub local_http: bool,
    pub exists: fn() -> bool,
    pub open_mic: fn(&str) -> Result<Box<dyn Take>, String>,
    pub ears: fn() -> Option<Box<dyn Ears>>,
    pub embedder: fn() -> Embed,
    pub print: fn(Vec<Vec<f32>>) -> Result<Print, usize>,
    pub save: fn(&Print) -> Result<(), String>,
    pub forget: fn() -> Result<(), String>,
}

struct Mic {
    rec: Option<Recorder>,
    cursor: usize,
}

impl Take for Mic {
    fn heard(&mut self) -> Vec<f32> {
        self.rec.as_ref().map_or_else(Vec::new, |r| r.new_audio_16k(&mut self.cursor))
    }
    fn all(&mut self) -> Vec<f32> {
        self.rec.as_ref().map_or_else(Vec::new, |r| r.new_audio_16k(&mut 0))
    }
}

impl Drop for Mic {
    fn drop(&mut self) {
        // stopping waits a moment for the last word: not on the window's thread. Nothing is kept or logged.
        if let Some(r) = self.rec.take() {
            std::thread::spawn(move || drop(r.stop_quiet()));
        }
    }
}

/// A test instance never opens the real microphone: `mic.wav` next to the program stands in for it.
struct FileMic(Vec<f32>);

impl Take for FileMic {
    fn heard(&mut self) -> Vec<f32> {
        Vec::new()
    }
    fn all(&mut self) -> Vec<f32> {
        std::mem::take(&mut self.0)
    }
}

fn open_mic(device: &str) -> Result<Box<dyn Take>, String> {
    if std::env::var("BRIAN_TEST_INSTANCE").ok().and_then(|s| crate::single::test_suffix(&s)).is_some() {
        let path = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join("mic.wav"))).unwrap_or_default();
        let samples = hound::WavReader::open(path).map(|mut r| r.samples::<i16>().filter_map(Result::ok).map(|s| s as f32 / 32768.0).collect()).unwrap_or_default();
        return Ok(Box::new(FileMic(samples)));
    }
    match Recorder::start(device) {
        Ok(r) => Ok(Box::new(Mic { rec: Some(r), cursor: 0 })),
        Err(_) => Err("The microphone could not be opened. Pick another one above and try again.".into()),
    }
}

impl Ears for crate::vad::EndDetector {
    fn push(&mut self, sound: &[f32]) {
        crate::vad::EndDetector::push(self, sound)
    }
    fn ended(&self, quiet_ms: u32) -> bool {
        crate::vad::EndDetector::ended(self, quiet_ms)
    }
}

fn embedder() -> Embed {
    // loaded at the first sentence, gone when the teaching ends
    let model: Mutex<Option<VoiceId>> = Mutex::new(None);
    Arc::new(move |samples| {
        voiceid::take_ok(&samples).map_err(|w| Bad::Again(w.to_string()))?;
        // trimmed and levelled exactly as nonstop listening does it, so the scores can be compared
        let wav = Recorder::finish(samples).map_err(|e| Bad::Again(e.to_string()))?;
        let mut model = model.lock().unwrap_or_else(|e| e.into_inner());
        if model.is_none() {
            *model = Some(VoiceId::load().map_err(|e| Bad::Stop(format!("The voice check could not start: {e}")))?);
        }
        let Some(m) = model.as_mut() else { return Err(Bad::Stop("The voice check could not start.".into())) };
        m.from_wav(&wav).map_err(|e| Bad::Again(e.to_string()))
    })
}

impl Default for Backend {
    fn default() -> Self {
        Backend {
            ready: voiceid::model_ready,
            missing: || {
                let mut v = Vec::new();
                if !voiceid::model_path().is_file() {
                    v.push(setup::component("speaker"));
                }
                if !crate::vad::runtime_present() {
                    v.push(setup::component("onnxruntime"));
                }
                v
            },
            tools: setup::tools_dir,
            local_http: false,
            exists: Print::exists,
            open_mic,
            ears: || crate::vad::EndDetector::new().ok().map(|d| Box::new(d) as Box<dyn Ears>),
            embedder,
            print: Print::from_takes,
            save: |p| p.save().map_err(|e| format!("Your voice could not be saved: {e}")),
            forget: || Print::forget().map_err(|e| format!("Your voice could not be removed: {e}")),
        }
    }
}

struct Download {
    cancel: Arc<AtomicBool>,
    /// (what, bytes done, bytes in all, unpacking)
    state: Arc<Mutex<(&'static str, u64, u64, bool)>>,
    end: Receiver<Result<(), String>>,
}

enum Phase {
    Beat(Instant),
    Listening { take: Box<dyn Take>, ears: Option<Box<dyn Ears>>, since: Instant },
    Checking(Receiver<Result<Vec<f32>, Bad>>),
}

struct Teaching {
    mic: String,
    takes: [Option<Vec<f32>>; SENTENCES.len()],
    at: usize,
    phase: Phase,
    embed: Embed,
    rounds: usize,
    level: f32,
    note: Option<String>,
    has_ears: bool,
}

#[derive(Default)]
pub(super) struct MyVoice {
    pub(super) backend: Backend,
    teaching: Option<Teaching>,
    download: Option<Download>,
    error: Option<String>,
    asking_forget: bool,
    just_saved: bool,
}

impl MyVoice {
    pub(super) fn teaching(&self) -> bool {
        self.teaching.is_some()
    }

    /// The microphone is open for a sentence right now.
    pub(super) fn recording(&self) -> bool {
        matches!(self.teaching, Some(Teaching { phase: Phase::Listening { .. }, .. }))
    }

    pub(super) fn downloading(&self) -> bool {
        self.download.is_some()
    }

    /// Stop teaching: every recording and number is dropped; a voice saved before stays.
    pub(super) fn cancel(&mut self) {
        self.teaching = None;
    }

    /// Another page was opened: questions and messages of the last visit are over.
    pub(super) fn leave(&mut self) {
        self.cancel();
        self.asking_forget = false;
        self.just_saved = false;
        self.error = None;
    }

    pub(super) fn view(&self) -> YourVoice {
        if let Some(t) = &self.teaching {
            let step = match t.phase {
                Phase::Beat(_) => TeachStep::Ready,
                Phase::Listening { .. } => TeachStep::Listening,
                Phase::Checking(_) => TeachStep::Checking,
            };
            return YourVoice::Teaching { number: t.at + 1, sentence: SENTENCES[t.at], step, level: t.level, heard: t.level > HEARD, note: t.note.clone(), done_button: !t.has_ears };
        }
        let error = self.error.clone();
        if self.download.is_some() || !(self.backend.ready)() {
            let progress = self.download.as_ref().map(|d| {
                let (name, done, total, unpacking) = *d.state.lock().unwrap_or_else(|e| e.into_inner());
                let mb = |n: u64| (n + 500_000) / 1_000_000;
                let frac = if total > 0 { (done as f32 / total as f32).clamp(0.0, 1.0) } else { 0.0 };
                let text = if unpacking { format!("Unpacking {name}") } else { format!("{name}: {} of {} MB", mb(done), mb(total)) };
                (frac, text, !unpacking)
            });
            let runtime = (self.backend.missing)().iter().any(|c| c.id == "onnxruntime");
            return YourVoice::Missing { runtime, progress, error };
        }
        if !(self.backend.exists)() {
            return YourVoice::NotTaught { error };
        }
        YourVoice::Saved { asking_forget: self.asking_forget, just_saved: self.just_saved, error }
    }

    /// A button was pressed. `blocked` says why teaching cannot start now. True: `edit` changed and must be saved.
    pub(super) fn act(&mut self, a: MyAct, edit: &mut Settings, blocked: Option<&str>, now: Instant, ctx: &egui::Context) -> bool {
        match a {
            MyAct::Download => self.start_download(edit, ctx),
            MyAct::CancelDownload => {
                if let Some(d) = &self.download {
                    d.cancel.store(true, Ordering::SeqCst);
                }
            }
            MyAct::Teach => {
                if self.teaching.is_some() || !(self.backend.ready)() {
                    return false;
                }
                self.error = blocked.map(str::to_string);
                self.asking_forget = false;
                self.just_saved = false;
                if blocked.is_none() {
                    self.teaching = Some(Teaching {
                        mic: edit.mic_device.clone(),
                        takes: Default::default(),
                        at: 0,
                        phase: Phase::Beat(now + BEAT),
                        embed: (self.backend.embedder)(),
                        rounds: 0,
                        level: 0.0,
                        note: None,
                        has_ears: (self.backend.ears)().is_some(),
                    });
                }
            }
            MyAct::Done => {
                if let Some(t) = self.teaching.as_mut() {
                    t.end_sentence(now);
                }
            }
            MyAct::CancelTeach => self.cancel(),
            MyAct::AskForget => {
                self.asking_forget = true;
                self.just_saved = false;
            }
            MyAct::KeepVoice => self.asking_forget = false,
            MyAct::Forget => {
                if !std::mem::take(&mut self.asking_forget) {
                    return false;
                }
                match (self.backend.forget)() {
                    Ok(()) => {
                        voiceid::changed();
                        self.error = None;
                        edit.only_my_voice = false;
                        return true;
                    }
                    Err(e) => self.error = Some(e),
                }
            }
        }
        false
    }

    fn start_download(&mut self, edit: &Settings, ctx: &egui::Context) {
        let list = (self.backend.missing)();
        if self.download.is_some() || list.is_empty() {
            return;
        }
        self.error = None;
        let tools = (self.backend.tools)(edit);
        let total: u64 = list.iter().map(|c| c.size).sum();
        let cancel = Arc::new(AtomicBool::new(false));
        let state = Arc::new(Mutex::new((list[0].name, 0, total, false)));
        let (tx, end) = std::sync::mpsc::channel();
        self.download = Some(Download { cancel: cancel.clone(), state: state.clone(), end });
        let (ctx, local_http) = (ctx.clone(), self.backend.local_http);
        std::thread::spawn(move || {
            let mut before = 0;
            let mut r = Ok(());
            for c in list {
                {
                    let mut d = state.lock().unwrap_or_else(|e| e.into_inner());
                    d.0 = c.name;
                    d.3 = false;
                }
                r = crate::fetch::install(
                    c,
                    &tools,
                    local_http,
                    &cancel,
                    &mut |n| {
                        state.lock().unwrap_or_else(|e| e.into_inner()).1 = before + n;
                        ctx.request_repaint_after(Duration::from_millis(200));
                    },
                    &mut || {
                        state.lock().unwrap_or_else(|e| e.into_inner()).3 = true;
                        ctx.request_repaint();
                    },
                );
                if r.is_err() {
                    break;
                }
                before += c.size;
            }
            let _ = tx.send(match r {
                Ok(()) | Err(crate::fetch::FetchError::Cancelled) => Ok(()),
                Err(e) => Err(e.to_string()),
            });
            ctx.request_repaint();
        });
    }

    /// Move the download and the teaching on. True: the voice was saved, `edit` switched it on and must be saved.
    pub(super) fn tick(&mut self, now: Instant, edit: &mut Settings) -> bool {
        if let Some(r) = self.download.as_ref().map(|d| d.end.try_recv()) {
            if r != Err(TryRecvError::Empty) {
                self.download = None;
                self.error = match r {
                    Ok(r) => r.err(),
                    Err(_) => Some("The download stopped. Try again.".into()),
                };
            }
        }
        let Some(t) = self.teaching.as_mut() else { return false };
        match &mut t.phase {
            Phase::Beat(until) if now >= *until => match (self.backend.open_mic)(&t.mic) {
                Ok(take) => {
                    let ears = if t.has_ears { (self.backend.ears)() } else { None };
                    t.has_ears = ears.is_some();
                    t.phase = Phase::Listening { take, ears, since: now };
                }
                Err(e) => self.stop_with(e),
            },
            Phase::Beat(_) => {}
            Phase::Listening { take, ears, since } => {
                let sound = take.heard();
                if !sound.is_empty() {
                    let rms = (sound.iter().map(|x| x * x).sum::<f32>() / sound.len() as f32).sqrt();
                    t.level = (rms * 10.0).min(1.0);
                }
                let mut over = now.duration_since(*since) >= LONGEST;
                if let Some(e) = ears.as_mut() {
                    e.push(&sound);
                    over |= e.ended(QUIET_MS);
                }
                if over {
                    t.end_sentence(now);
                }
            }
            Phase::Checking(rx) => match rx.try_recv() {
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => self.stop_with("The voice check stopped. Try again.".into()),
                Ok(Err(Bad::Stop(e))) => self.stop_with(e),
                Ok(Err(Bad::Again(words))) => t.again(words, now),
                Ok(Ok(numbers)) => {
                    t.takes[t.at] = Some(numbers);
                    return self.next_sentence(now, edit);
                }
            },
        }
        false
    }

    fn stop_with(&mut self, why: String) {
        self.teaching = None;
        self.error = Some(why);
    }

    /// The next sentence that is still to be said; with all of them there, the voice is saved.
    fn next_sentence(&mut self, now: Instant, edit: &mut Settings) -> bool {
        let Some(t) = self.teaching.as_mut() else { return false };
        t.note = None;
        if let Some(i) = t.takes.iter().position(Option::is_none) {
            t.at = i;
            t.phase = Phase::Beat(now + BEAT);
            return false;
        }
        let takes: Vec<Vec<f32>> = t.takes.iter().flatten().cloned().collect();
        match (self.backend.print)(takes) {
            Err(i) => {
                t.rounds += 1;
                if t.rounds > ROUNDS {
                    self.stop_with("The sentences still sound too different. Try again in a quiet place, close to the microphone.".into());
                    return false;
                }
                t.at = i.min(SENTENCES.len() - 1);
                t.takes[t.at] = None;
                let words = format!("Sentence {} sounded different. Say it once more.", t.at + 1);
                t.again(words, now);
                false
            }
            Ok(print) => match (self.backend.save)(&print) {
                Err(e) => {
                    self.stop_with(e);
                    false
                }
                Ok(()) => {
                    voiceid::changed();
                    self.teaching = None;
                    self.error = None;
                    self.just_saved = true;
                    edit.only_my_voice = true;
                    true
                }
            },
        }
    }
}

impl Teaching {
    fn again(&mut self, words: String, now: Instant) {
        self.note = Some(words);
        self.level = 0.0;
        self.phase = Phase::Beat(now + BEAT);
    }

    /// The sentence is over: let go of the microphone and work out its numbers on another thread.
    fn end_sentence(&mut self, now: Instant) {
        let Phase::Listening { take, ears, .. } = &mut self.phase else { return };
        // the detector heard no speech at all: nothing to check
        if ears.as_ref().is_some_and(|e| !e.ended(0)) {
            self.again("I didn't hear you. Read the sentence out loud.".into(), now);
            return;
        }
        let sound = take.all();
        let (tx, rx) = std::sync::mpsc::channel();
        let embed = self.embed.clone();
        std::thread::spawn(move || drop(tx.send(embed(sound))));
        self.level = 0.0;
        self.phase = Phase::Checking(rx);
    }
}

// ---------------------------------------------------------------- the app's side

/// Why teaching cannot start now.
fn blocked(job: bool, key: bool, mic_test: bool) -> Option<&'static str> {
    if job {
        Some("Brian is working on a task. Stop it or let it finish first.")
    } else if key {
        Some("Let go of the talk key first.")
    } else if mic_test {
        Some("Finish the microphone test first.")
    } else {
        None
    }
}

/// Teaching goes on only while its page is in front of the user and nothing else wants the microphone.
fn must_cancel(on_page: bool, hidden: bool, locked: bool, job: bool) -> bool {
    !on_page || hidden || locked || job
}

impl BrianApp {
    pub(super) fn teaching(&self) -> bool {
        self.my_voice.teaching()
    }

    /// Start or end nonstop listening, which cannot start while the sentences are read.
    pub(super) fn listening_switch(&mut self) {
        if !self.teaching() {
            self.toggle_listening();
        }
    }

    pub(super) fn my_voice_act(&mut self, a: MyAct, ctx: &egui::Context) {
        let job = self.busy || self.agent.is_busy() || self.confirm.is_some() || self.next_command.is_some();
        let why = blocked(job, self.recorder.is_some() || self.key_talk, self.setup.mic_recording());
        if a == MyAct::Teach && why.is_none() {
            // nonstop listening must not hear the sentences, and Brian must be quiet
            self.end_listening("I stopped listening while you teach me your voice.");
            self.stop_voice();
            crate::tts::stop_all();
            self.tap = Default::default();
        }
        if self.my_voice.act(a, &mut self.edit, why, Instant::now(), ctx) {
            self.apply_voice_now();
        }
        ctx.request_repaint();
    }

    pub(super) fn my_voice_tick(&mut self, ctx: &egui::Context) {
        if self.teaching() {
            let on_page = self.page == crate::pages::Page::Settings && self.section == Section::Voice && self.guide.is_none() && !self.setup_showing();
            let hidden = self.window_hidden || ctx.input(|i| i.viewport().minimized == Some(true));
            let mut locked = false;
            if self.teach_looked.elapsed() >= Duration::from_secs(1) {
                self.teach_looked = Instant::now();
                locked = crate::listen::locked();
            }
            if must_cancel(on_page, hidden, locked, self.busy || self.confirm.is_some()) {
                self.my_voice.cancel();
                ctx.request_repaint();
            }
        }
        let was = self.teaching();
        if self.my_voice.tick(Instant::now(), &mut self.edit) {
            self.apply_voice_now();
        }
        // the idle watcher reads it: true only while something records
        if self.recorder.is_none() {
            self.mic_open.store(self.my_voice.recording(), Ordering::SeqCst);
        }
        if was {
            ctx.request_repaint_after(Duration::from_millis(50));
        } else if self.my_voice.downloading() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
    }
}

#[cfg(test)]
#[path = "ui_myvoice_tests.rs"]
mod tests;
