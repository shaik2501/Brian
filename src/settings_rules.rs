//! Settings > Rules. Only clicks here can switch off, edit or delete a rule (a `RuleUi` token is needed).
//! `show` draws a copy of the rules and returns what was clicked; `apply` makes that change.
use crate::profiles::{self, Profile};
use crate::rules::{self, ChromeProfile, Effect, Rule, RuleUi, Rules, What};
use crate::settings_parts as parts;
use crate::style::{self, pal::*, Btn, Tone};
use egui::{RichText, Ui};

/// One rule in the list: an enforced one by its number, a written one by its place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Which {
    Kept(u64),
    Tried(usize),
    /// an "Always do" line by its place
    Always(usize),
}

#[derive(Debug, PartialEq)]
pub enum Change {
    Add(Effect, What, String),
    AddText(String),
    Switch(Which, bool),
    Edit(u64, Effect, What, String),
    EditText(usize, String),
    EditAlways(usize, String),
    Delete(Which),
    /// the Chrome profile always used; None = ask me
    Profile(Option<ChromeProfile>),
}

/// The page's state: what is typed, what is open, a delete waiting for its confirmation.
pub struct RulesUi {
    pub effect: Effect,
    pub what: What,
    pub target: String,
    pub editing: Option<u64>,
    pub confirm_delete: Option<Which>,
    /// the "Tell Brian a rule" box
    pub text: String,
    /// what Add was pressed on, shown before it is saved
    pub pending: Option<String>,
    pub test: String,
    pub selected: Option<Which>,
    pub text_edit: Option<(usize, String)>,
    pub builder: bool,
    pub trying: bool,
    pub technical: bool,
    /// made-up rules for tests and pictures; None shows and changes the saved ones
    pub sample: Option<Rules>,
    /// Chrome's profiles, read once when the page is first shown (made-up ones for tests)
    pub profiles: Option<Vec<Profile>>,
}

impl Default for RulesUi {
    fn default() -> RulesUi {
        RulesUi { effect: Effect::Never, what: What::Open, target: String::new(), editing: None, confirm_delete: None, text: String::new(), pending: None, test: String::new(), selected: None, text_edit: None, builder: false, trying: false, technical: false, sample: None, profiles: None }
    }
}

pub const EXAMPLES: [&str; 4] = ["Never open WhatsApp", "Ask before sending anything", "Never go to example.com", "Always use Chrome"];

pub fn section(ui: &mut Ui, st: &mut RulesUi) {
    let cur = st.sample.clone().unwrap_or_else(rules::current);
    let changes = show(ui, &cur, st);
    if changes.is_empty() {
        return;
    }
    let make = |r: &mut Rules| {
        for c in changes {
            apply(r, c);
        }
    };
    match st.sample.as_mut() {
        Some(r) => make(r),
        None => rules::update(make),
    }
    ui.ctx().request_repaint();
}

/// Only reached from a click on this page.
pub fn apply(r: &mut Rules, c: Change) {
    let tok = RuleUi::from_settings_page();
    match c {
        Change::Add(e, w, t) => {
            r.add(e, w, &t);
        }
        Change::AddText(t) => r.add_text(&t),
        Change::Switch(Which::Kept(id), on) => r.set_enabled(tok, id, on),
        Change::Switch(Which::Tried(i), on) => r.set_text_enabled(tok, i, on),
        Change::Edit(id, e, w, t) => r.edit(tok, id, e, w, &t),
        Change::EditText(i, t) => r.edit_text(tok, i, &t),
        Change::Delete(Which::Kept(id)) => r.remove(tok, id),
        Change::Delete(Which::Tried(i)) => r.remove_text(tok, i),
        Change::Switch(Which::Always(i), on) => r.set_always(tok, i, on),
        Change::Delete(Which::Always(i)) => r.remove_always(i),
        Change::EditAlways(i, t) => r.edit_always(tok, i, &t),
        Change::Profile(p) => r.chrome = p,
    }
}

/// Is this rule already in the list? The same thing whatever the capitals or an ".exe".
fn have_kept(cur: &Rules, effect: Effect, what: What, target: &str, but: Option<u64>) -> bool {
    let norm = |t: &str| {
        let t = t.trim().to_lowercase();
        t.strip_suffix(".exe").unwrap_or(&t).to_string()
    };
    cur.rules.iter().any(|r| Some(r.id) != but && r.effect == effect && r.what == what && norm(&r.target) == norm(target))
}

