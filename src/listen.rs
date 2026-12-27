//! Listening without the talk key. The microphone is read on its own thread, the Silero detector cuts it into
//! utterances, only those go to the local Whisper (in order), and `gate` decides what a sentence is for. Sound and
//! words that are not for Brian live in memory until that decision and are then dropped: never logged, shown, saved
//! or sent.
use crate::answer::{self, Heard};
use crate::settings::Settings;
use crate::voiceid::{self, Who};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

pub const QUIET_LIMIT: Duration = Duration::from_secs(600);
pub const YES_WINDOW: Duration = Duration::from_secs(8);
const TAP_MAX: Duration = Duration::from_millis(350);
const TAP_GAP: Duration = Duration::from_millis(400);
const RATE: usize = 16_000;
/// 13 chunks = 416 ms kept from before the speech starts, so the name is not cut off
const PRE_CHUNKS: usize = 13;
const MAX_SAMPLES: usize = 30 * RATE;
/// a pause shorter than this does not end an utterance (people pause after the name)
const MIN_END_MS: u32 = 700;

// ---------------------------------------------------------------- cutting the sound into utterances

/// Feed it one 512-sample chunk and the detector's probability; it gives back finished utterances.
pub struct Segmenter {
    end_ms: u32,
    pre: VecDeque<f32>,
    cur: Vec<f32>,
    active: bool,
    logic: crate::vad::EndLogic,
    low_run: u32,
}

impl Segmenter {
    pub fn new(vad_end_ms: u32) -> Segmenter {
        Segmenter { end_ms: vad_end_ms.max(MIN_END_MS), pre: VecDeque::new(), cur: Vec::new(), active: false, logic: Default::default(), low_run: 0 }
    }
    pub fn in_speech(&self) -> bool {
        self.active
    }
    pub fn clear(&mut self) {
        self.pre.clear();
        self.cur = Vec::new();
        self.active = false;
        self.logic = Default::default();
        self.low_run = 0;
    }
    pub fn feed(&mut self, chunk: &[f32], p: f32) -> Option<Vec<f32>> {
        if !self.active {
            if p < 0.5 {
                self.pre.extend(chunk);
                let cap = PRE_CHUNKS * crate::vad::CHUNK;
                if self.pre.len() > cap {
                    self.pre.drain(..self.pre.len() - cap);
                }
                return None;
            }
            self.active = true;
            self.cur = self.pre.drain(..).collect();
        }
        self.cur.extend_from_slice(chunk);
        self.logic.feed(p);
        self.low_run = if p < 0.35 { self.low_run + 1 } else { 0 };
        if self.logic.ended(self.end_ms) || self.cur.len() >= MAX_SAMPLES {
            let mut out = std::mem::take(&mut self.cur);
            out.truncate(MAX_SAMPLES);
            self.clear();
            return Some(out);
        }
        // a click or a cough: too little speech, then quiet
        if self.logic.speech_chunks < 4 && self.low_run >= 16 {
            self.clear();
        }
        None
    }
}

/// The sound going into the segmenter. Sound heard while `deaf` is thrown away, with anything half heard.
pub(crate) struct Ear {
    pub seg: Segmenter,
    pending: Vec<f32>,
}

impl Ear {
    pub fn new(vad_end_ms: u32) -> Ear {
        Ear { seg: Segmenter::new(vad_end_ms), pending: Vec::new() }
    }
    pub fn clear(&mut self) {
        self.seg.clear();
        self.pending.clear();
    }
    /// `each` gets, for every chunk: did speech just begin, and a finished utterance if one ended.
    pub fn push(&mut self, muted: &AtomicBool, new: Vec<f32>, vad: &mut crate::vad::Vad, each: &mut dyn FnMut(bool, Option<Vec<f32>>)) {
        if deaf(muted) {
            self.clear();
            return;
        }
        self.pending.extend(new);
        let whole = self.pending.len() / crate::vad::CHUNK * crate::vad::CHUNK;
        for chunk in self.pending[..whole].chunks(crate::vad::CHUNK) {
            let was = self.seg.in_speech();
            let p = vad.prob(chunk).unwrap_or(0.0);
            let done = self.seg.feed(chunk, p);
            if done.is_some() {
                vad.reset();
            }
            each(!was && self.seg.in_speech(), done);
        }
        self.pending.drain(..whole);
    }
}

