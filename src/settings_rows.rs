//! Settings > General and Settings > Permissions as rows: a name and a line at the left, one control at the right.
//! A change in General is saved at once (`apply_general` says which fields it owns).
use crate::perms::PermMode;
use crate::settings::Settings;
use crate::style::{self, pal::*, Btn, Tone};
use crate::view::{Icon, PickView, SAct, SettingsCtx};
use egui::{RichText, Ui};

/// The stored settings General changes. Permissions, the key, the talk key and the rest are never taken from here.
pub fn apply_general(edit: &Settings, live: &mut Settings) {
    live.appearance = edit.appearance.clone();
    live.model = edit.model.clone();
    live.mic_device = edit.mic_device.clone();
    live.always_on_top_while_running = edit.always_on_top_while_running;
    live.instant_commands = edit.instant_commands;
    live.hybrid = edit.hybrid;
    live.local_verify = edit.local_verify;
    live.pause_on_input = edit.pause_on_input;
    live.where_brian_works = edit.where_brian_works.clone();
    live.vision_engine = edit.vision_engine.clone();
    live.smart_when_stuck = edit.smart_when_stuck;
    live.stop_key = edit.stop_key.clone();
    crate::usage::set_limits(live, edit.usage_rpm, edit.usage_rpd);
    live.log_transcripts = edit.log_transcripts;
    live.log_commands = edit.log_commands;
    live.log_level = edit.log_level.clone();
    live.stt = edit.stt.clone();
    live.mic_preroll = edit.mic_preroll;
    live.max_steps = edit.max_steps;
    live.max_total_secs = edit.max_total_secs;
    live.rpm_limit = edit.rpm_limit;
    live.memory_guard = edit.memory_guard;
}

pub fn model_error(s: &str) -> Option<&'static str> {
    if s.trim().is_empty() || s.trim().contains(char::is_whitespace) {
        Some("A model name is one word. It was not saved.")
    } else {
        None
    }
}

pub fn stop_key_error(s: &str) -> Option<&'static str> {
    if crate::hotkey::parse_hotkey(s.trim()).is_err() {
        Some("That is not a key Brian knows, for example Escape or Ctrl+F12. It was not saved.")
    } else {
        None
    }
}

/// A text field that is saved on leaving it or Enter; a wrong value shows its message and is not saved.
fn text_row(ui: &mut Ui, name: &str, line: &str, value: &mut String, check: fn(&str) -> Option<&'static str>) {
    let id = egui::Id::new(("field", name));
    let mut buf = ui.data_mut(|d| d.get_temp::<String>(id)).unwrap_or_else(|| value.clone());
    let mut typing = false;
    style::row(ui, name, line, style::FIELD_W, |ui| {
        let r = ui.add(egui::TextEdit::singleline(&mut buf).id(id.with("edit")).desired_width(style::FIELD_W - style::S6).margin(egui::Vec2::new(style::S3, style::S2)));
        r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextInput, true, name));
        typing = r.has_focus();
        if r.changed() {
            ui.data_mut(|d| d.remove::<&'static str>(id.with("err")));
        }
        if r.lost_focus() && buf.trim() != value.trim() {
            match check(&buf) {
                None => *value = buf.trim().to_string(),
                Some(e) => {
                    ui.data_mut(|d| d.insert_temp(id.with("err"), e));
                }
            }
            buf = value.clone();
        }
    });
    if let Some(e) = ui.data_mut(|d| d.get_temp::<&'static str>(id.with("err"))) {
        ui.label(RichText::new(e).size(style::T_MUTED).color(ERROR()));
    }
    if typing {
        ui.data_mut(|d| d.insert_temp(id, buf));
    } else {
        ui.data_mut(|d| d.remove::<String>(id));
    }
}

/// A number saved once the drag or the typing ends.
fn number_row(ui: &mut Ui, name: &str, line: &str, value: &mut u32, max: u32) {
    let id = egui::Id::new(("number", name));
    let mut n = ui.data_mut(|d| d.get_temp::<u32>(id)).unwrap_or(*value);
    let mut busy = false;
    style::row(ui, name, line, style::FIELD_W / 2.0, |ui| {
        let r = ui.add(egui::DragValue::new(&mut n).range(1..=max));
        busy = r.dragged() || r.has_focus();
    });
    if busy {
        ui.data_mut(|d| d.insert_temp(id, n));
    } else {
        ui.data_mut(|d| d.remove::<u32>(id));
        *value = n;
    }
}