fn have(cur: &Rules, p: &rules::Preview, words: &str) -> bool {
    match &p.rule {
        Some((e, w, t)) => have_kept(cur, *e, *w, t, None),
        None => cur.text.iter().any(|x| x.trim().to_lowercase() == words.trim().to_lowercase()),
    }
}

pub fn show(ui: &mut Ui, cur: &Rules, st: &mut RulesUi) -> Vec<Change> {
    let mut out = Vec::new();
    always(ui, cur, st, &mut out);
    ui.add_space(style::S4);
    style::muted(ui, "Rules make Brian stricter. Only you can change them, here.");
    ui.add_space(style::S2);
    tell(ui, cur, st, &mut out);

    parts::head(ui, "Your rules");
    if cur.rules.is_empty() && cur.text.is_empty() {
        style::muted(ui, "No rules yet. Write one above, or say \"add a rule: never open WhatsApp\".");
    }
    for r in &cur.rules {
        rule_row(ui, st, Which::Kept(r.id), &r.shown(), r.enabled, Some(r), &mut out);
    }
    for (i, t) in cur.text.iter().enumerate() {
        rule_row(ui, st, Which::Tried(i), t, cur.text_enabled(i), None, &mut out);
    }

    ui.add_space(style::S4);
    if style::link(ui, if st.builder { "Close the list" } else { "Choose from a list instead" }).clicked() {
        st.builder = !st.builder;
        if !st.builder {
            st.editing = None;
            st.target.clear();
        }
    }
    if st.builder {
        builder(ui, cur, st, &mut out);
    }
    style::row(ui, "Try a command against your rules", "", style::FIELD_W / 2.0, |ui| {
        if style::link(ui, if st.trying { "Close" } else { "Open" }).clicked() {
            st.trying = !st.trying;
        }
    });
    if st.trying {
        ui.add_space(style::S2);
        parts::input(ui, "", &mut st.test, "Type a command. Nothing is run.", 1, false);
        if !st.test.trim().is_empty() {
            style::body(ui, &cur.try_command(&st.test));
        }
    }
    ui.add_space(style::S2);
    if style::more_link(ui, st.technical) {
        st.technical = !st.technical;
    }
    if st.technical {
        style::muted(ui, "Rules marked \"Always kept\" are checked in code before every action. Apps are matched by their program or Store app, websites by their real address and its subdomains, folders after links are resolved. Never by a window title. A rule never allows what safety or permissions block. \"Tries to follow\" rules go into what Brian reads, above its memory and below its safety rules.");
    }
    out
}

/// One box, then what Brian would do with those words before they are saved.
fn tell(ui: &mut Ui, cur: &Rules, st: &mut RulesUi, out: &mut Vec<Change>) {
    let before = st.text.clone();
    let mut add = false;
    ui.add(egui::Label::new(style::strong(ui, "Tell Brian a rule", style::T_BODY)).wrap());
    ui.horizontal(|ui| {
        let w = (ui.available_width() - style::SIDEBAR_W_COLLAPSED - style::S4).max(style::SIDEBAR_W_COLLAPSED);
        let r = ui.add(egui::TextEdit::singleline(&mut st.text).hint_text("for example: Never open WhatsApp").desired_width(w - 2.0 * style::S3).margin(egui::Vec2::new(style::S3, style::S2)));
        r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextInput, true, "Tell Brian a rule"));
        let entered = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        add = style::button(ui, "Add", Btn::Secondary, None, !st.text.trim().is_empty(), None).clicked() || entered;
    });
    ui.horizontal_wrapped(|ui| {
        for e in EXAMPLES {
            if style::button(ui, e, Btn::Secondary, None, true, None).clicked() {
                st.text = e.to_string();
            }
        }
    });
    if st.text != before {
        st.pending = None;
    }
    if add && !st.text.trim().is_empty() {
        st.pending = Some(st.text.trim().to_string());
    }
    let Some(t) = st.pending.clone() else { return };
    let p = rules::preview(&t);
    ui.add_space(style::S2);
    let known = have(cur, &p, &t);
    style::tile(ui, |ui| {
        ui.set_width(ui.available_width());
        if known {
            style::body(ui, "You already have this rule.");
            if style::button(ui, "Cancel", Btn::Secondary, None, true, None).clicked() {
                st.pending = None;
            }
            return;
        }
        style::body(ui, &p.line);
        ui.horizontal(|ui| {
            if style::button(ui, "Add rule", Btn::Primary, None, true, None).clicked() {
                out.push(match p.rule.clone() {
                    Some((e, w, t)) => Change::Add(e, w, t),
                    None => Change::AddText(t.clone()),
                });
                st.pending = None;
                st.text.clear();
            }
            if style::button(ui, "Cancel", Btn::Secondary, None, true, None).clicked() {
                st.pending = None;
            }
        });
    });
}

