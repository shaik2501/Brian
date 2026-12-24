//! Settings > Memory: the switches and one row, and behind "Open" the page with everything Brian remembers.
//! No memory text is ever drawn on the section itself.
use crate::memory::{EntityKind, FactGroup, Kind};
use crate::settings_parts as parts;
use crate::style::{self, Btn};
use crate::view::{clip, MemView, SAct, SettingsCtx};
use egui::Ui;
use std::collections::HashSet;

/// The tabs of the memory page, in order.
pub const TABS: [&str; 5] = ["Facts", "What you did", "How-tos", "Short-term", "Archived"];

/// The page's state: an edit in progress, a "delete all" waiting for its confirmation, what is open.
#[derive(Default)]
pub struct MemUi {
    pub edit: Option<(Kind, u64, String, String)>,
    pub confirm_all: Option<Kind>,
    /// the memory page is open (Home's Memory tile sets this too)
    pub page: bool,
    pub tab: usize,
    pub query: String,
    /// (tab, id) of the entries that are open
    pub open: HashSet<(usize, u64)>,
    /// made-up routines for tests and pictures; None reads the saved ones
    pub routines: Option<Vec<crate::routines::Routine>>,
}

pub fn section(ui: &mut Ui, c: &mut SettingsCtx, acts: &mut Vec<SAct>) {
    if c.mem_ui.page {
        page(ui, c.mem, c.mem_ui, c.edit.memory_on, acts);
        return;
    }
    style::muted(ui, "Brian remembers what you tell it and what it did, on this computer only. It never allows an action: Brian still asks before anything risky.");
    let e = &mut *c.edit;
    let mut changed = parts::switch_row(ui, "Memory on", "", &mut e.memory_on, true);
    let on = e.memory_on;
    changed |= parts::switch_row(ui, "Remember what we did", "", &mut e.memory_episodes, on);
    changed |= parts::switch_row(ui, "Learn facts from what I say", "Only from your own words to Brian. Each one shows as \"Saved\" with an Undo.", &mut e.extract_facts, on);
    if changed {
        acts.push(SAct::SectionChanged);
    }
    let count = crate::pages::plural(c.mem.counts.facts as u64, "thing");
    let line = if on { format!("{count} remembered") } else { format!("Memory is off. {count} remembered, still here to open and delete.") };
    style::row(ui, "Brian's memory", &line, style::FIELD_W / 2.0, |ui| {
        if style::button(ui, "Open", Btn::Secondary, None, true, None).clicked() {
            c.mem_ui.page = true;
        }
    });
    if let Some(err) = &c.mem.write_error {
        parts::warn(ui, &format!("Brian could not save its memory: {err}"));
    }
    // The two routine controls ("Replay saved routines when I repeat a typed command", "Forget all routines")
    // are added here. A change of `routines_on` is saved by pushing SAct::SectionChanged.
}

fn found(q: &str, texts: &[&str]) -> bool {
    q.is_empty() || texts.iter().any(|t| t.to_lowercase().contains(q))
}

fn kind_name(k: EntityKind) -> &'static str {
    match k {
        EntityKind::Person => "Person",
        EntityKind::App => "App",
        EntityKind::Site => "Site",
        EntityKind::Project => "Project",
        EntityKind::Place => "Place",
        EntityKind::Thing => "Thing",
        EntityKind::Preference => "Preference",
    }
}

fn when(ts: i64) -> String {
    crate::history::when(ts, crate::memory::Now::system().tz_min)
}

/// The Edit box of one entry, in place of its content. True while it is shown.
fn edit_box(ui: &mut Ui, st: &mut MemUi, kind: Kind, id: u64, labels: (&str, &str), acts: &mut Vec<SAct>) -> bool {
    let Some((k, i, a, b)) = st.edit.as_mut() else { return false };
    if *k != kind || *i != id {
        return false;
    }
    parts::input(ui, labels.0, a, "", 1, false);
    if !labels.1.is_empty() {
        parts::input(ui, labels.1, b, "", 3, false);
    }
    let (a, b) = (a.clone(), b.clone());
    let mut done = false;
    ui.horizontal(|ui| {
        if style::button(ui, "Save", Btn::Primary, None, true, None).clicked() {
            acts.push(match kind {
                Kind::Facts => SAct::MemEditFact(id, a.clone()),
                Kind::Episodes => SAct::MemEditEpisode(id, a.clone(), b.clone()),
                _ => SAct::MemEditHowTo(id, a.clone(), b.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect()),
            });
            done = true;
        }
        if style::button(ui, "Cancel", Btn::Secondary, None, true, None).clicked() {
            done = true;
        }
    });
    if done {
        st.edit = None;
    }
    true
}

