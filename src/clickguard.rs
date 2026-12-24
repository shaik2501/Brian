//! Checks made before a press or typing, as pure functions (tested without a desktop):
//! what covers a control, a click that misses its control, a control that must only be pressed once, a done that
//! follows a save which changed nothing, and typing when no text field has the focus.

pub type Rect = (i32, i32, i32, i32);

fn inside(r: Rect, x: i32, y: i32) -> bool {
    x >= r.0 && x < r.2 && y >= r.1 && y < r.3
}

fn words(s: &str) -> Vec<String> {
    s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect()
}

/// What Brian tells the model when something else is on top of the control it wanted to press.
pub fn cover_text(target: &str, covering_name: &str, covering_type: &str) -> String {
    let what = if covering_name.trim().is_empty() { format!("an unnamed {covering_type}") } else { format!("'{}' [{covering_type}]", covering_name.trim()) };
    format!("not pressed: {what} is on top of '{target}' at that spot, so the press would not reach it. Deal with {what} first (close it, answer it or scroll it away), then press '{target}' again.")
}

#[derive(Debug, PartialEq)]
pub enum Redirect {
    /// leave the click where it is
    Keep,
    /// click this listed control instead (index into the list)
    To(usize),
    /// several controls have that name: ask the model which
    Ask(Vec<usize>),
    /// the named control must never be reached by moving a click: tell the model instead
    Tell(usize),
}

/// Words that say what kind of thing is meant, not which one.
const GENERIC: &[&str] = &["button", "btn", "link", "icon", "tab", "the", "a", "an", "field", "menu", "item", "checkbox", "textbox", "box", "control", "option", "entry"];

/// A name or label without its generic words (all of its words when nothing else is left).
fn core(s: &str) -> Vec<String> {
    let all = words(s);
    let rest: Vec<String> = all.iter().filter(|w| !GENERIC.contains(&w.as_str())).cloned().collect();
    if rest.is_empty() { all } else { rest }
}

/// Does pressing this control close, send, submit, buy, delete, post, sign out, or work a window's own buttons?
pub fn never_redirect_to(name: &str) -> bool {
    const BAD: &[&str] = &["close", "send", "submit", "buy", "pay", "order", "purchase", "checkout", "delete", "remove", "discard", "trash", "post", "publish", "logout", "signout", "quit", "exit", "minimise", "minimize", "maximise", "maximize", "restore"];
    let w = words(name);
    w.iter().any(|x| BAD.contains(&x.as_str())) || w.windows(2).any(|p| (p[0] == "sign" || p[0] == "log") && p[1] == "out") || matches!(name.trim(), "x" | "X" | "\u{d7}")
}

/// How far outside a control a click still counts as meant for it.
const BESIDE_PX: i32 = 12;

fn gap(r: Rect, x: i32, y: i32) -> i32 {
    let dx = (r.0 - x).max(x - (r.2 - 1)).max(0);
    let dy = (r.1 - y).max(y - (r.3 - 1)).max(0);
    dx.max(dy)
}

/// A click by coordinates that names a control in the element list. `elems` = (rectangle, name). The click is moved
/// only when the label really names the control (the same words, generic ones left out) and no listed control lies
/// under the point. A click inside or right beside one of several such controls means that one.
pub fn redirect(elems: &[(Rect, &str)], target: &str, x: i32, y: i32) -> Redirect {
    let want = core(target);
    if want.is_empty() {
        return Redirect::Keep;
    }
    let named: Vec<usize> = elems
        .iter()
        .enumerate()
        .filter(|(_, e)| core(e.1) == want && want.iter().map(|w| w.len()).sum::<usize>() >= 3)
        .map(|(i, _)| i)
        .collect();
    if named.is_empty() || elems.iter().any(|e| inside(e.0, x, y)) {
        return Redirect::Keep;
    }
    let beside = named.iter().copied().filter(|i| gap(elems[*i].0, x, y) <= BESIDE_PX).min_by_key(|i| gap(elems[*i].0, x, y));
    let pick = match (beside, named.len()) {
        (Some(i), _) => i,
        (None, 1) => named[0],
        _ => return Redirect::Ask(named),
    };
    if never_redirect_to(elems[pick].1) { Redirect::Tell(pick) } else { Redirect::To(pick) }
}

/// What to do with a click by coordinates.
#[derive(Debug, PartialEq)]
pub enum ClickPlan {
    Keep,
    To(usize),
    /// nothing is clicked: the model gets this text
    Say(String),
}

/// What one job remembers about its presses.
#[derive(Default, Debug)]
pub struct ClickJob {
    /// labels the model was already asked "which one" about
    asked: Vec<Vec<String>>,
    /// (control name, step) of the presses that worked
    pressed: Vec<(String, u32)>,
    /// a press that may open a form: (control, the text fields there were before it)
    pending: Option<(String, Vec<String>)>,
    /// (control, the text fields that appeared after it was pressed)
    forms: Vec<(String, Vec<String>)>,
}

/// A press this recent is not repeated by moving a click onto it.
const RECENT_STEPS: u32 = 3;

