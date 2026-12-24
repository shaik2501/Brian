//! A pretend new-mail page and a pretend model with scripted replies. The click plan, the target check, the
//! open-form check, the count of steps that did nothing and the risk words are the real ones; the job loop that
//! calls them is stood in for by `Page::click`, as in `simdesk`.
use crate::clickguard::{self, ClickJob, ClickPlan};
use crate::tools::Action;
use crate::{brain, safety};

type Rect = (i32, i32, i32, i32);

struct El {
    id: usize,
    ctype: &'static str,
    name: &'static str,
    rect: Rect,
    value: String,
}

struct Page {
    els: Vec<El>,
    job: ClickJob,
    focus: Option<usize>,
    composed: u32,
    asked: Vec<String>,
    said: Vec<String>,
    command: &'static str,
}

fn el(id: usize, ctype: &'static str, name: &'static str, rect: Rect) -> El {
    El { id, ctype, name, rect, value: String::new() }
}

impl Page {
    fn new() -> Page {
        let els = vec![el(1, "Button", "Compose", (20, 100, 160, 150)), el(2, "Edit", "Search mail", (300, 20, 900, 60))];
        Page { els, job: ClickJob::default(), focus: None, composed: 0, asked: Vec::new(), said: Vec::new(), command: "write an email to my friend about lunch" }
    }

    fn fields(&self) -> Vec<&'static str> {
        self.els.iter().filter(|e| matches!(e.ctype, "Edit" | "ComboBox")).map(|e| e.name).collect()
    }

    fn value(&self, name: &str) -> &str {
        self.els.iter().find(|e| e.name == name).map_or("", |e| &e.value)
    }

    /// One click of the model, through the checks in the order of the job loop. `id` = click_element.
    fn click(&mut self, step: u32, id: Option<usize>, x: i32, y: i32, target: &str) {
        let mut direct = id.and_then(|id| self.els.iter().position(|e| e.id == id));
        let inside = |r: Rect| x >= r.0 && x < r.2 && y >= r.1 && y < r.3;
        if direct.is_none() {
            let list: Vec<(Rect, &str, &str)> = self.els.iter().map(|e| (e.rect, e.ctype, e.name)).collect();
            let ids: Vec<usize> = self.els.iter().map(|e| e.id).collect();
            match self.job.plan(&list, &ids, target, x, y, step) {
                ClickPlan::Keep => {}
                ClickPlan::To(i) => direct = Some(i),
                ClickPlan::Say(m) => return self.said.push(m),
            }
        }
        let under = if direct.is_none() { self.els.iter().position(|e| inside(e.rect)) } else { None };
        if let Some(u) = under {
            let listed: Vec<(usize, String)> = self.els.iter().map(|e| (e.id, e.name.to_string())).collect();
            match brain::target_check(target, self.els[u].name, &listed) {
                brain::TargetVerdict::Switch(id) => direct = self.els.iter().position(|e| e.id == id),
                brain::TargetVerdict::Refuse(m) => return self.said.push(m),
                _ => {}
            }
        }
        let Some(i) = direct.or(under) else { return };
        let name = self.els[i].name;
        if let Some(m) = self.job.already_open(name, &self.fields(), self.command) {
            return self.said.push(m);
        }
        let action = Action::Click { x: 0, y: 0, button: "left".into(), count: 1, target: target.into() };
        if safety::click_risk_ctx(&action, Some(self.els[i].ctype), None, Some(name)).is_some() {
            // the permission card: nothing is pressed until the user says yes
            return self.asked.push(name.to_string());
        }
        let before = self.fields();
        self.job.pressed(name, &before, step);
        if name == "Compose" {
            self.composed += 1;
            self.els.push(el(3, "ComboBox", "To recipients", (600, 300, 1200, 330)));
            self.els.push(el(4, "Edit", "Subject", (600, 340, 1200, 370)));
            self.els.push(el(5, "Edit", "Message Body", (600, 380, 1200, 700)));
            self.els.push(el(6, "Button", "Send", (600, 720, 680, 750)));
        }
        self.focus = Some(i);
        let after = self.fields();
        self.job.looked(&after);
    }

    fn type_text(&mut self, text: &str) {
        let i = self.focus.expect("a field has the focus");
        self.els[i].value = text.to_string();
    }
}

#[test]
fn the_new_mail_is_filled_compose_is_pressed_once_and_send_asks() {
    let mut p = Page::new();
    p.click(1, Some(1), 90, 125, "Compose");
    p.click(2, None, 900, 315, "To field in the compose window");
    p.type_text("friend@example.com");
    p.click(3, None, 900, 355, "Subject field in the compose window");
    p.type_text("Lunch");
    p.click(4, None, 900, 500, "Body field in the compose window");
    p.type_text("Shall we have lunch?");
    p.click(5, None, 640, 735, "Send button");
    assert_eq!(p.composed, 1);
    assert_eq!(p.value("To recipients"), "friend@example.com");
    assert_eq!(p.value("Subject"), "Lunch");
    assert_eq!(p.value("Message Body"), "Shall we have lunch?");
    assert_eq!(p.asked, vec!["Send".to_string()]);
    assert!(p.said.is_empty(), "{:?}", p.said);
}

#[test]
fn clicks_that_miss_a_field_never_open_more_mails() {
    let mut p = Page::new();
    p.click(1, None, 90, 125, "Compose button");
    // beside no listed control, with "compose" in the label: the click stays where it is
    for (step, label) in [(2, "Subject field in the compose window"), (3, "compose window body"), (4, "To field of the compose form")] {
        p.click(step, None, 1400, 800, label);
    }
    assert_eq!(p.composed, 1);
    // asking for Compose again, by id or by a miss, is answered with "it is open"
    p.click(5, Some(1), 90, 125, "Compose");
    p.click(9, None, 1400, 800, "Compose");
    assert_eq!(p.composed, 1);
    assert_eq!(p.said.len(), 2, "{:?}", p.said);
    assert!(p.said.iter().all(|m| m.contains("already open")), "{:?}", p.said);
    // and six such answers in a row would end the job
    let mut n = 0;
    for m in std::iter::repeat(&p.said[0]).take(clickguard::STOP_AFTER as usize) {
        n = clickguard::count_step(n, false, 0, 0, clickguard::refused_result(m));
    }
    assert_eq!(n, clickguard::STOP_AFTER);
}
