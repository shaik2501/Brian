//! The short guide a new user sees once, right after the setup: how to use Brian, and what makes him faster.
//! It is information, not a gate. The Setup page opens it again. `draw` shows only what it is given, so it can be
//! rendered and clicked without a window.
use crate::pages::Page;
use crate::settings::Settings;
use crate::setup::Step;
use crate::style::{self, Btn, Tone};
use crate::view::Section;
use egui::{Ui, Vec2};
use std::path::Path;

/// Beside the settings: the guide has been shown.
const MARKER: &str = "guide-seen";

/// A marker that is there in any form, or cannot be read, counts as seen.
pub fn seen(dir: &Path) -> bool {
    match std::fs::symlink_metadata(dir.join(MARKER)) {
        Ok(_) => true,
        Err(e) => e.kind() != std::io::ErrorKind::NotFound,
    }
}

pub fn mark_seen(dir: &Path) {
    let _ = std::fs::write(dir.join(MARKER), "shown\n");
}

/// What this computer has: looked at once, when the guide opens.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Machine {
    pub nvidia: bool,
    /// Whisper and its model are installed
    pub speech: bool,
    /// the installed Whisper is the NVIDIA build
    pub speech_on_card: bool,
    /// the voice detector of hands-free listening is installed
    pub voice_detector: bool,
    /// Everything and ES are there
    pub search: bool,
}

/// The guide that is open.
#[derive(Clone, Copy, Debug)]
pub struct Guide {
    /// 0 = how to use Brian, 1 = make Brian faster
    pub page: usize,
    /// opened again from the Setup page: closing goes back there
    pub reopened: bool,
    pub machine: Machine,
}

/// The guide is not drawn while there is something of Brian's own to see; it comes back when that is closed.
pub fn steps_aside(busy: bool, permission: bool, question: bool, recording: bool, result: bool, error: bool) -> bool {
    busy || permission || question || recording || result || error
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Next,
    Back,
    Close,
    SpeechStep,
    SearchStep,
    General,
    Voice,
}

/// Where a row's button leads: the page, then the setup step or the settings section.
pub fn destination(a: Act) -> Option<(Page, Option<Step>, Option<Section>)> {
    match a {
        Act::SpeechStep => Some((Page::Setup, Some(Step::Speech), None)),
        Act::SearchStep => Some((Page::Setup, Some(Step::Extras), None)),
        Act::General => Some((Page::Settings, None, Some(Section::General))),
        Act::Voice => Some((Page::Settings, None, Some(Section::Voice))),
        Act::Next | Act::Back | Act::Close => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Recommended,
    NotSetUp,
    Off,
    On,
    NeedsCard,
}

impl State {
    pub fn word(self) -> &'static str {
        match self {
            State::Recommended => "Recommended",
            State::NotSetUp => "Not set up",
            State::Off => "Off",
            State::On => "On",
            State::NeedsCard => "Needs an NVIDIA card",
        }
    }
    fn tone(self) -> Tone {
        match self {
            State::Recommended => Tone::Lavender,
            State::On => Tone::Mint,
            State::NeedsCard => Tone::Peach,
            State::NotSetUp | State::Off => Tone::Neutral,
        }
    }
}

#[derive(Debug)]
pub struct Row {
    pub name: &'static str,
    pub line: &'static str,
    pub state: State,
    pub button: &'static str,
    pub act: Act,
}

fn row(name: &'static str, line: &'static str, state: State, act: Act) -> Row {
    let button = if matches!(act, Act::SpeechStep | Act::SearchStep) { "Open setup" } else { "Open settings" };
    Row { name, line, state, button, act }
}

