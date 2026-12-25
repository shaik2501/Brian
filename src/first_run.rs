//! The first run: one centred column with every step as a card. Only the current step is open; a passed one is
//! ticked and folds up, a later one is greyed. There is no other way out.
use super::*;
use crate::style::{self, Btn};

fn plain(step: Step) -> &'static str {
    match step {
        Step::Key => "So Brian can see your screen and decide what to do.",
        Step::Speech => "Turns what you say into text, on this computer.",
        Step::Mic => "So you can talk to Brian.",
        Step::Vad => "Say \"Brian\" instead of pressing a key.",
        Step::Extras => "Optional. Brian works without them.",
        Step::Ready => "Start using Brian.",
    }
}

/// The steps the ring counts: every one but Ready.
const COUNTED: usize = 5;

/// How many steps are finished: passed checks, and Extras once Ready is reached. A skipped one is not.
pub(super) fn finished(current: Step, marks: &Marks) -> usize {
    Step::ALL.iter().take(COUNTED).filter(|s| look(**s, current, marks) == Look::Done).count()
}

pub(super) fn ring_text(current: Step, marks: &Marks) -> String {
    format!("{} of {COUNTED} done", finished(current, marks))
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Look {
    Done,
    Now,
    /// not reached yet
    Ahead,
    /// left with "Do this later"
    Skipped,
}

pub(super) fn look(step: Step, current: Step, marks: &Marks) -> Look {
    let i = step.index();
    if step == current {
        Look::Now
    } else if step != Step::Extras && step != Step::Ready && marks.passed[i] {
        Look::Done
    } else if marks.later[i] {
        Look::Skipped
    } else if step == Step::Extras && current == Step::Ready {
        Look::Done
    } else {
        Look::Ahead
    }
}

/// The word at the right of a step's card: nothing for a step not reached, but the one that comes next.
fn state_word(step: Step, current: Step, look: Look) -> &'static str {
    match look {
        Look::Done => "Done",
        Look::Skipped => "Skipped for now",
        Look::Ahead if step.index() == current.index() + 1 => "Next up",
        Look::Now | Look::Ahead => "",
    }
}

/// What the folded card of a passed step says: the result of its check, when there is one.
fn result<'a>(s: &'a SetupUi, step: Step) -> Option<&'a str> {
    let c = match step {
        Step::Key => &s.key_check,
        Step::Speech => &s.speech,
        Step::Mic => &s.mic,
        Step::Vad => &s.vad,
        _ => return None,
    };
    match c {
        Check::Passed(t) if !t.is_empty() => Some(t),
        _ => None,
    }
}

/// The head of a step's card. Returns true when a finished or skipped step was clicked.
fn head(ui: &mut egui::Ui, s: &SetupUi, step: Step, look: Look, can_open: bool) -> bool {
    let open = can_open && look != Look::Now;
    let h = style::ICON_CIRCLE;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), if open { egui::Sense::click() } else { egui::Sense::hover() });
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, open, step.name()));
    let line = match look {
        Look::Done => result(s, step).unwrap_or(plain(step)),
        _ => plain(step),
    };
    let grey = look == Look::Ahead;
    let p = ui.painter();
    if resp.has_focus() || (open && resp.hovered()) {
        p.rect_filled(rect, style::R_TILE, TILE());
    }
    let c = Pos2::new(rect.left() + style::S6 - style::S1, rect.center().y);
    let side = style::BUTTON_H - style::S1;
    match look {
        Look::Done => style::circle_icon(p, c, side, MINT_BG(), SUCCESS(), view::Icon::Check),
        Look::Skipped => style::circle_icon(p, c, side, PILL(), MUTED(), view::Icon::Dots),
        _ => {
            p.circle_filled(c, side / 2.0, if look == Look::Now { LAVENDER() } else { PILL() });
            let col = if look == Look::Now { ON_LAVENDER() } else { MUTED() };
            p.text(c, egui::Align2::CENTER_CENTER, (step.index() + 1).to_string(), style::semi(ui, style::T_BODY), col);
        }
    }
    let word = state_word(step, s.step, look);
    let x = rect.left() + style::S6 * 2.0;
    let word = ui.painter().layout_no_wrap(word.to_string(), style::regular(style::T_MUTED), if look == Look::Done { SUCCESS() } else { MUTED() });
    let width = rect.right() - style::S3 - word.size().x - style::S3 - x;
    let cut = |text: &str, font: egui::FontId, col: egui::Color32| {
        let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, col);
        job.wrap = egui::text::TextWrapping::truncate_at_width(width);
        ui.painter().layout_job(job)
    };
    let name = cut(step.name(), style::semi(ui, style::T_CARD), if grey { MUTED() } else { TEXT() });
    let sub = cut(line, style::regular(style::T_MUTED), MUTED());
    let p = ui.painter();
    p.galley(Pos2::new(x, rect.center().y - name.size().y), name, TEXT());
    p.galley(Pos2::new(x, rect.center().y + style::S1 / 4.0), sub, MUTED());
    p.galley(Pos2::new(rect.right() - style::S3 - word.size().x, rect.center().y - word.size().y / 2.0), word, MUTED());
    // the painted result of a passed check, said to a screen reader too
    if let (Look::Done, Some(t)) = (look, result(s, step)) {
        let said = ui.interact(rect, resp.id.with("result"), egui::Sense::hover());
        said.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, t));
    }
    resp.clicked()
}

