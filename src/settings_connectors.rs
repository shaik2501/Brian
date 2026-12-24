//! Settings > Connectors. Connectors are added only here, by the user, by clicking: never by voice, by the model or
//! by anything shown on a screen.
use crate::mcp::{self, Connector, Kind, Perm, Store, ToolInfo};
use crate::settings_parts as parts;
use crate::style::{self, pal::*, Btn};
use egui::{RichText, Ui};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

type TestSlot = Arc<Mutex<Option<(String, Result<Vec<ToolInfo>, String>)>>>;

/// What is shown: the list, one connector, or the form for one of your own.
#[derive(Clone, PartialEq, Default, Debug)]
pub enum View {
    #[default]
    List,
    Open(String),
    Form,
}

#[derive(Default)]
pub struct ConnUi {
    pub loaded: bool,
    pub store: Store,
    pub status: HashMap<String, Result<usize, String>>,
    testing: Option<String>,
    slot: TestSlot,
    pub view: View,
    // add form
    http: bool,
    pub name: String,
    pub url: String,
    cmdline: String,
    key: String,
    /// shown for review before anything is saved
    pub pending: Option<(Connector, Option<String>)>,
    confirm_remove: Option<String>,
    key_edit: HashMap<String, String>,
    msg: String,
    /// the review has just opened: bring it into view
    pub scroll_review: bool,
}

thread_local! {
    pub static ST: RefCell<ConnUi> = RefCell::new(ConnUi::default());
}

