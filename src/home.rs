//! Home: the talk card, the command pill and the bento grid; while a job runs or a permission card is open the grid
//! gives way to the live steps and the card. Draws from plain data only: showing it starts nothing.
use crate::style::{self, pal::*, Btn, Tone};
use crate::view::{self, Icon, MainView, UiAct};
use egui::{Align, Layout, Rect, RichText, Sense, Stroke, Ui, UiBuilder, Vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Working,
    Attention,
    NotSetUp,
    NotChecked,
}

impl Mark {
    pub fn word(self) -> &'static str {
        match self {
            Mark::Working => "Working",
            Mark::Attention => "Needs attention",
            Mark::NotSetUp => "Not set up",
            Mark::NotChecked => "Not checked",
        }
    }
    pub fn tone(self) -> Tone {
        match self {
            Mark::Working => Tone::Mint,
            Mark::Attention => Tone::Rose,
            Mark::NotSetUp | Mark::NotChecked => Tone::Neutral,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Part {
    /// the row of the Setup page this opens
    pub row: usize,
    pub name: &'static str,
    pub mark: Mark,
    pub reason: String,
    pub optional: bool,
}

#[derive(Clone, Debug)]
pub struct LastJob {
    pub id: u64,
    pub command: String,
    pub outcome: String,
    pub when: String,
}

#[derive(Clone, Debug, Default)]
pub struct HomeData {
    pub parts: Vec<Part>,
    /// one tone per job of today, oldest first
    pub today: Vec<Tone>,
    pub used: u64,
    pub limit: u32,
    /// Gemini is not used at all
    pub local: bool,
    pub voice_on: bool,
    pub voice_ok: bool,
    pub voice_name: String,
    /// None: memory is off
    pub memory: Option<usize>,
    pub mode: &'static str,
    pub mode_means: &'static str,
    pub rules: usize,
    pub last: Option<LastJob>,
}

/// How many parts work, out of those that count: an optional part never set up is not one of them.
pub fn counts(parts: &[Part]) -> (usize, usize) {
    let total = parts.iter().filter(|p| !(p.optional && p.mark == Mark::NotSetUp)).count();
    (parts.iter().filter(|p| p.mark == Mark::Working).count(), total)
}

/// "6 of 6 working".
pub fn summary(parts: &[Part]) -> String {
    let (ok, total) = counts(parts);
    format!("{ok} of {total} working")
}

/// Problems first, otherwise in the order of the Setup page.
pub fn ordered(parts: &[Part]) -> Vec<&Part> {
    let mut v: Vec<&Part> = parts.iter().collect();
    v.sort_by_key(|p| p.mark != Mark::Attention);
    v
}

pub fn jobs_text(n: usize) -> String {
    match n {
        0 => "No jobs yet".into(),
        1 => "1 job".into(),
        n => format!("{n} jobs"),
    }
}

/// "463 left" and the colour of the ring: peach from 80 %, rose at the limit.
pub fn gemini_text(used: u64, limit: u32) -> (String, Tone) {
    let left = (limit as u64).saturating_sub(used);
    let tone = if limit > 0 && used >= limit as u64 {
        Tone::Rose
    } else if limit > 0 && used * 100 >= limit as u64 * 80 {
        Tone::Peach
    } else {
        Tone::Lavender
    };
    (format!("{left} left"), tone)
}

pub fn outcome_tone(o: &str) -> Tone {
    match o {
        "Done" => Tone::Mint,
        "Failed" => Tone::Rose,
        "Denied" => Tone::Peach,
        _ => Tone::Neutral,
    }
}

pub fn memory_text(m: Option<usize>) -> String {
    match m {
        None => "Off".into(),
        Some(1) => "1 thing remembered".into(),
        Some(n) => format!("{n} things remembered"),
    }
}

pub fn rules_text(n: usize) -> String {
    match n {
        0 => "No rules of yours".into(),
        1 => "1 rule".into(),
        n => format!("{n} rules"),
    }
}

/// The one small line under the talk card: what Brian is doing.
pub fn state_line<'a>(v: &MainView<'a>) -> &'a str {
    if v.confirm.is_some() || v.waiting_answer {
        "Waiting for you\u{2026}"
    } else if v.recording {
        "Listening"
    } else if v.busy {
        "Working"
    } else if v.status == "Idle" {
        if v.standby { "Listening" } else { "Ready" }
    } else {
        v.status
    }
}

