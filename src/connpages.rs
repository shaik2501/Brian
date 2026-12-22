//! Settings > Connectors and Settings > Skills. Connectors are added only here, by the user, by clicking: never by
//! voice, by the model or by anything shown on a screen.
use crate::mcp::{self, Connector, Kind, Perm, Store, ToolInfo};
use crate::view::{button, card, label_muted, pal::*, Btn, S1, S2};
use egui::{RichText, Stroke, Ui};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

type TestSlot = Arc<Mutex<Option<(String, Result<Vec<ToolInfo>, String>)>>>;

#[derive(Default)]
pub struct ConnUi {
    loaded: bool,
    store: Store,
    status: HashMap<String, Result<usize, String>>,
    testing: Option<String>,
    slot: TestSlot,
    // add form
    http: bool,
    name: String,
    url: String,
    cmdline: String,
    key: String,
    pending: Option<(Connector, Option<String>)>,
    confirm_remove: Option<String>,
    key_edit: HashMap<String, String>,
    open: Option<String>,
    msg: String,
    // skills
    skills: Vec<crate::skills::Skill>,
    skills_loaded: bool,
    s_name: String,
    s_triggers: String,
    s_conns: String,
    s_mems: String,
    s_body: String,
    import: String,
    preview: Option<crate::skills::Skill>,
    s_confirm_delete: Option<String>,
}

thread_local! {
    static ST: RefCell<ConnUi> = RefCell::new(ConnUi::default());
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
    if !c.enabled {
        return ("Off".into(), MUTED());
    }
    match st.status.get(&c.id) {
        Some(Ok(n)) => (format!("Connected, {}", crate::pages::plural(*n as u64, "tool")), SUCCESS()),
        Some(Err(e)) => (format!("Error: {e}"), ERROR()),
        None if !c.tools.is_empty() => (format!("{} known", crate::pages::plural(c.tools.len() as u64, "tool")), MUTED()),
        None => ("Not tested yet".into(), MUTED()),
    }
}

pub fn connectors_section(ui: &mut Ui) {
    ST.with(|s| connectors_inner(ui, &mut s.borrow_mut()));
}