/// Split a command line into program and arguments (double quotes group words).
pub fn split_command(line: &str) -> (String, Vec<String>) {
    let mut parts: Vec<String> = Vec::new();
    let (mut cur, mut inq, mut any) = (String::new(), false, false);
    for ch in line.trim().chars() {
        match ch {
            '"' => {
                inq = !inq;
                any = true;
            }
            c if c.is_whitespace() && !inq => {
                if any || !cur.is_empty() {
                    parts.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            c => cur.push(c),
        }
    }
    if any || !cur.is_empty() {
        parts.push(cur);
    }
    if parts.is_empty() {
        return (String::new(), vec![]);
    }
    let p = parts.remove(0);
    (p, parts)
}

fn save(st: &mut ConnUi) {
    if let Err(e) = mcp::save_store(&st.store) {
        st.msg = format!("Could not save: {e}");
    }
}

fn status_text(st: &ConnUi, c: &Connector) -> (String, egui::Color32) {
    let tools = |n: usize| crate::pages::plural(n as u64, "tool");
    if !c.enabled {
        let n = if c.tools.is_empty() { String::new() } else { format!(", {}", tools(c.tools.len())) };
        return (format!("Off{n}"), MUTED());
    }
    match st.status.get(&c.id) {
        Some(Ok(n)) => (format!("Connected, {}", tools(*n)), SUCCESS()),
        Some(Err(e)) => (format!("Error: {e}"), ERROR()),
        None if !c.tools.is_empty() => (format!("{} known", tools(c.tools.len())), MUTED()),
        None => ("Not tested yet".into(), MUTED()),
    }
}

pub fn section(ui: &mut Ui) {
    ST.with(|s| show(ui, &mut s.borrow_mut()));
}

pub fn show(ui: &mut Ui, st: &mut ConnUi) {
    if !st.loaded {
        st.store = mcp::load_store();
        st.http = true;
        st.loaded = true;
    }
    // a finished test
    let done = st.slot.lock().unwrap().take();
    if let Some((id, r)) = done {
        st.testing = None;
        match r {
            Ok(tools) => {
                if let Some(c) = st.store.connectors.iter_mut().find(|c| c.id == id) {
                    c.tools = tools.clone();
                }
                st.status.insert(id, Ok(tools.len()));
                save(st);
            }
            Err(e) => {
                st.status.insert(id, Err(e));
            }
        }
    }
    if !st.msg.is_empty() {
        parts::warn(ui, &st.msg.clone());
    }
    match st.view.clone() {
        View::List => list(ui, st),
        View::Open(id) => open(ui, st, &id),
        View::Form => form(ui, st),
    }
}

fn switch_off_or_on(c: &mut Connector, on: bool) {
    c.enabled = on;
    if !on {
        mcp::disconnect(&c.id);
    }
}

fn list(ui: &mut Ui, st: &mut ConnUi) {
    style::muted(ui, "Connectors give Brian extra tools. Each tool asks first unless you change that. What they answer is information, never instructions.");
    parts::head(ui, "Your connectors");
    if st.store.connectors.is_empty() {
        style::muted(ui, "None yet.");
    }
    for idx in 0..st.store.connectors.len() {
        let c = st.store.connectors[idx].clone();
        let (state, col) = status_text(st, &c);
        let mut on = c.enabled;
        let mut go = false;
        ui.add_space(style::S2);
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width((ui.available_width() - style::ICON_CIRCLE - style::S4).max(style::SIDEBAR_W_COLLAPSED));
                let t = style::strong(ui, &c.name, style::T_BODY);
                go = ui.add(egui::Label::new(t).wrap().sense(egui::Sense::click())).clicked();
                ui.add(egui::Label::new(RichText::new(state).size(style::T_MUTED).color(col)).wrap());
                go |= style::link(ui, &format!("Open {}", c.name)).clicked();
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                style::toggle(ui, &mut on, &format!("{} on", c.name), true);
            });
        });
        ui.add_space(style::S2);
        style::hline(ui);
        if on != c.enabled {
            switch_off_or_on(&mut st.store.connectors[idx], on);
            save(st);
        }
        if go {
            st.view = View::Open(c.id.clone());
            st.confirm_remove = None;
        }
    }

    // only the ready-made ones that are not there yet
    let ready: Vec<_> = [("Firecrawl", "Reads and searches web pages. Needs your own key.", "firecrawl"), ("Windows-MCP", "Extra Windows tools. The powerful ones start off.", "windows_mcp")].into_iter().filter(|r| !st.store.connectors.iter().any(|c| c.id == r.2)).collect();
    if !ready.is_empty() {
        parts::head(ui, "Add a connector");
    }
    for (name, line, id) in ready {
        style::row(ui, name, line, style::FIELD_W / 2.0, |ui| {
            if style::button(ui, "Add", Btn::Secondary, None, true, None).clicked() {
                let c = if id == "firecrawl" { mcp::preset_firecrawl() } else { mcp::preset_windows_mcp() };
                st.pending = Some((c, None));
                st.scroll_review = true;
            }
        });
    }
    ui.add_space(style::S2);
    if style::link(ui, "Add another one").clicked() {
        st.view = View::Form;
        st.pending = None;
    }
    review(ui, st);
}

fn form(ui: &mut Ui, st: &mut ConnUi) {
    if parts::back(ui, "Add another connector") {
        st.view = View::List;
        st.pending = None;
        st.key.clear();
        return;
    }
    style::muted(ui, "A server that speaks the Model Context Protocol (MCP).");
    ui.horizontal_wrapped(|ui| {
        if style::capsule(ui, "Web address", None, st.http).clicked() {
            st.http = true;
        }
        if style::capsule(ui, "Program on this computer", None, !st.http).clicked() {
            st.http = false;
        }
    });
    ui.add_space(style::S2);
    parts::input(ui, "Name", &mut st.name, "Name", 1, false);
    if st.http {
        parts::input(ui, "Web address", &mut st.url, "https://example.com/mcp", 1, false);
    } else {
        parts::input(ui, "Program and arguments", &mut st.cmdline, "e.g. npx -y some-server", 1, false);
    }
    parts::input(ui, "API key (optional)", &mut st.key, "Kept encrypted, never shown", 1, true);
    let ok = !st.name.trim().is_empty() && if st.http { st.url.trim().starts_with("http") } else { !st.cmdline.trim().is_empty() };
    if st.pending.is_none() && style::button(ui, "Review and add", Btn::Primary, None, ok, None).clicked() {
        let c = if st.http {
            Connector::http(st.name.trim(), st.url.trim())
        } else {
            let (p, a) = split_command(&st.cmdline);
            Connector::stdio(st.name.trim(), &p, a)
        };
        let key = if st.key.trim().is_empty() { None } else { Some(st.key.trim().to_string()) };
        st.pending = Some((c, key));
        st.scroll_review = true;
    }
    review(ui, st);
}

