//! Routines: when a job succeeds, its steps are kept (by element identity, never by screen coordinates) and linked to
//! the exact command. The next time the same command is said, Brian replays the steps itself, checking at each one that
//! the element it needs is really there. At the first difference it hands over to the model from that step. Steps that
//! commit (send, buy, delete) still go through the same permission, rule and commit-guard checks as any other action.
//! A routine that fails twice in a row is retired.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;

pub const MAX_ROUTINES: usize = 50;
pub const MAX_STEPS: usize = 40;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ident {
    pub name: String,
    pub ctype: String,
    #[serde(default)]
    pub aid: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub tool: String,
    pub args: Value,
    /// for click_element: which element it was (the id changes every step)
    #[serde(default)]
    pub ident: Option<Ident>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Routine {
    pub key: String,
    pub command: String,
    pub steps: Vec<Step>,
    pub ok: u32,
    pub fails: u32,
    /// failures in a row
    pub streak: u32,
    pub saved_at: i64,
    pub last_used: i64,
}

/// The same command in different case or spacing is the same command.
pub fn key_of(command: &str) -> String {
    command.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

/// Tools that a routine may contain. Anything else (a click by coordinates, a connector, files, notes) makes the job
/// not saveable as a routine.
pub fn replayable(tool: &str) -> bool {
    matches!(tool, "click_element" | "type_text" | "press_keys" | "open_url" | "launch_app" | "select_tab" | "focus_window" | "scroll" | "wait")
}

/// Collects the steps of the running job.
#[derive(Default, Debug)]
pub struct Recorder {
    pub steps: Vec<Step>,
    pub bad: bool,
    /// the first reason a step cannot be replayed (for the log)
    pub why: Option<String>,
}

impl Recorder {
    /// The job cannot become a routine; the first reason is kept.
    pub fn mark_bad(&mut self, why: String) {
        self.bad = true;
        if self.why.is_none() {
            self.why = Some(why);
        }
    }

    /// Like `add`, naming the step in the reason when it refuses.
    pub fn add_at(&mut self, step: u32, tool: &str, args: &Value, ident: Option<Ident>) {
        let was = self.bad;
        self.add(tool, args, ident);
        if self.bad && !was && self.why.is_none() {
            self.why = Some(format!("step {step}: {tool} cannot be replayed (not a replayable tool, no recorded element, too many steps, or typed text that looks like a secret)"));
        }
    }

    pub fn add(&mut self, tool: &str, args: &Value, ident: Option<Ident>) {
        if self.bad {
            return;
        }
        if matches!(tool, "done" | "plan" | "remember" | "heard" | "wait_for_reply" | "switch_monitor") {
            return; // bookkeeping, not an action
        }
        if !replayable(tool) || self.steps.len() >= MAX_STEPS {
            self.bad = true;
            return;
        }
        if tool == "click_element" && ident.is_none() {
            self.bad = true;
            return;
        }
        // never keep what was typed if it looks like a secret
        if tool == "type_text" && crate::memory::secrets::find_secret(args["text"].as_str().unwrap_or("")).is_some() {
            self.bad = true;
            return;
        }
        let mut a = args.clone();
        if tool == "click_element" {
            a = json!({}); // the id is looked up again at replay
        }
        self.steps.push(Step { tool: tool.to_string(), args: a, ident });
    }
}

/// What the screen offers right now: (id, control type, name, automation id).
pub type Offer = (usize, String, String, String);

#[derive(Debug, PartialEq)]
pub enum Next {
    /// call this tool with these arguments
    Call(String, Value),
    /// the screen differs from the recording: the model takes over from here
    Differs(String),
    Finished,
}

fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

/// Is the app of a saved launch step already open? Gives the title of its window (never one of Brian's own).
/// `wins` = (title, exe, is_brian).
pub fn open_window_for(app: &str, wins: &[(String, String, bool)]) -> Option<String> {
    let want = norm(app);
    if want.len() < 3 {
        return None;
    }
    wins.iter()
        .filter(|(t, _, b)| !*b && !t.trim().is_empty())
        .find(|(t, e, _)| {
            let (tn, en) = (norm(t), norm(e.trim_end_matches(".exe")));
            // the exe is the app; a Store/web app window carries the app's name in its title (ApplicationFrameHost, or an
            // Edge/Chrome app window whose title starts with it); a page that merely mentions the name does not count
            en == want || tn.starts_with(&want) || (en == "applicationframehost" && tn.contains(&want))
        })
        .map(|(t, _, _)| t.clone())
}

pub fn plan(steps: &[Step], idx: usize, offers: &[Offer]) -> Next {
    let Some(st) = steps.get(idx) else { return Next::Finished };
    if st.tool != "click_element" {
        return Next::Call(st.tool.clone(), st.args.clone());
    }
    let Some(w) = &st.ident else { return Next::Differs("no recorded element".into()) };
    let same = |o: &&Offer| o.1.eq_ignore_ascii_case(&w.ctype) && o.2.trim().eq_ignore_ascii_case(w.name.trim());
    let mut hits: Vec<&Offer> = offers.iter().filter(same).collect();
    if hits.len() > 1 && !w.aid.is_empty() {
        hits.retain(|o| o.3 == w.aid);
    } else if hits.len() == 1 && !w.aid.is_empty() && !hits[0].3.is_empty() && hits[0].3 != w.aid {
        return Next::Differs(format!("\"{}\" is a different control now", w.name));
    }
    match hits.len() {
        1 => Next::Call("click_element".into(), json!({"id": hits[0].0})),
        0 => Next::Differs(format!("\"{}\" is not on the screen", w.name)),
        _ => Next::Differs(format!("more than one \"{}\"", w.name)),
    }
}

// ---------------------------------------------------------------- store

pub fn path() -> PathBuf {
    let mut p = crate::settings::Settings::path();
    p.set_file_name("routines.json");
    p
}

pub fn load_from(p: &std::path::Path) -> Vec<Routine> {
    std::fs::read_to_string(p).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

pub fn save_to(p: &std::path::Path, v: &[Routine]) {
    let _ = std::fs::write(p, serde_json::to_string(v).unwrap_or_default());
}

/// A job succeeded: keep its steps (a replayed one counts as a success of the routine it used).
/// Why a finished job leaves no routine (None = it will be saved). One line goes to the log so a missing routine is never a mystery.
pub fn skip_reason(command: &str, rec: &Recorder, routines_on: bool, replayed: bool) -> Option<String> {
    if !routines_on {
        return Some("routines are turned off".into());
    }
    if key_of(command).is_empty() {
        return Some("the command has no usable words".into());
    }
    if replayed {
        return None;
    }
    if rec.bad {
        return Some(rec.why.clone().unwrap_or_else(|| "a step cannot be replayed safely (question to the user, profile choice, failed step or secret)".into()));
    }
    if rec.steps.is_empty() {
        return Some("the job did no replayable step".into());
    }
    None
}

pub fn record_success(v: &mut Vec<Routine>, command: &str, rec: &Recorder, replayed: bool, now: i64) {
    let key = key_of(command);
    if key.is_empty() {
        return;
    }
    if let Some(r) = v.iter_mut().find(|r| r.key == key) {
        if replayed {
            r.ok += 1;
            r.streak = 0;
            r.last_used = now;
            return;
        }
    }
    if rec.bad || rec.steps.is_empty() {
        return;
    }
    v.retain(|r| r.key != key);
    v.push(Routine { key, command: command.chars().take(200).collect(), steps: rec.steps.clone(), ok: 1, fails: 0, streak: 0, saved_at: now, last_used: now });
    if v.len() > MAX_ROUTINES {
        v.sort_by_key(|r| r.last_used);
        v.remove(0);
    }
}

/// A replay differed or the job failed: count it; two in a row retire the routine.
pub fn record_failure(v: &mut Vec<Routine>, command: &str) {
    let key = key_of(command);
    if let Some(r) = v.iter_mut().find(|r| r.key == key) {
        r.fails += 1;
        r.streak += 1;
    }
    v.retain(|r| r.streak < 2);
}

pub fn lookup<'a>(v: &'a [Routine], command: &str) -> Option<&'a Routine> {
    let key = key_of(command);
    v.iter().find(|r| r.key == key)
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_open_app_is_found_by_title_or_exe() {
        let w = |t: &str, e: &str, b: bool| (t.to_string(), e.to_string(), b);
        let wins = vec![w("Brian - Disney", "brian.exe", true), w("Disney+ Hotstar", "ApplicationFrameHost.exe", false), w("Calculator", "CalculatorApp.exe", false)];
        assert_eq!(super::open_window_for("Disney Hotstar", &wins).as_deref(), Some("Disney+ Hotstar"));
        assert_eq!(super::open_window_for("Hotstar", &wins).as_deref(), Some("Disney+ Hotstar"));
        assert_eq!(super::open_window_for("calculator", &wins).as_deref(), Some("Calculator"));
        assert_eq!(super::open_window_for("Disney", &[w("Brian - Disney", "brian.exe", true)]), None, "never Brian's own window");
        assert_eq!(super::open_window_for("zorb", &wins), None);
    }

    use super::*;

    fn off(id: usize, ctype: &str, name: &str, aid: &str) -> Offer {
        (id, ctype.into(), name.into(), aid.into())
    }
    fn ident(name: &str) -> Ident {
        Ident { name: name.into(), ctype: "Button".into(), aid: String::new() }
    }

    #[test]
    fn the_same_command_in_other_words_case_matches() {
        assert_eq!(key_of("  Play LOFI,  on YouTube! "), key_of("play lofi on youtube"));
        assert_ne!(key_of("play lofi"), key_of("play jazz"));
    }

    #[test]
    fn recording_keeps_identities_and_no_coordinates() {
        let mut r = Recorder::default();
        r.add("launch_app", &json!({"name": "chrome"}), None);
        r.add("click_element", &json!({"id": 7}), Some(ident("Search")));
        r.add("type_text", &json!({"text": "lofi"}), None);
        r.add("done", &json!({}), None);
        assert!(!r.bad && r.steps.len() == 3);
        assert_eq!(r.steps[1].args, json!({}), "an element id is never kept");
        let mut c = Recorder::default();
        c.add("click", &json!({"x": 10, "y": 20}), None);
        assert!(c.bad, "a click by coordinates cannot be a routine");
        let mut s = Recorder::default();
        s.add("type_text", &json!({"text": "my card 4111 1111 1111 1111"}), None);
        assert!(s.bad, "secrets are never kept");
    }

    #[test]
    fn replay_finds_the_element_and_hands_over_when_it_differs() {
        let steps = vec![Step { tool: "click_element".into(), args: json!({}), ident: Some(ident("Search")) }, Step { tool: "type_text".into(), args: json!({"text": "lofi"}), ident: None }];
        let here = vec![off(3, "Button", "Home", ""), off(9, "Button", "search", "")];
        assert_eq!(plan(&steps, 0, &here), Next::Call("click_element".into(), json!({"id": 9})));
        assert_eq!(plan(&steps, 1, &here), Next::Call("type_text".into(), json!({"text": "lofi"})));
        assert_eq!(plan(&steps, 2, &here), Next::Finished);
        assert!(matches!(plan(&steps, 0, &[off(3, "Button", "Home", "")]), Next::Differs(_)));
        let two = vec![off(1, "Button", "Search", ""), off(2, "Button", "Search", "")];
        assert!(matches!(plan(&steps, 0, &two), Next::Differs(m) if m.contains("more than one")));
        let mut with_aid = steps.clone();
        with_aid[0].ident.as_mut().unwrap().aid = "searchBtn".into();
        let two_aid = vec![off(1, "Button", "Search", "x"), off(2, "Button", "Search", "searchBtn")];
        assert_eq!(plan(&with_aid, 0, &two_aid), Next::Call("click_element".into(), json!({"id": 2})));
        assert!(matches!(plan(&with_aid, 0, &[off(1, "Button", "Search", "other")]), Next::Differs(_)));
    }

    #[test]
    fn two_failures_in_a_row_retire_a_routine() {
        let mut v = Vec::new();
        let mut r = Recorder::default();
        r.add("launch_app", &json!({"name": "chrome"}), None);
        record_success(&mut v, "open chrome", &r, false, 100);
        assert_eq!(v.len(), 1);
        record_failure(&mut v, "Open Chrome");
        assert_eq!(v.len(), 1);
        record_success(&mut v, "open chrome", &Recorder::default(), true, 200);
        assert_eq!(v[0].streak, 0, "a success clears the streak");
        record_failure(&mut v, "open chrome");
        record_failure(&mut v, "open chrome");
        assert!(v.is_empty(), "retired");
        // a bad recording is never saved
        let mut bad = Recorder::default();
        bad.add("click", &json!({}), None);
        record_success(&mut v, "x y", &bad, false, 1);
        assert!(v.is_empty());
    }

    #[test]
    fn the_store_round_trips() {
        let p = std::env::temp_dir().join(format!("brian_routines_{}.json", std::process::id()));
        let mut v = Vec::new();
        let mut r = Recorder::default();
        r.add("open_url", &json!({"url": "https://example.com"}), None);
        record_success(&mut v, "go to example", &r, false, 5);
        save_to(&p, &v);
        assert_eq!(load_from(&p), v);
        assert!(lookup(&v, "GO to example").is_some());
        let _ = std::fs::remove_file(&p);
    }
}

#[cfg(test)]
mod launch_reuse_tests {
    #[test]
    fn web_app_windows_count_but_pages_that_mention_the_name_do_not() {
        let w = |t: &str, e: &str| (t.to_string(), e.to_string(), false);
        let wins = vec![w("Disney+ Hotstar - Microsoft Edge", "msedge.exe"), w("how to use the calculator - Google Chrome", "chrome.exe")];
        assert_eq!(super::open_window_for("Disney Hotstar", &wins).as_deref(), Some("Disney+ Hotstar - Microsoft Edge"));
        assert_eq!(super::open_window_for("calculator", &wins), None);
    }
}

#[cfg(test)]
mod save_tests {
    use super::*;
    #[test]
    fn a_job_with_a_monitor_switch_and_a_mapped_click_is_saved() {
        let mut r = Recorder::default();
        r.add("switch_monitor", &json!({"index": 2}), None);
        r.add("click_element", &json!({}), Some(Ident { name: "Archive later".into(), ctype: "Button".into(), aid: String::new() }));
        let mut all = Vec::new();
        record_success(&mut all, "press archive later", &r, false, 1);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].steps.len(), 1);
    }
}