impl ClickJob {
    /// `elems` = (rectangle, control type, name). Panes and documents are no controls: they neither hold a click where
    /// it is nor receive one.
    pub fn plan(&mut self, elems: &[(Rect, &str, &str)], ids: &[usize], target: &str, x: i32, y: i32, step: u32) -> ClickPlan {
        let list: Vec<(Rect, &str)> = elems.iter().map(|e| if matches!(e.1, "Document" | "Pane" | "Window" | "Group") { ((0, 0, 0, 0), "") } else { (e.0, e.2) }).collect();
        let id = |i: usize| ids.get(i).copied().unwrap_or(i);
        match redirect(&list, target, x, y) {
            Redirect::Keep => ClickPlan::Keep,
            Redirect::To(i) => {
                let name = elems[i].2.to_lowercase();
                if self.pressed.iter().any(|(n, s)| *n == name && step.saturating_sub(*s) <= RECENT_STEPS) {
                    ClickPlan::Say(format!("not clicked: the point is not on '{}', and you pressed that just now. Look at what it opened and use the fields or controls there (click_element with an id from the list).", elems[i].2))
                } else {
                    ClickPlan::To(i)
                }
            }
            Redirect::Tell(i) => ClickPlan::Say(format!("not clicked: the point is not on '{}'. Brian does not move a click onto a control like that. If you mean it, use click_element with id {}.", elems[i].2, id(i))),
            Redirect::Ask(v) => {
                let label = core(target);
                // asked once already: the click goes where it points (the other checks still apply)
                if self.asked.contains(&label) {
                    return ClickPlan::Keep;
                }
                self.asked.push(label);
                let list: Vec<String> = v.iter().map(|i| format!("{} (id {})", elems[*i].2, id(*i))).collect();
                ClickPlan::Say(format!("not clicked: several controls match that name: {}. Say which one and use click_element with its id.", list.join(", ")))
            }
        }
    }

    /// Before pressing a control that opens a form (Compose, New, Add ...): the text to send instead when the form it
    /// opened earlier is still there. `fields` = the names of the text fields on screen now.
    pub fn already_open(&self, control: &str, fields: &[&str], command: &str) -> Option<String> {
        if !opens_form(control) || wants_several(command) {
            return None;
        }
        let name = control.to_lowercase();
        if self.pending.as_ref().is_some_and(|p| p.0 == name) {
            return Some(format!("not pressed: you just pressed '{control}'. Look at the next screenshot first."));
        }
        let (_, made) = self.forms.iter().rev().find(|f| f.0 == name)?;
        let open: Vec<&str> = made.iter().map(String::as_str).filter(|m| fields.iter().any(|f| f == m)).collect();
        if open.is_empty() {
            return None;
        }
        Some(format!("not pressed: the form that '{control}' opened is already open (fields: {}). Fill in those fields; do not open another one.", open.join(", ")))
    }

    /// A press worked. `fields` = the text fields on screen before it.
    pub fn pressed(&mut self, control: &str, fields: &[&str], step: u32) {
        let name = control.to_lowercase();
        if name.trim().is_empty() {
            return;
        }
        self.pressed.push((name.clone(), step));
        if opens_form(control) {
            self.pending = Some((name, fields.iter().map(|f| f.to_string()).collect()));
        }
    }

    /// The screen was read again: note which text fields appeared after the last such press.
    pub fn looked(&mut self, fields: &[&str]) {
        let Some((name, before)) = self.pending.take() else { return };
        let new: Vec<String> = fields.iter().filter(|f| !f.trim().is_empty() && !before.iter().any(|b| b == *f)).map(|f| f.to_string()).collect();
        if !new.is_empty() {
            self.forms.push((name, new));
        }
    }
}

fn opens_form(name: &str) -> bool {
    let w = words(name);
    w.len() <= 5 && w.iter().any(|x| matches!(x.as_str(), "compose" | "new" | "add" | "create" | "write"))
}

/// The command asks for more than one of something, so a second form is wanted.
fn wants_several(command: &str) -> bool {
    words(command).iter().any(|w| matches!(w.as_str(), "another" | "second" | "two" | "three" | "four" | "five" | "several" | "multiple" | "each" | "every" | "both" | "all" | "again") || w.parse::<u32>().is_ok_and(|n| (2..=20).contains(&n)))
}

/// A button that sends, submits, buys, posts, deletes, saves or searches is pressed once by one action.
pub fn press_once_only(name: &str) -> bool {
    const ONCE: &[&str] = &[
        "send", "submit", "buy", "pay", "order", "purchase", "checkout", "post", "publish", "share", "delete", "remove", "save", "apply", "confirm", "search", "go", "login", "log", "sign", "register", "subscribe", "download", "upload", "reply", "comment", "book", "place", "ok", "yes", "accept", "agree",
    ];
    let w = words(name);
    w.len() <= 6 && w.iter().any(|x| ONCE.contains(&x.as_str()))
}

/// After a save / submit / send / apply / confirm press, done is not accepted while the screen showed no change.
/// Returns the PROBLEM line, at most twice per job (`rounds_used`).
pub fn done_after_unchanged_press(pressed: Option<&str>, rounds_used: u32) -> Option<String> {
    let label = pressed?;
    if rounds_used >= 2 {
        return None;
    }
    Some(format!("PROBLEM (detected by Brian): you pressed '{label}' and the screen did not change, so it may not have worked. Look at the screenshot again: if the result is not visible, find out why (a field missing, another control, a message) and do something different before calling done."))
}