fn engine_words(e: &str) -> (&'static str, &'static str) {
    match e {
        "local" => ("On this computer", "Nothing is sent to Google, not even your voice. It needs the local model installed and uses the graphics card, so it is slower. If a task gets stuck, Brian stops and tells you."),
        "gemini_then_local" => ("Gemini, then this computer", "Brian uses Gemini. If Gemini is busy or offline, the next steps use the local model for 2 minutes, then Brian goes back to Gemini. Needs the local model installed. Recommended."),
        _ => ("Gemini", "Brian sends screenshots to Google Gemini over the internet. This is the fastest. In this mode nothing is ever kept on this computer's graphics card."),
    }
}

fn talk_key(ui: &mut Ui, c: &SettingsCtx, acts: &mut Vec<SAct>) {
    let capturing = c.pick == PickView::Capturing;
    let line = if capturing { "Press a key or a combination such as Ctrl+Shift+F9. Esc cancels.".to_string() } else { format!("Hold {} and speak.", c.talk_label) };
    style::row(ui, "Talk key", &line, style::FIELD_W, |ui| {
        let label = if capturing { "Press any key\u{2026}" } else { c.talk_label };
        let r = style::button(ui, label, if capturing { Btn::Primary } else { Btn::Secondary }, Some(Icon::Mic), true, None);
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("rect_talk_key"), r.rect));
        if r.clicked() {
            acts.push(if capturing { SAct::TalkCancel } else { SAct::TalkCapture });
        } else if capturing && ui.input(|i| i.pointer.any_pressed()) && !r.hovered() {
            acts.push(SAct::TalkCancel); // clicking elsewhere cancels
        }
        if !capturing && c.talk_label != "F9" && style::link(ui, "Reset to F9").clicked() {
            acts.push(SAct::TalkReset);
        }
    });
    if let PickView::Warn(k) = c.pick {
        style::card(ui, |ui| {
            style::pill(ui, &format!("Use {k} as the talk key?"), Tone::Peach);
            style::body(ui, crate::hotkey::WARNING_TEXT);
            ui.horizontal(|ui| {
                if style::button(ui, "Use it anyway", Btn::Primary, Some(Icon::Check), true, None).clicked() {
                    acts.push(SAct::TalkWarnYes);
                }
                if style::button(ui, "Cancel", Btn::Secondary, Some(Icon::Cross), true, None).clicked() {
                    acts.push(SAct::TalkWarnNo);
                }
            });
        });
    }
    if let Some((ok, m)) = c.pick_msg {
        ui.add(egui::Label::new(RichText::new(m).size(style::T_MUTED).color(if ok { SUCCESS() } else { WARNING() })).wrap());
    }
}

fn help_with_problems(ui: &mut Ui, c: &mut SettingsCtx) {
    let id = egui::Id::new("help_open");
    let mut open = ui.data_mut(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    style::row(ui, "Help with problems", "Logs for troubleshooting. They stay on this computer.", style::FIELD_W / 2.0, |ui| {
        if style::link(ui, if open { "Close help" } else { "Open help" }).clicked() {
            open = !open;
        }
    });
    ui.data_mut(|d| d.insert_temp(id, open));
    if !open {
        return;
    }
    style::row(ui, "Logs folder", "", style::FIELD_W, |ui| {
        if style::button(ui, "Open logs folder", Btn::Secondary, None, true, None).clicked() {
            let _ = std::process::Command::new("explorer.exe").arg(crate::runlog::log_dir()).spawn();
        }
    });
    style::row(ui, "Last job log", "", style::FIELD_W, |ui| {
        if style::button(ui, "Copy last job log", Btn::Secondary, None, true, None).clicked() {
            ui.ctx().copy_text(crate::runlog::last_job_text());
        }
    });
    let tid = egui::Id::new("trace_open");
    let mut trace = ui.data_mut(|d| d.get_temp::<bool>(tid)).unwrap_or(false);
    style::row(ui, "Technical details of the last job", "Secrets are removed.", style::FIELD_W / 2.0, |ui| {
        if style::more_link(ui, trace) {
            trace = !trace;
        }
    });
    ui.data_mut(|d| d.insert_temp(tid, trace));
    if trace {
        let t = crate::runlog::last_job_text();
        style::tile(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::ScrollArea::vertical().max_height(style::FIELD_W).id_salt("trace").show(ui, |ui| {
                ui.label(RichText::new(if t.is_empty() { "No job has run yet." } else { t.as_str() }).monospace().size(style::T_MUTED));
            });
        });
    }
    style::toggle_row(ui, "Write what I say into the log", "Off by default.", &mut c.edit.log_transcripts);
    style::toggle_row(ui, "Write typed commands and typed text into the job logs", "With both off, the logs hold only how long each text was.", &mut c.edit.log_commands);
    let level = c.edit.log_level.clone();
    style::row(ui, "Technical log", "For troubleshooting. It stays on this computer.", style::FIELD_W, |ui| {
        style::dropdown(ui, "loglevel", &level, style::FIELD_W - style::S6, |ui| {
            for o in ["off", "normal", "verbose"] {
                ui.selectable_value(&mut c.edit.log_level, o.to_string(), o);
            }
        });
    });
}

