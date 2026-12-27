use serde::{Deserialize, Serialize};
use std::path::PathBuf;

fn empty_string() -> String {
    String::new()
}

const OLD_DEFAULT_MAX_STEPS: u32 = 25;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum KeySource {
    Saved,
    Environment,
    File,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// the key in use (see keys.rs for the list)
    pub api_key: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<crate::keys::SavedKey>,
    #[serde(skip_serializing_if = "crate::settings::is_zero")]
    pub key_id: u64,
    pub model: String,
    pub thinking: String,
    pub max_steps: u32,
    /// total time limit of one task, in seconds
    pub max_total_secs: u64,
    /// pause before the next action while the user uses the real mouse or keyboard
    pub pause_on_input: bool,
    /// use the strongest free model for a round or two when a step keeps failing
    pub smart_when_stuck: bool,
    /// a separate job (another app, site or chat) runs on the other screen, away from the user's window
    pub work_on_other_screen: bool,
    /// "any" = any screen (the default); "other" = always the other screen. Replaces the checkbox above, which is
    /// only read so older files still load.
    pub where_brian_works: String,
    pub screenshot_max_width: u32,
    pub jpeg_quality: u8,
    pub settle_ms: u64,
    pub type_delay_ms: u64,
    pub push_to_talk: String,
    pub stop_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm_risky: Option<bool>,
    #[serde(default = "empty_string")]
    pub permission_mode: String,
    pub mic_device: String,
    pub always_on_top_while_running: bool,
    pub reduce_motion: bool,
    pub request_timeout_s: u64,
    pub fallback_models: Vec<String>,
    pub max_settle_ms: u64,
    pub hedge_after_ms: u64,
    pub monitor: String,
    pub rpm_limit: u32,
    pub cursor_mode: String,
    pub element_list: bool,
    pub history_steps: usize,
    pub warm_up: bool,
    pub adaptive_thinking: bool,
    pub streaming: bool,
    pub stt: String,
    pub whisper_dir: String,
    pub whisper_model: String,
    pub whisper_language: String,
    pub mic_preroll: bool,
    /// stop listening this many ms after you stop speaking (Silero VAD); 0 = only the key or the second click ends it
    pub vad_end_ms: u32,
    /// nonstop listening obeys only the saved voice (see voiceid.rs); never turned on without a saved voice
    pub only_my_voice: bool,
    /// how sure the voice check must be: "relaxed", "normal" or "strict"
    pub voice_strictness: String,
    /// write what you said into brian.log (off by default; only its length is logged otherwise)
    pub log_transcripts: bool,
    /// write typed commands and typed text into the job logs (off for new installs; files of finished setups that
    /// lack it get it on, as they behaved before)
    pub log_commands: bool,
    /// replay saved routines for a repeated typed command, and keep new ones
    pub routines_on: bool,
    /// the first-run setup screen has been shown (or skipped)
    pub onboarded: bool,
    /// where the setup installs helpers; "" = `tools` beside brian.exe
    pub tools_dir: String,
    /// setup steps the user chose to do later
    pub setup_later: Vec<String>,
    /// the microphone test passed
    pub setup_mic_ok: bool,
    /// the phone remote's port (only in settings.toml); the remote itself is always off at start
    pub remote_port: u16,
    /// check free GPU/RAM before loading the local model, embedder and helpers
    pub memory_guard: bool,
    /// stop the Whisper server after a while without a voice command, to free graphics memory
    pub free_idle_memory: bool,
    /// the memory helper is unloaded after this many seconds without use (file only)
    pub memory_helper_idle_secs: u64,
    /// "off", "normal" or "verbose": the technical job trace in logs\
    pub log_level: String,
    pub bubble: bool,
    pub instant_commands: bool,
    /// watch the screen for faster steps (see watch.rs)
    pub hybrid: bool,
    pub local_verify: bool,
    pub bubble_pos: Option<(i32, i32)>,
    pub allowed: Vec<crate::perms::Allowed>,
    pub pointer_lead_ms: u64,
    pub hide_note_shown: bool,
    /// say replies out loud (off unless the user turns it on; `voice_on` is left from before and is not read)
    pub speak_replies: bool,
    pub voice_on: bool,
    pub voice_name: String,
    pub voice_speed: f32,
    pub voice_volume: f32,
    pub voice_reactions: bool,
    pub kokoro_dir: String,
    /// "gemini" (default), "local" (Holo3.1 on this computer), or "gemini_then_local" (local only when Gemini fails)
    pub vision_engine: String,
    pub local_model: String,
    /// how the local model writes coordinates: "norm1000" (relative, default) or "pixels"
    pub local_coords: String,
    pub ollama_exe: String,
    pub ollama_models_dir: String,
    pub local_idle_secs: u64,
    /// context window asked from Ollama on every request (its default 4096 would cut Brian's prompt)
    pub local_ctx: u32,
    /// the two "Gemini limits" of Settings > General (Google sets them per project; AI Studio shows the real ones)
    pub usage_rpm: u32,
    pub usage_rpd: u32,
    /// "light" (default), "dark" or "system"
    pub appearance: String,
    pub sidebar_collapsed: bool,
    /// the places the files tool may use (known folder names or paths); protected places are refused regardless
    pub file_roots: Vec<String>,
    /// how long Ollama keeps the local model loaded ("15m")
    pub local_keep_alive: String,
    /// "auto" (leave the field out; the model decides), "on" or "off" (off removes the tool call, so avoid it)
    pub local_think_mode: String,
    /// width of the screenshot sent to the local model
    pub local_image_width: u32,
    /// a shorter system prompt for the local model only
    pub local_short_prompt: bool,
    /// start a Brian-owned Ollama with flash attention and a q8 KV cache
    pub local_fast_server: bool,
    /// Memory: on by default; facts come only from what the user says to Brian; memory is never permission
    pub memory_on: bool,
    pub memory_episodes: bool,
    pub extract_facts: bool,
    /// the embedding server for memory (loopback only); "" means keyword and graph recall only
    pub embed_url: String,
    pub embed_api: String,
    pub embed_model: String,
}