/// Control types (UIA ids) that never take typed text.
const NOT_TEXT: &[i32] = &[50000, 50002, 50005, 50006, 50011, 50012, 50013, 50014, 50015, 50018, 50019, 50024];

/// May text be typed with the focus here? `ctype` = the focused control's type, `browser` = the window is a browser,
/// `writable` = its value pattern says it can be written (None = unknown). When nothing can be said, typing goes on.
pub fn can_type_into(ctype: i32, browser: bool, writable: Option<bool>) -> bool {
    if NOT_TEXT.contains(&ctype) {
        return false;
    }
    // in a browser the focus on the page itself (Document) is the "no field clicked" case
    if browser && ctype == 50030 {
        return writable == Some(true);
    }
    if ctype == 50004 && writable == Some(false) {
        return false;
    }
    true
}

pub fn typing_problem(ctype_name: &str, name: &str) -> String {
    format!("not typed: no text field has the keyboard focus (it is on [{ctype_name}] '{}'). Click the field first, then type.", name.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_covering_thing_is_named_for_the_model() {
        let t = cover_text("Download report", "Subscribe to our newsletter", "Pane");
        assert!(t.starts_with("not pressed:") && t.contains("'Subscribe to our newsletter' [Pane]") && t.contains("'Download report'"));
        assert!(cover_text("Save", "", "Custom").contains("an unnamed Custom"));
    }

    #[test]
    fn a_click_that_misses_its_control_goes_to_the_control() {
        let e = [((10, 700, 110, 740), "Save log"), ((200, 700, 300, 740), "Clear log")];
        // the point (67,780) is below the button: the named control is clicked instead
        assert_eq!(redirect(&e, "Button \"Save log\"", 67, 780), Redirect::To(0));
        // inside the rectangle: unchanged
        assert_eq!(redirect(&e, "Save log button", 60, 720), Redirect::Keep);
        // a label that names nothing in the list
        assert_eq!(redirect(&e, "the page body", 67, 780), Redirect::Keep);
        assert_eq!(redirect(&e, "", 67, 780), Redirect::Keep);
    }

    #[test]
    fn two_controls_with_the_same_name_are_asked_about() {
        let e = [((10, 100, 110, 140), "Save"), ((10, 600, 110, 640), "Save"), ((300, 100, 400, 140), "Cancel")];
        assert_eq!(redirect(&e, "Save", 700, 700), Redirect::Ask(vec![0, 1]));
        // the point is in one of them: that one is meant
        assert_eq!(redirect(&e, "Save", 50, 620), Redirect::Keep);
    }

    #[test]
    fn buttons_that_send_save_or_search_are_pressed_once() {
        for n in ["Send", "Save log", "Submit order", "Search", "Delete", "Post", "Buy now", "Publish", "Apply changes", "Confirm"] {
            assert!(press_once_only(n), "{n}");
        }
        for n in ["Next", "Show more", "Expand", "Menu", "Open settings", "Close"] {
            assert!(!press_once_only(n), "{n}");
        }
    }

    #[test]
    fn done_after_a_press_that_changed_nothing_gets_one_problem_line_twice_at_most() {
        assert!(done_after_unchanged_press(Some("save log"), 0).unwrap().starts_with("PROBLEM"));
        assert!(done_after_unchanged_press(Some("save log"), 1).is_some());
        assert!(done_after_unchanged_press(Some("save log"), 2).is_none());
        // the screen changed (nothing pending): no objection and no model call
        assert!(done_after_unchanged_press(None, 0).is_none());
    }

    #[test]
    fn typing_needs_a_text_field_in_focus() {
        assert!(can_type_into(50004, true, Some(true)), "an edit box");
        assert!(!can_type_into(50030, true, None), "the page body in a browser");
        assert!(can_type_into(50030, true, Some(true)), "an editable page area");
        assert!(can_type_into(50030, false, None), "a document in an editor");
        assert!(!can_type_into(50000, false, None), "a button");
        assert!(!can_type_into(50002, true, None), "a check box");
        assert!(!can_type_into(50004, false, Some(false)), "a read-only box");
        assert!(can_type_into(50033, false, None), "unknown kinds are not blocked");
        assert!(typing_problem("Button", "Search").contains("Click the field first"));
    }
}

/// The listed control a click's own label names ("Archive later button" -> "Archive later"): the control words
/// (button, link, tab ...) are ignored; only an exact name match counts, and only when exactly one control has it.
pub fn label_match(names: &[&str], label: &str) -> Option<usize> {
    let core = |s: &str| -> String {
        s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty() && !matches!(*w, "button" | "link" | "tab" | "item" | "icon" | "menu" | "checkbox" | "the" | "a")).collect::<Vec<_>>().join(" ")
    };
    let want = core(label);
    if want.is_empty() {
        return None;
    }
    let hits: Vec<usize> = names.iter().enumerate().filter(|(_, n)| core(n) == want).map(|(i, _)| i).collect();
    if hits.len() == 1 { Some(hits[0]) } else { None }
}