fn talk_card(ui: &mut Ui, v: &MainView) {
    let frame = style::card_frame().stroke(Stroke::new(style::S1 / 2.0, if v.recording { RECORD() } else { RAISED() }));
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(style::ICON_CIRCLE), Sense::hover());
            style::circle_icon(ui.painter(), r.center(), style::ICON_CIRCLE, if v.recording { RECORD() } else { LAVENDER() }, if v.recording { ON_PRIMARY() } else { ON_LAVENDER() }, if v.recording { Icon::Ear } else { Icon::Mic });
            ui.add_space(style::S2);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = style::ZERO;
                let title = if v.recording {
                    "Listening. Release to send".to_string()
                } else if v.waiting_answer && v.standby {
                    "Say \"Brian, allow it\" or \"deny\"".to_string()
                } else if v.waiting_answer {
                    format!("Hold {} and say yes, allow it or deny", v.ptt)
                } else if v.standby {
                    "Listening".to_string()
                } else {
                    view::talk_prompt(v.ptt)
                };
                style::heading(ui, &title, style::T_SECTION);
                let sub = if v.recording {
                    "Speak now."
                } else if v.waiting_answer {
                    "Your answer goes to the question below."
                } else if v.standby {
                    "Say \"Brian\" and then what you want."
                } else {
                    "Double-click the bubble to start and stop talking."
                };
                style::muted(ui, sub);
                ui.label(RichText::new(state_line(v)).size(style::T_MUTED).color(ACCENT()));
            });
        });
        if v.recording {
            style::progress(ui, v.level * 3.0, ACCENT());
        }
    });
}

fn command_row(ui: &mut Ui, v: &mut MainView, acts: &mut Vec<UiAct>) {
    egui::Frame::new().fill(RAISED()).corner_radius(style::R_PANEL).inner_margin(egui::Margin::same(style::S1 as i8 + 2)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let paused = v.status.starts_with("Paused");
        let run_w = style::BUTTON_H * 2.0;
        let stop_w = if v.busy { run_w + style::S4 } else { style::ZERO };
        let cont_w = if paused { run_w * 2.0 } else { style::ZERO };
        let beside = ui.available_width() - run_w - stop_w - cont_w - style::S6 * 2.0;
        // too narrow for a readable box beside the buttons: they go under it
        let under = beside < style::FIELD_W;
        let enter = std::cell::Cell::new(false);
        let field = |ui: &mut Ui, w: f32, v: &mut MainView| {
            ui.add_space(style::S2);
            let te = ui.add_sized([w, style::BUTTON_H], egui::TextEdit::singleline(v.input).hint_text("Or type a command").frame(egui::Frame::NONE).vertical_align(Align::Center));
            enter.set(te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("rect_text_field"), te.rect));
            te
        };
        let buttons = |ui: &mut Ui, v: &MainView, acts: &mut Vec<UiAct>| {
            let can = !v.busy && !v.recording && !v.input.trim().is_empty();
            if v.busy && style::button(ui, "Stop", Btn::Primary, Some(Icon::Square), true, Some(stop_w)).clicked() {
                acts.push(UiAct::Stop);
            }
            if paused && style::button(ui, "Continue", Btn::Primary, None, true, Some(cont_w)).clicked() {
                acts.push(UiAct::Continue);
            }
            let run = style::button(ui, "Run", if v.busy { Btn::Secondary } else { Btn::Primary }, None, can, Some(run_w));
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("rect_run"), run.rect));
            let go = run.clicked() || (enter.get() && can);
            if go {
                acts.push(UiAct::Run);
            }
            go
        };
        if under {
            let te = ui.horizontal(|ui| {
                let w = ui.available_width() - style::S2;
                field(ui, w, v)
            }).inner;
            let go = ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), style::BUTTON_H), Layout::right_to_left(Align::Center), |ui| buttons(ui, v, acts)).inner;
            if go {
                te.request_focus();
            }
        } else {
            ui.horizontal(|ui| {
                let w = (ui.available_width() - run_w - stop_w - cont_w - style::S4).max(style::FIELD_W / 2.0);
                let te = field(ui, w, v);
                if ui.with_layout(Layout::right_to_left(Align::Center), |ui| buttons(ui, v, acts)).inner {
                    te.request_focus();
                }
            });
        }
    });
}

fn warn(ui: &mut Ui, text: &str) {
    ui.horizontal_top(|ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::splat(style::S4), Sense::hover());
        view::icon(ui.painter(), Icon::Warn, r.center(), style::S2, WARNING());
        ui.add(egui::Label::new(RichText::new(text).color(WARNING()).size(style::T_MUTED)).wrap());
    });
}