/// Edit and Delete of one thing.
fn edit_delete(ui: &mut Ui) -> (bool, bool) {
    let (mut edit, mut del) = (false, false);
    ui.horizontal_wrapped(|ui| {
        edit = style::button(ui, "Edit", Btn::Secondary, None, true, None).clicked();
        del = style::button(ui, "Delete", Btn::Danger, None, true, None).clicked();
    });
    (edit, del)
}

/// "all 3 facts (note)", or "the only fact".
fn counted(n: usize, one: &str, note: &str) -> String {
    let mut words = one.splitn(2, ' ');
    let (noun, rest) = (words.next().unwrap_or(one), words.next().map_or(String::new(), |r| format!(" {r}")));
    let mut s = if n == 1 { format!("the only {noun}{rest}") } else { format!("all {n} {noun}s{rest}") };
    if !note.is_empty() {
        s.push_str(&format!(" ({note})"));
    }
    s
}

/// "once" for one, else "3 times".
fn times(n: u32) -> String {
    if n == 1 { "once".into() } else { format!("{n} times") }
}

/// The line of a closed entry that has steps; nothing when there are none to count.
fn steps_line(n: usize) -> String {
    if n == 0 { String::new() } else { crate::pages::plural(n as u64, "step") }
}

/// "Delete all" at the bottom of a list, with a confirm step.
fn delete_all(ui: &mut Ui, st: &mut MemUi, kind: Kind, label: &str, what: &str, acts: &mut Vec<SAct>) {
    ui.add_space(style::S4);
    style::hline(ui);
    if st.confirm_all == Some(kind) {
        parts::warn(ui, &format!("Delete {what}? This cannot be undone."));
        ui.horizontal_wrapped(|ui| {
            if style::button(ui, "Cancel", Btn::Secondary, None, true, None).clicked() {
                st.confirm_all = None;
            }
            if style::button(ui, "Yes, delete all", Btn::Danger, None, true, None).clicked() {
                acts.push(SAct::MemDeleteAll(kind));
                st.confirm_all = None;
            }
        });
    } else if style::button(ui, label, Btn::Danger, None, true, None).clicked() {
        st.confirm_all = Some(kind);
    }
}

/// Opens or closes entry `id` of the current tab.
fn flip(st: &mut MemUi, id: u64) {
    if !st.open.remove(&(st.tab, id)) {
        st.open.insert((st.tab, id));
    }
}

fn page(ui: &mut Ui, mem: &MemView, st: &mut MemUi, on: bool, acts: &mut Vec<SAct>) {
    if parts::back(ui, "Brian's memory") {
        st.page = false;
        st.confirm_all = None;
        st.edit = None;
        return;
    }
    if !on {
        parts::warn(ui, "Memory is off: nothing new is saved. You can still read and delete what is here.");
    }
    if let Some(err) = &mem.write_error {
        parts::warn(ui, &format!("Brian could not save its memory: {err}"));
    }
    let routines = st.routines.clone().unwrap_or_else(|| crate::routines::load_from(&crate::routines::path()));
    style::search(ui, &mut st.query, "Search memory");
    ui.add_space(style::S1);
    let counts = [mem.facts.iter().map(|g| g.current.len()).sum(), mem.episodes.len(), mem.howtos.len() + routines.len(), mem.short.len(), mem.archived.len()];
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = style::S1;
        // tighter than the usual capsule, so the five fit on one line at the smallest usual window
        for (i, name) in TABS.iter().enumerate() {
            if style::capsule_tight(ui, name, Some(counts[i]), st.tab == i).clicked() {
                st.tab = i;
                st.confirm_all = None;
            }
        }
    });
    ui.add_space(style::S2);
    let q = st.query.trim().to_lowercase();
    let shown = match st.tab {
        0 => facts(ui, mem, st, &q, acts),
        1 => episodes(ui, mem, st, &q, acts),
        2 => howtos(ui, mem, &routines, st, &q, acts),
        3 => short(ui, mem, st, &q),
        _ => archived(ui, mem, st, &q, acts),
    };
    if shown == 0 {
        if !q.is_empty() {
            style::empty_state(ui, "Nothing matches", "Try other words, or look in another tab.");
        } else {
            let line = match st.tab {
                0 => "Say \"remember that Sam is my brother\" and it shows up here.",
                1 => "Finished jobs show up here.",
                2 => "After a job, say \"remember how to do that\" to keep its steps.",
                3 => "Brian keeps your last few tasks for a few minutes.",
                _ => "Old facts that were put away show up here.",
            };
            style::empty_state(ui, "Nothing yet", line);
        }
    }
    // not while searching: it would look as if only what was found goes
    if q.is_empty() && counts[st.tab] > 0 {
        match st.tab {
            0 => {
                // every fact goes: the current, the earlier and the archived ones
                let n = mem.facts.iter().map(|g| g.current.len() + g.history.len()).sum::<usize>() + mem.archived.len();
                let what = counted(n, "fact", "including earlier and archived ones");
                delete_all(ui, st, Kind::Facts, "Delete all facts", &what, acts)
            }
            1 => delete_all(ui, st, Kind::Episodes, "Delete all of what you did", &counted(mem.episodes.len(), "thing you did", ""), acts),
            2 if !mem.howtos.is_empty() => delete_all(ui, st, Kind::HowTos, "Delete all how-tos", &counted(mem.howtos.len(), "how-to", "saved routines stay"), acts),
            3 => {
                ui.add_space(style::S4);
                style::hline(ui);
                if style::button(ui, "Forget recent tasks", Btn::Danger, None, true, None).clicked() {
                    acts.push(SAct::ForgetRecent);
                }
            }
            _ => {}
        }
    }
}