pub fn general(ui: &mut Ui, c: &mut SettingsCtx, acts: &mut Vec<SAct>) {
    let before = toml::to_string(&*c.edit).unwrap_or_default();
    let e = &mut *c.edit;
    let looks = [("light", "Light"), ("dark", "Dark"), ("system", "Match Windows")];
    let look = looks.iter().find(|l| l.0 == e.appearance).map_or("Light", |l| l.1);
    style::row(ui, "Appearance", "", style::FIELD_W, |ui| {
        style::dropdown(ui, "appearance", look, style::FIELD_W - style::S6, |ui| {
            for (v, l) in looks {
                ui.selectable_value(&mut e.appearance, v.to_string(), l);
            }
        });
    });
    let key = if e.api_key.trim().is_empty() { "No key is saved here." } else { "A key is saved." };
    style::row(ui, "Gemini API key", key, style::FIELD_W, |ui| {
        if style::button(ui, "Change key", Btn::Secondary, None, true, None).clicked() {
            acts.push(SAct::ChangeKey);
        }
    });
    let asked = if c.testing { "Asking Google".to_string() } else { c.test_msg.map_or(String::new(), |(ok, m)| format!("{} {m}", if ok { "Works:" } else { "Failed:" })) };
    style::row(ui, "Models your key can use", &asked, style::FIELD_W, |ui| {
        if style::button(ui, "Load model list", Btn::Secondary, None, !c.testing, None).clicked() {
            acts.push(SAct::TestKey);
        }
    });
    text_row(ui, "Model", "The Gemini model Brian asks.", &mut e.model, model_error);
    if !c.models.is_empty() {
        style::row(ui, "Pick from the list", "", style::FIELD_W, |ui| {
            style::dropdown(ui, "models", "Choose", style::FIELD_W - style::S6, |ui| {
                for m in c.models {
                    ui.selectable_value(&mut e.model, m.clone(), m);
                }
            });
        });
    }
    let mic = if e.mic_device.is_empty() { "Default input".to_string() } else { e.mic_device.clone() };
    style::row(ui, "Microphone", "", style::FIELD_W, |ui| {
        style::dropdown(ui, "mic", &mic, style::FIELD_W - style::S6, |ui| {
            ui.selectable_value(&mut e.mic_device, String::new(), "Default input");
            for d in c.mics {
                ui.selectable_value(&mut e.mic_device, d.clone(), d);
            }
        });
    });
    talk_key(ui, c, acts);
    let e = &mut *c.edit;
    text_row(ui, "Stop key", "Stops a running task. Used from the next start.", &mut e.stop_key, stop_key_error);
    let (engine, note) = engine_words(&e.vision_engine);
    style::row(ui, "Which brain looks at the screen", note, style::FIELD_W, |ui| {
        style::dropdown(ui, "vision_engine", engine, style::FIELD_W - style::S6, |ui| {
            for v in ["gemini_then_local", "gemini", "local"] {
                ui.selectable_value(&mut e.vision_engine, v.to_string(), engine_words(v).0);
            }
        });
    });
    number_row(ui, "Gemini limits: per minute", "Google sets them per project. AI Studio shows yours.", &mut e.usage_rpm, 100_000);
    number_row(ui, "Gemini limits: per day", "", &mut e.usage_rpd, 10_000_000);
    let works = if e.where_brian_works == "other" { "Always the other screen" } else { "Any screen" };
    style::row(ui, "Where Brian works", "Brian never covers your window or a full-screen video, and never takes your keyboard.", style::FIELD_W, |ui| {
        style::dropdown(ui, "where_works", works, style::FIELD_W - style::S6, |ui| {
            ui.selectable_value(&mut e.where_brian_works, "any".to_string(), "Any screen");
            ui.selectable_value(&mut e.where_brian_works, "other".to_string(), "Always the other screen");
        });
    });
    style::toggle_row(ui, "Shrink to a corner bar while running", "", &mut e.always_on_top_while_running);
    style::toggle_row(ui, "Reduce motion", "", c.reduce_motion);
    style::toggle_row(ui, "Run simple commands instantly", "Open, switch and scroll without asking Gemini.", &mut e.instant_commands);
    style::toggle_row(ui, "Watch the screen for faster steps", "Keeps track of the window in memory during a job, while listening, and for a minute after.", &mut e.hybrid);
    style::toggle_row(ui, "Verify results on this computer", "Before asking Gemini again.", &mut e.local_verify);
    style::toggle_row(ui, "Pause when I use Brian's window", "The window Brian is working in.", &mut e.pause_on_input);
    style::toggle_row(ui, "Use a stronger model when stuck", "A stronger free model, for a moment, when a step keeps failing.", &mut e.smart_when_stuck);
    let speech = |v: &str| if v == "gemini" { "Google Gemini" } else { "This computer (Whisper)" };
    let (chosen, note) = (speech(&e.stt), if e.stt == "gemini" { "Your voice is sent to Google. Used from the next start." } else { "Your voice stays here. Used from the next start." });
    style::row(ui, "Where speech becomes text", note, style::FIELD_W, |ui| {
        style::dropdown(ui, "stt", chosen, style::FIELD_W - style::S6, |ui| {
            for v in ["whisper", "gemini"] {
                ui.selectable_value(&mut e.stt, v.to_string(), speech(v));
            }
        });
    });
    style::toggle_row(ui, "Keep the microphone open before the talk key", "So the first word is not lost. Used from the next start.", &mut e.mic_preroll);
    number_row(ui, "Most steps in one job", "Brian stops a job that goes on longer.", &mut e.max_steps, 200);
    let mut secs = e.max_total_secs.min(3600) as u32;
    let before_secs = secs;
    number_row(ui, "Longest job in seconds", "", &mut secs, 3600);
    if secs != before_secs {
        e.max_total_secs = secs.max(30) as u64;
    }
    number_row(ui, "Most requests Brian sends a minute", "Brian waits rather than go over it.", &mut e.rpm_limit, 1000);
    style::toggle_row(ui, "Check memory before loading models", "Stops a model from filling up the computer.", &mut e.memory_guard);
    help_with_problems(ui, c);
    style::row(ui, "Quit Brian", "Closing the window only hides Brian to the star icon near the clock.", style::FIELD_W / 2.0, |ui| {
        if style::button(ui, "Quit Brian", Btn::Danger, None, true, None).clicked() {
            acts.push(SAct::Quit);
        }
    });
    if toml::to_string(&*c.edit).unwrap_or_default() != before {
        acts.push(SAct::GeneralChanged);
    }
}

