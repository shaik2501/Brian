//! Settings > Skills: the user's own instructions, listed first; writing, editing and importing on their own pages.
use crate::settings_parts as parts;
use crate::skills::{self, Skill};
use crate::style::{self, pal::*, Btn, Tone};
use egui::{RichText, Ui};
use std::cell::RefCell;
use std::path::PathBuf;

#[derive(Clone, PartialEq, Default, Debug)]
pub enum View {
    #[default]
    List,
    Open(String),
    /// the form: None writes a new skill, Some(name) edits that one
    Form(Option<String>),
    Import,
}

#[derive(Default)]
pub struct SkillUi {
    pub loaded: bool,
    /// where the skills are; None is the folder beside the settings
    pub dir: Option<PathBuf>,
    pub skills: Vec<Skill>,
    pub view: View,
    pub name: String,
    pub triggers: String,
    pub conns: String,
    pub mems: String,
    pub body: String,
    pub more: bool,
    pub import: String,
    pub preview: Option<Skill>,
    confirm_delete: Option<String>,
    msg: String,
}

thread_local! {
    pub static ST: RefCell<SkillUi> = RefCell::new(SkillUi::default());
}

pub fn section(ui: &mut Ui) {
    ST.with(|s| show(ui, &mut s.borrow_mut()));
}

fn dir(st: &SkillUi) -> PathBuf {
    st.dir.clone().unwrap_or_else(skills::dir)
}

fn reload(st: &mut SkillUi) {
    st.skills = skills::load_all_from(&dir(st));
}

fn clear_form(st: &mut SkillUi) {
    for s in [&mut st.name, &mut st.triggers, &mut st.conns, &mut st.mems, &mut st.body, &mut st.msg] {
        s.clear();
    }
    st.more = false;
}

pub fn show(ui: &mut Ui, st: &mut SkillUi) {
    if !st.loaded {
        reload(st);
        st.loaded = true;
    }
    match st.view.clone() {
        View::List => list(ui, st),
        View::Open(name) => open(ui, st, &name),
        View::Form(old) => form(ui, st, old),
        View::Import => import(ui, st),
    }
}

fn triggers(ui: &mut Ui, k: &Skill) {
    ui.horizontal_wrapped(|ui| {
        if k.triggers.is_empty() {
            style::pill(ui, &k.name.to_lowercase(), Tone::Neutral);
        }
        for t in &k.triggers {
            style::pill(ui, t, Tone::Neutral);
        }
    });
}

fn write(st: &mut SkillUi, k: &Skill) {
    if let Err(e) = skills::save_to(&dir(st), k) {
        st.msg = format!("Could not save: {e}");
    }
    reload(st);
}

fn list(ui: &mut Ui, st: &mut SkillUi) {
    style::muted(ui, "A skill is your own instructions for one kind of job, for example how you write invoices. It can never allow an action.");
    if !st.msg.is_empty() {
        parts::warn(ui, &st.msg.clone());
    }
    parts::head(ui, "Your skills");
    if st.skills.is_empty() {
        style::muted(ui, "None yet.");
    }
    for k in st.skills.clone() {
        let mut on = !k.off;
        let mut go = false;
        ui.add_space(style::S2);
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width((ui.available_width() - style::ICON_CIRCLE - style::S4).max(style::SIDEBAR_W_COLLAPSED));
                let t = style::strong(ui, &k.name, style::T_BODY);
                go = ui.add(egui::Label::new(t).wrap().sense(egui::Sense::click())).clicked();
                triggers(ui, &k);
                go |= style::link(ui, &format!("Open {}", k.name)).clicked();
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                style::toggle(ui, &mut on, &format!("{} on", k.name), true);
            });
        });
        ui.add_space(style::S2);
        style::hline(ui);
        if on == k.off {
            write(st, &Skill { off: !on, ..k.clone() });
        }
        if go {
            st.view = View::Open(k.name.clone());
            st.confirm_delete = None;
        }
    }
    ui.add_space(style::S4);
    ui.horizontal_wrapped(|ui| {
        if style::button(ui, "Write a skill", Btn::Primary, None, true, None).clicked() {
            clear_form(st);
            st.view = View::Form(None);
        }
        if style::button(ui, "Import a skill", Btn::Secondary, None, true, None).clicked() {
            st.import.clear();
            st.preview = None;
            st.view = View::Import;
        }
    });
}