// ---------------------------------------------------------------- what a sentence is for

/// What is going on when a sentence has been transcribed.
#[derive(Default)]
pub struct Situation<'a> {
    /// a permission card: (what it asks, the card was on screen when the speech began)
    pub card: Option<(&'a str, bool)>,
    /// an open question and its choices
    pub question: Option<&'a [String]>,
    pub busy: bool,
    /// "Brian" was said alone and this speech began in time to be the command
    pub after_yes: bool,
    /// another app was playing sound during the speech
    pub playing: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Act {
    /// not for Brian
    Drop,
    Yes,
    End,
    Stop,
    Command(String),
    Correct(String),
    Answer(String),
    Allow,
    Deny,
    /// an allow without the name
    NeedsName,
    /// said to Brian at a card, but neither allow nor deny
    Unclear(String),
    /// an allow in a voice that may not be the user's
    NotSure,
    /// something to do, in a voice that may not be the user's: only the note that it didn't sound like them
    NotYou,
}

const DENY_ALONE: [&str; 12] = ["deny", "deny it", "deny that", "deny this", "denied", "denny", "no", "nope", "cancel", "don't", "dont allow", "don't allow"];
const CHOICE_FILLER: [&str; 17] = ["the", "one", "please", "um", "uh", "a", "i", "want", "choose", "pick", "use", "make", "it", "go", "with", "yes", "okay"];

fn without_filler(s: &str) -> String {
    let w = answer::words(s);
    let kept: Vec<&str> = w.iter().map(|x| x.as_str()).filter(|x| !CHOICE_FILLER.contains(x)).collect();
    if kept.is_empty() { w.join(" ") } else { kept.join(" ") }
}

/// The one choice this speech names, if it names exactly one and says nothing else.
pub fn matching_choice<'a>(text: &str, choices: &'a [String]) -> Option<&'a str> {
    let said = without_filler(text);
    let mut hits = choices.iter().filter(|c| without_filler(c) == said);
    let first = hits.next()?;
    if hits.next().is_some() { None } else { Some(first) }
}

fn ends_listening(rest: &str) -> bool {
    let mut w = answer::words(rest);
    w.retain(|x| x != "please" && x != "now");
    // "and listening" is how Whisper often writes "end listening"
    matches!(w.join(" ").as_str(), "and listening" | "end listening" | "stop listening" | "end the listening" | "stop the listening")
}

pub fn gate(text: &str, s: &Situation) -> Act {
    if answer::words(text).is_empty() {
        return Act::Drop;
    }
    let (heard, rest) = answer::heard_name(text);
    let named = heard != Heard::No;
    let rest = if named { rest } else { text.trim().to_string() };
    if named && ends_listening(&rest) {
        return Act::End;
    }
    if named && matches!(crate::brain::classify_correction(&rest), Some(crate::brain::Correction::Stop)) {
        return Act::Stop;
    }
    if let Some((desc, saw)) = s.card {
        let verb = answer::verb_for(desc);
        return match answer::perm_answer(&rest, verb) {
            // permission needs the real name: never one of the weaker ones, never a card not yet seen
            answer::PermAnswer::Allow if heard == Heard::Strong && saw => Act::Allow,
            answer::PermAnswer::Allow => Act::NeedsName,
            answer::PermAnswer::Deny if named || DENY_ALONE.contains(&answer::words(&rest).join(" ").as_str()) => Act::Deny,
            _ if named && !rest.is_empty() => Act::Unclear(rest),
            _ => Act::Drop,
        };
    }
    if named && rest.is_empty() {
        return Act::Yes;
    }
    if let Some(choices) = s.question {
        if !choices.is_empty() {
            if let Some(c) = matching_choice(&rest, choices) {
                return Act::Answer(c.to_string());
            }
        } else if named || !s.playing {
            return Act::Answer(rest);
        }
        return match (named, s.busy) {
            (true, true) => Act::Correct(rest),
            (true, false) => Act::Command(rest),
            _ => Act::Drop,
        };
    }
    if !named && !s.after_yes {
        return Act::Drop;
    }
    // an "allow it" with no card open is not a command
    if answer::perm_answer(&rest, "") == answer::PermAnswer::Allow {
        return Act::Drop;
    }
    if s.busy { Act::Correct(rest) } else { Act::Command(rest) }
}

