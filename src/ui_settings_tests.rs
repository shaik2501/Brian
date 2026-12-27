//! Settings > Voice, Bubble & cursor, Memory, Rules, Connectors, Skills: behaviour and pictures. Made-up data only.
use super::*;
use crate::mcp::{self, Perm, ToolInfo};
use crate::memory::{Edge, Entity, EntityKind, Episode, FactGroup, HowTo, Kind, Obj, Outcome, ShortView};
use crate::rules::{Effect, Rules, What};
use crate::settings_connectors as conn;
use crate::settings_rules::{Change, RulesUi, Which};
use crate::settings_skills as sk;
use crate::skills::Skill;
use egui::accesskit::{Node, Role};

const NOW: i64 = 1_798_100_000;

fn edge(id: u64, text: &str, closed: bool) -> Edge {
    Edge { id, subj: 2, rel: "note".into(), obj: Obj::Literal(text.into()), text: text.into(), created: NOW - 86400, confirmed: NOW, confirm_n: 0, used_at: NOW, uses: 0, valid_from: NOW - 86400, valid_to: closed.then_some(NOW), confidence: 1.0, episode: None, archived: None, source: crate::memory::Source::Asked }
}

fn memory() -> view::MemView {
    let entity = |id: u64, kind, name: &str| Entity { id, kind, name: name.into(), aliases: vec![], created: NOW };
    view::MemView {
        short: vec![ShortView { index: 0, ago_secs: 130, command: "Open the zebra report".into(), result: "Opened it in Notepad".into(), place: "notepad.exe".into(), notes: vec![("total".into(), "12".into())] }],
        episodes: vec![Episode { v: 1, id: 7, ts: NOW - 3600, tz: 0, command: "Search for zebra crossings".into(), outcome: Outcome::Done, result: "Showed the results".into(), place: "chrome.exe".into(), secs: 12, summary: false, count: 1 }],
        facts: vec![
            FactGroup { entity: entity(2, EntityKind::Person, "Zebra Sam"), current: vec![edge(11, "Zebra Sam likes green tea", false)], history: vec![edge(12, "Zebra Sam liked coffee", true)] },
            FactGroup { entity: entity(3, EntityKind::App, "Zebra Editor"), current: vec![edge(13, "Zebra Editor is the app for notes", false), edge(14, "Zebra Editor opens with a dark page", false)], history: vec![] },
        ],
        archived: vec![edge(21, "An old zebra fact", false)],
        howtos: vec![HowTo { id: 31, name: "Zebra invoice".into(), triggers: vec![], steps: vec!["Open the folder".into(), "Attach the newest file".into()], slots: vec![], created: NOW, updated: NOW, success: 3, failure: 1, used_at: NOW }],
        counts: crate::memory::Counts { facts: 3, ..Default::default() },
        write_error: None,
    }
}

fn routine() -> crate::routines::Routine {
    crate::routines::Routine { key: "open zebra mail".into(), command: "Open zebra mail".into(), steps: vec![], ok: 4, fails: 0, streak: 0, saved_at: NOW, last_used: NOW }
}

fn rules() -> Rules {
    let mut r = Rules::default();
    r.add(Effect::Never, What::Open, "WhatsApp");
    r.add(Effect::Ask, What::Send, "");
    r.add_text("Always use the second screen for videos");
    r
}

fn made_up_profiles() -> Vec<crate::profiles::Profile> {
    let p = |dir: &str, name: &str| crate::profiles::Profile { dir: dir.into(), name: name.into(), color: None, photo: false };
    vec![p("Profile 1", "marlow finch"), p("Profile 2", "Marlow Finch"), p("Profile 3", "Devlin")]
}

fn saved_profile() -> crate::rules::ChromeProfile {
    crate::rules::ChromeProfile { dir: "Profile 1".into(), name: "marlow finch".into() }
}

fn three_lines() -> Rules {
    let mut r = Rules { chrome: Some(saved_profile()), ..Rules::default() };
    r.add_always("always play music in Spotify");
    r.add_always("from now on work on the second screen");
    r.add_always("whenever I say good night, close the music player");
    r
}

