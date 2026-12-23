//! A pretend window for tests of form filling and of acting from the screen map. The bundle (`formfill::Bundle`),
//! the choice (`mapcmd::pick`), the freshness rule and the wait for the watcher are the real ones. The gate in front
//! of each click and type is a stand-in for the job loop's: it asks the same real functions (parse_call, the pause,
//! the risk words, the permission decision, the rules, the named screen) but the loop itself is not run here.
use crate::formfill::{self, Bundle, Desk, Do, Seen};
use crate::mapcmd::{self, Item, Spot, Want};
use crate::screen::Fine;
use crate::tools::{self, Action};
use crate::{brain, perms, rules, safety, screenlock, screenmap, watch};
use serde_json::{json, Value};
use std::time::Instant;

#[derive(Clone)]
struct El {
    id: i64,
    ctype: &'static str,
    name: &'static str,
    rect: (i32, i32, i32, i32),
    value: String,
    /// does not tell what it holds
    mute: bool,
    enabled: bool,
    dialog: bool,
}

fn el(id: i64, ctype: &'static str, name: &'static str, y: i32) -> El {
    El { id, ctype, name, rect: (100, y, 500, y + 30), value: String::new(), mute: false, enabled: true, dialog: false }
}

/// Something the pretend page does when a field has been typed into.
enum After {
    Suggestions,
    Popup,
    Move(i64),
    Garble,
    Lose,
    Stop,
    User,
}

struct Sim {
    els: Vec<El>,
    after: Vec<(i64, After)>,
    focus: i64,
    stopped: bool,
    pause: brain::Pause,
    rules: rules::Rules,
    screen: Option<(i32, i32, i32, i32)>,
    answer: bool,
    /// every click and type that reached the window, and every card shown
    log: Vec<String>,
    cards: Vec<String>,
}

impl Sim {
    fn new(els: Vec<El>) -> Sim {
        Sim { els, after: Vec::new(), focus: 0, stopped: false, pause: brain::Pause::default(), rules: rules::Rules::default(), screen: None, answer: false, log: Vec::new(), cards: Vec::new() }
    }

    fn gmail() -> Sim {
        let mut body = el(3, "Edit", "Message Body", 200);
        body.mute = true;
        Sim::new(vec![el(1, "ComboBox", "To recipients", 100), el(2, "Edit", "Subject", 150), body, el(4, "Button", "Send", 400)])
    }

    fn at(&self, id: i64) -> Option<usize> {
        self.els.iter().position(|e| e.id == id)
    }

    fn middle(&self, i: usize) -> (i32, i32) {
        let r = self.els[i].rect;
        ((r.0 + r.2) / 2, (r.1 + r.3) / 2)
    }

    /// One call of a reply: the checks, then the window.
    fn call(&mut self, name: &str, args: &Value) -> Result<(), String> {
        let action = tools::parse_call(name, args)?;
        if self.stopped {
            return Err("stopped".into());
        }
        if self.pause.gate(Instant::now(), true) != brain::Gate::Go {
            return Err("skipped: the user used the mouse or keyboard".into());
        }
        let target = match &action {
            Action::ClickElement { id } => self.at(*id).ok_or("unknown element id")?,
            _ => self.at(self.focus).ok_or("no text field has the focus")?,
        };
        let (label, kind, point) = (self.els[target].name, self.els[target].ctype, self.middle(target));
        if self.screen.is_some_and(|m| !screenlock::point_on(m, point)) {
            return Err("not on the named screen".into());
        }
        let app = rules::Subject { exe: "chrome.exe".into(), pkg: None, host: None };
        let act = match &action {
            Action::ClickElement { .. } => rules::Act::Click(app),
            _ => rules::Act::Type(app),
        };
        if let rules::Verdict::Block(r) = self.rules.check(&[act]) {
            return Err(format!("your rule: {r}"));
        }
        if let Action::ClickElement { .. } = action {
            let click = Action::Click { x: 0, y: 0, button: "left".into(), count: 1, target: label.into() };
            if let Some((risk, _)) = safety::click_risk_ctx(&click, Some(kind), None, Some(label)) {
                if matches!(perms::decide_for(perms::PermMode::Ask, &[], &risk, None, false), perms::Decision::Ask { .. }) {
                    self.cards.push(label.into());
                    if !self.answer {
                        return Err("the user denied it".into());
                    }
                }
            }
        }
        match action {
            Action::ClickElement { .. } => {
                self.focus = self.els[target].id;
                self.log.push(format!("click {label}"));
            }
            Action::TypeText { text, .. } => {
                self.els[target].value.push_str(&text);
                self.log.push(format!("type {label}: {text}"));
                self.react(self.focus);
            }
            _ => return Err("not simulated".into()),
        }
        Ok(())
    }

