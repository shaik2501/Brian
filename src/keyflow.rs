//! Keys and typing go to the WORKING window, never to whatever happens to be in front. This decides, asks and
//! sends over a small `Desktop` trait, so the order of events (focus, read, ask, refocus, re-read, send) is tested
//! with a fake desktop.
use crate::perms::{self, Decision};
use crate::safety::{self, FieldCtx, Risk};
use crate::tools::Action;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct WinInfo {
    pub app: String,
    pub title: String,
    pub place: Option<String>,
    /// who the open chat is with, only when it could be read
    pub recipient: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Field {
    pub name: String,
    /// "Edit", "Document", ... or ""
    pub kind: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    Yes,
    No,
    TimedOut,
    Stopped,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Extras {
    pub send_button: bool,
    pub risky_default: Option<Risk>,
}

pub trait Desktop {
    fn foreground(&self) -> isize;
    /// give a window the keyboard focus; false when it was refused
    fn focus(&mut self, id: isize) -> bool;
    fn info(&self, id: isize) -> WinInfo;
    /// the focused field of whatever has focus right now
    fn field(&self) -> Option<Field>;
    fn extras(&self) -> Extras;
    /// send the keys or typing to the focused window; no waiting
    fn send(&mut self, a: &crate::tools::Action) -> anyhow::Result<String>;
    /// wait for a quiet moment in the user's own typing
    fn wait_gap(&mut self);
    fn ask(&mut self, question: &str, remember: Option<String>) -> Answer;
    /// a line for the Details log
    fn log(&mut self, _line: &str) {}
    fn stopped(&self) -> bool;
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
    Sent(String),
    Denied { category: &'static str, timed_out: bool },
    Stopped,
    Refused(String),
}

#[derive(Clone, Debug, PartialEq)]
struct Snap {
    info: WinInfo,
    field: Option<Field>,
}

fn norm_title(t: &str) -> String {
    t.chars().filter(|c| !c.is_ascii_digit() && !"()[]".contains(*c)).collect::<String>().trim().to_lowercase()
}

impl Snap {
    /// What was asked about must still be what is there: app, chat or page title, field and typed text.
    fn same_as(&self, o: &Snap) -> bool {
        self.info.app.eq_ignore_ascii_case(&o.info.app) && norm_title(&self.info.title) == norm_title(&o.info.title) && self.info.place == o.info.place && self.info.recipient == o.info.recipient && self.field == o.field
    }
}

fn read(d: &dyn Desktop, working: isize) -> Snap {
    Snap { info: d.info(working), field: d.field() }
}

fn ctx_of(s: &Snap, ex: &Extras) -> FieldCtx {
    FieldCtx {
        app: s.info.app.clone(),
        title: s.info.title.clone(),
        site: s.info.place.clone().unwrap_or_default(),
        field_name: s.field.as_ref().map(|f| f.name.clone()).unwrap_or_default(),
        field_kind: s.field.as_ref().map(|f| f.kind.clone()).unwrap_or_default(),
        readable: s.field.is_some(),
        send_button: ex.send_button,
        risky_default: ex.risky_default.clone(),
    }
}

pub fn is_enter_like(a: &Action) -> bool {
    match a {
        Action::PressKeys { keys } => safety::is_submit_key(keys),
        Action::TypeText { text, .. } => safety::has_newline(text),
        _ => false,
    }
}

fn risk_of(a: &Action, s: &Snap, ex: &Extras) -> Option<Risk> {
    safety::risky_for(a, None).or_else(|| if is_enter_like(a) { safety::enter_risk(&ctx_of(s, ex)) } else { None })
}

fn question(a: &Action, risk: &Risk, s: &Snap) -> String {
    let (app, title, place) = (s.info.app.as_str(), s.info.title.as_str(), s.info.place.as_deref());
    if is_enter_like(a) && risk.category == "send" {
        let f = s.field.clone().unwrap_or_default();
        let typed = if let Action::TypeText { text, .. } = a { text.clone() } else { f.text.clone() };
        let _ = &typed;
        crate::plain::ask_text_enter(a, app, title, place, &f.text, s.info.recipient.as_deref())
    } else {
        crate::plain::ask_text(a, risk, app, title, place, &[])
    }
}

fn give_back(d: &mut dyn Desktop, prev: isize, working: isize) {
    if crate::target::should_return_focus(prev, working, d.foreground(), true) {
        d.focus(prev);
    }
}

/// Decide, ask if needed, and send keys or typing to `working`. `decide` is the permission rule (mode, remembered
/// answers); it gets the risk and the place of the WORKING window.
pub fn run(d: &mut dyn Desktop, working: isize, action: &Action, decide: &mut dyn FnMut(&Risk, Option<&str>) -> Decision) -> Outcome {
    let mut note = String::new();
    for _round in 0..3 {
        d.wait_gap();
        if d.stopped() {
            return Outcome::Stopped;
        }
        let prev = d.foreground();
        if prev != working && !d.focus(working) {
            return Outcome::Refused("the working window could not take focus, so nothing was typed or pressed".into());
        }
        if crate::perms::is_self_exe(&d.info(working).app) {
            return Outcome::Refused("that would operate Brian's own window".into());
        }
        let ex = d.extras();
        let snap = read(d, working);
        let Some(risk) = risk_of(action, &snap, &ex) else {
            return finish(d, action, prev, working);
        };
        let remember = match decide(&risk, snap.info.place.as_deref()) {
            Decision::AllowBypass | Decision::AllowRemembered => return finish(d, action, prev, working),
            Decision::Ask { remember } => remember.map(|k| k.phrase()),
        };
        // ask with the user's own window in front, not the working one
        give_back(d, prev, working);
        let q = format!("{note}{}", question(action, &risk, &snap));
        if let Some(f) = &snap.field {
            d.log(&format!("Asked about Enter in field \"{}\"", f.name));
        }
        match d.ask(&q, remember) {
            Answer::Stopped => return Outcome::Stopped,
            Answer::No => return Outcome::Denied { category: risk.category, timed_out: false },
            Answer::TimedOut => return Outcome::Denied { category: risk.category, timed_out: true },
            Answer::Yes => {}
        }
        // after Allow: gap, refocus, read again, compare, and send in the same focus period
        d.wait_gap();
        if d.stopped() {
            return Outcome::Stopped;
        }
        let prev2 = d.foreground();
        if prev2 != working && !d.focus(working) {
            return Outcome::Refused("the working window could not take focus, so nothing was typed or pressed".into());
        }
        let again = read(d, working);
        if again.same_as(&snap) && risk_of(action, &again, &d.extras()).is_some() {
            return finish(d, action, prev2, working);
        }
        give_back(d, prev2, working);
        note = "What I was about to send to changed while I asked. ".into();
    }
    Outcome::Refused("the target kept changing, so nothing was sent".into())
}

fn finish(d: &mut dyn Desktop, action: &Action, prev: isize, working: isize) -> Outcome {
    let r = d.send(action);
    give_back(d, prev, working);
    match r {
        Ok(s) => Outcome::Sent(s),
        Err(e) => Outcome::Refused(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::perms::{Allowed, PermMode};
    use std::collections::HashMap;

    struct Fake {
        fg: isize,
        wins: HashMap<isize, (WinInfo, Field)>,
        refuse_focus: bool,
        answers: Vec<Answer>,
        /// runs when a question is shown: the user does something meanwhile
        on_ask: Vec<Box<dyn FnMut(&mut Fake)>>,
        asked: Vec<(String, isize)>,
        sent: Vec<isize>,
    }
    impl Desktop for Fake {
        fn foreground(&self) -> isize {
            self.fg
        }
        fn focus(&mut self, id: isize) -> bool {
            if self.refuse_focus {
                return false;
            }
            self.fg = id;
            true
        }
        fn info(&self, id: isize) -> WinInfo {
            self.wins[&id].0.clone()
        }
        fn field(&self) -> Option<Field> {
            Some(self.wins[&self.fg].1.clone())
        }
        fn extras(&self) -> Extras {
            Extras::default()
        }
        fn send(&mut self, _a: &Action) -> anyhow::Result<String> {
            self.sent.push(self.fg);
            Ok("sent".into())
        }
        fn wait_gap(&mut self) {}
        fn ask(&mut self, q: &str, _r: Option<String>) -> Answer {
            self.asked.push((q.to_string(), self.fg));
            if !self.on_ask.is_empty() {
                let mut f = self.on_ask.remove(0);
                f(self);
            }
            self.answers.remove(0)
        }
        fn stopped(&self) -> bool {
            false
        }
    }
    fn win(app: &str, title: &str, place: &str, field: &str, text: &str) -> (WinInfo, Field) {
        (WinInfo { app: app.into(), title: title.into(), place: Some(place.into()), recipient: None }, Field { name: field.into(), kind: "Edit".into(), text: text.into() })
    }
    /// the user is in an editor (1); Brian works in WhatsApp (2); a third window exists (3)
    fn fake(answers: Vec<Answer>) -> Fake {
        let mut wins = HashMap::new();
        wins.insert(1, win("Code.exe", "main.rs - Visual Studio Code", "code", "Editor content", "fn main"));
        wins.insert(2, win("WhatsApp.exe", "WhatsApp", "whatsapp", "Type a message", "hi Sam"));
        wins.insert(3, win("notepad.exe", "Untitled - Notepad", "notepad", "Text editor", ""));
        Fake { fg: 1, wins, refuse_focus: false, answers, on_ask: vec![], asked: vec![], sent: vec![] }
    }
    fn enter() -> Action {
        Action::PressKeys { keys: "enter".into() }
    }
    fn always_ask(_: &Risk, _: Option<&str>) -> Decision {
        Decision::Ask { remember: None }
    }

    #[test]
    fn the_user_in_an_editor_and_brian_in_whatsapp_asks_about_whatsapp() {
        let mut d = fake(vec![Answer::Yes]);
        let out = run(&mut d, 2, &enter(), &mut always_ask);
        assert_eq!(out, Outcome::Sent("sent".into()));
        assert_eq!(d.asked.len(), 1);
        assert!(d.asked[0].0.contains("WhatsApp") || d.asked[0].0.to_lowercase().contains("whatsapp"), "{}", d.asked[0].0);
        assert!(d.asked[0].0.contains("hi Sam"), "the typed text is on the card");
        assert_eq!(d.asked[0].1, 1, "while waiting the user's own window is in front");
        assert_eq!(d.sent, vec![2], "sent only while the working window had focus");
        assert_eq!(d.fg, 1, "focus handed back");
    }
    #[test]
    fn the_user_switching_windows_during_the_question_changes_nothing_but_the_focus_period() {
        let mut d = fake(vec![Answer::Yes]);
        d.on_ask = vec![Box::new(|f: &mut Fake| f.fg = 3)];
        assert_eq!(run(&mut d, 2, &enter(), &mut always_ask), Outcome::Sent("sent".into()));
        assert_eq!(d.sent, vec![2]);
        assert_eq!(d.fg, 3, "back to where the user was after the question");
    }
    #[test]
    fn a_chat_that_changes_during_the_question_is_asked_again_and_a_no_sends_nothing() {
        let mut d = fake(vec![Answer::Yes, Answer::No]);
        d.on_ask = vec![Box::new(|f: &mut Fake| f.wins.get_mut(&2).unwrap().0.title = "WhatsApp - Mum".into())];
        let out = run(&mut d, 2, &enter(), &mut always_ask);
        assert_eq!(out, Outcome::Denied { category: "send", timed_out: false });
        assert_eq!(d.asked.len(), 2, "asked again about the new chat");
        assert!(d.sent.is_empty());
    }
    #[test]
    fn a_field_or_text_that_changes_during_the_question_is_asked_again() {
        for change in 0..2 {
            let mut d = fake(vec![Answer::Yes, Answer::No]);
            d.on_ask = vec![Box::new(move |f: &mut Fake| {
                let w = f.wins.get_mut(&2).unwrap();
                if change == 0 { w.1.name = "Message to Mum".into() } else { w.1.text = "send money".into() }
            })];
            assert_eq!(run(&mut d, 2, &enter(), &mut always_ask), Outcome::Denied { category: "send", timed_out: false });
            assert!(d.sent.is_empty());
            assert_eq!(d.asked.len(), 2);
        }
    }
    #[test]
    fn refused_focus_sends_nothing() {
        let mut d = fake(vec![Answer::Yes]);
        d.refuse_focus = true;
        assert!(matches!(run(&mut d, 2, &enter(), &mut always_ask), Outcome::Refused(_)));
        assert!(d.sent.is_empty() && d.asked.is_empty());
        // and a refusal after Allow
        let mut d2 = fake(vec![Answer::Yes]);
        d2.on_ask = vec![Box::new(|f: &mut Fake| f.refuse_focus = true)];
        assert!(matches!(run(&mut d2, 2, &enter(), &mut always_ask), Outcome::Refused(_)));
        assert!(d2.sent.is_empty());
    }
    #[test]
    fn a_remembered_permission_for_another_app_does_not_apply() {
        let remembered = vec![Allowed { category: "send".into(), place: "code".into(), command: String::new() }];
        let mut d = fake(vec![Answer::No]);
        let mut rule = |r: &Risk, p: Option<&str>| perms::decide(PermMode::Remember, &remembered, r, p);
        assert_eq!(run(&mut d, 2, &enter(), &mut rule), Outcome::Denied { category: "send", timed_out: false });
        assert_eq!(d.asked.len(), 1, "WhatsApp is not the remembered place");
        // the same answer remembered for WhatsApp itself is used
        let remembered2 = vec![Allowed { category: "send".into(), place: "whatsapp".into(), command: String::new() }];
        let mut d2 = fake(vec![]);
        let mut rule2 = |r: &Risk, p: Option<&str>| perms::decide(PermMode::Remember, &remembered2, r, p);
        assert_eq!(run(&mut d2, 2, &enter(), &mut rule2), Outcome::Sent("sent".into()));
        assert!(d2.asked.is_empty() && d2.sent == vec![2]);
    }
    #[test]
    fn ordinary_typing_in_the_working_window_sends_without_asking_and_gives_focus_back() {
        let mut d = fake(vec![]);
        let a = Action::TypeText { text: "hello".into(), replace: false };
        assert_eq!(run(&mut d, 2, &a, &mut always_ask), Outcome::Sent("sent".into()));
        assert_eq!((d.sent.clone(), d.fg), (vec![2], 1));
        // Enter in the user's own editor never asks
        let mut e = fake(vec![]);
        assert_eq!(run(&mut e, 1, &enter(), &mut always_ask), Outcome::Sent("sent".into()));
    }
}