/// One entry per person, app, site and so on. Returns how many are shown.
fn facts(ui: &mut Ui, mem: &MemView, st: &mut MemUi, q: &str, acts: &mut Vec<SAct>) -> usize {
    let mut groups: Vec<&FactGroup> = mem.facts.iter().filter(|g| !g.current.is_empty() || !g.history.is_empty()).collect();
    groups.sort_by_key(|g| (g.entity.kind as u8, g.entity.name.to_lowercase()));
    let mut n = 0;
    for g in groups {
        let hit = g.current.iter().chain(&g.history).find(|e| !q.is_empty() && e.text.to_lowercase().contains(q));
        if !found(q, &[&g.entity.name, kind_name(g.entity.kind)]) && hit.is_none() {
            continue;
        }
        n += 1;
        let id = g.entity.id;
        let mut line = format!("{}, {}", kind_name(g.entity.kind), crate::pages::plural(g.current.len() as u64, "fact"));
        if let Some(e) = hit {
            line.push_str(&format!(": {}", clip(&e.text, 80)));
        }
        let open = st.open.contains(&(st.tab, id));
        if parts::entry(ui, &g.entity.name, &line, open, |ui| {
            for e in &g.current {
                if edit_box(ui, st, Kind::Facts, e.id, ("The fact", ""), acts) {
                    continue;
                }
                style::body(ui, &e.text);
                let (ed, del) = edit_delete(ui);
                if ed {
                    st.edit = Some((Kind::Facts, e.id, e.text.clone(), String::new()));
                }
                if del {
                    acts.push(SAct::MemDelete(Kind::Facts, e.id));
                }
                style::hline(ui);
            }
            if !g.history.is_empty() {
                style::muted(ui, "Earlier");
                for e in &g.history {
                    style::muted(ui, &e.text);
                }
            }
            if style::button(ui, "Delete all about this", Btn::Danger, None, true, None).clicked() {
                acts.push(SAct::MemDeleteEntity(id));
            }
        }) {
            flip(st, id);
        }
    }
    n
}

/// The newest first, at most 60 at a time (the search reaches all of them).
fn episodes(ui: &mut Ui, mem: &MemView, st: &mut MemUi, q: &str, acts: &mut Vec<SAct>) -> usize {
    let mut n = 0;
    for e in mem.episodes.iter().rev().filter(|e| found(q, &[&e.command, &e.result, &e.place])).take(60) {
        n += 1;
        let open = st.open.contains(&(st.tab, e.id));
        if parts::entry(ui, &clip(&e.command, if open { 400 } else { 90 }), &when(e.ts), open, |ui| {
            if edit_box(ui, st, Kind::Episodes, e.id, ("What you asked", "What happened"), acts) {
                return;
            }
            style::body(ui, &e.result);
            let place = if e.place.is_empty() { String::new() } else { format!(" in {}", e.place) };
            style::muted(ui, &format!("{}{place}, {} s", e.outcome.as_str(), e.secs));
            let (ed, del) = edit_delete(ui);
            if ed {
                st.edit = Some((Kind::Episodes, e.id, e.command.clone(), e.result.clone()));
            }
            if del {
                acts.push(SAct::MemDelete(Kind::Episodes, e.id));
            }
        }) {
            flip(st, e.id);
        }
    }
    n
}

