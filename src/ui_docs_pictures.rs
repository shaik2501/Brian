//! The pictures of the README (docs/images): made-up data only, drawn without any window.
//! Run by hand: BRIAN_DOCS_DIR=<folder> cargo test docs_pictures -- --ignored
//! then `python scripts/readme_pictures.py <folder>`.
use super::*;
use crate::home::{LastJob, Mark, Part};
use crate::memory::{Edge, Entity, EntityKind, Episode, FactGroup, HowTo, Obj, Outcome, ShortView};
use crate::pages::Page;
use crate::rules::{Effect, Rules, What};
use view::*;

const NOW: i64 = 1_798_100_000;
const W: f32 = 1280.0;
const H: f32 = 800.0;

fn home_data() -> HomeData {
    use Mark::Working as Ok_;
    let names = ["Gemini key", "Speech", "Microphone", "Hands-free", "File search", "Better memory", "Voice"];
    let parts = names.iter().enumerate().map(|(i, n)| Part { row: i, name: n, mark: Ok_, reason: String::new(), optional: i >= 4 }).collect();
    use style::Tone::{Mint, Neutral, Peach};
    HomeData {
        parts,
        today: vec![Mint, Mint, Mint, Peach, Mint, Neutral, Mint, Mint],
        used: 37,
        limit: 500,
        local: false,
        voice_on: true,
        voice_ok: true,
        voice_name: crate::speak::voice_label(&Settings::default().voice_name),
        memory: Some(12),
        mode: "Ask every time",
        mode_means: "Asks before every risky action",
        rules: 3,
        last: Some(LastJob { id: 8, command: "Open YouTube and search for lo-fi music".into(), outcome: "Done".into(), when: "Today 14:05".into() }),
    }
}

fn history() -> Vec<crate::history::Entry> {
    let entry = |id: u64, ago: i64, command: &str, app: &str, window: &str, outcome: &str, actions: &[&str]| crate::history::Entry {
        id,
        ts: NOW - ago,
        command: command.into(),
        app: app.into(),
        window: window.into(),
        outcome: outcome.into(),
        steps: actions.len() as u32,
        secs: 6 + 3 * actions.len() as u32,
        engine: "Gemini".into(),
        tokens: 1700 * actions.len() as u64,
        actions: actions.iter().map(|a| a.to_string()).collect(),
        device: String::new(),
    };
    vec![
        entry(1, 3 * 86400, "Show me the photos from last weekend", "explorer.exe", "Pictures", "Done", &["Opened Pictures"]),
        entry(2, 86400 + 4200, "Play some calm music", "spotify.exe", "Spotify", "Done", &["Opened Spotify", "Clicked \"Play\""]),
        entry(3, 86400 + 600, "Send the meeting notes to Priya", "chrome.exe", "Gmail - Google Chrome", "Denied", &["Clicked \"Compose\"", "Typed the message"]),
        entry(4, 9000, "Draft a reply to Alex, but do not send it", "chrome.exe", "Gmail - Google Chrome", "Done", &["Opened the message", "Clicked \"Reply\"", "Typed the message"]),
        entry(5, 5200, "Open my Downloads folder", "explorer.exe", "Downloads", "Done", &["Opened Downloads"]),
        entry(6, 3100, "Write a shopping list: milk, bread, eggs", "notepad.exe", "Notepad", "Done", &["Opened Notepad", "Typed the list"]),
        entry(7, 1500, "Search the web for the weather in London tomorrow", "chrome.exe", "Weather - Google Chrome", "Done", &["Opened Chrome", "Typed \"weather in London tomorrow\"", "Pressed Enter"]),
        entry(8, 300, "Open YouTube and search for lo-fi music", "chrome.exe", "YouTube - Google Chrome", "Done", &["Opened https://www.youtube.com", "Clicked the search box", "Typed \"lo-fi music\"", "Pressed Enter"]),
    ]
}

fn memory() -> view::MemView {
    let entity = |id: u64, kind, name: &str| Entity { id, kind, name: name.into(), aliases: vec![], created: NOW };
    let edge = |id: u64, text: &str| Edge { id, subj: 2, rel: "note".into(), obj: Obj::Literal(text.into()), text: text.into(), created: NOW - 86400, confirmed: NOW, confirm_n: 0, used_at: NOW, uses: 0, valid_from: NOW - 86400, valid_to: None, confidence: 1.0, episode: None, archived: None, source: crate::memory::Source::Asked };
    let ep = |id: u64, ago: i64, command: &str, result: &str, place: &str| Episode { v: 1, id, ts: NOW - ago, tz: 0, command: command.into(), outcome: Outcome::Done, result: result.into(), place: place.into(), secs: 14, summary: false, count: 1 };
    let group = |id, kind, name: &str, lines: &[&str]| FactGroup { entity: entity(id, kind, name), current: lines.iter().enumerate().map(|(i, t)| edge(id * 10 + i as u64, t)).collect(), history: vec![] };
    view::MemView {
        short: vec![ShortView { index: 0, ago_secs: 130, command: "Open YouTube and search for lo-fi music".into(), result: "Showed the results".into(), place: "chrome.exe".into(), notes: vec![] }],
        episodes: vec![ep(7, 3600, "Draft a reply to Alex, but do not send it", "Left the draft open", "chrome.exe")],
        facts: vec![
            group(2, EntityKind::Person, "Alex", &["Alex prefers short emails", "Alex is on the design team"]),
            group(3, EntityKind::Person, "Priya", &["Priya gets the weekly meeting notes"]),
            group(4, EntityKind::Place, "Projects folder", &["My projects folder is in Documents"]),
            group(5, EntityKind::Preference, "Music", &["Calm music is best in the evening"]),
        ],
        archived: vec![],
        howtos: vec![HowTo { id: 31, name: "Weekly notes".into(), triggers: vec![], steps: vec!["Open the notes folder".into(), "Attach the newest file".into()], slots: vec![], created: NOW, updated: NOW, success: 3, failure: 0, used_at: NOW }],
        counts: crate::memory::Counts { facts: 5, ..Default::default() },
        write_error: None,
    }
}

