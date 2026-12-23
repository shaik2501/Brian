//! A whole form from one reply (hybrid only): the model names the fields and texts at once; Brian clicks and types
//! them one after another through the usual checks, and stops at the first thing that is not as expected.
//! Enter, Send and every other pressing is never part of it.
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

pub const PROMPT: &str = "\nFORMS: to fill two or more fields that are in the Elements list, call fill_form once with all of them instead of one click and one type per reply. Do not spend a reply only on a plan or on looking: act in it.";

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
