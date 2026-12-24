//! The Activity page: the Export list in the heading bar, the search field over the outcome tabs, and the jobs under
//! day headings, each a closed card that opens in place.
use crate::history::Entry;
use crate::home::outcome_tone;
use crate::pages::plural;
use crate::style::{self, pal::*, Btn};
use egui::{Align, Layout, RichText, Ui, Vec2};
use std::collections::HashSet;

/// Saving the list. PDF and Word come with `src/export.rs` on the other branch: this module is the one place that
/// changes then.
pub mod export {
    use crate::history::Entry;
    use std::path::{Path, PathBuf};

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Kind {
        Text,
        Markdown,
    }

    /// The kinds that work now, as listed under Export.
    pub const KINDS: [(Kind, &str); 2] = [(Kind::Text, "Text (.txt)"), (Kind::Markdown, "Markdown (.md)")];

    /// A new file in `dir`, never over an old one: "name.txt", then "name (2).txt".
    pub fn save(kind: Kind, entries: &[&Entry], dir: &Path) -> std::io::Result<PathBuf> {
        use std::io::Write;
        let ext = match kind {
            Kind::Text => "txt",
            Kind::Markdown => "md",
        };
        let now = crate::memory::Now::system();
        let text = crate::history::export(entries, kind == Kind::Markdown, now.tz_min);
        let stem = format!("Brian-activity-{}", crate::usage::day_key(now.unix, now.tz_min));
        for n in 1..1000u32 {
            let name = if n == 1 { format!("{stem}.{ext}") } else { format!("{stem} ({n}).{ext}") };
            let path = dir.join(name);
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(mut f) => return f.write_all(text.as_bytes()).map(|_| path),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
        Err(std::io::Error::other("too many files of that name"))
    }
}

pub const OUTCOMES: [(&str, &str); 5] = [("", "All"), ("Done", "Done"), ("Stopped", "Stopped"), ("Denied", "Denied"), ("Failed", "Failed")];
const SHOWN: usize = 200;

#[derive(Default)]
pub struct State {
    pub query: String,
    pub outcome: String,
    /// which cards are open, by id (kept in memory only)
    pub open: HashSet<u64>,
    pub confirm_all: bool,
    pub export_open: bool,
}

#[derive(Debug, PartialEq)]
pub enum Act {
    Delete(u64),
    DeleteAll,
    Export(export::Kind),
}

/// How many entries each tab holds, within the search.
pub fn counts(all: &[Entry], query: &str) -> [usize; 5] {
    OUTCOMES.map(|(o, _)| crate::history::filter(all, query, o).len())
}

fn day_number(ts: i64, tz_min: i32) -> i64 {
    (ts + tz_min as i64 * 60).div_euclid(86400)
}

/// "Today", "Yesterday", or the date such as "20 Dec 2026".
pub fn day_name(ts: i64, now: i64, tz_min: i32) -> String {
    match day_number(now, tz_min) - day_number(ts, tz_min) {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        _ => {
            let key = crate::usage::day_key(ts, tz_min);
            let mut p = key.split('-');
            let (y, m, d) = (p.next().unwrap_or(""), p.next().and_then(|m| m.parse::<usize>().ok()).unwrap_or(1), p.next().and_then(|d| d.parse::<u32>().ok()).unwrap_or(1));
            let month = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][(m.clamp(1, 12)) - 1];
            format!("{d} {month} {y}")
        }
    }
}

/// The day headings of a newest-first list, each with its entries.
pub fn grouped<'a>(list: &[&'a Entry], now: i64, tz_min: i32) -> Vec<(String, Vec<&'a Entry>)> {
    let mut out: Vec<(String, Vec<&Entry>)> = Vec::new();
    for e in list {
        let day = day_name(e.ts, now, tz_min);
        match out.last_mut() {
            Some((d, v)) if *d == day => v.push(e),
            _ => out.push((day, vec![e])),
        }
    }
    out
}