fn connectors() -> mcp::Store {
    let mut a = mcp::preset_firecrawl();
    a.has_key = true;
    a.tools = vec![
        ToolInfo { name: "scrape".into(), description: "Read one web page.".into(), schema: String::new(), read_only: true },
        ToolInfo { name: "search".into(), description: "Search the web.".into(), schema: String::new(), read_only: false },
    ];
    let mut b = mcp::preset_windows_mcp();
    b.tools = vec![ToolInfo { name: "PowerShell".into(), description: "Run a command.".into(), schema: String::new(), read_only: false }];
    mcp::Store { connectors: vec![a, b] }
}

fn skills() -> Vec<Skill> {
    vec![
        Skill { name: "Invoices".into(), triggers: vec!["invoice".into(), "bill".into()], body: "Put the date first, then the number. Save as PDF in the Invoices folder.".into(), ..Skill::default() },
        Skill { name: "Research".into(), triggers: vec!["look up".into()], connectors: vec!["firecrawl".into()], body: "Use three sources.".into(), off: true, ..Skill::default() },
    ]
}

struct State {
    edit: Settings,
    mem: view::MemView,
    mem_ui: view::MemUi,
    rules_ui: RulesUi,
    section: Section,
    voice_reason: Option<String>,
    voice_note: Option<String>,
    cursor: bool,
    bubble: bool,
    acts: Vec<SAct>,
}

impl State {
    fn new(section: Section) -> State {
        let mem_ui = view::MemUi { routines: Some(vec![routine()]), ..Default::default() };
        let rules_ui = RulesUi { sample: Some(rules()), profiles: Some(made_up_profiles()), ..Default::default() };
        State { edit: Settings::default(), mem: memory(), mem_ui, rules_ui, section, voice_reason: None, voice_note: None, cursor: true, bubble: true, acts: vec![] }
    }
    fn draw(&mut self, ui: &mut egui::Ui) {
        let (mut reduce, mut show_key) = (false, false);
        let mut cx = SettingsCtx { edit: &mut self.edit, models: &[], mics: &["Example microphone".to_string()], show_key: &mut show_key, testing: false, test_msg: None, live_mode: PermMode::Remember, allowed: &[], bypass_confirm: false, reduce_motion: &mut reduce, show_cursor: &mut self.cursor, bubble_on: &mut self.bubble, talk_label: "F9", voice_reason: self.voice_reason.as_deref(), voice_note: self.voice_note.as_deref(), pick: view::PickView::Idle, pick_msg: None, mem: &self.mem, mem_ui: &mut self.mem_ui, rules_ui: &mut self.rules_ui, your_voice: &Default::default() };
        let acts = view::settings_page(ui, &mut self.section, &mut cx);
        self.acts.extend(acts);
    }
}

/// The settings page on a tall screen, driven by clicks on what a screen reader would hear.
struct Page {
    ctx: egui::Context,
    s: State,
    nodes: Vec<Node>,
}

impl Page {
    fn new(section: Section) -> Page {
        let ctx = egui::Context::default();
        view::apply_theme(&ctx);
        ctx.enable_accesskit();
        let mut p = Page { ctx, s: State::new(section), nodes: vec![] };
        p.frame(vec![]);
        p
    }
    fn frame(&mut self, events: Vec<egui::Event>) {
        let raw = egui::RawInput { events, screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 4000.0))), ..Default::default() };
        let s = &mut self.s;
        let mut out = self.ctx.run_ui(raw, |ui| s.draw(ui));
        out.textures_delta.clear();
        if let Some(t) = out.platform_output.accesskit_update {
            self.nodes = t.nodes.into_iter().map(|(_, n)| n).collect();
        }
    }
    fn find(&self, label: &str) -> Vec<(f64, f64, f64, f64)> {
        let mut v: Vec<_> = self.nodes.iter().filter(|n| n.label() == Some(label) && matches!(n.role(), Role::Button | Role::CheckBox)).filter_map(|n| n.bounds()).map(|b| (b.y0, b.x0, b.y1, b.x1)).collect();
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        // a toggle carries the name of its row: it wins over the clickable name itself
        let boxes: Vec<_> = self.nodes.iter().filter(|n| n.label() == Some(label) && n.role() == Role::CheckBox).filter_map(|n| n.bounds()).map(|b| (b.y0, b.x0, b.y1, b.x1)).collect();
        if boxes.is_empty() { v } else { boxes }
    }
    fn click_nth(&mut self, label: &str, i: usize) {
        self.frame(vec![]);
        let all = self.find(label);
        let b = *all.get(i).unwrap_or_else(|| panic!("no {label} #{i}; {:?}", self.texts()));
        let p = egui::pos2(((b.1 + b.3) / 2.0) as f32, ((b.0 + b.2) / 2.0) as f32);
        let press = |pressed| egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        self.frame(vec![egui::Event::PointerMoved(p)]);
        self.frame(vec![press(true)]);
        self.frame(vec![press(false)]);
        self.frame(vec![]);
        self.frame(vec![]);
    }
    fn click(&mut self, label: &str) {
        self.click_nth(label, 0);
    }
    fn texts(&self) -> Vec<String> {
        self.nodes.iter().flat_map(|n| [n.label(), n.value()]).flatten().map(str::to_string).collect()
    }
    fn shows(&self, t: &str) -> bool {
        self.texts().iter().any(|x| x.contains(t))
    }
    fn took(&mut self) -> Vec<SAct> {
        std::mem::take(&mut self.s.acts)
    }
}