/// The ways to make Brian faster: the recommended ones first, otherwise the most useful first.
pub fn rows(m: &Machine, s: &Settings) -> Vec<Row> {
    let whisper = s.stt == "whisper";
    let here = whisper && m.speech;
    // installed, but the setting sends the voice to Google: the setting is what to change
    let speech_act = if m.speech && !whisper { Act::General } else { Act::SpeechStep };
    let card = if !m.nvidia {
        row("Speech on an NVIDIA card", "An NVIDIA card turns your words into text much faster than the processor does.", State::NeedsCard, speech_act)
    } else if !here {
        row("Speech on your NVIDIA card", "Whisper on the card turns your words into text much faster than the processor does.", State::Recommended, speech_act)
    } else if !m.speech_on_card {
        row("Speech on your NVIDIA card", "The Whisper installed here is for the processor: remove its folder, then install speech again.", State::Recommended, Act::SpeechStep)
    } else {
        row("Speech on your NVIDIA card", "Whisper on the card turns your words into text much faster than the processor does.", State::On, Act::SpeechStep)
    };
    let on = |yes: bool| if yes { State::On } else { State::Recommended };
    let instant = row("Run simple commands instantly", "Opening an app or a site, switching and scrolling happen without asking Gemini.", on(s.instant_commands), Act::General);
    let loaded = if !here {
        row("Keep speech loaded", "With speech on this PC, it can stay ready for your next command.", State::NotSetUp, speech_act)
    } else if s.free_idle_memory {
        row("Keep speech loaded", "Turn off \"Free memory when idle\", so a command after a break does not wait for speech to load.", State::Recommended, Act::Voice)
    } else {
        row("Keep speech loaded", "Speech stays ready after a break, unless memory runs low.", State::On, Act::Voice)
    };
    let verify = row("Verify results on this computer", "Brian can see that a job is done without asking Gemini again.", on(s.local_verify), Act::General);
    let search = row("Faster file search", "With Everything and ES, files are found by name without going through every folder.", if m.search { State::On } else { State::NotSetUp }, Act::SearchStep);
    let hybrid = row("Hybrid mode", "Brian watches the screen so steps can start sooner. It is new and has had little testing.", if s.hybrid { State::On } else { State::Off }, Act::General);
    let mut all = vec![card, instant, loaded, verify, search, hybrid];
    // and what this computer cannot use goes last
    all.sort_by_key(|r| (r.state != State::Recommended, r.state == State::NeedsCard));
    all
}

pub const NOTES: [&str; 2] = ["Extra Gemini keys are only a backup. They do not make Brian faster or raise the free limit.", "Running the screen model on your own PC is for privacy. It is usually slower."];

pub const EXAMPLES: [&str; 5] = ["Open Notepad and write a shopping list: milk, bread, eggs.", "Search the web for the weather in London tomorrow.", "Open YouTube and search for lo-fi music.", "Open my Downloads folder.", "Scroll down."];

/// What leaves the computer, as the settings and what is installed have it.
pub fn privacy(m: &Machine, s: &Settings) -> &'static str {
    if s.vision_engine == "local" {
        "Nothing is sent to Google: the screen model runs on this computer."
    } else if s.stt == "whisper" && m.speech {
        "Screenshots and commands go to Google Gemini; on the free tier people may review them. Speech is turned into text here (by Gemini if Whisper cannot run)."
    } else {
        "Screenshots, commands and your voice go to Google Gemini; on the free tier people may review them."
    }
}

fn card(ui: &mut Ui, title: &str, lines: impl FnOnce(&mut Ui)) {
    style::card(ui, |ui| {
        ui.spacing_mut().item_spacing.y = style::S2;
        style::heading(ui, title, style::T_CARD);
        lines(ui);
    });
}

fn how_to(ui: &mut Ui, m: &Machine, s: &Settings) {
    let talk = crate::hotkey::display_hotkey(&s.push_to_talk);
    let stop = crate::hotkey::display_hotkey(&s.stop_key);
    card(ui, "Give a command", |ui| {
        style::body(ui, &format!("Hold {talk}, speak, then let go."));
        style::body(ui, &format!("Hands-free: tap {talk} twice, then begin with \"Brian\", as in \"Brian, open Notepad\". Say \"Brian, end listening\" to stop."));
        if !(s.stt == "whisper" && m.speech && m.voice_detector) {
            style::muted(ui, "Hands-free needs the Speech and Hands-free parts of Setup.");
        }
        style::body(ui, "Or type on Home and press Run.");
    });
    card(ui, "You stay in charge", |ui| {
        style::body(ui, &format!("Press {stop} to stop the job at once. Press it twice to stop everything."));
        style::body(ui, if s.mode() == crate::perms::PermMode::Bypass {
            "Permissions is set to Bypass: Brian does not ask before risky things."
        } else {
            "Brian asks before risky things, such as sending, buying or deleting."
        });
    });
    card(ui, "Try saying", |ui| {
        for e in EXAMPLES {
            style::body(ui, &format!("\"{e}\""));
        }
    });
    style::muted(ui, privacy(m, s));
}