/// One tile of the grid. A tile with `open` set is a button as a whole; what is inside it stays on top.
fn tile(ui: &mut Ui, rect: Rect, id: &str, fill: egui::Color32, open: Option<&str>, add: impl FnOnce(&mut Ui)) -> bool {
    let mut clicked = false;
    let hovered = open.is_some_and(|label| {
        let r = ui.interact(rect, ui.id().with(("tile", id)), Sense::click());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
        clicked = r.clicked();
        if r.has_focus() {
            ui.painter().rect_stroke(rect.expand(style::S1 / 2.0), style::R_CARD, Stroke::new(style::S1 / 2.0, ACCENT()), egui::StrokeKind::Outside);
        }
        r.on_hover_cursor(egui::CursorIcon::PointingHand).hovered()
    });
    ui.painter().rect_filled(rect, style::R_CARD, fill);
    if hovered {
        ui.painter().rect_stroke(rect, style::R_CARD, Stroke::new(style::S1 / 2.0, LAVENDER()), egui::StrokeKind::Inside);
    }
    let inner = rect.shrink2(Vec2::new(style::S4, style::S3));
    // a child that takes no room of its own: the grid already allocated it
    let mut child = ui.new_child(UiBuilder::new().max_rect(inner).id_salt(id).layout(Layout::top_down(Align::Min)));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    child.style_mut().interaction.selectable_labels = false;
    child.spacing_mut().item_spacing.y = style::S1 / 2.0;
    add(&mut child);
    clicked
}

fn title(ui: &mut Ui, t: &str) {
    let r = style::strong(ui, t, style::T_CARD);
    ui.add(egui::Label::new(r).truncate());
}

fn line(ui: &mut Ui, t: &str) {
    ui.add(egui::Label::new(RichText::new(t).size(style::T_MUTED).color(MUTED())).truncate());
}

fn setup_tile(ui: &mut Ui, d: &HomeData, acts: &mut Vec<UiAct>) {
    let (ok, total) = counts(&d.parts);
    ui.horizontal(|ui| {
        style::ring(ui, ok as f32 / total.max(1) as f32, SUCCESS(), &ok.to_string(), style::BUTTON_H);
        ui.vertical(|ui| {
            title(ui, "Setup");
            line(ui, &summary(&d.parts));
        });
    });
    ui.add_space(style::S1);
    let h = (ui.available_height() / d.parts.len().max(1) as f32).min(style::S6);
    for p in ordered(&d.parts) {
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::click());
        let says = format!("{}: {}", p.name, p.mark.word());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, says.clone()));
        let pt = ui.painter();
        if resp.hovered() || resp.has_focus() {
            pt.rect_filled(rect.expand2(Vec2::new(style::S1, style::ZERO)), style::R_CTRL, TILE());
        }
        let y = rect.center().y;
        let col = if p.mark.tone() == Tone::Neutral { MUTED() } else { p.mark.tone().mark() };
        pt.circle_filled(egui::pos2(rect.left() + style::S1, y), style::S1, col);
        let name = pt.layout_no_wrap(p.name.to_string(), style::regular(style::T_MUTED), TEXT());
        let word = pt.layout_no_wrap(p.mark.word().to_string(), style::regular(style::T_MUTED), col);
        let name_x = rect.left() + style::S4;
        let word_x = rect.right() - word.size().x;
        let reason_x = name_x + name.size().x + style::S2;
        pt.galley(egui::pos2(name_x, y - name.size().y / 2.0), name, TEXT());
        pt.galley(egui::pos2(word_x, y - word.size().y / 2.0), word, col);
        if !p.reason.is_empty() && p.mark == Mark::Attention {
            let room = word_x - style::S2 - reason_x;
            if room > style::S6 {
                let mut job = egui::text::LayoutJob::simple_singleline(p.reason.clone(), style::regular(style::T_MUTED), MUTED());
                job.wrap = egui::text::TextWrapping::truncate_at_width(room);
                let g = pt.layout_job(job);
                pt.galley(egui::pos2(reason_x, y - g.size().y / 2.0), g, MUTED());
            }
        }
        if resp.on_hover_text(if p.reason.is_empty() { p.mark.word() } else { &p.reason }).clicked() {
            acts.push(UiAct::OpenPart(p.row));
        }
    }
}