fn clock(ts: i64, tz_min: i32) -> String {
    let s = (ts + tz_min as i64 * 60).rem_euclid(86400);
    format!("{:02}:{:02}", s / 3600, (s % 3600) / 60)
}

fn duration(secs: u32) -> String {
    if secs >= 60 { format!("{} min {} s", secs / 60, secs % 60) } else { format!("{secs} s") }
}

fn export_list(ui: &mut Ui, all: &[Entry], st: &mut State, act: &mut Option<Act>) {
    let b = style::button(ui, "Export", Btn::Primary, None, !all.is_empty(), None);
    if b.clicked() {
        st.export_open = !st.export_open;
    }
    if !st.export_open {
        return;
    }
    let area = egui::Area::new(egui::Id::new("export_list")).order(egui::Order::Foreground).pivot(egui::Align2::RIGHT_TOP).fixed_pos(b.rect.right_bottom() + Vec2::new(style::ZERO, style::S2)).show(ui.ctx(), |ui| {
        style::card_frame().inner_margin(egui::Margin::same(style::S2 as i8)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = style::S1;
            for (kind, label) in export::KINDS {
                if style::button(ui, label, Btn::Quiet, None, true, Some(style::FIELD_W - style::S6)).clicked() {
                    *act = Some(Act::Export(kind));
                    st.export_open = false;
                }
            }
        });
    });
    // a click elsewhere or Esc closes the list
    let outside = ui.input(|i| i.pointer.any_click() && i.pointer.interact_pos().is_some_and(|p| !area.response.rect.contains(p) && !b.rect.contains(p)));
    if outside || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        st.export_open = false;
    }
}

fn detail(ui: &mut Ui, name: &str, value: &str) {
    ui.horizontal_top(|ui| {
        ui.allocate_ui(Vec2::new(style::FIELD_W / 2.0, style::S4), |ui| {
            ui.set_width(style::FIELD_W / 2.0);
            style::muted(ui, name);
        });
        ui.add(egui::Label::new(RichText::new(value).size(style::T_MUTED).color(TEXT())).wrap());
    });
}

fn entry(ui: &mut Ui, e: &Entry, st: &mut State, tz_min: i32, act: &mut Option<Act>) {
    let open = st.open.contains(&e.id);
    style::card(ui, |ui| {
        ui.horizontal_top(|ui| {
            let pill_w = style::ICON_CIRCLE * 2.0;
            let w = (ui.available_width() - pill_w).max(style::ICON_CIRCLE);
            ui.allocate_ui_with_layout(Vec2::new(w, style::S4), Layout::top_down(Align::Min), |ui| {
                ui.set_width(w);
                let mut job = egui::text::LayoutJob::single_section(e.command.clone(), egui::TextFormat::simple(style::semi(ui, style::T_CARD), TEXT()));
                job.wrap.max_width = w;
                // closed: two lines at most
                if !open {
                    job.wrap.max_rows = 2;
                }
                let galley = ui.painter().layout_job(job);
                ui.add(egui::Label::new(galley));
            });
            ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
                style::pill(ui, &e.outcome, outcome_tone(&e.outcome));
            });
        });
        ui.horizontal_wrapped(|ui| {
            style::muted(ui, &format!("{}   {}   {}", clock(e.ts, tz_min), e.app, duration(e.secs)));
            if !e.device.is_empty() {
                style::muted(ui, "From the phone");
            }
            ui.add_space(style::S3);
            if style::more_link(ui, open) {
                if open {
                    st.open.remove(&e.id);
                } else {
                    st.open.insert(e.id);
                }
            }
        });
        if !open {
            return;
        }
        ui.add_space(style::S2);
        style::tile(ui, |ui| {
            ui.set_width(ui.available_width());
            if e.actions.is_empty() {
                style::muted(ui, "No steps were taken.");
            }
            for (i, a) in e.actions.iter().enumerate() {
                style::body(ui, &format!("{}. {a}", i + 1));
            }
        });
        ui.add_space(style::S1);
        if !e.window.is_empty() {
            detail(ui, "Window", &e.window);
        }
        detail(ui, "Steps", &plural(e.steps as u64, "step"));
        detail(ui, "Engine", &e.engine);
        detail(ui, "Tokens", &e.tokens.to_string());
        if !e.device.is_empty() {
            detail(ui, "Phone", &e.device);
        }
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if style::button(ui, "Delete", Btn::Danger, None, true, None).clicked() {
                    *act = Some(Act::Delete(e.id));
                }
            });
        });
    });
}