    fn react(&mut self, id: i64) {
        let (now, later): (Vec<_>, Vec<_>) = std::mem::take(&mut self.after).into_iter().partition(|a| a.0 == id);
        self.after = later;
        for (_, a) in now {
            match a {
                After::Suggestions => self.els.push(el(90, "ListItem", "A Person", 130)),
                After::Popup => {
                    let mut p = el(91, "Button", "No thanks", 300);
                    p.dialog = true;
                    self.els.push(p);
                }
                After::Move(f) => {
                    let i = self.at(f).unwrap();
                    self.els[i].rect.1 += 60;
                    self.els[i].rect.3 += 60;
                }
                After::Garble => {
                    let i = self.at(id).unwrap();
                    self.els[i].value = "something else".into();
                }
                After::Lose => {
                    let i = self.at(id).unwrap();
                    self.els[i].value.clear();
                    self.focus = 0;
                }
                After::Stop => self.stopped = true,
                After::User => self.pause.user_input(Instant::now()),
            }
        }
    }

    /// A model reply, carried out as the job loop does: a failed or stopped bundle ends the reply.
    fn reply(&mut self, calls: &[(&str, Value)]) -> (usize, Option<String>) {
        let mut filled = 0;
        for (name, args) in calls {
            if *name != formfill::TOOL {
                if let Err(e) = self.call(name, args) {
                    return (filled, Some(e));
                }
                continue;
            }
            let mut b = Bundle::new(formfill::parse(args).unwrap());
            let mut failed = None;
            loop {
                match b.next(self, failed.take()) {
                    Do::Call(n, a) => failed = self.call(n, &a).err(),
                    Do::Finished { filled: k, stop } => {
                        filled += k;
                        if stop.is_some() {
                            return (filled, stop);
                        }
                        break;
                    }
                }
            }
        }
        (filled, None)
    }
}

impl Desk for Sim {
    fn look(&mut self) -> Option<Vec<Seen>> {
        Some(self.els.iter().map(|e| (e.ctype.to_string(), e.name.to_string(), e.dialog)).collect())
    }
    fn ready(&mut self, id: i64) -> Result<String, String> {
        let e = self.at(id).map(|i| &self.els[i]).filter(|e| matches!(e.ctype, "Edit" | "ComboBox") && e.enabled).ok_or("that field is gone")?;
        Ok(e.name.to_string())
    }
    fn settle(&mut self) {}
    fn value(&mut self, id: i64) -> Option<String> {
        self.at(id).filter(|i| !self.els[*i].mute).map(|i| self.els[i].value.clone())
    }
    fn picture(&mut self, id: i64) -> Option<Fine> {
        let n = self.els[self.at(id)?].value.len();
        let (w, h) = (200, 20);
        let mut luma = vec![255u8; w * h];
        for y in 5..15 {
            for x in 0..(n * 4).min(w) {
                luma[y * w + x] = 0;
            }
        }
        Some(Fine { w, h, luma })
    }
    fn focused(&mut self, id: i64) -> bool {
        self.focus == id
    }
}