fn grid(ui: &mut Ui, v: &MainView, d: &HomeData, acts: &mut Vec<UiAct>) {
    let width = ui.available_width();
    let cols = style::columns(width);
    // setup, today, gemini, listening, voice, memory, safety
    let spans = [(2, 2), (2, 1), (1, 1), (1, 1), (1, 1), (1, 1), (2, 1)];
    let placed = style::bento(&spans, cols);
    let rows = placed.iter().map(|p| p.1 + p.3).max().unwrap_or(0);
    let h = rows as f32 * style::GRID_ROW + (rows as f32 - 1.0) * style::GAP;
    let (area, _) = ui.allocate_exact_size(Vec2::new(width, h), Sense::hover());
    let at = |i: usize| style::bento_rect(area.min, width, cols, style::GRID_ROW, placed[i]);
    if tile(ui, at(0), "setup", RAISED(), Some("Setup"), |ui| setup_tile(ui, d, acts)) {
        acts.push(UiAct::OpenPart(ordered(&d.parts).first().filter(|p| p.mark == Mark::Attention).map_or(usize::MAX, |p| p.row)));
    }
    if tile(ui, at(1), "today", RAISED(), Some("Today"), |ui| {
        title(ui, "Today");
        ui.label(style::strong(ui, jobs_text(d.today.len()), style::T_PAGE));
        style::dots(ui, &d.today, 20);
    }) {
        acts.push(UiAct::OpenActivity);
    }
    tile(ui, at(2), "gemini", LAV_BG(), None, |ui| {
        title(ui, "Gemini");
        if d.local {
            line(ui, "Using the local model");
            return;
        }
        let (left, tone) = gemini_text(d.used, d.limit);
        ui.add_space(style::S1);
        ui.horizontal(|ui| {
            style::ring(ui, d.used as f32 / d.limit.max(1) as f32, tone.mark(), &d.used.to_string(), style::ICON_CIRCLE);
            ui.vertical(|ui| {
                ui.label(style::strong(ui, left, style::T_BODY));
                line(ui, &format!("of {} today", d.limit));
            });
        });
    });
    tile(ui, at(3), "listening", RAISED(), None, |ui| {
        title(ui, "Listening");
        ui.add_space(style::S1);
        let mut on = v.standby;
        ui.horizontal(|ui| {
            if style::toggle(ui, &mut on, "Hands-free listening", true).changed() {
                acts.push(UiAct::ToggleListening);
            }
            ui.label(RichText::new(if v.standby { "On" } else { "Off" }).size(style::T_BODY).color(TEXT()));
        });
        ui.add_space(style::S1);
        line(ui, &format!("Talk key {}", v.ptt));
    });
    tile(ui, at(4), "voice", RAISED(), None, |ui| {
        title(ui, "Voice");
        ui.add_space(style::S1);
        let mut on = d.voice_on && d.voice_ok;
        ui.horizontal(|ui| {
            if style::toggle(ui, &mut on, "Spoken replies", d.voice_ok).changed() {
                acts.push(UiAct::SetVoice(on));
            }
            ui.label(RichText::new(if on { "On" } else { "Off" }).size(style::T_BODY).color(TEXT()));
        });
        ui.add_space(style::S1);
        line(ui, if d.voice_ok { &d.voice_name } else { "Not set up" });
    });
    if tile(ui, at(5), "memory", RAISED(), Some("Memory"), |ui| {
        title(ui, "Memory");
        ui.add_space(style::S1);
        match d.memory {
            Some(n) => {
                ui.label(style::strong(ui, n.to_string(), style::T_PAGE));
                line(ui, if n == 1 { "thing remembered" } else { "things remembered" });
            }
            None => {
                ui.label(style::strong(ui, "Off", style::T_PAGE));
            }
        }
    }) {
        acts.push(UiAct::OpenMemory);
    }
    if tile(ui, at(6), "safety", RAISED(), Some("Safety"), |ui| {
        title(ui, "Safety");
        ui.add(egui::Label::new(RichText::new(d.mode).size(style::T_BODY).color(if v.bypass { WARNING() } else { TEXT() })).wrap());
        ui.add(egui::Label::new(RichText::new(d.mode_means).size(style::T_MUTED).color(MUTED())).wrap());
        line(ui, &rules_text(d.rules));
    }) {
        acts.push(UiAct::OpenPermissions);
    }
}