pub(crate) fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// Debug output never holds a key.
impl std::fmt::Debug for Settings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut v = serde_json::to_value(self).map_err(|_| std::fmt::Error)?;
        if !self.api_key.is_empty() {
            v["api_key"] = "[key]".into();
        }
        if let Some(a) = v.get_mut("keys").and_then(|k| k.as_array_mut()) {
            a.iter_mut().for_each(|k| k["key"] = "[key]".into());
        }
        write!(f, "Settings {v}")
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            api_key: String::new(),
            keys: Vec::new(),
            key_id: 0,
            model: "gemini-3.1-flash-lite".into(),
            thinking: "minimal".into(),
            max_steps: 60,
            max_total_secs: 600,
            pause_on_input: true,
            smart_when_stuck: true,
            work_on_other_screen: true,
            where_brian_works: "any".into(),
            screenshot_max_width: 1280,
            jpeg_quality: 70,
            settle_ms: 250,
            type_delay_ms: 5,
            push_to_talk: "F9".into(),
            stop_key: "Escape".into(),
            confirm_risky: None,
            permission_mode: "ask".into(),
            allowed: Vec::new(),
            mic_device: String::new(),
            always_on_top_while_running: true,
            reduce_motion: false,
            request_timeout_s: 15,
            fallback_models: vec!["gemini-flash-lite-latest".into(), "gemini-3.5-flash".into(), "gemini-flash-latest".into()],
            max_settle_ms: 2500,
            hedge_after_ms: 5000,
            monitor: "follow".into(),
            rpm_limit: 15,
            cursor_mode: "own".into(),
            vision_engine: "gemini".into(),
            local_model: "holo3.1-4b".into(),
            local_coords: "norm1000".into(),
            // empty = in the tools folder beside brian.exe (see `setup`)
            ollama_exe: String::new(),
            ollama_models_dir: String::new(),
            local_idle_secs: 300,
            local_ctx: 8192,
            usage_rpm: 15,
            usage_rpd: 500,
            appearance: "light".into(),
            sidebar_collapsed: false,
            file_roots: crate::files::default_roots(),
            local_keep_alive: "15m".into(),
            local_think_mode: "auto".into(),
            local_image_width: 896,
            local_short_prompt: false,
            local_fast_server: true,
            memory_on: true,
            memory_episodes: true,
            extract_facts: true,
            embed_url: "http://127.0.0.1:11434".into(),
            embed_api: "ollama".into(),
            embed_model: "embeddinggemma".into(),
            element_list: true,
            history_steps: 4,
            warm_up: true,
            adaptive_thinking: true,
            streaming: false,
            stt: "whisper".into(),
            whisper_dir: String::new(),
            whisper_model: "ggml-large-v3-turbo-q5_0.bin".into(),
            whisper_language: "en".into(),
            mic_preroll: true,
            vad_end_ms: 500,
            only_my_voice: false,
            voice_strictness: "normal".into(),
            log_transcripts: false,
            log_commands: false,
            routines_on: true,
            onboarded: false,
            tools_dir: String::new(),
            setup_later: Vec::new(),
            setup_mic_ok: false,
            remote_port: 8443,
            memory_guard: true,
            free_idle_memory: false,
            memory_helper_idle_secs: 90,
            log_level: "normal".into(),
            bubble: false,
            instant_commands: true,
            hybrid: false,
            local_verify: true,
            bubble_pos: None,
            pointer_lead_ms: 120,
            hide_note_shown: false,
            speak_replies: false,
            voice_on: true,
            voice_name: crate::speak::DEFAULT_VOICE.into(),
            voice_speed: 1.0,
            voice_volume: 1.0,
            voice_reactions: true,
            kokoro_dir: String::new(),
        }
    }
}