#[test]
fn the_memory_section_draws_no_memory_text() {
    for on in [true, false] {
        let mut p = Page::new(Section::Memory);
        p.s.edit.memory_on = on;
        p.frame(vec![]);
        assert!(p.shows("3 things remembered"), "{:?}", p.texts());
        assert!(!p.texts().iter().any(|t| t.to_lowercase().contains("zebra")), "{:?}", p.texts());
        p.click("Open");
        assert!(p.shows("Zebra Sam"), "off or on, what is kept can be opened");
        assert_eq!(p.shows("Memory is off"), !on);
        p.click("Back");
        assert!(!p.s.mem_ui.page && !p.shows("Zebra"));
    }
}

#[test]
fn every_memory_action_is_on_the_page() {
    let mut p = Page::new(Section::Memory);
    p.click("Open");
    // facts: Zebra Editor (an app) is after Zebra Sam (a person)
    p.click_nth("More details", 0);
    assert!(p.shows("Zebra Sam likes green tea") && p.shows("Zebra Sam liked coffee"), "with its history");
    p.click("Delete");
    assert_eq!(p.took(), [SAct::MemDelete(Kind::Facts, 11)]);
    p.click("Edit");
    p.click("Save");
    assert_eq!(p.took(), [SAct::MemEditFact(11, "Zebra Sam likes green tea".into())]);
    p.click("Delete all about this");
    assert_eq!(p.took(), [SAct::MemDeleteEntity(2)]);
    p.click("Delete all facts");
    assert!(p.took().is_empty(), "asks first");
    assert!(p.shows("Delete all 5 facts (including earlier and archived ones)?"), "{:?}", p.texts());
    p.click("Yes, delete all");
    assert_eq!(p.took(), [SAct::MemDeleteAll(Kind::Facts)]);
    // what you did
    p.click("What you did");
    p.click("More details");
    p.click("Edit");
    p.click("Save");
    assert_eq!(p.took(), [SAct::MemEditEpisode(7, "Search for zebra crossings".into(), "Showed the results".into())]);
    p.click("Delete");
    assert_eq!(p.took(), [SAct::MemDelete(Kind::Episodes, 7)]);
    p.click("Delete all of what you did");
    p.click("Yes, delete all");
    assert_eq!(p.took(), [SAct::MemDeleteAll(Kind::Episodes)]);
    // how-tos and routines
    p.click("How-tos");
    assert!(!p.shows("0 steps"), "a routine with no known count shows none");
    p.click_nth("More details", 0);
    assert!(p.shows("Worked 3 times, failed once"));
    p.click("Edit");
    p.click("Save");
    assert_eq!(p.took(), [SAct::MemEditHowTo(31, "Zebra invoice".into(), vec!["Open the folder".into(), "Attach the newest file".into()])]);
    p.click("Delete");
    assert_eq!(p.took(), [SAct::MemDelete(Kind::HowTos, 31)]);
    p.click("Delete all how-tos");
    p.click("Yes, delete all");
    assert_eq!(p.took(), [SAct::MemDeleteAll(Kind::HowTos)]);
    p.click("Less details");
    p.click_nth("More details", 1);
    p.click("Delete");
    assert_eq!(p.took(), [SAct::RoutineDelete("open zebra mail".into())]);
    // short-term and archived
    p.click("Short-term");
    p.click("More details");
    assert!(p.shows("total: 12"));
    p.click("Forget recent tasks");
    assert_eq!(p.took(), [SAct::ForgetRecent]);
    p.click("Archived");
    p.click("More details");
    p.click("Restore");
    assert_eq!(p.took(), [SAct::MemRestore(21)]);
    // search
    p.click("Facts");
    p.s.mem_ui.query = "dark page".into();
    p.frame(vec![]);
    p.frame(vec![]);
    assert!(p.shows("Zebra Editor") && !p.shows("Zebra Sam"));
    assert!(p.find("Delete all facts").is_empty(), "not while searching");
    p.click("Short-term");
    assert!(p.find("Forget recent tasks").is_empty());
    p.click("Facts");
    p.s.mem_ui.query = "nothing like this".into();
    p.frame(vec![]);
    p.frame(vec![]);
    assert!(p.shows("Nothing matches"));
}