/// A saved line as the page shows it; the stored words stay as they are.
fn capitalised(t: &str) -> String {
    let mut c = t.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

/// What Brian does every time: the Chrome profile, then the lines the user said.
fn always(ui: &mut Ui, cur: &Rules, st: &mut RulesUi, out: &mut Vec<Change>) {
    parts::head(ui, "Always do");
    let all = st.profiles.get_or_insert_with(profiles::installed).clone();
    // names that differ only in capitals are told apart by that; the same name twice as in the profile question
    let names: Vec<String> = all.iter().map(|p| p.name.clone()).collect();
    let labels: Vec<String> = crate::soundlike::told_apart(&names).into_iter().zip(profiles::labels(&all)).zip(&names).map(|((cased, label), name)| if cased != *name { cased } else { label }).collect();
    let saved = cur.chrome.as_ref();
    let at = saved.and_then(|c| all.iter().position(|p| p.dir == c.dir));
    let shown = match (saved, at) {
        (None, _) => "Ask me".to_string(),
        (Some(_), Some(i)) => labels[i].clone(),
        (Some(c), None) => format!("{} (gone)", c.name),
    };
    let hint = if saved.is_some() { "Brian always does this, unless you name another." } else { "Used whenever you don't name another one." };
    style::row(ui, "Chrome profile", hint, style::FIELD_W, |ui| {
        style::dropdown(ui, "always_profile", &shown, style::FIELD_W - style::S6, |ui| {
            if ui.selectable_label(saved.is_none(), "Ask me").clicked() {
                out.push(Change::Profile(None));
            }
            for (i, p) in all.iter().enumerate() {
                if ui.selectable_label(at == Some(i), &labels[i]).clicked() {
                    out.push(Change::Profile(Some(ChromeProfile { dir: p.dir.clone(), name: p.name.clone() })));
                }
            }
        });
    });
    if cur.always.is_empty() {
        style::muted(ui, "Say \"always\" and what to do, such as \"always play music in Spotify\".");
    }
    for (i, t) in cur.always.iter().enumerate() {
        rule_row(ui, st, Which::Always(i), t, cur.always_enabled(i), None, out);
    }
}

fn rule_row(ui: &mut Ui, st: &mut RulesUi, which: Which, words: &str, on: bool, rule: Option<&Rule>, out: &mut Vec<Change>) {
    let open = st.selected == Some(which);
    ui.add_space(style::S2);
    let mut state = on;
    ui.horizontal_top(|ui| {
        style::toggle(ui, &mut state, words, true);
        ui.add_space(style::S1);
        ui.vertical(|ui| {
            // display only: what is kept and edited stays as the user said it
            let shown = if matches!(which, Which::Always(_)) { capitalised(words) } else { words.to_string() };
            let t = RichText::new(shown).size(style::T_BODY).color(if on { TEXT() } else { MUTED() });
            if ui.add(egui::Label::new(t).wrap().sense(egui::Sense::click())).clicked() {
                st.selected = if open { None } else { Some(which) };
                st.confirm_delete = None;
                st.text_edit = None;
            }
            match (which, rule) {
                (Which::Always(_), _) if rules::kept_screen(words).is_some() => style::pill(ui, "Brian always does this", Tone::Lavender),
                (Which::Always(_), _) => style::pill(ui, "Brian tries to follow this", Tone::Neutral),
                (_, Some(_)) => style::pill(ui, "Always kept", Tone::Lavender),
                (_, None) => style::pill(ui, "Tries to follow", Tone::Neutral),
            };
            if !open {
                return;
            }
            if let (Which::Tried(i) | Which::Always(i), Some((j, new))) = (which, st.text_edit.as_mut()) {
                if i == *j {
                    parts::input(ui, "", new, "The rule in your words", 1, false);
                    let new = new.clone();
                    ui.horizontal(|ui| {
                        if style::button(ui, "Save", Btn::Primary, None, !new.trim().is_empty(), None).clicked() {
                            out.push(match which {
                                Which::Always(_) => Change::EditAlways(i, new.clone()),
                                _ => Change::EditText(i, new.clone()),
                            });
                            st.text_edit = None;
                        }
                        if style::button(ui, "Cancel", Btn::Secondary, None, true, None).clicked() {
                            st.text_edit = None;
                        }
                    });
                    return;
                }
            }
            ui.horizontal_wrapped(|ui| {
                if st.confirm_delete == Some(which) {
                    ui.label(RichText::new("Delete this rule?").size(style::T_MUTED).color(WARNING()));
                    if style::button(ui, "Cancel", Btn::Secondary, None, true, None).clicked() {
                        st.confirm_delete = None;
                    }
                    if style::button(ui, "Yes, delete", Btn::Danger, None, true, None).clicked() {
                        out.push(Change::Delete(which));
                        st.confirm_delete = None;
                        st.selected = None;
                        // the builder must not keep editing a rule that is gone
                        st.editing = None;
                    }
                    return;
                }
                if style::button(ui, "Edit", Btn::Secondary, None, true, None).clicked() {
                    match (which, rule) {
                        (_, Some(r)) => {
                            st.builder = true;
                            st.editing = Some(r.id);
                            st.effect = r.effect;
                            st.what = r.what;
                            st.target = r.target.clone();
                        }
                        (Which::Tried(i) | Which::Always(i), None) => st.text_edit = Some((i, words.to_string())),
                        _ => {}
                    }
                }
                if style::button(ui, "Delete", Btn::Danger, None, true, None).clicked() {
                    st.confirm_delete = Some(which);
                }
            });
        });
    });
    if state != on {
        out.push(Change::Switch(which, state));
    }
    ui.add_space(style::S2);
    style::hline(ui);
}

fn builder(ui: &mut Ui, cur: &Rules, st: &mut RulesUi, out: &mut Vec<Change>) {
    style::tile(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(egui::Label::new(style::strong(ui, if st.editing.is_some() { "Edit the rule" } else { "New rule" }, style::T_BODY)));
        // side by side when both fit, else one above the other
        let narrow = ui.available_width() < style::SECTIONS_W + style::FIELD_W + style::S6 * 2.0;
        let pick = |ui: &mut Ui| {
            style::dropdown(ui, "rule_effect", if st.effect == Effect::Never { "Never" } else { "Always ask before" }, style::SECTIONS_W, |ui| {
                ui.selectable_value(&mut st.effect, Effect::Never, "Never");
                ui.selectable_value(&mut st.effect, Effect::Ask, "Always ask before");
            });
            let what = st.what.label();
            style::dropdown(ui, "rule_what", what, style::FIELD_W - style::S6, |ui| {
                for w in What::ALL {
                    ui.selectable_value(&mut st.what, w, w.label());
                }
            });
        };
        if narrow {
            ui.vertical(pick);
        } else {
            ui.horizontal(pick);
        }
        parts::input(ui, "", &mut st.target, st.what.where_hint(), 1, false);
        let known = have_kept(cur, st.effect, st.what, &st.target, st.editing) && (!st.target.trim().is_empty() || st.editing.is_none() && st.what != What::Goto && st.what != What::Files);
        if known {
            style::muted(ui, "You already have this rule.");
        }
        ui.horizontal(|ui| {
            let filled = st.what == What::Goto && !st.target.trim().is_empty() || st.what != What::Goto && (st.what != What::Files || !st.target.trim().is_empty());
            let ok = !known && filled;
            if style::button(ui, if st.editing.is_some() { "Save the rule" } else { "Add the rule" }, Btn::Primary, None, ok, None).clicked() {
                let (e, w, t) = (st.effect, st.what, st.target.clone());
                out.push(match st.editing.take() {
                    Some(id) => Change::Edit(id, e, w, t),
                    None => Change::Add(e, w, t),
                });
                st.target.clear();
            }
            if st.editing.is_some() && style::button(ui, "Cancel", Btn::Secondary, None, true, None).clicked() {
                st.editing = None;
                st.target.clear();
            }
        });
    });
}
