//! The window's side of listening without the talk key: starting and ending it, and acting on what the gate decides.
use super::*;
use crate::listen::{self, Act, Situation, Tap};
use std::sync::atomic::Ordering;

pub(super) struct Listening {
    session: listen::Session,
    listener: listen::Listener,
    lock_checked: Instant,
    wall: std::time::SystemTime,
    /// how the voice was to be checked when the listener started
    voice_check: VoiceCheck,
    /// when "That didn't sound like you." was last shown
    not_you_shown: Option<Instant>,
}

/// None = the check is off; else how strict, and which saved voice.
type VoiceCheck = Option<(String, u64)>;

fn voice_check(s: &Settings) -> VoiceCheck {
    s.only_my_voice.then(|| (s.voice_strictness.clone(), crate::voiceid::generation()))
}

const NOT_SURE_HINT: &str = "I'm not sure that was you. Say it again, or click Allow.";
const NOT_YOU: &str = "That didn't sound like you.";
const NOT_YOU_GAP: Duration = Duration::from_secs(10);

pub(super) const CARD_HINT: &str = "Say \"Brian, allow it\" or \"deny\"";

fn test_instance() -> bool {
    std::env::var("BRIAN_TEST_INSTANCE").ok().and_then(|s| crate::single::test_suffix(&s)).is_some()
}

impl BrianApp {
    /// The talk key counts as "something said to Brian".
    pub(super) fn said_to_brian(&mut self) {
        if let Some(l) = self.listening.as_mut() {
            l.session.said(Instant::now());
        }
    }

    pub(super) fn is_listening(&self) -> bool {
        self.listening.is_some()
    }

    pub(super) fn card_hint_line(&self) -> String {
        if self.is_listening() { CARD_HINT.into() } else { perm_hint(&self.talk_key()) }
    }

    pub(super) fn toggle_listening(&mut self) {
        if self.is_listening() {
            self.end_listening("I stopped listening.");
        } else if !self.gated() {
            self.start_listening();
        }
    }