#[test]
fn rules_are_shown_before_they_are_saved_and_examples_only_fill_the_box() {
    let mut p = Page::new(Section::Rules);
    let count = |p: &Page| {
        let r = p.s.rules_ui.sample.as_ref().unwrap();
        (r.rules.len(), r.text.len())
    };
    p.s.rules_ui.sample = Some(Rules::default());
    p.frame(vec![]);
    p.click("Never open WhatsApp");
    assert_eq!((p.s.rules_ui.text.as_str(), count(&p)), ("Never open WhatsApp", (0, 0)));
    p.click("Add");
    assert!(p.shows("Never open WhatsApp. Brian can't break this rule."));
    p.click("Cancel");
    assert_eq!(count(&p), (0, 0));
    p.click("Add");
    p.click("Add rule");
    assert_eq!(count(&p), (1, 0));
    p.click("Always use Chrome");
    p.click("Add");
    assert!(p.shows("Brian will try to follow this, but can't promise."));
    p.click("Add rule");
    assert_eq!(count(&p), (1, 1));
}

#[test]
fn always_do_shows_the_profile_and_each_line_says_who_keeps_it() {
    let mut p = Page::new(Section::Rules);
    p.s.rules_ui.sample = Some(Rules::default());
    p.frame(vec![]);
    for t in ["Always do", "Chrome profile", "Ask me"] {
        assert!(p.shows(t), "{t}: {:?}", p.texts());
    }
    p.s.rules_ui.sample = Some(three_lines());
    p.frame(vec![]);
    for t in ["marlow finch (small letters)", "Brian always does this", "Brian tries to follow this", "Always play music in Spotify"] {
        assert!(p.shows(t), "{t}: {:?}", p.texts());
    }
    let mut r = three_lines();
    crate::settings_rules::apply(&mut r, Change::Switch(Which::Always(0), false));
    assert_eq!(r.always_on().len(), 2);
    crate::settings_rules::apply(&mut r, Change::EditAlways(0, "always play music in YouTube".into()));
    assert_eq!((r.always[0].as_str(), r.always_on().len()), ("always play music in YouTube", 2));
    crate::settings_rules::apply(&mut r, Change::Delete(Which::Always(0)));
    crate::settings_rules::apply(&mut r, Change::Profile(None));
    assert_eq!((r.always.len(), r.always_off.len(), r.chrome), (2, 0, None));
}

#[test]
fn rules_are_switched_edited_deleted_and_tried_from_the_list() {
    let mut p = Page::new(Section::Rules);
    let kept = p.s.rules_ui.sample.as_ref().unwrap().rules[0].text();
    let written = "Always use the second screen for videos";
    let now = |p: &Page| p.s.rules_ui.sample.clone().unwrap();
    p.click(&kept); // the toggle carries the rule's words
    assert!(!now(&p).rules[0].enabled);
    p.click(written);
    assert!(!now(&p).text_enabled(0));
    p.s.rules_ui.selected = Some(Which::Tried(0));
    p.frame(vec![]);
    p.click("Edit");
    p.s.rules_ui.text_edit = Some((0, "Use the second screen".into()));
    p.click("Save");
    assert_eq!(now(&p).text, ["Use the second screen"]);
    assert!(!now(&p).text_enabled(0), "editing keeps it off");
    p.click("Delete");
    assert_eq!(now(&p).text.len(), 1, "deleting asks first");
    p.click("Yes, delete");
    assert!(now(&p).text.is_empty());
    p.s.rules_ui.selected = Some(Which::Kept(now(&p).rules[0].id));
    p.frame(vec![]);
    p.click("Edit");
    assert!(p.s.rules_ui.builder);
    p.s.rules_ui.target = "Telegram".into();
    p.click("Save the rule");
    assert_eq!(now(&p).rules[0].target, "Telegram");
    p.click("Delete");
    p.click("Yes, delete");
    assert_eq!(now(&p).rules.len(), 1);
    p.click("Open");
    p.s.rules_ui.test = "send the report to Sam".into();
    p.frame(vec![]);
    p.frame(vec![]);
    assert!(p.shows("Brian would ask you first"), "{:?}", p.texts());
    p.click("More details");
    assert!(p.shows("Never by a window title"));
    // every kind of change goes through the settings page's token
    let mut r = rules();
    crate::settings_rules::apply(&mut r, Change::Switch(Which::Kept(1), false));
    crate::settings_rules::apply(&mut r, Change::Delete(Which::Kept(2)));
    assert!(r.rules.len() == 1 && !r.rules[0].enabled);
}