impl Settings {
    pub fn path() -> PathBuf {
        let mut p = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("brian.exe"));
        p.set_file_name("settings.toml");
        p
    }

    /// Parse and migrate: a missing permission_mode follows the old confirm_risky (false = bypass, else ask).
    pub fn from_toml(s: &str) -> Option<Settings> {
        let mut v: Settings = toml::from_str(s).ok()?;
        if v.permission_mode.is_empty() {
            v.permission_mode = if v.confirm_risky == Some(false) { "bypass" } else { "ask" }.into();
        }
        v.confirm_risky = None;
        crate::keys::normalize(&mut v);
        // a file from before speech came back holds the old default voice: that was not a choice
        if v.voice_name == "af_heart" && !s.contains("speak_replies") {
            v.voice_name = crate::speak::DEFAULT_VOICE.into();
        }
        if v.onboarded && !s.parse::<toml::Table>().is_ok_and(|t| t.contains_key("log_commands")) {
            v.log_commands = true;
        }
        // only settings still at the old default of 25 steps move to the new default
        if v.max_steps == OLD_DEFAULT_MAX_STEPS {
            v.max_steps = 60;
        }
        v.allowed.retain(|a| !crate::perms::is_self_exe(&a.place) && !crate::perms::is_shared_host_place(&a.place));
        Some(v)
    }

    /// Did the user ever choose an engine (is the key in the settings file)?
    pub fn engine_is_explicit() -> bool {
        std::fs::read_to_string(Self::path()).map(|t| t.contains("vision_engine")).unwrap_or(false)
    }

    pub fn mode(&self) -> crate::perms::PermMode {
        crate::perms::PermMode::from_str(&self.permission_mode)
    }

    pub fn load() -> Settings {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|s| Self::from_toml(&s))
            .unwrap_or_default()
    }

    pub fn save(&self) -> anyhow::Result<()> {
        let mut v = self.clone();
        crate::keys::normalize(&mut v);
        let s = toml::to_string_pretty(&v)?;
        std::fs::write(Self::path(), s)?;
        Ok(())
    }

    /// Change the settings the program runs on, and save them. The lock is held from reading to writing, so a key
    /// removed or refused meanwhile is never brought back by an older copy.
    pub fn change(live: &std::sync::RwLock<Settings>, f: impl FnOnce(&mut Settings)) -> anyhow::Result<()> {
        let mut s = live.write().unwrap_or_else(|e| e.into_inner());
        f(&mut s);
        s.save()
    }

    /// Where the key in use comes from: the settings file, Windows' environment, or the deskdive env file.
    pub fn key_source(&self) -> Option<KeySource> {
        if !self.api_key.trim().is_empty() {
            Some(KeySource::Saved)
        } else if std::env::var("GEMINI_API_KEY").is_ok_and(|k| !k.trim().is_empty()) {
            Some(KeySource::Environment)
        } else {
            self.resolve_api_key().map(|_| KeySource::File)
        }
    }

    /// field -> env GEMINI_API_KEY -> %USERPROFILE%\.config\deskdive\env (older key file, still read)
    pub fn resolve_api_key(&self) -> Option<String> {
        let k = self.api_key.trim();
        if !k.is_empty() {
            return Some(k.to_string());
        }
        if let Ok(k) = std::env::var("GEMINI_API_KEY") {
            let k = k.trim().to_string();
            if !k.is_empty() {
                return Some(k);
            }
        }
        let home = std::env::var("USERPROFILE").ok()?;
        let p = PathBuf::from(home).join(".config").join("deskdive").join("env");
        let txt = std::fs::read_to_string(p).ok()?;
        for line in txt.lines() {
            let line = line.trim().trim_start_matches("export ").trim();
            if let Some(v) = line.strip_prefix("GEMINI_API_KEY=") {
                let v = v.trim().trim_matches('"').trim_matches('\'').trim();
                if !v.is_empty() {
                    return Some(v.to_string());
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    /// settings file, then Windows' environment, then the older key file
    #[test]
    fn the_key_comes_from_the_settings_then_the_environment_then_the_older_file() {
        let home = std::env::temp_dir().join(format!("brian-keyorder-{}", std::process::id()));
        let dir = home.to_string_lossy().into_owned();
        let name = "settings::tests::the_key_comes_from_the_settings_then_the_environment_then_the_older_file";
        if !crate::setup::net_tests::in_child(name, &[("USERPROFILE", dir.as_str()), ("GEMINI_API_KEY", "")]) {
            let _ = std::fs::remove_dir_all(&home);
            return;
        }
        let home = std::path::PathBuf::from(std::env::var_os("USERPROFILE").unwrap());
        let mut s = super::Settings::default();
        assert_eq!((s.resolve_api_key(), s.key_source()), (None, None));
        std::fs::create_dir_all(home.join(".config").join("deskdive")).unwrap();
        std::fs::write(home.join(".config").join("deskdive").join("env"), "export GEMINI_API_KEY='made-up-from-file'\n").unwrap();
        assert_eq!((s.resolve_api_key().as_deref(), s.key_source()), (Some("made-up-from-file"), Some(super::KeySource::File)));
        std::env::set_var("GEMINI_API_KEY", "made-up-from-environment");
        assert_eq!((s.resolve_api_key().as_deref(), s.key_source()), (Some("made-up-from-environment"), Some(super::KeySource::Environment)));
        s.api_key = "made-up-from-settings".into();
        assert_eq!((s.resolve_api_key().as_deref(), s.key_source()), (Some("made-up-from-settings"), Some(super::KeySource::Saved)));
    }

    #[test]
    fn old_files_load_with_free_memory_off() {
        let s = super::Settings::from_toml("memory_guard = true\nstt = \"whisper\"\n").unwrap();
        assert!(!s.free_idle_memory);
        assert!(super::Settings::from_toml("free_idle_memory = true\n").unwrap().free_idle_memory);
    }

    use super::*;
    use crate::perms::PermMode;
    #[test]
    fn a_finished_setup_without_the_marker_keeps_logging_commands() {
        assert!(Settings::from_toml("onboarded = true\n").unwrap().log_commands);
        assert!(!Settings::from_toml("onboarded = true\nlog_commands = false\n").unwrap().log_commands);
        assert!(!Settings::from_toml("").unwrap().log_commands);
        let new = toml::to_string_pretty(&Settings { onboarded: true, ..Default::default() }).unwrap();
        assert!(!Settings::from_toml(&new).unwrap().log_commands, "a new install stays off");
    }
    #[test]
    fn migration() {
        assert_eq!(Settings::from_toml("").unwrap().mode(), PermMode::Ask);
        assert_eq!(Settings::from_toml("confirm_risky = true").unwrap().mode(), PermMode::Ask);
        assert_eq!(Settings::from_toml("confirm_risky = false").unwrap().mode(), PermMode::Bypass);
        assert_eq!(Settings::from_toml("permission_mode = \"remember\"").unwrap().mode(), PermMode::Remember);
        assert_eq!(Settings::from_toml("permission_mode = \"bypass\"\nconfirm_risky = true").unwrap().mode(), PermMode::Bypass);
        assert_eq!(Settings::from_toml("permission_mode = \"wat\"").unwrap().mode(), PermMode::Ask);
        assert_eq!(Settings::default().mode(), PermMode::Ask);
    }
    #[test]
    fn old_call_settings_still_load() {
        let old = "push_to_talk = \"F8\"\nbubble = true\ncall_name_mode = \"always\"\ncall_auto_mute_min = 5\ncall_end_silence_ms = 900\ncall_bar_pos = [100, 200]\n";
        let s = Settings::from_toml(old).expect("old file with call_* keys must load");
        assert_eq!(s.push_to_talk, "F8");
        assert!(s.bubble);
        let again = toml::to_string_pretty(&s).unwrap();
        assert!(!again.contains("call_"), "call keys are dropped on the next save");
    }
    #[test]
    fn max_steps_migrates_only_from_the_old_default() {
        assert_eq!(Settings::from_toml("max_steps = 25\n").unwrap().max_steps, 60);
        assert_eq!(Settings::from_toml("max_steps = 40\n").unwrap().max_steps, 40);
        assert_eq!(Settings::from_toml("max_steps = 10\n").unwrap().max_steps, 10);
        let d = Settings::from_toml("").unwrap();
        assert_eq!((d.max_steps, d.max_total_secs, d.pause_on_input, d.smart_when_stuck), (60, 600, true, true));
        assert_eq!(Settings::from_toml("max_total_secs = 120\npause_on_input = false\n").unwrap().max_total_secs, 120);
    }
    #[test]
    fn old_settings_load_with_or_without_the_tray_note_flag() {
        let old = Settings::from_toml("permission_mode = \"ask\"\n").unwrap();
        assert!(!old.hide_note_shown, "never shown: the tray note is still due");
        let seen = Settings::from_toml("hide_note_shown = true\n").unwrap();
        assert!(seen.hide_note_shown);
        assert!(!crate::tray::note_due(seen.hide_note_shown, true));
    }
    #[test]
    fn stored_brian_entries_are_dropped_on_load() {
        let t = "permission_mode = \"remember\"\n[[allowed]]\ncategory = \"send\"\nplace = \"brian.exe\"\ncommand = \"\"\n[[allowed]]\ncategory = \"send\"\nplace = \"mail.google.com\"\ncommand = \"\"\n";
        let s = Settings::from_toml(t).unwrap();
        assert_eq!(s.allowed.len(), 1);
        assert_eq!(s.allowed[0].place, "mail.google.com");
    }
    #[test]
    fn allowed_roundtrip() {
        let mut s = Settings::default();
        s.allowed.push(crate::perms::Allowed { category: "send".into(), place: "a.com".into(), command: String::new() });
        let t = toml::to_string_pretty(&s).unwrap();
        let b = Settings::from_toml(&t).unwrap();
        assert_eq!(b.allowed, s.allowed);
        assert_eq!(b.permission_mode, "ask");
    }
}

#[cfg(test)]
mod files_from_022_tests {
    use super::*;

    /// Every value of the old file is still there, unchanged, after it is read and written again.
    fn kept(old: &toml::Table, new: &toml::Table) {
        for (k, v) in old {
            assert_eq!(new.get(k), Some(v), "{k}");
        }
    }

    #[test]
    fn made_up_settings_and_rules_files_from_022_load_unchanged() {
        let settings = "api_key = \"made-up-key-not-real\"\nmodel = \"made-up-model\"\npermission_mode = \"remember\"\nvoice_name = \"bm_george\"\nspeak_replies = true\nonboarded = true\nlog_commands = false\n";
        let s = Settings::from_toml(settings).expect("settings");
        kept(&settings.parse().unwrap(), &toml::to_string_pretty(&s).unwrap().parse().unwrap());
        let rules = "text = [\"Speak slowly\", \"Use the second screen\"]\ntext_off = [\"Speak slowly\"]\n\n[[rules]]\nid = 1\nenabled = true\neffect = \"never\"\nwhat = \"open\"\ntarget = \"WhatsApp\"\n\n[[rules]]\nid = 2\nenabled = false\neffect = \"ask\"\nwhat = \"send\"\ntarget = \"\"\n";
        let path = std::env::temp_dir().join(format!("brian-022-rules-{}.toml", std::process::id()));
        std::fs::write(&path, rules).unwrap();
        let r = crate::rules::load_from(&path);
        assert_eq!((r.rules.len(), r.text.len(), r.always.len(), r.chrome.is_none()), (2, 2, 0, true));
        crate::rules::save_to(&path, &r).unwrap();
        let old: toml::Table = rules.parse().unwrap();
        let new: toml::Table = std::fs::read_to_string(&path).unwrap().parse().unwrap();
        assert_eq!(old, new, "nothing added, nothing lost");
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(path.with_extension("toml.bak"));
    }
}

#[cfg(test)]
mod where_works_tests {
    use super::*;
    #[test]
    fn an_old_settings_file_moves_to_any_screen_and_still_loads() {
        let s: Settings = toml::from_str("work_on_other_screen = true\n").unwrap();
        assert_eq!(s.where_brian_works, "any");
        let off: Settings = toml::from_str("work_on_other_screen = false\n").unwrap();
        assert_eq!(off.where_brian_works, "any");
        let kept: Settings = toml::from_str("where_brian_works = \"other\"\n").unwrap();
        assert_eq!(kept.where_brian_works, "other");
        assert_eq!(Settings::default().where_brian_works, "any");
    }
}

#[cfg(test)]
mod old_voice_keys_tests {
    #[test]
    fn an_old_settings_file_with_voice_keys_loads() {
        let text = "voice_on = true\nvoice_name = \"af_heart\"\nvoice_speed = 1.1\nvoice_volume = 0.5\nvoice_reactions = false\nkokoro_dir = \"D:/x\"\nmic_device = \"My mic\"\nfree_idle_memory = true\n";
        let s: super::Settings = toml::from_str(text).expect("old keys are ignored");
        assert_eq!((s.mic_device.as_str(), s.free_idle_memory), ("My mic", true));
    }
}

#[cfg(test)]
mod speech_settings_tests {
    use super::Settings;

    #[test]
    fn speech_is_off_by_default_and_for_older_files() {
        assert!(!Settings::default().speak_replies);
        assert_eq!(Settings::default().voice_name, "am_onyx");
        let old = Settings::from_toml("voice_on = true\nvoice_name = \"af_heart\"\n").unwrap();
        assert!(!old.speak_replies);
        assert_eq!(old.voice_name, "am_onyx");
    }

    #[test]
    fn a_voice_the_user_chose_is_kept() {
        assert_eq!(Settings::from_toml("voice_name = \"bf_emma\"\n").unwrap().voice_name, "bf_emma");
        let chosen = Settings::from_toml("speak_replies = true\nvoice_name = \"af_heart\"\n").unwrap();
        assert!(chosen.speak_replies && chosen.voice_name == "af_heart");
    }
}