#[cfg(test)]
mod label_tests {
    use super::label_match;
    #[test]
    fn the_label_names_the_control_without_its_kind_word() {
        let n = ["Archive", "Archive all", "Archive later", "Archive copy"];
        assert_eq!(label_match(&n, "Archive later button"), Some(2));
        assert_eq!(label_match(&n, "archive"), Some(0));
        assert_eq!(label_match(&n, "Archive button"), Some(0));
        assert_eq!(label_match(&n, "Delete button"), None);
        assert_eq!(label_match(&["Save", "Save"], "Save button"), None, "two with the same name: not guessed");
    }
}

/// UIA reported a new state for the pressed control (a toggle that now differs from before, or a selected item):
/// that is an effect, whatever the picture shows. `before` = the toggle state before the press.
pub fn state_effect(result: &str, before: Option<bool>) -> bool {
    if let Some(i) = result.find("toggle=") {
        let now = &result[i + 7..];
        let new = if now.starts_with("On") { Some(true) } else if now.starts_with("Off") { Some(false) } else { None };
        return new.is_some() && new != before;
    }
    result.contains("IsSelected=True") || result.contains("IsSelected=true")
}

#[cfg(test)]
mod state_tests {
    use super::state_effect;
    #[test]
    fn a_new_uia_state_is_an_effect() {
        assert!(state_effect("click via UIA: Invoke [CheckBox] 'Newsletter' (state now: toggle=On)", Some(false)));
        assert!(!state_effect("click via UIA: Invoke [CheckBox] 'Newsletter' (state now: toggle=On)", Some(true)));
        assert!(state_effect("click via UIA: Select [ListItem] 'Maps' (state now: IsSelected=true)", None));
        assert!(!state_effect("click via UIA: Invoke [Button] 'Save'", None));
    }
}

/// A key press that belongs to the text field that was clicked last (so the field gets the focus back first).
/// Never a browser or window command (ctrl+t, alt+f4, win+...).
pub fn field_key(keys: &str) -> bool {
    let k = keys.to_lowercase().replace(' ', "");
    matches!(k.as_str(), "enter" | "return" | "tab" | "shift+tab" | "backspace" | "delete" | "escape" | "esc" | "up" | "down" | "left" | "right" | "home" | "end" | "ctrl+a" | "pageup" | "pagedown")
}

#[cfg(test)]
mod field_key_tests {
    use super::field_key;
    #[test]
    fn only_keys_of_the_field_return_the_focus_to_it() {
        for k in ["Enter", "tab", "ctrl+a", "Down", "backspace"] {
            assert!(field_key(k), "{k}");
        }
        for k in ["ctrl+t", "alt+f4", "win+d", "ctrl+w", "alt+left", "f5", "ctrl+l"] {
            assert!(!field_key(k), "{k}");
        }
    }
}

/// The text read_text hands back for a region: the content of text boxes and documents (all their lines) in place of
/// their names, and the names of everything else; in the order of the screen, without repeats.
/// `items` = (control type, name, content when it could be read).
pub fn read_text_lines(items: &[(&str, &str, Option<String>)]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (ct, name, content) in items {
        let name = name.trim();
        let text = match content {
            Some(c) if matches!(*ct, "Edit" | "Document" | "ComboBox") && !c.trim().is_empty() => c.trim().to_string(),
            _ => name.to_string(),
        };
        if !text.is_empty() && out.last().map_or(true, |l| *l != text) && !out.contains(&text) {
            out.push(text);
        }
    }
    out
}

/// Almost no text came from the page structure: the picture should be read too.
pub fn too_little_text(lines: &[String]) -> bool {
    lines.iter().map(|l| l.chars().filter(|c| c.is_alphabetic()).count()).sum::<usize>() < 8
}

#[cfg(test)]
mod read_text_tests {
    use super::*;
    #[test]
    fn a_text_box_gives_its_lines_not_its_number() {
        let items = vec![("Text", "Notes", None), ("Edit", "4", Some("first line\nsecond line\nthird\nfourth".to_string())), ("Button", "Save", None)];
        let l = read_text_lines(&items);
        assert_eq!(l, vec!["Notes".to_string(), "first line\nsecond line\nthird\nfourth".to_string(), "Save".to_string()]);
        assert!(!too_little_text(&l));
    }
    #[test]
    fn a_box_that_exposes_only_a_number_needs_the_picture() {
        let l = read_text_lines(&[("Edit", "4", None)]);
        assert!(too_little_text(&l));
        assert!(too_little_text(&[]));
    }
}

/// Where Brian's pointer graphic is shown for a `type`. While the working window is in front: the focused field, else
/// the last pointer place. While another window (the user's) has the focus: the field clicked last, else nowhere (the
/// graphic stays where it is), so it is never drawn over the user's window.
pub fn type_pointer(working_in_front: bool, focused: Option<(i32, i32)>, last_field: Option<(i32, i32)>, last_pt: Option<(i32, i32)>) -> Option<(i32, i32)> {
    if working_in_front { focused.or(last_pt) } else { last_field }
}

#[cfg(test)]
mod type_pointer_tests {
    use super::type_pointer;
    #[test]
    fn pointer_never_goes_to_the_users_window() {
        let film = Some((-1280, 718));
        let field = Some((100, 200));
        assert_eq!(type_pointer(false, film, field, Some((5, 5))), field);
        assert_eq!(type_pointer(false, film, None, Some((5, 5))), None);
        assert_eq!(type_pointer(true, field, None, Some((5, 5))), field);
        assert_eq!(type_pointer(true, None, None, Some((5, 5))), Some((5, 5)));
    }
}

