//! A whole form from one reply (hybrid only): the model names the fields and texts at once; Brian clicks and types
//! them one after another through the usual checks, and stops at the first thing that is not as expected.
//! Enter, Send and every other pressing is never part of it.
use crate::screen::{fine_changed, Fine};
use serde_json::{json, Value};

#[derive(Debug, PartialEq)]
pub struct Field {
    pub id: i64,
    pub text: String,
    pub replace: bool,
}

pub const TOOL: &str = "fill_form";

pub fn declaration() -> Value {
    json!({"name": TOOL, "description": "Fill several text fields of the form on screen in one go. Give every field and its text at once, in order; Brian clicks each, types, and checks it, and stops at the first surprise (a suggestion list, a pop-up, a field that did not take the text). It cannot press Enter, Send or any button: call those yourself, after it, in the same reply.",
        "parameters": {"type": "OBJECT", "required": ["fields"], "properties": {"fields": {"type": "ARRAY", "items": {"type": "OBJECT", "required": ["id", "text"], "properties": {
            "id": {"type": "INTEGER", "description": "element number of the field, from the Elements list"},
            "text": {"type": "STRING", "description": "what to type; no line that would submit (a line break at the end is refused)"},
            "replace": {"type": "BOOLEAN", "description": "true: replace what the field holds"}}}}}}})
}

pub const PROMPT: &str = "\nFORMS: to fill two or more fields that are in the Elements list, call fill_form once with all of them instead of one click and one type per reply. Do not spend a reply only on a plan or on looking: act in it. Do not call wait: Brian already waits until the screen is still.";

pub fn parse(args: &Value) -> Result<Vec<Field>, String> {
    let list = args["fields"].as_array().filter(|l| !l.is_empty() && l.len() <= 12).ok_or("fill_form needs 1 to 12 fields")?;
    list.iter()
        .map(|f| {
            let id = f["id"].as_i64().or_else(|| f["id"].as_f64().map(|v| v as i64)).ok_or("a field has no element number")?;
            let text = f["text"].as_str().filter(|t| !t.is_empty()).ok_or("a field has no text")?;
            // a line break at the end is Enter; so is any line break in a one-line field, which keyflow judges
            if text.ends_with('\n') || text.ends_with('\r') {
                return Err("fill_form never presses Enter: give the text without a final line break".to_string());
            }
            Ok(Field { id, text: text.to_string(), replace: f["replace"].as_bool().unwrap_or(false) })
        })
        .collect()
}

/// (kind, name, inside a dialog) of a listed element.
pub type Seen = (String, String, bool);

/// A suggestion list, menu or dialog that was not there before.
pub fn surprise(before: &[Seen], now: &[Seen]) -> Option<String> {
    now.iter()
        .find(|n| (n.2 || matches!(n.0.as_str(), "ListItem" | "MenuItem" | "TreeItem")) && !before.contains(n))
        .map(|n| if n.2 { "a dialog or pop-up appeared".to_string() } else { "a list of suggestions or a menu appeared".to_string() })
}

/// Did the field take the text? `value` is what it holds now; None: it cannot be read.
pub fn took(value: Option<&str>, text: &str) -> bool {
    let norm = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    value.is_some_and(|v| norm(v).contains(&norm(text)))
}

/// What the bundle needs to see of the desktop. Clicks and typing are not here: they are handed back as calls, so
/// that they go through the job loop's checks like any call of the model.
pub trait Desk {
    /// the listed elements now; None when they cannot be read
    fn look(&mut self) -> Option<Vec<Seen>>;
    /// The field as it is now: still a text field, enabled, not a password, nothing on top. Ok: its name.
    fn ready(&mut self, id: i64) -> Result<String, String>;
    fn settle(&mut self);
    fn value(&mut self, id: i64) -> Option<String>;
    /// the pixels inside the field
    fn picture(&mut self, id: i64) -> Option<Fine>;
    /// the keyboard focus is in this field
    fn focused(&mut self, id: i64) -> bool;
}

#[derive(Debug)]
pub enum Do {
    Call(&'static str, Value),
    Finished { filled: usize, stop: Option<String> },
}

#[derive(Clone, Copy)]
enum Phase {
    Start,
    Click,
    Type,
    Check,
}

/// The form being filled. Each field is clicked once and typed once; nothing is ever typed a second time.
pub struct Bundle {
    fields: Vec<Field>,
    k: usize,
    phase: Phase,
    name: String,
    before: Vec<Seen>,
    pre: Option<Fine>,
}

impl Bundle {
    pub fn new(fields: Vec<Field>) -> Bundle {
        Bundle { fields, k: 0, phase: Phase::Start, name: String::new(), before: Vec::new(), pre: None }
    }