/// How-tos, then the saved routines (steps replayed by element name when a typed command is repeated).
fn howtos(ui: &mut Ui, mem: &MemView, routines: &[crate::routines::Routine], st: &mut MemUi, q: &str, acts: &mut Vec<SAct>) -> usize {
    let mut n = 0;
    for h in &mem.howtos {
        let steps = h.steps.join("\n");
        if !found(q, &[&h.name, &steps]) {
            continue;
        }
        n += 1;
        let open = st.open.contains(&(st.tab, h.id));
        if parts::entry(ui, &h.name, &steps_line(h.steps.len()), open, |ui| {
            if edit_box(ui, st, Kind::HowTos, h.id, ("Name", "Steps, one on each line"), acts) {
                return;
            }
            for (i, s) in h.steps.iter().enumerate() {
                style::body(ui, &format!("{}. {s}", i + 1));
            }
            style::muted(ui, &format!("Worked {}, failed {}", times(h.success), times(h.failure)));
            let (ed, del) = edit_delete(ui);
            if ed {
                st.edit = Some((Kind::HowTos, h.id, h.name.clone(), steps.clone()));
            }
            if del {
                acts.push(SAct::MemDelete(Kind::HowTos, h.id));
            }
        }) {
            flip(st, h.id);
        }
    }
    let list: Vec<(usize, &crate::routines::Routine)> = routines.iter().enumerate().filter(|(_, r)| found(q, &[&r.command])).collect();
    if !list.is_empty() {
        parts::head(ui, "Saved routines");
        style::muted(ui, "When a typed command succeeds, Brian keeps its steps and replays them next time.");
    }
    for (i, r) in list {
        n += 1;
        // routines have no number of their own: counted down from the top so they never meet a how-to's
        let id = u64::MAX - i as u64;
        let open = st.open.contains(&(st.tab, id));
        if parts::entry(ui, &clip(&r.command, 90), &steps_line(r.steps.len()), open, |ui| {
            style::muted(ui, &format!("Worked {}, failed {}. A routine that fails twice in a row is dropped.", times(r.ok), times(r.fails)));
            if style::button(ui, "Delete", Btn::Danger, None, true, None).clicked() {
                acts.push(SAct::RoutineDelete(r.key.clone()));
            }
        }) {
            flip(st, id);
        }
    }
    n
}

fn short(ui: &mut Ui, mem: &MemView, st: &mut MemUi, q: &str) -> usize {
    let mut n = 0;
    for s in mem.short.iter().filter(|s| found(q, &[&s.command, &s.result, &s.place])) {
        n += 1;
        let id = s.index as u64;
        let open = st.open.contains(&(st.tab, id));
        let ago = if s.ago_secs < 60 { "Just now".to_string() } else { format!("{} min ago", s.ago_secs / 60) };
        if parts::entry(ui, &clip(&s.command, 90), &ago, open, |ui| {
            style::body(ui, &s.result);
            if !s.place.is_empty() {
                style::muted(ui, &s.place);
            }
            for (k, v) in &s.notes {
                style::muted(ui, &format!("{k}: {v}"));
            }
        }) {
            flip(st, id);
        }
    }
    n
}

fn archived(ui: &mut Ui, mem: &MemView, st: &mut MemUi, q: &str, acts: &mut Vec<SAct>) -> usize {
    let mut n = 0;
    for e in mem.archived.iter().filter(|e| found(q, &[&e.text])) {
        n += 1;
        let open = st.open.contains(&(st.tab, e.id));
        if parts::entry(ui, &clip(&e.text, if open { 400 } else { 90 }), "", open, |ui| {
            style::muted(ui, &format!("Saved {}", when(e.created)));
            if style::button(ui, "Restore", Btn::Secondary, None, true, None).clicked() {
                acts.push(SAct::MemRestore(e.id));
            }
        }) {
            flip(st, e.id);
        }
    }
    n
}