// ---------------------------------------------------------------- only listen to my voice

/// Whose voice a sentence was in. With the check off every sentence is `Sure`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Voice {
    /// the user's, surely enough to allow something
    #[default]
    Sure,
    /// the user's, but not surely enough to allow something
    NotSure,
    /// perhaps the user's: heard only while a job runs or a card is open
    Unsure,
    /// somebody else's
    Other,
}

impl Voice {
    /// Taken as the user's own.
    pub fn own(self) -> bool {
        matches!(self, Voice::Sure | Voice::NotSure)
    }
}

/// What a voice that is not taken as the user's may still do while a job runs or a card is open: say stop, deny or end, in a short sentence.
const OTHER_MAX_SECS: f32 = 3.0;

/// What happens to a checked sentence, before anything is transcribed.
#[derive(Debug, PartialEq, Eq)]
pub enum Admit {
    Hear(Voice),
    /// dropped, and the user is told: it may have been them
    NotYou,
    /// dropped without a word
    Silent,
}

pub fn admit(who: Who, sure: bool, secs: f32, urgent: bool) -> Admit {
    match who {
        Who::Me => Admit::Hear(if sure { Voice::Sure } else { Voice::NotSure }),
        Who::Unsure if urgent && secs <= OTHER_MAX_SECS => Admit::Hear(Voice::Unsure),
        Who::NotMe if urgent && secs <= OTHER_MAX_SECS => Admit::Hear(Voice::Other),
        Who::Unsure => Admit::NotYou,
        Who::NotMe => Admit::Silent,
    }
}

/// The last word on what a voice may do. Every gate decision goes through here.
pub fn by_voice(act: Act, voice: Voice) -> Act {
    match voice {
        Voice::Sure => act,
        Voice::NotSure if act == Act::Allow => Act::NotSure,
        Voice::NotSure => act,
        Voice::Unsure | Voice::Other if matches!(act, Act::Stop | Act::Deny | Act::End) => act,
        Voice::Unsure => match act {
            Act::Drop => Act::Drop,
            Act::Allow | Act::NotSure => Act::NotSure,
            _ => Act::NotYou,
        },
        Voice::Other => Act::Drop,
    }
}

pub const CANT_CHECK: &str = "I can't check your voice, so I'm not listening. Open Settings > Voice to fix it or turn the check off.";

/// The model and the saved voice, loaded when listening starts.
struct Checker {
    model: voiceid::VoiceId,
    mean: Vec<f32>,
    bar: f32,
}