fn rules() -> Rules {
    let mut r = Rules { chrome: Some(crate::rules::ChromeProfile { dir: "Profile 1".into(), name: "Work".into() }), ..Rules::default() };
    r.add_always("always play music in Spotify");
    r.add_always("from now on work on the second screen");
    r.add(Effect::Never, What::Open, "WhatsApp");
    r.add(Effect::Ask, What::Send, "");
    r
}

#[derive(Clone, Copy, PartialEq)]
enum Shot {
    Home,
    Job,
    Question,
    FirstRun,
    Setup,
    Activity,
    Rules,
    Memory,
    Voice,
    General,
}

fn draw(shot: Shot, light: bool) -> image::RgbaImage {
    view::pal::set_light(light);
    let mut r = crate::preview::Renderer::new();
    view::apply_theme(&r.ctx);
    let data = home_data();
    // Activity shows the three newest jobs, so that none is cut off
    let hist = history().split_off(5);
    let mut act = activity::State::default();
    act.open.insert(8);
    let mut edit = Settings::default();
    edit.api_key = "preview-not-a-real-key".into();
    edit.speak_replies = true;
    let (mut reduce, mut cursor, mut bub, mut show_key) = (false, true, true, false);
    let mem_view = memory();
    let routine = crate::routines::Routine { key: "open downloads".into(), command: "Open my Downloads folder".into(), steps: vec![], ok: 4, fails: 0, streak: 0, saved_at: NOW, last_used: NOW };
    let mut mem_ui = view::MemUi { page: shot == Shot::Memory, routines: Some(vec![routine]), ..Default::default() };
    let profile = |dir: &str, name: &str| crate::profiles::Profile { dir: dir.into(), name: name.into(), color: Some((66, 133, 244)), photo: false };
    let mut rules_ui = view::RulesUi { sample: Some(rules()), profiles: Some(vec![profile("Profile 1", "Work"), profile("Profile 2", "Personal")]), ..Default::default() };
    let page = match shot {
        Shot::Home | Shot::Job | Shot::Question => Page::Home,
        Shot::Activity => Page::Activity,
        Shot::Setup | Shot::FirstRun => Page::Setup,
        _ => Page::Settings,
    };
    // a little taller where the page would otherwise be cut in the middle of a row
    let h = match shot {
        Shot::Rules => 1060.0,
        Shot::Activity => 940.0,
        Shot::FirstRun => 860.0,
        _ => H,
    };
    let img = r.render(W, h, 2.0, |root| {
        if shot != Shot::FirstRun {
            side_panel(root, style::SIDEBAR_W, page, false, &sidebar_line(page, ("Gemini today: 37 / 500".to_string(), crate::pages::Level::Normal)));
        }
        page_area().show(root, |ui| match shot {
            Shot::FirstRun => setup_screen::newlook_first_run(ui, "first-run-key"),
            Shot::Setup => setup_screen::newlook_setup(ui, "setup-fine"),
            Shot::Home | Shot::Job | Shot::Question => style::content(ui, |ui| {
                let busy = shot != Shot::Home;
                let row = |kind, text, detail| ViewRow { kind, text, detail, alpha: 1.0 };
                let job = [
                    row(RowKind::Heard, "Open YouTube, search for lo-fi music and play the first result", ""),
                    row(RowKind::Ok, "Opened https://www.youtube.com", "412 ms"),
                    row(RowKind::Ok, "Clicked the search box", "96 ms"),
                    row(RowKind::Ok, "Typed \"lo-fi music\"", "210 ms"),
                    row(RowKind::Ok, "Pressed Enter", "40 ms"),
                    row(RowKind::Ok, "Looked at the results", "1.2 s"),
                    row(RowKind::Ok, "Clicked the first video", "102 ms"),
                    row(RowKind::Ok, "Looked at the player", "1.1 s"),
                ];
                let send = [
                    row(RowKind::Heard, "Send the meeting notes to Priya", ""),
                    row(RowKind::Ok, "Opened https://mail.google.com", "388 ms"),
                    row(RowKind::Ok, "Clicked \"Compose\"", "96 ms"),
                    row(RowKind::Ok, "Typed the message", "640 ms"),
                ];
                let rows: &[ViewRow] = match shot {
                    Shot::Job => &job,
                    Shot::Question => &send,
                    _ => &[],
                };
                let asked = shot == Shot::Question;
                let (mut details, mut input, mut gear) = (false, String::new(), Rect::NOTHING);
                let confirm = asked.then_some(ConfirmInfo { id: 1, desc: "Press \"Send\" on Gmail (Chrome)?\nTo: Priya\nSubject: Meeting notes", remember: Some("send in Gmail"), hint: "Or hold F9 and say yes, allow it or deny." });
                let mut v = MainView { data: &data, live: false, face: None, state: Face::Idle, status: if busy { "Looking at the screen" } else { "Idle" }, ptt: "F9", slow_note: None, recording: false, busy, bypass: false, hotkey_err: None, waiting_answer: asked, level: 0.0, say: None, confirm, rows, details: &mut details, input: &mut input, gear_rect: &mut gear, reduce_motion: true, saved: None, standby: false };
                crate::home::draw(ui, &mut v);
            }),
            Shot::Activity => {
                activity::draw(ui, &hist, &mut act, NOW, 0);
            }
            _ => {
                let mut section = match shot {
                    Shot::Rules => Section::Rules,
                    Shot::Memory => Section::Memory,
                    Shot::Voice => Section::Voice,
                    _ => Section::General,
                };
                let mut cx = SettingsCtx { edit: &mut edit, models: &[], mics: &["Built-in microphone".to_string()], show_key: &mut show_key, testing: false, test_msg: None, live_mode: PermMode::Remember, allowed: &[], bypass_confirm: false, reduce_motion: &mut reduce, show_cursor: &mut cursor, bubble_on: &mut bub, talk_label: "F9", voice_reason: None, voice_note: None, pick: view::PickView::Idle, pick_msg: None, mem: &mem_view, mem_ui: &mut mem_ui, rules_ui: &mut rules_ui, your_voice: &Default::default() };
                view::settings_page(ui, &mut section, &mut cx);
            }
        });
    });
    view::pal::set_light(true);
    img
}