fn last_job(ui: &mut Ui, d: &HomeData, acts: &mut Vec<UiAct>) {
    let Some(j) = &d.last else { return };
    style::card(ui, |ui| {
        ui.horizontal(|ui| {
            title(ui, "Last job");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                style::pill(ui, &j.outcome, outcome_tone(&j.outcome));
                style::muted(ui, &j.when);
            });
        });
        ui.horizontal(|ui| {
            let w = (ui.available_width() - style::FIELD_W / 2.0).max(style::FIELD_W / 2.0);
            ui.allocate_ui(Vec2::new(w, style::S4), |ui| {
                ui.set_width(w);
                ui.add(egui::Label::new(RichText::new(&j.command).size(style::T_BODY).color(TEXT())).truncate());
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if style::link(ui, "More details").clicked() {
                    acts.push(UiAct::OpenJob(j.id));
                }
            });
        });
    });
}

/// The live view: what Brian is doing, step by step, and the finished result until it is closed.
fn live(ui: &mut Ui, v: &mut MainView, acts: &mut Vec<UiAct>) {
    style::card(ui, |ui| {
        ui.horizontal(|ui| {
            title(ui, if v.busy { "What Brian is doing" } else { "Result" });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !v.busy && v.confirm.is_none() && style::link(ui, "Close").clicked() {
                    acts.push(UiAct::CloseResult);
                }
                if style::more_link(ui, *v.details) {
                    *v.details = !*v.details;
                }
            });
        });
        ui.add_space(style::S2);
        let shown: Vec<_> = v.rows.iter().filter(|r| view::row_visible(r.kind, *v.details)).collect();
        if shown.is_empty() {
            style::muted(ui, "Nothing to show yet.");
        }
        for r in shown {
            ui.scope(|ui| {
                ui.set_opacity(r.alpha.clamp(0.0, 1.0));
                view::row(ui, r, *v.details);
            });
        }
    });
}