#[cfg(test)]
mod skip_tests {
    use super::*;
    #[test]
    fn every_missing_routine_has_a_reason() {
        let mut rec = Recorder::default();
        assert!(skip_reason("click archive later", &rec, true, false).is_some(), "no step");
        rec.add("click_element", &json!({}), Some(Ident { name: "Archive later".into(), ctype: "Button".into(), aid: String::new() }));
        assert_eq!(skip_reason("click archive later", &rec, true, false), None);
        assert!(skip_reason("click archive later", &rec, false, false).is_some());
        rec.bad = true;
        assert!(skip_reason("click archive later", &rec, true, false).unwrap().contains("cannot be replayed"));
    }
}

#[cfg(test)]
mod archive_click_tests {
    use super::*;
    #[test]
    fn a_coordinate_click_on_archive_later_ends_as_a_saved_routine_that_replays() {
        // the click was by coordinates (label "Archive later button"); UIA at the point said Button 'Archive later'
        let mut rec = Recorder::default();
        let ident = Ident { name: "Archive later".into(), ctype: "Button".into(), aid: String::new() };
        rec.add_at(1, "click_element", &json!({"x": 222, "y": 315, "target": "Archive later button"}), Some(ident));
        let cmd = "In Chrome on the practice page, click the Archive later button.";
        assert_eq!(skip_reason(cmd, &rec, true, false), None);
        let mut all = Vec::new();
        record_success(&mut all, cmd, &rec, false, 1000);
        assert_eq!(all.len(), 1);
        let offers: Vec<Offer> = vec![(1, "Button".into(), "Archive".into(), String::new()), (2, "Button".into(), "Archive later".into(), String::new())];
        assert_eq!(plan(&all[0].steps, 0, &offers), Next::Call("click_element".into(), json!({"id": 2})));
    }

    #[test]
    fn the_reason_names_the_step() {
        let mut rec = Recorder::default();
        rec.mark_bad("step 3: a click at (1,2) reached no named control".into());
        assert!(skip_reason("open a thing", &rec, true, false).unwrap().starts_with("step 3:"));
    }
}