fn faster(ui: &mut Ui, m: &Machine, s: &Settings, act: &mut Option<Act>) {
    for r in rows(m, s) {
        row_card(ui, &r, act);
    }
    for n in NOTES {
        style::muted(ui, n);
    }
}

fn row_card(ui: &mut Ui, r: &Row, act: &mut Option<Act>) {
    style::card_frame().inner_margin(egui::Margin::symmetric(style::S4 as i8, style::S3 as i8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = style::S2;
        style::heading(ui, r.name, style::T_CARD);
        style::body(ui, r.line);
        ui.horizontal_wrapped(|ui| {
            let b = style::button(ui, r.button, Btn::Secondary, None, true, None);
            // several rows have the same words on their button: a screen reader hears which one it is
            let said = format!("{}: {}", r.button, r.name);
            b.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, said.clone()));
            if b.clicked() {
                *act = Some(r.act);
            }
            style::pill(ui, r.state.word(), r.state.tone());
        });
    });
}

pub fn draw(ui: &mut Ui, g: &Guide, s: &Settings) -> Option<Act> {
    let mut act = None;
    let w = ui.available_width().min(style::COLUMN_W);
    let side = (ui.available_width() - w) / 2.0;
    ui.horizontal_top(|ui| {
        ui.add_space(side);
        ui.vertical(|ui| {
            ui.set_width(w);
            ui.spacing_mut().item_spacing.y = style::S2;
            ui.horizontal(|ui| {
                style::badge(ui, style::BUTTON_H);
                ui.add_space(style::S1);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = style::ZERO;
                    style::heading(ui, if g.page == 0 { "How to use Brian" } else { "Make Brian faster" }, style::T_SECTION);
                    style::muted(ui, &format!("{} of 2", g.page + 1));
                });
            });
            // the buttons stay in sight below; only the text scrolls
            let room = (ui.available_height() - style::BUTTON_H - style::S4).max(style::BUTTON_H);
            ui.scope(|ui| {
                ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
                egui::ScrollArea::vertical().id_salt(("guide", g.page)).animated(false).max_height(room).auto_shrink([false, false]).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = style::S2;
                    let (down, up) = ui.input(|i| (i.key_pressed(egui::Key::ArrowDown) || i.key_pressed(egui::Key::PageDown), i.key_pressed(egui::Key::ArrowUp) || i.key_pressed(egui::Key::PageUp)));
                    if down || up {
                        ui.scroll_with_delta(Vec2::new(style::ZERO, if down { -style::GRID_ROW } else { style::GRID_ROW }));
                    }
                    if g.page == 0 {
                        how_to(ui, &g.machine, s);
                    } else {
                        faster(ui, &g.machine, s, &mut act);
                    }
                });
            });
            ui.horizontal(|ui| {
                let (left, left_act) = match (g.page, g.reopened) {
                    (0, false) => ("Skip", Act::Close),
                    (0, true) => ("Close", Act::Close),
                    _ => ("Back", Act::Back),
                };
                if style::button(ui, left, Btn::Secondary, None, true, None).clicked() {
                    act = Some(left_act);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.set_min_height(style::BUTTON_H);
                    let (main, main_act) = match (g.page, g.reopened) {
                        (0, _) => ("Next", Act::Next),
                        (_, false) => ("Start using Brian", Act::Close),
                        (_, true) => ("Done", Act::Close),
                    };
                    if style::button(ui, main, Btn::Primary, None, true, None).clicked() {
                        act = Some(main_act);
                    }
                });
            });
        });
    });
    act
}

#[cfg(test)]
#[path = "guide_tests.rs"]
mod tests;