pub fn draw(ui: &mut Ui, v: &mut MainView) -> Vec<UiAct> {
    let mut acts = Vec::new();
    let working = v.busy || v.confirm.is_some() || v.live;
    egui::ScrollArea::vertical().id_salt("home").auto_shrink([false, false]).stick_to_bottom(working).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = style::GAP;
        if v.bypass {
            warn(ui, "Bypass is on. Brian will not ask before risky actions.");
        }
        if let Some(e) = v.hotkey_err {
            warn(ui, e);
        }
        if let Some(note) = v.slow_note {
            warn(ui, note);
        }
        talk_card(ui, v);
        command_row(ui, v, &mut acts);
        // every saved key was refused: the way to the key part stands next to the line that says so
        let refused = crate::keys::ALL_REFUSED;
        if v.rows.iter().any(|r| r.text.contains(refused)) || v.say.is_some_and(|(_, t)| t.contains(refused)) {
            if style::button(ui, "Open your Gemini key", Btn::Primary, None, true, None).clicked() {
                acts.push(UiAct::OpenPart(0));
            }
        }
        if let Some((k, t)) = v.say {
            view::say_card(ui, k, t);
        }
        if let Some((id, text)) = v.saved {
            style::card(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.add(egui::Label::new(RichText::new(view::clip(text, 120)).size(style::T_BODY)).wrap());
                    if style::button(ui, "Undo", Btn::Secondary, None, true, None).clicked() {
                        acts.push(UiAct::UndoSaved(id));
                    }
                    if style::button(ui, "OK", Btn::Quiet, None, true, None).clicked() {
                        acts.push(UiAct::DismissSaved);
                    }
                });
            });
        }
        if working {
            if let Some(cf) = &v.confirm {
                view::permission_card(ui, cf, &mut acts);
            }
            live(ui, v, &mut acts);
        } else {
            let d = v.data;
            grid(ui, v, d, &mut acts);
            last_job(ui, d, &mut acts);
        }
    });
    acts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::{ConfirmInfo, RowKind, ViewRow};

    fn part(row: usize, mark: Mark) -> Part {
        Part { row, name: "Speech", mark, reason: String::new(), optional: false }
    }

    #[test]
    fn the_tiles_say_what_the_made_up_state_says() {
        let p = [part(0, Mark::Working), part(1, Mark::Attention), part(2, Mark::NotChecked)];
        assert_eq!(summary(&p), "1 of 3 working", "never counted as working without a check");
        assert_eq!(ordered(&p).iter().map(|p| p.row).collect::<Vec<_>>(), [1, 0, 2], "problems first");
        assert_eq!((jobs_text(0), jobs_text(1), jobs_text(4)), ("No jobs yet".into(), "1 job".into(), "4 jobs".into()));
        assert_eq!(gemini_text(37, 500), ("463 left".into(), Tone::Lavender));
        assert_eq!(gemini_text(400, 500).1, Tone::Peach);
        assert_eq!(gemini_text(500, 500), ("0 left".into(), Tone::Rose));
        assert_eq!(memory_text(None), "Off");
        assert_eq!(memory_text(Some(42)), "42 things remembered");
        assert_eq!(rules_text(2), "2 rules");
        let extra = |mark| Part { optional: true, ..part(4, mark) };
        assert_eq!(summary(&[part(0, Mark::Working), extra(Mark::NotSetUp), extra(Mark::Working)]), "2 of 2 working", "an extra never set up is not counted");
        assert_eq!(summary(&[part(0, Mark::NotSetUp), extra(Mark::Attention)]), "0 of 2 working", "a needed part and a broken extra are");
    }

    /// What a screen reader hears from Home in a made-up state.
    pub(crate) fn heard(busy: bool, card: bool, live: bool) -> String {
        let ctx = egui::Context::default();
        crate::view::apply_theme(&ctx);
        ctx.enable_accesskit();
        let d = HomeData { parts: vec![part(1, Mark::Attention)], mode: "Asks once", ..Default::default() };
        let rows = [ViewRow { kind: RowKind::Ok, text: "Opened Notepad", detail: "", alpha: 1.0 }];
        let (mut details, mut input, mut gear) = (false, String::new(), Rect::NOTHING);
        let confirm = card.then_some(ConfirmInfo { id: 1, desc: "Send it?", remember: None, hint: "" });
        let mut v = MainView { data: &d, live, face: None, state: crate::view::Face::Idle, status: "Idle", slow_note: None, ptt: "F9", recording: false, busy, bypass: false, hotkey_err: None, waiting_answer: card, say: None, level: 0.0, confirm, rows: &rows, details: &mut details, input: &mut input, gear_rect: &mut gear, reduce_motion: true, saved: None, standby: false };
        let mut text = String::new();
        for _ in 0..2 {
            let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(900.0, 1400.0))), ..Default::default() };
            let mut out = ctx.run_ui(raw, |ui| {
                assert!(draw(ui, &mut v).is_empty(), "showing Home asks for nothing: no check, no request, no microphone");
            });
            out.textures_delta.clear();
            if let Some(t) = out.platform_output.accesskit_update {
                text = t.nodes.into_iter().map(|(_, n)| format!("{}|{}\n", n.label().unwrap_or(""), n.value().unwrap_or(""))).collect();
            }
        }
        text
    }

    #[test]
    fn every_key_refused_shows_the_way_to_the_key_part() {
        let ctx = egui::Context::default();
        crate::view::apply_theme(&ctx);
        ctx.enable_accesskit();
        let d = HomeData::default();
        let rows = [ViewRow { kind: RowKind::Ok, text: crate::keys::ALL_REFUSED, detail: "", alpha: 1.0 }];
        let (mut details, mut input, mut gear) = (false, String::new(), Rect::NOTHING);
        let mut v = MainView { data: &d, live: true, face: None, state: crate::view::Face::Idle, status: "Idle", slow_note: None, ptt: "F9", recording: false, busy: false, bypass: false, hotkey_err: None, waiting_answer: false, say: None, level: 0.0, confirm: None, rows: &rows, details: &mut details, input: &mut input, gear_rect: &mut gear, reduce_motion: true, saved: None, standby: false };
        let mut out = ctx.run_ui(Default::default(), |ui| {
            draw(ui, &mut v);
        });
        out.textures_delta.clear();
        let nodes = out.platform_output.accesskit_update.unwrap().nodes;
        assert!(nodes.iter().any(|(_, n)| n.label() == Some("Open your Gemini key")));
    }

    #[test]
    fn the_grid_gives_way_to_the_job_and_comes_back() {
        let idle = heard(false, false, false);
        assert!(idle.contains("Speech: Needs attention") && idle.contains("Safety") && !idle.contains("Stop|"), "{idle}");
        for (busy, card, live) in [(true, false, false), (true, true, false), (false, false, true)] {
            let t = heard(busy, card, live);
            assert!(t.contains("Opened Notepad") && t.contains("More details") && !t.contains("Safety"), "{t}");
            assert_eq!(t.contains("Allow once"), card);
            assert_eq!(t.contains("Close|"), !busy, "a result can be closed, a running job cannot");
        }
    }
}