pub const MODES: [(PermMode, &str, &str); 3] = [
    (PermMode::Ask, "Ask every time", "Every risky action asks first, every time."),
    (PermMode::Remember, "Ask once", "Asks the first time. Once you allow it, the same kind of action on the same site or app is not asked again."),
    (PermMode::Bypass, "Bypass permissions", "Never asks. Risky actions run right away."),
];

/// The same in a few words, for Home's Safety tile.
pub fn mode_means(m: PermMode) -> &'static str {
    match m {
        PermMode::Ask => "Asks before every risky action",
        PermMode::Remember => "Asks the first time for each kind of action",
        PermMode::Bypass => "Never asks",
    }
}

/// What choosing a mode asks for. Bypass is only ever requested: it needs its own confirmation.
pub fn choose(m: PermMode, live: PermMode) -> Option<SAct> {
    if m == live {
        None
    } else if m == PermMode::Bypass {
        Some(SAct::RequestBypass)
    } else {
        Some(SAct::SetMode(m))
    }
}

pub fn permissions(ui: &mut Ui, c: &mut SettingsCtx, acts: &mut Vec<SAct>) {
    style::muted(ui, "What Brian may do without asking: delete, send, buy, sign in or out, run commands.");
    let current = MODES.iter().find(|m| m.0 == c.live_mode).unwrap_or(&MODES[0]);
    style::row(ui, "Permission mode", current.2, style::FIELD_W, |ui| {
        style::dropdown(ui, "perm_mode", current.1, style::FIELD_W - style::S6, |ui| {
            for (m, label, desc) in MODES {
                if ui.selectable_label(c.live_mode == m, label).on_hover_text(desc).clicked() {
                    acts.extend(choose(m, c.live_mode));
                }
            }
        });
    });
    if c.bypass_confirm {
        style::card(ui, |ui| {
            style::pill(ui, "Please confirm", Tone::Peach);
            ui.add(egui::Label::new(RichText::new("Brian will delete, send, buy and run commands without asking. Esc still stops it.").color(WARNING())).wrap());
            ui.horizontal(|ui| {
                if style::button(ui, "Turn on", Btn::Primary, None, true, None).clicked() {
                    acts.push(SAct::ConfirmBypass);
                }
                if style::button(ui, "Cancel", Btn::Secondary, None, true, None).clicked() {
                    acts.push(SAct::CancelBypass);
                }
            });
        });
    }
    ui.add_space(style::S4);
    style::heading(ui, "Allowed permissions", style::T_SECTION);
    style::muted(ui, "Changing this list is only possible with the mouse, never by voice.");
    if c.allowed.is_empty() {
        style::muted(ui, "None yet. Allowing a risky action in \"Ask once\" mode adds it here.");
        return;
    }
    for (i, a) in c.allowed.iter().enumerate() {
        style::row(ui, &a.describe(), "", style::FIELD_W / 2.0, |ui| {
            if style::button(ui, "Remove", Btn::Secondary, None, true, None).clicked() {
                acts.push(SAct::RemoveAllowed(i));
            }
        });
    }
    let id = egui::Id::new("clear_allowed");
    let mut asking = ui.data_mut(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    style::row(ui, "Clear all", "Brian asks again for each of them.", style::FIELD_W, |ui| {
        if asking {
            if style::button(ui, "Cancel", Btn::Secondary, None, true, None).clicked() {
                asking = false;
            }
            if style::button(ui, "Yes, clear", Btn::Danger, None, true, None).clicked() {
                acts.push(SAct::ClearAllowed);
                asking = false;
            }
        } else if style::button(ui, "Clear all", Btn::Danger, None, true, None).clicked() {
            asking = true;
        }
    });
    ui.data_mut(|d| d.insert_temp(id, asking));
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::accesskit::Node;

    struct Page {
        ctx: egui::Context,
        edit: Settings,
        nodes: Vec<Node>,
        acts: Vec<SAct>,
        perms: bool,
        bypass_confirm: bool,
    }

    impl Page {
        fn new(perms: bool) -> Page {
            let ctx = egui::Context::default();
            crate::view::apply_theme(&ctx);
            ctx.enable_accesskit();
            Page { ctx, edit: Settings::default(), nodes: vec![], acts: vec![], perms, bypass_confirm: false }
        }
        fn frame(&mut self, events: Vec<egui::Event>) {
            let raw = egui::RawInput { events, screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 3000.0))), ..Default::default() };
            let (edit, acts, perms, bypass_confirm) = (&mut self.edit, &mut self.acts, self.perms, self.bypass_confirm);
            let (mut reduce, mut cursor, mut bub, mut show_key) = (false, true, true, false);
            let allowed = [crate::perms::Allowed { category: "send".into(), place: "example.com".into(), command: String::new() }];
            let mem = crate::view::MemView::default();
            let (mut mem_ui, mut rules_ui) = (crate::view::MemUi::default(), crate::view::RulesUi::default());
            let mut out = self.ctx.run_ui(raw, |ui| {
                let mut c = SettingsCtx { edit: &mut *edit, models: &[], mics: &[], show_key: &mut show_key, testing: false, test_msg: None, save_msg: None, live_mode: PermMode::Remember, allowed: &allowed, bypass_confirm, reduce_motion: &mut reduce, show_cursor: &mut cursor, bubble_on: &mut bub, talk_label: "F9", voice_reason: None, voice_note: None, pick: PickView::Idle, pick_msg: None, mem: &mem, mem_ui: &mut mem_ui, rules_ui: &mut rules_ui, dirty: false };
                if perms {
                    permissions(ui, &mut c, acts);
                } else {
                    general(ui, &mut c, acts);
                }
            });
            out.textures_delta.clear();
            if let Some(t) = out.platform_output.accesskit_update {
                self.nodes = t.nodes.into_iter().map(|(_, n)| n).collect();
            }
        }
        fn click(&mut self, label: &str) {
            self.frame(vec![]);
            let b = self.nodes.iter().find(|n| (n.label() == Some(label) || n.value() == Some(label)) && matches!(n.role(), egui::accesskit::Role::Button | egui::accesskit::Role::CheckBox)).and_then(|n| n.bounds()).unwrap_or_else(|| panic!("no {label}"));
            let p = egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
            let press = |pressed| egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            self.frame(vec![egui::Event::PointerMoved(p)]);
            self.frame(vec![press(true)]);
            self.frame(vec![press(false)]);
            self.frame(vec![]);
        }
    }

    #[test]
    fn every_toggle_saves_the_setting_its_tick_box_saved() {
        let fields: [(&str, fn(&Settings) -> bool); 8] = [
            ("Shrink to a corner bar while running", |s| s.always_on_top_while_running),
            ("Run simple commands instantly", |s| s.instant_commands),
            ("Watch the screen for faster steps", |s| s.hybrid),
            ("Verify results on this computer", |s| s.local_verify),
            ("Pause when I use Brian's window", |s| s.pause_on_input),
            ("Use a stronger model when stuck", |s| s.smart_when_stuck),
            ("Keep the microphone open before the talk key", |s| s.mic_preroll),
            ("Check memory before loading models", |s| s.memory_guard),
        ];
        let mut p = Page::new(false);
        p.frame(vec![]);
        assert!(p.acts.is_empty(), "showing the page saves nothing");
        for (name, get) in fields {
            let was = get(&p.edit);
            p.click(name);
            assert_ne!(get(&p.edit), was, "{name}");
            assert_eq!(p.acts, [SAct::GeneralChanged], "{name}");
            let mut live = Settings { allowed: vec![], permission_mode: "ask".into(), ..Default::default() };
            apply_general(&p.edit, &mut live);
            assert_eq!(get(&live), get(&p.edit), "{name}");
            assert_eq!(live.permission_mode, "ask", "General never touches permissions");
            p.acts.clear();
        }
    }

    #[test]
    fn what_advanced_held_that_matters_is_saved_from_general() {
        let mut edit = Settings::default();
        edit.stt = "gemini".into();
        edit.log_commands = !edit.log_commands;
        edit.log_level = "off".into();
        edit.max_steps = 7;
        edit.max_total_secs = 90;
        edit.rpm_limit = 3;
        edit.usage_rpd = 0;
        edit.jpeg_quality = 11;
        let mut live = Settings::default();
        apply_general(&edit, &mut live);
        assert_eq!((live.stt.as_str(), live.log_level.as_str(), live.max_steps, live.max_total_secs, live.rpm_limit), ("gemini", "off", 7, 90, 3));
        assert_eq!(live.log_commands, edit.log_commands);
        assert_eq!(live.usage_rpd, 1, "kept in range");
        assert_eq!(live.jpeg_quality, Settings::default().jpeg_quality, "only in settings.toml: General never writes it");
    }

    #[test]
    fn a_wrong_value_is_not_saved() {
        assert!(model_error("").is_some() && model_error("two words").is_some() && model_error("gemini-3.1-flash-lite").is_none());
        assert!(stop_key_error("nonsense key").is_some() && stop_key_error(&Settings::default().stop_key).is_none());
    }

    #[test]
    fn every_permission_choice_keeps_its_meaning() {
        assert_eq!(choose(PermMode::Ask, PermMode::Remember), Some(SAct::SetMode(PermMode::Ask)));
        assert_eq!(choose(PermMode::Remember, PermMode::Ask), Some(SAct::SetMode(PermMode::Remember)));
        assert_eq!(choose(PermMode::Bypass, PermMode::Ask), Some(SAct::RequestBypass), "never straight to bypass");
        assert_eq!(choose(PermMode::Ask, PermMode::Ask), None);
        let mut p = Page::new(true);
        p.click("Remove");
        assert_eq!(p.acts, [SAct::RemoveAllowed(0)]);
        p.acts.clear();
        p.click("Clear all");
        assert!(p.acts.is_empty(), "clearing asks first");
        p.click("Yes, clear");
        assert_eq!(p.acts, [SAct::ClearAllowed]);
        p.acts.clear();
        p.bypass_confirm = true;
        p.click("Turn on");
        assert_eq!(p.acts, [SAct::ConfirmBypass]);
    }
}