/// A click aimed at a text field that did not go through: until it is cleared, text and field keys are not sent, because
/// they would land in the field that had the caret before.
#[derive(Default, Debug)]
pub struct FieldGuard {
    pending: Option<(String, String)>,
}

impl FieldGuard {
    /// A click on text field `meant` is about to be tried; `last` is the field remembered so far.
    pub fn click_aimed(&mut self, meant: &str, last: &str) {
        let last = self.pending.as_ref().map(|p| p.1.clone()).unwrap_or_else(|| last.to_string());
        self.pending = Some((meant.to_string(), last));
    }
    /// The click worked (or a Tab was sent): nothing is pending any more.
    pub fn clear(&mut self) {
        self.pending = None;
    }
    /// `focused` = the field that would receive the text. Some(message) = send nothing.
    pub fn check(&mut self, focused: &str) -> Option<String> {
        let (meant, last) = self.pending.clone()?;
        if !meant.is_empty() && focused == meant {
            self.pending = None;
            return None;
        }
        let into = if focused.is_empty() { last } else { focused.to_string() };
        let into = if into.is_empty() { "another field".to_string() } else { format!("'{into}'") };
        Some(format!("not typed: the press on '{meant}' did not go through, so the text would have gone into {into}. Click '{meant}' again first."))
    }
}

#[cfg(test)]
mod field_guard_tests {
    use super::FieldGuard;
    #[test]
    fn refused_click_then_type_sends_nothing_in_both_focus_cases() {
        for focused in ["Shelf code", ""] {
            let mut g = FieldGuard::default();
            g.click_aimed("Year", "Shelf code");
            let m = g.check(if focused.is_empty() { "Shelf code" } else { focused }).unwrap();
            assert!(m.contains("'Year'") && m.contains("'Shelf code'"), "{m}");
        }
    }
    #[test]
    fn a_good_click_or_a_tab_or_the_right_field_clears_it() {
        let mut g = FieldGuard::default();
        g.click_aimed("Year", "Shelf code");
        g.clear(); // the click on a text field worked
        assert_eq!(g.check("Year"), None);
        g.click_aimed("Year", "Shelf code");
        g.clear(); // a Tab was sent
        assert_eq!(g.check("Shelf code"), None);
        let mut h = FieldGuard::default();
        h.click_aimed("Year", "Shelf code");
        assert_eq!(h.check("Year"), None); // failed click, but the right field has the focus
        assert_eq!(h.check("Shelf code"), None); // and it stays cleared
    }
}

/// Should a control be scrolled into view before it is pressed? When its centre is outside the visible window, or the
/// window found there is not the working window (the desktop below a page that is longer than its window).
pub fn needs_scroll(centre: (i32, i32), window: (i32, i32, i32, i32), hit_is_working_window: bool) -> bool {
    let inside = centre.0 >= window.0 && centre.0 < window.2 && centre.1 >= window.1 && centre.1 < window.3;
    !inside || !hit_is_working_window
}

#[cfg(test)]
mod scroll_tests {
    use super::needs_scroll;
    #[test]
    fn controls_below_the_window_are_scrolled_to() {
        let win = (-2520, 28, -1120, 1428);
        assert!(!needs_scroll((-2161, 1300), win, true));
        assert!(needs_scroll((-2161, 1431), win, false), "below the bottom edge");
        assert!(needs_scroll((-2161, 1431), win, true));
        assert!(needs_scroll((-2161, 600), win, false), "something else on top: scroll first");
    }
}

/// One more press of the same control after a press that was accepted but changed nothing. Exactly one, and never for
/// anything that sends, pays, deletes, submits or saves.
#[derive(Default, Debug)]
pub struct SecondPress {
    allowed: Option<String>,
}

impl SecondPress {
    /// A press was accepted and nothing changed. True: the reply may offer one more press.
    pub fn offer(&mut self, control: &str, risky: bool) -> bool {
        if risky || control.trim().is_empty() {
            self.allowed = None;
            return false;
        }
        self.allowed = Some(control.to_lowercase());
        true
    }
    /// The same control is pressed again: true once, then it is used up (a third press is rejected as a repeat).
    pub fn allow(&mut self, control: &str) -> bool {
        if self.allowed.as_deref() == Some(control.to_lowercase().as_str()) {
            self.allowed = None;
            return true;
        }
        false
    }
    /// Any other control being pressed ends the allowance.
    pub fn other(&mut self, control: &str) {
        if self.allowed.as_deref() != Some(control.to_lowercase().as_str()) {
            self.allowed = None;
        }
    }
    pub fn clear(&mut self) {
        self.allowed = None;
    }
}

#[cfg(test)]
mod second_press_tests {
    use super::SecondPress;
    #[test]
    fn one_more_press_then_a_repeat_is_rejected() {
        let mut s = SecondPress::default();
        assert!(s.offer("Sync", false));
        assert!(s.allow("sync"), "the second press is allowed");
        assert!(!s.allow("sync"), "the third is not");
    }
    #[test]
    fn nothing_is_offered_for_a_press_that_sends_or_saves() {
        let mut s = SecondPress::default();
        assert!(!s.offer("Save log", true));
        assert!(!s.allow("save log"));
    }
    #[test]
    fn another_control_ends_the_allowance() {
        let mut s = SecondPress::default();
        s.offer("Sync", false);
        s.other("Notifications");
        assert!(!s.allow("sync"));
    }
}