impl Checker {
    fn new(model: voiceid::VoiceId, print: &voiceid::Print, strictness: &str) -> Checker {
        Checker { model, mean: print.mean(), bar: voiceid::bar(print, strictness) }
    }
    fn load(strictness: &str) -> anyhow::Result<Checker> {
        let print = voiceid::Print::load()?;
        Ok(Checker::new(voiceid::VoiceId::load()?, &print, strictness))
    }
    /// Check one sentence. The log line holds numbers and the verdict, never words.
    fn check(&mut self, wav: &[u8], urgent: bool) -> anyhow::Result<Admit> {
        let t = Instant::now();
        let samples = voiceid::wav_samples(wav)?;
        let secs = voiceid::speech_secs(&samples);
        let score = voiceid::cosine(&self.model.embed(&samples)?, &self.mean);
        let who = voiceid::judge(score, secs, self.bar);
        let verdict = match who {
            Who::Me => "me",
            Who::Unsure => "unsure",
            Who::NotMe => "not me",
        };
        crate::runlog::line(&format!("listening: voice {score:.2} (bar {:.2}) {verdict}, {secs:.1} s, {} ms", voiceid::bar_for(secs, self.bar), t.elapsed().as_millis()));
        Ok(admit(who, voiceid::sure(score, self.bar), secs, urgent))
    }
}

// ---------------------------------------------------------------- the listening session

/// The clocks and counts of one time of listening.
pub struct Session {
    last_said: Instant,
    yes_until: Option<Instant>,
    pub dropped: u32,
}

impl Session {
    pub fn new(now: Instant) -> Session {
        Session { last_said: now, yes_until: None, dropped: 0 }
    }
    /// Something was said to Brian (by voice, with the name or as an answer).
    pub fn said(&mut self, now: Instant) {
        self.last_said = now;
    }
    pub fn quiet_too_long(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.last_said) >= QUIET_LIMIT
    }
    pub fn said_yes(&mut self, now: Instant) {
        self.yes_until = Some(now + YES_WINDOW);
    }
    /// Is speech that began at `started` the command after "Yes?"
    pub fn after_yes(&self, started: Instant) -> bool {
        self.yes_until.is_some_and(|t| started <= t)
    }
    /// Take in the gate's decision: the clocks, and the count of speech that was not for Brian.
    pub fn note(&mut self, act: &Act, now: Instant) {
        if *act == Act::Drop {
            self.dropped += 1;
            return;
        }
        self.said(now);
        self.yes_until = None;
        if *act == Act::Yes {
            self.said_yes(now);
        }
    }
}

// ---------------------------------------------------------------- the talk key: hold, tap, double tap

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Tap {
    /// begin recording, as ever
    Start,
    /// end the recording and use it, as ever
    Stop,
    /// nothing yet
    Wait,
    /// two taps: throw the recording away and start or end listening
    Toggle,
}

#[derive(Default)]
pub struct TalkTap {
    down: Option<Instant>,
    /// a short tap was released then; its recording is still running
    tapped: Option<Instant>,
    second: bool,
}

impl TalkTap {
    pub fn press(&mut self, now: Instant) -> Tap {
        self.down = Some(now);
        self.second = self.tapped.take().is_some();
        if self.second { Tap::Wait } else { Tap::Start }
    }
    pub fn release(&mut self, now: Instant) -> Tap {
        let Some(d) = self.down.take() else { return Tap::Stop };
        let short = now.saturating_duration_since(d) < TAP_MAX;
        if std::mem::take(&mut self.second) {
            return if short { Tap::Toggle } else { Tap::Stop };
        }
        if short {
            self.tapped = Some(now);
            Tap::Wait
        } else {
            Tap::Stop
        }
    }
    /// A single tap with no second one is used like any recording.
    pub fn tick(&mut self, now: Instant) -> Tap {
        match self.tapped {
            Some(t) if now.saturating_duration_since(t) >= TAP_GAP => {
                self.tapped = None;
                Tap::Stop
            }
            _ => Tap::Wait,
        }
    }
    pub fn pending(&self) -> bool {
        self.tapped.is_some()
    }
}

// ---------------------------------------------------------------- Windows lock