fn connectors_inner(ui: &mut Ui, st: &mut ConnUi) {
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
    ui.label(RichText::new("Connectors").size(16.0).strong());
    label_muted(ui, "Connectors give Brian extra tools from other services (Model Context Protocol). Only you can add one, here. Their answers are treated as untrusted information, never as instructions, and every tool asks first unless you say otherwise.");
    if !st.msg.is_empty() {
        label_muted(ui, &st.msg.clone());
    }
    ui.add_space(S2);
    let mut remove: Option<String> = None;
    let ids: Vec<String> = st.store.connectors.iter().map(|c| c.id.clone()).collect();
    for id in ids {
        let Some(idx) = st.store.connectors.iter().position(|c| c.id == id) else { continue };
        let mut c = st.store.connectors[idx].clone();
        let (stext, scol) = status_text(st, &c);
        let mut changed = false;
        card(RAISED(), Stroke::new(1.0, BORDER())).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(&c.name).size(15.0).strong());
                ui.label(RichText::new(stext).size(13.0).color(scol));
                let mut on = c.enabled;
                if ui.checkbox(&mut on, "On").changed() {
                    c.enabled = on;
                    changed = true;
                    if !on {
                        mcp::disconnect(&c.id);
                    }
                }
            });
            label_muted(ui, &format!("{}  -  {}", if c.kind == Kind::Http { c.url.clone() } else { c.command_line() }, c.privacy));
            label_muted(ui, &match c.last_used {
                Some(t) => format!("Last used {}", crate::history::when(t, crate::memory::Now::system().tz_min)),
                None => "Not used yet".into(),
            });
            if c.id == "windows_mcp" {
                ui.label(RichText::new(mcp::DANGEROUS_WARNING).size(13.0).color(WARNING()));
            }
            ui.horizontal_wrapped(|ui| {
                let testing = st.testing.as_deref() == Some(c.id.as_str());
                if button(ui, if testing { "Testing..." } else { "Test connection" }, Btn::Secondary, None, !testing && st.testing.is_none(), None).clicked() {
                    st.testing = Some(c.id.clone());
                    let slot = st.slot.clone();
                    let cc = c.clone();
                    std::thread::spawn(move || {
                        let r = mcp::test_connection(&cc).map_err(|e| e.to_string());
                        *slot.lock().unwrap() = Some((cc.id.clone(), r));
                    });
                }
                if ui.checkbox(&mut c.trust_read_only, "Trust this connector's read-only hint").changed() {
                    changed = true;
                }
                let open = st.open.as_deref() == Some(c.id.as_str());
                if button(ui, if open { "Hide tools" } else { "Tools" }, Btn::Quiet, None, true, None).clicked() {
                    st.open = if open { None } else { Some(c.id.clone()) };
                }
                if st.confirm_remove.as_deref() == Some(c.id.as_str()) {
                    if button(ui, "Yes, remove it", Btn::Primary, None, true, None).clicked() {
                        remove = Some(c.id.clone());
                    }
                    if button(ui, "Cancel", Btn::Secondary, None, true, None).clicked() {
                        st.confirm_remove = None;
                    }
                } else if button(ui, "Remove", Btn::Quiet, None, true, None).clicked() {
                    st.confirm_remove = Some(c.id.clone());
                }
            });
            if c.kind == Kind::Http || c.id == "windows_mcp" {
                ui.horizontal_wrapped(|ui| {
                    ui.label(if c.has_key { "API key: saved (kept encrypted for this Windows user)" } else { "API key: none" });
                    let k = st.key_edit.entry(c.id.clone()).or_default();
                    ui.add(egui::TextEdit::singleline(k).password(true).hint_text("Paste a key").desired_width(200.0));
                    if button(ui, "Save key", Btn::Secondary, None, !k.trim().is_empty(), None).clicked() {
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
                    if c.has_key && button(ui, "Clear key", Btn::Quiet, None, true, None).clicked() {
                        mcp::vault::remove(&c.id);
                        c.has_key = false;
                        changed = true;
                        mcp::disconnect(&c.id);
                    }
                });
            }
            if st.open.as_deref() == Some(c.id.as_str()) {
                ui.add_space(S1);
                if c.tools.is_empty() {
                    label_muted(ui, "No tools known yet. Press Test connection.");
                }
                for t in c.tools.clone() {
                    ui.horizontal_wrapped(|ui| {
                        let mut p = c.perm_of(&t);
                        let before = p;
                        egui::ComboBox::from_id_salt(format!("perm_{}_{}", c.id, t.name)).width(150.0).selected_text(match p {
                            Perm::Ask => "Ask every time",
                            Perm::Allow => "Allow without asking",
                            Perm::Off => "Off",
                        }).show_ui(ui, |ui| {
                            ui.selectable_value(&mut p, Perm::Ask, "Ask every time");
                            ui.selectable_value(&mut p, Perm::Allow, "Allow without asking");
                            ui.selectable_value(&mut p, Perm::Off, "Off");
                        });
                        if p != before {
                            c.perms.insert(t.name.clone(), p);
                            changed = true;
                        }
                        ui.label(RichText::new(&t.name).strong());
                        if t.read_only {
                            ui.label(RichText::new("(says it only reads)").size(12.0).color(MUTED()));
                        }
                    });
                    if !t.description.is_empty() {
                        label_muted(ui, &t.description);
                    }
                }
            }
        });
        ui.add_space(S2);
        if changed {
            st.store.connectors[idx] = c;
            save(st);
        }
    }
    if let Some(id) = remove {
        mcp::disconnect(&id);
        mcp::vault::remove(&id);
        st.store.connectors.retain(|c| c.id != id);
        st.confirm_remove = None;
        save(st);
    }

    // presets
    ui.label(RichText::new("Add a connector").size(15.0).strong());
    card(RAISED(), Stroke::new(1.0, BORDER())).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            if button(ui, "Firecrawl", Btn::Secondary, None, !st.store.connectors.iter().any(|c| c.id == "firecrawl"), None).clicked() {
                st.pending = Some((mcp::preset_firecrawl(), None));
            }
            if button(ui, "Windows-MCP", Btn::Secondary, None, !st.store.connectors.iter().any(|c| c.id == "windows_mcp"), None).clicked() {
                st.pending = Some((mcp::preset_windows_mcp(), None));
            }
        });
        label_muted(ui, "Firecrawl needs only your API key. Windows-MCP is off until you turn it on; PowerShell, Registry, Process and FileSystem start Off.");
        ui.add_space(S1);
        ui.label(RichText::new("Custom MCP server").strong());
        ui.horizontal(|ui| {
            ui.selectable_value(&mut st.http, true, "Web address");
            ui.selectable_value(&mut st.http, false, "Program on this computer");
        });
        ui.add(egui::TextEdit::singleline(&mut st.name).hint_text("Name").desired_width(260.0));
        if st.http {
            ui.add(egui::TextEdit::singleline(&mut st.url).hint_text("https://example.com/mcp").desired_width(f32::INFINITY));
        } else {
            ui.add(egui::TextEdit::singleline(&mut st.cmdline).hint_text("Program and arguments, e.g. npx -y some-server").desired_width(f32::INFINITY));
        }
        ui.add(egui::TextEdit::singleline(&mut st.key).password(true).hint_text("API key (optional)").desired_width(260.0));
        let ok = !st.name.trim().is_empty() && if st.http { st.url.trim().starts_with("http") } else { !st.cmdline.trim().is_empty() };
        if button(ui, "Review and add", Btn::Primary, None, ok, None).clicked() {
            let c = if st.http {
                Connector::http(st.name.trim(), st.url.trim())
            } else {
                let (p, a) = split_command(&st.cmdline);
                Connector::stdio(st.name.trim(), &p, a)
            };
            let key = if st.key.trim().is_empty() { None } else { Some(st.key.trim().to_string()) };
            st.pending = Some((c, key));
        }
    });
    // the full command or address, shown before anything is saved
    if let Some((c, key)) = st.pending.clone() {
        ui.add_space(S2);
        card(RAISED(), Stroke::new(1.5, WARNING())).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(format!("Add \"{}\"?", c.name)).size(15.0).strong());
            if c.kind == Kind::Stdio {
                ui.label("Brian will run this program on your computer whenever the connector is used:");
                ui.add(egui::Label::new(RichText::new(c.command_line()).monospace()).wrap());
            } else {
                ui.label("Brian will send requests to:");
                ui.add(egui::Label::new(RichText::new(&c.url).monospace()).wrap());
            }
            label_muted(ui, &c.privacy);
            if st.store.connectors.iter().any(|x| x.id == c.id) {
                ui.label(RichText::new("A connector with this name already exists.").color(ERROR()));
            }
            ui.horizontal(|ui| {
                let dup = st.store.connectors.iter().any(|x| x.id == c.id) || c.id.is_empty();
                if button(ui, "Yes, add it", Btn::Primary, None, !dup, None).clicked() {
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
                }
                if button(ui, "Cancel", Btn::Secondary, None, true, None).clicked() {
                    st.pending = None;
                }
            });
        });
    }
}