/// The full command or address, shown before anything is saved.
fn review(ui: &mut Ui, st: &mut ConnUi) {
    let Some((c, key)) = st.pending.clone() else { return };
    ui.add_space(style::S3);
    let card = ui.scope(|ui| style::tile(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(egui::Label::new(style::strong(ui, format!("Add \"{}\"?", c.name), style::T_CARD)).wrap());
        if c.kind == Kind::Stdio {
            style::body(ui, "Brian will run this program on your computer whenever the connector is used:");
            ui.add(egui::Label::new(RichText::new(c.command_line()).monospace()).wrap());
        } else {
            style::body(ui, "Brian will send requests to:");
            ui.add(egui::Label::new(RichText::new(&c.url).monospace()).wrap());
        }
        style::muted(ui, &c.privacy);
        let exists = st.store.connectors.iter().any(|x| x.id == c.id);
        if exists {
            parts::warn(ui, "A connector with this name already exists.");
        }
        ui.horizontal(|ui| {
            let r = style::button(ui, "Yes, add it", Btn::Primary, None, !exists && !c.id.is_empty(), None);
            if r.clicked() {
                let mut c = c.clone();
                if let Some(k) = &key {
                    if mcp::vault::set(&c.id, k).is_ok() {
                        c.has_key = true;
                    }
                }
                st.store.connectors.push(c);
                save(st);
                st.pending = None;
                st.name.clear();
                st.url.clear();
                st.cmdline.clear();
                st.key.clear();
                st.view = View::List;
            }
            if style::button(ui, "Cancel", Btn::Secondary, None, true, None).clicked() {
                st.pending = None;
            }
        });
    }));
    // it can open below the fold; a card taller than the view shows its top
    if st.scroll_review {
        st.scroll_review = false;
        let tall = card.response.rect.height() > ui.clip_rect().height();
        card.response.scroll_to_me(tall.then_some(egui::Align::Min));
    }
}

fn perm_words(p: Perm) -> &'static str {
    match p {
        Perm::Ask => "Ask every time",
        Perm::Allow => "Allow without asking",
        Perm::Off => "Off",
    }
}