/// Is this Windows session locked?
pub fn locked() -> bool {
    use windows::Win32::System::RemoteDesktop::{WTSFreeMemory, WTSQuerySessionInformationW, WTSSessionInfoEx, WTSINFOEXW};
    unsafe {
        let mut buf = windows::core::PWSTR::null();
        let mut len = 0u32;
        // session 0xFFFFFFFF = the current one
        if WTSQuerySessionInformationW(None, u32::MAX, WTSSessionInfoEx, &mut buf, &mut len).is_err() || buf.is_null() {
            return false;
        }
        let locked = len as usize >= std::mem::size_of::<WTSINFOEXW>() && {
            let info = &*(buf.0 as *const WTSINFOEXW);
            info.Level == 1 && info.Data.WTSInfoExLevel1.SessionFlags == 0 // WTS_SESSIONSTATE_LOCK
        };
        WTSFreeMemory(buf.0 as *mut _);
        locked
    }
}

// ---------------------------------------------------------------- the threads

pub enum Msg {
    Heard { text: String, started: Instant, playing: bool, voice: Voice },
    /// a sentence that may have been the user's was dropped by the voice check
    NotYou,
    /// the sound could not be made into words (a repetition loop)
    Unclear,
    /// listening cannot go on; the words to show
    Failed(&'static str),
}

pub struct Listener {
    pub rx: mpsc::Receiver<Msg>,
    stop: Arc<AtomicBool>,
    /// set by the window while a job runs or a permission card is open
    pub urgent: Arc<AtomicBool>,
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// Where the sound comes from.
pub enum Source {
    /// the microphone with this name ("" = the default one)
    Mic(String),
    /// test instances only: a wav file, fed as if it were the live microphone; silence before and after
    Wav(std::path::PathBuf),
}

pub const MIC_FAILED: &str = "The microphone stopped working, so I ended listening.";
const STT_FAILED: &str = "Speech recognition on this computer stopped working, so I ended listening.";
const VAD_FAILED: &str = "I can't listen: the speech detector isn't available on this computer.";

struct Utterance {
    wav: Vec<u8>,
    started: Instant,
    playing: bool,
    voice: Voice,
}

fn another_app_playing() -> bool {
    let own = std::env::current_exe().ok().and_then(|p| p.file_stem().map(|s| s.to_string_lossy().to_lowercase()));
    crate::playing::playing_apps().iter().any(|a| Some(a) != own.as_ref())
}

/// 16 kHz mono 16-bit wav -> samples (test hook).
pub fn read_wav_16k(p: &std::path::Path) -> anyhow::Result<Vec<f32>> {
    let mut r = hound::WavReader::open(p)?;
    let spec = r.spec();
    let all: Vec<i16> = r.samples::<i16>().collect::<Result<_, _>>()?;
    let mono: Vec<f32> = all.chunks(spec.channels.max(1) as usize).map(|c| c.iter().map(|x| *x as f32 / 32768.0).sum::<f32>() / c.len() as f32).collect();
    Ok(crate::audio::resample(&mono, spec.sample_rate, RATE as u32))
}

enum Input {
    Mic(crate::audio::Stream16k),
    Wav { path: std::path::PathBuf, queue: VecDeque<f32>, last: Instant },
}

impl Input {
    /// The sound since the last call; None when the microphone failed.
    fn read(&mut self) -> Option<Vec<f32>> {
        match self {
            Input::Mic(m) => m.read(),
            Input::Wav { path, queue, last } => {
                if queue.is_empty() && path.is_file() {
                    if let Ok(s) = read_wav_16k(path) {
                        if std::fs::remove_file(&*path).is_ok() {
                            crate::runlog::line("listening: test sound started");
                            queue.extend(s);
                        }
                    }
                }
                let n = (last.elapsed().as_secs_f64() * RATE as f64) as usize;
                *last += Duration::from_secs_f64(n as f64 / RATE as f64);
                Some((0..n).map(|_| queue.pop_front().unwrap_or(0.0)).collect())
            }
        }
    }
}

/// Transcribing is slower than talking (no graphics card): only the sentence in hand and the newest one wait.
fn keep_newest<T>(waiting: &mut VecDeque<T>) -> usize {
    let extra = waiting.len().saturating_sub(2);
    waiting.drain(..extra);
    extra
}

/// When too much waits, voices not taken as the user's go first: they must not push out the user's own sentence.
fn shed_others(waiting: &mut VecDeque<Utterance>) {
    while waiting.len() > 2 {
        let Some(i) = waiting.iter().position(|u| !u.voice.own()) else { break };
        waiting.remove(i);
    }
}

/// Is this sound to be thrown away? While the talk key records, and while Brian's own voice is playing (and a
/// moment after), so it can never give itself a command or a permission.
pub(crate) fn deaf(muted: &AtomicBool) -> bool {
    muted.load(Ordering::SeqCst) || crate::tts::speaking_within(crate::tts::TAIL_MS)
}

type Transcribe = Box<dyn Fn(&[u8]) -> anyhow::Result<String> + Send>;

/// Start listening. `muted` is true while the talk key records: that speech is the key's, not ours.
/// With "only my voice" on, nothing starts unless the voice can be checked.
pub fn start(s: Settings, source: Source, muted: Arc<AtomicBool>, wake: Box<dyn Fn() + Send>) -> Result<Listener, String> {
    let checker = if s.only_my_voice {
        Some(Checker::load(&s.voice_strictness).map_err(|e| {
            crate::runlog::line(&format!("listening: the voice check could not load: {}", crate::runlog::sanitize(&e.to_string())));
            CANT_CHECK.to_string()
        })?)
    } else {
        None
    };
    let s2 = s.clone();
    // a runtime for each utterance, as the talk key does: a kept connection goes stale in a pause
    let transcribe: Transcribe = Box::new(move |wav| tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(anyhow::Error::from).and_then(|rt| rt.block_on(crate::stt::heard(wav, &s2))));
    run(s, source, muted, wake, checker, transcribe)
}

fn run(s: Settings, source: Source, muted: Arc<AtomicBool>, wake: Box<dyn Fn() + Send>, mut checker: Option<Checker>, transcribe: Transcribe) -> Result<Listener, String> {
    let mut vad = crate::vad::Vad::load().map_err(|_| VAD_FAILED.to_string())?;
    let mut input = match &source {
        Source::Mic(d) => Input::Mic(crate::audio::Stream16k::open(d).map_err(|_| "I couldn't open the microphone, so I'm not listening.".to_string())?),
        Source::Wav(p) => Input::Wav { path: p.clone(), queue: VecDeque::new(), last: Instant::now() },
    };
    let stop = Arc::new(AtomicBool::new(false));
    let urgent = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel::<Msg>();
    let (utx, urx) = mpsc::channel::<Utterance>();

    let (stop2, tx2, urgent2) = (stop.clone(), tx.clone(), urgent.clone());
    std::thread::Builder::new()
        .name("brian-listen-stt".into())
        .spawn(move || {
            let (mut failures, mut check_failures) = (0, 0);
            let mut waiting = VecDeque::new();
            loop {
                let mut arrived = Vec::new();
                if waiting.is_empty() {
                    let Ok(u) = urx.recv() else { break };
                    arrived.push(u);
                }
                arrived.extend(urx.try_iter());
                if stop2.load(Ordering::SeqCst) {
                    break;
                }
                // the voice is checked first: what is not the user's is never made into words
                for mut u in arrived {
                    if let Some(c) = checker.as_mut() {
                        match c.check(&u.wav, urgent2.load(Ordering::SeqCst)) {
                            Ok(Admit::Hear(voice)) => {
                                check_failures = 0;
                                u.voice = voice;
                            }
                            Ok(dropped) => {
                                check_failures = 0;
                                if dropped == Admit::NotYou {
                                    let _ = tx2.send(Msg::NotYou);
                                    wake();
                                }
                                continue;
                            }
                            Err(e) => {
                                check_failures += 1;
                                crate::runlog::line(&format!("listening: a voice check failed: {}", crate::runlog::sanitize(&e.to_string())));
                                if check_failures >= 3 {
                                    let _ = tx2.send(Msg::Failed(CANT_CHECK));
                                    wake();
                                }
                                continue;
                            }
                        }
                    }
                    waiting.push_back(u);
                }
                shed_others(&mut waiting);
                if keep_newest(&mut waiting) > 0 {
                    crate::runlog::line("listening: behind; an older sentence was skipped");
                }
                let Some(u) = waiting.pop_front() else { continue };
                match transcribe(&u.wav) {
                    Ok(text) => {
                        failures = 0;
                        if crate::stt::is_repetition_loop(&text) {
                            crate::runlog::line("listening: a repetition loop was dropped");
                            if u.voice.own() {
                                let _ = tx2.send(Msg::Unclear);
                                wake();
                            }
                        } else if !text.is_empty() {
                            let _ = tx2.send(Msg::Heard { text, started: u.started, playing: u.playing, voice: u.voice });
                            wake();
                        }
                    }
                    Err(e) => {
                        failures += 1;
                        // a failed request holds no words: the reason is safe to log
                        crate::runlog::line(&format!("listening: a transcription failed: {}", crate::runlog::sanitize(&e.to_string())));
                        if failures >= 3 {
                            let _ = tx2.send(Msg::Failed(STT_FAILED));
                            wake();
                        }
                    }
                }
            }
        })
        .map_err(|e| e.to_string())?;

    let stop3 = stop.clone();
    std::thread::Builder::new()
        .name("brian-listen".into())
        .spawn(move || {
            let mut ear = Ear::new(s.vad_end_ms);
            let (mut failures, mut failed_at, mut quiet_stream) = (0u32, Instant::now(), Instant::now());
            let (mut started, mut playing) = (Instant::now(), false);
            while !stop3.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(30));
                let new = input.read();
                let dead = match &new {
                    Some(n) if !n.is_empty() => {
                        quiet_stream = Instant::now();
                        false
                    }
                    Some(_) => quiet_stream.elapsed() > Duration::from_secs(5),
                    None => true,
                };
                if dead {
                    failures += 1;
                    failed_at = Instant::now();
                    let reopened = match (&source, failures <= 3) {
                        (Source::Mic(d), true) => {
                            std::thread::sleep(Duration::from_millis(500));
                            crate::audio::Stream16k::open(d).map(|m| input = Input::Mic(m)).is_ok()
                        }
                        _ => false,
                    };
                    crate::runlog::line(if reopened { "listening: the microphone failed and was opened again" } else { "listening: the microphone failed" });
                    if !reopened && failures >= 3 {
                        let _ = tx.send(Msg::Failed(MIC_FAILED));
                        break;
                    }
                    quiet_stream = Instant::now();
                    ear.clear();
                    continue;
                }
                let new = new.unwrap_or_default();
                if failures > 0 && failed_at.elapsed() > Duration::from_secs(30) {
                    failures = 0;
                }
                ear.push(&muted, new, &mut vad, &mut |began, done| {
                    if began {
                        started = Instant::now();
                        playing = another_app_playing();
                        crate::stt::wake(&s); // a server stopped for memory loads while the sentence is spoken
                    }
                    if let Some(samples) = done {
                        playing = playing || another_app_playing();
                        if let Ok(wav) = crate::audio::Recorder::finish(samples) {
                            let _ = utx.send(Utterance { wav, started, playing, voice: Voice::Sure });
                        }
                    }
                });
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(Listener { rx, stop, urgent })
}

#[cfg(test)]
#[path = "listen_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "listen_voice_tests.rs"]
mod voice_tests;

#[cfg(test)]
mod backlog_tests {
    #[test]
    fn a_backlog_of_sentences_cannot_build_up() {
        let mut q: std::collections::VecDeque<u32> = (1..=5).collect();
        assert_eq!(super::keep_newest(&mut q), 3);
        assert_eq!(q.into_iter().collect::<Vec<_>>(), [4, 5]);
    }
}