/// The name of a control to remember after a click by position: the first parent (up to a few levels) that is a text
/// field. `chain` = (control type, name) from the element under the point up to its parents.
pub fn field_in_chain(chain: &[(i32, String)]) -> Option<usize> {
    chain.iter().take(5).position(|(ct, _)| *ct == 50004)
}

#[cfg(test)]
mod field_chain_tests {
    use super::field_in_chain;
    #[test]
    fn a_click_by_position_finds_the_text_field_under_it() {
        assert_eq!(field_in_chain(&[(50004, "Full name".into())]), Some(0));
        assert_eq!(field_in_chain(&[(50020, "".into()), (50004, "Year".into())]), Some(1));
        assert_eq!(field_in_chain(&[(50000, "Save".into()), (50033, "".into())]), None);
    }
}

/// One executed action, for the "done" check.
#[derive(Clone, Debug)]
pub struct ActionEvt {
    pub typed: Option<String>,
    pub ok: bool,
}

/// A `type` within the last three actions worked, nothing failed after it, and the field still holds that text: then a
/// "done" is not refused just because the last key (Enter) changed nothing more on the screen.
pub fn typed_confirmed(recent: &[ActionEvt], field_text: Option<&str>) -> bool {
    let last3 = &recent[recent.len().saturating_sub(3)..];
    let Some(pos) = last3.iter().rposition(|e| e.ok && e.typed.as_deref().map_or(false, |t| !t.trim().is_empty())) else { return false };
    if last3[pos + 1..].iter().any(|e| !e.ok) {
        return false;
    }
    let t = last3[pos].typed.as_deref().unwrap_or("").trim().to_lowercase();
    field_text.map_or(false, |f| f.to_lowercase().contains(&t))
}

#[cfg(test)]
mod typed_confirmed_tests {
    use super::*;
    fn ev(t: Option<&str>, ok: bool) -> ActionEvt {
        ActionEvt { typed: t.map(|s| s.to_string()), ok }
    }
    #[test]
    fn a_confirmed_type_keeps_done_from_being_refused() {
        let r = vec![ev(None, true), ev(Some("Dune"), true), ev(None, true)];
        assert!(typed_confirmed(&r, Some("Dune")));
    }
    #[test]
    fn otherwise_the_check_stays() {
        let r = vec![ev(Some("Dune"), true), ev(None, false)];
        assert!(!typed_confirmed(&r, Some("Dune")), "something failed after it");
        let r2 = vec![ev(Some("Dune"), true), ev(None, true)];
        assert!(!typed_confirmed(&r2, Some("")), "the field no longer holds it");
        assert!(!typed_confirmed(&r2, None));
        let old = vec![ev(Some("Dune"), true), ev(None, true), ev(None, true), ev(None, true)];
        assert!(!typed_confirmed(&old, Some("Dune")), "older than three actions");
        assert!(!typed_confirmed(&[ev(Some("Dune"), false)], Some("Dune")), "the type itself failed");
    }
}

/// After a click that worked: is there nothing to look up for a text field? A control that is already known and is not a
/// text field, or a press made through UIA (Invoke, Toggle, Select, ExpandCollapse), needs no lookup and no wait.
pub fn skip_field_lookup(known_ctype: Option<&str>, result: &str) -> bool {
    if known_ctype.map_or(false, |c| !matches!(c, "Edit" | "ComboBox")) {
        return true;
    }
    ["Invoke", "Toggle", "Select", "ExpandCollapse"].iter().any(|p| result.contains(&format!("click via UIA: {p}")))
}

/// The first element at the clicked point could not be read yet, or is only a document or pane: look again shortly.
/// A button, link, checkbox, plain text or anything else readable ends the lookup.
pub fn retry_lookup(first_ctype: Option<i32>) -> bool {
    matches!(first_ctype, None | Some(50030) | Some(50033) | Some(50026))
}

#[cfg(test)]
mod lookup_tests {
    use super::*;
    #[test]
    fn a_known_button_or_a_uia_press_gets_no_lookup() {
        assert!(skip_field_lookup(Some("Button"), "click via real mouse (restored)"));
        assert!(skip_field_lookup(None, "click via UIA: Invoke [Button] 'Search'"));
        assert!(skip_field_lookup(None, "click via UIA: Toggle [CheckBox] 'x'"));
        assert!(!skip_field_lookup(None, "click via real mouse (restored)"), "a click by position is looked up");
        assert!(!skip_field_lookup(Some("Edit"), "click via real mouse (restored)"));
    }
    #[test]
    fn only_unreadable_or_pane_results_are_looked_at_again() {
        assert!(retry_lookup(None));
        assert!(retry_lookup(Some(50033)));
        assert!(!retry_lookup(Some(50000)));
        assert!(!retry_lookup(Some(50005)));
        assert!(!retry_lookup(Some(50002)));
        assert!(!retry_lookup(Some(50020)));
    }
}

#[cfg(test)]
mod redirect_tests {
    use super::*;