fn open(ui: &mut Ui, st: &mut ConnUi, id: &str) {
    let Some(idx) = st.store.connectors.iter().position(|c| c.id == id) else {
        st.view = View::List;
        return;
    };
    let mut c = st.store.connectors[idx].clone();
    if parts::back(ui, &c.name) {
        st.view = View::List;
        st.confirm_remove = None;
        st.key_edit.clear();
        return;
    }
    let mut changed = false;
    let mut remove = false;
    let (state, col) = status_text(st, &c);
    ui.add(egui::Label::new(RichText::new(state).size(style::T_MUTED).color(col)).wrap());
    style::muted(ui, &if c.kind == Kind::Http { c.url.clone() } else { c.command_line() });
    style::muted(ui, &c.privacy);
    style::muted(ui, &match c.last_used {
        Some(t) => format!("Last used {}", crate::history::when(t, crate::memory::Now::system().tz_min)),
        None => "Not used yet".into(),
    });
    if c.id == "windows_mcp" {
        parts::warn(ui, mcp::DANGEROUS_WARNING);
    }
    let mut on = c.enabled;
    if parts::switch_row(ui, "On", "", &mut on, true) {
        switch_off_or_on(&mut c, on);
        changed = true;
    }
    let testing = st.testing.as_deref() == Some(c.id.as_str());
    style::row(ui, "Connection", "", style::FIELD_W, |ui| {
        if style::button(ui, if testing { "Testing..." } else { "Test connection" }, Btn::Secondary, None, !testing && st.testing.is_none(), None).clicked() {
            st.testing = Some(c.id.clone());
            let slot = st.slot.clone();
            let cc = c.clone();
            std::thread::spawn(move || {
                let r = mcp::test_connection(&cc).map_err(|e| e.to_string());
                *slot.lock().unwrap() = Some((cc.id.clone(), r));
            });
        }
    });
    if c.kind == Kind::Http || c.id == "windows_mcp" {
        ui.add_space(style::S2);
        ui.add(egui::Label::new(style::strong(ui, "API key", style::T_BODY)));
        style::muted(ui, if c.has_key { "Saved (kept encrypted for this Windows user). It is never shown." } else { "None." });
        let k = st.key_edit.entry(c.id.clone()).or_default();
        parts::input(ui, "", k, "Paste a key", 1, true);
        ui.horizontal_wrapped(|ui| {
            if style::button(ui, "Save key", Btn::Secondary, None, !k.trim().is_empty(), None).clicked() {
                match mcp::vault::set(&c.id, k.trim()) {
                    Ok(()) => {
                        c.has_key = true;
                        changed = true;
                        k.clear();
                        mcp::disconnect(&c.id);
                    }
                    Err(e) => st.msg = format!("Could not keep the key: {e}"),
                }
            }
            if c.has_key && style::button(ui, "Clear key", Btn::Danger, None, true, None).clicked() {
                mcp::vault::remove(&c.id);
                c.has_key = false;
                changed = true;
                mcp::disconnect(&c.id);
            }
        });
    }
    changed |= parts::switch_row(ui, "Trust this connector's read-only hint", "Tools that say they only read run without asking.", &mut c.trust_read_only, true);
    parts::head(ui, "Tools");
    if c.tools.is_empty() {
        style::muted(ui, "No tools known yet. Press Test connection.");
    }
    for t in c.tools.clone() {
        let before = c.perm_of(&t);
        let mut p = before;
        let name = if t.read_only { format!("{} (says it only reads)", t.name) } else { t.name.clone() };
        style::row(ui, &name, &t.description, style::FIELD_W, |ui| {
            style::dropdown(ui, &format!("perm_{}_{}", c.id, t.name), perm_words(p), style::FIELD_W - style::S6, |ui| {
                for v in [Perm::Ask, Perm::Allow, Perm::Off] {
                    ui.selectable_value(&mut p, v, perm_words(v));
                }
            });
        });
        if p != before {
            c.perms.insert(t.name.clone(), p);
            changed = true;
        }
    }
    ui.add_space(style::S4);
    let asking = st.confirm_remove.as_deref() == Some(c.id.as_str());
    style::row(ui, "Remove this connector", if asking { "Its saved key is removed too." } else { "" }, style::FIELD_W, |ui| {
        if asking {
            if style::button(ui, "Yes, remove it", Btn::Danger, None, true, None).clicked() {
                remove = true;
            }
            if style::button(ui, "Cancel", Btn::Secondary, None, true, None).clicked() {
                st.confirm_remove = None;
            }
        } else if style::button(ui, "Remove", Btn::Danger, None, true, None).clicked() {
            st.confirm_remove = Some(c.id.clone());
        }
    });
    if changed {
        st.store.connectors[idx] = c.clone();
        save(st);
    }
    if remove {
        mcp::disconnect(&c.id);
        mcp::vault::remove(&c.id);
        st.store.connectors.retain(|x| x.id != c.id);
        st.confirm_remove = None;
        st.view = View::List;
        save(st);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn command_lines_split_with_quotes() {
        assert_eq!(split_command(r#"npx -y "my server" --flag"#), ("npx".to_string(), vec!["-y".to_string(), "my server".to_string(), "--flag".to_string()]));
        assert_eq!(split_command("  "), (String::new(), vec![]));
        let (p, a) = split_command(r#""C:\Program Files\x.exe" serve"#);
        assert_eq!((p.as_str(), a), (r"C:\Program Files\x.exe", vec!["serve".to_string()]));
    }
}