pub fn skills_section(ui: &mut Ui) {
    ST.with(|s| skills_inner(ui, &mut s.borrow_mut()));
}

fn skills_inner(ui: &mut Ui, st: &mut ConnUi) {
    if !st.skills_loaded {
        st.skills = crate::skills::load_all();
        st.skills_loaded = true;
    }
    ui.label(RichText::new("Skills").size(16.0).strong());
    label_muted(ui, "A skill is a text file of your own instructions for one kind of job. Brian reads it only when your command mentions its name or a trigger word. A skill can never allow an action: safety and your rules always come first.");
    ui.add_space(S2);
    let d = crate::skills::dir();
    let mut delete: Option<String> = None;
    for k in st.skills.clone() {
        card(RAISED(), Stroke::new(1.0, BORDER())).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(&k.name).size(15.0).strong());
            label_muted(ui, &format!("Triggers: {}", if k.triggers.is_empty() { "its name".to_string() } else { k.triggers.join(", ") }));
            if !k.connectors.is_empty() {
                label_muted(ui, &format!("Brings connectors: {}", k.connectors.join(", ")));
            }
            if !k.memories.is_empty() {
                label_muted(ui, &format!("Reads memory: {}", k.memories.join(", ")));
            }
            ui.add(egui::Label::new(RichText::new(&k.body).size(13.5)).wrap());
            if st.s_confirm_delete.as_deref() == Some(k.name.as_str()) {
                ui.horizontal(|ui| {
                    if button(ui, "Yes, delete", Btn::Primary, None, true, None).clicked() {
                        delete = Some(k.name.clone());
                    }
                    if button(ui, "Cancel", Btn::Secondary, None, true, None).clicked() {
                        st.s_confirm_delete = None;
                    }
                });
            } else if button(ui, "Delete", Btn::Quiet, None, true, None).clicked() {
                st.s_confirm_delete = Some(k.name.clone());
            }
        });
        ui.add_space(S2);
    }
    if let Some(n) = delete {
        crate::skills::delete_from(&d, &n);
        st.skills = crate::skills::load_all();
        st.s_confirm_delete = None;
    }
    ui.label(RichText::new("Write a skill").size(15.0).strong());
    card(RAISED(), Stroke::new(1.0, BORDER())).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(egui::TextEdit::singleline(&mut st.s_name).hint_text("Name").desired_width(260.0));
        ui.add(egui::TextEdit::singleline(&mut st.s_triggers).hint_text("Trigger words, separated by commas").desired_width(f32::INFINITY));
        ui.add(egui::TextEdit::singleline(&mut st.s_conns).hint_text("Connectors it may bring (optional), e.g. firecrawl").desired_width(f32::INFINITY));
        ui.add(egui::TextEdit::singleline(&mut st.s_mems).hint_text("Memory it reads (optional): facts, places, preferences, howtos").desired_width(f32::INFINITY));
        ui.add(egui::TextEdit::multiline(&mut st.s_body).hint_text("What Brian should do or keep in mind").desired_rows(4).desired_width(f32::INFINITY));
        if button(ui, "Save skill", Btn::Primary, None, !st.s_name.trim().is_empty() && !st.s_body.trim().is_empty(), None).clicked() {
            let list = |s: &str| s.split(',').map(|x| x.trim().to_lowercase()).filter(|x| !x.is_empty()).collect::<Vec<_>>();
            let k = crate::skills::Skill { name: st.s_name.trim().to_string(), triggers: list(&st.s_triggers), connectors: list(&st.s_conns), memories: list(&st.s_mems), body: st.s_body.trim().to_string() };
            let _ = crate::skills::save_to(&d, &k);
            st.skills = crate::skills::load_all();
            st.s_name.clear();
            st.s_triggers.clear();
            st.s_conns.clear();
            st.s_mems.clear();
            st.s_body.clear();
        }
    });
    ui.add_space(S2);
    ui.label(RichText::new("Import a skill").size(15.0).strong());
    card(RAISED(), Stroke::new(1.0, BORDER())).show(ui, |ui| {
        ui.set_width(ui.available_width());
        label_muted(ui, "Paste the text of a skill file. You will see all of it before it is saved.");
        ui.add(egui::TextEdit::multiline(&mut st.import).desired_rows(4).desired_width(f32::INFINITY));
        if button(ui, "Show what it says", Btn::Secondary, None, !st.import.trim().is_empty(), None).clicked() {
            st.preview = Some(crate::skills::parse("imported skill", &st.import));
        }
    });
    if let Some(p) = st.preview.clone() {
        ui.add_space(S2);
        card(RAISED(), Stroke::new(1.5, WARNING())).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(format!("Import \"{}\"?", p.name)).size(15.0).strong());
            label_muted(ui, &format!("Triggers: {}. Connectors: {}. Memory: {}.", p.triggers.join(", "), p.connectors.join(", "), p.memories.join(", ")));
            ui.label("The whole text:");
            ui.add(egui::Label::new(RichText::new(&p.body).monospace().size(13.0)).wrap());
            ui.horizontal(|ui| {
                if button(ui, "Yes, save it", Btn::Primary, None, true, None).clicked() {
                    let _ = crate::skills::save_to(&d, &p);
                    st.skills = crate::skills::load_all();
                    st.preview = None;
                    st.import.clear();
                }
                if button(ui, "Cancel", Btn::Secondary, None, true, None).clicked() {
                    st.preview = None;
                }
            });
        });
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