pub(super) fn draw(ui: &mut egui::Ui, s: &mut SetupUi, info: &Info) -> Vec<Act> {
    let mut acts = Vec::new();
    let current = s.step;
    egui::ScrollArea::vertical().id_salt("first-run").animated(false).auto_shrink([false, false]).show(ui, |ui| {
        let w = ui.available_width().min(style::COLUMN_W);
        let side = (ui.available_width() - w) / 2.0;
        ui.add_space(style::S1);
        ui.horizontal_top(|ui| {
            ui.add_space(side);
            ui.vertical(|ui| {
                ui.set_width(w);
                ui.spacing_mut().item_spacing.y = style::S2;
                ui.horizontal(|ui| {
                    style::badge(ui, style::ICON_CIRCLE);
                    ui.add_space(style::S2);
                    let room = ui.available_width() - style::ICON_CIRCLE - style::S6;
                    ui.allocate_ui(Vec2::new(room, style::ICON_CIRCLE), |ui| {
                        ui.set_width(room);
                        ui.vertical(|ui| {
                            style::heading(ui, "Let's set up Brian. It takes a few minutes.", style::T_SECTION);
                            style::muted(ui, &ring_text(current, &info.marks));
                        });
                    });
                    let done = finished(current, &info.marks);
                    let says = ring_text(current, &info.marks);
                    style::ring(ui, done as f32 / COUNTED as f32, ACCENT(), &done.to_string(), style::ICON_CIRCLE + style::S3).widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, says.clone()));
                });
                if let Some(n) = s.notice {
                    status(ui, &Check::Failed(n.to_string(), Fix::None));
                }
                for step in Step::ALL {
                    let look = look(step, current, &info.marks);
                    style::card_frame().inner_margin(egui::Margin::same(style::S2 as i8)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        if head(ui, s, step, look, info.marks.can_open(step)) {
                            acts.push(Act::Go(step));
                        }
                        if look == Look::Now {
                            egui::Frame::new().inner_margin(egui::Margin::symmetric(style::S4 as i8, style::S2 as i8)).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                step_body(ui, s, info, &mut acts);
                            });
                        }
                    });
                }
            });
        });
    });
    acts
}

/// What is under the open step's head.
fn step_body(ui: &mut egui::Ui, s: &mut SetupUi, info: &Info, acts: &mut Vec<Act>) {
    let step = s.step;
    ui.spacing_mut().item_spacing.y = style::S2;
    style::heading(ui, heading(step), style::T_SECTION);
    if let Some(l) = &info.line {
        status(ui, l);
    }
    // the last button is above the list
    let mut main = None;
    if step == Step::Ready {
        // the guide ends with "Start using Brian": two equal buttons in a row would confuse
        let label = if info.guide_next { "Next: a short guide" } else { "Start using Brian" };
        let r = style::button(ui, label, Btn::Primary, None, info.marks.can_finish(), None);
        if r.clicked() {
            acts.push(Act::Finish);
        }
        main = Some(r.rect);
    }
    let i = step.index();
    let skippable = step.id().is_some() && !info.marks.passed[i];
    // the microphone's Test button has "Do this later" beside it
    let mut later = step == Step::Mic && skippable;
    if step == Step::Mic {
        mic_step(ui, s, info, acts, &mut later);
    } else {
        content(ui, s, info, step, acts);
    }
    let row = ui.horizontal(|ui| {
        match step {
            Step::Ready => {}
            Step::Extras => {
                if style::button(ui, "Continue", Btn::Primary, None, true, None).clicked() {
                    acts.push(Act::Go(Step::Ready));
                }
            }
            _ => {
                if info.marks.done(step) {
                    if style::button(ui, "Continue", Btn::Secondary, None, true, None).clicked() {
                        acts.push(Act::Go(Step::ALL[i + 1]));
                    }
                }
                if skippable && step != Step::Mic && style::button(ui, "Do this later", Btn::Secondary, None, true, None).clicked() {
                    acts.push(Act::Later);
                }
            }
        }
    });
    // a newly opened step: its button comes into view on a small window
    let shown = egui::Id::new("first_run_shown");
    if ui.data_mut(|d| d.get_temp::<usize>(shown)) != Some(i) {
        ui.data_mut(|d| d.insert_temp(shown, i));
        let target = main.unwrap_or(row.response.rect).expand(style::S3);
        ui.scroll_to_rect(target, None);
        ui.ctx().request_repaint();
    }
}