fn form(fields: &[(i64, &str)]) -> (&'static str, Value) {
    (formfill::TOOL, json!({"fields": fields.iter().map(|f| json!({"id": f.0, "text": f.1})).collect::<Vec<_>>()}))
}

fn send() -> (&'static str, Value) {
    ("click_element", json!({"id": 4}))
}

const MAIL: &[(i64, &str)] = &[(1, "a@example.com"), (2, "Hello"), (3, "Hi,\nsee you.")];

#[test]
fn gmail_stops_at_the_suggestions_then_finishes_and_sends_only_with_a_yes() {
    let mut s = Sim::gmail();
    s.after.push((1, After::Suggestions));
    let (filled, stop) = s.reply(&[form(MAIL), send()]);
    assert_eq!(filled, 1);
    assert!(stop.unwrap().contains("suggestions"));
    assert!(s.cards.is_empty() && s.log == ["click To recipients", "type To recipients: a@example.com"], "{:?}", s.log);
    // the next reply: the list is gone, the rest is filled; the body cannot be read back
    s.els.retain(|e| e.ctype != "ListItem");
    let (filled, stop) = s.reply(&[form(&MAIL[1..]), send()]);
    assert_eq!(filled, 2, "{stop:?}");
    assert_eq!(s.cards, ["Send"]);
    assert!(!s.log.iter().any(|l| l == "click Send"), "not sent without a yes");
    assert_eq!(s.log.iter().filter(|l| l.starts_with("type Message Body")).count(), 1);
    s.answer = true;
    assert_eq!(s.reply(&[send()]).1, None);
    assert_eq!(s.log.last().unwrap(), "click Send");
}

#[test]
fn a_mute_field_that_shows_nothing_or_lost_the_focus_is_not_typed_twice() {
    let mut s = Sim::gmail();
    s.after.push((3, After::Lose));
    let (filled, stop) = s.reply(&[form(MAIL), send()]);
    assert_eq!(filled, 2);
    assert!(stop.unwrap().contains("do not type it again"));
    assert_eq!(s.log.iter().filter(|l| l.starts_with("type Message Body")).count(), 1);
    assert!(s.cards.is_empty());
}

#[test]
fn a_popup_wrong_text_stop_or_the_user_ends_the_bundle() {
    for (what, says) in [(After::Popup, "dialog"), (After::Garble, "something else"), (After::Stop, "stopped"), (After::User, "mouse or keyboard")] {
        let mut s = Sim::gmail();
        s.after.push((1, what));
        let (_, stop) = s.reply(&[form(MAIL), send()]);
        let why = stop.unwrap();
        assert!(why.contains(says), "{says}: {why}");
        assert!(!s.log.iter().any(|l| l.contains("Subject: ") || l.contains("Body")) && s.cards.is_empty(), "{says}: {:?}", s.log);
    }
}

#[test]
fn a_field_that_moved_still_gets_its_own_text_and_a_vanished_one_gets_none() {
    let mut s = Sim::gmail();
    s.after.push((1, After::Move(2)));
    assert_eq!(s.reply(&[form(&MAIL[..2])]).1, None);
    assert_eq!(s.els[s.at(2).unwrap()].value, "Hello");
    let mut s = Sim::gmail();
    s.els[1].enabled = false;
    let (filled, stop) = s.reply(&[form(MAIL)]);
    assert!(filled == 1 && stop.unwrap().contains("gone"));
    assert_eq!(s.els[2].value, "", "the body did not get the subject or anything else");
}

#[test]
fn a_rule_and_a_named_screen_stop_it_before_the_first_click() {
    let mut s = Sim::gmail();
    s.rules.add(rules::Effect::Never, rules::What::Type, "chrome");
    let (filled, stop) = s.reply(&[form(MAIL)]);
    assert!(filled == 0 && stop.unwrap().contains("your rule"));
    assert!(!s.log.iter().any(|l| l.starts_with("type")));
    let mut s = Sim::gmail();
    s.screen = Some((-2560, 0, 0, 1440));
    assert!(s.reply(&[form(MAIL)]).1.unwrap().contains("named screen"));
    assert!(s.log.is_empty());
}