#[test]
fn ask_rules_read_as_sentences_and_a_rule_is_not_added_twice() {
    for (what, target, said) in [
        (What::Send, "", "Always ask before sending or submitting anything"),
        (What::Open, "Word", "Always ask before opening Word"),
        (What::Click, "", "Always ask before any click"),
        (What::Click, "Word", "Always ask before clicking in Word"),
        (What::Type, "", "Always ask before typing in any app"),
        (What::Goto, "example.com", "Always ask before going to example.com"),
        (What::Pay, "", "Always ask before buying or paying"),
        (What::Files, "", "Always ask before changing files in any folder"),
        (What::Cloud, "", "Always ask before sending screenshots to the cloud model"),
        (What::Tool, "firecrawl", "Always ask before using firecrawl"),
    ] {
        let mut r = Rules::default();
        r.add(Effect::Ask, what, target);
        assert_eq!(r.rules[0].shown(), said);
        assert_eq!(crate::answer::verb_for(&r.rules[0].shown()), crate::answer::verb_for(&r.rules[0].text()), "spoken answers are taken as before");
    }
    let mut p = Page::new(Section::Rules);
    for words in ["never open whatsapp", "Ask before sending anything", "always use the second screen for videos"] {
        p.s.rules_ui.text = words.into();
        p.s.rules_ui.pending = Some(words.into());
        p.frame(vec![]);
        p.frame(vec![]);
        assert!(p.shows("You already have this rule."), "{words}");
        assert!(p.find("Add rule").is_empty(), "{words}");
    }
    p.s.rules_ui.builder = true;
    p.s.rules_ui.target = "whatsapp".into();
    p.frame(vec![]);
    p.frame(vec![]);
    p.click("Add the rule");
    assert_eq!(p.s.rules_ui.sample, Some(rules()));
}

fn with_connectors() {
    conn::ST.with(|s| {
        let mut c = conn::ConnUi::default();
        (c.loaded, c.store) = (true, connectors());
        *s.borrow_mut() = c;
    });
}

fn with_skills(dir: &std::path::Path) {
    let _ = std::fs::remove_dir_all(dir);
    for k in skills() {
        crate::skills::save_to(dir, &k).unwrap();
    }
    sk::ST.with(|s| {
        let mut k = sk::SkillUi::default();
        k.dir = Some(dir.to_path_buf());
        *s.borrow_mut() = k;
    });
}

fn store() -> mcp::Store {
    conn::ST.with(|s| s.borrow().store.clone())
}