    fn open_listener(&self, s: Settings) -> Result<listen::Listener, String> {
        let source = if test_instance() {
            // never the real microphone in a test instance: `mic.wav` next to the program stands in for it
            listen::Source::Wav(std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join("mic.wav"))).unwrap_or_default())
        } else {
            listen::Source::Mic(s.mic_device.clone())
        };
        let ctx = self.ctx.clone();
        crate::stt::local_available(&s).map_err(str::to_string).and_then(|_| listen::start(s, source, self.listen_muted.clone(), Box::new(move || ctx.request_repaint())))
    }

    fn start_listening(&mut self) {
        let s = self.settings.read().unwrap().clone();
        let check = voice_check(&s);
        let started = self.open_listener(s);
        match started {
            Ok(listener) => {
                crate::stt::set_listening(true);
                crate::watch::set_listening(true);
                self.listening = Some(Listening { session: listen::Session::new(Instant::now()), listener, lock_checked: Instant::now(), wall: std::time::SystemTime::now(), voice_check: check, not_you_shown: None });
                crate::runlog::line("listening: started");
                self.listen_line("I'm listening. Start with \"Brian\".");
                self.warm_voice();
            }
            Err(e) => {
                crate::runlog::line(&format!("listening: not started: {e}"));
                self.log_now(Kind::Error, e.clone());
                self.say(LineKind::Error, &e);
            }
        }
    }

    pub(super) fn end_listening(&mut self, why: &str) {
        let Some(l) = self.listening.take() else { return };
        crate::stt::set_listening(false);
        crate::watch::set_listening(false);
        crate::runlog::line(&format!("listening: ended; {} not for Brian", l.session.dropped));
        self.listen_line(why);
    }

    /// The voice setting or the saved voice changed: a new listener takes it up, or listening ends.
    fn follow_voice_setting(&mut self) {
        // asked every tick: the settings are copied only when the check really changed
        let (s, check) = {
            let s = self.settings.read().unwrap();
            let check = voice_check(&s);
            if self.listening.as_ref().is_none_or(|l| l.voice_check == check) {
                return;
            }
            (s.clone(), check)
        };
        match self.open_listener(s) {
            Ok(listener) => {
                if let Some(l) = self.listening.as_mut() {
                    l.listener = listener;
                    l.voice_check = check;
                    crate::runlog::line("listening: restarted for the voice setting");
                }
            }
            Err(e) => self.end_listening(&e),
        }
    }

    /// Said at most once in ten seconds, and never over a card or a question.
    fn not_you(&mut self) {
        let asking = self.confirm.is_some() || self.agent.open_question().is_some() || (!self.agent.is_busy() && self.agent.ended_question().is_some());
        let Some(l) = self.listening.as_mut() else { return };
        if !asking && l.not_you_shown.is_none_or(|t| t.elapsed() >= NOT_YOU_GAP) {
            l.not_you_shown = Some(Instant::now());
            self.show_text(BoxKind::Error, NOT_YOU);
        }
    }

    fn listen_line(&mut self, text: &str) {
        self.log_now(Kind::Info, text.to_string());
        self.show_text(BoxKind::Say, text);
    }

    /// The talk key: hold as ever, a single tap as ever, two taps start or end listening.
    pub(super) fn tap_act(&mut self, t: Tap) {
        match t {
            Tap::Start => self.begin_talk(),
            Tap::Stop => self.end_talk(),
            Tap::Wait => {}
            Tap::Toggle => {
                self.discard_recording();
                self.toggle_listening();
            }
        }
    }

    fn discard_recording(&mut self) {
        self.answer_mode = false;
        self.correction_mode = false;
        self.vad = None;
        if let Some(r) = self.recorder.take() {
            let _ = r.stop();
            self.mic_open.store(false, Ordering::SeqCst);
            if matches!(self.item.as_ref().map(|i| &i.content), Some(Content::Text { kind: BoxKind::Listening, .. })) {
                self.item = None;
            }
            self.status = "Idle".into();
        }
    }

    pub(super) fn listen_tick(&mut self) {
        let t = self.tap.tick(Instant::now());
        self.tap_act(t);
        match (&self.confirm, self.card_since) {
            (Some(c), since) if since.map(|s| s.0) != Some(c.0) => self.card_since = Some((c.0, Instant::now())),
            (None, Some(_)) => self.card_since = None,
            _ => {}
        }
        // while the talk key records, the speech is the key's: it must not arrive twice
        self.listen_muted.store(self.recorder.is_some() || self.key_talk || self.tap.pending() || self.teaching(), Ordering::SeqCst);
        // before anything it heard is acted on
        self.follow_voice_setting();
        let urgent = self.agent.is_busy() || self.confirm.is_some();
        let Some(l) = self.listening.as_mut() else { return };
        l.listener.urgent.store(urgent, Ordering::SeqCst);
        self.ctx.request_repaint_after(Duration::from_millis(100));
        let slept = l.wall.elapsed().is_ok_and(|d| d > Duration::from_secs(30));
        l.wall = std::time::SystemTime::now();
        let mut locked = false;
        if l.lock_checked.elapsed() >= Duration::from_secs(1) {
            l.lock_checked = Instant::now();
            locked = listen::locked();
        }
        if locked || slept {
            self.end_listening(if locked { "I stopped listening because Windows was locked." } else { "I stopped listening because the computer slept." });
            return;
        }
        if l.session.quiet_too_long(Instant::now()) {
            self.end_listening("I stopped listening: nothing was said to me for 10 minutes.");
            return;
        }
        // one at a time, in order: a command that is still waiting to start goes first
        if self.next_command.is_some() {
            return;
        }
        match l.listener.rx.try_recv() {
            Ok(listen::Msg::Heard { text, started, playing, voice }) => self.heard(text, started, playing, voice),
            Ok(listen::Msg::NotYou) => self.not_you(),
            Ok(listen::Msg::Unclear) => self.show_text(BoxKind::Error, "I didn't catch that."),
            Ok(listen::Msg::Failed(why)) => self.end_listening(why),
            Err(_) => {}
        }
    }

    /// One transcribed utterance. Nothing of it is kept unless it was for Brian.
    fn heard(&mut self, text: String, started: Instant, playing: bool, voice: listen::Voice) {
        let busy = self.agent.is_busy();
        // a question a running job waits on, or the one the last job ended with
        let question = match (self.confirm.is_some(), busy) {
            (true, _) => None,
            (false, true) => self.agent.open_question().map(|q| q.1),
            (false, false) => self.agent.ended_question(),
        };
        let Some(l) = self.listening.as_ref() else { return };
        let act = listen::gate(
            &text,
            &Situation {
                card: self.confirm.as_ref().map(|c| (c.1.as_str(), self.card_since.is_some_and(|(id, at)| id == c.0 && started >= at))),
                question: question.as_deref(),
                busy,
                after_yes: l.session.after_yes(started),
                playing,
            },
        );
        let act = listen::by_voice(act, voice);
        let Some(l) = self.listening.as_mut() else { return };
        // a voice not taken as the user's never moves the quiet clock or uses up the "Yes?"
        let own = voice.own();
        if own {
            l.session.note(&act, Instant::now());
        }
        if act == Act::Drop {
            if own && l.session.dropped % 10 == 0 {
                crate::runlog::line(&format!("listening: {} not for Brian", l.session.dropped));
            }
            return;
        }
        // nothing of its words is shown or kept
        if act == Act::NotYou {
            self.not_you();
            return;
        }
        let log_words = self.settings.read().unwrap().log_transcripts;
        crate::runlog::transcript(&text, log_words);
        let card = self.confirm.clone();
        match act {
            Act::Drop | Act::NotYou => {}
            Act::Yes => self.show_text(BoxKind::Say, "Yes?"),
            Act::End => self.end_listening("I stopped listening."),
            // with nothing running there is nothing to stop, and "stop" is never sent as a command
            Act::Stop if !busy => {}
            Act::Stop => {
                crate::runlog::line("listening: stop");
                self.next_command = None;
                self.stop_task();
            }
            Act::Command(t) => {
                self.show_text(BoxKind::Heard, &t);
                self.new_task();
                self.agent.run(Command::Text(t));
            }
            Act::Correct(t) => {
                self.show_text(BoxKind::Heard, &t);
                self.agent.control(Control::Correct(t));
            }
            Act::Answer(t) => {
                self.show_text(BoxKind::Heard, &t);
                if busy {
                    self.agent.control(Control::Answer(t));
                } else {
                    self.new_task();
                    self.agent.run(Command::Text(t));
                }
            }
            Act::Allow | Act::Deny => {
                let Some(c) = card else { return };
                let allow = act == Act::Allow;
                crate::runlog::line(if allow { "listening: card answer: allow" } else { "listening: card answer: deny" });
                self.answer_permission(c.0, allow, true);
                if allow && crate::answer::says_always(&text) {
                    self.say(LineKind::Permission, "Okay, just this once. Always allowing is done in the Brian window.");
                }
            }
            Act::NeedsName => {
                crate::runlog::line("listening: card answer: needs the name");
                self.perm_note = Some(CARD_HINT.into());
                self.agent.control(Control::Rearm);
            }
            Act::NotSure => {
                crate::runlog::line("listening: card answer: not sure of the voice");
                self.perm_note = Some(NOT_SURE_HINT.into());
                self.agent.control(Control::Rearm);
            }
            Act::Unclear(t) => {
                crate::runlog::line("listening: card answer: unclear");
                self.perm_note = Some(format!("I heard \"{t}\". {CARD_HINT}."));
                self.agent.control(Control::Rearm);
            }
        }
    }

    /// The line under an open question when its answer needs the name.
    pub(super) fn question_hint(&self, choices: &[String]) -> Option<&'static str> {
        let own = std::env::current_exe().ok().and_then(|p| p.file_stem().map(|s| s.to_string_lossy().to_lowercase()));
        let needs = self.is_listening() && choices.is_empty() && crate::playing::playing_apps().iter().any(|a| Some(a) != own.as_ref());
        needs.then_some("Something is playing, so start your answer with \"Brian\".")
    }
}
