//! The window's side of spoken replies: when the voice is started, what it is given, and when it is stopped.
use super::*;
use crate::tts::{self, Speak, Tts};

/// A line is started only when replies are switched on and set up, and nothing is recording the person.
pub(super) fn may_start(s: &Settings, listening_to_you: bool) -> bool {
    s.speak_replies && crate::setup::ready(s) && TOUR_DIR.get().is_none() && !listening_to_you
}

impl BrianApp {
    /// Why replies cannot be spoken with these settings; None when they can.
    pub(super) fn voice_reason(&self, s: &Settings) -> Option<String> {
        tts::find(s).err()
    }

    /// What went wrong last time, or why the last reply was only shown. The controls stay, so it can be tried again.
    pub(super) fn voice_note(&self, s: &Settings) -> Option<String> {
        self.voice.as_ref().and_then(Tts::failure).or_else(|| crate::speak::mic_note().filter(|_| s.speak_replies))
    }

    fn voice_engine(&mut self, s: &Settings) -> Option<&Tts> {
        if self.voice.is_none() {
            let paths = tts::find(s).ok()?;
            let idle = crate::idle::limit(crate::idle::VOICE_IDLE, "BRIAN_TEST_VOICE_IDLE_SECS");
            self.voice = Some(Tts::start(paths, tts::THREADS, tts::default_output(), crate::speak::gate, idle));
        }
        self.voice.as_ref()
    }

    /// Replies may be spoken now: switched on, set up, and not a picture tour.
    fn may_speak(s: &Settings) -> bool {
        may_start(s, false)
    }

    /// Load the voice ahead of the first reply.
    pub(super) fn warm_voice(&mut self) {
        let s = self.settings.read().unwrap().clone();
        if Self::may_speak(&s) {
            if let Some(t) = self.voice_engine(&s) {
                t.warm(&s.voice_name);
            }
        }
    }

    /// Say a line that is already on the screen. Never while the talk key records.
    pub(super) fn speak(&mut self, line: Option<String>) {
        let s = self.settings.read().unwrap().clone();
        let listening_to_you = self.recorder.is_some() || self.key_talk || self.setup.mic_recording() || self.teaching();
        let Some(text) = line.filter(|_| may_start(&s, listening_to_you)) else { return };
        if let Some(t) = self.voice_engine(&s) {
            t.say(Speak { text, voice: s.voice_name.clone(), speed: s.voice_speed, volume: s.voice_volume, sample: false });
        }
    }

    pub(super) fn play_sample(&mut self) {
        let s = self.edit.clone();
        if self.recorder.is_some() || self.setup.mic_recording() || self.teaching() {
            return;
        }
        if let Some(t) = self.voice_engine(&s) {
            t.say(Speak { text: crate::speak::SAMPLE.into(), voice: s.voice_name.clone(), speed: s.voice_speed, volume: s.voice_volume, sample: true });
        }
    }

    pub(super) fn stop_voice(&mut self) {
        if let Some(t) = &self.voice {
            t.stop();
        }
    }

    pub(super) fn voice_tick(&mut self) {
        let speaking = self.voice.as_ref().is_some_and(Tts::is_speaking);
        if speaking {
            self.agent.keep_question_open();
            self.ctx.request_repaint_after(Duration::from_millis(50));
        } else if self.voice.is_some() && !self.settings.read().unwrap().speak_replies {
            // switched off: nothing of the voice stays in memory
            self.voice = None;
        }
        // the stop key is taken while there is something to stop
        let want = self.busy || speaking;
        if want != self.stop_key_on {
            self.stop_key_on = want;
            if let Some(h) = self.hotkeys.as_mut() {
                h.set_stop_active(want);
            }
        }
    }
}