#[test]
fn connectors_are_listed_opened_reviewed_and_removed() {
    // saving writes beside the test program: taken away again at the end
    let had = mcp::store_path().exists();
    with_connectors();
    let w = store().connectors[1].clone();
    assert!(!w.enabled && w.perms.get("PowerShell") == Some(&Perm::Off), "powerful tools start off");
    let mut p = Page::new(Section::Connectors);
    assert!(p.shows("Off, 1 tool") && p.shows("2 tools known"));
    assert!(!p.shows("Add a connector") && p.find("Add").is_empty() && p.shows("Add another one"), "both are there already");
    p.click("Windows-MCP on");
    assert!(store().connectors[1].enabled);
    p.click("Open Windows-MCP");
    assert!(p.shows(mcp::DANGEROUS_WARNING) && p.shows("Test connection") && p.shows("PowerShell"));
    p.click("Remove");
    assert_eq!(store().connectors.len(), 2, "asks first");
    p.click("Yes, remove it");
    assert_eq!(store().connectors.len(), 1);
    p.click("Open Firecrawl");
    assert!(p.shows("Save key") && p.shows("Clear key") && p.shows("scrape (says it only reads)"));
    p.click("Trust this connector's read-only hint");
    assert!(store().connectors[0].trust_read_only);
    p.click("Back");
    // Windows-MCP again: only it is offered, and reviewed before it is added
    assert!(p.shows("Add a connector") && p.find("Add").len() == 1);
    p.click("Add");
    assert!(p.shows("Brian will run this program") && store().connectors.len() == 1);
    p.click("Cancel");
    assert_eq!(store().connectors.len(), 1);
    p.click("Add another one");
    p.click("Web address");
    conn::ST.with(|s| {
        let mut s = s.borrow_mut();
        s.name = "Example".into();
        s.url = "https://example.com/mcp".into();
    });
    p.frame(vec![]);
    p.click("Review and add");
    assert!(p.shows("Brian will send requests to:") && store().connectors.len() == 1);
    p.click("Yes, add it");
    assert_eq!(store().connectors.len(), 2);
    if !had {
        let _ = std::fs::remove_file(mcp::store_path());
    }
}