    fn stop(&self, why: String) -> Do {
        Do::Finished { filled: self.k, stop: Some(why) }
    }

    /// The next call, or the end. `failed`: why the call just made did not go through.
    pub fn next(&mut self, d: &mut dyn Desk, failed: Option<String>) -> Do {
        if let Some(why) = failed {
            return self.stop(format!("the field '{}' could not be filled: {why}", self.name));
        }
        loop {
            match self.phase {
                Phase::Start => {
                    let Some(b) = d.look() else { return self.stop("the screen could not be checked".into()) };
                    self.before = b;
                    self.phase = Phase::Click;
                }
                Phase::Click => {
                    let Some(id) = self.fields.get(self.k).map(|f| f.id) else { return Do::Finished { filled: self.k, stop: None } };
                    match d.ready(id) {
                        Ok(n) => self.name = n,
                        Err(why) => return self.stop(why),
                    }
                    self.phase = Phase::Type;
                    return Do::Call("click_element", json!({"id": id}));
                }
                Phase::Type => {
                    let (id, text, replace) = (self.fields[self.k].id, self.fields[self.k].text.clone(), self.fields[self.k].replace);
                    d.settle();
                    // a pop-up that came up, or a field that moved, since the click
                    match d.look() {
                        Some(now) => {
                            if let Some(why) = surprise(&self.before, &now).filter(|w| w.contains("dialog")) {
                                return self.stop(why);
                            }
                        }
                        None => return self.stop("the screen could not be checked".into()),
                    }
                    if let Err(why) = d.ready(id) {
                        return self.stop(why);
                    }
                    self.pre = d.picture(id);
                    self.phase = Phase::Check;
                    return Do::Call("type_text", json!({"text": text, "replace": replace}));
                }
                Phase::Check => {
                    d.settle();
                    let (id, text) = (self.fields[self.k].id, self.fields[self.k].text.clone());
                    match d.value(id).filter(|v| !v.trim().is_empty()) {
                        Some(v) if took(Some(&v), &text) => {}
                        Some(_) => return self.stop(format!("the field '{}' holds something else than what was typed; look at it", self.name)),
                        // a field that does not say what it holds: its picture changed and it has the keyboard
                        None => {
                            let changed = matches!((&self.pre, &d.picture(id)), (Some(a), Some(b)) if fine_changed(a, b));
                            if !(changed && d.focused(id)) {
                                return self.stop(format!("it cannot be confirmed that '{}' took the text. It was typed once: do not type it again without looking", self.name));
                            }
                        }
                    }
                    self.k += 1;
                    let Some(now) = d.look() else { return self.stop("the screen could not be checked".into()) };
                    if let Some(why) = surprise(&self.before, &now) {
                        return self.stop(why);
                    }
                    self.phase = Phase::Click;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_are_read_and_enter_is_refused() {
        let v = parse(&json!({"fields": [{"id": 3, "text": "a@example.com"}, {"id": 4.0, "text": "Hello\nthere", "replace": true}]})).unwrap();
        assert_eq!(v.len(), 2);
        assert!(v[1].replace && v[1].id == 4);
        assert!(parse(&json!({"fields": [{"id": 1, "text": "x\n"}]})).is_err());
        assert!(parse(&json!({"fields": []})).is_err());
        assert!(parse(&json!({"fields": [{"text": "x"}]})).is_err());
    }

    #[test]
    fn a_suggestion_list_a_dialog_or_a_missing_text_stops_it() {
        let s = |k: &str, n: &str, d: bool| (k.to_string(), n.to_string(), d);
        let before = vec![s("Edit", "To", false), s("ListItem", "Inbox", false)];
        assert_eq!(surprise(&before, &before), None);
        let mut now = before.clone();
        now.push(s("Button", "Attach", false));
        assert_eq!(surprise(&before, &now), None);
        now.push(s("ListItem", "A Person", false));
        assert!(surprise(&before, &now).unwrap().contains("suggestions"));
        assert!(surprise(&before, &[s("Button", "OK", true)]).unwrap().contains("dialog"));
        assert!(took(Some("Hello  there "), "Hello there"));
        assert!(!took(Some(""), "a@example.com") && !took(None, "x"));
    }
}