fn open(ui: &mut Ui, st: &mut SkillUi, name: &str) {
    let Some(k) = st.skills.iter().find(|k| k.name == name).cloned() else {
        st.view = View::List;
        return;
    };
    if parts::back(ui, &k.name) {
        st.view = View::List;
        st.confirm_delete = None;
        return;
    }
    style::muted(ui, "Brian uses it when your command says:");
    triggers(ui, &k);
    if !k.connectors.is_empty() {
        style::muted(ui, &format!("Brings connectors: {}", k.connectors.join(", ")));
    }
    if !k.memories.is_empty() {
        style::muted(ui, &format!("Reads memory: {}", k.memories.join(", ")));
    }
    ui.add_space(style::S2);
    style::tile(ui, |ui| {
        ui.set_width(ui.available_width());
        style::body(ui, &k.body);
    });
    ui.add_space(style::S3);
    let asking = st.confirm_delete.as_deref() == Some(name);
    if asking {
        parts::warn(ui, "Delete this skill? This cannot be undone.");
    }
    ui.horizontal_wrapped(|ui| {
        if asking {
            if style::button(ui, "Cancel", Btn::Secondary, None, true, None).clicked() {
                st.confirm_delete = None;
            }
            if style::button(ui, "Yes, delete", Btn::Danger, None, true, None).clicked() {
                skills::delete_from(&dir(st), &k.name);
                reload(st);
                st.confirm_delete = None;
                st.view = View::List;
            }
        } else {
            if style::button(ui, "Edit", Btn::Secondary, None, true, None).clicked() {
                clear_form(st);
                st.name = k.name.clone();
                st.triggers = k.triggers.join(", ");
                st.conns = k.connectors.join(", ");
                st.mems = k.memories.join(", ");
                st.body = k.body.clone();
                st.view = View::Form(Some(k.name.clone()));
            }
            if style::button(ui, "Delete", Btn::Danger, None, true, None).clicked() {
                st.confirm_delete = Some(k.name.clone());
            }
        }
    });
}

fn form(ui: &mut Ui, st: &mut SkillUi, old: Option<String>) {
    if parts::back(ui, if old.is_some() { "Edit the skill" } else { "Write a skill" }) {
        st.view = old.map_or(View::List, View::Open);
        st.msg.clear();
        return;
    }
    parts::input(ui, "Name", &mut st.name, "Invoices", 1, false);
    parts::input(ui, "When should Brian use it?", &mut st.triggers, "Words in your command, separated by commas", 1, false);
    parts::input(ui, "What should Brian do?", &mut st.body, "What Brian should do or keep in mind", 6, false);
    if style::link(ui, if st.more { "Fewer options" } else { "More options" }).clicked() {
        st.more = !st.more;
    }
    if st.more {
        parts::input(ui, "Connectors it may bring", &mut st.conns, "Optional, for example firecrawl", 1, false);
        parts::input(ui, "Memory it reads", &mut st.mems, "Optional: facts, places, preferences, howtos", 1, false);
    }
    if !st.msg.is_empty() {
        parts::warn(ui, &st.msg.clone());
    }
    ui.add_space(style::S2);
    if style::button(ui, "Save skill", Btn::Primary, None, !st.name.trim().is_empty() && !st.body.trim().is_empty(), None).clicked() {
        save_form(st, old);
    }
}

/// Saves the form. A renamed skill's old file goes; a name another skill has is refused when editing.
pub fn save_form(st: &mut SkillUi, old: Option<String>) {
    let list = |s: &str| s.split(',').map(|x| x.trim().to_lowercase()).filter(|x| !x.is_empty()).collect::<Vec<_>>();
    let off = old.as_ref().is_some_and(|o| st.skills.iter().any(|k| &k.name == o && k.off));
    let k = Skill { name: st.name.trim().to_string(), triggers: list(&st.triggers), connectors: list(&st.conns), memories: list(&st.mems), body: st.body.trim().to_string(), off };
    let file = skills::file_name(&k.name);
    let renamed = old.as_ref().is_some_and(|o| skills::file_name(o) != file);
    if renamed && st.skills.iter().any(|x| skills::file_name(&x.name) == file) {
        st.msg = "Another skill already has this name.".into();
        return;
    }
    if let Err(e) = skills::save_to(&dir(st), &k) {
        st.msg = format!("Could not save: {e}");
        return;
    }
    if let (true, Some(o)) = (renamed, old) {
        skills::delete_from(&dir(st), &o);
    }
    reload(st);
    clear_form(st);
    st.view = View::List;
}

fn import(ui: &mut Ui, st: &mut SkillUi) {
    if parts::back(ui, "Import a skill") {
        st.view = View::List;
        st.preview = None;
        return;
    }
    let Some(p) = st.preview.clone() else {
        style::muted(ui, "Paste the text of a skill file. You will see all of it before it is saved.");
        parts::input(ui, "", &mut st.import, "The text of the skill", 8, false);
        if style::button(ui, "Show what it says", Btn::Secondary, None, !st.import.trim().is_empty(), None).clicked() {
            st.preview = Some(skills::parse("imported skill", &st.import));
        }
        return;
    };
    ui.add(egui::Label::new(style::strong(ui, format!("Import \"{}\"?", p.name), style::T_CARD)).wrap());
    let list = |v: &[String]| if v.is_empty() { "none".to_string() } else { v.join(", ") };
    style::muted(ui, &format!("Triggers: {}. Connectors: {}. Memory: {}.", list(&p.triggers), list(&p.connectors), list(&p.memories)));
    style::muted(ui, "The whole text:");
    style::tile(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(egui::Label::new(RichText::new(st.import.trim()).monospace().size(style::T_MUTED).color(TEXT())).wrap());
    });
    if st.skills.iter().any(|k| skills::file_name(&k.name) == skills::file_name(&p.name)) {
        parts::warn(ui, "You already have a skill with this name. Saving replaces it.");
    }
    ui.add_space(style::S2);
    ui.horizontal(|ui| {
        if style::button(ui, "Yes, save it", Btn::Primary, None, true, None).clicked() {
            write(st, &p);
            st.preview = None;
            st.import.clear();
            st.view = View::List;
        }
        if style::button(ui, "Cancel", Btn::Secondary, None, true, None).clicked() {
            st.preview = None;
        }
    });
}