#[test]
fn skills_are_listed_switched_edited_deleted_written_and_imported() {
    let d = std::env::temp_dir().join(format!("brian_skill_page_{}", std::process::id()));
    with_skills(&d);
    let load = || crate::skills::load_all_from(&d);
    let mut p = Page::new(Section::Skills);
    p.click("Invoices on");
    assert!(load()[0].off && crate::skills::matching("make the invoice", &load()).is_empty(), "off is never loaded");
    p.click("Invoices on");
    assert!(!load()[0].off);
    p.click("Open Invoices");
    assert!(p.shows("Put the date first"));
    p.click("Edit");
    sk::ST.with(|s| s.borrow_mut().name = "Bills".into());
    p.frame(vec![]);
    p.click("Save skill");
    assert_eq!(load().iter().map(|k| k.name.clone()).collect::<Vec<_>>(), ["Bills", "Research"], "renamed, not copied");
    p.click("Open Bills");
    p.click("Delete");
    assert_eq!(load().len(), 2, "asks first");
    p.click("Yes, delete");
    assert_eq!(load().len(), 1);
    p.click("Write a skill");
    assert!(p.shows("When should Brian use it?") && p.shows("What should Brian do?") && !p.shows("Memory it reads"));
    p.click("More options");
    assert!(p.shows("Memory it reads"));
    p.click("Back");
    p.click("Import a skill");
    sk::ST.with(|s| s.borrow_mut().import = "---\nname: Mail\ntriggers: inbox\n---\nAnswer briefly.".into());
    p.frame(vec![]);
    p.click("Show what it says");
    assert!(p.shows("Answer briefly.") && p.shows("triggers: inbox") && load().len() == 1, "shown before saving");
    p.click("Yes, save it");
    assert_eq!(load().len(), 2);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn every_toggle_saves_the_setting_its_tick_box_saved() {
    type Get = fn(&State) -> bool;
    let toggles: [(Section, &str, Get, SAct); 7] = [
        (Section::Memory, "Memory on", |s| s.edit.memory_on, SAct::SectionChanged),
        (Section::Memory, "Remember what we did", |s| s.edit.memory_episodes, SAct::SectionChanged),
        (Section::Memory, "Learn facts from what I say", |s| s.edit.extract_facts, SAct::SectionChanged),
        (Section::Voice, "Free memory when idle", |s| s.edit.free_idle_memory, SAct::VoiceChanged),
        (Section::Voice, "Speak replies out loud", |s| s.edit.speak_replies, SAct::VoiceChanged),
        (Section::Bubble, "Show the floating Brian bubble", |s| s.bubble, SAct::BubbleToggled),
        (Section::Bubble, "Show Brian's cursor", |s| s.cursor, SAct::CursorToggled),
    ];
    for (section, name, get, act) in toggles {
        let mut p = Page::new(section);
        assert!(p.took().is_empty(), "showing {name} saves nothing");
        let was = get(&p.s);
        p.click(name);
        assert_ne!(get(&p.s), was, "{name}");
        assert_eq!(p.took(), [act.clone()], "{name}");
        if act == SAct::SectionChanged {
            let mut live = Settings { permission_mode: "ask".into(), api_key: "made-up".into(), ..Default::default() };
            crate::settings_bubble::apply(&p.s.edit, &mut live);
            assert_eq!((live.memory_on, live.memory_episodes, live.extract_facts), (p.s.edit.memory_on, p.s.edit.memory_episodes, p.s.edit.extract_facts));
            assert_eq!((live.permission_mode.as_str(), live.api_key.as_str()), ("ask", "made-up"), "permissions and keys stay as they are");
        }
    }
    // greyed out: Memory off, and no voice files
    let mut p = Page::new(Section::Memory);
    p.s.edit.memory_on = false;
    p.click("Remember what we did");
    assert!(p.s.edit.memory_episodes && p.took().is_empty());
    let mut p = Page::new(Section::Voice);
    p.s.voice_reason = Some("The voice files (Kokoro) are not on this computer, so replies are shown as text only.".into());
    p.click("Speak replies out loud");
    assert!(p.took().is_empty() && p.shows("not on this computer") && p.find("Play a sample").is_empty());
}

#[test]
fn opening_a_section_changes_nothing() {
    with_connectors();
    with_skills(&std::env::temp_dir().join(format!("brian_skill_open_{}", std::process::id())));
    for s in [Section::Voice, Section::Bubble, Section::Memory, Section::Rules, Section::Connectors, Section::Skills] {
        let mut p = Page::new(s);
        p.frame(vec![]);
        assert_eq!(toml::to_string(&p.s.edit).unwrap(), toml::to_string(&Settings::default()).unwrap(), "{s:?}");
        assert!(p.took().is_empty(), "{s:?}");
        assert_eq!(p.s.rules_ui.sample, Some(rules()), "{s:?}");
    }
}

#[test]
fn the_new_settings_files_hold_no_colour_or_size_literals() {
    for (name, src) in [
        ("settings_parts.rs", include_str!("settings_parts.rs")),
        ("settings_memory.rs", include_str!("settings_memory.rs")),
        ("settings_rules.rs", include_str!("settings_rules.rs")),
        ("settings_connectors.rs", include_str!("settings_connectors.rs")),
        ("settings_skills.rs", include_str!("settings_skills.rs")),
        ("settings_voice.rs", include_str!("settings_voice.rs")),
        ("settings_bubble.rs", include_str!("settings_bubble.rs")),
    ] {
        let code = src.split("#[cfg(test)]").next().unwrap();
        for (n, line) in code.lines().enumerate() {
            // the ranges of the speed and volume sliders are values, not sizes
            let line = line.split("//").next().unwrap().replace("0.7..=1.3", "").replace("0.1..=1.5", "").replace("2.0 * ", "").replace(" * 2.0", "").replace(" / 2.0", "");
            assert!(!line.contains("Color32::from"), "{name}:{}: {line}", n + 1);
            let b: Vec<char> = line.chars().collect();
            let float = (1..b.len().saturating_sub(1)).any(|i| b[i] == '.' && b[i - 1].is_ascii_digit() && b[i + 1].is_ascii_digit());
            assert!(!float, "{name}:{}: a size literal: {line}", n + 1);
        }
    }
}

/// Run by hand: BRIAN_PAGES_DIR=<folder> cargo test settings_pictures -- --ignored
#[test]
#[ignore]
fn settings_pictures() {
    let dir = std::env::var("BRIAN_PAGES_DIR").expect("BRIAN_PAGES_DIR");
    std::fs::create_dir_all(&dir).unwrap();
    let states = [
        "memory-settings", "memory-closed", "memory-open", "memory-howtos", "memory-search", "memory-empty",
        "rules-empty", "rules-always-profile", "rules-always-lines", "rules-filled", "rules-preview-kept", "rules-preview-tried", "rules-builder", "rules-try",
        "connectors-empty", "connectors-filled", "connectors-open", "connectors-add", "connectors-review",
        "skills-empty", "skills-filled", "skills-open", "skills-form", "skills-import",
        "voice", "voice-missing", "bubble",
    ];
    let skill_dir = std::env::temp_dir().join(format!("brian_skill_pictures_{}", std::process::id()));
    for (theme, light) in [("light", true), ("dark", false)] {
        for (tag, w, h) in [("900x760", 900.0f32, 760.0f32), ("small-420x560", 420.0, 560.0)] {
            for name in states {
                view::pal::set_light(light);
                let section = match name.split('-').next().unwrap() {
                    "memory" => Section::Memory,
                    "rules" => Section::Rules,
                    "connectors" => Section::Connectors,
                    "skills" => Section::Skills,
                    "voice" => Section::Voice,
                    _ => Section::Bubble,
                };
                let mut s = State::new(section);
                with_connectors();
                with_skills(&skill_dir);
                let m = &mut s.mem_ui;
                m.page = section == Section::Memory && name != "memory-settings";
                let r = &mut s.rules_ui;
                match name {
                    "memory-open" => {
                        m.open.insert((0, 2));
                    }
                    "memory-howtos" => {
                        m.tab = 2;
                        m.open.insert((2, 31));
                    }
                    "memory-search" => m.query = "dark page".into(),
                    "memory-empty" => {
                        s.mem = view::MemView::default();
                        m.routines = Some(vec![]);
                    }
                    "rules-empty" => r.sample = Some(Rules::default()),
                    "rules-always-profile" => r.sample = Some(Rules { chrome: Some(saved_profile()), ..Rules::default() }),
                    "rules-always-lines" => r.sample = Some(three_lines()),
                    "rules-filled" => r.selected = Some(Which::Kept(1)),
                    "rules-preview-kept" => (r.text, r.pending) = ("Never open WhatsApp".into(), Some("Never open WhatsApp".into())),
                    "rules-preview-tried" => (r.text, r.pending) = ("Always use Chrome".into(), Some("Always use Chrome".into())),
                    "rules-builder" => (r.builder, r.sample) = (true, Some(Rules::default())),
                    "rules-try" => {
                        let mut one = Rules::default();
                        one.add(Effect::Never, What::Open, "WhatsApp");
                        (r.trying, r.test, r.sample) = (true, "open WhatsApp and say hello".into(), Some(one));
                    }
                    "connectors-empty" => conn::ST.with(|c| c.borrow_mut().store = mcp::Store::default()),
                    "connectors-open" => conn::ST.with(|c| c.borrow_mut().view = conn::View::Open("windows_mcp".into())),
                    "connectors-add" => conn::ST.with(|c| c.borrow_mut().view = conn::View::Form),
                    "connectors-review" => conn::ST.with(|c| {
                        let mut c = c.borrow_mut();
                        c.store = mcp::Store::default();
                        (c.pending, c.scroll_review) = (Some((mcp::preset_windows_mcp(), None)), true);
                    }),
                    "skills-empty" => sk::ST.with(|k| k.borrow_mut().dir = Some(skill_dir.join("none"))),
                    "skills-open" => sk::ST.with(|k| k.borrow_mut().view = sk::View::Open("Invoices".into())),
                    "skills-form" => sk::ST.with(|k| {
                        let mut k = k.borrow_mut();
                        (k.view, k.more) = (sk::View::Form(None), true);
                    }),
                    "skills-import" => sk::ST.with(|k| {
                        let mut k = k.borrow_mut();
                        let text = "---\nname: Mail\ntriggers: inbox\n---\nAnswer briefly and sign with my first name only.";
                        (k.view, k.import, k.preview) = (sk::View::Import, text.into(), Some(crate::skills::parse("imported skill", text)));
                    }),
                    _ => {}
                }
                if name == "voice" {
                    s.edit.speak_replies = true;
                    s.voice_note = Some("the microphone is in use, so the reply was only shown.".into());
                }
                if name == "voice-missing" {
                    s.voice_reason = Some("The voice files (Kokoro) are not on this computer, so replies are shown as text only.".into());
                }
                let mut r = crate::preview::Renderer::new();
                view::apply_theme(&r.ctx);
                let img = r.render(w, h, 1.0, |root| {
                    let collapsed = crate::nav::collapsed_for(w, false);
                    let sw = if collapsed { style::SIDEBAR_W_COLLAPSED } else { style::SIDEBAR_W };
                    side_panel(root, sw, crate::pages::Page::Settings, collapsed, &("Gemini today: 37 / 500".to_string(), crate::pages::Level::Normal));
                    page_area().show(root, |ui| s.draw(ui));
                });
                img.save(format!("{dir}/{theme}-{tag}-{name}.png")).unwrap();
            }
        }
    }
    view::pal::set_light(true);
    let _ = std::fs::remove_dir_all(&skill_dir);
}