struct MapSpot<'a> {
    listed: &'a [El],
    now: &'a Sim,
}

impl Spot for MapSpot<'_> {
    fn point(&mut self, i: usize) -> Option<(i32, i32, bool)> {
        // the element the map holds: the same one must still be there
        let j = self.now.at(self.listed[i].id)?;
        let p = self.now.middle(j);
        Some((p.0, p.1, self.now.els[j].enabled))
    }
    fn under(&mut self, x: i32, y: i32) -> Option<String> {
        self.now.els.iter().rev().find(|e| x >= e.rect.0 && x < e.rect.2 && y >= e.rect.1 && y < e.rect.3).map(|e| e.name.to_string())
    }
    fn allowed(&mut self, x: i32, y: i32) -> bool {
        self.now.screen.map_or(true, |m| screenlock::point_on(m, (x, y)))
    }
}

fn pick(listed: &[El], now: &Sim, name: &str) -> Option<usize> {
    let items: Vec<Item> = listed.iter().map(|e| Item { ctype: e.ctype, name: e.name, dialog: e.dialog }).collect();
    mapcmd::pick(&Want::Click { name: name.into(), tab: false }, &items, &mut MapSpot { listed, now }).map(|p| p.0)
}

#[test]
fn the_map_presses_only_the_one_thing_that_is_still_there() {
    let listed = vec![el(1, "Button", "Play", 100), el(2, "Link", "Videos", 150)];
    let mut now = Sim::new(listed.clone());
    assert_eq!(pick(&listed, &now, "play"), Some(0));
    // replaced by another element with the same name
    now.els[0].id = 7;
    assert_eq!(pick(&listed, &now, "play"), None);
    // moved under something else, disabled, or on the other screen
    now.els[0] = listed[0].clone();
    now.els.push(el(8, "Button", "Cookie banner", 100));
    assert_eq!(pick(&listed, &now, "play"), None);
    now.els.pop();
    now.els[0].enabled = false;
    assert_eq!(pick(&listed, &now, "play"), None);
    now.els[0].enabled = true;
    now.screen = Some((-2560, 0, 0, 1440));
    assert_eq!(pick(&listed, &now, "play"), None);
    // two equal names
    let two = vec![el(1, "Button", "Play", 100), el(2, "Button", "Play", 150)];
    assert_eq!(pick(&two, &Sim::new(two.clone()), "play"), None);
}

#[test]
fn a_changed_entry_is_stale_so_the_list_is_read_again() {
    let mut log = watch::Log::default();
    let listed = [(100, 100, 500, 130)];
    let seq = log.seq();
    assert!(screenmap::freshness((0, 0, 800, 600), &listed, log.since(seq).as_deref()).list);
    log.push((120, 105, 200, 125), Instant::now());
    let f = screenmap::freshness((0, 0, 800, 600), &listed, log.since(seq).as_deref());
    assert!(!f.list && f.stale == [true]);
}

#[test]
fn a_planned_press_meets_the_rules_stop_and_the_user() {
    let calls = [("click_element", json!({"id": 1}))];
    let fresh = || Sim::new(vec![el(1, "Button", "Play", 100)]);
    let mut s = fresh();
    s.rules.add(rules::Effect::Never, rules::What::Click, "chrome");
    assert!(s.reply(&calls).1.unwrap().contains("your rule"));
    let mut s = fresh();
    s.stopped = true;
    assert!(s.reply(&calls).1.is_some() && s.log.is_empty());
    let mut s = fresh();
    s.pause.user_input(Instant::now());
    assert!(s.reply(&calls).1.is_some() && s.log.is_empty());
}