/// The app's own drawing of the bubble over `seconds`: the star, hands-free liquid, speech, the star again.
fn bubble_frames(dir: &str) -> anyhow::Result<()> {
    use tiny_skia::{Color, Pixmap, PixmapPaint, Transform};
    let (fps, total, listen_from, listen_to) = (25.0f32, 5.6f32, 0.6f32, 4.6f32);
    let u = 2.0f32;
    let size = (crate::bubble::WIN * u).ceil() as u32;
    let mut liq = crate::liquid::Liquid::new();
    let mut t = 0.0f32;
    let mut tmp = Pixmap::new(size, size).unwrap();
    let mut frame = Pixmap::new(size, size).unwrap();
    for f in 0..(total * fps) as u32 {
        let until = f as f32 / fps;
        while t < until - 1e-6 {
            let dt = (until - t).min(0.004);
            t += dt;
            // quiet for a second, then speech, then quiet again
            let level = if t > 1.5 && t < 4.0 { crate::liquid_preview::speech_level(t - 1.0) } else { 0.0 };
            liq.step(dt, t >= listen_from && t < listen_to, level, false);
        }
        let shape = liq.active().then(|| liq.shape(0.0, false));
        let lk = crate::bubble::Look { orb: 1.0 + 0.06 * liq.lvl.v.clamp(0.0, 1.0), ..Default::default() };
        crate::bubble::render_with(&mut tmp, &lk, u, shape.as_ref());
        frame.fill(Color::from_rgba8(0xF1, 0xF2, 0xE8, 255));
        frame.draw_pixmap(0, 0, tmp.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        frame.save_png(format!("{dir}/bubble-{f:03}.png")).map_err(|e| anyhow::anyhow!("{e}"))?;
    }
    // the star with its face, large and on nothing, for the logo
    let mut logo = Pixmap::new(size * 2, size * 2).unwrap();
    crate::bubble::render(&mut logo, &crate::bubble::Look::default(), u * 2.0);
    logo.save_png(format!("{dir}/star.png")).map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(())
}

/// Run by hand: BRIAN_DOCS_DIR=<folder> cargo test docs_pictures -- --ignored
#[test]
#[ignore]
fn docs_pictures() {
    let dir = std::env::var("BRIAN_DOCS_DIR").expect("BRIAN_DOCS_DIR");
    std::fs::create_dir_all(&dir).unwrap();
    for (name, shot, light) in [
        ("home", Shot::Home, true),
        ("home-job", Shot::Job, true),
        ("permission", Shot::Question, true),
        ("first-start", Shot::FirstRun, true),
        ("setup", Shot::Setup, true),
        ("activity", Shot::Activity, true),
        ("rules", Shot::Rules, true),
        ("memory", Shot::Memory, true),
        ("voice", Shot::Voice, true),
        ("settings", Shot::General, true),
        ("home-dark", Shot::Home, false),
    ] {
        draw(shot, light).save(format!("{dir}/{name}.png")).unwrap();
    }
    bubble_frames(&dir).unwrap();
}