    const COMPOSE: (Rect, &str) = ((20, 100, 140, 150), "Compose");
    const SUBJECT: (Rect, &str) = ((600, 500, 1100, 530), "Subject");

    #[test]
    fn a_label_that_only_contains_the_name_is_not_moved() {
        let e = [COMPOSE];
        assert_eq!(redirect(&e, "Subject field in the compose window", 700, 400), Redirect::Keep);
        assert_eq!(redirect(&e, "compose window body", 700, 400), Redirect::Keep);
        assert_eq!(redirect(&e, "the Compose button", 700, 400), Redirect::To(0));
    }

    #[test]
    fn a_listed_control_under_the_point_keeps_the_click() {
        assert_eq!(redirect(&[COMPOSE, SUBJECT], "Compose", 700, 510), Redirect::Keep);
    }

    #[test]
    fn risky_and_window_controls_are_only_told_about() {
        for n in ["Close", "Send", "Submit", "Buy now", "Delete", "Post", "Sign out", "Minimize", "Maximize", "Discard draft"] {
            assert_eq!(redirect(&[((0, 0, 40, 40), n)], n, 500, 500), Redirect::Tell(0), "{n}");
        }
    }

    #[test]
    fn right_beside_one_of_several_picks_it() {
        let e = [((10, 100, 110, 140), "Reply"), ((10, 600, 110, 640), "Reply")];
        assert_eq!(redirect(&e, "Reply", 115, 620), Redirect::To(1));
        assert_eq!(redirect(&e, "Reply", 700, 700), Redirect::Ask(vec![0, 1]));
    }

    #[test]
    fn which_one_is_asked_once_per_label() {
        let e = [((10, 100, 110, 140), "Button", "Compose"), ((10, 600, 110, 640), "Button", "Compose")];
        let mut j = ClickJob::default();
        let first = j.plan(&e, &[4, 9], "Compose", 700, 700, 1);
        assert!(matches!(&first, ClickPlan::Say(m) if m.contains("id 4") && m.contains("id 9")), "{first:?}");
        for step in 2..6 {
            assert_eq!(j.plan(&e, &[4, 9], "the Compose button", 700, 700, step), ClickPlan::Keep);
        }
    }

    #[test]
    fn a_click_is_not_moved_onto_what_was_just_pressed() {
        let e = [((20, 100, 140, 150), "Button", "Compose")];
        let mut j = ClickJob::default();
        assert_eq!(j.plan(&e, &[1], "Compose", 700, 700, 1), ClickPlan::To(0));
        j.pressed("Compose", &[], 1);
        assert!(matches!(j.plan(&e, &[1], "Compose", 700, 700, 2), ClickPlan::Say(_)));
        assert_eq!(j.plan(&e, &[1], "Compose", 700, 700, 9), ClickPlan::To(0));
    }

    #[test]
    fn a_form_that_is_still_open_is_not_opened_again() {
        let mut j = ClickJob::default();
        assert!(j.already_open("Compose", &["Search mail"], "write a mail").is_none());
        j.pressed("Compose", &["Search mail"], 1);
        assert!(j.already_open("Compose", &["Search mail"], "write a mail").is_some(), "not looked at yet");
        j.looked(&["Search mail", "To recipients", "Subject"]);
        let m = j.already_open("Compose", &["Search mail", "Subject"], "write a mail").unwrap();
        assert!(m.contains("already open") && m.contains("Subject"), "{m}");
        assert!(j.already_open("Compose", &["Search mail"], "write a mail").is_none(), "the form is gone");
        assert!(j.already_open("Compose", &["Subject"], "write two mails").is_none(), "more than one is wanted");
        assert!(j.already_open("Next", &["Subject"], "write a mail").is_none());
    }
}

/// Steps in a row in which nothing was carried out (or nothing changed): a new instruction at this many ...
pub const TELL_AFTER: u32 = 3;
/// ... and the job stops at this many.
pub const STOP_AFTER: u32 = 6;

/// Is a function result one that says "nothing was done"? A reply from the user is not.
pub fn refused_result(result: &str) -> bool {
    ["not ", "not:", "refused", "rejected", "error"].iter().any(|p| result.starts_with(p)) && !result.contains("the user replied")
}

/// The count after a step. `actions` = actions carried out, `waits` = how many of them were waits, `refused` = calls
/// that were not carried out. A wait or a question to the user alone leaves the count as it is.
pub fn count_step(count: u32, changed: bool, actions: u32, waits: u32, refused: bool) -> u32 {
    if changed {
        0
    } else if actions > waits || refused {
        count + 1
    } else {
        count
    }
}

/// The instruction added to the next round once the count reaches `TELL_AFTER`.
pub fn stuck_instruction(count: u32, refused: &[String]) -> Option<String> {
    if count < TELL_AFTER {
        return None;
    }
    let what = if refused.is_empty() { String::new() } else { format!(" Not carried out: {}.", refused.join(" | ")) };
    Some(format!("\nWARNING: the last {count} steps did nothing.{what} Do not send any of those again. Do something different now: pick a control from the element list below and use click_element with its id, press Tab to move between fields, type into the field that has the focus, press Escape to close an overlay, or call ask_user, or call done with an unfinished_reason. After {STOP_AFTER} such steps the job stops."))
}