pub fn draw(ui: &mut Ui, all: &[Entry], st: &mut State, now: i64, tz_min: i32) -> Option<Act> {
    let mut act = None;
    ui.spacing_mut().item_spacing.y = style::GAP;
    style::heading_bar(ui, "Activity", |ui| export_list(ui, all, st, &mut act));
    style::content(ui, |ui| {
        style::search(ui, &mut st.query, "Search commands, apps and steps");
        let n = counts(all, &st.query);
        ui.horizontal_wrapped(|ui| {
            for ((o, label), n) in OUTCOMES.iter().zip(n) {
                if style::capsule(ui, label, Some(n), st.outcome == *o).clicked() {
                    st.outcome = o.to_string();
                }
            }
        });
        let list = crate::history::filter(all, &st.query, &st.outcome);
        let footer = style::BUTTON_H + style::GAP;
        let h = (ui.available_height() - footer).max(style::ICON_CIRCLE);
        egui::ScrollArea::vertical().id_salt("history").max_height(h).auto_shrink([false, false]).show(ui, |ui| {
            ui.set_width(ui.available_width());
            if all.is_empty() {
                style::empty_state(ui, "Nothing yet", "Jobs show up here when they finish.");
            } else if list.is_empty() {
                style::empty_state(ui, "No job matches", "Try other words or another tab.");
            }
            for (day, entries) in grouped(&list[..list.len().min(SHOWN)], now, tz_min) {
                ui.add_space(style::S1);
                style::heading(ui, &day, style::T_SECTION);
                for e in entries {
                    entry(ui, e, st, tz_min, &mut act);
                }
            }
        });
        if !all.is_empty() {
            ui.horizontal(|ui| {
                if st.confirm_all {
                    style::muted(ui, "Delete every job in this list's history?");
                    if style::button(ui, "Yes, delete all", Btn::Danger, None, true, None).clicked() {
                        act = Some(Act::DeleteAll);
                        st.confirm_all = false;
                    }
                    if style::button(ui, "Cancel", Btn::Secondary, None, true, None).clicked() {
                        st.confirm_all = false;
                    }
                } else if style::button(ui, "Delete all", Btn::Quiet, None, true, None).clicked() {
                    st.confirm_all = true;
                }
            });
        }
    });
    act
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::accesskit::Node;

    fn e(id: u64, ts: i64, command: &str, outcome: &str, step: &str) -> Entry {
        Entry { id, ts, command: command.into(), app: "notepad.exe".into(), window: "Notes".into(), outcome: outcome.into(), steps: 1, secs: 75, engine: "Gemini".into(), tokens: 10, actions: vec![step.into()], device: String::new() }
    }

    const NOW: i64 = 1_798_100_000;

    fn three() -> Vec<Entry> {
        vec![e(1, NOW - 3 * 86400, "old thing", "Failed", "Pressed Enter"), e(2, NOW - 86400, "write a note", "Done", "Typed the note"), e(3, NOW - 60, "send it", "Denied", "Asked first")]
    }

    #[test]
    fn days_counts_and_search() {
        let all = three();
        let list = crate::history::filter(&all, "", "");
        let g = grouped(&list, NOW, 0);
        assert_eq!(g.len(), 3);
        assert_eq!((g[0].0.as_str(), g[1].0.as_str()), ("Today", "Yesterday"));
        assert_eq!(g[2].0, day_name(NOW - 3 * 86400, NOW, 0));
        assert!(g[2].0.ends_with("2026"), "{}", g[2].0);
        assert_eq!(counts(&all, ""), [3, 1, 0, 1, 1]);
        assert_eq!(counts(&all, "typed"), [1, 1, 0, 0, 0], "the steps are searched");
        assert_eq!(counts(&all, "notepad"), [3, 1, 0, 1, 1], "and the app");
        assert_eq!(duration(75), "1 min 15 s");
    }

    struct Page {
        ctx: egui::Context,
        st: State,
        all: Vec<Entry>,
        nodes: Vec<Node>,
        acts: Vec<Act>,
    }

    impl Page {
        fn frame(&mut self, events: Vec<egui::Event>) {
            let raw = egui::RawInput { events, screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(900.0, 1400.0))), ..Default::default() };
            let (st, all, acts) = (&mut self.st, &self.all, &mut self.acts);
            let mut out = self.ctx.run_ui(raw, |ui| acts.extend(draw(ui, all, st, NOW, 0)));
            out.textures_delta.clear();
            if let Some(t) = out.platform_output.accesskit_update {
                self.nodes = t.nodes.into_iter().map(|(_, n)| n).collect();
            }
        }
        fn has(&self, label: &str) -> bool {
            self.nodes.iter().any(|n| n.label() == Some(label) || n.value() == Some(label))
        }
        fn click(&mut self, label: &str) {
            self.frame(vec![]);
            // the topmost one of that name
            let b = self.nodes.iter().filter(|n| n.label() == Some(label)).filter_map(|n| n.bounds()).min_by(|a, b| a.y0.total_cmp(&b.y0)).unwrap_or_else(|| panic!("no {label}"));
            let p = egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
            let press = |pressed| egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            self.frame(vec![egui::Event::PointerMoved(p)]);
            self.frame(vec![press(true)]);
            self.frame(vec![press(false)]);
            self.frame(vec![]);
        }
    }

    #[test]
    fn more_details_opens_closes_and_deletes() {
        let ctx = egui::Context::default();
        crate::view::apply_theme(&ctx);
        ctx.enable_accesskit();
        let mut p = Page { ctx, st: State::default(), all: three(), nodes: vec![], acts: vec![] };
        p.frame(vec![]);
        assert!(p.has("send it") && !p.has("1. Asked first") && !p.has("Delete"));
        p.click("More details");
        assert!(p.st.open.contains(&3), "newest first");
        assert!(p.has("1. Asked first") && p.has("Less details") && p.has("Delete"));
        p.click("More details");
        assert_eq!(p.st.open.len(), 2, "several can be open");
        p.click("Less details");
        assert_eq!(p.st.open.len(), 1);
        p.click("Delete");
        assert_eq!(p.acts, [Act::Delete(2)]);
        p.acts.clear();
        p.click("Delete all");
        assert!(p.acts.is_empty(), "a second confirmation");
        p.click("Yes, delete all");
        assert_eq!(p.acts, [Act::DeleteAll]);
        p.acts.clear();
        p.click("Export");
        assert!(p.has("Text (.txt)") && p.has("Markdown (.md)") && !p.has("PDF (.pdf)"), "only kinds that work");
        p.click("Markdown (.md)");
        assert_eq!(p.acts, [Act::Export(export::Kind::Markdown)]);
        assert!(!p.st.export_open);
    }

    #[test]
    fn saving_never_overwrites() {
        let d = std::env::temp_dir().join(format!("brian-export-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let all = three();
        let list: Vec<&Entry> = all.iter().collect();
        let a = export::save(export::Kind::Text, &list, &d).unwrap();
        std::fs::write(&a, "mine").unwrap();
        let b = export::save(export::Kind::Text, &list, &d).unwrap();
        assert!(b.to_string_lossy().ends_with(" (2).txt"), "{b:?}");
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "mine");
        assert!(std::fs::read_to_string(&b).unwrap().contains("write a note"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