/// What the user is told when the job stops.
pub fn stuck_summary(count: u32, target: &str) -> String {
    let t = target.trim();
    let what = if t.is_empty() { "finish this".to_string() } else { format!("get \"{}\" to work", t.chars().take(80).collect::<String>()) };
    format!("I stopped because {count} tries in a row did nothing: I couldn't {what}. The rest is not done.")
}

#[cfg(test)]
mod no_progress_tests {
    use super::*;

    #[test]
    fn refusals_of_any_kind_are_counted_and_waits_and_questions_are_not() {
        let mut n = 0;
        for r in ["not clicked: several controls match that name", "rejected: the screen has not changed", "refused: that would operate Brian's own window"] {
            assert!(refused_result(r));
            n = count_step(n, false, 0, 0, refused_result(r));
        }
        assert_eq!(n, TELL_AFTER);
        assert!(!refused_result("The user answered: yes"));
        assert!(!refused_result("not pressed: the user replied: the other one"));
        assert_eq!(count_step(n, false, 1, 1, false), n, "a wait");
        assert_eq!(count_step(n, false, 0, 0, false), n, "a question");
        assert_eq!(count_step(n, false, 1, 0, false), n + 1, "an action without effect");
        assert_eq!(count_step(n, true, 1, 0, true), 0);
    }

    #[test]
    fn three_get_a_different_instruction_and_six_stop_honestly() {
        let refused = vec!["not clicked: several controls match that name: Compose".to_string()];
        assert!(stuck_instruction(2, &refused).is_none());
        let t = stuck_instruction(3, &refused).unwrap();
        assert!(t.contains("several controls") && t.contains("element list") && t.contains("click_element"), "{t}");
        let s = stuck_summary(6, "Subject field");
        assert!(s.contains("couldn't") && s.contains("Subject field") && s.contains("not done"), "{s}");
        assert!(stuck_summary(6, "").contains("couldn't finish"));
    }
}

/// A key combination that closes a window or a browser tab.
pub fn close_key(keys: &str) -> bool {
    let k = keys.to_lowercase().replace(' ', "").replace("control", "ctrl");
    matches!(k.as_str(), "alt+f4" | "ctrl+w" | "ctrl+f4" | "ctrl+shift+w")
}

/// Did the user's own words ask for something to be closed?
pub fn close_asked(command: &str) -> bool {
    let c = command.to_lowercase().replace('\u{2019}', "'");
    if ["don't close", "do not close", "without closing", "never close"].iter().any(|p| c.contains(p)) {
        return false;
    }
    let w = words(&c);
    // "restaurants close to me", "close by", "a close friend" ask for nothing to be closed
    let near = |i: usize| w[i] == "close" && (w.get(i + 1).is_some_and(|n| matches!(n.as_str(), "to" | "by" | "friend" | "friends" | "enough" | "up")) || (i > 0 && matches!(w[i - 1].as_str(), "how" | "very" | "so")));
    (0..w.len()).any(|i| matches!(w[i].as_str(), "close" | "closes" | "closing" | "quit" | "exit") && !near(i))
}

/// The title bar or tab strip: this far down from a window's top edge.
const TITLE_STRIP_PX: i32 = 60;

/// A press on a Close in a window's title bar or tab strip. `names` = what the point is called (the model's label,
/// the control under it, the listed element). A Close further down (a pop-up, a panel) is not this.
pub fn title_bar_close(names: &[&str], point: (i32, i32), window: Rect) -> bool {
    inside(window, point.0, point.1) && point.1 < window.1 + TITLE_STRIP_PX && names.iter().any(|n| words(n).iter().any(|w| w == "close"))
}

#[cfg(test)]
mod close_tests {
    use super::*;

    #[test]
    fn closing_keys_and_title_bar_close_are_recognised() {
        for k in ["alt+f4", "Ctrl+W", "ctrl + f4", "ctrl+shift+w"] {
            assert!(close_key(k), "{k}");
        }
        for k in ["ctrl+t", "escape", "f4", "ctrl+a"] {
            assert!(!close_key(k), "{k}");
        }
        let win = (100, 50, 1700, 1000);
        assert!(title_bar_close(&["Close"], (1680, 65), win));
        assert!(title_bar_close(&["", "Close tab"], (400, 70), win));
        assert!(!title_bar_close(&["Close"], (900, 500), win), "a pop-up's own Close");
        assert!(!title_bar_close(&["Compose"], (400, 70), win));
    }

    #[test]
    fn only_the_users_own_words_ask_for_closing() {
        for c in ["find restaurants close to me", "message my close friend", "how close is the station"] {
            assert!(!close_asked(c), "{c}");
        }
        assert!(close_asked("find restaurants close to me and close this tab"));
        assert!(close_asked("close this tab"));
        assert!(close_asked("Quit notepad"));
        assert!(!close_asked("write an email to the closest branch"));
        assert!(!close_asked("write it but don't close the window"));
    }

    #[test]
    fn closing_keys_are_a_risk_to_ask_about() {
        let key = |k: &str| crate::safety::risky_for(&crate::tools::Action::PressKeys { keys: k.into() }, None);
        assert_eq!(key("alt+f4").unwrap().category, "close");
        assert_eq!(key("ctrl+w").unwrap().category, "close");
        assert!(key("ctrl+t").is_none());
    }
}
